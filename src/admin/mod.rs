//! Local admin API. The bot listens on a Unix socket; `botctl` sends it one JSON request per line.
//! Access is controlled by the socket's file permissions (0660): only the bot's group can connect.
//! Nothing here is exposed to the network.

pub mod moderation;
pub mod ops;
pub mod progress;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use poise::serenity_prelude as serenity;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tracing::{info, warn};

/// Everything an admin command needs from the running bot.
pub struct AdminState {
    pub http: Arc<serenity::http::Http>,
    pub db: sqlx::SqlitePool,
    pub started: Instant,
    pub log_dir: PathBuf,
}

/// One request from botctl.
#[derive(Deserialize)]
pub struct Request {
    pub cmd: String,
    #[serde(default)]
    pub args: Value,
    /// Show what would happen without doing it.
    #[serde(default)]
    pub dry_run: bool,
    /// Required for destructive actions (deletes).
    #[serde(default)]
    pub confirm: bool,
}

#[derive(Serialize)]
pub struct Response {
    pub ok: bool,
    pub data: Value,
    pub error: Option<String>,
}

/// Binds the socket and serves requests until the process exits.
pub async fn serve(path: PathBuf, state: Arc<AdminState>) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Remove a stale socket left by a previous run.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660))?;
    info!("admin socket listening at {}", path.display());

    loop {
        let (stream, _) = listener.accept().await?;
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(stream, state).await {
                warn!("admin connection ended with error: {e}");
            }
        });
    }
}

async fn handle(stream: UnixStream, state: Arc<AdminState>) -> anyhow::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                // Log the command name only: arguments can contain message text.
                info!(cmd = %req.cmd, dry_run = req.dry_run, "admin request");
                match ops::run(&state, &req).await {
                    Ok(data) => Response { ok: true, data, error: None },
                    Err(e) => Response { ok: false, data: Value::Null, error: Some(format!("{e:#}")) },
                }
            }
            Err(e) => Response {
                ok: false,
                data: Value::Null,
                error: Some(format!("bad request: {e}")),
            },
        };
        let mut out = serde_json::to_vec(&resp)?;
        out.push(b'\n');
        writer.write_all(&out).await?;
    }
    Ok(())
}

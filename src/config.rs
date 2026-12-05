use std::path::PathBuf;

use serde::Deserialize;

/// Settings loaded from config.toml (defaults) and .env (secrets).
/// Server-specific values (IDs, channels, roles) live in config, never in code.
#[derive(Debug, Default, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub bot: BotConfig,
    pub database: DatabaseConfig,
    pub logging: LogConfig,
    pub admin: AdminConfig,
    pub security: SecurityConfig,
    pub backup: BackupConfig,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct BackupConfig {
    /// Where the daily database backups go (must be writable by the service).
    pub dir: PathBuf,
    /// How many daily backups to keep.
    pub keep: usize,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self { dir: PathBuf::from("data/backups"), keep: 7 }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct SecurityConfig {
    /// One banned word per line. Loaded at startup (restart the bot after editing).
    pub banned_words: PathBuf,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self { banned_words: PathBuf::from("data/banned_words.txt") }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct AdminConfig {
    /// Unix socket that botctl connects to. Use /run/discord-bot/admin.sock in the service.
    pub socket: PathBuf,
}

impl Default for AdminConfig {
    fn default() -> Self {
        Self { socket: PathBuf::from("data/admin.sock") }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct BotConfig {
    /// Optional dev/test guild. When set, slash commands register there instantly.
    pub guild_id: Option<u64>,
    /// Number of shards. None = auto (Discord picks). Set this when the bot grows past ~2500 guilds.
    pub shards: Option<u32>,
    /// The "Playing ..." status. Empty text turns it off.
    pub activity: String,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self { guild_id: None, shards: None, activity: "LanternFall".to_string() }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct DatabaseConfig {
    pub path: PathBuf,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self { path: PathBuf::from("data/bot.sqlite") }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct LogConfig {
    pub dir: PathBuf,
    pub level: String,
    /// How many daily log files to keep before the oldest is deleted.
    pub max_files: usize,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self { dir: PathBuf::from("logs"), level: "info".into(), max_files: 14 }
    }
}

impl Config {
    /// Reads $BOT_CONFIG or ./config.toml. A missing file means built-in defaults.
    pub fn load() -> anyhow::Result<Self> {
        let path = std::env::var("BOT_CONFIG").unwrap_or_else(|_| "config.toml".into());
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }
}

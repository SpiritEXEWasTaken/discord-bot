mod admin;
mod backup;
mod boost;
mod commands;
mod community;
mod config;
mod db;
mod lanternfall;
mod leveling;
mod messagestore;
mod moderation;
mod rolemenu;
mod security;
mod sticky;
mod tickets;
mod welcome;
mod youtube;

use std::sync::Arc;
use std::time::Instant;

use poise::serenity_prelude as serenity;
use tracing::{error, info};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

/// Error type shared by all commands.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
/// Poise command context.
pub type Context<'a> = poise::Context<'a, Data, Error>;

/// Shared state available to every command and event.
pub struct Data {
    pub db: sqlx::SqlitePool,
    pub started: Instant,
    pub security: security::State,
    pub banned_words: Vec<String>,
}

fn init_logging(cfg: &config::LogConfig) -> anyhow::Result<tracing_appender::non_blocking::WorkerGuard> {
    std::fs::create_dir_all(&cfg.dir)?;
    let file_appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("discord-bot")
        .filename_suffix("log")
        .max_log_files(cfg.max_files)
        .build(&cfg.dir)?;
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&cfg.level));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stdout))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
        .init();
    Ok(guard)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // .env holds secrets (DISCORD_TOKEN). Never log or print the token.
    let _ = dotenvy::dotenv();
    let cfg = config::Config::load()?;
    let _log_guard = init_logging(&cfg.logging)?;

    let token = std::env::var("DISCORD_TOKEN")
        .map_err(|_| anyhow::anyhow!("DISCORD_TOKEN is not set (add it to .env)"))?;
    let pool = db::connect(&cfg.database.path).await?;
    let banned_words = security::words::load(&cfg.security.banned_words);
    info!("loaded {} banned words", banned_words.len());

    let guild_id = cfg.bot.guild_id.map(serenity::GuildId::new);
    let started = Instant::now();
    let log_dir = cfg.logging.dir.clone();
    let admin_socket = cfg.admin.socket.clone();
    let activity = cfg.bot.activity.trim().to_string();
    let backup_dir = cfg.backup.dir.clone();
    let backup_keep = cfg.backup.keep;

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            event_handler: |ctx, event, _framework, data| Box::pin(security::handle(ctx, event, data)),
            on_error: |err| {
                Box::pin(async move {
                    if let Err(e) = poise::builtins::on_error(err).await {
                        error!("error while handling a command error: {e}");
                    }
                })
            },
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            Box::pin(async move {
                // Guild-scoped commands update instantly (handy for a test server).
                // Global commands can take up to an hour to appear.
                match guild_id {
                    Some(gid) => {
                        poise::builtins::register_in_guild(ctx, &framework.options().commands, gid).await?
                    }
                    None => poise::builtins::register_globally(ctx, &framework.options().commands).await?,
                }
                info!("slash commands registered");
                if !activity.is_empty() {
                    ctx.set_presence(Some(serenity::ActivityData::playing(activity)), serenity::OnlineStatus::Online);
                }

                moderation::spawn_tempban_expiry(ctx.http.clone(), pool.clone());
                messagestore::spawn_prune(pool.clone());
                community::spawn_scheduler(ctx.http.clone(), pool.clone());
                youtube::spawn(ctx.http.clone(), pool.clone());
                {
                    let (http, db) = (ctx.http.clone(), pool.clone());
                    tokio::spawn(async move {
                        match security::verify::backfill(&http, &db).await {
                            Ok(0) => {}
                            Ok(n) => info!("tracking {n} unverified member(s) for the auto-kick"),
                            Err(e) => tracing::warn!("could not look up unverified members: {e:#}"),
                        }
                    });
                }
                backup::spawn(pool.clone(), backup_dir, backup_keep);

                // Local admin socket for botctl. Shares the bot's HTTP client and DB pool.
                let admin_state = Arc::new(admin::AdminState {
                    http: ctx.http.clone(),
                    db: pool.clone(),
                    started,
                    log_dir,
                });
                tokio::spawn(async move {
                    if let Err(e) = admin::serve(admin_socket, admin_state).await {
                        error!("admin socket stopped: {e}");
                    }
                });

                Ok(Data {
                    db: pool,
                    started,
                    security: security::State::default(),
                    banned_words,
                })
            })
        })
        .build();

    // GUILDS: server and role data. GUILD_MESSAGES + MESSAGE_CONTENT: read messages for AutoMod and the honeypot.
    // GUILD_MEMBERS (privileged): joins, leaves and member lookups for verification and exemptions.
    let intents = serenity::GatewayIntents::GUILDS
        | serenity::GatewayIntents::GUILD_MESSAGES
        | serenity::GatewayIntents::MESSAGE_CONTENT
        | serenity::GatewayIntents::GUILD_MEMBERS
        // Reactions (not privileged) are needed for the starboard.
        | serenity::GatewayIntents::GUILD_MESSAGE_REACTIONS;
    // Keep the last messages per channel in memory, so a deleted message can still be logged with its text.
    // Small on purpose: about 100 messages per channel.
    let mut cache_settings = serenity::cache::Settings::default();
    cache_settings.max_messages = 100;
    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .cache_settings(cache_settings)
        .await?;

    info!("starting discord-bot");
    match cfg.bot.shards {
        Some(n) => client.start_shards(n).await?,
        None => client.start_autosharded().await?,
    }
    Ok(())
}

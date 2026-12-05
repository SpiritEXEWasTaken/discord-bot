//! Phase 4: moderation and reporting.
//! - `rules`: pure checks (rank, mass limits, durations, reasons, purge filters). Unit tested.
//! - `cases`: the case record in SQLite, with edit history.
//! - `actions`: the moderation actions, shared by slash commands, botctl and report buttons.
//! - `reports`: /report, the Report Message menu, and the staff buttons.

pub mod actions;
pub mod cases;
pub mod reports;
pub mod rules;

use std::sync::Arc;
use std::time::Duration;

use poise::serenity_prelude::Http;
use sqlx::SqlitePool;
use tracing::{info, warn};

/// Checks for finished tempbans once a minute and lifts them. Runs for the life of the bot.
pub fn spawn_tempban_expiry(http: Arc<Http>, db: SqlitePool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            match actions::expire_tempbans(&http, &db).await {
                Ok(0) => {}
                Ok(n) => info!("lifted {n} expired tempban(s)"),
                Err(e) => warn!("tempban expiry check failed: {e:#}"),
            }
        }
    });
}

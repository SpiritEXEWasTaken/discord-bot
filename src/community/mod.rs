//! Phase 8: giveaways, polls, reminders, AFK, tags, auto-responses, scheduled announcements and the starboard.
//! `rules` holds the tested pure logic. One scheduler task runs everything that has a time.

pub mod announce;
pub mod giveaways;
pub mod polls;
pub mod reminders;
pub mod rules;
pub mod starboard;
pub mod tags;

use std::sync::Arc;
use std::time::Duration;

use poise::serenity_prelude as serenity;
use sqlx::SqlitePool;

/// Checks every 15 seconds for giveaways, polls, reminders and announcements that are due. All of them are
/// stored in the database, so nothing is lost when the bot restarts (late ones fire right away).
pub fn spawn_scheduler(http: Arc<serenity::Http>, db: SqlitePool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        loop {
            tick.tick().await;
            if let Err(e) = giveaways::end_due(&http, &db).await {
                tracing::warn!("giveaway check failed: {e:#}");
            }
            if let Err(e) = polls::end_due(&http, &db).await {
                tracing::warn!("poll check failed: {e:#}");
            }
            if let Err(e) = reminders::deliver_due(&http, &db).await {
                tracing::warn!("reminder check failed: {e:#}");
            }
            if let Err(e) = crate::security::verify::kick_overdue(&http, &db).await {
                tracing::warn!("unverified auto-kick check failed: {e:#}");
            }
            if let Err(e) = announce::post_due(&http, &db).await {
                tracing::warn!("announcement check failed: {e:#}");
            }
        }
    });
}

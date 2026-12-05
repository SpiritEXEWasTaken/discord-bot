//! Scheduled announcements: post a message in a channel at a set time, once or repeating.

use serenity::{ChannelId, CreateMessage, Http};
use poise::serenity_prelude as serenity;
use sqlx::{Row, SqlitePool};

use super::rules::{next_run, now};

/// Posts announcements that are due. Called by the scheduler.
pub async fn post_due(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let t = now();
    let due = sqlx::query("SELECT id, channel_id, content, next_at, repeat_secs FROM announcements WHERE next_at <= ?").bind(t).fetch_all(db).await?;
    for r in &due {
        let id: i64 = r.get("id");
        let channel = ChannelId::new(r.get::<i64, _>("channel_id") as u64);
        if let Err(e) = channel.send_message(http, CreateMessage::new().content(r.get::<String, _>("content"))).await {
            tracing::warn!("announcement {id} could not be posted: {e}");
        }
        match r.get::<Option<i64>, _>("repeat_secs") {
            Some(rep) => {
                sqlx::query("UPDATE announcements SET next_at = ? WHERE id = ?").bind(next_run(r.get("next_at"), rep, t)).bind(id).execute(db).await?;
            }
            None => {
                sqlx::query("DELETE FROM announcements WHERE id = ?").bind(id).execute(db).await?;
            }
        }
    }
    Ok(due.len())
}

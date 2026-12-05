//! Reminders and AFK status. A reminder is delivered by the scheduler in the channel it was set in (or by DM
//! if that channel is gone). AFK: members with an AFK status are announced when someone mentions them, and
//! the status is removed when they next write.

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateAllowedMentions, CreateMessage, Http, Message, UserId};
use sqlx::{Row, SqlitePool};

use super::rules::{now, shorten, ts};
use crate::{Data, Error};

pub const MAX_PER_USER: i64 = 25;

/// Delivers reminders that are due. Called by the scheduler.
pub async fn deliver_due(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let due = sqlx::query("SELECT id, user_id, channel_id, text FROM reminders WHERE due_at <= ?").bind(now()).fetch_all(db).await?;
    for r in &due {
        let (id, user, channel, text): (i64, i64, i64, String) = (r.get("id"), r.get("user_id"), r.get("channel_id"), r.get("text"));
        let uid = UserId::new(user as u64);
        let body = format!("⏰ <@{user}> reminder: {text}");
        let sent = ChannelId::new(channel as u64)
            .send_message(http, CreateMessage::new().content(&body).allowed_mentions(CreateAllowedMentions::new().users(vec![uid])))
            .await;
        if sent.is_err() {
            if let Ok(dm) = uid.create_dm_channel(http).await {
                let _ = dm.send_message(http, CreateMessage::new().content(format!("⏰ Reminder: {text}"))).await;
            }
        }
        sqlx::query("DELETE FROM reminders WHERE id = ?").bind(id).execute(db).await?;
    }
    Ok(due.len())
}

/// Called for every guild message: ends the author's AFK and tells people when they mention an AFK member.
pub async fn on_message(ctx: &serenity::Context, data: &Data, msg: &Message) -> Result<(), Error> {
    let Some(guild) = msg.guild_id else {
        return Ok(());
    };
    let g = guild.get() as i64;
    if sqlx::query("DELETE FROM afk WHERE guild_id = ? AND user_id = ?").bind(g).bind(msg.author.id.get() as i64).execute(&data.db).await?.rows_affected() > 0 {
        let note = msg
            .channel_id
            .send_message(&ctx.http, CreateMessage::new().content(format!("👋 Welcome back <@{}>, your AFK status is removed.", msg.author.id.get())).allowed_mentions(CreateAllowedMentions::new()))
            .await?;
        let http = ctx.http.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
            let _ = note.delete(&http).await;
        });
    }
    let mut lines = Vec::new();
    for u in msg.mentions.iter().filter(|u| !u.bot && u.id != msg.author.id).take(5) {
        if let Some(r) = sqlx::query("SELECT reason, since FROM afk WHERE guild_id = ? AND user_id = ?").bind(g).bind(u.id.get() as i64).fetch_optional(&data.db).await? {
            lines.push(format!("💤 **{}** is AFK: {} ({})", u.name, shorten(&r.get::<String, _>("reason"), 200), ts(r.get("since"), 'R')));
        }
    }
    if !lines.is_empty() {
        msg.channel_id.send_message(&ctx.http, CreateMessage::new().content(lines.join("\n")).allowed_mentions(CreateAllowedMentions::new())).await?;
    }
    Ok(())
}

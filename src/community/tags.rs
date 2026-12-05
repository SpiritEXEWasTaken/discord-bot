//! Tags (`/tag use <name>`) and auto-responses (the bot answers when a message is exactly a trigger phrase).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use poise::serenity_prelude as serenity;
use serenity::{CreateAllowedMentions, CreateMessage, Message};
use sqlx::Row;

use crate::{Data, Error};

/// The same trigger answers at most once per 5 seconds per server.
static LAST: std::sync::LazyLock<Mutex<HashMap<(u64, String), Instant>>> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

pub async fn on_message(ctx: &serenity::Context, data: &Data, msg: &Message) -> Result<(), Error> {
    let Some(guild) = msg.guild_id else {
        return Ok(());
    };
    let key = msg.content.trim().to_lowercase();
    if key.is_empty() || key.chars().count() > 100 {
        return Ok(());
    }
    let Some(row) = sqlx::query("SELECT response FROM autoresponses WHERE guild_id = ? AND trigger = ?").bind(guild.get() as i64).bind(&key).fetch_optional(&data.db).await? else {
        return Ok(());
    };
    {
        let mut last = LAST.lock().map_err(|_| "tags lock poisoned")?;
        let k = (guild.get(), key);
        if last.get(&k).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return Ok(());
        }
        last.insert(k, Instant::now());
        if last.len() > 1000 {
            last.retain(|_, t| t.elapsed() < Duration::from_secs(5));
        }
    }
    msg.channel_id
        .send_message(&ctx.http, CreateMessage::new().content(row.get::<String, _>("response")).reference_message(msg).allowed_mentions(CreateAllowedMentions::new()))
        .await?;
    Ok(())
}

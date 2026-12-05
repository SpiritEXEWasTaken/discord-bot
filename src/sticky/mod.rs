//! Sticky messages. A channel can have one sticky message. After someone posts there, the bot waits a
//! moment (so a burst of messages causes one repost), deletes its old copy and posts it again, so it is
//! always the last message. Set with `botctl sticky set`. The text is stored in the database.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateAllowedMentions, CreateMessage, GuildId, Message, MessageId};
use sqlx::SqlitePool;

use crate::{Data, Error};

pub const MAX_CHARS: usize = 2000;
const REPOST_DELAY: Duration = Duration::from_secs(2);

/// Channels with a repost already waiting. Stops a burst of messages from causing many reposts.
static PENDING: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// IDs of sticky copies the bot deleted itself, so the message log doesn't report them as deletions.
static OWN_DELETES: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// True (once) if the bot deleted this message itself as an old sticky copy.
pub fn take_own_delete(id: u64) -> bool {
    OWN_DELETES.lock().map(|mut s| s.remove(&id)).unwrap_or(false)
}

fn remember_own_delete(id: u64) {
    if let Ok(mut s) = OWN_DELETES.lock() {
        if s.len() > 200 {
            s.clear();
        }
        s.insert(id);
    }
}

/// Trims the text and checks it fits in one Discord message.
pub fn clean_content(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("the sticky message can't be empty".into());
    }
    if t.chars().count() > MAX_CHARS {
        return Err(format!("the sticky message must be {MAX_CHARS} characters or fewer"));
    }
    Ok(t.to_string())
}

/// A new message triggers a repost unless it is the sticky itself. The bot's own messages (like the replies
/// to slash commands) count, so the sticky stays last in a commands channel. The sticky is recognised by its
/// saved ID, or by its text (its "new message" event can arrive before the ID is saved).
pub fn should_repost(author_is_self: bool, message_id: u64, sticky_id: Option<u64>, text_matches_sticky: bool) -> bool {
    if sticky_id == Some(message_id) {
        return false;
    }
    !(author_is_self && text_matches_sticky)
}

/// Deletes the old sticky (if it still exists) and posts the current text. Returns the new message, or
/// `None` if the channel has no sticky.
pub async fn post(http: &serenity::Http, db: &SqlitePool, channel: ChannelId) -> anyhow::Result<Option<MessageId>> {
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT content, last_message_id FROM sticky_messages WHERE channel_id = ?")
            .bind(channel.get() as i64)
            .fetch_optional(db)
            .await?;
    let Some((content, last)) = row else {
        return Ok(None);
    };
    if let Some(old) = last {
        // It may already be gone (a moderator deleted it). That is fine.
        remember_own_delete(old as u64);
        let _ = channel.delete_message(http, MessageId::new(old as u64)).await;
    }
    let sent = channel
        .send_message(http, CreateMessage::new().content(content).allowed_mentions(CreateAllowedMentions::new()))
        .await?;
    sqlx::query("UPDATE sticky_messages SET last_message_id = ? WHERE channel_id = ?")
        .bind(sent.id.get() as i64)
        .bind(channel.get() as i64)
        .execute(db)
        .await?;
    Ok(Some(sent.id))
}

/// Creates or changes a channel's sticky and posts it now.
pub async fn set(http: &serenity::Http, db: &SqlitePool, guild: GuildId, channel: ChannelId, text: &str) -> anyhow::Result<MessageId> {
    let content = clean_content(text).map_err(|e| anyhow::anyhow!(e))?;
    sqlx::query(
        "INSERT INTO sticky_messages (channel_id, guild_id, content) VALUES (?, ?, ?) \
         ON CONFLICT(channel_id) DO UPDATE SET content = excluded.content, guild_id = excluded.guild_id",
    )
    .bind(channel.get() as i64)
    .bind(guild.get() as i64)
    .bind(content)
    .execute(db)
    .await?;
    post(http, db, channel).await?.ok_or_else(|| anyhow::anyhow!("sticky was not saved"))
}

/// Removes a channel's sticky and deletes its last copy. Returns false if there was none.
pub async fn remove(http: &serenity::Http, db: &SqlitePool, channel: ChannelId) -> anyhow::Result<bool> {
    let row: Option<(Option<i64>,)> = sqlx::query_as("SELECT last_message_id FROM sticky_messages WHERE channel_id = ?")
        .bind(channel.get() as i64)
        .fetch_optional(db)
        .await?;
    let Some((last,)) = row else {
        return Ok(false);
    };
    if let Some(old) = last {
        remember_own_delete(old as u64);
        let _ = channel.delete_message(http, MessageId::new(old as u64)).await;
    }
    sqlx::query("DELETE FROM sticky_messages WHERE channel_id = ?").bind(channel.get() as i64).execute(db).await?;
    Ok(true)
}

/// Lists (channel, guild, text) for one guild.
pub async fn list(db: &SqlitePool, guild: GuildId) -> anyhow::Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as("SELECT channel_id, content FROM sticky_messages WHERE guild_id = ? ORDER BY channel_id")
        .bind(guild.get() as i64)
        .fetch_all(db)
        .await?)
}

/// Called for every message. Schedules a repost if the channel has a sticky.
pub async fn on_message(ctx: &serenity::Context, data: &Data, msg: &Message) -> Result<(), Error> {
    if msg.guild_id.is_none() {
        return Ok(());
    }
    let row: Option<(Option<i64>, String)> =
        sqlx::query_as("SELECT last_message_id, content FROM sticky_messages WHERE channel_id = ?")
            .bind(msg.channel_id.get() as i64)
            .fetch_optional(&data.db)
            .await?;
    let Some((last, content)) = row else {
        return Ok(());
    };
    let is_self = msg.author.id == ctx.cache.current_user().id;
    if !should_repost(is_self, msg.id.get(), last.map(|l| l as u64), msg.content == content) {
        return Ok(());
    }
    let channel = msg.channel_id;
    if !PENDING.lock().map_err(|_| "sticky lock poisoned")?.insert(channel.get()) {
        return Ok(()); // a repost is already waiting
    }
    let http = ctx.http.clone();
    let db = data.db.clone();
    tokio::spawn(async move {
        tokio::time::sleep(REPOST_DELAY).await;
        if let Ok(mut p) = PENDING.lock() {
            p.remove(&channel.get());
        }
        if let Err(e) = post(&http, &db, channel).await {
            tracing::warn!("sticky repost failed in channel {}: {e}", channel.get());
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_trimmed_and_limited() {
        assert_eq!(clean_content("  hi  ").unwrap(), "hi");
        assert!(clean_content("   ").is_err());
        assert!(clean_content(&"a".repeat(2000)).is_ok());
        assert!(clean_content(&"a".repeat(2001)).is_err());
    }

    #[test]
    fn only_the_sticky_itself_does_not_trigger_a_repost() {
        assert!(should_repost(false, 5, Some(4), false));
        assert!(should_repost(false, 5, None, false));
        // the bot's own slash-command reply moves the sticky
        assert!(should_repost(true, 5, Some(4), false));
        // the sticky's own event, by saved ID or (before the ID is saved) by text
        assert!(!should_repost(false, 5, Some(5), false));
        assert!(!should_repost(true, 5, Some(4), true));
        assert!(!should_repost(true, 5, None, true));
    }
}

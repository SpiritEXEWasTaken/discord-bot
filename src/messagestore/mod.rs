//! Stores every member message in SQLite, so a deleted message can be shown in the log with its text.
//! Rows are kept until they're pruned by hand (there's no automatic cleanup yet).

use poise::serenity_prelude as serenity;
use serenity::{GuildId, Message, MessageId};
use sqlx::{Row, SqlitePool};

/// A stored message: what the log embed needs.
pub struct Stored {
    pub author_id: u64,
    pub author_name: String,
    pub content: String,
    pub channel_id: u64,
}

/// Saves a new message. Replaces an existing row with the same ID (for example after a restart).
pub async fn store(db: &SqlitePool, msg: &Message) -> Result<(), sqlx::Error> {
    let Some(guild) = msg.guild_id else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO messages (message_id, guild_id, channel_id, author_id, author_name, content, created_at)
         VALUES (?, ?, ?, ?, ?, ?, datetime('now'))
         ON CONFLICT (message_id) DO UPDATE SET content = excluded.content, author_name = excluded.author_name",
    )
    .bind(msg.id.get() as i64)
    .bind(guild.get() as i64)
    .bind(msg.channel_id.get() as i64)
    .bind(msg.author.id.get() as i64)
    .bind(&msg.author.name)
    .bind(&msg.content)
    .execute(db)
    .await?;
    Ok(())
}

/// Records an edit. Only changes the stored text when the message is known.
pub async fn edited(db: &SqlitePool, id: MessageId, content: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET content = ?, edited_at = datetime('now') WHERE message_id = ?")
        .bind(content)
        .bind(id.get() as i64)
        .execute(db)
        .await?;
    Ok(())
}

/// Marks a message deleted and returns what was stored. Returns None if the message isn't stored, or
/// if it was already marked deleted (a repeated delete event does nothing).
pub async fn mark_deleted(db: &SqlitePool, guild: GuildId, id: MessageId) -> Result<Option<Stored>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT author_id, author_name, content, channel_id FROM messages
         WHERE message_id = ? AND guild_id = ? AND deleted = 0",
    )
    .bind(id.get() as i64)
    .bind(guild.get() as i64)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    sqlx::query("UPDATE messages SET deleted = 1, deleted_at = datetime('now') WHERE message_id = ?")
        .bind(id.get() as i64)
        .execute(db)
        .await?;
    Ok(Some(Stored {
        author_id: row.get::<i64, _>("author_id") as u64,
        author_name: row.get("author_name"),
        content: row.get("content"),
        channel_id: row.get::<i64, _>("channel_id") as u64,
    }))
}

/// Remembers which log embed belongs to a deleted message.
pub async fn set_log_message(db: &SqlitePool, id: MessageId, log_message: MessageId) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET log_message_id = ? WHERE message_id = ?")
        .bind(log_message.get() as i64)
        .bind(id.get() as i64)
        .execute(db)
        .await?;
    Ok(())
}

/// Called when a staff member removes a log embed. Clears the link and marks the row as removed from the log.
/// Returns true if the embed belonged to a stored message.
pub async fn remove_from_log(db: &SqlitePool, log_message: MessageId) -> Result<bool, sqlx::Error> {
    let done = sqlx::query("UPDATE messages SET log_message_id = NULL, log_removed = 1 WHERE log_message_id = ?")
        .bind(log_message.get() as i64)
        .execute(db)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// How long stored messages are kept.
pub const RETENTION_DAYS: i64 = 30;

/// Deletes stored messages older than the retention limit. Returns how many were removed.
pub async fn prune(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let done = sqlx::query("DELETE FROM messages WHERE created_at < datetime('now', ?)")
        .bind(format!("-{RETENTION_DAYS} days"))
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

/// Runs the cleanup once an hour for the life of the bot.
pub fn spawn_prune(db: SqlitePool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            match prune(&db).await {
                Ok(0) => {}
                Ok(n) => tracing::info!("pruned {n} stored message(s) older than {RETENTION_DAYS} days"),
                Err(e) => tracing::warn!("message pruning failed: {e}"),
            }
        }
    });
}

//! Typed reads of per-server settings (the guild_settings table, written with `botctl config set`).

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, GuildId, RoleId};
use sqlx::SqlitePool;

use crate::Error;

pub async fn get(db: &SqlitePool, guild: GuildId, key: &str) -> Result<Option<String>, Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM guild_settings WHERE guild_id = ? AND key = ?")
        .bind(guild.get() as i64)
        .bind(key)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| r.0))
}

/// True only when the setting is exactly "true".
pub async fn flag(db: &SqlitePool, guild: GuildId, key: &str) -> Result<bool, Error> {
    Ok(get(db, guild, key).await?.as_deref() == Some("true"))
}

/// Like `flag`, but returns `default` when the setting was never set.
pub async fn flag_or(db: &SqlitePool, guild: GuildId, key: &str, default: bool) -> Result<bool, Error> {
    Ok(match get(db, guild, key).await? {
        Some(v) => v == "true",
        None => default,
    })
}

pub async fn number(db: &SqlitePool, guild: GuildId, key: &str, default: u64) -> Result<u64, Error> {
    Ok(get(db, guild, key).await?.and_then(|v| v.trim().parse().ok()).unwrap_or(default))
}

pub async fn channel(db: &SqlitePool, guild: GuildId, key: &str) -> Result<Option<ChannelId>, Error> {
    Ok(get(db, guild, key).await?.and_then(|v| v.trim().parse::<u64>().ok()).map(ChannelId::new))
}

pub async fn role(db: &SqlitePool, guild: GuildId, key: &str) -> Result<Option<RoleId>, Error> {
    Ok(get(db, guild, key).await?.and_then(|v| v.trim().parse::<u64>().ok()).map(RoleId::new))
}

/// Comma-separated list of IDs, e.g. "123,456". Bad entries are skipped.
pub async fn ids(db: &SqlitePool, guild: GuildId, key: &str) -> Result<Vec<u64>, Error> {
    Ok(get(db, guild, key)
        .await?
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse::<u64>().ok())
        .collect())
}

//! Phase 7: XP and levels. Each message earns XP after a per-member cooldown. Reaching a level posts a
//! message and gives any role rewards for that level. Settings (off until `xp.enabled` is true):
//! `xp.per_message` (default 10), `xp.cooldown_secs` (default 60), `xp.multiplier` (default 1),
//! `xp.ignore_channels` and `xp.ignore_roles` (ID lists). Rewards: `botctl xp reward`.

use std::time::{Duration, Instant};

pub mod rules;

use poise::serenity_prelude as serenity;
use serenity::{CreateAllowedMentions, CreateMessage, GuildId, Message, RoleId, UserId};
use sqlx::{Row, SqlitePool};

use self::rules::level_for_xp;
use crate::security::settings;
use crate::{Data, Error};

/// Reads an XP amount from the database (0 if the member has none yet).
pub async fn xp_of(db: &SqlitePool, guild: GuildId, user: UserId) -> Result<u64, sqlx::Error> {
    let xp: Option<i64> = sqlx::query_scalar("SELECT xp FROM member_xp WHERE guild_id = ? AND user_id = ?")
        .bind(guild.get() as i64)
        .bind(user.get() as i64)
        .fetch_optional(db)
        .await?;
    Ok(xp.unwrap_or(0).max(0) as u64)
}

/// Gives XP for a message, if it's allowed. Posts a level-up message and grants rewards when the level rises.
pub async fn on_message(ctx: &serenity::Context, data: &Data, msg: &Message) -> Result<(), Error> {
    let Some(guild) = msg.guild_id else {
        return Ok(());
    };
    if msg.author.bot || !settings::flag(&data.db, guild, "xp.enabled").await? {
        return Ok(());
    }
    let ignored_channels = settings::ids(&data.db, guild, "xp.ignore_channels").await?;
    if ignored_channels.contains(&msg.channel_id.get()) {
        return Ok(());
    }
    let ignored_roles = settings::ids(&data.db, guild, "xp.ignore_roles").await?;
    if let Some(member) = &msg.member {
        if member.roles.iter().any(|r| ignored_roles.contains(&r.get())) {
            return Ok(());
        }
    }

    // Cooldown is in memory: it resets on restart, which only lets someone earn XP a little sooner.
    let cooldown = Duration::from_secs(settings::number(&data.db, guild, "xp.cooldown_secs", 60).await?);
    {
        let Ok(mut map) = data.security.xp_cooldowns.lock() else {
            return Ok(());
        };
        let key = (guild.get(), msg.author.id.get());
        if let Some(last) = map.get(&key) {
            if last.elapsed() < cooldown {
                return Ok(());
            }
        }
        map.insert(key, Instant::now());
    }

    let per_message = settings::number(&data.db, guild, "xp.per_message", 10).await?;
    let multiplier = settings::number(&data.db, guild, "xp.multiplier", 1).await?.max(1);
    let gain = (per_message * multiplier) as i64;

    let before = xp_of(&data.db, guild, msg.author.id).await?;
    sqlx::query(
        "INSERT INTO member_xp (guild_id, user_id, xp) VALUES (?, ?, ?)
         ON CONFLICT (guild_id, user_id) DO UPDATE SET xp = xp + excluded.xp",
    )
    .bind(guild.get() as i64)
    .bind(msg.author.id.get() as i64)
    .bind(gain)
    .execute(&data.db)
    .await?;
    let after = before + gain as u64;

    let (old_level, new_level) = (level_for_xp(before), level_for_xp(after));
    if new_level > old_level {
        announce_level(ctx, data, guild, msg, new_level).await?;
        grant_rewards(ctx, data, guild, msg.author.id, new_level).await?;
    }
    Ok(())
}

async fn announce_level(ctx: &serenity::Context, data: &Data, guild: GuildId, msg: &Message, level: u64) -> Result<(), Error> {
    if !settings::flag_or(&data.db, guild, "xp.levelup_messages", true).await? {
        return Ok(());
    }
    // Post in the level-up channel if one is set, otherwise where the message was sent.
    let channel = settings::channel(&data.db, guild, "xp.levelup_channel").await?.unwrap_or(msg.channel_id);
    let text = format!("🎉 <@{}> reached level {level}!", msg.author.id.get());
    let message = CreateMessage::new()
        .content(text)
        .allowed_mentions(CreateAllowedMentions::new().users(vec![msg.author.id]));
    if let Err(e) = channel.send_message(&ctx.http, message).await {
        tracing::warn!("could not post a level-up message: {e}");
    }
    Ok(())
}

/// Gives every role reward at or below `level`. Roles already held are skipped by Discord.
async fn grant_rewards(ctx: &serenity::Context, data: &Data, guild: GuildId, user: UserId, level: u64) -> Result<(), Error> {
    let rows = sqlx::query("SELECT role_id FROM xp_rewards WHERE guild_id = ? AND level <= ?")
        .bind(guild.get() as i64)
        .bind(level as i64)
        .fetch_all(&data.db)
        .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut member = guild.member(&ctx.http, user).await?;
    for row in rows {
        let role = RoleId::new(row.get::<i64, _>("role_id") as u64);
        if !member.roles.contains(&role) {
            if let Err(e) = member.add_role(&ctx.http, role).await {
                tracing::warn!("could not give a level reward role: {e}");
            }
        }
    }
    Ok(())
}

//! Raid protection. Two checks, both off until configured (see CLI.md):
//! - Join-rate lockdown: when `raid.join_threshold` members join within `raid.window_secs`, new members are
//!   kicked for `raid.lockdown_mins` minutes, and the mod log gets an alert.
//! - Account age: accounts younger than `raid.min_account_days` days are kicked.
//! Kicks go through the moderation actions, so they get a case and the member gets a DM first.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use poise::serenity_prelude as serenity;
use serenity::{GuildId, Member};

use super::settings;
use crate::moderation::actions;
use crate::{Data, Error};

/// Join times in the current window. The lockdown itself is stored in the database (`raid.lockdown_until`),
/// so botctl and the staff command can lift it.
#[derive(Default)]
pub struct RaidState {
    pub joins: VecDeque<Instant>,
}

const LOCKDOWN_KEY: &str = "raid.lockdown_until";

/// Records a join. Returns true when the join count has reached the threshold.
pub fn record_join(state: &mut RaidState, now: Instant, window: Duration, threshold: usize) -> bool {
    state.joins.push_back(now);
    while let Some(&first) = state.joins.front() {
        if now.duration_since(first) > window {
            state.joins.pop_front();
        } else {
            break;
        }
    }
    threshold > 0 && state.joins.len() >= threshold
}

/// True when the account is younger than `min_days`. Zero turns the check off.
pub fn account_too_new(created_unix: i64, now_unix: i64, min_days: u64) -> bool {
    min_days > 0 && now_unix - created_unix < (min_days as i64) * 86_400
}

/// Unix time (seconds) when the lockdown ends, or 0 when there is none.
async fn lockdown_until(db: &sqlx::SqlitePool, guild: GuildId) -> Result<i64, Error> {
    Ok(settings::get(db, guild, LOCKDOWN_KEY).await?.and_then(|v| v.parse().ok()).unwrap_or(0))
}

async fn set_lockdown_until(db: &sqlx::SqlitePool, guild: GuildId, value: i64) -> anyhow::Result<()> {
    sqlx::query("INSERT OR IGNORE INTO guilds (guild_id) VALUES (?)")
        .bind(guild.get() as i64)
        .execute(db)
        .await?;
    sqlx::query(
        "INSERT INTO guild_settings (guild_id, key, value) VALUES (?, ?, ?)
         ON CONFLICT (guild_id, key) DO UPDATE SET value = excluded.value",
    )
    .bind(guild.get() as i64)
    .bind(LOCKDOWN_KEY)
    .bind(value.to_string())
    .execute(db)
    .await?;
    Ok(())
}

/// Ends a lockdown early. Staff use this from `/lockdown_end` or botctl. Returns true if one was active.
pub async fn lift(http: &serenity::Http, db: &sqlx::SqlitePool, guild: GuildId, by: Option<serenity::UserId>) -> anyhow::Result<bool> {
    let was_active = lockdown_until(db, guild).await.map_err(|e| anyhow::anyhow!("{e}"))? > now_unix();
    set_lockdown_until(db, guild, 0).await?;
    if was_active {
        let who = match by {
            Some(u) => format!("<@{}>", u.get()),
            None => "botctl".to_string(),
        };
        actions::modlog(http, db, guild, &format!("🟢 **Raid lockdown lifted** by {who}. New members can join again.")).await?;
    }
    Ok(was_active)
}

pub async fn on_join(ctx: &serenity::Context, data: &Data, member: &Member) -> Result<(), Error> {
    let guild = member.guild_id;
    if !settings::flag(&data.db, guild, "raid.enabled").await? {
        return Ok(());
    }
    let now = Instant::now();
    let threshold = settings::number(&data.db, guild, "raid.join_threshold", 10).await? as usize;
    let window = Duration::from_secs(settings::number(&data.db, guild, "raid.window_secs", 30).await?);
    let lockdown_secs = settings::number(&data.db, guild, "raid.lockdown_mins", 10).await? * 60;
    let min_days = settings::number(&data.db, guild, "raid.min_account_days", 0).await?;

    let reached = {
        let Ok(mut map) = data.security.raid.lock() else {
            return Ok(());
        };
        record_join(map.entry(guild.get()).or_default(), now, window, threshold)
    };
    let already_locked = lockdown_until(&data.db, guild).await? > now_unix();
    let tripped = reached && !already_locked;
    if tripped {
        set_lockdown_until(&data.db, guild, now_unix() + lockdown_secs as i64).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        actions::modlog(
            &ctx.http,
            &data.db,
            guild,
            &format!(
                "🚨 **Raid protection:** {threshold} joins in {}s. New members will be kicked for {} minutes. Staff can end it with /lockdown_end.",
                window.as_secs(),
                lockdown_secs / 60
            ),
        )
        .await?;
    }

    let too_new = account_too_new(member.user.created_at().unix_timestamp(), now_unix(), min_days);
    if already_locked || tripped {
        kick(ctx, data, member, "Raid lockdown: new members are kicked for a while.").await;
    } else if too_new {
        kick(ctx, data, member, &format!("Account is younger than {min_days} days (raid protection).")).await;
    }
    Ok(())
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

async fn kick(ctx: &serenity::Context, data: &Data, member: &Member, reason: &str) {
    if let Err(e) = actions::kick(&ctx.http, &data.db, member.guild_id, None, member.user.id, reason).await {
        tracing::warn!("raid protection could not kick {}: {e:#}", member.user.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_is_reached_inside_the_window() {
        let mut st = RaidState::default();
        let t0 = Instant::now();
        let w = Duration::from_secs(30);
        assert!(!record_join(&mut st, t0, w, 3));
        assert!(!record_join(&mut st, t0 + Duration::from_secs(1), w, 3));
        assert!(record_join(&mut st, t0 + Duration::from_secs(2), w, 3));
    }

    #[test]
    fn slow_joins_outside_the_window_do_not_reach_the_threshold() {
        let mut st = RaidState::default();
        let t0 = Instant::now();
        let w = Duration::from_secs(30);
        assert!(!record_join(&mut st, t0, w, 3));
        assert!(!record_join(&mut st, t0 + Duration::from_secs(20), w, 3));
        assert!(!record_join(&mut st, t0 + Duration::from_secs(40), w, 3));
    }

    #[test]
    fn account_age_check_respects_zero_and_the_day_count() {
        let now = 1_000_000_000;
        assert!(!account_too_new(now - 10, now, 0), "zero turns the check off");
        assert!(account_too_new(now - 86_400, now, 3));
        assert!(!account_too_new(now - 4 * 86_400, now, 3));
    }
}

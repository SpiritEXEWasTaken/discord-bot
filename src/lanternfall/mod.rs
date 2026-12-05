//! LanternFall game stats: a stub to plug the real game API into later. Off by default.
//!
//! To connect the game: implement `StatsProvider`, return it from `provider()`, and set
//! `botctl config set <guild> lanternfall.enabled true`. Nothing here talks to any network yet.

use std::future::Future;
use std::pin::Pin;

use crate::security::settings;
use crate::{Context, Error};

/// What the game can tell us about a player. Extend this when the API exists.
#[derive(Debug, Clone)]
pub struct PlayerStats {
    pub name: String,
    pub level: u32,
    pub playtime_hours: f32,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The seam for the real integration (stats, leaderboards, account linking).
pub trait StatsProvider: Send + Sync {
    fn stats<'a>(&'a self, player: &'a str) -> BoxFuture<'a, Result<PlayerStats, String>>;
}

/// The connected provider. `None` until the game's API is plugged in.
pub fn provider() -> Option<&'static dyn StatsProvider> {
    None
}

/// What `/lanternfall stats` should do.
#[derive(Debug, PartialEq, Eq)]
pub enum Availability {
    Disabled,
    NotConnected,
    Ready,
}

pub fn availability(enabled: bool, provider_present: bool) -> Availability {
    match (enabled, provider_present) {
        (false, _) => Availability::Disabled,
        (true, false) => Availability::NotConnected,
        (true, true) => Availability::Ready,
    }
}

/// LanternFall game commands (coming later).
#[poise::command(slash_command, guild_only, subcommands("stats"), subcommand_required)]
pub async fn lanternfall(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Shows a player's LanternFall stats.
#[poise::command(slash_command, guild_only)]
pub async fn stats(ctx: Context<'_>, #[description = "Player name"] player: String) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this command in a server.")?;
    let enabled = settings::flag(&ctx.data().db, guild, "lanternfall.enabled").await?;
    let text = match (availability(enabled, provider().is_some()), provider()) {
        (Availability::Ready, Some(p)) => match p.stats(player.trim()).await {
            Ok(s) => format!("**{}**: level {}, {:.1} hours played", s.name, s.level, s.playtime_hours),
            Err(e) => e,
        },
        _ => "LanternFall stats are not available yet. The game isn't out!".to_string(),
    };
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_off_until_enabled_and_connected() {
        assert_eq!(availability(false, true), Availability::Disabled);
        assert_eq!(availability(true, false), Availability::NotConnected);
        assert_eq!(availability(true, true), Availability::Ready);
        assert!(provider().is_none());
    }
}

//! Phase 3: honeypot, verification, AutoMod and logging. Every feature is per-server and off until configured
//! (see CLI.md for the keys).

pub mod automod;
pub mod honeypot;
pub mod logging;
pub mod raid;
pub mod settings;
pub mod verify;
pub mod words;

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

use poise::serenity_prelude as serenity;
use serenity::{FullEvent, GuildId, Interaction, Permissions, RoleId, UserId};

use crate::{Data, Error};

/// In-process state for rate limits and attempt counts. Resets on restart, which is fine for these.
#[derive(Default)]
pub struct State {
    /// Recent (time, content hash) per (guild, user), for flood and duplicate checks.
    pub recent: Mutex<HashMap<(u64, u64), VecDeque<(Instant, u64)>>>,
    /// Recent joins and any active lockdown, per guild (raid protection).
    pub raid: Mutex<HashMap<u64, raid::RaidState>>,
    /// When each member last earned XP, per (guild, user). In memory: it resets on restart.
    pub xp_cooldowns: Mutex<HashMap<(u64, u64), Instant>>,
}

/// Routes gateway events to the security modules.
pub async fn handle(ctx: &serenity::Context, event: &FullEvent, data: &Data) -> Result<(), Error> {
    match event {
        FullEvent::Message { new_message } => {
            if crate::boost::on_message(ctx, data, new_message).await? {
                return Ok(());
            }
            crate::sticky::on_message(ctx, data, new_message).await?;
            if !new_message.author.bot {
                crate::messagestore::store(&data.db, new_message).await?;
                crate::leveling::on_message(ctx, data, new_message).await?;
            }
            if new_message.author.bot {
                return Ok(());
            }
            let Some(guild) = new_message.guild_id else {
                return Ok(());
            };
            if honeypot::check(ctx, data, new_message, guild).await? {
                return Ok(());
            }
            crate::community::reminders::on_message(ctx, data, new_message).await?;
            crate::community::tags::on_message(ctx, data, new_message).await?;
            automod::check(ctx, data, new_message, guild).await?;
        }
        FullEvent::ReactionAdd { add_reaction } => {
            crate::community::starboard::on_reaction(ctx, data, add_reaction).await?;
        }
        FullEvent::ReactionRemove { removed_reaction } => {
            crate::community::starboard::on_reaction(ctx, data, removed_reaction).await?;
        }
        FullEvent::InteractionCreate { interaction: Interaction::Component(click) } => {
            if crate::community::giveaways::on_button(ctx, data, click).await? {
                return Ok(());
            }
            if crate::community::polls::on_button(ctx, data, click).await? {
                return Ok(());
            }
            if crate::moderation::reports::on_button(ctx, data, click).await? {
                return Ok(());
            }
            if crate::tickets::on_button(ctx, data, click).await? {
                return Ok(());
            }
            if crate::rolemenu::on_button(ctx, data, click).await? {
                return Ok(());
            }
            if logging::on_remove_button(ctx, data, click).await? {
                return Ok(());
            }
            verify::on_button(ctx, data, click).await?;
        }
        FullEvent::GuildMemberAddition { new_member } => {
            raid::on_join(ctx, data, new_member).await?;
            verify::on_join(ctx, data, new_member).await?;
            crate::welcome::on_join(ctx, data, new_member).await?;
            logging::member_joined(ctx, data, new_member).await?;
        }
        FullEvent::GuildMemberRemoval { guild_id, user, .. } => {
            logging::member_left(ctx, data, *guild_id, user).await?;
            verify::on_leave(&data.db, *guild_id, user.id).await?;
            crate::welcome::on_leave(ctx, data, *guild_id, user).await?;
        }
        FullEvent::MessageDelete { channel_id, deleted_message_id, guild_id: Some(guild) } => {
            logging::message_deleted(ctx, data, *guild, *channel_id, *deleted_message_id).await?;
        }
        FullEvent::MessageUpdate { old_if_available, new: Some(new), .. } => {
            crate::messagestore::edited(&data.db, new.id, &new.content).await?;
            logging::message_edited(ctx, data, old_if_available.as_ref(), new).await?;
        }
        _ => {}
    }
    Ok(())
}

/// Exempt = has an exempt role, or a moderation permission (admins, moderators, staff).
pub async fn is_exempt(ctx: &serenity::Context, guild: GuildId, user: UserId, exempt_roles: &[RoleId]) -> bool {
    let cached = ctx.cache.member(guild, user).map(|m| (*m).clone());
    let member = match cached {
        Some(m) => m,
        None => match guild.member(&ctx.http, user).await {
            Ok(m) => m,
            Err(_) => return false,
        },
    };
    if member.roles.iter().any(|r| exempt_roles.contains(r)) {
        return true;
    }
    let moderation = Permissions::ADMINISTRATOR
        | Permissions::MANAGE_MESSAGES
        | Permissions::MODERATE_MEMBERS
        | Permissions::KICK_MEMBERS
        | Permissions::BAN_MEMBERS;
    member
        .permissions(&ctx.cache)
        .map(|p| p.intersects(moderation))
        .unwrap_or(false)
}

//! Honeypot: anyone who posts in the honeypot channel is removed (kick by default, or ban/timeout).
//! Exempt roles and moderators are never affected.

use std::time::{SystemTime, UNIX_EPOCH};

use poise::serenity_prelude as serenity;
use serenity::{GuildId, Message, Timestamp};

use super::{is_exempt, logging, settings};
use crate::{Data, Error};

/// Returns true when the message was in the honeypot channel and has been handled.
pub async fn check(ctx: &serenity::Context, data: &Data, msg: &Message, guild: GuildId) -> Result<bool, Error> {
    let Some(channel) = settings::channel(&data.db, guild, "honeypot.channel").await? else {
        return Ok(false);
    };
    if msg.channel_id != channel || !settings::flag(&data.db, guild, "honeypot.enabled").await? {
        return Ok(false);
    }
    let exempt = settings::ids(&data.db, guild, "honeypot.exempt_roles")
        .await?
        .into_iter()
        .map(serenity::RoleId::new)
        .collect::<Vec<_>>();
    if is_exempt(ctx, guild, msg.author.id, &exempt).await {
        return Ok(false);
    }

    // Delete first so the content is gone even if the removal below fails.
    if let Err(e) = msg.delete(&ctx.http).await {
        tracing::warn!("honeypot could not delete a message: {e}");
    }

    let action = settings::get(&data.db, guild, "honeypot.action")
        .await?
        .unwrap_or_else(|| "kick".to_string());
    let reason = "Posted in the honeypot channel";
    let outcome = match action.as_str() {
        "ban" => guild
            .ban_with_reason(&ctx.http, msg.author.id, 1, reason)
            .await
            .map(|_| "banned".to_string()),
        "timeout" => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            match Timestamp::from_unix_timestamp(now + 3600) {
                Ok(until) => match guild.member(&ctx.http, msg.author.id).await {
                    Ok(mut member) => member
                        .disable_communication_until_datetime(&ctx.http, until)
                        .await
                        .map(|_| "timed out for 1 hour".to_string()),
                    Err(e) => Err(e),
                },
                Err(_) => Ok("could not be timed out (bad timestamp)".to_string()),
            }
        }
        _ => guild
            .kick_with_reason(&ctx.http, msg.author.id, reason)
            .await
            .map(|_| "kicked".to_string()),
    };
    let outcome = outcome.unwrap_or_else(|e| format!("not {action}ed ({e})"));

    logging::modlog(
        ctx,
        data,
        guild,
        &format!(
            "🍯 Honeypot: {} (`{}`) posted in <#{}> and was {outcome}.\n```{}```",
            msg.author.name,
            msg.author.id,
            msg.channel_id,
            logging::truncate(&msg.content, 300)
        ),
    )
    .await?;
    Ok(true)
}

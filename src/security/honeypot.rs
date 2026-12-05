//! Honeypot: anyone who posts in the honeypot channel is removed (kick by default, or ban/timeout).
//! Exempt roles and moderators are never affected.

use std::time::{SystemTime, UNIX_EPOCH};

use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateMessage, GuildId, Http, Message, Timestamp, UserId};

use super::{is_exempt, logging, settings};
use crate::{Data, Error};

/// The red warning in the DM. Anyone who posts in the honeypot is probably a hacked account.
pub const WARNING: &str = "WARNING: IF YOU DID NOT SEND THIS, YOU COULD HAVE GOT HACKED! CHANGE YOUR PASSWORD NOW!";

/// Red embed colour for the DM.
const RED: u32 = 0xED4245;

/// The DM title and body for someone removed by the honeypot. The warning line is in a Discord "ansi" code block
/// (shown in red on desktop and web); the embed bar is red everywhere.
pub fn dm_text(server: &str, action: &str) -> (String, String) {
    let done = match action {
        "ban" => "banned",
        "timeout" => "timed out",
        _ => "kicked",
    };
    let next = if action == "kick" || action == "" {
        "**What to do:** change your password, turn on two-factor authentication, and remove any apps you don't recognise (User Settings, then Authorized Apps). After that you can rejoin."
    } else {
        "If you think this is a mistake, please contact the server staff."
    };
    let body = format!(
        "```ansi\n\u{1b}[1;31m{WARNING}\u{1b}[0m\n```\nYou posted in the honeypot channel of **{server}**. That channel is a trap: only hacked accounts and spam bots post there, so they are removed to protect the server.\n\n{next}"
    );
    (format!("🚨 You were {done} from {server}"), body)
}

/// Sends the honeypot DM. Returns whether it arrived (DMs can be closed).
async fn send_warning_dm(http: &Http, user: UserId, server: &str, action: &str) -> bool {
    let (title, body) = dm_text(server, action);
    let embed = CreateEmbed::new().title(title).description(body).colour(RED);
    match user.create_dm_channel(http).await {
        Ok(channel) => channel.send_message(http, CreateMessage::new().embed(embed)).await.is_ok(),
        Err(_) => false,
    }
}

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
    // DM first: once the member is removed the bot can no longer message them.
    let server = match guild.to_partial_guild(&ctx.http).await {
        Ok(g) => g.name,
        Err(_) => "the server".to_string(),
    };
    let dm_sent = send_warning_dm(&ctx.http, msg.author.id, &server, &action).await;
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
            "🍯 Honeypot: {} (`{}`) posted in <#{}> and was {outcome}.{}\n```{}```",
            msg.author.name,
            msg.author.id,
            msg.channel_id,
            if dm_sent { " Warning DM sent." } else { " (Could not send the warning DM.)" },
            logging::truncate(&msg.content, 300)
        ),
    )
    .await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dm_has_the_exact_red_warning() {
        let (title, body) = dm_text("Spirit.EXE", "kick");
        assert!(title.contains("kicked") && title.contains("Spirit.EXE"));
        assert!(body.contains("WARNING: IF YOU DID NOT SEND THIS, YOU COULD HAVE GOT HACKED! CHANGE YOUR PASSWORD NOW!"));
        // red text: an ansi code block with the red colour code
        assert!(body.starts_with("```ansi\n\u{1b}[1;31m"));
        assert!(body.contains("change your password"));
    }

    #[test]
    fn dm_wording_follows_the_action() {
        assert!(dm_text("S", "ban").0.contains("banned"));
        assert!(dm_text("S", "timeout").0.contains("timed out"));
        assert!(dm_text("S", "ban").1.contains("contact the server staff"));
        assert!(dm_text("S", "kick").1.contains("rejoin"));
    }
}

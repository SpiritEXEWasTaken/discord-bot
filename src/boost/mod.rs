//! Server boosts. Discord posts a system message when someone boosts (and when the server reaches a new boost
//! level). The bot sees those and thanks the booster in the channel set with `boost.channel`.
//! Settings: `boost.channel` (required, off if unset), `boost.message` (optional text; `{user}` = the booster,
//! `{count}` = boosts the server has). Discord's own boost message in the system channel is separate: turn it
//! off in Server Settings -> Overview if it shows twice.

use poise::serenity_prelude as serenity;
use serenity::{CreateAllowedMentions, CreateEmbed, CreateMessage, Message, MessageType};

use crate::security::settings;
use crate::{Data, Error};

pub const DEFAULT_TEXT: &str = "💎 Thank you {user} for boosting the server! We now have **{count}** boosts.";

/// Fills in the thank-you text.
pub fn render(template: &str, user_mention: &str, count: u64) -> String {
    template.replace("{user}", user_mention).replace("{count}", &count.to_string())
}

/// True for the system message of a new boost (not the "reached level N" messages that follow it).
pub fn is_boost(kind: MessageType) -> bool {
    kind == MessageType::NitroBoost
}

/// True for the "server reached level N" system messages.
pub fn tier_reached(kind: MessageType) -> Option<u8> {
    match kind {
        MessageType::NitroTier1 => Some(1),
        MessageType::NitroTier2 => Some(2),
        MessageType::NitroTier3 => Some(3),
        _ => None,
    }
}

/// Handles a message event. Returns true if it was a boost system message (nothing else should treat it as chat).
pub async fn on_message(ctx: &serenity::Context, data: &Data, msg: &Message) -> Result<bool, Error> {
    let tier = tier_reached(msg.kind);
    if !is_boost(msg.kind) && tier.is_none() {
        return Ok(false);
    }
    let Some(guild) = msg.guild_id else {
        return Ok(true);
    };
    let Some(channel) = settings::channel(&data.db, guild, "boost.channel").await? else {
        return Ok(true);
    };
    let count = ctx.cache.guild(guild).map(|g| g.premium_subscription_count.unwrap_or(0)).unwrap_or(0);
    let user = format!("<@{}>", msg.author.id.get());
    let builder = if let Some(level) = tier {
        let e = CreateEmbed::new().title(format!("🚀 Server level {level} reached!")).description(format!("Thanks to everyone who boosted. We have **{count}** boosts.")).colour(0xf47fff);
        CreateMessage::new().embed(e)
    } else {
        let template = settings::get(&data.db, guild, "boost.message").await?.unwrap_or_else(|| DEFAULT_TEXT.to_string());
        let e = CreateEmbed::new().description(render(&template, &user, count)).thumbnail(msg.author.face()).colour(0xf47fff);
        CreateMessage::new().embed(e).allowed_mentions(CreateAllowedMentions::new())
    };
    channel.send_message(&ctx.http, builder).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_filled_in() {
        assert_eq!(render("hi {user}, {count} boosts", "<@1>", 3), "hi <@1>, 3 boosts");
        assert!(render(DEFAULT_TEXT, "<@1>", 7).contains("**7**"));
    }

    #[test]
    fn only_boost_messages_count() {
        assert!(is_boost(MessageType::NitroBoost));
        assert!(!is_boost(MessageType::Regular));
        assert_eq!(tier_reached(MessageType::NitroTier2), Some(2));
        assert_eq!(tier_reached(MessageType::Regular), None);
    }
}

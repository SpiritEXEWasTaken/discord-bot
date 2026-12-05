//! Log channels: message edits and deletes, joins and leaves, and the mod log.
//! Posts never ping anyone (allowed mentions are empty). A failed post is logged, not fatal.

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateAllowedMentions, CreateMessage, GuildId, Member, Message, User};
use tracing::warn;

use super::settings;
use crate::{Data, Error};

/// Shortens text for a log line, on a character boundary.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{cut}…")
    }
}

pub async fn post(ctx: &serenity::Context, channel: ChannelId, text: &str) {
    let msg = CreateMessage::new()
        .content(truncate(text, 1900))
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(e) = channel.send_message(&ctx.http, msg).await {
        warn!("could not post to log channel {channel}: {e}");
    }
}

/// Posts to the shared mod log (`modlog.channel`). Does nothing if it isn't set.
pub async fn modlog(ctx: &serenity::Context, data: &Data, guild: GuildId, text: &str) -> Result<(), Error> {
    if let Some(channel) = settings::channel(&data.db, guild, "modlog.channel").await? {
        post(ctx, channel, text).await;
    }
    Ok(())
}

/// Button on deleted-message log entries. Staff press it to remove the entry from the log.
pub const REMOVE_LOG_BUTTON: &str = "logremove";

/// Removes a log entry when a staff member presses its button. Returns false for other buttons.
pub async fn on_remove_button(ctx: &serenity::Context, data: &Data, click: &serenity::ComponentInteraction) -> Result<bool, Error> {
    if click.data.custom_id != REMOVE_LOG_BUTTON {
        return Ok(false);
    }
    if !crate::moderation::reports::is_staff(click.member.as_ref().and_then(|m| m.permissions)) {
        click
            .create_response(
                &ctx.http,
                serenity::CreateInteractionResponse::Message(
                    serenity::CreateInteractionResponseMessage::new().content("Only staff can remove log entries.").ephemeral(true),
                ),
            )
            .await?;
        return Ok(true);
    }
    crate::messagestore::remove_from_log(&data.db, click.message.id).await?;
    click
        .create_response(
            &ctx.http,
            serenity::CreateInteractionResponse::Message(
                serenity::CreateInteractionResponseMessage::new().content("Removed from the log.").ephemeral(true),
            ),
        )
        .await?;
    click.channel_id.delete_message(&ctx.http, click.message.id).await?;
    Ok(true)
}

/// A deleted message: the stored text goes in an embed with a Remove from log button. Messages that were
/// never stored (sent before the bot kept messages) get a short note instead.
/// True if `channel` is one of the configured log channels.
pub fn is_log_channel(channel: ChannelId, logs: &[Option<ChannelId>]) -> bool {
    logs.iter().flatten().any(|c| *c == channel)
}

pub async fn message_deleted(ctx: &serenity::Context, data: &Data, guild: GuildId, channel: ChannelId, id: serenity::MessageId) -> Result<(), Error> {
    if crate::sticky::take_own_delete(id.get()) {
        return Ok(()); // the bot replaced its own sticky message; not worth logging
    }
    // Deleting an entry in a log channel must not create another log entry.
    let mut log_channels = Vec::new();
    for key in ["log.messages", "log.members", "modlog.channel"] {
        log_channels.push(settings::channel(&data.db, guild, key).await?);
    }
    if is_log_channel(channel, &log_channels) {
        return Ok(());
    }
    let stored = crate::messagestore::mark_deleted(&data.db, guild, id).await?;
    let Some(log) = settings::channel(&data.db, guild, "log.messages").await? else {
        return Ok(());
    };
    match stored {
        Some(s) => {
            let text = if s.content.is_empty() { "(no text)".to_string() } else { truncate(&s.content, 1000) };
            let embed = serenity::CreateEmbed::new()
                .title("🗑 Message deleted")
                .colour(0xe74c3c)
                .field("User", format!("{} (<@{}>)", s.author_name, s.author_id), true)
                .field("Channel", format!("<#{}>", s.channel_id), true)
                .field("Message", text, false)
                .footer(serenity::CreateEmbedFooter::new(format!("User ID {} · Message ID {}", s.author_id, id.get())));
            let button = serenity::CreateButton::new(REMOVE_LOG_BUTTON)
                .label("Remove from log")
                .style(serenity::ButtonStyle::Danger);
            let msg = CreateMessage::new()
                .embed(embed)
                .components(vec![serenity::CreateActionRow::Buttons(vec![button])])
                .allowed_mentions(CreateAllowedMentions::new());
            match log.send_message(&ctx.http, msg).await {
                Ok(posted) => crate::messagestore::set_log_message(&data.db, id, posted.id).await?,
                Err(e) => warn!("could not post to the message log: {e}"),
            }
        }
        None => {
            post(ctx, log, &format!("🗑 A message ({}) was deleted in <#{channel}>. Its text wasn't stored.", id.get())).await;
        }
    }
    Ok(())
}

pub async fn message_edited(
    ctx: &serenity::Context,
    data: &Data,
    old: Option<&Message>,
    new: &Message,
) -> Result<(), Error> {
    let Some(guild) = new.guild_id else { return Ok(()) };
    if new.author.bot {
        return Ok(());
    }
    let old_text = old.map(|m| m.content.as_str()).unwrap_or("(not cached)");
    if old_text == new.content {
        return Ok(()); // embed-only updates have the same text
    }
    if let Some(log) = settings::channel(&data.db, guild, "log.messages").await? {
        post(
            ctx,
            log,
            &format!(
                "✏️ Edited in <#{}> by {} (`{}`):\nBefore: ```{}```\nAfter: ```{}```",
                new.channel_id,
                new.author.name,
                new.author.id,
                truncate(old_text, 400),
                truncate(&new.content, 400)
            ),
        )
        .await;
    }
    Ok(())
}

pub async fn member_joined(ctx: &serenity::Context, data: &Data, member: &Member) -> Result<(), Error> {
    if let Some(log) = settings::channel(&data.db, member.guild_id, "log.members").await? {
        post(ctx, log, &format!("➕ {} (`{}`) joined.", member.user.name, member.user.id)).await;
    }
    Ok(())
}

pub async fn member_left(ctx: &serenity::Context, data: &Data, guild: GuildId, user: &User) -> Result<(), Error> {
    if let Some(log) = settings::channel(&data.db, guild, "log.members").await? {
        post(ctx, log, &format!("➖ {} (`{}`) left.", user.name, user.id)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_channels_are_recognised() {
        let logs = [Some(ChannelId::new(1)), None, Some(ChannelId::new(3))];
        assert!(is_log_channel(ChannelId::new(3), &logs));
        assert!(!is_log_channel(ChannelId::new(2), &logs));
        assert!(!is_log_channel(ChannelId::new(1), &[None]));
    }
}

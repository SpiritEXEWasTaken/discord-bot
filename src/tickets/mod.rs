//! Phase 5: tickets. A ticket is a private channel. Members open one with `/ticket open`, or staff open one
//! from a report. Staff roles (`ticket.staff_roles`) can always see a ticket. Settings: `ticket.category` is
//! the category the channels are made in.

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ChannelType, ComponentInteraction, CreateActionRow, CreateButton, CreateChannel,
    CreateEmbed, CreateInteractionResponse, CreateInteractionResponseFollowup, CreateMessage, GuildId, Http, Message,
    Permissions, PermissionOverwrite, PermissionOverwriteType, RoleId, UserId,
};
use sqlx::{Row, SqlitePool};

use crate::moderation::actions;
use crate::security::settings;

/// Button on the ticket panel. Clicking it opens a ticket for the member.
pub const PANEL_BUTTON: &str = "ticket:open";

/// Posts the "Open a ticket" panel in a channel.
pub async fn post_panel(http: &Http, channel: ChannelId) -> serenity::Result<Message> {
    let embed = CreateEmbed::new()
        .title("🎫 Need help?")
        .description("Click **Open a ticket** below. A private channel opens with you and the staff, and only you and staff can see it.")
        .colour(0x3498db);
    let button = CreateButton::new(PANEL_BUTTON).label("Open a ticket").emoji('🎫').style(ButtonStyle::Primary);
    channel
        .send_message(http, CreateMessage::new().embed(embed).components(vec![CreateActionRow::Buttons(vec![button])]))
        .await
}

/// Handles the panel button. Returns false for any other button.
pub async fn on_button(ctx: &serenity::Context, data: &crate::Data, click: &ComponentInteraction) -> Result<bool, crate::Error> {
    if click.data.custom_id != PANEL_BUTTON {
        return Ok(false);
    }
    let Some(guild) = click.guild_id else {
        return Ok(true);
    };
    click.create_response(&ctx.http, CreateInteractionResponse::Acknowledge).await?;
    let text = match open(&ctx.http, &data.db, guild, click.user.id, "Support request", "Tell us what you need help with.", None).await {
        Ok(channel) => format!("Your ticket is ready: <#{}>", channel.get()),
        Err(e) => format!("Could not open a ticket: {e:#}"),
    };
    click
        .create_followup(&ctx.http, CreateInteractionResponseFollowup::new().content(text).ephemeral(true))
        .await?;
    Ok(true)
}

/// The channel name for a ticket number, like `ticket-0007`.
pub fn channel_name(id: i64) -> String {
    format!("ticket-{id:04}")
}

/// Who can do what in a ticket channel: everyone is blocked, the opener and staff can read and post.
fn overwrites(guild: GuildId, opener: UserId, staff: &[u64]) -> Vec<PermissionOverwrite> {
    let chat = Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES | Permissions::READ_MESSAGE_HISTORY | Permissions::ATTACH_FILES;
    let mut list = vec![
        PermissionOverwrite { allow: Permissions::empty(), deny: Permissions::VIEW_CHANNEL, kind: PermissionOverwriteType::Role(RoleId::new(guild.get())) },
        PermissionOverwrite { allow: chat, deny: Permissions::empty(), kind: PermissionOverwriteType::Member(opener) },
    ];
    for role in staff {
        list.push(PermissionOverwrite {
            allow: chat | Permissions::MANAGE_MESSAGES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Role(RoleId::new(*role)),
        });
    }
    list
}

/// Opens a ticket channel. `intro` is shown at the top (for example the report details).
pub async fn open(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    opener: UserId,
    subject: &str,
    intro: &str,
    report_id: Option<i64>,
) -> anyhow::Result<ChannelId> {
    let category = settings::channel(db, guild, "ticket.category")
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .ok_or_else(|| anyhow::anyhow!("tickets are not set up yet (ticket.category)"))?;
    let staff = settings::ids(db, guild, "ticket.staff_roles").await.map_err(|e| anyhow::anyhow!("{e}"))?;

    sqlx::query("INSERT OR IGNORE INTO guilds (guild_id) VALUES (?)")
        .bind(guild.get() as i64)
        .execute(db)
        .await?;
    let id = sqlx::query("INSERT INTO tickets (guild_id, opener_id, subject, report_id) VALUES (?, ?, ?, ?)")
        .bind(guild.get() as i64)
        .bind(opener.get() as i64)
        .bind(subject)
        .bind(report_id)
        .execute(db)
        .await?
        .last_insert_rowid();

    let channel = guild
        .create_channel(
            http,
            CreateChannel::new(channel_name(id))
                .kind(ChannelType::Text)
                .category(category)
                .permissions(overwrites(guild, opener, &staff)),
        )
        .await?;
    sqlx::query("UPDATE tickets SET channel_id = ? WHERE id = ?")
        .bind(channel.id.get() as i64)
        .bind(id)
        .execute(db)
        .await?;

    let embed = CreateEmbed::new()
        .title(format!("Ticket #{id}: {subject}"))
        .description(format!("Opened by <@{}>.\n\n{intro}\n\nUse `/ticket close` when it's done.", opener.get()))
        .colour(0x3498db);
    channel.send_message(http, CreateMessage::new().embed(embed)).await?;
    actions::modlog(http, db, guild, &format!("🎫 Ticket #{id} opened by <@{}>: {subject}", opener.get())).await?;
    Ok(channel.id)
}

/// The opener and status of the ticket made in this channel, if it is a ticket.
pub async fn find(db: &SqlitePool, channel: ChannelId) -> Result<Option<(u64, String, i64)>, sqlx::Error> {
    let row = sqlx::query("SELECT opener_id, status, id FROM tickets WHERE channel_id = ?")
        .bind(channel.get() as i64)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| (r.get::<i64, _>("opener_id") as u64, r.get("status"), r.get("id"))))
}

/// Closes a ticket: the opener loses access, the channel is renamed, and staff can still read it.
pub async fn close(http: &Http, db: &SqlitePool, guild: GuildId, channel: ChannelId, by: UserId, reason: Option<&str>) -> anyhow::Result<bool> {
    let Some((opener, status, id)) = find(db, channel).await? else {
        return Ok(false);
    };
    if status != "open" {
        return Ok(false);
    }
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    sqlx::query("UPDATE tickets SET status = 'closed', closed_at = datetime('now'), close_reason = ? WHERE id = ?")
        .bind(reason)
        .bind(id)
        .execute(db)
        .await?;
    channel.edit(http, serenity::EditChannel::new().name(format!("closed-{}", channel_name(id)))).await?;
    channel
        .create_permission(
            http,
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::VIEW_CHANNEL,
                kind: PermissionOverwriteType::Member(UserId::new(opener)),
            },
        )
        .await?;
    let why = reason.map(|r| format!("\nReason: {r}")).unwrap_or_default();
    channel.say(http, format!("Ticket closed by <@{}>. Staff can still read it.{why}", by.get())).await?;
    actions::modlog(http, db, guild, &format!("🎫 Ticket #{id} closed by <@{}>.{why}", by.get())).await?;
    Ok(true)
}

/// Deletes a ticket channel for good. Staff only (the command checks that).
pub async fn delete(http: &Http, db: &SqlitePool, guild: GuildId, channel: ChannelId, by: UserId) -> anyhow::Result<bool> {
    let Some((_, _, id)) = find(db, channel).await? else {
        return Ok(false);
    };
    sqlx::query("UPDATE tickets SET status = 'deleted', closed_at = datetime('now') WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    actions::modlog(http, db, guild, &format!("🗑️ Ticket #{id} deleted by <@{}>.", by.get())).await?;
    channel.delete(http).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_channel_names_are_padded() {
        assert_eq!(channel_name(7), "ticket-0007");
        assert_eq!(channel_name(1234), "ticket-1234");
    }
}

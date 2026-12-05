//! Reports: `/report` and the Report Message menu post to the private staff channel (`report.channel`) with
//! buttons. Staff act from the buttons. Each button runs the same moderation action a slash command would,
//! with the clicking moderator as the actor, so the rank check still applies.

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ComponentInteraction, CreateActionRow, CreateAllowedMentions, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateMessage, EditInteractionResponse, GuildId,
    Http, MessageId, Permissions, UserId,
};
use sqlx::{Row, SqlitePool};

use super::actions;
use crate::security::settings;
use crate::{Data, Error};

pub const PREFIX: &str = "report:";
/// Timeout applied by the Timeout button, in seconds.
const BUTTON_TIMEOUT_SECS: u64 = 3600;

/// The permissions that make someone staff for report purposes (same set AutoMod and the honeypot exempt).
pub fn is_staff(perms: Option<Permissions>) -> bool {
    let staff = Permissions::ADMINISTRATOR
        | Permissions::MANAGE_MESSAGES
        | Permissions::MODERATE_MEMBERS
        | Permissions::KICK_MEMBERS
        | Permissions::BAN_MEMBERS;
    perms.map(|p| p.intersects(staff)).unwrap_or(false)
}

/// Stores a report and posts it to the staff channel. Returns the report number.
pub async fn file(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    reporter: UserId,
    target: UserId,
    message: Option<(ChannelId, MessageId, String)>,
    reason: &str,
) -> anyhow::Result<i64> {
    let Some(staff_channel) = settings::channel(db, guild, "report.channel").await.map_err(|e| anyhow::anyhow!("{e}"))? else {
        anyhow::bail!("the reports channel is not set up (report.channel)");
    };
    let (channel_id, message_id) = match &message {
        Some((c, m, _)) => (Some(c.get() as i64), Some(m.get() as i64)),
        None => (None, None),
    };
    sqlx::query("INSERT OR IGNORE INTO guilds (guild_id) VALUES (?)")
        .bind(guild.get() as i64)
        .execute(db)
        .await?;
    let id = sqlx::query(
        "INSERT INTO reports (guild_id, reporter_id, target_user_id, channel_id, message_id, reason)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(guild.get() as i64)
    .bind(reporter.get() as i64)
    .bind(target.get() as i64)
    .bind(channel_id)
    .bind(message_id)
    .bind(reason)
    .execute(db)
    .await?
    .last_insert_rowid();

    let mut body = format!("**Reported user:** <@{}>\n**Reported by:** <@{}>\n**Reason:** {reason}", target.get(), reporter.get());
    if let Some((c, m, content)) = &message {
        body.push_str(&format!("\n**Message:** https://discord.com/channels/{}/{}/{}", guild.get(), c.get(), m.get()));
        if !content.is_empty() {
            body.push_str(&format!("\n```{}```", crate::security::logging::truncate(content, 500)));
        }
    }
    let embed = CreateEmbed::new()
        .title(format!("Report #{id} (open)"))
        .description(body)
        .colour(0xe67e22);
    let buttons = vec![
        CreateButton::new(format!("{PREFIX}{id}:dismiss")).label("Dismiss").style(ButtonStyle::Secondary),
        CreateButton::new(format!("{PREFIX}{id}:warn")).label("Warn").style(ButtonStyle::Primary),
        CreateButton::new(format!("{PREFIX}{id}:timeout")).label("Timeout").style(ButtonStyle::Primary),
        CreateButton::new(format!("{PREFIX}{id}:ban")).label("Ban").style(ButtonStyle::Danger),
        CreateButton::new(format!("{PREFIX}{id}:ticket")).label("Open Ticket").style(ButtonStyle::Success),
    ];
    let posted = staff_channel
        .send_message(
            http,
            CreateMessage::new()
                .embed(embed)
                .components(vec![CreateActionRow::Buttons(buttons)])
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;
    sqlx::query("UPDATE reports SET staff_message_id = ? WHERE id = ?")
        .bind(posted.id.get() as i64)
        .bind(id)
        .execute(db)
        .await?;
    Ok(id)
}

/// Handles a click on a report button. Returns false if the button isn't a report button.
pub async fn on_button(ctx: &serenity::Context, data: &Data, click: &ComponentInteraction) -> Result<bool, Error> {
    let Some(rest) = click.data.custom_id.strip_prefix(PREFIX) else {
        return Ok(false);
    };
    let mut parts = rest.splitn(2, ':');
    let id: i64 = parts.next().unwrap_or("").parse().unwrap_or(0);
    let action = parts.next().unwrap_or("");
    let Some(guild) = click.guild_id else {
        return Ok(true);
    };

    // Acknowledge first: the actions below can take longer than Discord's 3-second limit.
    click.create_response(&ctx.http, CreateInteractionResponse::Acknowledge).await?;

    if !is_staff(click.member.as_ref().and_then(|m| m.permissions)) {
        followup(ctx, click, "Only staff can act on reports.").await;
        return Ok(true);
    }
    let row = sqlx::query("SELECT target_user_id, reason, status FROM reports WHERE id = ? AND guild_id = ?")
        .bind(id)
        .bind(guild.get() as i64)
        .fetch_optional(&data.db)
        .await?;
    let Some(row) = row else {
        followup(ctx, click, "That report no longer exists.").await;
        return Ok(true);
    };
    let status: String = row.get("status");
    if status != "open" {
        followup(ctx, click, &format!("This report is already {status}.")).await;
        return Ok(true);
    }
    let target = UserId::new(row.get::<i64, _>("target_user_id") as u64);
    let report_reason: String = row.get("reason");
    let reason = format!("Report #{id}: {report_reason}");
    let actor = click.user.id;
    let http = &ctx.http;
    if action == "ticket" {
        let intro = format!("**Reported user:** <@{}>\n**Reason:** {report_reason}", target.get());
        let text = match crate::tickets::open(http, &data.db, guild, actor, &format!("Report #{id}"), &intro, Some(id)).await {
            Ok(channel) => format!("Ticket opened: <#{}>", channel.get()),
            Err(e) => format!("Could not open a ticket: {e:#}"),
        };
        followup(ctx, click, &text).await;
        return Ok(true);
    }
    let outcome = match action {
        "dismiss" => Ok(("dismissed", "Dismissed.".to_string())),
        "warn" => actions::warn(http, &data.db, guild, Some(actor), target, &reason)
            .await
            .map(|o| ("warned", o.text)),
        "timeout" => actions::timeout(http, &data.db, guild, Some(actor), target, BUTTON_TIMEOUT_SECS, &reason)
            .await
            .map(|o| ("timed_out", o.text)),
        "ban" => actions::ban(http, &data.db, guild, Some(actor), target, &reason)
            .await
            .map(|o| ("banned", o.text)),
        _ => Err(anyhow::anyhow!("unknown button")),
    };
    match outcome {
        Ok((new_status, text)) => {
            sqlx::query("UPDATE reports SET status = ? WHERE id = ?")
                .bind(new_status)
                .bind(id)
                .execute(&data.db)
                .await?;
            let embed = CreateEmbed::new()
                .title(format!("Report #{id} ({new_status})"))
                .description(format!("{text}\nHandled by <@{}>.", actor.get()))
                .colour(0x95a5a6);
            click
                .edit_response(http, EditInteractionResponse::new().embed(embed).components(vec![]))
                .await?;
        }
        Err(e) => followup(ctx, click, &format!("Could not do that: {e}")).await,
    }
    Ok(true)
}

async fn followup(ctx: &serenity::Context, click: &ComponentInteraction, text: &str) {
    let msg = CreateInteractionResponseFollowup::new().content(text).ephemeral(true);
    if let Err(e) = click.create_followup(&ctx.http, msg).await {
        tracing::warn!("could not send a report reply: {e}");
    }
}

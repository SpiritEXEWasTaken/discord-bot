//! `/ticket` commands. Members open and close their own tickets. Staff (the `ticket.staff_roles` roles) can
//! also delete a ticket.

use crate::moderation::rules;
use crate::security::settings;
use crate::tickets;
use crate::{Context, Error};

async fn say(ctx: Context<'_>, text: impl Into<String>) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true)).await?;
    Ok(())
}

/// True when the caller has one of the staff roles for tickets.
async fn is_ticket_staff(ctx: Context<'_>) -> Result<bool, Error> {
    let Some(guild) = ctx.guild_id() else {
        return Ok(false);
    };
    let staff = settings::ids(&ctx.data().db, guild, "ticket.staff_roles").await?;
    let member = ctx.author_member().await;
    Ok(member.map(|m| m.roles.iter().any(|r| staff.contains(&r.get()))).unwrap_or(false))
}

/// Tickets: open one, close one, or (staff) delete one.
#[poise::command(slash_command, guild_only, subcommands("ticket_open", "ticket_close", "ticket_delete"), subcommand_required)]
pub async fn ticket(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Opens a private ticket channel for you and the staff.
#[poise::command(slash_command, guild_only, rename = "open")]
pub async fn ticket_open(ctx: Context<'_>, #[description = "What do you need help with?"] subject: String) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this in a server.")?;
    let subject = match rules::clean_reason(&subject) {
        Ok(s) => s,
        Err(e) => return say(ctx, e).await,
    };
    let intro = format!("Subject: {subject}");
    match tickets::open(&ctx.serenity_context().http, &ctx.data().db, guild, ctx.author().id, &subject, &intro, None).await {
        Ok(channel) => say(ctx, format!("Ticket opened: <#{}>", channel.get())).await,
        Err(e) => say(ctx, format!("{e:#}")).await,
    }
}

/// Closes the ticket you're in. The opener loses access; staff can still read it.
#[poise::command(slash_command, guild_only, rename = "close")]
pub async fn ticket_close(ctx: Context<'_>, #[description = "Why it's closing (optional)"] reason: Option<String>) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this in a server.")?;
    let Some((opener, _, _)) = tickets::find(&ctx.data().db, ctx.channel_id()).await? else {
        return say(ctx, "This isn't a ticket channel.").await;
    };
    if opener != ctx.author().id.get() && !is_ticket_staff(ctx).await? {
        return say(ctx, "Only the person who opened this ticket or staff can close it.").await;
    }
    match tickets::close(&ctx.serenity_context().http, &ctx.data().db, guild, ctx.channel_id(), ctx.author().id, reason.as_deref()).await {
        Ok(true) => say(ctx, "Ticket closed.").await,
        Ok(false) => say(ctx, "This ticket is already closed.").await,
        Err(e) => say(ctx, format!("{e:#}")).await,
    }
}

/// Deletes this ticket channel for good. Staff only.
#[poise::command(slash_command, guild_only, rename = "delete")]
pub async fn ticket_delete(ctx: Context<'_>, #[description = "Type true to confirm"] confirm: bool) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this in a server.")?;
    if !is_ticket_staff(ctx).await? {
        return say(ctx, "Only staff can delete tickets.").await;
    }
    if !confirm {
        return say(ctx, "Deleting is permanent. Run it again with confirm set to true.").await;
    }
    match tickets::find(&ctx.data().db, ctx.channel_id()).await? {
        None => say(ctx, "This isn't a ticket channel.").await,
        Some(_) => {
            // Reply first: the channel is gone once delete runs.
            say(ctx, "Deleting this ticket.").await?;
            tickets::delete(&ctx.serenity_context().http, &ctx.data().db, guild, ctx.channel_id(), ctx.author().id).await?;
            Ok(())
        }
    }
}

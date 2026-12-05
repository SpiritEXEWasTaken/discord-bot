//! Moderation slash commands. Each one parses its input, then calls the shared action in `moderation::actions`.
//! Replies are ephemeral (only the moderator sees them). The mod log gets the public record.

use poise::serenity_prelude as serenity;
use serenity::{GuildId, UserId};

use crate::moderation::{actions, cases, reports, rules};
use crate::{Context, Error};

fn guild_of(ctx: Context<'_>) -> Result<GuildId, Error> {
    ctx.guild_id().ok_or_else(|| "Use this command in a server.".into())
}

async fn say(ctx: Context<'_>, text: impl Into<String>) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true)).await?;
    Ok(())
}

/// Shows an error to the moderator instead of failing the command.
fn show<T>(result: anyhow::Result<T>) -> Result<Result<T, String>, Error> {
    Ok(result.map_err(|e| format!("{e:#}")))
}

fn parse_secs(text: &str) -> Result<u64, String> {
    rules::parse_duration(text)
}

/// Gives a moderator a warning (recorded as a case, and sent to the member by DM).
#[poise::command(slash_command, guild_only, required_permissions = "KICK_MEMBERS")]
pub async fn warn(ctx: Context<'_>, #[description = "Member"] user: serenity::User, #[description = "Reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let result = actions::warn(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Times a member out for a while (for example 10m, 2h, 3d).
#[poise::command(slash_command, guild_only, required_permissions = "MODERATE_MEMBERS")]
pub async fn timeout(
    ctx: Context<'_>,
    #[description = "Member"] user: serenity::User,
    #[description = "Length, like 10m, 2h or 3d"] duration: String,
    #[description = "Reason"] reason: String,
) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let (secs, reason) = match (parse_secs(&duration), rules::clean_reason(&reason)) {
        (Ok(s), Ok(r)) => (s, r),
        (Err(e), _) | (_, Err(e)) => return say(ctx, e).await,
    };
    let result = actions::timeout(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, secs, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Kicks a member (they can rejoin).
#[poise::command(slash_command, guild_only, required_permissions = "KICK_MEMBERS")]
pub async fn kick(ctx: Context<'_>, #[description = "Member"] user: serenity::User, #[description = "Reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let result = actions::kick(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Bans a member.
#[poise::command(slash_command, guild_only, required_permissions = "BAN_MEMBERS")]
pub async fn ban(ctx: Context<'_>, #[description = "Member"] user: serenity::User, #[description = "Reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let result = actions::ban(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Bans a member for a set time, then unbans them automatically.
#[poise::command(slash_command, guild_only, required_permissions = "BAN_MEMBERS")]
pub async fn tempban(
    ctx: Context<'_>,
    #[description = "Member"] user: serenity::User,
    #[description = "Length, like 1d or 7d"] duration: String,
    #[description = "Reason"] reason: String,
) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let (secs, reason) = match (parse_secs(&duration), rules::clean_reason(&reason)) {
        (Ok(s), Ok(r)) => (s, r),
        (Err(e), _) | (_, Err(e)) => return say(ctx, e).await,
    };
    let result = actions::tempban(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, secs, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Removes a ban. Takes a user ID, since the user isn't in the server.
#[poise::command(slash_command, guild_only, required_permissions = "BAN_MEMBERS")]
pub async fn unban(ctx: Context<'_>, #[description = "User ID"] user_id: String, #[description = "Reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let (id, reason) = match (rules::parse_user_id(&user_id), rules::clean_reason(&reason)) {
        (Ok(i), Ok(r)) => (i, r),
        (Err(e), _) | (_, Err(e)) => return say(ctx, e).await,
    };
    let result = actions::unban(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), UserId::new(id), &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Bans and unbans a member to clear their recent messages (7 days), so they can rejoin.
#[poise::command(slash_command, guild_only, required_permissions = "BAN_MEMBERS")]
pub async fn softban(ctx: Context<'_>, #[description = "Member"] user: serenity::User, #[description = "Reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let result = actions::softban(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Deletes recent messages here. Filters: a user, text, or bots. Scans up to 100.
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_MESSAGES")]
pub async fn purge(
    ctx: Context<'_>,
    #[description = "How many recent messages to scan (1-100)"]
    #[min = 1]
    #[max = 100]
    count: u16,
    #[description = "Only this member's messages"] user: Option<serenity::User>,
    #[description = "Only messages containing this text"] contains: Option<String>,
    #[description = "Only messages from bots"] bots_only: Option<bool>,
    #[description = "Reason for the log"] reason: Option<String>,
) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let filter = rules::PurgeFilter {
        user: user.map(|u| u.id.get()),
        contains: contains.filter(|c| !c.is_empty()).map(|c| c.to_lowercase()),
        bots_only: bots_only.unwrap_or(false),
    };
    let reason = match rules::clean_reason(reason.as_deref().unwrap_or("Purged from /purge")) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let channel = ctx.channel_id();
    let result = actions::purge(
        &ctx.serenity_context().http,
        &ctx.data().db,
        guild,
        Some(ctx.author().id),
        channel,
        count as usize,
        &filter,
        false,
        &reason,
    )
    .await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// How far back `/clear` deletes.
#[derive(Debug, poise::ChoiceParameter)]
pub enum ClearWindow {
    #[name = "Last hour"]
    Hour,
    #[name = "Last 24 hours"]
    Day,
    #[name = "Last 7 days"]
    Week,
    #[name = "Last 30 days"]
    Month,
    #[name = "Everything in this channel"]
    All,
}

impl ClearWindow {
    fn text(&self) -> &'static str {
        match self {
            ClearWindow::Hour => "1h",
            ClearWindow::Day => "24h",
            ClearWindow::Week => "7d",
            ClearWindow::Month => "30d",
            ClearWindow::All => "all",
        }
    }
}

/// Admins only: deletes all messages in this channel within a timeframe. Pinned messages are kept.
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR", default_member_permissions = "ADMINISTRATOR")]
pub async fn clear(ctx: Context<'_>, #[description = "How far back to delete"] timeframe: ClearWindow) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let window = match rules::parse_clear_window(timeframe.text()) {
        Ok(w) => w,
        Err(e) => return say(ctx, e).await,
    };
    ctx.defer_ephemeral().await?;
    let reason = format!("/clear ({})", timeframe.text());
    let result = actions::clear(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), ctx.channel_id(), window, false, &reason).await;
    match show(result)? {
        Ok(r) => say(ctx, format!("Deleted {} messages ({} pinned kept, {} failed).", r.deleted, r.pinned_kept, r.failed)).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Sets slow mode on this channel (0 turns it off, up to 21600 seconds).
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_CHANNELS")]
pub async fn slowmode(ctx: Context<'_>, #[description = "Seconds between messages (0 = off)"] seconds: u16) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let result = actions::slowmode(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), ctx.channel_id(), seconds).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Stops everyone (without a role override) from sending messages in this channel.
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_CHANNELS")]
pub async fn lock(ctx: Context<'_>) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let result = actions::set_locked(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), ctx.channel_id(), true).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Lets everyone send messages in this channel again.
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_CHANNELS")]
pub async fn unlock(ctx: Context<'_>) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let result = actions::set_locked(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), ctx.channel_id(), false).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Changes a member's server nickname. Leave the nickname empty to reset it.
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_NICKNAMES")]
pub async fn nick(
    ctx: Context<'_>,
    #[description = "Member"] user: serenity::User,
    #[description = "New nickname (empty to reset)"] nickname: Option<String>,
    #[description = "Reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(reason.as_deref().unwrap_or("Nickname changed by a moderator")) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let nick = nickname.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let result = actions::nickname(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id), user.id, nick, &reason).await;
    match show(result)? {
        Ok(o) => say(ctx, o.text).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Views and edits moderation cases.
#[poise::command(slash_command, guild_only, subcommands("case_view", "case_reason"), subcommand_required, required_permissions = "KICK_MEMBERS")]
pub async fn case(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Shows one case by its number.
#[poise::command(slash_command, guild_only, rename = "view")]
pub async fn case_view(ctx: Context<'_>, #[description = "Case number"] number: i64) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    match cases::get(&ctx.data().db, guild.get(), number).await? {
        Some(c) => say(ctx, format_case(&c)).await,
        None => say(ctx, format!("No case {number} in this server.")).await,
    }
}

/// Replaces the reason on a case. The old reason is kept in the history.
#[poise::command(slash_command, guild_only, rename = "reason")]
pub async fn case_reason(ctx: Context<'_>, #[description = "Case number"] number: i64, #[description = "New reason"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    if cases::edit_reason(&ctx.data().db, guild.get(), number, ctx.author().id.get(), &reason).await? {
        say(ctx, format!("Case {number} reason updated (the old one is kept in the history).")).await
    } else {
        say(ctx, format!("No case {number} in this server.")).await
    }
}

/// Ends a raid lockdown early. Use it when a raid is over, or when the lockdown was a false alarm.
#[poise::command(slash_command, guild_only, rename = "lockdown_end", required_permissions = "KICK_MEMBERS")]
pub async fn lockdown_end(ctx: Context<'_>) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let result = crate::security::raid::lift(&ctx.serenity_context().http, &ctx.data().db, guild, Some(ctx.author().id)).await;
    match result {
        Ok(true) => say(ctx, "Raid lockdown lifted. New members can join again.").await,
        Ok(false) => say(ctx, "No raid lockdown is active.").await,
        Err(e) => say(ctx, format!("{e:#}")).await,
    }
}

/// Lists every case for one member, newest first.
#[poise::command(slash_command, guild_only, required_permissions = "KICK_MEMBERS")]
pub async fn history(ctx: Context<'_>, #[description = "Member"] user: serenity::User) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let list = cases::history(&ctx.data().db, guild.get(), user.id.get(), 20).await?;
    if list.is_empty() {
        return say(ctx, format!("<@{}> has no cases.", user.id.get())).await;
    }
    let lines: Vec<String> = list
        .iter()
        .map(|c| format!("#{} · {} · {} · {}", c.case_no, c.kind, c.created_at, rules_short(&c.reason)))
        .collect();
    say(ctx, format!("Cases for <@{}>:\n{}", user.id.get(), lines.join("\n"))).await
}

/// Reports a member to the staff channel.
#[poise::command(slash_command, guild_only)]
pub async fn report(ctx: Context<'_>, #[description = "Member"] user: serenity::User, #[description = "What happened"] reason: String) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let reason = match rules::clean_reason(&reason) {
        Ok(r) => r,
        Err(e) => return say(ctx, e).await,
    };
    let result = reports::file(&ctx.serenity_context().http, &ctx.data().db, guild, ctx.author().id, user.id, None, &reason).await;
    match show(result)? {
        Ok(id) => say(ctx, format!("Report #{id} sent to staff. Thank you.")).await,
        Err(e) => say(ctx, e).await,
    }
}

/// Right-click a message and choose Report Message.
#[poise::command(context_menu_command = "Report Message", guild_only)]
pub async fn report_message(ctx: Context<'_>, message: serenity::Message) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let result = reports::file(
        &ctx.serenity_context().http,
        &ctx.data().db,
        guild,
        ctx.author().id,
        message.author.id,
        Some((message.channel_id, message.id, message.content.clone())),
        "Reported message",
    )
    .await;
    match show(result)? {
        Ok(id) => say(ctx, format!("Report #{id} sent to staff. Thank you.")).await,
        Err(e) => say(ctx, e).await,
    }
}

fn rules_short(text: &str) -> String {
    crate::security::logging::truncate(text, 80)
}

fn format_case(c: &cases::Case) -> String {
    format!(
        "**Case {}** · {}\nTarget: <@{}>\nBy: {}\nCreated: {}\nExpires: {}\nActive: {}\nReason: {}",
        c.case_no,
        c.kind,
        c.target_id,
        if c.moderator_id == 0 { "botctl or automatic".to_string() } else { format!("<@{}>", c.moderator_id) },
        c.created_at,
        c.expires_at.as_deref().unwrap_or("never"),
        if c.active { "yes" } else { "no" },
        c.reason
    )
}

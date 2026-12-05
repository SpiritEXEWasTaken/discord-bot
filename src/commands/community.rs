//! Phase 8 slash commands: giveaways, polls, reminders, AFK, tags, auto-responses, announcements and info.

use poise::serenity_prelude as serenity;
use serenity::CreateEmbed;
use sqlx::Row;

use crate::community::rules::{self, clean_key, clean_text, now, shorten, ts};
use crate::community::{giveaways, polls};
use crate::moderation::rules as mod_rules;
use crate::{Context, Error};

async fn say(ctx: Context<'_>, text: impl Into<String>) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true)).await?;
    Ok(())
}

fn guild_of(ctx: Context<'_>) -> Result<serenity::GuildId, Error> {
    ctx.guild_id().ok_or_else(|| "Use this command in a server.".into())
}

/// Parses a duration like `10m`, `2h`, `3d` and checks the limits.
fn duration(text: &str, min: u64, max: u64) -> Result<u64, String> {
    let s = mod_rules::parse_duration(text)?;
    if s < min || s > max {
        return Err(format!("the time must be between {} seconds and {} days", min, max / 86_400));
    }
    Ok(s)
}

// ---------- giveaways ----------

/// Giveaways: start, end, reroll, list.
#[poise::command(slash_command, guild_only, subcommands("giveaway_start", "giveaway_end", "giveaway_reroll", "giveaway_list"), subcommand_required)]
pub async fn giveaway(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Starts a giveaway in this channel.
#[poise::command(slash_command, guild_only, rename = "start", required_permissions = "MANAGE_GUILD")]
pub async fn giveaway_start(
    ctx: Context<'_>,
    #[description = "What is being given away"] prize: String,
    #[description = "How long, like 30m, 2h, 7d"] time: String,
    #[description = "Number of winners (1-20)"]
    #[min = 1]
    #[max = 20]
    winners: u8,
    #[description = "Role needed to enter (optional)"] required_role: Option<serenity::Role>,
) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let secs = match duration(&time, 10, 30 * 86_400) {
        Ok(s) => s,
        Err(e) => return say(ctx, e).await,
    };
    let prize = shorten(prize.trim(), 200);
    // Giveaways go in the giveaway channel (`giveaway.channel`) and ping the giveaway role (`giveaway.ping_role`), if set.
    let db = &ctx.data().db;
    let channel = crate::security::settings::channel(db, guild, "giveaway.channel").await?.unwrap_or(ctx.channel_id());
    let ping = crate::security::settings::role(db, guild, "giveaway.ping_role").await?;
    let id = giveaways::start(&ctx.serenity_context().http, db, guild, channel, ctx.author().id, &prize, secs, winners, required_role.map(|r| r.id), ping).await?;
    say(ctx, format!("Giveaway #{id} started in <#{}>.", channel.get())).await
}

/// Ends a giveaway now and picks the winners.
#[poise::command(slash_command, guild_only, rename = "end", required_permissions = "MANAGE_GUILD")]
pub async fn giveaway_end(ctx: Context<'_>, #[description = "Giveaway number"] number: i64) -> Result<(), Error> {
    let r = giveaways::finish(&ctx.serenity_context().http, &ctx.data().db, guild_of(ctx)?, number, false).await;
    say(ctx, r.map(|w| format!("Ended. {} winner(s) picked.", w.len())).unwrap_or_else(|e| format!("{e:#}"))).await
}

/// Picks new winners for an ended giveaway.
#[poise::command(slash_command, guild_only, rename = "reroll", required_permissions = "MANAGE_GUILD")]
pub async fn giveaway_reroll(ctx: Context<'_>, #[description = "Giveaway number"] number: i64) -> Result<(), Error> {
    let r = giveaways::finish(&ctx.serenity_context().http, &ctx.data().db, guild_of(ctx)?, number, true).await;
    say(ctx, r.map(|w| format!("Rerolled. {} winner(s) picked.", w.len())).unwrap_or_else(|e| format!("{e:#}"))).await
}

/// Lists running giveaways.
#[poise::command(slash_command, guild_only, rename = "list", required_permissions = "MANAGE_GUILD")]
pub async fn giveaway_list(ctx: Context<'_>) -> Result<(), Error> {
    let lines = giveaways::list(&ctx.data().db, guild_of(ctx)?).await?;
    say(ctx, if lines.is_empty() { "No running giveaways.".to_string() } else { lines.join("\n") }).await
}

// ---------- polls ----------

/// Polls: start or end.
#[poise::command(slash_command, guild_only, subcommands("poll_start", "poll_end"), subcommand_required)]
pub async fn poll(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Starts a poll in this channel.
#[poise::command(slash_command, guild_only, rename = "start", required_permissions = "MANAGE_MESSAGES")]
pub async fn poll_start(
    ctx: Context<'_>,
    #[description = "The question"] question: String,
    #[description = "2 to 5 options separated with |, like Pizza | Pasta"] options: String,
    #[description = "How long, like 1h or 2d (empty = until you end it)"] time: Option<String>,
) -> Result<(), Error> {
    let opts = match rules::parse_poll_options(&options) {
        Ok(o) => o,
        Err(e) => return say(ctx, e).await,
    };
    let secs = match time.as_deref().map(|t| duration(t, 10, 7 * 86_400)).transpose() {
        Ok(s) => s,
        Err(e) => return say(ctx, e).await,
    };
    let q = shorten(question.trim(), 200);
    let id = polls::start(&ctx.serenity_context().http, &ctx.data().db, guild_of(ctx)?, ctx.channel_id(), ctx.author().id, &q, &opts, secs).await?;
    say(ctx, format!("Poll #{id} started.")).await
}

/// Ends a poll now and shows the result.
#[poise::command(slash_command, guild_only, rename = "end", required_permissions = "MANAGE_MESSAGES")]
pub async fn poll_end(ctx: Context<'_>, #[description = "Poll number"] number: i64) -> Result<(), Error> {
    let r = polls::end(&ctx.serenity_context().http, &ctx.data().db, guild_of(ctx)?, number).await;
    say(ctx, r.map(|_| "Poll ended.".to_string()).unwrap_or_else(|e| format!("{e:#}"))).await
}

// ---------- reminders and AFK ----------

/// Reminds you of something later.
#[poise::command(slash_command)]
pub async fn remind(ctx: Context<'_>, #[description = "In how long, like 10m, 2h, 3d"] time: String, #[description = "What to remind you of"] text: String) -> Result<(), Error> {
    let secs = match duration(&time, 10, 365 * 86_400) {
        Ok(s) => s,
        Err(e) => return say(ctx, e).await,
    };
    let text = match clean_text(&text) {
        Ok(t) => shorten(&t, 500),
        Err(e) => return say(ctx, e).await,
    };
    let user = ctx.author().id.get() as i64;
    let have: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM reminders WHERE user_id = ?").bind(user).fetch_one(&ctx.data().db).await?;
    if have >= crate::community::reminders::MAX_PER_USER {
        return say(ctx, "You have too many reminders. Cancel one with /reminders.").await;
    }
    let due = now() + secs as i64;
    sqlx::query("INSERT INTO reminders (user_id, channel_id, text, due_at) VALUES (?, ?, ?, ?)").bind(user).bind(ctx.channel_id().get() as i64).bind(&text).bind(due).execute(&ctx.data().db).await?;
    say(ctx, format!("Okay, I'll remind you {}.", ts(due, 'R'))).await
}

/// Lists your reminders, or cancels one.
#[poise::command(slash_command)]
pub async fn reminders(ctx: Context<'_>, #[description = "Number of a reminder to cancel"] cancel: Option<i64>) -> Result<(), Error> {
    let user = ctx.author().id.get() as i64;
    if let Some(n) = cancel {
        let gone = sqlx::query("DELETE FROM reminders WHERE id = ? AND user_id = ?").bind(n).bind(user).execute(&ctx.data().db).await?.rows_affected();
        return say(ctx, if gone > 0 { "Reminder cancelled." } else { "You have no reminder with that number." }).await;
    }
    let rows = sqlx::query("SELECT id, text, due_at FROM reminders WHERE user_id = ? ORDER BY due_at").bind(user).fetch_all(&ctx.data().db).await?;
    if rows.is_empty() {
        return say(ctx, "You have no reminders.").await;
    }
    let lines: Vec<String> = rows.iter().map(|r| format!("**#{}** {} ({})", r.get::<i64, _>("id"), shorten(&r.get::<String, _>("text"), 80), ts(r.get("due_at"), 'R'))).collect();
    say(ctx, lines.join("\n")).await
}

/// Sets your AFK status. People who mention you are told. It ends when you next write.
#[poise::command(slash_command, guild_only)]
pub async fn afk(ctx: Context<'_>, #[description = "Why you're away"] reason: Option<String>) -> Result<(), Error> {
    let reason = shorten(reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).unwrap_or("AFK"), 200);
    sqlx::query("INSERT INTO afk (guild_id, user_id, reason, since) VALUES (?, ?, ?, ?) ON CONFLICT(guild_id, user_id) DO UPDATE SET reason = excluded.reason, since = excluded.since")
        .bind(guild_of(ctx)?.get() as i64)
        .bind(ctx.author().id.get() as i64)
        .bind(&reason)
        .bind(now())
        .execute(&ctx.data().db)
        .await?;
    say(ctx, format!("You are AFK: {reason}")).await
}

// ---------- tags ----------

/// Saved snippets of text: use, add, remove, list.
#[poise::command(slash_command, guild_only, subcommands("tag_use", "tag_add", "tag_remove", "tag_list"), subcommand_required)]
pub async fn tag(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Posts a tag in this channel.
#[poise::command(slash_command, guild_only, rename = "use")]
pub async fn tag_use(ctx: Context<'_>, #[description = "Tag name"] name: String) -> Result<(), Error> {
    let key = match clean_key(&name) {
        Ok(k) => k,
        Err(e) => return say(ctx, e).await,
    };
    let row = sqlx::query("SELECT content FROM tags WHERE guild_id = ? AND name = ?").bind(guild_of(ctx)?.get() as i64).bind(&key).fetch_optional(&ctx.data().db).await?;
    match row {
        Some(r) => {
            ctx.send(poise::CreateReply::default().content(r.get::<String, _>("content")).allowed_mentions(serenity::CreateAllowedMentions::new())).await?;
            Ok(())
        }
        None => say(ctx, "No tag with that name. See /tag list.").await,
    }
}

/// Creates or changes a tag.
#[poise::command(slash_command, guild_only, rename = "add", required_permissions = "MANAGE_MESSAGES")]
pub async fn tag_add(ctx: Context<'_>, #[description = "Tag name"] name: String, #[description = "Text the tag posts"] content: String) -> Result<(), Error> {
    let (key, text) = match (clean_key(&name), clean_text(&content)) {
        (Ok(k), Ok(t)) => (k, t),
        (Err(e), _) | (_, Err(e)) => return say(ctx, e).await,
    };
    sqlx::query("INSERT INTO tags (guild_id, name, content) VALUES (?, ?, ?) ON CONFLICT(guild_id, name) DO UPDATE SET content = excluded.content")
        .bind(guild_of(ctx)?.get() as i64)
        .bind(&key)
        .bind(text)
        .execute(&ctx.data().db)
        .await?;
    say(ctx, format!("Tag `{key}` saved.")).await
}

/// Deletes a tag.
#[poise::command(slash_command, guild_only, rename = "remove", required_permissions = "MANAGE_MESSAGES")]
pub async fn tag_remove(ctx: Context<'_>, #[description = "Tag name"] name: String) -> Result<(), Error> {
    let key = clean_key(&name).unwrap_or_default();
    let gone = sqlx::query("DELETE FROM tags WHERE guild_id = ? AND name = ?").bind(guild_of(ctx)?.get() as i64).bind(key).execute(&ctx.data().db).await?.rows_affected();
    say(ctx, if gone > 0 { "Tag removed." } else { "No tag with that name." }).await
}

/// Lists the tags.
#[poise::command(slash_command, guild_only, rename = "list")]
pub async fn tag_list(ctx: Context<'_>) -> Result<(), Error> {
    let rows = sqlx::query("SELECT name FROM tags WHERE guild_id = ? ORDER BY name").bind(guild_of(ctx)?.get() as i64).fetch_all(&ctx.data().db).await?;
    let names: Vec<String> = rows.iter().map(|r| format!("`{}`", r.get::<String, _>("name"))).collect();
    say(ctx, if names.is_empty() { "No tags yet.".to_string() } else { shorten(&names.join(" "), 1900) }).await
}

/// Auto-responses: the bot answers when a message is exactly a trigger phrase.
#[poise::command(slash_command, guild_only, subcommands("auto_add", "auto_remove", "auto_list"), subcommand_required)]
pub async fn autoresponse(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Adds or changes an auto-response.
#[poise::command(slash_command, guild_only, rename = "add", required_permissions = "MANAGE_GUILD")]
pub async fn auto_add(ctx: Context<'_>, #[description = "Exact message that triggers it"] trigger: String, #[description = "What the bot answers"] response: String) -> Result<(), Error> {
    let (key, text) = match (clean_key(&trigger), clean_text(&response)) {
        (Ok(k), Ok(t)) => (k, t),
        (Err(e), _) | (_, Err(e)) => return say(ctx, e).await,
    };
    sqlx::query("INSERT INTO autoresponses (guild_id, trigger, response) VALUES (?, ?, ?) ON CONFLICT(guild_id, trigger) DO UPDATE SET response = excluded.response")
        .bind(guild_of(ctx)?.get() as i64)
        .bind(&key)
        .bind(text)
        .execute(&ctx.data().db)
        .await?;
    say(ctx, format!("Auto-response for `{key}` saved.")).await
}

/// Removes an auto-response.
#[poise::command(slash_command, guild_only, rename = "remove", required_permissions = "MANAGE_GUILD")]
pub async fn auto_remove(ctx: Context<'_>, #[description = "The trigger"] trigger: String) -> Result<(), Error> {
    let key = clean_key(&trigger).unwrap_or_default();
    let gone = sqlx::query("DELETE FROM autoresponses WHERE guild_id = ? AND trigger = ?").bind(guild_of(ctx)?.get() as i64).bind(key).execute(&ctx.data().db).await?.rows_affected();
    say(ctx, if gone > 0 { "Removed." } else { "No auto-response with that trigger." }).await
}

/// Lists the auto-responses.
#[poise::command(slash_command, guild_only, rename = "list", required_permissions = "MANAGE_GUILD")]
pub async fn auto_list(ctx: Context<'_>) -> Result<(), Error> {
    let rows = sqlx::query("SELECT trigger, response FROM autoresponses WHERE guild_id = ? ORDER BY trigger").bind(guild_of(ctx)?.get() as i64).fetch_all(&ctx.data().db).await?;
    let lines: Vec<String> = rows.iter().map(|r| format!("`{}` → {}", r.get::<String, _>("trigger"), shorten(&r.get::<String, _>("response"), 60))).collect();
    say(ctx, if lines.is_empty() { "None yet.".to_string() } else { shorten(&lines.join("\n"), 1900) }).await
}

// ---------- scheduled announcements ----------

/// Scheduled announcements: schedule, list, cancel.
#[poise::command(slash_command, guild_only, subcommands("announce_schedule", "announce_list", "announce_cancel"), subcommand_required)]
pub async fn announce(_: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Posts a message in a channel later, once or repeating.
#[poise::command(slash_command, guild_only, rename = "schedule", required_permissions = "MANAGE_GUILD")]
pub async fn announce_schedule(
    ctx: Context<'_>,
    #[description = "Channel to post in"] channel: serenity::GuildChannel,
    #[description = "First post in how long, like 1h, 2d"] time: String,
    #[description = "The message"] content: String,
    #[description = "Repeat every, like 1d or 7d (empty = once)"] repeat: Option<String>,
) -> Result<(), Error> {
    let first = match duration(&time, 10, 365 * 86_400) {
        Ok(s) => s,
        Err(e) => return say(ctx, e).await,
    };
    let rep = match repeat.as_deref().map(|r| duration(r, 600, 365 * 86_400)).transpose() {
        Ok(r) => r,
        Err(e) => return say(ctx, format!("Repeat: {e} (at least 10 minutes)")).await,
    };
    let text = match clean_text(&content) {
        Ok(t) => t,
        Err(e) => return say(ctx, e).await,
    };
    let at = now() + first as i64;
    let id = sqlx::query("INSERT INTO announcements (guild_id, channel_id, content, next_at, repeat_secs) VALUES (?, ?, ?, ?, ?)")
        .bind(guild_of(ctx)?.get() as i64)
        .bind(channel.id.get() as i64)
        .bind(text)
        .bind(at)
        .bind(rep.map(|r| r as i64))
        .execute(&ctx.data().db)
        .await?
        .last_insert_rowid();
    say(ctx, format!("Announcement #{id} will post in <#{}> {}.", channel.id.get(), ts(at, 'R'))).await
}

/// Lists scheduled announcements.
#[poise::command(slash_command, guild_only, rename = "list", required_permissions = "MANAGE_GUILD")]
pub async fn announce_list(ctx: Context<'_>) -> Result<(), Error> {
    let rows = sqlx::query("SELECT id, channel_id, content, next_at, repeat_secs FROM announcements WHERE guild_id = ? ORDER BY next_at").bind(guild_of(ctx)?.get() as i64).fetch_all(&ctx.data().db).await?;
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let rep = r.get::<Option<i64>, _>("repeat_secs").map(|s| format!(", every {}h", s / 3600)).unwrap_or_default();
            format!("**#{}** <#{}> {}{rep}: {}", r.get::<i64, _>("id"), r.get::<i64, _>("channel_id"), ts(r.get("next_at"), 'R'), shorten(&r.get::<String, _>("content"), 50))
        })
        .collect();
    say(ctx, if lines.is_empty() { "Nothing scheduled.".to_string() } else { shorten(&lines.join("\n"), 1900) }).await
}

/// Cancels a scheduled announcement.
#[poise::command(slash_command, guild_only, rename = "cancel", required_permissions = "MANAGE_GUILD")]
pub async fn announce_cancel(ctx: Context<'_>, #[description = "Announcement number"] number: i64) -> Result<(), Error> {
    let gone = sqlx::query("DELETE FROM announcements WHERE id = ? AND guild_id = ?").bind(number).bind(guild_of(ctx)?.get() as i64).execute(&ctx.data().db).await?.rows_affected();
    say(ctx, if gone > 0 { "Cancelled." } else { "No announcement with that number." }).await
}

// ---------- info ----------

/// Lists what the bot can do.
#[poise::command(slash_command)]
pub async fn help(ctx: Context<'_>) -> Result<(), Error> {
    let e = CreateEmbed::new()
        .title("Spirit.EXE commands")
        .colour(0x9b59b6)
        .field("Everyone", "`/rank` `/leaderboard` `/remind` `/reminders` `/afk` `/tag use` `/tag list` `/serverinfo` `/userinfo` `/avatar` `/ticket` `/report`", false)
        .field("Moderators", "`/warn` `/timeout` `/kick` `/ban` `/tempban` `/unban` `/softban` `/purge` `/slowmode` `/lock` `/unlock` `/nick` `/case` `/history` `/poll` `/tag add` `/tag remove`", false)
        .field("Admins", "`/clear` `/giveaway` `/announce` `/autoresponse`", false)
        .footer(serenity::CreateEmbedFooter::new("Only the commands you are allowed to use will show for you."));
    ctx.send(poise::CreateReply::default().embed(e).ephemeral(true)).await?;
    Ok(())
}

/// Shows facts about this server.
#[poise::command(slash_command, guild_only)]
pub async fn serverinfo(ctx: Context<'_>) -> Result<(), Error> {
    let guild = guild_of(ctx)?;
    let (name, owner, members, roles, channels, icon) = {
        let g = ctx.guild().ok_or("Server data is not loaded yet.")?;
        (g.name.clone(), g.owner_id, g.member_count, g.roles.len(), g.channels.len(), g.icon_url())
    };
    let mut e = CreateEmbed::new()
        .title(name)
        .colour(0x3498db)
        .field("Owner", format!("<@{}>", owner.get()), true)
        .field("Members", members.to_string(), true)
        .field("Channels", channels.to_string(), true)
        .field("Roles", roles.to_string(), true)
        .field("Created", ts(guild.created_at().unix_timestamp(), 'D'), true);
    if let Some(i) = icon {
        e = e.thumbnail(i);
    }
    ctx.send(poise::CreateReply::default().embed(e).ephemeral(true)).await?;
    Ok(())
}

/// Shows facts about a member.
#[poise::command(slash_command, guild_only)]
pub async fn userinfo(ctx: Context<'_>, #[description = "Member (default: you)"] user: Option<serenity::User>) -> Result<(), Error> {
    let user = user.unwrap_or_else(|| ctx.author().clone());
    let member = guild_of(ctx)?.member(ctx.serenity_context(), user.id).await.ok();
    let mut e = CreateEmbed::new()
        .title(&user.name)
        .thumbnail(user.face())
        .colour(0x2ecc71)
        .field("ID", user.id.get().to_string(), true)
        .field("Account created", ts(user.created_at().unix_timestamp(), 'D'), true);
    if let Some(m) = &member {
        if let Some(j) = m.joined_at {
            e = e.field("Joined", ts(j.unix_timestamp(), 'D'), true);
        }
        let roles: Vec<String> = m.roles.iter().map(|r| format!("<@&{}>", r.get())).collect();
        if !roles.is_empty() {
            e = e.field("Roles", shorten(&roles.join(" "), 1000), false);
        }
    }
    ctx.send(poise::CreateReply::default().embed(e).ephemeral(true)).await?;
    Ok(())
}

/// Shows a member's avatar.
#[poise::command(slash_command)]
pub async fn avatar(ctx: Context<'_>, #[description = "Member (default: you)"] user: Option<serenity::User>) -> Result<(), Error> {
    let user = user.unwrap_or_else(|| ctx.author().clone());
    let e = CreateEmbed::new().title(format!("{}'s avatar", user.name)).image(user.face()).colour(0x9b59b6);
    ctx.send(poise::CreateReply::default().embed(e)).await?;
    Ok(())
}

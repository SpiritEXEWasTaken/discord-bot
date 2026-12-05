//! Moderation actions. Slash commands, the report buttons and botctl all call these, so the rank check,
//! the case record and the mod-log line are the same wherever an action starts.
//! `actor` is the moderator's user ID, or None for botctl (the owner's console).

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, anyhow, bail};
use poise::serenity_prelude as serenity;
use serenity::{
    ChannelId, CreateAllowedMentions, CreateEmbed, CreateEmbedFooter, CreateMessage, EditChannel, EditMember,
    GetMessages, GuildId, Http,
    MessageId, Permissions, PermissionOverwrite, PermissionOverwriteType, RoleId, Timestamp, UserId,
};
use sqlx::SqlitePool;

use super::{cases, rules};
use crate::security::settings;

pub const MAX_SLOWMODE_SECS: u16 = 21_600;
const PURGE_MAX_SCAN: usize = 1000;
const DISCORD_BULK_DELETE_LIMIT_DAYS: i64 = 14;
const CLEAR_MAX_SCAN: usize = 10_000;

/// What happened: the case number and a short line for the reply.
#[derive(Debug)]
pub struct Outcome {
    pub case_no: i64,
    pub text: String,
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn moderator_id(actor: Option<UserId>) -> u64 {
    actor.map(|u| u.get()).unwrap_or(0)
}

/// Rank of a member (highest role position) and whether they are the owner or a bot.
/// A user who isn't in the server gets rank 0, so banning someone who already left still works.
async fn standing(http: &Http, guild: GuildId, user: UserId) -> anyhow::Result<rules::Standing> {
    let owner = guild.to_partial_guild(http).await?.owner_id;
    match guild.member(http, user).await {
        Ok(member) => {
            let roles = guild.roles(http).await?;
            let top_position = member
                .roles
                .iter()
                .filter_map(|r| roles.get(r))
                .map(|r| r.position)
                .max()
                .unwrap_or(0);
            Ok(rules::Standing { user_id: user.get(), top_position, is_bot: member.user.bot, is_owner: owner == user })
        }
        Err(_) => {
            let is_bot = http.get_user(user).await.map(|u| u.bot).unwrap_or(false);
            Ok(rules::Standing { user_id: user.get(), top_position: 0, is_bot, is_owner: owner == user })
        }
    }
}

/// Runs the rank check for a member action. Errors carry the message to show the moderator.
async fn gate(http: &Http, guild: GuildId, actor: Option<UserId>, target: UserId) -> anyhow::Result<()> {
    let target_standing = standing(http, guild, target).await?;
    let actor_standing = match actor {
        Some(a) => Some(standing(http, guild, a).await?),
        None => None,
    };
    rules::check_target(actor_standing.as_ref(), &target_standing).map_err(|d| anyhow!(d.message()))
}

/// Posts one line to the mod log, if `modlog.channel` is set. Never pings anyone.
pub async fn modlog(http: &Http, db: &SqlitePool, guild: GuildId, text: &str) -> anyhow::Result<()> {
    if let Some(channel) = settings::channel(db, guild, "modlog.channel").await.map_err(|e| anyhow!("{e}"))? {
        let msg = CreateMessage::new()
            .content(crate::security::logging::truncate(text, 1900))
            .allowed_mentions(CreateAllowedMentions::new());
        if let Err(e) = channel.send_message(http, msg).await {
            tracing::warn!("could not post to the mod log: {e}");
        }
    }
    Ok(())
}

fn who(actor: Option<UserId>) -> String {
    match actor {
        Some(u) => format!("<@{}>", u.get()),
        None => "botctl".to_string(),
    }
}

/// Stores the case and posts the mod-log line. Used by every action below.
async fn record(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    actor: Option<UserId>,
    kind: &str,
    target: u64,
    reason: &str,
    expires_in_secs: Option<u64>,
    detail: &str,
) -> anyhow::Result<Outcome> {
    let case_no = cases::create(db, guild.get(), kind, target, moderator_id(actor), reason, expires_in_secs).await?;
    let target_text = if target == 0 { String::new() } else { format!(" · <@{target}>") };
    modlog(
        http,
        db,
        guild,
        &format!("🔨 **Case {case_no}** {kind}{target_text} · by {} · {detail}\nReason: {reason}", who(actor)),
    )
    .await?;
    Ok(Outcome { case_no, text: format!("Case {case_no}: {kind}{target_text}. {detail}") })
}

/// Sends the member an embed explaining the action. Returns whether it arrived (closed DMs, or no shared
/// server after a removal, make it fail). Removal actions send this before the removal, because after it
/// the bot and the member share no server.
#[allow(clippy::too_many_arguments)]
async fn notify(
    http: &Http,
    guild: GuildId,
    user: UserId,
    title: &str,
    reason: &str,
    colour: u32,
    case_no: Option<i64>,
    length_secs: Option<u64>,
) -> bool {
    let server = match guild.to_partial_guild(http).await {
        Ok(g) => g.name,
        Err(_) => "the server".to_string(),
    };
    let mut lines = vec![format!("**Server:** {server}"), format!("**Reason:** {reason}")];
    if let Some(secs) = length_secs {
        lines.push(format!("**Length:** {}", rules::humanize_secs(secs)));
    }
    send_dm(http, user, title, &lines.join("\n"), colour, case_no).await
}

/// Sends a DM embed. Returns whether it arrived.
async fn send_dm(http: &Http, user: UserId, title: &str, body: &str, colour: u32, case_no: Option<i64>) -> bool {
    let mut embed = CreateEmbed::new().title(title).description(body).colour(colour);
    if let Some(c) = case_no {
        embed = embed.footer(CreateEmbedFooter::new(format!("Case {c} · strikes expire after 30 days")));
    }
    match user.create_dm_channel(http).await {
        Ok(channel) => channel.send_message(http, CreateMessage::new().embed(embed)).await.is_ok(),
        Err(_) => false,
    }
}

async fn server_name(http: &Http, guild: GuildId) -> String {
    match guild.to_partial_guild(http).await {
        Ok(g) => g.name,
        Err(_) => "the server".to_string(),
    }
}

fn dm_note(sent: bool) -> &'static str {
    if sent { " DM sent." } else { " DM not delivered (DMs closed or no shared server)." }
}

/// Warnings are strikes. Strike 1 is a warning, strike 2 is a one-hour timeout, strike 3 is a ban.
/// Strikes expire after 30 days (see `cases::active_strikes`).
pub async fn warn(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, reason: &str) -> anyhow::Result<Outcome> {
    gate(http, guild, actor, target).await?;
    let strike = cases::active_strikes(db, guild.get(), target.get()).await? + 1;
    // Anything past 3 is shown as 3 of 3: a member who reaches it is banned again.
    let shown = strike.min(rules::STRIKES_OUT);
    let hearts = rules::strike_hearts(shown);
    let server = server_name(http, guild).await;
    let base = format!("{hearts}\n**Server:** {server}\n**Reason:** {reason}");
    let mut outcome = record(
        http,
        db,
        guild,
        actor,
        "warn",
        target.get(),
        reason,
        Some(rules::STRIKE_EXPIRY_SECS),
        &format!("Strike {shown} of {}.", rules::STRIKES_OUT),
    )
    .await?;
    let case = Some(outcome.case_no);
    let sent = if strike >= rules::STRIKES_OUT {
        // Out: the DM goes first, because after the ban the bot and the member share no server.
        let sent = send_dm(
            http,
            target,
            "⚾ Strike 3: you're out",
            &format!("{base}\nYou've been banned from the server."),
            0xE74C3C,
            case,
        )
        .await;
        guild.ban_with_reason(http, target, 0, reason).await?;
        record(http, db, guild, actor, "ban", target.get(), reason, None, "Banned after 3 strikes.").await?;
        sent
    } else if strike == 2 {
        let until = Timestamp::from_unix_timestamp(now_secs() + rules::STRIKE_TWO_TIMEOUT_SECS as i64).context("bad timeout time")?;
        let mut member = guild.member(http, target).await.context("that member is not in this server")?;
        member.disable_communication_until_datetime(http, until).await?;
        record(http, db, guild, actor, "timeout", target.get(), reason, Some(rules::STRIKE_TWO_TIMEOUT_SECS), "Timed out for 1 hour (strike 2).").await?;
        send_dm(
            http,
            target,
            "⚾ Strike 2 of 3",
            &format!("{base}\nYou're timed out for an hour. One more strike and you're out."),
            0xE67E22,
            case,
        )
        .await
    } else {
        send_dm(
            http,
            target,
            "⚾ Strike 1 of 3",
            &format!("{base}\nThis is your first strike. Two more and you're out."),
            0xF1C40F,
            case,
        )
        .await
    };
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

pub async fn timeout(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, secs: u64, reason: &str) -> anyhow::Result<Outcome> {
    if secs > rules::MAX_TIMEOUT_SECS {
        bail!("a timeout can be at most 28 days");
    }
    gate(http, guild, actor, target).await?;
    let until = Timestamp::from_unix_timestamp(now_secs() + secs as i64).context("bad timeout time")?;
    let mut member = guild.member(http, target).await.context("that member is not in this server")?;
    member.disable_communication_until_datetime(http, until).await?;
    let sent = notify(http, guild, target, "⏳ You were timed out", reason, 0x95A5A6, None, Some(secs)).await;
    let mut outcome = record(http, db, guild, actor, "timeout", target.get(), reason, Some(secs), &format!("Timed out for {secs}s.")).await?;
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

pub async fn kick(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, reason: &str) -> anyhow::Result<Outcome> {
    gate(http, guild, actor, target).await?;
    let sent = notify(http, guild, target, "👢 You were kicked", reason, 0xE67E22, None, None).await;
    guild.kick_with_reason(http, target, reason).await?;
    let mut outcome = record(http, db, guild, actor, "kick", target.get(), reason, None, "Kicked.").await?;
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

pub async fn ban(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, reason: &str) -> anyhow::Result<Outcome> {
    gate(http, guild, actor, target).await?;
    let sent = notify(http, guild, target, "🔨 You were banned", reason, 0xE74C3C, None, None).await;
    guild.ban_with_reason(http, target, 0, reason).await?;
    let mut outcome = record(http, db, guild, actor, "ban", target.get(), reason, None, "Banned.").await?;
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

/// Bans now and unbans when the time is up (see `expire_tempbans`).
pub async fn tempban(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, secs: u64, reason: &str) -> anyhow::Result<Outcome> {
    if secs > rules::MAX_TEMPBAN_SECS {
        bail!("a tempban can be at most 365 days");
    }
    gate(http, guild, actor, target).await?;
    let sent = notify(http, guild, target, "🔨 You were banned for a while", reason, 0xE74C3C, None, Some(secs)).await;
    guild.ban_with_reason(http, target, 0, reason).await?;
    let mut outcome = record(http, db, guild, actor, "tempban", target.get(), reason, Some(secs), &format!("Banned for {secs}s.")).await?;
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

/// Removes a ban. The user may not be in the server, so there is no rank check beyond "not yourself".
pub async fn unban(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, reason: &str) -> anyhow::Result<Outcome> {
    if actor == Some(target) {
        bail!("you can't unban yourself");
    }
    guild.unban(http, target).await?;
    record(http, db, guild, actor, "unban", target.get(), reason, None, "Ban removed.").await
}

/// Bans and immediately unbans, deleting the last 7 days of messages. Removes the spam, lets them rejoin.
pub async fn softban(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, reason: &str) -> anyhow::Result<Outcome> {
    gate(http, guild, actor, target).await?;
    let server = server_name(http, guild).await;
    let body = format!(
        "**Server:** {server}\n**Reason:** {reason}\nYour recent messages in this server were wiped. You can rejoin with an invite link."
    );
    let sent = send_dm(http, target, "👢 You were kicked!", &body, 0xE67E22, None).await;
    guild.ban_with_reason(http, target, 7, reason).await?;
    guild.unban(http, target).await?;
    let mut outcome = record(http, db, guild, actor, "softban", target.get(), reason, None, "Banned and unbanned; 7 days of messages deleted.").await?;
    outcome.text.push_str(dm_note(sent));
    Ok(outcome)
}

/// Sets or clears (None) a member's server nickname.
pub async fn nickname(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, target: UserId, nick: Option<&str>, reason: &str) -> anyhow::Result<Outcome> {
    gate(http, guild, actor, target).await?;
    let value = nick.unwrap_or("").to_string();
    guild.edit_member(http, target, EditMember::new().nickname(value)).await?;
    let detail = match nick {
        Some(n) => format!("Nickname set to `{n}`."),
        None => "Nickname cleared.".to_string(),
    };
    record(http, db, guild, actor, "nickname", target.get(), reason, None, &detail).await
}

pub async fn slowmode(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, channel: ChannelId, secs: u16) -> anyhow::Result<Outcome> {
    if secs > MAX_SLOWMODE_SECS {
        bail!("slowmode can be at most 6 hours (21600 seconds)");
    }
    channel.edit(http, EditChannel::new().rate_limit_per_user(secs)).await?;
    record(http, db, guild, actor, "slowmode", 0, &format!("channel <#{}>", channel.get()), None, &format!("Slowmode set to {secs}s.")).await
}

/// Stops or allows everyone from sending in a channel by changing the @everyone overwrite. Other settings stay.
pub async fn set_locked(http: &Http, db: &SqlitePool, guild: GuildId, actor: Option<UserId>, channel: ChannelId, locked: bool) -> anyhow::Result<Outcome> {
    let serenity::Channel::Guild(gc) = channel.to_channel(http).await? else {
        bail!("that is not a server channel");
    };
    let everyone = RoleId::new(guild.get());
    let existing = gc.permission_overwrites.iter().find(|o| o.kind == PermissionOverwriteType::Role(everyone)).cloned();
    let (allow, mut deny) = existing.as_ref().map(|o| (o.allow, o.deny)).unwrap_or((Permissions::empty(), Permissions::empty()));
    if locked {
        deny |= Permissions::SEND_MESSAGES;
    } else {
        deny &= !Permissions::SEND_MESSAGES;
    }
    if allow.is_empty() && deny.is_empty() {
        if existing.is_some() {
            channel.delete_permission(http, PermissionOverwriteType::Role(everyone)).await?;
        }
    } else {
        channel
            .create_permission(http, PermissionOverwrite { allow, deny, kind: PermissionOverwriteType::Role(everyone) })
            .await?;
    }
    let (kind, detail) = if locked { ("lock", "Channel locked.") } else { ("unlock", "Channel unlocked.") };
    record(http, db, guild, actor, kind, 0, &format!("channel <#{}>", channel.get()), None, detail).await
}

/// Deletes messages from the last `scan` messages in a channel that match the filter. Messages older than
/// 14 days can't be bulk deleted by Discord, so they are skipped. More than 100 scanned needs `approved`.
pub async fn purge(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    actor: Option<UserId>,
    channel: ChannelId,
    scan: usize,
    filter: &rules::PurgeFilter,
    approved: bool,
    reason: &str,
) -> anyhow::Result<Outcome> {
    if scan == 0 || scan > PURGE_MAX_SCAN {
        bail!("scan between 1 and {PURGE_MAX_SCAN} messages");
    }
    if rules::is_mass(0, scan) && !approved {
        bail!("scanning more than {} messages needs approval (botctl --confirm)", rules::MASS_MESSAGES);
    }
    let cutoff = now_secs() - DISCORD_BULK_DELETE_LIMIT_DAYS * 86_400;
    let mut scanned = 0usize;
    let mut before: Option<MessageId> = None;
    let mut to_delete: Vec<MessageId> = Vec::new();
    while scanned < scan {
        let page = (scan - scanned).min(100) as u8;
        let mut req = GetMessages::new().limit(page);
        if let Some(b) = before {
            req = req.before(b);
        }
        let batch = channel.messages(http, req).await?;
        if batch.is_empty() {
            break;
        }
        scanned += batch.len();
        before = batch.last().map(|m| m.id);
        for m in &batch {
            if m.timestamp.unix_timestamp() >= cutoff && filter.matches(m.author.id.get(), m.author.bot, &m.content) {
                to_delete.push(m.id);
            }
        }
    }
    let deleted = to_delete.len();
    match to_delete.len() {
        0 => {}
        1 => channel.delete_message(http, to_delete[0]).await?,
        _ => {
            for chunk in to_delete.chunks(100) {
                if chunk.len() == 1 {
                    channel.delete_message(http, chunk[0]).await?;
                } else {
                    channel.delete_messages(http, chunk).await?;
                }
            }
        }
    }
    record(
        http,
        db,
        guild,
        actor,
        "purge",
        0,
        reason,
        None,
        &format!("Deleted {deleted} of {scanned} messages scanned in <#{}>.", channel.get()),
    )
    .await
}

/// What `clear` found or did.
pub struct ClearReport {
    pub scanned: usize,
    pub deleted: usize,
    pub pinned_kept: usize,
    pub failed: usize,
    pub case_text: Option<String>,
}

/// Deletes every message in a channel newer than `window_secs` (`None` = the whole channel). Pinned messages
/// are always kept. Messages under 14 days old go in bulk; older ones one by one (slow, Discord rate limits).
/// `dry` only counts. Scans at most `CLEAR_MAX_SCAN` messages.
pub async fn clear(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    actor: Option<UserId>,
    channel: ChannelId,
    window_secs: Option<u64>,
    dry: bool,
    reason: &str,
) -> anyhow::Result<ClearReport> {
    let now = now_secs();
    let oldest_wanted = window_secs.map(|w| now - w as i64);
    let bulk_cutoff = now - DISCORD_BULK_DELETE_LIMIT_DAYS * 86_400;
    let mut scanned = 0usize;
    let mut pinned_kept = 0usize;
    let mut before: Option<MessageId> = None;
    let mut recent: Vec<MessageId> = Vec::new();
    let mut old: Vec<MessageId> = Vec::new();
    'pages: while scanned < CLEAR_MAX_SCAN {
        let mut req = GetMessages::new().limit(100);
        if let Some(b) = before {
            req = req.before(b);
        }
        let batch = channel.messages(http, req).await?;
        if batch.is_empty() {
            break;
        }
        before = batch.last().map(|m| m.id);
        for m in &batch {
            let ts = m.timestamp.unix_timestamp();
            if oldest_wanted.is_some_and(|o| ts < o) {
                break 'pages; // history is newest first, so everything after this is older
            }
            scanned += 1;
            if m.pinned {
                pinned_kept += 1;
            } else if ts >= bulk_cutoff {
                recent.push(m.id);
            } else {
                old.push(m.id);
            }
        }
    }
    let total = recent.len() + old.len();
    if dry {
        return Ok(ClearReport { scanned, deleted: total, pinned_kept, failed: 0, case_text: None });
    }
    let mut deleted = 0usize;
    let mut failed = 0usize;
    for chunk in recent.chunks(100) {
        let r = if chunk.len() == 1 { channel.delete_message(http, chunk[0]).await } else { channel.delete_messages(http, chunk).await };
        match r {
            Ok(()) => deleted += chunk.len(),
            Err(e) => {
                tracing::warn!("clear: bulk delete failed: {e}");
                failed += chunk.len();
            }
        }
    }
    for id in &old {
        match channel.delete_message(http, *id).await {
            Ok(()) => deleted += 1,
            Err(e) => {
                tracing::warn!("clear: delete failed: {e}");
                failed += 1;
            }
        }
    }
    let detail = format!("Cleared {deleted} messages in <#{}> ({pinned_kept} pinned kept, {failed} failed).", channel.get());
    let out = record(http, db, guild, actor, "purge", 0, reason, None, &detail).await?;
    Ok(ClearReport { scanned, deleted, pinned_kept, failed, case_text: Some(out.text) })
}

/// Lifts tempbans whose time is up. Called from a background task.
pub async fn expire_tempbans(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let due = cases::expired_tempbans(db).await?;
    for (guild, user, case_no) in &due {
        let guild = GuildId::new(*guild as u64);
        let user = UserId::new(*user as u64);
        if let Err(e) = guild.unban(http, user).await {
            tracing::warn!("could not lift tempban {case_no} for guild {}: {e}", guild.get());
        }
        cases::deactivate(db, guild.get(), *case_no).await?;
        record(http, db, guild, None, "unban", user.get(), &format!("Tempban (case {case_no}) expired."), None, "Ban removed automatically.").await?;
    }
    Ok(due.len())
}

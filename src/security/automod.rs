//! AutoMod: removes messages that break a rule. Each rule is a setting (default on once automod.enabled is true).
//! Rules: invite links, too many mentions, excessive caps, zalgo text, banned words, flooding, duplicates.
//! Strikes and timeouts are not part of this module yet.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use poise::serenity_prelude as serenity;
use serenity::{CreateAllowedMentions, CreateMessage, GuildId, Message, RoleId};
use tracing::warn;

use super::{is_exempt, logging, settings, words};
use crate::{Data, Error};

const FLOOD_WINDOW: Duration = Duration::from_secs(5);
const FLOOD_MAX: usize = 5;
const DUP_WINDOW: Duration = Duration::from_secs(60);
const DUP_MAX: usize = 3;
const ZALGO_MAX: usize = 8;
/// Warnings disappear after this, so the channel stays clean.
const NOTICE_SECS: u64 = 10;

pub async fn check(ctx: &serenity::Context, data: &Data, msg: &Message, guild: GuildId) -> Result<(), Error> {
    if !settings::flag(&data.db, guild, "automod.enabled").await? {
        return Ok(());
    }
    if settings::ids(&data.db, guild, "automod.exempt_channels")
        .await?
        .contains(&msg.channel_id.get())
    {
        return Ok(());
    }
    let exempt_roles: Vec<RoleId> = settings::ids(&data.db, guild, "automod.exempt_roles")
        .await?
        .into_iter()
        .map(RoleId::new)
        .collect();
    if is_exempt(ctx, guild, msg.author.id, &exempt_roles).await {
        return Ok(());
    }

    let Some(reason) = violation(data, msg, guild).await? else {
        return Ok(());
    };

    if let Err(e) = msg.delete(&ctx.http).await {
        warn!("automod could not delete a message: {e}");
    }
    // Flooding and duplicates get a private DM (Discord can't make a bot's channel message private).
    // Other violations keep the short public notice, which deletes itself.
    if reason == "you're sending messages too fast" || reason == "duplicate messages" {
        let embed = serenity::CreateEmbed::new()
            .title("🐢 Slow down")
            .description(format!("Your message in <#{}> was removed: {reason}. Please wait a moment before posting again.", msg.channel_id))
            .colour(0xf1c40f);
        if let Ok(dm) = msg.author.create_dm_channel(&ctx.http).await {
            let _ = dm.send_message(&ctx.http, CreateMessage::new().embed(embed)).await;
        }
    } else {
        let notice = CreateMessage::new()
            .content(format!("⚠️ <@{}>, your message was removed: {reason}.", msg.author.id))
            .allowed_mentions(CreateAllowedMentions::new());
        if let Ok(notice) = msg.channel_id.send_message(&ctx.http, notice).await {
            let http = ctx.http.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(NOTICE_SECS)).await;
                let _ = notice.delete(&http).await;
            });
        }
    }

    logging::modlog(
        ctx,
        data,
        guild,
        &format!(
            "🛡 AutoMod removed a message from {} (`{}`) in <#{}>: {reason}.\n```{}```",
            msg.author.name,
            msg.author.id,
            msg.channel_id,
            logging::truncate(&msg.content, 300)
        ),
    )
    .await
}

/// Returns the reason a message breaks a rule, or None.
async fn violation(data: &Data, msg: &Message, guild: GuildId) -> Result<Option<String>, Error> {
    let db = &data.db;
    let text = msg.content.as_str();

    if settings::flag_or(db, guild, "automod.invites", true).await? && has_invite(text) {
        return Ok(Some("invite links are not allowed".into()));
    }
    if settings::flag_or(db, guild, "automod.mentions", true).await? {
        let max = settings::number(db, guild, "automod.max_mentions", 5).await?;
        let count = (msg.mentions.len() + msg.mention_roles.len()) as u64;
        if count > max {
            return Ok(Some("too many mentions".into()));
        }
    }
    if settings::flag_or(db, guild, "automod.caps", true).await? && is_shouting(text) {
        return Ok(Some("excessive caps".into()));
    }
    if settings::flag_or(db, guild, "automod.zalgo", true).await? && text.chars().filter(|c| is_combining(*c)).count() > ZALGO_MAX {
        return Ok(Some("zalgo text".into()));
    }
    if settings::flag_or(db, guild, "automod.words", true).await? && words::contains_banned(text, &data.banned_words) {
        return Ok(Some("banned word".into()));
    }
    if settings::flag_or(db, guild, "automod.spam", true).await? {
        if let Some(reason) = track_spam(data, guild, msg) {
            return Ok(Some(reason));
        }
    }
    Ok(None)
}

/// Records the message and checks flooding and duplicates. Memory use is capped.
fn track_spam(data: &Data, guild: GuildId, msg: &Message) -> Option<String> {
    const MAX_TRACKED: usize = 10_000;
    const MAX_PER_USER: usize = 20;

    let now = Instant::now();
    let mut hasher = DefaultHasher::new();
    msg.content.to_lowercase().hash(&mut hasher);
    let digest = hasher.finish();

    let mut map = data.security.recent.lock().ok()?;
    if map.len() > MAX_TRACKED {
        map.clear();
    }
    let queue = map.entry((guild.get(), msg.author.id.get())).or_default();
    queue.push_back((now, digest));
    while queue.front().is_some_and(|(t, _)| now.duration_since(*t) > DUP_WINDOW) {
        queue.pop_front();
    }
    while queue.len() > MAX_PER_USER {
        queue.pop_front();
    }

    let recent_count = queue.iter().filter(|(t, _)| now.duration_since(*t) <= FLOOD_WINDOW).count();
    if recent_count > FLOOD_MAX {
        return Some("you're sending messages too fast".into());
    }
    let same = queue.iter().filter(|(_, d)| *d == digest).count();
    if same >= DUP_MAX {
        return Some("duplicate messages".into());
    }
    None
}

fn has_invite(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("discord.gg/") || lower.contains("discord.com/invite/") || lower.contains("discordapp.com/invite/")
}

/// Mostly-uppercase text of at least 12 letters.
fn is_shouting(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 12 {
        return false;
    }
    let upper = letters.iter().filter(|c| c.is_uppercase()).count();
    upper * 10 >= letters.len() * 7
}

/// Unicode combining marks, which zalgo text stacks on letters.
fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

//! Verification: new members get an unverified role. They click Verify, answer one quick check
//! ("which one is a lantern?"), and get the verified role. Three wrong answers alert staff.
//! Staff can post the panel with `botctl verify post <guild>`.

use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::SqlitePool;

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ComponentInteraction, CreateActionRow, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseMessage, CreateMessage, GuildId, Http, Member, Message, UserId,
};

use super::{logging, settings};
use crate::community::rules::now;
use crate::moderation::actions;
use crate::{Data, Error};

pub const PANEL_BUTTON: &str = "verify:start";
const RIGHT: &str = "verify:pick:ok";
const WRONG_PREFIX: &str = "verify:pick:no:";
const MAX_TRIES: u8 = 3;
/// Labels for the check. Index 0 (the lantern) is the right answer.
const ITEMS: [&str; 4] = ["🏮 Lantern", "🍎 Apple", "🚗 Car", "🌲 Tree"];

pub async fn post_panel(http: &Http, channel: ChannelId) -> serenity::Result<Message> {
    let embed = CreateEmbed::new()
        .title("Verify to join")
        .description("Click **Verify**, then pick the lantern. It takes a few seconds.")
        .colour(0x2ecc71);
    let button = CreateButton::new(PANEL_BUTTON).label("Verify").style(ButtonStyle::Success);
    channel
        .send_message(
            http,
            CreateMessage::new()
                .embed(embed)
                .components(vec![CreateActionRow::Buttons(vec![button])]),
        )
        .await
}

/// Gives new members the unverified role (when verification is on).
pub async fn on_join(ctx: &serenity::Context, data: &Data, member: &Member) -> Result<(), Error> {
    if !settings::flag(&data.db, member.guild_id, "verify.enabled").await? {
        return Ok(());
    }
    if let Some(role) = settings::role(&data.db, member.guild_id, "verify.unverified_role").await? {
        if let Err(e) = member.add_role(&ctx.http, role).await {
            tracing::warn!("could not give the unverified role: {e}");
        }
        // Remember when they joined, for the optional auto-kick.
        sqlx::query("INSERT OR REPLACE INTO verify_pending (guild_id, user_id, joined_at) VALUES (?, ?, ?)")
            .bind(member.guild_id.get() as i64)
            .bind(member.user.id.get() as i64)
            .bind(now())
            .execute(&data.db)
            .await?;
    }
    Ok(())
}

/// Forgets a member's verification state (they left, or were handled).
async fn forget(db: &SqlitePool, guild: i64, user: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM verify_pending WHERE guild_id = ? AND user_id = ?").bind(guild).bind(user).execute(db).await?;
    sqlx::query("DELETE FROM verify_attempts WHERE guild_id = ? AND user_id = ?").bind(guild).bind(user).execute(db).await?;
    Ok(())
}

/// Called when a member leaves.
pub async fn on_leave(db: &SqlitePool, guild: GuildId, user: UserId) -> Result<(), Error> {
    Ok(forget(db, guild.get() as i64, user.get() as i64).await?)
}

/// True when a member who joined at `joined_at` has been unverified for `hours` or more. 0 hours means the
/// auto-kick is off.
pub fn overdue(joined_at: i64, now: i64, hours: u64) -> bool {
    hours > 0 && now >= joined_at.saturating_add((hours as i64).saturating_mul(3600))
}

/// "1 hour" or "24 hours".
pub fn hours_text(hours: u64) -> String {
    if hours == 1 { "1 hour".to_string() } else { format!("{hours} hours") }
}

/// True once a member has used up their tries.
pub fn tries_used_up(failures: i64) -> bool {
    failures >= i64::from(MAX_TRIES)
}

/// Kicks members who have not verified within `verify.kick_after_hours` (off unless set). Called by the scheduler.
/// Members who got the verified role some other way (staff) or left are just forgotten.
pub async fn kick_overdue(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as("SELECT guild_id, user_id, joined_at FROM verify_pending").fetch_all(db).await?;
    let t = now();
    let mut kicked = 0;
    for (g, u, joined) in rows {
        let guild = GuildId::new(g as u64);
        let user = UserId::new(u as u64);
        let hours = settings::number(db, guild, "verify.kick_after_hours", 0).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        if !overdue(joined, t, hours) {
            continue;
        }
        let unverified = settings::role(db, guild, "verify.unverified_role").await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let member = match guild.member(http, user).await {
            Ok(m) => m,
            Err(_) => {
                // Probably left. Keep trying for a day (a network hiccup), then give up on the record.
                if t > joined + hours as i64 * 3600 + 86_400 {
                    forget(db, g, u).await?;
                }
                continue;
            }
        };
        if unverified.is_none_or(|r| !member.roles.contains(&r)) {
            forget(db, g, u).await?;
            continue;
        }
        let reason = format!("Did not verify within {}. You can rejoin and verify.", hours_text(hours));
        match actions::kick(http, db, guild, None, user, &reason).await {
            Ok(_) => kicked += 1,
            Err(e) => tracing::warn!("could not kick unverified member {u}: {e:#}"),
        }
        forget(db, g, u).await?;
    }
    Ok(kicked)
}

/// At startup: tracks members who were already unverified before this feature existed, using their real join time.
pub async fn backfill(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let guilds: Vec<(i64,)> = sqlx::query_as("SELECT guild_id FROM guild_settings WHERE key = 'verify.enabled' AND value = 'true'").fetch_all(db).await?;
    let mut added = 0;
    for (g,) in guilds {
        let guild = GuildId::new(g as u64);
        let Some(role) = settings::role(db, guild, "verify.unverified_role").await.map_err(|e| anyhow::anyhow!("{e}"))? else {
            continue;
        };
        for m in guild.members(http, Some(1000), None).await? {
            if m.user.bot || !m.roles.contains(&role) {
                continue;
            }
            let joined = m.joined_at.map(|j| j.unix_timestamp()).unwrap_or_else(now);
            added += sqlx::query("INSERT OR IGNORE INTO verify_pending (guild_id, user_id, joined_at) VALUES (?, ?, ?)")
                .bind(g)
                .bind(m.user.id.get() as i64)
                .bind(joined)
                .execute(db)
                .await?
                .rows_affected() as usize;
        }
    }
    Ok(added)
}

pub async fn on_button(ctx: &serenity::Context, data: &Data, click: &ComponentInteraction) -> Result<(), Error> {
    let id = click.data.custom_id.as_str();
    if !id.starts_with("verify:") {
        return Ok(());
    }
    let Some(guild) = click.guild_id else {
        return Ok(());
    };
    let user = click.user.id;

    if id == PANEL_BUTTON {
        let text = "Which one is a lantern? Pick it.";
        return reply(ctx, click, text, challenge_buttons()).await;
    }

    if id == RIGHT {
        // Acknowledge first: the role change and mod-log post below can take longer than Discord's 3-second limit,
        // and a late reply is rejected as an unknown interaction even though the role was already given.
        click.create_response(&ctx.http, CreateInteractionResponse::Acknowledge).await?;
        let Some(role) = settings::role(&data.db, guild, "verify.role").await? else {
            return followup(ctx, click, "Verification is not set up yet. Ask staff.").await;
        };
        let member = guild.member(&ctx.http, user).await?;
        member.add_role(&ctx.http, role).await?;
        if let Some(unverified) = settings::role(&data.db, guild, "verify.unverified_role").await? {
            if let Err(e) = member.remove_role(&ctx.http, unverified).await {
                tracing::warn!("could not remove the unverified role: {e}");
            }
        }
        forget(&data.db, guild.get() as i64, user.get() as i64).await?;
        logging::modlog(ctx, data, guild, &format!("✅ {} (`{}`) verified.", click.user.name, user)).await?;
        return followup(ctx, click, "✅ You're verified. Welcome!").await;
    }

    if id.starts_with(WRONG_PREFIX) {
        // Saved in the database, so a restart doesn't give anyone their tries back.
        let tries: i64 = sqlx::query_scalar(
            "INSERT INTO verify_attempts (guild_id, user_id, failures) VALUES (?, ?, 1) \
             ON CONFLICT(guild_id, user_id) DO UPDATE SET failures = failures + 1 RETURNING failures",
        )
        .bind(guild.get() as i64)
        .bind(user.get() as i64)
        .fetch_one(&data.db)
        .await?;
        if tries_used_up(tries) {
            sqlx::query("DELETE FROM verify_attempts WHERE guild_id = ? AND user_id = ?").bind(guild.get() as i64).bind(user.get() as i64).execute(&data.db).await?;
            logging::modlog(
                ctx,
                data,
                guild,
                &format!(
                    "⚠️ {} (`{}`) failed verification {MAX_TRIES} times. Please check them.",
                    click.user.name, user
                ),
            )
            .await?;
            return reply(ctx, click, "Too many wrong answers. Staff have been notified.", vec![]).await;
        }
        let text = format!("Not that one. Click **Verify** to try again ({tries}/{MAX_TRIES}).");
        return reply(ctx, click, &text, vec![]).await;
    }

    Ok(())
}

/// Four buttons with the lantern in a random position. Each button id is unique within the message.
fn challenge_buttons() -> Vec<CreateButton> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let shift = (nanos % 4) as usize;
    (0..4)
        .map(|pos| {
            let item = (pos + shift) % 4;
            let id = if item == 0 { RIGHT.to_string() } else { format!("{WRONG_PREFIX}{pos}") };
            CreateButton::new(id).label(ITEMS[item]).style(ButtonStyle::Secondary)
        })
        .collect()
}

async fn reply(
    ctx: &serenity::Context,
    click: &ComponentInteraction,
    text: &str,
    buttons: Vec<CreateButton>,
) -> Result<(), Error> {
    let mut msg = CreateInteractionResponseMessage::new().ephemeral(true).content(text);
    if !buttons.is_empty() {
        msg = msg.components(vec![CreateActionRow::Buttons(buttons)]);
    }
    click.create_response(&ctx.http, CreateInteractionResponse::Message(msg)).await?;
    Ok(())
}

/// Sends an ephemeral follow-up after the click was acknowledged.
async fn followup(ctx: &serenity::Context, click: &ComponentInteraction, text: &str) -> Result<(), Error> {
    let msg = serenity::CreateInteractionResponseFollowup::new().content(text).ephemeral(true);
    click.create_followup(&ctx.http, msg).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_kick_is_off_at_zero_hours_and_waits_for_the_deadline() {
        assert!(!overdue(0, 1_000_000, 0));
        assert!(!overdue(1000, 1000 + 24 * 3600 - 1, 24));
        assert!(overdue(1000, 1000 + 24 * 3600, 24));
    }

    #[test]
    fn hours_are_pluralised() {
        assert_eq!(hours_text(1), "1 hour");
        assert_eq!(hours_text(24), "24 hours");
    }

    #[test]
    fn three_failures_use_up_the_tries() {
        assert!(!tries_used_up(2));
        assert!(tries_used_up(3));
    }
}

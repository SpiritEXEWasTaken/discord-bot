//! Phase 7 slash commands: /rank and /leaderboard. Both reply only to the person who ran them, except the
//! leaderboard, which is shown to everyone in the channel.

use poise::serenity_prelude as serenity;
use serenity::CreateEmbed;
use sqlx::Row;

use crate::leveling::{self, rules};
use crate::security::settings;
use crate::{Context, Error};

async fn say(ctx: Context<'_>, text: impl Into<String>) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true)).await?;
    Ok(())
}

/// Shows a member's level and XP.
#[poise::command(slash_command, guild_only)]
pub async fn rank(ctx: Context<'_>, #[description = "Member (default: you)"] user: Option<serenity::User>) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this command in a server.")?;
    if !settings::flag(&ctx.data().db, guild, "xp.enabled").await? {
        return say(ctx, "Levels are turned off on this server.").await;
    }
    let target = user.map(|u| u.id).unwrap_or(ctx.author().id);
    let xp = leveling::xp_of(&ctx.data().db, guild, target).await?;
    let level = rules::level_for_xp(xp);
    let next = rules::xp_for_level(level + 1);
    let embed = CreateEmbed::new()
        .title("Rank")
        .description(format!("<@{}>", target.get()))
        .field("Level", level.to_string(), true)
        .field("XP", format!("{xp} / {next} to level {}", level + 1), true)
        .colour(0x3498db);
    ctx.send(poise::CreateReply::default().embed(embed).ephemeral(true)).await?;
    Ok(())
}

/// The top 10 members by XP.
#[poise::command(slash_command, guild_only)]
pub async fn leaderboard(ctx: Context<'_>) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Use this command in a server.")?;
    if !settings::flag(&ctx.data().db, guild, "xp.enabled").await? {
        return say(ctx, "Levels are turned off on this server.").await;
    }
    let rows = sqlx::query("SELECT user_id, xp FROM member_xp WHERE guild_id = ? ORDER BY xp DESC LIMIT 10")
        .bind(guild.get() as i64)
        .fetch_all(&ctx.data().db)
        .await?;
    if rows.is_empty() {
        return say(ctx, "Nobody has earned XP yet.").await;
    }
    let lines: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let xp: i64 = r.get("xp");
            format!("**{}.** <@{}> · level {} ({xp} XP)", i + 1, r.get::<i64, _>("user_id"), rules::level_for_xp(xp.max(0) as u64))
        })
        .collect();
    let embed = CreateEmbed::new().title("Leaderboard").description(lines.join("\n")).colour(0xf1c40f);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

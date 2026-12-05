//! Giveaways. Stored in the database, so they survive restarts; the scheduler ends them when due.
//! Members click a button to enter (click again to leave). `/giveaway start|end|reroll|list`.

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ComponentInteraction, CreateActionRow, CreateAllowedMentions, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateMessage, EditMessage,
    GuildId, Http, MessageId, RoleId, UserId,
};
use sqlx::{Row, SqlitePool};

use super::rules::{now, ts};
use crate::{Data, Error};

pub const PREFIX: &str = "gw:";

fn embed(prize: &str, winners: i64, ends_at: i64, host: i64, role: Option<i64>, entries: i64, result: Option<&str>) -> CreateEmbed {
    let mut desc = format!("Hosted by <@{host}>\nWinners: **{winners}**\nEntries: **{entries}**\n");
    if let Some(r) = role {
        desc.push_str(&format!("Requires <@&{r}>\n"));
    }
    match result {
        Some(r) => desc.push_str(&format!("\n**Ended.** {r}")),
        None => desc.push_str(&format!("\nEnds {} ({})", ts(ends_at, 'R'), ts(ends_at, 'f'))),
    }
    CreateEmbed::new().title(format!("🎉 {prize}")).description(desc).colour(if result.is_some() { 0x95a5a6 } else { 0xe91e63 })
}

fn button(id: i64) -> Vec<CreateActionRow> {
    vec![CreateActionRow::Buttons(vec![CreateButton::new(format!("{PREFIX}{id}")).label("Enter / leave").emoji('🎉').style(ButtonStyle::Primary)])]
}

/// Starts a giveaway and posts it. Returns its number.
pub async fn start(
    http: &Http,
    db: &SqlitePool,
    guild: GuildId,
    channel: ChannelId,
    host: UserId,
    prize: &str,
    secs: u64,
    winners: u8,
    role: Option<RoleId>,
    ping: Option<RoleId>,
) -> anyhow::Result<i64> {
    let ends_at = now() + secs as i64;
    let id = sqlx::query("INSERT INTO giveaways (guild_id, channel_id, prize, winners, required_role, host_id, ends_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(guild.get() as i64)
        .bind(channel.get() as i64)
        .bind(prize)
        .bind(winners as i64)
        .bind(role.map(|r| r.get() as i64))
        .bind(host.get() as i64)
        .bind(ends_at)
        .execute(db)
        .await?
        .last_insert_rowid();
    let mut post = CreateMessage::new()
        .embed(embed(prize, winners as i64, ends_at, host.get() as i64, role.map(|r| r.get() as i64), 0, None))
        .components(button(id));
    post = match ping {
        Some(r) => post.content(format!("<@&{}> 🎉 New giveaway!", r.get())).allowed_mentions(CreateAllowedMentions::new().roles(vec![r])),
        None => post.allowed_mentions(CreateAllowedMentions::new()),
    };
    let msg = channel.send_message(http, post).await?;
    sqlx::query("UPDATE giveaways SET message_id = ? WHERE id = ?").bind(msg.id.get() as i64).bind(id).execute(db).await?;
    Ok(id)
}

/// Picks winners at random from the entries.
async fn pick(db: &SqlitePool, id: i64, n: i64) -> anyhow::Result<Vec<u64>> {
    let rows = sqlx::query("SELECT user_id FROM giveaway_entries WHERE giveaway_id = ? ORDER BY RANDOM() LIMIT ?")
        .bind(id)
        .bind(n)
        .fetch_all(db)
        .await?;
    Ok(rows.iter().map(|r| r.get::<i64, _>("user_id") as u64).collect())
}

/// Ends a giveaway (or, with `reroll`, picks new winners for an ended one) and announces the winners.
pub async fn finish(http: &Http, db: &SqlitePool, guild: GuildId, id: i64, reroll: bool) -> anyhow::Result<Vec<u64>> {
    let g = sqlx::query("SELECT * FROM giveaways WHERE id = ? AND guild_id = ?")
        .bind(id)
        .bind(guild.get() as i64)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no giveaway with number {id} here"))?;
    let ended: i64 = g.get("ended");
    if reroll && ended == 0 {
        anyhow::bail!("giveaway {id} has not ended yet (use /giveaway end)");
    }
    if !reroll && ended == 1 {
        anyhow::bail!("giveaway {id} already ended (use /giveaway reroll)");
    }
    let prize: String = g.get("prize");
    let winners: i64 = g.get("winners");
    let channel = ChannelId::new(g.get::<i64, _>("channel_id") as u64);
    let won = pick(db, id, winners).await?;
    sqlx::query("UPDATE giveaways SET ended = 1 WHERE id = ?").bind(id).execute(db).await?;
    let entries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM giveaway_entries WHERE giveaway_id = ?").bind(id).fetch_one(db).await?;
    let list = won.iter().map(|u| format!("<@{u}>")).collect::<Vec<_>>().join(", ");
    let result = if won.is_empty() { "Nobody entered.".to_string() } else { format!("Winners: {list}") };
    if let Some(m) = g.get::<Option<i64>, _>("message_id") {
        let e = embed(&prize, winners, g.get("ends_at"), g.get("host_id"), g.get("required_role"), entries, Some(&result));
        let _ = channel.edit_message(http, MessageId::new(m as u64), EditMessage::new().embed(e).components(vec![])).await;
    }
    let text = if won.is_empty() {
        format!("Nobody entered the giveaway for **{prize}**.")
    } else {
        format!("🎉 Congratulations {list}! You won **{prize}**!")
    };
    channel
        .send_message(http, CreateMessage::new().content(text).allowed_mentions(CreateAllowedMentions::new().users(won.iter().map(|u| UserId::new(*u)).collect::<Vec<_>>())))
        .await?;
    Ok(won)
}

/// Ends every giveaway whose time is up. Called by the scheduler.
pub async fn end_due(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let due = sqlx::query("SELECT id, guild_id FROM giveaways WHERE ended = 0 AND ends_at <= ?").bind(now()).fetch_all(db).await?;
    for r in &due {
        let (id, guild): (i64, i64) = (r.get("id"), r.get("guild_id"));
        if let Err(e) = finish(http, db, GuildId::new(guild as u64), id, false).await {
            tracing::warn!("could not end giveaway {id}: {e:#}");
            let _ = sqlx::query("UPDATE giveaways SET ended = 1 WHERE id = ?").bind(id).execute(db).await;
        }
    }
    Ok(due.len())
}

/// Handles the Enter button. Returns false for other buttons.
pub async fn on_button(ctx: &serenity::Context, data: &Data, click: &ComponentInteraction) -> Result<bool, Error> {
    let Some(id) = click.data.custom_id.strip_prefix(PREFIX).and_then(|s| s.parse::<i64>().ok()) else {
        return Ok(false);
    };
    let reply = |text: &str| CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().content(text).ephemeral(true));
    let Some(g) = sqlx::query("SELECT * FROM giveaways WHERE id = ?").bind(id).fetch_optional(&data.db).await? else {
        click.create_response(&ctx.http, reply("This giveaway no longer exists.")).await?;
        return Ok(true);
    };
    if g.get::<i64, _>("ended") == 1 || g.get::<i64, _>("ends_at") <= now() {
        click.create_response(&ctx.http, reply("This giveaway has ended.")).await?;
        return Ok(true);
    }
    let role: Option<i64> = g.get("required_role");
    if let Some(r) = role {
        let has = click.member.as_ref().is_some_and(|m| m.roles.contains(&RoleId::new(r as u64)));
        if !has {
            click.create_response(&ctx.http, reply(&format!("You need the <@&{r}> role to enter."))).await?;
            return Ok(true);
        }
    }
    let user = click.user.id.get() as i64;
    let left = sqlx::query("DELETE FROM giveaway_entries WHERE giveaway_id = ? AND user_id = ?").bind(id).bind(user).execute(&data.db).await?.rows_affected() > 0;
    if !left {
        sqlx::query("INSERT OR IGNORE INTO giveaway_entries (giveaway_id, user_id) VALUES (?, ?)").bind(id).bind(user).execute(&data.db).await?;
    }
    let entries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM giveaway_entries WHERE giveaway_id = ?").bind(id).fetch_one(&data.db).await?;
    let e = embed(&g.get::<String, _>("prize"), g.get("winners"), g.get("ends_at"), g.get("host_id"), role, entries, None);
    click.create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(CreateInteractionResponseMessage::new().embed(e))).await?;
    click
        .create_followup(&ctx.http, CreateInteractionResponseFollowup::new().content(if left { "You left the giveaway." } else { "You entered the giveaway. Good luck! 🍀" }).ephemeral(true))
        .await?;
    Ok(true)
}

/// Active giveaways of a guild, as text lines.
pub async fn list(db: &SqlitePool, guild: GuildId) -> anyhow::Result<Vec<String>> {
    let rows = sqlx::query("SELECT id, prize, channel_id, ends_at FROM giveaways WHERE guild_id = ? AND ended = 0 ORDER BY ends_at")
        .bind(guild.get() as i64)
        .fetch_all(db)
        .await?;
    Ok(rows
        .iter()
        .map(|r| format!("**#{}** {} in <#{}>, ends {}", r.get::<i64, _>("id"), super::rules::shorten(&r.get::<String, _>("prize"), 60), r.get::<i64, _>("channel_id"), ts(r.get("ends_at"), 'R')))
        .collect())
}

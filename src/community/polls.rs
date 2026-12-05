//! Polls with buttons. One vote per member; clicking another option changes the vote. Live counts are shown on
//! the poll. A timed poll is ended by the scheduler; `/poll end` ends one early.

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ComponentInteraction, CreateActionRow, CreateAllowedMentions, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateMessage, EditMessage,
    GuildId, Http, MessageId,
};
use sqlx::{Row, SqlitePool};

use super::rules::{bar, now, ts};
use crate::{Data, Error};

pub const PREFIX: &str = "poll:";

async fn counts(db: &SqlitePool, id: i64, n: usize) -> anyhow::Result<Vec<i64>> {
    let mut c = vec![0i64; n];
    for r in sqlx::query("SELECT choice, COUNT(*) AS n FROM poll_votes WHERE poll_id = ? GROUP BY choice").bind(id).fetch_all(db).await? {
        if let Some(slot) = c.get_mut(r.get::<i64, _>("choice") as usize) {
            *slot = r.get("n");
        }
    }
    Ok(c)
}

fn embed(question: &str, options: &[String], counts: &[i64], ends_at: Option<i64>, ended: bool, host: Option<i64>) -> CreateEmbed {
    let total: i64 = counts.iter().sum();
    let mut lines: Vec<String> = host.map(|h| vec![format!("Poll by <@{h}>\n")]).unwrap_or_default();
    lines.extend(options
        .iter()
        .zip(counts)
        .enumerate()
        .map(|(i, (o, c))| format!("**{}.** {o}\n`{}` {c} ({}%)", i + 1, bar(*c, total), if total > 0 { c * 100 / total } else { 0 })));
    lines.push(format!("\n{total} vote{}", if total == 1 { "" } else { "s" }));
    if ended {
        lines.push("**Poll ended.**".into());
    } else if let Some(e) = ends_at {
        lines.push(format!("Ends {}", ts(e, 'R')));
    }
    CreateEmbed::new().title(format!("📊 {question}")).description(lines.join("\n")).colour(if ended { 0x95a5a6 } else { 0x3498db })
}

fn buttons(id: i64, options: &[String]) -> Vec<CreateActionRow> {
    vec![CreateActionRow::Buttons(
        options.iter().enumerate().map(|(i, o)| CreateButton::new(format!("{PREFIX}{id}:{i}")).label(format!("{}. {}", i + 1, o)).style(ButtonStyle::Secondary)).collect(),
    )]
}

fn split(options: &str) -> Vec<String> {
    options.lines().map(str::to_string).collect()
}

/// Posts a poll. Returns its number.
pub async fn start(http: &Http, db: &SqlitePool, guild: GuildId, channel: ChannelId, host: serenity::UserId, question: &str, options: &[String], secs: Option<u64>) -> anyhow::Result<i64> {
    let ends_at = secs.map(|s| now() + s as i64);
    let id = sqlx::query("INSERT INTO polls (guild_id, channel_id, question, options, ends_at, host_id) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(guild.get() as i64)
        .bind(channel.get() as i64)
        .bind(question)
        .bind(options.join("\n"))
        .bind(ends_at)
        .bind(host.get() as i64)
        .execute(db)
        .await?
        .last_insert_rowid();
    let msg = channel
        .send_message(
            http,
            CreateMessage::new()
                .embed(embed(question, options, &vec![0; options.len()], ends_at, false, Some(host.get() as i64)))
                .components(buttons(id, options))
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;
    sqlx::query("UPDATE polls SET message_id = ? WHERE id = ?").bind(msg.id.get() as i64).bind(id).execute(db).await?;
    Ok(id)
}

/// Ends a poll and shows the final result.
pub async fn end(http: &Http, db: &SqlitePool, guild: GuildId, id: i64) -> anyhow::Result<()> {
    let p = sqlx::query("SELECT * FROM polls WHERE id = ? AND guild_id = ?")
        .bind(id)
        .bind(guild.get() as i64)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no poll with number {id} here"))?;
    if p.get::<i64, _>("ended") == 1 {
        anyhow::bail!("poll {id} already ended");
    }
    sqlx::query("UPDATE polls SET ended = 1 WHERE id = ?").bind(id).execute(db).await?;
    let options = split(&p.get::<String, _>("options"));
    let c = counts(db, id, options.len()).await?;
    if let Some(m) = p.get::<Option<i64>, _>("message_id") {
        let e = embed(&p.get::<String, _>("question"), &options, &c, p.get("ends_at"), true, p.get("host_id"));
        let _ = ChannelId::new(p.get::<i64, _>("channel_id") as u64).edit_message(http, MessageId::new(m as u64), EditMessage::new().embed(e).components(vec![])).await;
    }
    Ok(())
}

/// Ends every poll whose time is up. Called by the scheduler.
pub async fn end_due(http: &Http, db: &SqlitePool) -> anyhow::Result<usize> {
    let due = sqlx::query("SELECT id, guild_id FROM polls WHERE ended = 0 AND ends_at IS NOT NULL AND ends_at <= ?").bind(now()).fetch_all(db).await?;
    for r in &due {
        let (id, guild): (i64, i64) = (r.get("id"), r.get("guild_id"));
        if let Err(e) = end(http, db, GuildId::new(guild as u64), id).await {
            tracing::warn!("could not end poll {id}: {e:#}");
            let _ = sqlx::query("UPDATE polls SET ended = 1 WHERE id = ?").bind(id).execute(db).await;
        }
    }
    Ok(due.len())
}

/// Handles a vote button. Returns false for other buttons.
pub async fn on_button(ctx: &serenity::Context, data: &Data, click: &ComponentInteraction) -> Result<bool, Error> {
    let Some((id, choice)) = click.data.custom_id.strip_prefix(PREFIX).and_then(|s| s.split_once(':')).and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))) else {
        return Ok(false);
    };
    let reply = |text: &str| CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().content(text).ephemeral(true));
    let Some(p) = sqlx::query("SELECT * FROM polls WHERE id = ?").bind(id).fetch_optional(&data.db).await? else {
        click.create_response(&ctx.http, reply("This poll no longer exists.")).await?;
        return Ok(true);
    };
    let options = split(&p.get::<String, _>("options"));
    if p.get::<i64, _>("ended") == 1 || choice < 0 || choice as usize >= options.len() {
        click.create_response(&ctx.http, reply("This poll has ended.")).await?;
        return Ok(true);
    }
    sqlx::query("INSERT INTO poll_votes (poll_id, user_id, choice) VALUES (?, ?, ?) ON CONFLICT(poll_id, user_id) DO UPDATE SET choice = excluded.choice")
        .bind(id)
        .bind(click.user.id.get() as i64)
        .bind(choice)
        .execute(&data.db)
        .await?;
    let c = counts(&data.db, id, options.len()).await?;
    let e = embed(&p.get::<String, _>("question"), &options, &c, p.get("ends_at"), false, p.get("host_id"));
    click.create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(CreateInteractionResponseMessage::new().embed(e))).await?;
    click
        .create_followup(&ctx.http, CreateInteractionResponseFollowup::new().content(format!("Your vote: **{}**", options[choice as usize])).ephemeral(true))
        .await?;
    Ok(true)
}

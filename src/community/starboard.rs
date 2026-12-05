//! Starboard. When a message gets enough ⭐ reactions it is copied to the starboard channel with the author,
//! text, the message it replied to, the first image, other attachments, a link back, and the star count.
//! Settings (`botctl config set`): `starboard.channel` (required), `starboard.threshold` (default 2),
//! `starboard.emoji` (default ⭐, a normal emoji). The count follows the reactions; below the threshold the post is removed.

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateEmbed, CreateEmbedAuthor, CreateEmbedFooter, CreateMessage, EditMessage, GuildId, Message, MessageId, Reaction, ReactionType};
use sqlx::Row;

use super::rules::{StarAction, net_stars, shorten, star_action};
use crate::security::settings;
use crate::{Data, Error};

fn board_embed(msg: &Message, guild: GuildId) -> CreateEmbed {
    let link = format!("https://discord.com/channels/{}/{}/{}", guild.get(), msg.channel_id.get(), msg.id.get());
    let mut e = CreateEmbed::new()
        .author(CreateEmbedAuthor::new(&msg.author.name).icon_url(msg.author.face()))
        .description(shorten(&msg.content, 3000))
        .colour(0xf1c40f)
        .timestamp(msg.timestamp)
        .footer(CreateEmbedFooter::new(format!("#{}", msg.channel_id.get())));
    if let Some(reply) = &msg.referenced_message {
        let text = if reply.content.is_empty() { "(attachment or embed)".to_string() } else { shorten(&reply.content, 500) };
        e = e.field(format!("Replying to {}", reply.author.name), text, false);
    }
    let mut others = Vec::new();
    let mut image_set = false;
    for a in &msg.attachments {
        if !image_set && a.content_type.as_deref().is_some_and(|c| c.starts_with("image/")) {
            e = e.image(&a.url);
            image_set = true;
        } else {
            others.push(format!("[{}]({})", shorten(&a.filename, 60), a.url));
        }
    }
    if !others.is_empty() {
        e = e.field("Attachments", shorten(&others.join("\n"), 1000), false);
    }
    e.field("Source", format!("[Jump to message]({link})"), false)
}

/// Handles a reaction being added or removed.
pub async fn on_reaction(ctx: &serenity::Context, data: &Data, reaction: &Reaction) -> Result<(), Error> {
    let Some(guild) = reaction.guild_id else {
        return Ok(());
    };
    let Some(board) = settings::channel(&data.db, guild, "starboard.channel").await? else {
        return Ok(());
    };
    let emoji = settings::get(&data.db, guild, "starboard.emoji").await?.unwrap_or_else(|| "⭐".into());
    if reaction.emoji != ReactionType::Unicode(emoji.trim().to_string()) || reaction.channel_id == board {
        return Ok(());
    }
    let threshold = settings::number(&data.db, guild, "starboard.threshold", 2).await?.max(1) as i64;
    let msg = reaction.message(&ctx.http).await?;
    let total = msg.reactions.iter().find(|r| r.reaction_type == reaction.emoji).map(|r| r.count as i64).unwrap_or(0);
    // The author's own star doesn't count. Checked when the reactors fit in one page (up to 100); a message with
    // more stars than that is far above any threshold, so one self-star doesn't matter.
    let author_starred = if (1..=100).contains(&total) {
        msg.reaction_users(&ctx.http, reaction.emoji.clone(), Some(100), None).await?.iter().any(|u| u.id == msg.author.id)
    } else {
        false
    };
    let stars = net_stars(total, author_starred);

    let g = guild.get() as i64;
    let m = msg.id.get() as i64;
    let existing = sqlx::query("SELECT board_message_id FROM starboard WHERE guild_id = ? AND source_message_id = ?").bind(g).bind(m).fetch_optional(&data.db).await?;
    let on_board = existing.is_some();
    let header = format!("⭐ **{stars}** <#{}>", msg.channel_id.get());
    match star_action(stars, threshold, on_board) {
        StarAction::Nothing => {}
        StarAction::Create => {
            // Claim the message first, so two quick reactions can't post it twice.
            let claimed = sqlx::query("INSERT OR IGNORE INTO starboard (guild_id, source_message_id, board_message_id, stars) VALUES (?, ?, 0, ?)")
                .bind(g)
                .bind(m)
                .bind(stars)
                .execute(&data.db)
                .await?
                .rows_affected()
                > 0;
            if claimed {
                match board.send_message(&ctx.http, CreateMessage::new().content(header).embed(board_embed(&msg, guild))).await {
                    Ok(posted) => {
                        sqlx::query("UPDATE starboard SET board_message_id = ? WHERE guild_id = ? AND source_message_id = ?").bind(posted.id.get() as i64).bind(g).bind(m).execute(&data.db).await?;
                    }
                    Err(e) => {
                        sqlx::query("DELETE FROM starboard WHERE guild_id = ? AND source_message_id = ?").bind(g).bind(m).execute(&data.db).await?;
                        return Err(e.into());
                    }
                }
            }
        }
        StarAction::Update => {
            let board_id: i64 = existing.map(|r| r.get("board_message_id")).unwrap_or(0);
            if board_id != 0 {
                let _ = board.edit_message(&ctx.http, MessageId::new(board_id as u64), EditMessage::new().content(header).embed(board_embed(&msg, guild))).await;
                sqlx::query("UPDATE starboard SET stars = ? WHERE guild_id = ? AND source_message_id = ?").bind(stars).bind(g).bind(m).execute(&data.db).await?;
            }
        }
        StarAction::Remove => {
            let board_id: i64 = existing.map(|r| r.get("board_message_id")).unwrap_or(0);
            if board_id != 0 {
                let _ = ChannelId::delete_message(board, &ctx.http, MessageId::new(board_id as u64)).await;
            }
            sqlx::query("DELETE FROM starboard WHERE guild_id = ? AND source_message_id = ?").bind(g).bind(m).execute(&data.db).await?;
        }
    }
    Ok(())
}

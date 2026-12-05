//! Phase 6: role menus. A menu is one message with a button per role. In `single` mode picking a role
//! removes the other menu roles; in `multi` mode each button toggles its role. Post menus with
//! `botctl rolemenu post` (see CLI.md). Buttons use the custom ID `rolemenu:<menu>:<role>`.

use std::collections::HashMap;

use anyhow::{Context as _, bail};
use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ChannelId, ComponentInteraction, CreateActionRow, CreateAllowedMentions, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateMessage, GuildId, Http, MessageId, RoleId,
    UserId,
};
use sqlx::{Row, SqlitePool};

use crate::{Data, Error};

const PREFIX: &str = "rolemenu:";
pub const MAX_ROLES: usize = 25;

/// Checks a list of role IDs for a menu: 1 to 25 of them, no repeats, no zeros.
pub fn validate_roles(roles: &[u64]) -> Result<(), String> {
    if roles.is_empty() {
        return Err("a menu needs at least one role".into());
    }
    if roles.len() > MAX_ROLES {
        return Err(format!("a menu can have at most {MAX_ROLES} roles"));
    }
    let mut seen = std::collections::HashSet::new();
    for r in roles {
        if *r == 0 || !seen.insert(*r) {
            return Err(format!("role ID {r} is zero or listed twice"));
        }
    }
    Ok(())
}

/// Accepts "single" or "multi".
pub fn validate_mode(mode: &str) -> Result<&'static str, String> {
    match mode {
        "single" => Ok("single"),
        "multi" => Ok("multi"),
        _ => Err("mode must be single or multi".into()),
    }
}

/// Posts a role menu and stores it. Returns the message ID.
pub async fn post(http: &Http, db: &SqlitePool, guild: GuildId, channel: ChannelId, mode: &str, roles: &[u64], title: &str) -> anyhow::Result<MessageId> {
    let mode = validate_mode(mode).map_err(|e| anyhow::anyhow!(e))?;
    validate_roles(roles).map_err(|e| anyhow::anyhow!(e))?;
    let title = title.trim();
    if title.is_empty() {
        bail!("a menu needs a title");
    }

    // Every role must exist in this server. The names become the button labels.
    let names: HashMap<RoleId, String> = guild.roles(http).await?.into_iter().map(|(id, r)| (id, r.name)).collect();
    for r in roles {
        if !names.contains_key(&RoleId::new(*r)) {
            bail!("role {r} is not in this server");
        }
    }

    sqlx::query("INSERT OR IGNORE INTO guilds (guild_id) VALUES (?)")
        .bind(guild.get() as i64)
        .execute(db)
        .await?;
    let menu = sqlx::query("INSERT INTO role_menus (guild_id, channel_id, title, mode) VALUES (?, ?, ?, ?)")
        .bind(guild.get() as i64)
        .bind(channel.get() as i64)
        .bind(title)
        .bind(mode)
        .execute(db)
        .await?
        .last_insert_rowid();
    for r in roles {
        sqlx::query("INSERT INTO role_menu_options (menu_id, role_id) VALUES (?, ?)")
            .bind(menu)
            .bind(*r as i64)
            .execute(db)
            .await?;
    }

    let rows: Vec<CreateActionRow> = roles
        .chunks(5)
        .map(|chunk| {
            CreateActionRow::Buttons(
                chunk
                    .iter()
                    .map(|r| {
                        let label: String = names[&RoleId::new(*r)].chars().take(80).collect();
                        CreateButton::new(format!("{PREFIX}{menu}:{r}")).label(label).style(ButtonStyle::Secondary)
                    })
                    .collect(),
            )
        })
        .collect();
    let note = if mode == "single" { "Pick one role." } else { "Click a role to add it. Click again to remove it." };
    let embed = CreateEmbed::new().title(title).description(note).colour(0x9b59b6);
    let posted = channel
        .send_message(http, CreateMessage::new().embed(embed).components(rows).allowed_mentions(CreateAllowedMentions::new()))
        .await?;
    sqlx::query("UPDATE role_menus SET message_id = ? WHERE id = ?")
        .bind(posted.id.get() as i64)
        .bind(menu)
        .execute(db)
        .await?;
    Ok(posted.id)
}

/// Handles a role button. Returns false for other buttons.
pub async fn on_button(ctx: &serenity::Context, data: &Data, click: &ComponentInteraction) -> Result<bool, Error> {
    let Some(rest) = click.data.custom_id.strip_prefix(PREFIX) else {
        return Ok(false);
    };
    let mut parts = rest.splitn(2, ':');
    let menu: i64 = parts.next().unwrap_or("").parse().unwrap_or(0);
    let role = RoleId::new(parts.next().unwrap_or("").parse().unwrap_or(0));
    let Some(guild) = click.guild_id else {
        return Ok(true);
    };
    click.create_response(&ctx.http, CreateInteractionResponse::Acknowledge).await?;

    let text = match apply(&ctx.http, data, guild, click.user.id, menu, role).await {
        Ok(t) => t,
        Err(e) => format!("Could not change your role: {e:#}"),
    };
    click
        .create_followup(&ctx.http, CreateInteractionResponseFollowup::new().content(text).ephemeral(true))
        .await?;
    Ok(true)
}

/// Adds or removes the clicked role for the member, following the menu's mode.
async fn apply(http: &Http, data: &Data, guild: GuildId, user: UserId, menu: i64, role: RoleId) -> anyhow::Result<String> {
    let menu_row = sqlx::query("SELECT mode FROM role_menus WHERE id = ? AND guild_id = ?")
        .bind(menu)
        .bind(guild.get() as i64)
        .fetch_optional(&data.db)
        .await?
        .context("this menu no longer exists")?;
    let mode: String = menu_row.get("mode");
    let options: Vec<RoleId> = sqlx::query("SELECT role_id FROM role_menu_options WHERE menu_id = ?")
        .bind(menu)
        .fetch_all(&data.db)
        .await?
        .iter()
        .map(|r| RoleId::new(r.get::<i64, _>("role_id") as u64))
        .collect();
    if !options.contains(&role) {
        bail!("that role is no longer on this menu");
    }
    let names: HashMap<RoleId, String> = guild.roles(http).await?.into_iter().map(|(id, r)| (id, r.name)).collect();
    let name = names.get(&role).cloned().unwrap_or_else(|| "the role".to_string());

    let mut member = guild.member(http, user).await?;
    if member.roles.contains(&role) {
        member.remove_role(http, role).await?;
        return Ok(format!("Removed {name}."));
    }
    if mode == "single" {
        for other in options.iter().filter(|r| **r != role && member.roles.contains(r)) {
            member.remove_role(http, *other).await?;
        }
    }
    member.add_role(http, role).await?;
    Ok(format!("Added {name}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_take_one_to_twenty_five_distinct_roles() {
        assert!(validate_roles(&[]).is_err());
        assert!(validate_roles(&[1, 2, 3]).is_ok());
        assert!(validate_roles(&[1, 1]).is_err());
        assert!(validate_roles(&[0]).is_err());
        let too_many: Vec<u64> = (1..=26).collect();
        assert!(validate_roles(&too_many).is_err());
        let max: Vec<u64> = (1..=25).collect();
        assert!(validate_roles(&max).is_ok());
    }

    #[test]
    fn mode_must_be_single_or_multi() {
        assert_eq!(validate_mode("single").unwrap(), "single");
        assert_eq!(validate_mode("multi").unwrap(), "multi");
        assert!(validate_mode("many").is_err());
    }
}

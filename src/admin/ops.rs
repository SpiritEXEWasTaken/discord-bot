//! The admin commands themselves. Every command validates its input and supports dry-run.

use anyhow::{Context as _, bail};
use poise::serenity_prelude as serenity;
use serde_json::{Value, json};
use serenity::builder::{CreateChannel, CreateMessage, EditChannel, EditRole};

use serenity::http::{LightMethod, Request as HttpRequest, Route};

use serenity::{Channel, ChannelId, ChannelType, GuildId, PermissionOverwrite, PermissionOverwriteType, Permissions, Role, RoleId, UserId};

use super::{AdminState, Request};

const MAX_LOG_LINES: u64 = 500;

pub async fn run(st: &AdminState, req: &Request) -> anyhow::Result<Value> {
    let a = &req.args;
    let dry = req.dry_run;
    match req.cmd.as_str() {
        "status" => status(st).await,
        "channels.list" => channels_list(st, a).await,
        "channels.create" => channels_create(st, a, dry).await,
        "channels.delete" => channels_delete(st, req).await,
        "roles.list" => roles_list(st, a).await,
        "roles.create" => roles_create(st, a, dry).await,
        "roles.delete" => roles_delete(st, req).await,
        "message.send" => message_send(st, a, dry).await,
        "config.get" => config_get(st, a).await,
        "config.set" => config_set(st, a, dry).await,
        "logs.tail" => logs_tail(st, a),
        "verify.post" => verify_post(st, a, dry).await,
        "automod.slurs" => automod_slurs(st, a, dry).await,
        "channels.rename" => channels_rename(st, a, dry).await,
        "message.pin" => message_pin(st, a, dry).await,
        "message.delete" => message_delete(st, req).await,
        "sticky.set" => {
            let content = crate::sticky::clean_content(str_arg(a, "content")?).map_err(|e| anyhow::anyhow!(e))?;
            if dry {
                return Ok(json!({ "dry_run": true, "would_set_sticky_chars": content.chars().count() }));
            }
            let guild = GuildId::new(id_arg(a, "guild")?);
            let channel = ChannelId::new(id_arg(a, "channel")?);
            let id = crate::sticky::set(&st.http, &st.db, guild, channel, &content).await?;
            Ok(json!({ "posted": id.get() }))
        }
        "sticky.remove" => {
            let channel = ChannelId::new(id_arg(a, "channel")?);
            if dry {
                return Ok(json!({ "dry_run": true, "would_remove_sticky_in": channel.get() }));
            }
            Ok(json!({ "removed": crate::sticky::remove(&st.http, &st.db, channel).await? }))
        }
        "sticky.list" => {
            let guild = GuildId::new(id_arg(a, "guild")?);
            let rows = crate::sticky::list(&st.db, guild).await?;
            Ok(Value::Array(rows.into_iter().map(|(c, t)| json!({ "channel": c, "text": t })).collect()))
        }
        "channels.overwrite" => channels_overwrite(st, a, dry).await,
        "roles.permissions" => roles_permissions(st, a, dry).await,
        "roles.position" => roles_position(st, a, dry).await,
        "roles.edit" => roles_edit(st, a, dry).await,
        "mod.run" => super::moderation::run(st, req).await,
        "ticket.panel" => {
            let channel = ChannelId::new(id_arg(a, "channel")?);
            let posted = crate::tickets::post_panel(&st.http, channel).await?;
            Ok(json!({ "posted": posted.id.get() }))
        }
        "rolemenu.post" => {
            let guild = GuildId::new(id_arg(a, "guild")?);
            let channel = ChannelId::new(id_arg(a, "channel")?);
            let mode = a.get("mode").and_then(Value::as_str).unwrap_or("multi");
            let roles: Vec<u64> = a
                .get("roles")
                .and_then(Value::as_str)
                .unwrap_or("")
                .split(',')
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().parse::<u64>().context("roles must be comma-separated role IDs"))
                .collect::<anyhow::Result<_>>()?;
            let title = a.get("title").and_then(Value::as_str).unwrap_or("Roles");
            let posted = crate::rolemenu::post(&st.http, &st.db, guild, channel, mode, &roles, title).await?;
            Ok(json!({ "posted": posted.get() }))
        }
        "xp.reward.add" | "xp.reward.remove" => {
            super::progress::run(st, req.cmd.as_str(), a).await
        }
        "raid.lift" => {
            let guild = GuildId::new(id_arg(a, "guild")?);
            let lifted = crate::security::raid::lift(&st.http, &st.db, guild, None).await?;
            Ok(json!({ "lifted": lifted }))
        }
        "roles.style" => roles_style(st, a, dry).await,
        "members.role_add" => member_role(st, a, dry, true).await,
        "members.role_remove" => member_role(st, a, dry, false).await,
        other => bail!("unknown command: {other}"),
    }
}

// ---- argument helpers -------------------------------------------------------

/// Discord IDs may arrive as JSON numbers or strings (strings are safer for big numbers).
fn id_arg(a: &Value, key: &str) -> anyhow::Result<u64> {
    match a.get(key) {
        Some(Value::Number(n)) => n.as_u64().with_context(|| format!("{key} must be a positive integer")),
        Some(Value::String(s)) => s.trim().parse::<u64>().with_context(|| format!("{key} must be a numeric ID")),
        _ => bail!("missing argument: {key}"),
    }
}

fn str_arg<'a>(a: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    a.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .with_context(|| format!("missing argument: {key}"))
}

fn name_arg(a: &Value) -> anyhow::Result<&str> {
    let name = str_arg(a, "name")?;
    if name.chars().count() > 100 {
        bail!("name must be 100 characters or fewer");
    }
    Ok(name)
}

/// Config keys: lowercase letters, digits, '_' and '.', up to 64 characters.
fn config_key(a: &Value) -> anyhow::Result<&str> {
    let key = str_arg(a, "key")?;
    let ok = key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.');
    if !ok {
        bail!("key must use only a-z, 0-9, '_' and '.', max 64 characters");
    }
    Ok(key)
}

// ---- commands ---------------------------------------------------------------

async fn status(st: &AdminState) -> anyhow::Result<Value> {
    let me = st.http.get_current_user().await?;
    Ok(json!({ "bot": me.name, "uptime_secs": st.started.elapsed().as_secs() }))
}

async fn channels_list(st: &AdminState, a: &Value) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let mut list: Vec<Value> = guild
        .channels(&st.http)
        .await?
        .values()
        .map(|c| json!({ "id": c.id.get(), "name": c.name, "kind": format!("{:?}", c.kind) }))
        .collect();
    list.sort_by(|x, y| x["name"].as_str().cmp(&y["name"].as_str()));
    Ok(Value::Array(list))
}

async fn channels_create(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let name = name_arg(a)?;
    let kind = match a.get("kind").and_then(Value::as_str).unwrap_or("text") {
        "text" => ChannelType::Text,
        "voice" => ChannelType::Voice,
        "category" => ChannelType::Category,
        other => bail!("kind must be text, voice or category (got {other})"),
    };
    let kind_name = format!("{kind:?}");
    let mut builder = CreateChannel::new(name).kind(kind);
    if a.get("category").is_some() {
        builder = builder.category(ChannelId::new(id_arg(a, "category")?));
    }
    // private_to: hide the channel from everyone, then show it to the listed roles only.
    if let Some(roles) = a.get("private_to").and_then(Value::as_array) {
        let mut overwrites = vec![PermissionOverwrite {
            allow: Permissions::empty(),
            deny: Permissions::VIEW_CHANNEL,
            kind: PermissionOverwriteType::Role(RoleId::new(guild.get())), // @everyone shares the server's ID
        }];
        for r in roles {
            let id = match r {
                Value::String(s) => s.trim().parse::<u64>().context("private_to needs role IDs")?,
                Value::Number(n) => n.as_u64().context("private_to needs role IDs")?,
                _ => bail!("private_to needs role IDs"),
            };
            overwrites.push(PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Role(RoleId::new(id)),
            });
        }
        builder = builder.permissions(overwrites);
    }
    if dry {
        return Ok(json!({ "dry_run": true, "would_create": { "name": name, "kind": kind_name } }));
    }
    let made = guild.create_channel(&st.http, builder).await?;
    Ok(json!({ "id": made.id.get(), "name": made.name }))
}

async fn channels_delete(st: &AdminState, req: &Request) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(&req.args, "channel")?);
    let name = match channel.to_channel(&st.http).await? {
        Channel::Guild(c) => c.name,
        _ => bail!("that ID is not a server channel"),
    };
    if req.dry_run {
        return Ok(json!({ "dry_run": true, "would_delete": { "id": channel.get(), "name": name } }));
    }
    if !req.confirm {
        bail!("deleting #{name} needs --confirm");
    }
    channel.delete(&st.http).await?;
    Ok(json!({ "deleted": { "id": channel.get(), "name": name } }))
}

async fn roles_list(st: &AdminState, a: &Value) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let mut list: Vec<Value> = guild
        .roles(&st.http)
        .await?
        .values()
        .map(|r| json!({ "id": r.id.get(), "name": r.name, "managed": r.managed, "position": r.position }))
        .collect();
    list.sort_by(|x, y| x["name"].as_str().cmp(&y["name"].as_str()));
    Ok(Value::Array(list))
}

async fn roles_create(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let name = name_arg(a)?;
    if dry {
        return Ok(json!({ "dry_run": true, "would_create": { "name": name } }));
    }
    let role = guild.create_role(&st.http, EditRole::new().name(name)).await?;
    Ok(json!({ "id": role.id.get(), "name": role.name }))
}

async fn roles_delete(st: &AdminState, req: &Request) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(&req.args, "guild")?);
    let role = RoleId::new(id_arg(&req.args, "role")?);
    let name = guild
        .roles(&st.http)
        .await?
        .get(&role)
        .map(|r| r.name.clone())
        .context("that role is not in this server")?;
    if req.dry_run {
        return Ok(json!({ "dry_run": true, "would_delete": { "id": role.get(), "name": name } }));
    }
    if !req.confirm {
        bail!("deleting role @{name} needs --confirm");
    }
    guild.delete_role(&st.http, role).await?;
    Ok(json!({ "deleted": { "id": role.get(), "name": name } }))
}

async fn message_send(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(a, "channel")?);
    let content = str_arg(a, "content")?;
    let len = content.chars().count();
    if len > 2000 {
        bail!("content must be 2000 characters or fewer");
    }
    if dry {
        return Ok(json!({ "dry_run": true, "would_send_chars": len }));
    }
    let msg = channel.send_message(&st.http, CreateMessage::new().content(content)).await?;
    Ok(json!({ "message_id": msg.id.get() }))
}

async fn config_get(st: &AdminState, a: &Value) -> anyhow::Result<Value> {
    let guild = i64::try_from(id_arg(a, "guild")?)?;
    let key = config_key(a)?;
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM guild_settings WHERE guild_id = ? AND key = ?")
            .bind(guild)
            .bind(key)
            .fetch_optional(&st.db)
            .await?;
    Ok(json!({ "key": key, "value": row.map(|r| r.0) }))
}

async fn config_set(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = i64::try_from(id_arg(a, "guild")?)?;
    let key = config_key(a)?;
    let value = str_arg(a, "value")?;
    if value.len() > 1000 {
        bail!("value must be 1000 characters or fewer");
    }
    if dry {
        return Ok(json!({ "dry_run": true, "would_set": { "key": key, "value": value } }));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO guilds (guild_id) VALUES (?) ON CONFLICT(guild_id) DO NOTHING")
        .bind(guild)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO guild_settings (guild_id, key, value) VALUES (?, ?, ?)
         ON CONFLICT(guild_id, key) DO UPDATE SET value = excluded.value",
    )
    .bind(guild)
    .bind(key)
    .bind(value)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(json!({ "key": key, "value": value }))
}

/// Permission names used in botctl (comma-separated). Only the moderation and basic chat set is supported.
fn perms_arg(a: &Value, key: &str) -> anyhow::Result<Permissions> {
    let mut perms = Permissions::empty();
    let Some(text) = a.get(key).and_then(Value::as_str) else {
        return Ok(perms);
    };
    for name in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        perms |= match name.to_ascii_uppercase().as_str() {
            "VIEW_CHANNEL" => Permissions::VIEW_CHANNEL,
            "SEND_MESSAGES" => Permissions::SEND_MESSAGES,
            "READ_MESSAGE_HISTORY" => Permissions::READ_MESSAGE_HISTORY,
            "EMBED_LINKS" => Permissions::EMBED_LINKS,
            "ATTACH_FILES" => Permissions::ATTACH_FILES,
            "ADD_REACTIONS" => Permissions::ADD_REACTIONS,
            "MANAGE_MESSAGES" => Permissions::MANAGE_MESSAGES,
            "MANAGE_NICKNAMES" => Permissions::MANAGE_NICKNAMES,
            "MANAGE_THREADS" => Permissions::MANAGE_THREADS,
            "KICK_MEMBERS" => Permissions::KICK_MEMBERS,
            "BAN_MEMBERS" => Permissions::BAN_MEMBERS,
            "MODERATE_MEMBERS" => Permissions::MODERATE_MEMBERS,
            "VIEW_AUDIT_LOG" => Permissions::VIEW_AUDIT_LOG,
            "MUTE_MEMBERS" => Permissions::MUTE_MEMBERS,
            "DEAFEN_MEMBERS" => Permissions::DEAFEN_MEMBERS,
            "MOVE_MEMBERS" => Permissions::MOVE_MEMBERS,
            "CONNECT" => Permissions::CONNECT,
            "SPEAK" => Permissions::SPEAK,
            "ADMINISTRATOR" => Permissions::ADMINISTRATOR,
            "MENTION_EVERYONE" => Permissions::MENTION_EVERYONE,
            other => bail!("unknown permission: {other}"),
        };
    }
    Ok(perms)
}

/// Sets the whole role order in one request. `order` lists every role except @everyone, top to bottom.
async fn roles_position(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let order: Vec<u64> = str_arg(a, "order")?
        .split(',')
        .map(|s| s.trim().parse::<u64>().context("order must be comma-separated role IDs"))
        .collect::<anyhow::Result<_>>()?;
    let plan = position_plan(&order)?;

    // The list must be exactly the guild's roles minus @everyone, so no role is left out or moved by accident.
    let current = guild.roles(&st.http).await?;
    let mut expected: Vec<u64> = current.keys().map(|r| r.get()).filter(|id| *id != guild.get()).collect();
    expected.sort_unstable();
    let mut given = order.clone();
    given.sort_unstable();
    if expected != given {
        let missing: Vec<u64> = expected.iter().copied().filter(|id| !given.contains(id)).collect();
        let extra: Vec<u64> = given.iter().copied().filter(|id| !expected.contains(id)).collect();
        bail!("order must list every role except @everyone once (missing {missing:?}, unknown {extra:?})");
    }

    let plan_json: Vec<Value> = plan.iter().map(|(id, pos)| json!({ "id": id, "position": pos })).collect();
    if dry {
        return Ok(json!({ "dry_run": true, "plan": plan_json }));
    }
    // One PATCH with every role's position, so Discord doesn't reorder them one move at a time.
    let body = serde_json::to_vec(&plan_json)?;
    let req = HttpRequest::new(Route::GuildRoles { guild_id: guild }, LightMethod::Patch).body(Some(body));
    let roles: Vec<Role> = st.http.fire(req).await?;
    let list: Vec<Value> = roles
        .iter()
        .map(|r| json!({ "id": r.id.get(), "name": r.name, "position": r.position }))
        .collect();
    Ok(Value::Array(list))
}

/// Parses "#RRGGBB" or "RRGGBB" into a colour value (0 means no colour, so it is refused here).
fn parse_hex_color(text: &str) -> anyhow::Result<u32> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("colour must be six hex digits, like #3498DB");
    }
    Ok(u32::from_str_radix(hex, 16)?)
}

/// Changes a role's name, colour or hoist (show separately in the member list). At least one is needed.
async fn roles_style(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let role = RoleId::new(id_arg(a, "role")?);
    let name = a.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let colour = match a.get("color").and_then(Value::as_str) {
        Some(hex) => Some(parse_hex_color(hex)?),
        None => None,
    };
    let hoist = a.get("hoist").and_then(Value::as_bool);
    if name.is_none() && colour.is_none() && hoist.is_none() {
        bail!("give a name, a colour or hoist to change");
    }
    if let Some(n) = name {
        if n.chars().count() > 100 {
            bail!("name must be 100 characters or fewer");
        }
    }
    if dry {
        return Ok(json!({ "dry_run": true, "role": role.get(), "name": name, "color": colour, "hoist": hoist }));
    }
    let mut edit = EditRole::new();
    if let Some(n) = name {
        edit = edit.name(n);
    }
    if let Some(c) = colour {
        edit = edit.colour(c);
    }
    if let Some(h) = hoist {
        edit = edit.hoist(h);
    }
    let updated = guild.edit_role(&st.http, role, edit).await?;
    Ok(json!({ "id": updated.id.get(), "name": updated.name, "color": updated.colour.0, "hoist": updated.hoist }))
}

/// Adds `allow` and removes `deny` bits on a role, leaving every other bit as it is
/// (including bits this build has no name for).
fn apply_bits(old: u64, allow: u64, deny: u64) -> anyhow::Result<u64> {
    if allow & deny != 0 {
        bail!("a permission cannot be both allowed and denied");
    }
    Ok((old | allow) & !deny)
}

/// Edits named permissions on one role. Reads the raw bits first, so unknown bits are kept.
async fn roles_edit(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let role = RoleId::new(id_arg(a, "role")?);
    let allow = perms_arg(a, "allow")?.bits();
    let deny = perms_arg(a, "deny")?.bits();
    if allow == 0 && deny == 0 {
        bail!("give --allow or --deny with at least one permission");
    }
    let raw: Vec<Value> = st.http.fire(HttpRequest::new(Route::GuildRoles { guild_id: guild }, LightMethod::Get)).await?;
    let entry = raw
        .iter()
        .find(|r| r["id"].as_str() == Some(&role.get().to_string()))
        .context("role not found in this guild")?;
    let old: u64 = entry["permissions"].as_str().unwrap_or("0").parse().context("bad permissions value from Discord")?;
    let new = apply_bits(old, allow, deny)?;
    if dry {
        return Ok(json!({ "dry_run": true, "role": role.get(), "before": old, "after": new }));
    }
    let body = serde_json::to_vec(&json!({ "permissions": new.to_string() }))?;
    let req = HttpRequest::new(Route::GuildRole { guild_id: guild, role_id: role }, LightMethod::Patch).body(Some(body));
    let _: Value = st.http.fire(req).await?;
    Ok(json!({ "role": role.get(), "before": old, "after": new }))
}

/// Turns a top-to-bottom list of role IDs into (id, position) pairs: the first is highest, the last is 1.
/// Position 0 is @everyone, so it is never used here.
fn position_plan(order: &[u64]) -> anyhow::Result<Vec<(u64, u16)>> {
    if order.is_empty() {
        bail!("order must list at least one role");
    }
    let n = u16::try_from(order.len()).context("too many roles")?;
    let mut seen = std::collections::HashSet::new();
    for id in order {
        if *id == 0 || !seen.insert(*id) {
            bail!("order has an invalid or repeated role ID: {id}");
        }
    }
    Ok(order.iter().enumerate().map(|(i, id)| (*id, n - i as u16)).collect())
}

/// Gives (add = true) or removes a role from one member. Used for level roles such as Owners.
async fn member_role(st: &AdminState, a: &Value, dry: bool, add: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let user = UserId::new(id_arg(a, "user")?);
    let role = RoleId::new(id_arg(a, "role")?);
    if dry {
        return Ok(json!({ "dry_run": true, "guild": guild.get(), "user": user.get(), "role": role.get(), "add": add }));
    }
    if add {
        st.http.add_member_role(guild, user, role, Some("botctl")).await?;
    } else {
        st.http.remove_member_role(guild, user, role, Some("botctl")).await?;
    }
    Ok(json!({ "guild": guild.get(), "user": user.get(), "role": role.get(), "added": add }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_permission_names() {
        let p = perms_arg(&json!({ "permissions": "administrator, speak" }), "permissions").unwrap();
        assert_eq!(p, Permissions::ADMINISTRATOR | Permissions::SPEAK);
    }

    #[test]
    fn rejects_unknown_permission_names() {
        assert!(perms_arg(&json!({ "permissions": "SPEAK,ROOT" }), "permissions").is_err());
    }

    #[test]
    fn position_plan_gives_first_role_the_highest_position() {
        assert_eq!(position_plan(&[30, 20, 10]).unwrap(), vec![(30, 3), (20, 2), (10, 1)]);
    }

    #[test]
    fn position_plan_rejects_repeats_zero_and_empty() {
        assert!(position_plan(&[1, 2, 1]).is_err());
        assert!(position_plan(&[1, 0]).is_err());
        assert!(position_plan(&[]).is_err());
    }

    #[test]
    fn apply_bits_keeps_unknown_bits_and_changes_only_named_ones() {
        let unknown = 1u64 << 47;
        let old = unknown | (1 << 17) | (1 << 10);
        // Remove MENTION_EVERYONE (bit 17), add SPEAK (bit 21).
        let new = apply_bits(old, 1 << 21, 1 << 17).unwrap();
        assert_eq!(new, unknown | (1 << 21) | (1 << 10));
    }

    #[test]
    fn parses_hex_colours_with_or_without_hash() {
        assert_eq!(parse_hex_color("#3498DB").unwrap(), 0x3498DB);
        assert_eq!(parse_hex_color("e74c3c").unwrap(), 0xE74C3C);
    }

    #[test]
    fn rejects_bad_hex_colours() {
        assert!(parse_hex_color("#3498").is_err());
        assert!(parse_hex_color("#GGGGGG").is_err());
        assert!(parse_hex_color("").is_err());
    }

    #[test]
    fn apply_bits_rejects_allow_and_deny_of_the_same_permission() {
        assert!(apply_bits(0, 1 << 17, 1 << 17).is_err());
    }

    #[test]
    fn missing_permission_list_is_empty() {
        assert_eq!(perms_arg(&json!({}), "permissions").unwrap(), Permissions::empty());
    }
}

async fn message_delete(st: &AdminState, req: &Request) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(&req.args, "channel")?);
    let message = serenity::MessageId::new(id_arg(&req.args, "message")?);
    if req.dry_run {
        return Ok(json!({ "dry_run": true, "would_delete": message.get() }));
    }
    if !req.confirm {
        bail!("deleting a message needs --confirm");
    }
    channel.delete_message(&st.http, message).await?;
    Ok(json!({ "deleted": message.get() }))
}

async fn message_pin(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(a, "channel")?);
    let message = serenity::MessageId::new(id_arg(a, "message")?);
    if dry {
        return Ok(json!({ "dry_run": true, "would_pin": message.get() }));
    }
    channel.pin(&st.http, message).await?;
    Ok(json!({ "pinned": message.get() }))
}

async fn channels_rename(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(a, "channel")?);
    let name = name_arg(a)?;
    if dry {
        return Ok(json!({ "dry_run": true, "would_rename_to": name }));
    }
    let edited = channel.edit(&st.http, EditChannel::new().name(name)).await?;
    Ok(json!({ "id": edited.id.get(), "name": edited.name }))
}

/// Sets a role's allow/deny overwrite on one channel (or category).
async fn channels_overwrite(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let channel = ChannelId::new(id_arg(a, "channel")?);
    let role = RoleId::new(id_arg(a, "role")?);
    let allow = perms_arg(a, "allow")?;
    let deny = perms_arg(a, "deny")?;
    if dry {
        return Ok(json!({ "dry_run": true, "channel": channel.get(), "role": role.get(), "allow": allow.bits(), "deny": deny.bits() }));
    }
    channel
        .create_permission(
            &st.http,
            PermissionOverwrite { allow, deny, kind: PermissionOverwriteType::Role(role) },
        )
        .await?;
    Ok(json!({ "channel": channel.get(), "role": role.get(), "ok": true }))
}

/// Replaces a role's permissions with exactly the listed set.
async fn roles_permissions(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let role = RoleId::new(id_arg(a, "role")?);
    let perms = perms_arg(a, "permissions")?;
    if dry {
        return Ok(json!({ "dry_run": true, "role": role.get(), "permissions": perms.bits() }));
    }
    let edited = guild.edit_role(&st.http, role, EditRole::new().permissions(perms)).await?;
    Ok(json!({ "role": edited.id.get(), "name": edited.name }))
}

/// Creates Discord's built-in Slurs keyword rule (Discord maintains the word list, not this repo).
/// Exempt roles come from automod.exempt_roles; matches are blocked and alerted to modlog.channel.
async fn automod_slurs(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    use serenity::automod::{Action, KeywordPresetType, Trigger};
    use serenity::builder::EditAutoModRule;
    use serenity::automod::EventType as AutoModEventType;

    let guild = GuildId::new(id_arg(a, "guild")?);
    const RULE_NAME: &str = "Block slurs (Discord preset)";
    let existing = guild.automod_rules(&st.http).await?.into_iter().find(|r| r.name == RULE_NAME);
    if let Some(rule) = existing {
        return Ok(json!({ "already_exists": true, "rule_id": rule.id.get() }));
    }
    let exempt: Vec<RoleId> = crate::security::settings::ids(&st.db, guild, "automod.exempt_roles")
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .into_iter()
        .map(RoleId::new)
        .collect();
    let alert = crate::security::settings::channel(&st.db, guild, "modlog.channel")
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if dry {
        return Ok(json!({ "dry_run": true, "would_create": RULE_NAME, "exempt_roles": exempt.len(), "alert_channel": alert.map(|c| c.get()) }));
    }
    let mut actions = vec![Action::BlockMessage { custom_message: None }];
    if let Some(channel) = alert {
        actions.push(Action::Alert(channel));
    }
    let rule = guild
        .create_automod_rule(
            &st.http,
            EditAutoModRule::new()
                .name(RULE_NAME)
                .event_type(AutoModEventType::MessageSend)
                .trigger(Trigger::KeywordPreset {
                    presets: vec![KeywordPresetType::Slurs],
                    allow_list: vec![],
                })
                .actions(actions)
                .exempt_roles(exempt)
                .enabled(true),
        )
        .await?;
    Ok(json!({ "rule_id": rule.id.get(), "name": rule.name }))
}

/// Posts the verification panel in the server's verify.channel.
async fn verify_post(st: &AdminState, a: &Value, dry: bool) -> anyhow::Result<Value> {
    let guild = GuildId::new(id_arg(a, "guild")?);
    let setting = crate::security::settings::channel(&st.db, guild, "verify.channel")
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let Some(channel) = setting else {
        bail!("verify.channel is not set (botctl config set <guild> verify.channel <id>)");
    };
    if dry {
        return Ok(json!({ "dry_run": true, "would_post_in": channel.get() }));
    }
    let msg = crate::security::verify::post_panel(&st.http, channel).await?;
    Ok(json!({ "message_id": msg.id.get(), "channel": channel.get() }))
}

fn logs_tail(st: &AdminState, a: &Value) -> anyhow::Result<Value> {
    let n = a
        .get("lines")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .min(MAX_LOG_LINES) as usize;
    // Daily files are named discord-bot.<date>.log, so the newest is the largest name.
    let newest = std::fs::read_dir(&st.log_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("discord-bot"))
        .max_by_key(|e| e.file_name());
    let Some(entry) = newest else {
        return Ok(Value::Array(vec![]));
    };
    let text = std::fs::read_to_string(entry.path())?;
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    Ok(json!(lines[start..].to_vec()))
}

//! botctl `mod` commands. They use the same actions as the slash commands, with no moderator (the owner's
//! console). The rank check still applies to the bot and the server owner. Destructive actions need --confirm,
//! and a purge that scans more than 100 messages needs --confirm too (it is a mass action).

use anyhow::{Context as _, anyhow, bail};
use poise::serenity_prelude as serenity;
use serde_json::{Value, json};
use serenity::{ChannelId, GuildId, UserId};

use super::{AdminState, Request};
use crate::moderation::{actions, cases, rules};

/// Actions that remove members or messages. They need --confirm.
const DESTRUCTIVE: &[&str] = &["kick", "ban", "tempban", "softban", "purge", "clear"];

fn str_of<'a>(a: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    a.get(key).and_then(Value::as_str).with_context(|| format!("missing argument: {key}"))
}

fn num_of(a: &Value, key: &str) -> anyhow::Result<u64> {
    match a.get(key) {
        Some(Value::Number(n)) => n.as_u64().with_context(|| format!("{key} must be a positive number")),
        Some(Value::String(s)) => s.trim().parse().with_context(|| format!("{key} must be a number")),
        _ => bail!("missing argument: {key}"),
    }
}

fn user_of(a: &Value, key: &str) -> anyhow::Result<UserId> {
    Ok(UserId::new(rules::parse_snowflake(&num_of(a, key)?.to_string()).map_err(|e| anyhow!(e))?))
}

fn channel_of(a: &Value, key: &str) -> anyhow::Result<ChannelId> {
    Ok(ChannelId::new(num_of(a, key)?))
}

fn reason_of(a: &Value) -> anyhow::Result<String> {
    let text = a.get("reason").and_then(Value::as_str).unwrap_or("");
    rules::clean_reason(text).map_err(|e| anyhow!(e))
}

fn duration_of(a: &Value, limit: u64) -> anyhow::Result<u64> {
    let secs = rules::parse_duration(str_of(a, "duration")?).map_err(|e| anyhow!(e))?;
    if secs > limit {
        bail!("duration is too long for this action");
    }
    Ok(secs)
}

fn outcome(o: actions::Outcome) -> Value {
    json!({ "case": o.case_no, "text": o.text })
}

fn case_json(c: &cases::Case) -> Value {
    json!({
        "case": c.case_no,
        "kind": c.kind,
        "target": c.target_id,
        "moderator": c.moderator_id,
        "reason": c.reason,
        "created_at": c.created_at,
        "expires_at": c.expires_at,
        "active": c.active,
    })
}

/// Runs one `mod.run` request. `args.action` picks the action.
pub async fn run(st: &AdminState, req: &Request) -> anyhow::Result<Value> {
    let a = &req.args;
    let action = str_of(a, "action")?;
    let http: &serenity::http::Http = &st.http;
    let db = &st.db;
    let dry = req.dry_run;
    if action == "clear" {
        // --dry-run only counts, so it needs no --confirm.
        let window = rules::parse_clear_window(str_of(a, "window")?).map_err(|e| anyhow!(e))?;
        if !dry && !req.confirm {
            bail!("clear needs --confirm (try --dry-run first)");
        }
        let r = actions::clear(http, db, GuildId::new(num_of(a, "guild")?), None, channel_of(a, "channel")?, window, dry, "Cleared from botctl").await?;
        return Ok(json!({ "dry_run": dry, "scanned": r.scanned, "deleted": r.deleted, "pinned_kept": r.pinned_kept, "failed": r.failed }));
    }
    if DESTRUCTIVE.contains(&action) && !req.confirm {
        bail!("{action} needs --confirm");
    }

    // Reads never change anything, so they run even in dry-run.
    match action {
        "case.view" => {
            let guild = GuildId::new(num_of(a, "guild")?);
            let number = num_of(a, "number")? as i64;
            return Ok(match cases::get(db, guild.get(), number).await? {
                Some(c) => case_json(&c),
                None => json!({ "error": format!("no case {number}") }),
            });
        }
        "strikes.clear" => {
            let guild = GuildId::new(num_of(a, "guild")?);
            let user = user_of(a, "user")?;
            let cleared = cases::clear_strikes(db, guild.get(), user.get()).await?;
            return Ok(json!({ "user": user.get(), "cleared": cleared }));
        }
        "history" => {
            let guild = GuildId::new(num_of(a, "guild")?);
            let user = user_of(a, "user")?;
            let list = cases::history(db, guild.get(), user.get(), 50).await?;
            return Ok(Value::Array(list.iter().map(case_json).collect()));
        }
        _ => {}
    }

    let guild = GuildId::new(num_of(a, "guild")?);
    if dry {
        return Ok(json!({ "dry_run": true, "action": action }));
    }
    let result = match action {
        "warn" => actions::warn(http, db, guild, None, user_of(a, "user")?, &reason_of(a)?).await?,
        "timeout" => {
            let secs = duration_of(a, rules::MAX_TIMEOUT_SECS)?;
            actions::timeout(http, db, guild, None, user_of(a, "user")?, secs, &reason_of(a)?).await?
        }
        "kick" => actions::kick(http, db, guild, None, user_of(a, "user")?, &reason_of(a)?).await?,
        "ban" => actions::ban(http, db, guild, None, user_of(a, "user")?, &reason_of(a)?).await?,
        "tempban" => {
            let secs = duration_of(a, rules::MAX_TEMPBAN_SECS)?;
            actions::tempban(http, db, guild, None, user_of(a, "user")?, secs, &reason_of(a)?).await?
        }
        "unban" => actions::unban(http, db, guild, None, user_of(a, "user")?, &reason_of(a)?).await?,
        "softban" => actions::softban(http, db, guild, None, user_of(a, "user")?, &reason_of(a)?).await?,
        "nick" => {
            let nick = a.get("nickname").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let reason = reason_of(a)?;
            actions::nickname(http, db, guild, None, user_of(a, "user")?, nick, &reason).await?
        }
        "slowmode" => {
            let secs = num_of(a, "seconds")?;
            let secs = u16::try_from(secs).map_err(|_| anyhow!("slowmode can be at most 21600 seconds"))?;
            actions::slowmode(http, db, guild, None, channel_of(a, "channel")?, secs).await?
        }
        "lock" => actions::set_locked(http, db, guild, None, channel_of(a, "channel")?, true).await?,
        "unlock" => actions::set_locked(http, db, guild, None, channel_of(a, "channel")?, false).await?,
        "purge" => {
            let tokens: Vec<&str> = a
                .get("filter")
                .and_then(Value::as_array)
                .map(|v| v.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let filter = rules::PurgeFilter::from_tokens(&tokens).map_err(|e| anyhow!(e))?;
            let scan = num_of(a, "scan")? as usize;
            actions::purge(
                http,
                db,
                guild,
                None,
                channel_of(a, "channel")?,
                scan,
                &filter,
                req.confirm,
                "Purged from botctl",
            )
            .await?
        }
        "case.reason" => {
            let number = num_of(a, "number")? as i64;
            let reason = reason_of(a)?;
            if !cases::edit_reason(db, guild.get(), number, 0, &reason).await? {
                bail!("no case {number}");
            }
            return Ok(json!({ "case": number, "reason": reason }));
        }
        other => bail!("unknown moderation action: {other}"),
    };
    Ok(outcome(result))
}

//! botctl commands for Phase 7: level role rewards.

use anyhow::{Context as _, bail};
use serde_json::{Value, json};


use super::AdminState;

fn num(a: &Value, key: &str) -> anyhow::Result<i64> {
    match a.get(key) {
        Some(Value::Number(n)) => n.as_i64().with_context(|| format!("{key} must be a whole number")),
        Some(Value::String(s)) => s.trim().parse().with_context(|| format!("{key} must be a whole number")),
        _ => bail!("missing argument: {key}"),
    }
}

fn text(a: &Value, key: &str) -> anyhow::Result<String> {
    a.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).with_context(|| format!("missing argument: {key}"))
}

/// Runs one of: xp.reward.add, xp.reward.remove.
pub async fn run(st: &AdminState, cmd: &str, a: &Value) -> anyhow::Result<Value> {
    let guild = num(a, "guild")?;
    match cmd {
        "xp.reward.add" => {
            let level = num(a, "level")?;
            if level < 1 {
                bail!("level must be 1 or more");
            }
            let role = num(a, "role")?;
            sqlx::query("INSERT OR IGNORE INTO xp_rewards (guild_id, level, role_id) VALUES (?, ?, ?)")
                .bind(guild)
                .bind(level)
                .bind(role)
                .execute(&st.db)
                .await?;
            Ok(json!({ "level": level, "role": role, "added": true }))
        }
        "xp.reward.remove" => {
            let level = num(a, "level")?;
            let role = num(a, "role")?;
            let done = sqlx::query("DELETE FROM xp_rewards WHERE guild_id = ? AND level = ? AND role_id = ?")
                .bind(guild)
                .bind(level)
                .bind(role)
                .execute(&st.db)
                .await?;
            Ok(json!({ "removed": done.rows_affected() }))
        }
        other => bail!("unknown command: {other}"),
    }
}


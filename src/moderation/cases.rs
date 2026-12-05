//! Moderation cases in SQLite. Every action gets a case number, unique per guild. Reasons can be edited,
//! but each edit is kept in `case_edits`, so the record never changes silently.

use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub case_no: i64,
    pub kind: String,
    pub target_id: i64,
    pub moderator_id: i64,
    pub reason: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub active: bool,
}

fn from_row(row: &sqlx::sqlite::SqliteRow) -> Case {
    Case {
        case_no: row.get("case_no"),
        kind: row.get("kind"),
        target_id: row.get("target_id"),
        moderator_id: row.get("moderator_id"),
        reason: row.get("reason"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        active: row.get::<i64, _>("active") != 0,
    }
}

/// Stores a new case and returns its number. `expires_in_secs` sets an expiry from now (timeouts, tempbans).
pub async fn create(
    db: &SqlitePool,
    guild: u64,
    kind: &str,
    target: u64,
    moderator: u64,
    reason: &str,
    expires_in_secs: Option<u64>,
) -> Result<i64, sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("INSERT OR IGNORE INTO guilds (guild_id) VALUES (?)")
        .bind(guild as i64)
        .execute(&mut *tx)
        .await?;
    let next: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(case_no), 0) + 1 FROM cases WHERE guild_id = ?")
        .bind(guild as i64)
        .fetch_one(&mut *tx)
        .await?;
    let expires_modifier = expires_in_secs.map(|s| format!("+{s} seconds"));
    sqlx::query(
        "INSERT INTO cases (guild_id, case_no, kind, target_id, moderator_id, reason, expires_at, active)
         VALUES (?, ?, ?, ?, ?, ?, CASE WHEN ? IS NULL THEN NULL ELSE datetime('now', ?) END, 1)",
    )
    .bind(guild as i64)
    .bind(next)
    .bind(kind)
    .bind(target as i64)
    .bind(moderator as i64)
    .bind(reason)
    .bind(expires_modifier.clone())
    .bind(expires_modifier)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(next)
}

pub async fn get(db: &SqlitePool, guild: u64, case_no: i64) -> Result<Option<Case>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT case_no, kind, target_id, moderator_id, reason, created_at, expires_at, active
         FROM cases WHERE guild_id = ? AND case_no = ?",
    )
    .bind(guild as i64)
    .bind(case_no)
    .fetch_optional(db)
    .await?;
    Ok(row.as_ref().map(from_row))
}

/// Replaces a case reason and records the old one in the edit history. Returns false if the case is missing.
pub async fn edit_reason(
    db: &SqlitePool,
    guild: u64,
    case_no: i64,
    editor: u64,
    new_reason: &str,
) -> Result<bool, sqlx::Error> {
    let Some(old) = get(db, guild, case_no).await? else {
        return Ok(false);
    };
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO case_edits (guild_id, case_no, editor_id, old_reason, new_reason) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(guild as i64)
    .bind(case_no)
    .bind(editor as i64)
    .bind(&old.reason)
    .bind(new_reason)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE cases SET reason = ? WHERE guild_id = ? AND case_no = ?")
        .bind(new_reason)
        .bind(guild as i64)
        .bind(case_no)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Every case for one user, newest first.
pub async fn history(db: &SqlitePool, guild: u64, target: u64, limit: i64) -> Result<Vec<Case>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT case_no, kind, target_id, moderator_id, reason, created_at, expires_at, active
         FROM cases WHERE guild_id = ? AND target_id = ? ORDER BY case_no DESC LIMIT ?",
    )
    .bind(guild as i64)
    .bind(target as i64)
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(from_row).collect())
}

/// Tempbans whose time is up, across all guilds: (guild, user, case number).
pub async fn expired_tempbans(db: &SqlitePool) -> Result<Vec<(i64, i64, i64)>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT guild_id, target_id, case_no FROM cases
         WHERE kind = 'tempban' AND active = 1 AND expires_at IS NOT NULL AND expires_at <= datetime('now')",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r| (r.get("guild_id"), r.get("target_id"), r.get("case_no"))).collect())
}

/// Strikes a member has right now: warnings that haven't expired yet.
pub async fn active_strikes(db: &SqlitePool, guild: u64, target: u64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM cases
         WHERE guild_id = ? AND target_id = ? AND kind = 'warn' AND active = 1
           AND expires_at IS NOT NULL AND expires_at > datetime('now')",
    )
    .bind(guild as i64)
    .bind(target as i64)
    .fetch_one(db)
    .await
}

/// Clears a member's active strikes. The warning cases stay in the history, marked inactive.
/// Returns how many strikes were cleared.
pub async fn clear_strikes(db: &SqlitePool, guild: u64, target: u64) -> Result<u64, sqlx::Error> {
    let done = sqlx::query(
        "UPDATE cases SET active = 0
         WHERE guild_id = ? AND target_id = ? AND kind = 'warn' AND active = 1 AND expires_at IS NOT NULL",
    )
    .bind(guild as i64)
    .bind(target as i64)
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

/// Marks a timed case (tempban, timeout) as finished.
pub async fn deactivate(db: &SqlitePool, guild: u64, case_no: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE cases SET active = 0 WHERE guild_id = ? AND case_no = ?")
        .bind(guild as i64)
        .bind(case_no)
        .execute(db)
        .await?;
    Ok(())
}

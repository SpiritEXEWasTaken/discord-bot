//! Daily SQLite backups with rotation. A consistent copy is made with `VACUUM INTO` while the bot runs.
//! Files are `bot-YYYYMMDD.sqlite` in `[backup] dir`; the newest `keep` are kept. Checked every hour.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::SqlitePool;

/// Calendar date (UTC) of a Unix time.
pub fn ymd(secs: i64) -> (i64, u32, u32) {
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

pub fn file_name(secs: i64) -> String {
    let (y, m, d) = ymd(secs);
    format!("bot-{y:04}{m:02}{d:02}.sqlite")
}

fn is_backup(name: &str) -> bool {
    name.strip_prefix("bot-").and_then(|n| n.strip_suffix(".sqlite")).is_some_and(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
}

/// Which backup files to delete so only the newest `keep` remain. Other files are never touched.
pub fn to_prune(names: &[String], keep: usize) -> Vec<String> {
    let mut b: Vec<&String> = names.iter().filter(|n| is_backup(n)).collect();
    b.sort();
    b.reverse();
    b.into_iter().skip(keep).cloned().collect()
}

async fn run_once(db: &SqlitePool, dir: &Path, keep: usize) -> anyhow::Result<Option<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let now = crate::community::rules::now();
    let target = dir.join(file_name(now));
    let made = if target.exists() {
        None
    } else {
        let tmp = dir.join(format!("{}.part", file_name(now)));
        let _ = std::fs::remove_file(&tmp);
        sqlx::query("VACUUM INTO ?").bind(tmp.to_string_lossy().to_string()).execute(db).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &target)?;
        Some(target)
    };
    let names: Vec<String> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect();
    for old in to_prune(&names, keep) {
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok(made)
}

pub fn spawn(db: SqlitePool, dir: PathBuf, keep: usize) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            match run_once(&db, &dir, keep.max(1)).await {
                Ok(Some(p)) => tracing::info!("database backup written: {}", p.display()),
                Ok(None) => {}
                Err(e) => tracing::warn!("database backup failed: {e:#}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_names() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(ymd(1_000_000_000), (2001, 9, 9));
        assert_eq!(ymd(1_764_947_200), (2025, 12, 5));
        assert_eq!(file_name(1_764_947_200), "bot-20251205.sqlite");
    }

    #[test]
    fn only_old_backups_are_pruned() {
        let names: Vec<String> = ["bot-20251201.sqlite", "bot-20251203.sqlite", "bot-20251202.sqlite", "bot.sqlite", "notes.txt", "bot-2025.sqlite.part"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(to_prune(&names, 2), vec!["bot-20251201.sqlite"]);
        assert!(to_prune(&names, 3).is_empty());
    }
}

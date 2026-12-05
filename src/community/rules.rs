//! Pure rules for the Phase 8 features. Unit tested; no Discord or database calls here.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Cuts text to at most `max` characters, adding "…" when it was shortened.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

/// Poll options typed as `Pizza | Pasta | Tacos`. Two to five options (one button row), up to 80 characters each.
pub fn parse_poll_options(text: &str) -> Result<Vec<String>, String> {
    let options: Vec<String> = text.split('|').map(|o| o.trim().to_string()).collect();
    if options.iter().any(String::is_empty) {
        return Err("an option is empty (separate options with |)".into());
    }
    if !(2..=5).contains(&options.len()) {
        return Err("a poll needs 2 to 5 options, separated with |".into());
    }
    if options.iter().any(|o| o.chars().count() > 80) {
        return Err("each option must be 80 characters or fewer".into());
    }
    Ok(options)
}

/// A 10-block bar for a vote count.
pub fn bar(count: i64, total: i64) -> String {
    let filled = if total <= 0 { 0 } else { ((count * 10 + total / 2) / total).clamp(0, 10) as usize };
    format!("{}{}", "█".repeat(filled), "░".repeat(10 - filled))
}

/// Discord timestamp markup, shown in each reader's own time zone.
pub fn ts(secs: i64, style: char) -> String {
    format!("<t:{secs}:{style}>")
}

/// A tag name or auto-response trigger: trimmed, lower case, 1 to 100 characters.
pub fn clean_key(text: &str) -> Result<String, String> {
    let t = text.trim().to_lowercase();
    if t.is_empty() || t.chars().count() > 100 {
        return Err("use 1 to 100 characters".into());
    }
    Ok(t)
}

/// Reply or tag text: not empty, one Discord message long.
pub fn clean_text(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 2000 {
        return Err("the text must be 1 to 2000 characters".into());
    }
    Ok(t.to_string())
}

/// What the starboard should do for a message after a reaction changed.
#[derive(Debug, PartialEq, Eq)]
pub enum StarAction {
    Create,
    Update,
    Remove,
    Nothing,
}

pub fn star_action(stars: i64, threshold: i64, on_board: bool) -> StarAction {
    match (stars >= threshold, on_board) {
        (true, false) => StarAction::Create,
        (true, true) => StarAction::Update,
        (false, true) => StarAction::Remove,
        (false, false) => StarAction::Nothing,
    }
}

/// Stars on a message, not counting the author's own star.
pub fn net_stars(count: i64, author_starred: bool) -> i64 {
    (count - i64::from(author_starred)).max(0)
}

/// When a repeating announcement runs next: `next` plus whole repeats until it is after `now`.
pub fn next_run(next: i64, repeat: i64, now: i64) -> i64 {
    if repeat <= 0 || next > now {
        return next;
    }
    next + ((now - next) / repeat + 1) * repeat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_options_are_checked() {
        assert_eq!(parse_poll_options("a | b").unwrap(), vec!["a", "b"]);
        assert!(parse_poll_options("only one").is_err());
        assert!(parse_poll_options("a | | c").is_err());
        assert!(parse_poll_options("1|2|3|4|5|6").is_err());
        assert!(parse_poll_options(&format!("a|{}", "x".repeat(81))).is_err());
    }

    #[test]
    fn bar_scales_to_ten() {
        assert_eq!(bar(0, 0), "░░░░░░░░░░");
        assert_eq!(bar(5, 10), "█████░░░░░");
        assert_eq!(bar(10, 10), "██████████");
    }

    #[test]
    fn keys_and_text_are_cleaned() {
        assert_eq!(clean_key("  Hello ").unwrap(), "hello");
        assert!(clean_key("   ").is_err());
        assert!(clean_text("").is_err());
        assert!(clean_text(&"a".repeat(2001)).is_err());
        assert_eq!(shorten("abcdef", 4), "abc…");
        assert_eq!(shorten("abc", 4), "abc");
    }

    #[test]
    fn own_star_does_not_count() {
        assert_eq!(net_stars(2, true), 1);
        assert_eq!(net_stars(2, false), 2);
        assert_eq!(net_stars(0, true), 0);
    }

    #[test]
    fn starboard_decisions() {
        assert_eq!(star_action(2, 2, false), StarAction::Create);
        assert_eq!(star_action(3, 2, true), StarAction::Update);
        assert_eq!(star_action(1, 2, true), StarAction::Remove);
        assert_eq!(star_action(1, 2, false), StarAction::Nothing);
    }

    #[test]
    fn repeating_announcements_skip_missed_runs() {
        assert_eq!(next_run(100, 60, 50), 100);
        assert_eq!(next_run(100, 60, 100), 160);
        assert_eq!(next_run(100, 60, 400), 460);
        assert_eq!(next_run(100, 0, 400), 100);
    }
}

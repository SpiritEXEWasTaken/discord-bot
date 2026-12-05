//! Pure moderation rules: rank checks, mass-action limits, durations, reasons, mention parsing and purge
//! filters. No I/O here, so every rule is unit tested.

/// More targets than this in one action needs explicit approval (botctl `--confirm`).
pub const MASS_TARGETS: usize = 10;
/// More messages than this in one purge needs explicit approval.
pub const MASS_MESSAGES: usize = 100;
/// Discord's own limit for a member timeout (28 days).
pub const MAX_TIMEOUT_SECS: u64 = 28 * 24 * 3600;
/// Tempbans may last up to a year.
pub const MAX_TEMPBAN_SECS: u64 = 365 * 24 * 3600;
pub const MAX_REASON_CHARS: usize = 512;

/// Who is acting or being acted on, and how high they sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub user_id: u64,
    /// Position of the highest role the member has (0 for @everyone only).
    pub top_position: u16,
    pub is_bot: bool,
    /// The server owner. Nobody can act on the owner.
    pub is_owner: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    SelfTarget,
    Bot,
    Owner,
    AboveYou,
}

impl Denied {
    pub fn message(&self) -> &'static str {
        match self {
            Denied::SelfTarget => "You can't use moderation commands on yourself.",
            Denied::Bot => "Bots can't be moderated with this command.",
            Denied::Owner => "The server owner can't be moderated.",
            Denied::AboveYou => "That member's top role is at or above yours.",
        }
    }
}

/// Checks whether `actor` may act on `target`. `actor` is None for botctl (the owner's console), which skips
/// the rank check but still never touches bots or the server owner.
pub fn check_target(actor: Option<&Standing>, target: &Standing) -> Result<(), Denied> {
    if target.is_bot {
        return Err(Denied::Bot);
    }
    if target.is_owner {
        return Err(Denied::Owner);
    }
    let Some(actor) = actor else {
        return Ok(());
    };
    if actor.user_id == target.user_id {
        return Err(Denied::SelfTarget);
    }
    if !actor.is_owner && target.top_position >= actor.top_position {
        return Err(Denied::AboveYou);
    }
    Ok(())
}

/// True when an action is large enough to need approval.
pub fn is_mass(targets: usize, messages: usize) -> bool {
    targets > MASS_TARGETS || messages > MASS_MESSAGES
}

/// Reads a user ID from plain digits or a mention (`<@123>`, `<@!123>`).
pub fn parse_user_id(text: &str) -> Result<u64, String> {
    let t = text.trim();
    let inner = t
        .strip_prefix("<@!")
        .or_else(|| t.strip_prefix("<@"))
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(t);
    parse_snowflake(inner).map_err(|_| format!("`{text}` is not a user ID or mention"))
}

/// Reads a Discord ID (channel, role, message). Digits only, and not zero.
pub fn parse_snowflake(text: &str) -> Result<u64, String> {
    let t = text.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("`{text}` is not a numeric ID"));
    }
    match t.parse::<u64>() {
        Ok(0) | Err(_) => Err(format!("`{text}` is not a valid ID")),
        Ok(n) => Ok(n),
    }
}

/// Parses durations like `30s`, `10m`, `2h`, `3d`. Returns seconds. Zero is refused.
pub fn parse_duration(text: &str) -> Result<u64, String> {
    let t = text.trim().to_ascii_lowercase();
    let (num, unit) = match t.chars().last() {
        Some(c @ ('s' | 'm' | 'h' | 'd')) => (&t[..t.len() - 1], c),
        _ => return Err(format!("`{text}`: use a number and s, m, h or d (like 10m)")),
    };
    let n: u64 = num.parse().map_err(|_| format!("`{text}`: use a number and s, m, h or d (like 10m)"))?;
    if n == 0 {
        return Err("duration must be more than zero".into());
    }
    let mult = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => 86_400,
    };
    n.checked_mul(mult).ok_or_else(|| "duration is too large".to_string())
}

/// Strikes: each warning is a strike. Three strikes and you're out (banned).
pub const STRIKES_OUT: i64 = 3;
/// How long a strike counts for.
pub const STRIKE_EXPIRY_SECS: u64 = 30 * 86_400;
/// Timeout given at strike 2.
pub const STRIKE_TWO_TIMEOUT_SECS: u64 = 3600;

/// Baseball-style count: red for strikes given, white for strikes left. `n` is the strike number (1-3).
pub fn strike_hearts(n: i64) -> String {
    let n = n.clamp(0, STRIKES_OUT);
    let red = "🔴".repeat(n as usize);
    let white = "⚪".repeat((STRIKES_OUT - n) as usize);
    format!("{red}{white}")
}

/// Friendly length for messages to members: "10 minutes", "2 hours", "1 day".
pub fn humanize_secs(secs: u64) -> String {
    let (n, unit) = if secs >= 86_400 && secs % 86_400 == 0 {
        (secs / 86_400, "day")
    } else if secs >= 3600 && secs % 3600 == 0 {
        (secs / 3600, "hour")
    } else if secs >= 60 && secs % 60 == 0 {
        (secs / 60, "minute")
    } else {
        (secs, "second")
    };
    if n == 1 { format!("1 {unit}") } else { format!("{n} {unit}s") }
}

/// Trims a reason and makes sure it is present and not too long.
pub fn clean_reason(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("a reason is required".into());
    }
    if t.chars().count() > MAX_REASON_CHARS {
        return Err(format!("reason must be {MAX_REASON_CHARS} characters or fewer"));
    }
    Ok(t.to_string())
}

/// Parses the timeframe of `/clear` and `botctl mod clear`: `all`, or a duration like `1h`, `24h`, `7d`.
/// `None` means everything. A window must be at least a minute and at most a year.
pub fn parse_clear_window(text: &str) -> Result<Option<u64>, String> {
    let t = text.trim().to_lowercase();
    if t == "all" || t == "everything" {
        return Ok(None);
    }
    let secs = parse_duration(&t)?;
    if !(60..=365 * 86_400).contains(&secs) {
        return Err("timeframe must be between 1 minute and 1 year (or `all`)".into());
    }
    Ok(Some(secs))
}

/// Which messages a purge removes. An empty filter matches everything.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PurgeFilter {
    pub user: Option<u64>,
    pub contains: Option<String>,
    pub bots_only: bool,
}

impl PurgeFilter {
    /// Parses botctl-style tokens: `user:<id>`, `bots`, `contains:<text>`.
    pub fn from_tokens(tokens: &[&str]) -> Result<Self, String> {
        let mut f = PurgeFilter::default();
        for token in tokens {
            if let Some(id) = token.strip_prefix("user:") {
                f.user = Some(parse_user_id(id)?);
            } else if *token == "bots" {
                f.bots_only = true;
            } else if let Some(text) = token.strip_prefix("contains:") {
                if text.is_empty() {
                    return Err("contains: needs some text".into());
                }
                f.contains = Some(text.to_lowercase());
            } else {
                return Err(format!("unknown filter `{token}` (use user:<id>, bots or contains:<text>)"));
            }
        }
        Ok(f)
    }

    pub fn matches(&self, author_id: u64, author_is_bot: bool, content: &str) -> bool {
        if let Some(user) = self.user {
            if author_id != user {
                return false;
            }
        }
        if self.bots_only && !author_is_bot {
            return false;
        }
        if let Some(needle) = &self.contains {
            if !content.to_lowercase().contains(needle) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staff(id: u64, pos: u16) -> Standing {
        Standing { user_id: id, top_position: pos, is_bot: false, is_owner: false }
    }

    #[test]
    fn moderator_cannot_act_on_someone_at_or_above_them() {
        let mod_ = staff(1, 3);
        assert_eq!(check_target(Some(&mod_), &staff(2, 3)), Err(Denied::AboveYou));
        assert_eq!(check_target(Some(&mod_), &staff(2, 5)), Err(Denied::AboveYou));
        assert_eq!(check_target(Some(&mod_), &staff(2, 2)), Ok(()));
    }

    #[test]
    fn nobody_acts_on_bots_or_the_owner_and_not_on_themselves() {
        let admin = staff(1, 9);
        let bot = Standing { user_id: 7, top_position: 1, is_bot: true, is_owner: false };
        let owner = Standing { user_id: 8, top_position: 1, is_bot: false, is_owner: true };
        assert_eq!(check_target(Some(&admin), &bot), Err(Denied::Bot));
        assert_eq!(check_target(Some(&admin), &owner), Err(Denied::Owner));
        assert_eq!(check_target(Some(&admin), &admin), Err(Denied::SelfTarget));
    }

    #[test]
    fn console_skips_rank_but_not_bot_or_owner_checks() {
        let high = staff(2, 99);
        assert_eq!(check_target(None, &high), Ok(()));
        let bot = Standing { user_id: 7, top_position: 1, is_bot: true, is_owner: false };
        assert_eq!(check_target(None, &bot), Err(Denied::Bot));
    }

    #[test]
    fn mass_limits() {
        assert!(!is_mass(10, 100));
        assert!(is_mass(11, 0));
        assert!(is_mass(1, 101));
    }

    #[test]
    fn parses_user_ids_and_mentions() {
        assert_eq!(parse_user_id("123456789012345678").unwrap(), 123456789012345678);
        assert_eq!(parse_user_id("<@123>").unwrap(), 123);
        assert_eq!(parse_user_id("<@!456>").unwrap(), 456);
        assert!(parse_user_id("<@abc>").is_err());
        assert!(parse_user_id("0").is_err());
        assert!(parse_user_id("12 34").is_err());
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("30s").unwrap(), 30);
        assert_eq!(parse_duration("10m").unwrap(), 600);
        assert_eq!(parse_duration("2H").unwrap(), 7200);
        assert_eq!(parse_duration("3d").unwrap(), 259_200);
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("10").is_err());
        assert!(parse_duration("m").is_err());
        assert!(parse_duration("1.5h").is_err());
        assert!(parse_duration("-5m").is_err());
    }

    #[test]
    fn strike_count_shows_red_then_white() {
        assert_eq!(strike_hearts(1), "🔴⚪⚪");
        assert_eq!(strike_hearts(2), "🔴🔴⚪");
        assert_eq!(strike_hearts(3), "🔴🔴🔴");
    }

    #[test]
    fn humanizes_lengths() {
        assert_eq!(humanize_secs(60), "1 minute");
        assert_eq!(humanize_secs(600), "10 minutes");
        assert_eq!(humanize_secs(7200), "2 hours");
        assert_eq!(humanize_secs(86_400), "1 day");
        assert_eq!(humanize_secs(90), "90 seconds");
    }

    #[test]
    fn reasons_are_required_and_bounded() {
        assert_eq!(clean_reason("  spam  ").unwrap(), "spam");
        assert!(clean_reason("   ").is_err());
        assert!(clean_reason(&"x".repeat(MAX_REASON_CHARS + 1)).is_err());
    }

    #[test]
    fn clear_window_parses_all_and_durations() {
        assert_eq!(parse_clear_window("all"), Ok(None));
        assert_eq!(parse_clear_window("Everything"), Ok(None));
        assert_eq!(parse_clear_window("1h"), Ok(Some(3600)));
        assert_eq!(parse_clear_window("7d"), Ok(Some(7 * 86_400)));
        assert!(parse_clear_window("5s").is_err());
        assert!(parse_clear_window("2000d").is_err());
        assert!(parse_clear_window("soon").is_err());
    }

    #[test]
    fn purge_filters_match_user_bot_and_text() {
        let f = PurgeFilter::from_tokens(&["user:42", "contains:Hello"]).unwrap();
        assert!(f.matches(42, false, "say hello there"));
        assert!(!f.matches(43, false, "hello"));
        assert!(!f.matches(42, false, "bye"));

        let bots = PurgeFilter::from_tokens(&["bots"]).unwrap();
        assert!(bots.matches(1, true, "anything"));
        assert!(!bots.matches(1, false, "anything"));

        let all = PurgeFilter::from_tokens(&[]).unwrap();
        assert!(all.matches(1, false, ""));
    }

    #[test]
    fn purge_filter_rejects_unknown_tokens() {
        assert!(PurgeFilter::from_tokens(&["nope"]).is_err());
        assert!(PurgeFilter::from_tokens(&["contains:"]).is_err());
        assert!(PurgeFilter::from_tokens(&["user:abc"]).is_err());
    }
}

//! Pure XP rules: the XP needed for each level. No I/O, so it's unit tested.

/// Total XP needed to reach `level`. Level 1 needs 100 XP, level 2 needs 400, and so on (100 x level^2).
pub fn xp_for_level(level: u64) -> u64 {
    100 * level * level
}

/// The level for a total XP amount.
pub fn level_for_xp(xp: u64) -> u64 {
    let mut level = 0;
    while xp_for_level(level + 1) <= xp {
        level += 1;
    }
    level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_the_xp_curve() {
        assert_eq!(level_for_xp(0), 0);
        assert_eq!(level_for_xp(99), 0);
        assert_eq!(level_for_xp(100), 1);
        assert_eq!(level_for_xp(399), 1);
        assert_eq!(level_for_xp(400), 2);
        assert_eq!(xp_for_level(3), 900);
    }

    #[test]
    fn ten_messages_of_ten_xp_reach_level_one() {
        assert_eq!(level_for_xp(9 * 10), 0);
        assert_eq!(level_for_xp(10 * 10), 1);
    }
}

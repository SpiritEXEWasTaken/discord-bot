//! Banned-word matching. The word list lives in a data file (default data/banned_words.txt), not in code.
//!
//! Bypass handling (no substring matching, so innocent words are not caught):
//! - Case, and common symbol swaps (0->o, 1->i, 3->e, 4->a, 5->s, 7->t, @->a, $->s, |->i) are folded.
//! - Other punctuation (including "!" at the end of a sentence) and spacing inside a word is removed: "f.u.c.k" and "f-u-c-k" match.
//! - Runs of one letter that are separated by spaces are joined: "f u c k" matches.
//! - Repeated letters are reduced to at most two: "fuuuck" matches "fuuck" (list entries are reduced the same way).
//! Whole words only: "scunthorpe" is never matched by a shorter word inside it.

use std::path::Path;

/// Loads the list: one word per line, blank lines and lines starting with '#' are ignored.
pub fn load(path: &Path) -> Vec<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(normalize)
            .filter(|w| !w.is_empty())
            .collect(),
        Err(e) => {
            tracing::warn!("banned word list not loaded from {}: {e}", path.display());
            Vec::new()
        }
    }
}

fn fold(c: char) -> Option<char> {
    let c = match c.to_ascii_lowercase() {
        '0' => 'o',
        '1' | '|' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' => 't',
        other => other,
    };
    c.is_ascii_lowercase().then_some(c)
}

/// Folds symbols and reduces repeated letters to at most two.
pub fn normalize(text: &str) -> String {
    let mut out = String::new();
    let mut run = 0;
    let mut last = None;
    for c in text.chars().filter_map(fold) {
        if Some(c) == last {
            run += 1;
            if run > 2 {
                continue;
            }
        } else {
            run = 1;
            last = Some(c);
        }
        out.push(c);
    }
    out
}

pub fn contains_banned(text: &str, banned: &[String]) -> bool {
    if banned.is_empty() {
        return false;
    }
    let tokens: Vec<String> = text.split_whitespace().map(normalize).filter(|t| !t.is_empty()).collect();

    // Join runs of single letters: "f u c k" -> "fuck".
    let mut joined = Vec::new();
    let mut run = String::new();
    for t in &tokens {
        if t.chars().count() == 1 {
            run.push_str(t);
        } else {
            if run.chars().count() > 1 {
                joined.push(run.clone());
            }
            run.clear();
        }
    }
    if run.chars().count() > 1 {
        joined.push(run);
    }

    banned
        .iter()
        .any(|w| tokens.iter().any(|t| t == w) || joined.iter().any(|j| j == w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| normalize(w)).collect()
    }

    #[test]
    fn catches_case_symbols_and_spacing() {
        let banned = list(&["testword"]);
        assert!(contains_banned("TESTWORD", &banned));
        assert!(contains_banned("t3stw0rd", &banned));
        assert!(contains_banned("t.e.s.t-w0rd", &banned));
        assert!(contains_banned("t e s t w o r d", &banned));
        assert!(contains_banned("this is a test testword!", &banned));
    }

    #[test]
    fn whole_words_only() {
        let banned = list(&["bad"]);
        assert!(!contains_banned("badminton", &banned));
        assert!(!contains_banned("scunthorpe", &list(&["cunt"])));
        assert!(contains_banned("a bad day", &banned));
    }

    #[test]
    fn repeated_letters_are_reduced() {
        assert_eq!(normalize("baaaad"), "baad");
        assert_eq!(normalize("ass"), "ass");
        assert!(!contains_banned("as", &list(&["ass"])));
    }

    #[test]
    fn empty_list_matches_nothing() {
        assert!(!contains_banned("anything at all", &[]));
    }
}

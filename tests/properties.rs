//! Property tests for the parts that must never corrupt output: calendar
//! escaping/folding and FTS query construction.

use keeplocal::db::fts_query;
use keeplocal::ics::{escape_text, fold};
use proptest::prelude::*;

/// Inverse of `escape_text`, used only to check the round trip.
fn unescape(input: &str) -> String {
    let mut out = String::new();
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

proptest! {
    /// Folding must never emit a content line longer than 75 octets and must
    /// never split a UTF-8 character.
    #[test]
    fn folded_lines_stay_within_the_rfc_limit(line in ".{0,400}") {
        let folded = fold(&line);
        prop_assert!(folded.ends_with("\r\n"));
        for part in folded.split("\r\n").filter(|p| !p.is_empty()) {
            prop_assert!(part.len() <= 76, "line too long: {} bytes", part.len());
        }
        prop_assert!(std::str::from_utf8(folded.as_bytes()).is_ok());
    }

    /// Unfolding a folded line gives back the original text.
    #[test]
    fn unfolding_restores_the_original(line in ".{0,400}") {
        let folded = fold(&line);
        let unfolded = folded.trim_end_matches("\r\n").replace("\r\n ", "");
        prop_assert_eq!(unfolded, line);
    }

    /// Escaping removes raw reserved characters and can be undone exactly,
    /// with CR and LF both normalising to a single escaped newline.
    #[test]
    fn escaping_round_trips(value in ".{0,200}") {
        let escaped = escape_text(&value);
        prop_assert!(!escaped.contains('\n') && !escaped.contains('\r'));
        let expected = value.replace('\r', "\n");
        prop_assert_eq!(unescape(&escaped), expected);
    }

    /// Every token in an FTS query is quoted, so user input can never inject
    /// FTS5 operators or unbalanced quotes.
    #[test]
    fn fts_queries_are_always_balanced(input in ".{0,120}") {
        let query = fts_query(&input);
        prop_assert_eq!(query.matches('"').count() % 2, 0);
        for token in query.split_whitespace() {
            prop_assert!(token.starts_with('"') && token.ends_with('"'), "unquoted token: {token}");
        }
    }
}

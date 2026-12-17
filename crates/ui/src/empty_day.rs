//! The quote an empty calendar day shows: one of the public-domain quotes about an idle day in
//! strings.in, by the local date.

use localepack::Strings;
use protocol::Date;

use crate::strings::{Key, text};

/// A quote and who said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote<'a> {
    pub text: &'a str,
    pub author: &'a str,
}

/// The quote for `date`: the one at the date's days since the epoch, modulo the number of
/// quotes, so it changes at midnight and is the same after a restart. Each string is the
/// pack's, or else the built-in English. Allocates nothing.
pub fn quote<'a>(pack: Option<Strings<'a>>, date: Date) -> Quote<'a> {
    let (text_key, author_key) = QUOTES[i64::from(date.0).rem_euclid(QUOTES.len() as i64) as usize];
    Quote {
        text: text(pack, text_key),
        author: text(pack, author_key),
    }
}

/// The quotes, in order, as (text key, author key). A quote is added or dropped here and in
/// strings.in.
const QUOTES: [(Key, Key); 8] = [
    (Key::PackEmptyDayQuote1, Key::PackEmptyDayQuote1Author),
    (Key::PackEmptyDayQuote2, Key::PackEmptyDayQuote2Author),
    (Key::PackEmptyDayQuote3, Key::PackEmptyDayQuote3Author),
    (Key::PackEmptyDayQuote4, Key::PackEmptyDayQuote4Author),
    (Key::PackEmptyDayQuote5, Key::PackEmptyDayQuote5Author),
    (Key::PackEmptyDayQuote6, Key::PackEmptyDayQuote6Author),
    (Key::PackEmptyDayQuote7, Key::PackEmptyDayQuote7Author),
    (Key::PackEmptyDayQuote8, Key::PackEmptyDayQuote8Author),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::{ENGLISH, KEYS};

    fn english(n: usize) -> Quote<'static> {
        let (text_key, author_key) = QUOTES[n];
        Quote {
            text: ENGLISH[text_key as usize],
            author: ENGLISH[author_key as usize],
        }
    }

    #[test]
    fn every_pair_has_keys_text_and_an_author() {
        for (n, &(text_key, author_key)) in QUOTES.iter().enumerate() {
            assert!(
                KEYS.contains(&text_key) && KEYS.contains(&author_key),
                "{n}"
            );
            assert_ne!(text_key, author_key, "{n}");
            let q = english(n);
            assert!(
                !q.text.trim().is_empty() && !q.author.trim().is_empty(),
                "{n}"
            );
        }
    }

    #[test]
    fn consecutive_days_take_consecutive_quotes() {
        for day in 0..30 {
            assert_eq!(quote(None, Date(day)), english(day as usize % QUOTES.len()));
        }
        assert_eq!(quote(None, Date(0)).author, "Henry David Thoreau");
        assert_eq!(quote(None, Date(1)).author, "Benjamin Franklin");
    }

    #[test]
    fn the_last_quote_is_followed_by_the_first() {
        let n = QUOTES.len() as i32;
        assert_eq!(quote(None, Date(n)), quote(None, Date(0)));
        assert_eq!(quote(None, Date(20_800)), english(20_800 % QUOTES.len()));
    }

    #[test]
    fn a_date_before_the_epoch_is_not_negative() {
        let n = QUOTES.len();
        assert_eq!(quote(None, Date(-1)), english(n - 1));
        assert_eq!(quote(None, Date(-(n as i32))), english(0));
        let wrapped = i64::from(i32::MIN).rem_euclid(n as i64) as usize;
        assert_eq!(quote(None, Date(i32::MIN)), english(wrapped));
    }

    #[test]
    fn a_pack_with_the_keys_overrides_the_quote() {
        let mut strings: Vec<Option<&str>> = vec![None; KEYS.len()];
        strings[QUOTES[1].0 as usize] = Some("Texto");
        strings[QUOTES[1].1 as usize] = Some("Autor");
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        assert_eq!(
            quote(pack.strings(), Date(1)),
            Quote {
                text: "Texto",
                author: "Autor"
            }
        );
    }

    #[test]
    fn a_pack_without_the_keys_gives_english() {
        for strings in [&[Some("Fora de linha")][..], &[]] {
            let bytes = localepack::pack("xx", "test", &[], strings).unwrap();
            let pack = localepack::parse(&bytes).unwrap();
            assert_eq!(quote(pack.strings(), Date(1)), english(1));
        }
    }
}

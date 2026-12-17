//! The quote of the day: one of twelve short public-domain quotes, by the local date.

use localepack::Strings;
use protocol::Date;

use crate::strings::{KEYS, Key, text};

/// How many quotes there are.
pub const COUNT: usize = 12;

/// A quote and who said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote<'a> {
    pub text: &'a str,
    pub author: &'a str,
}

/// The quote for `date`: the one at the date's days since the epoch, modulo [`COUNT`], so it
/// changes at midnight and is the same after a restart. Each string is the pack's, or else the
/// built-in English. Allocates nothing.
pub fn quote<'a>(pack: Option<Strings<'a>>, date: Date) -> Quote<'a> {
    let first = Key::Quote1 as usize;
    let at = first + 2 * i64::from(date.0).rem_euclid(COUNT as i64) as usize;
    Quote {
        text: text(pack, KEYS[at]),
        author: text(pack, KEYS[at + 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::{ENGLISH, NAMES};

    fn english(n: usize) -> Quote<'static> {
        let at = Key::Quote1 as usize + 2 * n;
        Quote {
            text: ENGLISH[at],
            author: ENGLISH[at + 1],
        }
    }

    #[test]
    fn the_keys_are_twelve_pairs_in_order() {
        let first = Key::Quote1 as usize;
        for n in 0..COUNT {
            assert_eq!(NAMES[first + 2 * n], format!("quote_{}", n + 1));
            assert_eq!(NAMES[first + 2 * n + 1], format!("quote_{}_author", n + 1));
        }
        assert_eq!(KEYS.len(), first + 2 * COUNT);
    }

    #[test]
    fn every_quote_has_text_and_an_author() {
        for n in 0..COUNT {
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
            assert_eq!(quote(None, Date(day)), english(day as usize % COUNT));
        }
        assert_eq!(quote(None, Date(0)).author, "Henry David Thoreau");
        assert_eq!(quote(None, Date(1)).author, "Benjamin Franklin");
    }

    #[test]
    fn day_twelve_wraps_to_the_first() {
        assert_eq!(quote(None, Date(12)), quote(None, Date(0)));
        assert_eq!(quote(None, Date(20_800)), english(20_800 % COUNT));
    }

    #[test]
    fn a_date_before_the_epoch_is_not_negative() {
        assert_eq!(quote(None, Date(-1)), english(11));
        assert_eq!(quote(None, Date(-12)), english(0));
        assert_eq!(quote(None, Date(i32::MIN)), english(4));
    }

    #[test]
    fn a_pack_with_the_keys_overrides_the_quote() {
        let mut strings: Vec<Option<&str>> = vec![None; KEYS.len()];
        let first = Key::Quote1 as usize;
        strings[first + 2] = Some("Texto");
        strings[first + 3] = Some("Autor");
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

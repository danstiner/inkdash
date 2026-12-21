//! The durations a recipe step's English text names, for its timer chips.

/// The most a step offers; later ones are dropped. The wire's `DURATIONS_MAX`.
pub const MAX: usize = 3;
/// The shortest offered, in seconds: the countdown shows minutes. The wire's `DURATION_MIN_S`.
pub const MIN_S: u32 = 60;
/// The longest offered, in seconds: a day, the longest a timer runs.
pub const MAX_S: u32 = 24 * 3600;

/// The durations `text` names, in order of appearance, in seconds.
///
/// - A number is a whole number, a decimal, a fraction (`1/2`, `1 1/2`, `1½`) or a word
///   (`one`, `half an`, `an`), then a unit: hours, minutes or seconds, spelled out or short.
///   One letter (`h`, `m`, `s`) counts only joined to its number: `5m`, not `5 m`.
/// - A compound adds units in falling order: `1 hour 20 minutes`, `1h, 30m`, `1 hour and 5 minutes`.
/// - A range gives its shorter end: `10-12 minutes`, `10 to 12 minutes`, `30 seconds to 1 minute`.
/// - One under [`MIN_S`], one over [`MAX_S`] and a repeat are dropped, and so is anything past [`MAX`].
///   A rounded fraction of a second is kept as the nearest second.
pub fn find(text: &str) -> Vec<u32> {
    let chars: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() && found.len() < MAX {
        let starts_word =
            at == 0 || !chars[at - 1].is_alphanumeric() && !matches!(chars[at - 1], '.' | '/');
        match starts_word.then(|| compound(&chars, at)).flatten() {
            Some((secs, end)) => {
                if (MIN_S..=MAX_S).contains(&secs) && !found.contains(&secs) {
                    found.push(secs);
                }
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// Units from the largest down, then a range's other end: `(seconds, end)`.
fn compound(c: &[char], at: usize) -> Option<(u32, usize)> {
    let (mut secs, mut end, mut rank) = single(c, at)?;
    loop {
        let next = joiner(c, end);
        match single(c, next) {
            Some((more, e, r)) if r > rank => {
                secs = secs.saturating_add(more);
                (end, rank) = (e, r);
            }
            _ => break,
        }
    }
    if let Some(other) = range_sep(c, end)
        && let Some((shorter, e)) = compound(c, other)
    {
        return Some((secs.min(shorter), e));
    }
    Some((secs, end))
}

/// One quantity and unit, or a range sharing a unit (`10-12 minutes`): `(seconds, end, rank)`.
fn single(c: &[char], at: usize) -> Option<(u32, usize, usize)> {
    let (low, end) = quantity(c, at)?;
    if let Some((unit, rank, e)) = unit(c, end) {
        return Some((seconds(low, unit), e, rank));
    }
    let (high, end) = quantity(c, range_sep(c, end)?)?;
    let (unit, rank, e) = unit(c, end)?;
    Some((seconds(low.min(high), unit), e, rank))
}

/// A number as `(numerator, denominator)`.
type Ratio = (u64, u64);

/// The ratio in seconds per unit, rounded to the nearest second.
fn seconds((n, d): Ratio, unit: u64) -> u32 {
    let s = (u128::from(n) * u128::from(unit) * 2 + u128::from(d)) / (2 * u128::from(d));
    u32::try_from(s).unwrap_or(u32::MAX)
}

fn quantity(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    if c.get(at)?.is_ascii_digit() {
        return digits(c, at);
    }
    if let Some(vulgar) = c.get(at).copied().and_then(vulgar) {
        return Some((vulgar, at + 1));
    }
    let (word, end) = word(c, at);
    let value = match word.as_str() {
        // "3/4 of an hour" is no hour.
        "a" | "an" if of_before(c, at) => return None,
        "a" | "an" | "one" => (1, 1),
        "half" => {
            // "half an hour", "half a minute"
            let after = skip_spaces(c, end);
            let (next, e) = self::word(c, after);
            return Some((
                (1, 2),
                if matches!(next.as_str(), "a" | "an") {
                    e
                } else {
                    end
                },
            ));
        }
        "two" => (2, 1),
        "three" => (3, 1),
        "four" => (4, 1),
        "five" => (5, 1),
        "six" => (6, 1),
        "seven" => (7, 1),
        "eight" => (8, 1),
        "nine" => (9, 1),
        "ten" => (10, 1),
        "twelve" => (12, 1),
        "fifteen" => (15, 1),
        "twenty" => (20, 1),
        "thirty" => (30, 1),
        _ => return None,
    };
    Some((value, end))
}

fn of_before(c: &[char], at: usize) -> bool {
    let before: String = c[..at].iter().collect();
    before.trim_end().ends_with(" of")
}

/// `3`, `1.5`, `1/2`, `1 1/2`, `1½` and `1 ½`.
fn digits(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let (whole, mut end) = number(c, at)?;
    let mut value = (whole, 1);
    if c.get(end) == Some(&'.')
        && let Some((frac, e)) = number(c, end + 1)
    {
        let scale = 10u64.pow((e - end - 1) as u32);
        value = (whole * scale + frac, scale);
        end = e;
    } else if c.get(end) == Some(&'/')
        && let Some((den, e)) = number(c, end + 1)
        && den > 0
    {
        return Some(((whole, den), e));
    } else {
        let next = skip_spaces(c, end);
        let part = match number(c, next) {
            Some((n, e)) if c.get(e) == Some(&'/') => number(c, e + 1)
                .filter(|(d, _)| *d > 0)
                .map(|(d, e)| ((n, d), e)),
            _ => c.get(next).copied().and_then(vulgar).map(|v| (v, next + 1)),
        };
        if let Some(((n, d), e)) = part {
            value = (whole * d + n, d);
            end = e;
        }
    }
    Some((value, end))
}

/// Up to six digits (more is no time anyone means).
fn number(c: &[char], at: usize) -> Option<(u64, usize)> {
    let len = c[at.min(c.len())..]
        .iter()
        .take_while(|ch| ch.is_ascii_digit())
        .count();
    if len == 0 || len > 6 {
        return None;
    }
    let text: String = c[at..at + len].iter().collect();
    Some((text.parse().ok()?, at + len))
}

fn vulgar(ch: char) -> Option<Ratio> {
    Some(match ch {
        '½' => (1, 2),
        '¼' => (1, 4),
        '¾' => (3, 4),
        '⅓' => (1, 3),
        '⅔' => (2, 3),
        _ => return None,
    })
}

/// The unit after a quantity, with a space or a hyphen between (`10 minutes`, `10-minute`):
/// `(seconds in it, rank from the largest, end)`.
fn unit(c: &[char], at: usize) -> Option<(u64, usize, usize)> {
    let joined = at < c.len() && c[at].is_alphabetic() && !c[at].is_whitespace();
    let start = if c.get(at) == Some(&'-') {
        at + 1
    } else {
        skip_spaces(c, at)
    };
    let (word, end) = word(c, start);
    let spaced = start > at;
    Some(match word.as_str() {
        "hour" | "hours" | "hr" | "hrs" => (3600, 0, end),
        "h" if joined && !spaced => (3600, 0, end),
        "minute" | "minutes" | "min" | "mins" => (60, 1, end),
        "m" if joined && !spaced => (60, 1, end),
        "second" | "seconds" | "sec" | "secs" => (1, 2, end),
        "s" if joined && !spaced => (1, 2, end),
        _ => return None,
    })
}

/// The letters from `at`, and where they end.
fn word(c: &[char], at: usize) -> (String, usize) {
    let len = c[at.min(c.len())..]
        .iter()
        .take_while(|ch| ch.is_alphabetic())
        .count();
    (
        c[at.min(c.len())..at.min(c.len()) + len].iter().collect(),
        at + len,
    )
}

fn skip_spaces(c: &[char], mut at: usize) -> usize {
    while c.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    at
}

/// Between a compound's parts: spaces, a comma, `and`.
fn joiner(c: &[char], at: usize) -> usize {
    let mut at = skip_spaces(c, at);
    if c.get(at) == Some(&',') {
        at = skip_spaces(c, at + 1);
    }
    let (w, end) = word(c, at);
    if w == "and" { skip_spaces(c, end) } else { at }
}

/// After a range's separator (`-`, `–`, `—`, `to`, `or`): where the other end starts.
fn range_sep(c: &[char], at: usize) -> Option<usize> {
    let at = skip_spaces(c, at);
    if matches!(c.get(at), Some('-' | '–' | '—')) {
        return Some(skip_spaces(c, at + 1));
    }
    let (w, end) = word(c, at);
    matches!(w.as_str(), "to" | "or").then(|| skip_spaces(c, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u32 = 60;
    const H: u32 = 3600;

    #[test]
    fn finds_whole_numbers_decimals_words_and_fractions_in_every_unit() {
        let table: &[(&str, &[u32])] = &[
            ("Simmer for 10 minutes.", &[10 * M]),
            ("Bake 45 mins", &[45 * M]),
            ("Rest 2 hours", &[2 * H]),
            ("Boil 90 seconds", &[90]),
            ("Boil 2 hrs", &[2 * H]),
            ("a 10-minute rest", &[10 * M]),
            ("Bake 1.5 hours", &[90 * M]),
            ("Bake 0.25 hours", &[15 * M]),
            ("Bake 1/2 hour", &[30 * M]),
            ("Bake 1 1/2 hours", &[90 * M]),
            ("Bake 3/4 of an hour, 3/4 hour", &[45 * M]),
            ("Bake 1½ hours", &[90 * M]),
            ("Bake 1 ½ hours", &[90 * M]),
            ("Bake ¼ hour", &[15 * M]),
            ("Bake ⅓ hour", &[20 * M]),
            ("Bake an hour", &[H]),
            ("Bake half an hour", &[30 * M]),
            ("Bake half a minute then a minute", &[M]),
            ("Bake two hours", &[2 * H]),
            ("Bake for ONE hour", &[H]),
            ("Bake 5m", &[5 * M]),
            ("Bake 2h", &[2 * H]),
            ("Bake 90s", &[90]),
            ("Rest 1/3 minute is 20 seconds, then 1/3 hour", &[20 * M]),
        ];
        for (text, want) in table {
            assert_eq!(find(text), *want, "{text}");
        }
    }

    #[test]
    fn adds_a_compound_of_falling_units() {
        let table: &[(&str, &[u32])] = &[
            ("1 hour 20 minutes", &[H + 20 * M]),
            ("1 hour and 20 minutes", &[H + 20 * M]),
            ("1 hour, 20 minutes", &[H + 20 * M]),
            ("1h 30m", &[H + 30 * M]),
            ("1h30m", &[H + 30 * M]),
            ("2 minutes 30 seconds", &[150]),
            ("1 hour 2 minutes 3 seconds", &[H + 2 * M + 3]),
            (
                "1 hour 20 minutes 30 seconds then 5 minutes",
                &[H + 20 * M + 30, 5 * M],
            ),
            // Not falling: two durations.
            ("5 minutes, 1 hour", &[5 * M, H]),
            ("5 minutes and 5 minutes", &[5 * M]),
            ("10 minutes then 10 minutes", &[10 * M]),
        ];
        for (text, want) in table {
            assert_eq!(find(text), *want, "{text}");
        }
    }

    #[test]
    fn takes_the_shorter_end_of_a_range() {
        let table: &[(&str, &[u32])] = &[
            ("10-12 minutes", &[10 * M]),
            ("10–12 minutes", &[10 * M]),
            ("10 — 12 minutes", &[10 * M]),
            ("12-10 minutes", &[10 * M]),
            ("10 to 12 minutes", &[10 * M]),
            ("10 or 12 min", &[10 * M]),
            ("one or two hours", &[H]),
            ("1 to 1 1/2 hours", &[H]),
            ("1-2 hours", &[H]),
            ("10 minutes to 1 hour", &[10 * M]),
            ("1 hour 30 minutes to 2 hours", &[H + 30 * M]),
            ("30 seconds to 1 minute", &[]),
        ];
        for (text, want) in table {
            assert_eq!(find(text), *want, "{text}");
        }
    }

    #[test]
    fn drops_under_a_minute_over_a_day_and_repeats() {
        assert_eq!(find("Stir 59 seconds"), Vec::<u32>::new());
        assert_eq!(find("Stir 60 seconds"), [M]);
        assert_eq!(find("Stir 0.5 minutes"), Vec::<u32>::new());
        assert_eq!(find("Stir a second"), Vec::<u32>::new());
        assert_eq!(find("Chill 24 hours"), [MAX_S]);
        assert_eq!(find("Chill 25 hours"), Vec::<u32>::new());
        assert_eq!(find("Chill 24 hours 1 minute"), Vec::<u32>::new());
        assert_eq!(find("Chill 0 minutes"), Vec::<u32>::new());
    }

    #[test]
    fn keeps_the_first_three_in_order() {
        assert_eq!(
            find("5 min, then 6 min, then 7 min, then 8 min"),
            [5 * M, 6 * M, 7 * M]
        );
        assert_eq!(
            find("Bake 20 minutes, rest 5 minutes, bake 10 minutes"),
            [20 * M, 5 * M, 10 * M]
        );
    }

    #[test]
    fn finds_nothing_in_text_that_only_looks_like_a_time() {
        let table = [
            "",
            "Mix well.",
            "Heat to 350 degrees F.",
            "Heat to 350°F",
            "Cut into 5 mm cubes",
            "Add 5 m of string",
            "Add 5 s",
            "Add 3 eggs",
            "Add 1/2 cup sugar",
            "Take the second pan",
            "Use pan A4 minutes",
            "Page 1.5.2 hours",
            "Serves 4-6",
            "Add 1234567 minutes",
            "Cook 1/0 hour",
            "5.",
            "a",
            "half",
            "30 minutesish",
        ];
        for text in table {
            assert_eq!(find(text), Vec::<u32>::new(), "{text}");
        }
    }

    #[test]
    fn rounds_a_fraction_of_a_second_to_the_nearest() {
        assert_eq!(find("2/7 hour"), [(3600 * 2 + 3) / 7]);
        assert_eq!(find("1/7 hour"), [514]);
    }
}

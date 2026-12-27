//! The durations a recipe step's English text names, for its timer chips.

use protocol::cooking;

/// The most a step offers; later ones are dropped.
pub const MAX: usize = cooking::DURATIONS_MAX;
/// The shortest offered, in seconds.
pub const MIN_S: u32 = cooking::DURATION_MIN_S;
/// The longest offered, in seconds: a day, the longest a timer runs.
pub const MAX_S: u32 = cooking::DURATION_MAX_S;

/// The durations `text` names, in order of appearance, in seconds.
///
/// - A number is a whole number, a decimal, a fraction (`1/2`, `1 1/2`, `1-1/2`, `1½`) or a word
///   (`one`, `twenty-five`, `half an`, `an`, `two and a half`, `a quarter`, `one and one-half`),
///   then a unit: hours, minutes or seconds, spelled out or short. `m` counts only joined to its
///   number: `5m`, not `5 m`, which is metres. `an hour and a half`, `3/4 of an hour` and
///   `5 more minutes` are read as they say.
/// - Anything ambiguous gives nothing, never a part of it: `1,500 minutes`, `1990s`, `1h30`.
/// - A compound adds units in falling order, on one line: `1 hour 20 minutes`, `1h, 30m`,
///   `1 hour and 5 minutes`.
/// - A range gives its shorter end: `10-12 minutes`, `10 to 12 minutes`, `30 seconds to 1 minute`.
/// - One under a second, one over [`MAX_S`] and a repeat are dropped, and so is anything past
///   [`MAX`]. A fraction of a second rounds to the nearest; `a second` is no time (`a second time`).
pub fn find(text: &str) -> Vec<u32> {
    // Every dash a recipe is typed with reads as a hyphen.
    let dash = |ch| match ch {
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        _ => ch,
    };
    let chars: Vec<char> = text
        .chars()
        .flat_map(char::to_lowercase)
        .map(dash)
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() && found.len() < MAX {
        let starts_word = at == 0 || starts_phrase(&chars, at);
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

/// Whether a number may start at `at`: not inside a word, a fraction or a number with a comma.
fn starts_phrase(c: &[char], at: usize) -> bool {
    let prev = c[at - 1];
    let after_comma = prev == ',' && at >= 2 && c[at - 2].is_ascii_digit();
    !prev.is_alphanumeric() && !is_slash(prev) && prev != '.' && !after_comma
}

fn is_slash(ch: char) -> bool {
    matches!(ch, '/' | '\u{2044}' | '\u{2215}')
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
    // "1h30": the digits are part of the time, and say no unit.
    if c.get(end).is_some_and(char::is_ascii_digit) {
        return None;
    }
    if let Some(other) = range_sep(c, end)
        && let Some((far, e)) = compound(c, other)
    {
        return Some((secs.min(far), e));
    }
    Some((secs, end))
}

/// One quantity and unit, or a range sharing a unit (`10-12 minutes`): `(seconds, end, rank)`.
fn single(c: &[char], at: usize) -> Option<(u32, usize, usize)> {
    let (low, end) = quantity(c, at)?;
    if let Some((unit, rank, e)) = unit_after(c, end, low) {
        // "an hour and a half"
        let (low, e) = and_a_half(c, low, e);
        return Some((seconds(low, unit), e, rank));
    }
    let (high, end) = quantity(c, range_sep(c, end)?)?;
    let (unit, rank, e) = unit_after(c, end, high)?;
    Some((seconds(low, unit).min(seconds(high, unit)), e, rank))
}

/// The unit after `value`: at once, after `of a`/`of an` (`3/4 of an hour`), or for less than
/// one after `a`/`an` alone (`1/2 an hour`).
fn unit_after(c: &[char], at: usize, (n, d): Ratio) -> Option<(u64, usize, usize)> {
    unit(c, at).or_else(|| {
        let (first, e) = word(c, skip_spaces(c, at));
        let (a, e) = match first.as_str() {
            "of" => word(c, skip_spaces(c, e)),
            _ if n < d => (first, e),
            _ => return None,
        };
        matches!(a.as_str(), "a" | "an")
            .then(|| unit(c, e))
            .flatten()
    })
}

/// `value` ending at `at`, with a spelled fraction more if one follows `and`: ` and a half`,
/// `-and-a-half`, ` and one-half`, ` and a quarter`, ` and three quarters`.
fn and_a_half(c: &[char], (n, d): Ratio, at: usize) -> (Ratio, usize) {
    let (and, end) = word(c, skip_spaces(c, hyphen(c, at)));
    match fraction_words(c, skip_spaces(c, hyphen(c, end))) {
        Some(((fn_, fd), end)) if and == "and" => ((n * fd + fn_ * d, d * fd), end),
        _ => ((n, d), at),
    }
}

/// A spelled fraction with its count: `a half`, `one-half`, `a quarter`, `three quarters`.
fn fraction_words(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let (count, end) = word(c, at);
    let (part, end) = word(c, skip_spaces(c, hyphen(c, end)));
    let value = match (count.as_str(), part.as_str()) {
        ("a" | "one", "half") => (1, 2),
        ("a" | "one", "quarter") => (1, 4),
        ("three", "quarters") => (3, 4),
        _ => return None,
    };
    Some((value, end))
}

/// A number as `(numerator, denominator)`.
type Ratio = (u64, u64);

/// The ratio in seconds per unit, rounded to the nearest second. Under one second it is none,
/// not rounded up to one.
fn seconds((n, d): Ratio, unit: u64) -> u32 {
    let (n, d) = (u128::from(n) * u128::from(unit), u128::from(d));
    if n < d {
        return 0;
    }
    u32::try_from((n * 2 + d) / (2 * d)).unwrap_or(u32::MAX)
}

/// A quantity and an optional ` and a half`: `2`, `1/2`, `two and a half`.
fn quantity(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let (value, end) = base_quantity(c, at)?;
    Some(and_a_half(c, value, end))
}

fn base_quantity(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let ch = *c.get(at)?;
    if ch.is_ascii_digit() {
        return digits(c, at);
    }
    if let Some(value) = vulgar(ch) {
        return Some((value, at + 1));
    }
    let (first, end) = word(c, at);
    // A bare "of an hour" has no quantity.
    if matches!(first.as_str(), "a" | "an") && of_before(c, at) {
        return None;
    }
    if let Some(fraction) = fraction_words(c, at) {
        return Some(fraction);
    }
    match first.as_str() {
        // "a second time" is the one after the first.
        "a" if matches!(word(c, skip_spaces(c, end)).0.as_str(), "second" | "sec") => None,
        "a" | "an" => Some(((1, 1), end)),
        "half" => {
            // "half an hour", "half a minute"
            let (next, e) = word(c, skip_spaces(c, end));
            let end = if matches!(next.as_str(), "a" | "an") {
                e
            } else {
                end
            };
            Some(((1, 2), end))
        }
        _ => number_words(c, &first, end),
    }
}

/// `five`, `twenty-five`, `forty five`.
fn number_words(c: &[char], first: &str, mut end: usize) -> Option<(Ratio, usize)> {
    let mut value = number_word(first)?;
    let (next, e) = word(c, skip_spaces(c, hyphen(c, end)));
    if value >= 20
        && let Some(ones @ 1..=9) = number_word(&next)
    {
        value += ones;
        end = e;
    }
    Some(((value, 1), end))
}

/// The spelled numbers one to nineteen and the tens to ninety.
fn number_word(w: &str) -> Option<u64> {
    const WORDS: [&str; 27] = [
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
    ];
    let i = WORDS.iter().position(|x| *x == w)? as u64;
    Some(if i < 19 { i + 1 } else { (i - 17) * 10 })
}

/// After spaces, one hyphen.
fn hyphen(c: &[char], at: usize) -> usize {
    let at = skip_spaces(c, at);
    if c.get(at) == Some(&'-') { at + 1 } else { at }
}

fn of_before(c: &[char], at: usize) -> bool {
    let before: String = c[..at].iter().collect();
    before.trim_end().ends_with(" of")
}

/// `3`, `1.5`, `1,5`, `1/2`, `1 1/2`, `1-1/2`, `1 and 1/2`, `1½` and `1 ½`.
fn digits(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let (whole, mut end) = number(c, at)?;
    let mut value = (whole, 1);
    // A comma before one or two digits is a decimal point; before three it groups thousands.
    if let Some(point @ ('.' | ',')) = c.get(end).copied()
        && let Some((frac, e)) = number(c, end + 1)
        && (point == '.' || e - end <= 3)
    {
        let scale = 10u64.pow((e - end - 1) as u32);
        value = (whole * scale + frac, scale);
        end = e;
    } else if c.get(end).copied().is_some_and(is_slash)
        && let Some((den, e)) = number(c, end + 1)
        && den > 0
    {
        return Some(((whole, den), e));
    } else {
        let (next, joined) = fraction_start(c, end);
        let part = match number(c, next) {
            // After a joiner only a fraction under one makes a mixed number: `1-3/2` is a range.
            Some((n, e)) if c.get(e).copied().is_some_and(is_slash) => number(c, e + 1)
                .filter(|(d, _)| *d > 0 && (!joined || n < *d))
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

/// Where a mixed number's fraction would start after its whole part, and whether a joiner came
/// between: `1 1/2`, or joined `1-1/2`, `1 - 1/2`, `1 and 1/2`, `1 & 1/2`.
fn fraction_start(c: &[char], at: usize) -> (usize, bool) {
    let next = skip_spaces(c, at);
    if c.get(next) == Some(&'-') {
        return (skip_spaces(c, next + 1), true);
    }
    let (w, e) = word(c, next);
    if w == "and" {
        (skip_spaces(c, e), true)
    } else if c.get(next) == Some(&'&') {
        (skip_spaces(c, next + 1), true)
    } else {
        (next, false)
    }
}

/// Up to six digits (more is no time anyone means).
fn number(c: &[char], at: usize) -> Option<(u64, usize)> {
    let rest = &c[at.min(c.len())..];
    let len = rest.iter().take_while(|ch| ch.is_ascii_digit()).count();
    if len == 0 || len > 6 {
        return None;
    }
    let text: String = rest[..len].iter().collect();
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

/// The unit after a quantity, with a space or a hyphen between (`10 minutes`, `10-minute`) and
/// maybe a word that leaves the time as it is (`5 more minutes`): `(seconds in it, rank from the
/// largest, end)`.
fn unit(c: &[char], at: usize) -> Option<(u64, usize, usize)> {
    let joined = c.get(at).is_some_and(|ch| ch.is_alphabetic());
    let start = if c.get(at) == Some(&'-') {
        at + 1
    } else {
        skip_spaces(c, at)
    };
    let (mut unit, mut end) = word(c, start);
    if matches!(unit.as_str(), "more" | "additional" | "extra" | "full") {
        (unit, end) = word(c, skip_spaces(c, end));
    }
    Some(match unit.as_str() {
        "hour" | "hours" | "hr" | "hrs" | "h" => (3600, 0, end),
        "minute" | "minutes" | "min" | "mins" => (60, 1, end),
        "m" if joined => (60, 1, end),
        "second" | "seconds" | "sec" | "secs" => (1, 2, end),
        _ => return None,
    })
}

/// The letters from `at`, and where they end.
fn word(c: &[char], at: usize) -> (String, usize) {
    let rest = &c[at.min(c.len())..];
    let len = rest.iter().take_while(|ch| ch.is_alphabetic()).count();
    (rest[..len].iter().collect(), at + len)
}

fn skip_spaces(c: &[char], mut at: usize) -> usize {
    while c.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    at
}

/// Between a compound's parts: spaces, a comma, `and`. A line break is not between them: what
/// follows one is another sentence's time.
fn joiner(c: &[char], at: usize) -> usize {
    let blanks = |mut at: usize| {
        while c
            .get(at)
            .is_some_and(|ch| ch.is_whitespace() && *ch != '\n')
        {
            at += 1;
        }
        at
    };
    let mut at = blanks(at);
    if c.get(at) == Some(&',') {
        at = blanks(at + 1);
    }
    let (w, end) = word(c, at);
    if w == "and" { blanks(end) } else { at }
}

/// After a range's separator (a dash, `to`, `or`): where the other end starts.
fn range_sep(c: &[char], at: usize) -> Option<usize> {
    let at = skip_spaces(c, at);
    if c.get(at) == Some(&'-') {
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
            ("Bake 3/4 of an hour", &[45 * M]),
            ("Bake half of an hour", &[30 * M]),
            ("Bake two and a half hours", &[150 * M]),
            ("Bake 2 and a half hours", &[150 * M]),
            ("Bake an hour and a half", &[90 * M]),
            ("Bake 2 hours and a half", &[150 * M]),
            ("Bake a minute and a half", &[90]),
            ("Bake an hour and a quarter", &[75 * M]),
            ("Bake 1 hour and a quarter", &[75 * M]),
            ("Bake an hour and three quarters", &[105 * M]),
            ("Bake one and one-half hours", &[90 * M]),
            ("Bake one and one half hours", &[90 * M]),
            ("Bake 1 and one-half hours", &[90 * M]),
            ("Bake two and a quarter hours", &[135 * M]),
            ("Bake two and three-quarters hours", &[165 * M]),
            ("Bake one-half hour", &[30 * M]),
            ("Bake a quarter of an hour", &[15 * M]),
            ("Bake three quarters of an hour", &[45 * M]),
            ("Bake three-quarters of an hour", &[45 * M]),
            ("Bake 1 hour and 15 minutes", &[75 * M]),
            ("Bake three hours", &[3 * H]),
            ("Bake one hour", &[H]),
            ("Bake an hour and half the butter", &[H]),
            ("Bake twenty-five minutes", &[25 * M]),
            ("Bake forty-five minutes", &[45 * M]),
            ("Bake twenty five minutes", &[25 * M]),
            ("Bake sixty minutes", &[H]),
            ("Bake ninety minutes", &[90 * M]),
            ("Bake fifteen minutes", &[15 * M]),
            ("Bake eleven minutes", &[11 * M]),
            ("Bake 1⁄2 hour", &[30 * M]),
            ("Bake 1 1⁄2 hours", &[90 * M]),
            ("Bake 1 1∕2 hours", &[90 * M]),
            ("Bake 1½ hours", &[90 * M]),
            ("Bake 1 ½ hours", &[90 * M]),
            ("Bake 1-1/2 hours", &[90 * M]),
            ("Bake 2-1/2 hours", &[150 * M]),
            ("Bake 1-1/4 hours", &[75 * M]),
            ("Bake 1-½ hours", &[90 * M]),
            ("Bake 1 - 1/2 hours", &[90 * M]),
            ("Bake 1 and 1/2 hours", &[90 * M]),
            ("Bake 1 & 1/2 hours", &[90 * M]),
            ("Bake one-and-a-half hours", &[90 * M]),
            ("Bake two-and-a-half hours", &[150 * M]),
            ("Bake 1/2 an hour", &[30 * M]),
            ("Bake 3/4 an hour", &[45 * M]),
            ("Bake ¼ hour", &[15 * M]),
            ("Bake ⅓ hour", &[20 * M]),
            ("Bake an hour", &[H]),
            ("Bake half an hour", &[30 * M]),
            ("Bake half a minute then a minute", &[30, M]),
            ("Bake two hours", &[2 * H]),
            ("Bake for ONE hour", &[H]),
            ("Bake 5m", &[5 * M]),
            ("Bake 2h", &[2 * H]),
            (
                "Rest 1/3 minute is 20 seconds, then 1/3 hour",
                &[20, 20 * M],
            ),
            ("Rest 2 h", &[2 * H]),
            ("Bake 1,5 hours", &[90 * M]),
            ("Cook for 5 more minutes", &[5 * M]),
            ("Beat for a full minute", &[M]),
            ("Bake in two 10-minute stages", &[10 * M]),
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
            ("1 h 30 min", &[H + 30 * M]),
            // A line break ends a compound.
            ("1 hour\n30 minutes before the end", &[H, 30 * M]),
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
            ("1 1/2-2 hours", &[90 * M]),
            ("1.5-2 hours", &[90 * M]),
            ("1½ to 2 hours", &[90 * M]),
            ("2 1/2 to 3 hours", &[150 * M]),
            ("3 to 2 1/2 hours", &[150 * M]),
            ("1/2-3/4 hour", &[30 * M]),
            ("1-1/2 to 2 hours", &[90 * M]),
            ("1-2 hours", &[H]),
            ("10 minutes to 1 hour", &[10 * M]),
            ("1 hour 30 minutes to 2 hours", &[H + 30 * M]),
            ("2 to 3 more minutes", &[2 * M]),
            ("five-six minutes", &[5 * M]),
            ("5\u{2011}6 minutes", &[5 * M]),
            ("5\u{2212}6 minutes", &[5 * M]),
            ("1,5 to 2 hours", &[90 * M]),
            // A number word before the time is no part of it.
            ("each one 3 to 4 minutes", &[3 * M]),
            ("30 seconds to 1 minute", &[30]),
            ("45 to 90 seconds", &[45]),
        ];
        for (text, want) in table {
            assert_eq!(find(text), *want, "{text}");
        }
    }

    #[test]
    fn drops_under_a_second_over_a_day_and_repeats() {
        assert_eq!(find("Stir 1 second"), [1]);
        assert_eq!(find("Stir 0.5 minutes"), [30]);
        // Not rounded up to one.
        assert_eq!(find("Stir half a second"), Vec::<u32>::new());
        assert_eq!(find("Stir 0.01 minutes"), Vec::<u32>::new());
        // "A second" is the one after the first, as often as a time too short to count.
        assert_eq!(find("Fold a second time, give it a sec"), Vec::<u32>::new());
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
            "Bake 90s",
            "Since the 80s, 1990s food",
            "Bake of an hour",
            "Bake 1,500 minutes",
            "Rest 1h30",
            "Rest 2hr15",
            "Bake 1/2⁄2 hour",
            "Add a quarter cup, then three quarters of it",
            "Bake three quarters",
            "Add 1 and 1/2 cups, 1-1/2 tsp",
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

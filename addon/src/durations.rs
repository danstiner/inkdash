//! The durations a recipe step's English text names, for its timer chips.

// These three copy `protocol::cooking`'s bounds (`DURATIONS_MAX`, `DURATION_MIN_S`) and the timer's day
// ceiling. Replace them with that module's constants once #311 lands.

/// The most a step offers; later ones are dropped. The wire's `DURATIONS_MAX`.
pub const MAX: usize = 3;
/// The shortest offered, in seconds: the countdown shows minutes. The wire's `DURATION_MIN_S`.
pub const MIN_S: u32 = 60;
/// The longest offered, in seconds: a day, the longest a timer runs.
pub const MAX_S: u32 = 24 * 3600;

/// The durations `text` names, in order of appearance, in seconds.
///
/// - A number is a whole number, a decimal, a fraction (`1/2`, `1 1/2`, `1-1/2`, `1½`) or a word
///   (`one`, `twenty-five`, `half an`, `an`, `two and a half`, `a quarter`, `one and one-half`),
///   then a unit: hours, minutes or seconds, spelled out or short. `h` and `m` count only joined
///   to their number: `5m`, not `5 m`. `an hour and a half` and `3/4 of an hour` are read as
///   they say.
/// - Anything ambiguous gives nothing, never a part of it: `1,5 hours`, `1990s`, `five six minutes`.
/// - A compound adds units in falling order: `1 hour 20 minutes`, `1h, 30m`, `1 hour and 5 minutes`.
/// - A range gives its shorter end: `10-12 minutes`, `10 to 12 minutes`, `30 seconds to 1 minute`.
/// - One under [`MIN_S`], one over [`MAX_S`] and a repeat are dropped, and so is anything past [`MAX`].
///   A rounded fraction of a second is kept as the nearest second.
pub fn find(text: &str) -> Vec<u32> {
    let chars: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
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

/// Whether a number may start at `at`: not inside a word, a fraction, a decimal comma or after another
/// number word.
fn starts_phrase(c: &[char], at: usize) -> bool {
    let prev = c[at - 1];
    let decimal_comma = prev == ',' && at >= 2 && c[at - 2].is_ascii_digit();
    !prev.is_alphanumeric()
        && !is_slash(prev)
        && prev != '.'
        && !decimal_comma
        && !number_word_before(c, at)
}

fn is_slash(ch: char) -> bool {
    matches!(ch, '/' | '\u{2044}' | '\u{2215}')
}

/// Whether a number word ends just before `at`, with a space or hyphen between.
fn number_word_before(c: &[char], at: usize) -> bool {
    let mut end = at;
    while end > 0 && (c[end - 1].is_whitespace() || c[end - 1] == '-') {
        end -= 1;
    }
    let start = c[..end]
        .iter()
        .rposition(|ch| !ch.is_alphabetic())
        .map_or(0, |i| i + 1);
    let w: String = c[start..end].iter().collect();
    end < at && number_word(&w).is_some()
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
    if let Some((unit, rank, e)) = unit_after(c, end, low) {
        // "an hour and a half"
        let (low, e) = and_a_half(c, low, e);
        return Some((seconds(low, unit), e, rank));
    }
    let (high, end) = quantity(c, range_sep(c, end)?)?;
    let (unit, rank, e) = unit_after(c, end, high)?;
    Some((seconds(lesser(low, high), unit), e, rank))
}

/// The smaller of two ratios, by value.
fn lesser(a: Ratio, b: Ratio) -> Ratio {
    if u128::from(a.0) * u128::from(b.1) <= u128::from(b.0) * u128::from(a.1) {
        a
    } else {
        b
    }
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

/// The ratio in seconds per unit, rounded to the nearest second.
fn seconds((n, d): Ratio, unit: u64) -> u32 {
    let s = (u128::from(n) * u128::from(unit) * 2 + u128::from(d)) / (2 * u128::from(d));
    u32::try_from(s).unwrap_or(u32::MAX)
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

/// `five`, `twenty-five`, `forty five`; a number word beside another that does not join it is no number.
fn number_words(c: &[char], first: &str, mut end: usize) -> Option<(Ratio, usize)> {
    let mut value = number_word(first)?;
    let next_word = |end| word(c, skip_spaces(c, hyphen(c, end)));
    let (next, e) = next_word(end);
    if value >= 20
        && let Some(ones @ 1..=9) = number_word(&next)
    {
        value += ones;
        end = e;
    }
    if number_word(&next_word(end).0).is_some() {
        return None;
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

/// `3`, `1.5`, `1/2`, `1 1/2`, `1-1/2`, `1 and 1/2`, `1½` and `1 ½`.
fn digits(c: &[char], at: usize) -> Option<(Ratio, usize)> {
    let (whole, mut end) = number(c, at)?;
    let mut value = (whole, 1);
    if c.get(end) == Some(&'.')
        && let Some((frac, e)) = number(c, end + 1)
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

/// The unit after a quantity, with a space or a hyphen between (`10 minutes`, `10-minute`):
/// `(seconds in it, rank from the largest, end)`.
fn unit(c: &[char], at: usize) -> Option<(u64, usize, usize)> {
    let joined = c.get(at).is_some_and(|ch| ch.is_alphabetic());
    let start = if c.get(at) == Some(&'-') {
        at + 1
    } else {
        skip_spaces(c, at)
    };
    let (word, end) = word(c, start);
    Some(match word.as_str() {
        "hour" | "hours" | "hr" | "hrs" => (3600, 0, end),
        "h" if joined => (3600, 0, end),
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
            ("Bake half a minute then a minute", &[M]),
            ("Bake two hours", &[2 * H]),
            ("Bake for ONE hour", &[H]),
            ("Bake 5m", &[5 * M]),
            ("Bake 2h", &[2 * H]),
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
            "Bake 90s",
            "Since the 80s, 1990s food",
            "Bake of an hour",
            "Bake 1,5 hours",
            "Bake 1,500 minutes",
            "Bake twenty-twenty minutes",
            "Bake five six minutes",
            "Bake twenty-fifteen minutes",
            "Bake five-six minutes",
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

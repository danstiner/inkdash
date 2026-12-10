//! How the house writes times, from ICU: the patterns, the day periods and the weekday names.

use std::fmt;

use icu_datetime::fieldsets::{E, T};
use icu_datetime::input::{Date, DateTime, Time};
use icu_datetime::provider::names::DatetimeNamesMonthGregorianV1;
use icu_datetime::provider::semantic_skeletons::marker_attrs;
use icu_datetime::{DateTimeFormatter, DateTimeFormatterPreferences, parts};
use icu_decimal::DecimalFormatter;
use icu_decimal::input::Decimal;
use icu_locale::Locale as IcuLocale;
use icu_provider::prelude::*;
use protocol::{Locale, Period, Periods, TimeFormat};
use writeable::{Part, PartsWrite, Writeable};

use crate::text::display;

/// A language's way of writing times. It owns the text that [`Locale`] borrows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocaleText {
    pattern: String,
    with_weekday: String,
    /// The periods as the wire holds them, so [`Locale`] can borrow them.
    periods: Vec<u8>,
    weekdays: [String; 7],
    digits: Option<[String; 10]>,
}

impl LocaleText {
    /// The way `tag` (a BCP-47 tag such as `en-US` or `zh-TW`) writes times, or `None` when
    /// the tag is not valid or ICU has no data for its language.
    pub fn for_language(tag: &str) -> Option<Self> {
        let locale = IcuLocale::try_from_str(tag).ok()?;
        if !has_data(&locale) {
            return None;
        }
        let prefs = DateTimeFormatterPreferences::from(&locale);
        let time = DateTimeFormatter::try_new(prefs, T::hm()).ok()?;
        let with_day = DateTimeFormatter::try_new(prefs, E::short().with_time_hm()).ok()?;
        let digits = digits(&locale)?;

        // Monday the 8th and the days after it.
        let days = (8..15)
            .map(|day| Date::try_new_iso(2025, 12, day).ok())
            .collect::<Option<Vec<_>>>()?;
        let at = |hour, minute| Some(spans(&time.format(&time_of(hour, minute)?), digits));
        let at_day = |day: usize, hour, minute| {
            let input = DateTime {
                date: days[day].to_calendar(with_day.calendar()),
                time: time_of(hour, minute)?,
            };
            Some(spans(&with_day.format(&input), digits))
        };

        let periods = periods(at)?;
        // One list serves both patterns, so a language that writes the weekday form's
        // periods differently (as `zh-HK` does) has no text.
        if periods != self::periods(|hour, minute| at_day(0, hour, minute))? {
            return None;
        }
        let periods: Vec<Period<'_>> = periods
            .iter()
            .map(|(from, label)| Period {
                from: *from,
                label: label.as_str(),
            })
            .collect();
        let periods = minicbor::to_vec(Periods::from(&periods[..])).ok()?;

        // The names as the weekday form writes them: German abbreviates `Mo.` there.
        let mut weekdays: [String; 7] = Default::default();
        for (day, name) in weekdays.iter_mut().enumerate() {
            *name = display(&at_day(day, 9, 5)?.text_of(parts::WEEKDAY)?);
        }
        let ascii = digits.iter().zip('0'..='9').all(|(d, a)| *d == a);
        Some(LocaleText {
            pattern: display(&template(at)?),
            with_weekday: display(&template(|hour, minute| at_day(0, hour, minute))?),
            periods,
            weekdays,
            digits: (!ascii).then(|| digits.map(|d| display(&d.to_string()))),
        })
    }

    /// The wire form, borrowing this text.
    pub fn locale(&self) -> Locale<'_> {
        // `for_language` encoded these itself.
        let periods = minicbor::decode(&self.periods);
        debug_assert!(periods.is_ok());
        let periods = periods.unwrap_or(Periods::EMPTY);
        Locale {
            time: TimeFormat {
                pattern: &self.pattern,
                with_weekday: &self.with_weekday,
                periods,
            },
            weekdays: self.weekdays.each_ref().map(String::as_str),
            digits: self
                .digits
                .as_ref()
                .map(|d| d.each_ref().map(String::as_str)),
        }
    }
}

/// Where the day period's label changes through the day, from `(0, label)`; none when the
/// time has no day period.
fn periods(at: impl Fn(u16, u16) -> Option<Spans>) -> Option<Vec<(u16, String)>> {
    let mut periods: Vec<(u16, String)> = Vec::new();
    for minute in 0..1440u16 {
        let label = at(minute / 60, minute % 60)?.text_of(parts::DAY_PERIOD);
        let label = display(&label.unwrap_or_default());
        if periods.last().is_none_or(|(_, last)| *last != label) {
            periods.push((minute, label));
        }
    }
    if periods.iter().all(|(_, label)| label.is_empty()) {
        periods.clear();
    }
    Some(periods)
}

/// Whether ICU has month names for the language itself. For a language it lacks, the baked
/// provider answers with the root's and says so; the root is no one's way of writing a time.
/// (The time patterns are no test: a language that keeps the root's has none of its own.)
fn has_data(locale: &IcuLocale) -> bool {
    let data_locale = DataLocale::from(locale);
    if data_locale.is_unknown() {
        return false;
    }
    let request = DataRequest {
        id: DataIdentifierBorrowed::for_marker_attributes_and_locale(
            marker_attrs::WIDE,
            &data_locale,
        ),
        ..Default::default()
    };
    DataProvider::<DatetimeNamesMonthGregorianV1>::load(&icu_datetime::provider::Baked, request)
        .is_ok_and(|r| r.metadata.locale.is_none_or(|l| !l.is_unknown()))
}

fn time_of(hour: u16, minute: u16) -> Option<Time> {
    Time::try_new(u8::try_from(hour).ok()?, u8::try_from(minute).ok()?, 0, 0).ok()
}

/// What the locale writes for 0 to 9, a character each.
fn digits(locale: &IcuLocale) -> Option<[char; 10]> {
    let formatter = DecimalFormatter::try_new(locale.into(), Default::default()).ok()?;
    let mut digits = ['0'; 10];
    for (n, digit) in (0..10i32).zip(&mut digits) {
        let number = Decimal::from(n);
        let text = formatter.format(&number).write_to_string().into_owned();
        let mut chars = text.chars();
        *digit = chars.next().filter(|_| chars.next().is_none())?;
    }
    Some(digits)
}

/// The pattern that writes what `at(hour, minute)` formats, found from the parts of a time
/// whose hour has one digit, so a padded hour shows. `None` for an hour no token writes.
fn template(at: impl Fn(u16, u16) -> Option<Spans>) -> Option<String> {
    let hour = |hour| at(hour, 5)?.number(parts::HOUR);
    let (midnight, afternoon, (_, width)) = (hour(0)?.0, hour(13)?.0, hour(9)?);
    // In order: 24 at midnight is `k`; 13 in the afternoon is a 24-hour `H`; of the 12-hour
    // clocks, 12 at midnight is `h` and 0 is `K`.
    let token = match (midnight, afternoon, width) {
        (24, _, 1) => "{k}",
        (_, 13, 1) => "{H}",
        (_, 13, 2) => "{HH}",
        (12, _, 1) => "{h}",
        (12, _, 2) => "{hh}",
        (0, _, 1) => "{K}",
        _ => return None,
    };
    let probe = at(9, 5)?;
    let mut found: Vec<_> = probe
        .parts
        .iter()
        .filter_map(|&(start, end, part)| {
            let token = match part {
                p if p == parts::HOUR => token,
                p if p == parts::MINUTE => "{mm}",
                p if p == parts::DAY_PERIOD => "{p}",
                p if p == parts::WEEKDAY => "{E}",
                _ => return None,
            };
            Some((start, end, token))
        })
        .collect();
    found.sort_unstable();
    let (mut out, mut done) = (String::new(), 0);
    for (start, end, token) in found {
        out.push_str(&probe.text[done..start]);
        out.push_str(token);
        done = end;
    }
    out.push_str(&probe.text[done..]);
    Some(out)
}

/// A formatted text and the parts ICU says it is made of, as byte ranges.
struct Spans {
    text: String,
    parts: Vec<(usize, usize, Part)>,
    digits: [char; 10],
}

fn spans(formatted: &impl Writeable, digits: [char; 10]) -> Spans {
    let mut out = Spans {
        text: String::new(),
        parts: Vec::new(),
        digits,
    };
    // Writing to a string cannot fail.
    let _ = formatted.write_to_parts(&mut out);
    out
}

impl Spans {
    fn text_of(&self, part: Part) -> Option<String> {
        let &(start, end, _) = self.parts.iter().find(|(_, _, p)| *p == part)?;
        Some(self.text[start..end].to_owned())
    }

    /// The number the part writes, and how many digits it takes.
    fn number(&self, part: Part) -> Option<(u16, usize)> {
        let text = self.text_of(part)?;
        let mut value = 0u16;
        for c in text.chars() {
            let digit = self.digits.iter().position(|&d| d == c)?;
            value = value * 10 + u16::try_from(digit).ok()?;
        }
        Some((value, text.chars().count()))
    }
}

impl fmt::Write for Spans {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.text.push_str(s);
        Ok(())
    }
}

impl PartsWrite for Spans {
    type SubPartsWrite = Spans;

    fn with_part(
        &mut self,
        part: Part,
        mut f: impl FnMut(&mut Self::SubPartsWrite) -> fmt::Result,
    ) -> fmt::Result {
        let start = self.text.len();
        f(self)?;
        self.parts.push((start, self.text.len(), part));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::write_time;

    const LOCALES: &[&str] = &[
        "en-US", "en-GB", "en-AU", "en-IN", "en-CA", "de", "de-CH", "fr", "fr-CA", "es", "es-MX",
        "it", "pt-BR", "pt-PT", "nl", "sv", "da", "fi", "nb", "pl", "cs", "hu", "ro", "ru", "uk",
        "tr", "el", "he", "ar", "ar-EG", "fa", "ur", "bn", "hi", "mr", "ta", "ne", "my", "th",
        "vi", "id", "ja", "ko", "zh-CN", "zh-TW", "km", "sw", "ca", "hr",
    ];

    #[test]
    fn minutes_match_icu_in_every_locale() {
        let mut failures = Vec::new();
        for tag in LOCALES {
            let Some(text) = LocaleText::for_language(tag) else {
                failures.push(format!("{tag}: no text"));
                continue;
            };
            if let Some(why) = mismatch(tag, &text.locale()) {
                failures.push(format!("{tag}: {why}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn english_writes_12_hours_with_ascii_digits() {
        let text = LocaleText::for_language("en-US").unwrap();
        let l = text.locale();
        assert_eq!(l.time.pattern, "{h}:{mm}\u{202f}{p}");
        assert_eq!(l.weekdays[0], "Mon");
        assert_eq!(l.digits, None);
        assert_eq!(
            l.time
                .periods
                .iter()
                .map(|p| (p.from, p.label))
                .collect::<Vec<_>>(),
            [(0, "AM"), (720, "PM")]
        );
    }

    #[test]
    fn persian_carries_its_digits() {
        let text = LocaleText::for_language("fa").unwrap();
        assert_eq!(text.locale().digits.unwrap()[1], "\u{6f1}");
    }

    #[test]
    fn taiwan_has_more_than_two_periods() {
        let text = LocaleText::for_language("zh-TW").unwrap();
        assert!(text.locale().time.periods.iter().count() > 2);
    }

    #[test]
    fn hong_kong_has_no_text_as_its_weekday_form_has_other_periods() {
        assert_eq!(LocaleText::for_language("zh-HK"), None);
    }

    #[test]
    fn a_language_without_data_has_no_text() {
        for tag in ["und", "xx", "xx-US", "xx-Latn", "aa"] {
            assert_eq!(LocaleText::for_language(tag), None, "{tag}");
        }
        assert!(LocaleText::for_language("yo").is_some());
        assert_eq!(LocaleText::for_language("not a tag"), None);
    }

    #[test]
    fn the_wire_form_round_trips() {
        let text = LocaleText::for_language("zh-TW").unwrap();
        let bytes = minicbor::to_vec(text.locale()).unwrap();
        assert_eq!(
            minicbor::decode::<Locale<'_>>(&bytes).unwrap(),
            text.locale()
        );
    }

    /// The first minute (or weekday) where `locale` writes something other than ICU does.
    fn mismatch(tag: &str, locale: &Locale<'_>) -> Option<String> {
        let id = IcuLocale::try_from_str(tag).unwrap();
        let prefs = DateTimeFormatterPreferences::from(&id);
        let time = DateTimeFormatter::try_new(prefs, T::hm()).unwrap();
        let with_day = DateTimeFormatter::try_new(prefs, E::short().with_time_hm()).unwrap();
        // The days from a Monday that is not the one the build probed.
        for minute in 0..1440u16 {
            let t = time_of(minute / 60, minute % 60).unwrap();
            let want = display(&time.format(&t).to_string());
            let mut got = String::new();
            write_time(&mut got, Some(locale), minute, None).unwrap();
            if got != want {
                return Some(format!("{minute}: wrote {got:?}, ICU {want:?}"));
            }
        }
        for weekday in 0..7 {
            for minute in 0..1440u16 {
                let input = DateTime {
                    date: Date::try_new_iso(2031, 5, 5 + weekday)
                        .unwrap()
                        .to_calendar(with_day.calendar()),
                    time: time_of(minute / 60, minute % 60).unwrap(),
                };
                let want = display(&with_day.format(&input).to_string());
                let mut got = String::new();
                write_time(&mut got, Some(locale), minute, Some(weekday as usize)).unwrap();
                if got != want {
                    return Some(format!(
                        "day {weekday} {minute}: wrote {got:?}, ICU {want:?}"
                    ));
                }
            }
        }
        None
    }
}

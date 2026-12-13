//! How the house writes times, from ICU.

use std::fmt;

use icu_casemap::TitlecaseMapper;
use icu_casemap::options::{TitlecaseOptions, TrailingCase};
use icu_datetime::fieldsets::enums::DateFieldSet;
use icu_datetime::fieldsets::{E, T};
use icu_datetime::input::{Date, DateTime, Time};
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames, WeekdayNameLength};
use icu_datetime::provider::names::DatetimeNamesMonthGregorianV1;
use icu_datetime::provider::semantic_skeletons::marker_attrs;
use icu_datetime::{DateTimeFormatter, DateTimeFormatterPreferences, parts};
use icu_decimal::DecimalFormatter;
use icu_decimal::input::Decimal;
use icu_locale::Locale as IcuLocale;
use icu_provider::prelude::*;
use protocol::{ClockFormat, HourFormat, Locale, Period, Periods, TimeFormat};
use writeable::{Part, PartsWrite, TryWriteable, Writeable};

use crate::pattern::{self, Item};
use crate::standalone_titlecase::TITLECASE_STANDALONE_WEEKDAYS;
use crate::text::display;

/// A language's way of writing times: the text, all in NFC, that [`Locale`] borrows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocaleText {
    pattern: String,
    with_weekday: String,
    /// How the clock writes the hours, and what it puts before the minutes.
    hours: HourFormat,
    separator: String,
    /// CBOR for [`Periods`] to borrow: a `Vec<Period>` here would borrow from its own struct.
    periods: Vec<u8>,
    /// The stand-alone short names, for a label on its own.
    weekdays: [String; 7],
    /// The names as the weekday-and-time pattern writes them;
    /// `None` when they are the stand-alone ones.
    weekdays_in_time: Option<[String; 7]>,
    digits: Option<[String; 10]>,
    /// The minus sign, when it is not ASCII `-`.
    minus: Option<String>,
}

impl LocaleText {
    /// How `tag` (BCP-47, such as `zh-TW`) writes times. `None` for an invalid tag, a language
    /// ICU has no data for, or one the patterns cannot write: no digits, no day periods that
    /// serve both patterns, no clock style, or a pattern field no token writes. A minus sign
    /// that is not written directly before the number is not among these: the language keeps its text, with ASCII
    /// `-` and a warning.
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
        let at = |hour, minute| Some(spans(&time.format(&time_of(hour, minute)?)));
        let at_day = |day: usize, hour, minute| {
            let input = DateTime {
                date: days[day].to_calendar(with_day.calendar()),
                time: time_of(hour, minute)?,
            };
            Some(spans(&with_day.format(&input)))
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

        let mut in_time: [String; 7] = Default::default();
        for (day, name) in in_time.iter_mut().enumerate() {
            *name = display(&at_day(day, 9, 5)?.text_of(parts::WEEKDAY)?);
        }
        // A failure here costs the stand-alone form, not the language.
        let weekdays = standalone_weekdays(&locale, prefs).unwrap_or_else(|step| {
            log::warn!("the stand-alone weekday names of {tag} failed at {step}; using the ones beside a time");
            in_time.clone()
        });
        let weekdays_in_time = (in_time != weekdays).then_some(in_time);
        let ascii = digits.iter().zip('0'..='9').all(|(d, a)| *d == a);
        // The patterns ICU used, which the time of day does not change.
        let pattern = pattern_of(&time.format(&time_of(9, 5)?));
        let with_day_pattern = DateTime {
            date: days[0].to_calendar(with_day.calendar()),
            time: time_of(9, 5)?,
        };
        let with_day_pattern = pattern_of(&with_day.format(&with_day_pattern));
        let (hours, separator) = clock_format(tag, &pattern)?;
        let pattern = display(&template(&pattern)?);
        let with_weekday = display(&template(&with_day_pattern)?);
        // Last, so that a language rejected above logs nothing. A sign not written directly
        // before the number costs the sign, not the language.
        let minus = minus(&locale).unwrap_or_else(|why| {
            log::warn!("the minus sign of {tag} {why}; using ASCII `-`");
            "-".to_owned()
        });
        Some(LocaleText {
            hours,
            separator,
            pattern,
            with_weekday,
            periods,
            weekdays,
            weekdays_in_time,
            digits: (!ascii).then(|| digits.map(|d| display(&d.to_string()))),
            minus: (minus != "-").then_some(minus),
        })
    }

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
                clock: ClockFormat {
                    hours: self.hours,
                    separator: &self.separator,
                },
            },
            weekdays: self.weekdays.each_ref().map(String::as_str),
            weekdays_in_time: self
                .weekdays_in_time
                .as_ref()
                .map(|d| d.each_ref().map(String::as_str)),
            digits: self
                .digits
                .as_ref()
                .map(|d| d.each_ref().map(String::as_str)),
            minus: self.minus.as_deref(),
        }
    }
}

/// The stand-alone abbreviated weekday names (CLDR's `ccc`), Monday first, titlecased where
/// CLDR says so (ICU4X has no context transforms). `Err` names the step that failed.
fn standalone_weekdays(
    locale: &IcuLocale,
    prefs: DateTimeFormatterPreferences,
) -> Result<[String; 7], &'static str> {
    let mut names: FixedCalendarDateTimeNames<_, DateFieldSet> =
        FixedCalendarDateTimeNames::try_new(prefs).map_err(|_| "creating the name loader")?;
    names
        .include_weekday_names(WeekdayNameLength::StandaloneAbbreviated)
        .map_err(|_| "loading the names")?;
    let pattern: DateTimePattern = "ccc".parse().map_err(|_| "parsing the pattern")?;
    let mut out: [String; 7] = Default::default();
    // Monday the 8th and the days after it.
    for (name, day) in out.iter_mut().zip(8..) {
        let date = Date::try_new_gregorian(2025, 12, day).map_err(|_| "building a date")?;
        let mut text = String::new();
        names
            .with_pattern_unchecked(&pattern)
            .format(&date)
            .try_write_to(&mut text)
            .map_err(|_| "writing a name")?
            .map_err(|_| "formatting a name")?;
        *name = display(&text);
    }
    if titlecased(locale) {
        let mapper = TitlecaseMapper::new();
        let mut options = TitlecaseOptions::default();
        options.trailing_case = Some(TrailingCase::Unchanged);
        for name in &mut out {
            *name = display(&mapper.titlecase_segment_to_string(name, &locale.id, options));
        }
    }
    Ok(out)
}

/// Whether CLDR titlecases the stand-alone weekdays of `tag`: the full identifier, the
/// language and region, then the language alone, are looked up in the generated list.
fn titlecased(locale: &IcuLocale) -> bool {
    let id = &locale.id;
    let lang = id.language.as_str();
    let candidates = [
        Some(id.to_string()),
        id.region.map(|r| format!("{lang}-{r}")),
        Some(lang.to_owned()),
    ];
    candidates.iter().flatten().any(|c| {
        TITLECASE_STANDALONE_WEEKDAYS
            .binary_search(&c.as_str())
            .is_ok()
    })
}

/// The UTS 35 pattern ICU wrote `formatted` with.
fn pattern_of(formatted: &icu_datetime::FormattedDateTime<'_>) -> Vec<Item> {
    pattern::parse(&formatted.pattern().to_string())
}

/// The clock's hour style and separator, from the `hm` pattern. The separator is the literal
/// text between the hour and the minutes; a day period or text before the hour or after the
/// minutes is dropped (Bulgarian writes `ч.` after the minutes). A pattern with no such text
/// (the minutes first, a field between them, or a separator past
/// [`ClockFormat::SEPARATOR_MAX`]) gets `:`, with a warning. `None` for an hour no style
/// writes.
fn clock_format(tag: &str, items: &[Item]) -> Option<(HourFormat, String)> {
    let at = |wanted: fn(char) -> bool| {
        items
            .iter()
            .position(|i| matches!(i, Item::Field(c, _) if wanted(*c)))
    };
    let hour = at(|c| "HhKk".contains(c))?;
    let Item::Field(letter, width) = items[hour] else {
        return None;
    };
    let hours = match (letter, width) {
        ('H', 1) => HourFormat::H,
        ('H', 2) => HourFormat::HH,
        ('k', 1) => HourFormat::k,
        ('k', 2) => HourFormat::kk,
        ('h', 1) => HourFormat::h,
        ('h', 2) => HourFormat::hh,
        ('K', 1) => HourFormat::K,
        ('K', 2) => HourFormat::KK,
        _ => return None,
    };
    let between = match at(|c| c == 'm') {
        Some(minute) if hour < minute => match &items[hour + 1..minute] {
            [] => Some(""),
            [Item::Literal(text)] => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    };
    let separator = between
        .map(display)
        .filter(|separator| separator.len() <= ClockFormat::SEPARATOR_MAX);
    let separator = separator.unwrap_or_else(|| {
        log::warn!("the clock of {tag} has no separator that fits; using a colon");
        ":".to_owned()
    });
    Some((hours, separator))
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

/// Whether ICU has month names for the language itself. For one it lacks, the baked provider
/// answers with the root's and names the root as the resolved locale, a behaviour that
/// `a_language_without_data_has_no_text` guards. The time patterns are no test: a language
/// that keeps the root's has none of its own.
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

/// The locale's minus sign, as ICU writes it before a negative number. `Err` says why not, for
/// a language that writes the sign anywhere but directly before the number, or anything
/// else around it.
fn minus(locale: &IcuLocale) -> Result<String, &'static str> {
    let formatter = DecimalFormatter::try_new(locale.into(), Default::default())
        .map_err(|_| "has no number formatter")?;
    let written = spans(&formatter.format(&Decimal::from(-1i32)));
    let sign = written
        .text_of(icu_decimal::parts::MINUS_SIGN)
        .ok_or("is not marked in a negative number")?;
    let number = written
        .text_of(icu_decimal::parts::INTEGER)
        .ok_or("has no number beside it")?;
    if written.text == format!("{sign}{number}") {
        Ok(display(&sign))
    } else {
        Err("is not written directly before the number")
    }
}

/// The protocol's pattern for `items`: the same literals, and a token for each field. `None`
/// for a field no token writes, such as seconds.
fn template(items: &[Item]) -> Option<String> {
    let mut out = String::new();
    for item in items {
        match item {
            Item::Literal(text) => out.push_str(text),
            Item::Field(letter, width) => out.push_str(match (letter, width) {
                ('H', 1) => "{H}",
                ('H', 2) => "{HH}",
                ('h', 1) => "{h}",
                ('h', 2) => "{hh}",
                ('K', 1) => "{K}",
                ('K', 2) => "{KK}",
                ('k', 1) => "{k}",
                ('k', 2) => "{kk}",
                ('m', 1 | 2) => "{mm}",
                ('a' | 'b' | 'B', _) => "{p}",
                ('E' | 'e' | 'c', _) => "{E}",
                _ => return None,
            }),
        }
    }
    Some(out)
}

/// A formatted text and the parts ICU says it is made of, as byte ranges.
struct Spans {
    text: String,
    parts: Vec<(usize, usize, Part)>,
}

fn spans(formatted: &impl Writeable) -> Spans {
    let mut out = Spans {
        text: String::new(),
        parts: Vec::new(),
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
            // Full text: seven stand-alone names, none of them empty.
            if text.weekdays.iter().any(|d| d.is_empty()) {
                failures.push(format!("{tag}: an empty weekday name"));
            }
            if let Some(why) = mismatch(tag, &text.locale()) {
                failures.push(format!("{tag}: {why}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// The clock's hour style and separator, with the CLDR pattern for `hm` that ICU's data
    /// writes for the language (day periods and text after the minutes are left out of the
    /// format). Read off the data, not remembered: `es` and `bg` write two-digit hours.
    #[test]
    fn the_clock_format_follows_the_hour_minute_pattern() {
        use HourFormat::*;
        let table: &[(&str, &str, HourFormat, &str)] = &[
            ("en-US", "h:mm a", h, ":"),
            ("en-GB", "HH:mm", HH, ":"),
            ("de", "HH:mm", HH, ":"),
            ("es", "HH:mm", HH, ":"),
            ("fi", "H.mm", H, "."),
            ("da", "HH.mm", HH, "."),
            ("fr-CA", "HH 'h' mm", HH, " h "),
            ("ja", "H:mm", H, ":"),
            // ICU's Japanese 12-hour pattern writes 12 at midnight, so it is `h`.
            ("ja-u-hc-h12", "ah:mm", h, ":"),
            ("ja-u-hc-h11", "aK:mm", K, ":"),
            ("ko", "a h:mm", h, ":"),
            ("zh-CN", "HH:mm", HH, ":"),
            ("zh-TW", "Bh:mm", h, ":"),
            ("bg", "HH:mm ч.", HH, ":"),
            ("gu", "hh:mm a", hh, ":"),
        ];
        let mut failures = Vec::new();
        for &(tag, pattern, hours, separator) in table {
            // The pattern ICU's data really has, narrow spaces as spaces.
            let id = IcuLocale::try_from_str(tag).unwrap();
            let time = DateTimeFormatter::try_new((&id).into(), T::hm()).unwrap();
            let icu = time.format(&time_of(9, 5).unwrap()).pattern().to_string();
            if icu.replace('\u{202f}', " ") != pattern {
                failures.push(format!("{tag}: ICU writes {icu:?}, not {pattern:?}"));
            }
            let text = LocaleText::for_language(tag).unwrap();
            let clock = text.locale().time.clock;
            if (clock.hours, clock.separator) != (hours, separator) {
                failures.push(format!(
                    "{tag} ({pattern}): {:?} {:?}, want {hours:?} {separator:?}",
                    clock.hours, clock.separator
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn no_separator_the_data_has_is_over_the_cap() {
        // The longest in every language and region with data is ` h ` for `fr-CA`.
        for tag in LOCALES {
            let text = LocaleText::for_language(tag).unwrap();
            assert!(text.separator.len() <= ClockFormat::SEPARATOR_MAX, "{tag}");
        }
    }

    fn clock_of(pattern: &str) -> Option<(HourFormat, String)> {
        clock_format("x", &pattern::parse(pattern))
    }

    #[test]
    fn the_clock_format_of_hand_written_patterns() {
        use HourFormat::*;
        let ok = |hours, separator: &str| Some((hours, separator.to_owned()));
        for (pattern, want) in [
            ("H:mm", ok(H, ":")),
            ("HH:mm", ok(HH, ":")),
            ("h:mm", ok(h, ":")),
            ("hh:mm", ok(hh, ":")),
            ("K:mm", ok(K, ":")),
            ("KK:mm", ok(KK, ":")),
            ("k:mm", ok(k, ":")),
            ("kk:mm", ok(kk, ":")),
            ("HH 'h' mm", ok(HH, " h ")),
            ("H.mm", ok(H, ".")),
            ("Hmm", ok(H, "")),
            ("a h:mm", ok(h, ":")),
            ("h:mm a", ok(h, ":")),
            ("ah:mm", ok(h, ":")),
            ("H:mm 'ч.'", ok(H, ":")),
        ] {
            assert_eq!(clock_of(pattern), want, "{pattern}");
        }
        // No hour field, or an hour no style writes.
        assert_eq!(clock_of("mm"), None);
        assert_eq!(clock_of("HHH:mm"), None);
    }

    /// Every hour field UTS 35 defines has a clock format and a template.
    #[test]
    fn every_hour_field_has_a_clock_format_and_a_template() {
        use HourFormat::*;
        for (field, hours, token) in [
            ("H", H, "{H}"),
            ("HH", HH, "{HH}"),
            ("h", h, "{h}"),
            ("hh", hh, "{hh}"),
            ("K", K, "{K}"),
            ("KK", KK, "{KK}"),
            ("k", k, "{k}"),
            ("kk", kk, "{kk}"),
        ] {
            let pattern = format!("{field}:mm");
            assert_eq!(
                clock_of(&pattern),
                Some((hours, ":".to_owned())),
                "{pattern}"
            );
            let items = pattern::parse(&pattern);
            assert_eq!(
                template(&items),
                Some(format!("{token}:{{mm}}")),
                "{pattern}"
            );
        }
        assert_eq!(HourFormat::ALL.len(), 8);
    }

    #[test]
    fn a_pattern_with_no_text_between_hour_and_minutes_gets_a_colon() {
        let colon = Some((HourFormat::HH, ":".to_owned()));
        // The minutes first.
        assert_eq!(clock_of("mm:HH"), colon);
        // A day period between them.
        assert_eq!(clock_of("HH a mm"), colon);
        assert_eq!(clock_of("HH 'x' a mm"), colon);
        // A separator past the cap.
        assert_eq!(clock_of("HH 'o''clock' mm"), colon);
        // No minutes.
        assert_eq!(clock_of("HH"), colon);
    }

    #[test]
    fn the_template_of_hand_written_patterns() {
        let t = |pattern: &str| template(&pattern::parse(pattern));
        assert_eq!(t("h:mm a").as_deref(), Some("{h}:{mm} {p}"));
        assert_eq!(t("a h:mm").as_deref(), Some("{p} {h}:{mm}"));
        assert_eq!(t("hh:mm B").as_deref(), Some("{hh}:{mm} {p}"));
        assert_eq!(t("EEE HH:mm").as_deref(), Some("{E} {HH}:{mm}"));
        assert_eq!(t("ccc, H:mm").as_deref(), Some("{E}, {H}:{mm}"));
        assert_eq!(t("k:mm").as_deref(), Some("{k}:{mm}"));
        assert_eq!(t("kk:mm").as_deref(), Some("{kk}:{mm}"));
        assert_eq!(t("KK:mm").as_deref(), Some("{KK}:{mm}"));
        assert_eq!(t("K:mm").as_deref(), Some("{K}:{mm}"));
        assert_eq!(t("HH 'h' mm").as_deref(), Some("{HH} h {mm}"));
        // Fields no token writes.
        assert_eq!(t("HH:mm:ss"), None);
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

    /// A label on its own is the stand-alone form; beside a time, the pattern's own.
    #[test]
    fn weekday_labels_are_the_stand_alone_names() {
        let week = |tag: &str| {
            let text = LocaleText::for_language(tag).unwrap();
            let l = text.locale();
            (
                l.weekdays.map(str::to_owned),
                l.weekdays_in_time.map(|d| d.map(str::to_owned)),
            )
        };
        let (de, de_time) = week("de");
        assert_eq!(de[0], "Mo");
        assert_eq!(de[6], "So");
        assert_eq!(de_time.unwrap()[0], "Mo.");
        // CLDR titlecases these stand-alone names, which ICU4X's data leaves lowercase.
        let (fr, fr_time) = week("fr");
        assert_eq!(fr[0], "Lun.");
        // Beside a time, the pattern keeps its own lowercase.
        assert_eq!(fr_time.unwrap()[0], "lun.");
        assert_eq!(week("es").0[0], "Lun");
        assert_eq!(week("es").0[2], "Mié");
        assert_eq!(week("ru").0[0], "Пн");
        assert_eq!(week("nl").0[0], "Ma");
        let (ja, ja_time) = week("ja");
        assert_eq!(ja[0], "月");
        assert_eq!(ja_time, None);
        let (en, en_time) = week("en-US");
        assert_eq!(en[0], "Mon");
        assert_eq!(en[6], "Sun");
        assert_eq!(en_time, None);
    }

    #[test]
    fn the_titlecase_list_is_sorted_and_within_the_tested_locales() {
        let list = TITLECASE_STANDALONE_WEEKDAYS;
        assert!(list.is_sorted_by(|a, b| a < b));
        for tag in list {
            assert!(LOCALES.contains(tag), "{tag} is not in LOCALES");
        }
    }

    /// A language with no rule keeps ICU's names, and a region follows its language.
    #[test]
    fn titlecasing_follows_the_list() {
        assert_eq!(LocaleText::for_language("de").unwrap().weekdays[0], "Mo");
        assert_eq!(
            LocaleText::for_language("fr-BE").unwrap().weekdays[0],
            "Lun."
        );
        assert_eq!(
            LocaleText::for_language("pt-BR").unwrap().weekdays[0],
            "Seg."
        );
    }

    #[test]
    fn minus_signs_match_icu_in_every_locale() {
        let mut failures = Vec::new();
        for tag in LOCALES {
            let Some(text) = LocaleText::for_language(tag) else {
                failures.push(format!("{tag}: no text"));
                continue;
            };
            let locale = IcuLocale::try_from_str(tag).unwrap();
            let formatter =
                DecimalFormatter::try_new((&locale).into(), Default::default()).unwrap();
            let written = spans(&formatter.format(&Decimal::from(-12i32)));
            let number = written.text_of(icu_decimal::parts::INTEGER).unwrap();
            let sign = text.locale().minus.unwrap_or("-").to_owned();
            if sign.len() > Locale::MINUS_MAX {
                failures.push(format!("{tag}: the sign {sign:?} is over the cap"));
            }
            if display(&written.text) != format!("{sign}{}", display(&number)) {
                failures.push(format!(
                    "{tag}: ICU writes {:?}, the sign is {sign:?}",
                    written.text
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn the_minus_sign_is_ascii_or_the_locales_own() {
        let minus = |tag| {
            LocaleText::for_language(tag)
                .unwrap()
                .locale()
                .minus
                .map(str::to_owned)
        };
        assert_eq!(minus("en-US"), None);
        assert_eq!(minus("sv").as_deref(), Some("\u{2212}"));
        // Arabic puts a mark ahead of the hyphen so that it keeps its place in the line.
        assert_eq!(minus("ar-EG").as_deref(), Some("\u{61c}-"));
        assert_eq!(minus("fa").as_deref(), Some("\u{200e}\u{2212}"));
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

    /// Where `locale` first differs from the oracle: ICU's own output for the same instant.
    fn mismatch(tag: &str, locale: &Locale<'_>) -> Option<String> {
        let id = IcuLocale::try_from_str(tag).unwrap();
        let prefs = DateTimeFormatterPreferences::from(&id);
        let time = DateTimeFormatter::try_new(prefs, T::hm()).unwrap();
        let with_day = DateTimeFormatter::try_new(prefs, E::short().with_time_hm()).unwrap();
        for minute in 0..1440u16 {
            let t = time_of(minute / 60, minute % 60).unwrap();
            let want = display(&time.format(&t).to_string());
            let mut got = String::new();
            write_time(&mut got, Some(locale), minute, None).unwrap();
            if got != want {
                return Some(format!("{minute}: wrote {got:?}, ICU {want:?}"));
            }
        }
        // A week from a Monday other than the one `for_language` probed.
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

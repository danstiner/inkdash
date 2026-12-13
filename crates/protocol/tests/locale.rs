use minicbor::Encoder;
use protocol::{ClockFormat, HourFormat, Locale, Period, Periods, TimeFormat, write_time};

const AM_PM: &[Period] = &[
    Period {
        from: 0,
        label: "AM",
    },
    Period {
        from: 720,
        label: "PM",
    },
];
const KOREAN: &[Period] = &[
    Period {
        from: 0,
        label: "오전",
    },
    Period {
        from: 720,
        label: "오후",
    },
];
const TAIWAN: &[Period] = &[
    Period {
        from: 0,
        label: "凌晨",
    },
    Period {
        from: 300,
        label: "早上",
    },
    Period {
        from: 720,
        label: "中午",
    },
    Period {
        from: 780,
        label: "下午",
    },
    Period {
        from: 1080,
        label: "晚上",
    },
];
const EASTERN_ARABIC: [&str; 10] = ["۰", "۱", "۲", "۳", "۴", "۵", "۶", "۷", "۸", "۹"];

fn english() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{h}:{mm} {p}",
            with_weekday: "{E} {h}:{mm} {p}",
            periods: Periods::from(AM_PM),
            clock: ClockFormat::FALLBACK,
        },
        weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        digits: None,
        weekdays_in_time: None,
        minus: None,
    }
}

fn korean() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{p} {h}:{mm}",
            with_weekday: "({E}) {p} {h}:{mm}",
            periods: Periods::from(KOREAN),
            clock: ClockFormat::FALLBACK,
        },
        weekdays: ["월", "화", "수", "목", "금", "토", "일"],
        digits: None,
        weekdays_in_time: None,
        minus: None,
    }
}

fn taiwan() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{p}{h}:{mm}",
            with_weekday: "{E}{p}{h}:{mm}",
            periods: Periods::from(TAIWAN),
            clock: ClockFormat::FALLBACK,
        },
        weekdays: ["週一", "週二", "週三", "週四", "週五", "週六", "週日"],
        digits: None,
        weekdays_in_time: None,
        minus: None,
    }
}

fn persian() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{H}:{mm}",
            with_weekday: "{E}، {H}:{mm}",
            periods: Periods::EMPTY,
            clock: ClockFormat::FALLBACK,
        },
        weekdays: ["د", "س", "چ", "پ", "ج", "ش", "ی"],
        digits: Some(EASTERN_ARABIC),
        weekdays_in_time: None,
        minus: Some("\u{200e}\u{2212}"),
    }
}

fn twenty_four() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{HH}:{mm}",
            with_weekday: "{E} {HH}:{mm}",
            periods: Periods::EMPTY,
            clock: ClockFormat::FALLBACK,
        },
        ..english()
    }
}

fn time(locale: Option<&Locale>, minute: u16, weekday: Option<usize>) -> String {
    let mut out = String::new();
    write_time(&mut out, locale, minute, weekday).unwrap();
    out
}

fn with_pattern(pattern: &'static str) -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern,
            with_weekday: pattern,
            ..english().time
        },
        ..english()
    }
}

#[test]
fn english_writes_the_edges_of_the_day() {
    let l = english();
    let at = |m| time(Some(&l), m, None);
    assert_eq!(at(0), "12:00 AM");
    assert_eq!(at(59), "12:59 AM");
    assert_eq!(at(719), "11:59 AM");
    assert_eq!(at(720), "12:00 PM");
    assert_eq!(at(779), "12:59 PM");
    assert_eq!(at(1439), "11:59 PM");
    assert_eq!(time(Some(&l), 1265, Some(0)), "Mon 9:05 PM");
    assert_eq!(time(Some(&l), 1265, Some(6)), "Sun 9:05 PM");
}

#[test]
fn korean_puts_the_period_first() {
    let l = korean();
    assert_eq!(time(Some(&l), 1265, None), "오후 9:05");
    assert_eq!(time(Some(&l), 1265, Some(0)), "(월) 오후 9:05");
    assert_eq!(time(Some(&l), 0, None), "오전 12:00");
}

#[test]
fn taiwan_has_more_than_two_periods_and_no_space() {
    let l = taiwan();
    let at = |m| time(Some(&l), m, None);
    assert_eq!(at(0), "凌晨12:00");
    assert_eq!(at(299), "凌晨4:59");
    assert_eq!(at(300), "早上5:00");
    assert_eq!(at(720), "中午12:00");
    assert_eq!(at(780), "下午1:00");
    assert_eq!(at(1079), "下午5:59");
    assert_eq!(at(1265), "晚上9:05");
    assert_eq!(time(Some(&l), 1265, Some(0)), "週一晚上9:05");
}

#[test]
fn persian_writes_every_digit_through_the_table() {
    let l = persian();
    assert_eq!(time(Some(&l), 0, None), "۰:۰۰");
    assert_eq!(time(Some(&l), 1439, None), "۲۳:۵۹");
    assert_eq!(time(Some(&l), 1265, Some(1)), "س، ۲۱:۰۵");
}

#[test]
fn twenty_four_hours_pad_the_hour() {
    let l = twenty_four();
    assert_eq!(time(Some(&l), 0, None), "00:00");
    assert_eq!(time(Some(&l), 59, None), "00:59");
    assert_eq!(time(Some(&l), 545, None), "09:05");
    assert_eq!(time(Some(&l), 1439, None), "23:59");
    assert_eq!(time(Some(&l), 545, Some(2)), "Wed 09:05");
}

#[test]
fn hour_tokens_at_their_edges() {
    let at = |pattern, m| time(Some(&with_pattern(pattern)), m, None);
    for (m, h, hh, big_h, k, big_k) in [
        (0, "12", "12", "0", "24", "0"),
        (60, "1", "01", "1", "1", "1"),
        (660, "11", "11", "11", "11", "11"),
        (720, "12", "12", "12", "12", "0"),
        (780, "1", "01", "13", "13", "1"),
        (1439, "11", "11", "23", "23", "11"),
    ] {
        assert_eq!(at("{h}", m), h);
        assert_eq!(at("{hh}", m), hh);
        assert_eq!(at("{H}", m), big_h);
        assert_eq!(at("{k}", m), k);
        assert_eq!(at("{K}", m), big_k);
    }
    assert_eq!(at("{HH}", 60), "01");
    assert_eq!(at("{K}", 0), "0");
    assert_eq!(at("{k}", 0), "24");
}

#[test]
fn text_that_is_no_token_is_copied() {
    let at = |pattern| time(Some(&with_pattern(pattern)), 545, None);
    assert_eq!(at("{"), "{");
    assert_eq!(at("{x} {H"), "{x} {H");
    assert_eq!(at("{{H}}"), "{9}");
    assert_eq!(at("{}"), "{}");
    assert_eq!(at("{E}"), "");
    assert_eq!(at("{p}"), "AM");
}

#[test]
fn a_period_applies_from_its_minute_and_none_before_the_first() {
    let late = [Period {
        from: 100,
        label: "x",
    }];
    let mut l = with_pattern("[{p}]");
    l.time.periods = Periods::from(&late[..]);
    assert_eq!(time(Some(&l), 99, None), "[]");
    assert_eq!(time(Some(&l), 100, None), "[x]");
}

#[test]
fn a_weekday_out_of_range_or_missing_writes_the_time_alone() {
    let l = english();
    assert_eq!(time(Some(&l), 545, Some(7)), "9:05 AM");
    assert_eq!(time(Some(&l), 545, None), "9:05 AM");
}

#[test]
fn a_time_writes_its_own_weekday_names_when_the_locale_has_them() {
    let mut l = english();
    l.weekdays = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    assert_eq!(time(Some(&l), 545, Some(0)), "Mo 9:05 AM");
    l.weekdays_in_time = Some(["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."]);
    assert_eq!(time(Some(&l), 545, Some(0)), "Mo. 9:05 AM");
    let bytes = minicbor::to_vec(l).unwrap();
    assert_eq!(minicbor::decode::<Locale>(&bytes).unwrap(), l);
}

#[test]
fn without_a_locale_it_is_24_hours_ascii_and_english_weekdays() {
    assert_eq!(time(None, 0, None), "00:00");
    assert_eq!(time(None, 1265, Some(0)), "Mon 21:05");
    assert_eq!(time(None, 1265, Some(6)), "Sun 21:05");
    assert_eq!(time(None, 1439, None), "23:59");
}

#[test]
fn a_minute_past_the_day_wraps() {
    assert_eq!(time(None, 1440 + 61, None), "01:01");
}

#[test]
fn every_minute_of_the_day_writes_five_characters_in_24_hours() {
    let l = twenty_four();
    for m in 0..1440 {
        let t = time(Some(&l), m, None);
        assert_eq!(t, format!("{:02}:{:02}", m / 60, m % 60));
    }
}

#[test]
fn encoded_sizes_of_the_hand_written_locales() {
    let size = |l: &Locale| minicbor::to_vec(l).unwrap().len();
    assert_eq!(size(&english()), 78);
    assert_eq!(size(&korean()), 88);
    assert_eq!(size(&taiwan()), 137);
    assert_eq!(size(&persian()), 92);
}

#[test]
fn locales_round_trip() {
    for l in [english(), korean(), taiwan(), persian(), twenty_four()] {
        let bytes = minicbor::to_vec(l).unwrap();
        assert_eq!(minicbor::decode::<Locale>(&bytes).unwrap(), l);
    }
}

#[test]
fn a_later_minor_may_add_to_a_locale_a_time_format_and_a_period() {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(6).unwrap(); // locale
    e.array(5).unwrap(); // time format
    e.str("{h}:{mm} {p}")
        .unwrap()
        .str("{E} {h}:{mm} {p}")
        .unwrap();
    e.array(2).unwrap(); // periods
    e.array(3)
        .unwrap()
        .u16(0)
        .unwrap()
        .str("AM")
        .unwrap()
        .str("x")
        .unwrap();
    e.array(2).unwrap().u16(720).unwrap().str("PM").unwrap();
    e.array(2).unwrap().u8(1).unwrap().str(":").unwrap(); // clock
    e.str("time format extra").unwrap();
    e.array(7).unwrap();
    for d in english().weekdays {
        e.str(d).unwrap();
    }
    e.null().unwrap(); // digits
    e.null().unwrap(); // weekdays in a time
    e.null().unwrap(); // minus
    e.str("locale extra").unwrap();
    let l: Locale = minicbor::decode(&out).unwrap();
    assert_eq!(l, english());
}

#[test]
fn a_period_that_does_not_fit_a_minute_is_an_error() {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(1)
        .unwrap()
        .array(2)
        .unwrap()
        .u32(70_000)
        .unwrap()
        .str("x")
        .unwrap();
    assert!(minicbor::decode::<Periods>(&out).is_err());
}

#[test]
fn a_long_run_of_braces_is_copied_quickly() {
    // A scan to the end of the pattern for every brace would take quadratic time.
    let pattern = format!("{}}}", "{".repeat(100_000));
    let mut l = english();
    l.time.pattern = &pattern;
    assert_eq!(time(Some(&l), 545, None), pattern);
    let pattern = format!("{}{{H}}", "{".repeat(100_000));
    l.time.pattern = &pattern;
    assert_eq!(
        time(Some(&l), 545, None),
        format!("{}9", "{".repeat(100_000))
    );
}

#[test]
fn the_period_with_the_greatest_from_wins_in_any_order() {
    let periods = [
        Period {
            from: 780,
            label: "c",
        },
        Period {
            from: 0,
            label: "a",
        },
        Period {
            from: 1440,
            label: "never",
        },
        Period {
            from: 720,
            label: "b",
        },
    ];
    let mut l = with_pattern("{p}");
    l.time.periods = Periods::from(&periods[..]);
    let at = |m| time(Some(&l), m, None);
    assert_eq!(at(0), "a");
    assert_eq!(at(719), "a");
    assert_eq!(at(720), "b");
    assert_eq!(at(779), "b");
    assert_eq!(at(780), "c");
    assert_eq!(at(1439), "c");
}

#[test]
fn digits_in_literals_and_labels_are_not_substituted() {
    let periods = [Period {
        from: 0,
        label: "T2",
    }];
    let mut l = persian();
    l.time.pattern = "7 {p} {H}:{mm}";
    l.time.periods = Periods::from(&periods[..]);
    assert_eq!(time(Some(&l), 545, None), "7 T2 ۹:۰۵");
}

fn clock_hours(format: HourFormat, hour: u16) -> String {
    let mut out = String::new();
    format.write(&mut out, hour).unwrap();
    out
}

#[test]
fn hours_are_written_by_their_format() {
    let at = |format| [0, 1, 9, 12, 13, 23].map(|hour| clock_hours(format, hour));
    assert_eq!(at(HourFormat::H), ["0", "1", "9", "12", "13", "23"]);
    assert_eq!(at(HourFormat::HH), ["00", "01", "09", "12", "13", "23"]);
    assert_eq!(at(HourFormat::h), ["12", "1", "9", "12", "1", "11"]);
    assert_eq!(at(HourFormat::hh), ["12", "01", "09", "12", "01", "11"]);
    assert_eq!(at(HourFormat::K), ["0", "1", "9", "0", "1", "11"]);
    assert_eq!(at(HourFormat::KK), ["00", "01", "09", "00", "01", "11"]);
    assert_eq!(at(HourFormat::k), ["24", "1", "9", "12", "13", "23"]);
    assert_eq!(at(HourFormat::kk), ["24", "01", "09", "12", "13", "23"]);
}

#[test]
fn k_writes_24_at_midnight_and_1_at_one() {
    // 00:30 and 01:30, and noon for K, through the clock's hour styles and the tokens.
    let hours = |format, minute: u16| clock_hours(format, minute / 60);
    assert_eq!(hours(HourFormat::k, 30), "24");
    assert_eq!(hours(HourFormat::k, 90), "1");
    assert_eq!(hours(HourFormat::kk, 30), "24");
    assert_eq!(hours(HourFormat::kk, 90), "01");
    assert_eq!(hours(HourFormat::K, 12 * 60 + 30), "0");
    assert_eq!(hours(HourFormat::KK, 12 * 60 + 30), "00");
    let at = |pattern, m| time(Some(&with_pattern(pattern)), m, None);
    assert_eq!(at("{k}:{mm}", 30), "24:30");
    assert_eq!(at("{k}:{mm}", 90), "1:30");
    assert_eq!(at("{kk}:{mm}", 30), "24:30");
    assert_eq!(at("{kk}:{mm}", 90), "01:30");
    assert_eq!(at("{K}:{mm}", 12 * 60 + 30), "0:30");
    assert_eq!(at("{KK}:{mm}", 12 * 60 + 30), "00:30");
}

#[test]
fn a_clock_format_round_trips_with_every_hour_format() {
    for hours in HourFormat::ALL {
        for separator in ["", ":", " h ", "1234"] {
            let clock = ClockFormat { hours, separator };
            let bytes = minicbor::to_vec(clock).unwrap();
            assert_eq!(minicbor::decode::<ClockFormat>(&bytes).unwrap(), clock);
        }
    }
}

#[test]
fn a_clock_format_is_a_few_bytes() {
    let size = |clock| minicbor::to_vec(clock).unwrap().len();
    assert_eq!(size(ClockFormat::FALLBACK), 4);
    let longest = ClockFormat {
        hours: HourFormat::KK,
        separator: "1234",
    };
    assert_eq!(size(longest), 3 + ClockFormat::SEPARATOR_MAX);
}

#[test]
fn a_separator_over_the_cap_is_refused() {
    let long = "12345";
    assert!(long.len() > ClockFormat::SEPARATOR_MAX);
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(2).unwrap().u8(0).unwrap().str(long).unwrap();
    assert!(minicbor::decode::<ClockFormat>(&out).is_err());
    let clock = ClockFormat {
        hours: HourFormat::H,
        separator: long,
    };
    assert!(minicbor::to_vec(clock).is_err());
}

#[test]
fn a_minus_sign_that_is_empty_or_over_the_cap_is_refused() {
    let with = |minus| Locale {
        minus: Some(minus),
        ..Locale::FALLBACK
    };
    let overlong = "123456789";
    assert!(overlong.len() > Locale::MINUS_MAX);
    for bad in ["", overlong] {
        assert!(minicbor::to_vec(with(bad)).is_err(), "{bad:?}");
        // The wire form of a locale with a good sign, with the sign swapped for `bad`.
        let good = minicbor::to_vec(with("\u{2212}")).unwrap();
        let mut sign = Vec::new();
        Encoder::new(&mut sign).str("\u{2212}").unwrap();
        let mut swapped = Vec::new();
        Encoder::new(&mut swapped).str(bad).unwrap();
        let at = good.len() - sign.len();
        assert_eq!(good[at..], sign[..]);
        let bytes = [&good[..at], &swapped[..]].concat();
        assert!(minicbor::decode::<Locale>(&bytes).is_err(), "{bad:?}");
    }
    for ok in ["-", "\u{200e}\u{2212}", "12345678"] {
        let locale = with(ok);
        let bytes = minicbor::to_vec(locale).unwrap();
        assert_eq!(minicbor::decode::<Locale>(&bytes).unwrap(), locale);
    }
    let none = minicbor::to_vec(Locale::FALLBACK).unwrap();
    assert_eq!(minicbor::decode::<Locale>(&none).unwrap(), Locale::FALLBACK);
}

#[test]
fn an_hour_format_that_is_not_known_is_an_error() {
    assert!(minicbor::decode::<HourFormat>(&[0x08]).is_err());
}

#[test]
fn the_fallback_clock_writes_24_hours() {
    assert_eq!(Locale::FALLBACK.time.clock, ClockFormat::FALLBACK);
    assert_eq!(ClockFormat::FALLBACK.hours, HourFormat::HH);
}

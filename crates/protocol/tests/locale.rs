use minicbor::Encoder;
use protocol::{Locale, Period, Periods, TimeFormat};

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
        },
        weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        digits: None,
    }
}

fn korean() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{p} {h}:{mm}",
            with_weekday: "({E}) {p} {h}:{mm}",
            periods: Periods::from(KOREAN),
        },
        weekdays: ["월", "화", "수", "목", "금", "토", "일"],
        digits: None,
    }
}

fn taiwan() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{p}{h}:{mm}",
            with_weekday: "{E}{p}{h}:{mm}",
            periods: Periods::from(TAIWAN),
        },
        weekdays: ["週一", "週二", "週三", "週四", "週五", "週六", "週日"],
        digits: None,
    }
}

fn persian() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{H}:{mm}",
            with_weekday: "{E}، {H}:{mm}",
            periods: Periods::EMPTY,
        },
        weekdays: ["د", "س", "چ", "پ", "ج", "ش", "ی"],
        digits: Some(EASTERN_ARABIC),
    }
}

fn twenty_four() -> Locale<'static> {
    Locale {
        time: TimeFormat {
            pattern: "{HH}:{mm}",
            with_weekday: "{E} {HH}:{mm}",
            periods: Periods::EMPTY,
        },
        ..english()
    }
}

#[test]
fn encoded_sizes_of_the_hand_written_locales() {
    let size = |l: &Locale| minicbor::to_vec(l).unwrap().len();
    assert_eq!(size(&english()), 74);
    assert_eq!(size(&korean()), 84);
    assert_eq!(size(&taiwan()), 133);
    assert_eq!(size(&persian()), 80);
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
    e.array(4).unwrap(); // locale
    e.array(4).unwrap(); // time format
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
    e.str("time format extra").unwrap();
    e.array(7).unwrap();
    for d in english().weekdays {
        e.str(d).unwrap();
    }
    e.null().unwrap(); // digits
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

use protocol::{
    CURRENT, Clock, Context, DashState, Day, Hello, LayoutId, Secret, Slot, Slots, TimeZone,
    TimeZoneChange, UtcMillis, Widget, home,
};

fn day<'a>(starts: i64, weekday: &'a str, date: &'a str) -> Day<'a> {
    Day {
        starts: UtcMillis(starts),
        weekday,
        date,
    }
}

fn clock() -> Clock<'static> {
    Clock {
        today: day(1_765_238_400_000, "Tuesday", "9 December"),
        tomorrow: day(1_765_324_800_000, "Wednesday", "10 December"),
    }
}

#[test]
fn the_clock_rolls_over_exactly_at_tomorrows_start() {
    let c = clock();
    let start = c.tomorrow.starts;
    assert_eq!(c.showing(UtcMillis(start.0 - 1)).weekday, "Tuesday");
    assert_eq!(c.showing(start).weekday, "Wednesday");
    assert_eq!(c.showing(UtcMillis(start.0 + 1)).weekday, "Wednesday");
}

#[test]
fn the_clock_has_no_end_so_long_after_it_still_shows_tomorrow() {
    let c = clock();
    assert_eq!(c.showing(UtcMillis(0)).date, "9 December");
    assert_eq!(
        c.showing(UtcMillis(c.tomorrow.starts.0 + 10_000_000_000))
            .date,
        "10 December"
    );
}

#[test]
fn a_state_lists_its_slots_in_order() {
    let state = DashState {
        context: Context {
            now: UtcMillis(1_765_272_900_000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::HOME,
        slots: Slots::from(vec![
            Slot {
                id: home::TOP_1,
                widget: Widget::Clock(clock()),
            },
            Slot {
                id: home::CARD_2,
                widget: Widget::Unknown,
            },
        ]),
    };
    let ids: Vec<_> = state.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, [home::TOP_1, home::CARD_2]);
    assert_eq!(
        state.slots.iter().next().unwrap().widget,
        Widget::Clock(clock())
    );
}

#[test]
fn a_hello_round_trips_through_headers() {
    let hello = Hello {
        protocol: CURRENT,
        device: "0a1b2c".into(),
        firmware: "0.3.1".into(),
    };
    let headers = hello.headers();
    let names: Vec<_> = headers.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["Protocol", "Device", "Firmware"]);
    let find = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(Hello::from_headers(find), Some(hello));
    for gone in ["Protocol", "Device", "Firmware"] {
        let missing = |name: &str| if name == gone { None } else { find(name) };
        assert_eq!(Hello::from_headers(missing), None, "without {gone}");
    }
    let empty = |name: &str| {
        if name == "Device" {
            Some("")
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(empty), None);
    let bad = |name: &str| {
        if name == "Protocol" {
            Some("one")
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(bad), None);
}

#[test]
fn a_secret_never_prints() {
    #[derive(Debug)]
    struct Holder {
        _token: Secret,
    }
    let token = Secret::new("hunter2-token");
    assert_eq!(format!("{token:?}"), "<secret>");
    assert!(!format!("{:#?}", Holder { _token: token }).contains("hunter2"));
    assert_eq!(Secret::new("abc").expose(), "abc");
}

#[test]
fn the_home_layout_has_its_numbers() {
    assert_eq!(LayoutId::HOME, LayoutId(0));
    let numbers = [
        home::TOP_1,
        home::TOP_2,
        home::TOP_3,
        home::CARD_1,
        home::CARD_2,
        home::CARD_3,
        home::CARD_4,
    ];
    assert_eq!(numbers.map(|id| id.0), [0, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn the_offset_changes_exactly_at_the_next_change() {
    let at = 1_772_000_000_000;
    let zone = TimeZone {
        offset_s: 0,
        next: Some(TimeZoneChange {
            at: UtcMillis(at),
            offset_s: 3_600,
        }),
    };
    assert_eq!(zone.offset_s_at(UtcMillis(at - 1)), 0);
    assert_eq!(zone.offset_s_at(UtcMillis(at)), 3_600);
    assert_eq!(zone.offset_s_at(UtcMillis(at + 1)), 3_600);
}

#[test]
fn a_zone_with_no_change_keeps_its_offset() {
    let zone = TimeZone {
        offset_s: -18_000,
        next: None,
    };
    assert_eq!(zone.offset_s_at(UtcMillis(0)), -18_000);
    assert_eq!(zone.offset_s_at(UtcMillis(i64::MAX)), -18_000);
}

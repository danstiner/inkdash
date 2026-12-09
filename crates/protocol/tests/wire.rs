use protocol::{CURRENT, Day, Days, Hello, Masthead, Secret, UtcMillis};

fn day<'a>(starts: i64, weekday: &'a str, date: &'a str) -> Day<'a> {
    Day {
        starts: UtcMillis(starts),
        weekday,
        date,
    }
}

fn masthead() -> Masthead<'static> {
    Masthead {
        days: Days::from(vec![
            day(1_765_238_400_000, "Tuesday", "9 December"),
            day(1_765_324_800_000, "Wednesday", "10 December"),
            day(1_765_411_200_000, "Thursday", "11 December"),
        ]),
    }
}

#[test]
fn the_day_changes_exactly_at_its_start() {
    let m = masthead();
    let starts: Vec<_> = m.days.iter().map(|d| d.starts).collect();
    let second = starts[1];
    let before = UtcMillis(second.0 - 1);
    assert_eq!(m.day_at(before).unwrap().weekday, "Tuesday");
    assert_eq!(m.day_at(second).unwrap().weekday, "Wednesday");
    assert_eq!(m.next_start(before), Some(second));
    assert_eq!(m.next_start(second), Some(starts[2]));
    assert_eq!(m.day_at(UtcMillis(0)).unwrap().weekday, "Tuesday");
}

#[test]
fn past_the_last_day_is_the_last_day() {
    let m = masthead();
    let last = m.days.iter().last().unwrap().starts;
    let late = UtcMillis(last.0 + 10_000_000_000);
    assert_eq!(m.day_at(late).unwrap().weekday, "Thursday");
    assert_eq!(m.next_start(late), None);
    let empty = Masthead {
        days: Days::from(vec![]),
    };
    assert!(empty.day_at(late).is_none());
}

#[test]
fn a_hello_round_trips_through_headers() {
    let hello = Hello {
        protocol: CURRENT,
        device: "e1003-0042".into(),
        firmware: "0.3.1".into(),
    };
    let headers = hello.headers();
    let names: Vec<_> = headers.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        [
            "X-Inkdash-Protocol",
            "X-Inkdash-Device",
            "X-Inkdash-Firmware"
        ]
    );
    let find = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(Hello::from_headers(find), Some(hello));
    let missing = |name: &str| {
        if name == "X-Inkdash-Device" {
            None
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(missing), None);
    let bad = |name: &str| {
        if name == "X-Inkdash-Protocol" {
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

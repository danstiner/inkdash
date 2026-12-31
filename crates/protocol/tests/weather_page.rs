//! The weather page's data: its bytes and its bounds.

use protocol::weather::page::{
    ALERTS_MAX, Alert, FIGURES_MAX, Figure, HOURS_MAX, PAGE_DAYS, Page, PageDay, STEPS_MAX, Scale,
    Step,
};
use protocol::weather::{Condition, HOUR_MARKS, Hours};
use protocol::{Date, Read, ToDevice, UtcSeconds};

const HOUR: i64 = 1_765_238_400;

/// A page's parts, owned, so a test can break one.
#[derive(Clone)]
struct Parts {
    degrees: Vec<i16>,
    conditions: Vec<u8>,
    days: [PageDay<'static>; PAGE_DAYS],
    steps: Vec<Step>,
    scale: Scale<'static>,
    figures: Vec<(String, String)>,
    alerts: Vec<(String, String)>,
}

fn parts() -> Parts {
    let empty = PageDay {
        hours: None,
        day: None,
        night: None,
        chance: None,
        total: "",
        flags: ["", ""],
    };
    let mut days = [empty; PAGE_DAYS];
    days[0] = PageDay {
        hours: Some(Hours {
            degrees: [5; HOUR_MARKS],
            sky: [0; HOUR_MARKS - 1],
        }),
        day: Some(Condition::Rainy),
        night: None,
        chance: Some(90),
        total: "0.6 in",
        flags: ["AQI 112", ""],
    };
    Parts {
        degrees: vec![41, -3],
        conditions: vec![Condition::Rainy as u8, 255],
        days,
        steps: vec![Step {
            hours: 6,
            height: 255,
            shade: 9,
            snow: true,
        }],
        scale: Scale {
            caption: "Chance",
            low: "50%",
            high: "100%",
        },
        figures: vec![("Humidity".into(), "82%".into())],
        alerts: vec![("Flood Watch".into(), "Rain.".into())],
    }
}

/// The page of `parts`, handed to `with`: the lists borrow from this call.
fn with_page<R>(parts: &Parts, with: impl FnOnce(Page<'_>) -> R) -> R {
    let figures: Vec<Figure<'_>> = parts
        .figures
        .iter()
        .map(|(label, value)| Figure { label, value })
        .collect();
    let alerts: Vec<Alert<'_>> = parts
        .alerts
        .iter()
        .map(|(name, text)| Alert {
            name,
            starts: UtcSeconds(HOUR),
            ends: UtcSeconds(HOUR + 7200),
            text,
        })
        .collect();
    with(Page {
        date: Date(20_797),
        now: None,
        first_hour: UtcSeconds(HOUR),
        degrees: parts.degrees.as_slice().into(),
        conditions: parts.conditions.as_slice().into(),
        days: parts.days,
        first_step: UtcSeconds(HOUR),
        steps: parts.steps.as_slice().into(),
        scale: parts.scale,
        figures: figures.as_slice().into(),
        alerts: alerts.as_slice().into(),
    })
}

#[test]
fn a_page_is_these_bytes_and_reads_back() {
    let parts = parts();
    let bytes = with_page(&parts, |page| {
        protocol::encode(&ToDevice::WeatherPage(page))
    });
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, PINNED);
    with_page(&parts, |page| {
        assert_eq!(
            protocol::decode::<ToDevice>(&bytes).unwrap(),
            Read::Message(ToDevice::WeatherPage(page))
        );
    });
    // A step short of a field.
    assert!(minicbor::decode::<Step>(&[0x84, 6, 0, 2, 0xF5]).is_ok());
    assert!(minicbor::decode::<Step>(&[0x83, 6, 0, 2]).is_err());
}

/// `[1, 0, 9, [date, now, first_hour, [41, -3], h'09ff', [five days, the first with its hours],
/// first_step, [[6, 255, 9, true]], [caption, low, high], [[label, value]],
/// [[name, starts, ends, text]]]]`.
const PINNED: &str = "840100098b19513df61a69376680821829224209ff85868298190505050505050505050505050505\
    0505050505050505050505581800000000000000000000000000000000000000000000000009f618\
    5a66302e3620696e8267415149203131326086f6f6f6f66082606086f6f6f6f66082606086f6f6f6\
    f66082606086f6f6f6f6608260601a6937668081840618ff09f583664368616e6365633530256431\
    30302581826848756d69646974796338322581846b466c6f6f642057617463681a693766801a6937\
    82a0655261696e2e";

/// A page over a bound is not written. Reading checks the same, by the same code.
#[test]
fn a_page_over_a_bound_is_refused() {
    let refused = |name: &str, change: &dyn Fn(&mut Parts)| {
        let mut parts = parts();
        change(&mut parts);
        let sent = with_page(&parts, |page| minicbor::to_vec(page));
        assert!(sent.is_err(), "{name}");
    };
    let hours = |n: usize| {
        move |p: &mut Parts| {
            p.degrees = vec![0; n];
            p.conditions = vec![255; n];
        }
    };
    let step = parts().steps[0];
    let mut most = parts();
    hours(HOURS_MAX)(&mut most);
    most.steps = vec![step; STEPS_MAX];
    most.figures = vec![("a".repeat(16), "b".repeat(12)); FIGURES_MAX];
    most.alerts = vec![("a".repeat(48), "b".repeat(600)); ALERTS_MAX];
    assert!(with_page(&most, |page| minicbor::to_vec(page)).is_ok());
    refused("an hour too many", &hours(HOURS_MAX + 1));
    refused("conditions for fewer hours", &|p| p.conditions.truncate(1));
    refused("an unknown condition", &|p| p.conditions[0] = 15);
    refused("a step too many", &|p| p.steps = vec![step; STEPS_MAX + 1]);
    refused("a step of five hours", &|p| p.steps[0].hours = 5);
    refused("shade 10", &|p| p.steps[0].shade = 10);
    refused("a long label", &|p| p.figures[0].0 = "a".repeat(17));
    refused("a long value", &|p| p.figures[0].1 = "a".repeat(13));
    refused("a figure too many", &|p| {
        p.figures = vec![("a".into(), "b".into()); FIGURES_MAX + 1]
    });
    refused("an alert too many", &|p| {
        p.alerts = vec![("a".into(), "b".into()); ALERTS_MAX + 1]
    });
    refused("a long alert name", &|p| p.alerts[0].0 = "a".repeat(49));
    refused("a long alert text", &|p| p.alerts[0].1 = "a".repeat(601));
    refused("a long flag", &|p| p.days[4].flags[1] = "1234567890123");
    refused("a long total", &|p| p.days[0].total = "12345678901234567");
    refused("a long caption", &|p| {
        p.scale.caption = "1234567890123456789012345"
    });
    refused("a long rule label", &|p| p.scale.high = "123456789");
    refused("a chance over 100", &|p| p.days[0].chance = Some(101));
}

/// The largest page: every list full, every text at its bound, every number as wide as it
/// goes. It is one response's data.
#[test]
fn the_largest_page_is_this_many_bytes() {
    let (label, value, name, text) = (
        "a".repeat(16),
        "a".repeat(12),
        "a".repeat(48),
        "a".repeat(600),
    );
    let degrees = [i16::MIN; HOURS_MAX];
    let steps = [Step {
        hours: 12,
        height: 255,
        shade: 9,
        snow: true,
    }; STEPS_MAX];
    let figures = [Figure {
        label: &label,
        value: &value,
    }; FIGURES_MAX];
    let alerts = [Alert {
        name: &name,
        starts: UtcSeconds(i64::MIN),
        ends: UtcSeconds(i64::MIN),
        text: &text,
    }; ALERTS_MAX];
    let page = Page {
        date: Date(i32::MIN),
        now: Some(Condition::WindyVariant),
        first_hour: UtcSeconds(i64::MIN),
        degrees: degrees.as_slice().into(),
        conditions: [Condition::WindyVariant as u8; HOURS_MAX].as_slice().into(),
        days: [PageDay {
            hours: Some(Hours {
                degrees: [i16::MIN; HOUR_MARKS],
                sky: [255; HOUR_MARKS - 1],
            }),
            day: Some(Condition::WindyVariant),
            night: Some(Condition::WindyVariant),
            chance: Some(100),
            total: &label,
            flags: [&value, &value],
        }; PAGE_DAYS],
        first_step: UtcSeconds(i64::MIN),
        steps: steps.as_slice().into(),
        scale: Scale {
            caption: &text[..24],
            low: &text[..8],
            high: &text[..8],
        },
        figures: figures.as_slice().into(),
        alerts: alerts.as_slice().into(),
    };
    assert_eq!(protocol::encode(&ToDevice::WeatherPage(page)).len(), 4250);
}

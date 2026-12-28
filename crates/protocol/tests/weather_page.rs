//! The weather page's data: that an older reader passes it, its bounds, and that reading it
//! allocates nothing.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use minicbor::{Decode, Decoder, Encoder};
use protocol::weather::page::{
    ALERTS_MAX, Alert, HOURS_MAX, PAGE_DAYS, Packed, Page, PageDay, READINGS_MAX, STEPS_MAX, Scale,
    Step,
};
use protocol::weather::{Condition, DAYS_MAX, Day, Forecast, Reading};
use protocol::{Date, UtcSeconds};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments; the only addition is a
// counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const HOUR: i64 = 1_765_238_400;

/// A page's parts, owned, so a test can break one.
#[derive(Clone)]
struct Parts {
    degrees: Vec<i16>,
    conditions: Vec<u8>,
    days: [PageDay<'static>; PAGE_DAYS],
    /// Each step as it is on the wire: hours, height, level plus 16 for snow.
    steps: Vec<[u8; 3]>,
    scale: Scale<'static>,
    readings: Vec<(String, String)>,
    alerts: Vec<(String, String)>,
}

fn parts() -> Parts {
    Parts {
        degrees: vec![41, 40, -3],
        conditions: vec![Condition::Rainy as u8, 255, Condition::Snowy as u8],
        days: [PageDay {
            day: Some(Condition::Rainy),
            night: None,
            chance: Some(90),
            total: "0.6 in",
            flags: ["AQI 112", ""],
        }; PAGE_DAYS],
        steps: vec![[1, 127, 6], [6, 255, 2 + 16], [12, 0, 11]],
        scale: Scale {
            caption: "Chance",
            low: "50%",
            high: "100%",
        },
        readings: vec![("Humidity".into(), "82%".into())],
        alerts: vec![("Winter Storm Warning".into(), "Heavy snow.".into())],
    }
}

/// The page of `parts`, handed to `with`: the lists borrow from this call.
fn with_page<R>(parts: &Parts, with: impl FnOnce(Page<'_>) -> R) -> R {
    let steps: Vec<Step> = parts
        .steps
        .iter()
        .map(|&[hours, height, last]| Step {
            hours,
            height,
            level: last % 16,
            snow: last >= 16,
        })
        .collect();
    let readings: Vec<protocol::weather::page::Reading<'_>> = parts
        .readings
        .iter()
        .map(|(label, value)| protocol::weather::page::Reading { label, value })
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
        first_hour: UtcSeconds(HOUR),
        degrees: parts.degrees.as_slice().into(),
        conditions: &parts.conditions,
        days: parts.days,
        first_step: UtcSeconds(HOUR),
        steps: steps.as_slice().into(),
        scale: parts.scale,
        freezing: 32,
        readings: readings.as_slice().into(),
        alerts: alerts.as_slice().into(),
    })
}

/// The page's bytes written by hand, with no bound checked: the wire's shape, pinned.
fn raw(parts: &Parts) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(10).unwrap().i64(HOUR).unwrap();
    e.array(parts.degrees.len() as u64).unwrap();
    for d in &parts.degrees {
        e.i16(*d).unwrap();
    }
    e.bytes(&parts.conditions).unwrap();
    e.array(PAGE_DAYS as u64).unwrap();
    for day in &parts.days {
        e.array(5).unwrap();
        for c in [day.day, day.night] {
            match c {
                Some(c) => e.u8(c as u8).unwrap(),
                None => e.null().unwrap(),
            };
        }
        match day.chance {
            Some(c) => e.u8(c).unwrap(),
            None => e.null().unwrap(),
        };
        e.str(day.total).unwrap();
        e.array(2)
            .unwrap()
            .str(day.flags[0])
            .unwrap()
            .str(day.flags[1])
            .unwrap();
    }
    e.i64(HOUR).unwrap();
    e.array(parts.steps.len() as u64).unwrap();
    for step in &parts.steps {
        e.array(3).unwrap();
        for n in step {
            e.u8(*n).unwrap();
        }
    }
    e.array(3).unwrap();
    for s in [parts.scale.caption, parts.scale.low, parts.scale.high] {
        e.str(s).unwrap();
    }
    e.i16(32).unwrap();
    e.array(parts.readings.len() as u64).unwrap();
    for (label, value) in &parts.readings {
        e.array(2).unwrap().str(label).unwrap().str(value).unwrap();
    }
    e.array(parts.alerts.len() as u64).unwrap();
    for (name, text) in &parts.alerts {
        e.array(4).unwrap().str(name).unwrap();
        e.i64(HOUR)
            .unwrap()
            .i64(HOUR + 7200)
            .unwrap()
            .str(text)
            .unwrap();
    }
    out
}

fn forecast<'a>(page: Option<&'a Page<'a>>) -> Forecast<'a> {
    let mut days = [Day::EMPTY; DAYS_MAX];
    days[0].high = Some(12);
    Forecast {
        date: Date(20_431),
        days,
        current: Some(Reading {
            degrees: -4,
            observed: UtcSeconds(HOUR),
        }),
        page: page.map(Packed::from),
    }
}

/// The forecast as a build before the page reads it.
#[derive(Decode)]
struct Before {
    #[n(0)]
    date: Date,
    #[n(1)]
    days: Vec<Day>,
    #[n(2)]
    current: Option<Reading>,
}

#[test]
fn an_older_reader_passes_the_page() {
    let bytes = with_page(&parts(), |page| {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(2).unwrap().encode(forecast(Some(&page))).unwrap();
        e.u8(7).unwrap();
        out
    });
    let mut d = Decoder::new(&bytes);
    d.array().unwrap();
    let before: Before = d.decode().unwrap();
    assert_eq!(before.date, Date(20_431));
    assert_eq!(before.days[0].high, Some(12));
    assert_eq!(before.current.unwrap().degrees, -4);
    // It is past the whole page: what follows the forecast reads.
    assert_eq!(d.u8().unwrap(), 7);
}

#[test]
fn a_page_round_trips_and_reading_it_allocates_nothing() {
    let parts = parts();
    assert_eq!(
        with_page(&parts, |page| minicbor::to_vec(page).unwrap()),
        raw(&parts)
    );
    let bytes = with_page(&parts, |page| {
        minicbor::to_vec(forecast(Some(&page))).unwrap()
    });
    with_page(&parts, |page| {
        assert_eq!(
            minicbor::decode::<Forecast>(&bytes).unwrap(),
            forecast(Some(&page))
        );
    });
    let before = calls();
    let read = std::hint::black_box(minicbor::decode::<Forecast>(std::hint::black_box(&bytes)));
    let mut sum = 0;
    if let Some(p) = read.ok().and_then(|forecast| forecast.page?.read()) {
        sum += p.degrees.iter().map(i32::from).sum::<i32>();
        sum += p.steps.iter().map(|s| i32::from(s.height)).sum::<i32>();
        sum += p.readings.iter().map(|r| r.value.len() as i32).sum::<i32>();
        sum += p.alerts.iter().map(|a| a.text.len() as i32).sum::<i32>();
        sum += p.degrees.len() as i32 + p.steps.len() as i32;
    }
    let allocations = calls() - before;
    assert_eq!(std::hint::black_box(sum), 78 + 382 + 3 + 11 + 6);
    assert_eq!(allocations, 0, "a page read must not touch the heap");
}

/// A field that is not there must not be read from the bytes that follow.
#[test]
fn a_missing_field_is_refused() {
    let mut page = raw(&parts());
    assert_eq!(page[0], 0x8a, "an array of ten");
    page[0] = 0x89;
    assert!(minicbor::decode::<Page>(&page).is_err());
    assert!(minicbor::decode::<Step>(&[0x83, 1, 0, 6]).is_ok());
    assert!(minicbor::decode::<Step>(&[0x82, 1, 0, 6]).is_err());
}

/// A page over a bound is not sent, and one that arrives is not read.
#[test]
fn bounds_are_refused() {
    let refused = |name: &str, change: &dyn Fn(&mut Parts)| {
        let mut parts = parts();
        change(&mut parts);
        assert!(
            with_page(&parts, |page| minicbor::to_vec(page).is_err()),
            "{name}: sent"
        );
        assert!(
            minicbor::decode::<Page>(&raw(&parts)).is_err(),
            "{name}: read"
        );
    };
    let hours = |n: usize| {
        move |p: &mut Parts| {
            p.degrees = vec![0; n];
            p.conditions = vec![255; n];
        }
    };
    let mut most = parts();
    hours(HOURS_MAX)(&mut most);
    most.steps = vec![[1, 0, 6]; STEPS_MAX];
    most.readings = vec![("a".repeat(16), "b".repeat(12)); READINGS_MAX];
    most.alerts = vec![("a".repeat(48), "b".repeat(600)); ALERTS_MAX];
    assert!(minicbor::decode::<Page>(&raw(&most)).is_ok());
    refused("an hour too many", &hours(HOURS_MAX + 1));
    refused("conditions for fewer hours", &|p| p.conditions.truncate(2));
    refused("an unknown condition", &|p| p.conditions[0] = 15);
    refused("a step too many", &|p| {
        p.steps = vec![[1, 0, 6]; STEPS_MAX + 1]
    });
    refused("a step of five hours", &|p| p.steps[0][0] = 5);
    refused("level 12", &|p| p.steps[0][2] = 12);
    refused("level 1", &|p| p.steps[0][2] = 1);
    refused("a long label", &|p| p.readings[0].0 = "a".repeat(17));
    refused("a long value", &|p| p.readings[0].1 = "a".repeat(13));
    refused("a reading too many", &|p| {
        p.readings = vec![("a".into(), "b".into()); READINGS_MAX + 1]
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

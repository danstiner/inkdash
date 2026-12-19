//! Reading a state message, and reading and writing the update and log messages, allocate
//! nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use protocol::{
    AppSlot, Battery, Charge, Chunk, FromDevice, Held, Id, Kind, Log, Logged, Offer, Outcome, Read,
    Reason, Report, SlotState, Tag, ToDevice, Using, UtcSeconds, Verdict, Want, Why, Widget,
    decode, encode, encode_into, overview, write_time,
};

thread_local! {
    // Per thread, so that a neighbouring test, or the harness, is not counted. A `const`
    // `Cell` needs no registration and no destructor, so reading it allocates nothing.
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

fn count() {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const STATES: [(&[u8], bool); 2] = [
    (include_bytes!("fixtures/state-v1.cbor"), false),
    (include_bytes!("fixtures/state-v1-locale.cbor"), true),
];

#[test]
fn reading_a_state_allocates_nothing() {
    for (state, has_locale) in STATES {
        reads_without_allocating(state, has_locale);
    }
    updates_allocate_nothing();
}

fn updates_allocate_nothing() {
    let data = [9_u8; 4096];
    let chunk = ToDevice::Chunk(Chunk {
        kind: Kind::App,
        index: 1,
        data: &data,
    });
    let offer = ToDevice::Offer(Offer {
        kind: Kind::Locale,
        id: Id::new([2; 16]),
        size: 1_000_000,
    });
    let device = [
        FromDevice::Report(Report {
            slot: AppSlot::Ota0,
            state: SlotState::Confirmed,
            app: Id::new([1; 16]),
            locale: Held::Header {
                format: 1,
                tag: Tag::new("pt-BR").unwrap(),
                id: Id::new([2; 16]),
            },
            using: Using::BuiltIn(Why::Guard),
            battery: Some(Battery {
                millivolts: Some(3920),
                charge: Some(Charge::FastCharge),
                power_good: Some(true),
            }),
        }),
        FromDevice::Want(Want {
            kind: Kind::App,
            index: 0,
        }),
        FromDevice::Outcome(Outcome {
            kind: Kind::App,
            id: Id::new([1; 16]),
            verdict: Verdict::Failed(Reason::Flash),
        }),
    ];
    let lines = [2, 4, b'b', b'o', b'o', b't', 3, 0];
    let log = FromDevice::Log(Log {
        store: 1,
        boot: 2,
        first: 3,
        lost: 4,
        lines: &lines,
    });
    let logged = ToDevice::Logged(Logged { store: 1, next: 5 });
    // Encoded before the count starts, and read back from these bytes.
    let chunk_bytes = encode(&chunk);
    let offer_bytes = encode(&offer);
    let device_bytes = device.map(|m| encode(&m));
    let log_bytes = encode(&log);
    let logged_bytes = encode(&logged);
    let mut buf = [0_u8; 8192];

    let before = calls();
    let mut seen = 0;
    for bytes in [&chunk_bytes, &offer_bytes] {
        if let Ok(Read::Message(m)) = std::hint::black_box(decode::<ToDevice>(bytes)) {
            seen += usize::from(matches!(m, ToDevice::Chunk(_) | ToDevice::Offer(_)));
        }
    }
    for bytes in &device_bytes {
        if let Ok(Read::Message(m)) = std::hint::black_box(decode::<FromDevice>(bytes)) {
            seen += usize::from(matches!(
                m,
                FromDevice::Report(_) | FromDevice::Want(_) | FromDevice::Outcome(_)
            ));
        }
    }
    if let Ok(Read::Message(FromDevice::Log(l))) =
        std::hint::black_box(decode::<FromDevice>(&log_bytes))
    {
        seen += l.records().count();
    }
    if let Ok(Read::Message(ToDevice::Logged(_))) =
        std::hint::black_box(decode::<ToDevice>(&logged_bytes))
    {
        seen += 10;
    }
    let mut written = 0;
    written += encode_into(std::hint::black_box(&log), &mut buf).unwrap();
    written += encode_into(std::hint::black_box(&logged), &mut buf).unwrap();
    for m in [&chunk, &offer] {
        written += encode_into(std::hint::black_box(m), &mut buf).unwrap();
    }
    for m in &device {
        written += encode_into(std::hint::black_box(m), &mut buf).unwrap();
    }
    let allocations = calls() - before;
    assert_eq!(seen, 5 + 2 + 10);
    assert_eq!(
        written,
        chunk_bytes.len()
            + offer_bytes.len()
            + log_bytes.len()
            + logged_bytes.len()
            + device_bytes.iter().map(Vec::len).sum::<usize>()
    );
    assert_eq!(allocations, 0, "update messages must not touch the heap");
}

/// Counts what is written and keeps none of it.
struct Sink(usize);

impl std::fmt::Write for Sink {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0 += s.len();
        Ok(())
    }
}

fn formatting_allocates_nothing(locale: &protocol::Locale<'_>) {
    let hostile = format!("{}}}{{p}}{{E}}", "{".repeat(10_000));
    let mut odd = *locale;
    odd.time.pattern = &hostile;
    odd.time.with_weekday = &hostile;
    let mut sink = Sink(0);
    let before = calls();
    for minute in 0..1440 {
        for locale in [locale, &odd] {
            for weekday in [None, Some(0), Some(6), Some(7)] {
                write_time(&mut sink, Some(locale), minute, weekday).unwrap();
            }
        }
        write_time(&mut sink, None, minute, Some(0)).unwrap();
    }
    let allocations = calls() - before;
    assert!(std::hint::black_box(sink.0) > 0);
    assert_eq!(allocations, 0, "writing a time must not touch the heap");
}

fn reads_without_allocating(bytes: &[u8], has_locale: bool) {
    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(std::hint::black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let before = calls();
    let read = std::hint::black_box(decode::<ToDevice>(std::hint::black_box(bytes)));
    let mut starts = UtcSeconds(0);
    let mut weekdays = 0;
    let mut clocks = 0;
    let mut periods = 0;
    let mut written = 0;
    if let Ok(Read::Message(ToDevice::State(state))) = &read {
        if let Some(locale) = &state.locale {
            periods = locale.time.periods.iter().count();
        }
        for slot in state.slots.iter() {
            if let Widget::Clock(clock) = slot.widget {
                starts = starts.max(clock.tomorrow.starts);
                for day in [clock.today, clock.tomorrow] {
                    weekdays += day.weekday.len() + day.date.len();
                }
                clocks += usize::from(slot.id == overview::TOP_1);
            }
        }
    }
    let allocations = calls() - before;
    // Formatting is checked apart from the read: a `String` allocates.
    if let Ok(Read::Message(ToDevice::State(state))) = &read
        && let Some(locale) = &state.locale
    {
        let mut out = String::new();
        write_time(&mut out, Some(locale), 1265, Some(0)).unwrap();
        written = out.len();
    }
    // Use the values so nothing is optimised away, then assert.
    let (weekdays, starts) = std::hint::black_box((weekdays, starts));
    assert!(weekdays > 0 && starts > UtcSeconds(0) && clocks == 1);
    assert_eq!(
        (periods, written),
        if has_locale { (2, 11) } else { (0, 0) }
    );
    assert!(matches!(read, Ok(Read::Message(ToDevice::State(_)))));
    assert_eq!(allocations, 0, "a state read must not touch the heap");
    if let Ok(Read::Message(ToDevice::State(state))) = &read
        && let Some(locale) = &state.locale
    {
        formatting_allocates_nothing(locale);
    }
}

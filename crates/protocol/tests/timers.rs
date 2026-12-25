use protocol::{
    Context, DashState, LayoutId, Read, Slot, Slots, TimeZone, Timer, TimerState, ToDevice,
    UtcMillis, UtcSeconds, Widget, decode, encode, overview,
};

const RUNNING: Timer = Timer {
    id: 1,
    place: 0,
    key: 0xAABB_CCDD,
    step: 3,
    state: TimerState::Running {
        ends: UtcSeconds(1_765_273_000),
    },
};

const PAUSED: Timer = Timer {
    id: 300,
    place: 3,
    state: TimerState::Paused { left_s: 90 },
    ..RUNNING
};

/// `[RUNNING, PAUSED]`.
const TIMERS: [u8; 29] = [
    0x82, 0x85, 0x01, 0x00, 0x1a, 0xaa, 0xbb, 0xcc, 0xdd, 0x03, 0x1a, 0x69, 0x37, 0xed, 0xa8, 0x86,
    0x19, 0x01, 0x2c, 0x03, 0x1a, 0xaa, 0xbb, 0xcc, 0xdd, 0x03, 0xf6, 0x18, 0x5a,
];

fn state(timers: Option<&[Timer]>) -> DashState<'_> {
    DashState {
        context: Context {
            now: UtcMillis(1_765_272_900_000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::BOTTOM_4,
            widget: Widget::Cook,
        }]),
        locale: None,
        timers: timers.map(Into::into),
    }
}

#[test]
fn a_state_with_timers_and_no_locale_reads_back_with_these_bytes() {
    let timers = [RUNNING, PAUSED];
    let sent = state(Some(&timers));
    let bytes = encode(&ToDevice::State(sent.clone()));
    // A null for the locale, then the timers.
    assert!(bytes.ends_with(&[&[0xf6][..], &TIMERS].concat()));
    assert_eq!(
        decode::<ToDevice>(&bytes).unwrap(),
        Read::Message(ToDevice::State(sent))
    );
}

#[test]
fn no_timers_are_left_out_of_the_state() {
    assert_eq!(
        encode(&ToDevice::State(state(Some(&[])))),
        encode(&ToDevice::State(state(None)))
    );
}

#[test]
fn a_timer_reads_past_what_a_later_minor_adds_and_needs_its_time() {
    // RUNNING with a null and a text after `ends`.
    let running = [&[0x87][..], &TIMERS[2..15], &[0xf6, 0x61, b'x']].concat();
    assert_eq!(minicbor::decode::<Timer>(&running).unwrap(), RUNNING);
    // PAUSED with a text after `left_s`, in an array of no set length.
    let paused = [&[0x9f][..], &TIMERS[16..], &[0x61, b'x', 0xff]].concat();
    assert_eq!(minicbor::decode::<Timer>(&paused).unwrap(), PAUSED);
    // PAUSED without `left_s`, and RUNNING without `ends`.
    let no_left = [&[0x85][..], &TIMERS[16..27]].concat();
    let no_ends = [&[0x84][..], &TIMERS[2..10]].concat();
    for short in [no_left, no_ends] {
        assert!(minicbor::decode::<Timer>(&short).is_err(), "{short:?}");
    }
}

#[test]
fn the_cook_widget_is_kind_4_and_a_later_body_is_skipped() {
    assert_eq!(minicbor::to_vec(Widget::Cook).unwrap(), [0x82, 0x04, 0xf6]);
    for bytes in [&[0x82, 0x04, 0xf6][..], &[0x82, 0x04, 0xa1, 0x01, 0x02]] {
        assert_eq!(minicbor::decode::<Widget>(bytes).unwrap(), Widget::Cook);
    }
}

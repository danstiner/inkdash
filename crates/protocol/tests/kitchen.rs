use minicbor::{Decode, Encoder};
use protocol::TIMER_WIRE_MAX_S;
use protocol::cooking::{RecipeId, STEPS_MAX};
use protocol::{
    Context, DashState, FRAME_TARGET, Kitchen, LayoutId, Locale, Read, Slot, SlotId, Slots,
    TIMERS_MAX, TimeZone, Timer, TimerState, ToDevice, UtcMillis, UtcSeconds, Widget, decode,
    encode, encode_into, overview, timer_key,
};

fn running(id: u16, place: u8, ends: i64) -> Timer {
    Timer {
        id,
        place,
        key: 0xAABB_CCDD,
        step: 3,
        state: TimerState::Running {
            ends: UtcSeconds(ends),
        },
    }
}

fn paused(id: u16, place: u8, left_s: u32) -> Timer {
    Timer {
        state: TimerState::Paused { left_s },
        ..running(id, place, 0)
    }
}

fn state<'a>(timers: &'a [Timer]) -> DashState<'a> {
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
        kitchen: Some(Kitchen {
            timers: timers.into(),
        }),
    }
}

fn state_bytes(timers: &[Timer]) -> Vec<u8> {
    encode(&ToDevice::State(state(timers)))
}

fn timer_bytes(t: Timer) -> Vec<u8> {
    minicbor::to_vec(t).unwrap()
}

/// `DashState` as the firmware before the kitchen read it: four fields, no `kitchen`.
#[derive(Decode)]
#[allow(dead_code)]
struct OldState<'a> {
    #[n(0)]
    context: Context,
    #[n(1)]
    layout: LayoutId,
    #[b(2)]
    slots: Slots<'a>,
    #[b(3)]
    locale: Option<Locale<'a>>,
}

fn body(message: &[u8]) -> &[u8] {
    // The envelope is `[major, minor, type, body]`.
    let mut d = minicbor::Decoder::new(message);
    d.array().unwrap();
    d.skip().unwrap();
    d.skip().unwrap();
    d.skip().unwrap();
    &message[d.position()..]
}

#[test]
fn a_copy_of_todays_state_reader_skips_the_kitchen_and_reads_the_rest() {
    let timers = [running(1, 0, 1_765_273_000), paused(2, 1, 90)];
    let bytes = state_bytes(&timers);
    let old: OldState = minicbor::decode(body(&bytes)).unwrap();
    assert_eq!(old.layout, LayoutId::OVERVIEW);
    assert_eq!(old.context, state(&timers).context);
    assert_eq!(old.slots, state(&timers).slots);
    assert!(old.locale.is_none());
}

#[test]
fn a_state_with_timers_and_no_locale_reads_back() {
    let timers = [running(1, 0, 1_765_273_000), paused(2, 3, 90)];
    let bytes = state_bytes(&timers);
    let Read::Message(ToDevice::State(read)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(read, state(&timers));
    assert!(read.locale.is_none());
    assert_eq!(
        read.kitchen.unwrap().timers.iter().collect::<Vec<_>>(),
        timers
    );
}

#[test]
fn no_timers_leave_the_kitchen_out_of_the_bytes() {
    let without = encode(&ToDevice::State(DashState {
        kitchen: None,
        ..state(&[])
    }));
    let with = state_bytes(&[running(1, 0, 5)]);
    assert_eq!(state_bytes(&[]), without);
    assert!(without.len() < with.len());
    let Read::Message(ToDevice::State(read)) = decode::<ToDevice>(&without).unwrap() else {
        panic!("not a state");
    };
    assert!(read.kitchen.is_none());
}

#[test]
fn the_most_timers_fit_a_state_and_a_fifth_is_refused_both_ways() {
    let four: Vec<Timer> = (0..4)
        .map(|i| running(i + 300, i as u8, 1_765_273_000))
        .collect();
    assert_eq!(four.len(), TIMERS_MAX);
    assert!(decode::<ToDevice>(&state_bytes(&four)).is_ok());
    let five: Vec<Timer> = (0..5).map(|i| running(i, 0, 1)).collect();
    assert!(
        minicbor::to_vec(Kitchen {
            timers: five[..].into()
        })
        .is_err()
    );
    // Read: an array of five timers.
    let mut e = Encoder::new(Vec::new());
    e.array(1).unwrap().array(5).unwrap();
    for t in &five {
        e.encode(t).unwrap();
    }
    assert!(minicbor::decode::<Kitchen>(&e.into_writer()).is_err());
}

#[test]
fn the_largest_kitchen_stays_within_80_bytes() {
    let four: Vec<Timer> = (0..4)
        .map(|i| Timer {
            id: u16::MAX - i,
            place: i as u8,
            key: u32::MAX,
            step: STEPS_MAX as u8 - 1,
            state: TimerState::Paused {
                left_s: TIMER_WIRE_MAX_S,
            },
        })
        .collect();
    let n = minicbor::to_vec(Kitchen {
        timers: four[..].into(),
    })
    .unwrap()
    .len();
    assert!(n <= 80, "{n} bytes");
    assert!(timer_bytes(four[0]).len() <= 19);
}

#[test]
fn a_paused_timer_with_no_time_left_is_refused_both_ways() {
    assert!(minicbor::to_vec(paused(1, 0, 0)).is_err());
    let mut e = Encoder::new(Vec::new());
    e.array(6)
        .unwrap()
        .u16(1)
        .unwrap()
        .u8(0)
        .unwrap()
        .u32(7)
        .unwrap()
        .u8(0)
        .unwrap()
        .null()
        .unwrap()
        .u32(0)
        .unwrap();
    assert!(minicbor::decode::<Timer>(&e.into_writer()).is_err());
}

#[test]
fn time_left_over_two_days_is_refused_both_ways() {
    assert!(minicbor::to_vec(paused(1, 0, TIMER_WIRE_MAX_S + 1)).is_err());
    assert!(minicbor::to_vec(paused(1, 0, TIMER_WIRE_MAX_S)).is_ok());
}

#[test]
fn a_place_past_the_fourth_row_is_refused_both_ways() {
    assert!(minicbor::to_vec(running(1, 4, 1)).is_err());
    let good = timer_bytes(running(1, 3, 1));
    let mut bad = good.clone();
    bad[2] = 4; // the place, after the array header and the one-byte id
    assert!(minicbor::decode::<Timer>(&good).is_ok());
    assert!(minicbor::decode::<Timer>(&bad).is_err());
}

#[test]
fn a_timer_with_a_missing_field_is_an_error() {
    let mut e = Encoder::new(Vec::new());
    e.array(3)
        .unwrap()
        .u16(1)
        .unwrap()
        .u8(0)
        .unwrap()
        .u32(7)
        .unwrap();
    assert!(minicbor::decode::<Timer>(&e.into_writer()).is_err());
    let mut e = Encoder::new(Vec::new());
    e.array(5)
        .unwrap()
        .u16(1)
        .unwrap()
        .u8(0)
        .unwrap()
        .u32(7)
        .unwrap()
        .u8(0)
        .unwrap()
        .null()
        .unwrap();
    // Paused, but the time left is missing.
    assert!(minicbor::decode::<Timer>(&e.into_writer()).is_err());
}

#[test]
fn a_later_minor_may_add_to_a_kitchen_and_a_timer() {
    let mut e = Encoder::new(Vec::new());
    e.array(2).unwrap().array(2).unwrap();
    e.array(7)
        .unwrap()
        .u16(9)
        .unwrap()
        .u8(2)
        .unwrap()
        .u32(5)
        .unwrap()
        .u8(1)
        .unwrap()
        .u32(100)
        .unwrap()
        .str("timer extra")
        .unwrap()
        .u8(0)
        .unwrap();
    e.array(7)
        .unwrap()
        .u16(10)
        .unwrap()
        .u8(0)
        .unwrap()
        .u32(5)
        .unwrap()
        .u8(1)
        .unwrap()
        .null()
        .unwrap()
        .u32(30)
        .unwrap()
        .str("x")
        .unwrap();
    e.str("kitchen extra").unwrap();
    let bytes = e.into_writer();
    let k: Kitchen = minicbor::decode(&bytes).unwrap();
    assert_eq!(
        k.timers.iter().collect::<Vec<_>>(),
        [
            Timer {
                id: 9,
                place: 2,
                key: 5,
                step: 1,
                state: TimerState::Running {
                    ends: UtcSeconds(100)
                },
            },
            Timer {
                id: 10,
                place: 0,
                key: 5,
                step: 1,
                state: TimerState::Paused { left_s: 30 },
            }
        ]
    );
}

#[test]
fn a_running_timer_is_finished_when_its_end_is_not_after_now() {
    let t = running(1, 0, 1_000);
    assert!(!t.finished(UtcSeconds(999)));
    assert!(t.finished(UtcSeconds(1_000)));
    assert!(t.finished(UtcSeconds(1_001)));
    assert!(!paused(1, 0, 5).finished(UtcSeconds(i64::MAX)));
}

#[test]
fn the_key_is_pinned() {
    let id = RecipeId([
        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
        0x88,
    ]);
    assert_eq!(timer_key(id, 3, 600), PINNED_KEY);
    // Each input changes it.
    assert_ne!(timer_key(id, 4, 600), PINNED_KEY);
    assert_ne!(timer_key(id, 3, 601), PINNED_KEY);
    assert_ne!(timer_key(RecipeId([0; 16]), 3, 600), PINNED_KEY);
}

#[test]
fn the_bytes_of_the_kitchen_are_pinned() {
    let timers = [running(1, 0, 1_765_273_000), paused(300, 3, 90)];
    let kitchen = Kitchen {
        timers: timers[..].into(),
    };
    assert_eq!(hex(&minicbor::to_vec(kitchen).unwrap()), PINNED_KITCHEN);
}

#[test]
fn the_cook_widget_is_kind_4_with_a_null_body() {
    assert_eq!(hex(&minicbor::to_vec(Widget::Cook).unwrap()), "8204f6");
    assert_eq!(
        minicbor::decode::<Widget>(&[0x82, 0x04, 0xf6]).unwrap(),
        Widget::Cook
    );
}

#[test]
fn a_kind_this_build_does_not_know_is_still_a_placeholder() {
    // Kind 3 is the todo list's, not yet built; 5 is not allocated.
    for kind in [3_u8, 5, 9] {
        assert_eq!(
            minicbor::decode::<Widget>(&[0x82, kind, 0xf6]).unwrap(),
            Widget::Unknown
        );
    }
}

#[test]
fn a_slot_with_the_cook_widget_keeps_its_position() {
    let bytes = state_bytes(&[running(1, 0, 5)]);
    let read = decode::<ToDevice>(&bytes).unwrap();
    let Read::Message(ToDevice::State(s)) = read else {
        panic!("not a state");
    };
    let slots: Vec<_> = s.slots.iter().collect();
    assert_eq!(slots[0].id, SlotId(8));
    assert_eq!(slots[0].widget, Widget::Cook);
}

#[test]
fn a_timer_fits_a_small_frame() {
    assert!(timer_bytes(running(u16::MAX, 3, i64::MAX)).len() < FRAME_TARGET);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const PINNED_KEY: u32 = 3_592_818_688;
const PINNED_KITCHEN: &str = "81828501001aaabbccdd031a6937eda88619012c031aaabbccdd03f6185a";

fn kitchen_bytes(timers: &[Timer]) -> Vec<u8> {
    let mut e = Encoder::new(Vec::new());
    e.array(1).unwrap().array(timers.len() as u64).unwrap();
    for t in timers {
        e.encode(t).unwrap();
    }
    e.into_writer()
}

#[test]
fn two_timers_in_one_place_are_refused_both_ways() {
    let timers = [running(1, 2, 5), running(2, 2, 5)];
    assert!(
        minicbor::to_vec(Kitchen {
            timers: timers[..].into()
        })
        .is_err()
    );
    assert!(minicbor::decode::<Kitchen>(&kitchen_bytes(&timers)).is_err());
    let apart = [running(1, 2, 5), running(2, 3, 5)];
    assert!(minicbor::decode::<Kitchen>(&kitchen_bytes(&apart)).is_ok());
}

#[test]
fn two_timers_with_one_id_are_refused_both_ways() {
    let timers = [running(7, 0, 5), paused(7, 1, 60)];
    assert!(
        minicbor::to_vec(Kitchen {
            timers: timers[..].into()
        })
        .is_err()
    );
    assert!(minicbor::decode::<Kitchen>(&kitchen_bytes(&timers)).is_err());
}

#[test]
fn an_empty_kitchen_is_refused_on_read() {
    assert!(minicbor::decode::<Kitchen>(&kitchen_bytes(&[])).is_err());
}

#[test]
fn a_step_past_the_recipes_steps_is_refused_both_ways() {
    let last = STEPS_MAX as u8 - 1;
    let timer = |step| Timer {
        step,
        ..running(1, 0, 5)
    };
    assert!(minicbor::to_vec(timer(last)).is_ok());
    assert!(minicbor::to_vec(timer(last + 1)).is_err());
    let mut bytes = minicbor::to_vec(timer(last)).unwrap();
    let at = bytes.iter().position(|&b| b == last).unwrap();
    bytes[at] = last + 1;
    assert!(minicbor::decode::<Timer>(&bytes).is_err());
}

#[test]
fn a_running_timer_ending_over_two_days_from_now_is_refused_both_ways() {
    let now = 1_765_272_900;
    let latest = now + i64::from(TIMER_WIRE_MAX_S);
    let written = |ends| {
        let timers = [running(1, 0, ends)];
        encode_into(&ToDevice::State(state(&timers)), &mut [0; 256]).is_ok()
    };
    assert!(written(latest));
    assert!(!written(latest + 1));
    // Read: the same bytes with the end moved one second on.
    let bytes = state_bytes(&[running(1, 0, latest)]);
    let from = minicbor::to_vec(UtcSeconds(latest)).unwrap();
    let to = minicbor::to_vec(UtcSeconds(latest + 1)).unwrap();
    let at = bytes.windows(from.len()).position(|w| w == from).unwrap();
    let mut later = bytes.clone();
    later[at..at + to.len()].copy_from_slice(&to);
    assert!(decode::<ToDevice>(&bytes).is_ok());
    assert!(decode::<ToDevice>(&later).is_err());
}

#[test]
fn the_cook_widget_with_a_body_is_an_error() {
    assert!(minicbor::decode::<Widget>(&[0x82, 0x04, 0x01]).is_err());
}

use protocol::{
    Action, Context, DashState, LayoutId, Read, SWITCH_NAME_MAX, Slot, Slots, Switch, SwitchIcon,
    TIMER_NAME_MAX, TimeZone, Timer, TimerState, ToDevice, UtcMillis, UtcSeconds, Widget, decode,
    encode, overview,
};

const RUNNING: Timer = Timer {
    id: 1,
    name: "Pasta",
    state: TimerState::Running {
        ends: UtcSeconds(1_765_273_000),
    },
};

const PAUSED: Timer = Timer {
    id: 300,
    state: TimerState::Paused { left_s: 90 },
    ..RUNNING
};

/// `[RUNNING, PAUSED]`.
const TIMERS: [u8; 27] = [
    0x82, 0x83, 0x01, 0x65, b'P', b'a', b's', b't', b'a', 0x1a, 0x69, 0x37, 0xed, 0xa8, 0x84, 0x19,
    0x01, 0x2c, 0x65, b'P', b'a', b's', b't', b'a', 0xf6, 0x18, 0x5a,
];

fn state<'a>(timers: Option<&'a [Timer<'a>]>) -> DashState<'a> {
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
            widget: Widget::Actions([Action::Cook][..].into()),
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
    let running = [&[0x85][..], &TIMERS[2..14], &[0xf6, 0x61, b'x']].concat();
    assert_eq!(minicbor::decode::<Timer>(&running).unwrap(), RUNNING);
    // PAUSED with a text after `left_s`, in an array of no set length.
    let paused = [&[0x9f][..], &TIMERS[15..], &[0x61, b'x', 0xff]].concat();
    assert_eq!(minicbor::decode::<Timer>(&paused).unwrap(), PAUSED);
    // PAUSED without `left_s`, and RUNNING without `ends`.
    let no_left = [&[0x83][..], &TIMERS[15..25]].concat();
    let no_ends = [&[0x82][..], &TIMERS[2..9]].concat();
    for short in [no_left, no_ends] {
        assert!(minicbor::decode::<Timer>(&short).is_err(), "{short:?}");
    }
}

#[test]
fn a_name_longer_than_its_bound_is_refused_both_ways() {
    let name = "x".repeat(TIMER_NAME_MAX + 1);
    let long = Timer {
        name: &name,
        ..PAUSED
    };
    assert!(minicbor::to_vec(long).is_err());
    // A text of 33 bytes where the name is.
    let bytes = [
        &[0x84, 0x19, 0x01, 0x2c, 0x78, 0x21][..],
        name.as_bytes(),
        &TIMERS[24..],
    ]
    .concat();
    assert!(minicbor::decode::<Timer>(&bytes).is_err());
    let fits = Timer {
        name: &name[1..],
        ..PAUSED
    };
    let bytes = minicbor::to_vec(fits).unwrap();
    assert_eq!(minicbor::decode::<Timer>(&bytes).unwrap(), fits);
}

#[test]
fn the_timers_widget_has_no_body_and_reads_past_a_later_one() {
    let bytes = minicbor::to_vec(Widget::Timers).unwrap();
    assert_eq!(bytes, [0x82, 0x05, 0xf6]);
    assert_eq!(minicbor::decode::<Widget>(&bytes).unwrap(), Widget::Timers);
    let later = [0x82, 0x05, 0x81, 0x01];
    assert_eq!(minicbor::decode::<Widget>(&later).unwrap(), Widget::Timers);
}

#[test]
fn an_actions_widget_reads_past_a_button_it_does_not_know() {
    let cook = Widget::Actions([Action::Cook][..].into());
    let bytes = minicbor::to_vec(cook).unwrap();
    assert_eq!(bytes, [0x82, 0x04, 0x81, 0x81, 0x00]);
    assert_eq!(minicbor::decode::<Widget>(&bytes).unwrap(), cook);

    // A later build's button, with a field, then Cook with a field a later minor gave it.
    let later = [
        0x82, 0x04, 0x82, 0x82, 0x18, 0x63, 0x61, b'x', 0x82, 0x00, 0x01,
    ];
    let Widget::Actions(buttons) = minicbor::decode::<Widget>(&later).unwrap() else {
        panic!("not an actions widget");
    };
    assert!(buttons.iter().eq([Action::Unknown, Action::Cook]));

    let four = [
        0x82, 0x04, 0x84, 0x81, 0x00, 0x81, 0x00, 0x81, 0x00, 0x81, 0x00,
    ];
    assert!(minicbor::decode::<Widget>(&four).is_err());
}

#[test]
fn a_switch_is_these_bytes_and_its_name_is_bounded() {
    let switch = |name| {
        Action::Switch(Switch {
            id: 7,
            icon: SwitchIcon::Vacuum,
            on: true,
            name,
        })
    };
    let bytes = minicbor::to_vec(switch("Ron")).unwrap();
    assert_eq!(
        bytes,
        [0x85, 0x01, 0x07, 0x01, 0xf5, 0x63, b'R', b'o', b'n']
    );
    assert_eq!(minicbor::decode::<Action>(&bytes).unwrap(), switch("Ron"));
    // A later build's icon is none this one draws.
    let later = [0x85, 0x01, 0x07, 0x09, 0xf4, 0x60];
    let Action::Switch(read) = minicbor::decode::<Action>(&later).unwrap() else {
        panic!("not a switch");
    };
    assert_eq!(read.icon, SwitchIcon::Unknown);
    let long = "a".repeat(SWITCH_NAME_MAX + 1);
    assert!(minicbor::to_vec(switch(&long)).is_err());
    let mut bytes = minicbor::to_vec(switch(&long[1..])).unwrap();
    bytes[4] += 1;
    bytes.push(b'a');
    assert!(minicbor::decode::<Action>(&bytes).is_err());
}

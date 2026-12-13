//! A session stepped by hand: frames and silences go in, and what it says comes out. There is
//! no socket and no thread, and the test moves the clock, so nothing here waits.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use link::{
    Begin, Change, Dead, Event, Facts, Fault, Link, Says, Session, Status, Timing, Updates,
};
use protocol::{
    AppSlot, CHUNK, Chunk, Clock, Context, DashState, Day, FromDevice, Held, Id, Kind, LayoutId,
    Offer, Outcome, Reason, Report, Slot, SlotState, Slots, TimeZone, ToDevice, Using, UtcMillis,
    Verdict, Want, Why, Widget, encode, overview,
};

/// A session with the add-on's end in the test's hands.
struct Bench {
    session: Session,
    link: Link,
    rig: Rig,
    start: Instant,
    /// The time since `start`, which the rig's slow work also moves.
    elapsed: Rc<Cell<Duration>>,
    changes: Vec<Change>,
    /// What `changed` answers on each step.
    runs: Option<Report>,
}

impl Bench {
    /// A session that has just opened with no report.
    fn open(timing: Timing, rig: Rig) -> Bench {
        Bench::reporting(None, timing, rig).0
    }

    fn reporting(report: Option<Report>, timing: Timing, rig: Rig) -> (Bench, Vec<FromDevice>) {
        let start = Instant::now();
        let (session, says) = Session::open(report, &timing, start);
        let bench = Bench {
            session,
            link: Link::new(4096),
            elapsed: rig.elapsed.clone(),
            rig,
            start,
            changes: Vec::new(),
            runs: None,
        };
        (bench, says.messages().collect())
    }

    fn step(&mut self, event: Event<'_>) -> Result<Says, Dead> {
        let (runs, start, elapsed) = (self.runs, self.start, &self.elapsed);
        let changes = &mut self.changes;
        self.session.step(
            event,
            &mut || start + elapsed.get(),
            &mut || runs,
            &mut self.rig,
            &mut self.link,
            &mut |change, _| changes.push(change),
        )
    }

    /// The add-on says `message`: what the device answers.
    fn tell(&mut self, message: &ToDevice) -> Vec<FromDevice> {
        self.hear(&encode(message))
    }

    fn hear(&mut self, frame: &[u8]) -> Vec<FromDevice> {
        let says = self.step(Event::Frame(frame)).expect("the session is dead");
        assert!(!says.ping, "pinged an add-on that just spoke");
        says.messages().collect()
    }

    fn pass(&mut self, time: Duration) {
        self.elapsed.set(self.elapsed.get() + time);
    }

    /// Nothing arrives for `time`, then a read gives up.
    fn quiet(&mut self, time: Duration) -> Result<Says, Dead> {
        self.pass(time);
        self.step(Event::Silence)
    }

    /// The chunk the add-on answers `want` with, from `image`.
    fn serve(&mut self, want: Want, image: &[u8]) -> Vec<FromDevice> {
        let from = (want.index * CHUNK) as usize;
        self.tell(&ToDevice::Chunk(Chunk {
            kind: want.kind,
            index: want.index,
            data: &image[from..image.len().min(from + CHUNK as usize)],
        }))
    }
}

/// A device's updates: the test sets the facts, and the target is memory.
#[derive(Default)]
struct Rig {
    pending: bool,
    refuse: Option<Reason>,
    /// How long `begin` takes, as an erase does.
    erase: Duration,
    elapsed: Rc<Cell<Duration>>,
    got: Vec<u8>,
    began: Vec<Offer>,
    finished: u32,
    aborted: u32,
    /// Each `updating` call, in order.
    shown: Vec<bool>,
}

impl Updates for Rig {
    type Target = Rig;

    fn facts(&mut self) -> Facts {
        Facts {
            pending: self.pending,
        }
    }

    fn target(&mut self) -> &mut Rig {
        self
    }

    fn updating(&mut self, on: bool) {
        self.shown.push(on);
    }
}

impl link::Target for Rig {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        if let Some(reason) = self.refuse {
            return Err(Begin::Refused(reason));
        }
        self.elapsed.set(self.elapsed.get() + self.erase);
        self.began.push(*offer);
        self.got.clear();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        assert_eq!(offset as usize, self.got.len(), "in order, once");
        self.got.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        self.finished += 1;
        Ok(())
    }

    fn abort(&mut self) {
        self.aborted += 1;
    }
}

fn offer(n: u8, size: u32) -> Offer {
    Offer {
        kind: Kind::App,
        id: Id::new([n; 16]),
        size,
    }
}

fn image(size: u32) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn want(index: u32) -> FromDevice {
    FromDevice::Want(Want {
        kind: Kind::App,
        index,
    })
}

fn outcome(offer: Offer, verdict: Verdict) -> FromDevice {
    FromDevice::Outcome(Outcome {
        kind: offer.kind,
        id: offer.id,
        verdict,
    })
}

fn report(state: SlotState) -> Report {
    Report {
        slot: AppSlot::Ota1,
        state,
        app: Id::new([1; 16]),
        locale: Held::Empty,
        using: Using::BuiltIn(Why::NoPack),
    }
}

fn state() -> ToDevice<'static> {
    let day = |starts| Day {
        starts: UtcMillis(starts),
        weekday: "Tuesday",
        date: "9 December",
    };
    ToDevice::State(DashState {
        context: Context {
            now: UtcMillis(1_000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(Clock {
                today: day(0),
                tomorrow: day(86_400_000),
            }),
        }]),
        locale: None,
    })
}

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_held_offer_waits_for_the_pending_state_to_clear() {
    let data = image(10);
    let mut bench = Bench::open(
        Timing::default(),
        Rig {
            pending: true,
            ..Rig::default()
        },
    );
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 10))), []);
    assert_eq!(
        bench.quiet(SECOND),
        Ok(Says::default()),
        "asked while pending"
    );
    assert!(bench.rig.began.is_empty() && bench.rig.shown.is_empty());
    assert!(bench.link.held().is_some());

    bench.rig.pending = false;
    let says = bench.quiet(SECOND).unwrap();
    assert_eq!(says.messages().collect::<Vec<_>>(), [want(0)]);
    assert_eq!(
        bench.serve(
            Want {
                kind: Kind::App,
                index: 0
            },
            &data
        ),
        [outcome(offer(1, 10), Verdict::Written)]
    );
    assert_eq!(bench.rig.began, [offer(1, 10)]);
    assert_eq!(bench.rig.got, data);
    assert_eq!(bench.rig.shown, [true, false]);
    // Nothing stands now.
    assert!(bench.link.held().is_none());
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
}

#[test]
fn a_second_offer_while_held_fails_the_first_and_drops_both() {
    let mut bench = Bench::open(
        Timing::default(),
        Rig {
            pending: true,
            ..Rig::default()
        },
    );
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 10))), []);
    assert_eq!(
        bench.tell(&ToDevice::Offer(offer(2, 10))),
        [outcome(offer(1, 10), Verdict::Failed(Reason::Protocol))]
    );
    // Neither stands: clearing the pending state starts nothing.
    bench.rig.pending = false;
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
    assert!(bench.rig.began.is_empty(), "pulled a dropped offer");
    // The add-on offers again, and that one is taken.
    assert_eq!(bench.tell(&ToDevice::Offer(offer(3, 10))), [want(0)]);
    assert_eq!(bench.rig.began, [offer(3, 10)]);
}

#[test]
fn an_image_comes_in_a_chunk_per_step() {
    let size = 2 * CHUNK + 5;
    let data = image(size);
    let mut bench = Bench::open(Timing::default(), Rig::default());
    let mut says = bench.tell(&ToDevice::Offer(offer(1, size)));
    for index in 0..3 {
        assert_eq!(says, [want(index)], "one request at a time");
        let FromDevice::Want(asked) = says[0] else {
            unreachable!();
        };
        says = bench.serve(asked, &data);
    }
    assert_eq!(says, [outcome(offer(1, size), Verdict::Written)]);
    assert_eq!(bench.rig.got, data);
    assert_eq!((bench.rig.finished, bench.rig.aborted), (1, 0));
}

#[test]
fn a_refused_offer_is_answered_at_once_and_does_not_stand() {
    let mut bench = Bench::open(
        Timing::default(),
        Rig {
            refuse: Some(Reason::TooLarge),
            ..Rig::default()
        },
    );
    assert_eq!(
        bench.tell(&ToDevice::Offer(offer(1, 10))),
        [outcome(offer(1, 10), Verdict::Refused(Reason::TooLarge))]
    );
    assert!(bench.link.held().is_none());
    assert_eq!(bench.rig.shown, [true, false]);
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
}

#[test]
fn an_offer_mid_pull_fails_the_pull_and_neither_stands() {
    let mut bench = Bench::open(Timing::default(), Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 2 * CHUNK))), [want(0)]);
    assert_eq!(
        bench.tell(&ToDevice::Offer(offer(2, 10))),
        [outcome(
            offer(1, 2 * CHUNK),
            Verdict::Failed(Reason::Protocol)
        )]
    );
    assert_eq!((bench.rig.finished, bench.rig.aborted), (0, 1));
    assert!(bench.link.held().is_none());
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
    assert_eq!(bench.rig.began, [offer(1, 2 * CHUNK)]);
}

#[test]
fn closing_mid_pull_aborts_the_target() {
    let size = 2 * CHUNK;
    let mut bench = Bench::open(Timing::default(), Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, size))), [want(0)]);
    assert_eq!(
        bench.serve(
            Want {
                kind: Kind::App,
                index: 0
            },
            &image(size)
        ),
        [want(1)]
    );
    bench.session.close(&mut bench.rig);
    assert_eq!((bench.rig.finished, bench.rig.aborted), (0, 1));
    assert_eq!(bench.rig.shown, [true, false]);
    // Closing twice aborts once.
    bench.session.close(&mut bench.rig);
    assert_eq!(bench.rig.aborted, 1);
}

#[test]
fn state_frames_mid_pull_reach_the_link_and_the_sink() {
    let size = 2 * CHUNK + 5;
    let data = image(size);
    let mut bench = Bench::open(Timing::default(), Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, size))), [want(0)]);
    // A state is not the chunk: nothing is asked for again, and the pull goes on.
    assert_eq!(bench.tell(&state()), []);
    assert!(bench.changes.contains(&Change::State));
    assert!(bench.link.state().is_some());
    let mut says = vec![want(0)];
    while let [FromDevice::Want(asked)] = says[..] {
        says = bench.serve(asked, &data);
    }
    assert_eq!(says, [outcome(offer(1, size), Verdict::Written)]);
    assert_eq!(bench.rig.got, data);
}

#[test]
fn a_newer_protocol_mid_pull_drops_the_offer_and_sets_the_status() {
    let mut bench = Bench::open(Timing::default(), Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 2 * CHUNK))), [want(0)]);
    // Another major than this build's, with a body it never reads.
    assert_eq!(bench.hear(&[0x84, 2, 0, 3, 0]), [], "answered");
    assert!(
        bench
            .changes
            .contains(&Change::Status(Status::UpdateNeeded))
    );
    assert_eq!((bench.rig.finished, bench.rig.aborted), (0, 1));
    assert_eq!(bench.rig.shown, [true, false]);
    assert!(bench.link.held().is_none());
    // The session carries on: a state is still heard, and nothing is pulled again.
    assert_eq!(bench.tell(&state()), []);
    assert!(bench.changes.contains(&Change::State));
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
}

#[test]
fn a_changed_report_goes_out_between_chunks() {
    let size = 3 * CHUNK;
    let data = image(size);
    let (mut bench, first) = Bench::reporting(
        Some(report(SlotState::Confirmed)),
        Timing::default(),
        Rig::default(),
    );
    assert_eq!(first, [FromDevice::Report(report(SlotState::Confirmed))]);
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, size))), [want(0)]);

    // A fact changes while chunk 0 is on its way: the next step says both.
    let changed = report(SlotState::NoRollbackState);
    bench.runs = Some(changed);
    let asked = Want {
        kind: Kind::App,
        index: 0,
    };
    assert_eq!(
        bench.serve(asked, &data),
        [want(1), FromDevice::Report(changed)]
    );
    // Once: the add-on has it now.
    let asked = Want {
        kind: Kind::App,
        index: 1,
    };
    assert_eq!(bench.serve(asked, &data), [want(2)]);
}

#[test]
fn a_report_is_sent_again_only_when_it_differs() {
    let (mut bench, first) = Bench::reporting(
        Some(report(SlotState::Pending)),
        Timing::default(),
        Rig::default(),
    );
    assert_eq!(first, [FromDevice::Report(report(SlotState::Pending))]);
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
    // Asked and the same: nothing.
    bench.runs = Some(report(SlotState::Pending));
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
    bench.runs = Some(report(SlotState::Confirmed));
    let says = bench.quiet(SECOND).unwrap();
    assert_eq!(
        says.messages().collect::<Vec<_>>(),
        [FromDevice::Report(report(SlotState::Confirmed))]
    );
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
}

#[test]
fn a_late_chunk_fails_the_pull_and_the_session_goes_on() {
    let timing = Timing::default();
    let mut bench = Bench::open(timing, Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 2 * CHUNK))), [want(0)]);
    // Reads give up every five seconds; the chunk has thirty.
    for _ in 0..5 {
        assert_eq!(bench.quiet(timing.read), Ok(Says::default()));
    }
    let says = bench.quiet(timing.read).unwrap();
    assert_eq!(
        says.messages().collect::<Vec<_>>(),
        [outcome(
            offer(1, 2 * CHUNK),
            Verdict::Failed(Reason::TimedOut)
        )]
    );
    // The pace is shorter than the ping's wait, so no ping went out first.
    assert!(!says.ping);
    assert_eq!((bench.rig.finished, bench.rig.aborted), (0, 1));
    assert!(bench.link.held().is_none());

    // The chunk comes after all: no transfer wants it, and the next offer pulls from zero.
    assert_eq!(
        bench.serve(
            Want {
                kind: Kind::App,
                index: 0
            },
            &image(2 * CHUNK)
        ),
        []
    );
    assert_eq!(bench.tell(&ToDevice::Offer(offer(2, 10))), [want(0)]);
}

#[test]
fn the_wait_for_a_chunk_runs_from_when_the_target_was_ready() {
    let mut bench = Bench::open(
        Timing::default(),
        Rig {
            erase: Duration::from_secs(25),
            ..Rig::default()
        },
    );
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 10))), [want(0)]);
    // The erase took most of thirty seconds; the chunk still has all thirty.
    assert_eq!(bench.quiet(Duration::from_secs(29)), Ok(Says::default()));
    assert_eq!(
        bench.quiet(SECOND).unwrap().messages().collect::<Vec<_>>(),
        [outcome(offer(1, 10), Verdict::Failed(Reason::TimedOut))]
    );
}

#[test]
fn frames_that_are_not_the_chunk_do_not_extend_its_wait() {
    let mut bench = Bench::open(Timing::default(), Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 10))), [want(0)]);
    for _ in 0..29 {
        bench.pass(SECOND);
        assert_eq!(bench.tell(&state()), []);
    }
    bench.pass(SECOND);
    assert_eq!(
        bench.tell(&state()),
        [outcome(offer(1, 10), Verdict::Failed(Reason::TimedOut))]
    );
}

#[test]
fn a_quiet_addon_is_pinged_mid_pull_and_a_dead_one_ends_the_session() {
    // A ping that comes before the chunk's own wait runs out.
    let timing = Timing {
        ping_every: Duration::from_secs(10),
        pong_within: Duration::from_secs(5),
        ..Timing::default()
    };
    let mut bench = Bench::open(timing, Rig::default());
    assert_eq!(bench.tell(&ToDevice::Offer(offer(1, 2 * CHUNK))), [want(0)]);
    assert_eq!(bench.quiet(Duration::from_secs(9)), Ok(Says::default()));
    let says = bench.quiet(SECOND).unwrap();
    assert!(says.ping, "no ping while a pull was in flight");
    assert_eq!(says.messages().count(), 0);

    // A pong is an answer: the pull is still in flight and takes its chunk.
    bench.pass(SECOND);
    assert_eq!(bench.step(Event::Alive), Ok(Says::default()));
    assert_eq!(
        bench.serve(
            Want {
                kind: Kind::App,
                index: 0
            },
            &image(2 * CHUNK)
        ),
        [want(1)]
    );

    // Then nothing at all: a ping, no answer, and the session is over with the target aborted.
    assert!(bench.quiet(Duration::from_secs(10)).unwrap().ping);
    assert_eq!(bench.quiet(Duration::from_secs(5)), Err(Dead));
    bench.session.close(&mut bench.rig);
    assert_eq!((bench.rig.finished, bench.rig.aborted), (0, 1));
}

#[test]
fn an_idle_link_pings_and_is_dead_without_an_answer() {
    let timing = Timing::default();
    let mut bench = Bench::open(timing, Rig::default());
    let nearly = timing.ping_every - SECOND;
    assert_eq!(bench.quiet(nearly), Ok(Says::default()));
    assert!(bench.quiet(SECOND).unwrap().ping);
    // One ping, not one per step.
    assert_eq!(bench.quiet(SECOND), Ok(Says::default()));
    assert_eq!(bench.quiet(timing.pong_within), Err(Dead));
}

#[test]
fn any_message_answers_a_ping() {
    let timing = Timing::default();
    for answer in [Event::Alive, Event::Frame(&encode(&state()))] {
        let mut bench = Bench::open(timing, Rig::default());
        assert!(bench.quiet(timing.ping_every).unwrap().ping);
        bench.pass(SECOND);
        assert_eq!(bench.step(answer), Ok(Says::default()));
        // The wait starts over from the answer.
        assert_eq!(bench.quiet(timing.ping_every - SECOND), Ok(Says::default()));
        assert!(bench.quiet(SECOND).unwrap().ping);
    }
}

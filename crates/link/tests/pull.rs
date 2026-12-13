//! A transfer against a scripted add-on and an in-memory target.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use link::{Begin, Fault, Heard, Link, Lost, Pace, Peer, Pulled, Target, pull};
use protocol::{
    Chunk, FromDevice, Id, Kind, MAX_CHUNK, Offer, Read, Reason, ToDevice, Verdict, Want, decode,
    encode,
};

const ID: Id = Id::new([0x11; 16]);

fn image(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 251) as u8).collect()
}

fn offer(size: usize) -> Offer {
    Offer {
        kind: Kind::App,
        id: ID,
        size: size as u32,
    }
}

enum Step {
    Frame(Vec<u8>),
    Lost,
}

type Responder = Box<dyn FnMut(&Want, &[u8]) -> Vec<Step>>;

/// Answers each `Want` with what `respond` says; with nothing queued the read times out and
/// the clock moves by the wait.
struct Addon {
    image: Vec<u8>,
    start: Instant,
    elapsed: Duration,
    queue: VecDeque<Step>,
    current: Vec<u8>,
    sent: Vec<FromDevice>,
    respond: Responder,
}

fn honest(want: &Want, image: &[u8]) -> Vec<Step> {
    let from = want.offset as usize;
    let data = &image[from..from + want.length as usize];
    vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
        kind: want.kind,
        offset: want.offset,
        data,
    })))]
}

impl Addon {
    fn new(image: Vec<u8>) -> Addon {
        Addon {
            image,
            start: Instant::now(),
            elapsed: Duration::ZERO,
            queue: VecDeque::new(),
            current: Vec::new(),
            sent: Vec::new(),
            respond: Box::new(honest),
        }
    }

    fn responding(mut self, f: impl FnMut(&Want, &[u8]) -> Vec<Step> + 'static) -> Addon {
        self.respond = Box::new(f);
        self
    }

    fn wants(&self) -> Vec<Want> {
        self.sent
            .iter()
            .filter_map(|m| match m {
                FromDevice::Want(w) => Some(*w),
                _ => None,
            })
            .collect()
    }

    fn outcome(&self) -> Verdict {
        match self.sent.last() {
            Some(FromDevice::Outcome(o)) => o.verdict,
            other => panic!("no outcome last: {other:?}"),
        }
    }
}

impl Peer for Addon {
    fn now(&self) -> Instant {
        self.start + self.elapsed
    }

    fn send(&mut self, frame: &[u8]) -> Result<(), Lost> {
        let Ok(Read::Message(message)) = decode::<FromDevice>(frame) else {
            panic!("the device sent something that is not a message");
        };
        if let FromDevice::Want(want) = message {
            let steps = (self.respond)(&want, &self.image);
            self.queue.extend(steps);
        }
        self.sent.push(message);
        Ok(())
    }

    fn recv(&mut self, wait: Duration) -> Result<Heard<'_>, Lost> {
        match self.queue.pop_front() {
            Some(Step::Frame(frame)) => {
                self.current = frame;
                Ok(Heard::Frame(&self.current))
            }
            Some(Step::Lost) => Err(Lost),
            None => {
                self.elapsed += wait;
                Ok(Heard::Silence)
            }
        }
    }
}

#[derive(Default)]
struct Memory {
    capacity: u32,
    data: Vec<u8>,
    began: u32,
    aborted: u32,
    finished: u32,
    fail_write_at: Option<u32>,
    reject_first: bool,
    fault_first: Option<Fault>,
    fail_finish: bool,
    refuse: Option<Reason>,
    fault_begin: Option<Fault>,
}

impl Memory {
    fn new(capacity: u32) -> Memory {
        Memory {
            capacity,
            ..Memory::default()
        }
    }
}

impl Target for Memory {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        if let Some(reason) = self.refuse {
            return Err(Begin::Refused(reason));
        }
        if let Some(fault) = self.fault_begin {
            return Err(Begin::Fault(fault));
        }
        if offer.size > self.capacity {
            return Err(Begin::Refused(Reason::TooLarge));
        }
        self.began += 1;
        self.data.clear();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        assert_eq!(offset as usize, self.data.len(), "writes are in order");
        if let (Some(fault), 0) = (self.fault_first, offset) {
            return Err(fault);
        }
        if self.reject_first && offset == 0 {
            return Err(Fault::WrongProject);
        }
        if self.fail_write_at == Some(offset) {
            return Err(Fault::Flash);
        }
        self.data.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        self.finished += 1;
        if self.fail_finish {
            Err(Fault::Verify)
        } else {
            Ok(())
        }
    }

    fn abort(&mut self) {
        self.aborted += 1;
        self.data.clear();
    }
}

fn run(addon: &mut Addon, target: &mut Memory, size: usize) -> Pulled {
    pull(addon, target, &offer(size), &Pace::default(), &mut |_| {})
}

const CHUNK: usize = MAX_CHUNK as usize;

#[test]
fn a_full_pull_writes_the_whole_image() {
    let img = image(10_000);
    let mut addon = Addon::new(img.clone());
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, img.len());

    assert_eq!(pulled, Pulled::Ended(Verdict::Written));
    assert_eq!(addon.outcome(), Verdict::Written);
    assert_eq!(target.data, img);
    assert_eq!((target.began, target.finished, target.aborted), (1, 1, 0));
    let spans: Vec<_> = addon.wants().iter().map(|w| (w.offset, w.length)).collect();
    assert_eq!(
        spans,
        [
            (0, MAX_CHUNK),
            (MAX_CHUNK, MAX_CHUNK),
            (2 * MAX_CHUNK, 1808)
        ]
    );
    // One request at a time: every Want waited for its Chunk.
    assert_eq!(addon.sent.len(), 4);
}

#[test]
fn a_chunk_of_another_kind_is_refused() {
    let mut addon = Addon::new(image(100)).responding(|w, img| {
        vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
            kind: Kind::Locale,
            offset: w.offset,
            data: &img[..w.length as usize],
        })))]
    });
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadChunk)));
}

#[test]
fn a_chunk_at_the_wrong_offset_is_refused() {
    let mut addon = Addon::new(image(200)).responding(|w, img| {
        vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
            kind: w.kind,
            offset: w.offset + 1,
            data: &img[1..=w.length as usize],
        })))]
    });
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadChunk)));
    assert!(target.data.is_empty());
}

#[test]
fn a_chunk_of_the_wrong_size_is_refused() {
    for delta in [-1_i64, 1] {
        let mut addon = Addon::new(image(300)).responding(move |w, img| {
            let len = (i64::from(w.length) + delta) as usize;
            vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
                kind: w.kind,
                offset: w.offset,
                data: &img[..len],
            })))]
        });
        let mut target = Memory::new(1 << 20);

        let pulled = run(&mut addon, &mut target, 200);

        assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadChunk)));
        assert_eq!(target.finished, 0);
    }
}

#[test]
fn an_offer_over_the_limit_is_refused_before_a_want() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(99);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Refused(Reason::TooLarge)));
    assert!(addon.wants().is_empty());
    assert_eq!(addon.outcome(), Verdict::Refused(Reason::TooLarge));
    assert_eq!((target.began, target.aborted), (0, 0));
}

#[test]
fn a_target_that_will_not_begin_is_refused_with_its_reason() {
    for reason in [Reason::Pending, Reason::AlreadyHere, Reason::LowBattery] {
        let mut addon = Addon::new(image(100));
        let mut target = Memory::new(1 << 20);
        target.refuse = Some(reason);

        let pulled = run(&mut addon, &mut target, 100);

        assert_eq!(pulled, Pulled::Ended(Verdict::Refused(reason)));
        assert!(addon.wants().is_empty());
    }
}

#[test]
fn a_first_chunk_of_another_project_is_refused() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.reject_first = true;

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::WrongProject)));
    assert_eq!(addon.wants().len(), 1);
}

#[test]
fn a_target_fault_is_its_reason() {
    for (fault, reason) in [
        (Fault::WrongId, Reason::WrongId),
        (Fault::Unreadable, Reason::Unreadable),
        (Fault::Unsigned, Reason::Unsigned),
    ] {
        let mut addon = Addon::new(image(100));
        let mut target = Memory::new(1 << 20);
        target.fault_first = Some(fault);

        let pulled = run(&mut addon, &mut target, 100);

        assert_eq!(pulled, Pulled::Ended(Verdict::Failed(reason)));
        assert_eq!(addon.outcome(), Verdict::Failed(reason));
        assert_eq!((target.aborted, target.finished), (1, 0));
    }
}

#[test]
fn a_write_error_is_a_flash_failure() {
    let mut addon = Addon::new(image(2 * CHUNK));
    let mut target = Memory::new(1 << 20);
    target.fail_write_at = Some(MAX_CHUNK);

    let pulled = run(&mut addon, &mut target, 2 * CHUNK);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::Flash)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Flash));
    assert_eq!((target.aborted, target.finished), (1, 0));
}

#[test]
fn a_finish_that_does_not_verify_fails() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.fail_finish = true;

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::Verify)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Verify));
    // `finish` released the target, so there is nothing to abort.
    assert_eq!((target.aborted, target.finished), (0, 1));
}

#[test]
fn a_failure_midway_restarts_from_zero() {
    let img = image(3 * CHUNK);
    let mut target = Memory::new(1 << 20);

    // The link goes after the second chunk.
    let mut served = 0;
    let mut addon = Addon::new(img.clone()).responding(move |w, img| {
        served += 1;
        if served == 3 {
            vec![Step::Lost]
        } else {
            honest(w, img)
        }
    });
    let first = run(&mut addon, &mut target, img.len());
    assert_eq!(first, Pulled::Lost);
    assert_eq!((target.aborted, target.finished), (1, 0));
    assert!(target.data.is_empty(), "nothing of the half image is kept");

    // The next offer, on a fresh connection, starts at zero and fills the target.
    let mut addon = Addon::new(img.clone());
    let second = run(&mut addon, &mut target, img.len());
    assert_eq!(second, Pulled::Ended(Verdict::Written));
    assert_eq!(addon.wants()[0].offset, 0);
    assert_eq!(target.data, img);
    assert_eq!(target.began, 2);
}

#[test]
fn a_failed_pull_does_not_resume() {
    let img = image(3 * CHUNK);
    let mut target = Memory::new(1 << 20);
    target.fail_write_at = Some(MAX_CHUNK);
    let mut addon = Addon::new(img.clone());
    run(&mut addon, &mut target, img.len());
    target.fail_write_at = None;

    let mut addon = Addon::new(img.clone());
    run(&mut addon, &mut target, img.len());

    assert_eq!(addon.wants()[0].offset, 0);
    assert_eq!(target.data, img);
}

#[test]
fn no_chunk_for_the_pace_ends_the_transfer() {
    let mut addon = Addon::new(image(200)).responding(|_, _| Vec::new());
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 200);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::TimedOut)));
    assert_eq!(addon.elapsed, Duration::from_secs(30));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::TimedOut));
    assert_eq!(target.aborted, 1);
}

#[test]
fn other_frames_do_not_extend_the_wait() {
    let state = encode(&ToDevice::Heartbeat(protocol::Context {
        now: protocol::UtcMillis(1),
        tz: protocol::TimeZone {
            offset_s: 0,
            next: None,
        },
    }));
    let mut addon = Addon::new(image(200)).responding(move |_, _| {
        // A heartbeat each time, never the chunk: the wait runs out.
        vec![Step::Frame(state.clone())]
    });
    let mut target = Memory::new(1 << 20);
    let mut heard = 0;

    let pulled = pull(
        &mut addon,
        &mut target,
        &offer(200),
        &Pace::default(),
        &mut |_| heard += 1,
    );

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::TimedOut)));
    assert_eq!(heard, 1);
}

#[test]
fn frames_between_chunks_go_to_the_caller() {
    let beat = encode(&ToDevice::Heartbeat(protocol::Context {
        now: protocol::UtcMillis(1),
        tz: protocol::TimeZone {
            offset_s: 0,
            next: None,
        },
    }));
    let extra = beat.clone();
    let img = image(CHUNK + 200);
    let mut addon = Addon::new(img.clone()).responding(move |w, img| {
        let mut steps = vec![Step::Frame(extra.clone())];
        steps.extend(honest(w, img));
        steps
    });
    let mut target = Memory::new(1 << 20);
    let mut seen = Vec::new();

    let pulled = pull(
        &mut addon,
        &mut target,
        &offer(img.len()),
        &Pace::default(),
        &mut |f| seen.push(f.to_vec()),
    );

    assert_eq!(pulled, Pulled::Ended(Verdict::Written));
    assert_eq!(seen, [beat.clone(), beat]);
    assert_eq!(target.data, img);
}

#[test]
fn a_link_lost_before_the_outcome_sends_none() {
    let mut addon = Addon::new(image(100)).responding(|_, _| vec![Step::Lost]);
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Lost);
    assert!(
        addon
            .sent
            .iter()
            .all(|m| !matches!(m, FromDevice::Outcome(_)))
    );
}

#[test]
fn a_target_that_cannot_get_ready_has_failed_not_refused() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.fault_begin = Some(Fault::Flash);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::Flash)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Flash));
    assert!(addon.wants().is_empty());
    assert_eq!((target.aborted, target.finished), (0, 0));
}

/// `[kind, offset, data]` as the body of a chunk's envelope, written by hand.
fn raw_chunk(body: &[u8]) -> Vec<u8> {
    [&[0x84, 1, 0, 3][..], body].concat()
}

#[test]
fn a_chunk_that_does_not_decode_fails_at_once() {
    let over = {
        let mut body = vec![0x83, 0, 0, 0x59, 0x10, 0x01];
        body.extend(vec![0; CHUNK + 1]);
        body
    };
    let bodies = [
        // No bytes.
        vec![0x83, 0, 0, 0x40],
        // More than the cap.
        over,
        // Ends past u32.
        vec![0x83, 0, 0x1a, 0xff, 0xff, 0xff, 0xff, 0x42, 1, 2],
        // Not a chunk's body.
        vec![0x61, b'x'],
    ];
    for body in bodies {
        let frame = raw_chunk(&body);
        let mut addon =
            Addon::new(image(100)).responding(move |_, _| vec![Step::Frame(frame.clone())]);
        let mut target = Memory::new(1 << 20);
        let mut heard = 0;

        let pulled = pull(
            &mut addon,
            &mut target,
            &offer(100),
            &Pace::default(),
            &mut |_| heard += 1,
        );

        assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadChunk)));
        assert_eq!(addon.outcome(), Verdict::Failed(Reason::BadChunk));
        assert_eq!(heard, 0, "it is not another message");
        assert_eq!(
            addon.elapsed,
            Duration::ZERO,
            "it did not wait out the pace"
        );
        assert_eq!((target.aborted, target.finished), (1, 0));
    }
}

#[test]
fn a_new_offer_ends_the_transfer_and_is_handed_back() {
    let newer = Offer {
        kind: Kind::Locale,
        id: Id::new([0x22; 16]),
        size: 50,
    };
    let frame = encode(&ToDevice::Offer(newer));
    let mut addon = Addon::new(image(100)).responding(move |_, _| vec![Step::Frame(frame.clone())]);
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100);

    assert_eq!(pulled, Pulled::Superseded(newer));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Superseded));
    let Some(FromDevice::Outcome(o)) = addon.sent.last() else {
        panic!("no outcome");
    };
    assert_eq!((o.kind, o.id), (Kind::App, ID), "it is the old offer's");
    assert_eq!((target.aborted, target.finished), (1, 0));
    assert!(target.data.is_empty());
}

#[test]
fn a_late_chunk_is_dropped_and_the_next_offer_pulls_cleanly() {
    let img = image(CHUNK + 10);
    let mut target = Memory::new(1 << 20);
    // The first want is never answered; every later one is.
    let mut asked = 0;
    let mut addon = Addon::new(img.clone()).responding(move |w, img| {
        asked += 1;
        if asked == 1 {
            Vec::new()
        } else {
            honest(w, img)
        }
    });
    let first = run(&mut addon, &mut target, img.len());
    assert_eq!(first, Pulled::Ended(Verdict::Failed(Reason::TimedOut)));

    // The chunk comes after the give-up, ahead of the next offer: the link's rules drop it.
    let late = honest(&addon.wants()[0], &img).remove(0);
    addon.queue.push_back(late);
    let mut link = Link::new(1024);
    let Ok(Heard::Frame(frame)) = addon.recv(Duration::ZERO) else {
        panic!("the late chunk");
    };
    let frame = frame.to_vec();
    let now = addon.now();
    assert!(link.heard(&frame, now).is_empty());

    let second = run(&mut addon, &mut target, img.len());
    assert_eq!(second, Pulled::Ended(Verdict::Written));
    assert_eq!(target.data, img);
    assert_eq!(addon.wants().last().map(|w| w.offset), Some(MAX_CHUNK));
}

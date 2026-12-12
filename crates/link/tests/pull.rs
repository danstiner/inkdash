//! A transfer against a scripted add-on and an in-memory target.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use link::{Fault, Heard, Lost, Pace, Peer, Pulled, Target, pull};
use protocol::{
    Chunk, FromDevice, Kind, MAX_CHUNK, Offer, Read, Reason, ToDevice, Verdict, Want, decode,
    encode,
};

const ID: u64 = 0x1122_3344_5566_7788;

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

fn pace(chunk: u32) -> Pace {
    Pace {
        chunk,
        ..Pace::default()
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
        id: want.id,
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
    fail_finish: bool,
    refuse: Option<Reason>,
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
    fn begin(&mut self, offer: &Offer) -> Result<(), Reason> {
        if let Some(reason) = self.refuse {
            return Err(reason);
        }
        if offer.size > self.capacity {
            return Err(Reason::TooLarge);
        }
        self.began += 1;
        self.data.clear();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        assert_eq!(offset as usize, self.data.len(), "writes are in order");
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

fn run(addon: &mut Addon, target: &mut Memory, size: usize, chunk: u32) -> Pulled {
    pull(addon, target, &offer(size), &pace(chunk), &mut |_| {})
}

#[test]
fn a_full_pull_writes_the_whole_image() {
    let img = image(10_000);
    let mut addon = Addon::new(img.clone());
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, img.len(), 4096);

    assert_eq!(pulled, Pulled::Ended(Verdict::Written));
    assert_eq!(addon.outcome(), Verdict::Written);
    assert_eq!(target.data, img);
    assert_eq!((target.began, target.finished, target.aborted), (1, 1, 0));
    let spans: Vec<_> = addon.wants().iter().map(|w| (w.offset, w.length)).collect();
    assert_eq!(spans, [(0, 4096), (4096, 4096), (8192, 1808)]);
    // One request at a time: every Want waited for its Chunk.
    assert_eq!(addon.sent.len(), 4);
}

#[test]
fn the_chunk_length_is_capped() {
    let img = image(MAX_CHUNK as usize + 5);
    let mut addon = Addon::new(img.clone());
    let mut target = Memory::new(1 << 20);

    run(&mut addon, &mut target, img.len(), u32::MAX);

    let lengths: Vec<_> = addon.wants().iter().map(|w| w.length).collect();
    assert_eq!(lengths, [MAX_CHUNK, 5]);
    assert_eq!(target.data, img);
}

#[test]
fn a_chunk_for_another_id_is_refused() {
    let mut addon = Addon::new(image(100)).responding(|w, img| {
        vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
            kind: w.kind,
            id: w.id + 1,
            offset: w.offset,
            data: &img[..w.length as usize],
        })))]
    });
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::WrongId)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::WrongId));
    assert_eq!((target.aborted, target.finished), (1, 0));
}

#[test]
fn a_chunk_of_another_kind_is_refused() {
    let mut addon = Addon::new(image(100)).responding(|w, img| {
        vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
            kind: Kind::Fonts,
            id: w.id,
            offset: w.offset,
            data: &img[..w.length as usize],
        })))]
    });
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::WrongId)));
}

#[test]
fn a_chunk_at_the_wrong_offset_is_refused() {
    let mut addon = Addon::new(image(100)).responding(|w, img| {
        vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
            kind: w.kind,
            id: w.id,
            offset: w.offset + 1,
            data: &img[1..=w.length as usize],
        })))]
    });
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadOffset)));
    assert!(target.data.is_empty());
}

#[test]
fn a_chunk_of_the_wrong_size_is_refused() {
    for delta in [-1_i64, 1] {
        let mut addon = Addon::new(image(200)).responding(move |w, img| {
            let len = (i64::from(w.length) + delta) as usize;
            vec![Step::Frame(encode(&ToDevice::Chunk(Chunk {
                kind: w.kind,
                id: w.id,
                offset: w.offset,
                data: &img[..len],
            })))]
        });
        let mut target = Memory::new(1 << 20);

        let pulled = run(&mut addon, &mut target, 200, 50);

        assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::BadOffset)));
        assert_eq!(target.finished, 0);
    }
}

#[test]
fn an_offer_over_the_limit_is_refused_before_a_want() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(99);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Refused(Reason::TooLarge)));
    assert!(addon.wants().is_empty());
    assert_eq!(addon.outcome(), Verdict::Refused(Reason::TooLarge));
    assert_eq!((target.began, target.aborted), (0, 0));
}

#[test]
fn a_target_that_will_not_begin_is_refused_with_its_reason() {
    for reason in [Reason::Pending, Reason::NotWanted] {
        let mut addon = Addon::new(image(100));
        let mut target = Memory::new(1 << 20);
        target.refuse = Some(reason);

        let pulled = run(&mut addon, &mut target, 100, 50);

        assert_eq!(pulled, Pulled::Ended(Verdict::Refused(reason)));
        assert!(addon.wants().is_empty());
    }
}

#[test]
fn an_offer_of_no_bytes_is_not_wanted() {
    let mut addon = Addon::new(Vec::new());
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 0, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Refused(Reason::NotWanted)));
    assert_eq!(target.began, 0);
}

#[test]
fn a_first_chunk_of_another_project_is_refused() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.reject_first = true;

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::WrongProject)));
    assert_eq!(addon.wants().len(), 1);
}

#[test]
fn a_write_error_is_a_flash_failure() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.fail_write_at = Some(50);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::Flash)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Flash));
    assert_eq!((target.aborted, target.finished), (1, 0));
}

#[test]
fn a_finish_that_does_not_verify_fails() {
    let mut addon = Addon::new(image(100));
    let mut target = Memory::new(1 << 20);
    target.fail_finish = true;

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Ended(Verdict::Failed(Reason::Verify)));
    assert_eq!(addon.outcome(), Verdict::Failed(Reason::Verify));
}

#[test]
fn a_failure_midway_restarts_from_zero() {
    let img = image(300);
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
    let first = run(&mut addon, &mut target, 300, 100);
    assert_eq!(first, Pulled::Lost);
    assert_eq!((target.aborted, target.finished), (1, 0));
    assert!(target.data.is_empty(), "nothing of the half image is kept");

    // The next offer, on a fresh connection, starts at zero and fills the target.
    let mut addon = Addon::new(img.clone());
    let second = run(&mut addon, &mut target, 300, 100);
    assert_eq!(second, Pulled::Ended(Verdict::Written));
    assert_eq!(addon.wants()[0].offset, 0);
    assert_eq!(target.data, img);
    assert_eq!(target.began, 2);
}

#[test]
fn a_failed_pull_does_not_resume() {
    let img = image(300);
    let mut target = Memory::new(1 << 20);
    target.fail_write_at = Some(100);
    let mut addon = Addon::new(img.clone());
    run(&mut addon, &mut target, 300, 100);
    target.fail_write_at = None;

    let mut addon = Addon::new(img.clone());
    run(&mut addon, &mut target, 300, 100);

    assert_eq!(addon.wants()[0].offset, 0);
    assert_eq!(target.data, img);
}

#[test]
fn no_chunk_for_the_pace_ends_the_transfer() {
    let mut addon = Addon::new(image(200)).responding(|_, _| Vec::new());
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 200, 100);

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
        &pace(100),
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
    let img = image(200);
    let mut addon = Addon::new(img.clone()).responding(move |w, img| {
        let mut steps = vec![Step::Frame(extra.clone())];
        steps.extend(honest(w, img));
        steps
    });
    let mut target = Memory::new(1 << 20);
    let mut seen = Vec::new();

    let pulled = pull(&mut addon, &mut target, &offer(200), &pace(100), &mut |f| {
        seen.push(f.to_vec())
    });

    assert_eq!(pulled, Pulled::Ended(Verdict::Written));
    assert_eq!(seen, [beat.clone(), beat]);
    assert_eq!(target.data, img);
}

#[test]
fn a_link_lost_before_the_outcome_sends_none() {
    let mut addon = Addon::new(image(100)).responding(|_, _| vec![Step::Lost]);
    let mut target = Memory::new(1 << 20);

    let pulled = run(&mut addon, &mut target, 100, 50);

    assert_eq!(pulled, Pulled::Lost);
    assert!(
        addon
            .sent
            .iter()
            .all(|m| !matches!(m, FromDevice::Outcome(_)))
    );
}

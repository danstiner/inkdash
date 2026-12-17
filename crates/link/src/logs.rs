//! Sending the device's log lines to the add-on, a batch at a time.

use std::time::{Duration, Instant};

use protocol::{FromDevice, LOG_MAX, Log, Logged, encode_into};

/// A device's log lines, as the session sends them: a batch from the first line the add-on has
/// not acknowledged, and the add-on's acknowledgement. The lines stay in the source until they
/// are acknowledged.
///
/// Sending a batch must log nothing, or each batch would make the next.
pub trait Logs {
    /// Writes the records of the next batch to the start of `out` and says what they are, or
    /// returns `None` when no line is waiting or `out` has room for none.
    ///
    /// `store` is the id of the store the last batch acknowledged on this connection came from,
    /// `None` on a new connection, and `from` the number after that batch's last line. With no
    /// `store` the source starts from its first line not acknowledged. A batch is whole
    /// records of one boot, in order, and never longer than `out`.
    fn batch(&mut self, store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken>;

    /// The add-on has kept every line of `store` below `next`: the source may drop them.
    fn acknowledge(&mut self, store: u32, next: u32);
}

/// A batch the source wrote: the fields of a [`Log`] but the records, which are in the buffer
/// it wrote them to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub store: u32,
    pub boot: u32,
    /// The number of the first line.
    pub first: u32,
    /// How many lines were dropped before it.
    pub lost: u32,
    /// The number after the last line: what the add-on acknowledges, and the next batch starts
    /// from.
    pub next: u32,
    /// How many bytes of the buffer hold the records.
    pub len: usize,
}

/// When the session sends a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Whenever lines are waiting and no batch is in flight.
    Eager,
    /// Only on a pass that heard a frame of the add-on's, and within [`ALLOWANCE`] bytes in
    /// any 24 hours.
    Riding,
}

/// The most bytes of records sent in any 24 hours while [`Mode::Riding`].
pub const ALLOWANCE: usize = 64 * 1024;

/// The smallest budget that fits any record: a level, a length and 255 bytes of text. A
/// riding feed with less allowance than this left sends nothing.
const BUDGET_MIN: usize = 2 + 255;

/// What a session needs to send logs: the source, when to send, and the one batch in flight.
/// It lives across connections, so the day's allowance does. Its buffers are made once, and
/// it keeps no line beyond the batch it is sending.
pub struct Feed<L> {
    source: L,
    mode: Mode,
    allowance: Allowance,
    /// The records of a batch, then the frame that carries them.
    buf: Vec<u8>,
    /// The batch sent and not yet acknowledged.
    flight: Option<Flight>,
    /// The store and the number after the last batch acknowledged on this connection.
    seen: Option<(u32, u32)>,
    /// The source gave a batch the protocol cannot carry; nothing more is sent on this
    /// connection.
    broken: bool,
    /// The error for a broken source has been logged on this connection.
    told: bool,
}

impl<L: Logs> Feed<L> {
    pub fn new(source: L, mode: Mode) -> Self {
        Feed {
            source,
            mode,
            allowance: Allowance::default(),
            buf: vec![0; 2 * LOG_MAX + FRAME_EXTRA],
            flight: None,
            seen: None,
            broken: false,
            told: false,
        }
    }

    /// A new connection: the source starts again from its first line not acknowledged.
    pub fn begin(&mut self) {
        self.flight = None;
        self.seen = None;
        self.broken = false;
        self.told = false;
    }

    /// The add-on's acknowledgement. It counts when it is for the store of the batch in flight
    /// and reaches the end of that batch: the add-on answers with the lines it holds, which can
    /// be past the batch after a resend. Any other is for lines the source no longer holds or
    /// never sent.
    pub fn logged(&mut self, logged: Logged) {
        let Some(flight) = self.flight else { return };
        if flight.store != logged.store || logged.next < flight.next {
            return;
        }
        self.source.acknowledge(logged.store, logged.next);
        self.seen = Some((logged.store, logged.next));
        self.flight = None;
    }

    /// The frame to send on this pass, if one is due. `heard` is whether the pass read a frame
    /// of the add-on's. Nothing is allocated: the frame is in the feed's buffer until the next
    /// call.
    pub fn next(&mut self, heard: bool, now: Instant) -> Option<&[u8]> {
        if self.flight.is_some() || self.broken || self.buf.is_empty() {
            return None;
        }
        let budget = match self.mode {
            Mode::Eager => LOG_MAX,
            Mode::Riding if heard => LOG_MAX.min(self.allowance.left(now)),
            Mode::Riding => return None,
        };
        if budget < BUDGET_MIN {
            return None;
        }
        let (records, frame) = self.buf.split_at_mut(LOG_MAX);
        let (store, from) = match self.seen {
            Some((store, next)) => (Some(store), next),
            None => (None, 0),
        };
        let taken = self.source.batch(store, from, &mut records[..budget])?;
        let len = taken.len;
        let lines = records.get(..len).filter(|_| len <= budget);
        let encoded = lines.and_then(|lines| {
            let log = Log {
                store: taken.store,
                boot: taken.boot,
                first: taken.first,
                lost: taken.lost,
                lines,
            };
            let encoded = encode_into(&FromDevice::Log(log), frame).ok()?;
            // The add-on acknowledges the first line's number and the lines carried.
            let count = u32::try_from(log.records().count()).ok()?;
            (taken.first.checked_add(count) == Some(taken.next)).then_some(encoded)
        });
        let Some(encoded) = encoded else {
            self.broken = true;
            if !self.told {
                self.told = true;
                log::error!("link: the log source gave a batch the protocol cannot carry");
            }
            return None;
        };
        if self.mode == Mode::Riding {
            self.allowance.spend(now, len);
        }
        self.flight = Some(Flight {
            store: taken.store,
            next: taken.next,
        });
        Some(&frame[..encoded])
    }
}

/// The room a frame needs beyond its records: its envelope and the four numbers.
const FRAME_EXTRA: usize = 64;

impl Feed<NoLogs> {
    /// A feed with no source: it sends nothing and holds no buffer.
    pub fn off() -> Self {
        Feed {
            source: NoLogs,
            mode: Mode::Eager,
            allowance: Allowance::default(),
            buf: Vec::new(),
            flight: None,
            seen: None,
            broken: false,
            told: false,
        }
    }
}

/// A device that keeps no log for the add-on.
pub struct NoLogs;

impl Logs for NoLogs {
    fn batch(&mut self, _: Option<u32>, _: u32, _: &mut [u8]) -> Option<Taken> {
        None
    }

    fn acknowledge(&mut self, _: u32, _: u32) {}
}

/// The batch sent and waiting for its acknowledgement.
#[derive(Clone, Copy)]
struct Flight {
    store: u32,
    next: u32,
}

/// What was sent in the last day, by the hour it was sent in, so no timer runs and no more than
/// [`ALLOWANCE`] bytes go in any 24 hours. A send counts until the end of the day after the
/// hour it was made in, so the count is never under what the last 24 hours held. It is full
/// when made, so a restart gives the whole allowance.
struct Allowance {
    /// The first time it was asked, which its hours count from.
    origin: Option<Instant>,
    /// The hour each slot counts, and the bytes sent in it, by hour modulo the slot count.
    hours: [u64; SLOTS],
    bytes: [usize; SLOTS],
}

/// The hours a send counts for: the one it was made in and the 24 after.
const SLOTS: usize = 25;
const HOUR: Duration = Duration::from_secs(3600);

impl Default for Allowance {
    fn default() -> Self {
        Allowance {
            origin: None,
            hours: [0; SLOTS],
            bytes: [0; SLOTS],
        }
    }
}

impl Allowance {
    /// How many bytes may still be sent at `now`.
    fn left(&mut self, now: Instant) -> usize {
        let hour = self.hour(now);
        let spent: usize = (0..SLOTS)
            .filter(|&i| hour < self.hours[i] + SLOTS as u64)
            .map(|i| self.bytes[i])
            .sum();
        ALLOWANCE.saturating_sub(spent)
    }

    fn spend(&mut self, now: Instant, bytes: usize) {
        let hour = self.hour(now);
        let slot = (hour % SLOTS as u64) as usize;
        if self.hours[slot] != hour {
            self.hours[slot] = hour;
            self.bytes[slot] = 0;
        }
        self.bytes[slot] += bytes;
    }

    fn hour(&mut self, now: Instant) -> u64 {
        let origin = *self.origin.get_or_insert(now);
        now.saturating_duration_since(origin).as_secs() / HOUR.as_secs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of `text`'s length each, numbered from 0, in one boot of one store.
    struct Lines {
        store: u32,
        acked: u32,
        total: u32,
        text: usize,
    }

    impl Lines {
        fn new(total: u32, text: usize) -> Self {
            Lines {
                store: 7,
                acked: 0,
                total,
                text,
            }
        }
    }

    impl Logs for Lines {
        fn batch(&mut self, store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
            let from = if store == Some(self.store) {
                from.max(self.acked)
            } else {
                self.acked
            };
            let each = 2 + self.text;
            let n = (out.len() / each).min((self.total - from) as usize);
            if n == 0 {
                return None;
            }
            for i in 0..n {
                out[i * each] = 3;
                out[i * each + 1] = self.text as u8;
                out[i * each + 2..(i + 1) * each].fill(b'x');
            }
            Some(Taken {
                store: self.store,
                boot: 1,
                first: from,
                lost: 0,
                next: from + n as u32,
                len: n * each,
            })
        }

        fn acknowledge(&mut self, store: u32, next: u32) {
            assert_eq!(store, self.store);
            self.acked = self.acked.max(next);
        }
    }

    /// The `next` of the batch a frame carries.
    fn next_of(frame: &[u8]) -> u32 {
        let protocol::Read::Message(FromDevice::Log(log)) =
            protocol::decode::<FromDevice>(frame).unwrap()
        else {
            panic!("not a log");
        };
        log.first + log.records().count() as u32
    }

    fn ack(feed: &mut Feed<Lines>, next: u32) {
        feed.logged(Logged { store: 7, next });
    }

    #[test]
    fn eager_sends_the_next_batch_after_each_acknowledgement_and_not_before() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(2000, 78), Mode::Eager);
        let first = next_of(feed.next(false, t).unwrap());
        assert_eq!(first, 50);
        assert!(feed.next(false, t).is_none(), "one batch in flight");
        ack(&mut feed, first);
        assert_eq!(feed.source.acked, 50);
        assert_eq!(next_of(feed.next(false, t).unwrap()), 100);
    }

    #[test]
    fn an_acknowledgement_that_is_not_for_the_batch_in_flight_changes_nothing() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(2000, 78), Mode::Eager);
        ack(&mut feed, 50);
        assert_eq!(feed.source.acked, 0, "nothing in flight");
        feed.next(false, t).unwrap();
        feed.logged(Logged { store: 8, next: 50 });
        ack(&mut feed, 49);
        assert_eq!(feed.source.acked, 0);
        assert!(feed.next(false, t).is_none());
        ack(&mut feed, 50);
        assert_eq!(feed.source.acked, 50);
    }

    #[test]
    fn a_new_connection_sends_again_from_the_first_line_not_acknowledged() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(2000, 78), Mode::Eager);
        let first = next_of(feed.next(false, t).unwrap());
        ack(&mut feed, first);
        feed.next(false, t).unwrap();
        feed.begin();
        let again = feed.next(false, t).unwrap();
        assert_eq!(next_of(again), 100, "the second batch, whole again");
    }

    #[test]
    fn a_source_with_nothing_sends_nothing() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(0, 10), Mode::Eager);
        assert!(feed.next(true, t).is_none());
        assert!(Feed::off().next(true, t).is_none());
    }

    #[test]
    fn riding_sends_only_after_a_heard_frame() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(2000, 78), Mode::Riding);
        assert!(feed.next(false, t).is_none());
        assert!(feed.next(true, t).is_some());
        ack(&mut feed, 50);
        assert!(feed.next(false, t).is_none());
        assert!(feed.next(true, t).is_some());
    }

    /// Sends as much as riding allows at `t`, a contact with every acknowledgement heard.
    fn contact(feed: &mut Feed<Lines>, t: Instant) -> usize {
        let mut sent = 0;
        while let Some(frame) = feed.next(true, t) {
            let next = next_of(frame);
            sent += frame.len();
            ack(feed, next);
        }
        sent
    }

    #[test]
    fn riding_stays_within_the_allowance_in_any_day() {
        let start = Instant::now();
        // More lines than a week of allowance, so the source never runs dry.
        let mut feed = Feed::new(Lines::new(u32::MAX / 2, 78), Mode::Riding);
        let mut sends = Vec::new();
        for minute in 0..(3 * 24 * 60) {
            let t = start + Duration::from_secs(minute * 60);
            let before = feed.source.acked;
            contact(&mut feed, t);
            if feed.source.acked > before {
                sends.push((t, (feed.source.acked - before) as usize * 80));
            }
        }
        assert!(
            sends[0].1 >= ALLOWANCE - 4000,
            "the first contact has it all"
        );
        for (at, _) in &sends {
            let day: usize = sends
                .iter()
                .filter(|(t, _)| *t <= *at && at.duration_since(*t) < Duration::from_secs(86_400))
                .map(|(_, bytes)| bytes)
                .sum();
            assert!(day <= ALLOWANCE, "{day} bytes in the day to {at:?}");
        }
        let days = sends.last().unwrap().0.duration_since(start).as_secs() / 86_400;
        assert!(days >= 2, "it went on sending");
        assert!(sends.len() > 2, "{sends:?}");
    }

    #[test]
    fn a_spent_allowance_comes_back_a_day_later() {
        let start = Instant::now();
        let mut feed = Feed::new(Lines::new(u32::MAX / 2, 78), Mode::Riding);
        assert!(contact(&mut feed, start) > ALLOWANCE - 4000);
        assert_eq!(contact(&mut feed, start + Duration::from_secs(3600)), 0);
        assert_eq!(
            contact(&mut feed, start + Duration::from_secs(23 * 3600)),
            0
        );
        assert!(contact(&mut feed, start + Duration::from_secs(25 * 3600)) > 0);
    }

    #[test]
    fn a_batch_the_protocol_cannot_carry_stops_sending_until_a_new_connection() {
        struct Bad;
        impl Logs for Bad {
            fn batch(&mut self, _: Option<u32>, _: u32, _: &mut [u8]) -> Option<Taken> {
                // Not a whole record.
                Some(Taken {
                    store: 1,
                    boot: 1,
                    first: 0,
                    lost: 0,
                    next: 1,
                    len: 1,
                })
            }
            fn acknowledge(&mut self, _: u32, _: u32) {}
        }
        let t = Instant::now();
        let mut feed = Feed::new(Bad, Mode::Eager);
        assert!(feed.next(true, t).is_none());
        assert!(feed.broken);
        feed.begin();
        assert!(!feed.broken);
    }

    #[test]
    fn a_batch_whose_next_is_not_first_plus_its_records_is_broken() {
        struct Miscounted;
        impl Logs for Miscounted {
            fn batch(&mut self, _: Option<u32>, _: u32, out: &mut [u8]) -> Option<Taken> {
                out[..5].copy_from_slice(&[3, 3, b'a', b'b', b'c']);
                Some(Taken {
                    store: 1,
                    boot: 1,
                    first: 4,
                    lost: 0,
                    // One record: the next number is 5.
                    next: 6,
                    len: 5,
                })
            }
            fn acknowledge(&mut self, _: u32, _: u32) {}
        }
        let t = Instant::now();
        let mut feed = Feed::new(Miscounted, Mode::Eager);
        assert!(feed.next(true, t).is_none());
        assert!(feed.broken);
        assert!(feed.flight.is_none());
    }

    #[test]
    fn a_broken_source_is_reported_once_on_each_connection() {
        struct Bad;
        impl Logs for Bad {
            fn batch(&mut self, _: Option<u32>, _: u32, _: &mut [u8]) -> Option<Taken> {
                Some(Taken {
                    store: 1,
                    boot: 1,
                    first: 0,
                    lost: 0,
                    next: 1,
                    len: 1,
                })
            }
            fn acknowledge(&mut self, _: u32, _: u32) {}
        }
        let t = Instant::now();
        let mut feed = Feed::new(Bad, Mode::Eager);
        feed.next(true, t);
        feed.next(true, t);
        assert!(feed.told);
        feed.begin();
        assert!(!feed.told);
        feed.next(true, t);
        assert!(feed.told);
    }

    #[test]
    fn an_acknowledgement_past_the_batch_clears_it_and_sending_goes_on_from_there() {
        let t = Instant::now();
        let mut feed = Feed::new(Lines::new(2000, 78), Mode::Eager);
        assert_eq!(next_of(feed.next(false, t).unwrap()), 50);
        ack(&mut feed, 60);
        assert_eq!(feed.source.acked, 60);
        assert_eq!(next_of(feed.next(false, t).unwrap()), 110);
    }
}

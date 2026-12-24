//! When to read the sensor: a state machine the I/O loop steps between touch reads. Each step
//! makes at most one I2C transaction and never waits, so a touch read is delayed by at most
//! one sensor transaction, and not by the measurement.

use core::time::Duration;

use embedded_hal::i2c::I2c;

use crate::{Error, MEASURE_MS, finish, start};

/// Time between readings, and the wait after a failed one.
pub const EVERY: Duration = Duration::from_secs(60);

/// Where the sensor is: waiting for its time, waiting out a failure until a time, or measuring
/// since a time. Times are since any fixed start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    Idle(Duration),
    /// After a failure: an ask does not cut this wait short.
    Backoff(Duration),
    Measuring(Duration),
}

/// What a step did.
#[derive(Debug, PartialEq)]
pub enum Step<E> {
    Waiting,
    Started,
    Reading(f32),
    /// A transaction failed; the sensor waits `EVERY` for its next turn.
    Failed(Error<E>),
}

impl Schedule {
    /// A sensor that is read at `now`.
    pub fn new(now: Duration) -> Self {
        Schedule::Idle(now)
    }

    /// When the sensor next needs the bus.
    pub fn deadline(self) -> Duration {
        match self {
            Schedule::Idle(at) | Schedule::Backoff(at) => at,
            Schedule::Measuring(since) => since + Duration::from_millis(MEASURE_MS.into()),
        }
    }

    /// Moves on when the sensor's time has come, or at once when `asked` for a reading, except
    /// in a backoff: the reading then starts when the backoff ends, ask or not.
    pub fn step<B: I2c>(self, bus: &mut B, now: Duration, asked: bool) -> (Self, Step<B::Error>) {
        match self {
            Schedule::Idle(at) if asked || now >= at => match start(bus) {
                Ok(()) => (Schedule::Measuring(now), Step::Started),
                Err(e) => (Schedule::Backoff(now + EVERY), Step::Failed(e)),
            },
            Schedule::Backoff(at) if now >= at => match start(bus) {
                Ok(()) => (Schedule::Measuring(now), Step::Started),
                Err(e) => (Schedule::Backoff(now + EVERY), Step::Failed(e)),
            },
            Schedule::Measuring(_) if now >= self.deadline() => match finish(bus) {
                Ok(c) => (Schedule::Idle(now + EVERY), Step::Reading(c)),
                Err(e) => (Schedule::Backoff(now + EVERY), Step::Failed(e)),
            },
            _ => (self, Step::Waiting),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{crc8, tests::Nack};
    use embedded_hal::i2c::{ErrorType, Operation};

    /// Counts transactions; fails them while `broken`.
    struct Bus {
        transactions: usize,
        broken: bool,
    }

    impl ErrorType for Bus {
        type Error = Nack;
    }

    impl I2c for Bus {
        fn transaction(&mut self, _: u8, operations: &mut [Operation<'_>]) -> Result<(), Nack> {
            self.transactions += 1;
            if self.broken {
                return Err(Nack);
            }
            for operation in operations {
                if let Operation::Read(buf) = operation {
                    let (a, b) = (0x6666u16.to_be_bytes(), 0u16.to_be_bytes());
                    buf.copy_from_slice(&[a[0], a[1], crc8(&a), b[0], b[1], crc8(&b)]);
                }
            }
            Ok(())
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Steps once and returns what the step did and the transactions it made.
    fn step(
        s: Schedule,
        bus: &mut Bus,
        now: Duration,
        asked: bool,
    ) -> (Schedule, Step<Nack>, usize) {
        let before = bus.transactions;
        let (next, did) = s.step(bus, now, asked);
        (next, did, bus.transactions - before)
    }

    #[test]
    fn a_reading_is_one_transaction_a_step_and_an_ask_starts_one_early() {
        let mut bus = Bus {
            transactions: 0,
            broken: false,
        };
        let s = Schedule::new(ms(0));
        let (s, did, n) = step(s, &mut bus, ms(0), false);
        assert_eq!((did, n), (Step::Started, 1));
        assert_eq!(s, Schedule::Measuring(ms(0)));
        // Until the measurement time is up, a step touches nothing.
        let (s, did, n) = step(s, &mut bus, ms(MEASURE_MS as u64 - 1), false);
        assert_eq!((did, n), (Step::Waiting, 0));
        let (s, did, n) = step(s, &mut bus, ms(MEASURE_MS.into()), false);
        assert!(matches!(did, Step::Reading(c) if (c - 25.0).abs() < 0.01));
        assert_eq!(n, 1);
        assert_eq!(s, Schedule::Idle(ms(10) + EVERY));
        let (s, did, n) = step(s, &mut bus, ms(5_000), false);
        assert_eq!((did, n), (Step::Waiting, 0));
        // An ask starts the next reading before its time, in one transaction.
        let (s, did, n) = step(s, &mut bus, ms(5_000), true);
        assert_eq!((did, n), (Step::Started, 1));
        assert_eq!(s, Schedule::Measuring(ms(5_000)));
    }

    #[test]
    fn a_step_never_makes_two_transactions() {
        // Whatever the state, the time or the ask.
        let states = [
            Schedule::Idle(ms(100)),
            Schedule::Backoff(ms(100)),
            Schedule::Measuring(ms(100)),
        ];
        for broken in [false, true] {
            for s in states {
                for now in [0, 99, 100, 109, 110, 100_000] {
                    for asked in [false, true] {
                        let mut bus = Bus {
                            transactions: 0,
                            broken,
                        };
                        let (_, _, n) = step(s, &mut bus, ms(now), asked);
                        assert!(n <= 1, "{s:?} at {now} ms");
                    }
                }
            }
        }
    }

    #[test]
    fn a_failure_leaves_the_sensor_until_its_next_turn() {
        let mut bus = Bus {
            transactions: 0,
            broken: true,
        };
        let (s, did, n) = step(Schedule::new(ms(0)), &mut bus, ms(0), false);
        assert!(matches!(did, Step::Failed(_)));
        assert_eq!((s, n), (Schedule::Backoff(EVERY), 1));
        let (s, did, _) = step(Schedule::Measuring(ms(0)), &mut bus, ms(10), false);
        assert!(matches!(did, Step::Failed(_)));
        assert_eq!(s, Schedule::Backoff(ms(10) + EVERY));
    }

    #[test]
    fn an_ask_during_a_backoff_waits_for_its_end_and_then_starts_a_reading() {
        let mut bus = Bus {
            transactions: 0,
            broken: true,
        };
        let (s, _, _) = step(Schedule::new(ms(0)), &mut bus, ms(0), false);
        bus.broken = false;
        // Asked at any time before the end: no transaction, same deadline.
        for now in [1, 30_000, EVERY.as_millis() as u64 - 1] {
            let (next, did, n) = step(s, &mut bus, ms(now), true);
            assert_eq!((next, did, n), (s, Step::Waiting, 0), "at {now} ms");
        }
        // At the end the reading starts, asked or not, in one transaction.
        for asked in [false, true] {
            let (next, did, n) = step(s, &mut bus, EVERY, asked);
            assert_eq!((did, n), (Step::Started, 1));
            assert_eq!(next, Schedule::Measuring(EVERY));
        }
    }

    #[test]
    fn a_failed_start_after_a_backoff_begins_another() {
        let mut bus = Bus {
            transactions: 0,
            broken: true,
        };
        let (s, did, n) = step(Schedule::Backoff(EVERY), &mut bus, EVERY, false);
        assert!(matches!(did, Step::Failed(_)));
        assert_eq!((s, n), (Schedule::Backoff(EVERY + EVERY), 1));
    }
}

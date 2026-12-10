//! When to read the sensor: a state machine the I/O loop steps between touch reads. Each step
//! makes at most one I2C transaction and never waits, so a touch read is delayed by at most
//! one sensor transaction, and not by the measurement.

use core::time::Duration;

use embedded_hal::i2c::I2c;

use crate::{Error, MEASURE_MS, finish, start};

/// Time between readings.
pub const EVERY: Duration = Duration::from_secs(60);
/// A reading that failed is tried again after this.
pub const RETRY_AFTER: Duration = Duration::from_millis(50);
/// Retries before the sensor is left until its next turn.
pub const RETRIES: u8 = 2;

/// Where the sensor is: waiting for its time (and whether its last reading failed), about to
/// start, or measuring. The `u8` counts the retries made. Times are since any fixed start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    Idle(Duration, bool),
    Start(Duration, u8),
    Measuring(Duration, u8),
}

/// What a step did.
#[derive(Debug, PartialEq)]
pub enum Step<E> {
    Waiting,
    Started,
    Reading(f32),
    /// The transaction failed and will be tried again; the count is the retries made.
    Retry(u8, Error<E>),
    /// The transaction failed with no retries left.
    GaveUp(Error<E>),
}

impl Schedule {
    /// A sensor that is read at `now`.
    pub fn new(now: Duration) -> Self {
        Schedule::Start(now, 0)
    }

    /// When the sensor next needs the bus.
    pub fn deadline(self) -> Duration {
        match self {
            Schedule::Idle(at, _) | Schedule::Start(at, _) => at,
            Schedule::Measuring(since, _) => since + Duration::from_millis(MEASURE_MS.into()),
        }
    }

    /// Moves on when the sensor's time has come, with `asked` for a reading now (not given to
    /// a sensor that has just failed).
    pub fn step<B: I2c>(self, bus: &mut B, now: Duration, asked: bool) -> (Self, Step<B::Error>) {
        let me = match self {
            Schedule::Idle(at, failed) if (asked && !failed) || now >= at => {
                Schedule::Start(now, 0)
            }
            other => other,
        };
        if now < me.deadline() {
            return (me, Step::Waiting);
        }
        let failed = |tries: u8, e: Error<B::Error>| {
            if tries < RETRIES {
                (
                    Schedule::Start(now + RETRY_AFTER, tries + 1),
                    Step::Retry(tries + 1, e),
                )
            } else {
                (Schedule::Idle(now + EVERY, true), Step::GaveUp(e))
            }
        };
        match me {
            Schedule::Idle(..) => (me, Step::Waiting),
            Schedule::Start(_, tries) => match start(bus) {
                Ok(()) => (Schedule::Measuring(now, tries), Step::Started),
                Err(e) => failed(tries, e),
            },
            Schedule::Measuring(_, tries) => match finish(bus) {
                Ok(c) => (Schedule::Idle(now + EVERY, false), Step::Reading(c)),
                Err(e) => failed(tries, e),
            },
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
    fn a_reading_is_one_transaction_a_step() {
        let mut bus = Bus {
            transactions: 0,
            broken: false,
        };
        let s = Schedule::new(ms(0));
        let (s, did, n) = step(s, &mut bus, ms(0), false);
        assert_eq!((did, n), (Step::Started, 1));
        assert_eq!(s, Schedule::Measuring(ms(0), 0));
        // Until the measurement time is up, a step touches nothing.
        let (s, did, n) = step(s, &mut bus, ms(MEASURE_MS as u64 - 1), false);
        assert_eq!((did, n), (Step::Waiting, 0));
        let (s, did, n) = step(s, &mut bus, ms(MEASURE_MS.into()), false);
        assert!(matches!(did, Step::Reading(c) if (c - 25.0).abs() < 0.01));
        assert_eq!(n, 1);
        assert_eq!(s, Schedule::Idle(ms(10) + EVERY, false));
        let (_, did, n) = step(s, &mut bus, ms(5_000), false);
        assert_eq!((did, n), (Step::Waiting, 0));
    }

    #[test]
    fn a_step_never_makes_two_transactions() {
        // Whatever the state, the time or the ask.
        let states = [
            Schedule::Idle(ms(100), false),
            Schedule::Idle(ms(100), true),
            Schedule::Start(ms(100), 0),
            Schedule::Measuring(ms(100), 1),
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
    fn an_ask_reads_now_unless_the_last_reading_failed() {
        let mut bus = Bus {
            transactions: 0,
            broken: false,
        };
        let (s, did, _) = step(Schedule::Idle(ms(60_000), false), &mut bus, ms(1), true);
        assert_eq!(did, Step::Started);
        assert_eq!(s, Schedule::Measuring(ms(1), 0));
        let failed = Schedule::Idle(ms(60_000), true);
        let (s, did, n) = step(failed, &mut bus, ms(1), true);
        assert_eq!((s, did, n), (failed, Step::Waiting, 0));
    }

    #[test]
    fn a_failure_is_retried_twice_then_left_until_its_turn() {
        let mut bus = Bus {
            transactions: 0,
            broken: true,
        };
        let (s, did, _) = step(Schedule::new(ms(0)), &mut bus, ms(0), false);
        assert!(matches!(did, Step::Retry(1, _)));
        assert_eq!(s, Schedule::Start(RETRY_AFTER, 1));
        let (s, did, _) = step(s, &mut bus, RETRY_AFTER, false);
        assert!(matches!(did, Step::Retry(2, _)));
        let (s, did, _) = step(s, &mut bus, RETRY_AFTER * 2, false);
        assert!(matches!(did, Step::GaveUp(_)));
        assert_eq!(s, Schedule::Idle(RETRY_AFTER * 2 + EVERY, true));
    }
}

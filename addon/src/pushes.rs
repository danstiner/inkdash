//! Which changes of the weather go to the device, and when.
//!
//! Each state sent redraws the panel, so a changed forecast goes at most every three hours and
//! a changed whole degree at most hourly. The rule is pure: times are whole seconds since the
//! epoch, and a reading's `observed` is Home Assistant's number, so sums with it saturate.

use std::time::Duration;

use protocol::weather::{CURRENT_MAX_AGE_S, Forecast};

/// Changed days: at most 8 in any 24 hours.
pub const DAYS_EVERY_S: i64 = 3 * 3600;
/// A changed whole degree.
pub const DEGREE_EVERY_S: i64 = 3600;
/// A newer reading goes once the sent one is this old, half an hour before the device stops
/// showing it, so the temperature does not become a dash while Home Assistant has a fresh one.
pub const REFRESH_AFTER_S: i64 = CURRENT_MAX_AGE_S - 30 * 60;

/// What the last state carried of the weather, and when each part last went for a change.
#[derive(Default)]
pub struct Sent {
    weather: Option<Forecast>,
    days_at: Option<i64>,
    degree_at: Option<i64>,
}

/// What of an offered forecast goes now.
#[derive(Debug, PartialEq)]
pub struct Offer {
    /// The forecast for the state to send now; none when nothing goes.
    pub send: Option<Forecast>,
    /// Whether the days, and the temperature's degree, went changed: for the log.
    pub days: bool,
    pub degree: bool,
    /// How long until something held back may go; none when nothing is held.
    pub again: Option<Duration>,
}

impl Sent {
    /// A state shaped whole, for the clock, carried `weather` at `now`. It skips the waits but
    /// still counts as when a part last went; with no weather the times stand.
    pub fn whole(&mut self, weather: Option<Forecast>, now: i64) {
        if let Some(new) = weather {
            let old = self.weather;
            if old.is_none_or(|o| days_differ(&new, &o)) {
                self.days_at = Some(now);
            }
            if old.is_none_or(|o| degree_differs(&new, &o)) {
                self.degree_at = Some(now);
            }
        }
        self.weather = weather;
    }

    /// What of `new` goes at `now`, and when to offer again.
    pub fn offer(&mut self, new: Forecast, now: i64) -> Offer {
        // The panel has no weather, so nothing is held in its place.
        let Some(old) = self.weather else {
            self.whole(Some(new), now);
            return Offer {
                send: Some(new),
                days: true,
                degree: new.current.is_some(),
                again: None,
            };
        };
        let days_differ = days_differ(&new, &old);
        let degree_differs = degree_differs(&new, &old);
        let days_wait = remaining(self.days_at, now, DAYS_EVERY_S).filter(|_| days_differ);
        // A changed degree never waits past the sent reading's refresh age.
        let old_age = old
            .current
            .map(|r| remaining(Some(r.observed.0), now, REFRESH_AFTER_S));
        let degree_wait = remaining(self.degree_at, now, DEGREE_EVERY_S)
            .filter(|_| degree_differs)
            .and_then(|hourly| match old_age {
                Some(None) => None,
                Some(Some(age)) => Some(hourly.min(age)),
                None => Some(hourly),
            });
        let days = days_differ && days_wait.is_none();
        let degree = degree_differs && degree_wait.is_none();
        // The same degree under a newer stamp, once the sent reading is old.
        let stamp = !degree_differs && new.current != old.current;
        let stamp_wait = old
            .current
            .filter(|_| stamp)
            .and_then(|r| remaining(Some(r.observed.0), now, REFRESH_AFTER_S));
        let refresh = stamp && stamp_wait.is_none();

        let again = [
            days_wait,
            degree_wait,
            // A newer stamp rides along with any send.
            stamp_wait.filter(|_| !days),
        ]
        .into_iter()
        .flatten()
        .min()
        .and_then(|s| u64::try_from(s).ok())
        .map(Duration::from_secs);

        if !(days || degree || refresh) {
            return Offer {
                send: None,
                days,
                degree,
                again,
            };
        }
        let dated = if days { &new } else { &old };
        let sent = Forecast {
            date: dated.date,
            days: dated.days,
            current: if degree_differs && !degree {
                old.current
            } else {
                new.current
            },
        };
        if days {
            self.days_at = Some(now);
        }
        if degree {
            self.degree_at = Some(now);
        }
        self.weather = Some(sent);
        Offer {
            send: Some(sent),
            days,
            degree,
            again,
        }
    }
}

fn days_differ(a: &Forecast, b: &Forecast) -> bool {
    (a.date, a.days) != (b.date, b.days)
}

/// A reading that goes or comes back counts.
fn degree_differs(a: &Forecast, b: &Forecast) -> bool {
    a.current.map(|r| r.degrees) != b.current.map(|r| r.degrees)
}

/// Seconds left of `every` since `at`; none when it has passed or `at` is not known. A clock
/// that stepped back counts as no time having passed.
fn remaining(at: Option<i64>, now: i64, every: i64) -> Option<i64> {
    let since = now.saturating_sub(at?).max(0);
    (since < every).then(|| every - since)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::weather::{Date, Day, Reading, UtcSeconds};

    const T0: i64 = 1_800_000_000;
    const MIN: i64 = 60;

    /// A forecast whose days are told apart by `tag`, with a reading unless `degrees` is none.
    fn forecast(tag: i16, degrees: Option<i16>, observed: i64) -> Forecast {
        let mut days = [Day::EMPTY; 4];
        days[0].high = Some(tag);
        Forecast {
            date: Date(20_000),
            days,
            current: degrees.map(|degrees| Reading {
                degrees,
                observed: UtcSeconds(observed),
            }),
        }
    }

    fn secs(s: i64) -> Option<Duration> {
        Some(Duration::from_secs(s as u64))
    }

    /// A `Sent` after `forecast` first went at `T0`.
    fn sent(first: Forecast) -> Sent {
        let mut sent = Sent::default();
        assert_eq!(sent.offer(first, T0).send, Some(first));
        sent
    }

    #[test]
    fn the_first_forecast_goes_whole_and_at_once() {
        let f = forecast(1, Some(7), T0);
        let mut sent = Sent::default();
        let offer = sent.offer(f, T0);
        assert_eq!(
            offer,
            Offer {
                send: Some(f),
                days: true,
                degree: true,
                again: None
            }
        );
        let again = sent.offer(f, T0 + MIN);
        assert_eq!(
            again,
            Offer {
                send: None,
                days: false,
                degree: false,
                again: None
            }
        );
    }

    #[test]
    fn a_new_degree_waits_for_the_hour() {
        let mut sent = sent(forecast(1, Some(7), T0));
        let warmer = forecast(1, Some(8), T0 + 10 * MIN);
        let held = sent.offer(warmer, T0 + 10 * MIN);
        assert_eq!((held.send, held.again), (None, secs(50 * MIN)));
        let held = sent.offer(warmer, T0 + 3599);
        assert_eq!((held.send, held.again), (None, secs(1)));
        let went = sent.offer(warmer, T0 + 3600);
        assert_eq!(went.send, Some(warmer));
        assert!(went.degree && !went.days);
        assert_eq!(went.again, None);
    }

    #[test]
    fn a_reading_that_goes_or_returns_waits_for_the_hour_too() {
        let mut sent = sent(forecast(1, Some(7), T0));
        let gone = forecast(1, None, 0);
        assert_eq!(sent.offer(gone, T0 + MIN).send, None);
        let went = sent.offer(gone, T0 + 3600);
        assert_eq!(went.send, Some(gone));
        let back = forecast(1, Some(7), T0 + 3700);
        let held = sent.offer(back, T0 + 3700);
        assert_eq!((held.send, held.again), (None, secs(3600 - 100)));
        assert_eq!(sent.offer(back, T0 + 7200).send, Some(back));
    }

    #[test]
    fn the_same_degree_under_a_newer_stamp_goes_when_the_sent_reading_is_old() {
        let mut sent = sent(forecast(1, Some(7), T0));
        let newer = forecast(1, Some(7), T0 + 80 * MIN);
        let held = sent.offer(newer, T0 + 80 * MIN);
        assert_eq!((held.send, held.again), (None, secs(10 * MIN)));
        let went = sent.offer(newer, T0 + 90 * MIN);
        assert_eq!(went.send, Some(newer));
        assert!(!went.degree && !went.days);
        assert_eq!(went.again, None);
        // It set no time: a new degree is not held by it.
        let warmer = forecast(1, Some(8), T0 + 91 * MIN);
        assert_eq!(sent.offer(warmer, T0 + 91 * MIN).send, Some(warmer));
    }

    #[test]
    fn a_new_degree_does_not_wait_past_the_sent_readings_refresh_age() {
        // The first state went with a reading already 100 minutes old.
        let mut sent = sent(forecast(1, Some(7), T0 - 100 * MIN));
        let warmer = forecast(1, Some(8), T0 + 5 * MIN);
        let went = sent.offer(warmer, T0 + 5 * MIN);
        assert_eq!(went.send, Some(warmer));
        assert!(went.degree);
        // A reading 80 minutes old waits only the 10 minutes left of its age.
        let mut sent = self::sent(forecast(1, Some(7), T0 - 80 * MIN));
        let held = sent.offer(warmer, T0 + 5 * MIN);
        assert_eq!((held.send, held.again), (None, secs(5 * MIN)));
    }

    #[test]
    fn the_first_forecast_without_a_reading_does_not_claim_a_degree() {
        let offer = Sent::default().offer(forecast(1, None, 0), T0);
        assert!(offer.days && !offer.degree);
    }

    #[test]
    fn changed_days_wait_for_three_hours_while_a_degree_goes() {
        let mut sent = sent(forecast(1, Some(7), T0));
        let both = forecast(2, Some(8), T0 + 61 * MIN);
        // Inside the hour both wait; the degree's hour is nearer.
        let held = sent.offer(both, T0 + 30 * MIN);
        assert_eq!((held.send, held.again), (None, secs(30 * MIN)));
        // The degree goes with the old days.
        let went = sent.offer(both, T0 + 61 * MIN);
        assert_eq!(
            went.send,
            Some(Forecast {
                current: both.current,
                ..forecast(1, None, 0)
            })
        );
        assert!(went.degree && !went.days);
        assert_eq!(went.again, secs(119 * MIN));
        let late = sent.offer(both, T0 + 3 * 3600);
        assert_eq!(late.send, Some(both));
        assert!(late.days && !late.degree);
    }

    #[test]
    fn going_days_carry_a_newer_stamp_but_not_a_held_degree() {
        let mut sent = sent(forecast(1, Some(7), T0));
        let stamp = forecast(2, Some(7), T0 + 2 * 3600);
        let went = sent.offer(stamp, T0 + 3 * 3600);
        assert_eq!(went.send, Some(stamp));
        assert!(went.days && !went.degree);

        let mut sent = Sent::default();
        let fresh = forecast(1, Some(7), T0 + 3 * 3600 - 10 * MIN);
        sent.whole(Some(fresh), T0);
        sent.degree_at = Some(T0 + 3 * 3600 - 60);
        let both = forecast(2, Some(9), T0 + 3 * 3600);
        let went = sent.offer(both, T0 + 3 * 3600);
        assert_eq!(
            went.send,
            Some(Forecast {
                current: fresh.current,
                ..both
            })
        );
        assert_eq!(went.again, secs(59 * MIN));
    }

    #[test]
    fn a_day_of_changes_has_at_most_8_day_sends_and_24_degree_sends() {
        let mut sent = Sent::default();
        let mut days = 0;
        for i in 0..144 {
            let now = T0 + i * 10 * MIN;
            days += usize::from(sent.offer(forecast(i as i16, Some(7), now), now).days);
        }
        assert_eq!(days, 8);
        let mut sent = Sent::default();
        let mut degrees = 0;
        for i in 0..144 {
            let now = T0 + i * 10 * MIN;
            degrees += usize::from(sent.offer(forecast(1, Some(i as i16), now), now).degree);
        }
        assert_eq!(degrees, 24);
    }

    #[test]
    fn a_whole_state_counts_as_when_a_part_last_went() {
        let f = forecast(1, Some(7), T0);
        let mut sent = Sent::default();
        sent.whole(Some(f), T0);
        assert_eq!(sent.offer(f, T0 + MIN).send, None);

        let moved = forecast(2, Some(8), T0 + 2 * 3600);
        sent.whole(Some(moved), T0 + 2 * 3600);
        let again = forecast(3, Some(9), T0 + 2 * 3600 + 5 * MIN);
        let held = sent.offer(again, T0 + 2 * 3600 + 5 * MIN);
        assert_eq!((held.send, held.again), (None, secs(55 * MIN)));
        // The days wait the longer; the degree goes at its hour with the old days.
        let went = sent.offer(again, T0 + 3 * 3600 + 5 * MIN);
        assert!(went.degree && !went.days);

        // The same forecast whole moves no time.
        let at = sent.days_at;
        sent.whole(sent.weather, T0 + 5 * 3600);
        assert_eq!(sent.days_at, at);
    }

    #[test]
    fn no_weather_leaves_the_times_and_the_next_offer_goes_whole() {
        let f = forecast(1, Some(7), T0);
        let mut sent = sent(f);
        sent.whole(None, T0 + MIN);
        let went = sent.offer(f, T0 + 2 * MIN);
        assert_eq!(went.send, Some(f));
        assert!(went.days && went.degree);
    }

    #[test]
    fn a_stamp_at_the_edge_of_time_does_not_panic() {
        for observed in [i64::MIN, i64::MAX] {
            let mut sent = sent(forecast(1, Some(7), observed));
            for next in [observed, 0, i64::MIN, i64::MAX] {
                let offer = sent.offer(forecast(1, Some(7), next), T0);
                let _ = sent.offer(forecast(2, Some(8), next), i64::MAX);
                let _ = offer.again;
            }
        }
        let mut sent = sent(forecast(1, Some(7), T0));
        let _ = sent.offer(forecast(1, Some(7), i64::MAX), i64::MIN);
    }
}

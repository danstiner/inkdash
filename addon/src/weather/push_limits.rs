//! The limits on how often a change in the weather is sent to the device.
//!
//! Every state the device receives redraws the panel. So changed days are sent at most every
//! three hours, and a changed whole degree at most once an hour. The rule is pure: it reads no
//! clock, and times are whole seconds since the epoch. A reading's `observed` time is whatever
//! number Home Assistant gave, so sums with it saturate.

use std::time::Duration;

use protocol::weather::{CURRENT_MAX_AGE_S, Forecast};

/// The shortest time between two sends of changed days: at most 8 sends in any 24 hours.
pub const DAYS_EVERY_S: i64 = 3 * 3600;
/// The shortest time between two sends of a changed whole degree.
pub const DEGREE_EVERY_S: i64 = 3600;
/// A newer reading is sent once the reading on the device is this old. That is half an hour
/// before the device stops showing it, so the temperature does not turn into a dash while Home
/// Assistant has a newer one.
pub const READING_REFRESH_AFTER_S: i64 = CURRENT_MAX_AGE_S - 30 * 60;

/// Limits how often a change in the weather is sent. It remembers the forecast the device was
/// last sent, and when changed days and a changed degree were last sent.
#[derive(Default)]
pub struct PushLimits {
    /// The forecast in the last state sent. None before the first state, and when the last
    /// state had no weather.
    sent: Option<Forecast>,
    days_sent_at: Option<i64>,
    degree_sent_at: Option<i64>,
}

/// The parts of a new forecast that may be sent now.
#[derive(Debug, PartialEq)]
pub struct Allowed {
    /// The forecast to send now. None when nothing may be sent yet.
    pub send: Option<Forecast>,
    /// True when `send` has changed days. Only the log uses it.
    pub days_changed: bool,
    /// True when `send` has a changed whole degree. Only the log uses it.
    pub degree_changed: bool,
    /// How long until a change that was held back may be sent. None when nothing was held back.
    pub retry_after: Option<Duration>,
}

impl PushLimits {
    /// Records that a state with `forecast` was sent at `now` without asking the limits, as
    /// happens when the home's zone or date changes. Changed days or a changed degree in it
    /// start their wait again from `now`. A state without weather leaves both waits as they
    /// were.
    pub fn record_sent(&mut self, forecast: Option<Forecast>, now: i64) {
        if let Some(new) = forecast {
            let sent = self.sent;
            if sent.is_none_or(|sent| days_differ(&new, &sent)) {
                self.days_sent_at = Some(now);
            }
            if sent.is_none_or(|sent| degree_differs(&new, &sent)) {
                self.degree_sent_at = Some(now);
            }
        }
        self.sent = forecast;
    }

    /// Returns the parts of `new` that may be sent at `now`, and records them as sent.
    pub fn allow(&mut self, new: Forecast, now: i64) -> Allowed {
        // The device has no weather to keep showing, so the first forecast is sent at once.
        let Some(sent) = self.sent else {
            self.record_sent(Some(new), now);
            return Allowed {
                send: Some(new),
                days_changed: true,
                degree_changed: new.current.is_some(),
                retry_after: None,
            };
        };
        let days_differ = days_differ(&new, &sent);
        let degree_differs = degree_differs(&new, &sent);
        let days_wait = remaining(self.days_sent_at, now, DAYS_EVERY_S).filter(|_| days_differ);
        // The seconds until the sent reading is old enough to refresh: `Some(None)` when it
        // already is, `None` when the device was sent no reading.
        let refresh_wait = sent
            .current
            .map(|r| remaining(Some(r.observed.0), now, READING_REFRESH_AFTER_S));
        // A changed degree waits for its hour, but no longer than the refresh of the sent reading.
        let degree_wait = remaining(self.degree_sent_at, now, DEGREE_EVERY_S)
            .filter(|_| degree_differs)
            .and_then(|hourly| match refresh_wait {
                Some(None) => None,
                Some(Some(refresh)) => Some(hourly.min(refresh)),
                None => Some(hourly),
            });
        let send_days = days_differ && days_wait.is_none();
        let send_degree = degree_differs && degree_wait.is_none();
        // A newer reading with the same degree waits until the sent reading is old enough to
        // refresh.
        let newer_reading = !degree_differs && new.current != sent.current;
        let newer_reading_wait = sent
            .current
            .filter(|_| newer_reading)
            .and_then(|r| remaining(Some(r.observed.0), now, READING_REFRESH_AFTER_S));
        let send_newer_reading = newer_reading && newer_reading_wait.is_none();

        let retry_after = [
            days_wait,
            degree_wait,
            // Changed days that are sent take the newer reading with them, so it stops waiting.
            newer_reading_wait.filter(|_| !send_days),
        ]
        .into_iter()
        .flatten()
        .min()
        .and_then(|s| u64::try_from(s).ok())
        .map(Duration::from_secs);

        if !(send_days || send_degree || send_newer_reading) {
            return Allowed {
                send: None,
                days_changed: send_days,
                degree_changed: send_degree,
                retry_after,
            };
        }
        let days_from = if send_days { &new } else { &sent };
        let send = Forecast {
            date: days_from.date,
            days: days_from.days,
            // A changed degree that still has to wait is left out: the sent reading stays.
            current: if degree_differs && !send_degree {
                sent.current
            } else {
                new.current
            },
        };
        if send_days {
            self.days_sent_at = Some(now);
        }
        if send_degree {
            self.degree_sent_at = Some(now);
        }
        self.sent = Some(send);
        Allowed {
            send: Some(send),
            days_changed: send_days,
            degree_changed: send_degree,
            retry_after,
        }
    }
}

fn days_differ(a: &Forecast, b: &Forecast) -> bool {
    (a.date, a.days) != (b.date, b.days)
}

/// True when the whole degrees differ. A reading that disappears or comes back counts as a
/// difference.
fn degree_differs(a: &Forecast, b: &Forecast) -> bool {
    a.current.map(|r| r.degrees) != b.current.map(|r| r.degrees)
}

/// The seconds left until `every` seconds have passed since `at`. None when they already have,
/// or when `at` is none. A clock that stepped back counts as no time having passed.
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

    /// A forecast whose days differ from another's when `tag` does. It has a reading unless
    /// `degrees` is none.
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

    /// Limits that sent `first` at `T0`.
    fn limits_after(first: Forecast) -> PushLimits {
        let mut limits = PushLimits::default();
        assert_eq!(limits.allow(first, T0).send, Some(first));
        limits
    }

    #[test]
    fn the_first_forecast_is_sent_whole_at_once() {
        let f = forecast(1, Some(7), T0);
        let mut limits = PushLimits::default();
        let first = limits.allow(f, T0);
        assert_eq!(
            first,
            Allowed {
                send: Some(f),
                days_changed: true,
                degree_changed: true,
                retry_after: None
            }
        );
        let repeat = limits.allow(f, T0 + MIN);
        assert_eq!(
            repeat,
            Allowed {
                send: None,
                days_changed: false,
                degree_changed: false,
                retry_after: None
            }
        );
    }

    #[test]
    fn a_changed_degree_waits_for_the_hour() {
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let warmer = forecast(1, Some(8), T0 + 10 * MIN);
        let held = limits.allow(warmer, T0 + 10 * MIN);
        assert_eq!((held.send, held.retry_after), (None, secs(50 * MIN)));
        let held = limits.allow(warmer, T0 + 3599);
        assert_eq!((held.send, held.retry_after), (None, secs(1)));
        let sent = limits.allow(warmer, T0 + 3600);
        assert_eq!(sent.send, Some(warmer));
        assert!(sent.degree_changed && !sent.days_changed);
        assert_eq!(sent.retry_after, None);
    }

    #[test]
    fn a_reading_that_disappears_or_returns_waits_for_the_hour_too() {
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let gone = forecast(1, None, 0);
        assert_eq!(limits.allow(gone, T0 + MIN).send, None);
        let sent = limits.allow(gone, T0 + 3600);
        assert_eq!(sent.send, Some(gone));
        let back = forecast(1, Some(7), T0 + 3700);
        let held = limits.allow(back, T0 + 3700);
        assert_eq!((held.send, held.retry_after), (None, secs(3600 - 100)));
        assert_eq!(limits.allow(back, T0 + 7200).send, Some(back));
    }

    #[test]
    fn a_newer_reading_with_the_same_degree_is_sent_once_the_sent_reading_is_old() {
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let newer = forecast(1, Some(7), T0 + 80 * MIN);
        let held = limits.allow(newer, T0 + 80 * MIN);
        assert_eq!((held.send, held.retry_after), (None, secs(10 * MIN)));
        let sent = limits.allow(newer, T0 + 90 * MIN);
        assert_eq!(sent.send, Some(newer));
        assert!(!sent.degree_changed && !sent.days_changed);
        assert_eq!(sent.retry_after, None);
        // Sending it started no wait: a changed degree a minute later is sent at once.
        let warmer = forecast(1, Some(8), T0 + 91 * MIN);
        assert_eq!(limits.allow(warmer, T0 + 91 * MIN).send, Some(warmer));
    }

    #[test]
    fn a_changed_degree_is_sent_early_when_the_sent_reading_is_old() {
        // The first state was sent with a reading already 100 minutes old.
        let mut limits = limits_after(forecast(1, Some(7), T0 - 100 * MIN));
        let warmer = forecast(1, Some(8), T0 + 5 * MIN);
        let sent = limits.allow(warmer, T0 + 5 * MIN);
        assert_eq!(sent.send, Some(warmer));
        assert!(sent.degree_changed);
        // A sent reading that is 85 minutes old has 5 minutes left before its refresh, so the
        // changed degree waits only those.
        let mut limits = limits_after(forecast(1, Some(7), T0 - 80 * MIN));
        let held = limits.allow(warmer, T0 + 5 * MIN);
        assert_eq!((held.send, held.retry_after), (None, secs(5 * MIN)));
    }

    #[test]
    fn the_first_forecast_without_a_reading_reports_no_changed_degree() {
        let first = PushLimits::default().allow(forecast(1, None, 0), T0);
        assert!(first.days_changed && !first.degree_changed);
    }

    #[test]
    fn changed_days_wait_three_hours_while_a_changed_degree_is_sent() {
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let both = forecast(2, Some(8), T0 + 61 * MIN);
        // Within the first hour both wait, and the degree's hour ends first.
        let held = limits.allow(both, T0 + 30 * MIN);
        assert_eq!((held.send, held.retry_after), (None, secs(30 * MIN)));
        // The degree is sent with the old days.
        let sent = limits.allow(both, T0 + 61 * MIN);
        assert_eq!(
            sent.send,
            Some(Forecast {
                current: both.current,
                ..forecast(1, None, 0)
            })
        );
        assert!(sent.degree_changed && !sent.days_changed);
        assert_eq!(sent.retry_after, secs(119 * MIN));
        let later = limits.allow(both, T0 + 3 * 3600);
        assert_eq!(later.send, Some(both));
        assert!(later.days_changed && !later.degree_changed);
    }

    #[test]
    fn changed_days_are_sent_with_a_newer_reading_but_not_with_a_degree_that_still_waits() {
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let newer = forecast(2, Some(7), T0 + 2 * 3600);
        let sent = limits.allow(newer, T0 + 3 * 3600);
        assert_eq!(sent.send, Some(newer));
        assert!(sent.days_changed && !sent.degree_changed);

        let mut limits = PushLimits::default();
        let fresh = forecast(1, Some(7), T0 + 3 * 3600 - 10 * MIN);
        limits.record_sent(Some(fresh), T0);
        limits.degree_sent_at = Some(T0 + 3 * 3600 - 60);
        let both = forecast(2, Some(9), T0 + 3 * 3600);
        let sent = limits.allow(both, T0 + 3 * 3600);
        assert_eq!(
            sent.send,
            Some(Forecast {
                current: fresh.current,
                ..both
            })
        );
        assert_eq!(sent.retry_after, secs(59 * MIN));
    }

    #[test]
    fn a_day_of_changes_has_at_most_8_day_sends_and_24_degree_sends() {
        let mut limits = PushLimits::default();
        let mut days = 0;
        for i in 0..144 {
            let now = T0 + i * 10 * MIN;
            let allowed = limits.allow(forecast(i as i16, Some(7), now), now);
            days += usize::from(allowed.days_changed);
        }
        assert_eq!(days, 8);
        let mut limits = PushLimits::default();
        let mut degrees = 0;
        for i in 0..144 {
            let now = T0 + i * 10 * MIN;
            let allowed = limits.allow(forecast(1, Some(i as i16), now), now);
            degrees += usize::from(allowed.degree_changed);
        }
        assert_eq!(degrees, 24);
    }

    #[test]
    fn a_recorded_state_restarts_the_wait_of_each_part_it_changed() {
        let f = forecast(1, Some(7), T0);
        let mut limits = PushLimits::default();
        limits.record_sent(Some(f), T0);
        assert_eq!(limits.allow(f, T0 + MIN).send, None);

        let moved = forecast(2, Some(8), T0 + 2 * 3600);
        limits.record_sent(Some(moved), T0 + 2 * 3600);
        let next = forecast(3, Some(9), T0 + 2 * 3600 + 5 * MIN);
        let held = limits.allow(next, T0 + 2 * 3600 + 5 * MIN);
        assert_eq!((held.send, held.retry_after), (None, secs(55 * MIN)));
        // The days wait longer, so the degree is sent after its hour with the old days.
        let sent = limits.allow(next, T0 + 3 * 3600 + 5 * MIN);
        assert!(sent.degree_changed && !sent.days_changed);

        // Recording the same forecast again restarts no wait.
        let at = limits.days_sent_at;
        limits.record_sent(limits.sent, T0 + 5 * 3600);
        assert_eq!(limits.days_sent_at, at);
    }

    #[test]
    fn after_a_state_without_weather_the_next_forecast_is_sent_whole_at_once() {
        let f = forecast(1, Some(7), T0);
        let mut limits = limits_after(f);
        limits.record_sent(None, T0 + MIN);
        let sent = limits.allow(f, T0 + 2 * MIN);
        assert_eq!(sent.send, Some(f));
        assert!(sent.days_changed && sent.degree_changed);
    }

    #[test]
    fn an_observed_time_at_either_end_of_i64_does_not_panic() {
        for observed in [i64::MIN, i64::MAX] {
            let mut limits = limits_after(forecast(1, Some(7), observed));
            for next in [observed, 0, i64::MIN, i64::MAX] {
                let _ = limits.allow(forecast(1, Some(7), next), T0);
                let _ = limits.allow(forecast(2, Some(8), next), i64::MAX);
            }
        }
        let mut limits = limits_after(forecast(1, Some(7), T0));
        let _ = limits.allow(forecast(1, Some(7), i64::MAX), i64::MIN);
    }
}

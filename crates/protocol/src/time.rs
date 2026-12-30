//! Instants, dates and the house's time zone.

use minicbor::{Decode, Encode};

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TimeZone {
    /// Seconds to add to UTC for local time.
    #[n(0)]
    pub offset_s: i32,
    /// `None` when the add-on knows of no change. Otherwise its offset holds from `at` on,
    /// and nothing is known past it.
    #[n(1)]
    pub next: Option<TimeZoneChange>,
}

impl TimeZone {
    /// The local date at `at`.
    pub fn date_at(&self, at: UtcSeconds) -> Date {
        let local = at + self.offset_s_at(at);
        Date(0).saturating_add(local.0.div_euclid(DAY_S))
    }

    /// The first instant of `date`. A day the clocks skip starts at the change, and a
    /// midnight that comes twice is taken at its first. The zone's own offset is taken to
    /// hold for all the past, so a date before the change needs no offset the zone no
    /// longer knows.
    pub fn day_start(&self, date: Date) -> UtcSeconds {
        let start = |offset: i32| UtcSeconds(i64::from(date.0) * DAY_S - i64::from(offset));
        // The day starts by the offset now if that comes before the change; if not, by the
        // change's offset, and no earlier than the change.
        let before = start(self.offset_s);
        match self.next {
            Some(change) if before >= change.at => start(change.offset_s).max(change.at),
            _ => before,
        }
    }

    /// The first instant strictly after `at` at which the local date changes. It is where a
    /// day starts: a midnight, or a change that carries the clocks to another date, such as
    /// one that skips a day. A date the clocks go back to starts again, and so counts again.
    /// It stops at the end of the range.
    pub fn next_day_start(&self, at: UtcSeconds) -> UtcSeconds {
        let Some(change) = self.next else {
            return next_midnight(at, i64::from(self.offset_s));
        };
        if at >= change.at {
            return next_midnight(at, i64::from(change.offset_s));
        }
        // The first midnight by the offset before the change, if it comes before the change.
        let before = next_midnight(at, i64::from(self.offset_s));
        if before < change.at {
            return before;
        }
        // The change itself starts a day when it moves the clocks to another date.
        if self.date_at(change.at - 1) != self.date_at(change.at) {
            return change.at;
        }
        next_midnight(change.at, i64::from(change.offset_s))
    }

    /// The local minute of the day at `at`, from 0 to 1439.
    pub fn minute_of_day_at(&self, at: UtcSeconds) -> u16 {
        let local = at + self.offset_s_at(at);
        (local.0.rem_euclid(DAY_S) / 60) as u16
    }

    /// The offset in force in the second `at`, in seconds to add to UTC.
    pub fn offset_s_at(&self, at: UtcSeconds) -> i64 {
        match self.next {
            Some(change) if at >= change.at => i64::from(change.offset_s),
            _ => i64::from(self.offset_s),
        }
    }
}

const DAY_S: i64 = 86_400;

/// The first instant after `at` that is a local midnight by `offset_s`, which is taken to hold
/// throughout. It stops at the end of the range.
fn next_midnight(at: UtcSeconds, offset_s: i64) -> UtcSeconds {
    let days = (at.0.saturating_add(offset_s)).div_euclid(DAY_S) + 1;
    let start = UtcSeconds(days.saturating_mul(DAY_S).saturating_sub(offset_s));
    if start > at {
        start
    } else {
        UtcSeconds(i64::MAX)
    }
}

/// A change of offset, such as the clocks going forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TimeZoneChange {
    /// When it takes effect.
    #[n(0)]
    pub at: UtcSeconds,
    /// The offset from then on, in seconds to add to UTC.
    #[n(1)]
    pub offset_s: i32,
}

/// An instant in whole seconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcSeconds(#[n(0)] pub i64);

impl UtcSeconds {
    /// The earliest instant.
    pub const MIN: Self = Self(i64::MIN);

    /// The first start of a minute that is not before this instant. It stops at the end of
    /// the range.
    ///
    /// Zones are a whole number of minutes from UTC, and in practice of quarter hours, so a
    /// minute of UTC is a local minute too.
    pub fn minute_at_or_after(self) -> UtcSeconds {
        let minutes = self.0.div_euclid(60) + i64::from(self.0.rem_euclid(60) != 0);
        UtcSeconds(minutes.saturating_mul(60))
    }

    /// The start of the minute after the one holding this instant. An instant at the start of
    /// a minute gives the start of the next one. It stops at the end of the range.
    ///
    /// Zones are a whole number of minutes from UTC, and in practice of quarter hours, so a
    /// minute of UTC is a local minute too.
    pub fn next_minute(self) -> UtcSeconds {
        UtcSeconds((self.0.div_euclid(60) + 1).saturating_mul(60))
    }
}

/// The instant `seconds` later, stopping at the ends of the range.
impl std::ops::Add<i64> for UtcSeconds {
    type Output = Self;

    fn add(self, seconds: i64) -> Self {
        Self(self.0.saturating_add(seconds))
    }
}

/// The instant `seconds` earlier, stopping at the ends of the range.
impl std::ops::Sub<i64> for UtcSeconds {
    type Output = Self;

    fn sub(self, seconds: i64) -> Self {
        Self(self.0.saturating_sub(seconds))
    }
}

/// As `2026-12-12T08:42:57Z`, for logs.
impl std::fmt::Display for UtcSeconds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write_instant(f, self.0, None)
    }
}

/// A local calendar date, as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct Date(#[n(0)] pub i32);

impl Date {
    /// The date `days` later, or earlier when negative, stopping at the ends of the range.
    pub fn saturating_add(self, days: i64) -> Self {
        let days = i64::from(self.0).saturating_add(days);
        Self(days.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }

    /// How many days after `earlier` this date is, negative when it is before.
    pub fn days_since(self, earlier: Self) -> i64 {
        i64::from(self.0) - i64::from(earlier.0)
    }

    /// The weekday, 0 for Monday: an index into [`Locale::weekdays`](crate::Locale).
    pub fn weekday(self) -> usize {
        // Day 0 of the epoch was a Thursday, which is 3 from Monday.
        (i64::from(self.0) + 3).rem_euclid(7) as usize
    }

    /// The day of its month, from 1.
    pub fn day_of_month(self) -> u8 {
        civil(self.0.into()).2 as u8
    }
}

/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcMillis(#[n(0)] pub i64);

impl UtcMillis {
    /// The second holding this instant: its milliseconds dropped, rounding toward the past.
    pub fn seconds(self) -> UtcSeconds {
        UtcSeconds(self.0.div_euclid(1000))
    }
}

/// As `2026-12-12T08:42:57.250Z`, for logs.
impl std::fmt::Display for UtcMillis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write_instant(f, self.0.div_euclid(1000), Some(self.0.rem_euclid(1000)))
    }
}

/// The year, month and day of a day counted from the epoch (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Writes seconds since the epoch as a UTC date and time, with milliseconds when given.
fn write_instant(
    f: &mut std::fmt::Formatter<'_>,
    seconds: i64,
    millis: Option<i64>,
) -> std::fmt::Result {
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let s = seconds.rem_euclid(86_400);
    write!(
        f,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )?;
    match millis {
        Some(ms) => write!(f, ".{ms:03}Z"),
        None => write!(f, "Z"),
    }
}

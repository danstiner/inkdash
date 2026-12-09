/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMillis(pub i64);

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub offset_s: i32,
    pub next: Option<ZoneChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneChange {
    pub at: UtcMillis,
    pub offset_s: i32,
}

/// One local day: when it starts and how to write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day<'a> {
    pub starts: UtcMillis,
    pub weekday: &'a str,
    pub date: &'a str,
}

/// A list of days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Days<'a>(Vec<Day<'a>>);

impl<'a> Days<'a> {
    pub fn iter(&self) -> std::iter::Copied<std::slice::Iter<'_, Day<'a>>> {
        self.0.iter().copied()
    }
}

impl<'a> From<Vec<Day<'a>>> for Days<'a> {
    fn from(days: Vec<Day<'a>>) -> Self {
        Days(days)
    }
}

/// The days the device can show without hearing from the add-on, today first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masthead<'a> {
    pub days: Days<'a>,
}

impl<'a> Masthead<'a> {
    /// Expects `days` sorted by start.
    /// The day holding `now`: the first before the list, the last after it.
    pub fn day_at(&self, now: UtcMillis) -> Option<Day<'a>> {
        let mut days = self.days.iter();
        let first = days.next()?;
        Some(
            std::iter::once(first)
                .chain(days)
                .take_while(|d| d.starts <= now)
                .last()
                .unwrap_or(first),
        )
    }

    /// Expects `days` sorted by start.
    /// The first day start after `now`.
    pub fn next_start(&self, now: UtcMillis) -> Option<UtcMillis> {
        self.days.iter().map(|d| d.starts).find(|&s| s > now)
    }
}

/// Everything the screen shows, as the add-on last saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashState<'a> {
    pub zone: Zone,
    pub masthead: Masthead<'a>,
}

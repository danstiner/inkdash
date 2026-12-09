/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMillis(pub i64);

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeZone {
    pub offset_s: i32,
    pub next: Option<TimeZoneChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeZoneChange {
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

/// The labels a clock needs for the next day or so: today's, and tomorrow's with the
/// instant it takes over.
///
/// The add-on must send `tomorrow.starts > today.starts`; nothing checks it, and a wrong
/// value only shows wrong labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock<'a> {
    pub today: Day<'a>,
    pub tomorrow: Day<'a>,
}

impl<'a> Clock<'a> {
    /// The labels to show at `now`: today's before tomorrow's start, tomorrow's from then on.
    pub fn showing(&self, now: UtcMillis) -> Day<'a> {
        if now < self.tomorrow.starts {
            self.today
        } else {
            self.tomorrow
        }
    }
}

/// What a slot shows. A kind this build does not know reads as `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget<'a> {
    Clock(Clock<'a>),
    Unknown,
}

/// A position in the state's layout. The layout gives the number its meaning; this crate
/// does not know which numbers are real positions, so it never filters them. A device's
/// layout code ignores the numbers its layout lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotId(pub u8);

/// The positions of [`LayoutId::HOME`].
pub mod home {
    use super::SlotId;

    pub const TOP_1: SlotId = SlotId(0);
    pub const TOP_2: SlotId = SlotId(1);
    pub const TOP_3: SlotId = SlotId(2);
    pub const CARD_1: SlotId = SlotId(3);
    pub const CARD_2: SlotId = SlotId(4);
    pub const CARD_3: SlotId = SlotId(5);
    pub const CARD_4: SlotId = SlotId(6);
}

/// One slot's widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot<'a> {
    pub id: SlotId,
    pub widget: Widget<'a>,
}

/// The slots a state fills.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots<'a>(Vec<Slot<'a>>);

impl<'a> Slots<'a> {
    pub fn iter(&self) -> std::iter::Copied<std::slice::Iter<'_, Slot<'a>>> {
        self.0.iter().copied()
    }
}

impl<'a> From<Vec<Slot<'a>>> for Slots<'a> {
    fn from(slots: Vec<Slot<'a>>) -> Self {
        Slots(slots)
    }
}

/// A compiled-in layout, by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutId(pub u16);

impl LayoutId {
    /// The only layout so far.
    pub const HOME: LayoutId = LayoutId(0);
}

/// What every message knows: the add-on's clock and the house's zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub now: UtcMillis,
    pub tz: TimeZone,
}

/// Everything the screen shows, as the add-on last saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashState<'a> {
    pub context: Context,
    pub layout: LayoutId,
    pub slots: Slots<'a>,
}

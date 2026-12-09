/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMillis(pub i64);

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeZone {
    /// Seconds to add to UTC for local time.
    pub offset_s: i32,
    /// `None` when the add-on knows of no change. Otherwise its offset holds from `at` on,
    /// and nothing is known past it.
    pub next: Option<TimeZoneChange>,
}

impl TimeZone {
    /// The offset in force at `now`: the change's from its `at` on, else `offset_s`.
    pub fn offset_s_at(&self, now: UtcMillis) -> i32 {
        match self.next {
            Some(change) if now >= change.at => change.offset_s,
            _ => self.offset_s,
        }
    }
}

/// A change of offset, such as the clocks going forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeZoneChange {
    /// When it takes effect.
    pub at: UtcMillis,
    /// The offset from then on, in seconds to add to UTC.
    pub offset_s: i32,
}

/// One local day: when it starts and how the clock writes it. The add-on writes the labels
/// in full; the device never computes a date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day<'a> {
    pub starts: UtcMillis,
    pub weekday: &'a str,
    pub date: &'a str,
}

/// Today's labels, and tomorrow's with the instant they take over.
///
/// The add-on must send `tomorrow.starts > today.starts`; nothing checks it, and a wrong
/// value only shows wrong labels. `today.starts` is when today's labels start to apply;
/// `showing` does not need it, but a reader may.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock<'a> {
    pub today: Day<'a>,
    pub tomorrow: Day<'a>,
}

impl<'a> Clock<'a> {
    /// The labels to show at `now`: today's before tomorrow's start, tomorrow's from then on.
    ///
    /// It does not know when tomorrow ends. Past that the labels are stale, and the caller
    /// must stop showing them.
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

/// A position in the state's layout. The layout gives the number its meaning. This crate
/// names each layout's positions (see [`home`]) but never checks an id against them; a
/// device's layout code ignores the numbers its layout lacks.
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

/// The slots a state fills. A state is complete: a position with no slot shows nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots<'a>(Vec<Slot<'a>>);

impl<'a> Slots<'a> {
    pub fn iter(&self) -> impl Iterator<Item = Slot<'a>> + '_ {
        self.0.iter().copied()
    }
}

impl<'a> From<Vec<Slot<'a>>> for Slots<'a> {
    fn from(slots: Vec<Slot<'a>>) -> Self {
        Slots(slots)
    }
}

/// A compiled-in layout, by number. A device that lacks the number shows `HOME`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayoutId(pub u8);

impl LayoutId {
    /// The only layout so far.
    pub const HOME: LayoutId = LayoutId(0);
}

/// What every message knows: the add-on's clock and the house's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    pub now: UtcMillis,
    pub tz: TimeZone,
}

/// Everything the screen shows, as the add-on last saw it: the whole state, not a change to
/// one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashState<'a> {
    pub context: Context,
    pub layout: LayoutId,
    pub slots: Slots<'a>,
}

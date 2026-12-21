//! What the calendar page says: its four days, the hours it shows, its all-day band, and each
//! day's events in lanes on the hour grid, with the past and the now line. No drawing.

use localepack::Strings;
use protocol::calendar::{Calendar, DAYS_MAX, EVENTS_MAX, Event, When};
use protocol::{Date, Locale, TimeZone, UtcSeconds};

use crate::calendar::{self, More};
use crate::days;
use crate::strings::{Key, text};

/// The page at `now`, with `room` px for the hour grid and lines of `line` px, or `None` when
/// there is nothing it may show: no calendar, or one gone stale. `room` holds at most
/// [`LANE_BOXES`] lines.
///
/// The columns are the local date at `now` plus 0 to 3, whatever the data holds, and the data's
/// day *i* is the date `calendar.date` plus *i*, so the days are placed by date arithmetic
/// alone. A column the data does not reach is marked, not left blank.
///
/// Nothing is allocated.
pub fn view<'a>(
    calendar: Option<&Calendar<'a>>,
    locale: Option<&'a Locale<'a>>,
    pack: Option<Strings<'a>>,
    zone: &TimeZone,
    now: UtcSeconds,
    room: u16,
    line: u16,
) -> Option<Page<'a>> {
    assert!(
        line > 0 && usize::from(room / line) <= LANE_BOXES,
        "a day holds at most {BLOCKS_MAX} boxes: room {room} px over lines of {line} px is too many"
    );
    let calendar = calendar::fresh(calendar, zone, now)?;
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let today = zone.date_at(now);
    let shift = days::today_index(calendar.date, zone, now);
    let days = Days {
        calendar,
        zone: *zone,
        shift,
    };
    let columns = std::array::from_fn(|c| Column {
        name: match c {
            0 => text(pack, Key::PackCalendarToday),
            1 => text(pack, Key::PackCalendarTomorrow),
            _ => locale.weekdays[(today.weekday() + c) % 7],
        },
        covered: days.index(c).is_some(),
    });
    Some(Page {
        columns,
        hours: Hours::fitted(days.hour_range(), room),
        band: Band::of(&days, pack),
        days,
        now,
        line,
        more: text(pack, Key::PackCalendarMore),
        untitled: text(pack, Key::PackCalendarNoTitle),
    })
}

/// The page: its columns, one hour range for all of them, the all-day band, and the events.
///
/// It holds the instant it was made for, so two pages that look alike are not equal; compare
/// what is drawn, not the page.
#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    pub columns: [Column<'a>; COLUMNS],
    pub hours: Hours,
    pub band: Band<'a>,
    days: Days<'a>,
    now: UtcSeconds,
    line: u16,
    /// The pack's "+N more" pattern and its text for an empty title.
    more: &'a str,
    untitled: &'a str,
}

impl<'a> Page<'a> {
    /// The timed events of `column` in lanes, or `None` for a day the calendar does not have.
    ///
    /// The parts go by their drawn top, which is the wire's order except across the repeated
    /// hour of a clock change, so a lane's last box is its lowest.
    pub fn day(&self, column: usize) -> Option<Day<'a>> {
        let i = self.days.index(column)?;
        let span = self.days.span(i).1;
        let mut parts = [Block::EMPTY; EVENTS_MAX];
        let mut n = 0;
        for event in self.days.calendar.day_events(i, self.days.zone) {
            let Part::Timed { begins, ends, end } = Part::of(&event, span, &self.days.zone) else {
                continue;
            };
            assert!(
                n < EVENTS_MAX,
                "a day has more than EVENTS_MAX ({EVENTS_MAX}) parts"
            );
            let part = self.block(&event, begins, ends, end);
            let mut at = n;
            while at > 0 && parts[at - 1].top > part.top {
                parts[at] = parts[at - 1];
                at -= 1;
            }
            parts[at] = part;
            n += 1;
        }
        Some(Day::pack(&parts[..n], self.more))
    }

    /// The now line's y in px below the grid's top, at the latest 5-minute mark. Only today's
    /// column has it, and only within the hours shown.
    pub fn now_y(&self) -> Option<u16> {
        let minute = self.mark_minute()?;
        let from = u32::from(self.hours.first) * 60;
        let into = u32::from(minute).checked_sub(from)?;
        (minute < u16::from(self.hours.end) * 60)
            .then(|| (into * u32::from(self.hours.px) / 60) as u16)
    }

    /// The next instant at which the page looks different because time passed, never later
    /// than the real one. The earliest of: the mark at which a box of today that ends today
    /// becomes past; the now line's next move (the next mark within the hours, or the first
    /// hour's start before them); the house's next offset change; and the next local midnight.
    pub fn changes_at(&self) -> UtcSeconds {
        let zone = &self.days.zone;
        let midnight = zone.next_day_start(self.now);
        let mut at = midnight;
        if let Some(change) = zone.next.map(|c| c.at).filter(|c| *c > self.now) {
            at = at.min(change);
        }
        let Some(minute) = self.mark_minute() else {
            return at;
        };
        let mark = mark_at(zone, self.now);
        let first = u16::from(self.hours.first) * 60;
        if (first..u16::from(self.hours.end) * 60).contains(&minute) {
            at = at.min(mark + MARK_S);
        } else if minute < first {
            at = at.min(mark + i64::from(first - minute) * 60);
        }
        for block in self.day(0).iter().flat_map(|d| d.blocks().iter()) {
            // A "+N more" draws no bar, so its turning past changes nothing on the page.
            if matches!(block.body, Body::Event(_)) && !block.past && block.ends < midnight {
                at = at.min(mark_at_or_after(zone, block.ends));
            }
        }
        at
    }

    /// The local minute of the day at the latest 5-minute mark, if today's column is known.
    fn mark_minute(&self) -> Option<u16> {
        self.columns[0].covered.then(|| {
            self.days
                .zone
                .minute_of_day_at(mark_at(&self.days.zone, self.now))
        })
    }

    /// The part of `event` between the minutes `begins` and `ends`, on the grid. A part that
    /// ends before it begins, across a clock change, counts as one line from its start.
    fn block(
        &self,
        event: &Event<'a>,
        begins: Option<u16>,
        ends: Option<u16>,
        end: UtcSeconds,
    ) -> Block<'a> {
        let height = self.hours.height();
        let first = self.hours.first as u32 * 60;
        let px = |minute: u16| {
            (u32::from(minute).saturating_sub(first) * u32::from(self.hours.px) / 60)
                .min(u32::from(height)) as u16
        };
        let top = begins.map_or(0, px);
        let bottom = ends.map_or(height, px);
        let size = bottom.saturating_sub(top).max(self.line);
        let top = top.min(height.saturating_sub(size));
        Block {
            top,
            bottom: top + size,
            lane: 0,
            half: false,
            ends: end,
            past: self.now >= mark_at_or_after(&self.days.zone, end),
            body: Body::Event(Entry {
                title: title_or(event.title, self.untitled),
                tentative: event.tentative,
                from_before: begins.is_none(),
                past_midnight: ends.is_none(),
            }),
        }
    }
}

/// How many lanes a day has.
pub const LANES: usize = 2;

/// The most boxes a lane holds: the room in lines of the tokens' size.
pub const LANE_BOXES: usize = 24;

/// The most boxes a day has.
pub const BLOCKS_MAX: usize = LANES * LANE_BOXES;

/// A day's timed events in lanes. Every timed part of the day is a box or counted in one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day<'a> {
    blocks: [Block<'a>; BLOCKS_MAX],
    len: usize,
}

impl<'a> Day<'a> {
    /// The boxes, in the order of their tops.
    pub fn blocks(&self) -> &[Block<'a>] {
        &self.blocks[..self.len]
    }

    /// Packs `parts`, sorted by top, into lanes. The first lane whose last box ends at or above
    /// the part's top takes it; a part that fits neither joins the second lane's last box.
    fn pack(parts: &[Block<'a>], more: &'a str) -> Self {
        let mut day = Day {
            blocks: [Block::EMPTY; BLOCKS_MAX],
            len: 0,
        };
        let mut last: [Option<usize>; LANES] = [None; LANES];
        // The run of boxes joined by overlap: where it starts and how far down it reaches.
        let (mut group, mut reach) = (0, 0);
        for part in parts {
            if day.len > 0 && part.top >= reach {
                day.halve(group);
                group = day.len;
            }
            let lane =
                (0..LANES).find(|l| last[*l].is_none_or(|k| day.blocks[k].bottom <= part.top));
            match lane {
                Some(lane) => {
                    day.blocks[day.len] = Block {
                        lane: lane as u8,
                        ..*part
                    };
                    last[lane] = Some(day.len);
                    day.len += 1;
                    reach = reach.max(part.bottom);
                }
                None => {
                    let held = &mut day.blocks[last[LANES - 1].unwrap_or(0)];
                    held.hold(part, more);
                    reach = reach.max(held.bottom);
                }
            }
        }
        day.halve(group);
        day
    }

    /// Makes the group from `start` half width if it used the second lane.
    fn halve(&mut self, start: usize) {
        let group = &mut self.blocks[start..self.len];
        if group.iter().any(|b| usize::from(b.lane) > 0) {
            group.iter_mut().for_each(|b| b.half = true);
        }
    }
}

/// A box on the grid: from `top` to `bottom` px below the grid's top, in a lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    pub top: u16,
    pub bottom: u16,
    pub lane: u8,
    /// Half the column's width, at the lane's side; else the whole width.
    pub half: bool,
    /// When what it holds ends: the latest end, for a "+N more".
    pub ends: UtcSeconds,
    /// Whether it has ended, from the first 5-minute mark at or after its end.
    pub past: bool,
    pub body: Body<'a>,
}

impl<'a> Block<'a> {
    const EMPTY: Self = Block {
        top: 0,
        bottom: 0,
        lane: 0,
        half: false,
        ends: UtcSeconds(0),
        past: false,
        body: Body::Event(Entry {
            title: "",
            tentative: false,
            from_before: false,
            past_midnight: false,
        }),
    };

    /// Takes `part` in as one more event of a "+N more", which starts with this box's own.
    fn hold(&mut self, part: &Block<'a>, more: &'a str) {
        self.body = match self.body {
            Body::Event(_) => Body::More(More::new(more, 2)),
            Body::More(m) => Body::More(More::new(more, m.count + 1)),
        };
        self.bottom = self.bottom.max(part.bottom);
        self.ends = self.ends.max(part.ends);
        self.past &= part.past;
    }
}

/// What a box shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body<'a> {
    Event(Entry<'a>),
    More(More<'a>),
}

/// An event's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub title: &'a str,
    pub tentative: bool,
    /// The part carried over from the day before: `chevron-up`.
    pub from_before: bool,
    /// The part cut at midnight: `chevron-down`.
    pub past_midnight: bool,
}

/// How many days the page shows.
pub const COLUMNS: usize = DAYS_MAX;

/// A day's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column<'a> {
    /// "Today", "Tomorrow", then the locale's short weekday.
    pub name: &'a str,
    /// The calendar has this day. If not, the page says it is not known.
    pub covered: bool,
}

/// The hours the grid shows: from `first` up to `end`, which is 24 at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    pub first: u8,
    pub end: u8,
    /// The px of an hour: a multiple of 4, so a quarter hour is whole pixels.
    pub px: u16,
}

/// What the range holds with no event: 8 to 20.
const DEFAULT_HOURS: (u8, u8) = (8, 20);

impl Hours {
    /// The range `first..end` in `room` px, the grid's bottom fixed. The caller's room holds
    /// 24 hours of at least a line each.
    fn fitted((first, end): (u8, u8), room: u16) -> Self {
        let count = u16::from(end - first);
        let px = room / count / 4 * 4;
        assert!(px > 0, "{room} px cannot hold {count} hours");
        Hours { first, end, px }
    }

    /// How many hours the grid shows.
    pub fn count(&self) -> u16 {
        u16::from(self.end - self.first)
    }

    /// The grid's height, px.
    pub fn height(&self) -> u16 {
        self.count() * self.px
    }
}

/// The all-day band's rows.
pub const BAND_ROWS: usize = 2;

/// The most bars the band holds: its rows over the columns.
pub const BARS_MAX: usize = BAND_ROWS * COLUMNS;

/// The band: bars, each across its days, and a count for the days that have more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band<'a> {
    bars: [Option<Bar<'a>>; BARS_MAX],
    /// Each column's "+N more", for the second row. N counts the day's events with no bar and
    /// those the add-on did not send.
    pub more: [Option<More<'a>>; COLUMNS],
}

impl<'a> Band<'a> {
    /// The bars, in the order of the wire.
    pub fn bars(&self) -> impl Iterator<Item = Bar<'a>> + '_ {
        self.bars.iter().flatten().copied()
    }

    /// The band of the days. A day with more events than the band has rows gets one bar and
    /// a count, which takes its second row. A bar that does not fit makes that count too, and
    /// the days it is on then keep their second row for it, so the bands are placed again
    /// until no new day needs one: at most once for each column.
    fn of(days: &Days<'a>, pack: Option<Strings<'a>>) -> Self {
        let unsent: [usize; COLUMNS] = std::array::from_fn(|c| days.unsent(c));
        let mut counted = unsent.map(|n| n > 0);
        loop {
            let (bars, hidden) = days.place(counted, pack);
            let next: [bool; COLUMNS] = std::array::from_fn(|c| counted[c] || hidden[c] > 0);
            if next == counted {
                let pattern = text(pack, Key::PackCalendarMore);
                return Band {
                    bars,
                    more: std::array::from_fn(|c| {
                        let n = unsent[c] + hidden[c];
                        (n > 0).then(|| More::new(pattern, n))
                    }),
                };
            }
            counted = next;
        }
    }
}

/// One bar of the band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar<'a> {
    /// The event's title, or the pack's no-title text for an empty one.
    pub title: &'a str,
    pub tentative: bool,
    /// The first and last column it is across.
    pub columns: (u8, u8),
    /// The row, 0 or 1.
    pub row: u8,
}

/// The calendar read by the page's columns.
#[derive(Clone, Copy, Debug)]
struct Days<'a> {
    calendar: Calendar<'a>,
    zone: TimeZone,
    /// Today's place in the calendar's days: negative when it is dated ahead.
    shift: i64,
}

impl<'a> Days<'a> {
    /// The calendar's day for `column`, if it has that day.
    fn index(&self, column: usize) -> Option<usize> {
        usize::try_from(self.shift + column as i64)
            .ok()
            .filter(|i| *i < usize::from(self.calendar.days))
    }

    /// The date of the calendar's day `i`, and the instants it runs between.
    fn span(&self, i: usize) -> (Date, (UtcSeconds, UtcSeconds)) {
        let date = self.calendar.date.saturating_add(i as i64);
        let next = date.saturating_add(1);
        (date, (self.zone.day_start(date), self.zone.day_start(next)))
    }

    /// The whole hours to show, from first to end.
    ///
    /// They start at the earliest start before 8 and end at the latest of 20, the end of a part
    /// that ends on the day (midnight is 24), and a start plus an hour; never past 24. A part
    /// carried over from the day before widens only by its end, as its top is the grid's; the
    /// cut end of one that runs past midnight widens nothing.
    fn hour_range(&self) -> (u8, u8) {
        let (mut first, mut end) = DEFAULT_HOURS;
        for column in 0..COLUMNS {
            let Some(i) = self.index(column) else {
                continue;
            };
            let (_, span) = self.span(i);
            for event in self.calendar.day_events(i, self.zone) {
                let Part::Timed { begins, ends, .. } = Part::of(&event, span, &self.zone) else {
                    continue;
                };
                let last = match begins {
                    Some(start) => {
                        first = first.min((start / 60) as u8);
                        // A day with a clock change can end before it starts by the wall clock.
                        ends.unwrap_or(0).max(start + 60)
                    }
                    None => ends.unwrap_or(0),
                };
                end = end.max(last.div_ceil(60).min(24) as u8);
            }
        }
        (first, end)
    }

    /// How many of the day's events the add-on did not send.
    fn unsent(&self, column: usize) -> usize {
        self.index(column).map_or(0, |i| {
            let sent = self.calendar.day_events(i, self.zone).count();
            usize::from(self.calendar.event_counts[i]).saturating_sub(sent)
        })
    }

    /// The columns the event is in the band on: all-day, or timed and covering the whole day.
    fn band_columns(&self, event: &Event<'_>) -> [bool; COLUMNS] {
        std::array::from_fn(|c| {
            self.index(c).is_some_and(|i| {
                let (date, span) = self.span(i);
                event.is_on(date, self.zone) && Part::of(event, span, &self.zone) == Part::Band
            })
        })
    }

    /// Puts the band's events in two rows by first fit, one bar for each run of days, in the
    /// order of the wire. A `counted` day keeps its second row for its count. Returns the bars
    /// and, for each column, how many of its events got no bar.
    fn place(
        &self,
        counted: [bool; COLUMNS],
        pack: Option<Strings<'a>>,
    ) -> ([Option<Bar<'a>>; BARS_MAX], [usize; COLUMNS]) {
        let mut bars = [None; BARS_MAX];
        let mut len = 0;
        let mut hidden = [0; COLUMNS];
        let mut taken = [[false; COLUMNS]; BAND_ROWS];
        for event in self.calendar.events.iter() {
            let on = self.band_columns(&event);
            let mut c = 0;
            while c < COLUMNS {
                if !on[c] {
                    c += 1;
                    continue;
                }
                let last = (c..COLUMNS).take_while(|c| on[*c]).last().unwrap_or(c);
                let days = c..=last;
                let rows = if counted[days.clone()].contains(&true) {
                    1
                } else {
                    BAND_ROWS
                };
                let row = (0..rows).find(|r| !taken[*r][days.clone()].contains(&true));
                match (row, bars.get_mut(len)) {
                    (Some(row), Some(slot)) => {
                        taken[row][days.clone()].fill(true);
                        *slot = Some(Bar {
                            title: title_of(&event, pack),
                            tentative: event.tentative,
                            columns: (c as u8, last as u8),
                            row: row as u8,
                        });
                        len += 1;
                    }
                    _ => hidden[days.clone()].iter_mut().for_each(|n| *n += 1),
                }
                c = last + 1;
            }
        }
        (bars, hidden)
    }
}

fn title_of<'a>(event: &Event<'a>, pack: Option<Strings<'a>>) -> &'a str {
    title_or(event.title, text(pack, Key::PackCalendarNoTitle))
}

/// `title`, or `untitled` for an empty one.
fn title_or<'a>(title: &'a str, untitled: &'a str) -> &'a str {
    if title.trim().is_empty() {
        untitled
    } else {
        title
    }
}

/// The seconds between the house clock's marks.
const MARK_S: i64 = 300;

/// The latest 5-minute mark of the house's clock at or before `at`, by its local seconds.
fn mark_at(zone: &TimeZone, at: UtcSeconds) -> UtcSeconds {
    let local = at.0 + zone.offset_s_at(at);
    UtcSeconds(at.0 - local.rem_euclid(MARK_S))
}

/// The first mark at or after `at`.
fn mark_at_or_after(zone: &TimeZone, at: UtcSeconds) -> UtcSeconds {
    let mark = mark_at(zone, at);
    if mark == at { at } else { mark + MARK_S }
}

/// What an event is on one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// All-day, or timed and covering the whole day.
    Band,
    Timed {
        /// The minute of the local day it starts, if it starts on this day.
        begins: Option<u16>,
        /// The minute it ends, 1440 for midnight, if it ends on this day.
        ends: Option<u16>,
        /// The event's end, which may be on a later day.
        end: UtcSeconds,
    },
}

impl Part {
    /// The part of `event` on the day that runs between `from` and `to`, the next day's start.
    fn of(event: &Event<'_>, (from, to): (UtcSeconds, UtcSeconds), zone: &TimeZone) -> Self {
        let When::Timed {
            start,
            duration_min,
        } = event.when
        else {
            return Part::Band;
        };
        let end = start + i64::from(duration_min) * 60;
        if duration_min > 0 && start <= from && end >= to {
            return Part::Band;
        }
        Part::Timed {
            begins: (start >= from).then(|| zone.minute_of_day_at(start)),
            ends: (end <= to).then(|| {
                if end == to {
                    24 * 60
                } else {
                    zone.minute_of_day_at(end)
                }
            }),
            end,
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::calendar::Events;

    use super::*;

    const DAY: i64 = 86_400;
    const ROOM: u16 = 1088;
    const LINE: u16 = 44;

    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    /// Monday the 21st of December 2026.
    const MONDAY: Date = Date(20_808);

    /// 23 hours on Monday: the clocks go from 02:00 to 03:00.
    const SPRING: TimeZone = TimeZone {
        offset_s: 0,
        next: Some(protocol::TimeZoneChange {
            at: UtcSeconds((20_808 * DAY) + 2 * 3600),
            offset_s: 3600,
        }),
    };

    /// 25 hours on Monday: the clocks go from 02:00 back to 01:00.
    const FALL: TimeZone = TimeZone {
        offset_s: 3600,
        next: Some(protocol::TimeZoneChange {
            at: UtcSeconds((20_808 * DAY) + 3600),
            offset_s: 0,
        }),
    };

    /// `hour:minute` of the day `days` after `MONDAY`.
    fn at(days: i64, hour: i64, minute: i64) -> UtcSeconds {
        UtcSeconds((i64::from(MONDAY.0) + days) * DAY + hour * 3600 + minute * 60)
    }

    fn timed(start: UtcSeconds, minutes: u32, title: &str) -> Event<'_> {
        Event {
            when: When::Timed {
                start,
                duration_min: minutes,
            },
            tentative: false,
            title,
        }
    }

    fn all_day(day: i64, days: u16, title: &str) -> Event<'_> {
        Event {
            when: When::AllDay {
                date: MONDAY.saturating_add(day),
                days,
            },
            tentative: false,
            title,
        }
    }

    /// Sorts `events` into the wire's order, dropping exact duplicates.
    fn sorted<'a>(mut events: Vec<Event<'a>>) -> Vec<Event<'a>> {
        events.sort();
        events.dedup();
        events
    }

    /// A calendar of `days` days from `first`, its counts what the events give plus `unsent`.
    fn calendar<'a>(first: Date, days: u8, events: &'a [Event<'a>], unsent: u16) -> Calendar<'a> {
        calendar_in(&UTC, first, days, events, unsent)
    }

    /// As [`calendar`], its counts by the days of `zone`.
    fn calendar_in<'a>(
        zone: &TimeZone,
        first: Date,
        days: u8,
        events: &'a [Event<'a>],
        unsent: u16,
    ) -> Calendar<'a> {
        let mut calendar = Calendar {
            date: first,
            days,
            event_counts: [0; DAYS_MAX],
            events: Events::from(events),
        };
        for i in 0..usize::from(days) {
            calendar.event_counts[i] = calendar.day_events(i, *zone).count() as u16 + unsent;
        }
        calendar
    }

    /// The page at 10:00 on Monday for a calendar from `first`.
    fn page<'a>(first: Date, days: u8, events: &'a [Event<'a>], unsent: u16) -> Option<Page<'a>> {
        let calendar = calendar(first, days, events, unsent);
        view(Some(&calendar), None, None, &UTC, at(0, 10, 0), ROOM, LINE)
    }

    fn shown(events: Vec<Event<'_>>) -> Page<'_> {
        let events = Box::leak(sorted(events).into_boxed_slice());
        page(MONDAY, 4, events, 0).unwrap()
    }

    fn covered(page: &Page<'_>) -> [bool; COLUMNS] {
        page.columns.map(|c| c.covered)
    }

    fn names<'a>(page: &Page<'a>) -> [&'a str; COLUMNS] {
        page.columns.map(|c| c.name)
    }

    #[test]
    fn the_columns_are_the_four_days_from_today() {
        let p = page(MONDAY, 4, &[], 0).unwrap();
        assert_eq!(names(&p), ["Today", "Tomorrow", "Wed", "Thu"]);
        assert_eq!(covered(&p), [true; 4]);
    }

    #[test]
    fn data_a_day_old_leaves_the_fourth_day_not_known() {
        let yesterday = MONDAY.saturating_add(-1);
        let p = page(yesterday, 4, &[], 0).unwrap();
        assert_eq!(covered(&p), [true, true, true, false]);
        assert_eq!(names(&p)[3], "Thu");
    }

    #[test]
    fn data_fewer_days_than_four_leaves_the_rest_not_known() {
        let p = page(MONDAY, 2, &[], 0).unwrap();
        assert_eq!(covered(&p), [true, true, false, false]);
    }

    #[test]
    fn data_dated_ahead_leaves_the_first_days_not_known() {
        let p = page(MONDAY.saturating_add(1), 4, &[], 0).unwrap();
        assert_eq!(covered(&p), [false, true, true, true]);
        let p = page(MONDAY.saturating_add(5), 4, &[], 0).unwrap();
        assert_eq!(covered(&p), [false; 4]);
    }

    #[test]
    fn stale_or_no_data_gives_no_page() {
        assert!(page(MONDAY.saturating_add(-2), 4, &[], 0).is_none());
        assert!(view(None, None, None, &UTC, at(0, 10, 0), ROOM, LINE).is_none());
    }

    #[test]
    fn the_day_changes_with_the_zone_not_with_utc() {
        let ahead = TimeZone {
            offset_s: 3 * 3600,
            next: None,
        };
        let calendar = calendar(MONDAY, 4, &[], 0);
        // 22:00Z on Monday is 01:00 on Tuesday in the house.
        let p = view(
            Some(&calendar),
            None,
            None,
            &ahead,
            at(0, 22, 0),
            ROOM,
            LINE,
        )
        .unwrap();
        assert_eq!(covered(&p), [true, true, true, false]);
        assert_eq!(names(&p)[2], "Thu");
    }

    fn range(events: Vec<Event<'_>>) -> (u8, u8) {
        let p = shown(events);
        (p.hours.first, p.hours.end)
    }

    #[test]
    fn the_hours_are_8_to_20_unless_events_widen_them() {
        assert_eq!(range(vec![]), (8, 20));
        assert_eq!(range(vec![timed(at(0, 9, 0), 60, "")]), (8, 20));
        // Starts before 8 start the range at that hour.
        assert_eq!(range(vec![timed(at(1, 6, 45), 30, "")]), (6, 20));
        assert_eq!(range(vec![timed(at(0, 0, 0), 30, "")]), (0, 20));
        // The latest end counts, rounded up to the hour.
        assert_eq!(range(vec![timed(at(0, 19, 0), 195, "")]), (8, 23));
        assert_eq!(range(vec![timed(at(0, 19, 0), 180, "")]), (8, 22));
        // A start counts for an hour, and an event of no length too.
        assert_eq!(range(vec![timed(at(2, 21, 30), 0, "")]), (8, 23));
        assert_eq!(range(vec![timed(at(2, 19, 0), 5, "")]), (8, 20));
        assert_eq!(range(vec![timed(at(2, 20, 0), 5, "")]), (8, 21));
    }

    #[test]
    fn the_hours_stop_at_24() {
        assert_eq!(range(vec![timed(at(0, 23, 30), 10, "")]), (8, 24));
        assert_eq!(range(vec![timed(at(0, 22, 0), 120, "")]), (8, 24));
        assert_eq!(
            range(vec![
                timed(at(0, 0, 0), 15, ""),
                timed(at(0, 23, 59), 0, "")
            ]),
            (0, 24)
        );
    }

    #[test]
    fn a_part_cut_at_midnight_or_carried_over_widens_the_range_only_by_what_is_on_the_day() {
        // The second day's part, from midnight to 02:00, is not an early start.
        assert_eq!(range(vec![timed(at(0, 21, 0), 300, "")]), (8, 22));
        // 18:00 to 06:00: its start plus an hour, and its end the next morning, are both inside
        // the default.
        assert_eq!(range(vec![timed(at(0, 18, 0), 720, "")]), (8, 20));
        // 19:00 to 23:00 the next day: the carried part's end must show.
        assert_eq!(range(vec![timed(at(0, 19, 0), 28 * 60, "")]), (8, 23));
        // Over three days: the middle day is the band, the parts at its ends do not widen.
        assert_eq!(range(vec![timed(at(0, 12, 0), 48 * 60, "")]), (8, 20));
    }

    #[test]
    fn an_event_that_covers_a_day_does_not_widen_the_range() {
        assert_eq!(range(vec![timed(at(1, 0, 0), 24 * 60, "")]), (8, 20));
        assert_eq!(range(vec![all_day(0, 1, "")]), (8, 20));
    }

    #[test]
    fn an_event_that_ends_at_midnight_ends_at_24() {
        assert_eq!(range(vec![timed(at(0, 22, 0), 120, "")]), (8, 24));
    }

    #[test]
    fn the_range_ignores_days_the_data_does_not_cover() {
        let events = [timed(at(3, 6, 0), 60, "")];
        let p = page(MONDAY, 3, &events, 0).unwrap();
        assert_eq!((p.hours.first, p.hours.end), (8, 20));
    }

    #[test]
    fn an_hour_is_what_the_design_tabulates() {
        let px = |count: u8| Hours::fitted((0, count), ROOM).px;
        let table = [
            (12, 88),
            (13, 80),
            (14, 76),
            (15, 72),
            (16, 68),
            (18, 60),
            (20, 52),
            (24, 44),
        ];
        for (count, want) in table {
            assert_eq!(px(count), want, "{count} hours");
        }
        let top = |count: u8| 1372 - Hours::fitted((0, count), ROOM).height();
        assert_eq!([top(12), top(13), top(14), top(24)], [316, 332, 308, 316]);
    }

    #[test]
    fn every_hour_count_has_whole_quarter_hours_and_holds_a_line() {
        for count in 1..=24 {
            let hours = Hours::fitted((0, count), ROOM);
            assert_eq!(hours.px % 4, 0, "{count}");
            assert!(hours.px >= LINE, "{count}: {}", hours.px);
            assert!(hours.height() <= ROOM, "{count}");
        }
    }

    fn bars<'a>(page: &Page<'a>) -> Vec<(&'a str, u8, u8, u8)> {
        page.band
            .bars()
            .map(|b| (b.title, b.columns.0, b.columns.1, b.row))
            .collect()
    }

    fn more(page: &Page<'_>) -> [usize; COLUMNS] {
        page.band.more.map(|m| m.map_or(0, |m| m.count))
    }

    #[test]
    fn a_band_event_is_a_bar_across_its_days() {
        let p = shown(vec![all_day(0, 1, "a"), all_day(1, 3, "b")]);
        assert_eq!(bars(&p), [("a", 0, 0, 0), ("b", 1, 3, 0)]);
        assert_eq!(more(&p), [0; 4]);
    }

    #[test]
    fn a_bar_is_cut_to_the_columns() {
        let p = shown(vec![all_day(-2, 4, "before"), all_day(2, 9, "after")]);
        assert_eq!(bars(&p), [("before", 0, 1, 0), ("after", 2, 3, 0)]);
    }

    #[test]
    fn a_timed_event_covering_whole_days_is_a_bar_on_those_days() {
        // Monday 12:00 to Thursday 12:00: Tuesday and Wednesday are whole.
        let p = shown(vec![timed(at(0, 12, 0), 72 * 60, "trip")]);
        assert_eq!(bars(&p), [("trip", 1, 2, 0)]);
        let p = shown(vec![timed(at(1, 0, 0), 24 * 60, "day")]);
        assert_eq!(bars(&p), [("day", 1, 1, 0)]);
        let p = shown(vec![timed(at(1, 0, 0), 24 * 60 - 1, "almost")]);
        assert_eq!(bars(&p), []);
    }

    #[test]
    fn bars_take_the_first_row_that_fits() {
        // By the wire's order: w, which has two days, then a and b.
        let p = shown(vec![
            all_day(1, 1, "a"),
            all_day(0, 2, "w"),
            all_day(2, 1, "b"),
        ]);
        assert_eq!(bars(&p), [("w", 0, 1, 0), ("a", 1, 1, 1), ("b", 2, 2, 0)]);
        assert_eq!(more(&p), [0; 4]);
    }

    #[test]
    fn a_third_event_on_a_day_leaves_one_bar_and_a_count() {
        let p = shown(vec![
            all_day(0, 1, "a"),
            all_day(0, 1, "b"),
            all_day(0, 1, "c"),
        ]);
        assert_eq!(bars(&p), [("a", 0, 0, 0)]);
        assert_eq!(more(&p), [2, 0, 0, 0]);
    }

    #[test]
    fn events_the_add_on_did_not_send_are_in_the_count() {
        let events = [all_day(0, 1, "a")];
        let p = page(MONDAY, 4, &events, 3).unwrap();
        assert_eq!(bars(&p), [("a", 0, 0, 0)]);
        assert_eq!(more(&p), [3; 4]);
        // Two bars would take the row the count needs.
        let events = [all_day(0, 1, "a"), all_day(0, 1, "b")];
        let p = page(MONDAY, 1, &events, 1).unwrap();
        assert_eq!(bars(&p), [("a", 0, 0, 0)]);
        assert_eq!(more(&p), [2, 0, 0, 0]);
    }

    #[test]
    fn a_bar_with_no_row_to_fit_is_counted_on_its_days() {
        // The timed whole-day event comes last and finds a row taken at each of its days.
        let p = shown(vec![
            all_day(0, 1, "a"),
            all_day(1, 1, "b"),
            all_day(1, 1, "c"),
            timed(at(0, 0, 0), 48 * 60, "y"),
        ]);
        assert_eq!(bars(&p), [("a", 0, 0, 0), ("b", 1, 1, 0)]);
        assert_eq!(more(&p), [1, 2, 0, 0]);
    }

    #[test]
    fn an_empty_title_is_the_packs_no_title_text() {
        let p = shown(vec![all_day(0, 1, " ")]);
        assert_eq!(bars(&p)[0].0, text(None, Key::PackCalendarNoTitle));
    }

    /// A small deterministic generator.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) % n
        }
    }

    #[test]
    fn bars_and_counts_make_each_days_band_events_over_generated_days() {
        let titles: Vec<String> = (0..60).map(|n| format!("e{n}")).collect();
        let mut rng = Rng(7);
        for round in 0..600 {
            let zone = [UTC, SPRING, FALL][round % 3];
            let n = rng.below(14) as usize;
            let events = (0..n)
                .map(|k| {
                    let title = titles[k].as_str();
                    if rng.below(2) == 0 {
                        all_day(rng.below(8) as i64 - 3, 1 + rng.below(6) as u16, title)
                    } else {
                        let day = rng.below(6) as i64 - 1;
                        // A third start at a local midnight, so whole days are covered.
                        let start = if rng.below(3) == 0 {
                            zone.day_start(MONDAY.saturating_add(day))
                        } else {
                            at(day, 0, 0) + rng.below(1440) as i64 * 60
                        };
                        timed(
                            start,
                            [0, 30, 600, 1380, 1440, 1500, 2000, 3000][rng.below(8) as usize],
                            title,
                        )
                    }
                })
                .collect();
            let events = sorted(events);
            let days = 1 + rng.below(4) as u8;
            let unsent = rng.below(3) as u16;
            let first = MONDAY.saturating_add(rng.below(3) as i64 - 1);
            let calendar = calendar_in(&zone, first, days, &events, unsent);
            let Some(p) = view(Some(&calendar), None, None, &zone, at(0, 10, 0), ROOM, LINE) else {
                continue;
            };
            let shift = MONDAY.days_since(first);
            for c in 0..COLUMNS {
                let band = usize::try_from(shift + c as i64)
                    .ok()
                    .filter(|i| *i < usize::from(days))
                    .map_or(0, |i| {
                        // The day's bounds by the zone's clock, not by a fixed length.
                        let date = first.saturating_add(i as i64);
                        let (from, to) =
                            (zone.day_start(date), zone.day_start(date.saturating_add(1)));
                        let whole = calendar.day_events(i, zone).filter(|e| match e.when {
                            When::AllDay { .. } => true,
                            When::Timed {
                                start,
                                duration_min,
                            } => {
                                let end = start + i64::from(duration_min) * 60;
                                duration_min > 0 && start <= from && end >= to
                            }
                        });
                        whole.count() + usize::from(unsent)
                    });
                let on = |b: &Bar<'_>| (b.columns.0..=b.columns.1).contains(&(c as u8));
                let drawn = p.band.bars().filter(on).count();
                assert_eq!(drawn + more(&p)[c], band, "round {round} column {c}");
                assert!(drawn <= BAND_ROWS);
                assert!(
                    p.band
                        .bars()
                        .filter(on)
                        .map(|b| b.row)
                        .all(|r| usize::from(r) < BAND_ROWS)
                );
                let rows: Vec<u8> = p.band.bars().filter(on).map(|b| b.row).collect();
                assert!(
                    rows.iter().enumerate().all(|(k, r)| !rows[..k].contains(r)),
                    "round {round}"
                );
                // A column that has a count keeps its second row for it.
                if more(&p)[c] > 0 {
                    assert!(
                        p.band.bars().filter(on).all(|b| b.row == 0),
                        "round {round}"
                    );
                }
            }
            assert!(p.band.bars().count() <= BARS_MAX);
            let h = p.hours;
            assert!(h.first <= 8 && h.end >= 20 && h.end <= 24, "round {round}");
            assert_eq!(h.px % 4, 0);
        }
    }

    /// A box as `(top, bottom, lane, half)`.
    type Shape = (u16, u16, u8, bool);

    fn shapes(day: &Day<'_>) -> Vec<Shape> {
        day.blocks()
            .iter()
            .map(|b| (b.top, b.bottom, b.lane, b.half))
            .collect()
    }

    /// Today's boxes, for events within the default 8 to 20: an hour is 88 px.
    fn lanes(events: Vec<Event<'_>>) -> Vec<Shape> {
        shapes(&shown(events).day(0).unwrap())
    }

    fn entry<'a>(day: &Day<'a>, n: usize) -> Entry<'a> {
        match day.blocks()[n].body {
            Body::Event(e) => e,
            Body::More(_) => panic!("box {n} is a count"),
        }
    }

    fn count(day: &Day<'_>, n: usize) -> usize {
        match day.blocks()[n].body {
            Body::More(m) => m.count,
            Body::Event(_) => panic!("box {n} is an event"),
        }
    }

    #[test]
    fn back_to_back_events_stack_in_one_lane() {
        let m = |h, min, t| timed(at(0, h, min), 30, t);
        let got = lanes(vec![m(9, 0, "a"), m(9, 30, "b"), m(10, 0, "c")]);
        assert_eq!(
            got,
            [
                (88, 132, 0, false),
                (132, 176, 0, false),
                (176, 220, 0, false)
            ]
        );
    }

    #[test]
    fn overlapping_events_go_side_by_side_at_half_width() {
        let got = lanes(vec![
            timed(at(0, 9, 0), 60, "a"),
            timed(at(0, 9, 30), 60, "b"),
        ]);
        assert_eq!(got, [(88, 176, 0, true), (132, 220, 1, true)]);
    }

    #[test]
    fn a_chain_of_overlaps_is_one_group_and_the_next_event_is_not_in_it() {
        let got = lanes(vec![
            timed(at(0, 9, 0), 60, "a"),
            timed(at(0, 9, 30), 60, "b"),
            timed(at(0, 10, 0), 60, "c"),
            timed(at(0, 12, 0), 30, "d"),
        ]);
        assert_eq!(
            got,
            [
                (88, 176, 0, true),
                (132, 220, 1, true),
                (176, 264, 0, true),
                (352, 396, 0, false)
            ]
        );
    }

    #[test]
    fn a_third_event_at_the_same_time_makes_the_second_lanes_box_a_count() {
        let p = shown(vec![
            timed(at(0, 9, 0), 120, "a"),
            timed(at(0, 9, 0), 120, "b"),
            timed(at(0, 9, 30), 30, "c"),
            timed(at(0, 11, 30), 30, "z"),
        ]);
        let day = p.day(0).unwrap();
        assert_eq!(entry(&day, 0).title, "a");
        assert_eq!(count(&day, 1), 3 - 1);
        assert_eq!(
            shapes(&day),
            [(88, 264, 0, true), (88, 264, 1, true), (308, 352, 0, false)]
        );
        // One more joins the count, and it reaches the latest bottom of what it holds.
        let p = shown(vec![
            timed(at(0, 9, 0), 60, "a"),
            timed(at(0, 9, 0), 60, "b"),
            timed(at(0, 9, 30), 30, "c"),
            timed(at(0, 9, 45), 90, "d"),
        ]);
        let day = p.day(0).unwrap();
        assert_eq!((count(&day, 1), day.blocks()[1].bottom), (3, 286));
    }

    #[test]
    fn very_short_and_zero_length_events_are_one_line() {
        // 5 minutes is 7 px; the next starts 7 px later and goes beside it.
        let got = lanes(vec![timed(at(0, 9, 0), 5, "a"), timed(at(0, 9, 5), 5, "b")]);
        assert_eq!(got, [(88, 132, 0, true), (95, 139, 1, true)]);
        assert_eq!(
            lanes(vec![timed(at(0, 10, 0), 0, "z")]),
            [(176, 220, 0, false)]
        );
    }

    #[test]
    fn a_part_carried_over_starts_at_the_top_and_one_cut_at_midnight_ends_at_the_bottom() {
        let p = shown(vec![
            timed(at(-1, 23, 0), 11 * 60, "night"),
            timed(at(0, 9, 0), 60, "a"),
        ]);
        let day = p.day(0).unwrap();
        // Until 10:00: two hours of 88 px.
        assert_eq!(shapes(&day), [(0, 176, 0, true), (88, 176, 1, true)]);
        assert!(entry(&day, 0).from_before && !entry(&day, 0).past_midnight);
        let p = shown(vec![timed(at(0, 22, 0), 240, "late")]);
        let day = p.day(0).unwrap();
        assert_eq!((p.hours.first, p.hours.end), (8, 23));
        let height = p.hours.height();
        assert_eq!(height, 1080);
        assert_eq!(shapes(&day), [(1008, height, 0, false)]);
        assert!(entry(&day, 0).past_midnight && !entry(&day, 0).from_before);
    }

    #[test]
    fn a_carried_part_that_ended_before_the_first_hour_is_one_line_at_the_top() {
        let p = shown(vec![timed(at(-1, 22, 0), 240, "night")]);
        assert_eq!(shapes(&p.day(0).unwrap()), [(0, 44, 0, false)]);
    }

    #[test]
    fn a_box_that_would_pass_the_bottom_moves_up_to_end_on_it() {
        let p = shown(vec![
            timed(at(0, 23, 50), 5, "a"),
            timed(at(0, 23, 55), 0, "b"),
        ]);
        let h = p.hours.height();
        assert_eq!(h, 1088);
        // Both move up to the same place, so the second goes beside the first.
        assert_eq!(
            shapes(&p.day(0).unwrap()),
            [(h - 44, h, 0, true), (h - 44, h, 1, true)]
        );
    }

    #[test]
    fn a_tentative_event_and_its_title_are_kept() {
        let mut e = timed(at(0, 9, 0), 30, "t");
        e.tentative = true;
        let day = shown(vec![e, timed(at(0, 12, 0), 30, " ")]).day(0).unwrap();
        assert!(entry(&day, 0).tentative);
        assert_eq!(entry(&day, 1).title, text(None, Key::PackCalendarNoTitle));
    }

    /// The page for events at `now`, in `zone`.
    fn page_in<'a>(zone: &TimeZone, events: &'a [Event<'a>], now: UtcSeconds) -> Page<'a> {
        let calendar = calendar(MONDAY, 4, events, 0);
        view(Some(&calendar), None, None, zone, now, ROOM, LINE).unwrap()
    }

    #[test]
    fn a_box_is_past_from_the_first_5_minute_mark_at_or_after_its_end() {
        let events = Box::leak(Box::new([timed(at(0, 9, 0), 32, "a")]));
        let past = |h, m, s| {
            let p = page_in(&UTC, events, at(0, h, m) + s);
            p.day(0).unwrap().blocks()[0].past
        };
        assert!(!past(9, 34, 59));
        assert!(past(9, 35, 0));
        assert!(!past(9, 0, 0));
        // An end on a mark is over on it.
        let events = Box::leak(Box::new([timed(at(0, 9, 0), 30, "a")]));
        assert!(
            !page_in(&UTC, events, at(0, 9, 29) + 59)
                .day(0)
                .unwrap()
                .blocks()[0]
                .past
        );
        assert!(page_in(&UTC, events, at(0, 9, 30)).day(0).unwrap().blocks()[0].past);
        // By the house's clock, which here is 3 minutes ahead of the UTC marks.
        let odd = TimeZone {
            offset_s: 3 * 60,
            next: None,
        };
        let events = Box::leak(Box::new([timed(at(0, 9, 0), 32, "a")]));
        // 09:32 UTC is 09:35 local, a mark.
        assert!(page_in(&odd, events, at(0, 9, 32)).day(0).unwrap().blocks()[0].past);
        assert!(!page_in(&odd, events, at(0, 9, 31)).day(0).unwrap().blocks()[0].past);
    }

    #[test]
    fn marks_go_by_the_local_seconds_of_the_zone() {
        let odd = TimeZone {
            offset_s: 30,
            next: None,
        };
        // 09:32:00Z is 09:32:30 local, after the 09:30:00 local mark, which is 09:29:30Z.
        assert_eq!(mark_at(&odd, at(0, 9, 32)), at(0, 9, 29) + 30);
        assert_eq!(mark_at_or_after(&odd, at(0, 9, 29) + 30), at(0, 9, 29) + 30);
        assert_eq!(mark_at_or_after(&odd, at(0, 9, 30)), at(0, 9, 34) + 30);
        assert_eq!(mark_at(&UTC, at(0, 9, 34) + 59), at(0, 9, 30));
    }

    #[test]
    fn the_now_line_is_at_the_mark_in_todays_column_within_the_hours() {
        let y = |h, m| page_in(&UTC, &[], at(0, h, m)).now_y();
        // 10:05 is 125 minutes into the grid.
        assert_eq!(y(10, 7), Some(125 * 88 / 60));
        assert_eq!(y(10, 5), y(10, 9));
        assert_eq!(y(8, 0), Some(0));
        assert_eq!(y(7, 59), None);
        assert_eq!(y(19, 59), Some(715 * 88 / 60));
        assert_eq!(y(20, 0), None);
        // Today not covered: dated ahead.
        let calendar = calendar(MONDAY.saturating_add(1), 4, &[], 0);
        let p = view(Some(&calendar), None, None, &UTC, at(0, 10, 0), ROOM, LINE).unwrap();
        assert_eq!(p.now_y(), None);
    }

    #[test]
    fn the_page_changes_at_the_next_mark_while_it_shows_time_and_else_at_midnight() {
        let next = |h, m, s| {
            let now = at(0, h, m) + s;
            let at = page_in(&UTC, &[], now).changes_at();
            (at.0 - now.0, at)
        };
        assert_eq!(next(10, 7, 0).0, 3 * 60);
        assert_eq!(next(10, 5, 0).0, 5 * 60);
        // Before the hours, the first hour; after them, midnight.
        assert_eq!(next(6, 3, 0).0, 117 * 60);
        assert_eq!(next(20, 1, 0).1, at(1, 0, 0));
        // An event of today that has not ended does not wake the page before its time.
        let events = [timed(at(0, 9, 0), 60, "a")];
        assert_eq!(
            page_in(&UTC, &events, at(0, 6, 3)).changes_at(),
            at(0, 8, 0)
        );
        // An event that runs past midnight never becomes past today.
        let events = [timed(at(0, 22, 0), 240, "late")];
        let p = page_in(&UTC, &events, at(0, 23, 10));
        assert_eq!(p.hours.end, 23);
        assert_eq!(p.changes_at(), at(1, 0, 0));
        // An event that ends today thins its bar at the mark at or after its end.
        let events = [timed(at(0, 9, 0), 62, "a")];
        assert_eq!(
            page_in(&UTC, &events, at(0, 20, 1)).changes_at(),
            at(1, 0, 0)
        );
        let events = [timed(at(0, 21, 0), 62, "a")];
        assert_eq!(
            page_in(&UTC, &events, at(0, 20, 1)).changes_at(),
            at(0, 20, 5)
        );
        let events = [timed(at(0, 19, 0), 62, "a")];
        assert_eq!(
            page_in(&UTC, &events, at(0, 19, 1)).changes_at(),
            at(0, 19, 5)
        );
    }

    #[test]
    fn a_23_hour_day_is_placed_by_the_wall_clock() {
        // 01:30Z to 02:30Z is 01:30 to 03:30 by the wall clock.
        let events = [timed(at(0, 1, 30), 60, "a")];
        let p = page_in(&SPRING, &events, at(0, 0, 10));
        assert_eq!(p.hours.first, 1);
        assert_eq!(
            shapes(&p.day(0).unwrap()),
            [(30 * p.hours.px / 60, 150 * p.hours.px / 60, 0, false)]
        );
        // The last 30 minutes of the day end at its bottom.
        let events = [timed(at(0, 22, 30), 30, "z")];
        let p = page_in(&SPRING, &events, at(0, 0, 10));
        let (_, bottom, _, _) = shapes(&p.day(0).unwrap())[0];
        assert_eq!(bottom, p.hours.height());
    }

    #[test]
    fn a_25_hour_day_with_a_repeated_hour_keeps_boxes_apart() {
        // 00:30Z is 01:30 local, 01:15Z is 01:15 local again; the second sorts first by top.
        let events = sorted(vec![
            timed(at(0, 0, 30), 30, "first"),
            timed(at(0, 1, 15), 30, "second"),
        ]);
        let p = page_in(&FALL, &events, at(0, 0, 10));
        let day = p.day(0).unwrap();
        assert_eq!(entry(&day, 0).title, "second");
        assert_eq!(entry(&day, 1).title, "first");
        assert_eq!(shapes(&day).iter().map(|b| b.2).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_day_filled_with_hours_in_two_lanes_has_48_boxes_and_no_more() {
        let titles: Vec<String> = (0..50).map(|n| format!("e{n}")).collect();
        // Over 24 hours an hour is 44 px, a line.
        let slot = |k: usize| at(0, k as i64 / 2, 0);
        let mut events: Vec<_> = (0..48).map(|k| timed(slot(k), 60, &titles[k])).collect();
        let p = shown(events.clone());
        let day = p.day(0).unwrap();
        assert_eq!(day.blocks().len(), BLOCKS_MAX);
        assert!(
            day.blocks()
                .iter()
                .all(|b| matches!(b.body, Body::Event(_)))
        );
        events.push(timed(slot(20), 60, &titles[49]));
        let day = shown(events).day(0).unwrap();
        assert_eq!(day.blocks().len(), BLOCKS_MAX);
        assert_eq!(count(&day, 21), 2);
    }

    /// The count of timed parts of `column`'s day, from the events' instants and the day's
    /// bounds alone: the events on the day that are not whole-day or all-day.
    fn timed_parts(p: &Page<'_>, column: usize) -> usize {
        let Some(i) = p.days.index(column) else {
            return 0;
        };
        let date = p.days.calendar.date.saturating_add(i as i64);
        let zone = p.days.zone;
        let (from, to) = (zone.day_start(date), zone.day_start(date.saturating_add(1)));
        p.days
            .calendar
            .day_events(i, zone)
            .filter(|e| match e.when {
                When::AllDay { .. } => false,
                When::Timed {
                    start,
                    duration_min,
                } => {
                    let end = start + i64::from(duration_min) * 60;
                    !(duration_min > 0 && start <= from && end >= to)
                }
            })
            .count()
    }

    fn overlap(a: &Block<'_>, b: &Block<'_>) -> bool {
        a.top < b.bottom && b.top < a.bottom
    }

    /// A page of generated events, starting on a quarter hour so that many collide.
    fn generated<'a>(
        rng: &mut Rng,
        titles: &'a [String],
        zone: &TimeZone,
    ) -> (Vec<Event<'a>>, UtcSeconds) {
        let n = rng.below(70) as usize;
        // Half the days are crowded with half-hour slots.
        let dense = rng.below(2) == 0;
        let events = (0..n)
            .map(|k| {
                let (day, hour, slots, step) = if dense {
                    (0, 8, 24, 1800)
                } else {
                    (rng.below(5) as i64 - 1, 0, 96, 900)
                };
                let start = at(day, hour, 0) + rng.below(slots) as i64 * step;
                // Some starts fall in or beside a clock change's skipped or repeated hour.
                let start = match zone.next {
                    Some(change) if rng.below(2) == 0 => {
                        change.at + (rng.below(25) as i64 - 12) * 900
                    }
                    _ => start,
                };
                let minutes = [0, 5, 30, 30, 60, 90, 600, 1500][rng.below(8) as usize];
                timed(start, minutes, titles[k].as_str())
            })
            .collect();
        (
            sorted(events),
            at(0, 0, 0) + rng.below(1440) as i64 * 60 + rng.below(60) as i64,
        )
    }

    #[test]
    fn boxes_never_overlap_and_every_part_is_drawn_or_counted_over_generated_days() {
        let titles: Vec<String> = (0..80).map(|n| format!("e{n}")).collect();
        let mut rng = Rng(11);
        let mut most = 0;
        for round in 0..300 {
            let zone = [UTC, SPRING, FALL][round % 3];
            let (events, now) = generated(&mut rng, &titles, &zone);
            let p = page_in(&zone, &events, now);
            let h = p.hours.height();
            for c in 0..COLUMNS {
                let Some(day) = p.day(c) else {
                    assert!(!p.columns[c].covered);
                    continue;
                };
                let again = page_in(&zone, &events, now);
                assert_eq!(Some(day), again.day(c), "same input, same output");
                let blocks = day.blocks();
                most = most.max(blocks.len());
                assert!(blocks.len() <= BLOCKS_MAX, "round {round}");
                let held: usize = blocks
                    .iter()
                    .map(|b| match b.body {
                        Body::Event(_) => 1,
                        Body::More(m) => m.count,
                    })
                    .sum();
                assert_eq!(held, timed_parts(&p, c), "round {round} column {c}");
                for (k, a) in blocks.iter().enumerate() {
                    assert!(a.top < a.bottom && a.bottom <= h, "round {round}: {a:?}");
                    assert!(a.bottom - a.top >= LINE, "round {round}: {a:?}");
                    assert!(a.lane < 2 && (a.lane == 0 || a.half));
                    for b in &blocks[k + 1..] {
                        if overlap(a, b) {
                            assert!(a.lane != b.lane && a.half && b.half, "round {round}");
                        }
                    }
                }
            }
        }
        assert!(most > 10, "the sweep reaches full days: {most}");
    }

    /// What the page shows: its boxes, now line and column names.
    #[allow(clippy::type_complexity)]
    fn look<'a>(p: &Page<'a>) -> (Vec<Option<Day<'a>>>, Option<u16>, [Column<'a>; COLUMNS]) {
        (
            (0..COLUMNS).map(|c| p.day(c)).collect(),
            p.now_y(),
            p.columns,
        )
    }

    #[test]
    fn the_page_does_not_look_different_before_changes_at_over_generated_days() {
        let titles: Vec<String> = (0..80).map(|n| format!("e{n}")).collect();
        let mut rng = Rng(5);
        for round in 0..120 {
            let zone = [UTC, SPRING, FALL][round % 3];
            let (events, now) = generated(&mut rng, &titles, &zone);
            let events: Vec<_> = events.into_iter().take(12).collect();
            let p = page_in(&zone, &events, now);
            let at = p.changes_at();
            assert!(at > now, "round {round}");
            let before = look(&p);
            let mut t = now;
            while t < at {
                assert_eq!(
                    look(&page_in(&zone, &events, t)),
                    before,
                    "round {round} at {t}"
                );
                t = (t + 61).min(at - 1).max(t + 1);
            }
        }
    }

    #[test]
    fn the_page_looks_different_at_changes_at_unless_it_is_midnight_or_an_offset_change() {
        let titles: Vec<String> = (0..80).map(|n| format!("e{n}")).collect();
        let mut rng = Rng(9);
        for round in 0..300 {
            let zone = [UTC, SPRING, FALL][round % 3];
            let (events, now) = generated(&mut rng, &titles, &zone);
            let events: Vec<_> = events.into_iter().take(12).collect();
            let at = page_in(&zone, &events, now).changes_at();
            if at == zone.next_day_start(now) || zone.next.is_some_and(|c| c.at == at) {
                continue;
            }
            let before = look(&page_in(&zone, &events, at - 1));
            assert_ne!(
                look(&page_in(&zone, &events, at)),
                before,
                "round {round} at {at}"
            );
        }
    }
}

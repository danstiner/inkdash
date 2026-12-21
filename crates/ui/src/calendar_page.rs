//! What the calendar page says: its four days, the hours it shows and its all-day band. No
//! drawing, and no lanes yet.

use localepack::Strings;
use protocol::calendar::{Calendar, DAYS_MAX, Event, When};
use protocol::{Date, Locale, TimeZone, UtcSeconds};

use crate::calendar::{self, More};
use crate::days;
use crate::strings::{Key, text};

/// The page at `now`, with `room` px for the hour grid, or `None` when there is nothing it may
/// show: no calendar, or one gone stale.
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
) -> Option<Page<'a>> {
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
    })
}

/// The page: its columns, one hour range for all of them, and the all-day band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page<'a> {
    pub columns: [Column<'a>; COLUMNS],
    pub hours: Hours,
    pub band: Band<'a>,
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
                let Part::Timed { begins, ends } = Part::of(&event, span, &self.zone) else {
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
    if event.title.trim().is_empty() {
        text(pack, Key::PackCalendarNoTitle)
    } else {
        event.title
    }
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
        view(Some(&calendar), None, None, &UTC, at(0, 10, 0), ROOM)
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
        assert!(view(None, None, None, &UTC, at(0, 10, 0), ROOM).is_none());
    }

    #[test]
    fn the_day_changes_with_the_zone_not_with_utc() {
        let ahead = TimeZone {
            offset_s: 3 * 3600,
            next: None,
        };
        let calendar = calendar(MONDAY, 4, &[], 0);
        // 22:00Z on Monday is 01:00 on Tuesday in the house.
        let p = view(Some(&calendar), None, None, &ahead, at(0, 22, 0), ROOM).unwrap();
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
            let Some(p) = view(Some(&calendar), None, None, &zone, at(0, 10, 0), ROOM) else {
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
}

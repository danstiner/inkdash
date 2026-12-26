//! What the calendar widget's lists say: TODAY and, when there is room, TOMORROW. No drawing.

use std::fmt;

use localepack::Strings;
use protocol::calendar::{Calendar, Event, When};
use protocol::{TimeZone, UtcSeconds};

use crate::days;
use crate::empty_day::{self, Quote};
use crate::strings::{Key, text};

/// What the lists say at `now`, for a widget with `rows` rows below its TODAY label, of which an
/// empty day's quote and its author take `quote_rows`, or `None`
/// when there is nothing it may show: no calendar, or one gone stale.
///
/// A day with no events says so in one row. When tomorrow has none to list either, the day's
/// quote follows, where its rows fit under that row.
///
/// A day of the calendar is the local date at `now` plus its index, so the days are placed by
/// date arithmetic alone. A calendar that does not cover today gives an empty TODAY.
///
/// Today's rows run in the order of the wire: all-day events, then timed ones by start. When
/// they run out, events that are over give up their rows, those that ended first and only as
/// many as needed, and if that is not enough the last row is a [`More`]. An event is over from
/// the first local hour boundary at or after its end, so the list changes at most once an hour,
/// and an event that has given up its row never gets it back. TOMORROW
/// follows only when all of today's events are listed and its label and a row still fit, so
/// today never gives up a row for it.
///
/// Nothing is allocated.
pub fn view<'a>(
    calendar: Option<&Calendar<'a>>,
    zone: &TimeZone,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
    rows: usize,
    quote_rows: usize,
) -> Option<View<'a>> {
    let calendar = fresh(calendar, zone, now)?;
    let rows = rows.min(LINES_MAX);
    let mut today = List::new(text(pack, Key::PackCalendarToday));
    let Some(i) = today_in(&calendar, zone, now) else {
        return Some(View {
            today,
            tomorrow: None,
        });
    };
    let over_by = hour_before(zone, now);
    let plan = Plan::of(&calendar, i, zone, over_by, rows);
    if plan.count > 0 {
        plan.fill(&mut today, &calendar, i, zone, over_by, pack);
    } else if rows > 0 {
        today.push(Line::Nothing(text(pack, Key::PackCalendarNothing)));
    }
    let used = today.len;
    // Nothing of tomorrow is over, so it gives up no row.
    let tomorrow = (plan.is_whole() && rows >= used + 2 && i + 1 < usize::from(calendar.days))
        .then(|| {
            let room = rows - used - 1;
            let plan = Plan::of(&calendar, i + 1, zone, UtcSeconds::MIN, room);
            let mut list = List::new(text(pack, Key::PackCalendarTomorrow));
            plan.fill(&mut list, &calendar, i + 1, zone, UtcSeconds::MIN, pack);
            list
        })
        .filter(|list| list.len > 0);
    // The quote is shown only where all its rows are, under the line that says the day is empty.
    if plan.count == 0 && tomorrow.is_none() && rows > quote_rows {
        today.push(Line::Quote(empty_day::quote(pack, zone.date_at(now))));
    }
    Some(View { today, tomorrow })
}

/// The lists. TOMORROW is `None` when it has nothing to say or no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub today: List<'a>,
    pub tomorrow: Option<List<'a>>,
}

/// How many lines a list holds at most, and so the most rows a widget can have.
pub const LINES_MAX: usize = 32;

/// A label and the lines under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List<'a> {
    pub label: &'a str,
    lines: [Option<Line<'a>>; LINES_MAX],
    len: usize,
}

impl<'a> List<'a> {
    fn new(label: &'a str) -> Self {
        List {
            label,
            lines: [None; LINES_MAX],
            len: 0,
        }
    }

    fn push(&mut self, line: Line<'a>) {
        if let Some(slot) = self.lines.get_mut(self.len) {
            *slot = Some(line);
            self.len += 1;
        }
    }

    /// The lines, top to bottom.
    pub fn lines(&self) -> impl Iterator<Item = Line<'a>> + '_ {
        self.lines[..self.len].iter().flatten().copied()
    }
}

/// One line of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line<'a> {
    Event(Row<'a>),
    /// The last line of a list that ran out of rows.
    More(More<'a>),
    /// What a day with no events says.
    Nothing(&'a str),
    /// The quote of a day with no events when tomorrow has none either. It takes the rows the
    /// caller gives `view`, at the foot of the widget.
    Quote(Quote<'a>),
}

/// One event's row. Past and current events are not marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    pub lead: Lead,
    /// The event's title, or the pack's no-title text for an empty one.
    pub title: &'a str,
    /// The event is tentative. The widget does not draw it.
    pub tentative: bool,
    /// The pack's pattern for the end of an event that began on an earlier day: each `{}` is
    /// the time it ends.
    pub until: &'a str,
}

/// What stands before a title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lead {
    /// Nothing: an all-day event, or one that covers the whole day.
    None,
    /// The minute of the local day the event starts.
    Start(u16),
    /// The minute of the local day an event that began on an earlier day ends. It is written
    /// after the title, in the pack's `until` pattern.
    Until(u16),
}

/// How many items a list leaves out, written through [`Display`](fmt::Display) with the
/// pack's pattern: each `{}` is replaced by the number in ASCII digits. A pattern with no `{}`
/// is written as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct More<'a> {
    pattern: &'a str,
    /// At least 1. For a day's events: the day's count less the rows drawn for it, so the
    /// events that gave up their rows and those the add-on did not send.
    pub count: usize,
}

impl<'a> More<'a> {
    pub(crate) fn new(pattern: &'a str, count: usize) -> Self {
        More { pattern, count }
    }
}

impl fmt::Display for More<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, part) in self.pattern.split("{}").enumerate() {
            if i > 0 {
                write!(out, "{}", self.count)?;
            }
            out.write_str(part)?;
        }
        Ok(())
    }
}

/// When the view next changes by itself, after `now`: the next local midnight; going stale;
/// and, on a day whose rows are short even with every over event given up, the first local hour
/// boundary at or after the end of the earliest-ending event that is not over, listed or not,
/// as that is when another event may give up its row. It may name a time at which the view
/// turns out the same, but never one later than a change. `None` when there is nothing to
/// show. `rows` is as for [`view`].
pub fn changes_at(
    calendar: Option<&Calendar<'_>>,
    zone: &TimeZone,
    now: UtcSeconds,
    rows: usize,
) -> Option<UtcSeconds> {
    let calendar = fresh(calendar, zone, now)?;
    let rows = rows.min(LINES_MAX);
    let midnight = zone.next_day_start(now);
    let mut at = midnight.min(days::stale_at(calendar.date, zone));
    if let Some(i) = today_in(&calendar, zone, now) {
        let over_by = hour_before(zone, now);
        let plan = Plan::of(&calendar, i, zone, over_by, rows);
        if plan.short {
            let ends = entries(&calendar, i, zone, over_by)
                .filter(|entry| !entry.over)
                .filter_map(|entry| entry.end)
                .min();
            if let Some(end) = ends {
                at = at.min(hour_at_or_after(zone, end));
            }
        }
    }
    debug_assert!(at > now, "{at:?} is not after {now:?}");
    Some(at)
}

/// The calendar, unless it is absent or stale at `now`.
pub(crate) fn fresh<'a>(
    calendar: Option<&Calendar<'a>>,
    zone: &TimeZone,
    now: UtcSeconds,
) -> Option<Calendar<'a>> {
    calendar
        .filter(|c| now < days::stale_at(c.date, zone))
        .copied()
}

/// The index of today among the calendar's days, if it covers today.
fn today_in(calendar: &Calendar<'_>, zone: &TimeZone, now: UtcSeconds) -> Option<usize> {
    usize::try_from(days::today_index(calendar.date, zone, now))
        .ok()
        .filter(|i| *i < usize::from(calendar.days))
}

/// How one day's events share `rows` rows.
struct Plan {
    /// The day's events: those sent, or the day's count if that is more.
    count: usize,
    /// Every over event gives up its row and the rows are still too few, so an event that is
    /// not over yet will give up its row when it is.
    short: bool,
    /// How many over events give up their row, those that ended first.
    drops: usize,
    /// The last of those, by end and then place: the over events up to it give up their rows.
    cut: Option<(UtcSeconds, usize)>,
    /// How many events are listed after the drops.
    listed: usize,
    /// The count of the last row, if the list needs one.
    more: Option<usize>,
}

impl Plan {
    fn of(
        calendar: &Calendar<'_>,
        i: usize,
        zone: &TimeZone,
        over_by: UtcSeconds,
        rows: usize,
    ) -> Plan {
        let (sent, over) = entries(calendar, i, zone, over_by)
            .fold((0, 0), |(sent, over), entry| {
                (sent + 1, over + usize::from(entry.over))
            });
        let count = usize::from(calendar.event_counts[i]).max(sent);
        // Events the add-on left out cannot be listed, so they need the last row for a count.
        let left_out = count > sent;
        let need = (sent + usize::from(left_out)).saturating_sub(rows);
        let drops = need.min(over);
        let kept = sent - drops;
        // The dropped are the `drops` smallest by end, found one at a time.
        let mut cut = None;
        for _ in 0..drops {
            cut = entries(calendar, i, zone, over_by)
                .enumerate()
                .filter_map(|(place, entry)| entry.over.then_some((entry.end?, place)))
                .filter(|key| cut.is_none_or(|last| *key > last))
                .min();
        }
        // No rows, no lines, and no last row to count them in.
        let last_row = rows > 0 && (left_out || kept > rows);
        let listed = match rows {
            0 => 0,
            _ if last_row => kept.min(rows - 1),
            _ => kept,
        };
        Plan {
            count,
            short: need > drops,
            drops,
            cut,
            listed,
            more: last_row.then(|| count - listed),
        }
    }

    /// Whether every event of the day is listed.
    fn is_whole(&self) -> bool {
        self.drops == 0 && self.more.is_none()
    }

    /// The entries that keep a row, in order.
    fn listed<'a>(
        &self,
        calendar: &Calendar<'a>,
        i: usize,
        zone: &TimeZone,
        over_by: UtcSeconds,
    ) -> impl Iterator<Item = Entry<'a>> + use<'a> {
        let cut = self.cut;
        entries(calendar, i, zone, over_by)
            .enumerate()
            .filter(move |(place, entry)| {
                let dropped = entry
                    .end
                    .zip(cut)
                    .is_some_and(|(end, cut)| entry.over && (end, *place) <= cut);
                !dropped
            })
            .map(|(_, entry)| entry)
            .take(self.listed)
    }

    /// Puts the day's lines in `list`: its events, then the last row if it needs one.
    fn fill<'a>(
        &self,
        list: &mut List<'a>,
        calendar: &Calendar<'a>,
        i: usize,
        zone: &TimeZone,
        over_by: UtcSeconds,
        pack: Option<Strings<'a>>,
    ) {
        for entry in self.listed(calendar, i, zone, over_by) {
            list.push(Line::Event(entry.row(pack)));
        }
        if let Some(count) = self.more {
            list.push(Line::More(More {
                pattern: text(pack, Key::PackCalendarMore),
                count,
            }));
        }
    }
}

/// One event of a day, as the list needs it.
#[derive(Clone, Copy)]
struct Entry<'a> {
    title: &'a str,
    tentative: bool,
    /// A row with no time: an all-day event, or one that covers the day.
    whole_day: bool,
    lead: Lead,
    /// When the event ends, if it has a time.
    end: Option<UtcSeconds>,
    /// Its end is at or before the last hour boundary.
    over: bool,
}

impl<'a> Entry<'a> {
    /// The event on the day that runs from `from` to `to`, the next day's start.
    fn new(
        event: Event<'a>,
        (from, to): (UtcSeconds, UtcSeconds),
        zone: &TimeZone,
        over_by: UtcSeconds,
    ) -> Self {
        let (whole_day, lead, end) = match event.when {
            When::AllDay { .. } => (true, Lead::None, None),
            When::Timed {
                start,
                duration_min,
            } => {
                let end = start + i64::from(duration_min) * 60;
                if duration_min > 0 && start <= from && end >= to {
                    (true, Lead::None, None)
                } else if start < from {
                    (false, Lead::Until(zone.minute_of_day_at(end)), Some(end))
                } else {
                    (false, Lead::Start(zone.minute_of_day_at(start)), Some(end))
                }
            }
        };
        Entry {
            title: event.title,
            tentative: event.tentative,
            whole_day,
            lead,
            end,
            over: end.is_some_and(|end| end <= over_by),
        }
    }

    fn row(&self, pack: Option<Strings<'a>>) -> Row<'a> {
        let title = if self.title.trim().is_empty() {
            text(pack, Key::PackCalendarNoTitle)
        } else {
            self.title
        };
        Row {
            lead: self.lead,
            title,
            tentative: self.tentative,
            until: text(pack, Key::PackCalendarUntil),
        }
    }
}

/// The entries of day `i`, in the order of its rows: those with no time, then the timed ones
/// by start.
fn entries<'a>(
    calendar: &Calendar<'a>,
    i: usize,
    zone: &TimeZone,
    over_by: UtcSeconds,
) -> impl Iterator<Item = Entry<'a>> + use<'a> {
    let date = calendar.date.saturating_add(i as i64);
    let span = (zone.day_start(date), zone.day_start(date.saturating_add(1)));
    let (calendar, zone) = (*calendar, *zone);
    let pass = move |whole_day: bool| {
        calendar
            .day_events(i, zone)
            .map(move |event| Entry::new(event, span, &zone, over_by))
            .filter(move |entry| entry.whole_day == whole_day)
    };
    pass(true).chain(pass(false))
}

/// The last local hour boundary (`hh:00`) at or before `at`. A clock change that is not a whole
/// hour moves the boundaries, so one the change has passed over is not one.
fn hour_before(zone: &TimeZone, at: UtcSeconds) -> UtcSeconds {
    let mut at = at;
    loop {
        let before = at - into_hour(zone, at);
        if into_hour(zone, before) == 0 {
            return before;
        }
        // The change came between, so the boundary is by the offset before it.
        at = zone.next.map_or(before, |change| change.at - 1);
    }
}

/// The first local hour boundary at or after `at`.
fn hour_at_or_after(zone: &TimeZone, at: UtcSeconds) -> UtcSeconds {
    let mut at = at;
    loop {
        let after = at + (3600 - into_hour(zone, at)) % 3600;
        if into_hour(zone, after) == 0 {
            return after;
        }
        // The change came between, so look again from it, by the offset after it.
        at = match zone.next {
            Some(change) if change.at > at => change.at,
            _ => after,
        };
    }
}

/// The seconds from the last local hour boundary to `at`, by the offset in force at `at`.
fn into_hour(zone: &TimeZone, at: UtcSeconds) -> i64 {
    // Zones are a whole number of minutes from UTC, so the seconds are the same in UTC.
    i64::from(zone.minute_of_day_at(at) % 60) * 60 + at.0.rem_euclid(60)
}

#[cfg(test)]
mod tests {
    use protocol::TimeZoneChange;
    use protocol::calendar::{DAYS_MAX, Events};
    use protocol::{Date, write_time};

    use super::*;

    const DAY: i64 = 86_400;

    /// The rows an empty day's quote takes in the widget.
    const QUOTE_ROWS: usize = 5;

    /// A UTC date and time.
    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> UtcSeconds {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        UtcSeconds(((era * 146_097 + doe - 719_468) * 24 + h) * 3600 + min * 60)
    }

    /// The date of a UTC day.
    fn date(y: i64, m: i64, d: i64) -> Date {
        Date((utc(y, m, d, 0, 0).0 / DAY) as i32)
    }

    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    /// A zone a whole offset from UTC.
    fn zone(hours: i32) -> TimeZone {
        TimeZone {
            offset_s: hours * 3600,
            next: None,
        }
    }

    /// Five and a half hours ahead, with no change.
    fn half_hour() -> TimeZone {
        TimeZone {
            offset_s: 5 * 3600 + 1800,
            next: None,
        }
    }

    /// Five hours behind UTC; at 02:00 local on the 8th of March the clocks go forward to
    /// 03:00 (07:00Z), so that day has 23 hours.
    fn short_day() -> TimeZone {
        TimeZone {
            offset_s: -5 * 3600,
            next: Some(TimeZoneChange {
                at: utc(2026, 3, 8, 7, 0),
                offset_s: -4 * 3600,
            }),
        }
    }

    /// Ten and a half hours ahead; at 02:00 local on the 11th of June the clocks go forward by
    /// half an hour, to 02:30 and eleven hours ahead (15:30Z on the 10th).
    fn half_hour_change() -> TimeZone {
        TimeZone {
            offset_s: 10 * 3600 + 1800,
            next: Some(TimeZoneChange {
                at: utc(2026, 6, 10, 15, 30),
                offset_s: 11 * 3600,
            }),
        }
    }

    /// At 02:00 local on the 1st of November the clocks go back to 01:00 (06:00Z), so that day
    /// has 25 hours.
    fn long_day() -> TimeZone {
        TimeZone {
            offset_s: -4 * 3600,
            next: Some(TimeZoneChange {
                at: utc(2026, 11, 1, 6, 0),
                offset_s: -5 * 3600,
            }),
        }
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

    fn all_day(date: Date, days: u16, title: &str) -> Event<'_> {
        Event {
            when: When::AllDay { date, days },
            tentative: false,
            title,
        }
    }

    /// A calendar of `days` days from `first`, its counts what the events give.
    fn calendar<'a>(
        first: Date,
        days: u8,
        events: &'a [Event<'a>],
        zone: &TimeZone,
    ) -> Calendar<'a> {
        assert!(events.windows(2).all(|pair| pair[0] < pair[1]), "in order");
        let mut calendar = Calendar {
            date: first,
            days,
            event_counts: [0; DAYS_MAX],
            events: Events::from(events),
        };
        for i in 0..usize::from(days) {
            calendar.event_counts[i] = calendar.day_events(i, *zone).count() as u16;
        }
        calendar
    }

    /// A line as text: its time, its title, and `?` for a tentative event.
    fn written(line: Line<'_>) -> String {
        match line {
            Line::Event(row) => {
                let mut out = String::new();
                let (dash, minute) = match row.lead {
                    Lead::None => ("", None),
                    Lead::Start(m) => ("", Some(m)),
                    Lead::Until(m) => ("\u{2013}", Some(m)),
                };
                out += dash;
                if let Some(minute) = minute {
                    write_time(&mut out, None, minute, None).unwrap();
                    out += " ";
                }
                out += row.title;
                if row.tentative {
                    out += "?";
                }
                out
            }
            Line::More(more) => more.to_string(),
            Line::Nothing(text) => text.into(),
            Line::Quote(quote) => format!("{} / {}", quote.text, quote.author),
        }
    }

    fn lines(list: &List<'_>) -> Vec<String> {
        list.lines().map(written).collect()
    }

    fn today_at(
        calendar: &Calendar<'_>,
        zone: &TimeZone,
        now: UtcSeconds,
        rows: usize,
    ) -> Vec<String> {
        lines(
            &view(Some(calendar), zone, now, None, rows, QUOTE_ROWS)
                .unwrap()
                .today,
        )
    }

    fn tomorrow_at(
        calendar: &Calendar<'_>,
        zone: &TimeZone,
        now: UtcSeconds,
        rows: usize,
    ) -> Option<Vec<String>> {
        let v = view(Some(calendar), zone, now, None, rows, QUOTE_ROWS).unwrap();
        v.tomorrow.map(|list| lines(&list))
    }

    const ROWS: usize = 13;
    const D: fn() -> Date = || date(2026, 6, 10);

    fn at(h: i64, m: i64) -> UtcSeconds {
        utc(2026, 6, 10, h, m)
    }

    #[test]
    fn today_lists_all_day_rows_then_timed_rows_by_start() {
        let events = [
            all_day(D().saturating_add(-1), 3, "Trip"),
            all_day(D(), 1, "Holiday"),
            timed(at(9, 0), 30, "Standup"),
            timed(at(13, 0), 60, "Lunch"),
        ];
        let c = calendar(D(), 2, &events[..], &UTC);
        assert_eq!(
            today_at(&c, &UTC, at(8, 0), ROWS),
            ["Trip", "Holiday", "09:00 Standup", "13:00 Lunch"]
        );
    }

    #[test]
    fn past_and_current_events_are_not_marked_and_stay() {
        let events = [
            timed(at(9, 0), 30, "Standup"),
            timed(at(13, 0), 60, "Lunch"),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        let all = ["09:00 Standup", "13:00 Lunch"];
        for now in [at(0, 0), at(9, 10), at(13, 30), at(23, 59)] {
            assert_eq!(today_at(&c, &UTC, now, ROWS), all);
        }
    }

    #[test]
    fn a_tentative_event_is_flagged_and_an_empty_title_reads_as_the_packs() {
        let mut events = [timed(at(9, 0), 30, "Maybe"), timed(at(10, 0), 30, "")];
        events[0].tentative = true;
        let c = calendar(D(), 1, &events[..], &UTC);
        assert_eq!(
            today_at(&c, &UTC, at(8, 0), ROWS),
            ["09:00 Maybe?", "10:00 No title"]
        );
        let mut strings: Vec<Option<&str>> = vec![None; crate::strings::KEYS.len()];
        strings[Key::PackCalendarNoTitle as usize] = Some("Sin titulo");
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        let v = view(Some(&c), &UTC, at(8, 0), pack.strings(), ROWS, QUOTE_ROWS).unwrap();
        assert_eq!(lines(&v.today)[1], "10:00 Sin titulo");
        // A title of spaces is as good as none.
        let blank = [timed(at(10, 0), 30, "  ")];
        let c = calendar(D(), 1, &blank[..], &UTC);
        assert_eq!(today_at(&c, &UTC, at(8, 0), ROWS), ["10:00 No title"]);
    }

    #[test]
    fn an_event_of_no_length_is_a_row_at_its_start() {
        let events = [timed(at(11, 15), 0, "Ping")];
        let c = calendar(D(), 1, &events[..], &UTC);
        assert_eq!(today_at(&c, &UTC, at(8, 0), ROWS), ["11:15 Ping"]);
        // At midnight it is the new day's alone.
        let events = [timed(at(0, 0), 0, "Ping")];
        let c = calendar(D().saturating_add(-1), 2, &events[..], &UTC);
        // The day before has nothing.
        let before = today_at(&c, &UTC, utc(2026, 6, 9, 12, 0), ROWS);
        assert_eq!(before, ["Nothing planned"]);
        assert_eq!(today_at(&c, &UTC, at(8, 0), ROWS), ["00:00 Ping"]);
    }

    #[test]
    fn an_overnight_event_is_in_each_list_it_touches() {
        let events = [
            timed(utc(2026, 6, 9, 22, 0), 12 * 60 + 30, "Night shift"),
            timed(at(9, 0), 30, "Standup"),
            timed(at(22, 30), 4 * 60, "Late"),
        ];
        let c = calendar(utc_date(), 3, &events[..], &UTC);
        let now = at(7, 0);
        assert_eq!(
            today_at(&c, &UTC, now, ROWS),
            ["\u{2013}10:30 Night shift", "09:00 Standup", "22:30 Late"]
        );
        // Tomorrow carries the late event's end.
        assert_eq!(
            tomorrow_at(&c, &UTC, now, ROWS).unwrap(),
            ["\u{2013}02:30 Late"]
        );
    }

    fn utc_date() -> Date {
        D().saturating_add(-1)
    }

    #[test]
    fn an_event_that_covers_the_day_is_an_all_day_row() {
        let events = [
            timed(utc(2026, 6, 9, 20, 0), 30 * 60, "Conference"),
            all_day(D(), 1, "Holiday"),
            timed(at(9, 0), 30, "Standup"),
        ];
        // Out of the wire's order: the conference sorts first among the timed.
        let mut sorted = events;
        sorted.sort();
        let c = calendar(utc_date(), 3, &sorted[..], &UTC);
        // The conference is on today whole, the all-day rows come first.
        assert_eq!(
            today_at(&c, &UTC, at(7, 0), ROWS),
            ["Holiday", "Conference", "09:00 Standup"]
        );
        // One that ends exactly at the day's start is not on it; one that ends at the next
        // midnight covers it.
        let exact = [timed(at(0, 0), 24 * 60, "Whole")];
        let c = calendar(D(), 2, &exact[..], &UTC);
        assert_eq!(today_at(&c, &UTC, at(7, 0), ROWS), ["Whole"]);
        assert_eq!(tomorrow_at(&c, &UTC, at(7, 0), ROWS), None);
    }

    #[test]
    fn an_all_day_row_comes_before_an_overnight_event_that_started_earlier() {
        let events = [
            timed(utc(2026, 6, 9, 8, 0), 60 * 40, "Covers"),
            timed(utc(2026, 6, 9, 20, 0), 14 * 60, "Overnight"),
        ];
        let c = calendar(utc_date(), 3, &events[..], &UTC);
        // The covering event started first but is an all-day row, which leads.
        assert_eq!(
            today_at(&c, &UTC, at(7, 0), ROWS),
            ["Covers", "\u{2013}10:00 Overnight"]
        );
    }

    #[test]
    fn a_clock_change_day_has_local_times_and_a_covering_event() {
        // The 23-hour day: from 00:00 local on the 8th to 00:00 on the 9th is 23 hours.
        let zone = short_day();
        let first = Date((utc(2026, 3, 8, 12, 0).0 / DAY) as i32);
        let start = utc(2026, 3, 8, 5, 0);
        let events = [
            timed(start, 23 * 60, "Whole"),
            timed(utc(2026, 3, 8, 6, 30), 30, "Before the change"),
            timed(utc(2026, 3, 8, 7, 0), 60, "At the change"),
        ];
        let c = calendar(first, 2, &events[..], &zone);
        let now = utc(2026, 3, 8, 12, 0);
        assert_eq!(
            today_at(&c, &zone, now, ROWS),
            ["Whole", "01:30 Before the change", "03:00 At the change"]
        );
        assert_eq!(tomorrow_at(&c, &zone, now, ROWS), None);
        // The 25-hour day.
        let zone = long_day();
        let first = Date((utc(2026, 11, 1, 12, 0).0 / DAY) as i32);
        let events = [
            timed(utc(2026, 11, 1, 4, 0), 25 * 60, "Whole"),
            timed(utc(2026, 11, 1, 5, 30), 30, "First one"),
            timed(utc(2026, 11, 1, 6, 30), 30, "Second one"),
        ];
        let c = calendar(first, 2, &events[..], &zone);
        let now = utc(2026, 11, 1, 12, 0);
        assert_eq!(
            today_at(&c, &zone, now, ROWS),
            ["Whole", "01:30 First one", "01:30 Second one"]
        );
        // A 24-hour event is short of the 25-hour day, and ends before its midnight.
        let events = [timed(utc(2026, 11, 1, 4, 0), 24 * 60, "Short")];
        let c = calendar(first, 2, &events[..], &zone);
        assert_eq!(today_at(&c, &zone, now, ROWS), ["00:00 Short"]);
        assert_eq!(tomorrow_at(&c, &zone, now, ROWS), None);
    }

    #[test]
    fn eighty_events_today_are_cut_to_the_rows_and_counted() {
        let titles: Vec<String> = (0..80).map(|n| format!("E{n:02}")).collect();
        let events: Vec<Event> = (0..80)
            .map(|n| timed(at(0, 0) + n * 1080, 10, &titles[n as usize]))
            .collect();
        let c = calendar(D(), 1, &events, &UTC);
        assert_eq!(c.event_counts[0], 80);
        let shown = today_at(&c, &UTC, at(0, 0), ROWS);
        assert_eq!(shown.len(), ROWS);
        assert_eq!(shown[0], "00:00 E00");
        assert_eq!(shown[ROWS - 2], "03:18 E11");
        assert_eq!(shown[ROWS - 1], "+68 more");
        // At 18:00 sixty have ended, and 67 would have to go: all of them do, 20 remain, and
        // the count says what is not listed.
        let evening = today_at(&c, &UTC, at(18, 0), ROWS);
        assert_eq!(evening.len(), ROWS);
        assert!(evening[0].ends_with("E60"), "{evening:?}");
        assert_eq!(evening[ROWS - 1], "+68 more");
        // Late, 77 have ended, 67 give up their rows, and the remaining 13 fit.
        let late = today_at(&c, &UTC, at(23, 0), ROWS);
        assert!(
            late[0].ends_with("E67") && late[ROWS - 1].ends_with("E79"),
            "{late:?}"
        );
    }

    #[test]
    fn an_ended_event_gives_up_its_row_at_the_hour_not_when_it_ends() {
        let titles: Vec<String> = ["Early", "B", "C", "D", "E", "F"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let events = [
            timed(at(8, 0), 140, &titles[0]), // ends 10:20
            timed(at(9, 0), 540, &titles[1]),
            timed(at(12, 0), 60, &titles[2]),
            timed(at(13, 0), 60, &titles[3]),
            timed(at(15, 0), 60, &titles[4]),
            timed(at(17, 0), 60, &titles[5]),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        let rows = 5;
        let full = ["08:00 Early", "09:00 B", "12:00 C", "13:00 D", "+2 more"];
        for now in [at(8, 0), at(10, 19), at(10, 20), at(10, 59)] {
            assert_eq!(today_at(&c, &UTC, now, rows), full, "{now}");
        }
        let after = ["09:00 B", "12:00 C", "13:00 D", "15:00 E", "17:00 F"];
        for now in [at(11, 0), at(11, 1), at(14, 0)] {
            assert_eq!(today_at(&c, &UTC, now, rows), after, "{now}");
        }
        // Wakes at 11:00 from any moment before it, not at 10:20.
        assert_eq!(changes_at(Some(&c), &UTC, at(8, 0), rows), Some(at(11, 0)));
        assert_eq!(
            changes_at(Some(&c), &UTC, at(10, 20), rows),
            Some(at(11, 0))
        );
    }

    #[test]
    fn an_event_ending_on_the_hour_gives_up_its_row_on_it() {
        let events = [
            timed(at(8, 0), 180, "A"), // ends 11:00
            timed(at(12, 0), 60, "B"),
            timed(at(13, 0), 60, "C"),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        let before = today_at(&c, &UTC, UtcSeconds(at(11, 0).0 - 1), 2);
        assert_eq!(before, ["08:00 A", "+2 more"]);
        assert_eq!(today_at(&c, &UTC, at(11, 0), 2), ["12:00 B", "13:00 C"]);
        assert_eq!(changes_at(Some(&c), &UTC, at(9, 30), 2), Some(at(11, 0)));
    }

    #[test]
    fn only_as_many_as_needed_give_up_their_rows_earliest_first() {
        let events = [
            timed(at(1, 0), 60, "A"),
            timed(at(2, 0), 60, "B"),
            timed(at(3, 0), 60, "C"),
            timed(at(12, 0), 60, "D"),
            timed(at(13, 0), 60, "E"),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        // Three are over at 06:00; five events in four rows need one to go.
        assert_eq!(
            today_at(&c, &UTC, at(6, 0), 4),
            ["02:00 B", "03:00 C", "12:00 D", "13:00 E"]
        );
        // Three rows need two.
        assert_eq!(
            today_at(&c, &UTC, at(6, 0), 3),
            ["03:00 C", "12:00 D", "13:00 E"]
        );
        // One row for five events, three over: two remain and the last row counts them.
        assert_eq!(today_at(&c, &UTC, at(6, 0), 1), ["+5 more"]);
    }

    #[test]
    fn a_half_hour_zone_has_its_boundaries_local() {
        let zone = half_hour();
        // Local 08:00 is 02:30Z; the first ends at 10:20 local, 04:50Z.
        let local = |h: i64, m: i64| UtcSeconds(at(h, m).0 - 5 * 3600 - 1800);
        let events = [
            timed(local(8, 0), 140, "A"),
            timed(local(12, 0), 60, "B"),
            timed(local(13, 0), 60, "C"),
        ];
        let c = calendar(D(), 1, &events[..], &zone);
        assert_eq!(
            today_at(&c, &zone, local(10, 59), 2),
            ["08:00 A", "+2 more"]
        );
        assert_eq!(today_at(&c, &zone, local(11, 0), 2), ["12:00 B", "13:00 C"]);
        // 11:00 local is 05:30Z, not 06:00Z.
        assert_eq!(
            changes_at(Some(&c), &zone, local(9, 0), 2),
            Some(local(11, 0))
        );
        assert_eq!(hour_before(&zone, local(11, 0)), local(11, 0));
        assert_eq!(hour_before(&zone, local(10, 59)), local(10, 0));
        assert_eq!(hour_at_or_after(&zone, local(10, 1)), local(11, 0));
    }

    #[test]
    fn hour_boundaries_on_a_clock_change_day_are_local() {
        for zone in [short_day(), long_day()] {
            let change = zone.next.unwrap().at;
            // On the change and an hour after it the instants are on a boundary.
            for at in [change, change + 3600, change + 7200] {
                assert_eq!(hour_before(&zone, at), at);
                assert_eq!(hour_at_or_after(&zone, at), at);
                assert_eq!(hour_before(&zone, at + 1799), at);
                assert_eq!(hour_at_or_after(&zone, at + 1), at + 3600);
            }
        }
    }

    #[test]
    fn a_day_that_fits_does_not_change_or_wake_between_midnights() {
        let events = [
            timed(at(8, 0), 60, "A"),
            timed(at(9, 0), 60, "B"),
            timed(at(9, 30), 15, "C"),
        ];
        let c = calendar(D(), 2, &events[..], &UTC);
        let first = view(Some(&c), &UTC, at(0, 0), None, ROWS, QUOTE_ROWS);
        let midnight = utc(2026, 6, 11, 0, 0);
        for minutes in (0..24 * 60).step_by(7) {
            let now = at(0, 0) + minutes * 60;
            assert_eq!(
                view(Some(&c), &UTC, now, None, ROWS, QUOTE_ROWS),
                first,
                "{now}"
            );
            assert_eq!(changes_at(Some(&c), &UTC, now, ROWS), Some(midnight));
        }
    }

    #[test]
    fn a_list_changes_only_where_changes_at_says() {
        let titles: Vec<String> = (0..30).map(|n| format!("E{n}")).collect();
        for (zone, rows) in [
            (UTC, 8),
            (UTC, 13),
            (half_hour(), 8),
            (zone(-5), 6),
            (UTC, 3),
            (UTC, 4),
            (half_hour(), 5),
        ] {
            // Events from local midnight, every 45 minutes, of 20 to 95 minutes.
            let midnight = zone.day_start(D());
            let events: Vec<Event> = (0..30)
                .map(|n| {
                    timed(
                        midnight + n * 2700,
                        20 + (n as u32 % 4) * 25,
                        &titles[n as usize],
                    )
                })
                .collect();
            let c = calendar(D(), 3, &events, &zone);
            let end = zone.day_start(D().saturating_add(1));
            let mut now = midnight;
            let mut last = view(Some(&c), &zone, now, None, rows, QUOTE_ROWS);
            let mut wake = changes_at(Some(&c), &zone, now, rows).unwrap();
            let mut wakes = 0;
            while now < end {
                now = now + 60;
                let v = view(Some(&c), &zone, now, None, rows, QUOTE_ROWS);
                if now < wake {
                    assert_eq!(v, last, "{now} before {wake}");
                } else {
                    // A wake may find the same list, but it is always ahead.
                    wake = changes_at(Some(&c), &zone, now, rows).unwrap();
                    assert!(wake > now);
                    last = v;
                    wakes += 1;
                }
            }
            // About one a local hour, and the last is the midnight.
            assert!((10..=26).contains(&wakes), "{wakes}");
        }
    }

    #[test]
    fn an_event_cut_off_below_the_last_row_can_change_the_list_first() {
        let events = [
            timed(at(8, 0), 12 * 60, "A"),
            timed(at(8, 30), 11 * 60 + 30, "B"),
            timed(at(9, 0), 10, "C"),
            timed(at(9, 30), 10 * 60 + 30, "D"),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        assert_eq!(
            today_at(&c, &UTC, at(9, 5), 3),
            ["08:00 A", "08:30 B", "+2 more"]
        );
        // C ends at 09:10, so it is over, and gives up its row, at 10:00.
        assert_eq!(changes_at(Some(&c), &UTC, at(9, 5), 3), Some(at(10, 0)));
        assert_eq!(
            today_at(&c, &UTC, at(10, 0), 3),
            ["08:00 A", "08:30 B", "09:30 D"]
        );
        // With nothing more to give up there is no wake before midnight.
        assert_eq!(
            changes_at(Some(&c), &UTC, at(10, 0), 3),
            Some(utc(2026, 6, 11, 0, 0))
        );
    }

    #[test]
    fn a_half_hour_clock_change_wakes_on_local_boundaries_ahead_of_now() {
        let zone = half_hour_change();
        let change = zone.next.unwrap().at;
        // 14:30Z is 01:00 local; the next boundary is 03:00 local, 16:00Z, as 02:00 is skipped.
        assert_eq!(hour_before(&zone, change), utc(2026, 6, 10, 14, 30));
        assert_eq!(hour_before(&zone, change + 600), utc(2026, 6, 10, 14, 30));
        assert_eq!(
            hour_before(&zone, change + 1800),
            utc(2026, 6, 10, 15, 30) + 1800
        );
        assert_eq!(
            hour_at_or_after(&zone, utc(2026, 6, 10, 14, 31)),
            utc(2026, 6, 10, 16, 0)
        );
        assert_eq!(hour_at_or_after(&zone, change), utc(2026, 6, 10, 16, 0));
        // Wake after wake from local midnight to the next, each on a boundary and ahead.
        let titles: Vec<String> = (0..30).map(|n| format!("E{n}")).collect();
        let first = zone.date_at(utc(2026, 6, 10, 10, 0));
        let midnight = zone.day_start(first);
        let events: Vec<Event> = (0..30)
            .map(|n| timed(midnight + n * 2400, 90, &titles[n as usize]))
            .collect();
        let c = calendar(first, 2, &events, &zone);
        let end = zone.day_start(first.saturating_add(1));
        let mut now = midnight;
        let mut wakes = 0;
        while now < end {
            let wake = changes_at(Some(&c), &zone, now, 4).unwrap();
            assert!(wake > now, "{now} wakes at {wake}");
            assert!(wake == end || into_hour(&zone, wake) == 0, "{wake}");
            now = wake;
            wakes += 1;
            assert!(wakes < 40);
        }
    }

    #[test]
    fn a_wake_is_after_now_through_a_clock_change_day() {
        let titles: Vec<String> = (0..40).map(|n| format!("E{n}")).collect();
        for zone in [short_day(), long_day(), half_hour_change()] {
            let change = zone.next.unwrap().at;
            let first = zone.date_at(change - 86_400);
            let midnight = zone.day_start(first);
            // Events every 20 minutes, ending at every minute mark of an hour.
            let events: Vec<Event> = (0..40)
                .map(|n| {
                    timed(
                        midnight + n * 1200,
                        5 + (n as u32 * 7) % 55,
                        &titles[n as usize],
                    )
                })
                .collect();
            let c = calendar(first, 3, &events, &zone);
            for rows in [3, 4, 6] {
                let mut now = change - 6 * 3600;
                while now < change + 6 * 3600 {
                    if let Some(wake) = changes_at(Some(&c), &zone, now, rows) {
                        assert!(wake > now, "{now} wakes at {wake}");
                    }
                    now = now + 60;
                }
            }
        }
    }

    #[test]
    fn events_that_gave_up_their_rows_stay_given_up_and_the_earliest_ended_go_first() {
        let events = [
            timed(at(8, 0), 6 * 60, "A"), // ends 14:00
            timed(at(9, 0), 60, "B"),     // ends 10:00
            timed(at(15, 0), 60, "C"),
            timed(at(16, 0), 60, "D"),
            timed(at(17, 0), 60, "E"),
        ];
        let c = calendar(D(), 1, &events[..], &UTC);
        let rows = 4;
        assert_eq!(
            today_at(&c, &UTC, at(9, 30), rows),
            ["08:00 A", "09:00 B", "15:00 C", "+2 more"]
        );
        let b_gone = ["08:00 A", "15:00 C", "16:00 D", "17:00 E"];
        for now in [at(11, 0), at(13, 59), at(14, 0), at(14, 30)] {
            assert_eq!(today_at(&c, &UTC, now, rows), b_gone, "{now}");
        }
        // A goes only when another row is needed.
        assert_eq!(
            today_at(&c, &UTC, at(14, 0), 3),
            ["15:00 C", "16:00 D", "17:00 E"]
        );
        assert_eq!(
            changes_at(Some(&c), &UTC, at(14, 0), rows),
            Some(utc(2026, 6, 11, 0, 0))
        );
    }

    #[test]
    fn more_counts_the_events_the_add_on_left_out() {
        let events = [
            timed(at(8, 0), 60, "A"),
            timed(at(9, 0), 60, "B"),
            timed(at(10, 0), 60, "C"),
        ];
        let mut c = calendar(D(), 1, &events[..], &UTC);
        c.event_counts[0] = 9;
        assert_eq!(
            today_at(&c, &UTC, at(7, 0), ROWS),
            ["08:00 A", "09:00 B", "10:00 C", "+6 more"]
        );
        // The last row is there when the events sent would fill the rows alone.
        assert_eq!(
            today_at(&c, &UTC, at(7, 0), 3),
            ["08:00 A", "09:00 B", "+7 more"]
        );
        // A day short of its count is not whole: no tomorrow.
        assert_eq!(tomorrow_at(&c, &UTC, at(7, 0), ROWS), None);
        // An ended event drops for the last row, and counts in it.
        assert_eq!(
            today_at(&c, &UTC, at(9, 0), 3),
            ["09:00 B", "10:00 C", "+7 more"]
        );
    }

    #[test]
    fn tomorrow_follows_only_a_whole_day_with_room() {
        let events = [
            all_day(D().saturating_add(1), 1, "Birthday"),
            timed(at(9, 0), 60, "A"),
            timed(utc(2026, 6, 11, 9, 0), 60, "T1"),
            timed(utc(2026, 6, 11, 10, 0), 60, "T2"),
            timed(utc(2026, 6, 11, 11, 0), 60, "T3"),
        ];
        let mut sorted = events;
        sorted.sort();
        let c = calendar(D(), 2, &sorted[..], &UTC);
        let now = at(7, 0);
        // One row for A, a label and a row for tomorrow: the row says only how many.
        assert_eq!(today_at(&c, &UTC, now, 3), ["09:00 A"]);
        assert_eq!(tomorrow_at(&c, &UTC, now, 3).unwrap(), ["+4 more"]);
        // No room for the label and one row.
        assert_eq!(tomorrow_at(&c, &UTC, now, 2), None);
        // All-day first, the earliest, then the count.
        assert_eq!(
            tomorrow_at(&c, &UTC, now, 5).unwrap(),
            ["Birthday", "09:00 T1", "+2 more"]
        );
        assert_eq!(
            tomorrow_at(&c, &UTC, now, ROWS).unwrap(),
            ["Birthday", "09:00 T1", "10:00 T2", "11:00 T3"]
        );
        // The labels are the pack's.
        let v = view(Some(&c), &UTC, now, None, ROWS, QUOTE_ROWS).unwrap();
        assert_eq!(
            (v.today.label, v.tomorrow.unwrap().label),
            ("Today", "Tomorrow")
        );
    }

    #[test]
    fn today_never_gives_up_a_row_for_tomorrow() {
        let events = [
            timed(at(1, 0), 60, "Over"),
            timed(at(9, 0), 60, "A"),
            timed(at(10, 0), 60, "B"),
            timed(utc(2026, 6, 11, 9, 0), 60, "T"),
        ];
        let c = calendar(D(), 2, &events[..], &UTC);
        // The ended event would give up its row, but then today is not whole.
        assert_eq!(
            today_at(&c, &UTC, at(5, 0), 3),
            ["01:00 Over", "09:00 A", "10:00 B"]
        );
        assert_eq!(tomorrow_at(&c, &UTC, at(5, 0), 3), None);
        assert_eq!(today_at(&c, &UTC, at(5, 0), 2), ["09:00 A", "10:00 B"]);
        assert_eq!(tomorrow_at(&c, &UTC, at(5, 0), 2), None);
        // With room for all of today and the tomorrow's label and a row.
        assert_eq!(tomorrow_at(&c, &UTC, at(5, 0), 5).unwrap(), ["09:00 T"]);
        // An empty tomorrow, or one the calendar does not cover, is not shown.
        assert_eq!(
            tomorrow_at(&calendar(D(), 1, &events[..3], &UTC), &UTC, at(5, 0), 9),
            None
        );
        assert_eq!(
            tomorrow_at(&calendar(D(), 2, &events[..3], &UTC), &UTC, at(5, 0), 9),
            None
        );
    }

    #[test]
    fn an_empty_day_says_so_and_has_its_quote_only_when_tomorrow_is_empty_too() {
        let now = at(7, 0);
        let quote = written(Line::Quote(empty_day::quote(None, D())));
        // Nothing today or tomorrow: the quote, where its rows fit under the line.
        let empty = calendar(D(), 2, &[], &UTC);
        assert_eq!(
            today_at(&empty, &UTC, now, 1 + QUOTE_ROWS),
            ["Nothing planned", quote.as_str()]
        );
        assert_eq!(today_at(&empty, &UTC, now, QUOTE_ROWS), ["Nothing planned"]);
        assert_eq!(tomorrow_at(&empty, &UTC, now, ROWS), None);
        // Something tomorrow: no quote.
        let events = [timed(utc(2026, 6, 11, 9, 0), 60, "T")];
        let c = calendar(D(), 2, &events[..], &UTC);
        assert_eq!(today_at(&c, &UTC, now, ROWS), ["Nothing planned"]);
        // The line takes one row, so tomorrow's two fit in three.
        assert_eq!(tomorrow_at(&c, &UTC, now, 2), None);
        assert_eq!(tomorrow_at(&c, &UTC, now, 3), Some(vec!["09:00 T".into()]));
        // A day the add-on left everything out of is not an empty day.
        let mut counted = calendar(D(), 1, &[], &UTC);
        counted.event_counts[0] = 4;
        assert_eq!(today_at(&counted, &UTC, now, ROWS), ["+4 more"]);
    }

    #[test]
    fn a_stale_or_absent_calendar_shows_nothing() {
        let events = [timed(at(9, 0), 60, "A")];
        let c = calendar(D(), 3, &events[..], &UTC);
        let stale = utc(2026, 6, 12, 0, 0);
        assert!(view(None, &UTC, at(7, 0), None, ROWS, QUOTE_ROWS).is_none());
        assert_eq!(changes_at(None, &UTC, at(7, 0), ROWS), None);
        let last = UtcSeconds(stale.0 - 1);
        // Shown through the end of the day after its date.
        assert!(view(Some(&c), &UTC, last, None, ROWS, QUOTE_ROWS).is_some());
        assert!(view(Some(&c), &UTC, stale, None, ROWS, QUOTE_ROWS).is_none());
        assert_eq!(changes_at(Some(&c), &UTC, stale, ROWS), None);
        // On that last day the next change is the day's end, which is also going stale.
        assert_eq!(changes_at(Some(&c), &UTC, last, ROWS), Some(stale));
    }

    #[test]
    fn a_calendar_that_does_not_cover_today_has_an_empty_today() {
        let events = [timed(at(9, 0), 60, "A")];
        let c = calendar(D().saturating_add(-1), 1, &events[..], &UTC);
        let v = view(Some(&c), &UTC, at(7, 0), None, ROWS, QUOTE_ROWS).unwrap();
        assert_eq!(v.today.lines().count(), 0);
        assert!(v.tomorrow.is_none());
        // A calendar dated ahead has no today either.
        let c = calendar(D().saturating_add(1), 1, &events[..], &UTC);
        assert_eq!(
            view(Some(&c), &UTC, at(7, 0), None, ROWS, QUOTE_ROWS)
                .unwrap()
                .today
                .lines()
                .count(),
            0
        );
        assert_eq!(
            changes_at(Some(&c), &UTC, at(7, 0), ROWS),
            Some(utc(2026, 6, 11, 0, 0))
        );
    }

    #[test]
    fn changes_at_names_the_next_midnight_in_the_zone() {
        let events = [timed(at(9, 0), 60, "A")];
        let zone = zone(-5);
        let c = calendar(D(), 2, &events[..], &zone);
        // 20:00 local on the 9th is 01:00Z on the 10th; the local midnight is 05:00Z.
        assert_eq!(
            changes_at(Some(&c), &zone, utc(2026, 6, 10, 3, 0), ROWS),
            Some(utc(2026, 6, 10, 5, 0))
        );
        assert_eq!(
            changes_at(Some(&c), &zone, utc(2026, 6, 10, 15, 0), ROWS),
            Some(utc(2026, 6, 11, 5, 0))
        );
    }

    #[test]
    fn no_rows_gives_no_lines() {
        let events = [timed(at(9, 0), 60, "A")];
        let c = calendar(D(), 1, &events[..], &UTC);
        assert!(today_at(&c, &UTC, at(7, 0), 0).is_empty());
        let empty = calendar(D(), 1, &[], &UTC);
        assert!(today_at(&empty, &UTC, at(7, 0), 0).is_empty());
        assert_eq!(today_at(&empty, &UTC, at(7, 0), QUOTE_ROWS).len(), 1);
        // More rows than a list holds are cut to what it holds.
        let v = view(Some(&c), &UTC, at(7, 0), None, 1000, QUOTE_ROWS).unwrap();
        assert_eq!(v.today.lines().count(), 1);
    }

    #[test]
    fn more_is_written_with_the_packs_pattern() {
        let more = |pattern| More { pattern, count: 12 };
        assert_eq!(more("+{} more").to_string(), "+12 more");
        assert_eq!(more("{} weitere").to_string(), "12 weitere");
        assert_eq!(more("mehr").to_string(), "mehr");
        assert_eq!(more("{} of {}, {}").to_string(), "12 of 12, 12");
        assert_eq!(more("{}").to_string(), "12");
    }
}

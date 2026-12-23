//! Home Assistant's calendar events shaped into the calendar widget.

use std::cmp::Ordering;

use icu_properties::CodePointMapData;
use icu_properties::props::GeneralCategory;
use icu_segmenter::GraphemeClusterSegmenter;
use jiff::Timestamp;
use jiff::civil::Date as CivilDate;
use protocol::calendar::{Calendar, DAYS_MAX, EVENTS_MAX, Event, TITLE_MAX, When};
use protocol::{Date, TimeZone, UtcSeconds};

use crate::ha::calendar::{Answer, RawEvent};
use crate::text::display;

/// The most events of one day that are sent. This is the add-on's choice, not a bound of the
/// wire: the calendar may carry up to [`EVENTS_MAX`] events over all its days.
pub const DAY_EVENTS: usize = 20;

const _: () = assert!(DAYS_MAX * DAY_EVENTS <= EVENTS_MAX);

/// What a title ends in when it is cut.
const ELLIPSIS: &str = "\u{2026}";

/// The longest title that is cut and still fits with the ellipsis, in bytes.
const CUT_MAX: usize = TITLE_MAX - ELLIPSIS.len();

/// One widget's calendar: the events to send and how many each day has in all.
///
/// It owns the titles that [`Event`] borrows, so build the events with [`Shaped::events`] and
/// the calendar over them with [`Shaped::calendar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    /// The house's date of the first day.
    pub date: Date,
    /// How many days are covered, from 1 to [`DAYS_MAX`].
    pub days: u8,
    /// How many events each day has in all, those left out included; 0 past `days`.
    pub event_counts: [u16; DAYS_MAX],
    /// The events to send, in the wire's order.
    pub events: Vec<Owned>,
    /// What was left out or failed.
    pub problems: Problems,
}

impl Shaped {
    /// Whether the two give the device the same calendar: what is sent, and nothing else. The
    /// problems are not sent, and nor is a title past its cut.
    pub fn same_calendar(&self, other: &Shaped) -> bool {
        (self.date, self.days, self.event_counts) == (other.date, other.days, other.event_counts)
            && self.events.len() == other.events.len()
            && self
                .events
                .iter()
                .zip(&other.events)
                .all(|(a, b)| a.event() == b.event())
    }

    /// The events as the wire takes them.
    pub fn events(&self) -> Vec<Event<'_>> {
        self.events.iter().map(Owned::event).collect()
    }

    /// The calendar over `events`, which are [`Shaped::events`].
    pub fn calendar<'a>(&self, events: &'a [Event<'a>]) -> Calendar<'a> {
        Calendar {
            date: self.date,
            days: self.days,
            event_counts: self.event_counts,
            events: events.into(),
        }
    }
}

/// What one shaping left out or failed to read, as counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Problems {
    /// Calendars that gave no events.
    pub failed: usize,
    /// Events that could not be used.
    pub unusable: usize,
    /// Events in the window that are not sent, as a day had too many or the wire had no room.
    pub left_out: usize,
}

impl Problems {
    /// Logs the counts: a warning when there are some and they differ from `last`, the counts
    /// of the last shaping, and a trace otherwise.
    pub fn log(&self, last: &Problems) {
        let Problems {
            failed,
            unusable,
            left_out,
        } = self;
        if self != last && *self != Problems::default() {
            log::warn!(
                "calendar: {failed} calendars failed, {unusable} events unusable, {left_out} left out"
            );
        } else {
            log::trace!(
                "calendar: {failed} calendars failed, {unusable} events unusable, {left_out} left out"
            );
        }
    }
}

/// How many events of the answer cannot be used, whatever the window.
pub fn unusable(answer: &Answer) -> usize {
    match answer {
        Answer::Failed => 0,
        Answer::Events(raws) => raws
            .iter()
            .filter(|raw| matches!(read(raw), Read::Unusable))
            .count(),
    }
}

/// An event that owns its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    pub when: When,
    pub tentative: bool,
    /// The title as sent, at most [`TITLE_MAX`] bytes.
    pub title: String,
    /// The title before it was cut, which tells events apart.
    full: String,
}

impl Owned {
    fn event(&self) -> Event<'_> {
        Event {
            when: self.when,
            tentative: self.tentative,
            title: &self.title,
        }
    }

    /// The event with its full title, which the wire would refuse if it is long.
    fn full_event(&self) -> Event<'_> {
        Event {
            title: &self.full,
            ..self.event()
        }
    }

    /// By the wire's order, then by the full title.
    fn cmp(&self, other: &Self) -> Ordering {
        self.event()
            .cmp(&other.event())
            .then_with(|| self.full.cmp(&other.full))
    }

    /// Whether the two are the same event, whether tentative or not.
    fn same_as(&self, other: &Self) -> bool {
        self.when == other.when && self.full == other.full
    }
}

/// The calendar for the first `days` local days from the one `now` falls in, from the answers of
/// one widget's calendars. `days` is from 1 to [`DAYS_MAX`].
///
/// `zone` is the house's time zone as the state's context sends it, so the days counted here are
/// the days the device splits the events into. `days` is how many of them the zone places right:
/// see `shape::calendar_days`.
///
/// - Events not on any of the days are left out, and not counted.
/// - A cancelled event is not shown or counted. An event that cannot be used, and a calendar
///   that failed, are left out and counted in [`Shaped::problems`].
/// - The same event in two calendars is sent once, the confirmed copy before a tentative one.
/// - No more than [`DAY_EVENTS`] events of each day are sent, the first in the wire's order. An
///   event is sent if it is among the first of any day it is on.
/// - Events differ by their full titles, and every one is counted. Two that are equal on the
///   wire once their titles are cut are sent as one.
///
/// It reads no clock and keeps nothing, so the same answers give the same calendar.
pub fn shape(answers: &[&Answer], zone: TimeZone, now: Timestamp, days: usize) -> Shaped {
    assert!((1..=DAYS_MAX).contains(&days), "{days} days");
    let first = zone.date_at(UtcSeconds(now.as_second()));
    let last = first.saturating_add(days as i64 - 1);

    let mut problems = Problems::default();
    let mut all = Vec::new();
    for answer in answers {
        match answer {
            Answer::Failed => problems.failed += 1,
            Answer::Events(raws) => {
                for raw in raws {
                    match read(raw) {
                        Read::Usable(event) => all.push(event),
                        Read::Cancelled => {}
                        Read::Unusable => problems.unusable += 1,
                    }
                }
            }
        }
    }

    // Only the days of the window matter.
    all.retain(|event| {
        let (from, to) = event.event().dates(zone);
        from <= last && first <= to
    });
    // Equal events but for the status are next to each other, the confirmed one first.
    all.sort_by(|a, b| a.full_event().cmp(&b.full_event()));
    all.dedup_by(|later, earlier| earlier.same_as(later));
    all.sort_by(Owned::cmp);

    // An event the wire sees as the one before it is counted but not sent.
    let repeat: Vec<bool> = (0..all.len())
        .map(|i| i > 0 && all[i].event() == all[i - 1].event())
        .collect();
    let mut counts = [0usize; DAYS_MAX];
    let mut sent = vec![false; all.len()];
    for (day, count) in counts.iter_mut().enumerate().take(days) {
        let date = first.saturating_add(day as i64);
        let mut room = DAY_EVENTS;
        for (i, event) in all.iter().enumerate() {
            if event.event().is_on(date, zone) {
                *count += 1;
                if room > 0 && !repeat[i] {
                    sent[i] = true;
                    room -= 1;
                }
            }
        }
    }
    let total = all.len();
    let events: Vec<Owned> = all
        .into_iter()
        .zip(sent)
        .filter_map(|(event, sent)| sent.then_some(event))
        .collect();
    assert!(events.len() <= EVENTS_MAX);
    problems.left_out = total - events.len();

    Shaped {
        date: first,
        days: days as u8,
        event_counts: counts.map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
        events,
        problems,
    }
}

/// Days since 1970-01-01.
fn epoch_day(date: CivilDate) -> i32 {
    (date - CivilDate::constant(1970, 1, 1)).get_days()
}

/// What an event of Home Assistant comes to.
enum Read {
    Usable(Owned),
    /// The calendar says the event is off: it is not shown, and not an error.
    Cancelled,
    /// A time that does not read, an end before the start, a length or a date the wire has no
    /// room for, or a status that is not `confirmed`, `tentative` or `cancelled`.
    Unusable,
}

fn read(raw: &RawEvent) -> Read {
    let tentative = match raw.status() {
        None | Some("confirmed") => false,
        Some("tentative") => true,
        Some("cancelled") => return Read::Cancelled,
        Some(_) => return Read::Unusable,
    };
    let when = match raw.all_day() {
        Some(true) => all_day(raw),
        Some(false) => timed(raw),
        None => None,
    };
    let Some(when) = when else {
        return Read::Unusable;
    };
    let full = display(trim(raw.summary().unwrap_or("")));
    Read::Usable(Owned {
        when,
        tentative,
        title: cut(&full),
        full,
    })
}

/// An all-day event: its end is the day after its last, and equal dates or no end are one day.
fn all_day(raw: &RawEvent) -> Option<When> {
    let start: CivilDate = raw.start()?.parse().ok()?;
    let days = match raw.end() {
        None => 1,
        Some(end) => {
            let end: CivilDate = end.parse().ok()?;
            let days = (end - start).get_days();
            if days < 0 {
                return None;
            }
            days.max(1)
        }
    };
    Some(When::AllDay {
        date: Date(u16::try_from(epoch_day(start)).ok()?.into()),
        days: u16::try_from(days).ok()?,
    })
}

/// A timed event: its start in whole seconds and its length in minutes, rounded up. The length
/// is measured from the start as sent, so the event never ends before its real end. No end is no
/// length.
fn timed(raw: &RawEvent) -> Option<When> {
    const SECOND: i128 = 1_000_000_000;
    const MINUTE: i128 = 60 * SECOND;
    let start: Timestamp = raw.start()?.parse().ok()?;
    let seconds = start.as_nanosecond().div_euclid(SECOND);
    let nanos = match raw.end() {
        None => 0,
        Some(end) => {
            let end: Timestamp = end.parse().ok()?;
            if end < start {
                return None;
            }
            end.as_nanosecond() - seconds * SECOND
        }
    };
    Some(When::Timed {
        start: UtcSeconds(u32::try_from(seconds).ok()?.into()),
        duration_min: u32::try_from((nanos + MINUTE - 1) / MINUTE).ok()?,
    })
}

/// The title as sent: when it is over [`TITLE_MAX`] bytes, cut at a grapheme boundary and ended
/// with an ellipsis.
fn cut(title: &str) -> String {
    if title.len() <= TITLE_MAX {
        return title.to_string();
    }
    let at = boundaries(title)
        .into_iter()
        .take_while(|&at| at <= CUT_MAX)
        .last()
        .unwrap_or(0);
    format!("{}{ELLIPSIS}", trim(&title[..at]))
}

/// The text without the grapheme clusters at its ends that hold only whitespace and invisible
/// format characters. A cluster with anything else, such as a flag's tag characters after its
/// base, stays whole.
fn trim(text: &str) -> &str {
    let format = CodePointMapData::<GeneralCategory>::new();
    let blank = |cluster: &str| {
        cluster
            .chars()
            .all(|c| c.is_whitespace() || format.get(c) == GeneralCategory::Format)
    };
    let at = boundaries(text);
    let clusters = || at.windows(2).map(|w| (w[0], w[1]));
    let start = clusters()
        .find(|&(from, to)| !blank(&text[from..to]))
        .map_or(text.len(), |(from, _)| from);
    let end = clusters()
        .rev()
        .find(|&(from, to)| !blank(&text[from..to]))
        .map_or(start, |(_, to)| to);
    &text[start..end]
}

/// The byte offsets of the grapheme cluster boundaries, the first and the last included.
fn boundaries(text: &str) -> Vec<usize> {
    GraphemeClusterSegmenter::new().segment_str(text).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::shape;

    fn zone(name: &str, now: Timestamp) -> TimeZone {
        shape::context(&jiff::tz::TimeZone::get(name).unwrap(), now).tz
    }

    fn berlin() -> TimeZone {
        zone("Europe/Berlin", now())
    }

    /// A title trimmed and cut.
    fn title(summary: &str) -> String {
        cut(trim(summary))
    }

    /// A title as the add-on prepares it.
    fn prepared(summary: &str) -> String {
        cut(&display(trim(summary)))
    }

    fn now() -> Timestamp {
        "2026-12-17T10:00:00Z".parse().unwrap()
    }

    fn answer(events: Value) -> Answer {
        Answer::read(Some(&events)).unwrap()
    }

    fn shaped(events: Value) -> Shaped {
        shape(&[&answer(events)], berlin(), now(), DAYS_MAX)
    }

    fn timed(start: &str, end: &str, summary: &str) -> Value {
        json!({"start": start, "end": end, "summary": summary, "all_day": false})
    }

    fn all_day(start: &str, end: &str, summary: &str) -> Value {
        json!({"start": start, "end": end, "summary": summary, "all_day": true})
    }

    fn day(date: &str) -> Date {
        Date(epoch_day(date.parse().unwrap()))
    }

    fn at(s: &str) -> UtcSeconds {
        UtcSeconds(s.parse::<Timestamp>().unwrap().as_second())
    }

    fn whens(s: &Shaped) -> Vec<When> {
        s.events.iter().map(|e| e.when).collect()
    }

    #[test]
    fn the_calendar_starts_on_the_houses_today_and_covers_four_days() {
        let s = shaped(json!([]));
        assert_eq!(s.date, day("2026-12-17"));
        assert_eq!(s.calendar(&s.events()).days, DAYS_MAX as u8);
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
        // 00:30 in Berlin is the next day there.
        let late = shape(
            &[],
            berlin(),
            "2026-12-17T23:30:00Z".parse().unwrap(),
            DAYS_MAX,
        );
        assert_eq!(late.date, day("2026-12-18"));
    }

    #[test]
    fn an_all_day_end_is_exclusive_and_a_missing_one_is_a_day() {
        let s = shaped(json!([all_day("2026-12-18", "2026-12-20", "trip")]));
        assert_eq!(
            whens(&s),
            [When::AllDay {
                date: day("2026-12-18"),
                days: 2
            }]
        );
        assert_eq!(s.event_counts, [0, 1, 1, 0]);
        // Equal dates, or no end, are one day.
        let s = shaped(json!([
            all_day("2026-12-17", "2026-12-17", "equal"),
            {"start": "2026-12-18", "summary": "none", "all_day": true},
        ]));
        assert_eq!(
            whens(&s),
            [
                When::AllDay {
                    date: day("2026-12-17"),
                    days: 1
                },
                When::AllDay {
                    date: day("2026-12-18"),
                    days: 1
                },
            ]
        );
    }

    #[test]
    fn a_timed_event_without_an_end_has_no_length_and_a_zero_length_is_kept() {
        let s = shaped(
            json!([{"start": "2026-12-17T09:00:00+01:00", "summary": "a",
                               "all_day": false}]),
        );
        assert_eq!(
            whens(&s),
            [When::Timed {
                start: at("2026-12-17T08:00:00Z"),
                duration_min: 0
            }]
        );
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
        // A length of zero is kept.
        let s = shaped(json!([timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T09:00:00+01:00",
            "a"
        )]));
        assert_eq!(s.events.len(), 1);
        assert!(matches!(
            s.events[0].when,
            When::Timed {
                duration_min: 0,
                ..
            }
        ));
    }

    #[test]
    fn a_length_is_rounded_up_to_whole_minutes_and_a_start_is_whole_seconds() {
        let s = shaped(json!([
            timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T09:00:01+01:00",
                "a"
            ),
            timed(
                "2026-12-17T10:00:00.9+01:00",
                "2026-12-17T11:00:00.2+01:00",
                "b"
            ),
            timed(
                "2026-12-17T12:00:00+01:00",
                "2026-12-17T12:30:00+01:00",
                "c"
            ),
        ]));
        assert_eq!(
            whens(&s),
            [
                When::Timed {
                    start: at("2026-12-17T08:00:00Z"),
                    duration_min: 1
                },
                When::Timed {
                    start: at("2026-12-17T09:00:00Z"),
                    duration_min: 61
                },
                When::Timed {
                    start: at("2026-12-17T11:00:00Z"),
                    duration_min: 30
                },
            ]
        );
        // A length is measured from the start as sent: 23:59:00.9 to 00:00:00.5 is 59.6 s, but
        // from 23:59:00 it is 60.5 s, two minutes, so the event is still on the next day.
        let s = shaped(json!([timed(
            "2026-12-17T23:59:00.9+01:00",
            "2026-12-18T00:00:00.5+01:00",
            "a"
        )]));
        assert_eq!(
            whens(&s),
            [When::Timed {
                start: at("2026-12-17T22:59:00Z"),
                duration_min: 2
            }]
        );
        assert_eq!(s.event_counts, [1, 1, 0, 0]);
    }

    #[test]
    fn an_end_before_its_start_is_unusable() {
        let s = shaped(json!([
            timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T08:00:00+01:00",
                "a"
            ),
            all_day("2026-12-18", "2026-12-17", "b"),
            timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T10:00:00+01:00",
                "kept"
            ),
        ]));
        assert_eq!(s.events.len(), 1);
        assert_eq!(s.events[0].title, "kept");
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
    }

    #[test]
    fn an_event_that_does_not_read_is_unusable() {
        let s = shaped(json!([
            timed("tomorrow", "2026-12-17T10:00:00+01:00", "a"),
            timed("2026-12-17T09:00:00", "2026-12-17T10:00:00+01:00", "no offset"),
            all_day("2026-12-18", "soon", "b"),
            {"summary": "no start", "all_day": false},
            {"start": "2026-12-17", "summary": "no all_day flag"},
            "not an object",
        ]));
        assert!(s.events.is_empty());
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
    }

    #[test]
    fn a_status_is_confirmed_when_absent_tentative_when_said_and_otherwise_refused() {
        let mut maybe = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "m",
        );
        maybe["status"] = json!("tentative");
        let mut sure = timed(
            "2026-12-17T11:00:00+01:00",
            "2026-12-17T12:00:00+01:00",
            "s",
        );
        sure["status"] = json!("confirmed");
        let bare = timed(
            "2026-12-17T13:00:00+01:00",
            "2026-12-17T14:00:00+01:00",
            "b",
        );
        let s = shaped(json!([maybe, sure, bare]));
        let flags: Vec<_> = s.events.iter().map(|e| e.tentative).collect();
        assert_eq!(flags, [true, false, false]);
        // An unknown status makes an event unusable.
        let mut odd = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "x",
        );
        odd["status"] = json!("mostly");
        let s = shaped(json!([odd]));
        assert!(s.events.is_empty());
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
        assert_eq!(s.problems.unusable, 1);
        // A cancelled event is not shown, counted or unusable.
        let mut gone = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "x",
        );
        gone["status"] = json!("cancelled");
        let kept = timed(
            "2026-12-17T11:00:00+01:00",
            "2026-12-17T12:00:00+01:00",
            "kept",
        );
        let s = shaped(json!([gone, kept]));
        assert_eq!(s.events.len(), 1);
        assert_eq!(s.events[0].title, "kept");
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
        assert_eq!(s.problems, Problems::default());
    }

    #[test]
    fn an_overnight_event_is_on_both_days_and_one_ending_at_midnight_is_not() {
        let s = shaped(json!([timed(
            "2026-12-17T22:00:00+01:00",
            "2026-12-18T02:00:00+01:00",
            "night"
        )]));
        assert_eq!(s.event_counts, [1, 1, 0, 0]);
        assert_eq!(s.events.len(), 1);
        // One that ends at local midnight is not on the next day.
        let s = shaped(json!([timed(
            "2026-12-17T22:00:00+01:00",
            "2026-12-18T00:00:00+01:00",
            "late"
        )]));
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
    }

    #[test]
    fn the_days_of_a_clock_change_are_told_by_the_new_offset() {
        // Clocks go back in New York on 2026-11-01: that day has 25 hours.
        let now = "2026-10-31T12:00:00Z".parse().unwrap();
        let york = zone("America/New_York", now);
        let answers = answer(json!([
            // From 23:00 on the 31st for 25 hours: ends at 23:00 on 11-01 (EST), so day 1.
            timed(
                "2026-10-31T23:00:00-04:00",
                "2026-11-01T23:00:00-05:00",
                "long"
            ),
            // Starts at 01:30 EST, the second 01:30 of the 1st.
            timed(
                "2026-11-01T01:30:00-05:00",
                "2026-11-01T02:00:00-05:00",
                "again"
            ),
            // Ends exactly at midnight on the 2nd, so it is not on the 2nd.
            timed(
                "2026-11-01T20:00:00-05:00",
                "2026-11-02T00:00:00-05:00",
                "evening"
            ),
        ]));
        let s = shape(&[&answers], york, now, DAYS_MAX);
        assert_eq!(s.date, day("2026-10-31"));
        assert_eq!(s.event_counts, [1, 3, 0, 0]);
        // Without the change in the zone, the day has 24 hours: the long event spills into
        // day 2, and the evening one starts a day late.
        let flat = TimeZone {
            offset_s: -4 * 3600,
            next: None,
        };
        let s = shape(&[&answers], flat, now, DAYS_MAX);
        assert_eq!(s.event_counts, [1, 3, 1, 0]);
        // And the same in spring: 23 hours.
        let now = "2026-03-07T12:00:00Z".parse().unwrap();
        let york = zone("America/New_York", now);
        let answers = answer(json!([timed(
            "2026-03-07T23:00:00-05:00",
            "2026-03-08T23:00:00-04:00",
            "short"
        )]));
        let s = shape(&[&answers], york, now, DAYS_MAX);
        assert_eq!(s.event_counts, [1, 1, 0, 0]);
    }

    #[test]
    fn two_instances_of_a_recurring_event_are_both_kept() {
        let mut a = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "standup",
        );
        let mut b = timed(
            "2026-12-18T09:00:00+01:00",
            "2026-12-18T10:00:00+01:00",
            "standup",
        );
        a["uid"] = json!("u1");
        b["uid"] = json!("u1");
        b["recurrence_id"] = json!("2026-12-18T09:00:00+01:00");
        let s = shaped(json!([a, b]));
        assert_eq!(s.events.len(), 2);
        assert_eq!(s.event_counts, [1, 1, 0, 0]);
    }

    #[test]
    fn the_same_event_in_two_calendars_is_sent_once_and_confirmed_wins() {
        let mut maybe = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "x",
        );
        maybe["status"] = json!("tentative");
        let sure = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "x",
        );
        for order in [[&maybe, &sure], [&sure, &maybe]] {
            let a = answer(json!([order[0]]));
            let b = answer(json!([order[1]]));
            let s = shape(&[&a, &b], berlin(), now(), DAYS_MAX);
            assert_eq!(s.events.len(), 1);
            assert!(!s.events[0].tentative);
            assert_eq!(s.event_counts, [1, 0, 0, 0]);
        }
        // Two tentative copies are one tentative event.
        let a = answer(json!([maybe]));
        let s = shape(&[&a, &a], berlin(), now(), DAYS_MAX);
        assert_eq!(s.events.len(), 1);
        assert!(s.events[0].tentative);
    }

    #[test]
    fn a_title_of_40_bytes_is_kept_and_41_is_cut() {
        let kept = "a".repeat(TITLE_MAX);
        assert_eq!(title(&kept), kept);
        let cut = title(&"a".repeat(TITLE_MAX + 1));
        assert_eq!(cut, format!("{}{ELLIPSIS}", "a".repeat(CUT_MAX)));
        assert_eq!(cut.len(), TITLE_MAX);
    }

    #[test]
    fn a_title_is_cut_at_a_grapheme_boundary_and_a_flag_stays_whole() {
        // A family emoji is one cluster of 25 bytes; this one would start at byte 20.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";
        assert_eq!(family.len(), 25);
        let text = format!("{}{family}tail", "a".repeat(20));
        let cut = title(&text);
        assert_eq!(cut, format!("{}{ELLIPSIS}", "a".repeat(20)));
        // A cluster that ends inside the limit stays whole.
        let text = format!("{}{family}{}", "b".repeat(10), "c".repeat(20));
        let cut = title(&text);
        assert!(cut.len() <= TITLE_MAX);
        assert!(cut.starts_with(&format!("{}{family}", "b".repeat(10))));
        assert!(cut.ends_with(ELLIPSIS));
        // A multibyte letter is not split either.
        let cut = title(&"\u{e9}".repeat(30));
        assert_eq!(cut, format!("{}{ELLIPSIS}", "\u{e9}".repeat(18)));
        // A flag at the end is kept whole when trimmed, and cut whole: it is 28 bytes and
        // starts at byte 20.
        let scotland = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        let text = format!(" Match {scotland}\u{200b} ");
        assert_eq!(title(&text), format!("Match {scotland}"));
        let text = format!("{}{scotland}tail", "a".repeat(20));
        assert_eq!(title(&text), format!("{}{ELLIPSIS}", "a".repeat(20)));
        assert_eq!(title(scotland), scotland);
    }

    #[test]
    fn a_title_is_trimmed_and_an_empty_one_stays_empty() {
        assert_eq!(
            title(" \t\u{200b}\u{feff}Dinner \u{1f35d}\u{200e}\n"),
            "Dinner \u{1f35d}"
        );
        assert_eq!(title(" \u{200b} "), "");
        let s = shaped(json!([{"start": "2026-12-17", "all_day": true}]));
        assert_eq!(s.events[0].title, "");
    }

    #[test]
    fn titles_are_prepared_for_the_device_before_the_cut() {
        // A bare emoji gains a selector, and the cut measures the bytes with it.
        let heart = "\u{2764}\u{fe0f}";
        assert_eq!(prepared("\u{2764}"), heart);
        let text = format!("{}\u{2764}{}", "a".repeat(30), "b".repeat(10));
        let cut = prepared(&text);
        assert!(cut.len() <= TITLE_MAX);
        assert!(cut.starts_with(&format!("{}{heart}", "a".repeat(30))));
        assert_eq!(prepared("e\u{301}"), "\u{e9}");
    }

    #[test]
    fn long_titles_with_the_same_start_are_two_events_counted_and_one_sent() {
        let start = "a".repeat(37);
        let mut events = Vec::new();
        for tail in ["x tail", "y tail"] {
            events.push(timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T10:00:00+01:00",
                &format!("{start}{tail}"),
            ));
        }
        let s = shaped(Value::Array(events.clone()));
        assert_eq!(s.event_counts, [2, 0, 0, 0]);
        assert_eq!(s.events.len(), 1);
        assert_eq!(s.events[0].title, format!("{start}{ELLIPSIS}"));
        assert_eq!(s.problems.left_out, 1);
        // Either order gives the same calendar, and it encodes.
        events.reverse();
        assert_eq!(s, shaped(Value::Array(events.clone())));
        let list = s.events();
        minicbor::to_vec(s.calendar(&list)).unwrap();
        // The same long title twice is one event, as before.
        let same = [events[0].clone(), events[0].clone()];
        let s = shaped(Value::Array(same.to_vec()));
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
    }

    #[test]
    fn problems_are_counted_and_a_failed_calendar_gives_nothing() {
        let good = answer(json!([
            timed("2026-12-17T09:00:00+01:00", "2026-12-17T08:00:00+01:00", "bad"),
            {"summary": "no start", "all_day": false},
        ]));
        let s = shape(&[&Answer::Failed, &good], berlin(), now(), DAYS_MAX);
        assert_eq!(
            s.problems,
            Problems {
                failed: 1,
                unusable: 2,
                left_out: 0
            }
        );
        // The failed calendar gives nothing; alone, it leaves nothing.
        let kept = answer(json!([timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "kept"
        )]));
        let s = shape(&[&Answer::Failed, &kept], berlin(), now(), DAYS_MAX);
        assert_eq!(s.events.len(), 1);
        let s = shape(&[&Answer::Failed], berlin(), now(), DAYS_MAX);
        assert!(s.events.is_empty());
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
    }

    #[test]
    fn a_day_sends_20_events_and_counts_all_25() {
        let events: Vec<_> = (0..25)
            .map(|i| {
                timed(
                    &format!("2026-12-17T{:02}:00:00+01:00", i % 24),
                    &format!("2026-12-17T{:02}:30:00+01:00", i % 24),
                    &format!("e{i:02}"),
                )
            })
            .collect();
        let s = shaped(Value::Array(events));
        assert_eq!(s.event_counts, [25, 0, 0, 0]);
        assert_eq!(s.events.len(), DAY_EVENTS);
        // The first 20 in the wire's order: the earliest starts.
        let sorted = s.events();
        assert!(sorted.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(s.events[0].title, "e00");
    }

    #[test]
    fn an_event_on_two_days_counts_on_both_and_is_sent_if_first_on_either() {
        // 20 events on the 17th, then one overnight event that is 21st on the 17th but first on
        // the 18th, and so is sent.
        let mut events: Vec<_> = (0..20)
            .map(|i| {
                timed(
                    &format!("2026-12-17T08:{i:02}:00+01:00"),
                    &format!("2026-12-17T08:{i:02}:30+01:00"),
                    "x",
                )
            })
            .collect();
        events.push(timed(
            "2026-12-17T23:00:00+01:00",
            "2026-12-18T01:00:00+01:00",
            "night",
        ));
        let s = shaped(Value::Array(events));
        assert_eq!(s.event_counts, [21, 1, 0, 0]);
        assert_eq!(s.events.len(), 21);
        assert!(s.events.iter().any(|e| e.title == "night"));
    }

    #[test]
    fn events_outside_the_window_are_left_out_and_not_counted() {
        let s = shaped(json!([
            timed(
                "2026-12-16T09:00:00+01:00",
                "2026-12-16T10:00:00+01:00",
                "before"
            ),
            timed(
                "2026-12-21T00:00:00+01:00",
                "2026-12-21T01:00:00+01:00",
                "after"
            ),
            timed(
                "2026-12-20T23:00:00+01:00",
                "2026-12-21T01:00:00+01:00",
                "edge"
            ),
            all_day("2026-12-16", "2026-12-17", "yesterday"),
            all_day("2026-12-16", "2026-12-18", "begun"),
        ]));
        let titles: Vec<_> = s.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["begun", "edge"]);
        assert_eq!(s.event_counts, [1, 0, 0, 1]);
        // Not on a day of the window is not a problem either.
        assert_eq!(s.problems, Problems::default());
    }

    #[test]
    fn the_largest_calendar_encodes() {
        // 25 events a day on four days, with long titles, over two calendars.
        let mut one = Vec::new();
        let mut two = Vec::new();
        for d in 17..=20 {
            for i in 0..25 {
                let e = timed(
                    &format!("2026-12-{d}T{:02}:{:02}:00+01:00", i / 2 + 6, (i % 2) * 30),
                    &format!(
                        "2026-12-{d}T{:02}:{:02}:00+01:00",
                        i / 2 + 6,
                        (i % 2) * 30 + 15
                    ),
                    &format!("{} {i}", "\u{1f4c5}".repeat(12)),
                );
                if i % 2 == 0 { &mut one } else { &mut two }.push(e);
            }
        }
        let (a, b) = (answer(Value::Array(one)), answer(Value::Array(two)));
        let s = shape(&[&a, &b], berlin(), now(), DAYS_MAX);
        assert_eq!(s.event_counts, [25; DAYS_MAX]);
        assert_eq!(s.events.len(), EVENTS_MAX);
        assert!(s.events.iter().all(|e| e.title.len() <= TITLE_MAX));
        let events = s.events();
        let bytes = minicbor::to_vec(s.calendar(&events)).unwrap();
        let back: Calendar<'_> = minicbor::decode(&bytes).unwrap();
        assert_eq!(back, s.calendar(&events));
    }

    #[test]
    fn the_same_answers_give_the_same_bytes() {
        let raw = json!([
            all_day("2026-12-18", "2026-12-19", "b"),
            timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T10:00:00+01:00",
                "a"
            ),
        ]);
        let encode = |s: Shaped| {
            let events = s.events();
            minicbor::to_vec(s.calendar(&events)).unwrap()
        };
        let first = encode(shaped(raw.clone()));
        assert_eq!(first, encode(shaped(raw.clone())));
        // Home Assistant's order does not matter.
        let mut reversed = raw.as_array().unwrap().clone();
        reversed.reverse();
        assert_eq!(first, encode(shaped(Value::Array(reversed))));
    }

    #[test]
    fn fewer_days_cover_fewer_days_and_count_only_those() {
        let s = shape(
            &[&answer(json!([
                timed(
                    "2026-12-17T09:00:00+01:00",
                    "2026-12-17T10:00:00+01:00",
                    "now"
                ),
                timed(
                    "2026-12-19T09:00:00+01:00",
                    "2026-12-19T10:00:00+01:00",
                    "later"
                ),
            ]))],
            berlin(),
            now(),
            2,
        );
        assert_eq!(s.days, 2);
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
        assert_eq!(s.events.len(), 1);
        let events = s.events();
        assert_eq!(s.calendar(&events).days, 2);
    }

    #[test]
    fn only_what_goes_on_the_wire_tells_two_calendars_apart() {
        let long = |tail: &str| {
            let title = format!("{}{tail}", "a".repeat(TITLE_MAX));
            shaped(json!([timed(
                "2026-12-17T09:00:00+01:00",
                "2026-12-17T10:00:00+01:00",
                &title
            )]))
        };
        // The titles differ past the cut and are the same on the wire.
        let (one, two) = (long("x"), long("y"));
        assert_ne!(one, two);
        assert!(one.same_calendar(&two));
        // A different title before the cut, a different status and a different time are sent.
        let titled = |title: &str, status: &str, start: &str| {
            shaped(json!([{"start": start, "end": "2026-12-17T11:00:00+01:00",
                           "summary": title, "all_day": false, "status": status}]))
        };
        let base = titled("one", "confirmed", "2026-12-17T09:00:00+01:00");
        assert!(base.same_calendar(&titled("one", "confirmed", "2026-12-17T09:00:00+01:00")));
        assert!(!base.same_calendar(&titled("two", "confirmed", "2026-12-17T09:00:00+01:00")));
        assert!(!base.same_calendar(&titled("one", "tentative", "2026-12-17T09:00:00+01:00")));
        assert!(!base.same_calendar(&titled("one", "confirmed", "2026-12-17T09:30:00+01:00")));
        // Another number of events is another calendar.
        assert!(!base.same_calendar(&shaped(json!([]))));
    }
}

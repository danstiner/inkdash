//! Home Assistant's calendar events shaped into the calendar widget.

use std::cmp::Ordering;

use icu_properties::CodePointMapData;
use icu_properties::props::GeneralCategory;
use icu_segmenter::GraphemeClusterSegmenter;
use jiff::Timestamp;
use jiff::civil::Date as CivilDate;
use jiff::tz::TimeZone;
use protocol::calendar::{Calendar, DAYS_MAX, EVENTS_MAX, Event, TITLE_MAX, When};
use protocol::{Date, TimeZoneChange, UtcSeconds};

use crate::ha::calendar::{Answer, RawEvent};
use crate::shape::{date_at, next_offset_change, start_of};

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
    /// How many events each day has in all, those left out included.
    pub event_counts: [u16; DAYS_MAX],
    /// The events to send, in the wire's order.
    pub events: Vec<Owned>,
}

impl Shaped {
    /// The events as the wire takes them.
    pub fn events(&self) -> Vec<Event<'_>> {
        self.events.iter().map(Owned::event).collect()
    }

    /// The calendar over `events`, which are [`Shaped::events`].
    pub fn calendar<'a>(&self, events: &'a [Event<'a>]) -> Calendar<'a> {
        Calendar {
            date: self.date,
            days: DAYS_MAX as u8,
            event_counts: self.event_counts,
            events: events.into(),
        }
    }
}

/// An event that owns its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    pub when: When,
    pub tentative: bool,
    pub title: String,
}

impl Owned {
    fn event(&self) -> Event<'_> {
        Event {
            when: self.when,
            tentative: self.tentative,
            title: &self.title,
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        self.event().cmp(&other.event())
    }

    /// Whether the two are the same event, whether tentative or not.
    fn same_as(&self, other: &Self) -> bool {
        self.when == other.when && self.title == other.title
    }
}

/// The calendar for the local days from the one `now` falls in, from the answers of one widget's
/// calendars.
///
/// - Events not on any of the days are left out, and not counted.
/// - An event that cannot be used, and a calendar that failed, are left out, and logged as
///   counts.
/// - The same event in two calendars is sent once, the confirmed copy before a tentative one.
/// - No more than [`DAY_EVENTS`] events of each day are sent, the first in the wire's order. An
///   event is sent if it is among the first of any day it is on.
///
/// It reads no clock and keeps nothing, so the same answers give the same calendar.
pub fn shape(answers: &[&Answer], zone: &TimeZone, now: Timestamp) -> Shaped {
    let today = date_at(zone, now);
    let house = house_zone(zone, now);
    let first = Date(epoch_day(today));
    let last = first.saturating_add(DAYS_MAX as i64 - 1);

    let mut failed = 0;
    let mut unusable = 0;
    let mut all = Vec::new();
    for answer in answers {
        match answer {
            Answer::Failed => failed += 1,
            Answer::Events(raws) => {
                for raw in raws {
                    match owned(raw) {
                        Some(event) => all.push(event),
                        None => unusable += 1,
                    }
                }
            }
        }
    }

    // Only the days of the window matter.
    all.retain(|event| {
        let (from, to) = event.event().dates(house);
        from <= last && first <= to
    });
    // Equal events but for the status are next to each other, the confirmed one first.
    all.sort_by(Owned::cmp);
    all.dedup_by(|later, earlier| earlier.same_as(later));

    let mut counts = [0usize; DAYS_MAX];
    let mut sent = vec![false; all.len()];
    for (day, count) in counts.iter_mut().enumerate() {
        let date = first.saturating_add(day as i64);
        for (i, event) in all.iter().enumerate() {
            if event.event().is_on(date, house) {
                if *count < DAY_EVENTS {
                    sent[i] = true;
                }
                *count += 1;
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

    if failed + unusable + (events.len() < total) as usize > 0 {
        log::warn!(
            "calendar: {failed} calendars failed, {unusable} events unusable, {} left out",
            total - events.len()
        );
    }
    Shaped {
        date: first,
        event_counts: counts.map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
        events,
    }
}

/// The house's offset now and its next change inside the window, as the calendar's days are
/// told by it.
fn house_zone(zone: &TimeZone, now: Timestamp) -> protocol::TimeZone {
    let today = date_at(zone, now);
    let ends = today
        .checked_add(jiff::Span::new().days(DAYS_MAX as i64))
        .map_or(Timestamp::MAX, |date| start_of(zone, date));
    protocol::TimeZone {
        offset_s: zone.to_offset(now).seconds(),
        next: next_offset_change(zone, now, ends).map(|(at, offset_s)| TimeZoneChange {
            at: UtcSeconds(at.as_second()),
            offset_s,
        }),
    }
}

/// Days since 1970-01-01.
fn epoch_day(date: CivilDate) -> i32 {
    (date - CivilDate::constant(1970, 1, 1)).get_days()
}

/// The event as the wire carries it, or None when it cannot be used: a time that does not
/// read, an end before the start, a length or a date the wire has no room for, or a status
/// that is not `confirmed` or `tentative`.
fn owned(raw: &RawEvent) -> Option<Owned> {
    let tentative = match raw.status() {
        None | Some("confirmed") => false,
        Some("tentative") => true,
        Some(_) => return None,
    };
    let when = if raw.all_day()? {
        all_day(raw)?
    } else {
        timed(raw)?
    };
    Some(Owned {
        when,
        tentative,
        title: title(raw.summary().unwrap_or("")),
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

/// A timed event: its start in whole seconds and its length in minutes, rounded up, so it never
/// ends early. No end is no length.
fn timed(raw: &RawEvent) -> Option<When> {
    let start: Timestamp = raw.start()?.parse().ok()?;
    let nanos = match raw.end() {
        None => 0,
        Some(end) => {
            let end: Timestamp = end.parse().ok()?;
            let nanos = end.as_nanosecond() - start.as_nanosecond();
            if nanos < 0 {
                return None;
            }
            nanos
        }
    };
    const MINUTE: i128 = 60_000_000_000;
    Some(When::Timed {
        start: UtcSeconds(u32::try_from(start.as_second()).ok()?.into()),
        duration_min: u32::try_from((nanos + MINUTE - 1) / MINUTE).ok()?,
    })
}

/// The title without whitespace and invisible format characters at its ends, and when it is
/// over [`TITLE_MAX`] bytes, cut at a grapheme boundary and ended with an ellipsis.
fn title(summary: &str) -> String {
    let text = trim(summary);
    if text.len() <= TITLE_MAX {
        return text.to_string();
    }
    let cut = GraphemeClusterSegmenter::new()
        .segment_str(text)
        .take_while(|&at| at <= CUT_MAX)
        .last()
        .unwrap_or(0);
    format!("{}{ELLIPSIS}", trim(&text[..cut]))
}

fn trim(text: &str) -> &str {
    let format = CodePointMapData::<GeneralCategory>::new();
    text.trim_matches(|c: char| c.is_whitespace() || format.get(c) == GeneralCategory::Format)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn berlin() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    fn now() -> Timestamp {
        "2026-12-17T10:00:00Z".parse().unwrap()
    }

    fn answer(events: Value) -> Answer {
        Answer::read(Some(&events)).unwrap()
    }

    fn shaped(events: Value) -> Shaped {
        shape(&[&answer(events)], &berlin(), now())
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
        let late = shape(&[], &berlin(), "2026-12-17T23:30:00Z".parse().unwrap());
        assert_eq!(late.date, day("2026-12-18"));
    }

    #[test]
    fn an_all_day_end_is_exclusive() {
        let s = shaped(json!([all_day("2026-12-18", "2026-12-20", "trip")]));
        assert_eq!(
            whens(&s),
            [When::AllDay {
                date: day("2026-12-18"),
                days: 2
            }]
        );
        assert_eq!(s.event_counts, [0, 1, 1, 0]);
    }

    #[test]
    fn an_all_day_event_with_equal_dates_or_no_end_is_one_day() {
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
    fn a_timed_event_without_an_end_has_no_length() {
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
                    duration_min: 60
                },
                When::Timed {
                    start: at("2026-12-17T11:00:00Z"),
                    duration_min: 30
                },
            ]
        );
    }

    #[test]
    fn a_length_of_zero_is_kept() {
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
    fn a_status_is_confirmed_when_absent_and_tentative_when_said() {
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
    }

    #[test]
    fn another_status_makes_an_event_unusable() {
        let mut gone = timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "x",
        );
        gone["status"] = json!("cancelled");
        let mut odd = gone.clone();
        odd["status"] = json!("mostly");
        let s = shaped(json!([gone, odd]));
        assert!(s.events.is_empty());
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
    }

    #[test]
    fn an_event_ending_at_local_midnight_is_not_on_the_next_day() {
        let s = shaped(json!([timed(
            "2026-12-17T22:00:00+01:00",
            "2026-12-18T00:00:00+01:00",
            "late"
        )]));
        assert_eq!(s.event_counts, [1, 0, 0, 0]);
    }

    #[test]
    fn an_overnight_event_is_on_both_days() {
        let s = shaped(json!([timed(
            "2026-12-17T22:00:00+01:00",
            "2026-12-18T02:00:00+01:00",
            "night"
        )]));
        assert_eq!(s.event_counts, [1, 1, 0, 0]);
        assert_eq!(s.events.len(), 1);
    }

    #[test]
    fn the_days_of_a_clock_change_are_told_by_the_new_offset() {
        // Clocks go back in New York on 2026-11-01: that day has 25 hours.
        let york = TimeZone::get("America/New_York").unwrap();
        let now = "2026-10-31T12:00:00Z".parse().unwrap();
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
        let s = shape(&[&answers], &york, now);
        assert_eq!(s.date, day("2026-10-31"));
        assert_eq!(s.event_counts, [1, 3, 0, 0]);
        // And the same in spring: 23 hours.
        let now = "2026-03-07T12:00:00Z".parse().unwrap();
        let answers = answer(json!([timed(
            "2026-03-07T23:00:00-05:00",
            "2026-03-08T23:00:00-04:00",
            "short"
        )]));
        let s = shape(&[&answers], &york, now);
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
            let s = shape(&[&a, &b], &berlin(), now());
            assert_eq!(s.events.len(), 1);
            assert!(!s.events[0].tentative);
            assert_eq!(s.event_counts, [1, 0, 0, 0]);
        }
        // Two tentative copies are one tentative event.
        let a = answer(json!([maybe]));
        let s = shape(&[&a, &a], &berlin(), now());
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
    fn a_title_is_cut_at_a_grapheme_boundary() {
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
    }

    #[test]
    fn a_failed_calendar_gives_nothing_and_the_others_still_show() {
        let good = answer(json!([timed(
            "2026-12-17T09:00:00+01:00",
            "2026-12-17T10:00:00+01:00",
            "kept"
        )]));
        let s = shape(&[&Answer::Failed, &good], &berlin(), now());
        assert_eq!(s.events.len(), 1);
        let s = shape(&[&Answer::Failed], &berlin(), now());
        assert!(s.events.is_empty());
        assert_eq!(s.event_counts, [0; DAYS_MAX]);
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
        let s = shape(&[&a, &b], &berlin(), now());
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
}

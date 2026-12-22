//! The calendar entities followed: the events as Home Assistant sends them, and the window they
//! are asked for.

use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use serde_json::Value;

use super::states::EntityId;

/// How many local days a subscription covers, counting today.
pub const WINDOW_DAYS: i64 = 4;

/// The latest answer of each followed calendar that has answered since the connection was made
/// or the window last moved, and the window they answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answers {
    window: Option<String>,
    held: BTreeMap<EntityId, Answer>,
}

impl Answers {
    pub fn new() -> Self {
        Self::default()
    }

    /// The start of the window the answers are for, as [`Window::start`] writes it. None until the
    /// subscriptions are made, and after the connection is lost.
    pub fn window(&self) -> Option<&str> {
        self.window.as_deref()
    }

    /// Drops every answer: the calendars are asked again for the window starting at `window`.
    pub fn ask(&mut self, window: &str) {
        self.held.clear();
        self.window = Some(window.into());
    }
}

impl std::ops::Deref for Answers {
    type Target = BTreeMap<EntityId, Answer>;

    fn deref(&self) -> &Self::Target {
        &self.held
    }
}

impl std::ops::DerefMut for Answers {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.held
    }
}

/// A calendar's latest answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// The events in the window, in Home Assistant's order.
    Events(Vec<RawEvent>),
    /// The calendar has no events to give: Home Assistant refused the subscription, or could not
    /// fetch them, or answered something that is not a list.
    Failed,
}

impl Answer {
    /// The answer an event's `events` holds: a list of events, or `null` when the fetch failed. A
    /// missing key or another kind of value is not Home Assistant's doing, so it is an error.
    pub fn read(events: Option<&Value>) -> Result<Answer, Odd> {
        match events {
            Some(Value::Array(items)) => Ok(Answer::Events(
                items.iter().cloned().map(RawEvent).collect(),
            )),
            Some(Value::Null) => Ok(Answer::Failed),
            _ => Err(Odd),
        }
    }
}

/// An answer that is neither a list nor `null`.
#[derive(Debug, PartialEq)]
pub struct Odd;

/// An event as Home Assistant sent it. Nothing is checked: reading it is up to the caller, and an
/// item that is not an object reads as having no fields.
#[derive(Clone, Debug, PartialEq)]
pub struct RawEvent(Value);

impl RawEvent {
    /// A date for an all-day event, a date and time otherwise.
    pub fn start(&self) -> Option<&str> {
        self.text("start")
    }

    /// As `start`; an all-day event's end is the day after its last.
    pub fn end(&self) -> Option<&str> {
        self.text("end")
    }

    pub fn summary(&self) -> Option<&str> {
        self.text("summary")
    }

    pub fn all_day(&self) -> Option<bool> {
        self.0["all_day"].as_bool()
    }

    /// `confirmed` or `tentative`, when the calendar says.
    pub fn status(&self) -> Option<&str> {
        self.text("status")
    }

    /// Any other field, such as `uid` or `location`.
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.0[name].as_str()
    }
}

/// The entities to follow, each once and in the order given.
pub fn distinct(entities: &[EntityId]) -> Vec<&str> {
    let mut seen = Vec::new();
    for entity in entities {
        if !seen.contains(&entity.as_str()) {
            seen.push(entity);
        }
    }
    seen
}

/// The span a subscription asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Today's local midnight, as ISO 8601 with the zone's offset.
    pub start: String,
    /// The local midnight `WINDOW_DAYS` days on, written the same way.
    pub end: String,
    /// When the window is out of date: the start of the next local day.
    pub moves_at: Timestamp,
}

/// The window for the local day `now` falls in. None when a date is out of range.
pub fn window(zone: &TimeZone, now: Timestamp) -> Option<Window> {
    let today = zone.to_datetime(now).date();
    let end = today.checked_add(Span::new().days(WINDOW_DAYS)).ok()?;
    Some(Window {
        start: iso(zone, midnight(zone, today)?),
        end: iso(zone, midnight(zone, end)?),
        moves_at: midnight(zone, today.tomorrow().ok()?)?,
    })
}

/// The first instant of `date` that exists: a clock change can skip midnight.
fn midnight(zone: &TimeZone, date: Date) -> Option<Timestamp> {
    Some(date.to_zoned_datetime(zone.clone()).ok()?.timestamp())
}

fn iso(zone: &TimeZone, at: Timestamp) -> String {
    let t = zone.to_datetime(at);
    let offset = zone.to_offset(at).seconds();
    let (sign, minutes) = (if offset < 0 { '-' } else { '+' }, offset.abs() / 60);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        minutes / 60,
        minutes % 60
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    #[test]
    fn the_window_is_four_local_days_from_midnight() {
        let now = "2026-12-17T10:30:00Z".parse().unwrap();
        let got = window(&zone("Europe/Berlin"), now).unwrap();
        assert_eq!(got.start, "2026-12-17T00:00:00+01:00");
        assert_eq!(got.end, "2026-12-21T00:00:00+01:00");
        assert_eq!(got.moves_at, "2026-12-17T23:00:00Z".parse().unwrap());
    }

    #[test]
    fn a_window_over_a_clock_change_ends_at_the_local_midnight() {
        // Clocks go back on 2026-11-01 in New York.
        let now = "2026-10-31T12:00:00Z".parse().unwrap();
        let got = window(&zone("America/New_York"), now).unwrap();
        assert_eq!(got.start, "2026-10-31T00:00:00-04:00");
        assert_eq!(got.end, "2026-11-04T00:00:00-05:00");
    }

    #[test]
    fn the_day_after_a_late_evening_is_the_next_window() {
        // 23:30 in Berlin, and 00:30 there the next day.
        let berlin = zone("Europe/Berlin");
        let before = window(&berlin, "2026-12-17T22:30:00Z".parse().unwrap()).unwrap();
        let after = window(&berlin, "2026-12-17T23:30:00Z".parse().unwrap()).unwrap();
        assert_eq!(before.start, "2026-12-17T00:00:00+01:00");
        assert_eq!(after.start, "2026-12-18T00:00:00+01:00");
    }

    #[test]
    fn a_list_is_kept_and_null_is_failed() {
        let list = json!([{"start": "2026-12-17", "end": "2026-12-18", "summary": "x",
                           "all_day": true, "uid": "u1"}]);
        let Ok(Answer::Events(events)) = Answer::read(Some(&list)) else {
            panic!("a list is events");
        };
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].start(), Some("2026-12-17"));
        assert_eq!(events[0].all_day(), Some(true));
        assert_eq!(events[0].status(), None);
        assert_eq!(events[0].field("uid"), Some(&json!("u1")));
        assert_eq!(Answer::read(Some(&Value::Null)), Ok(Answer::Failed));
    }

    #[test]
    fn anything_else_is_odd() {
        for odd in [None, Some(json!("none")), Some(json!({})), Some(json!(3))] {
            assert_eq!(Answer::read(odd.as_ref()), Err(Odd), "{odd:?}");
        }
    }

    #[test]
    fn an_entity_named_twice_is_followed_once() {
        let named = [
            "calendar.a".to_string(),
            "calendar.b".into(),
            "calendar.a".into(),
        ];
        assert_eq!(distinct(&named), ["calendar.a", "calendar.b"]);
    }
}

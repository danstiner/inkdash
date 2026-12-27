//! The to-do widget's list: one of Home Assistant's to-do lists, as its `todo/item/subscribe`
//! sends it, whole, when subscribed and each time it changes.
//!
//! An item is the integration's `TodoItem`: a `summary`, a `uid`, a `status` of `needs_action`
//! or `completed`, and a `due` date or time as ISO 8601 text, each `null` when it is not set.

use std::hash::{DefaultHasher, Hash, Hasher};

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use protocol::{Due, TODO_TITLE_MAX, TODOS_MAX, Todo, TodoList};
use serde_json::Value;

use crate::text::{cut, display};

/// An item as Home Assistant lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub uid: String,
    pub title: String,
    pub done: bool,
    /// When it is due, as Home Assistant writes it: a date, or a time with or without an offset.
    pub due: Option<String>,
}

/// The items of a list event, in Home Assistant's order: none if one has no summary or no uid.
pub fn items(items: &Value) -> Option<Vec<Item>> {
    let item = |item: &Value| {
        let text = |key: &str| item[key].as_str();
        Some(Item {
            uid: text("uid")?.into(),
            title: text("summary")?.into(),
            done: text("status") == Some("completed"),
            due: text("due").map(Into::into),
        })
    };
    items.as_array()?.iter().map(item).collect()
}

/// The list as the device is sent it. It owns the text that [`Todo`] borrows, so build the
/// items with [`Shaped::todos`] and the list over them with [`Shaped::list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    items: Vec<Owned>,
    more: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Owned {
    id: u32,
    title: String,
    done: bool,
    due: Option<(protocol::Date, String)>,
}

/// `items` for the device, on the home's date at `now`: the open ones that are overdue first,
/// the longest overdue at the top, then the other open ones, then the done ones. Each group
/// keeps Home Assistant's order. The items past [`TODOS_MAX`] are counted.
pub fn shape(items: &[Item], zone: &TimeZone, now: Timestamp) -> Shaped {
    let today = zone.to_datetime(now).date();
    let mut dated: Vec<(&Item, Option<Date>)> = items
        .iter()
        .map(|item| (item, item.due.as_deref().and_then(|due| date(due, zone))))
        .collect();
    // The sort is stable.
    dated.sort_by_key(|(item, due)| {
        let overdue = due.filter(|due| !item.done && *due < today);
        (item.done, overdue.unwrap_or(Date::MAX))
    });
    let more = dated.len().saturating_sub(TODOS_MAX);
    let items = dated.iter().take(TODOS_MAX).map(|(item, due)| Owned {
        id: id(&item.uid),
        title: cut(&display(&item.title), TODO_TITLE_MAX),
        done: item.done,
        due: due.map(|due| {
            let day = (due - Date::constant(1970, 1, 1)).get_days();
            (protocol::Date(day), due.strftime("%-d %b").to_string())
        }),
    });
    Shaped {
        items: items.collect(),
        more: u16::try_from(more).unwrap_or(u16::MAX),
    }
}

/// The home's date of `due`. A time with no offset is the home's own.
fn date(due: &str, zone: &TimeZone) -> Option<Date> {
    match due.parse::<Timestamp>() {
        Ok(at) => Some(zone.to_datetime(at).date()),
        Err(_) => due.parse::<DateTime>().ok().map(DateTime::date),
    }
}

/// What names the item with this `uid` in a request: a hash, so an id from a list that has
/// since changed names the same item or none. It need only be the same while this build runs.
pub fn id(uid: &str) -> u32 {
    let mut hasher = DefaultHasher::new();
    uid.hash(&mut hasher);
    hasher.finish() as u32
}

impl Shaped {
    /// The items as the wire takes them.
    pub fn todos(&self) -> Vec<Todo<'_>> {
        let items = self.items.iter().map(|item| Todo {
            id: item.id,
            title: &item.title,
            done: item.done,
            due: item
                .due
                .as_ref()
                .map(|(date, label)| Due { date: *date, label }),
        });
        items.collect()
    }

    /// The widget, over [`Shaped::todos`].
    pub fn list<'a>(&self, todos: &'a [Todo<'a>]) -> TodoList<'a> {
        TodoList {
            items: todos.into(),
            more: self.more,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_list_is_shaped_overdue_first_and_done_last_and_capped() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let now: Timestamp = "2026-12-30T17:00:00Z".parse().unwrap();
        let answer = json!([
            {"summary": "Later", "uid": "1", "status": "needs_action", "due": "2027-01-04"},
            {"summary": "Done", "uid": "2", "status": "completed", "due": "2026-12-01"},
            {"summary": "Yesterday", "uid": "3", "status": "needs_action", "due": "2026-12-29"},
            {"summary": "Plain", "uid": "4", "status": "needs_action"},
            // The evening of the 27th at home.
            {"summary": "Days ago", "uid": "5", "due": "2026-12-28T02:00:00+00:00"},
        ]);
        let items = items(&answer).unwrap();
        let shaped = shape(&items, &zone, now);
        let todos = shaped.todos();
        let seen: Vec<_> = todos
            .iter()
            .map(|t| (t.title, t.done, t.due.map(|due| due.label)))
            .collect();
        assert_eq!(
            seen,
            [
                ("Days ago", false, Some("27 Dec")),
                ("Yesterday", false, Some("29 Dec")),
                ("Later", false, Some("4 Jan")),
                ("Plain", false, None),
                ("Done", true, Some("1 Dec")),
            ]
        );
        assert_eq!(todos[0].id, id("5"));
        assert_eq!(todos[0].due.unwrap().date, protocol::Date(20_814));
        assert_eq!(super::items(&json!([{"summary": "No uid"}])), None);

        let many = vec![items[3].clone(); TODOS_MAX + 3];
        let shaped = shape(&many, &zone, now);
        let todos = shaped.todos();
        assert_eq!((todos.len(), shaped.list(&todos).more), (TODOS_MAX, 3));
    }
}

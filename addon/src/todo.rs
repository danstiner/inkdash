//! The to-do widget's list: one of Home Assistant's to-do lists, read with `todo.get_items`.
//!
//! The answer's items are the integration's `TodoItem`s with the fields that are not set left
//! out: a `summary`, a `uid`, a `status` of `needs_action` or `completed`, and a `due` date or
//! time as ISO 8601 text. An item with no summary or no uid is `Odd`.

use std::convert::Infallible;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use protocol::{Due, TODO_TITLE_MAX, TODOS_MAX, Todo, TodoList};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::sleep;

use crate::ha::call::{CallError, Client};
use crate::ha::session::ANSWER_WITHIN;
use crate::text::{cut, display};

/// How often the list is read.
const READ_EVERY: Duration = Duration::from_secs(60);

/// An item as Home Assistant lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub uid: String,
    pub title: String,
    pub done: bool,
    /// When it is due, as Home Assistant writes it: a date, or a time with or without an offset.
    pub due: Option<String>,
}

/// The items of the list `entity`, done ones too, in Home Assistant's order.
pub async fn read(client: &Client, entity: &str) -> Result<Vec<Item>, CallError> {
    let data = json!({"entity_id": entity, "status": ["needs_action", "completed"]});
    let answer = client
        .call_service("todo", "get_items", data, ANSWER_WITHIN)
        .await?;
    let items = answer[entity]["items"].as_array().ok_or(CallError::Odd)?;
    items.iter().map(item).collect()
}

fn item(item: &Value) -> Result<Item, CallError> {
    let text = |key: &str| item[key].as_str();
    Ok(Item {
        uid: text("uid").ok_or(CallError::Odd)?.into(),
        title: text("summary").ok_or(CallError::Odd)?.into(),
        done: text("status") == Some("completed"),
        due: text("due").map(Into::into),
    })
}

/// Keeps `out` the list's items: read now and every `READ_EVERY` after. A read that fails
/// keeps the items last read, none before the first, and is logged when the one before worked.
pub async fn follow(
    client: Client,
    entity: String,
    out: watch::Sender<Option<Vec<Item>>>,
) -> Infallible {
    let mut failed = false;
    loop {
        match read(&client, &entity).await {
            Ok(items) => {
                failed = false;
                out.send_if_modified(|held| {
                    let news = held.as_ref() != Some(&items);
                    if news {
                        *held = Some(items);
                    }
                    news
                });
            }
            Err(e) => {
                if !std::mem::replace(&mut failed, true) {
                    log::warn!("to-do list: the read failed: {e:?}");
                }
            }
        }
        sleep(READ_EVERY).await;
    }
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
        let items: Vec<Item> = answer
            .as_array()
            .unwrap()
            .iter()
            .map(|i| item(i).unwrap())
            .collect();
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
        assert_eq!(item(&json!({"summary": "No uid"})), Err(CallError::Odd));

        let many = vec![items[3].clone(); TODOS_MAX + 3];
        let shaped = shape(&many, &zone, now);
        let todos = shaped.todos();
        assert_eq!((todos.len(), shaped.list(&todos).more), (TODOS_MAX, 3));
    }
}

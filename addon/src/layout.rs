//! The `layout` option: which widget fills which slot of the screen, and what it shows.
//!
//! Errors name the option and, where they can, a slot or a widget by its fixed name. They never
//! repeat a value the option held: an entity's ID, or any other text, can say where the home is.

use protocol::{SlotId, overview};
use serde_json::{Map, Value};

use crate::ha::states::EntityId;

/// What the screen shows, slot by slot.
#[derive(Clone, PartialEq, Eq)]
pub struct Layout {
    /// The clock, in the top row's wide slot.
    pub clock: bool,
    /// The weather entity whose forecast fills the slot beside the clock.
    pub weather: Option<EntityId>,
    /// The calendar widgets, in the order of their slots.
    pub calendars: Vec<CalendarWidget>,
}

/// A calendar widget: the slot it fills and the calendars it shows.
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarWidget {
    pub slot: SlotId,
    /// At least one, each once.
    pub calendars: Vec<EntityId>,
}

impl Default for Layout {
    /// The clock alone.
    fn default() -> Self {
        Layout {
            clock: true,
            weather: None,
            calendars: Vec::new(),
        }
    }
}

impl Layout {
    /// The layout the option holds: the default when it is absent, null or sets no slot.
    pub fn read(option: Option<&Value>) -> Result<Layout, String> {
        let slots = match option {
            None | Some(Value::Null) => return Ok(Layout::default()),
            Some(Value::Object(slots)) => slots,
            Some(_) => return Err(refused("must be a map from slot names to widgets")),
        };
        if slots
            .keys()
            .any(|key| !SLOTS.iter().any(|(name, _, _)| name == key))
        {
            let names: Vec<_> = SLOTS.iter().map(|(name, _, _)| *name).collect();
            return Err(refused(&format!(
                "has a slot that does not exist; the slots are {}",
                names.join(", ")
            )));
        }
        let mut layout = Layout {
            clock: false,
            weather: None,
            calendars: Vec::new(),
        };
        // The slots in their order, not the map's.
        let mut set = false;
        for (name, id, takes) in SLOTS {
            let Some(entry) = slots.get(name) else {
                continue;
            };
            let Some(widget) = Widget::read(name, takes, entry)? else {
                continue;
            };
            set = true;
            match widget {
                Widget::Clock => layout.clock = true,
                Widget::Weather(entity) => layout.weather = Some(entity),
                Widget::Calendar(calendars) => layout.calendars.push(CalendarWidget {
                    slot: id,
                    calendars,
                }),
            }
        }
        Ok(if set { layout } else { Layout::default() })
    }

    /// The calendars of every widget, each once, in the order of the slots.
    pub fn calendar_entities(&self) -> Vec<EntityId> {
        let mut all: Vec<EntityId> = Vec::new();
        for entity in self.calendars.iter().flat_map(|w| &w.calendars) {
            if !all.contains(entity) {
                all.push(entity.clone());
            }
        }
        all
    }
}

/// The counts only, never an ID.
impl std::fmt::Debug for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Layout")
            .field("clock", &self.clock)
            .field("weather_set", &self.weather.is_some())
            .field("calendar_widgets", &self.calendars.len())
            .field("calendars", &self.calendar_entities().len())
            .finish()
    }
}

/// What a slot can draw.
#[derive(Clone, Copy)]
enum Takes {
    Clock,
    Weather,
    Calendar,
}

/// The slots, in the order of the screen, with the one widget each draws.
const SLOTS: [(&str, SlotId, Takes); 9] = [
    ("top_1", overview::TOP_1, Takes::Clock),
    ("top_2", overview::TOP_2, Takes::Weather),
    ("middle_1", overview::MIDDLE_1, Takes::Calendar),
    ("middle_2", overview::MIDDLE_2, Takes::Calendar),
    ("middle_3", overview::MIDDLE_3, Takes::Calendar),
    ("bottom_1", overview::BOTTOM_1, Takes::Calendar),
    ("bottom_2", overview::BOTTOM_2, Takes::Calendar),
    ("bottom_3", overview::BOTTOM_3, Takes::Calendar),
    ("bottom_4", overview::BOTTOM_4, Takes::Calendar),
];

fn refused(what: &str) -> String {
    format!("the option layout {what}")
}

/// A slot's widget with its settings.
enum Widget {
    Clock,
    Weather(EntityId),
    Calendar(Vec<EntityId>),
}

impl Widget {
    /// The widget `entry` sets for the slot `name`, or none when the slot is left unset: an entry
    /// with no widget and no setting, as Home Assistant's form gives for a slot nobody filled.
    fn read(name: &str, takes: Takes, entry: &Value) -> Result<Option<Widget>, String> {
        let at = |what: &str| format!("the option layout.{name} {what}");
        let Value::Object(entry) = entry else {
            return Err(at("must be a map with a widget"));
        };
        if entry.keys().any(|k| !SETTINGS.contains(&k.as_str())) {
            return Err(at("has a setting that does not exist"));
        }
        let widget = match entry.get("widget") {
            None | Some(Value::Null) => None,
            Some(Value::String(w)) if w.is_empty() => None,
            Some(Value::String(w)) => Some(w.as_str()),
            Some(_) => return Err(at("must name a widget: clock, weather or calendar")),
        };
        let (entity, calendars) = (setting(entry, "entity"), setting(entry, "calendars"));
        let Some(widget) = widget else {
            return if entity.is_none() && calendars.is_none() {
                Ok(None)
            } else {
                Err(at("has settings but no widget"))
            };
        };
        match (widget, takes) {
            ("clock", Takes::Clock) => {
                if entity.is_some() || calendars.is_some() {
                    return Err(at("the clock takes no settings"));
                }
                Ok(Some(Widget::Clock))
            }
            ("weather", Takes::Weather) => {
                if calendars.is_some() {
                    return Err(at("the weather takes an entity and no calendars"));
                }
                let entity = entity.ok_or_else(|| at(NEEDS_ENTITY))?;
                Ok(Some(Widget::Weather(entity_id(
                    entity,
                    "weather.",
                    || at(NEEDS_ENTITY),
                )?)))
            }
            ("calendar", Takes::Calendar) => {
                if entity.is_some() {
                    return Err(at("a calendar takes calendars and no entity"));
                }
                let list = calendars.ok_or_else(|| at(NEEDS_CALENDARS))?;
                let Value::Array(list) = list else {
                    return Err(at(NEEDS_CALENDARS));
                };
                let mut ids: Vec<EntityId> = Vec::new();
                for item in list {
                    let id = entity_id(item, "calendar.", || at(NEEDS_CALENDARS))?;
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                if ids.is_empty() {
                    return Err(at(NEEDS_CALENDARS));
                }
                Ok(Some(Widget::Calendar(ids)))
            }
            ("clock" | "weather" | "calendar", _) => Err(at(match takes {
                Takes::Clock => "takes only the clock",
                Takes::Weather => "takes only the weather",
                Takes::Calendar => "takes only a calendar",
            })),
            _ => Err(at("must name a widget: clock, weather or calendar")),
        }
    }
}

/// The slots' names, in the order of the screen.
pub fn slot_names() -> impl Iterator<Item = &'static str> {
    SLOTS.iter().map(|(name, _, _)| *name)
}

const SETTINGS: [&str; 3] = ["widget", "entity", "calendars"];

const NEEDS_ENTITY: &str =
    "needs entity, a weather entity's ID such as weather.home; it takes a twice-daily forecast";
const NEEDS_CALENDARS: &str =
    "needs calendars, a list of calendar entity IDs such as calendar.family";

/// A setting that is set: not absent, null, an empty string or an empty list.
fn setting<'a>(entry: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    match entry.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::Array(a)) if a.is_empty() => None,
        Some(value) => Some(value),
    }
}

/// `value` as an entity ID of the `domain`: the domain, a dot and a name of lower-case letters,
/// digits and underscores.
fn entity_id(
    value: &Value,
    domain: &str,
    refused: impl Fn() -> String,
) -> Result<EntityId, String> {
    value
        .as_str()
        .and_then(|id| id.strip_prefix(domain).map(|name| (id, name)))
        .filter(|(_, name)| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .map(|(id, _)| id.to_string())
        .ok_or_else(refused)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(layout: Value) -> Result<Layout, String> {
        Layout::read(Some(&layout))
    }

    /// Slots as the example has them, with invented IDs.
    fn example() -> Value {
        json!({
            "top_1": {"widget": "clock"},
            "top_2": {"widget": "weather", "entity": "weather.example"},
            "middle_1": {"widget": "calendar", "calendars": ["calendar.one", "calendar.two"]},
            "bottom_2": {"widget": "calendar", "calendars": ["calendar.three"]},
        })
    }

    #[test]
    fn the_example_is_read() {
        let layout = read(example()).unwrap();
        assert!(layout.clock);
        assert_eq!(layout.weather.as_deref(), Some("weather.example"));
        let slots: Vec<_> = layout.calendars.iter().map(|w| w.slot).collect();
        assert_eq!(slots, [overview::MIDDLE_1, overview::BOTTOM_2]);
        assert_eq!(
            layout.calendars[0].calendars,
            ["calendar.one", "calendar.two"]
        );
        assert_eq!(layout.calendars[1].calendars, ["calendar.three"]);
    }

    #[test]
    fn no_layout_is_the_clock_alone() {
        let alone = Layout::default();
        assert!(alone.clock && alone.weather.is_none() && alone.calendars.is_empty());
        assert_eq!(Layout::read(None).unwrap(), alone);
        assert_eq!(Layout::read(Some(&Value::Null)).unwrap(), alone);
        // A form with every slot left empty sets nothing.
        let empty = json!({"top_1": {}, "middle_1": {"widget": "", "entity": "", "calendars": []}});
        assert_eq!(read(empty).unwrap(), alone);
        assert_eq!(read(json!({})).unwrap(), alone);
    }

    #[test]
    fn only_the_slots_set_are_filled() {
        let layout =
            read(json!({"middle_2": {"widget": "calendar", "calendars": ["calendar.one"]}}))
                .unwrap();
        assert!(!layout.clock);
        assert_eq!(layout.weather, None);
        assert_eq!(layout.calendars.len(), 1);
    }

    #[test]
    fn calendars_are_kept_in_the_order_of_the_slots_and_named_once() {
        let layout = read(json!({
            "bottom_1": {"widget": "calendar", "calendars": ["calendar.b", "calendar.a"]},
            "middle_3": {"widget": "calendar", "calendars": ["calendar.a", "calendar.a"]},
        }))
        .unwrap();
        assert_eq!(layout.calendars[0].slot, overview::MIDDLE_3);
        assert_eq!(layout.calendars[0].calendars, ["calendar.a"]);
        assert_eq!(layout.calendar_entities(), ["calendar.a", "calendar.b"]);
    }

    /// Each refusal says what is wrong, and none repeats the value that was refused.
    #[test]
    fn what_is_refused_is_refused_without_the_value() {
        let calendar =
            |calendars: Value| json!({"middle_1": {"widget": "calendar", "calendars": calendars}});
        let refusals = [
            (
                "unknown slot",
                json!({"hidden_house": {"widget": "clock"}}),
                "slot",
            ),
            (
                "unknown widget",
                json!({"top_1": {"widget": "hidden_house"}}),
                "widget",
            ),
            (
                "weather in a middle slot",
                json!({"middle_1": {"widget": "weather", "entity": "weather.hidden_house"}}),
                "only a calendar",
            ),
            (
                "clock in bottom_1",
                json!({"bottom_1": {"widget": "clock"}}),
                "only a calendar",
            ),
            (
                "calendar in top_1",
                json!({"top_1": {"widget": "calendar", "calendars": ["calendar.hidden_house"]}}),
                "only the clock",
            ),
            (
                "no calendars",
                json!({"middle_1": {"widget": "calendar"}}),
                "needs calendars",
            ),
            ("empty calendars", calendar(json!([])), "needs calendars"),
            (
                "bad id",
                calendar(json!(["calendar.hidden_house", "sensor.hidden_house"])),
                "needs calendars",
            ),
            (
                "capital",
                calendar(json!(["calendar.Hidden_house"])),
                "needs calendars",
            ),
            (
                "empty name",
                calendar(json!(["calendar."])),
                "needs calendars",
            ),
            (
                "not a list",
                calendar(json!("calendar.hidden_house")),
                "needs calendars",
            ),
            ("not text", calendar(json!([7])), "needs calendars"),
            (
                "weather without an entity",
                json!({"top_2": {"widget": "weather"}}),
                "needs entity",
            ),
            (
                "bad weather id",
                json!({"top_2": {"widget": "weather", "entity": "sensor.hidden_house"}}),
                "needs entity",
            ),
            (
                "settings of another widget",
                json!({"top_1": {"widget": "clock", "entity": "weather.hidden_house"}}),
                "no settings",
            ),
            (
                "an entity for a calendar",
                json!({"middle_1": {"widget": "calendar", "entity": "weather.hidden_house", "calendars": ["calendar.a"]}}),
                "no entity",
            ),
            (
                "an unknown setting",
                json!({"top_1": {"widget": "clock", "hidden_house": 1}}),
                "setting that does not exist",
            ),
            (
                "settings with no widget",
                json!({"top_2": {"entity": "weather.hidden_house"}}),
                "no widget",
            ),
            (
                "a slot that is not a map",
                json!({"top_1": "hidden_house"}),
                "must be a map",
            ),
            (
                "a widget that is not text",
                json!({"top_1": {"widget": 7}}),
                "must name a widget",
            ),
        ];
        for (what, layout, says) in refusals {
            let message = read(layout)
                .err()
                .unwrap_or_else(|| panic!("{what} was read"));
            assert!(
                message.starts_with("the option layout"),
                "{what}: {message}"
            );
            assert!(message.contains(says), "{what}: {message}");
            assert!(!message.contains("hidden_house"), "{what}: {message}");
        }
        let message = Layout::read(Some(&json!("hidden_house"))).err().unwrap();
        assert!(!message.contains("hidden_house") && message.contains("layout"));
    }

    #[test]
    fn the_layout_never_prints_an_id() {
        let layout = read(example()).unwrap();
        for text in [format!("{layout:?}"), format!("{layout:#?}")] {
            assert!(
                !text.contains("calendar.") && !text.contains("weather."),
                "{text}"
            );
        }
    }
}

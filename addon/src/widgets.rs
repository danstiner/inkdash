//! The `widgets` option: a list in slot order, each entry the widget that fills that slot of the
//! screen and what it shows.
//!
//! Errors name the option and, where they can, a position and its slot, or a widget by its fixed
//! name. They never repeat a value the option held: an entity's ID, or any other text, can say
//! where the home is.

use protocol::{ACTIONS_MAX, SWITCH_NAME_MAX, SlotId, SwitchIcon, overview};
use serde_json::{Map, Value};

use crate::ha::states::EntityId;

/// What the screen shows, slot by slot.
#[derive(Clone, PartialEq, Eq)]
pub struct Widgets {
    /// The clock, in the top row's wide slot.
    pub clock: bool,
    /// The weather entity whose forecast fills the slot beside the clock.
    pub weather: Option<EntityId>,
    /// The calendar widgets, in the order of their slots.
    pub calendars: Vec<CalendarWidget>,
    /// The widgets the option says all there is to, in the order of their slots.
    pub fixed: Vec<FixedWidget>,
    /// The to-do list: the screen shows one.
    pub todo: Option<EntityWidget>,
    /// The thermostat: the screen shows one.
    pub thermostat: Option<EntityWidget>,
    /// The showcase's slot: the screen shows one.
    pub showcase: Option<SlotId>,
}

/// A widget of one entity: the slot it fills and the entity it shows.
#[derive(Clone, PartialEq, Eq)]
pub struct EntityWidget {
    pub slot: SlotId,
    pub entity: EntityId,
}

/// A widget with no source to follow: the slot it fills and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedWidget {
    pub slot: SlotId,
    pub kind: Fixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// Its buttons, left to right: at least one, each once.
    Actions(Vec<Button>),
    /// The timers every state carries.
    Timers,
}

/// A button of the actions widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    Cook,
    Switch(SwitchOption),
}

/// A switch of the home's as a button: a light, a switch or a vacuum.
#[derive(Clone, PartialEq, Eq)]
pub struct SwitchOption {
    pub entity: EntityId,
    /// The button's name; without one it is the entity's own.
    pub name: Option<String>,
    pub icon: SwitchIcon,
}

/// Never the entity's ID or its name.
impl std::fmt::Debug for SwitchOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SwitchOption").finish_non_exhaustive()
    }
}

/// A calendar widget: the slot it fills and the calendars it shows.
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarWidget {
    pub slot: SlotId,
    /// At least one, each once.
    pub calendars: Vec<EntityId>,
}

impl Default for Widgets {
    /// The clock alone.
    fn default() -> Self {
        Widgets {
            clock: true,
            weather: None,
            calendars: Vec::new(),
            fixed: Vec::new(),
            todo: None,
            thermostat: None,
            showcase: None,
        }
    }
}

impl Widgets {
    /// The widgets the option holds: the default when it is absent or null. A list is the whole
    /// screen: an entry is the widget of the slot at its position, and a slot the list does not
    /// reach is empty.
    pub fn read(option: Option<&Value>) -> Result<Widgets, String> {
        let entries = match option {
            None | Some(Value::Null) => return Ok(Widgets::default()),
            Some(Value::Array(entries)) => entries,
            Some(_) => return Err(refused("must be a list, one entry for each slot in order")),
        };
        if entries.len() > SLOTS.len() {
            return Err(refused(&format!(
                "has more entries than the screen has slots, {}",
                SLOTS.len()
            )));
        }
        let mut widgets = Widgets {
            clock: false,
            weather: None,
            calendars: Vec::new(),
            fixed: Vec::new(),
            todo: None,
            thermostat: None,
            showcase: None,
        };
        for (position, (entry, slot)) in entries.iter().zip(&SLOTS).enumerate() {
            match Widget::read(position, slot, entry)? {
                None => {}
                Some(Widget::Clock) => widgets.clock = true,
                Some(Widget::Weather(entity)) => widgets.weather = Some(entity),
                Some(Widget::Calendar(calendars)) => widgets.calendars.push(CalendarWidget {
                    slot: slot.id,
                    calendars,
                }),
                Some(Widget::Fixed(kind)) => widgets.fixed.push(FixedWidget {
                    slot: slot.id,
                    kind,
                }),
                Some(Widget::Showcase) => {
                    if widgets.showcase.replace(slot.id).is_some() {
                        return Err(refused("has more than one showcase: the screen shows one"));
                    }
                }
                Some(Widget::Todo(entity)) => {
                    let widget = EntityWidget {
                        slot: slot.id,
                        entity,
                    };
                    if widgets.todo.replace(widget).is_some() {
                        return Err(refused(
                            "has more than one to-do list: the screen shows one",
                        ));
                    }
                }
                Some(Widget::Thermostat(entity)) => {
                    let widget = EntityWidget {
                        slot: slot.id,
                        entity,
                    };
                    if widgets.thermostat.replace(widget).is_some() {
                        return Err(refused(
                            "has more than one thermostat: the screen shows one",
                        ));
                    }
                }
            }
        }
        Ok(widgets)
    }

    /// The switches of every actions widget, each entity once as the first widget with it has
    /// it, in the order of the slots.
    pub fn switches(&self) -> Vec<SwitchOption> {
        let buttons = self.fixed.iter().flat_map(|w| match &w.kind {
            Fixed::Actions(buttons) => buttons.as_slice(),
            Fixed::Timers => &[],
        });
        let mut all: Vec<SwitchOption> = Vec::new();
        for button in buttons {
            if let Button::Switch(switch) = button
                && !all.iter().any(|other| other.entity == switch.entity)
            {
                all.push(switch.clone());
            }
        }
        all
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
impl std::fmt::Debug for Widgets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Widgets")
            .field("clock", &self.clock)
            .field("weather_set", &self.weather.is_some())
            .field("calendar_widgets", &self.calendars.len())
            .field("calendars", &self.calendar_entities().len())
            .field("fixed_widgets", &self.fixed.len())
            .field("todo_set", &self.todo.is_some())
            .field("thermostat_set", &self.thermostat.is_some())
            .field("showcase_set", &self.showcase.is_some())
            .finish()
    }
}

/// The widgets the option names, as `config.yaml`'s schema lists them.
pub const WIDGET_NAMES: [&str; 8] = [
    "clock",
    "weather",
    "calendar",
    "actions",
    "timers",
    "todo",
    "showcase",
    "thermostat",
];

/// The buttons an actions widget names, as `config.yaml`'s schema lists them.
pub const BUTTON_NAMES: [&str; 1] = ["cook"];

/// How many slots the screen has: the most entries the option takes.
pub const SLOT_COUNT: usize = SLOTS.len();

/// What a slot can draw.
#[derive(Clone, Copy)]
enum Takes {
    Clock,
    Weather,
    /// A calendar, the timers, the to-do list or the showcase.
    Middle,
    /// A calendar, the actions widget or the thermostat.
    Bottom,
}

/// A slot of the screen.
struct Slot {
    /// Where it is, for a message: "the first middle slot".
    place: &'static str,
    id: SlotId,
    takes: Takes,
}

/// The slots, in the order of the screen and of the list: the top row's two, the middle row's
/// three and the bottom row's four.
const SLOTS: [Slot; 9] = [
    Slot::new("the first top slot", overview::TOP_1, Takes::Clock),
    Slot::new("the second top slot", overview::TOP_2, Takes::Weather),
    Slot::new("the first middle slot", overview::MIDDLE_1, Takes::Middle),
    Slot::new("the second middle slot", overview::MIDDLE_2, Takes::Middle),
    Slot::new("the third middle slot", overview::MIDDLE_3, Takes::Middle),
    Slot::new("the first bottom slot", overview::BOTTOM_1, Takes::Bottom),
    Slot::new("the second bottom slot", overview::BOTTOM_2, Takes::Bottom),
    Slot::new("the third bottom slot", overview::BOTTOM_3, Takes::Bottom),
    Slot::new("the fourth bottom slot", overview::BOTTOM_4, Takes::Bottom),
];

impl Slot {
    const fn new(place: &'static str, id: SlotId, takes: Takes) -> Slot {
        Slot { place, id, takes }
    }
}

fn refused(what: &str) -> String {
    format!("the option widgets {what}")
}

/// A slot's widget with its settings.
enum Widget {
    Clock,
    Weather(EntityId),
    Calendar(Vec<EntityId>),
    Fixed(Fixed),
    Todo(EntityId),
    Thermostat(EntityId),
    Showcase,
}

impl Widget {
    /// The widget `entry` sets for the slot at `position`, counted from zero, or none when the
    /// slot is left empty: an entry with no widget and no setting.
    fn read(position: usize, slot: &Slot, entry: &Value) -> Result<Option<Widget>, String> {
        let at = |what: &str| {
            refused(&format!(
                "position {} ({}) {what}",
                position + 1,
                slot.place
            ))
        };
        let entry = match entry {
            Value::Null => return Ok(None),
            Value::Object(entry) => entry,
            _ => return Err(at("must be a map with a widget, or an empty map")),
        };
        if entry.keys().any(|k| !SETTINGS.contains(&k.as_str())) {
            return Err(at("has a setting that does not exist"));
        }
        let widget = match entry.get("widget") {
            None | Some(Value::Null) => None,
            Some(Value::String(w)) if w.is_empty() => None,
            Some(Value::String(w)) => Some(w.as_str()),
            Some(_) => return Err(at(NEEDS_WIDGET)),
        };
        let (entity, calendars) = (setting(entry, "entity"), setting(entry, "calendars"));
        let (buttons, switches) = (setting(entry, "buttons"), setting(entry, "switches"));
        let Some(widget) = widget else {
            return if [entity, calendars, buttons, switches]
                .iter()
                .all(Option::is_none)
            {
                Ok(None)
            } else {
                Err(at("has settings but no widget"))
            };
        };
        if (buttons.is_some() || switches.is_some()) && widget != "actions" {
            return Err(at(
                "has buttons or switches, which only the actions widget takes",
            ));
        }
        match (widget, slot.takes) {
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
            ("calendar", Takes::Middle | Takes::Bottom) => {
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
            ("actions", Takes::Bottom) => {
                if entity.is_some() || calendars.is_some() {
                    return Err(at(
                        "the actions widget takes buttons and switches and nothing else",
                    ));
                }
                let mut actions = Vec::new();
                for item in items(buttons).ok_or_else(|| at(NEEDS_BUTTONS))? {
                    let action = match item.as_str() {
                        Some("cook") => Button::Cook,
                        _ => return Err(at(NEEDS_BUTTONS)),
                    };
                    if !actions.contains(&action) {
                        actions.push(action);
                    }
                }
                for item in items(switches).ok_or_else(|| at(NEEDS_SWITCH))? {
                    let switch = SwitchOption::read(item).ok_or_else(|| at(NEEDS_SWITCH))?;
                    let listed = actions.iter().any(|button| match button {
                        Button::Switch(other) => other.entity == switch.entity,
                        Button::Cook => false,
                    });
                    if !listed {
                        actions.push(Button::Switch(switch));
                    }
                }
                if actions.is_empty() {
                    return Err(at(NEEDS_BUTTONS));
                }
                if actions.len() > ACTIONS_MAX {
                    return Err(at("has more than three buttons and switches"));
                }
                Ok(Some(Widget::Fixed(Fixed::Actions(actions))))
            }
            ("timers", Takes::Middle) => {
                if calendars.is_some() {
                    return Err(at("the timers take no settings"));
                }
                if entity.is_some() {
                    return Err(at(
                        "the timers take no entity: the timer list is the option timers_entity",
                    ));
                }
                Ok(Some(Widget::Fixed(Fixed::Timers)))
            }
            ("todo", Takes::Middle) => {
                if calendars.is_some() {
                    return Err(at("the to-do list takes an entity and no calendars"));
                }
                let entity = entity.ok_or_else(|| at(NEEDS_LIST))?;
                Ok(Some(Widget::Todo(entity_id(entity, "todo.", || {
                    at(NEEDS_LIST)
                })?)))
            }
            ("thermostat", Takes::Bottom) => {
                if calendars.is_some() {
                    return Err(at("the thermostat takes an entity and no calendars"));
                }
                let entity = entity.ok_or_else(|| at(NEEDS_THERMOSTAT))?;
                Ok(Some(Widget::Thermostat(entity_id(
                    entity,
                    "climate.",
                    || at(NEEDS_THERMOSTAT),
                )?)))
            }
            ("showcase", Takes::Middle) => {
                if entity.is_some() || calendars.is_some() {
                    return Err(at("the showcase takes no settings"));
                }
                Ok(Some(Widget::Showcase))
            }
            (name, _) if WIDGET_NAMES.contains(&name) => Err(at(match slot.takes {
                Takes::Clock => "takes only the clock",
                Takes::Weather => "takes only the weather",
                Takes::Middle => {
                    "takes only a calendar, the timers, the to-do list or the showcase"
                }
                Takes::Bottom => "takes only a calendar, the actions widget or the thermostat",
            })),
            _ => Err(at(NEEDS_WIDGET)),
        }
    }
}

impl SwitchOption {
    /// A `switches` entry: the ID of a light, a switch or a vacuum, and maybe a name for its
    /// button after a space, as `light.porch Porch`. A vacuum has the vacuum's icon and anything
    /// else the bulb.
    ///
    /// An entry is a string because the Supervisor takes a list an entry leaves out only when
    /// its items are optional strings: a list of maps would be required of every widget.
    fn read(entry: &Value) -> Option<SwitchOption> {
        let entry = entry.as_str()?;
        let (id, name) = match entry.split_once(' ') {
            Some((id, name)) => (id, Some(name.trim())),
            None => (entry, None),
        };
        if name.is_some_and(|name| name.is_empty() || name.len() > SWITCH_NAME_MAX) {
            return None;
        }
        let id = Value::from(id);
        let entity = SWITCH_DOMAINS
            .iter()
            .find_map(|domain| entity_id(&id, domain, String::new).ok())?;
        let icon = match entity.starts_with("vacuum.") {
            true => SwitchIcon::Vacuum,
            false => SwitchIcon::Bulb,
        };
        let name = name.map(str::to_string);
        Some(SwitchOption { entity, name, icon })
    }
}

/// The kinds of entity a switch can be.
const SWITCH_DOMAINS: [&str; 3] = ["light.", "switch.", "vacuum."];

const SETTINGS: [&str; 5] = ["widget", "entity", "calendars", "buttons", "switches"];

const NEEDS_WIDGET: &str = "must name a widget: clock, weather, calendar, actions, timers, todo, \
     showcase or thermostat";
const NEEDS_BUTTONS: &str =
    "needs buttons, a list of button names such as cook, or switches, or both";
const NEEDS_SWITCH: &str = "has a switch that cannot be read: each is a light, switch or vacuum \
     entity's ID such as light.porch, and after a space maybe a name of at most 16 bytes";

const NEEDS_ENTITY: &str =
    "needs entity, a weather entity's ID such as weather.home; it takes a twice-daily forecast";
const NEEDS_CALENDARS: &str =
    "needs calendars, a list of calendar entity IDs such as calendar.family";
const NEEDS_LIST: &str = "needs entity, a to-do list entity's ID such as todo.shopping_list";
const NEEDS_THERMOSTAT: &str = "needs entity, a thermostat entity's ID such as climate.home";

/// A setting that is set: not absent, null, an empty string or an empty list.
fn setting<'a>(entry: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    match entry.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::Array(a)) if a.is_empty() => None,
        Some(value) => Some(value),
    }
}

/// A list setting's items: none of them when it is not set, and no answer when it is no list.
fn items(setting: Option<&Value>) -> Option<&[Value]> {
    match setting {
        None => Some(&[]),
        Some(Value::Array(list)) => Some(list),
        Some(_) => None,
    }
}

/// `value` as an entity ID of the `domain`: the domain, a dot and a name of lower-case letters,
/// digits and underscores.
pub(crate) fn entity_id(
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

    fn read(widgets: Value) -> Result<Widgets, String> {
        Widgets::read(Some(&widgets))
    }

    /// The list as the docs have it, with invented IDs.
    fn example() -> Value {
        json!([
            {"widget": "clock"},
            {"widget": "weather", "entity": "weather.example"},
            {"widget": "calendar", "calendars": ["calendar.one", "calendar.two"]},
            {},
            {},
            {},
            {"widget": "calendar", "calendars": ["calendar.three"]},
        ])
    }

    #[test]
    fn the_example_is_read_by_position() {
        let widgets = read(example()).unwrap();
        assert!(widgets.clock);
        assert_eq!(widgets.weather.as_deref(), Some("weather.example"));
        let slots: Vec<_> = widgets.calendars.iter().map(|w| w.slot).collect();
        assert_eq!(slots, [overview::MIDDLE_1, overview::BOTTOM_2]);
        assert_eq!(
            widgets.calendars[0].calendars,
            ["calendar.one", "calendar.two"]
        );
        assert_eq!(widgets.calendars[1].calendars, ["calendar.three"]);
    }

    #[test]
    fn no_option_is_the_clock_alone() {
        let alone = Widgets::default();
        assert!(alone.clock && alone.weather.is_none() && alone.calendars.is_empty());
        assert_eq!(Widgets::read(None).unwrap(), alone);
        assert_eq!(Widgets::read(Some(&Value::Null)).unwrap(), alone);
        assert_eq!(read(json!([{"widget": "clock"}])).unwrap(), alone);
    }

    #[test]
    fn a_list_is_the_whole_screen() {
        // No clock in the list, no clock on the screen.
        let none = read(json!([])).unwrap();
        assert!(!none.clock && none.weather.is_none() && none.calendars.is_empty());
        let calendar = json!({"widget": "calendar", "calendars": ["calendar.one"]});
        let widgets = read(json!([{}, {}, calendar])).unwrap();
        assert!(!widgets.clock && widgets.weather.is_none());
        assert_eq!(widgets.calendars.len(), 1);
        // Empty entries, whatever they hold, are empty slots.
        let empty = json!({"widget": "", "entity": "", "calendars": []});
        let widgets = read(json!([{}, empty, null])).unwrap();
        assert!(!widgets.clock && widgets.weather.is_none() && widgets.calendars.is_empty());
    }

    #[test]
    fn nine_entries_fill_the_screen_and_ten_are_refused() {
        let calendar = json!({"widget": "calendar", "calendars": ["calendar.one"]});
        let mut entries = vec![json!({"widget": "clock"}), json!({})];
        entries.extend(std::iter::repeat_n(calendar, SLOT_COUNT - 2));
        let widgets = read(Value::Array(entries.clone())).unwrap();
        let slots: Vec<_> = widgets.calendars.iter().map(|w| w.slot).collect();
        assert_eq!(slots.first(), Some(&overview::MIDDLE_1));
        assert_eq!(slots.last(), Some(&overview::BOTTOM_4));
        entries.push(json!({}));
        let message = read(Value::Array(entries)).err().unwrap();
        assert!(message.contains("more entries"), "{message}");
    }

    #[test]
    fn calendars_are_kept_in_the_order_of_the_slots_and_named_once() {
        let widgets = read(json!([
            {}, {}, {},
            {"widget": "calendar", "calendars": ["calendar.a", "calendar.a"]},
            {},
            {"widget": "calendar", "calendars": ["calendar.b", "calendar.a"]},
        ]))
        .unwrap();
        assert_eq!(widgets.calendars[0].slot, overview::MIDDLE_2);
        assert_eq!(widgets.calendars[0].calendars, ["calendar.a"]);
        assert_eq!(widgets.calendar_entities(), ["calendar.a", "calendar.b"]);
    }

    /// An entry at `position`, counted from zero, with the entries before it empty.
    fn at(position: usize, entry: Value) -> Value {
        let mut entries = vec![json!({}); position];
        entries.push(entry);
        Value::Array(entries)
    }

    #[test]
    fn the_timers_are_read_in_a_middle_slot_and_point_an_entity_at_its_option() {
        let timers = json!({"widget": "timers"});
        assert_eq!(
            read(at(4, timers.clone())).unwrap().fixed,
            [FixedWidget {
                slot: overview::MIDDLE_3,
                kind: Fixed::Timers,
            }]
        );
        let bottom = read(at(6, timers)).err().unwrap();
        assert!(bottom.contains("only a calendar, the actions"), "{bottom}");
        let list = json!({"widget": "timers", "entity": "timer_list.hidden_house"});
        let moved = read(at(4, list)).err().unwrap();
        assert!(moved.contains("timers_entity"), "{moved}");
        assert!(!moved.contains("hidden_house"), "{moved}");
    }

    #[test]
    fn the_actions_widget_is_read_in_a_bottom_slot_with_its_buttons_each_once() {
        let actions = json!({"widget": "actions", "buttons": ["cook", "cook"]});
        assert_eq!(
            read(at(6, actions.clone())).unwrap().fixed,
            [FixedWidget {
                slot: overview::BOTTOM_2,
                kind: Fixed::Actions(vec![Button::Cook]),
            }]
        );
        let middle = read(at(4, actions)).err().unwrap();
        assert!(middle.contains("only a calendar"), "{middle}");
        // Switches follow the buttons: a vacuum has its own icon, anything else the bulb.
        let both = json!({"widget": "actions", "buttons": ["cook"], "switches": [
            "switch.hidden_house Backyard", "vacuum.hidden_house", "switch.hidden_house",
        ]});
        let Fixed::Actions(buttons) = &read(at(6, both)).unwrap().fixed[0].kind else {
            panic!("not an actions widget");
        };
        let looks = buttons.iter().map(|button| match button {
            Button::Cook => None,
            Button::Switch(switch) => Some((switch.name.as_deref(), switch.icon)),
        });
        assert_eq!(
            looks.collect::<Vec<_>>(),
            [
                None,
                Some((Some("Backyard"), SwitchIcon::Bulb)),
                Some((None, SwitchIcon::Vacuum))
            ]
        );
        let switches = |list: Value| json!({"widget": "actions", "switches": list});
        let four: Vec<_> = (0..4).map(|n| format!("light.hidden_{n}")).collect();
        for (entry, why) in [
            (switches(json!(four)), "more than three"),
            (switches(json!(["sensor.hidden_house"])), "cannot be read"),
            (
                switches(json!([format!("light.hidden_house {}", "a".repeat(17))])),
                "cannot be read",
            ),
            (
                switches(json!([{"entity": "light.hidden_house"}])),
                "cannot be read",
            ),
            (json!({"widget": "actions"}), "needs buttons"),
            (
                json!({"widget": "actions", "buttons": ["bake"]}),
                "needs buttons",
            ),
            (
                json!({"widget": "actions", "buttons": ["cook"], "entity": "weather.hidden_house"}),
                "nothing else",
            ),
            (
                json!({"widget": "clock", "buttons": ["cook"]}),
                "only the actions widget",
            ),
        ] {
            let message = read(at(6, entry)).err().unwrap();
            assert!(message.contains(why), "{message}");
            assert!(!message.contains("hidden"), "{message}");
        }
    }

    #[test]
    fn the_to_do_list_is_read_in_a_middle_slot_and_only_once() {
        let list = json!({"widget": "todo", "entity": "todo.hidden_house"});
        let todo = read(at(3, list.clone())).unwrap().todo.unwrap();
        assert_eq!(todo.slot, overview::MIDDLE_2);
        assert_eq!(todo.entity, "todo.hidden_house");
        let other = json!({"widget": "todo", "entity": "calendar.hidden_house"});
        for (widgets, why) in [
            (
                at(6, list.clone()),
                "only a calendar, the actions widget or the thermostat",
            ),
            (json!([{}, {}, list, list]), "more than one to-do list"),
            (at(2, other), "needs entity"),
        ] {
            let message = read(widgets).err().unwrap();
            assert!(message.contains(why), "{message}");
            assert!(!message.contains("hidden"), "{message}");
        }
    }

    #[test]
    fn a_widget_in_a_slot_that_cannot_draw_it_is_refused_with_its_position() {
        let weather = json!({"widget": "weather", "entity": "weather.hidden_house"});
        let calendar = json!({"widget": "calendar", "calendars": ["calendar.hidden_house"]});
        let clock = json!({"widget": "clock"});
        let cases = [
            (
                "weather at 3",
                at(2, weather.clone()),
                "position 3 (the first middle slot)",
                "only a calendar",
            ),
            (
                "calendar at 1",
                at(0, calendar.clone()),
                "position 1 (the first top slot)",
                "only the clock",
            ),
            (
                "calendar at 2",
                at(1, calendar),
                "position 2 (the second top slot)",
                "only the weather",
            ),
            (
                "clock at 9",
                at(8, clock.clone()),
                "position 9 (the fourth bottom slot)",
                "only a calendar",
            ),
            (
                "clock at 2",
                at(1, clock),
                "position 2 (the second top slot)",
                "only the weather",
            ),
            (
                "weather at 1",
                at(0, weather),
                "position 1 (the first top slot)",
                "only the clock",
            ),
        ];
        for (what, widgets, place, says) in cases {
            let message = read(widgets)
                .err()
                .unwrap_or_else(|| panic!("{what} was read"));
            assert!(
                message.starts_with("the option widgets position"),
                "{what}: {message}"
            );
            assert!(message.contains(place), "{what}: {message}");
            assert!(message.contains(says), "{what}: {message}");
            assert!(!message.contains("hidden_house"), "{what}: {message}");
        }
    }

    /// Each refusal says what is wrong, and none repeats the value that was refused.
    #[test]
    fn what_is_refused_is_refused_without_the_value() {
        let calendar =
            |calendars: Value| at(2, json!({"widget": "calendar", "calendars": calendars}));
        let refusals = [
            (
                "unknown widget",
                at(0, json!({"widget": "hidden_house"})),
                "must name a widget",
            ),
            (
                "no calendars",
                at(2, json!({"widget": "calendar"})),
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
                at(1, json!({"widget": "weather"})),
                "needs entity",
            ),
            (
                "bad weather id",
                at(
                    1,
                    json!({"widget": "weather", "entity": "sensor.hidden_house"}),
                ),
                "needs entity",
            ),
            (
                "settings of another widget",
                at(
                    0,
                    json!({"widget": "clock", "entity": "weather.hidden_house"}),
                ),
                "no settings",
            ),
            (
                "an entity for a calendar",
                at(
                    2,
                    json!({"widget": "calendar", "entity": "weather.hidden_house", "calendars": ["calendar.a"]}),
                ),
                "no entity",
            ),
            (
                "calendars for the weather",
                at(
                    1,
                    json!({"widget": "weather", "entity": "weather.a", "calendars": ["calendar.hidden_house"]}),
                ),
                "no calendars",
            ),
            (
                "an unknown setting",
                at(0, json!({"widget": "clock", "hidden_house": 1})),
                "setting that does not exist",
            ),
            (
                "settings with no widget",
                at(1, json!({"entity": "weather.hidden_house"})),
                "no widget",
            ),
            (
                "an entry that is not a map",
                at(0, json!("hidden_house")),
                "must be a map",
            ),
            (
                "a widget that is not text",
                at(0, json!({"widget": 7})),
                "must name a widget",
            ),
            (
                "a map, not a list",
                json!({"top_1": {"widget": "clock"}}),
                "must be a list",
            ),
        ];
        for (what, widgets, says) in refusals {
            let message = read(widgets)
                .err()
                .unwrap_or_else(|| panic!("{what} was read"));
            assert!(
                message.starts_with("the option widgets"),
                "{what}: {message}"
            );
            assert!(message.contains(says), "{what}: {message}");
            assert!(!message.contains("hidden_house"), "{what}: {message}");
        }
        let message = Widgets::read(Some(&json!("hidden_house"))).err().unwrap();
        assert!(!message.contains("hidden_house") && message.contains("widgets"));
    }

    #[test]
    fn the_widgets_never_print_an_id() {
        let widgets = read(example()).unwrap();
        for text in [format!("{widgets:?}"), format!("{widgets:#?}")] {
            assert!(
                !text.contains("calendar.") && !text.contains("weather."),
                "{text}"
            );
        }
    }
}

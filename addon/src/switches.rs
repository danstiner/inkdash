//! The switches of the actions widgets: what each shows, from its entity's state, and a
//! device's tap on one.

use std::sync::Arc;
use std::time::Duration;

use protocol::{Action, RequestResult, SlotId, Switch, SwitchIcon};
use serde_json::json;
use tokio::sync::watch;

use crate::ha::call::{CallError, Client};
use crate::ha::states::{State, States};
use crate::server::Encoded;
use crate::text;
use crate::widgets::{Button, Fixed, FixedWidget, SwitchOption};

/// What a switch's button shows. It has no `Debug`: its name is the home's.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    id: u32,
    icon: SwitchIcon,
    on: bool,
    name: String,
}

/// What the switches show, as [`follow`] keeps it.
pub type Followed = watch::Receiver<Vec<Shown>>;

/// What names the switch of this entity in a request.
fn id(entity: &str) -> u32 {
    crc32fast::hash(entity.as_bytes())
}

impl Shown {
    /// A light or a switch is on when it says so, and a vacuum while it cleans. Without a name
    /// of the option's the button has the entity's own.
    fn of(option: &SwitchOption, state: &State) -> Shown {
        let own = || state.attributes.get("friendly_name")?.as_str();
        let name = option.name.as_deref().or_else(own).unwrap_or_default();
        Shown {
            id: id(&option.entity),
            icon: option.icon,
            on: matches!(state.state.as_str(), "on" | "cleaning"),
            name: text::cut(&text::display(name), protocol::SWITCH_NAME_MAX),
        }
    }
}

/// Keeps `out` at what the switches of `options` show, until `states` ends; with no switches
/// it never ends. A switch is in it from its entity's first state, and stays as it last was
/// while Home Assistant is away or has no state for it.
pub async fn follow(
    options: Arc<[SwitchOption]>,
    mut states: watch::Receiver<States>,
    out: watch::Sender<Vec<Shown>>,
) {
    if options.is_empty() {
        return std::future::pending().await;
    }
    loop {
        {
            let states = states.borrow_and_update();
            let latest = options.iter().filter_map(|option| {
                let state = states.get(&option.entity)?;
                let known = !matches!(state.state.as_str(), "unavailable" | "unknown");
                known.then(|| Shown::of(option, state))
            });
            let latest: Vec<Shown> = latest.collect();
            out.send_if_modified(|shown| {
                let mut changed = false;
                for latest in latest {
                    match shown.iter_mut().find(|held| held.id == latest.id) {
                        Some(held) if *held == latest => {}
                        Some(held) => (*held, changed) = (latest, true),
                        None => {
                            shown.push(latest);
                            changed = true;
                        }
                    }
                }
                changed
            });
        }
        if states.changed().await.is_err() {
            return;
        }
    }
}

/// Each actions widget's slot and buttons, as `shown` has its switches: one not in it yet is
/// left out.
pub fn actions<'a>(fixed: &[FixedWidget], shown: &'a [Shown]) -> Vec<(SlotId, Vec<Action<'a>>)> {
    let widgets = fixed.iter().filter_map(|widget| {
        let Fixed::Actions(buttons) = &widget.kind else {
            return None;
        };
        let buttons = buttons.iter().filter_map(|button| match button {
            Button::Cook => Some(Action::Cook),
            Button::Switch(option) => {
                let shown = shown.iter().find(|s| s.id == id(&option.entity))?;
                Some(Action::Switch(Switch {
                    id: shown.id,
                    icon: shown.icon,
                    on: shown.on,
                    name: &shown.name,
                }))
            }
        });
        Some((widget.slot, buttons.collect()))
    });
    widgets.collect()
}

/// What a device's tap on a switch needs: the switches, what they show, and the state made
/// from that.
#[derive(Clone)]
pub struct Writes {
    pub options: Arc<[SwitchOption]>,
    pub shown: Followed,
    pub state: watch::Receiver<Encoded>,
}

/// How long a vacuum's tap waits to see it change, once Home Assistant has taken the call: one
/// can take longer to say that it cleans, and its call is done all the same. This ends before
/// a request is given up on. A light or a switch that does not change is not confirmed.
const SEEN_WITHIN: Duration = Duration::from_secs(5);

/// Turns the switch `id` names on or off: a light or a switch with Home Assistant's
/// `homeassistant.turn_on` and `turn_off`, a vacuum with `vacuum.start` and `return_to_base`.
pub async fn set(
    client: &Client,
    writes: Writes,
    id: u32,
    on: bool,
    within: Duration,
) -> RequestResult {
    let Writes {
        options,
        mut shown,
        mut state,
    } = writes;
    let Some(option) = options.iter().find(|o| self::id(&o.entity) == id) else {
        return RequestResult::Changed;
    };
    let is = |shown: &[Shown]| shown.iter().find(|s| s.id == id).map(|s| s.on);
    match is(&shown.borrow()) {
        None => return RequestResult::Changed,
        Some(now) if now == on => return RequestResult::Done,
        Some(_) => {}
    }
    state.borrow_and_update();
    let vacuum = option.entity.starts_with("vacuum.");
    let (domain, service) = match (vacuum, on) {
        (true, true) => ("vacuum", "start"),
        (true, false) => ("vacuum", "return_to_base"),
        (false, true) => ("homeassistant", "turn_on"),
        (false, false) => ("homeassistant", "turn_off"),
    };
    let data = json!({ "entity_id": option.entity });
    match client.perform(domain, service, data, within).await {
        Ok(()) => {}
        Err(CallError::Refused(code)) => {
            log::warn!("requests: Home Assistant refused a switch's change: {code}");
            return RequestResult::Home;
        }
        Err(_) => return RequestResult::Unconfirmed,
    }
    // `Done` says the change is on the device, so it waits for the switch's new state and the
    // state made from it. The server writes a new state before a response.
    let seen = async {
        let flipped = shown.wait_for(|shown| is(shown) == Some(on)).await.is_ok();
        flipped && state.changed().await.is_ok()
    };
    match tokio::time::timeout(SEEN_WITHIN, seen).await {
        Ok(true) => RequestResult::Done,
        Err(_) if vacuum => RequestResult::Done,
        Ok(false) | Err(_) => RequestResult::Unconfirmed,
    }
}

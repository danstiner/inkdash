//! The entities the add-on asked for, kept as Home Assistant's compressed events leave them.

use std::collections::{BTreeMap, BTreeSet};

use protocol::UtcMillis;
use serde_json::{Map, Value};

pub type EntityId = String;

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub state: String,
    pub attributes: Map<String, Value>,
    pub last_changed: UtcMillis,
    pub last_updated: UtcMillis,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct States(BTreeMap<EntityId, State>);

impl States {
    pub fn get(&self, id: &str) -> Option<&State> {
        self.0.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Applies a `subscribe_entities` event (`a`, `c` and `r`); returns the IDs that changed.
    ///
    /// A change to an entity not held is ignored: its whole state comes with the subscription.
    pub fn apply(&mut self, event: &Value) -> BTreeSet<EntityId> {
        let mut changed = BTreeSet::new();
        for (id, s) in entries(event, "a") {
            match added(s) {
                Some(state) => {
                    self.0.insert(id.clone(), state);
                    changed.insert(id.clone());
                }
                None => log::debug!("skipped an entity that lacks its state or lc"),
            }
        }
        for (id, diff) in entries(event, "c") {
            let Some(old) = self.0.get(id) else { continue };
            let new = changed_state(old, diff);
            self.0.insert(id.clone(), new);
            changed.insert(id.clone());
        }
        for id in event["r"].as_array().into_iter().flatten() {
            let Some(id) = id.as_str() else { continue };
            if self.0.remove(id).is_some() {
                changed.insert(id.into());
            }
        }
        changed
    }
}

fn entries<'v>(event: &'v Value, key: &str) -> impl Iterator<Item = (&'v EntityId, &'v Value)> {
    event[key].as_object().into_iter().flat_map(|m| m.iter())
}

/// Home Assistant's `lc` and `lu` are seconds since the epoch, with a fraction.
fn instant(v: &Value) -> Option<UtcMillis> {
    Some(UtcMillis((v.as_f64()? * 1000.0).round() as i64))
}

/// A whole state, from an `a` entry; an entry without its state or `lc` is skipped.
fn added(s: &Value) -> Option<State> {
    let last_changed = instant(&s["lc"])?;
    Some(State {
        state: s["s"].as_str()?.into(),
        attributes: s["a"].as_object().cloned().unwrap_or_default(),
        last_changed,
        last_updated: instant(&s["lu"]).unwrap_or(last_changed),
    })
}

/// The state with a `c` diff applied: `+` merges, `-` drops attributes, what `+` leaves out stays.
///
/// As Home Assistant sends it, a state whose `last_changed` moved carries `lc` and no `lu`, so
/// `lc` moves both times; a change of attributes alone carries `lu`.
fn changed_state(old: &State, diff: &Value) -> State {
    let plus = &diff["+"];
    let mut attributes = old.attributes.clone();
    if let Some(a) = plus["a"].as_object() {
        attributes.extend(a.clone());
    }
    for key in diff["-"]["a"].as_array().into_iter().flatten() {
        if let Some(key) = key.as_str() {
            attributes.remove(key);
        }
    }
    let (last_changed, last_updated) = match (instant(&plus["lc"]), instant(&plus["lu"])) {
        (Some(lc), _) => (lc, lc),
        (None, lu) => (old.last_changed, lu.unwrap_or(old.last_updated)),
    };
    State {
        state: plus["s"]
            .as_str()
            .map_or_else(|| old.state.clone(), String::from),
        attributes,
        last_changed,
        last_updated,
    }
}

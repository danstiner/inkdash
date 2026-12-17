//! Entity states, built from Home Assistant's compressed `subscribe_entities` events.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use protocol::UtcMillis;
use serde_json::{Map, Value};

pub type EntityId = String;

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub state: String,
    pub attributes: Map<String, Value>,
    pub last_changed: UtcMillis,
    pub last_updated: UtcMillis,
    /// When the entity's integration last reported, whether or not anything changed. None
    /// until a poll has read it, and for a Home Assistant that does not give it.
    pub last_reported: Option<UtcMillis>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct States {
    held: BTreeMap<EntityId, State>,
    /// Report times read for entities not held yet, given to the entity when it arrives.
    early: BTreeMap<EntityId, UtcMillis>,
    /// Whether the first read of a report time is over on this connection, with or without a
    /// time.
    report_read: bool,
}

impl States {
    pub fn get(&self, id: &str) -> Option<&State> {
        self.held.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn clear(&mut self) {
        self.held.clear();
        self.early.clear();
        self.report_read = false;
    }

    /// Whether the first read of a report time is over.
    pub fn report_read(&self) -> bool {
        self.report_read
    }

    /// Records that the first read of a report time is over, and returns whether that is news.
    pub fn end_report_read(&mut self) -> bool {
        !std::mem::replace(&mut self.report_read, true)
    }

    /// Records that the entity's integration reported at `at`, and returns whether that is news.
    /// A time before the one held is ignored. For an entity not held yet the time waits for it.
    pub fn report(&mut self, id: &str, at: UtcMillis) -> bool {
        match self.held.get_mut(id) {
            Some(state) if state.last_reported.is_none_or(|held| at > held) => {
                state.last_reported = Some(at);
                true
            }
            Some(_) => false,
            None => {
                let held = self.early.entry(id.into()).or_insert(at);
                *held = (*held).max(at);
                false
            }
        }
    }

    /// Applies a `subscribe_entities` event; returns the IDs that changed. A change to an
    /// entity not held is ignored: every entity arrives whole first.
    pub fn apply(&mut self, event: &Value) -> BTreeSet<EntityId> {
        let mut changed = BTreeSet::new();
        let mut skipped = 0;
        for (id, s) in entries(event, "a") {
            match added(s) {
                Some(mut state) => {
                    let before = self.held.get(id).and_then(|old| old.last_reported);
                    state.last_reported = before.max(self.early.remove(id));
                    self.held.insert(id.clone(), state);
                    changed.insert(id.clone());
                }
                None => skipped += 1,
            }
        }
        if skipped > 0 {
            // No IDs: they name the house.
            log::warn!("skipped {skipped} entities that lack their state or last change");
        }
        for (id, diff) in entries(event, "c") {
            let Some(old) = self.held.get(id) else {
                continue;
            };
            let new = changed_state(old, diff);
            self.held.insert(id.clone(), new);
            changed.insert(id.clone());
        }
        for id in event["r"].as_array().into_iter().flatten() {
            let Some(id) = id.as_str() else { continue };
            self.early.remove(id);
            if self.held.remove(id).is_some() {
                changed.insert(id.into());
            }
        }
        changed
    }
}

fn entries<'v>(event: &'v Value, key: &str) -> impl Iterator<Item = (&'v EntityId, &'v Value)> {
    event[key].as_object().into_iter().flat_map(|m| m.iter())
}

/// `lc` and `lu` are seconds since the epoch, with a fraction.
fn instant(v: &Value) -> Option<UtcMillis> {
    Some(UtcMillis((v.as_f64()? * 1000.0).round() as i64))
}

fn added(s: &Value) -> Option<State> {
    let last_changed = instant(&s["lc"])?;
    Some(State {
        state: s["s"].as_str()?.into(),
        attributes: s["a"].as_object().cloned().unwrap_or_default(),
        last_changed,
        last_updated: instant(&s["lu"]).unwrap_or(last_changed),
        last_reported: None,
    })
}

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
    // Home Assistant sends `lc` without `lu` when the state changed, so `lc` sets both times.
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
        last_reported: old.last_reported,
    }
}

/// The time the entity's integration last reported, from the `result` of a `render_template`
/// event: the `isoformat` of its `last_reported`, an RFC 3339 time. None when the value is not
/// a time: the empty string for an entity Home Assistant lacks, or anything else.
pub fn reported_in(rendered: &Value) -> Option<UtcMillis> {
    let at: Timestamp = rendered.as_str()?.parse().ok()?;
    Some(UtcMillis(at.as_millisecond()))
}

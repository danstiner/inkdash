//! Loads `fixtures/ha/*.json`: Home Assistant's message shapes with invented values.

use serde_json::Value;

/// A fixture, with its `id` set when it has one.
pub fn fixture(name: &str, id: u64) -> Value {
    let path = format!(
        "{}/tests/fixtures/ha/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    if value.get("id").is_some() {
        value["id"] = id.into();
    }
    value
}

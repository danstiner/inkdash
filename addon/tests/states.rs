mod fake_ha;
mod fixtures;

/// `cargo test -p addon states` runs the tests in this module.
mod states {
    use std::collections::BTreeSet;

    use super::fake_ha::{Behaviour::*, Fake};
    use super::fixtures::fixture;
    use addon::ha::states::{EntityId, States};
    use addon::ha::{House, run};
    use protocol::{Secret, UtcMillis};
    use tokio::sync::watch;

    const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
    const LAMP: &str = "light.example_lamp";
    const SENSOR: &str = "sensor.example_temperature";

    /// The `event` of a fixture: its `a`, `c` and `r`.
    fn event(name: &str) -> serde_json::Value {
        fixture(name, 0)["event"].clone()
    }

    fn ids(list: &[&str]) -> BTreeSet<EntityId> {
        list.iter().map(|id| id.to_string()).collect()
    }

    fn with_added() -> States {
        let mut states = States::default();
        states.apply(&event("entities-added"));
        states
    }

    #[test]
    fn an_added_entity_is_whole() {
        let mut states = States::default();
        let changed = states.apply(&event("entities-added"));
        assert_eq!(changed, ids(&[LAMP, SENSOR]));
        let lamp = states.get(LAMP).unwrap();
        assert_eq!(lamp.state, "on");
        assert_eq!(lamp.attributes["brightness"], 200);
        assert_eq!(lamp.attributes["friendly_name"], "Example lamp");
        assert_eq!(states.get(SENSOR).unwrap().state, "21.5");
        assert_eq!(states.get(SENSOR).unwrap().attributes.len(), 1);
    }

    #[test]
    fn a_change_merges_and_drops_attributes() {
        let mut states = with_added();
        let changed = states.apply(&event("entities-changed"));
        assert_eq!(changed, ids(&[LAMP]));
        let lamp = states.get(LAMP).unwrap();
        assert_eq!(lamp.state, "off");
        assert_eq!(lamp.attributes["brightness"], 0);
        assert_eq!(lamp.attributes["color_mode"], "brightness");
        assert!(!lamp.attributes.contains_key("friendly_name"));
        assert_eq!(states.get(SENSOR).unwrap().state, "21.5");
    }

    #[test]
    fn a_removed_entity_is_gone() {
        let mut states = with_added();
        let changed = states.apply(&event("entities-removed"));
        assert_eq!(changed, ids(&[SENSOR]));
        assert!(states.get(SENSOR).is_none());
        assert!(states.get(LAMP).is_some());
    }

    #[test]
    fn a_change_to_an_unknown_entity_is_ignored() {
        let mut states = States::default();
        let changed = states.apply(&event("entities-changed"));
        assert!(changed.is_empty());
        assert!(states.is_empty());
    }

    #[test]
    fn times_are_instants() {
        let states = with_added();
        let lamp = states.get(LAMP).unwrap();
        assert_eq!(lamp.last_changed, UtcMillis(1_767_225_600_500));
        assert_eq!(lamp.last_updated, UtcMillis(1_767_225_600_500));
        // Without `lu`, the sensor's last update is its last change.
        let sensor = states.get(SENSOR).unwrap();
        assert_eq!(sensor.last_changed, UtcMillis(1_767_225_000_250));
        assert_eq!(sensor.last_updated, sensor.last_changed);
    }

    #[tokio::test]
    async fn a_reconnect_subscribes_again_and_starts_empty() {
        // The first connection takes the entities and closes; the second is dropped
        // before its handshake; the third serves.
        let fake = Fake::start(vec![Lose, Drop, Serve]).await;
        let (house, _house_rx) = watch::channel(House::default());
        let (states_tx, mut states) = watch::channel(States::default());
        let url = fake.url.clone();
        let wanted: Vec<EntityId> = vec![LAMP.into()];
        let _task =
            tokio::spawn(
                async move { run(&url, Secret::new(TOKEN), house, states_tx, wanted).await },
            );

        states.wait_for(|s| s.get(LAMP).is_some()).await.unwrap();
        states.wait_for(|s| s.is_empty()).await.unwrap();
        states.wait_for(|s| s.get(LAMP).is_some()).await.unwrap();
        let subscribed = fake
            .seen_types()
            .iter()
            .filter(|t| *t == "subscribe_entities")
            .count();
        assert_eq!(subscribed, 2);
    }
}

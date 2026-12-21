mod fake_ha;
mod fixtures;

/// `cargo test -p addon states` runs the tests in this module.
mod states {
    use std::collections::BTreeSet;

    use super::fake_ha::{Behaviour::*, Fake};
    use super::fixtures::fixture;
    use addon::ha::states::{EntityId, States, reported_in};
    use addon::ha::{Home, run};
    use protocol::{Secret, UtcMillis};
    use tokio::sync::watch;

    const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
    const LAMP: &str = "light.example_lamp";
    const SENSOR: &str = "sensor.example_temperature";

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
        // The sensor's fixture has no `lu`.
        let sensor = states.get(SENSOR).unwrap();
        assert_eq!(sensor.last_changed, UtcMillis(1_767_225_000_250));
        assert_eq!(sensor.last_updated, sensor.last_changed);
    }

    #[test]
    fn a_change_with_lc_moves_both_times() {
        let mut states = with_added();
        let event = serde_json::json!({
            "c": {LAMP: {"+": {"s": "off", "lc": 1767226000.0}}}
        });
        states.apply(&event);
        let lamp = states.get(LAMP).unwrap();
        assert_eq!(lamp.last_changed, UtcMillis(1_767_226_000_000));
        assert_eq!(lamp.last_updated, UtcMillis(1_767_226_000_000));
    }

    #[test]
    fn a_change_with_only_lu_moves_last_updated() {
        let mut states = with_added();
        let event = serde_json::json!({
            "c": {LAMP: {"+": {"a": {"brightness": 50}, "lu": 1767226100.0}}}
        });
        states.apply(&event);
        let lamp = states.get(LAMP).unwrap();
        assert_eq!(lamp.state, "on");
        assert_eq!(lamp.attributes["brightness"], 50);
        assert_eq!(lamp.last_changed, UtcMillis(1_767_225_600_500));
        assert_eq!(lamp.last_updated, UtcMillis(1_767_226_100_000));
    }

    #[test]
    fn dropping_an_absent_attribute_changes_nothing() {
        let mut states = with_added();
        let before = states.get(LAMP).unwrap().attributes.clone();
        let event = serde_json::json!({"c": {LAMP: {"-": {"a": ["no_such_attribute"]}}}});
        states.apply(&event);
        assert_eq!(states.get(LAMP).unwrap().attributes, before);
    }

    #[test]
    fn a_report_time_is_kept_by_the_entity_and_only_moves_forward() {
        let mut states = with_added();
        assert_eq!(states.get(LAMP).unwrap().last_reported, None);
        assert!(states.report(LAMP, UtcMillis(2_000)));
        assert!(!states.report(LAMP, UtcMillis(2_000)));
        assert!(!states.report(LAMP, UtcMillis(1_000)));
        assert!(states.report(LAMP, UtcMillis(3_000)));
        // A change keeps it, and so does the entity arriving whole again.
        states.apply(&event("entities-changed"));
        assert_eq!(
            states.get(LAMP).unwrap().last_reported,
            Some(UtcMillis(3_000))
        );
        states.apply(&event("entities-added"));
        assert_eq!(
            states.get(LAMP).unwrap().last_reported,
            Some(UtcMillis(3_000))
        );
    }

    #[test]
    fn a_report_time_for_an_entity_not_held_waits_for_it() {
        let mut states = States::default();
        assert!(!states.report(LAMP, UtcMillis(2_000)));
        assert!(!states.report(LAMP, UtcMillis(1_000)));
        states.apply(&event("entities-added"));
        assert_eq!(
            states.get(LAMP).unwrap().last_reported,
            Some(UtcMillis(2_000))
        );
        assert_eq!(states.get(SENSOR).unwrap().last_reported, None);
        // Nothing is kept across a connection.
        states.clear();
        states.apply(&event("entities-added"));
        assert_eq!(states.get(LAMP).unwrap().last_reported, None);
    }

    #[test]
    fn the_end_of_the_first_report_read_is_news_once_and_a_clear_forgets_it() {
        let mut states = States::default();
        assert!(!states.report_read());
        assert!(states.end_report_read());
        assert!(!states.end_report_read());
        assert!(states.report_read());
        states.clear();
        assert!(!states.report_read());
    }

    #[test]
    fn the_report_time_is_read_from_the_rendered_value() {
        let rendered = |name: &str| reported_in(&fixture(name, 0)["event"]["result"]);
        // 14:40:00.25 UTC on 2026-12-12.
        assert_eq!(
            rendered("template_reported"),
            Some(UtcMillis(1_797_086_400_250))
        );
        // The empty string of an entity Home Assistant lacks, an error, and nonsense.
        assert_eq!(rendered("template_empty"), None);
        assert_eq!(rendered("template_error"), None);
        assert_eq!(reported_in(&serde_json::json!(7)), None);
        assert_eq!(reported_in(&serde_json::json!("soon")), None);
    }

    #[tokio::test]
    async fn a_reconnect_subscribes_again_and_starts_empty() {
        let fake = Fake::start(vec![Lose, Drop, Serve]).await;
        let (home, _home_rx) = watch::channel(Home::default());
        let (states_tx, mut states) = watch::channel(States::default());
        let url = fake.url.clone();
        let wanted: Vec<EntityId> = vec![LAMP.into()];
        let _task = tokio::spawn(async move {
            run(
                &url,
                Secret::new(TOKEN),
                home,
                states_tx,
                wanted,
                None,
                None,
                None,
            )
            .await
        });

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

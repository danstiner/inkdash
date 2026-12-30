//! The alerts of the NWS Alerts integration's sensor, shaped for the weather page.

use jiff::Timestamp;
use protocol::UtcSeconds;
use protocol::weather::page::{ALERT_NAME_MAX, ALERT_TEXT_MAX, ALERTS_MAX};
use serde_json::Value;

use crate::ha::states::State;
use crate::text::{ELLIPSIS, cut, display};

/// The most severe first; any other word comes after them.
const SEVERITIES: [&str; 4] = ["Extreme", "Severe", "Moderate", "Minor"];
/// The parts of a description that are shown, in this order.
const PARTS: [&str; 3] = ["* WHAT...", "* WHEN...", "* IMPACTS..."];

/// An alert as it is sent.
#[derive(Debug)]
pub struct AlertBuilt {
    pub name: String,
    pub starts: UtcSeconds,
    pub ends: UtcSeconds,
    pub text: String,
}

/// The alerts of the sensor `entity` that are not over at `now`: the most severe first, then the
/// soonest, and no more than a page takes.
pub fn alerts(entity: &State, now: Timestamp) -> Vec<AlertBuilt> {
    let held = entity.attributes.get("Alerts").and_then(Value::as_array);
    let mut found: Vec<_> = held
        .into_iter()
        .flatten()
        .filter_map(|alert| {
            let severity = alert.get("Severity").and_then(Value::as_str);
            let rank = SEVERITIES.iter().position(|s| Some(*s) == severity);
            Some((rank.unwrap_or(SEVERITIES.len()), built(alert)?))
        })
        .filter(|(_, alert)| alert.ends.0 > now.as_second())
        .collect();
    found.sort_by_key(|(rank, alert)| (*rank, alert.starts));
    found.truncate(ALERTS_MAX);
    found.into_iter().map(|(_, alert)| alert).collect()
}

/// None for an alert without a name, a start or an end.
fn built(alert: &Value) -> Option<AlertBuilt> {
    let word = |key: &str| alert.get(key).and_then(Value::as_str);
    let time = |key: &str| {
        let at: Timestamp = word(key)?.parse().ok()?;
        Some(UtcSeconds(at.as_second()))
    };
    Some(AlertBuilt {
        name: cut(&display(word("Event")?), ALERT_NAME_MAX),
        // Either end may be null in what the National Weather Service sends.
        starts: time("Onset").or_else(|| time("Sent"))?,
        ends: time("Ends").or_else(|| time("Expires"))?,
        text: cut_at_sentence(&display(&shown(word("Description").unwrap_or_default()))),
    })
}

/// The parts of a description worth reading at a glance, a line each. The whole on one line when
/// it has none of them.
fn shown(description: &str) -> String {
    let joined = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let blocks = PARTS.iter().filter_map(|part| {
        let mut blocks = description.split("\n\n");
        blocks.find_map(|block| block.trim_start().strip_prefix(part))
    });
    let blocks: Vec<String> = blocks.map(joined).collect();
    if blocks.is_empty() {
        joined(description)
    } else {
        blocks.join("\n")
    }
}

/// `text` in at most `ALERT_TEXT_MAX` bytes: a longer one ends with its last whole sentence, or
/// its last whole word when it has none, and an ellipsis.
fn cut_at_sentence(text: &str) -> String {
    if text.len() <= ALERT_TEXT_MAX {
        return text.into();
    }
    let room = text.floor_char_boundary(ALERT_TEXT_MAX - ELLIPSIS.len() - 1);
    let head = &text[..room];
    let sentence = head.rfind(". ").max(head.rfind(".\n")).map(|at| at + 1);
    let end = sentence.or_else(|| head.rfind(char::is_whitespace));
    format!("{} {ELLIPSIS}", head[..end.unwrap_or(room)].trim_end())
}

#[cfg(test)]
mod tests {
    use protocol::UtcMillis;
    use serde_json::json;

    use super::*;

    const NOW: &str = "2026-12-25T18:00:00Z";

    /// The sensor with `alerts`, all invented.
    fn sensor(alerts: Value) -> State {
        State {
            state: "1".into(),
            attributes: json!({ "Alerts": alerts }).as_object().unwrap().clone(),
            last_changed: UtcMillis(0),
            last_updated: UtcMillis(0),
            last_reported: None,
        }
    }

    fn shaped(alerts: Value) -> Vec<AlertBuilt> {
        super::alerts(&sensor(alerts), NOW.parse().unwrap())
    }

    /// An alert's text, for `description`.
    fn text(description: &str) -> String {
        let alert = json!({
            "Event": "Flood Watch",
            "Severity": "Severe",
            "Onset": "2026-12-26T10:00:00-05:00",
            "Ends": "2026-12-26T16:00:00-05:00",
            "Description": description,
        });
        shaped(json!([alert])).remove(0).text
    }

    #[test]
    fn alerts_are_those_not_over_the_most_severe_first() {
        let alert = |name: &str, severity: &str, onset: &str, ends: Value, expires: &str| {
            json!({
                "Event": name,
                "Severity": severity,
                "Onset": onset,
                "Ends": ends,
                "Expires": expires,
                "Description": "",
            })
        };
        let later = "2026-12-27T00:00:00-05:00";
        let over = "2026-12-25T12:30:00-05:00";
        let shaped = shaped(json!([
            alert(
                "Wind",
                "Moderate",
                "2026-12-25T20:00:00-05:00",
                json!(later),
                over
            ),
            alert(
                "Over",
                "Extreme",
                "2026-12-25T06:00:00-05:00",
                json!(over),
                later
            ),
            alert(
                "Snow",
                "Severe",
                "2026-12-26T16:00:00-05:00",
                Value::Null,
                later
            ),
            alert(
                "Fog",
                "Moderate",
                "2026-12-25T06:00:00-05:00",
                json!(later),
                over
            ),
            alert(
                "Dust",
                "Unknown",
                "2026-12-25T06:00:00-05:00",
                json!(later),
                over
            ),
            "not an alert",
        ]));
        let names: Vec<_> = shaped.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Snow", "Fog", "Wind"]);
        let seconds = |at: &str| UtcSeconds(at.parse::<Timestamp>().unwrap().as_second());
        assert_eq!(shaped[0].starts, seconds("2026-12-26T21:00:00Z"));
        assert_eq!(shaped[0].ends, seconds("2026-12-27T05:00:00Z"));
    }

    #[test]
    fn an_alert_without_an_onset_starts_when_it_was_sent() {
        let shaped = shaped(json!([{
            "Event": "Flood Watch",
            "Sent": "2026-12-25T12:00:00-05:00",
            "Onset": null,
            "Expires": "2026-12-26T16:00:00-05:00",
        }]));
        let sent: Timestamp = "2026-12-25T17:00:00Z".parse().unwrap();
        assert_eq!(shaped[0].starts.0, sent.as_second());
    }

    #[test]
    fn a_text_is_the_what_the_when_and_the_impacts_on_a_line_each() {
        assert_eq!(
            text(
                "* WHAT...Heavy snow possible. Total\naccumulations up to 5 inches.\n\n\
                 * WHERE...The hills.\n\n\
                 * IMPACTS...Travel could be very\ndifficult.\n\n\
                 * WHEN...From Saturday afternoon\nthrough Sunday."
            ),
            "Heavy snow possible. Total accumulations up to 5 inches.\n\
             From Saturday afternoon through Sunday.\n\
             Travel could be very difficult."
        );
        // Without them it is the whole.
        assert_eq!(
            text("The river is\nhigh.\n\nStay away."),
            "The river is high. Stay away."
        );
    }

    #[test]
    fn a_long_text_ends_with_a_sentence_or_else_a_word() {
        let long = text(&"Winds of 5.5 m/s will bring down some branches. ".repeat(40));
        assert!(long.len() > ALERT_TEXT_MAX - 60 && long.len() <= ALERT_TEXT_MAX);
        assert!(long.ends_with("some branches. \u{2026}"), "{long}");
        let endless = text(&"branches é ".repeat(100));
        assert!(endless.len() > ALERT_TEXT_MAX - 20 && endless.len() <= ALERT_TEXT_MAX);
        assert!(endless.ends_with("branches \u{2026}") || endless.ends_with("é \u{2026}"));
    }
}

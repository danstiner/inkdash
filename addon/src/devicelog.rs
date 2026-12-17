//! What the add-on has taken of each device's log, and the lines it writes into its own log.
//!
//! A device sends its lines in batches and sends them again until it hears they were taken, so
//! the same line can arrive more than once. The add-on takes every new line and writes those
//! at or below its own log level; lines above that level are taken and not written. A device's store id and the next line number it
//! expects are kept in memory by device name, up to [`DEVICES_MAX`] devices; they are gone when
//! the add-on restarts, and the lines the device sends again then are logged again.
//!
//! The device numbers its lines in the order they were stored, which can differ from the order
//! of their times when two of its threads log at once. The add-on writes them in number order,
//! so a device's lines can appear slightly out of time order; each line carries its own time.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use protocol::{Log, Logged};

/// The most devices remembered. Past this, the device seen least recently is forgotten to make room, so nothing grows.
const DEVICES_MAX: usize = 64;

/// The devices' logs the add-on has taken.
#[derive(Default)]
pub struct DeviceLogs {
    kept: Mutex<Devices>,
}

/// The devices remembered, and a counter that ticks once per batch.
#[derive(Default)]
struct Devices {
    map: HashMap<String, Kept>,
    clock: u64,
}

/// One log line, ready for the add-on's log.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub level: log::Level,
    pub text: String,
}

/// What is kept of one device: the store the lines came from, the number of the next line the
/// add-on has not seen, and when the device was last seen (a value of the clock).
#[derive(Clone, Copy)]
struct Kept {
    store: u32,
    next: u32,
    seen: u64,
}

impl DeviceLogs {
    /// Writes the new lines of `batch` from `device` into the add-on's log, each at its own
    /// level, and returns what the device is told the add-on has taken.
    pub fn receive(&self, device: &str, batch: &Log) -> Logged {
        let (logged, entries, lines) = self.admit(device, batch);
        for Entry { level, text } in &entries {
            log::log!(*level, "{text}");
        }
        log::trace!(
            "devicelog: {device} sent {} bytes of lines, {lines} new",
            batch.lines.len(),
        );
        logged
    }

    /// The lines of `batch` that are new, in order, what the device is told is taken, and how
    /// many of the entries are the device's records (the rest is a warning of lost lines). A
    /// batch from a store not seen before, or from another store than the last, starts the
    /// device's log afresh. Lines below the next number kept are repeats and are left out.
    pub(crate) fn admit(&self, device: &str, batch: &Log) -> (Logged, Vec<Entry>, usize) {
        let mut guard = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let devices = &mut *guard;
        devices.clock += 1;
        let before = devices
            .map
            .get(device)
            .copied()
            .filter(|k| k.store == batch.store);
        let mut entries = Vec::new();
        let prefix = format!("{device} #{} | ", batch.boot);

        // The lines the add-on will never have: the ones the device dropped before a new
        // store's first line, or the ones between what is kept and this batch.
        let lost = match before {
            None => batch.lost,
            Some(k) => batch.first.saturating_sub(k.next),
        };
        if lost > 0 {
            let s = if lost == 1 { "" } else { "s" };
            entries.push(Entry {
                level: log::Level::Warn,
                text: format!("{prefix}{lost} line{s} lost"),
            });
        }

        let warnings = entries.len();
        let next = before.map_or(batch.first, |k| k.next.max(batch.first));
        let mut number = batch.first;
        for record in batch.records() {
            if number >= next {
                entries.push(entry(&prefix, record.level, record.text));
            }
            number += 1;
        }
        let next = next.max(number);

        if !devices.map.contains_key(device)
            && devices.map.len() >= DEVICES_MAX
            && let Some(old) = devices
                .map
                .iter()
                .min_by_key(|(_, k)| k.seen)
                .map(|(name, _)| name.clone())
        {
            devices.map.remove(&old);
        }
        devices.map.insert(
            device.to_owned(),
            Kept {
                store: batch.store,
                next,
                seen: devices.clock,
            },
        );
        let lines = entries.len() - warnings;
        (
            Logged {
                store: batch.store,
                next,
            },
            entries,
            lines,
        )
    }
}

/// The add-on's log line for one of a device's records. The text is made UTF-8 by replacing
/// what is not. Control characters, the Unicode line and paragraph separators and the bidi
/// controls are replaced too, so a device cannot start a line of its own in the add-on's log
/// or reverse the text around it in a viewer.
fn entry(prefix: &str, level: u8, text: &[u8]) -> Entry {
    let text: String = String::from_utf8_lossy(text)
        .chars()
        .map(|c| if is_unsafe(c) { '\u{fffd}' } else { c })
        .collect();
    match level_of(level) {
        Some(level) => Entry {
            level,
            text: format!("{prefix}{text}"),
        },
        None => Entry {
            level: log::Level::Warn,
            text: format!("{prefix}(level {level}) {text}"),
        },
    }
}

/// Whether a character could start a line or reorder text in a log viewer.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

/// The `log::Level` a device's level byte stands for: its numeric value, 1 for error to 5 for
/// trace.
fn level_of(code: u8) -> Option<log::Level> {
    match code {
        1 => Some(log::Level::Error),
        2 => Some(log::Level::Warn),
        3 => Some(log::Level::Info),
        4 => Some(log::Level::Debug),
        5 => Some(log::Level::Trace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level::{Debug, Error, Info, Warn};

    const DEVICE: &str = "inkdash-a1b2c3";

    /// Encoded records, one after another.
    fn records(lines: &[(u8, &[u8])]) -> Vec<u8> {
        lines
            .iter()
            .flat_map(|(level, text)| [&[*level, text.len() as u8][..], text].concat())
            .collect()
    }

    fn texts(entries: &[Entry]) -> Vec<(log::Level, &str)> {
        entries.iter().map(|e| (e.level, e.text.as_str())).collect()
    }

    fn admit(
        logs: &DeviceLogs,
        (store, boot, first, lost): (u32, u32, u32, u32),
        lines: &[(u8, &[u8])],
    ) -> (Logged, Vec<Entry>) {
        let bytes = records(lines);
        let batch = Log {
            store,
            boot,
            first,
            lost,
            lines: &bytes,
        };
        let (logged, entries, _) = logs.admit(DEVICE, &batch);
        (logged, entries)
    }

    #[test]
    fn lines_are_logged_in_order_at_their_levels() {
        let logs = DeviceLogs::default();
        let (logged, entries) = admit(
            &logs,
            (7, 14, 0, 0),
            &[(3, b"up"), (1, b"failed"), (4, b"detail"), (2, b"odd")],
        );
        assert_eq!(
            texts(&entries),
            [
                (Info, "inkdash-a1b2c3 #14 | up"),
                (Error, "inkdash-a1b2c3 #14 | failed"),
                (Debug, "inkdash-a1b2c3 #14 | detail"),
                (Warn, "inkdash-a1b2c3 #14 | odd"),
            ]
        );
        assert_eq!(logged, Logged { store: 7, next: 4 });
    }

    #[test]
    fn a_repeat_is_dropped_and_still_answered() {
        let logs = DeviceLogs::default();
        let lines: &[(u8, &[u8])] = &[(3, b"a"), (3, b"b")];
        admit(&logs, (7, 1, 10, 0), lines);
        let (logged, entries) = admit(&logs, (7, 1, 10, 0), lines);
        assert!(entries.is_empty());
        assert_eq!(logged, Logged { store: 7, next: 12 });
    }

    #[test]
    fn a_partly_new_batch_logs_only_the_new_lines() {
        let logs = DeviceLogs::default();
        admit(&logs, (7, 1, 10, 0), &[(3, b"a"), (3, b"b")]);
        let (logged, entries) = admit(&logs, (7, 1, 11, 0), &[(3, b"b"), (3, b"c")]);
        assert_eq!(texts(&entries), [(Info, "inkdash-a1b2c3 #1 | c")]);
        assert_eq!(logged, Logged { store: 7, next: 13 });
    }

    #[test]
    fn a_new_store_starts_fresh() {
        let logs = DeviceLogs::default();
        admit(&logs, (7, 1, 0, 0), &[(3, b"a"), (3, b"b"), (3, b"c")]);
        let (logged, entries) = admit(&logs, (8, 1, 0, 0), &[(3, b"x")]);
        assert_eq!(texts(&entries), [(Info, "inkdash-a1b2c3 #1 | x")]);
        assert_eq!(logged, Logged { store: 8, next: 1 });
    }

    #[test]
    fn lost_lines_are_reported_once() {
        let logs = DeviceLogs::default();
        let (_, entries) = admit(&logs, (7, 2, 40, 37), &[(3, b"a")]);
        assert_eq!(
            texts(&entries),
            [
                (Warn, "inkdash-a1b2c3 #2 | 37 lines lost"),
                (Info, "inkdash-a1b2c3 #2 | a"),
            ]
        );
        let (_, entries) = admit(&logs, (7, 2, 40, 37), &[(3, b"a")]);
        assert!(entries.is_empty());
    }

    #[test]
    fn a_gap_after_what_is_kept_is_reported() {
        let logs = DeviceLogs::default();
        admit(&logs, (7, 2, 0, 0), &[(3, b"a")]);
        let (logged, entries) = admit(&logs, (7, 2, 4, 3), &[(3, b"b")]);
        assert_eq!(
            texts(&entries),
            [
                (Warn, "inkdash-a1b2c3 #2 | 3 lines lost"),
                (Info, "inkdash-a1b2c3 #2 | b"),
            ]
        );
        assert_eq!(logged, Logged { store: 7, next: 5 });
    }

    #[test]
    fn one_lost_line_is_singular() {
        let logs = DeviceLogs::default();
        let (_, entries) = admit(&logs, (7, 2, 5, 1), &[(3, b"a")]);
        assert_eq!(entries[0].text, "inkdash-a1b2c3 #2 | 1 line lost");
    }

    #[test]
    fn text_that_is_not_utf8_is_written_with_replacements() {
        let logs = DeviceLogs::default();
        let (_, entries) = admit(&logs, (7, 1, 0, 0), &[(3, b"a\xff\xfeb")]);
        assert_eq!(entries[0].text, "inkdash-a1b2c3 #1 | a\u{fffd}\u{fffd}b");
    }

    #[test]
    fn a_line_break_in_the_text_does_not_start_another_line() {
        let logs = DeviceLogs::default();
        let (_, entries) = admit(&logs, (7, 1, 0, 0), &[(3, b"a\nb\r")]);
        assert_eq!(entries[0].text, "inkdash-a1b2c3 #1 | a\u{fffd}b\u{fffd}");
    }

    #[test]
    fn separators_and_bidi_controls_are_replaced() {
        let logs = DeviceLogs::default();
        let text =
            "a\u{2028}b\u{2029}c\u{200e}\u{200f}\u{202a}\u{202e}\u{2066}\u{2069}d".as_bytes();
        let (_, entries) = admit(&logs, (7, 1, 0, 0), &[(3, text)]);
        assert_eq!(
            entries[0].text,
            "inkdash-a1b2c3 #1 | a\u{fffd}b\u{fffd}c\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}d"
        );
    }

    #[test]
    fn a_level_that_is_not_known_is_a_warning_that_names_it() {
        let logs = DeviceLogs::default();
        let (_, entries) = admit(&logs, (7, 1, 0, 0), &[(9, b"x")]);
        assert_eq!(texts(&entries), [(Warn, "inkdash-a1b2c3 #1 | (level 9) x")]);
    }

    #[test]
    fn each_device_has_its_own_numbers() {
        let logs = DeviceLogs::default();
        admit(&logs, (7, 1, 0, 0), &[(3, b"a")]);
        let bytes = records(&[(3, b"a")]);
        let batch = Log {
            store: 7,
            boot: 1,
            first: 0,
            lost: 0,
            lines: &bytes,
        };
        let (_, entries, _) = logs.admit("inkdash-other", &batch);
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn the_devices_remembered_are_bounded() {
        let logs = DeviceLogs::default();
        let bytes = records(&[(3, b"a")]);
        let batch = Log {
            store: 1,
            boot: 1,
            first: 0,
            lost: 0,
            lines: &bytes,
        };
        for i in 0..DEVICES_MAX * 2 {
            logs.admit(&format!("device-{i}"), &batch);
        }
        assert_eq!(logs.kept.lock().unwrap().map.len(), DEVICES_MAX);
    }

    #[test]
    fn the_device_seen_least_recently_is_forgotten() {
        let logs = DeviceLogs::default();
        let bytes = records(&[(3, b"a")]);
        let batch = Log {
            store: 1,
            boot: 1,
            first: 0,
            lost: 0,
            lines: &bytes,
        };
        for i in 0..DEVICES_MAX {
            logs.admit(&format!("device-{i}"), &batch);
        }
        // The oldest is seen again, so the next oldest goes.
        logs.admit("device-0", &batch);
        logs.admit("newcomer", &batch);
        let devices = logs.kept.lock().unwrap();
        assert_eq!(devices.map.len(), DEVICES_MAX);
        assert!(devices.map.contains_key("device-0"));
        assert!(devices.map.contains_key("newcomer"));
        assert!(!devices.map.contains_key("device-1"));
    }

    #[test]
    fn the_count_of_lines_leaves_out_the_lost_warning() {
        let logs = DeviceLogs::default();
        let bytes = records(&[(3, b"a"), (3, b"b")]);
        let batch = Log {
            store: 1,
            boot: 1,
            first: 5,
            lost: 5,
            lines: &bytes,
        };
        let (_, entries, lines) = logs.admit(DEVICE, &batch);
        assert_eq!(entries.len(), 3);
        assert_eq!(lines, 2);
    }
}

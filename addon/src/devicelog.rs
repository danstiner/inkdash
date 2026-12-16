//! What the add-on has kept of each device's log, and the lines it writes into its own log.
//!
//! A device sends its lines in batches and sends them again until it hears they were kept, so
//! the same line can arrive more than once. A device's store id and the next line number it
//! expects are kept in memory by device name, up to [`DEVICES_MAX`] devices; they are gone when
//! the add-on restarts, and the lines the device sends again then are logged again.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use protocol::{Log, Logged};

/// The most devices remembered. Past this one entry goes to make room, so nothing grows.
const DEVICES_MAX: usize = 64;

/// The devices' logs the add-on has kept.
#[derive(Default)]
pub struct DeviceLogs {
    kept: Mutex<HashMap<String, Kept>>,
}

/// One log line, ready for the add-on's log.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub level: log::Level,
    pub text: String,
}

/// What is kept of one device: the store the lines came from and the number of the next line
/// the add-on has not seen.
#[derive(Clone, Copy)]
struct Kept {
    store: u32,
    next: u32,
}

impl DeviceLogs {
    /// Writes the new lines of `batch` from `device` into the add-on's log, each at its own
    /// level, and returns what the device is told is kept.
    pub fn receive(&self, device: &str, batch: &Log) -> Logged {
        let (logged, entries) = self.admit(device, batch);
        for Entry { level, text } in &entries {
            log::log!(*level, "{text}");
        }
        log::debug!(
            "devicelog: {device} sent {} bytes of lines, {} logged",
            batch.lines.len(),
            entries.len()
        );
        logged
    }

    /// The lines of `batch` that are new, in order, and what the device is told is kept. A
    /// batch from a store not seen before, or from another store than the last, starts the
    /// device's log afresh. Lines below the next number kept are repeats and are left out.
    pub fn admit(&self, device: &str, batch: &Log) -> (Logged, Vec<Entry>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let before = kept.get(device).copied().filter(|k| k.store == batch.store);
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

        let next = before.map_or(batch.first, |k| k.next.max(batch.first));
        let mut number = batch.first;
        for record in batch.records() {
            if number >= next {
                entries.push(entry(&prefix, record.level, record.text));
            }
            number += 1;
        }
        let next = next.max(number);

        if !kept.contains_key(device)
            && kept.len() >= DEVICES_MAX
            && let Some(old) = kept.keys().next().cloned()
        {
            kept.remove(&old);
        }
        kept.insert(
            device.to_owned(),
            Kept {
                store: batch.store,
                next,
            },
        );
        (
            Logged {
                store: batch.store,
                next,
            },
            entries,
        )
    }
}

/// The add-on's log line for one of a device's records. The text is made UTF-8 by replacing
/// what is not, and a control character is replaced too, so a device cannot start a line of
/// its own in the add-on's log.
fn entry(prefix: &str, level: u8, text: &[u8]) -> Entry {
    let text: String = String::from_utf8_lossy(text)
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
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
        logs.admit(DEVICE, &batch)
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
        let (_, entries) = logs.admit("inkdash-other", &batch);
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
        assert_eq!(logs.kept.lock().unwrap().len(), DEVICES_MAX);
    }
}

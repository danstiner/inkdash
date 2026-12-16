//! The messages that carry the device's log lines to the add-on and the add-on's answer. The
//! device sends a [`Log`] of the lines it holds, oldest first; the add-on keeps them and
//! answers with a [`Logged`] naming what it has taken, and the device may drop those lines.

use minicbor::{Decode, Encode};

/// The most bytes of records a [`Log`] carries.
pub const LOG_MAX: usize = 4000;

/// Some of the device's log lines, all from one boot and numbered in a run. The lines are
/// records, one after another, each a level byte, a length byte and that many bytes of text.
/// A record's text is not checked to be UTF-8. It borrows from the received message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Log<'a> {
    /// Which of the device's stores the lines come from. Numbers only compare within one
    /// store; a store is a new one when the device lost the old, so the lines before it are
    /// gone.
    #[n(0)]
    pub store: u32,
    /// The boot the lines are from. Every line of a log is from one boot.
    #[n(1)]
    pub boot: u32,
    /// The number of the first line.
    #[n(2)]
    pub first: u32,
    /// How many lines the device dropped before the first, because it had no room.
    #[n(3)]
    pub lost: u32,
    /// From 2 to [`LOG_MAX`] bytes of whole records.
    #[b(4)]
    #[cbor(with = "minicbor::bytes")]
    pub lines: &'a [u8],
}

impl<'a> Log<'a> {
    /// The records of `lines`, in order. Nothing is allocated.
    pub fn records(&self) -> Records<'a> {
        Records { rest: self.lines }
    }

    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.lines.is_empty() {
            Err("empty log")
        } else if self.lines.len() > LOG_MAX {
            Err("log over the size limit")
        } else if Records::parse(self.lines).is_err() {
            Err("log with a record that does not fit")
        } else if u32::try_from(self.records().count())
            .ok()
            .and_then(|n| self.first.checked_add(n))
            .is_none()
        {
            Err("log numbered past the last number")
        } else {
            Ok(())
        }
    }
}

/// One line of a [`Log`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record<'a> {
    /// The level the device gave the line: the value of its `log::Level`, 1 for error, 2 for
    /// warn, 3 for info, 4 for debug and 5 for trace.
    pub level: u8,
    pub text: &'a [u8],
}

/// The records of a [`Log`], in order.
#[derive(Clone, Debug)]
pub struct Records<'a> {
    rest: &'a [u8],
}

impl<'a> Records<'a> {
    /// Whether `bytes` is whole records and nothing else.
    fn parse(bytes: &'a [u8]) -> Result<(), ()> {
        let mut records = Records { rest: bytes };
        records.by_ref().for_each(drop);
        if records.rest.is_empty() {
            Ok(())
        } else {
            Err(())
        }
    }
}

/// Ends at the first record that does not fit the bytes left, which a checked [`Log`] has
/// none of.
impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        let [level, len, rest @ ..] = self.rest else {
            return None;
        };
        let len = usize::from(*len);
        if rest.len() < len {
            return None;
        }
        let (text, rest) = rest.split_at(len);
        self.rest = rest;
        Some(Record {
            level: *level,
            text,
        })
    }
}

/// The add-on has taken every line of store `store` numbered below `next`, so the device may
/// drop them and send from `next`. Taken is not kept: the add-on may not have written a line
/// that is above its own log level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Logged {
    #[n(0)]
    pub store: u32,
    #[n(1)]
    pub next: u32,
}

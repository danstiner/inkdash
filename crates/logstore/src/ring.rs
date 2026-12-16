//! A record in the ring: its bytes, its check, and reading and writing it across the wrap.

use crate::{MAX_TEXT, OnWrite, Store};

/// The bytes before a record's text: the check, level, text length, number and boot.
pub(crate) const REC_HEAD: usize = 12;

/// A record's header, as read from the ring. The check has already passed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rec {
    pub level: u8,
    /// The length of the stored text.
    pub len: u8,
    pub seq: u32,
    pub boot: u32,
}

impl Rec {
    /// The bytes the record fills in the ring.
    pub fn size(&self) -> u32 {
        (REC_HEAD + usize::from(self.len)) as u32
    }

    /// The bytes the record takes in a batch: its level, its length and its text.
    pub fn encoded(&self) -> usize {
        2 + usize::from(self.len)
    }
}

/// A text as stored: the text itself if it is whole and fits, otherwise its start and a marker
/// that says how many bytes of the whole line are not kept.
pub(crate) struct Cut<'t> {
    kept: &'t str,
    marker: [u8; MARKER_MAX],
    marker_len: usize,
}

/// The longest marker: " [+", the digits of a `usize`, and " cut]".
const MARKER_MAX: usize = 8 + 20;

impl<'t> Cut<'t> {
    /// `text` is the start of a line that is `full_len` bytes long in all.
    pub fn new(text: &'t str, full_len: usize) -> Self {
        let mut cut = Self {
            kept: text,
            marker: [0; MARKER_MAX],
            marker_len: 0,
        };
        if full_len == text.len() && full_len <= MAX_TEXT {
            return cut;
        }
        // The marker's number is never longer than the line's length, so room for that many
        // digits is enough.
        let mut end = text.len().min(MAX_TEXT - (8 + digits(full_len)));
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        cut.kept = &text[..end];
        let mut n = full_len - end;
        let mut number = [0; 20];
        let mut i = number.len();
        while n > 0 || i == number.len() {
            i -= 1;
            number[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        let parts: [&[u8]; 3] = [b" [+", &number[i..], b" cut]"];
        for part in parts {
            cut.marker[cut.marker_len..cut.marker_len + part.len()].copy_from_slice(part);
            cut.marker_len += part.len();
        }
        cut
    }

    /// The bytes of text that are stored.
    pub fn len(&self) -> usize {
        self.kept.len() + self.marker_len
    }

    fn parts(&self) -> [&[u8]; 2] {
        [self.kept.as_bytes(), &self.marker[..self.marker_len]]
    }
}

fn digits(mut n: usize) -> usize {
    let mut d = 1;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

/// Writes a record at `pos` in the ring, reporting each range written to `sync`. The record
/// counts only once the store's state names it.
pub(crate) fn write_rec(
    store: &mut Store<'_>,
    pos: u32,
    seq: u32,
    level: u8,
    cut: &Cut<'_>,
    sync: OnWrite<'_>,
) {
    let mut head = [0; REC_HEAD];
    head[2] = level;
    head[3] = cut.len() as u8;
    put_u32(&mut head, 4, seq);
    put_u32(&mut head, 8, store.state.boot);
    let parts = cut.parts();
    let mut check = crc(0xFFFF, &head[2..]);
    for part in parts {
        check = crc(check, part);
    }
    head[..2].copy_from_slice(&check.to_le_bytes());
    // The record goes out as one write, or two where it wraps the end of the ring.
    let mut rec = [0; REC_HEAD + MAX_TEXT];
    rec[..REC_HEAD].copy_from_slice(&head);
    let mut len = REC_HEAD;
    for part in parts {
        rec[len..len + part.len()].copy_from_slice(part);
        len += part.len();
    }
    store.put_ring(pos, &rec[..len], sync);
}

/// Reads the record at `pos`, which has `remaining` bytes of records from there on, if it is
/// whole and passes its check.
pub(crate) fn read_rec(ring: &[u8], pos: u32, remaining: u32) -> Option<Rec> {
    if (remaining as usize) < REC_HEAD {
        return None;
    }
    let (rec, head) = read_header(ring, pos);
    if usize::from(rec.len) > MAX_TEXT || rec.size() > remaining {
        return None;
    }
    let text = text_parts(ring, pos, &rec);
    let check = crc(crc(crc(0xFFFF, &head[2..]), text.0), text.1);
    (check.to_le_bytes() == head[..2]).then_some(rec)
}

/// The bytes the record at `pos` fills, by the length in its header alone and without its
/// check, if that header is whole and the record fits the `remaining` bytes of records from
/// there on.
pub(crate) fn read_size(ring: &[u8], pos: u32, remaining: u32) -> Option<u32> {
    if (remaining as usize) < REC_HEAD {
        return None;
    }
    let rec = read_head(ring, pos);
    (usize::from(rec.len) <= MAX_TEXT && rec.size() <= remaining).then(|| rec.size())
}

/// Reads the header of a record whose check has passed.
pub(crate) fn read_head(ring: &[u8], pos: u32) -> Rec {
    read_header(ring, pos).0
}

fn read_header(ring: &[u8], pos: u32) -> (Rec, [u8; REC_HEAD]) {
    let mut head = [0; REC_HEAD];
    copy_out(ring, pos, &mut head);
    let rec = Rec {
        level: head[2],
        len: head[3],
        seq: get_u32(&head, 4),
        boot: get_u32(&head, 8),
    };
    (rec, head)
}

/// The text of the record at `pos`, as the two slices it is in when it wraps.
pub(crate) fn text_parts<'a>(ring: &'a [u8], pos: u32, rec: &Rec) -> (&'a [u8], &'a [u8]) {
    let at = (pos as usize + REC_HEAD) % ring.len();
    let len = usize::from(rec.len);
    let first = len.min(ring.len() - at);
    (&ring[at..at + first], &ring[..len - first])
}

fn copy_out(ring: &[u8], pos: u32, out: &mut [u8]) {
    let pos = pos as usize;
    let first = out.len().min(ring.len() - pos);
    out[..first].copy_from_slice(&ring[pos..pos + first]);
    let rest = out.len() - first;
    out[first..].copy_from_slice(&ring[..rest]);
}

/// The CRC-16/CCITT-FALSE of `data`, continuing from `crc`. It is computed bit by bit: a
/// table would take 512 bytes of flash to save time only on records that are checked once.
pub(crate) fn crc(mut crc: u16, data: &[u8]) -> u16 {
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub(crate) fn get_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub(crate) fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

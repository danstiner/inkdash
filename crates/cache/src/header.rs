//! A slot's header: format, kind, key, `hash`, length, write count, the body's CRC-32 and a
//! CRC-32 over the rest of the header.

use crate::{FORMAT, Kind, crc::crc32};

pub(crate) const LEN: usize = 40;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Header {
    pub kind: Kind,
    pub key: u64,
    pub hash: u32,
    pub len: usize,
    pub writes: u32,
    pub body_crc: u32,
}

pub(crate) fn encode(h: &Header) -> [u8; LEN] {
    let mut b = [0; LEN];
    b[0..2].copy_from_slice(&FORMAT.to_le_bytes());
    b[2] = h.kind as u8;
    b[4..12].copy_from_slice(&h.key.to_le_bytes());
    b[12..16].copy_from_slice(&h.hash.to_le_bytes());
    b[16..20].copy_from_slice(&(h.len as u32).to_le_bytes());
    b[20..24].copy_from_slice(&h.writes.to_le_bytes());
    b[24..28].copy_from_slice(&h.body_crc.to_le_bytes());
    let crc = crc32(&b[..LEN - 4]);
    b[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// The header, or `None` for erased bytes, another format or a failed checksum.
pub(crate) fn decode(b: &[u8; LEN]) -> Option<Header> {
    let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    if u16::from_le_bytes([b[0], b[1]]) != FORMAT || crc32(&b[..LEN - 4]) != u32_at(LEN - 4) {
        return None;
    }
    Some(Header {
        kind: Kind::from_u8(b[2])?,
        key: u64::from_le_bytes(b[4..12].try_into().unwrap()),
        hash: u32_at(12),
        len: u32_at(16) as usize,
        writes: u32_at(20),
        body_crc: u32_at(24),
    })
}

//! A slot's header: format, key, `hash`, length, write order, the body's CRC-32 and a CRC-32
//! over those.

use crate::{FORMAT, crc::crc32};

pub(crate) const LEN: usize = 32;

/// An empty slot has an `order` of 0; a written one, more.
#[derive(Clone, Copy, Default)]
pub(crate) struct Header {
    pub key: u64,
    pub hash: u32,
    pub len: u32,
    pub order: u32,
    pub crc: u32,
}

pub(crate) fn encode(h: &Header) -> [u8; LEN] {
    let mut b = [0; LEN];
    b[0..4].copy_from_slice(&FORMAT.to_le_bytes());
    b[4..12].copy_from_slice(&h.key.to_le_bytes());
    b[12..16].copy_from_slice(&h.hash.to_le_bytes());
    b[16..20].copy_from_slice(&h.len.to_le_bytes());
    b[20..24].copy_from_slice(&h.order.to_le_bytes());
    b[24..28].copy_from_slice(&h.crc.to_le_bytes());
    let crc = crc32(&b[..LEN - 4]);
    b[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// The header, or `None` for erased bytes, another format or a failed checksum.
pub(crate) fn decode(b: &[u8; LEN]) -> Option<Header> {
    let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    (u32_at(0) == FORMAT && crc32(&b[..LEN - 4]) == u32_at(LEN - 4)).then(|| Header {
        key: u64::from_le_bytes(b[4..12].try_into().unwrap()),
        hash: u32_at(12),
        len: u32_at(16),
        order: u32_at(20),
        crc: u32_at(24),
    })
}

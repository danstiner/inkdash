//! The flash cache on the device: the `cache` partition under `crates/cache`, written a sector
//! at a time by the UI thread while the panel is idle (an erase stops both cores, so a press
//! must never arrive in the middle of one that could have waited).
//!
//! [`Store::poll`] takes the link's last bulk message and starts writing it when the cache
//! lacks its `rev`; [`Store::step`] then does one sector of the open write. The body is copied
//! into a buffer made at [`Store::open`], so the mailbox is free for the next message while the
//! write goes on and nothing allocates per message.

use cache::{Cache, Flash, Kind, Step, Write};
use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::EspError;
use protocol::{Read, ToDevice, decode};

use crate::flash_check;
use crate::io::Io;
use crate::live::{BULK_BYTES, Bulk};

const LABEL: &str = "cache";

/// The cache and the write it has open, if any.
pub struct Store {
    flash: Partition,
    cache: Cache,
    write: Option<Write>,
    /// The open write's body, copied in at `begin`.
    body: Vec<u8>,
    /// What `poll` swaps the mailbox's message into.
    taken: Bulk,
}

impl Store {
    /// Opens the partition and reads the slots' headers. `None`, after a log line, when the
    /// flash above 16 MB is not checked, the partition is missing or it cannot be read; the
    /// device then runs without a cache.
    pub fn open() -> Option<Store> {
        if let Err(why) = flash_check::require() {
            log::error!("cache: not opened: {why}");
            return None;
        }
        // SAFETY: only this module opens `cache`, once, and the UI thread alone uses it.
        let part = match unsafe { EspPartition::new(LABEL) } {
            Ok(Some(part)) => part,
            Ok(None) => {
                log::error!("cache: no partition named {LABEL}");
                return None;
            }
            Err(e) => {
                log::error!("cache: {e:?}");
                return None;
            }
        };
        let mut flash = Partition(part);
        let cache = match Cache::open(&mut flash) {
            Ok(cache) => cache,
            Err(e) => {
                log::error!("cache: not opened: {e:?}");
                return None;
            }
        };
        log::info!("cache: opened");
        Some(Store {
            flash,
            cache,
            write: None,
            body: Vec::with_capacity(BULK_BYTES),
            taken: Bulk::new(),
        })
    }

    /// Whether a write is open: [`step`](Store::step) has sectors left.
    pub fn writing(&self) -> bool {
        self.write.is_some()
    }

    /// Takes the link's last bulk message, if there is one and no write is open, and begins
    /// writing it unless the cache holds its `rev`. `on_screen` is the message being shown.
    /// A message that arrives during a write waits in the mailbox.
    pub fn poll(&mut self, io: &Io, on_screen: Option<(Kind, u64)>) {
        if self.write.is_some() || !io.take_bulk(&mut self.taken) {
            return;
        }
        let Ok(Read::Message(message)) = decode::<ToDevice>(&self.taken.bytes) else {
            return;
        };
        let (kind, key, rev) = match message {
            ToDevice::Cookbook(c) => (Kind::Cookbook, 0, c.rev),
            ToDevice::Recipe(r) => (Kind::Recipe, recipe_key(&r.id.0), r.rev),
            _ => return,
        };
        if self.cache.find(kind, key).is_some_and(|m| m.rev == rev) {
            return;
        }
        // The link keeps frames within `BULK_BYTES`, the capacity made at `open`.
        self.body.clear();
        self.body.extend_from_slice(&self.taken.bytes);
        self.begin_with(kind, key, rev, on_screen);
    }

    /// Begins writing `body` as `key`'s message at `rev`, for the bench; no write may be open.
    #[cfg(feature = "bench")]
    pub fn begin(&mut self, kind: Kind, key: u64, rev: u32, body: &[u8]) {
        self.body.clear();
        self.body.extend_from_slice(body);
        self.begin_with(kind, key, rev, None);
    }

    fn begin_with(&mut self, kind: Kind, key: u64, rev: u32, on_screen: Option<(Kind, u64)>) {
        match self.cache.begin(kind, key, rev, &self.body, on_screen) {
            Ok(write) => self.write = Some(write),
            Err(why) => log::warn!("cache: {kind:?} not written: {why:?}"),
        }
    }

    /// Does one sector of the open write. A failure is logged and leaves the slot empty.
    pub fn step(&mut self) {
        let Some(write) = self.write.as_mut() else {
            return;
        };
        match self.cache.step(&mut self.flash, write, &self.body) {
            Ok(Step::More) => {}
            Ok(Step::Done) => {
                self.write = None;
                log::debug!("cache: wrote {} bytes", self.body.len());
            }
            Err(e) => {
                self.write = None;
                log::warn!("cache: write failed, slot left empty: {e:?}");
            }
        }
    }

    /// Copies the body held for `key` into `out`; its length, or `None` when there is none.
    #[allow(
        dead_code,
        reason = "the cooking pages open from the cache in a later change"
    )]
    pub fn read(&mut self, kind: Kind, key: u64, out: &mut [u8]) -> Option<usize> {
        match self.cache.read(&mut self.flash, kind, key, out) {
            Ok(len) => len,
            Err(e) => {
                log::warn!("cache: read of {kind:?} failed: {e:?}");
                None
            }
        }
    }
}

/// A recipe's key: the first 8 bytes of its id.
fn recipe_key(id: &[u8; 16]) -> u64 {
    u64::from_be_bytes([id[0], id[1], id[2], id[3], id[4], id[5], id[6], id[7]])
}

/// The partition as the cache's flash.
struct Partition(EspPartition);

impl Flash for Partition {
    type Error = EspError;

    fn len(&self) -> usize {
        self.0.size()
    }

    fn erase(&mut self, offset: usize) -> Result<(), EspError> {
        self.0.erase(offset, cache::SECTOR)
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), EspError> {
        self.0.write(offset, bytes)
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), EspError> {
        self.0.read(offset, buf)
    }
}

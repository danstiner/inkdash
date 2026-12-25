//! The flash cache on the device: the `cache` partition under `crates/cache`, written a sector
//! at a time by the UI thread while the panel is idle. An erase stops both cores, so a press
//! must never arrive in the middle of one that could have waited.
//!
//! [`Store::poll`] takes the link's last bulk message and starts writing it when the cache
//! lacks its `hash`; [`Store::step`] then does one sector, from the taken message's own bytes.
//! While a write is open the mailbox is not read, so of the messages that arrive meanwhile
//! only the last waits.

use cache::{Cache, Flash, Kind};
use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::EspError;
use protocol::{Read, ToDevice, decode};

use crate::flash_check;
use crate::io::Io;
use crate::live::BULK_BYTES;

const LABEL: &str = "cache";
const _: () = assert!(BULK_BYTES <= cache::CAPACITY);

/// The cache and the message its open write is from.
pub struct Store {
    flash: Partition,
    cache: Cache,
    body: Vec<u8>,
}

impl Store {
    /// Opens the partition and reads the slots' headers. `None`, after a log line, when the
    /// flash above 16 MB is not checked, the partition is missing or it cannot be read; the
    /// device then runs without a cache.
    pub fn open() -> Option<Store> {
        let opened = || -> Result<Store, String> {
            flash_check::require()?;
            // SAFETY: only this module opens `cache`, once, and the UI thread alone uses it.
            let part = unsafe { EspPartition::new(LABEL) }.map_err(|e| format!("{e:?}"))?;
            let mut flash = Partition(part.ok_or("no such partition")?);
            let cache = Cache::open(&mut flash).map_err(|e| format!("{e:?}"))?;
            Ok(Store {
                flash,
                cache,
                body: Vec::with_capacity(BULK_BYTES),
            })
        };
        opened()
            .inspect_err(|why| log::error!("cache: not opened: {why}"))
            .ok()
    }

    /// Whether a write is open: [`step`](Store::step) has sectors left.
    pub fn writing(&self) -> bool {
        self.cache.writing()
    }

    /// Takes the link's last bulk message, if there is one and no write is open, and begins
    /// writing it unless the cache holds its `hash`.
    pub fn poll(&mut self, io: &Io) {
        if self.writing() || !io.take_bulk(&mut self.body) {
            return;
        }
        let (kind, key, hash) = match decode::<ToDevice>(&self.body) {
            Ok(Read::Message(ToDevice::Cookbook(c))) => (Kind::Cookbook, 0, c.hash),
            // A slot is found by the first 8 bytes of the id.
            Ok(Read::Message(ToDevice::Recipe(r))) => {
                let key = u64::from_be_bytes(r.id.0[..8].try_into().expect("8 of 16 bytes"));
                (Kind::Recipe, key, r.hash)
            }
            _ => return,
        };
        if self.cache.hash(kind, key) != Some(hash) {
            self.begin(kind, key, hash);
        }
    }

    /// Begins writing `body` as `key`'s message at `hash`.
    fn begin(&mut self, kind: Kind, key: u64, hash: u32) {
        if !self.cache.begin(kind, key, hash, self.body.len()) {
            log::warn!("cache: {kind:?} of {} bytes is too long", self.body.len());
        }
    }

    /// Does one sector of the open write. A failure is logged and leaves the slot empty.
    pub fn step(&mut self) {
        if let Err(e) = self.cache.step(&mut self.flash, &self.body) {
            log::warn!("cache: write ended with an error, slot left empty: {e:?}");
        }
    }

    /// Copies the message held for `key` into `out`; its length, or `None` when there is none.
    #[cfg_attr(
        not(feature = "bench"),
        expect(dead_code, reason = "the cooking pages read it")
    )]
    pub fn read(&mut self, kind: Kind, key: u64, out: &mut [u8]) -> Option<usize> {
        self.cache
            .read(&mut self.flash, kind, key, out)
            .unwrap_or_else(|e| {
                log::warn!("cache: read of {kind:?} failed: {e:?}");
                None
            })
    }

    /// Begins writing `body`, for the bench; no write may be open.
    #[cfg(feature = "bench")]
    pub fn write(&mut self, kind: Kind, key: u64, hash: u32, body: &[u8]) {
        self.body.clear();
        self.body.extend_from_slice(body);
        self.begin(kind, key, hash);
    }
}

/// The partition as the cache's flash.
struct Partition(EspPartition);

impl Flash for Partition {
    type Error = EspError;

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

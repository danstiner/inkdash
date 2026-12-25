//! The flash cache on the device: the `cache` partition under `crates/cache`, written a sector
//! at a time by the UI thread while the panel is idle. An erase stops both cores, so a press
//! must never arrive in the middle of one that could have waited.
//!
//! [`Store::offer`] starts writing a bulk message when the cache lacks its `etag`;
//! [`Store::step`] then does one sector, from its own copy of the message.

use cache::{Cache, Flash, Kind};
use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::EspError;
use protocol::cooking::RecipeId;
use protocol::{Read, ToDevice, decode};

use crate::flash_check;
use crate::live::BULK_BYTES;

const LABEL: &str = "cache";
const _: () = assert!(BULK_BYTES <= cache::CAPACITY);

/// The key of a recipe's slot: the first 8 bytes of its id. A reader checks the whole id.
pub fn recipe_key(id: RecipeId) -> u64 {
    (u128::from_be_bytes(id.0) >> 64) as u64
}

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

    /// Begins writing the bulk message in `frame` unless the cache holds its `etag`. No write
    /// may be open.
    pub fn offer(&mut self, frame: &[u8]) {
        self.body.clear();
        self.body.extend_from_slice(frame);
        let (kind, key, etag) = match decode::<ToDevice>(&self.body) {
            Ok(Read::Message(ToDevice::Cookbook(c))) => (Kind::Cookbook, 0, c.etag),
            Ok(Read::Message(ToDevice::Recipe(r))) => (Kind::Recipe, recipe_key(r.id), r.etag),
            _ => return,
        };
        if self.cache.etag(kind, key) != Some(etag) {
            self.begin(kind, key, etag);
        }
    }

    /// Begins writing `body` as `key`'s message at `etag`.
    fn begin(&mut self, kind: Kind, key: u64, etag: u32) {
        if !self.cache.begin(kind, key, etag, self.body.len()) {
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
    pub fn write(&mut self, kind: Kind, key: u64, etag: u32, body: &[u8]) {
        self.body.clear();
        self.body.extend_from_slice(body);
        self.begin(kind, key, etag);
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

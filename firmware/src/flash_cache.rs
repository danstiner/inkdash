//! The flash cache on the device: the `cache` partition under `crates/cache`. The cooking
//! pages and the showcase's picture open from it, and the frames they hold are written to it a
//! sector at a time by the UI thread while the panel is idle. An erase stops both cores, so a press must never arrive
//! in the middle of one that could have waited.

use cache::{Cache, Flash};
use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::EspError;
use protocol::ETag;
use ui::cooking_pages::Held;

use crate::flash_check;
use crate::live::RESPONSE_DATA_BYTES;

const LABEL: &str = "cache";
const _: () = assert!(RESPONSE_DATA_BYTES <= cache::SLOT);
// A picture's rows and the 8 bytes before them.
const _: () = assert!(protocol::PICTURE_PIXELS_MAX + 8 <= cache::SLOT);

pub struct Store {
    flash: Partition,
    cache: Cache,
    /// The frame the last write was begun for. Once that write has ended, whole or not, it is
    /// not begun again, so a slot that fails is not erased at every pass.
    begun: Option<(u64, ETag)>,
}

impl Store {
    /// Opens the partition and reads the index. `None`, after a log line, when the flash above
    /// 16 MB is not checked, the partition is missing or it cannot be read; the device then
    /// runs without a cache.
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
                begun: None,
            })
        };
        opened()
            .inspect_err(|why| log::error!("cache: not opened: {why}"))
            .ok()
    }

    /// Puts the frame cached under `key` in `into`. With none, `into` is as it was, or empty.
    pub fn load(&mut self, key: u64, into: &mut Vec<u8>) {
        if self.cache.etag(key).is_none() {
            return;
        }
        into.resize(into.capacity(), 0);
        let read = self.cache.read(&mut self.flash, key, into);
        let len = read.unwrap_or_else(|e| {
            log::warn!("cache: read of {key:#x} failed: {e:?}");
            None
        });
        into.truncate(len.unwrap_or(0));
    }

    /// Does one sector of a write of the first of `held`, the frames that are held, that is
    /// not cached. False when there is none.
    pub fn keep<'a>(&mut self, held: impl Iterator<Item = Held<'a>>) -> bool {
        for Held { key, etag, frame } in held {
            let this = Some((key, etag));
            if self.begun == this {
                if !self.cache.writing() {
                    continue;
                }
            } else if self.cache.etag(key) == Some(etag) {
                continue;
            } else {
                // In place of an open write, whose frame is no longer held.
                self.begun = this;
                if !self.cache.begin(key, etag, frame.len()) {
                    continue;
                }
            }
            if let Err(e) = self.cache.step(&mut self.flash, frame) {
                log::warn!("cache: write of {key:#x} failed: {e:?}");
            }
            return true;
        }
        false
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

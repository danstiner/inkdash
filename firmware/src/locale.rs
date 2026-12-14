//! The `locale` partition for writing: what the update boot gives `link::PackTarget`.
//!
//! The normal boot maps the partition and never writes it (`fonts`); the update boot never maps
//! it. Only one of them opens it, once.

use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::{self, ESP_ERR_NOT_FOUND, EspError};
use localepack::write::Flash;

use crate::rtc;

const LABEL: &str = "locale";

/// The partition's size, which a pack may not exceed, from the table and with nothing opened.
pub fn capacity() -> Option<u32> {
    let label = c"locale";
    // SAFETY: the label is a NUL-terminated string. The result is null or a pointer into the
    // partition table, which is never written and lives for the whole program.
    let found = unsafe {
        sys::esp_partition_find_first(
            sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
            label.as_ptr(),
        )
        .as_ref()
    };
    found.map(|p| p.size)
}

/// The partition, opened for the update boot's writes.
pub struct Locale {
    partition: EspPartition,
}

impl Locale {
    /// Opens the partition. Call once, and never in a boot that maps it.
    pub fn open() -> Result<Locale, EspError> {
        // SAFETY: the update boot never runs `fonts`, the only other user of this label, and
        // makes this one `Locale` for its whole life.
        let partition = unsafe { EspPartition::new(LABEL) }?;
        match partition {
            Some(partition) => Ok(Locale { partition }),
            None => Err(EspError::from_infallible::<ESP_ERR_NOT_FOUND>()),
        }
    }
}

impl Flash for Locale {
    type Error = EspError;

    fn len(&self) -> usize {
        self.partition.size()
    }

    fn erase(&mut self, offset: usize, len: usize) -> Result<(), EspError> {
        // The first erase takes the old pack away, and with it what the guard recorded of it.
        if offset == 0 {
            rtc::clear_guard();
        }
        self.partition.erase(offset, len)
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), EspError> {
        self.partition.write(offset, bytes)
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), EspError> {
        self.partition.read(offset, buf)
    }
}

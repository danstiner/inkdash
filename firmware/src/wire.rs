//! A load's pixels sent through the SPI driver's queue: the DMA takes a chunk while the CPU goes
//! on, to pack the next or to draw.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use esp_idf_svc::hal::delay::{BLOCK, NON_BLOCK, TickType};
use esp_idf_svc::hal::spi::SpiError;
use esp_idf_svc::sys::{
    ESP_ERR_INVALID_STATE, ESP_ERR_TIMEOUT, EspError, TickType_t, esp, spi_device_get_trans_result,
    spi_device_handle_t, spi_device_queue_trans, spi_transaction_t,
    spi_transaction_t__bindgen_ty_1,
};
use it8951::CHUNK;

/// How long `Drop` waits for a transfer that was queued: a chunk takes 1.2 ms.
const GIVE_UP_MS: u64 = 1000;

/// A chunk of a load's bytes, 4-byte aligned for the DMA.
#[repr(align(4))]
struct Chunk([u8; CHUNK]);

/// The two chunks and their transactions. This is a static, so it is internal RAM, which the
/// DMA reaches, from the start; the driver keeps a queued transaction's address until it hands
/// it back, which a static allows.
struct Slots {
    chunks: [Chunk; 2],
    transactions: [Option<spi_transaction_t>; 2],
}

// SAFETY: the transactions hold raw pointers, to the chunks beside them in this static and to
// nothing else, and are used by one `Wire` at a time: the lock lets one exist.
unsafe impl Send for Slots {}

static SLOTS: Mutex<Slots> = Mutex::new(Slots {
    chunks: [Chunk([0; CHUNK]), Chunk([0; CHUNK])],
    transactions: [None, None],
});

/// Set once a `Wire` was dropped with a chunk still queued: the driver may yet read the slots,
/// so no wire is made again.
static GAVE_UP: AtomicBool = AtomicBool::new(false);

/// Whether a wire may be made: not after a drop gave up on a queued chunk.
pub fn usable() -> bool {
    !GAVE_UP.load(Ordering::Acquire)
}

/// The queue of a device of the bus. Chunks go out one after the other; at most two are queued,
/// each from a chunk buffer of its own, so one is packed while the other goes.
pub struct Wire {
    slots: MutexGuard<'static, Slots>,
    handle: spi_device_handle_t,
    /// How many chunks were queued, and how many came back, in all. They come back in order, and
    /// chunk `n` is buffer `n % 2`.
    queued: usize,
    returned: usize,
}

impl Wire {
    /// A wire on `handle`, the queued device of the bus (`Bus::queued_device`). Nothing else may
    /// use that device until the wire is dropped. `None` once a wire has given up on a chunk.
    pub fn new(handle: spi_device_handle_t) -> Option<Self> {
        let slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        if !usable() {
            return None;
        }
        let mut back = std::ptr::null_mut();
        // SAFETY: `back` is a pointer the driver sets; the handle is as in `send`. This takes back
        // results of transactions an earlier wire left queued, which are no one's now; the lock is
        // held, so no other wire queues meanwhile.
        while esp!(unsafe { spi_device_get_trans_result(handle, &mut back, NON_BLOCK) }).is_ok() {}
        Some(Wire {
            slots,
            handle,
            queued: 0,
            returned: 0,
        })
    }

    /// Whether a chunk buffer is free to pack.
    pub fn has_room(&self) -> bool {
        self.queued - self.returned < 2
    }

    /// Whether every chunk queued has gone.
    pub fn is_idle(&self) -> bool {
        self.queued == self.returned
    }

    /// Packs a chunk with `fill`, which returns how many bytes it filled, and queues them for the
    /// DMA at once. Nothing is queued for 0. Call it only when `has_room`.
    pub fn send(&mut self, fill: impl FnOnce(&mut [u8]) -> usize) -> Result<(), SpiError> {
        assert!(self.has_room(), "both chunks are queued");
        let at = self.queued % 2;
        let len = fill(&mut self.slots.chunks[at].0);
        if len == 0 {
            return Ok(());
        }
        let tx_buffer = self.slots.chunks[at].0.as_ptr().cast();
        let slot = self.slots.transactions[at].insert(spi_transaction_t {
            length: len * 8,
            __bindgen_anon_1: spi_transaction_t__bindgen_ty_1 { tx_buffer },
            ..Default::default()
        });
        // SAFETY: the transaction and its chunk are in a static, where they stay; this wire holds
        // the lock, and touches neither until the driver hands the transaction back (`take`),
        // or `drop` has waited for it. The handle is valid for as long as its device.
        esp!(unsafe { spi_device_queue_trans(self.handle, slot, NON_BLOCK) })
            .map_err(SpiError::other)?;
        self.queued += 1;
        Ok(())
    }

    /// Takes back the chunk that went, if one has, without waiting.
    pub fn poll(&mut self) -> Result<(), SpiError> {
        while !self.is_idle() && self.take(NON_BLOCK)? {}
        Ok(())
    }

    /// Waits for the oldest chunk queued to go.
    pub fn wait(&mut self) -> Result<(), SpiError> {
        if !self.is_idle() {
            self.take(BLOCK)?;
        }
        Ok(())
    }

    fn take(&mut self, ticks: TickType_t) -> Result<bool, SpiError> {
        let mut back = std::ptr::null_mut();
        // SAFETY: `back` is a pointer the driver sets; the handle is as in `send`.
        let got = esp!(unsafe { spi_device_get_trans_result(self.handle, &mut back, ticks) });
        match got {
            Ok(()) => {}
            Err(e) if e.code() == ESP_ERR_TIMEOUT => return Ok(false),
            Err(e) => return Err(SpiError::other(e)),
        }
        let expected = self.slots.transactions[self.returned % 2].as_mut();
        if expected.is_none_or(|t| !std::ptr::eq(t, back)) {
            return Err(SpiError::other(EspError::from_infallible::<
                { ESP_ERR_INVALID_STATE },
            >()));
        }
        self.returned += 1;
        Ok(true)
    }
}

impl Drop for Wire {
    /// A transfer still queued reads its chunk, and the lock is about to let go of both.
    fn drop(&mut self) {
        let ticks = TickType::new_millis(GIVE_UP_MS).ticks();
        while !self.is_idle() && matches!(self.take(ticks), Ok(true)) {}
        if !self.is_idle() && !GAVE_UP.swap(true, Ordering::AcqRel) {
            log::warn!(
                target: "panel",
                "wire: a queued chunk did not come back; streaming is off from now on"
            );
        }
    }
}

//! The update boot: the restart that takes a locale pack and nothing else.
//!
//! The rules (what makes a boot an update boot, when it gives up) are in `link::update_boot`, and
//! the write is `link::PackTarget`. This is the wiring: no mapping of `locale`, no dashboard, no
//! I/O thread and no INIT clear; the update icon alone in a small padded box, with one GC16;
//! the link, reporting `built-in(updating)`; and a loop that restarts when the rules say so.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::sys::EspError;
use link::update_boot::{Decision, Seen, Why, decide};
use link::{Facts, PackTarget, Parts, Pulled};
use protocol::{SlotState, Verdict};
use render::{Controller, E1003, Waveform};

use crate::device::Device;
use crate::locale::Locale;
use crate::{board, fonts, heap, io, net, ota, rtc, settings};

/// The drawing thread draws once and holds the board; it needs no more than the board's setup.
const DRAW_STACK: usize = 48 * 1024;
/// How often the main task looks at what the link did.
const POLL: Duration = Duration::from_millis(250);

/// A pull is in progress.
static PULLING: AtomicBool = AtomicBool::new(false);
/// How the last pull ended: nothing yet, failed or written.
static ENDED: AtomicU8 = AtomicU8::new(NOT_YET);
const NOT_YET: u8 = 0;
const FAILED: u8 = 1;
const WRITTEN: u8 = 2;

/// The link could not even get ready to take a pack: the boot is over.
pub fn failed() {
    ENDED.store(FAILED, Ordering::Release);
}

/// Runs the update boot. Returns only on an error before the link runs; ending the boot is a
/// restart.
pub fn run() -> anyhow::Result<()> {
    log::info!("update boot: no dashboard, taking a locale pack");
    fonts::set_updating();
    ota::log_running();
    let (rails, panel, i2c, modem) = board::split(Peripherals::take()?)?;
    // Held, not used: dropping them would release the buses.
    let _i2c = i2c;
    // The link thread posts to the UI's mailbox whatever the boot; nothing reads it here.
    let (io, _worker) = io::pair();
    let handle = io.handle();
    let (up, rails_up) = sync_channel(1);
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core1),
        ..Default::default()
    }
    .set()?;
    let drawing = std::thread::Builder::new()
        .stack_size(DRAW_STACK)
        .spawn(move || {
            match show_icon(&io, panel, &rails_up) {
                // The board stays powered for the life of the boot.
                Ok(board) => {
                    log::info!(
                        "update icon drawn; drawing stack: {} bytes never used",
                        heap::stack_left()
                    );
                    let _board = board;
                    crate::idle()
                }
                Err(e) => log::error!("update icon: {e:?}"),
            }
            crate::idle()
        });
    ThreadSpawnConfiguration::default().set()?;
    drawing?;
    rails.cycle()?;
    let _ = up.send(());
    let began = Instant::now();
    let stored = settings::load()?;
    match (stored.wifi, stored.addon) {
        (Some(wifi), Some(addon)) => net::start(modem, wifi, addon, handle, net::Mode::Update)?,
        _ => {
            log::error!("update boot without the settings to reach the add-on; restarting");
            crate::net::restart()
        }
    }
    loop {
        let ended = match ENDED.load(Ordering::Acquire) {
            WRITTEN => Some(true),
            FAILED => Some(false),
            _ => None,
        };
        let seen = Seen {
            waited: began.elapsed(),
            pulling: PULLING.load(Ordering::Acquire),
            ended,
        };
        match decide(seen) {
            Decision::Wait => FreeRtos::delay_ms(POLL.as_millis() as u32),
            Decision::Restart(why) => {
                match why {
                    Why::Written => log::info!("update boot over: the pack is written; restarting"),
                    Why::Failed => {
                        log::warn!("update boot over: the transfer did not finish; restarting")
                    }
                    Why::NoOffer => {
                        let barren = rtc::barren(rtc::reset()).saturating_add(1);
                        rtc::set_barren(barren);
                        log::warn!(
                            "update boot over: no offer in time (the {barren} in a row); restarting"
                        )
                    }
                }
                crate::net::restart()
            }
        }
    }
}

/// Builds the panel and draws the update icon in its box: one GC16 over the box, and nothing
/// else touched, so the panel keeps its last image around it. The temperature declared is the
/// fallback: no sensor is read in this boot.
fn show_icon(
    io: &io::Io,
    panel: board::PanelParts,
    rails_up: &Receiver<()>,
) -> anyhow::Result<board::Board> {
    // The panel's pins are driven only once its rail is up.
    rails_up.recv()?;
    let mut board = panel.build()?;
    crate::init_panel(&mut board);
    let mark = ui::icons::update_mark();
    let words = E1003.pack(mark.area.w, &mark.levels);
    let began = Instant::now();
    let mut device = Device::new(&mut board, io, crate::FALLBACK_C);
    device.load_run(mark.area, mark.area, &words)?;
    device.show(mark.area, Waveform::Gc16)?;
    device.wait()?;
    log::info!(
        "update icon: {}x{} at ({}, {}) in {} ms",
        mark.area.w,
        mark.area.h,
        mark.area.x,
        mark.area.y,
        began.elapsed().as_millis()
    );
    Ok(board)
}

/// What the link takes offers with in an update boot: a pack, into the `locale` partition.
pub struct Updates {
    target: PackTarget<Locale>,
}

impl Updates {
    pub fn new() -> Result<Updates, EspError> {
        Ok(Updates {
            target: PackTarget::new(Locale::open()?),
        })
    }
}

impl link::Updates for Updates {
    type Target = PackTarget<Locale>;

    fn facts(&mut self) -> Facts {
        // As in a normal boot: a slot that cannot be read counts as pending.
        let pending = ota::running().map_or(true, |r| r.state() == SlotState::Pending);
        // The boot has no battery reading: the update was offered, and accepted, in a normal boot.
        Facts {
            pending,
            plugged_in: true,
            page_open: false,
        }
    }

    /// Nothing shows a download: the boot's one icon is already up.
    fn parts(&mut self) -> Parts<'_, PackTarget<Locale>> {
        PULLING.store(true, Ordering::Release);
        // An offer came: this boot is not one of a run that got none.
        rtc::set_barren(0);
        Parts {
            target: &mut self.target,
            tray: None,
        }
    }

    /// However a pull ended. A pack that is not written ends the boot; one that is waits for
    /// `written`, which comes after its `Outcome` has left.
    fn ended(&mut self, pulled: &Pulled) {
        log::info!(
            "link stack: {} bytes never used, to the end of a pull",
            heap::stack_left()
        );
        if let Some(p) = self.target.phases() {
            log::info!(
                "locale pack {}: erase {} ms ({} blocks, {} sectors, the longest {} ms), download {} ms, verify {} ms",
                if p.written { "written" } else { "not written" },
                p.erase.as_millis(),
                p.blocks,
                p.sectors,
                p.longest_erase.as_millis(),
                p.download.as_millis(),
                p.verify.as_millis()
            );
        }
        // The verdict is set before the pull stops counting, so the give-up cannot fire between
        // the two. A write keeps the pull going until `written`.
        match pulled {
            Pulled::Ended(Verdict::Written) => {}
            Pulled::NotYet => PULLING.store(false, Ordering::Release),
            _ => {
                ENDED.store(FAILED, Ordering::Release);
                PULLING.store(false, Ordering::Release);
            }
        }
    }

    /// The `Outcome` has been flushed, or the flush failed and the add-on sees the link close.
    fn written(&mut self) {
        ENDED.store(WRITTEN, Ordering::Release);
        PULLING.store(false, Ordering::Release);
    }

    /// A `PackTarget` never asks for one.
    fn restart(&mut self) {}
}

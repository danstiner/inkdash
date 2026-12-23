//! The empty-battery screen's low-power state: once the screen is on the panel, the radio and the
//! panel controller are off, and only the I/O thread's charger check runs. The e-paper keeps its
//! image without power. Each step is logged at info.

use std::time::{Duration, Instant};

use render::Runner;

use crate::device::Device;
use crate::net;

/// How long to wait for the Wi-Fi thread to leave the network and stop the radio.
const RADIO_OFF_WITHIN: Duration = Duration::from_secs(5);

/// Goes to the low-power state: the radio off, then the controller, the reverse of the order
/// they come back in. Call it once the screen's whole-screen refresh has finished on the panel
/// (`Runner::settled`). A step that fails is logged and the next still runs, as the battery is
/// empty and the screen is already up.
pub fn enter(runner: &mut Runner<ui::App, Device>) {
    log::info!("battery empty: wifi off");
    radio_off();
    log::info!("battery empty: controller off");
    if let Err(e) = runner.controller().power_down() {
        log::error!("battery empty: controller off: {e:?}");
    }
}

/// Comes back from the low-power state as far as the draw: the controller is powered and
/// initialised, then the radio is asked to start, which the link follows. The caller draws the
/// view that was showing next.
pub fn leave(runner: &mut Runner<ui::App, Device>) {
    // The latest temperature goes to the controller as it starts.
    runner.controller().refresh_temperature();
    match runner.controller().power_up() {
        Ok(took) => log::info!("battery empty: controller on, {} ms", took.as_millis()),
        Err(e) => log::error!("battery empty: controller on: {e:?}"),
    }
    log::info!("battery empty: wifi up");
    net::want_radio(true);
}

/// Asks the radio to stop and waits, a few seconds at most, until it has. A join under way
/// cannot be cut short, so that is no surprise at boot into the empty screen: the wait ends
/// with a line at debug, and the radio goes off as the join returns.
fn radio_off() {
    net::want_radio(false);
    let began = Instant::now();
    while !net::radio_is_off() {
        if began.elapsed() >= RADIO_OFF_WITHIN {
            if net::radio_is_joining() {
                log::debug!("battery empty: a join is under way; the radio goes off when it ends");
            } else {
                log::warn!("battery empty: the radio is not off after {RADIO_OFF_WITHIN:?}");
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    log::debug!(
        "battery empty: radio off after {} ms",
        began.elapsed().as_millis()
    );
}

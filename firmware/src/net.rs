//! Wi-Fi, and the thread that holds the link to the add-on over it.
//!
//! Both threads run on core 0 with the radio's tasks, never on the UI thread's core.
//! Credentials reach ESP-IDF only through `up`, in RAM — nothing in flash. ESP-IDF's
//! `wifi` and `esp_netif_handlers` tags would log the network's name and address, so
//! `quiet_idf` lifts them to WARN before anything starts.

use std::cell::Cell;
use std::io;
use std::net::ToSocketAddrs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::log::EspIdfLogFilter;
use esp_idf_svc::sys::{ESP_ERR_INVALID_ARG, EspError};
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi};
use link::report::{Facts, report};
use link::{Change, Link, Settings, Status, Timing, Wifi};
use log::LevelFilter;
use ui::dashboard::Heard;

use crate::io::Waker;
use crate::live::STATE_BYTES;
use crate::{clock, fonts, heap, ota};

// Stacks are the measured high-water mark times 1.5, rounded up to 8 KB: the net thread used
// 2,880 bytes, the link thread 7,540 (a handshake and a state frame).
const NET_STACK: usize = 8 * 1024;
const LINK_STACK: usize = 16 * 1024;

/// ESP-IDF tags that name the network or its addresses at INFO.
const QUIET: [&str; 4] = ["wifi", "wifi_init", "esp_netif_handlers", "phy_init"];

/// Lifts the tags in `QUIET` to WARN.
pub fn quiet_idf() {
    // The filter keeps the tag strings it gave ESP-IDF for good.
    static TAGS: EspIdfLogFilter = EspIdfLogFilter::new();
    for tag in QUIET {
        if let Err(e) = TAGS.set_target_level(tag, LevelFilter::Warn) {
            log::warn!("wifi: log level of {tag}: {e}");
        }
    }
}

/// A joined station.
pub struct Net {
    wifi: BlockingWifi<EspWifi<'static>>,
}

/// Starts the radio as a station and joins, as often as it takes. Blocks, so not on the UI
/// thread, and on core 0 so the radio's interrupt lands there.
pub fn up(modem: Modem<'static>, wifi: &Wifi) -> Result<Net, EspError> {
    let t = Instant::now();
    let invalid = || EspError::from_infallible::<ESP_ERR_INVALID_ARG>();
    let sysloop = EspSystemEventLoop::take()?;
    // No NVS partition: ESP-IDF stores nothing of the network.
    let driver = EspWifi::new(modem, sysloop.clone(), None)?;
    let mut wifi_driver = BlockingWifi::wrap(driver, sysloop)?;
    wifi_driver.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: wifi.name.expose().try_into().map_err(|_| invalid())?,
        password: wifi.password.expose().try_into().map_err(|_| invalid())?,
        // The least accepted: WPA2 and anything above it, WPA3 included.
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;
    wifi_driver.start()?;
    let mut net = Net { wifi: wifi_driver };
    net.join(t);
    Ok(net)
}

/// Leaves the network and stops the radio.
pub fn down(mut net: Net) {
    if let Err(e) = net.wifi.disconnect() {
        log::warn!("wifi: leaving: {e}");
    }
    if let Err(e) = net.wifi.stop() {
        log::warn!("wifi: stopping: {e}");
    }
    log::info!("wifi: down");
}

impl Net {
    /// The station's MAC address.
    fn mac(&self) -> Result<[u8; 6], EspError> {
        self.wifi.wifi().sta_netif().get_mac()
    }

    /// Joins and gets an address, retrying on the link's schedule. `since` starts the clock.
    fn join(&mut self, since: Instant) {
        let mut failures = 0;
        loop {
            match self.try_join(since) {
                Ok((joined, addressed)) => {
                    log::info!(
                        "wifi: up: joined in {} ms, address {} ms later",
                        joined.as_millis(),
                        addressed.as_millis()
                    );
                    return;
                }
                Err(e) => {
                    failures += 1;
                    crate::ota::attempt_failed();
                    let wait = link::backoff(failures);
                    log::warn!("wifi: join failed: {e}; again in {} s", wait.as_secs());
                    // A failed connect may leave the driver half-way; the retry starts clean.
                    let _ = self.wifi.disconnect();
                    std::thread::sleep(wait);
                }
            }
        }
    }

    /// One attempt: how long since `since` the join took, and the address after it.
    fn try_join(&mut self, since: Instant) -> Result<(Duration, Duration), EspError> {
        self.wifi.connect()?;
        let joined = since.elapsed();
        self.wifi.wait_netif_up()?;
        Ok((joined, since.elapsed() - joined))
    }

    /// Blocks until the station has lost the network.
    fn wait_for_drop(&self) -> Result<(), EspError> {
        self.wifi.wifi_wait_while(|| self.wifi.is_connected(), None)
    }
}

/// What the link thread is told when the network comes up.
pub struct Ready {
    /// `inkdash-` and the last three bytes of the station's MAC address, in hex.
    pub device: String,
}

/// Starts the two threads: Wi-Fi, then the link over it. Neither is the UI thread.
pub fn start(
    modem: Modem<'static>,
    wifi: Wifi,
    mut addon: Settings,
    waker: Waker,
) -> anyhow::Result<()> {
    let up_now = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = channel();
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core0),
        ..Default::default()
    }
    .set()?;
    let net_up = up_now.clone();
    let net = std::thread::Builder::new()
        .name("net".into())
        .stack_size(NET_STACK)
        .spawn(move || serve(modem, &wifi, &net_up, &ready_tx));
    let link = std::thread::Builder::new()
        .name("link".into())
        .stack_size(LINK_STACK)
        .spawn(move || {
            let Ok(Ready { device }) = ready_rx.recv() else {
                return;
            };
            addon.device = device;
            hold(&addon, &up_now, &waker)
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default().set()?;
    net?;
    link?;
    Ok(())
}

/// The Wi-Fi thread: joins, tells the link thread, and rejoins after every drop.
fn serve(modem: Modem<'static>, wifi: &Wifi, up_now: &AtomicBool, ready: &Sender<Ready>) {
    let mut net = match up(modem, wifi) {
        Ok(net) => net,
        Err(e) => {
            log::error!("wifi: {e}");
            return;
        }
    };
    heap::log("wifi up");
    log::info!(
        "net: stack high-water mark {} of {NET_STACK} bytes used",
        NET_STACK - stack_left()
    );
    match net.mac() {
        Ok(m) => {
            let device = format!("inkdash-{:02x}{:02x}{:02x}", m[3], m[4], m[5]);
            let _ = ready.send(Ready { device });
        }
        Err(e) => log::error!("wifi: MAC address: {e}"),
    }
    up_now.store(true, Ordering::Release);
    loop {
        if let Err(e) = net.wait_for_drop() {
            log::error!("wifi: {e}");
            break;
        }
        up_now.store(false, Ordering::Release);
        log::warn!("wifi: dropped");
        net.join(Instant::now());
        up_now.store(true, Ordering::Release);
    }
    down(net);
}

/// The link thread: runs `link::run` against the settings' address, logs what changes and
/// drops it. A connect while the network is down fails at once and the link's own schedule
/// goes on.
fn hold(settings: &Settings, up_now: &AtomicBool, waker: &Waker) -> ! {
    if settings.pin.is_some() {
        log::info!("link: pinned, but this firmware has no TLS; not connecting");
    }
    let timing = Timing::default();
    let started = Instant::now();
    let connected = Cell::new(None::<Instant>);
    let first_state = Cell::new(false);
    let connect = |s: &Settings| -> io::Result<_> {
        if !up_now.load(Ordering::Acquire) {
            crate::ota::attempt_failed();
            return Err(io::ErrorKind::NotConnected.into());
        }
        match link::plain(s, &timing) {
            Ok(stream) => {
                crate::ota::connected();
                if connected.get().is_none() {
                    let at = Instant::now();
                    connected.set(Some(at));
                    log::info!(
                        "link: connected in {} ms",
                        at.duration_since(started).as_millis()
                    );
                } else {
                    log::info!("link: connected again");
                }
                Ok(stream)
            }
            Err(e) => {
                crate::ota::attempt_failed();
                if (s.host.as_str(), s.port).to_socket_addrs().is_err() {
                    log::warn!("link: lookup failed");
                } else {
                    log::warn!("link: connect failed: {:?}", e.kind());
                }
                Err(e)
            }
        }
    };
    let sink = |change: Change, link: &Link| {
        match change {
            // A frame came in, and the changes it made have been told: the time is fresh.
            Change::Heard => {
                crate::ota::contact();
                if let Some(now) = link.utc(Instant::now()) {
                    clock::set(now);
                }
                post(waker, link);
                return;
            }
            Change::Status(_) => post(waker, link),
            Change::State => {}
        }
        log::info!("state: {change:?}");
        // A state, or a frame the add-on's version does not match, is the add-on speaking.
        if matches!(
            change,
            Change::State | Change::Status(Status::Online | Status::UpdateNeeded)
        ) {
            crate::ota::contact();
        }
        if change == Change::State && !first_state.get() {
            first_state.set(true);
            if let Some(at) = connected.get() {
                log::info!(
                    "link: first state {} ms after connecting",
                    at.elapsed().as_millis()
                );
            }
            heap::log("linked");
            log::info!(
                "link: stack high-water mark {} of {LINK_STACK} bytes used",
                LINK_STACK - stack_left()
            );
        }
    };
    link::run(
        settings,
        &timing,
        connect,
        running,
        sink,
        Link::new(STATE_BYTES),
    )
}

/// How long the report waits for the fonts to be settled, which the UI thread does at start-up.
const FONTS_WAIT: Duration = Duration::from_secs(5);

/// What the device runs, for the add-on. Made on each attempt to connect, never per frame.
/// `None` says why in the log; the link then connects without a report.
fn running() -> Option<protocol::Report> {
    // The watcher holds the one `EspOta` for a moment now and then.
    let mut tries = 0;
    let slot = loop {
        match ota::running() {
            Ok(slot) => break slot,
            Err(e) if tries == 9 => {
                log::warn!("link: no report, the running slot: {e:?}");
                return None;
            }
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    let (slot_label, state, elf_sha256) = slot;
    let seen = fonts::seen(FONTS_WAIT);
    if seen.is_none() {
        log::warn!("link: the fonts were not settled; reporting none found");
    }
    let facts = Facts {
        slot_label: &slot_label,
        state,
        elf_sha256: &elf_sha256,
        fonts_wanted: fonts::WANTED,
        fonts_found: seen.and_then(|s| s.found),
        fonts_in_use: seen.is_some_and(|s| s.in_use),
        fonts_staged: None,
    };
    report(&facts)
        .inspect_err(|e| log::warn!("link: no report, {e}"))
        .ok()
}

/// Gives the UI the last state and how the add-on stands.
fn post(waker: &Waker, link: &Link) {
    waker.post(|update| {
        update.bytes.clear();
        update.bytes.extend_from_slice(link.state_bytes());
        update.heard = match link.status() {
            Status::NeverHeard => Heard::Never,
            Status::Online => Heard::Online,
            Status::Lost => Heard::Lost,
            Status::UpdateNeeded => Heard::UpdateNeeded,
        };
        update.last_heard = link.context().map(|c| c.now);
    });
}

/// Free bytes of this task's stack at its fullest so far.
fn stack_left() -> usize {
    // SAFETY: a null handle asks for the calling task.
    unsafe { esp_idf_svc::sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) as usize }
}

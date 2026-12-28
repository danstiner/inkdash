//! Wi-Fi, and the thread that holds the link to the add-on over it.
//!
//! Both threads run on core 0 with the radio's tasks, never on the UI thread's core.
//! Credentials reach ESP-IDF only through `up`, in RAM — nothing in flash.
//! ESP-IDF's INFO lines can name the network and its addresses, so `quiet_idf` holds every
//! ESP-IDF tag at WARN before anything starts.

use std::cell::{Cell, RefCell};
use std::io;
use std::net::ToSocketAddrs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::log::EspIdfLogFilter;
use esp_idf_svc::sys::{ESP_ERR_INVALID_ARG, EspError};
use esp_idf_svc::wifi::{
    AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi, WifiEvent,
};
use link::report::{Facts, report};
use link::{
    Change, Ended, Link, NOTE_EVERY, Note, Radio, RequestSlot, Running, Settings, Status, Streak,
    Timing, UiAction, Wifi, Woke,
};
use log::LevelFilter;
use protocol::RequestKind;

use crate::io::Handle;
use crate::live::STATE_BYTES;
use crate::polled_tcp_stream::{self, PolledTcpStream};
use crate::{clock, fonts, heap, kept_log, ota, update_boot};

// Stacks are the measured high-water mark times 1.5, rounded up to 8 KB: the net thread used
// 2,880 bytes, the link thread 7,540 (a handshake and a state frame).
const NET_STACK: usize = 8 * 1024;
const LINK_STACK: usize = 16 * 1024;

/// Holds every ESP-IDF log tag at WARN, so no INFO line of theirs, whatever its tag, can reach
/// the log with the network's name or an address in it.
///
/// A deny-by-default setting: a tag that ESP-IDF adds later is quiet too. Our own lines are
/// unaffected because `main` installs our own logger (`logger.rs`), which has no ESP-IDF per-tag
/// filter: with `EspLogger`'s, a Rust target such as `wifi` would be looked up in the same table
/// and fall to WARN with the rest.
pub fn quiet_idf() {
    // The filter keeps the tag string it gave ESP-IDF for good.
    static TAGS: EspIdfLogFilter = EspIdfLogFilter::new();
    if let Err(e) = TAGS.set_target_level("*", LevelFilter::Warn) {
        log::warn!("wifi log level of ESP-IDF: {e}");
    }
}

/// Whether the radio is wanted on, and what the Wi-Fi thread is doing about it. The
/// empty-battery screen turns it off; the Wi-Fi thread then stops the radio, and resumes when
/// this is set again.
///
/// The link thread's connect waits here until Wi-Fi is joined, and counts no attempt while it
/// waits. At boot too: the first join is the Wi-Fi thread's, which counts its own failed joins,
/// starts and sessions (`ota::attempt_failed`), so the out-of-reach clock still runs. While the
/// radio is off the clock is held (`ota::not_trying`), so a connect under way when it went off
/// counts nothing.
static RADIO: Radio = Radio::new();

/// Set once the device is restarting; see [`restart`].
static RESTARTING: AtomicBool = AtomicBool::new(false);

/// Restarts the device. Every software restart goes through here (clippy holds the others to
/// it): ESP-IDF's shutdown handlers stop Wi-Fi, and the Wi-Fi and link threads, told first,
/// treat that as no drop, failure or retry.
pub fn restart() -> ! {
    RESTARTING.store(true, Ordering::SeqCst);
    #[expect(clippy::disallowed_methods, reason = "the one place that restarts")]
    esp_idf_svc::hal::reset::restart()
}

/// Waits for the restart to land if one has begun; otherwise returns at once. The radio is
/// marked as not joined first, so the link waits rather than trying to connect again.
fn wait_if_restarting() {
    if RESTARTING.load(Ordering::SeqCst) {
        RADIO.set_joined(false);
        log::debug!("stopping for the restart");
        loop {
            std::thread::park();
        }
    }
}

/// Asks for the radio and the link to go off (`false`) or come back (`true`). It returns at
/// once; the Wi-Fi thread acts as soon as it runs, or in the time a join takes.
pub fn want_radio(wanted: bool) {
    RADIO.set(wanted);
}

/// Whether the radio is off, which is when the empty-battery screen has asked for it and the
/// Wi-Fi thread has stopped the driver. An open link session ends when Wi-Fi goes down, on its
/// own I/O error.
pub fn radio_is_off() -> bool {
    RADIO.is_off()
}

/// A joined station.
pub struct Net {
    wifi: BlockingWifi<EspWifi<'static>>,
    /// The system event loop the driver runs on, for `wait_for_drop`.
    sysloop: EspSystemEventLoop,
    /// Declared last, so it is dropped after the driver.
    _running: Running<'static>,
}

/// Starts the radio as a station and joins, as often as it takes, or until the radio is not
/// wanted: then it stops the radio again and returns `None`. Blocks, so not on the UI thread,
/// and on core 0 so the radio's interrupt lands there.
pub fn up(
    modem: Modem<'static>,
    wifi: &Wifi,
    sysloop: &mut Option<EspSystemEventLoop>,
    running: Running<'static>,
) -> Result<Option<Net>, EspError> {
    // Asked off between the end of the wait and here: no driver is made.
    if !RADIO.wanted() {
        return Ok(None);
    }
    let t = Instant::now();
    let invalid = || EspError::from_infallible::<ESP_ERR_INVALID_ARG>();
    let sysloop = match sysloop {
        Some(sysloop) => sysloop.clone(),
        None => sysloop.insert(EspSystemEventLoop::take()?).clone(),
    };
    // No NVS partition: ESP-IDF stores nothing of the network.
    let driver = EspWifi::new(modem, sysloop.clone(), None)?;
    let mut wifi_driver = BlockingWifi::wrap(driver, sysloop.clone())?;
    wifi_driver.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: wifi.name.expose().try_into().map_err(|_| invalid())?,
        password: wifi.password.expose().try_into().map_err(|_| invalid())?,
        // The least accepted: WPA2 and anything above it, WPA3 included.
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;
    wifi_driver.start()?;
    let mut net = Net {
        wifi: wifi_driver,
        sysloop,
        _running: running,
    };
    if net.join(t) {
        Ok(Some(net))
    } else {
        down(net);
        Ok(None)
    }
}

/// Leaves the network and stops the radio.
pub fn down(mut net: Net) {
    if let Err(e) = net.wifi.disconnect() {
        wait_if_restarting();
        log::warn!("wifi leaving: {e}");
    }
    if let Err(e) = net.wifi.stop() {
        wait_if_restarting();
        log::warn!("wifi stopping: {e}");
    }
    log::info!("wifi down");
}

impl Net {
    /// The station's MAC address.
    fn mac(&self) -> Result<[u8; 6], EspError> {
        self.wifi.wifi().sta_netif().get_mac()
    }

    /// Joins and gets an address, retrying on the link's schedule, and says whether it did. Gives
    /// up once the radio is not wanted. `since` starts the clock.
    fn join(&mut self, since: Instant) -> bool {
        let mut failures = 0;
        let mut failing = Streak::new(NOTE_EVERY);
        while RADIO.wanted() {
            match self.try_join(since) {
                Ok((joined, addressed)) => {
                    if let Some(n) = failing.recovered() {
                        log::info!("wifi up after {n} failed joins");
                    }
                    // The device's own address and signal; never the network's name.
                    let ip = self
                        .wifi
                        .wifi()
                        .sta_netif()
                        .get_ip_info()
                        .map_or_else(|_| "unknown".into(), |i| i.ip.to_string());
                    let rssi = self
                        .wifi
                        .wifi()
                        .get_rssi()
                        .map_or_else(|_| "unknown".into(), |r| format!("{r} dBm"));
                    log::info!(
                        "wifi up: joined in {} ms, address {} ms later, ip {ip}, rssi {rssi}",
                        joined.as_millis(),
                        addressed.as_millis()
                    );
                    return true;
                }
                Err(e) => {
                    wait_if_restarting();
                    failures += 1;
                    crate::ota::attempt_failed();
                    let wait = link::backoff(failures);
                    match failing.failed(Instant::now()) {
                        Some(Note::First) => {
                            log::warn!("wifi join failed: {e}; again in {} ms", wait.as_millis());
                        }
                        Some(still) => log::warn!("wifi still failing to join, {still}: {e}"),
                        None => {}
                    }
                    // A failed connect may leave the driver half-way; the retry starts clean.
                    let _ = self.wifi.disconnect();
                    if !RADIO.sleep_while_wanted(wait) {
                        break;
                    }
                }
            }
        }
        false
    }

    /// One attempt: how long since `since` the join took, and the address after it.
    fn try_join(&mut self, since: Instant) -> Result<(Duration, Duration), EspError> {
        self.wifi.connect()?;
        let joined = since.elapsed();
        self.wifi.wait_netif_up()?;
        Ok((joined, since.elapsed() - joined))
    }

    /// Blocks until the station has lost the network, or until the radio is not wanted. It
    /// sleeps with no timeout: a Wi-Fi event or a request wakes it.
    fn wait_for_drop(&self) -> Result<Dropped, EspError> {
        // Subscribed before the first look, so a drop in between is not missed.
        let _events = self.sysloop.subscribe::<WifiEvent, _>(|_| RADIO.nudge())?;
        let failed = Cell::new(None);
        let woke = RADIO.wait_while_up(|| match self.wifi.is_connected() {
            Ok(connected) => connected,
            Err(e) => {
                failed.set(Some(e));
                false
            }
        });
        match (woke, failed.take()) {
            (Woke::Off, _) => Ok(Dropped::Radio),
            (Woke::Dropped, Some(e)) => Err(e),
            (Woke::Dropped, None) => Ok(Dropped::Network),
        }
    }
}

/// Why the wait for the network ended.
enum Dropped {
    Network,
    /// The empty-battery screen asked for the radio to go off.
    Radio,
}

/// What the link takes offers for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A normal boot: an app goes to the spare slot, a pack makes the device restart.
    Normal,
    /// An update boot: a pack goes into the `locale` partition.
    Update,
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
    handle: Handle,
    mode: Mode,
) -> anyhow::Result<()> {
    let (ready_tx, ready_rx) = channel();
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core0),
        ..Default::default()
    }
    .set()?;
    let net = std::thread::Builder::new()
        .name("net".into())
        .stack_size(NET_STACK)
        .spawn(move || serve(modem, &wifi, &ready_tx));
    let link = std::thread::Builder::new()
        .name("link".into())
        .stack_size(LINK_STACK)
        .spawn(move || {
            let Ok(Ready { device }) = ready_rx.recv() else {
                log::error!("link not started because Wi-Fi did not come up");
                return;
            };
            addon.device = device;
            match mode {
                Mode::Normal => {
                    let updates = ota::Updates::new(handle.clone());
                    hold(&addon, &handle, updates)
                }
                Mode::Update => match update_boot::Updates::new() {
                    Ok(updates) => hold(&addon, &handle, updates),
                    // The main task sees the boot has ended and restarts.
                    Err(e) => {
                        log::error!("opening the locale partition: {e:?}");
                        update_boot::failed();
                    }
                },
            }
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default().set()?;
    net?;
    link?;
    Ok(())
}

/// The Wi-Fi thread: joins, tells the link thread, and rejoins after every drop. Stops the
/// radio when not wanted and starts it again when it is; backs off after a failed start or
/// session. This thread never ends.
fn serve(modem: Modem<'static>, wifi: &Wifi, ready: &Sender<Ready>) {
    let mut modem = Some(modem);
    // The system event loop, from the first session that takes it. Kept for good: dropping its
    // last handle deletes its task, which `heap::log_event_task_stack` reads from the link thread.
    let mut sysloop = None;
    let mut told = false;
    // Starts and sessions that end in an error; reset once a session has stayed up.
    let mut failures = 0;
    let mut failing = Streak::new(NOTE_EVERY);
    loop {
        let running = RADIO.start_when_wanted(ota::not_trying);
        ota::trying();
        // SAFETY: this thread makes one session at a time, and the one before was dropped before
        // the next is made, on every path: `down` for a session, and for a start that fails the
        // `?` in `up`, whose `EspWifi` drop deinitialises the driver and drops its netifs before
        // this loop comes round. So only one driver uses the modem.
        let modem = modem.take().unwrap_or_else(|| unsafe { Modem::steal() });
        let mut net = match up(modem, wifi, &mut sysloop, running) {
            Ok(Some(net)) => net,
            Ok(None) => {
                // Turned off before or during the join, and the radio is stopped.
                continue;
            }
            Err(e) => {
                failed(&mut failures, &mut failing, "starting", &e);
                RADIO.sleep_while_wanted(link::backoff(failures));
                continue;
            }
        };
        heap::log("wifi up");
        log::debug!(
            "wifi stack high-water mark {} of {NET_STACK} bytes used",
            NET_STACK - heap::stack_left()
        );
        if !told {
            match net.mac() {
                Ok(m) => {
                    let device = format!("inkdash-{:02x}{:02x}{:02x}", m[3], m[4], m[5]);
                    let _ = ready.send(Ready { device });
                }
                Err(e) => log::error!("wifi MAC address: {e}; the link will not start"),
            }
            told = true;
        }
        RADIO.set_joined(true);
        // How the session ended: `None` for the radio going off, an error otherwise.
        let ended = loop {
            let dropped = net.wait_for_drop();
            wait_if_restarting();
            match dropped {
                Ok(Dropped::Network) => {}
                Ok(Dropped::Radio) => break None,
                Err(e) => break Some(e),
            }
            // The session has stayed up.
            failures = 0;
            if let Some(n) = failing.recovered() {
                log::info!("wifi stayed up after {n} failed starts or sessions");
            }
            RADIO.set_joined(false);
            log::warn!("wifi dropped");
            if !net.join(Instant::now()) {
                break None;
            }
            RADIO.set_joined(true);
        };
        RADIO.set_joined(false);
        down(net);
        match ended {
            None => {}
            Some(e) => {
                failed(&mut failures, &mut failing, "session", &e);
                RADIO.sleep_while_wanted(link::backoff(failures));
            }
        }
    }
}

/// Counts a start or session that failed, as a failed attempt for the out-of-reach clock, and
/// logs it, in full the first time and then summarised.
fn failed(failures: &mut u32, failing: &mut Streak, what: &str, e: &EspError) {
    wait_if_restarting();
    *failures += 1;
    ota::attempt_failed();
    match failing.failed(Instant::now()) {
        Some(Note::First) => {
            log::error!(
                "wifi {what}: {e}; again in {} ms",
                link::backoff(*failures).as_millis()
            );
        }
        Some(still) => log::error!("wifi still failing, {still}: {what}: {e}"),
        None => {}
    }
}

/// Set when the UI opens the calendar page, taken by the link thread to send one `Refresh`.
static REFRESH: AtomicBool = AtomicBool::new(false);

/// Asks the add-on to read the calendars now. With the link down the ask waits for the next
/// connection.
pub fn ask_refresh() {
    REFRESH.store(true, Ordering::Release);
    polled_tcp_stream::notify();
}

/// The UI's one request of the add-on, which the link writes.
static REQUEST_SLOT: RequestSlot = RequestSlot::new();

/// Makes a request of the add-on and wakes the link to write it. `false`, and nothing is made,
/// while another request is pending.
pub fn request(kind: RequestKind) -> bool {
    // Stamped first: the link may write the request before `request` returns.
    #[cfg(feature = "bench")]
    crate::bench_boot::tapped();
    let made = REQUEST_SLOT.request(kind, Instant::now());
    if made {
        polled_tcp_stream::notify();
    }
    made
}

/// The request, once it has ended: by its response, with its connection, or for want of time.
pub fn take_ended() -> Option<Ended> {
    REQUEST_SLOT.take_ended(Instant::now())
}

/// When the request times out, if it has not ended: the UI loop sleeps no longer.
pub fn request_expires_at() -> Option<Instant> {
    REQUEST_SLOT.expires_at()
}

/// The link thread: runs `link::run` against the settings' address, logs what changes and
/// drops it. A connect waits while the network is down or the radio is off.
fn hold(settings: &Settings, handle: &Handle, updates: impl link::Updates) -> ! {
    let timing = Timing::default();
    let started = Instant::now();
    let connected = Cell::new(None::<Instant>);
    let tcp_began = Cell::new(None::<Instant>);
    let first_state = Cell::new(false);
    // What the frame in hand needs from the UI.
    let pending = RefCell::new(UiAction::Nothing);
    let mut failing = Streak::new(NOTE_EVERY);
    let connect = |s: &Settings| -> io::Result<_> {
        RADIO.wait_until_joined();
        let began = Instant::now();
        // Polled, so a request or a refresh the UI asks for ends the session's read and leaves
        // at once. The read would otherwise sit out its whole timeout first.
        match link::plain(s, &timing).map(|tcp| PolledTcpStream::new(tcp, timing.read)) {
            Ok(stream) => {
                crate::ota::connected();
                if let Some(n) = failing.recovered() {
                    log::info!("link connected after {n} failed attempts");
                }
                tcp_began.set(Some(began));
                Ok(stream)
            }
            Err(e) => {
                wait_if_restarting();
                crate::ota::attempt_failed();
                // A pinned build cannot connect at all; the link crate says so, once.
                if e.kind() != io::ErrorKind::Unsupported {
                    match failing.failed(Instant::now()) {
                        Some(Note::First) => log_connect_failed(s, &e),
                        Some(still) => log::warn!("link still failing to connect, {still}"),
                        None => {}
                    }
                }
                Err(e)
            }
        }
    };
    let sink = |change: Change, link: &Link| {
        // A frame, a state, or a status of online or update needed is the add-on speaking. The mark
        // ends with the post or poll that follows, so the UI takes both together.
        let speaking = matches!(
            change,
            Change::Heard | Change::State | Change::Status(Status::Online | Status::UpdateNeeded)
        );
        // The contact is noted before the mark is cleared, so the watcher cannot set it again
        // in between.
        if speaking {
            crate::ota::contact();
        }
        if speaking && handle.clear_offline() {
            pending.borrow_mut().clear_offline();
        }
        // The add-on's time sets the clock. The frame needs a poll from the UI for it, and the
        // UI then works out its wait on the clock as it is.
        if change == Change::Time
            && let Some(beacon) = link.time_beacon()
        {
            clock::set(beacon);
        }
        match pending.borrow_mut().link_update(change) {
            UiAction::Nothing => {}
            UiAction::Poll => handle.wake(),
            UiAction::PostState => post(handle, link),
        }
        match change {
            Change::Connected => {
                let first = connected.get().is_none();
                let took = if first {
                    started.elapsed()
                } else {
                    tcp_began.get().map_or(Duration::ZERO, |t| t.elapsed())
                };
                connected.set(connected.get().or(Some(Instant::now())));
                #[cfg(feature = "bench")]
                crate::bench_boot::reported();
                log::info!("link {}", link::connected_line(first, took, link.addon()));
                return;
            }
            Change::Time | Change::Heard | Change::RequestEnded => return,
            Change::Status(_) | Change::State => {}
        }
        log::info!("link {change:?}");
        if change == Change::State && !first_state.get() {
            first_state.set(true);
            if let Some(at) = connected.get() {
                log::debug!(
                    "link first state {} ms after connecting",
                    at.elapsed().as_millis()
                );
            }
            heap::log("linked");
            heap::log_event_task_stack();
            log::debug!(
                "link stack high-water mark {} of {LINK_STACK} bytes used",
                LINK_STACK - heap::stack_left()
            );
        }
    };
    link::run(
        settings,
        &timing,
        connect,
        || running(handle),
        || ota::take_facts_changed().then(|| running(handle)).flatten(),
        updates,
        // Eager while nothing sleeps: a batch goes whenever lines wait. Once light sleep comes
        // the feed is to ride on the add-on's frames (`Mode::Riding`), so the log wakes nothing.
        link::Feed::new(kept_log::Source::default(), link::Mode::Eager),
        sink,
        Link::new(STATE_BYTES)
            .with_refresh(&REFRESH)
            .with_request_slot(&REQUEST_SLOT)
            .with_response_data({
                let handle = handle.clone();
                // A picture is inflated here, into the one buffer it is drawn from: no copy
                // of its message crosses to the UI.
                move |data, frame| match data {
                    protocol::ToDevice::Picture(picture) => ui::showcase_widget::fill(picture),
                    _ => handle.post_response_data(frame),
                }
            }),
    )
}

/// What the device runs, for the add-on. Made on each connection that opens, never per frame,
/// and from what is known at once: the running slot from the snapshot taken at boot, and the
/// fonts as far as they have settled (see `fonts::facts`), and the latest battery reading. A
/// plug or unplug sends a report (`PlugWatcher`); a change of the percent alone sends none and
/// goes with the next one. `None` only when the slot is unknown, which is logged as an error.
fn running(handle: &Handle) -> Option<protocol::Report> {
    let running = ota::running()
        .inspect_err(|e| log::error!("link: no report, {e}"))
        .ok()?;
    let (locale, using) = fonts::facts();
    let report = report(&Facts {
        running,
        locale,
        using,
        battery: handle.battery(),
    });
    log::debug!("report: {report}");
    Some(report)
}

/// Says why the link could not connect, without the host.
fn log_connect_failed(s: &Settings, e: &io::Error) {
    if (s.host.as_str(), s.port).to_socket_addrs().is_err() {
        log::warn!("link lookup failed");
    } else {
        log::warn!("link connect failed: {:?}", e.kind());
    }
}

/// Gives the UI the last state.
fn post(handle: &Handle, link: &Link) {
    handle.post(|update| {
        update.bytes.clear();
        update.bytes.extend_from_slice(link.state_bytes());
    });
}

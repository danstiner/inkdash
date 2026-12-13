//! The add-on's offers and chunks on `/live`, with the device's own `link::pull` as the peer
//! and an in-memory target.

use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use addon::offer::Updates;
use addon::release;
use addon::server::{Timing, serve, token_matches};
use addon::update::Offering;
use link::{Begin, Facts, Fault, Heard, Lost, Pace, Peer, Pulled, Target};
use protocol::{
    AppSlot, CHUNK, CURRENT, Context, FromDevice, Held, Hello, Id, Kind, Offer, Outcome, Read,
    Reason, Report, Secret, SlotState, TimeZone, ToDevice, Using, UtcMillis, Verdict, Want, Why,
    decode, encode,
};
use sha2::{Digest, Sha256};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Message, WebSocket, client, http};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const ELF: [u8; 16] = [7; 16];
/// Over two chunks, so there is a remainder.
const BODY: usize = 9_000;
const QUIET: Duration = Duration::from_millis(300);

fn app_image(body: usize) -> Vec<u8> {
    let mut out = vec![0u8; 24];
    out[0] = 0xE9;
    out[1] = 1;
    out[12] = 9;
    out[23] = 1;
    out.extend(0x3c02_0020_u32.to_le_bytes());
    out.extend(((356 + body) as u32).to_le_bytes());
    let mut first = vec![0u8; 356];
    first[..4].copy_from_slice(&0xABCD_5432_u32.to_le_bytes());
    first[16..26].copy_from_slice(b"0.1.0-test");
    first[48..55].copy_from_slice(b"inkdash");
    first[144..160].copy_from_slice(&ELF);
    out.extend(first);
    out.extend((0..body).map(|i| (i * 7 % 251) as u8));
    out.resize((out.len() + 1).next_multiple_of(16), 0);
    let digest = Sha256::digest(&out);
    out.extend_from_slice(&digest);
    out
}

fn pack_image(tag: &str, body: usize) -> Vec<u8> {
    let bytes: Vec<u8> = (0..body).map(|i| (i * 13 % 247) as u8).collect();
    let font = localepack::Font {
        name: "sans-400",
        bytes: &bytes,
    };
    localepack::pack(tag, "test", &[font], &[]).unwrap()
}

fn release_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("inkdash-update-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.bin"), app_image(BODY)).unwrap();
    std::fs::write(dir.join("locale-en.pack"), pack_image("en", BODY)).unwrap();
    dir
}

struct Rig {
    addr: std::net::SocketAddr,
    release: release::Release,
    /// The state the add-on serves; none until the test sends one.
    states: tokio::sync::watch::Sender<Option<std::sync::Arc<[u8]>>>,
}

/// A server offering the release under `updates`.
async fn rig(name: &str, updates: Updates) -> Rig {
    let dir = release_dir(name);
    let offering = Offering::new(release::read(&dir).unwrap(), "en".into(), updates);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (states, rx) = tokio::sync::watch::channel(None);
    tokio::spawn(serve(
        listener,
        |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token),
        rx,
        || Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        Timing {
            heartbeat_every: Duration::from_secs(60),
            quiet_limit: Duration::from_secs(60),
            upgrade_within: Duration::from_secs(5),
        },
        Some(offering),
    ));
    Rig {
        addr,
        release: release::read(&dir).unwrap(),
        states,
    }
}

impl Rig {
    fn app_id(&self) -> Id {
        self.release.app.offer.id
    }

    fn pack_id(&self) -> Id {
        self.release.packs[0].1.offer.id
    }

    /// A device of that name, which has reported `report`.
    async fn device(&self, name: &str, report: Report) -> Device {
        let (addr, name) = (self.addr, name.to_string());
        tokio::task::spawn_blocking(move || {
            let stream = TcpStream::connect(addr).unwrap();
            let mut request = format!("ws://{addr}/live").into_client_request().unwrap();
            let hello = Hello {
                protocol: CURRENT,
                device: name,
                firmware: "0.0.0".into(),
            };
            for (key, value) in hello.headers() {
                request.headers_mut().insert(key, value.parse().unwrap());
            }
            request.headers_mut().insert(
                http::header::AUTHORIZATION,
                format!("Bearer {TOKEN}").parse().unwrap(),
            );
            let (ws, _) = client(request, stream).unwrap();
            let mut device = Device {
                ws,
                heard: Vec::new(),
            };
            device.say(&FromDevice::Report(report));
            device
        })
        .await
        .unwrap()
    }
}

fn report(app: Id) -> Report {
    Report {
        slot: AppSlot::Ota0,
        state: SlotState::Confirmed,
        app,
        locale: Held::Empty,
        using: Using::BuiltIn(Why::NoPack),
    }
}

/// The device's end of the link: the peer `link::pull` reads and writes.
struct Device {
    ws: WebSocket<TcpStream>,
    heard: Vec<u8>,
}

impl Device {
    fn say(&mut self, message: &FromDevice) {
        self.ws
            .send(Message::Binary(encode(message).into()))
            .unwrap();
    }

    /// The next offer, or `None` when nothing comes within a short wait. The connection
    /// ending is also `None`.
    fn offer(&mut self) -> Option<Offer> {
        let deadline = Instant::now() + QUIET;
        loop {
            let wait = deadline.checked_duration_since(Instant::now())?;
            match self.recv(wait) {
                Ok(Heard::Frame(frame)) => {
                    if let Ok(Read::Message(ToDevice::Offer(offer))) = decode::<ToDevice>(frame) {
                        return Some(offer);
                    }
                }
                Ok(Heard::Silence) | Err(Lost) => return None,
            }
        }
    }

    /// Closes the connection and waits for the add-on's answer. The add-on handles frames in
    /// order, so by then it has dealt with everything sent before, an outcome included.
    fn close(&mut self) {
        let _ = self.ws.close(None);
        let _ = self
            .ws
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)));
        // Until the add-on's close, or the end of the stream, or the bound above.
        while self.ws.read().is_ok() {}
    }

    /// Whether the add-on has closed the connection.
    fn closed(&mut self) -> bool {
        matches!(self.recv(QUIET), Err(Lost))
    }

    /// Takes the next offer into `target` the way the device does.
    fn pull(&mut self, target: &mut Memory) -> Option<Verdict> {
        let offer = self.offer()?;
        match link::pull(
            self,
            target,
            &offer,
            Facts { pending: false },
            &Pace::default(),
            &mut |_| {},
        ) {
            Pulled::Ended(verdict) => Some(verdict),
            other => panic!("{other:?}"),
        }
    }
}

impl Peer for Device {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn send(&mut self, frame: &[u8]) -> Result<(), Lost> {
        self.ws
            .send(Message::Binary(frame.to_vec().into()))
            .map_err(|_| Lost)
    }

    fn recv(&mut self, wait: Duration) -> Result<Heard<'_>, Lost> {
        self.ws
            .get_ref()
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
            .unwrap();
        loop {
            match self.ws.read() {
                Ok(Message::Binary(bytes)) => {
                    self.heard = bytes.to_vec();
                    return Ok(Heard::Frame(&self.heard));
                }
                Ok(Message::Close(_)) => return Err(Lost),
                Ok(_) => {}
                Err(tungstenite_timeout) if is_timeout(&tungstenite_timeout) => {
                    return Ok(Heard::Silence);
                }
                Err(_) => return Err(Lost),
            }
        }
    }
}

fn is_timeout(e: &tokio_tungstenite::tungstenite::Error) -> bool {
    matches!(e, tokio_tungstenite::tungstenite::Error::Io(io)
        if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
}

/// An in-memory target; `fault` makes `finish` fail.
#[derive(Default)]
struct Memory {
    got: Vec<u8>,
    refuse: Option<Reason>,
    fault: Option<Fault>,
    began: Option<Offer>,
}

impl Target for Memory {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        if let Some(reason) = self.refuse {
            return Err(Begin::Refused(reason));
        }
        self.began = Some(*offer);
        self.got.clear();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        assert_eq!(offset as usize, self.got.len(), "in order, once");
        self.got.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        self.fault.map_or(Ok(()), Err)
    }

    fn abort(&mut self) {}
}

#[tokio::test]
async fn an_app_is_pulled_byte_for_byte() {
    let rig = rig("app", Updates::All).await;
    let want = rig.release.app.bytes.clone();
    assert!(want.len() > 2 * CHUNK as usize && want.len() % CHUNK as usize != 0);
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let got = tokio::task::spawn_blocking(move || {
        let mut target = Memory::default();
        assert_eq!(device.pull(&mut target), Some(Verdict::Written));
        assert_eq!(target.began.unwrap().kind, Kind::App);
        target.got
    })
    .await
    .unwrap();
    assert!(got == want, "the pulled app differs from the release's");
}

#[tokio::test]
async fn a_pack_is_pulled_byte_for_byte() {
    let rig = rig("pack", Updates::Packs).await;
    let want = rig.release.packs[0].1.bytes.clone();
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let got = tokio::task::spawn_blocking(move || {
        let mut target = Memory::default();
        assert_eq!(device.pull(&mut target), Some(Verdict::Written));
        assert_eq!(target.began.unwrap().kind, Kind::Locale);
        target.got
    })
    .await
    .unwrap();
    assert!(got == want, "the pulled pack differs from the release's");
}

#[tokio::test]
async fn nothing_is_offered_to_a_device_already_on_the_image() {
    let rig = rig("current", Updates::All).await;
    let mut held = report(rig.app_id());
    held.locale = Held::Header {
        format: 1,
        tag: protocol::Tag::new("en").unwrap(),
        id: rig.pack_id(),
    };
    held.using = Using::Pack;
    let mut device = rig.device("a1b2c3", held).await;
    assert_eq!(
        tokio::task::spawn_blocking(move || device.offer())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn nothing_is_offered_again_after_a_failure() {
    let rig = rig("failed", Updates::Packs).await;
    let mut first = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let verdict = tokio::task::spawn_blocking(move || {
        let mut target = Memory {
            fault: Some(Fault::Verify),
            ..Memory::default()
        };
        let verdict = first.pull(&mut target);
        first.close();
        verdict
    })
    .await
    .unwrap();
    assert_eq!(verdict, Some(Verdict::Failed(Reason::Verify)));

    let mut again = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    assert_eq!(
        tokio::task::spawn_blocking(move || again.offer())
            .await
            .unwrap(),
        None
    );

    let mut other = rig.device("d4e5f6", report(Id::new([1; 16]))).await;
    let offer = tokio::task::spawn_blocking(move || other.offer())
        .await
        .unwrap();
    assert_eq!(
        offer.map(|o| o.id),
        Some(rig.pack_id()),
        "history is per device"
    );
}

#[tokio::test]
async fn a_failed_transfer_is_skipped_here_and_offered_on_the_next_connection() {
    let rig = rig("transient", Updates::Packs).await;
    let mut first = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let (verdict, then) = tokio::task::spawn_blocking(move || {
        let mut target = Memory {
            fault: Some(Fault::Flash),
            ..Memory::default()
        };
        let verdict = first.pull(&mut target);
        let then = first.offer();
        first.close();
        (verdict, then)
    })
    .await
    .unwrap();
    assert_eq!(verdict, Some(Verdict::Failed(Reason::Flash)));
    assert_eq!(then, None, "skipped for the rest of the connection");

    let mut again = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let pack = rig.pack_id();
    assert_eq!(
        tokio::task::spawn_blocking(move || again.offer())
            .await
            .unwrap()
            .map(|o| o.id),
        Some(pack),
        "a flash fault does not make the image bad"
    );
}

#[tokio::test]
async fn a_refused_image_is_offered_again_on_the_next_connection() {
    let rig = rig("refused", Updates::All).await;
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let (app, pack, then) = tokio::task::spawn_blocking(move || {
        let mut target = Memory {
            refuse: Some(Reason::AlreadyHere),
            ..Memory::default()
        };
        let app = device.pull(&mut target);
        // The refusal frees the connection for the next image, which is the pack.
        let pack = device.pull(&mut target);
        (app, pack, device.offer())
    })
    .await
    .unwrap();
    assert_eq!(app, Some(Verdict::Refused(Reason::AlreadyHere)));
    assert_eq!(pack, Some(Verdict::Refused(Reason::AlreadyHere)));
    assert_eq!(then, None, "both refused here: nothing is left to offer");

    // A refusal is not remembered: the next connection is offered the app again.
    let mut again = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let app = rig.app_id();
    assert_eq!(
        tokio::task::spawn_blocking(move || again.offer())
            .await
            .unwrap()
            .map(|o| o.id),
        Some(app)
    );
}

#[tokio::test]
async fn a_device_that_waits_pulls_the_standing_offer_later() {
    let rig = rig("waits", Updates::All).await;
    let want = rig.release.app.bytes.clone();
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let got = tokio::task::spawn_blocking(move || {
        let offer = device.offer().unwrap();
        // The device is not ready; the offer stands and nothing else arrives.
        std::thread::sleep(3 * QUIET);
        assert_eq!(device.offer(), None);
        let mut target = Memory::default();
        let pulled = link::pull(
            &mut device,
            &mut target,
            &offer,
            Facts { pending: false },
            &Pace::default(),
            &mut |_| {},
        );
        assert_eq!(pulled, Pulled::Ended(Verdict::Written));
        target.got
    })
    .await
    .unwrap();
    assert!(got == want, "the app pulled after waiting differs");
}

#[tokio::test]
async fn a_want_past_the_image_ends_the_transfer() {
    let rig = rig("wrong", Updates::Packs).await;
    let chunks = rig.release.packs[0].1.offer.size.div_ceil(CHUNK);
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let closed = tokio::task::spawn_blocking(move || {
        let offer = device.offer().unwrap();
        device.say(&FromDevice::Want(Want {
            kind: offer.kind,
            index: chunks,
        }));
        device.closed()
    })
    .await
    .unwrap();
    assert!(closed, "the add-on ends the connection");

    // It was a failure of that image: it is not offered again.
    let mut again = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    assert_eq!(
        tokio::task::spawn_blocking(move || again.offer())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn one_offer_is_in_flight_at_a_time() {
    let rig = rig("one", Updates::All).await;
    let mut device = rig.device("a1b2c3", report(Id::new([1; 16]))).await;
    let (app, pack) = (rig.app_id(), rig.pack_id());
    tokio::task::spawn_blocking(move || {
        let first = device.offer().unwrap();
        assert_eq!(first.id, app);
        // A changed report mid-offer gets no second offer, and the first is still served.
        let mut changed = report(Id::new([1; 16]));
        changed.state = SlotState::NoRollbackState;
        device.say(&FromDevice::Report(changed));
        assert_eq!(device.offer(), None);
        device.say(&FromDevice::Want(Want {
            kind: first.kind,
            index: 0,
        }));
        assert!(matches!(device.recv(QUIET), Ok(Heard::Frame(_))));
        // The outcome frees the connection for the next.
        device.say(&FromDevice::Outcome(Outcome {
            kind: first.kind,
            id: first.id,
            verdict: Verdict::Refused(Reason::TooLarge),
        }));
        assert_eq!(device.offer().map(|o| o.id), Some(pack));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_app_the_device_came_back_without_is_not_offered_again() {
    let rig = rig("back", Updates::All).await;
    let old = Id::new([1; 16]);
    let mut device = rig.device("a1b2c3", report(old)).await;
    let verdict = tokio::task::spawn_blocking(move || {
        let verdict = device.pull(&mut Memory::default());
        // The pull wrote the app; the device restarts, so nothing more is offered.
        assert_eq!(device.offer(), None);
        verdict
    })
    .await
    .unwrap();
    assert_eq!(verdict, Some(Verdict::Written));

    // It rolled back to its old app.
    let mut back = rig.device("a1b2c3", report(old)).await;
    let offer = tokio::task::spawn_blocking(move || back.offer())
        .await
        .unwrap();
    assert_eq!(
        offer.map(|o| o.kind),
        Some(Kind::Locale),
        "the app is left alone"
    );
}

/// A real session's updates: the pending fact is the test's, the target is memory, and the first
/// chunk's write is slow enough for a state to be on the socket before the next is asked for.
#[derive(Clone)]
struct Updating {
    pending: Arc<AtomicBool>,
    got: Arc<Mutex<Vec<u8>>>,
    begun: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    first_written: Arc<AtomicBool>,
}

impl link::Updates for Updating {
    type Target = Updating;

    fn facts(&mut self) -> Facts {
        Facts {
            pending: self.pending.load(Ordering::Acquire),
        }
    }

    fn target(&mut self) -> &mut Updating {
        self
    }

    fn updating(&mut self, on: bool) {
        if !on {
            self.done.store(true, Ordering::Release);
        }
    }
}

impl Target for Updating {
    fn begin(&mut self, _: &Offer) -> Result<(), Begin> {
        self.begun.store(true, Ordering::Release);
        self.got.lock().unwrap().clear();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        self.got.lock().unwrap().extend_from_slice(data);
        if offset == 0 {
            self.first_written.store(true, Ordering::Release);
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn abort(&mut self) {}
}

/// A stream that fails its reads once `stop` is set, which ends the session.
struct Stoppable(TcpStream, Arc<AtomicBool>);

impl std::io::Read for Stoppable {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.load(Ordering::Acquire) {
            return Err(std::io::ErrorKind::ConnectionReset.into());
        }
        self.0.read(buf)
    }
}

impl std::io::Write for Stoppable {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

struct Session {
    updating: Updating,
    stop: Arc<AtomicBool>,
    states: Arc<AtomicUsize>,
    thread: std::thread::JoinHandle<()>,
}

fn session(rig: &Rig, pending: bool) -> Session {
    let flag = |on| Arc::new(AtomicBool::new(on));
    let updating = Updating {
        pending: flag(pending),
        got: Arc::default(),
        begun: flag(false),
        done: flag(false),
        first_written: flag(false),
    };
    let (stop, states) = (flag(false), Arc::new(AtomicUsize::new(0)));
    let (seen, halt, mut hook) = (states.clone(), stop.clone(), updating.clone());
    let addr = rig.addr;
    let held = report(Id::new([1; 16]));
    let thread = std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "a1b2c3".into(),
            firmware: "0.0.0".into(),
        };
        let timing = link::Timing {
            read: Duration::from_millis(50),
            ..link::Timing::default()
        };
        let stream = link::plain(&settings, &timing).unwrap();
        link::session(
            Stoppable(stream, halt),
            &settings,
            &timing,
            Some(held),
            &mut || None,
            &mut hook,
            &mut link::Link::new(4096),
            &mut |change, _| {
                if change == link::Change::State {
                    seen.fetch_add(1, Ordering::AcqRel);
                }
            },
        );
    });
    Session {
        updating,
        stop,
        states,
        thread,
    }
}

fn state(date: &'static str) -> Arc<[u8]> {
    let day = |starts| protocol::Day {
        starts: UtcMillis(starts),
        weekday: "Tuesday",
        date,
    };
    encode(&ToDevice::State(protocol::DashState {
        context: Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: protocol::LayoutId::OVERVIEW,
        slots: protocol::Slots::from(vec![protocol::Slot {
            id: protocol::overview::TOP_1,
            widget: protocol::Widget::Clock(protocol::Clock {
                today: day(0),
                tomorrow: day(86_400_000),
            }),
        }]),
        locale: None,
    }))
    .into()
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "never {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_session_pulls_the_whole_image_with_states_arriving_between_chunks() {
    let rig = rig("session", Updates::All).await;
    let want = rig.release.app.bytes.clone();
    let session = session(&rig, false);
    // The first chunk's slow write leaves time for a state to reach the socket.
    until("wrote the first chunk", || {
        session.updating.first_written.load(Ordering::Acquire)
    })
    .await;
    assert!(!session.updating.done.load(Ordering::Acquire));
    rig.states.send(Some(state("9 December"))).unwrap();
    until("finished the pull", || {
        session.updating.done.load(Ordering::Acquire)
    })
    .await;
    assert!(
        session.updating.got.lock().unwrap().as_slice() == want.as_slice(),
        "the pulled app differs from the release's"
    );
    // The state came during the pull, through the session's own handling.
    assert_eq!(session.states.load(Ordering::Acquire), 1);
    session.stop.store(true, Ordering::Release);
    tokio::task::spawn_blocking(move || session.thread.join().unwrap())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_session_holds_the_offer_while_pending_then_pulls() {
    let rig = rig("pending", Updates::All).await;
    let want = rig.release.app.bytes.clone();
    let session = session(&rig, true);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!session.updating.begun.load(Ordering::Acquire));
    session.updating.pending.store(false, Ordering::Release);
    until("finished the pull", || {
        session.updating.done.load(Ordering::Acquire)
    })
    .await;
    assert!(session.updating.got.lock().unwrap().as_slice() == want.as_slice());
    session.stop.store(true, Ordering::Release);
    tokio::task::spawn_blocking(move || session.thread.join().unwrap())
        .await
        .unwrap();
}

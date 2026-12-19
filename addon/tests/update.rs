//! The add-on's offers and chunks on `/live`, with the device's own `link::pull` as the peer
//! and an in-memory target.

use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use addon::offer::Updates;
use addon::release;
use addon::server::{Timing, serve, token_matches};
use addon::update::Offering;
use link::{Begin, Facts, Fault, Heard, Lost, Pace, Peer, Pulled, Target};
use protocol::{
    AppSlot, Battery, CHUNK, CURRENT, Context, FromDevice, Held, Hello, Id, Kind, Offer, Outcome,
    Read, Reason, Report, Secret, SlotState, TimeZone, ToDevice, Using, UtcMillis, UtcSeconds,
    Verdict, Want, Why, decode, encode,
};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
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
        battery: None,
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
    fn pull(&mut self, target: &mut impl Target) -> Option<Verdict> {
        let offer = self.offer()?;
        match link::pull(
            self,
            target,
            &offer,
            Facts {
                pending: false,
                low_battery: false,
            },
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

/// A device in an update boot, which has read nothing of its partition.
fn updating_report(app: Id) -> Report {
    Report {
        locale: Held::Checking,
        using: Using::BuiltIn(Why::Updating),
        ..report(app)
    }
}

/// The `locale` partition as a fake of whole sectors.
struct Partition(Vec<u8>);

impl localepack::write::Flash for Partition {
    type Error = ();

    fn len(&self) -> usize {
        self.0.len()
    }

    fn erase(&mut self, offset: usize, len: usize) -> Result<(), ()> {
        self.0[offset..][..len].fill(0xFF);
        Ok(())
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ()> {
        self.0[offset..][..bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), ()> {
        buf.copy_from_slice(&self.0[offset..][..buf.len()]);
        Ok(())
    }
}

#[tokio::test]
async fn a_device_in_an_update_boot_writes_the_pack_into_its_partition() {
    let rig = rig("boot", Updates::All).await;
    let want = rig.release.packs[0].1.bytes.clone();
    // The device's app is not the release's, but an update boot takes a pack and nothing else.
    let mut device = rig
        .device("a1b2c3", updating_report(Id::new([1; 16])))
        .await;
    let held = tokio::task::spawn_blocking(move || {
        let mut target = link::PackTarget::new(Partition(vec![0xFF; 16 * localepack::PAGE]));
        assert_eq!(device.pull(&mut target), Some(Verdict::Written));
        assert!(target.phases().is_some_and(|p| p.written));
        target.flash().0.clone()
    })
    .await
    .unwrap();
    assert!(
        held[..want.len()] == want[..],
        "the partition differs from the release's pack"
    );
    assert!(localepack::parse(&held).is_ok());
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
            Facts {
                pending: false,
                low_battery: false,
            },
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
async fn a_low_battery_holds_the_offer_until_a_report_says_it_is_charged() {
    let rig = rig("low-battery", Updates::All).await;
    let app = Id::new([1; 16]);
    let low = Report {
        battery: Some(Battery::Discharging { percent: 20 }),
        ..report(app)
    };
    let mut device = rig.device("a1b2c3", low).await;
    let (device, held, offered) = tokio::task::spawn_blocking(move || {
        let held = device.offer();
        // The device is plugged in and reports again, as it does when its hold flips.
        device.say(&FromDevice::Report(Report {
            battery: Some(Battery::Charging),
            ..report(app)
        }));
        let offered = device.offer();
        (device, held, offered)
    })
    .await
    .unwrap();
    assert_eq!(held, None);
    assert!(offered.is_some(), "no offer after the battery charged");
    drop(device);

    // A hold that flips while the link is down reaches the add-on in the report sent on
    // connect.
    let low = Report {
        battery: Some(Battery::Discharging { percent: 20 }),
        ..report(app)
    };
    let mut device = rig.device("d4e5f6", low).await;
    tokio::task::spawn_blocking(move || {
        assert_eq!(device.offer(), None);
        device.close();
    })
    .await
    .unwrap();
    let charged = Report {
        battery: Some(Battery::Charging),
        ..report(app)
    };
    let mut device = rig.device("d4e5f6", charged).await;
    let offered = tokio::task::spawn_blocking(move || device.offer())
        .await
        .unwrap();
    assert!(offered.is_some(), "no offer on the report sent on connect");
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

/// How far a session's pull has got, as the test is told.
#[derive(Debug, PartialEq)]
enum Step {
    Begun,
    FirstWritten,
    Done,
}

/// A real session's updates: the target is memory, and the first chunk's write is slow enough
/// for a state to be on the socket before the next is asked for.
struct Updating {
    got: Vec<u8>,
    steps: UnboundedSender<Step>,
}

impl Updating {
    fn tell(&self, step: Step) {
        // The test has stopped listening only once it is over.
        let _ = self.steps.send(step);
    }
}

impl link::Updates for Updating {
    type Target = Updating;

    fn facts(&mut self) -> Facts {
        Facts {
            pending: false,
            low_battery: false,
        }
    }

    fn parts(&mut self) -> link::Parts<'_, Updating> {
        link::Parts {
            target: self,
            tray: None,
        }
    }

    fn written(&mut self) {
        self.tell(Step::Done);
    }

    fn restart(&mut self) {}
}

impl Target for Updating {
    fn begin(&mut self, _: &Offer) -> Result<(), Begin> {
        self.got.clear();
        self.tell(Step::Begun);
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        self.got.extend_from_slice(data);
        if offset == 0 {
            self.tell(Step::FirstWritten);
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn abort(&mut self) {}
}

/// A real session on its own thread. It ends when `stop` shuts its socket; the thread returns
/// the updates, with the bytes written, and the count of states the session heard.
struct Session {
    steps: UnboundedReceiver<Step>,
    stream: TcpStream,
    thread: std::thread::JoinHandle<(Updating, usize)>,
}

fn session(rig: &Rig) -> Session {
    let (sender, steps) = tokio::sync::mpsc::unbounded_channel();
    let addr = rig.addr;
    let held = report(Id::new([1; 16]));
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
    let stopper = stream.try_clone().unwrap();
    let thread = std::thread::spawn(move || {
        let mut updating = Updating {
            got: Vec::new(),
            steps: sender,
        };
        let mut states = 0;
        link::session(
            stream,
            &settings,
            &timing,
            Some(held),
            &mut || None,
            &mut updating,
            &mut link::Feed::off(),
            &mut link::Link::new(4096),
            &mut |change, _| {
                if change == link::Change::State {
                    states += 1;
                }
            },
        );
        (updating, states)
    });
    Session {
        steps,
        stream: stopper,
        thread,
    }
}

impl Session {
    /// The next step. A session that ended or stalled fails the test at once.
    async fn step(&mut self) -> Step {
        tokio::time::timeout(Duration::from_secs(10), self.steps.recv())
            .await
            .expect("no step within 10 s")
            .expect("the session ended")
    }

    /// Ends the session and returns what it wrote and how many states it heard.
    async fn stop(self) -> (Vec<u8>, usize) {
        self.stream.shutdown(Shutdown::Both).unwrap();
        let (updating, states) = tokio::task::spawn_blocking(move || self.thread.join().unwrap())
            .await
            .unwrap();
        (updating.got, states)
    }
}

fn state(date: &'static str) -> Arc<[u8]> {
    let day = |starts| protocol::Day {
        starts: UtcSeconds(starts),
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
                tomorrow: day(86_400),
            }),
        }]),
        locale: None,
    }))
    .into()
}

#[tokio::test]
async fn a_session_pulls_the_whole_image_with_states_arriving_between_chunks() {
    let rig = rig("session", Updates::All).await;
    let want = rig.release.app.bytes.clone();
    let mut session = session(&rig);
    assert_eq!(session.step().await, Step::Begun);
    // The first chunk's slow write leaves time for a state to reach the socket.
    assert_eq!(session.step().await, Step::FirstWritten);
    rig.states.send(Some(state("9 December"))).unwrap();
    assert_eq!(session.step().await, Step::Done);
    let (got, states) = session.stop().await;
    assert!(got == want, "the pulled app differs from the release's");
    // The state came during the pull, through the session's own handling.
    assert_eq!(states, 1);
}

#[test]
fn the_add_on_starts_on_the_release_it_is_given_and_without_one_stops_loudly() {
    let dir = release_dir("start");
    let (listening, log) = start("given", Some(&dir), "packs");
    assert!(listening, "{log}");
    assert!(log.contains("release: app "), "{log}");
    assert!(log.contains("updates packs"), "{log}");
    // Without --release it reads the bundled /release, which a test machine lacks.
    let (listening, log) = start("bundled", None, "all");
    assert!(!listening, "{log}");
    assert!(log.contains("release /release"), "{log}");
    let (listening, log) = start("unknown", Some(&dir), "some");
    assert!(!listening && log.contains("updates"), "{log}");
    // With updates off no release is read, so a missing one does not matter.
    let (listening, log) = start("off", None, "off");
    assert!(listening, "{log}");
    assert!(log.contains("updates off"), "{log}");
    assert!(!log.contains("release:"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the add-on binary on a release and the home fixture, and returns what it logs until it
/// is listening (or has stopped). `release` is passed as `--release` when given.
fn start(name: &str, release: Option<&PathBuf>, updates: &str) -> (bool, String) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let dir = std::env::temp_dir().join(format!("inkdash-start-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let options = dir.join("options.json");
    let token = "a".repeat(40);
    std::fs::write(
        &options,
        format!(r#"{{"device_token":"{token}","updates":"{updates}"}}"#),
    )
    .unwrap();
    let home = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/home.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_addon"));
    command
        .args(["--options", options.to_str().unwrap(), "--data"])
        .arg(&dir)
        .args(["--home", home, "--bind", "127.0.0.1", "--port", "0"]);
    if let Some(release) = release {
        command.arg("--release").arg(release);
    }
    let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
    let mut log = String::new();
    let mut listening = false;
    for line in BufReader::new(child.stderr.take().unwrap()).lines() {
        let line = line.unwrap();
        log.push_str(&line);
        log.push('\n');
        if line.contains("listening on port") {
            listening = true;
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    (listening, log)
}

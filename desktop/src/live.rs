//! `desktop live`: the dashboard as the panel draws it, from the add-on's own states, written
//! to a PNG. The client connects as a device does, through the link crate, and draws with the
//! firmware's UI code and the Mac's clock. It takes no updates. The offline mark follows the
//! firmware's rule (`link::confirm::offline`) on the failed connection attempts seen here.
//!
//! With `--clicks`, a line "x y" on standard input is a click at that pixel of the panel: on a
//! calendar widget it opens the calendar page, and on the page's Close it goes back to the
//! dashboard.

use std::cell::Cell;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use golden::{Image, write_png};
use link::confirm::{OFFLINE_AFTER, Seen as Reached, offline};
use link::{Change, Feed, Idle, Link, Settings, Timing};
use protocol::{
    AppSlot, Held, Id, Read, Report, Secret, SlotState, ToDevice, Using, UtcMillis, UtcSeconds,
    Why, decode,
};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;
use ui::calendar_screen::{self, Shown as CalendarPage};
use ui::calendar_widget::Shown as Calendars;
use ui::clock::Widest;
use ui::dashboard::{self, Seen};
use ui::pages::{IDLE_CLOSE, PageKind, Pages};
use ui::weather_widget::Shown;
use ui::{PageEvents, View};

/// The port the add-on listens on.
const DEFAULT_PORT: u16 = 8766;
/// The device name the add-on sees. It is not a panel's: the add-on keys update records by
/// device name.
const DEVICE: &str = "inkdash-desktop";
/// The longest wait for a state before the clock and the offline mark are looked at again, so
/// a Mac that slept redraws within seconds of waking.
const POLL: Duration = Duration::from_secs(10);
/// The most bytes of one state frame, as on the device.
const STATE_BYTES: usize = 16 * 1024;

/// Runs until interrupted: draws each state the add-on sends and each new minute.
pub fn run(args: &[String]) -> ExitCode {
    let args = match Args::parse(args) {
        Ok(args) => args,
        Err(problem) => {
            eprintln!("desktop: {problem}");
            eprintln!("usage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let token = match token(&args.options) {
        Ok(token) => token,
        Err(problem) => {
            eprintln!("desktop: {problem}");
            return ExitCode::FAILURE;
        }
    };
    if !crate::install_fonts() {
        return ExitCode::FAILURE;
    }
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    log::info!("takes no updates: every offer waits, no image is transferred");
    let (states, heard) = channel();
    // Clicks have a channel of their own, so that the link thread's end still ends the client.
    let clicks = args.clicks.then(|| {
        let (to, from) = channel();
        std::thread::Builder::new()
            .name("clicks".into())
            .spawn(move || read_clicks(io::stdin().lock(), &to))
            .expect("the clicks thread starts");
        from
    });
    let reach = Arc::new(Reach::new());
    let settings = Settings {
        host: args.host,
        port: args.port,
        token,
        pin: None,
        device: DEVICE.into(),
        firmware: format!("desktop-{}", env!("CARGO_PKG_VERSION")),
    };
    let link_reach = Arc::clone(&reach);
    std::thread::Builder::new()
        .name("link".into())
        .spawn(move || hold(&settings, &states, &link_reach))
        .expect("the link thread starts");
    match watch(&heard, clicks.as_ref(), &reach, &mut Output::new(args.out)) {
        Ok(never) => match never {},
        Err(problem) => {
            eprintln!("desktop: {problem}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str =
    "desktop live --host <host> --options <file> [--port <port>] [--out <file>] [--clicks]";

/// How long a wait for a state lasts at most while clicks are read, so a click shows soon.
const CLICK_POLL: Duration = Duration::from_millis(250);

/// What the command line says.
#[derive(Debug, PartialEq, Eq)]
struct Args {
    host: String,
    port: u16,
    /// The JSON file with the add-on's `device_token`.
    options: PathBuf,
    out: PathBuf,
    /// Read clicks from standard input.
    clicks: bool,
}

impl Args {
    /// The arguments after `live`.
    fn parse(args: &[String]) -> Result<Args, String> {
        let (mut host, mut port, mut options, mut out) = (None, DEFAULT_PORT, None, None);
        let mut clicks = false;
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match flag.as_str() {
                "--host" => host = Some(value()?),
                "--port" => {
                    port = value()?
                        .parse()
                        .map_err(|_| "--port is not a port number".to_string())?;
                }
                "--options" => options = Some(PathBuf::from(value()?)),
                "--out" => out = Some(PathBuf::from(value()?)),
                "--clicks" => clicks = true,
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(Args {
            host: host.ok_or("--host is needed")?,
            port,
            options: options.ok_or("--options is needed")?,
            out: out.unwrap_or_else(|| PathBuf::from("out/live.png")),
            clicks,
        })
    }
}

/// The `device_token` in the options file, and nothing else of it. Errors name the file and
/// the key, never its content.
fn token(path: &Path) -> Result<Secret, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read the options at {}: {e}", path.display()))?;
    token_in(&text).map_err(|why| format!("{}: {why}", path.display()))
}

fn token_in(text: &str) -> Result<Secret, &'static str> {
    // serde_json's message can quote the input, so it is not passed on.
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "the options are not valid JSON")?;
    match json.get("device_token").and_then(|v| v.as_str()) {
        Some(token) if !token.is_empty() => Ok(Secret::new(token)),
        _ => Err("the option device_token is not set"),
    }
}

/// Draws on the main thread: when a state comes from the link thread, at each minute's start
/// and when the offline mark changes. The clock and the mark are looked at every `POLL` at
/// most. Returns only with an error.
fn watch(
    heard: &Receiver<Vec<u8>>,
    clicks: Option<&Receiver<(u16, u16)>>,
    reach: &Reach,
    output: &mut Output,
) -> Result<std::convert::Infallible, String> {
    let mut window = Window::new();
    // The last state that decoded, the mark drawn with it, and the minute that is drawn next.
    let mut state: Option<Vec<u8>> = None;
    let mut shown = false;
    let mut due = UtcSeconds(0);
    loop {
        let wait = match state {
            Some(_) => dashboard::wait_until(due, now()).min(POLL),
            None => POLL,
        };
        let wait = if clicks.is_some() {
            wait.min(CLICK_POLL)
        } else {
            wait
        };
        let heard = match heard.recv_timeout(wait) {
            Ok(bytes) => Some(bytes),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Err("the link thread ended".into()),
        };
        let now = now();
        let offline = reach.offline(Instant::now());
        // A click waits for the next turn when a state came with it.
        let click = clicks
            .filter(|_| heard.is_none())
            .and_then(|c| c.try_recv().ok());
        let picture = match (heard, click, &state) {
            (Some(bytes), _, _) => match window.render(&bytes, offline, now) {
                Some(image) => {
                    state = Some(bytes);
                    Some((image, Cause::State))
                }
                None => {
                    log::warn!("a state frame that is not a state");
                    None
                }
            },
            (None, Some((x, y)), Some(bytes)) => {
                window.click(x, y);
                window
                    .render(bytes, offline, now)
                    .map(|image| (image, Cause::Click))
            }
            (None, _, Some(bytes)) if offline != shown || now.seconds() >= due => {
                let cause = if offline != shown {
                    Cause::Offline
                } else {
                    Cause::Minute
                };
                window
                    .render(bytes, offline, now)
                    .map(|image| (image, cause))
            }
            (None, ..) => None,
        };
        if let Some((image, cause)) = picture {
            shown = offline;
            due = now.seconds().next_minute();
            if let Err(e) = output.put(image, now, cause) {
                log::warn!(
                    "{}: {e}; trying again at the next picture",
                    output.path.display()
                );
            }
        }
    }
}

/// Sends each line "x y" of `input` as a click; a line that is not one is skipped.
fn read_clicks(input: impl BufRead, to: &Sender<(u16, u16)>) {
    for line in input.lines().map_while(Result::ok) {
        let mut at = line.split_whitespace().map(str::parse::<u16>);
        if let (Some(Ok(x)), Some(Ok(y)), None) = (at.next(), at.next(), at.next())
            && to.send((x, y)).is_err()
        {
            return;
        }
    }
}

/// What made a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// A click.
    Click,
    /// The add-on sent a state.
    State,
    /// A new minute began.
    Minute,
    /// The offline mark came or went.
    Offline,
}

impl std::fmt::Display for Cause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Cause::Click => "click",
            Cause::State => "state",
            Cause::Minute => "minute",
            Cause::Offline => "offline mark",
        })
    }
}

/// The Mac's clock.
fn now() -> UtcMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UtcMillis(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// The dashboard's app, drawn into frames as the panel shows it.
struct Window {
    surface: Surface,
    app: ui::App,
    widest: Widest,
    weather: Shown,
    calendars: Calendars,
    pages: Pages,
    started: Instant,
    asked: Rc<Cell<Option<Ask>>>,
    page: CalendarPage,
}

/// Set when the calendar page opens, taken by the link thread to send one `Refresh`.
static REFRESH: AtomicBool = AtomicBool::new(false);

/// What a click asked of the pages.
#[derive(Clone, Copy)]
enum Ask {
    OpenCalendar(usize),
    Close,
}

impl Window {
    fn new() -> Window {
        let (surface, app) = Surface::new(E1003, ui::app);
        app.set_view(ui::View::Dashboard);
        app.show().expect("the window shows");
        let widest = Widest::new(app.measure_clock_digits());
        // The calendar words are the built-in English ones.
        let calendars = Calendars::new(&app, None);
        let asked = Rc::new(Cell::new(None));
        let events = app.global::<PageEvents>();
        events.set_armed(true);
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| {
            open.set(usize::try_from(slot).ok().map(Ask::OpenCalendar));
        });
        let close = Rc::clone(&asked);
        events.on_close(move || close.set(Some(Ask::Close)));
        Window {
            surface,
            app,
            widest,
            weather: Shown::new(),
            calendars,
            pages: Pages::new(IDLE_CLOSE),
            started: Instant::now(),
            asked,
            page: CalendarPage::new(),
        }
    }

    /// A click at (`x`, `y`) of the panel. What it asks shows at the next `render`.
    fn click(&mut self, x: u16, y: u16) {
        self.surface.press(x, y);
        self.surface.release(x, y);
        self.pages.touched(self.started.elapsed());
    }

    /// The dashboard for the state frame `bytes` at `now`, with the offline mark when `offline`;
    /// none when the frame is not a state.
    fn render(&mut self, bytes: &[u8], offline: bool, now: UtcMillis) -> Option<Image> {
        let Ok(Read::Message(ToDevice::State(state))) = decode::<ToDevice>(bytes) else {
            return None;
        };
        let seen = Seen {
            state: Some(&state),
            now: Some(now),
            offline,
            updating: false,
            battery: None,
        };
        self.page_for(&state, now);
        if self.pages.page().is_none() {
            self.app.set_view(View::Dashboard);
            dashboard::show(
                &self.app,
                &seen,
                &mut self.widest,
                &mut self.weather,
                &mut self.calendars,
            );
        }
        let cut = ui::cuts(&self.app);
        let frame = self.surface.render(&Zones {
            pictures: &[],
            cut: &cut,
        });
        Some(Image::of(&frame))
    }
}

impl Window {
    /// Opens or closes the calendar page as clicks asked, closes it when it has been idle for
    /// an hour or its slot has no calendar to show, and sets what an open page shows at `now`.
    fn page_for(&mut self, state: &protocol::DashState<'_>, now: UtcMillis) {
        let mono = self.started.elapsed();
        match self.asked.take() {
            Some(Ask::OpenCalendar(slot)) if self.pages.page().is_none() => {
                self.pages.open(PageKind::Calendar { slot }, mono);
                REFRESH.store(true, Ordering::Release);
            }
            Some(Ask::Close) => self.pages.close(),
            _ => {}
        }
        self.pages.tick(mono);
        let Some(PageKind::Calendar { slot }) = self.pages.page() else {
            return;
        };
        let size = calendar_screen::room_and_line(&self.app);
        if self
            .page
            .look(state, slot, now.seconds(), None, size)
            .is_some()
        {
            self.app.set_view(View::CalendarPage);
            self.page.apply(&self.app);
        } else {
            self.pages.close();
        }
    }
}

/// The PNG, which is replaced only by a picture that differs from the last one written.
struct Output {
    path: PathBuf,
    last: Option<Image>,
}

impl Output {
    fn new(path: PathBuf) -> Output {
        Output { path, last: None }
    }

    /// Writes `image` unless it is the one already written. A write for a new minute is routine
    /// and logged at trace; one for a state or the offline mark at info.
    fn put(&mut self, image: Image, at: UtcMillis, cause: Cause) -> io::Result<()> {
        if self.last.as_ref() == Some(&image) {
            log::trace!("{cause}: the picture is unchanged");
            return Ok(());
        }
        // Written beside the file and moved over it, so a viewer never sees half a picture.
        let part = self.path.with_extension("part.png");
        write_png(&part, &image)?;
        std::fs::rename(&part, &self.path)?;
        let level = match cause {
            Cause::Minute => log::Level::Trace,
            Cause::State | Cause::Offline | Cause::Click => log::Level::Info,
        };
        log::log!(
            level,
            "wrote {} at {}: {cause}",
            self.path.display(),
            utc(at)
        );
        self.last = Some(image);
        Ok(())
    }
}

/// `at` as hours, minutes and seconds of the UTC day.
fn utc(at: UtcMillis) -> String {
    let s = at.seconds().0.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02} UTC", s / 3600, s / 60 % 60, s % 60)
}

/// The link thread: keeps the session to the add-on, and sends each state frame to `states`.
fn hold(settings: &Settings, states: &Sender<Vec<u8>>, reach: &Reach) -> ! {
    let timing = Timing::default();
    let connect = |s: &Settings| {
        link::plain(s, &timing).inspect_err(|e| {
            // The kind only: the host is not logged.
            if reach.failed(Instant::now()) {
                log::warn!("link connect failed: {:?}; trying again", e.kind());
            }
        })
    };
    let sink = |change: Change, link: &Link| match change {
        Change::State => {
            // The receiver ends with the process.
            let _ = states.send(link.state_bytes().to_vec());
        }
        Change::Connected => {
            if reach.reached() {
                log::info!("link connected again");
            } else {
                log::info!("link connected");
            }
        }
        Change::Status(status) => log::info!("link {status:?}"),
        Change::Time | Change::Heard => {}
    };
    link::run(
        settings,
        &timing,
        connect,
        || Some(report()),
        || None,
        || REFRESH.swap(false, Ordering::AcqRel),
        // An offer the device may not start on waits for ever.
        Idle,
        Feed::off(),
        sink,
        Link::new(STATE_BYTES),
    )
}

/// Whether the add-on is out of reach, by the firmware's rule: failed connection attempts that
/// last `OFFLINE_AFTER`, until a session is made.
struct Reach {
    start: Instant,
    /// When, counted from `start`, the attempts began failing.
    failing_since: Mutex<Option<Duration>>,
}

impl Reach {
    fn new() -> Reach {
        Reach {
            start: Instant::now(),
            failing_since: Mutex::new(None),
        }
    }

    /// An attempt failed at `at`. True for the first of a run of failures.
    fn failed(&self, at: Instant) -> bool {
        let mut since = self.failing_since.lock().unwrap();
        let first = since.is_none();
        since.get_or_insert(at.duration_since(self.start));
        first
    }

    /// A session is made. True when attempts had been failing.
    fn reached(&self) -> bool {
        self.failing_since.lock().unwrap().take().is_some()
    }

    fn offline(&self, at: Instant) -> bool {
        let seen = Reached {
            pending: false,
            networked: true,
            first_frame: true,
            contact: true,
            failing_since: *self.failing_since.lock().unwrap(),
        };
        offline(seen, at.duration_since(self.start), 0, OFFLINE_AFTER)
    }
}

/// What the add-on's log shows of this client. The app id spells `inkdash-desktop`, which is
/// not the add-on's app, so the add-on offers its app. No image moves: the update source
/// (`Idle`) never starts a pull, because its facts say the app is pending.
fn report() -> Report {
    Report {
        slot: AppSlot::Ota0,
        state: SlotState::Pending,
        app: Id::new(*b"inkdash-desktop\0"),
        locale: Held::Checking,
        using: Using::BuiltIn(Why::NotSettled),
    }
}

/// Prints log lines to stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{}: {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use link::{Updates, may_start};
    use protocol::encode;

    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn the_arguments_default_the_port_and_the_file() {
        let args = Args::parse(&strings(&[
            "--host",
            "addon.invalid",
            "--options",
            "o.json",
        ]));
        assert_eq!(
            args,
            Ok(Args {
                host: "addon.invalid".into(),
                port: 8766,
                options: "o.json".into(),
                out: "out/live.png".into(),
                clicks: false,
            })
        );
    }

    #[test]
    fn the_arguments_need_a_host_and_options() {
        assert!(Args::parse(&strings(&["--options", "o.json"])).is_err());
        assert!(Args::parse(&strings(&["--host", "h"])).is_err());
        assert!(Args::parse(&strings(&["--host", "h", "--options", "o", "--port", "x"])).is_err());
    }

    #[test]
    fn the_token_is_the_options_device_token_and_nothing_else() {
        let token = token_in(r#"{"log_level": "info", "device_token": "invented-token"}"#);
        assert_eq!(token.unwrap().expose(), "invented-token");
    }

    #[test]
    fn options_without_a_token_fail_without_showing_the_file() {
        for text in [
            r#"{"secret-looking": "invented-value"}"#,
            r#"{"device_token": ""}"#,
            r#"{"device_token": 7}"#,
            "not json invented-value",
        ] {
            let why = token_in(text).map(|_| ()).unwrap_err();
            assert!(!why.contains("invented-value"), "{why}");
        }
        assert_eq!(
            token_in("{}").map(|_| ()),
            Err("the option device_token is not set")
        );
    }

    #[test]
    fn an_offer_is_declined() {
        // `Idle`'s facts say pending, so an offer never starts and no image is pulled.
        assert!(!may_start(Idle.facts()));
    }

    #[test]
    fn a_state_renders_as_the_gallery_draws_the_dashboard() {
        assert!(crate::install_fonts());
        let home = dashboard::sample_state();
        let bytes = encode(&ToDevice::State(home));
        let now = UtcMillis(home_now(&bytes) + (9 * 60 + 41) * 60_000);
        let image = Window::new().render(&bytes, false, now).unwrap();
        // Above the bottom margin: the gallery's sample has a battery, which this client has not.
        let above = render::Rect::new(0, 0, 1872, 1372);
        let gallery = Image::of(&crate::draw(ui::View::Dashboard));
        assert!(image.crop(above) == gallery.crop(above));
    }

    #[test]
    fn open_then_close_gives_back_the_dashboard() {
        assert!(crate::install_fonts());
        let home = dashboard::sample_state();
        let bytes = encode(&ToDevice::State(home));
        let now = UtcMillis(home_now(&bytes) + (9 * 60 + 41) * 60_000);
        let mut window = Window::new();
        let dashboard = window.render(&bytes, false, now).unwrap();
        let centre = |r: render::Rect| (r.x + r.w / 2, r.y + r.h / 2);

        let controls = ui::controls(&window.app);
        assert_eq!(controls.len(), 1, "{controls:?}");
        let (x, y) = centre(controls[0].drawn);
        window.click(x, y);
        let page = window.render(&bytes, false, now).unwrap();
        assert_eq!(window.pages.page(), Some(PageKind::Calendar { slot: 2 }));
        assert!(
            REFRESH.swap(false, Ordering::AcqRel),
            "opening asks for a refresh"
        );
        assert!(page != dashboard);

        // Close is the page's only control.
        let controls = ui::controls(&window.app);
        assert_eq!(controls.len(), 1, "{controls:?}");
        let (x, y) = centre(controls[0].drawn);
        window.click(x, y);
        let back = window.render(&bytes, false, now).unwrap();
        assert_eq!(window.pages.page(), None);
        assert!(back == dashboard);
    }

    #[test]
    fn clicks_are_lines_of_two_pixels() {
        let (to, from) = channel();
        read_clicks("10 20\nnope\n1 2 3\n 7   9 \n70000 1\n".as_bytes(), &to);
        drop(to);
        let got: Vec<_> = from.iter().collect();
        assert_eq!(got, [(10, 20), (7, 9)]);
    }

    /// The state's own time, the sample's origin.
    fn home_now(bytes: &[u8]) -> i64 {
        let Ok(Read::Message(ToDevice::State(state))) = decode::<ToDevice>(bytes) else {
            panic!("not a state");
        };
        state.context.now.0
    }

    #[test]
    fn a_picture_is_written_only_when_it_changed() {
        let dir = std::env::temp_dir().join(format!("desktop-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("live.png");
        let mut output = Output::new(path.clone());
        let white = Image::white(8, 8);
        let grey = Image {
            grey: vec![128; 16],
            ..Image::white(4, 4)
        };
        output
            .put(white.clone(), UtcMillis(0), Cause::State)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        output.put(white, UtcMillis(60_000), Cause::Minute).unwrap();
        assert!(!path.exists(), "the same picture is not written again");
        output.put(grey, UtcMillis(120_000), Cause::Minute).unwrap();
        assert!(path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_add_on_is_offline_after_half_an_hour_of_failed_attempts() {
        let reach = Reach::new();
        let start = reach.start;
        let at = |s| start + Duration::from_secs(s);
        assert!(!reach.offline(at(3600)));
        assert!(reach.failed(at(10)));
        assert!(!reach.failed(at(20)));
        assert!(!reach.offline(at(10 + 30 * 60 - 1)));
        assert!(reach.offline(at(10 + 30 * 60)));
        assert!(reach.reached());
        assert!(!reach.offline(at(10 + 30 * 60)));
        assert!(!reach.reached());
    }

    #[test]
    fn the_time_is_the_utc_day() {
        assert_eq!(utc(UtcMillis(86_400_000 + 3_723_000)), "01:02:03 UTC");
    }
}

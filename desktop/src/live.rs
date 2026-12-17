//! `desktop live`: the dashboard as the panel draws it, from the add-on's own states, written
//! to a PNG. The client connects as a device does, through the link crate, and draws with the
//! firmware's UI code and the Mac's clock. It takes no updates.

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use golden::{Image, write_png};
use link::{Change, Feed, Idle, Link, Settings, Timing};
use protocol::{
    AppSlot, Held, Id, Read, Report, Secret, SlotState, ToDevice, Using, UtcMillis, Why, decode,
};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;
use ui::clock::Widest;
use ui::dashboard::{self, Seen};
use ui::weather_widget::Shown;

/// The port the add-on listens on.
const DEFAULT_PORT: u16 = 8766;
/// The device name the add-on sees.
const DEFAULT_NAME: &str = "inkdash-desktop";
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
    let settings = Settings {
        host: args.host,
        port: args.port,
        token,
        pin: None,
        device: args.name,
        firmware: format!("desktop-{}", env!("CARGO_PKG_VERSION")),
    };
    std::thread::Builder::new()
        .name("link".into())
        .spawn(move || hold(&settings, &states))
        .expect("the link thread starts");
    match watch(&heard, &mut Output::new(args.out)) {
        Ok(never) => match never {},
        Err(problem) => {
            eprintln!("desktop: {problem}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str =
    "desktop live --host <host> --options <file> [--port <port>] [--name <name>] [--out <file>]";

/// What the command line says.
#[derive(Debug, PartialEq, Eq)]
struct Args {
    host: String,
    port: u16,
    name: String,
    /// The JSON file with the add-on's `device_token`.
    options: PathBuf,
    out: PathBuf,
}

impl Args {
    /// The arguments after `live`.
    fn parse(args: &[String]) -> Result<Args, String> {
        let (mut host, mut port, mut name, mut options, mut out) =
            (None, DEFAULT_PORT, DEFAULT_NAME.to_string(), None, None);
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
                "--name" => name = value()?,
                "--options" => options = Some(PathBuf::from(value()?)),
                "--out" => out = Some(PathBuf::from(value()?)),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(Args {
            host: host.ok_or("--host is needed")?,
            port,
            name,
            options: options.ok_or("--options is needed")?,
            out: out.unwrap_or_else(|| PathBuf::from("out/live.png")),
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

/// Draws on the main thread, whenever a state comes from the link thread and at each minute's
/// start. Returns only with an error.
fn watch(
    heard: &Receiver<Vec<u8>>,
    output: &mut Output,
) -> Result<std::convert::Infallible, String> {
    let mut window = Window::new();
    let mut state: Option<Vec<u8>> = None;
    loop {
        let (bytes, cause) = match &state {
            None => (heard.recv().ok(), Cause::State),
            Some(_) => {
                let now = now();
                let wait = dashboard::wait_until(now.seconds().next_minute(), now);
                match heard.recv_timeout(wait) {
                    Ok(bytes) => (Some(bytes), Cause::State),
                    Err(RecvTimeoutError::Timeout) => (state.take(), Cause::Minute),
                    Err(RecvTimeoutError::Disconnected) => (None, Cause::State),
                }
            }
        };
        let Some(bytes) = bytes else {
            return Err("the link thread ended".into());
        };
        let now = now();
        match window.render(&bytes, now) {
            Some(image) => output
                .put(image, now, cause)
                .map_err(|e| format!("{}: {e}", output.path.display()))?,
            None => log::warn!("a state frame that is not a state"),
        }
        state = Some(bytes);
    }
}

/// What made a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// The add-on sent a state.
    State,
    /// A new minute began.
    Minute,
}

impl std::fmt::Display for Cause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Cause::State => "state",
            Cause::Minute => "minute",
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
}

impl Window {
    fn new() -> Window {
        let (surface, app) = Surface::new(E1003, ui::app);
        app.show().expect("the window shows");
        let widest = Widest::new(app.measure_clock_digits());
        Window {
            surface,
            app,
            widest,
            weather: Shown::new(),
        }
    }

    /// The dashboard for the state frame `bytes` at `now`; none when the frame is not a state.
    fn render(&mut self, bytes: &[u8], now: UtcMillis) -> Option<Image> {
        let Ok(Read::Message(ToDevice::State(state))) = decode::<ToDevice>(bytes) else {
            return None;
        };
        let seen = Seen {
            state: Some(&state),
            now: Some(now),
            offline: false,
            updating: false,
        };
        dashboard::show(&self.app, &seen, &mut self.widest, &mut self.weather);
        let cut = ui::cuts(&self.app);
        let frame = self.surface.render(&Zones {
            pictures: &[],
            cut: &cut,
        });
        Some(Image::of(&frame))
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

    /// Writes `image` unless it is the one already written, and says so at info.
    fn put(&mut self, image: Image, at: UtcMillis, cause: Cause) -> io::Result<()> {
        if self.last.as_ref() == Some(&image) {
            log::trace!("{cause}: the picture is unchanged");
            return Ok(());
        }
        // Written beside the file and moved over it, so a viewer never sees half a picture.
        let part = self.path.with_extension("part.png");
        write_png(&part, &image)?;
        std::fs::rename(&part, &self.path)?;
        log::info!("wrote {} at {}: {cause}", self.path.display(), utc(at));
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
fn hold(settings: &Settings, states: &Sender<Vec<u8>>) -> ! {
    let timing = Timing::default();
    let failing = std::cell::Cell::new(false);
    let connect = |s: &Settings| {
        link::plain(s, &timing)
            .inspect(|_| {
                if failing.replace(false) {
                    log::info!("link connected again");
                }
            })
            .inspect_err(|e| {
                // The kind only: the host is not logged.
                if !failing.replace(true) {
                    log::warn!("link connect failed: {:?}; trying again", e.kind());
                }
            })
    };
    let sink = |change: Change, link: &Link| match change {
        Change::State => {
            // The receiver ends with the process.
            let _ = states.send(link.state_bytes().to_vec());
        }
        Change::Connected => log::info!("link connected"),
        Change::Status(status) => log::info!("link {status:?}"),
        Change::Time | Change::Heard => {}
    };
    link::run(
        settings,
        &timing,
        connect,
        || Some(report()),
        || None,
        // An offer the device may not start on waits for ever.
        Idle,
        Feed::off(),
        sink,
        Link::new(STATE_BYTES),
    )
}

/// What the add-on's log shows of this client. The app id spells `inkdash-desktop` in hex and
/// the slot waits for confirmation, so the add-on sends no image.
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
    fn the_arguments_default_the_port_the_name_and_the_file() {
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
                name: "inkdash-desktop".into(),
                options: "o.json".into(),
                out: "out/live.png".into(),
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
        // `Idle` says a pending app waits, so no offer starts and no image is pulled.
        assert!(!may_start(Idle.facts()));
        assert_eq!(report().state, SlotState::Pending);
    }

    #[test]
    fn a_state_renders_as_the_sample_page_draws_it() {
        assert!(crate::install_fonts());
        let home = dashboard::sample_state();
        let bytes = encode(&ToDevice::State(home));
        let now = UtcMillis(home_now(&bytes) + (9 * 60 + 41) * 60_000);
        let image = Window::new().render(&bytes, now).unwrap();

        let (surface, app) = Surface::new(E1003, ui::app);
        dashboard::show_sample(&app);
        app.show().unwrap();
        let cut = ui::cuts(&app);
        let sample = surface.render(&Zones {
            pictures: &[],
            cut: &cut,
        });
        assert!(image == Image::of(&sample));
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
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/desktop-live-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("live.png");
        let _ = std::fs::remove_file(&path);
        let mut output = Output::new(path.clone());
        let (white, grey) = (Image::white(8, 8), Image::white(4, 4));
        output
            .put(white.clone(), UtcMillis(0), Cause::State)
            .unwrap();
        let first = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::remove_file(&path).unwrap();
        output.put(white, UtcMillis(60_000), Cause::Minute).unwrap();
        assert!(!path.exists(), "the same picture is not written again");
        output.put(grey, UtcMillis(120_000), Cause::Minute).unwrap();
        assert!(path.exists());
        assert!(std::fs::metadata(&path).unwrap().modified().unwrap() >= first);
    }

    #[test]
    fn the_time_is_the_utc_day() {
        assert_eq!(utc(UtcMillis(86_400_000 + 3_723_000)), "01:02:03 UTC");
    }
}

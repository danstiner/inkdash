use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use ppk2::protocol::{USB_PID, USB_VID};
use ppk2::record::{Capture, Writer, capture};
use ppk2::report::{offset_from_rise, parse_phases, report};
use ppk2::session::{Mode, Ppk2};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Parser)]
#[command(about = "Capture from a Nordic PPK2 and report energy per phase")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List USB serial ports with the PPK2's VID and PID, without opening them.
    /// The PPK2 shows two; the data port is usually the one with the higher
    /// interface number (the second to appear).
    List,
    /// Record samples to a file until Ctrl-C or the given time.
    Record {
        /// The PPK2's data port, from `list`. There is no default.
        #[arg(long)]
        port: String,
        /// Source voltage in millivolts (the battery's: 3700 to 4200). With
        /// --ammeter it is only recorded and used in the calibration.
        #[arg(long, default_value_t = 3700)]
        mv: u16,
        /// Measure in series with a supply the PPK2 does not provide.
        #[arg(long)]
        ammeter: bool,
        /// Stop after this many seconds; without it, run until Ctrl-C.
        #[arg(long)]
        seconds: Option<f64>,
        /// Samples averaged into each stored record (must divide 100000).
        #[arg(long, default_value_t = 10)]
        decimate: u32,
        /// Output file.
        #[arg(long)]
        out: PathBuf,
    },
    /// Report energy per phase from a capture.
    Report {
        capture: PathBuf,
        /// Phase file: lines of `start_ms end_ms name` in device time.
        #[arg(long)]
        phases: Option<PathBuf>,
        /// Milliseconds to add to device time to get capture time.
        #[arg(long, conflicts_with_all = ["marker_ms", "rise_ua"])]
        offset_ms: Option<f64>,
        /// Device time of a current step the capture can see (with --rise-ua).
        #[arg(long, requires = "rise_ua")]
        marker_ms: Option<f64>,
        /// Current in uA; the first rise through it is the marker's moment.
        #[arg(long, requires = "marker_ms")]
        rise_ua: Option<f32>,
        /// Battery capacity for the runtime estimate.
        #[arg(long, default_value_t = 3000.0)]
        capacity_mah: f64,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::List => list(),
        Command::Record {
            port,
            mv,
            ammeter,
            seconds,
            decimate,
            out,
        } => {
            let mode = if ammeter { Mode::Ammeter } else { Mode::Source };
            record(&port, mv, mode, seconds, decimate, &out)
        }
        Command::Report {
            capture,
            phases,
            offset_ms,
            marker_ms,
            rise_ua,
            capacity_mah,
        } => {
            let cap = Capture::read(
                File::open(&capture).with_context(|| capture.display().to_string())?,
            )?;
            let phases = match phases {
                Some(p) => parse_phases(
                    &std::fs::read_to_string(&p).with_context(|| p.display().to_string())?,
                )?,
                None => vec![],
            };
            let offset = match (offset_ms, marker_ms, rise_ua) {
                (Some(o), ..) => o,
                (None, Some(m), Some(u)) => offset_from_rise(&cap, u, m)?,
                _ => 0.0,
            };
            print!("{}", report(&cap, &phases, offset, capacity_mah).render());
            Ok(())
        }
    }
}

fn list() -> Result<()> {
    let mut found = false;
    for p in serialport::available_ports()? {
        if let serialport::SerialPortType::UsbPort(u) = &p.port_type
            && u.vid == USB_VID
            && u.pid == USB_PID
        {
            found = true;
            println!(
                "{}  serial {}",
                p.port_name,
                u.serial_number.as_deref().unwrap_or("-")
            );
        }
    }
    if !found {
        bail!("no USB serial port with {USB_VID:04x}:{USB_PID:04x}");
    }
    Ok(())
}

fn record(
    port: &str,
    mv: u16,
    mode: Mode,
    seconds: Option<f64>,
    decimate: u32,
    out: &PathBuf,
) -> Result<()> {
    let port = serialport::new(port, 115_200)
        .timeout(Duration::from_millis(500))
        .open()
        .with_context(|| format!("opening {port}"))?;
    let mut ppk2 = Ppk2::open(port, mv)?;
    let mut writer = Writer::new(BufWriter::new(File::create(out)?), decimate, u32::from(mv))?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;
    ppk2.start(mode)?;
    let result = capture(&mut ppk2, &mut writer, seconds, &stop);
    // Always stop (and switch the DUT off in source mode), even after a failed capture.
    let stopped = ppk2.stop(mode);
    writer.finish()?;
    let records = result?;
    stopped?;
    eprintln!("wrote {records} records to {}", out.display());
    Ok(())
}

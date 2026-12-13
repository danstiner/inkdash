//! Offering images on `/live`: what to send a device after its report, and the chunks it asks
//! for. [`Session`] is one connection's side of it and does no I/O, so the server only moves
//! frames; [`crate::offer::decide`] says what to offer.
//!
//! One offer is in flight at a time: nothing is offered again until the device's `Outcome`
//! arrives or the connection ends. What a device refused or failed, and an app it came back
//! without, are remembered by device name, up to a few dozen devices, so nothing is offered
//! twice. Logs name the device by its hello and never a host, address or token.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use protocol::{
    CHUNK, Chunk, FromDevice, Id, Kind, Outcome, Read, Report, ToDevice, Verdict, Want, decode,
    encode, encode_into,
};

use crate::offer::{Decision, History, Updates, decide};
use crate::release::{Image, Release};

/// The most devices remembered. A device is named by its hello, so past this the memory is
/// dropped rather than grown.
const DEVICES_MAX: usize = 64;

/// Room for a chunk's envelope: the versions, type, kind, index and byte string header.
const ENVELOPE: usize = 32;

/// What the add-on has to offer, and what it remembers of each device.
pub struct Offering {
    release: Release,
    language: String,
    updates: Updates,
    devices: Mutex<HashMap<String, Device>>,
}

#[derive(Default)]
struct Device {
    history: History,
    /// The app written on its last connection; its next report shows whether it took.
    wrote: Option<Id>,
}

impl Offering {
    pub fn new(release: Release, language: String, updates: Updates) -> Offering {
        Offering {
            release,
            language,
            updates,
            devices: Mutex::new(HashMap::new()),
        }
    }

    fn with<T>(&self, device: &str, f: impl FnOnce(&mut Device) -> T) -> T {
        let mut devices = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
        if devices.len() >= DEVICES_MAX && !devices.contains_key(device) {
            devices.clear();
        }
        f(devices.entry(device.to_owned()).or_default())
    }
}

/// What the server does with a frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    Send(Vec<u8>),
    /// Close the connection.
    End,
}

struct Flight<'a> {
    image: &'a Image,
    since: Instant,
}

/// One connection.
pub struct Session<'a> {
    offering: &'a Offering,
    device: &'a str,
    report: Option<Report>,
    flight: Option<Flight<'a>>,
    /// An image was written on this connection; the device restarts, so nothing more is offered.
    done: bool,
}

fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::App => "app",
        Kind::Locale => "pack",
    }
}

impl<'a> Session<'a> {
    pub fn new(offering: &'a Offering, device: &'a str) -> Session<'a> {
        Session {
            offering,
            device,
            report: None,
            flight: None,
            done: false,
        }
    }

    /// A binary frame from the device, heard at `now`.
    pub fn heard(&mut self, frame: &[u8], now: Instant) -> Reply {
        match decode::<FromDevice>(frame) {
            Ok(Read::Message(FromDevice::Report(report))) => self.reported(report),
            Ok(Read::Message(FromDevice::Want(want))) => self.wanted(want),
            Ok(Read::Message(FromDevice::Outcome(outcome))) => self.finished(outcome, now),
            _ => {
                log::debug!(
                    "update: {} sent a frame that is not for updates",
                    self.device
                );
                Reply::Nothing
            }
        }
    }

    fn reported(&mut self, report: Report) -> Reply {
        if !self.done {
            self.offering.with(self.device, |d| {
                if let Some(id) = d.wrote.take()
                    && report.app != id
                {
                    log::info!("update: {} came back without app {id}", self.device);
                    d.history.avoid(id);
                }
            });
        }
        self.report = Some(report);
        self.next(Instant::now())
    }

    /// Offers what comes next, unless an offer is in flight or an image was just written.
    fn next(&mut self, now: Instant) -> Reply {
        let o = self.offering;
        if self.flight.is_some() || self.done {
            return Reply::Nothing;
        }
        let image = o.with(self.device, |d| {
            match decide(
                self.report.as_ref(),
                &o.release,
                &o.language,
                o.updates,
                &d.history,
            ) {
                Decision::Offer(image) => Some(image),
                Decision::Nothing(_) => None,
            }
        });
        let Some(image) = image else {
            return Reply::Nothing;
        };
        let offer = image.offer;
        log::info!(
            "update: offering {} {} {}, {} bytes",
            self.device,
            label(offer.kind),
            offer.id,
            offer.size
        );
        self.flight = Some(Flight { image, since: now });
        Reply::Send(encode(&ToDevice::Offer(offer)))
    }

    fn wanted(&mut self, want: Want) -> Reply {
        let Some(Flight { image, .. }) = &self.flight else {
            log::debug!("update: {} asked for a chunk with no offer", self.device);
            return Reply::Nothing;
        };
        let offer = image.offer;
        let start = u64::from(want.index) * u64::from(CHUNK);
        if want.kind != offer.kind || start >= u64::from(offer.size) {
            log::warn!(
                "update: {} asked for chunk {} of {} {}; ending the connection",
                self.device,
                want.index,
                label(offer.kind),
                offer.id
            );
            self.flight = None;
            self.offering
                .with(self.device, |d| d.history.avoid(offer.id));
            return Reply::End;
        }
        // `start` is below `size`, a `u32`.
        let start = start as usize;
        let data = &image.bytes[start..image.bytes.len().min(start + CHUNK as usize)];
        // One allocation per chunk: the frame, which the WebSocket then owns.
        let mut frame = vec![0; data.len() + ENVELOPE];
        let chunk = ToDevice::Chunk(Chunk {
            kind: want.kind,
            index: want.index,
            data,
        });
        let n = encode_into(&chunk, &mut frame).expect("a chunk fits its envelope");
        frame.truncate(n);
        Reply::Send(frame)
    }

    fn finished(&mut self, outcome: Outcome, now: Instant) -> Reply {
        let Some(flight) = self
            .flight
            .take_if(|f| f.image.offer.kind == outcome.kind && f.image.offer.id == outcome.id)
        else {
            log::debug!("update: {} sent an outcome for no offer", self.device);
            return Reply::Nothing;
        };
        let (kind, id) = (outcome.kind, outcome.id);
        match outcome.verdict {
            Verdict::Written => {
                let ms = now.saturating_duration_since(flight.since).as_millis();
                let restarts = if kind == Kind::App {
                    " and restarts"
                } else {
                    ""
                };
                log::info!(
                    "update: {} took {} {id} in {ms} ms{restarts}",
                    self.device,
                    label(kind)
                );
                self.done = true;
                if kind == Kind::App {
                    self.offering.with(self.device, |d| d.wrote = Some(id));
                }
                return Reply::Nothing;
            }
            Verdict::Refused(reason) => {
                log::info!(
                    "update: {} refused {} {id}: {reason:?}",
                    self.device,
                    label(kind)
                );
            }
            Verdict::Failed(reason) => {
                log::warn!(
                    "update: {} failed {} {id}: {reason:?}",
                    self.device,
                    label(kind)
                );
            }
        }
        self.offering.with(self.device, |d| d.history.avoid(id));
        self.next(now)
    }
}

//! Offering images on `/live`: what to send a device after its report, and the chunks it asks
//! for. [`Session`] is one connection's side of it and does no I/O, so the server only moves
//! frames; [`crate::offer::decide`] says what to offer.
//!
//! One offer stands per connection until the device's `Outcome` or the close; the device takes
//! it when its own conditions allow, by sending its first `Want`, and may wait as long as it
//! likes. After an `Outcome` the next image is offered. Only an image the device found bad
//! (it did not verify, was not this image, project or signed, or was unreadable), and an app it
//! came back without, are remembered by device name, up to a few dozen devices. A refusal or a
//! failed transfer is not: the image is skipped for the rest of that connection and offered
//! again on the next.
//! Logs name the device by its hello and never a host, address or token.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use protocol::{
    CHUNK, Chunk, FromDevice, Held, Id, Kind, Outcome, Read, Reason, Report, SlotState, ToDevice,
    Using, Verdict, Want, decode, encode, encode_into,
};

use crate::offer::{Decision, History, Updates, Why, decide, pick};
use crate::release::{Image, Release};

/// The most devices remembered. A device is named by its hello, so past this one entry goes to
/// make room, never one holding an app just written, and nothing grows.
const DEVICES_MAX: usize = 64;

/// The most reasons for offering nothing that are logged once and remembered as logged.
const TOLD_MAX: usize = 2 * DEVICES_MAX;

/// How many times a pack is offered to a device in an update boot before the add-on gives up on
/// it: an update that keeps starting and not finishing is something the add-on cannot fix.
const PACK_TRIES: u8 = 3;

/// Room for a chunk's envelope: the versions, type, kind, index and byte string header.
const ENVELOPE: usize = 32;

/// What the add-on has to offer, and what it remembers of each device.
pub struct Offering {
    release: Release,
    language: String,
    updates: Updates,
    devices: Mutex<HashMap<String, Device>>,
    /// The reasons already logged for a device, so a worth-noting one is logged once.
    told: Mutex<Vec<(String, Why)>>,
}

/// What is remembered of a device. A device with nothing to remember has no entry.
#[derive(Default)]
struct Device {
    history: History,
    /// The app written on its last connection, until a report shows it confirmed or gone: a
    /// pending app that is not confirmed rolls back, and must not be offered again.
    wrote: Option<Id>,
    /// The pack last offered to the device in an update boot, and how many times, until it is
    /// written or the device's report shows it in the partition.
    tries: Option<(Id, u8)>,
}

impl Device {
    fn is_empty(&self) -> bool {
        self.history.is_empty() && self.wrote.is_none() && self.tries.is_none()
    }
}

impl Offering {
    pub fn new(release: Release, language: String, updates: Updates) -> Offering {
        Offering {
            release,
            language,
            updates,
            devices: Mutex::new(HashMap::new()),
            told: Mutex::new(Vec::new()),
        }
    }

    fn read<T>(&self, device: &str, f: impl FnOnce(&Device) -> T) -> T {
        let devices = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
        match devices.get(device) {
            Some(d) => f(d),
            None => f(&Device::default()),
        }
    }

    /// Changes what is remembered of `device`. An entry is taken only while there is something
    /// to remember, and at the cap one without a written app makes room.
    fn change(&self, device: &str, f: impl FnOnce(&mut Device)) {
        let mut devices = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
        let mut d = devices.remove(device).unwrap_or_default();
        f(&mut d);
        if d.is_empty() {
            return;
        }
        if devices.len() >= DEVICES_MAX {
            let Some(victim) = devices
                .iter()
                .find_map(|(name, d)| d.wrote.is_none().then(|| name.clone()))
            else {
                log::warn!(
                    "update: {DEVICES_MAX} devices are mid-update; not remembering {device}"
                );
                return;
            };
            devices.remove(&victim);
        }
        devices.insert(device.to_owned(), d);
    }

    /// Logs why nothing is offered to `device`: what needs attention once, the rest quietly.
    fn explain(&self, device: &str, why: Why) {
        match why {
            Why::Unusable(_) | Why::NoPack => {
                let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
                if told.iter().any(|(d, w)| d == device && *w == why) {
                    return;
                }
                if told.len() == TOLD_MAX {
                    told.remove(0);
                }
                told.push((device.to_owned(), why));
                if matches!(why, Why::NoPack) {
                    log::warn!("update: {device}: {why}");
                } else {
                    log::error!("update: {device}: {why}");
                }
            }
            Why::Avoided(_) | Why::AppDiffers => log::debug!("update: {device}: {why}"),
            Why::NoReport | Why::Off | Why::UpToDate | Why::NotSettled => {
                log::trace!("update: {device}: {why}");
            }
        }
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
    /// When the device's first `Want` came; the transfer's clock starts there, not at the offer.
    since: Option<Instant>,
    progress: Progress,
}

/// The tens of percent of an image already logged as sent, so each is logged once.
#[derive(Default)]
struct Progress {
    told: u64,
}

impl Progress {
    /// The percentage to log when `sent` of `size` bytes crosses a ten not yet logged (10 to 90),
    /// the highest one crossed. The end is logged separately.
    fn crossed(&mut self, sent: u64, size: u64) -> Option<u64> {
        let tens = (sent * 10).checked_div(size)?;
        if tens <= self.told || tens >= 10 {
            return None;
        }
        self.told = tens;
        Some(tens * 10)
    }
}

/// One connection.
pub struct Session<'a> {
    offering: &'a Offering,
    device: &'a str,
    report: Option<Report>,
    flight: Option<Flight<'a>>,
    /// Images the device refused on this connection; they are offered again on the next.
    refused: Vec<Id>,
    /// An image was written on this connection; the device restarts, so nothing more is offered.
    done: bool,
    /// A try was counted on this connection: an update boot spends one, however many offers.
    counted: bool,
}

/// Whether a failure says the image is bad for this device, so it is not offered again, rather
/// than that the transfer went wrong.
fn is_image_fault(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::Verify
            | Reason::WrongId
            | Reason::WrongProject
            | Reason::Unsigned
            | Reason::Unreadable
    )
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
            refused: Vec::new(),
            done: false,
            counted: false,
        }
    }

    /// A binary frame from the device, heard at `now`.
    pub fn heard(&mut self, frame: &[u8], now: Instant) -> Reply {
        match decode::<FromDevice>(frame) {
            Ok(Read::Message(FromDevice::Report(report))) => self.reported(report),
            Ok(Read::Message(FromDevice::Want(want))) => self.wanted(want, now),
            Ok(Read::Message(FromDevice::Outcome(outcome))) => self.finished(outcome, now),
            Ok(Read::Message(FromDevice::Log(_))) => Reply::Nothing,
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
        // A pack that is in the partition is done with, whether or not its outcome got here.
        if let Held::Header { id, .. } = report.locale {
            self.offering.change(self.device, |d| {
                if d.tries.is_some_and(|(tried, _)| tried == id) {
                    d.tries = None;
                }
            });
        }
        if !self.done {
            self.offering.change(self.device, |d| {
                let Some(id) = d.wrote else { return };
                if report.app != id {
                    log::info!("update: {} came back without app {id}", self.device);
                    d.history.avoid(id);
                    d.wrote = None;
                } else if report.state != SlotState::Pending {
                    // Confirmed, or no rollback is possible: it took.
                    d.wrote = None;
                }
                // Still pending: it may yet roll back, so the next report decides.
            });
        }
        self.report = Some(report);
        self.next()
    }

    /// Whether the device is in an update boot, which is there to take a pack.
    fn updating(&self) -> bool {
        self.report
            .is_some_and(|r| r.using == Using::BuiltIn(protocol::Why::Updating))
    }

    /// Stops offering a pack that has been offered to this device in an update boot
    /// [`PACK_TRIES`] times without being written. One error line.
    fn give_up_on_a_stuck_pack(&self) {
        let o = self.offering;
        let Some(pack) = pick(&o.release, &o.language) else {
            return;
        };
        let id = pack.offer.id;
        o.change(self.device, |d| {
            if d.tries.is_some_and(|(tried, n)| tried == id && n >= PACK_TRIES) {
                log::error!(
                    "update: {}: pack {id} started {PACK_TRIES} times and did not finish; not offering it again",
                    self.device
                );
                d.history.avoid(id);
                d.tries = None;
            }
        });
    }

    /// Offers what comes next, unless an offer stands or an image was just written.
    fn next(&mut self) -> Reply {
        let o = self.offering;
        if self.flight.is_some() || self.done {
            return Reply::Nothing;
        }
        let updating = self.updating();
        if updating {
            self.give_up_on_a_stuck_pack();
        }
        let image = o.read(self.device, |d| {
            let mut history = d.history.clone();
            self.refused.iter().for_each(|&id| history.avoid(id));
            match decide(
                self.report.as_ref(),
                &o.release,
                &o.language,
                o.updates,
                &history,
            ) {
                Decision::Offer(image) => Some(image),
                Decision::Nothing(why) => {
                    o.explain(self.device, why);
                    None
                }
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
        if updating && offer.kind == Kind::Locale && !self.counted {
            self.counted = true;
            o.change(self.device, |d| {
                let n = match d.tries {
                    Some((tried, n)) if tried == offer.id => n + 1,
                    _ => 1,
                };
                d.tries = Some((offer.id, n));
            });
        }
        self.flight = Some(Flight {
            image,
            since: None,
            progress: Progress::default(),
        });
        Reply::Send(encode(&ToDevice::Offer(offer)))
    }

    fn wanted(&mut self, want: Want, now: Instant) -> Reply {
        let Some(Flight {
            image,
            since,
            progress,
        }) = &mut self.flight
        else {
            log::debug!("update: {} asked for a chunk with no offer", self.device);
            return Reply::Nothing;
        };
        let offer = image.offer;
        if since.is_none() {
            log::info!(
                "update: {} is taking {} {} ({} bytes)",
                self.device,
                label(offer.kind),
                offer.id,
                offer.size
            );
        }
        since.get_or_insert(now);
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
                .change(self.device, |d| d.history.avoid(offer.id));
            return Reply::End;
        }
        // `start` is below `size`, a `u32`.
        let start = start as usize;
        let end = image.bytes.len().min(start + CHUNK as usize);
        let data = &image.bytes[start..end];
        if let Some(percent) = progress.crossed(end as u64, u64::from(offer.size)) {
            log::info!(
                "update: {} has {percent}% of {} {}",
                self.device,
                label(offer.kind),
                offer.id
            );
        }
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
                let ms = flight
                    .since
                    .map_or(0, |since| now.saturating_duration_since(since).as_millis());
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
                    self.offering.change(self.device, |d| d.wrote = Some(id));
                } else {
                    self.offering.change(self.device, |d| d.tries = None);
                }
                return Reply::Nothing;
            }
            Verdict::Refused(reason) => {
                log::info!(
                    "update: {} refused {} {id}: {reason:?}",
                    self.device,
                    label(kind)
                );
                self.refused.push(id);
                return self.next();
            }
            Verdict::Failed(reason) => {
                log::warn!(
                    "update: {} failed {} {id}: {reason:?}",
                    self.device,
                    label(kind)
                );
                if is_image_fault(reason) {
                    self.offering.change(self.device, |d| d.history.avoid(id));
                } else {
                    // The transfer failed, not the image: skipped here, offered on the next.
                    self.refused.push(id);
                }
            }
        }
        self.next()
    }
}

#[cfg(test)]
mod tests {
    use protocol::{AppSlot, Held, Offer, Tag, Using};

    use super::*;

    const OLD: Id = Id::new([1; 16]);
    const NEW: Id = Id::new([2; 16]);
    const PACK: Id = Id::new([3; 16]);

    fn image(kind: Kind, id: Id) -> Image {
        Image {
            offer: Offer { kind, id, size: 1 },
            bytes: vec![0],
        }
    }

    fn offering(updates: Updates) -> Offering {
        let release = Release {
            app: image(Kind::App, NEW),
            version: "test".into(),
            packs: vec![(Tag::new("en").unwrap(), image(Kind::Locale, PACK))],
        };
        Offering::new(release, "en".into(), updates)
    }

    fn report(app: Id, state: SlotState) -> Report {
        Report {
            slot: AppSlot::Ota0,
            state,
            app,
            locale: Held::Empty,
            using: Using::BuiltIn(protocol::Why::NoPack),
        }
    }

    fn say(session: &mut Session<'_>, message: &FromDevice) -> Reply {
        session.heard(&encode(message), Instant::now())
    }

    fn offered(reply: &Reply) -> Option<Id> {
        let Reply::Send(frame) = reply else {
            return None;
        };
        match decode::<ToDevice>(frame) {
            Ok(Read::Message(ToDevice::Offer(o))) => Some(o.id),
            _ => None,
        }
    }

    #[test]
    fn progress_is_told_once_per_ten_percent() {
        let mut p = Progress::default();
        let told: Vec<Option<u64>> = (1..=20).map(|i| p.crossed(i * 5, 100)).collect();
        let some: Vec<u64> = told.iter().flatten().copied().collect();
        assert_eq!(some, [10, 20, 30, 40, 50, 60, 70, 80, 90]);
        assert_eq!(told[19], None, "the end is not told");
        // A resend of earlier bytes tells nothing.
        assert_eq!(p.crossed(30, 100), None);
    }

    #[test]
    fn a_tiny_image_tells_each_ten_at_most_once() {
        let mut p = Progress::default();
        assert_eq!(p.crossed(1, 3), Some(30));
        assert_eq!(p.crossed(2, 3), Some(60));
        assert_eq!(p.crossed(3, 3), None, "the end is not told");
        assert_eq!(Progress::default().crossed(1, 1), None);
        assert_eq!(Progress::default().crossed(0, 0), None);
    }

    fn outcome(kind: Kind, id: Id, verdict: Verdict) -> FromDevice<'static> {
        FromDevice::Outcome(Outcome { kind, id, verdict })
    }

    /// A connection that is offered the app, takes it and ends.
    fn write_app(o: &Offering) {
        let mut s = Session::new(o, "d");
        let r = say(
            &mut s,
            &FromDevice::Report(report(OLD, SlotState::Confirmed)),
        );
        assert_eq!(offered(&r), Some(NEW));
        say(&mut s, &outcome(Kind::App, NEW, Verdict::Written));
    }

    fn offer_to(o: &Offering, report: Report) -> Option<Id> {
        let mut s = Session::new(o, "d");
        offered(&say(&mut s, &FromDevice::Report(report)))
    }

    #[test]
    fn an_app_that_rolls_back_from_pending_is_not_offered_again() {
        let o = offering(Updates::All);
        write_app(&o);
        // It comes back on the new app, pending: nothing more to offer, and still remembered.
        let mut s = Session::new(&o, "d");
        let r = say(&mut s, &FromDevice::Report(report(NEW, SlotState::Pending)));
        assert_eq!(offered(&r), Some(PACK));
        // No confirmation in time: the bootloader rolls back and the device is on the old app.
        assert_eq!(offer_to(&o, report(OLD, SlotState::Confirmed)), Some(PACK));
        assert!(o.read("d", |d| d.history.avoids(NEW)), "the app is avoided");
    }

    #[test]
    fn a_confirmed_app_is_forgotten() {
        let o = offering(Updates::All);
        write_app(&o);
        let mut s = Session::new(&o, "d");
        say(&mut s, &FromDevice::Report(report(NEW, SlotState::Pending)));
        assert!(o.read("d", |d| d.wrote == Some(NEW)));
        say(
            &mut s,
            &FromDevice::Report(report(NEW, SlotState::Confirmed)),
        );
        assert!(
            o.devices.lock().unwrap().is_empty(),
            "nothing left to remember"
        );
        // A later rollback by another cause is no news of this app.
        assert_eq!(offer_to(&o, report(OLD, SlotState::Confirmed)), Some(NEW));
    }

    #[test]
    fn an_app_with_no_rollback_state_is_forgotten() {
        let o = offering(Updates::All);
        write_app(&o);
        offer_to(&o, report(NEW, SlotState::NoRollbackState));
        assert!(o.devices.lock().unwrap().is_empty());
    }

    #[test]
    fn only_a_bad_image_is_remembered_not_a_failed_transfer() {
        let transient = [
            Reason::TimedOut,
            Reason::Protocol,
            Reason::BadChunk,
            Reason::Flash,
        ];
        for reason in transient {
            let o = offering(Updates::Packs);
            let mut s = Session::new(&o, "d");
            let r = say(
                &mut s,
                &FromDevice::Report(report(NEW, SlotState::Confirmed)),
            );
            assert_eq!(offered(&r), Some(PACK));
            let r = say(
                &mut s,
                &outcome(Kind::Locale, PACK, Verdict::Failed(reason)),
            );
            assert_eq!(r, Reply::Nothing, "{reason:?}: skipped on this connection");
            assert!(o.devices.lock().unwrap().is_empty(), "{reason:?}");
            assert_eq!(
                offer_to(&o, report(NEW, SlotState::Confirmed)),
                Some(PACK),
                "{reason:?}: offered on the next"
            );
        }
        let faults = [
            Reason::Verify,
            Reason::WrongId,
            Reason::WrongProject,
            Reason::Unsigned,
            Reason::Unreadable,
        ];
        for reason in faults {
            let o = offering(Updates::Packs);
            let mut s = Session::new(&o, "d");
            say(
                &mut s,
                &FromDevice::Report(report(NEW, SlotState::Confirmed)),
            );
            say(
                &mut s,
                &outcome(Kind::Locale, PACK, Verdict::Failed(reason)),
            );
            assert_eq!(
                offer_to(&o, report(NEW, SlotState::Confirmed)),
                None,
                "{reason:?}: not offered again"
            );
        }
    }

    /// A device in an update boot, which has read nothing of its partition.
    fn updating_report() -> Report {
        Report {
            slot: AppSlot::Ota0,
            state: SlotState::Confirmed,
            app: NEW,
            locale: Held::Checking,
            using: Using::BuiltIn(protocol::Why::Updating),
        }
    }

    fn tries(o: &Offering) -> Option<(Id, u8)> {
        o.read("d", |d| d.tries)
    }

    #[test]
    fn a_pack_that_keeps_starting_and_not_finishing_is_offered_three_times() {
        let o = offering(Updates::Packs);
        for n in 1..=PACK_TRIES {
            // Each connection is an update boot that is offered the pack and then goes away.
            assert_eq!(offer_to(&o, updating_report()), Some(PACK), "try {n}");
            assert_eq!(tries(&o), Some((PACK, n)));
        }
        assert_eq!(offer_to(&o, updating_report()), None, "the fourth");
        assert!(o.read("d", |d| d.history.avoids(PACK)));
        assert_eq!(tries(&o), None);
        // And not in a normal boot either, where the device would only restart for it.
        assert_eq!(offer_to(&o, report(NEW, SlotState::Confirmed)), None);
    }

    #[test]
    fn a_failed_transfer_in_an_update_boot_is_a_try_too() {
        let o = offering(Updates::Packs);
        let mut s = Session::new(&o, "d");
        let r = say(&mut s, &FromDevice::Report(updating_report()));
        assert_eq!(offered(&r), Some(PACK));
        say(
            &mut s,
            &outcome(Kind::Locale, PACK, Verdict::Failed(Reason::TimedOut)),
        );
        assert_eq!(tries(&o), Some((PACK, 1)));
    }

    #[test]
    fn a_pack_that_is_written_is_forgotten() {
        let o = offering(Updates::Packs);
        for _ in 0..PACK_TRIES - 1 {
            offer_to(&o, updating_report());
        }
        let mut s = Session::new(&o, "d");
        say(&mut s, &FromDevice::Report(updating_report()));
        say(&mut s, &outcome(Kind::Locale, PACK, Verdict::Written));
        assert!(
            o.devices.lock().unwrap().is_empty(),
            "nothing left to remember"
        );
        // Nothing is offered on this connection after a write; the device restarts.
        assert_eq!(
            say(&mut s, &FromDevice::Report(updating_report())),
            Reply::Nothing
        );
    }

    #[test]
    fn a_pack_found_in_the_partition_is_forgotten_even_without_an_outcome() {
        let o = offering(Updates::Packs);
        offer_to(&o, updating_report());
        offer_to(&o, updating_report());
        assert_eq!(tries(&o), Some((PACK, 2)));
        let mut held = report(NEW, SlotState::Confirmed);
        held.locale = Held::Header {
            format: 1,
            tag: Tag::new("en").unwrap(),
            id: PACK,
        };
        held.using = Using::Pack;
        assert_eq!(offer_to(&o, held), None);
        assert_eq!(tries(&o), None);
    }

    #[test]
    fn a_refused_pack_in_an_update_boot_is_not_offered_again_on_the_connection() {
        let o = offering(Updates::Packs);
        let mut s = Session::new(&o, "d");
        say(&mut s, &FromDevice::Report(updating_report()));
        let r = say(
            &mut s,
            &outcome(Kind::Locale, PACK, Verdict::Refused(Reason::TooLarge)),
        );
        assert_eq!(r, Reply::Nothing);
    }

    #[test]
    fn a_device_with_nothing_to_remember_takes_no_slot() {
        let o = offering(Updates::All);
        for n in 0..3 * DEVICES_MAX {
            let name = format!("dev{n}");
            let mut s = Session::new(&o, &name);
            say(
                &mut s,
                &FromDevice::Report(report(OLD, SlotState::Confirmed)),
            );
        }
        assert!(o.devices.lock().unwrap().is_empty());
    }

    #[test]
    fn at_the_cap_one_entry_goes_and_a_written_app_stays() {
        let o = offering(Updates::All);
        o.change("keep", |d| d.wrote = Some(NEW));
        for n in 0..2 * DEVICES_MAX {
            o.change(&format!("dev{n}"), |d| d.history.avoid(OLD));
        }
        let devices = o.devices.lock().unwrap();
        assert_eq!(devices.len(), DEVICES_MAX);
        assert_eq!(devices["keep"].wrote, Some(NEW));
    }
}

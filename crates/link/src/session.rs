//! One connection to the add-on, from the finished handshake to its end: the report, the offer
//! that stands and the pull of it, and the pings.
//!
//! Like `rules`, a [`Session`] does no I/O and has no clock of its own. The caller passes in
//! what each read gave and a clock to ask, and sends what the step says. A pull is taken one
//! frame per step, so everything else a step does goes on between chunks.

use std::time::{Duration, Instant};

use protocol::{FromDevice, Offer, Reason, Report, Verdict};

use crate::client::Timing;
use crate::pull::{self, Began, Pace, Step, Target, Transfer};
use crate::start::{Facts, may_start};
use crate::{Change, Link};

/// A connection that is open.
pub struct Session {
    ping_every: Duration,
    pong_within: Duration,
    /// The report the add-on has, to send a changed one only.
    sent: Option<Report>,
    last_heard: Instant,
    /// When the ping went out that nothing has answered yet.
    pinged: Option<Instant>,
    /// The pull in flight, and when it began.
    pull: Option<(Transfer, Instant)>,
}

impl Session {
    /// The handshake finished at `now`. `report` goes out first.
    pub fn open(report: Option<Report>, timing: &Timing, now: Instant) -> (Session, Says) {
        let session = Session {
            ping_every: timing.ping_every,
            pong_within: timing.pong_within,
            sent: report,
            last_heard: now,
            pinged: None,
            pull: None,
        };
        let mut says = Says::default();
        if let Some(report) = report {
            says.push(FromDevice::Report(report));
        }
        (session, says)
    }

    /// One read's worth: the frame goes to the pull in flight or to `link`, an offer that stands
    /// is begun when `updates` allows, `changed` is asked for a report that differs from the one
    /// sent, and a quiet add-on is pinged. `Dead` when a ping went unanswered.
    ///
    /// `clock` is asked when the step starts, and again after the target has taken a chunk or
    /// got ready, which may take long: the wait for the next chunk runs from then.
    pub fn step(
        &mut self,
        event: Event<'_>,
        clock: &mut impl FnMut() -> Instant,
        changed: &mut impl FnMut() -> Option<Report>,
        updates: &mut impl Updates,
        link: &mut Link,
        sink: &mut impl FnMut(Change, &Link),
    ) -> Result<Says, Dead> {
        let now = clock();
        let mut says = Says::default();
        match event {
            Event::Frame(frame) => {
                self.alive(now);
                self.frame(frame, clock, updates, link, sink, &mut says);
            }
            Event::Alive => self.alive(now),
            Event::Silence => {}
        }
        if let Some(held) = link.take_conflict() {
            let failed = Verdict::Failed(Reason::Protocol);
            says.push(FromDevice::Outcome(pull::outcome(&held, failed)));
        }
        self.offer(clock, updates, link, &mut says);
        self.report(changed, &mut says);
        for change in link.tick(now) {
            sink(change, link);
        }
        self.ping(now, &mut says)?;
        Ok(says)
    }

    /// The connection ended: a pull in flight is aborted.
    pub fn close(&mut self, updates: &mut impl Updates) {
        if let Some((transfer, _)) = self.pull.take() {
            transfer.lost(updates.target());
            updates.updating(false);
        }
    }

    /// Any message counts as the add-on being alive.
    fn alive(&mut self, now: Instant) {
        self.last_heard = now;
        self.pinged = None;
    }

    /// A binary frame: a chunk is the pull's, and anything else is the dashboard's.
    fn frame(
        &mut self,
        frame: &[u8],
        clock: &mut impl FnMut() -> Instant,
        updates: &mut impl Updates,
        link: &mut Link,
        sink: &mut impl FnMut(Change, &Link),
        says: &mut Says,
    ) {
        let Some((transfer, _)) = self.pull.as_mut() else {
            return hear(frame, clock(), link, sink);
        };
        match transfer.heard(updates.target(), frame) {
            Step::Other => hear(frame, clock(), link, sink),
            Step::Next => says.push(FromDevice::Want(transfer.want(clock()))),
            Step::Ended(verdict) => self.ended(verdict, clock(), updates, link, says),
            // As outside a pull: the status is set and the session carries on. The target is
            // aborted and no outcome goes out, so the offer is dropped.
            Step::UpdateNeeded(_) => {
                log::info!("the add-on speaks a newer protocol; dropping its offer");
                for change in link.update_needed() {
                    sink(change, link);
                }
                sink(Change::Heard, link);
                self.dropped(updates, link);
            }
        }
    }

    /// The offer that stands: a pull in flight gives up on a chunk that is late, and one that has
    /// not begun begins when the facts allow.
    fn offer(
        &mut self,
        clock: &mut impl FnMut() -> Instant,
        updates: &mut impl Updates,
        link: &mut Link,
        says: &mut Says,
    ) {
        let now = clock();
        if let Some((transfer, _)) = self.pull.as_mut() {
            if let Some(verdict) = transfer.tick(updates.target(), now) {
                self.ended(verdict, now, updates, link, says);
            }
            return;
        }
        let Some(offer) = link.held() else {
            return;
        };
        let facts = updates.facts();
        if !may_start(facts) {
            return;
        }
        updates.updating(true);
        match Transfer::begin(updates.target(), &offer, facts, &Pace::default(), now) {
            Began::NotYet => updates.updating(false),
            Began::Ended(verdict) => {
                says.push(FromDevice::Outcome(pull::outcome(&offer, verdict)));
                log_verdict(&offer, verdict, clock().saturating_duration_since(now));
                self.dropped(updates, link);
            }
            Began::Started(mut transfer) => {
                says.push(FromDevice::Want(transfer.want(clock())));
                self.pull = Some((transfer, now));
            }
        }
    }

    /// The pull in flight has its verdict: the add-on is told, and nothing stands.
    fn ended(
        &mut self,
        verdict: Verdict,
        now: Instant,
        updates: &mut impl Updates,
        link: &mut Link,
        says: &mut Says,
    ) {
        if let Some((transfer, began)) = &self.pull {
            let offer = transfer.offer();
            says.push(FromDevice::Outcome(pull::outcome(offer, verdict)));
            log_verdict(offer, verdict, now.saturating_duration_since(*began));
        }
        self.dropped(updates, link);
    }

    /// Nothing stands and no pull is in flight.
    fn dropped(&mut self, updates: &mut impl Updates, link: &mut Link) {
        self.pull = None;
        link.release();
        updates.updating(false);
    }

    /// A report that differs from the one the add-on has is sent again.
    fn report(&mut self, changed: &mut impl FnMut() -> Option<Report>, says: &mut Says) {
        if let Some(now) = changed()
            && self.sent != Some(now)
        {
            says.push(FromDevice::Report(now));
            self.sent = Some(now);
        }
    }

    fn ping(&mut self, now: Instant, says: &mut Says) -> Result<(), Dead> {
        match self.pinged {
            Some(at) if now.saturating_duration_since(at) >= self.pong_within => return Err(Dead),
            Some(_) => {}
            None if now.saturating_duration_since(self.last_heard) >= self.ping_every => {
                says.ping = true;
                self.pinged = Some(now);
            }
            None => {}
        }
        Ok(())
    }
}

/// A frame for the dashboard: `link` reads it, and `sink` hears what changed.
fn hear(frame: &[u8], now: Instant, link: &mut Link, sink: &mut impl FnMut(Change, &Link)) {
    for change in link.heard(frame, now) {
        sink(change, link);
    }
    sink(Change::Heard, link);
}

fn log_verdict(offer: &Offer, verdict: Verdict, took: Duration) {
    match verdict {
        Verdict::Written => log::info!(
            "offer of {} bytes written in {} ms",
            offer.size,
            took.as_millis()
        ),
        Verdict::Refused(reason) => {
            log::info!("offer of {} bytes refused: {reason:?}", offer.size);
        }
        Verdict::Failed(reason) => {
            log::warn!("offer of {} bytes failed: {reason:?}", offer.size);
        }
    }
}

/// What one read of the connection gave.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    /// A binary frame.
    Frame(&'a [u8]),
    /// A ping, a pong or a text frame: the add-on is there, and said nothing to act on.
    Alive,
    /// Nothing arrived within the read's wait.
    Silence,
}

/// What a step asks the caller to send: the messages in order, then a ping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Says {
    messages: [Option<FromDevice>; Says::MOST],
    pub ping: bool,
}

impl Says {
    /// One about the offer (a `Want`, or an `Outcome`) and one report.
    const MOST: usize = 2;

    fn push(&mut self, message: FromDevice) {
        let Some(slot) = self.messages.iter_mut().find(|slot| slot.is_none()) else {
            unreachable!("a step says at most {} messages", Says::MOST);
        };
        *slot = Some(message);
    }

    pub fn messages(&self) -> impl Iterator<Item = FromDevice> + '_ {
        self.messages.iter().copied().flatten()
    }
}

/// Nothing answered a ping within `Timing::pong_within`: the session is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dead;

/// What the firmware gives a session for taking offered images.
pub trait Updates {
    type Target: Target;

    /// The facts that bear on starting, asked on each step while an offer stands and no pull
    /// is in flight.
    fn facts(&mut self) -> Facts;

    /// Where the offered image goes, asked at each step of a pull.
    fn target(&mut self) -> &mut Self::Target;

    /// A pull is about to begin (`true`), or has ended (`false`).
    fn updating(&mut self, _on: bool) {}
}

/// A device that takes no updates: a standing offer waits for ever.
pub struct Idle;

impl Updates for Idle {
    type Target = Idle;

    fn facts(&mut self) -> Facts {
        Facts { pending: true }
    }

    fn target(&mut self) -> &mut Idle {
        self
    }
}

/// Never written to: `Idle` never starts.
impl Target for Idle {
    fn begin(&mut self, _: &Offer) -> Result<(), crate::Begin> {
        Err(crate::Begin::Refused(Reason::Unsupported))
    }

    fn write(&mut self, _: u32, _: &[u8]) -> Result<(), crate::Fault> {
        Err(crate::Fault::Flash)
    }

    fn finish(&mut self) -> Result<(), crate::Fault> {
        Err(crate::Fault::Flash)
    }

    fn abort(&mut self) {}
}

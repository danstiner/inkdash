use std::time::{Duration, Instant};

use crate::bulk::Bulk;
use crate::{NOTE_EVERY, Note, Outbox, Streak, TimeBeacon};

use protocol::{Acted, Build, Context, DashState, Logged, Offer, Read, ToDevice, decode};

/// How long after a connection ends the add-on may stay unheard before it is `Lost`.
pub const GRACE: Duration = Duration::from_secs(5 * 60);

const RETRY_MAX: Duration = Duration::from_secs(60);
/// Failures after which the retry has reached `RETRY_MAX`.
const FAILURES_AT_MAX: u32 = 7;

/// How long to wait after `failures` failures in a row: 1 s, doubling, up to a minute. The Wi-Fi
/// join retries on the same schedule.
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.min(FAILURES_AT_MAX).saturating_sub(1)).min(RETRY_MAX)
}

/// What the device knows of the add-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NeverHeard,
    Online,
    /// The connection ended and nothing readable arrived within `GRACE`.
    Lost,
    /// The add-on speaks another major version.
    UpdateNeeded,
}

/// Something the caller should act on. Read the new state with `Link::state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The handshake finished: `Link::addon` is the add-on's build. The rules never return it;
    /// the client calls the sink with it.
    Connected,
    State,
    Status(Status),
    /// A state or a heartbeat carried the add-on's time: `Link::time_beacon` is fresh.
    Time,
    /// A binary frame the session loop read came in, whatever it held, and its other changes
    /// have been told. It says the add-on is in contact and nothing about time. Text frames,
    /// pings and pongs do not send it, and neither do the frames a pull takes for itself: its
    /// chunks and an offer that arrives mid-transfer. The rules never
    /// return it; the client calls the sink with it after the frame's own changes.
    Heard,
    /// The add-on answered an `Act`. The UI ends that pending; the state it holds is the truth.
    Acted(Acted),
    /// A cookbook or a recipe arrived, sent in answer to an `Act`: `Link::bulk` is its frame,
    /// held until the next one. It is read at this change.
    Bulk,
    /// A bulk message arrived that the buffer cannot hold: `Link::bulk` is now empty, so the UI
    /// never reads an earlier message as the answer.
    BulkRefused,
}

/// The changes one event caused: at most three, held without allocating.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes([Option<Change>; 3]);

impl Changes {
    fn push(&mut self, change: Change) {
        let free = self.0.iter_mut().find(|slot| slot.is_none());
        let slot = free.unwrap_or_else(|| panic!("no room for {change:?}"));
        *slot = Some(change);
    }

    pub fn is_empty(&self) -> bool {
        self.0[0].is_none()
    }

    pub fn contains(&self, change: Change) -> bool {
        self.0.contains(&Some(change))
    }

    pub fn iter(&self) -> impl Iterator<Item = Change> + '_ {
        self.0.iter().copied().flatten()
    }
}

impl IntoIterator for Changes {
    type Item = Change;
    type IntoIter = std::iter::Flatten<std::array::IntoIter<Option<Change>, 3>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter().flatten()
    }
}

/// The rules. It keeps the last state as bytes, in a buffer made once by `new`.
pub struct Link {
    status: Status,
    state: Vec<u8>,
    oversize_logged: bool,
    refusals: Streak,
    handshakes: Streak,
    unreadable: Streak,
    unknown: Streak,
    refused_bulk: Streak,
    /// The last context heard, and when.
    context: Option<(Context, Instant)>,
    failures: u32,
    /// When the connection ended, while that is not yet answered by a readable message.
    closed_at: Option<Instant>,
    /// The build the add-on named in the last handshake; empty before the first.
    addon: Build,
    /// The offer that stands: from its `Offer` until its `Outcome` or the close.
    held: Option<Offer>,
    /// The offer that stood when a second one came, until `take_conflict`.
    conflict: Option<Offer>,
    /// The add-on's last acknowledgement of log lines, until `take_logged`.
    logged: Option<Logged>,
    /// The last bulk message.
    bulk: Bulk,
    /// Where the UI's `Act`s wait for the session.
    outbox: Option<Outbox>,
}

impl Link {
    /// `capacity` is the most bytes one state frame may take.
    pub fn new(capacity: usize) -> Link {
        Link {
            status: Status::NeverHeard,
            state: Vec::with_capacity(capacity),
            oversize_logged: false,
            refusals: Streak::new(NOTE_EVERY),
            handshakes: Streak::new(NOTE_EVERY),
            unreadable: Streak::new(NOTE_EVERY),
            unknown: Streak::new(NOTE_EVERY),
            refused_bulk: Streak::new(NOTE_EVERY),
            context: None,
            failures: 0,
            closed_at: None,
            addon: Build::new("").0,
            held: None,
            conflict: None,
            logged: None,
            bulk: Bulk::new(0),
            outbox: None,
        }
    }

    /// Makes room for bulk messages of up to `capacity` bytes a frame; without it each is
    /// refused.
    pub fn with_bulk(mut self, capacity: usize) -> Link {
        self.bulk = Bulk::new(capacity);
        self
    }

    /// Has the session write what the UI puts in `outbox`.
    pub fn with_outbox(mut self, outbox: Outbox) -> Link {
        self.outbox = Some(outbox);
        self
    }

    /// The outbox the session serves, if one was given.
    pub fn outbox(&self) -> Option<&Outbox> {
        self.outbox.as_ref()
    }

    /// The last bulk message's frame, to decode as a `ToDevice`; empty before the first.
    pub fn bulk(&self) -> &[u8] {
        self.bulk.bytes()
    }

    /// A frame arrived. Unreadable bytes and unknown types change nothing, and neither
    /// does a state frame larger than the buffer; each is logged, rate-limited.
    pub fn heard(&mut self, frame: &[u8], now: Instant) -> Changes {
        let mut changes = Changes::default();
        let context = match decode::<ToDevice>(frame) {
            Ok(Read::Message(ToDevice::State(state))) => {
                if frame.len() > self.state.capacity() {
                    if !self.oversize_logged {
                        self.oversize_logged = true;
                        log::warn!(
                            "state frame of {} bytes is over the {} byte buffer; ignoring it",
                            frame.len(),
                            self.state.capacity()
                        );
                    }
                    return changes;
                }
                self.oversize_logged = false;
                // Only the layout, slots, locale, zone and timers count as a change: every
                // state carries a fresh `now`.
                let changed = self.state().is_none_or(|old| {
                    old.layout != state.layout
                        || old.slots != state.slots
                        || old.locale != state.locale
                        || old.kitchen != state.kitchen
                        || old.context.tz != state.context.tz
                });
                self.state.clear();
                self.state.extend_from_slice(frame);
                self.hear_context(state.context, now, &mut changes);
                self.go_online(&mut changes);
                if changed {
                    changes.push(Change::State);
                }
                return changes;
            }
            Ok(Read::Message(ToDevice::Heartbeat(context))) => context,
            Ok(Read::UpdateNeeded(_)) => {
                self.set_status(Status::UpdateNeeded, &mut changes);
                return changes;
            }
            // A chunk heard here is one no transfer wants: the link is ordered, so it is a late
            // answer to a request that timed out.
            Ok(Read::Message(ToDevice::Chunk(_))) => {
                log::debug!("dropped a chunk no transfer wants");
                return changes;
            }
            // An acknowledgement of log lines changes nothing the dashboard shows; the session
            // takes it.
            Ok(Read::Message(ToDevice::Logged(logged))) => {
                self.logged = Some(logged);
                return changes;
            }
            // An answer is the add-on speaking: contact, but no time.
            Ok(Read::Message(ToDevice::Acted(acted))) => {
                self.go_online(&mut changes);
                changes.push(Change::Acted(acted));
                return changes;
            }
            Ok(Read::Message(ToDevice::Cookbook(_) | ToDevice::Recipe(_))) => {
                self.go_online(&mut changes);
                if self.bulk.store(frame) {
                    if let Some(n) = self.refused_bulk.recovered() {
                        log::info!("bulk messages fit again, after {n} refused");
                    }
                    changes.push(Change::Bulk);
                } else {
                    self.bulk.clear();
                    match self.refused_bulk.failed(now) {
                        Some(Note::First) => log::warn!(
                            "bulk frame of {} bytes is over the {} byte buffer; refusing it",
                            frame.len(),
                            self.bulk.capacity()
                        ),
                        Some(still) => log::warn!("still refusing bulk frames, {still}"),
                        None => {}
                    }
                    changes.push(Change::BulkRefused);
                }
                return changes;
            }
            // An offer changes nothing the dashboard shows; the session acts on it.
            Ok(Read::Message(ToDevice::Offer(offer))) => {
                match self.held.take() {
                    None => self.held = Some(offer),
                    Some(held) => {
                        log::warn!(
                            "an offer of {} arrived while {} stood; dropping both",
                            offer.id,
                            held.id
                        );
                        self.conflict = Some(held);
                    }
                }
                return changes;
            }
            Ok(Read::Unknown) => {
                match self.unknown.failed(now) {
                    Some(Note::First) => log::warn!("ignored a frame of an unknown type"),
                    Some(still) => {
                        log::warn!("still ignoring frames of an unknown type, {still}")
                    }
                    None => {}
                }
                return changes;
            }
            Err(_) => {
                match self.unreadable.failed(now) {
                    Some(Note::First) => {
                        log::warn!(
                            "ignored a frame that could not be read ({} bytes)",
                            frame.len()
                        );
                    }
                    Some(still) => log::warn!("still ignoring unreadable frames, {still}"),
                    None => {}
                }
                return changes;
            }
        };
        self.hear_context(context, now, &mut changes);
        self.go_online(&mut changes);
        changes
    }

    /// Moves the time anchor to this message's and says `Time`. The link is one ordered
    /// connection and the add-on stamps each message as it sends it, so a time earlier than the
    /// last means the add-on's clock went back, and the device follows it.
    fn hear_context(&mut self, context: Context, now: Instant, changes: &mut Changes) {
        self.context = Some((context, now));
        changes.push(Change::Time);
    }

    /// A readable message ends the streaks of failures that stood in its way.
    fn recovered(&mut self) {
        if let Some(n) = self.refusals.recovered() {
            log::info!("the add-on accepts the device token again, after {n} refusals");
        }
        if let Some(n) = self.handshakes.recovered() {
            log::info!("handshakes work again, after {n} failures");
        }
    }

    fn go_online(&mut self, changes: &mut Changes) {
        self.recovered();
        self.failures = 0;
        self.closed_at = None;
        self.set_status(Status::Online, changes);
    }

    /// A newer protocol was heard where the link read it itself, as in a pull: the same
    /// status as when `heard` reads it.
    pub fn update_needed(&mut self) -> Changes {
        let mut changes = Changes::default();
        self.set_status(Status::UpdateNeeded, &mut changes);
        changes
    }

    fn set_status(&mut self, status: Status, changes: &mut Changes) {
        if self.status != status {
            self.status = status;
            changes.push(Change::Status(status));
        }
    }

    /// The handshake finished and the add-on named its build, which is empty when it did not.
    pub(crate) fn connected(&mut self, addon: Build) {
        self.addon = addon;
    }

    /// The add-on's build, as of the last connection.
    pub fn addon(&self) -> Build {
        self.addon
    }

    /// The add-on refused the token: wait the longest retry.
    pub fn refused(&mut self, now: Instant) {
        match self.refusals.failed(now) {
            Some(Note::First) => log::error!("the add-on refused the device token"),
            Some(still) => log::error!("the device token is still refused, {still}"),
            None => {}
        }
        self.failures = FAILURES_AT_MAX;
        self.ended(now);
    }

    /// The handshake failed for a reason other than a refused token. `what` has no host and
    /// no token.
    pub(crate) fn handshake_failed(&mut self, what: std::fmt::Arguments<'_>, now: Instant) {
        match self.handshakes.failed(now) {
            Some(Note::First) => log::warn!("{what}"),
            Some(still) => log::warn!("still failing, {still}: {what}"),
            None => {}
        }
    }

    /// A connection ended, or could not be made, for any other reason.
    pub fn closed(&mut self, now: Instant) {
        self.failures = (self.failures + 1).min(FAILURES_AT_MAX);
        self.ended(now);
    }

    fn ended(&mut self, now: Instant) {
        self.held = None;
        self.conflict = None;
        self.logged = None;
        // The grace runs from the first end, so failed retries do not extend it.
        self.closed_at.get_or_insert(now);
    }

    /// The offer that stands, if one does. It stands until `release` or the connection ends;
    /// the add-on withdraws only by closing.
    pub fn held(&self) -> Option<Offer> {
        self.held
    }

    /// The offer's `Outcome` has been sent: nothing stands.
    pub fn release(&mut self) {
        self.held = None;
    }

    /// The offer that was dropped because a second one came, once. The caller answers it
    /// `Failed(Protocol)`; the second is dropped too, and the add-on offers again afterwards.
    pub fn take_conflict(&mut self) -> Option<Offer> {
        self.conflict.take()
    }

    /// The add-on's last acknowledgement of log lines, once. At most one batch is in flight, so
    /// at most one is waiting.
    pub fn take_logged(&mut self) -> Option<Logged> {
        self.logged.take()
    }

    /// Call when `next_tick` has come.
    pub fn tick(&mut self, now: Instant) -> Changes {
        let mut changes = Changes::default();
        if self.next_tick().is_some_and(|at| now >= at) {
            self.set_status(Status::Lost, &mut changes);
        }
        changes
    }

    /// How long to wait before connecting again.
    pub fn retry_in(&self) -> Duration {
        backoff(self.failures)
    }

    /// When `tick` would next change something.
    pub fn next_tick(&self) -> Option<Instant> {
        match self.status {
            Status::NeverHeard | Status::Online => self.closed_at.map(|at| at + GRACE),
            Status::Lost | Status::UpdateNeeded => None,
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// The frame of the last state heard, as it came.
    pub fn state_bytes(&self) -> &[u8] {
        &self.state
    }

    /// The last state heard, read from the stored bytes.
    pub fn state(&self) -> Option<DashState<'_>> {
        match decode::<ToDevice>(&self.state) {
            Ok(Read::Message(ToDevice::State(state))) => Some(state),
            _ => None,
        }
    }

    /// The last context heard, which says when the add-on was last heard. The time zone the UI
    /// draws in is the one in the stored state's context.
    pub fn context(&self) -> Option<Context> {
        self.context.map(|(context, _)| context)
    }

    /// The time the last context carried, and the instant it was heard.
    pub fn time_beacon(&self) -> Option<TimeBeacon> {
        let (context, received) = self.context?;
        Some(TimeBeacon {
            remote_time: context.now,
            received,
        })
    }
}

#[cfg(test)]
mod tests {
    use protocol::{
        Clock, ClockFormat, DashState, Day, LayoutId, Locale, Period, Slot, Slots, TimeFormat,
        TimeZone, UtcMillis, UtcSeconds, Widget, encode, overview,
    };

    use super::*;

    fn context(at: i64) -> Context {
        Context {
            now: UtcMillis(at),
            tz: TimeZone {
                offset_s: 3_600,
                next: None,
            },
        }
    }

    fn day(starts: i64) -> Day<'static> {
        Day {
            starts: UtcSeconds(starts),
            weekday: "Tuesday",
            date: "9 December",
        }
    }

    fn state(at: i64) -> Vec<u8> {
        encode(&ToDevice::State(DashState {
            context: context(at),
            layout: LayoutId::OVERVIEW,
            slots: Slots::from(vec![Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(Clock {
                    today: day(0),
                    tomorrow: day(86_400),
                }),
            }]),
            locale: None,
            kitchen: None,
        }))
    }

    fn heartbeat(at: i64) -> Vec<u8> {
        encode(&ToDevice::Heartbeat(context(at)))
    }

    fn link() -> Link {
        Link::new(1024)
    }

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_first_state_is_a_change() {
        let (mut link, t) = (link(), Instant::now());
        let changes = link.heard(&state(1), t);
        assert!(changes.contains(Change::State));
        assert!(changes.contains(Change::Status(Status::Online)));
        assert_eq!(link.status(), Status::Online);
        assert_eq!(link.state().unwrap().context, context(1));
    }

    #[test]
    fn the_same_state_twice_is_one_change_and_a_time() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        assert_eq!(
            link.heard(&state(1), t + s(1)).iter().collect::<Vec<_>>(),
            [Change::Time]
        );
        assert_eq!(
            link.time_beacon().map(|beacon| beacon.at(t + s(2))),
            Some(UtcMillis(1_001))
        );
    }

    #[test]
    fn a_state_with_only_a_newer_now_says_time_only() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        assert_eq!(
            link.heard(&state(2), t + s(1)).iter().collect::<Vec<_>>(),
            [Change::Time]
        );
        assert_eq!(link.state().unwrap().context, context(2));
        assert_eq!(link.context(), Some(context(2)));
        assert_eq!(
            link.time_beacon().map(|beacon| beacon.at(t + s(2))),
            Some(UtcMillis(1_002))
        );
    }

    #[test]
    fn a_changed_slot_is_a_change() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        let other = encode(&ToDevice::State(DashState {
            context: context(1),
            layout: LayoutId::OVERVIEW,
            slots: Slots::from(vec![Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(Clock {
                    today: day(0),
                    tomorrow: day(1),
                }),
            }]),
            locale: None,
            kitchen: None,
        }));
        assert!(link.heard(&other, t).contains(Change::State));
    }

    #[test]
    fn a_changed_locale_is_a_change() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        const PERIODS: [Period; 0] = [];
        let other = encode(&ToDevice::State(DashState {
            locale: Some(Locale {
                time: TimeFormat {
                    pattern: "{HH}:{mm}",
                    with_weekday: "{E} {HH}:{mm}",
                    periods: PERIODS[..].into(),
                    clock: ClockFormat::FALLBACK,
                },
                weekdays: ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"],
                digits: None,
                weekdays_in_time: None,
            }),
            ..decode_state(&state(1))
        }));
        assert!(link.heard(&other, t).contains(Change::State));
        assert!(link.state().unwrap().locale.is_some());
    }

    #[test]
    fn a_timer_started_paused_or_dismissed_is_a_change_and_a_newer_now_alone_is_not() {
        use protocol::{Kitchen, Timer, TimerState};
        let timer = |state| Timer {
            id: 1,
            place: 0,
            key: 7,
            step: 2,
            state,
        };
        let running = [timer(TimerState::Running {
            ends: UtcSeconds(900),
        })];
        let paused = [timer(TimerState::Paused { left_s: 120 })];
        let with = |at, timers: &[Timer]| {
            let base = state(at);
            encode(&ToDevice::State(DashState {
                kitchen: Some(Kitchen {
                    timers: timers.into(),
                }),
                ..decode_state(&base)
            }))
        };
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        // Started.
        assert!(link.heard(&with(2, &running), t).contains(Change::State));
        // The same timers under a newer clock: time only.
        assert!(
            link.heard(&with(3, &running), t + s(1))
                .iter()
                .all(|c| c != Change::State)
        );
        // Paused, then dismissed.
        assert!(
            link.heard(&with(4, &paused), t + s(2))
                .contains(Change::State)
        );
        assert!(link.heard(&state(5), t + s(3)).contains(Change::State));
        assert!(link.state().unwrap().kitchen.is_none());
    }

    #[test]
    fn a_changed_zone_is_a_change_and_a_newer_now_alone_is_not() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(1), t);
        let newer = state(2);
        let decoded = decode_state(&newer);
        let moved = encode(&ToDevice::State(DashState {
            context: Context {
                tz: TimeZone {
                    offset_s: 7_200,
                    next: None,
                },
                ..decoded.context
            },
            ..decoded
        }));
        assert!(
            link.heard(&state(2), t + s(1))
                .iter()
                .all(|c| c != Change::State)
        );
        assert!(link.heard(&moved, t + s(2)).contains(Change::State));
        assert_eq!(link.state().unwrap().context.tz.offset_s, 7_200);
    }

    fn decode_state(bytes: &[u8]) -> DashState<'_> {
        match decode::<ToDevice>(bytes) {
            Ok(Read::Message(ToDevice::State(state))) => state,
            other => panic!("not a state: {other:?}"),
        }
    }

    #[test]
    fn an_older_now_is_followed() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(5_000), t);
        let changes = link.heard(&heartbeat(1_000), t + s(1));
        assert!(changes.iter().any(|c| c == Change::Time));
        assert_eq!(link.context(), Some(context(1_000)));
        assert_eq!(
            link.time_beacon().map(|beacon| beacon.at(t + s(3))),
            Some(UtcMillis(3_000))
        );
    }

    #[test]
    fn a_state_with_only_an_older_now_replaces_the_stored_one_and_says_time() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&state(2_000), t);
        let changes = link.heard(&state(500), t + s(1));
        assert_eq!(changes.iter().collect::<Vec<_>>(), [Change::Time]);
        assert_eq!(link.state().map(|s| s.context.now), Some(UtcMillis(500)));
    }

    #[test]
    fn a_heartbeat_is_online_without_a_state() {
        let (mut link, t) = (link(), Instant::now());
        let changes = link.heard(&heartbeat(5), t);
        assert_eq!(
            changes.iter().collect::<Vec<_>>(),
            [Change::Time, Change::Status(Status::Online)]
        );
        assert!(link.state().is_none());
        assert_eq!(link.context(), Some(context(5)));
    }

    #[test]
    fn silence_on_an_open_connection_is_never_lost() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        assert_eq!(link.next_tick(), None);
        assert!(link.tick(t + s(86_400)).is_empty());
        assert_eq!(link.status(), Status::Online);
    }

    #[test]
    fn a_closed_connection_is_lost_after_the_grace_once() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        let closed = t + s(10);
        link.closed(closed);
        assert_eq!(link.next_tick(), Some(closed + GRACE));
        assert!(link.tick(closed + GRACE - s(1)).is_empty());
        let lost = link.tick(closed + GRACE);
        assert_eq!(
            lost.iter().collect::<Vec<_>>(),
            [Change::Status(Status::Lost)]
        );
        assert!(link.tick(closed + GRACE + s(1)).is_empty());
        assert_eq!(link.next_tick(), None);
    }

    #[test]
    fn a_reconnect_within_the_grace_never_shows_lost() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        link.closed(t + s(1));
        link.closed(t + s(5));
        // The grace runs from the first end.
        assert_eq!(link.next_tick(), Some(t + s(1) + GRACE));
        assert_eq!(
            link.heard(&heartbeat(2), t + s(20))
                .iter()
                .collect::<Vec<_>>(),
            [Change::Time]
        );
        assert_eq!(link.next_tick(), None);
        assert!(link.tick(t + s(100)).is_empty());
        assert_eq!(link.status(), Status::Online);
    }

    #[test]
    fn a_frame_after_lost_is_online_again() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        link.refused(t);
        link.tick(t + GRACE);
        assert_eq!(link.status(), Status::Lost);
        let back = link.heard(&heartbeat(2), t + s(100));
        assert_eq!(
            back.iter().collect::<Vec<_>>(),
            [Change::Time, Change::Status(Status::Online)]
        );
        assert_eq!(link.retry_in(), s(1));
    }

    #[test]
    fn another_major_is_update_needed_once() {
        let (mut link, t) = (link(), Instant::now());
        let other = [0x84, 2, 0, 0, 0];
        let first = link.heard(&other, t);
        assert_eq!(
            first.iter().collect::<Vec<_>>(),
            [Change::Status(Status::UpdateNeeded)]
        );
        assert!(link.heard(&other, t).is_empty());
        link.closed(t);
        assert_eq!(link.next_tick(), None);
    }

    #[test]
    fn garbage_changes_nothing() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        assert!(link.heard(&[0xff, 0x00, 0x13], t).is_empty());
        assert!(link.heard(&[], t).is_empty());
        // `[1, 0, 99, 0]`: a type this build does not know.
        assert!(link.heard(&[0x84, 1, 0, 0x18, 99, 0], t).is_empty());
        assert_eq!(link.status(), Status::Online);
        assert_eq!(link.context(), Some(context(1)));
    }

    #[test]
    fn retries_go_1_2_4_to_60_s() {
        let (mut link, t) = (link(), Instant::now());
        let mut seen = vec![];
        for _ in 0..9 {
            link.closed(t);
            seen.push(link.retry_in().as_secs());
        }
        assert_eq!(seen, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(backoff(u32::MAX), s(60));
        link.heard(&heartbeat(1), t);
        assert_eq!(link.retry_in(), s(1));
    }

    #[test]
    fn a_refused_token_waits_the_full_minute() {
        let (mut link, t) = (link(), Instant::now());
        link.refused(t);
        assert_eq!(link.retry_in(), s(60));
        link.closed(t);
        assert_eq!(link.retry_in(), s(60));
    }

    #[test]
    fn the_time_beacon_is_the_last_context_carried() {
        let (mut link, t) = (link(), Instant::now());
        assert_eq!(link.time_beacon(), None);
        link.heard(&heartbeat(1_000), t);
        let beacon = link.time_beacon().unwrap();
        assert_eq!(beacon.remote_time, UtcMillis(1_000));
        assert_eq!(beacon.received, t);
        assert_eq!(
            beacon.at(t + Duration::from_millis(2_500)),
            UtcMillis(3_500)
        );
        link.heard(&heartbeat(9_000), t + s(10));
        assert_eq!(link.time_beacon().unwrap().at(t + s(11)), UtcMillis(10_000));
    }

    #[test]
    fn a_state_and_a_heartbeat_each_say_time() {
        let (mut link, t) = (link(), Instant::now());
        assert!(link.heard(&state(1), t).contains(Change::Time));
        assert!(link.heard(&state(2), t).contains(Change::Time));
        assert!(link.heard(&heartbeat(3), t).contains(Change::Time));
    }

    #[test]
    fn frames_without_a_context_say_nothing_about_time() {
        let (mut link, t) = (link(), Instant::now());
        link.heard(&heartbeat(1), t);
        let chunk = encode(&ToDevice::Chunk(protocol::Chunk {
            kind: protocol::Kind::App,
            index: 0,
            data: &[1, 2, 3],
        }));
        for frame in [
            offer(1),
            chunk,
            vec![0x84, 1, 0, 0x18, 99, 0],
            vec![0xff, 0],
        ] {
            assert!(!link.heard(&frame, t + s(1)).contains(Change::Time));
        }
        assert_eq!(link.time_beacon().unwrap().remote_time, UtcMillis(1));
    }

    #[test]
    fn a_frame_over_capacity_is_refused() {
        let frame = state(1);
        let mut link = Link::new(frame.len() - 1);
        assert!(link.heard(&frame, Instant::now()).is_empty());
        assert_eq!(link.status(), Status::NeverHeard);
        assert!(link.state().is_none());
        let mut link = Link::new(frame.len());
        assert!(link.heard(&frame, Instant::now()).contains(Change::State));
    }

    fn offer(n: u8) -> Vec<u8> {
        encode(&ToDevice::Offer(Offer {
            kind: protocol::Kind::App,
            id: protocol::Id::new([n; 16]),
            size: 10,
        }))
    }

    #[test]
    fn an_offer_stands_until_released() {
        let mut link = link();
        assert!(link.heard(&offer(1), Instant::now()).is_empty());
        assert_eq!(link.held().map(|o| o.id), Some(protocol::Id::new([1; 16])));
        link.release();
        assert!(link.held().is_none());
    }

    #[test]
    fn a_second_offer_drops_both() {
        let mut link = link();
        link.heard(&offer(1), Instant::now());
        link.heard(&offer(2), Instant::now());
        assert!(link.held().is_none());
        assert_eq!(
            link.take_conflict().map(|o| o.id),
            Some(protocol::Id::new([1; 16]))
        );
        assert!(link.take_conflict().is_none());
        // The add-on offers again afterwards.
        link.heard(&offer(3), Instant::now());
        assert_eq!(link.held().map(|o| o.id), Some(protocol::Id::new([3; 16])));
    }

    #[test]
    fn an_acknowledgement_of_log_lines_is_taken_once_and_changes_nothing() {
        let mut link = link();
        let logged = protocol::Logged { store: 7, next: 50 };
        let changes = link.heard(&encode(&ToDevice::Logged(logged)), Instant::now());
        assert!(changes.is_empty());
        assert_eq!(link.take_logged(), Some(logged));
        assert_eq!(link.take_logged(), None);
        link.heard(&encode(&ToDevice::Logged(logged)), Instant::now());
        link.closed(Instant::now());
        assert_eq!(link.take_logged(), None);
    }

    #[test]
    fn the_connection_ending_drops_the_offer() {
        let mut link = link();
        link.heard(&offer(1), Instant::now());
        link.closed(Instant::now());
        assert!(link.held().is_none());
        link.heard(&offer(1), Instant::now());
        link.heard(&offer(2), Instant::now());
        link.refused(Instant::now());
        assert!(link.take_conflict().is_none());
    }

    #[test]
    fn answers_and_bulk_messages_alone_keep_the_status_online_and_say_no_time() {
        let t = Instant::now();
        let acted = protocol::Acted {
            seq: 1,
            result: protocol::ActResult::Done,
        };
        let frame = protocol::encode(&ToDevice::Acted(acted));
        let mut link = Link::new(64).with_bulk(0);
        let changes = link.heard(&frame, t);
        assert_eq!(
            changes.iter().collect::<Vec<_>>(),
            [Change::Status(Status::Online), Change::Acted(acted)]
        );
        link.closed(t);
        assert!(link.tick(t + GRACE).contains(Change::Status(Status::Lost)));
        let again = link.heard(&frame, t + GRACE + s(1));
        assert!(again.contains(Change::Status(Status::Online)));
        assert!(!again.contains(Change::Time));
    }

    #[test]
    fn a_refused_bulk_message_empties_the_held_one_and_is_said() {
        let t = Instant::now();
        let soup = protocol::encode(&ToDevice::Recipe(protocol::cooking::Recipe {
            id: protocol::cooking::RecipeId([4; 16]),
            rev: 3,
            name: "Soup",
            meta: "",
            photo: None,
            ingredients: [].as_slice().into(),
            steps: [].as_slice().into(),
            more: 0,
        }));
        let mut link = Link::new(64).with_bulk(soup.len());
        assert!(link.heard(&soup, t).contains(Change::Bulk));
        assert_eq!(link.bulk(), soup);
        let mut long = soup.clone();
        long.push(0);
        let refused = link.heard(&long, t);
        assert!(refused.contains(Change::BulkRefused));
        assert!(!refused.contains(Change::Bulk));
        assert!(link.bulk().is_empty());
        // Room again: the next one is held.
        assert!(link.heard(&soup, t).contains(Change::Bulk));
    }
}

//! The empty-battery screen: a still screen that replaces the view that was showing, from when
//! the battery is empty and unplugged until it is not (`battery::empty`).

use std::time::Instant;

use localepack::Strings;
use protocol::{Locale, UtcMillis, write_time};
use slint::ComponentHandle;

use crate::dashboard::{self, Seen};
use crate::strings::{Key, text};
use crate::{App, EmptyBattery, View};

/// Whether the screen shows, what it replaced, and when it began.
#[derive(Debug, Default)]
pub struct Hold {
    shown: Option<Shown>,
    /// The screen was left with the controller off, and the whole-screen redraw has not yet
    /// succeeded (`Hold::restored`): it is tried again until it does, so that a failed power-up
    /// does not leave the screen on the panel.
    restoring: bool,
}

/// What the screen holds while it shows.
#[derive(Debug)]
struct Shown {
    /// The view it replaced, which comes back when it is left.
    back: View,
    /// When it began, by the monotonic clock.
    entered: Instant,
    /// When it began, by the clock: none if the clock was not set yet.
    began: Option<UtcMillis>,
    /// When it began, written for the house. Fixed once made, and none until the house's zone is
    /// known.
    since: Option<String>,
    /// The panel controller and the radio are off (`Hold::settled`).
    down: bool,
}

/// What a look at the screen's state asks the caller to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// Nothing: the screen holds still, or is not showing.
    Same,
    /// The whole screen, now showing the screen (`show` with `Hold::since`).
    Enter,
    /// The time the battery ran out, now known: `show_since` with `Hold::since`.
    Since,
    /// The whole screen, now showing the view that the screen replaced. `down` is whether the
    /// controller and the radio were off, so that they are to come on first (`LEAVE`).
    Leave { back: View, down: bool },
}

/// One step of going to and from the low-power state of the screen, which the firmware does and
/// logs by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The whole-screen refresh has finished on the panel: the image stays without power.
    RefreshDone,
    WifiOff,
    ControllerOff,
    ControllerOn,
    WifiUp,
    /// The whole-screen refresh to the view that was showing.
    Redraw,
}

impl Step {
    /// What the log says of the step.
    pub fn name(self) -> &'static str {
        match self {
            Step::RefreshDone => "refresh done",
            Step::WifiOff => "wifi off",
            Step::ControllerOff => "controller off",
            Step::ControllerOn => "controller on",
            Step::WifiUp => "wifi up",
            Step::Redraw => "redraw",
        }
    }
}

/// The steps once the screen is up and its refresh is done: the radio goes first, then the
/// controller, the reverse of the order they come back in.
pub const ENTER: [Step; 3] = [Step::RefreshDone, Step::WifiOff, Step::ControllerOff];

/// The steps that bring the controller and the radio back, then draw the view that was showing.
/// The controller is up and initialised before the radio starts, and the redraw is last.
pub const LEAVE: [Step; 3] = [Step::ControllerOn, Step::WifiUp, Step::Redraw];

impl Hold {
    pub fn new() -> Hold {
        Hold::default()
    }

    pub fn showing(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether the redraw after leaving the screen, with the controller off, is still to succeed.
    pub fn restoring(&self) -> bool {
        self.restoring
    }

    /// The redraw after leaving the screen has been sent to the panel.
    pub fn restored(&mut self) {
        self.restoring = false;
    }

    /// Whether the screen shows and the controller and the radio are not yet off, so that the
    /// refresh is being waited for.
    pub fn settling(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| !s.down)
    }

    /// Tells the hold whether the panel has finished what it was sent. Says true once, when the
    /// screen shows and that has finished: the controller and the radio are now to go off
    /// (`ENTER`).
    pub fn settled(&mut self, finished: bool) -> bool {
        match &mut self.shown {
            Some(shown) if finished && !shown.down => {
                shown.down = true;
                true
            }
            _ => false,
        }
    }

    /// When the battery ran out, written for the house, once it can be.
    pub fn since(&self) -> Option<&str> {
        self.shown.as_ref()?.since.as_deref()
    }

    /// Takes a look: `empty` is whether the screen is to show (`battery::empty`), `view` the one
    /// on the app now, `seen` what the device has seen, and `at` the monotonic time of the look.
    ///
    /// It does not enter while `seen.updating` or `seen.pulling`: an update runs to its end, and
    /// the screen turns the radio off. The first look after the update ends enters.
    ///
    /// Entering writes the time of the look. While the screen shows, nothing changes it but its
    /// time: that is written once, at the first look that has a clock and a state, as of the
    /// entry. Leaving gives back the view that was replaced.
    pub fn look(
        &mut self,
        empty: bool,
        view: View,
        seen: &Seen,
        pack: Option<Strings<'_>>,
        at: Instant,
    ) -> Turn {
        let Some(shown) = &mut self.shown else {
            // An update that has begun runs to its end, and the screen turns the radio off, so it
            // waits for the first look after the update ends.
            if !empty || seen.updating || seen.pulling {
                return Turn::Same;
            }
            let mut shown = Shown {
                back: view,
                entered: at,
                began: seen.now,
                since: None,
                down: false,
            };
            shown.write_since(seen, pack);
            self.shown = Some(shown);
            // Drawing the screen sends the whole of it, which is what a pending redraw would.
            self.restoring = false;
            return Turn::Enter;
        };
        if !empty {
            let (back, down) = (shown.back, shown.down);
            self.shown = None;
            self.restoring = down;
            return Turn::Leave { back, down };
        }
        // With the controller off nothing can be drawn: the time stays as it was.
        if shown.since.is_some() || shown.down {
            return Turn::Same;
        }
        // A clock set after the entry gives the entry's time by how long ago it was.
        if shown.began.is_none() {
            let ago = at.saturating_duration_since(shown.entered).as_millis() as i64;
            shown.began = seen.now.map(|now| UtcMillis(now.0.saturating_sub(ago)));
        }
        if shown.write_since(seen, pack) {
            Turn::Since
        } else {
            Turn::Same
        }
    }
}

impl Shown {
    /// Writes `since` if it can be and is not yet, and says whether it did.
    fn write_since(&mut self, seen: &Seen, pack: Option<Strings<'_>>) -> bool {
        if self.since.is_some() {
            return false;
        }
        self.since = self.began.and_then(|began| since_text(pack, seen, began));
        self.since.is_some()
    }
}

/// Shows the screen on `app`, with the time it began if it is known. The words are the pack's,
/// or else English.
pub fn show(app: &App, pack: Option<Strings<'_>>, since: Option<&str>) {
    let words = app.global::<EmptyBattery>();
    words.set_heading(text(pack, Key::PackBatteryEmpty).into());
    words.set_instruction(text(pack, Key::PackBatteryPlugIn).into());
    words.set_since(since.unwrap_or("").into());
    app.set_view(View::BatteryEmpty);
}

/// Gives the screen the time it began, where it has none yet.
pub fn show_since(app: &App, since: &str) {
    app.global::<EmptyBattery>().set_since(since.into());
}

/// The pack's "Since {}" with `began` in the `{}`: the house's time of day, short weekday and
/// date, as the locale writes them. The date is the clock's label for that day, and is left out
/// when the add-on has none for it. None before a state tells the zone.
pub fn since_text(pack: Option<Strings<'_>>, seen: &Seen, began: UtcMillis) -> Option<String> {
    let state = seen.state?;
    let zone = &state.context.tz;
    let locale = state.locale.as_ref();
    let at = began.seconds();
    let mut when = String::new();
    // Writing to a String cannot fail.
    let _ = write_time(&mut when, locale, zone.minute_of_day_at(at), None);
    let names = locale.unwrap_or(&Locale::FALLBACK).weekdays;
    when.push(' ');
    when.push_str(names[zone.date_at(at).weekday()]);
    let then = Seen {
        now: Some(began),
        ..*seen
    };
    if let Some(day) = dashboard::shown(&then) {
        when.push(' ');
        when.push_str(day.date);
    }
    let pattern = text(pack, Key::PackBatterySince);
    // A pattern without `{}` is a malformed pack string: it shows as it is.
    debug_assert!(pattern.contains("{}"), "the since pattern has no {{}}");
    Some(pattern.replace("{}", &when))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use protocol::DashState;

    const HOUR: i64 = 3_600_000;

    /// The sample home's 11:15 pm of its first day, a Thursday.
    const NIGHT: UtcMillis = UtcMillis(23 * HOUR + 15 * 60_000);

    fn seen<'a>(state: Option<&'a DashState<'a>>, now: Option<UtcMillis>) -> Seen<'a> {
        Seen {
            state,
            now,
            ..Seen::default()
        }
    }

    fn after(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }

    #[test]
    fn it_writes_the_time_weekday_and_date_for_the_house() {
        let home = dashboard::sample_state();
        let said = since_text(None, &seen(Some(&home), Some(NIGHT)), NIGHT);
        assert_eq!(said.as_deref(), Some("Since 11:15 pm Thu 1 January"));
    }

    #[test]
    fn it_leaves_out_the_date_the_add_on_has_no_label_for() {
        let home = dashboard::sample_state();
        // Two days on, past tomorrow's label.
        let late = UtcMillis(NIGHT.0 + 48 * HOUR);
        let said = since_text(None, &seen(Some(&home), Some(late)), late);
        assert_eq!(said.as_deref(), Some("Since 11:15 pm Sat"));
    }

    #[test]
    fn it_writes_nothing_before_the_zone_is_known() {
        assert_eq!(since_text(None, &seen(None, Some(NIGHT)), NIGHT), None);
    }

    #[test]
    fn it_takes_the_pattern_from_the_pack() {
        let mut strings: Vec<Option<&str>> = vec![None; Key::PackBatterySince as usize];
        strings.push(Some("Desde {}"));
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        let home = dashboard::sample_state();
        let said = since_text(pack.strings(), &seen(Some(&home), Some(NIGHT)), NIGHT);
        assert_eq!(said.as_deref(), Some("Desde 11:15 pm Thu 1 January"));
    }

    #[test]
    fn it_does_not_enter_while_an_update_is_under_way_but_does_once_it_ends() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let updating = Seen {
            updating: true,
            ..seen(Some(&home), Some(NIGHT))
        };
        for s in [0, 60, 3600] {
            assert_eq!(
                hold.look(true, View::Dashboard, &updating, None, after(t, s)),
                Turn::Same
            );
            assert!(!hold.showing());
        }
        let idle = seen(Some(&home), Some(NIGHT));
        assert_eq!(
            hold.look(true, View::Dashboard, &idle, None, after(t, 3700)),
            Turn::Enter
        );
        assert!(hold.showing());
    }

    #[test]
    fn it_does_not_enter_while_a_pull_is_in_flight_with_no_chunk_yet() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        // The icon is not on yet: `updating` comes at the first chunk.
        let pulling = Seen {
            pulling: true,
            ..seen(Some(&home), Some(NIGHT))
        };
        assert!(!pulling.updating);
        for s in [0, 60] {
            assert_eq!(
                hold.look(true, View::Dashboard, &pulling, None, after(t, s)),
                Turn::Same
            );
            assert!(!hold.showing());
        }
        let idle = seen(Some(&home), Some(NIGHT));
        assert_eq!(
            hold.look(true, View::Dashboard, &idle, None, after(t, 120)),
            Turn::Enter
        );
    }

    #[test]
    fn it_enters_and_leaves_with_the_view_that_was_showing() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let seen = seen(Some(&home), Some(NIGHT));
        assert_eq!(
            hold.look(false, View::Dashboard, &seen, None, t),
            Turn::Same
        );
        assert!(!hold.showing());
        assert_eq!(
            hold.look(true, View::Dashboard, &seen, None, t),
            Turn::Enter
        );
        assert!(hold.showing());
        // The view on the app is now the screen, which `back` does not take.
        let now = View::BatteryEmpty;
        assert_eq!(
            hold.look(false, now, &seen, None, after(t, 5)),
            Turn::Leave {
                back: View::Dashboard,
                down: false
            }
        );
        assert!(!hold.showing());
        assert_eq!(hold.since(), None);
    }

    #[test]
    fn a_redraw_after_leaving_with_the_controller_off_is_pending_until_it_succeeds() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let seen = seen(Some(&home), Some(NIGHT));
        hold.look(true, View::Dashboard, &seen, None, t);
        // Left before the controller went off: the redraw is the ordinary one.
        hold.look(false, View::BatteryEmpty, &seen, None, after(t, 1));
        assert!(!hold.restoring());
        hold.look(true, View::Dashboard, &seen, None, after(t, 2));
        assert!(hold.settled(true));
        hold.look(false, View::BatteryEmpty, &seen, None, after(t, 3));
        assert!(hold.restoring());
        // Still pending on every look until the redraw is sent.
        hold.look(false, View::Dashboard, &seen, None, after(t, 4));
        assert!(hold.restoring());
        hold.restored();
        assert!(!hold.restoring());
        // Entering again, with a redraw pending, draws the whole screen: nothing stays pending.
        hold.look(true, View::Dashboard, &seen, None, after(t, 5));
        assert!(hold.settled(true));
        hold.look(false, View::BatteryEmpty, &seen, None, after(t, 6));
        hold.look(true, View::Dashboard, &seen, None, after(t, 7));
        assert!(!hold.restoring());
    }

    #[test]
    fn the_time_is_fixed_at_the_entry() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let at = |now| seen(Some(&home), Some(UtcMillis(now)));
        hold.look(true, View::Dashboard, &at(NIGHT.0), None, t);
        let first = hold.since().map(str::to_owned);
        assert_eq!(first.as_deref(), Some("Since 11:15 pm Thu 1 January"));
        for minutes in [1, 61, 600] {
            let now = NIGHT.0 + minutes * 60_000;
            let at = after(t, minutes as u64 * 60);
            assert_eq!(
                hold.look(true, View::BatteryEmpty, &at_seen(&home, now), None, at),
                Turn::Same
            );
            assert_eq!(hold.since(), first.as_deref());
        }
    }

    fn at_seen<'a>(home: &'a DashState<'a>, now: i64) -> Seen<'a> {
        seen(Some(home), Some(UtcMillis(now)))
    }

    #[test]
    fn the_time_is_left_out_until_the_zone_is_known_and_then_comes_once() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let blind = seen(None, Some(NIGHT));
        assert_eq!(
            hold.look(true, View::Dashboard, &blind, None, t),
            Turn::Enter
        );
        assert_eq!(hold.since(), None);
        assert_eq!(
            hold.look(true, View::BatteryEmpty, &blind, None, after(t, 30)),
            Turn::Same
        );
        // The state comes 90 s later: the time is the entry's, not the look's.
        let known = at_seen(&home, NIGHT.0 + 90_000);
        assert_eq!(
            hold.look(true, View::BatteryEmpty, &known, None, after(t, 90)),
            Turn::Since
        );
        assert_eq!(hold.since(), Some("Since 11:15 pm Thu 1 January"));
        let later = at_seen(&home, NIGHT.0 + 3 * HOUR);
        assert_eq!(
            hold.look(true, View::BatteryEmpty, &later, None, after(t, 3 * 3600)),
            Turn::Same
        );
    }

    #[test]
    fn a_clock_set_after_the_entry_still_gives_the_entry_s_time() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let unset = seen(Some(&home), None);
        assert_eq!(
            hold.look(true, View::Dashboard, &unset, None, t),
            Turn::Enter
        );
        assert_eq!(hold.since(), None);
        // Set to 11:45 pm half an hour on.
        let set = at_seen(&home, NIGHT.0 + 30 * 60_000);
        assert_eq!(
            hold.look(true, View::BatteryEmpty, &set, None, after(t, 1800)),
            Turn::Since
        );
        assert_eq!(hold.since(), Some("Since 11:15 pm Thu 1 January"));
    }

    #[test]
    fn nothing_but_the_battery_changes_a_held_screen() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        hold.look(true, View::Dashboard, &at_seen(&home, NIGHT.0), None, t);
        // A new state, a minute, the marks coming and going.
        let mut other = dashboard::sample_state();
        other.context.tz.offset_s = 7_200;
        let changes = [
            Seen {
                offline: true,
                updating: true,
                ..at_seen(&other, NIGHT.0 + 60_000)
            },
            at_seen(&other, NIGHT.0 + 2 * HOUR),
            seen(None, None),
        ];
        for (i, seen) in changes.iter().enumerate() {
            let at = after(t, 60 * (i as u64 + 1));
            assert_eq!(
                hold.look(true, View::BatteryEmpty, seen, None, at),
                Turn::Same
            );
        }
        assert_eq!(hold.since(), Some("Since 11:15 pm Thu 1 January"));
    }

    #[test]
    fn the_controller_and_the_radio_go_off_once_the_refresh_is_done() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let seen = at_seen(&home, NIGHT.0);
        assert!(!hold.settled(true));
        hold.look(true, View::Dashboard, &seen, None, t);
        assert!(hold.settling());
        assert!(!hold.settled(false));
        assert!(hold.settled(true));
        assert!(!hold.settled(true));
        assert!(!hold.settling());
        assert!(hold.showing());
        // Leaving says they were off.
        let turn = hold.look(false, View::BatteryEmpty, &seen, None, after(t, 600));
        assert_eq!(
            turn,
            Turn::Leave {
                back: View::Dashboard,
                down: true
            }
        );
    }

    #[test]
    fn leaving_before_the_refresh_is_done_leaves_them_on() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        let seen = at_seen(&home, NIGHT.0);
        hold.look(true, View::Dashboard, &seen, None, t);
        let turn = hold.look(false, View::BatteryEmpty, &seen, None, after(t, 1));
        assert_eq!(
            turn,
            Turn::Leave {
                back: View::Dashboard,
                down: false
            }
        );
    }

    #[test]
    fn nothing_is_drawn_once_the_controller_is_off() {
        let (mut hold, t) = (Hold::new(), Instant::now());
        let home = dashboard::sample_state();
        // No zone at the entry; the controller goes off before it is known.
        hold.look(true, View::Dashboard, &seen(None, Some(NIGHT)), None, t);
        assert!(hold.settled(true));
        let known = at_seen(&home, NIGHT.0 + 90_000);
        assert_eq!(
            hold.look(true, View::BatteryEmpty, &known, None, after(t, 90)),
            Turn::Same
        );
        assert_eq!(hold.since(), None);
    }

    #[test]
    fn the_steps_run_in_the_order_the_board_powers_up_in_reverse() {
        let names = |steps: &[Step]| steps.iter().map(|s| s.name()).collect::<Vec<_>>();
        assert_eq!(
            names(&ENTER),
            ["refresh done", "wifi off", "controller off"]
        );
        assert_eq!(names(&LEAVE), ["controller on", "wifi up", "redraw"]);
    }
}

//! Home Assistant's time zone, shaped into the state the device is sent.

use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use protocol::weather::{CURRENT_SHOWN_FOR_S, Forecast};
use protocol::{Locale, SlotId, TemperatureScale, ToDevice, Widget};
use tokio::sync::watch::{self, error::RecvError};
use tokio::time::{Instant, sleep_until};

use crate::calendar::{self, Problems, Shaped};
use crate::ha::Home;
use crate::ha::calendar::{self as ha_calendar, Answer, Answers};
use crate::ha::forecast::Period;
use crate::ha::session::ANSWER_WITHIN;
use crate::ha::states::{EntityId, States};
use crate::locale::LocaleText;
use crate::server::Encoded;
use crate::shape::{self, ClockLabels};
use crate::showcase::Pick;
use crate::weather::hill::Day;
use crate::weather::{reading, without_stale_reading};
use crate::widgets::{CalendarWidget, Fixed, FixedWidget};
use crate::{switches, thermostat, todo};

/// Shapes a state when the time zone is first known, when it changes and when the home's
/// day or offset changes, until a sender of `home` or of the weather or calendars is dropped.
/// Each of those states has the weather [`weather_to_send`] gives and the calendars the answers
/// give.
///
/// The first state waits for the weather to arrive, for at most `ANSWER_WITHIN`, and then for the
/// first read of the entity's report time to end and for the hill's hours, if they are read,
/// for at most `REPORT_WAIT`: Home Assistant
/// usually sends the entity before the read's value, and a reading dated by its last update alone
/// may be stale. Every state waits for every calendar to answer or be refused for its window. A
/// calendar with no answer counts as failed `ANSWER_WITHIN` after its window was asked, but only
/// while Home Assistant is connected: with Home Assistant away, or before it has answered, no
/// state is built from answers the add-on does not have, and the device keeps the state it has.
///
/// From the first state on the weather is checked every `WEATHER_CHECK_EVERY`, and sent when
/// [`reason_to_send`] has a reason, with the calendars as they are. A state change that gives a
/// reading to a device that has none is sent at once. A calendar that differs from the one last
/// sent is sent as a whole state, at most every `PUSH_EVERY`.
///
/// A to-do list, a showcase or a switch that changes after the first state is sent at once, with
/// the weather and calendars last sent. The first state does not wait for any of them.
///
/// From the day's end, or a change of zone, until the state it calls for is sent, nothing else
/// is sent: that state carries the weather and the calendars.
///
/// `zone` follows the home's zone, for the heartbeats' context. While Home Assistant is away
/// the last zone stands.
pub async fn run(
    mut home: watch::Receiver<Home>,
    zone: watch::Sender<TimeZone>,
    state: watch::Sender<Encoded>,
    widgets: Sources,
    now: impl Fn() -> Timestamp,
) {
    let Sources {
        clock,
        mut weather,
        mut calendars,
        fixed,
        mut todo,
        mut showcase,
        mut switches,
        mut thermostat,
    } = widgets;
    let mut seen: Option<String> = None;
    // The house's language, and how it writes times: none for a language ICU cannot write.
    let mut spoken: Option<String> = None;
    let mut locale: Option<LocaleText> = None;
    let mut scale = TemperatureScale::default();
    let mut due: Option<Instant> = None;
    let mut reshape = false;
    // The first state waits for the weather: the deadlines, and whether it is waiting now.
    let mut weather_deadline: Option<Instant> = None;
    let mut report_deadline: Option<Instant> = None;
    let mut waiting_for_weather = false;
    // The weather in the last state sent, and when it is next compared with the latest.
    let mut sent_weather: Option<Forecast> = None;
    let mut check_weather_at: Option<Instant> = None;
    let mut check_weather = false;
    // A state changed while the device has none of the temperature: sent when it brings one.
    let mut recheck_weather = false;
    // Whether a whole state is waiting for the calendars now.
    let mut waiting_for_calendars = false;
    let mut resend = false;
    // A whole state is due, after the day's end or a change of zone, and not sent yet.
    let mut rebuilding = false;
    // The instant the day ends, as of the last state sent.
    let mut day_ends: Option<Timestamp> = None;
    // When a calendar with no answer counts as failed: set while Home Assistant is connected and
    // a calendar has not answered, for one window of the calendars, which is `give_up_for`.
    let mut give_up_at: Option<Instant> = None;
    let mut give_up_for: Option<GiveUpFor> = None;
    // Each widget's calendar in the last state sent, to tell a changed calendar; the problems the
    // last shaping logged; and the days the zone placed when it was last said.
    let mut sent_calendars: Vec<Placed> = Vec::new();
    let mut last_problems = Problems::default();
    let mut last_days: Option<usize> = None;
    // When the last state was sent, whether the answers should be compared with it, and when a
    // changed calendar may be sent.
    let mut sent_at: Option<Instant> = None;
    let mut check_calendars = false;
    let mut push_at: Option<Instant> = None;
    loop {
        let (name, language, said) = {
            let home = home.borrow_and_update();
            let scale = home.temperature_scale;
            (home.time_zone.clone(), home.language.clone(), scale)
        };
        let mut rewritten = said != scale;
        scale = said;
        if language != spoken {
            rewritten = true;
            spoken = language;
            // Home Assistant writes a region with either mark.
            let tag = spoken.as_deref().map(|tag| tag.replace('_', "-"));
            locale = tag.as_deref().and_then(LocaleText::for_language);
            if spoken.is_some() && locale.is_none() {
                log::warn!(
                    "Home Assistant's language is not one ICU can write times in; \
                     the device writes them its built-in way"
                );
            }
        }
        // Before the first state the zone calls for it, and an unknown zone for none.
        if rewritten && sent_at.is_some() {
            (reshape, rebuilding) = (true, true);
        }
        if name != seen {
            seen = name;
            if let Some(name) = &seen {
                match TimeZone::get(name) {
                    Ok(known) => {
                        zone.send_replace(known);
                        (reshape, rebuilding) = (true, true);
                    }
                    // The name is not logged: it can say where the home is.
                    Err(_) => log::warn!(
                        "Home Assistant's time zone is not in the tz database; \
                         the previous zone stays (UTC until one is known)"
                    ),
                }
            }
        }
        let forgiven = match &calendars {
            Some(source) => {
                let (zone, at) = (zone.borrow().clone(), now());
                let window = GiveUpFor::of(source, &zone, at);
                if give_up_for.as_ref() != Some(&window) {
                    give_up_at = None;
                }
                if source.all_answered(&zone, at, false) || !home.borrow().connected {
                    give_up_at = None;
                } else if give_up_at.is_none() {
                    give_up_at = Some(Instant::now() + ANSWER_WITHIN);
                    give_up_for = Some(window);
                }
                give_up_at.is_some_and(|by| Instant::now() >= by)
            }
            None => false,
        };
        // A whole state that is due carries the list.
        if std::mem::take(&mut resend) && due.is_some() && !rebuilding {
            let (zone, at) = (zone.borrow().clone(), now());
            state.send_replace(shaped(
                (&zone, locale.as_ref(), scale),
                at,
                clock,
                sent_weather,
                &sent_calendars,
                &fixed,
                (
                    todo.as_ref(),
                    showcase.as_ref(),
                    switches.as_ref(),
                    thermostat.as_ref(),
                ),
            ));
            // `sent_at` stands: a tapped row waits on this state, and it must not put off a
            // calendar's push.
            log::info!("a to-do list, showcase, switch or thermostat that changed is sent");
        }
        if reshape {
            let (zone, at) = (zone.borrow().clone(), now());
            let latest = weather
                .as_mut()
                .and_then(|w| weather_to_send(&zone, at, w, sent_weather));
            // The first state waits for the weather, so that a restart does not draw the panel
            // without it. The wait is as long as Home Assistant has to answer any request.
            let deadline = *weather_deadline.get_or_insert_with(|| Instant::now() + ANSWER_WITHIN);
            let report_by = *report_deadline.get_or_insert_with(|| Instant::now() + REPORT_WAIT);
            let (now_at, read) = (Instant::now(), report_read(weather.as_ref()));
            waiting_for_weather = due.is_none()
                && weather.is_some()
                && if latest.is_none() {
                    now_at < deadline
                } else {
                    // The hill's hours get as long as the report: without them the device
                    // draws the days, and then the hill over them.
                    let hill = weather.as_ref().and_then(|w| w.hill.as_ref());
                    let hill = hill.is_none_or(|hill| !hill.borrow().is_empty());
                    !(read && hill) && now_at < report_by
                };
            waiting_for_calendars = calendars
                .as_ref()
                .is_some_and(|c| !c.all_answered(&zone, at, forgiven));
            if !waiting_for_weather && !waiting_for_calendars {
                let shaped_calendars = match &calendars {
                    Some(c) => c.shape(&zone, at, &mut last_problems),
                    None => Vec::new(),
                };
                log_calendar_days(&zone, at, &shaped_calendars, &mut last_days);
                state.send_replace(shaped(
                    (&zone, locale.as_ref(), scale),
                    at,
                    clock,
                    latest,
                    &shaped_calendars,
                    &fixed,
                    (
                        todo.as_ref(),
                        showcase.as_ref(),
                        switches.as_ref(),
                        thermostat.as_ref(),
                    ),
                ));
                (sent_weather, sent_calendars, sent_at) =
                    (latest, shaped_calendars, Some(Instant::now()));
                push_at = None;
                rebuilding = false;
                day_ends = Some(shape::next_change(&zone, at));
                // The deadline moves only here: a change of `home` must not defer it.
                due = Some(Instant::now() + wait(&zone, at) + MARGIN);
                // The hourly checks start with the first state, when there is weather to check.
                if weather.is_some() {
                    check_weather_at.get_or_insert_with(|| Instant::now() + WEATHER_CHECK_EVERY);
                }
            }
            reshape = false;
        }
        // While a whole state is due, it carries the weather and the calendars: nothing else is
        // sent, and what was wanted is dropped.
        if (check_weather || recheck_weather || check_calendars)
            && (rebuilding || day_ends.is_some_and(|ends| now() >= ends))
        {
            if std::mem::take(&mut check_weather) {
                check_weather_at = Some(Instant::now() + WEATHER_CHECK_EVERY);
            }
            (check_calendars, recheck_weather, push_at) = (false, false, None);
        }
        if check_weather || recheck_weather {
            let (zone, at) = (zone.borrow().clone(), now());
            let answered = calendars
                .as_ref()
                .is_none_or(|source| source.all_answered(&zone, at, forgiven));
            // With a calendar not answered the check waits, and is made again when it has.
            if answered {
                if std::mem::take(&mut check_weather) {
                    check_weather_at = Some(Instant::now() + WEATHER_CHECK_EVERY);
                }
                recheck_weather = false;
                let latest = weather
                    .as_mut()
                    .and_then(|w| weather_to_send(&zone, at, w, sent_weather));
                if let Some(latest) = latest
                    && let Some(reason) = reason_to_send(sent_weather.as_ref(), &latest, at)
                {
                    // The calendars as they are now go with it, so the one state carries both.
                    if let Some(source) = &calendars {
                        sent_calendars = source.shape(&zone, at, &mut last_problems);
                        push_at = None;
                    }
                    state.send_replace(shaped(
                        (&zone, locale.as_ref(), scale),
                        at,
                        clock,
                        Some(latest),
                        &sent_calendars,
                        &fixed,
                        (
                            todo.as_ref(),
                            showcase.as_ref(),
                            switches.as_ref(),
                            thermostat.as_ref(),
                        ),
                    ));
                    (sent_weather, sent_at) = (Some(latest), Some(Instant::now()));
                    log::info!("weather sent: {reason}");
                }
            }
        }
        if std::mem::take(&mut check_calendars)
            && due.is_some()
            && let Some(source) = &calendars
        {
            push_at = None;
            let (zone, at) = (zone.borrow().clone(), now());
            if let Some(changed) =
                source.changed(&zone, at, &sent_calendars, &mut last_problems, forgiven)
            {
                let ready = sent_at.map_or_else(Instant::now, |sent| sent + PUSH_EVERY);
                if Instant::now() >= ready {
                    log_calendar_days(&zone, at, &changed, &mut last_days);
                    state.send_replace(shaped(
                        (&zone, locale.as_ref(), scale),
                        at,
                        clock,
                        sent_weather,
                        &changed,
                        &fixed,
                        (
                            todo.as_ref(),
                            showcase.as_ref(),
                            switches.as_ref(),
                            thermostat.as_ref(),
                        ),
                    ));
                    log::info!("{}", pushed(&sent_calendars, &changed));
                    (sent_calendars, sent_at) = (changed, Some(Instant::now()));
                } else {
                    push_at = Some(ready);
                }
            }
        }
        let (periods, states, hill) = match &mut weather {
            Some(w) => (Some(&mut w.periods), Some(&mut w.states), w.hill.as_mut()),
            None => (None, None, None),
        };
        let answers = calendars.as_mut().map(|c| &mut c.answers);
        let list = todo.as_mut().map(|t| &mut t.items);
        let pick = showcase.as_mut().map(|s| &mut s.pick);
        let flips = switches.as_mut();
        let dial = thermostat.as_mut().map(|t| &mut t.shown);
        // The first state's wait ends at the report deadline, or the weather's after it.
        let weather_wait = report_deadline
            .filter(|at| *at > Instant::now())
            .or(weather_deadline)
            .filter(|_| waiting_for_weather);
        let wait_until = weather_wait.unwrap_or_else(Instant::now);
        tokio::select! {
            changed = home.changed() => if changed.is_err() { return },
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() && !rebuilding => {
                (reshape, rebuilding) = (true, true);
            },
            // Only the first state follows the weather as it arrives. After it, a change wakes
            // the task to no effect, and a dropped sender still ends it.
            changed = changed(periods) =>
                if changed.is_err() { return } else { reshape |= waiting_for_weather },
            changed = changed(states) => if changed.is_err() {
                return;
            } else {
                reshape |= waiting_for_weather;
                // A report time can make a reading current that was left out as stale.
                recheck_weather |= due.is_some()
                    && sent_weather.is_some_and(|sent| sent.current.is_none());
            },
            // Read again every half hour: the hours that differ are sent at once.
            changed = changed(hill) => if changed.is_err() {
                return;
            } else {
                reshape |= waiting_for_weather;
                recheck_weather |= due.is_some();
            },
            // A whole state follows the calendars as they answer; otherwise they are compared.
            changed = changed(answers) => if changed.is_err() {
                return;
            } else {
                reshape |= waiting_for_calendars;
                check_calendars = true;
            },
            () = sleep_until(push_at.unwrap_or_else(Instant::now)), if push_at.is_some() => {
                check_calendars = true;
            },
            () = sleep_until(give_up_at.unwrap_or_else(Instant::now)),
                if give_up_at.is_some() && !forgiven => {
                (check_calendars, reshape) = (true, reshape | waiting_for_calendars);
            },
            changed = changed(list) => if changed.is_err() {
                return;
            } else {
                resend = true;
            },
            // Sent as the list is: with the weather and calendars last sent.
            changed = changed(pick) => if changed.is_err() {
                return;
            } else {
                resend = true;
            },
            changed = changed(flips) => if changed.is_err() {
                return;
            } else {
                resend = true;
            },
            changed = changed(dial) => if changed.is_err() {
                return;
            } else {
                resend = true;
            },
            () = sleep_until(wait_until), if waiting_for_weather => reshape = true,
            () = sleep_until(check_weather_at.unwrap_or_else(Instant::now)),
                if check_weather_at.is_some() => {
                (check_weather, check_weather_at) = (true, None);
            },
        }
    }
}

/// What a state carries: which widgets there are and where their data comes from.
pub struct Sources {
    /// Whether the clock is shown.
    pub clock: bool,
    pub weather: Option<WeatherSource>,
    pub calendars: Option<CalendarSource>,
    /// The widgets with no source: the option says all there is to them.
    pub fixed: Vec<FixedWidget>,
    pub todo: Option<TodoSource>,
    pub showcase: Option<ShowcaseSource>,
    /// What the actions widgets' switches show, when they have any.
    pub switches: Option<switches::Followed>,
    pub thermostat: Option<ThermostatSource>,
}

/// The thermostat's slot and what it shows: none until its entity has a state.
pub struct ThermostatSource {
    pub slot: SlotId,
    pub shown: thermostat::Followed,
}

/// The showcase's slot and what it shows: none until a source has answered.
pub struct ShowcaseSource {
    pub slot: SlotId,
    pub pick: watch::Receiver<Option<Pick>>,
}

/// The to-do widget's slot and its list's items as Home Assistant last sent them: none until the
/// first read.
pub struct TodoSource {
    pub slot: SlotId,
    pub items: watch::Receiver<Option<Vec<todo::Item>>>,
}

impl Sources {
    /// The clock alone.
    pub fn clock_only() -> Self {
        Sources {
            clock: true,
            weather: None,
            calendars: None,
            fixed: Vec::new(),
            todo: None,
            showcase: None,
            switches: None,
            thermostat: None,
        }
    }
}

/// The weather's inputs: the entity to show, the periods of its forecast, the entity states
/// that hold its temperature, and the hours of the days read for the hill, if any are read.
pub struct WeatherSource {
    pub entity: EntityId,
    pub periods: watch::Receiver<Option<Vec<Period>>>,
    pub states: watch::Receiver<States>,
    pub hill: Option<watch::Receiver<Vec<Day>>>,
}

/// The reason to send `latest` at an hourly check, or None to send nothing. `sent` is the weather
/// the device was last sent. `latest` is sent when its days changed or its temperature's whole
/// degree changed. A reading that appears or disappears, including one that went stale, counts
/// as a changed degree. A newer reading with the same degree is not sent, unless the device
/// would hide the reading sent before the next check (the device hides a reading
/// `CURRENT_SHOWN_FOR_S` after its `observed` stamp, less `RESEND_MARGIN_S` here), and the
/// latest reading is newer. Other hours for the hill are sent too.
fn reason_to_send(
    sent: Option<&Forecast>,
    latest: &Forecast,
    now: Timestamp,
) -> Option<&'static str> {
    let degrees = |forecast: &Forecast| forecast.current.map(|reading| reading.degrees);
    match sent {
        None => Some("the device had none"),
        Some(sent) if (sent.date, sent.days) != (latest.date, latest.days) => {
            Some("the days changed")
        }
        Some(sent) if degrees(sent) != degrees(latest) => Some("the temperature changed"),
        Some(sent) if sent.today != latest.today => Some("the day's hours changed"),
        Some(Forecast {
            current: Some(old), ..
        }) if latest
            .current
            .is_some_and(|new| new.observed > old.observed)
            && old.observed.0 + CURRENT_SHOWN_FOR_S - RESEND_MARGIN_S
                < now.as_second() + WEATHER_CHECK_EVERY.as_secs() as i64 =>
        {
            Some("the reading sent would soon be hidden")
        }
        Some(_) => None,
    }
}

/// The weather a state sent at `now` carries: the days from the latest periods, and the reading
/// from the entity's latest state unless that reading is stale. Whole states and hourly checks
/// both use it.
///
/// A part that Home Assistant does not have now stands in from `sent`, the weather last sent.
/// Without periods the days last sent stay, and the device places them by their date. Without
/// the entity the reading last sent stays until it is stale. None when a part is missing and
/// no weather was sent yet: after a start the periods and the entity arrive separately, and
/// the first state waits for both.
fn weather_to_send(
    zone: &TimeZone,
    now: Timestamp,
    source: &mut WeatherSource,
    sent: Option<Forecast>,
) -> Option<Forecast> {
    let periods = source.periods.borrow_and_update();
    let states = source.states.borrow_and_update();
    let days = match (periods.as_deref(), sent) {
        (Some(periods), _) => shape::forecast(zone, now, periods, None),
        (None, Some(sent)) => sent,
        (None, None) => return None,
    };
    let current = match (states.get(&source.entity), sent) {
        (Some(entity), _) => reading(entity),
        (None, Some(sent)) => sent.current,
        (None, None) => return None,
    };
    // The hours of the forecast's first day, and none of another day's.
    let today = source.hill.as_mut().and_then(|hill| {
        let hill = hill.borrow_and_update();
        let today = hill.iter().find(|day| day.date == days.date);
        today.map(|day| day.hours)
    });
    let latest = Forecast {
        current,
        today,
        ..days
    };
    Some(without_stale_reading(latest, now))
}

/// Whether the first read of the weather entity's report time is over.
fn report_read(weather: Option<&WeatherSource>) -> bool {
    weather.is_some_and(|w| w.states.borrow().report_read())
}

/// The calendar widgets and the answers of the calendars they show.
pub struct CalendarSource {
    /// Each widget's slot and calendars.
    pub widgets: Vec<CalendarWidget>,
    /// The latest answer of each calendar followed.
    pub answers: watch::Receiver<Answers>,
}

/// The window a calendar's 30 s are counted for: the one the clock is in, and the one the
/// answers were last asked for. A change of either starts the count again.
#[derive(Clone, Debug, PartialEq)]
struct GiveUpFor {
    now: Option<String>,
    asked: Option<String>,
}

impl GiveUpFor {
    fn of(source: &CalendarSource, zone: &TimeZone, now: Timestamp) -> Self {
        GiveUpFor {
            now: ha_calendar::window(zone, now).map(|window| window.start),
            asked: source.answers.borrow().window().map(str::to_owned),
        }
    }
}

impl CalendarSource {
    /// Whether every calendar of the widgets has answered, or been refused, for the window of the
    /// day `now` falls in. With `forgiven` a calendar that has not counts as failed, so it does.
    fn all_answered(&self, zone: &TimeZone, now: Timestamp, forgiven: bool) -> bool {
        if forgiven {
            return true;
        }
        let answers = self.answers.borrow();
        let window = ha_calendar::window(zone, now);
        window.is_some_and(|window| answers.window() == Some(window.start.as_str()))
            && self
                .widgets
                .iter()
                .flat_map(|w| &w.calendars)
                .all(|entity| answers.contains_key(entity))
    }

    /// Each widget's calendar from the answers now, for a state. A calendar that has not answered
    /// for the window of `now` counts as failed. A widget has none when the zone places no day of
    /// the window. What went wrong is logged once, over the calendars followed: a calendar two
    /// widgets show counts once in `failed` and `unusable`. `left_out` is summed over the widgets,
    /// because each widget leaves out the events of its own days. `last` is what the last shaping
    /// logged.
    fn shape(&self, zone: &TimeZone, now: Timestamp, last: &mut Problems) -> Vec<Placed> {
        let answers = self.answers.borrow();
        let current = ha_calendar::window(zone, now)
            .is_some_and(|window| answers.window() == Some(window.start.as_str()));
        let held = |entity: &EntityId| answers.get(entity).filter(|_| current);
        let mut problems = Problems::default();
        let placed: Vec<Placed> = self
            .widgets
            .iter()
            .map(|widget| {
                let held: Vec<&Answer> = widget
                    .calendars
                    .iter()
                    .map(|entity| held(entity).unwrap_or(&Answer::Failed))
                    .collect();
                let shaped = shape_widget(&held, zone, now);
                problems.left_out += shaped.as_ref().map_or(0, |s| s.problems.left_out);
                (widget.slot, shaped)
            })
            .collect();
        if placed.iter().any(|(_, shaped)| shaped.is_some()) {
            for entity in self.followed() {
                match held(entity) {
                    Some(answer @ Answer::Events(_)) => {
                        problems.unusable += calendar::unusable(answer)
                    }
                    _ => problems.failed += 1,
                }
            }
            problems.log(last);
            *last = problems;
        }
        placed
    }

    /// The calendars to send, if they differ from those `sent`. None while a calendar has not
    /// answered: a connection that is lost and comes back answers one calendar after another.
    fn changed(
        &self,
        zone: &TimeZone,
        now: Timestamp,
        sent: &[Placed],
        last: &mut Problems,
        forgiven: bool,
    ) -> Option<Vec<Placed>> {
        if !self.all_answered(zone, now, forgiven) {
            return None;
        }
        let latest = self.shape(zone, now, last);
        let unchanged =
            latest.len() == sent.len() && latest.iter().zip(sent).all(|(new, old)| same(new, old));
        (!unchanged).then_some(latest)
    }

    /// The calendars of the widgets, each once.
    fn followed(&self) -> Vec<&EntityId> {
        let mut all: Vec<&EntityId> = Vec::new();
        for entity in self.widgets.iter().flat_map(|w| &w.calendars) {
            if !all.contains(&entity) {
                all.push(entity);
            }
        }
        all
    }
}

/// The widget's calendar over its calendars' answers: none when the zone places no day.
fn shape_widget(answers: &[&Answer], zone: &TimeZone, now: Timestamp) -> Option<Shaped> {
    let days = shape::calendar_days(zone, now);
    if days == 0 {
        return None;
    }
    Some(calendar::shape(
        answers,
        shape::context(zone, now).tz,
        now,
        days,
    ))
}

/// A calendar widget's slot and its calendar, none when the zone places no day.
type Placed = (SlotId, Option<Shaped>);

/// Whether two widgets give the device the same calendar.
fn same(a: &Placed, b: &Placed) -> bool {
    match (&a.1, &b.1) {
        (Some(a), Some(b)) => a.same_calendar(b),
        (a, b) => a.is_none() == b.is_none(),
    }
}

/// The state for `now`: the clock if the widgets have one, the weather, each calendar widget in
/// its slot, and the to-do list, the showcase and the thermostat in theirs. A widget with no
/// calendar is left out, and so are a list not read yet, a showcase with nothing picked and a
/// thermostat with no state yet.
fn shaped(
    (zone, locale, temperature_scale): (&TimeZone, Option<&LocaleText>, TemperatureScale),
    now: Timestamp,
    clock: bool,
    weather: Option<Forecast>,
    calendars: &[Placed],
    fixed: &[FixedWidget],
    (todo, showcase, switches, thermostat): (
        Option<&TodoSource>,
        Option<&ShowcaseSource>,
        Option<&switches::Followed>,
        Option<&ThermostatSource>,
    ),
) -> Encoded {
    let labels = ClockLabels::at(zone, now);
    let events: Vec<_> = calendars
        .iter()
        .map(|(_, shaped)| shaped.as_ref().map(Shaped::events))
        .collect();
    let widgets = calendars
        .iter()
        .zip(&events)
        .filter_map(|((slot, shaped), events)| {
            Some((*slot, shaped.as_ref()?.calendar(events.as_ref()?)))
        })
        .collect();
    let list = todo.and_then(|t| {
        let list = todo::shape(t.items.borrow().as_ref()?, zone, now);
        Some((t.slot, list))
    });
    let todos = list.as_ref().map(|(_, list)| list.todos());
    let pick = showcase.and_then(|s| Some((s.slot, s.pick.borrow().clone()?)));
    let switches = switches.map(|s| s.borrow().clone()).unwrap_or_default();
    let actions = switches::actions(fixed, &switches);
    let timers = fixed.iter().filter(|w| w.kind == Fixed::Timers);
    let timers = timers.map(|w| (w.slot, Widget::Timers));
    let actions = actions
        .iter()
        .map(|(slot, buttons)| (*slot, Widget::Actions(buttons.as_slice().into())));
    let dial = thermostat.and_then(|t| Some((t.slot, (*t.shown.borrow())?)));
    let dial =
        dial.map(|(slot, shown)| (slot, Widget::Thermostat(shown.widget(temperature_scale))));
    let mut state = shape::state(
        shape::context(zone, now),
        clock.then(|| labels.clock()),
        weather,
        widgets,
        timers.chain(actions).chain(dial).collect(),
        list.as_ref()
            .zip(todos.as_deref())
            .map(|((slot, list), todos)| (*slot, list.list(todos))),
        pick.as_ref().map(|(slot, pick)| (*slot, pick.widget())),
    );
    // A language ICU cannot write has the device's own words, and still the house's scale.
    let text = locale.map_or(Locale::FALLBACK, LocaleText::locale);
    state.locale = Some(Locale {
        temperature_scale,
        ..text
    });
    Some(protocol::encode(&ToDevice::State(state)).into())
}

/// Says when the zone cannot place all the days of the calendar's window, as counts: a warning
/// or an error when the count differs from the one `last` was said for, and a trace otherwise.
fn log_calendar_days(
    zone: &TimeZone,
    now: Timestamp,
    calendars: &[Placed],
    last: &mut Option<usize>,
) {
    let days = shape::calendar_days(zone, now);
    let changed = last.replace(days) != Some(days);
    if calendars.is_empty() || days == protocol::calendar::DAYS_MAX {
        return;
    }
    if !changed {
        log::trace!("the zone places {days} days of the calendar's window");
    } else if days == 0 {
        log::error!("the zone places no day of the calendar's window: no calendar is sent");
    } else {
        log::warn!(
            "the zone places {days} days of the calendar's window: the calendar covers them"
        );
    }
}

/// The info line of a pushed calendar: counts only.
fn pushed(sent: &[Placed], now: &[Placed]) -> String {
    let changed = now
        .iter()
        .zip(sent)
        .filter(|(new, old)| !same(new, old))
        .count();
    let events: usize = now
        .iter()
        .flat_map(|(_, s)| s)
        .map(|s| s.events.len())
        .sum();
    format!(
        "calendar sent: {changed} of {} widgets changed, {events} events",
        now.len()
    )
}

/// Waits until `receiver` changes, and forever when there is no receiver. Returns an error when
/// the sender is gone.
async fn changed<T>(receiver: Option<&mut watch::Receiver<T>>) -> Result<(), RecvError> {
    match receiver {
        Some(receiver) => receiver.changed().await,
        None => std::future::pending().await,
    }
}

/// How long to wait after `now` before shaping again.
pub fn wait(zone: &TimeZone, now: Timestamp) -> Duration {
    let until = shape::next_change(zone, now).duration_since(now);
    Duration::try_from(until.max(SignedDuration::ZERO))
        .unwrap_or(LEAST_WAIT)
        .max(LEAST_WAIT)
}

/// The home as a file holds it, for a run without Home Assistant: `{"time_zone": "<name>"}`, and
/// a `language` tag if times are to be written its way.
pub fn read(text: &str) -> Result<Home, String> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "the home file is not valid JSON".to_string())?;
    let zone = json
        .get("time_zone")
        .and_then(|v| v.as_str())
        .ok_or("the home file has no time_zone")?;
    let language = json.get("language").and_then(|v| v.as_str());
    Ok(Home {
        connected: true,
        time_zone: Some(zone.into()),
        language: language.map(String::from),
        ..Home::default()
    })
}

/// A zone that falls back across midnight can have its next change at or before `now`;
/// waiting for that instant would loop.
const LEAST_WAIT: Duration = Duration::from_secs(60);

/// Added to the wait, so a wall clock that slews cannot wake the task just before midnight.
const MARGIN: Duration = Duration::from_secs(1);

/// The margin before the device's own limit on a reading, `CURRENT_SHOWN_FOR_S`, at which a
/// reading is sent again: a check must find the reading sent would pass the limit before the
/// check after it, and this is one more check interval to spare.
const RESEND_MARGIN_S: i64 = WEATHER_CHECK_EVERY.as_secs() as i64;

/// How long the first state waits for the first read of the weather entity's report time once
/// the rest of the weather is there. Home Assistant answers within a moment; the wait is for a
/// read that does not.
const REPORT_WAIT: Duration = Duration::from_secs(5);

/// How often the weather is compared with what the device was last sent. Every state the device
/// receives redraws the panel, so a change in the weather waits for the next check.
const WEATHER_CHECK_EVERY: Duration = Duration::from_secs(3600);

/// The least time between two states that carry a changed calendar.
const PUSH_EVERY: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::weather::{Day, Reading};
    use protocol::{Date, HourFormat, Read, UtcSeconds, overview};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::time::sleep;

    const HOUR: Duration = Duration::from_secs(3600);
    const EPOCH: Timestamp = Timestamp::UNIX_EPOCH;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    /// The clock and the weather.
    fn with(weather: WeatherSource) -> Sources {
        Sources {
            weather: Some(weather),
            ..Sources::clock_only()
        }
    }

    #[test]
    fn the_file_gives_the_zone() {
        let home = read(r#"{"time_zone": "Asia/Kolkata"}"#).unwrap();
        assert_eq!(home.time_zone.as_deref(), Some("Asia/Kolkata"));
        assert!(read("{}").is_err());
        assert!(read("nonsense").is_err());
    }

    #[test]
    fn the_wait_is_to_midnight_and_at_least_a_minute() {
        let ny = TimeZone::get("America/New_York").unwrap();
        assert_eq!(
            wait(&ny, at("2025-12-09T03:00:00Z")),
            Duration::from_secs(2 * 3600)
        );
        // Forward at 00:00, back at 01:00: the days around both changes are odd.
        let z = TimeZone::posix("CST5CDT,M3.2.0/0,M11.1.0/1").unwrap();
        let mut now = at("2025-03-08T00:00:00Z");
        let end = at("2025-03-11T00:00:00Z");
        let mut shortest = Duration::MAX;
        while now < end {
            shortest = shortest.min(wait(&z, now));
            now += SignedDuration::from_secs(30);
        }
        assert!(shortest >= LEAST_WAIT, "{shortest:?}");
        // A midnight 10 s away still waits the minute.
        assert_eq!(wait(&z, at("2025-03-08T04:59:50Z")), LEAST_WAIT);
    }

    #[tokio::test(start_paused = true)]
    async fn a_state_writes_times_and_degrees_as_the_house_does() {
        use TemperatureScale::{Celsius, Fahrenheit};
        let speaking = |language: Option<&str>| Home {
            connected: true,
            time_zone: Some("Europe/Berlin".into()),
            language: language.map(String::from),
            temperature_scale: Celsius,
            place: None,
        };
        let (home_tx, home_rx) = watch::channel(speaking(None));
        let (zone_tx, _zone_rx) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let now = || at("2025-12-09T03:00:00Z");
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, Sources::clock_only(), now));
        // The hours' format, Monday and the scale.
        let written = || {
            let state = state_rx.borrow().clone().expect("a state");
            let Ok(Read::Message(ToDevice::State(state))) = protocol::decode(&state) else {
                panic!("not a state");
            };
            let locale = state.locale.expect("a locale");
            let hours = locale.time.clock.hours;
            (
                hours,
                locale.weekdays[0].to_string(),
                locale.temperature_scale,
            )
        };
        // A language not said, or one ICU cannot write, has the device's built-in words.
        let built_in = (
            Locale::FALLBACK.time.clock.hours,
            "Mon".to_string(),
            Celsius,
        );
        sleep(Duration::from_secs(1)).await;
        assert_eq!(written(), built_in);
        // Home Assistant writes a region either way.
        for (language, expected) in [
            ("de", (HourFormat::HH, "Mo".to_string(), Celsius)),
            ("en_US", (HourFormat::h, "Mon".to_string(), Celsius)),
            ("xx", built_in.clone()),
        ] {
            home_tx.send_replace(speaking(Some(language)));
            sleep(Duration::from_secs(1)).await;
            assert_eq!(written(), expected, "{language}");
        }
        home_tx.send_modify(|home| home.temperature_scale = Fahrenheit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(written(), (built_in.0, built_in.1, Fahrenheit));
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_zone_after_a_known_one_changes_nothing() {
        let known = |name: &str| Home {
            connected: true,
            time_zone: Some(name.into()),
            ..Home::default()
        };
        let (home_tx, home_rx) = watch::channel(known("America/New_York"));
        let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let task = tokio::spawn(run(
            home_rx,
            zone_tx,
            state_tx,
            Sources::clock_only(),
            || at("2025-12-09T03:00:00Z"),
        ));
        sleep(Duration::from_secs(1)).await;
        let (state, zone) = (state_rx.borrow().clone(), zone_rx.borrow().clone());
        assert!(state.is_some());
        assert_ne!(zone, TimeZone::UTC);
        home_tx.send_replace(known("Not/A_Zone"));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(*state_rx.borrow(), state);
        assert_eq!(*zone_rx.borrow(), zone);
        task.abort();
    }

    /// A forecast for the tests. Two forecasts have the same days only if they have the same
    /// `high`. It has a reading unless `degrees` is None.
    fn forecast(high: i16, degrees: Option<i16>, observed: i64) -> Forecast {
        let mut days = [Day::EMPTY; 4];
        days[0].high = Some(high);
        Forecast {
            today: None,
            date: Date(20_000),
            days,
            current: degrees.map(|degrees| Reading {
                degrees,
                observed: UtcSeconds(observed),
            }),
        }
    }

    #[test]
    fn changed_days_are_a_reason_to_send() {
        let sent = forecast(1, Some(7), 0);
        let reason = reason_to_send(Some(&sent), &forecast(2, Some(7), 0), EPOCH);
        assert_eq!(reason, Some("the days changed"));
        let tomorrow = Forecast {
            date: Date(20_001),
            ..sent
        };
        assert!(reason_to_send(Some(&sent), &tomorrow, EPOCH).is_some());
        // When the device was sent no weather yet, any weather is sent.
        assert!(reason_to_send(None, &sent, EPOCH).is_some());
    }

    #[test]
    fn a_changed_whole_degree_is_a_reason_to_send() {
        let sent = forecast(1, Some(7), 0);
        let reason = reason_to_send(Some(&sent), &forecast(1, Some(8), 600), EPOCH);
        assert_eq!(reason, Some("the temperature changed"));
        // A reading that goes, and one that appears.
        let none = forecast(1, None, 0);
        assert!(reason_to_send(Some(&sent), &none, EPOCH).is_some());
        assert!(reason_to_send(Some(&none), &sent, EPOCH).is_some());
        // A newer stamp alone is no reason.
        assert_eq!(reason_to_send(Some(&sent), &sent, EPOCH), None);
        assert_eq!(
            reason_to_send(Some(&sent), &forecast(1, Some(7), 3600), EPOCH),
            None
        );
    }

    #[test]
    fn a_newer_reading_is_sent_when_the_one_sent_would_soon_be_hidden() {
        let limit = CURRENT_SHOWN_FOR_S;
        let sent = forecast(1, Some(7), 0);
        let newer = forecast(1, Some(7), limit);
        let check =
            |now: i64| reason_to_send(Some(&sent), &newer, Timestamp::from_second(now).unwrap());
        // The reading sent is hidden at `limit`. A check sends when less than two hours are
        // left: the next check, an hour on, would then find less than an hour.
        assert_eq!(check(limit - 2 * 3600), None);
        assert_eq!(
            check(limit - 2 * 3600 + 1),
            Some("the reading sent would soon be hidden")
        );
        // A reading that is not newer is not worth sending.
        let same = forecast(1, Some(7), 0);
        let now = Timestamp::from_second(limit - 3600).unwrap();
        assert_eq!(reason_to_send(Some(&sent), &same, now), None);
    }

    // In the weather tests the home is in New York, and the clock starts at 21:30 on the 8th
    // there. The first state is sent at the start, so the hourly checks fall on the hours after
    // it, and midnight comes half an hour after the second check.
    const START: &str = "2025-12-09T02:30:00Z";
    const ENTITY: &str = "weather.example";

    fn new_york() -> Home {
        Home {
            connected: true,
            time_zone: Some("America/New_York".into()),
            ..Home::default()
        }
    }

    fn period(start: &str, daytime: bool, high: i16) -> Period {
        Period {
            start: protocol::UtcMillis(at(start).as_millisecond()),
            daytime,
            temperature: Some(high),
            chance: None,
            condition: Some(protocol::weather::Condition::Cloudy),
        }
    }

    /// Three local days of daytime periods, each a degree warmer than the last.
    fn periods() -> Vec<Period> {
        vec![
            period("2025-12-08T13:00:00Z", true, 5),
            period("2025-12-09T13:00:00Z", true, 6),
            period("2025-12-10T13:00:00Z", true, 7),
        ]
    }

    /// The entity's state at `degrees`, last updated `seconds` after the start, and the first
    /// read of its report time over.
    fn states(degrees: f64, seconds: i64) -> States {
        let mut states = unread(degrees, seconds);
        states.end_report_read();
        states
    }

    /// As `states`, with the first read of the report time not over.
    fn unread(degrees: f64, seconds: i64) -> States {
        let updated = at(START).as_second() + seconds;
        let mut states = States::default();
        states.apply(&serde_json::json!({"a": {ENTITY: {
            "s": "cloudy",
            "a": {"temperature": degrees},
            "lc": updated,
            "lu": updated,
        }}}));
        states
    }

    /// The forecast in the state's Top 2, if it has one.
    fn forecast_in(state: &Encoded) -> Option<Forecast> {
        let bytes = state.as_ref()?;
        let Ok(protocol::Read::Message(ToDevice::State(state))) =
            protocol::decode::<ToDevice>(bytes)
        else {
            panic!("not a state");
        };
        let mut found = None;
        for slot in state.slots.iter() {
            match slot.widget {
                protocol::Widget::Weather(forecast) => {
                    assert_eq!(slot.id, protocol::overview::TOP_2);
                    found = Some(forecast);
                }
                _ => assert_eq!(slot.id, protocol::overview::TOP_1),
            }
        }
        found
    }

    struct Rig {
        periods: watch::Sender<Option<Vec<Period>>>,
        states: watch::Sender<States>,
        state: watch::Receiver<Encoded>,
        home: watch::Sender<Home>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Starts the task with `periods` and `states`. Its clock follows tokio's paused time.
    async fn rig(periods: Option<Vec<Period>>, states: States) -> Rig {
        let (home_tx, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let (periods_tx, periods_rx) = watch::channel(periods);
        let (states_tx, states_rx) = watch::channel(states);
        let (begun, start) = (Instant::now(), at(START));
        let weather = WeatherSource {
            hill: None,
            entity: ENTITY.into(),
            periods: periods_rx,
            states: states_rx,
        };
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, with(weather), move || {
            start + begun.elapsed()
        }));
        sleep(Duration::from_secs(1)).await;
        Rig {
            periods: periods_tx,
            states: states_tx,
            state: state_rx,
            home: home_tx,
            task,
        }
    }

    impl Rig {
        /// The forecast in the latest state. It marks that state as seen.
        fn forecast(&mut self) -> Option<Forecast> {
            forecast_in(&self.state.borrow_and_update())
        }

        /// True when a state was sent since this was last called.
        fn changed(&mut self) -> bool {
            let changed = self.state.has_changed().unwrap();
            self.state.mark_unchanged();
            changed
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_waits_for_the_hills_hours_and_the_days_own_are_sent_at_once() {
        let (_home_tx, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let (_periods_tx, periods_rx) = watch::channel(Some(periods()));
        let (_states_tx, states_rx) = watch::channel(states(7.4, 0));
        let (hill_tx, hill_rx) = watch::channel(Vec::new());
        let weather = WeatherSource {
            hill: Some(hill_rx),
            entity: ENTITY.into(),
            periods: periods_rx,
            states: states_rx,
        };
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, with(weather), || at(START)));
        let day = |date, degrees| crate::weather::hill::Day {
            date,
            hours: protocol::weather::Hours {
                degrees: [degrees; 25],
                sky: [0; 24],
                wind: [0; 24],
            },
        };
        sleep(Duration::from_secs(1)).await;
        assert!(state_rx.borrow().is_none());
        // Another day's hours end the wait and are not sent.
        hill_tx.send_replace(vec![day(Date(0), 3)]);
        sleep(Duration::from_secs(1)).await;
        let first = forecast_in(&state_rx.borrow()).unwrap();
        assert_eq!(first.today, None);
        hill_tx.send_replace(vec![day(Date(0), 3), day(first.date, 4)]);
        sleep(Duration::from_secs(1)).await;
        let second = forecast_in(&state_rx.borrow()).unwrap();
        assert_eq!(second.today, Some(day(first.date, 4).hours));
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_gives_the_same_bytes() {
        let run_once = || async {
            let (_home_tx, home_rx) = watch::channel(new_york());
            let (zone_tx, _) = watch::channel(TimeZone::UTC);
            let (state_tx, state_rx) = watch::channel(None);
            let (_periods_tx, periods_rx) = watch::channel(Some(periods()));
            let (_states_tx, states_rx) = watch::channel(states(7.4, 0));
            let weather = WeatherSource {
                hill: None,
                entity: ENTITY.into(),
                periods: periods_rx,
                states: states_rx,
            };
            let task = tokio::spawn(run(home_rx, zone_tx, state_tx, with(weather), || at(START)));
            sleep(Duration::from_secs(1)).await;
            task.abort();
            state_rx
        };
        let (first, second) = (run_once().await, run_once().await);
        let (first, second) = (first.borrow().clone(), second.borrow().clone());
        let zone = TimeZone::get("America/New_York").unwrap();
        let entity = states(7.4, 0);
        let expected = shaped(
            (&zone, None, TemperatureScale::Celsius),
            at(START),
            true,
            Some(shape::forecast(
                &zone,
                at(START),
                &periods(),
                entity.get(ENTITY),
            )),
            &[],
            &[],
            (None, None, None, None),
        );
        assert!(first.is_some());
        assert_eq!(first, second);
        assert_eq!(first, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fresh_reading_stays_while_the_forecast_is_lost() {
        // The reading sent first is an hour and a half old, and stale by the first check.
        let mut rig = rig(Some(periods()), states(7.4, -5400)).await;
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
        // Home Assistant has a newer reading with the same degree, which is not sent, and
        // then loses the forecast.
        rig.states.send_replace(states(7.2, 0));
        rig.periods.send_replace(None);
        sleep(HOUR).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn a_whole_state_without_periods_keeps_the_days_last_sent() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let first = rig.forecast().unwrap();
        rig.periods.send_replace(None);
        rig.states.send_replace(states(8.6, 0));
        // A new zone sends a whole state at once.
        rig.home.send_replace(Home {
            connected: true,
            time_zone: Some("America/Chicago".into()),
            ..Home::default()
        });
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        let sent = rig.forecast().unwrap();
        assert_eq!((sent.date, sent.days), (first.date, first.days));
        assert_eq!(sent.current.unwrap().degrees, 9);
        // Without the entity as well, the reading last sent stays too.
        rig.states.send_replace(States::default());
        rig.home.send_replace(new_york());
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast(), Some(sent));
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_weather_sender_ends_the_task_after_the_first_state() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        assert!(rig.forecast().is_some());
        let (periods, _) = watch::channel(None);
        drop(std::mem::replace(&mut rig.periods, periods));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.task.is_finished());
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_weather_entity_no_hourly_check_wakes_the_task() {
        let (_home_tx, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, mut state_rx) = watch::channel(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let task = tokio::spawn(run(
            home_rx,
            zone_tx,
            state_tx,
            Sources::clock_only(),
            move || {
                counted.fetch_add(1, Ordering::Relaxed);
                at(START)
            },
        ));
        sleep(Duration::from_secs(1)).await;
        assert!(state_rx.borrow_and_update().is_some());
        // The clock is read for the first state only: no hourly check runs without an entity.
        sleep(2 * HOUR).await;
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_waits_for_the_weather() {
        // The zone is known at once; the forecast and the entity's state come after.
        let mut rig = rig(None, States::default()).await;
        assert!(rig.state.borrow().is_none());
        rig.periods.send_replace(Some(periods()));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.state.borrow().is_none());
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn a_to_do_list_or_a_showcase_that_changes_is_sent_at_once_in_its_slot() {
        let (_home, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state) = watch::channel(None);
        let (items, items_rx) = watch::channel(None);
        let (pick, pick_rx) = watch::channel(None);
        let sources = Sources {
            todo: Some(TodoSource {
                slot: overview::MIDDLE_2,
                items: items_rx,
            }),
            showcase: Some(ShowcaseSource {
                slot: overview::MIDDLE_3,
                pick: pick_rx,
            }),
            ..Sources::clock_only()
        };
        let (begun, start) = (Instant::now(), at(START));
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, sources, move || {
            start + begun.elapsed()
        }));
        let item = |title: &str| todo::Item {
            uid: title.into(),
            title: title.into(),
            done: false,
            due: None,
        };
        let titles = || -> Option<Vec<String>> {
            let state = state.borrow();
            let Ok(protocol::Read::Message(ToDevice::State(state))) =
                protocol::decode::<ToDevice>(state.as_ref()?)
            else {
                panic!("not a state");
            };
            state.slots.iter().find_map(|slot| match slot.widget {
                protocol::Widget::Todo(list) => {
                    assert_eq!(slot.id, overview::MIDDLE_2);
                    Some(list.items.iter().map(|t| t.title.to_string()).collect())
                }
                _ => None,
            })
        };
        // The first state does not wait for the list.
        sleep(Duration::from_secs(1)).await;
        assert!(state.borrow().is_some());
        assert_eq!(titles(), None);
        items.send_replace(Some(vec![item("Bins")]));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(titles(), Some(vec!["Bins".to_string()]));
        let book = Pick {
            title: String::new(),
            caption: "\u{2605}".into(),
            note: "Read 2026".into(),
            picture: std::sync::Arc::new(crate::picture::Prepared {
                width: 504,
                height: 756,
                pixels: vec![7],
            }),
        };
        pick.send_replace(Some(book.clone()));
        sleep(Duration::from_secs(1)).await;
        let state = state.borrow().clone().unwrap();
        let Ok(protocol::Read::Message(ToDevice::State(state))) = protocol::decode(&state) else {
            panic!("not a state");
        };
        let shown = protocol::Slot {
            id: overview::MIDDLE_3,
            widget: protocol::Widget::Showcase(book.widget()),
        };
        assert!(state.slots.iter().any(|slot| slot == shown));
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_is_sent_without_weather_when_none_arrives() {
        let mut rig = rig(Some(periods()), States::default()).await;
        assert!(rig.state.borrow().is_none());
        sleep(ANSWER_WITHIN).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast(), None);
        // The weather that arrives later is sent at the next hourly check.
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(1)).await;
        assert!(!rig.changed());
        sleep(HOUR).await;
        assert!(rig.changed());
        assert!(rig.forecast().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_waits_for_the_first_report_read() {
        // The reading is three hours old by its update, and the read has not answered.
        let mut rig = rig(Some(periods()), unread(7.4, -3 * 3600)).await;
        sleep(Duration::from_secs(3)).await;
        assert!(rig.state.borrow().is_none());
        // The report arrives: the reading is current, and the first state has it.
        report(&rig, Duration::ZERO);
        rig.states.send_modify(|s| {
            s.end_report_read();
        });
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_that_ends_without_a_time_lets_the_first_state_go() {
        let mut rig = rig(Some(periods()), unread(7.4, -3 * 3600)).await;
        assert!(rig.state.borrow().is_none());
        rig.states.send_modify(|s| {
            s.end_report_read();
        });
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_report_that_comes_after_the_wait_sends_the_temperature_at_once() {
        let mut rig = rig(Some(periods()), unread(7.4, -3 * 3600)).await;
        sleep(REPORT_WAIT).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current, None);
        // The reading is current again with the report, and is not left for the hourly check.
        report(&rig, Duration::ZERO);
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
        // The hourly checks are where they were.
        sleep(HOUR - REPORT_WAIT).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn midnight_shifts_the_days() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let before = rig.forecast().unwrap();
        // A newer reading with the same degree after the first check, so that no reading is
        // near stale at the second check or at midnight.
        sleep(HOUR + HOUR / 2).await;
        rig.states.send_replace(states(7.4, 5400));
        assert!(!rig.changed());
        sleep(HOUR + Duration::from_secs(2)).await;
        assert!(rig.changed());
        let after = rig.forecast().unwrap();
        assert_eq!(after.date.0, before.date.0 + 1);
        assert_eq!(after.days[0], before.days[1]);
        assert_eq!(after.days[1], before.days[2]);
        assert_eq!(after.current.unwrap().degrees, 7);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
    }

    /// Tells the task the integration reported `after` the start.
    fn report(rig: &Rig, after: Duration) {
        let at = protocol::UtcMillis((at(START) + after).as_millisecond());
        rig.states.send_modify(|s| {
            s.report(ENTITY, at);
        });
    }

    #[tokio::test(start_paused = true)]
    async fn a_steady_reading_is_sent_again_before_the_device_hides_it() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let mut shown = rig.forecast().unwrap().current.unwrap();
        // The integration reports every 30 minutes, nothing changes, for a day. Midnight at 2.5 h
        // sends the whole state; the next is 24 h on, so the hourly checks must keep the reading
        // on the panel in between.
        for half_hours in 1..=44 {
            sleep(HOUR / 2).await;
            report(&rig, HOUR / 2 * half_hours);
            if rig.changed() {
                shown = rig.forecast().unwrap().current.unwrap();
            }
            let age =
                (HOUR / 2 * half_hours).as_secs() as i64 - shown.observed.0 + at(START).as_second();
            assert!(
                age < CURRENT_SHOWN_FOR_S,
                "{age} s old at {half_hours} half hours"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_goes_stale_while_home_assistant_is_lost() {
        let mut rig = rig(Some(periods()), states(7.4, -5400)).await;
        let first = rig.forecast().unwrap();
        rig.periods.send_replace(None);
        rig.states.send_replace(States::default());
        sleep(HOUR).await;
        assert!(rig.changed());
        let sent = rig.forecast().unwrap();
        assert_eq!(sent.current, None);
        assert_eq!(sent.days, first.days);
    }

    #[tokio::test(start_paused = true)]
    async fn a_whole_state_carries_the_weather_and_counts_as_sent() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
        // A changed degree, and then a new zone, which sends a whole state at once.
        rig.states.send_replace(states(8.6, 0));
        rig.home.send_replace(Home {
            connected: true,
            time_zone: Some("America/Chicago".into()),
            ..Home::default()
        });
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 9);
        // The hourly check finds nothing new to send.
        sleep(HOUR).await;
        assert!(!rig.changed());
    }

    // In the calendar tests the home is in Berlin, and a window is named by its start.
    const BERLIN_17: &str = "2026-12-17T00:00:00+01:00";
    const BERLIN_18: &str = "2026-12-18T00:00:00+01:00";
    const NOON: &str = "2026-12-17T10:30:00Z";
    /// 23:59:30 in Berlin, 30 s before the day ends.
    const LATE: &str = "2026-12-17T22:59:30Z";
    const FAMILY: &str = "calendar.family";
    const WORK: &str = "calendar.work";

    fn holiday() -> serde_json::Value {
        serde_json::json!({"start": "2026-12-18", "end": "2026-12-19",
                           "summary": "Invented holiday", "all_day": true})
    }

    fn dinner() -> serde_json::Value {
        serde_json::json!({"start": "2026-12-19", "end": "2026-12-20",
                           "summary": "Invented dinner", "all_day": true})
    }

    fn brunch() -> serde_json::Value {
        serde_json::json!({"start": "2026-12-21", "end": "2026-12-22",
                           "summary": "Invented brunch", "all_day": true})
    }

    fn answer(events: Vec<serde_json::Value>) -> Answer {
        Answer::read(Some(&serde_json::Value::Array(events))).unwrap()
    }

    /// The answers to the window starting at `window`, as the session leaves them.
    fn asked(window: &str, held: &[(&str, Answer)]) -> Answers {
        let mut answers = Answers::new();
        answers.ask(window);
        for (entity, answer) in held {
            answers.insert(entity.to_string(), answer.clone());
        }
        answers
    }

    fn widget(slot: SlotId, calendars: &[&str]) -> CalendarWidget {
        CalendarWidget {
            slot,
            calendars: calendars.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn berlin() -> Home {
        Home {
            connected: true,
            time_zone: Some("Europe/Berlin".into()),
            ..Home::default()
        }
    }

    /// A calendar widget of a state: its slot, how many events each day has, its titles.
    type Seen = (SlotId, [u16; 4], Vec<String>);

    /// The forecast and the calendar widgets of a state.
    fn slots_in(state: &Encoded) -> (Option<Forecast>, Vec<Seen>) {
        let bytes = state.as_ref().unwrap();
        let Ok(protocol::Read::Message(ToDevice::State(state))) =
            protocol::decode::<ToDevice>(bytes)
        else {
            panic!("not a state");
        };
        let (mut forecast, mut calendars) = (None, Vec::new());
        for slot in state.slots.iter() {
            match slot.widget {
                protocol::Widget::Weather(f) => forecast = Some(f),
                protocol::Widget::Calendar(c) => calendars.push((
                    slot.id,
                    c.event_counts,
                    c.events.iter().map(|e| e.title.to_string()).collect(),
                )),
                _ => {}
            }
        }
        (forecast, calendars)
    }

    struct CalendarRig {
        answers: watch::Sender<Answers>,
        home: watch::Sender<Home>,
        state: watch::Receiver<Encoded>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for CalendarRig {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Starts the task with the calendar widgets, their `answers` and `weather`, the clock at
    /// `start`. It returns a second on.
    async fn calendar_rig(
        start: &str,
        widgets: Vec<CalendarWidget>,
        answers: Answers,
        weather: Option<WeatherSource>,
        home: Home,
    ) -> CalendarRig {
        let (home_tx, home_rx) = watch::channel(home);
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let (answers_tx, answers_rx) = watch::channel(answers);
        let (begun, start) = (Instant::now(), at(start));
        let widgets = Sources {
            clock: true,
            weather,
            calendars: Some(CalendarSource {
                widgets,
                answers: answers_rx,
            }),
            ..Sources::clock_only()
        };
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, widgets, move || {
            start + begun.elapsed()
        }));
        sleep(Duration::from_secs(1)).await;
        CalendarRig {
            answers: answers_tx,
            home: home_tx,
            state: state_rx,
            task,
        }
    }

    impl CalendarRig {
        /// The next state within `wait`, and the calendars in it.
        async fn next(&mut self, wait: Duration) -> Option<Vec<Seen>> {
            tokio::time::timeout(wait, self.state.changed())
                .await
                .ok()?
                .ok()?;
            Some(slots_in(&self.state.borrow_and_update()).1)
        }

        /// The calendars of the latest state, which it marks as seen.
        fn calendars(&mut self) -> Vec<Seen> {
            slots_in(&self.state.borrow_and_update()).1
        }

        fn changed(&mut self) -> bool {
            let changed = self.state.has_changed().unwrap();
            self.state.mark_unchanged();
            changed
        }
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[tokio::test(start_paused = true)]
    async fn a_calendar_that_never_answers_does_not_hold_back_the_others() {
        // The work calendar is silent; the family calendar answers.
        let answers = asked(BERLIN_17, &[(FAMILY, answer(vec![holiday()]))]);
        let widgets = vec![
            widget(overview::MIDDLE_1, &[FAMILY]),
            widget(overview::BOTTOM_2, &[WORK]),
        ];
        let mut rig = calendar_rig(NOON, widgets, answers, None, berlin()).await;
        assert!(rig.next(Duration::from_secs(25)).await.is_none());
        let first = rig.next(Duration::from_secs(10)).await.unwrap();
        assert_eq!(first[0].2, ["Invented holiday"]);
        assert_eq!(first[1].1, [0; 4]);
        // The family calendar changes, and goes out with the work calendar failed.
        rig.answers.send_modify(|a| {
            a.insert(FAMILY.into(), answer(vec![holiday(), dinner()]));
        });
        let pushed = rig.next(Duration::from_secs(60)).await.unwrap();
        assert_eq!(pushed[0].2, ["Invented holiday", "Invented dinner"]);
        assert_eq!(pushed[1].1, [0; 4]);
        assert!(rig.next(Duration::from_secs(300)).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_day_sends_one_state_with_the_new_days_answers() {
        let answers = asked(BERLIN_17, &[(FAMILY, answer(vec![holiday()]))]);
        let widgets = vec![widget(overview::MIDDLE_1, &[FAMILY])];
        let mut rig = calendar_rig(LATE, widgets, answers, None, berlin()).await;
        let first = rig.calendars();
        assert_eq!(first[0].1, [0, 1, 0, 0]);
        // The day ends and the task has nothing for the new window yet.
        sleep(Duration::from_millis(60_500)).await;
        assert!(!rig.changed());
        // The session asks again, and the answers come after.
        rig.answers.send_modify(|a| a.ask(BERLIN_18));
        sleep(Duration::from_millis(100)).await;
        assert!(!rig.changed());
        rig.answers.send_modify(|a| {
            a.insert(FAMILY.into(), answer(vec![holiday(), brunch()]));
        });
        sleep(Duration::from_millis(100)).await;
        assert!(rig.changed());
        // The state holds the new last day, and no second state follows.
        let sent = rig.calendars();
        assert_eq!(sent[0].1, [1, 0, 0, 1]);
        assert_eq!(sent[0].2, ["Invented holiday", "Invented brunch"]);
        assert!(rig.next(Duration::from_secs(300)).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_day_sends_one_state_whichever_comes_first() {
        // The session asks again and the calendars answer after the day ends and before the
        // day's state is due, a minute on.
        let answers = asked(BERLIN_17, &[(FAMILY, answer(vec![holiday()]))]);
        let widgets = vec![widget(overview::MIDDLE_1, &[FAMILY])];
        let mut rig = calendar_rig(LATE, widgets, answers, None, berlin()).await;
        rig.calendars();
        sleep(Duration::from_millis(29_700)).await;
        assert!(!rig.changed());
        rig.answers.send_modify(|a| {
            a.ask(BERLIN_18);
            a.insert(FAMILY.into(), answer(vec![holiday(), brunch()]));
        });
        sleep(Duration::from_millis(100)).await;
        assert!(!rig.changed());
        let sent = rig.next(Duration::from_secs(40)).await.unwrap();
        assert_eq!(sent[0].2, ["Invented holiday", "Invented brunch"]);
        assert!(rig.next(Duration::from_secs(300)).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_calendar_does_not_fail_the_next_windows_calendars() {
        let answers = asked(BERLIN_17, &[(FAMILY, answer(vec![holiday()]))]);
        let widgets = vec![
            widget(overview::MIDDLE_1, &[FAMILY]),
            widget(overview::BOTTOM_2, &[WORK]),
        ];
        let mut rig = calendar_rig(NOON, widgets, answers, None, berlin()).await;
        // The work calendar is given up on, and the first state goes out without it.
        assert!(rig.next(Duration::from_secs(40)).await.is_some());
        // The day ends: no state goes out from the answers of the old window.
        sleep(Duration::from_secs(45_003 - 31)).await;
        assert!(!rig.changed());
        // The new window is asked, and the family calendar answers: the silent one still has
        // its own 30 s.
        rig.answers.send_modify(|a| {
            a.ask(BERLIN_18);
            a.insert(FAMILY.into(), answer(vec![holiday(), brunch()]));
        });
        assert!(rig.next(Duration::from_secs(25)).await.is_none());
        let sent = rig.next(Duration::from_secs(10)).await.unwrap();
        assert_eq!(sent[0].2, ["Invented holiday", "Invented brunch"]);
        assert_eq!(sent[1].1, [0; 4]);
        assert!(rig.next(Duration::from_secs(300)).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn with_home_assistant_away_over_midnight_nothing_is_sent_until_it_answers() {
        let answers = asked(BERLIN_17, &[(FAMILY, answer(vec![holiday()]))]);
        let widgets = vec![widget(overview::MIDDLE_1, &[FAMILY])];
        let mut rig = calendar_rig(LATE, widgets, answers, None, berlin()).await;
        rig.calendars();
        sleep(Duration::from_secs(9)).await;
        rig.home.send_modify(|h| h.connected = false);
        rig.answers.send_replace(Answers::new());
        // The day ends and a long time passes: the device keeps its state.
        assert!(rig.next(Duration::from_secs(3600)).await.is_none());
        // Home Assistant returns: nothing goes out before the calendars answer.
        rig.home.send_modify(|h| h.connected = true);
        rig.answers.send_modify(|a| a.ask(BERLIN_18));
        assert!(rig.next(Duration::from_secs(20)).await.is_none());
        rig.answers.send_modify(|a| {
            a.insert(FAMILY.into(), answer(vec![holiday(), brunch()]));
        });
        let sent = rig.next(Duration::from_secs(60)).await.unwrap();
        assert_eq!(sent[0].2, ["Invented holiday", "Invented brunch"]);
        assert!(rig.next(Duration::from_secs(300)).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_with_home_assistant_away_sends_nothing() {
        let widgets = vec![widget(overview::MIDDLE_1, &[FAMILY])];
        let home = Home {
            connected: false,
            ..berlin()
        };
        let mut rig = calendar_rig(NOON, widgets, Answers::new(), None, home).await;
        assert!(rig.next(Duration::from_secs(3600)).await.is_none());
        rig.home.send_modify(|h| h.connected = true);
        rig.answers.send_modify(|a| {
            a.ask(BERLIN_17);
            a.insert(FAMILY.into(), answer(vec![holiday()]));
        });
        assert!(rig.next(Duration::from_secs(5)).await.is_some());
    }

    fn ny_calendar() -> serde_json::Value {
        serde_json::json!({"start": "2025-12-09", "end": "2025-12-10",
                           "summary": "Invented holiday", "all_day": true})
    }

    fn ny_event(day: u8, title: &str) -> serde_json::Value {
        serde_json::json!({"start": format!("2025-12-{day:02}"),
                           "end": format!("2025-12-{:02}", day + 1),
                           "summary": title, "all_day": true})
    }

    #[tokio::test(start_paused = true)]
    async fn the_hourly_weather_check_sends_the_calendars_with_it() {
        let (_periods_tx, periods_rx) = watch::channel(Some(periods()));
        let (states_tx, states_rx) = watch::channel(states(7.4, 0));
        let weather = WeatherSource {
            hill: None,
            entity: ENTITY.into(),
            periods: periods_rx,
            states: states_rx,
        };
        let window = "2025-12-08T00:00:00-05:00";
        let answers = asked(window, &[(FAMILY, answer(vec![ny_calendar()]))]);
        let widgets = vec![widget(overview::MIDDLE_1, &[FAMILY])];
        let mut rig = calendar_rig(START, widgets, answers, Some(weather), new_york()).await;
        assert!(rig.changed());
        // A new whole degree is waiting for the hourly check.
        states_tx.send_replace(states(8.6, 0));
        let held = |extra: &[serde_json::Value]| {
            let mut all = vec![ny_calendar()];
            all.extend(extra.iter().cloned());
            answer(all)
        };
        sleep(Duration::from_secs(3574)).await;
        assert!(!rig.changed());
        // A change is sent at once; the next one waits for the spacing.
        let first = ny_event(10, "Invented lunch");
        rig.answers
            .send_modify(|a| _ = a.insert(FAMILY.into(), held(std::slice::from_ref(&first))));
        sleep(SECOND).await;
        assert!(rig.changed());
        sleep(Duration::from_secs(9)).await;
        let second = ny_event(11, "Invented dinner");
        rig.answers
            .send_modify(|a| _ = a.insert(FAMILY.into(), held(&[first, second])));
        sleep(Duration::from_secs(10)).await;
        assert!(!rig.changed());
        // The hourly check sends the weather and the calendar as it is, and the push waiting is
        // not sent after.
        sleep(Duration::from_secs(10)).await;
        assert!(rig.changed());
        let (forecast, calendars) = slots_in(&rig.state.borrow().clone());
        assert_eq!(forecast.unwrap().current.unwrap().degrees, 9);
        assert_eq!(
            calendars[0].2,
            ["Invented holiday", "Invented lunch", "Invented dinner"]
        );
        sleep(Duration::from_secs(300)).await;
        assert!(!rig.changed());
    }
}

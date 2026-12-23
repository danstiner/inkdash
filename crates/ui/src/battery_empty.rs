//! The empty-battery screen: a still screen that says the battery is empty, what to do, and
//! since when.

use localepack::Strings;
use protocol::{Locale, UtcMillis, write_time};
use slint::ComponentHandle;

use crate::dashboard::{self, Seen};
use crate::strings::{Key, text};
use crate::{App, EmptyBattery, View};

/// Shows the screen on `app`, with the time it began if it is known. The words are the pack's,
/// or else English.
pub fn show(app: &App, pack: Option<Strings<'_>>, since: Option<&str>) {
    let words = app.global::<EmptyBattery>();
    words.set_heading(text(pack, Key::PackBatteryEmpty).into());
    words.set_instruction(text(pack, Key::PackBatteryPlugIn).into());
    words.set_since(since.unwrap_or("").into());
    app.set_view(View::BatteryEmpty);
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
}

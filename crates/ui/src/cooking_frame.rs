//! Gives the Cook button and the cooking pages' frame what the rules say.

use localepack::Strings;
use slint::ComponentHandle;

use crate::cooking::{Page, View};
use crate::dashboard::ClockText;
use crate::strings::{Key, text};
use crate::{App, Cooking};

/// Sets what did not come, in the pack's language or else English, and whether the Cook button
/// waits. The words are set only when they differ: making Slint's string allocates.
pub fn show(app: &App, pack: Option<Strings<'_>>, view: &View) {
    let cooking = app.global::<Cooking>();
    let failure = match view.failed {
        None => "",
        Some(Page::Picker) => text(pack, Key::PackCookCookbookFailed),
        Some(Page::Recipe(_)) => text(pack, Key::PackCookRecipeFailed),
    };
    if cooking.get_failure() != failure {
        cooking.set_failure(failure.into());
    }
    cooking.set_pending(view.waiting.is_some());
}

/// Gives the side column its time and day. Slint redraws only a text that changed, so a minute
/// is the digits alone.
pub fn show_clock(app: &App, text: &ClockText) {
    let clock = app.global::<crate::ClockText>();
    clock.set_hours(text.hours.as_str().into());
    clock.set_rest(format!("{}{}", text.separator, text.minutes).into());
    clock.set_weekday(text.weekday.as_str().into());
    clock.set_date(text.date.as_str().into());
}

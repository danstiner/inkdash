//! The toast that says a tap did not do what it asked: a request of the add-on that ended
//! without `Done`.

use std::time::Duration;

use localepack::Strings;
use protocol::{RequestKind, RequestResult};
use slint::ComponentHandle;

use crate::strings::{Key, text};
use crate::{App, Toast};

/// How long a toast stays up.
pub const SHOWN_FOR: Duration = Duration::from_secs(5);

/// What a toast says.
pub struct Words {
    heading: Key,
    detail: Key,
}

/// The toast for a request of `kind` that ended with `result`, none when no response came. A
/// request that was done has none, nor one no tap made (a picture), nor a cooking page's copy,
/// whose page says so itself.
pub fn words(kind: RequestKind, result: Option<RequestResult>) -> Option<Words> {
    use RequestKind::*;
    let heading = match kind {
        _ if result == Some(RequestResult::Done) => return None,
        SetTodo { .. } => Key::PackFailedTodo,
        SetSwitch { .. } => Key::PackFailedSwitch,
        SetThermostat { .. } => Key::PackFailedThermostat,
        StartTimer { .. } | Pause { .. } | Resume { .. } | Dismiss { .. } => Key::PackFailedTimer,
        WeatherPage => Key::PackFailedWeather,
        Cookbook { .. } | Recipe { .. } | Picture { .. } | Unknown => return None,
    };
    let detail = match result {
        None | Some(RequestResult::TimedOut) => Key::PackFailedNoAnswer,
        Some(RequestResult::Home | RequestResult::NotAllowed) => Key::PackFailedRefused,
        Some(_) => Key::PackFailedTryAgain,
    };
    Some(Words { heading, detail })
}

/// Shows the toast over the view that is showing, in the pack's words or else English.
pub fn show(app: &App, pack: Option<Strings<'_>>, words: &Words) {
    let toast = app.global::<Toast>();
    toast.set_heading(text(pack, words.heading).into());
    toast.set_detail(text(pack, words.detail).into());
    toast.set_shown(true);
}

/// Takes the toast down.
pub fn hide(app: &App) {
    app.global::<Toast>().set_shown(false);
}

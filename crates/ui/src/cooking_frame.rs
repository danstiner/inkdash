//! Gives the Cook button and the cooking pages' frame what the rules say.

use localepack::Strings;
use slint::ComponentHandle;

use crate::cooking::{Page, View};
use crate::strings::{Key, text};
use crate::{App, Cooking};

/// Sets what did not come, in the pack's language or else English, and whether the Cook button
/// waits. The words are set only when they differ: making Slint's string allocates.
pub fn show(app: &App, pack: Option<Strings<'_>>, view: &View) {
    let cooking = app.global::<Cooking>();
    let failure = match view.failed() {
        None => "",
        Some(Page::Picker) => text(pack, Key::PackCookCookbookFailed),
        Some(Page::Recipe(_)) => text(pack, Key::PackCookRecipeFailed),
    };
    if cooking.get_failure() != failure {
        cooking.set_failure(failure.into());
    }
    cooking.set_pending(view.waiting().is_some());
}

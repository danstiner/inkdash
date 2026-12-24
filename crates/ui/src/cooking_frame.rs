//! Gives the Cook button and the cooking pages' frame what the rules say.

use localepack::Strings;
use slint::ComponentHandle;

use crate::cooking::{Page, View};
use crate::strings::{Key, text};
use crate::{App, Cooking};

/// Sets the failure row's words and whether the Cook button waits. The words are set only when
/// they differ: making Slint's string allocates.
pub fn show(app: &App, pack: Option<Strings<'_>>, view: &View) {
    let cooking = app.global::<Cooking>();
    let failure = failure(pack, view.failed());
    if cooking.get_failure() != failure {
        cooking.set_failure(failure.into());
    }
    // A page that waits from an open page has its own control pressed.
    cooking.set_pending(view.waiting().is_some() && view.shown().is_none());
}

/// The failure row's words for `page`, in the pack's language or else English.
pub fn failure<'a>(pack: Option<Strings<'a>>, page: Option<Page>) -> &'a str {
    match page {
        None => "",
        Some(Page::Picker) => text(pack, Key::PackCookCookbookFailed),
        Some(Page::Recipe(_)) => text(pack, Key::PackCookRecipeFailed),
    }
}

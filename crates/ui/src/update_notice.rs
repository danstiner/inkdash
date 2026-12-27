//! The update pop-up, shown over whatever view is up just before the device restarts for an
//! update.

use localepack::Strings;
use render::{Controller, Runner};
use slint::ComponentHandle;

use crate::strings::{Key, text};
use crate::{App, Updating};

/// Shows the pop-up on `app`, over the view that is showing. The words are the pack's, or else
/// English. Nothing takes it down: the restart does.
pub fn show(app: &App, pack: Option<Strings<'_>>) {
    let words = app.global::<Updating>();
    words.set_heading(text(pack, Key::PackUpdating).into());
    words.set_detail(text(pack, Key::PackUpdatingBackSoon).into());
    words.set_shown(true);
}

/// Puts the pop-up on `runner`'s panel, over the view that is showing. The caller hands the
/// runner no touch report after it, and steps it until it has settled.
pub fn show_on<C: Controller>(runner: &mut Runner<App, C>, pack: Option<Strings<'_>>) {
    // A finger resting on a control holds an update over it back until its lift, which the
    // caller will not report.
    runner.end_touch();
    runner.change(|app| show(app, pack));
    // A control pressed since the last whole-screen draw is black and white in its box, and so
    // would the pop-up over it be: the boxes end in the same draw.
    runner.clean_up(&[]);
}

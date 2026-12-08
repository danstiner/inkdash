//! Nothing here builds a font collection: this binary has no test that does.

use ui::{fonts, printable};

#[test]
fn covers_needs_no_install() {
    assert!(fonts::covers('e') && !fonts::covers('\u{e000}'));
    assert!(fonts::covers('\u{e9}'));
    assert_eq!(fonts::builds(), 0);
}

#[test]
fn printable_parses_no_font() {
    assert_eq!(
        printable("Caf\u{e9} \u{1f600} 20\u{b0}C"),
        "Caf\u{e9} \u{1f600}\u{fe0f} 20\u{b0}C"
    );
    assert_eq!(fonts::builds(), 0);
}

//! Text as the device draws it.

use unicode_normalization::UnicodeNormalization;

/// `text` in NFC: the device draws what it is sent.
pub fn display(text: &str) -> String {
    text.nfc().collect()
}

#[cfg(test)]
mod tests {
    use super::display;

    #[test]
    fn text_is_composed() {
        assert_eq!(display("e\u{301}"), "\u{e9}");
    }

    #[test]
    fn text_keeps_zero_width_spaces() {
        assert_eq!(display("a\u{200b}b"), "a\u{200b}b");
    }
}

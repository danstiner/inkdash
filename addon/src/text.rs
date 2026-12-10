//! Text as the device draws it.

use icu_properties::CodePointSetData;
use icu_properties::props::{Emoji, EmojiModifier, RegionalIndicator};
use unicode_normalization::UnicodeNormalization;

/// U+FE0F, which asks for emoji presentation: the device's shaper sends a cluster to the emoji
/// font from any script only with it.
const EMOJI_PRESENTATION: char = '\u{fe0f}';

/// `text` in NFC and prepared: the device draws what it is sent.
pub fn display(text: &str) -> String {
    prepare(&text.nfc().collect::<String>())
}

/// `text` as the device should draw it.
///
/// - Every emoji gets U+FE0F after it unless a variation selector already follows. The `Emoji`
///   property is the one parley's shaper takes as a candidate (with `Extended_Pictographic`,
///   which adds only unassigned code points), and the one UTS #51 gives presentation sequences.
/// - ASCII digits, `#` and `*` have it too but are text, and stay bare.
/// - A sequence stays whole: no selector goes before a skin tone or tag, inside a flag, or after
///   a modifier. A selector before U+200D is valid.
/// - Tab, CR, U+0085, U+2028, U+2029 and U+3000 become a space. Runs of spaces collapse to one,
///   none stays beside a line break (so "\r\n" is one break), and the ends are trimmed.
/// - Everything else is kept, combining marks and characters the fonts lack included.
fn prepare(text: &str) -> String {
    let emoji = CodePointSetData::new::<Emoji>();
    let modifier = CodePointSetData::new::<EmojiModifier>();
    let regional = CodePointSetData::new::<RegionalIndicator>();
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let c = match c {
            '\t' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{3000}' => ' ',
            c => c,
        };
        // No space doubled, after a line break or before one.
        if c == ' ' && out.ends_with([' ', '\n']) {
            continue;
        }
        if c == '\n' && out.ends_with(' ') {
            out.pop();
        }
        out.push(c);
        let bare = c.is_ascii() || modifier.contains(c) || regional.contains(c);
        let joins = matches!(
            chars.peek(),
            Some('\u{fe0e}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
        ) || chars.peek().is_some_and(|&n| modifier.contains(n));
        if emoji.contains(c) && !bare && !joins {
            out.push(EMOJI_PRESENTATION);
        }
    }
    out.trim_matches(' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::{display, prepare};

    #[test]
    fn text_is_composed() {
        assert_eq!(display("e\u{301}"), "\u{e9}");
    }

    #[test]
    fn text_keeps_zero_width_spaces() {
        assert_eq!(display("a\u{200b}b"), "a\u{200b}b");
    }

    #[test]
    fn text_emoji_get_a_presentation_selector() {
        for c in ['\u{263a}', '\u{2764}', '\u{2708}', '\u{1f600}'] {
            assert_eq!(prepare(&format!("a{c}b")), format!("a{c}\u{fe0f}b"));
        }
    }

    #[test]
    fn an_existing_selector_stays_alone() {
        assert_eq!(prepare("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
        assert_eq!(prepare("\u{2764}\u{fe0e}"), "\u{2764}\u{fe0e}");
    }

    #[test]
    fn ascii_text_gets_no_selector() {
        assert_eq!(prepare("1 # * 9"), "1 # * 9");
    }

    #[test]
    fn sequences_stay_whole() {
        // Family: three people joined; a selector before each joiner is valid.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let got = prepare(family);
        assert_eq!(got.replace('\u{fe0f}', ""), family);
        assert!(!got.contains("\u{fe0f}\u{1f3fd}"));
        // A skin tone follows its base directly, and nothing follows the tone but the selector.
        assert_eq!(prepare("\u{1f44d}\u{1f3fd}"), "\u{1f44d}\u{1f3fd}");
        // A flag is two indicators.
        assert_eq!(prepare("\u{1f1e9}\u{1f1ea}"), "\u{1f1e9}\u{1f1ea}");
        // A text-default base before a joiner gets its selector.
        assert_eq!(
            prepare("\u{1f3f3}\u{200d}\u{1f308}"),
            "\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}\u{fe0f}"
        );
        // A subdivision flag: base and tags.
        let scotland = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        assert_eq!(prepare(scotland), scotland);
    }

    #[test]
    fn other_scripts_and_marks_pass_through() {
        for text in ["\u{5065}\u{592a}", "\u{e2b}\u{e32}", "e\u{301}"] {
            assert_eq!(prepare(text), text);
        }
    }

    #[test]
    fn white_space_is_normalised() {
        assert_eq!(prepare("a\tb"), "a b");
        assert_eq!(
            prepare("a\rb\u{85}c\u{2028}d\u{2029}e\u{3000}f"),
            "a b c d e f"
        );
        assert_eq!(prepare("a \t b"), "a b");
        assert_eq!(prepare("a\nb"), "a\nb");
        assert_eq!(prepare("a\r\nb"), "a\nb");
        assert_eq!(prepare("a\n\tb"), "a\nb");
        assert_eq!(prepare("a \nb"), "a\nb");
        assert_eq!(prepare("  a  "), "a");
        assert_eq!(prepare("9\u{a0}am"), "9\u{a0}am");
    }

    #[test]
    fn display_prepares() {
        assert_eq!(display(" \u{2764} "), "\u{2764}\u{fe0f}");
    }
}

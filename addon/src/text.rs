//! Text as the device draws it.

use icu_properties::props::{Emoji, EmojiModifier, GeneralCategory, RegionalIndicator};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::GraphemeClusterSegmenter;
use unicode_normalization::UnicodeNormalization;

/// U+FE0F, which asks for emoji presentation: the device's shaper sends a cluster to the emoji
/// font from any script only with it.
const EMOJI_PRESENTATION: char = '\u{fe0f}';

/// `text` in NFC, with emoji prepared: the device draws what it is sent.
pub fn display(text: &str) -> String {
    prepare(&text.nfc().collect::<String>())
}

/// `text` as the device should draw it: U+FE0F after every emoji.
///
/// - A variation selector already after an emoji is left alone.
/// - The `Emoji` property is the one parley's shaper takes as a candidate (with
///   `Extended_Pictographic`, which adds only unassigned code points), and the one UTS #51 gives
///   presentation sequences.
/// - ASCII digits, `#` and `*` have it too but are text, and stay bare.
/// - A sequence stays whole: no selector goes before a skin tone or tag, inside a flag, or after
///   a modifier. A selector before U+200D is valid.
/// - Everything else is kept, combining marks and characters the fonts lack included.
fn prepare(text: &str) -> String {
    let emoji = CodePointSetData::new::<Emoji>();
    let modifier = CodePointSetData::new::<EmojiModifier>();
    let regional = CodePointSetData::new::<RegionalIndicator>();
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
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
    out
}

/// What a text ends in when it is cut.
pub const ELLIPSIS: &str = "\u{2026}";

/// `text` in at most `max` bytes: a longer one is cut at a grapheme boundary and ended with an
/// ellipsis.
pub fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let at = boundaries(text)
        .into_iter()
        .take_while(|&at| at <= max - ELLIPSIS.len())
        .last()
        .unwrap_or(0);
    format!("{}{ELLIPSIS}", trim(&text[..at]))
}

/// The text without the grapheme clusters at its ends that hold only whitespace and invisible
/// format characters. A cluster with anything else, such as a flag's tag characters after its
/// base, stays whole.
pub fn trim(text: &str) -> &str {
    let format = CodePointMapData::<GeneralCategory>::new();
    let blank = |cluster: &str| {
        cluster
            .chars()
            .all(|c| c.is_whitespace() || format.get(c) == GeneralCategory::Format)
    };
    let at = boundaries(text);
    let clusters = || at.windows(2).map(|w| (w[0], w[1]));
    let start = clusters()
        .find(|&(from, to)| !blank(&text[from..to]))
        .map_or(text.len(), |(from, _)| from);
    let end = clusters()
        .rev()
        .find(|&(from, to)| !blank(&text[from..to]))
        .map_or(start, |(_, to)| to);
    &text[start..end]
}

/// The byte offsets of the grapheme cluster boundaries, the first and the last included.
pub fn boundaries(text: &str) -> Vec<usize> {
    GraphemeClusterSegmenter::new().segment_str(text).collect()
}

#[cfg(test)]
mod tests {
    use super::{display, prepare};

    #[test]
    fn display_composes_keeps_zero_width_spaces_and_prepares() {
        assert_eq!(display("e\u{301}"), "\u{e9}");
        assert_eq!(display("a\u{200b}b"), "a\u{200b}b");
        assert_eq!(display("a\u{2764}"), "a\u{2764}\u{fe0f}");
    }

    #[test]
    fn emoji_get_a_presentation_selector_and_nothing_else_does() {
        for c in ['\u{263a}', '\u{2764}', '\u{2708}', '\u{1f600}'] {
            assert_eq!(prepare(&format!("a{c}b")), format!("a{c}\u{fe0f}b"));
        }
        // An existing selector stays alone.
        assert_eq!(prepare("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
        assert_eq!(prepare("\u{2764}\u{fe0e}"), "\u{2764}\u{fe0e}");
        // ASCII, other scripts and marks pass through.
        assert_eq!(prepare("1 # * 9"), "1 # * 9");
        for text in ["\u{5065}\u{592a}", "\u{e2b}\u{e32}", "e\u{301}"] {
            assert_eq!(prepare(text), text);
        }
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
}

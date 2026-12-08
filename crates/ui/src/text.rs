use crate::fonts;

/// U+FE0F, which asks for emoji presentation. Slint's shaper sends a cluster to the emoji family
/// only with it.
const EMOJI_PRESENTATION: char = '\u{fe0f}';

/// Text as the fonts on board can draw it.
///
/// Emoji sequences are reduced first, since no font joins them (see `reduce`).
/// A character some font file has is kept, and so is a line break.
/// Every emoji is followed by U+FE0F.
/// The zero-width marks are kept too: they draw nothing, and U+200B says where a line may break.
/// The Unicode spaces U+2000-U+200A, U+202F and U+205F are kept as they are.
/// U+2011 becomes a hyphen. Tab, CR, U+0085, U+2028, U+2029 and U+3000 become a space.
/// Anything else is dropped, such as a combining mark.
/// Runs of spaces collapse to one, none stays beside a line break, and the ends are trimmed.
pub fn printable(text: &str) -> String {
    let text = reduce(text);
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = match c {
            c if fonts::is_emoji(c) => {
                out.push(c);
                out.push(EMOJI_PRESENTATION);
                continue;
            }
            '\n' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' => c,
            // The fonts don't list these, but Slint's shaper draws them at their standard widths.
            '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' => c,
            '\u{2011}' => '-',
            c if fonts::covers(c) => c,
            c if c.is_whitespace() => ' ',
            _ => continue,
        };
        // No space doubled, after a line break or before one (so "\r\n" is one break).
        if c == ' ' && out.ends_with([' ', '\n']) {
            continue;
        }
        if c == '\n' && out.ends_with(' ') {
            out.pop();
        }
        out.push(c);
    }
    out.trim_matches(' ').to_string()
}

/// Emoji sequences as one-ink fonts without layout tables can show them: the parts, or less.
///
/// - U+FE0E and U+FE0F are dropped (`printable` puts U+FE0F back after each emoji).
/// - Skin tones U+1F3FB-1F3FF and hair U+1F9B0-1F9B3 are dropped.
/// - U+200D between two emoji is dropped, and with it a following gender or direction sign
///   (♀ ♂ ➡ ⬅); a U+200D anywhere else stays.
/// - A regional-indicator pair becomes its two capital letters; a lone one is dropped.
/// - Tag characters U+E0020-E007F, which spell a subdivision flag's name, are dropped.
/// - The keycap mark U+20E3 is dropped.
fn reduce(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}' => {}
            '\u{1f3fb}'..='\u{1f3ff}' | '\u{1f9b0}'..='\u{1f9b3}' => {}
            '\u{e0020}'..='\u{e007f}' => {}
            '\u{1f1e6}'..='\u{1f1ff}' => {
                if let Some(&next @ '\u{1f1e6}'..='\u{1f1ff}') = chars.peek() {
                    chars.next();
                    out.extend([c, next].map(letter));
                }
            }
            '\u{200d}' if out.chars().next_back().is_some_and(fonts::is_emoji) => {
                match chars.peek() {
                    Some('\u{2640}' | '\u{2642}' | '\u{27a1}' | '\u{2b05}') => {
                        chars.next();
                    }
                    // A hair component follows the joiner and is dropped on its own turn.
                    Some('\u{1f9b0}'..='\u{1f9b3}') => {}
                    Some(&next) if fonts::is_emoji(next) => {}
                    _ => out.push(c),
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// The capital letter a regional indicator stands for.
fn letter(indicator: char) -> char {
    char::from(b'A' + (indicator as u32 - 0x1f1e6) as u8)
}

#[cfg(test)]
mod tests {
    use super::printable;

    /// The font files of the text families, not the emoji font.
    fn text_files() -> impl Iterator<Item = &'static crate::fonts::FontFile> {
        crate::fonts::FILES
            .iter()
            .filter(|f| f.family != crate::fonts::EMOJI)
    }

    #[test]
    fn narrow_no_break_and_thin_spaces_are_kept() {
        assert_eq!(printable("9\u{202f}am"), "9\u{202f}am");
        assert_eq!(
            printable("9\u{2009}am\u{2003}\u{205f}"),
            "9\u{2009}am\u{2003}\u{205f}"
        );
    }
    #[test]
    fn text_the_fonts_cover_is_untouched() {
        assert_eq!(printable("Crème brûlée – 30 °C…"), "Crème brûlée – 30 °C…");
    }
    #[test]
    fn what_no_font_has_is_dropped() {
        assert_eq!(printable("Dinner with 健太"), "Dinner with");
        assert_eq!(printable("5 健"), "5");
    }
    #[test]
    fn emoji_sequences_reduce_to_what_the_font_can_show() {
        // (rule, text, printable's answer); each emoji comes out followed by U+FE0F.
        let cases = [
            ("an emoji gets U+FE0F", "Dinner 🍝", "Dinner 🍝\u{fe0f}"),
            ("U+FE0F once, not twice", "☀\u{fe0f}", "☀\u{fe0f}"),
            ("text presentation becomes emoji", "❤", "❤\u{fe0f}"),
            ("U+FE0E is dropped", "❤\u{fe0e}", "❤\u{fe0f}"),
            ("a skin tone is dropped", "👍🏽", "👍\u{fe0f}"),
            ("hair is dropped", "🧑\u{200d}🦰", "🧑\u{fe0f}"),
            (
                "a joiner between emoji",
                "👩\u{200d}💻",
                "👩\u{fe0f}💻\u{fe0f}",
            ),
            (
                "a joiner and the sign after it",
                "🏃\u{200d}♀\u{fe0f}",
                "🏃\u{fe0f}",
            ),
            (
                "two joiners and signs",
                "🏃\u{200d}♂\u{fe0f}\u{200d}➡\u{fe0f}",
                "🏃\u{fe0f}",
            ),
            (
                "a rainbow flag",
                "🏳\u{fe0f}\u{200d}🌈",
                "🏳\u{fe0f}🌈\u{fe0f}",
            ),
            ("a joiner between letters stays", "a\u{200d}b", "a\u{200d}b"),
            (
                "a joiner after an emoji, then text",
                "🎂\u{200d}a",
                "🎂\u{fe0f}\u{200d}a",
            ),
            ("a flag is its letters", "🇳🇴", "NO"),
            ("a lone regional indicator", "a🇳b", "ab"),
            (
                "a tag flag is its base",
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
                "🏴\u{fe0f}",
            ),
            ("a keycap is its character", "1\u{fe0f}\u{20e3}", "1"),
            ("a keycap on a hash", "#\u{fe0f}\u{20e3}", "#"),
        ];
        for (rule, text, want) in cases {
            assert_eq!(printable(text), want, "{rule}");
        }
    }
    #[test]
    fn a_no_break_hyphen_becomes_a_hyphen() {
        assert_eq!(printable("a\u{2011}b"), "a-b");
    }
    #[test]
    fn zero_width_marks_are_kept() {
        assert_eq!(
            printable("Water\u{200b}the\u{200d}ferns"),
            "Water\u{200b}the\u{200d}ferns"
        );
    }
    #[test]
    fn merged_letters_and_symbols_are_kept() {
        assert_eq!(printable("5 € Ŵ Ж ω ș"), "5 € Ŵ Ж ω ș");
    }
    #[test]
    fn a_character_one_family_has_is_kept() {
        // ‽ is only in the sans files, ₿ only in the serif files.
        assert_eq!(printable("‽ ₿"), "‽ ₿");
    }
    #[test]
    fn combining_marks_are_dropped() {
        assert_eq!(printable("e\u{301}"), "e");
    }
    #[test]
    fn every_font_file_has_the_ellipsis() {
        assert!(text_files().all(|f| f.covers('…')));
    }
    #[test]
    fn other_whitespace_becomes_a_space() {
        assert_eq!(printable("a\tb"), "a b");
        assert_eq!(
            printable("a\rb\u{85}c\u{2028}d\u{2029}e\u{3000}f"),
            "a b c d e f"
        );
        assert_eq!(printable("a \t b"), "a b");
        assert_eq!(printable("a\nb"), "a\nb");
        assert_eq!(printable("a\r\nb"), "a\nb");
        assert_eq!(printable("a\n\tb"), "a\nb");
        assert_eq!(printable("a \nb"), "a\nb");
        assert_eq!(printable("9\u{a0}am"), "9\u{a0}am");
    }
    #[test]
    fn every_font_file_has_what_printable_relies_on() {
        for f in text_files() {
            for c in [' ', '\u{a0}', '-'] {
                assert!(f.covers(c), "{} lacks {c:?}", f.file);
            }
        }
    }
}

use crate::fonts;

/// Text as the fonts on board can draw it.
///
/// A character some font file has is kept, and so is a line break.
/// The zero-width marks are kept too: they draw nothing, and U+200B says where a line may break.
/// The Unicode spaces U+2000-U+200A, U+202F and U+205F are kept as they are.
/// U+2011 becomes a hyphen. Tab, CR, U+0085, U+2028, U+2029 and U+3000 become a space.
/// Anything else is dropped, such as a combining mark.
/// Runs of spaces collapse to one, none stays beside a line break, and the ends are trimmed.
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = match c {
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
    fn an_emoji_the_emoji_font_has_is_kept() {
        assert_eq!(printable("Dinner 🍝"), "Dinner 🍝");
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

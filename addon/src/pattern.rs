//! UTS 35 date and time patterns, as ICU writes them out: `HH 'h' mm`, `h:mm a`.

/// A piece of a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A run of one ASCII letter: `hh` is `Field('h', 2)`.
    Field(char, usize),
    /// Text copied as it is: unquoted characters that are not letters, and quoted text.
    Literal(String),
}

/// The items of `pattern`. A `'` starts quoted text that the next `'` ends, and `''` is a `'`,
/// quoted or not. Text with no closing quote runs to the end.
pub fn parse(pattern: &str) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let literal = |items: &mut Vec<Item>, c: char| match items.last_mut() {
        Some(Item::Literal(text)) => text.push(c),
        _ => items.push(Item::Literal(c.to_string())),
    };
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' if chars.next_if_eq(&'\'').is_some() => literal(&mut items, '\''),
            '\'' => {
                // Quoted text, which may be empty.
                if !matches!(items.last(), Some(Item::Literal(_))) {
                    items.push(Item::Literal(String::new()));
                }
                while let Some(q) = chars.next() {
                    if q != '\'' {
                        literal(&mut items, q);
                    } else if chars.next_if_eq(&'\'').is_some() {
                        literal(&mut items, '\'');
                    } else {
                        break;
                    }
                }
            }
            c if c.is_ascii_alphabetic() => {
                let mut width = 1;
                while chars.next_if_eq(&c).is_some() {
                    width += 1;
                }
                items.push(Item::Field(c, width));
            }
            c => literal(&mut items, c),
        }
    }
    items.retain(|item| *item != Item::Literal(String::new()));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(letter: char, width: usize) -> Item {
        Item::Field(letter, width)
    }

    fn literal(text: &str) -> Item {
        Item::Literal(text.to_owned())
    }

    #[test]
    fn every_hour_letter_and_width() {
        for letter in ['H', 'h', 'K', 'k'] {
            for width in [1, 2] {
                let pattern = format!("{}:mm", letter.to_string().repeat(width));
                assert_eq!(
                    parse(&pattern),
                    [field(letter, width), literal(":"), field('m', 2)],
                    "{pattern}"
                );
            }
        }
    }

    #[test]
    fn quoted_text_is_a_literal() {
        assert_eq!(
            parse("HH 'h' mm"),
            [field('H', 2), literal(" h "), field('m', 2)]
        );
        assert_eq!(
            parse("HH'ч'.mm"),
            [field('H', 2), literal("ч."), field('m', 2)]
        );
        // Letters and a colon inside quotes stay text.
        assert_eq!(parse("'at' H"), [literal("at "), field('H', 1)]);
    }

    #[test]
    fn two_quotes_are_one() {
        // Outside quotes it is a literal `'` between fields.
        assert_eq!(
            parse("H ''mm"),
            [field('H', 1), literal(" '"), field('m', 2)]
        );
        assert_eq!(
            parse("H 'o''clock' mm"),
            [field('H', 1), literal(" o'clock "), field('m', 2)]
        );
        assert_eq!(parse("''"), [literal("'")]);
        assert_eq!(parse("'it''s'"), [literal("it's")]);
    }

    #[test]
    fn a_day_period_before_and_after() {
        assert_eq!(
            parse("a h:mm"),
            [
                field('a', 1),
                literal(" "),
                field('h', 1),
                literal(":"),
                field('m', 2)
            ]
        );
        assert_eq!(
            parse("hh:mm a"),
            [
                field('h', 2),
                literal(":"),
                field('m', 2),
                literal(" "),
                field('a', 1)
            ]
        );
    }

    #[test]
    fn trailing_text() {
        assert_eq!(
            parse("H:mm 'ч.'"),
            [field('H', 1), literal(":"), field('m', 2), literal(" ч.")]
        );
    }

    #[test]
    fn an_unclosed_quote_runs_to_the_end() {
        assert_eq!(parse("H 'x"), [field('H', 1), literal(" x")]);
    }

    #[test]
    fn a_weekday_before_the_time() {
        assert_eq!(
            parse("EEE, HH:mm"),
            [
                field('E', 3),
                literal(", "),
                field('H', 2),
                literal(":"),
                field('m', 2)
            ]
        );
    }
}

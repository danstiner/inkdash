//! The clock's time: what it says at a minute, and the widest it can say.

use protocol::{Locale, write_bare_time};

/// The advance, in px, of each ASCII digit in the Display style, as the font draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Advances(pub [f32; 10]);

/// The time at `minute` of the day: the locale's bare pattern, in ASCII digits, which are the
/// only ones the Display font has.
pub fn time(locale: Option<&Locale>, minute: u16) -> String {
    let mut time = String::new();
    write(&mut time, locale, minute);
    time
}

/// The widest time of `len` characters at any minute of the day, by the sum of its digits'
/// advances; the first of equals. The pattern's other characters are the same in every time,
/// and the digits have no kerning, so the sum is the width. Empty when no time has `len`
/// characters.
pub fn widest(locale: Option<&Locale>, len: usize, advances: &Advances) -> String {
    let (mut best, mut best_width) = (String::new(), f32::MIN);
    let mut time = String::new();
    for minute in 0..MINUTES_PER_DAY {
        time.clear();
        write(&mut time, locale, minute);
        if time.chars().count() != len {
            continue;
        }
        let width: f32 = time
            .chars()
            .filter_map(|c| c.to_digit(10))
            .map(|d| advances.0[d as usize])
            .sum();
        if width > best_width {
            best_width = width;
            best.clone_from(&time);
        }
    }
    best
}

const MINUTES_PER_DAY: u16 = 24 * 60;

fn write(out: &mut String, locale: Option<&Locale>, minute: u16) {
    // The locale's own digits are not in the Display font.
    let ascii = locale.map(|l| Locale { digits: None, ..*l });
    // Writing to a String cannot fail.
    let _ = write_bare_time(out, ascii.as_ref(), minute);
}

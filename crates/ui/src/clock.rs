//! The clock's time: what it says at a minute, and the widest it can say.

use protocol::{ClockFormat, HourFormat, Locale};

/// The advance, in px, of each ASCII digit in the Display style, as the font draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Advances(pub [f32; 10]);

/// The time at `minute` of the day in three pieces: the hours by the locale's hour style, its
/// separator, and two digits of minutes. The digits are ASCII, the only ones the Display font
/// has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub hours: String,
    pub separator: String,
    pub minutes: String,
}

impl Time {
    /// The pieces at `minute` of the day (a larger one wraps).
    pub fn at(locale: Option<&Locale>, minute: u16) -> Time {
        let clock = format(locale);
        let minute = minute % MINUTES_PER_DAY;
        let mut hours = String::new();
        // Writing to a String cannot fail.
        let _ = clock.hours.write(&mut hours, minute / 60);
        Time {
            hours,
            separator: clock.separator.to_owned(),
            minutes: format!("{:02}", minute % 60),
        }
    }

    /// The pieces in a row, as the clock shows them.
    pub fn whole(&self) -> String {
        [&*self.hours, &self.separator, &self.minutes].concat()
    }
}

/// The time at `minute` of the day, whole.
pub fn time(locale: Option<&Locale>, minute: u16) -> String {
    Time::at(locale, minute).whole()
}

fn format<'a>(locale: Option<&'a Locale<'a>>) -> ClockFormat<'a> {
    locale.map_or(ClockFormat::FALLBACK, |l| l.time.clock)
}

/// The widest time of `len` characters at any minute of the day, by the sum of its digits'
/// advances; the first of equals. The pattern's other characters are the same in every time,
/// and the digits have no kerning, so the sum is the width. Empty when no time has `len`
/// characters.
pub fn widest(locale: Option<&Locale>, len: usize, advances: &Advances) -> String {
    let (mut best, mut best_width) = (String::new(), f32::MIN);
    for minute in 0..MINUTES_PER_DAY {
        let time = time(locale, minute);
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

/// The widest times found so far, for a clock format and each length it writes. Looking one
/// up takes a day of minutes the first time (10 ms on the device) and nothing after: a
/// format writes at most two lengths, and the cache starts over for another format.
#[derive(Debug)]
pub struct Widest {
    advances: Advances,
    hours: Option<HourFormat>,
    separator: String,
    found: Vec<(usize, String)>,
}

impl Widest {
    /// The most lengths kept for a pattern; a pattern with more starts the list over.
    const KEPT: usize = 4;

    pub fn new(advances: Advances) -> Self {
        Widest {
            advances,
            hours: None,
            separator: String::new(),
            found: Vec::with_capacity(Self::KEPT),
        }
    }

    /// [`widest`] with these advances, kept.
    pub fn of(&mut self, locale: Option<&Locale>, len: usize) -> &str {
        let clock = format(locale);
        if self.hours != Some(clock.hours) || self.separator != clock.separator {
            self.hours = Some(clock.hours);
            self.separator.clear();
            self.separator.push_str(clock.separator);
            self.found.clear();
        }
        let at = match self.found.iter().position(|(l, _)| *l == len) {
            Some(at) => at,
            None => {
                if self.found.len() == Self::KEPT {
                    self.found.clear();
                }
                self.found.push((len, widest(locale, len, &self.advances)));
                self.found.len() - 1
            }
        };
        &self.found[at].1
    }
}

const MINUTES_PER_DAY: u16 = 24 * 60;

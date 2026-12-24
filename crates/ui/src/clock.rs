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
        let _ = clock.hours.write(&mut hours, minute / 60, None);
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

/// The hours `format` can show, over a day.
fn hours_of(format: HourFormat) -> impl Iterator<Item = String> {
    (0..24).map(move |hour| {
        let mut text = String::new();
        // Writing to a String cannot fail.
        let _ = format.write(&mut text, hour, None);
        text
    })
}

/// The widest of `texts` of ASCII digits by the sum of their advances (the digits have no
/// kerning); the first of equals.
fn widest_of(texts: impl Iterator<Item = String>, advances: &Advances) -> String {
    let width = |text: &str| -> f32 {
        text.chars()
            .filter_map(|c| c.to_digit(10))
            .map(|d| advances.0[d as usize])
            .sum()
    };
    let (mut best, mut best_width) = (String::new(), f32::MIN);
    for text in texts {
        let w = width(&text);
        if w > best_width {
            best_width = w;
            best = text;
        }
    }
    best
}

/// The widest hours the format can show, so the block holds any hour.
pub fn widest_hours(format: HourFormat, advances: &Advances) -> String {
    widest_of(hours_of(format), advances)
}

/// The widest minutes, 00 to 59.
pub fn widest_minutes(advances: &Advances) -> String {
    widest_of((0..60).map(|m| format!("{m:02}")), advances)
}

/// The widest hours and minutes, for the room the time's block needs. The minutes are found
/// once; the hours are found again only when the hour format changes.
#[derive(Debug)]
pub struct Widest {
    advances: Advances,
    minutes: String,
    hours: Option<(HourFormat, String)>,
    measured: Option<Measured>,
}

/// The widths of two texts, kept for the texts they were measured for.
#[derive(Debug)]
struct Measured {
    hours: String,
    rest: String,
    widths: (f32, f32),
}

impl Widest {
    pub fn new(advances: Advances) -> Self {
        Widest {
            minutes: widest_minutes(&advances),
            advances,
            hours: None,
            measured: None,
        }
    }

    /// [`widest_hours`] with these advances, kept for the last format.
    pub fn hours(&mut self, locale: Option<&Locale>) -> &str {
        let format = format(locale).hours;
        if self.hours.as_ref().is_none_or(|(kept, _)| *kept != format) {
            self.hours = Some((format, widest_hours(format, &self.advances)));
        }
        self.hours.as_ref().map_or("", |(_, hours)| hours)
    }

    /// The widths of `hours` and `rest` as `measure` gives them. It is called only when
    /// either text is not the one measured last, which is when the format changes.
    pub fn widths(&mut self, hours: &str, rest: &str, measure: impl Fn(&str) -> f32) -> (f32, f32) {
        match &self.measured {
            Some(m) if m.hours == hours && m.rest == rest => m.widths,
            _ => {
                let widths = (measure(hours), measure(rest));
                self.measured = Some(Measured {
                    hours: hours.to_owned(),
                    rest: rest.to_owned(),
                    widths,
                });
                widths
            }
        }
    }

    pub fn minutes(&self) -> &str {
        &self.minutes
    }
}

const MINUTES_PER_DAY: u16 = 24 * 60;

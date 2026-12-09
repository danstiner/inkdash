//! The cases that need no Slint. Each is a plain function over data built beforehand.

use std::cell::Cell;
use std::convert::Infallible;
use std::hint::black_box;
use std::rc::Rc;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{ErrorType as PinError, InputPin, OutputPin};
use embedded_hal::spi::{ErrorType as SpiError, SpiBus};
use it8951::{Area, It8951};
use render::{E1003, Frame, Grey, Rect, Zones, diff, variants};

use crate::{Sample, measure};

const W: u16 = E1003.width;
const H: u16 = E1003.height;
const SCREEN: u64 = W as u64 * H as u64;

/// The text M2's firmware timed.
const CALENDAR: &str = "Dinner with Zoë at Crème Brûlée Café – 30 °C, naïve plan… 🍷 ☕ 9:30 am\n";
const ASCII: &str = "Team stand-up, room 4, bring the quarterly numbers. ";

/// Every case that needs no Slint; `runs` is 1 in tests.
///
/// Each whole-screen buffer is 1.31 MB. The peak is 2.6 MB: the two frames of the diff cases,
/// then one for the pack cases, then one for the hash, each freed before the next.
pub fn pure(runs: u32, report: &mut dyn FnMut(Sample)) {
    let calendar = cycled(CALENDAR);
    let ascii = cycled(ASCII);
    let chars: Vec<char> = calendar.chars().collect();
    let n = chars.len() as u64;
    assert!(!ui::printable(&calendar).is_empty());
    report(measure("printable/calendar", "char", n, runs, || {
        black_box(ui::printable(black_box(&calendar)));
    }));
    report(measure(
        "printable/ascii",
        "char",
        ascii.chars().count() as u64,
        runs,
        || {
            black_box(ui::printable(black_box(&ascii)));
        },
    ));
    report(measure("covers", "char", n, runs, || {
        let kept = chars.iter().filter(|&&c| ui::fonts::covers(black_box(c)));
        black_box(kept.count());
    }));
    report(measure("is_emoji", "char", n, runs, || {
        let found = chars.iter().filter(|&&c| ui::fonts::is_emoji(black_box(c)));
        black_box(found.count());
    }));

    let line: Vec<Grey> = (0..W)
        .map(|x| Grey((u32::from(x) * 255 / 1871) as u8))
        .collect();
    let cut = [Rect::new(600, 500, 400, 200)];
    let picture = [Rect::new(100, 300, 736, 828)];
    for (name, zones) in [
        ("reduce/plain", Zones::default()),
        (
            "reduce/cut",
            Zones {
                pictures: &[],
                cut: &cut,
            },
        ),
        (
            "reduce/picture",
            Zones {
                pictures: &picture,
                cut: &[],
            },
        ),
    ] {
        let mut out = vec![0u16; line.len() / 4];
        report(measure(name, "px", SCREEN, runs, || {
            for y in 0..H {
                E1003.reduce(black_box(&line), 0, y, black_box(&zones), &mut out);
                black_box(&out);
            }
        }));
    }

    // The picture zone alone, a line of it at a time: the product path and its other ways to
    // the same words (columns 100..836, rows 300..1128, as above).
    {
        let ram = variants::Ram::new();
        let part = &line[100..836];
        let px = part.len() as u64 * 828;
        let mut out = vec![0u16; part.len() / 4];
        let mut want = out.clone();
        let zone = [Rect::new(100, 300, 736, 828)];
        let zones = Zones {
            pictures: &zone,
            cut: &[],
        };
        E1003.reduce(part, 100, 300, &zones, &mut want);
        let rows: [(&str, &dyn Fn(&[Grey], u16, &mut [u16])); 4] = [
            ("reduce/zone", &|l, y, o| E1003.reduce(l, 100, y, &zones, o)),
            ("reduce/zone_flash", &|l, y, o| variants::flash(l, y, o)),
            ("reduce/zone_ram", &|l, y, o| ram.reduce(l, y, o)),
            ("reduce/zone_lanes", &|l, y, o| variants::lanes(l, y, o)),
        ];
        for (name, run) in rows {
            run(part, 300, &mut out);
            assert_eq!(out, want, "{name}");
            report(measure(name, "px", px, runs, || {
                for y in 300..1128 {
                    run(black_box(part), y, &mut out);
                    black_box(&out);
                }
            }));
        }
    }

    {
        let old = noise(0);
        let mut new = old.clone();
        let area = E1003.screen();
        // A 400 x 100 patch changed, some of it to grey: every level there is one more.
        for y in 700..800 {
            for word in &mut new[E1003.words_at(area, 500, y, 400)] {
                *word = ((*word & 0x7777) + 0x1111) ^ (*word & 0x8888);
            }
        }
        assert!(diff(&E1003, area, &old, &old).is_none());
        assert!(diff(&E1003, area, &old, &new).is_some());
        report(measure("diff/same", "px", SCREEN, runs, || {
            black_box(diff(&E1003, area, black_box(&old), black_box(&old)));
        }));
        report(measure("diff/changed", "px", SCREEN, runs, || {
            black_box(diff(&E1003, area, black_box(&old), black_box(&new)));
        }));
    }

    let whole = Area {
        x: 0,
        y: 0,
        w: W,
        h: H,
    };
    let band = Area {
        x: 32,
        y: 540,
        w: 1808,
        h: 324,
    };
    let levels = noise(1);
    for (name, area) in [("pack/whole", whole), ("pack/band", band)] {
        let levels = &levels[..usize::from(area.w / 4) * usize::from(area.h)];
        let px = u64::from(area.w) * u64::from(area.h);
        let (mut chip, sent) = chip();
        report(measure(name, "px", px, runs, || {
            chip.load(area, black_box(levels), || {})
                .expect("the null bus takes the load");
        }));
        // Four pixels to a word: two bytes for every four, in each of the runs.
        assert!(sent.get() >= px / 2 * (u64::from(runs) + 1));
    }
    drop(levels);

    let frame = Frame {
        panel: E1003,
        levels: noise(2),
    };
    report(measure("hash/frame", "px", SCREEN, runs, || {
        black_box(black_box(&frame).hash());
    }));
}

/// `text` repeated to 2,000 characters.
fn cycled(text: &str) -> String {
    text.chars().cycle().take(2000).collect()
}

/// A screen of packed levels with no run of equal ones.
fn noise(seed: u32) -> Vec<u16> {
    let mut x = 0x9e37_79b9u32 ^ seed;
    (0..SCREEN / 4)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u16
        })
        .collect()
}

/// A controller whose bus drops what it is sent: the cost of a load's copy alone.
pub type Chip = It8951<Bus, Pin, Pin, Pin, NoDelay>;

/// A controller on the E1003's mirrored bus, started up; its bus drops every byte written.
pub fn chip() -> (Chip, Rc<Cell<u64>>) {
    let bus = Bus::answering();
    let sent = Rc::clone(&bus.sent);
    let mut chip = It8951::new(bus, Pin, Pin, Pin, NoDelay).mirror_x(E1003.mirror_x);
    chip.init(E1003.vcom_mv, 20)
        .expect("the null bus never fails");
    (chip, sent)
}

/// Writes go nowhere; the one read, of the device info, answers with the screen's size.
pub struct Bus {
    answer: Vec<u8>,
    at: usize,
    /// Bytes written so far.
    sent: Rc<Cell<u64>>,
}

impl Bus {
    fn answering() -> Self {
        // A dummy word, then width, height and the image buffer's two halves.
        let words = [0, W, H, 0x1234, 0];
        Self {
            answer: words.iter().flat_map(|w| w.to_be_bytes()).collect(),
            at: 0,
            sent: Rc::default(),
        }
    }
}

impl SpiError for Bus {
    type Error = Infallible;
}

impl it8951::LoadClock for Bus {
    fn load_clock(&mut self, _: bool) {}
}

impl SpiBus for Bus {
    fn read(&mut self, words: &mut [u8]) -> Result<(), Infallible> {
        for byte in words {
            *byte = self.answer.get(self.at).copied().unwrap_or(0);
            self.at += 1;
        }
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Infallible> {
        black_box(bytes);
        self.sent.set(self.sent.get() + bytes.len() as u64);
        Ok(())
    }

    fn transfer(&mut self, _: &mut [u8], _: &[u8]) -> Result<(), Infallible> {
        Ok(())
    }

    fn transfer_in_place(&mut self, _: &mut [u8]) -> Result<(), Infallible> {
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

/// Every line is high and every set works.
pub struct Pin;

impl PinError for Pin {
    type Error = Infallible;
}

impl OutputPin for Pin {
    fn set_low(&mut self) -> Result<(), Infallible> {
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

impl InputPin for Pin {
    fn is_high(&mut self) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn is_low(&mut self) -> Result<bool, Infallible> {
        Ok(false)
    }
}

pub struct NoDelay;

impl DelayNs for NoDelay {
    fn delay_ns(&mut self, _: u32) {}
}

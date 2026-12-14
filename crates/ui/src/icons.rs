//! Our own icons follow Lucide's conventions (a 24 grid, stroke 2, round caps and joins). The icons
//! taken from Lucide itself, with its licence, are in the `lucide` module. The form is `v1 <w>
//! <h>`, then layers separated by `;`. A layer is `f` (a fill), `e` (an even-odd fill) or
//! `s<width>` (a stroke), a space, and absolute `M L Q C Z` commands whose numbers have at most two
//! decimals.

mod lucide;

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use zeno::{Cap, Fill, Join, Mask, Point, Scratch, Stroke, Verb};

/// Every icon by name, in the order the gallery shows them.
pub const ICONS: [(&str, &str); 25] = [
    lucide::PLUS,
    lucide::MINUS,
    lucide::BULB,
    lucide::CHECK,
    ("chevron-up", "v1 24 24;s2 M4 17L12 7L20 17"),
    ("chevron-down", "v1 24 24;s2 M4 7L12 17L20 7"),
    // The up chevron with x and y swapped.
    ("chevron-left", "v1 24 24;s2 M17 4L7 12L17 20"),
    (
        "close",
        "v1 24 24;s2 M4.63 4.63L19.38 19.38M19.38 4.63L4.63 19.38",
    ),
    lucide::CLOUD_OFF,
    lucide::DOWNLOAD,
    (
        "weather-clear-night",
        "v1 24 24;s2 M12 3C9.51 5.49 9.51 9.51 12 12C14.49 14.49 18.51 14.49 21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3Z",
    ),
    // Ours, a cloud in Lucide's style, smaller than its own.
    (
        "weather-cloudy",
        "v1 24 24;s2 M7 18C4.51 17.83 2.63 15.69 2.8 13.2C2.97 10.71 5.11 8.83 7.6 9C8.72 6.99 10.98 5.88 13.26 6.24C15.54 6.6 17.35 8.34 17.8 10.6C19.51 11.07 20.67 12.65 20.59 14.42C20.52 16.19 19.24 17.67 17.5 18Z",
    ),
    (
        "weather-exceptional",
        "v1 24 24;s2 M21.73 18L13.73 4C13.37 3.37 12.71 2.99 11.99 2.99C11.27 2.99 10.61 3.37 10.25 4L2.25 18C1.89 18.62 1.89 19.39 2.25 20.01C2.62 20.63 3.28 21.01 4 21L20 21C20.71 21 21.37 20.62 21.73 20C22.09 19.38 22.09 18.62 21.73 18M12 9L12 13M12 17L12.01 17",
    ),
    // Ours, our cloud over two bars, after Lucide `cloud-fog`.
    (
        "weather-fog",
        "v1 24 24;s2 M7 14C4.51 13.83 2.63 11.69 2.8 9.2C2.97 6.71 5.11 4.83 7.6 5C8.72 2.99 10.98 1.88 13.26 2.24C15.54 2.6 17.35 4.34 17.8 6.6C19.51 7.07 20.67 8.65 20.59 10.42C20.52 12.19 19.24 13.67 17.5 14ZM5 17L19 17M7 21L17 21",
    ),
    // Ours, our cloud over short strokes, after Lucide `cloud-hail`.
    (
        "weather-hail",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15Z;f M9.4 19C9.4 19.77 8.77 20.4 8 20.4C7.23 20.4 6.6 19.77 6.6 19C6.6 18.23 7.23 17.6 8 17.6C8.77 17.6 9.4 18.23 9.4 19Z;f M13.4 21C13.4 21.77 12.77 22.4 12 22.4C11.23 22.4 10.6 21.77 10.6 21C10.6 20.23 11.23 19.6 12 19.6C12.77 19.6 13.4 20.23 13.4 21Z;f M17.4 19C17.4 19.77 16.77 20.4 16 20.4C15.23 20.4 14.6 19.77 14.6 19C14.6 18.23 15.23 17.6 16 17.6C16.77 17.6 17.4 18.23 17.4 19Z",
    ),
    // Ours, our cloud over Lucide's `cloud-lightning` bolt shape, moved up one.
    (
        "weather-lightning",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM13 16L10.5 19L13.5 19L11 22",
    ),
    // Ours, the lightning cloud with a slanted rain stroke each side.
    (
        "weather-lightning-rainy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM13 16L10.5 19L13.5 19L11 22M8 18L7 21M17 18L16 21",
    ),
    // Ours, a small cloud and sun, after Lucide `cloud-sun`.
    (
        "weather-partly-cloudy",
        "v1 24 24;s2 M7 10.32C7.07 9.04 7.83 7.89 8.99 7.34C10.15 6.79 11.52 6.91 12.56 7.67M3.51 10.13L2.01 10.06M5.46 5.64L4.39 4.6M9.89 3.53L9.76 2.03M14.61 4.84L15.5 3.62M9 21C7.07 20.86 5.61 19.18 5.75 17.25C5.89 15.32 7.57 13.86 9.5 14C10.4 12.31 12.27 11.37 14.16 11.66C16.05 11.96 17.55 13.42 17.9 15.3C19.11 15.78 19.87 16.99 19.78 18.3C19.69 19.6 18.77 20.69 17.5 21Z",
    ),
    // Ours, our cloud over three slanted strokes, after Lucide `cloud-rain-wind`.
    (
        "weather-pouring",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31M8.29 13.5L5.29 20.5M11.54 15L8.54 22M16.09 13.5L13.09 20.5",
    ),
    // Ours, our cloud over two slanted strokes, after Lucide `cloud-rain`.
    (
        "weather-rainy",
        "v1 24 24;s2 M5.35 14.57C3.73 13.79 2.67 12.1 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.55 12.53 20.03 13.53 19.21 14.2M10.8 12L8.23 18M15.8 12L13.23 18",
    ),
    // Ours, our cloud over six dots, after Lucide `cloud-snow`.
    (
        "weather-snowy",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31;f M9 13 C9 13.55 8.55 14 8 14 C7.45 14 7 13.55 7 13 C7 12.45 7.45 12 8 12 C8.55 12 9 12.45 9 13 Z;f M9 17 C9 17.55 8.55 18 8 18 C7.45 18 7 17.55 7 17 C7 16.45 7.45 16 8 16 C8.55 16 9 16.45 9 17 Z;f M13 15 C13 15.55 12.55 16 12 16 C11.45 16 11 15.55 11 15 C11 14.45 11.45 14 12 14 C12.55 14 13 14.45 13 15 Z;f M13 19 C13 19.55 12.55 20 12 20 C11.45 20 11 19.55 11 19 C11 18.45 11.45 18 12 18 C12.55 18 13 18.45 13 19 Z;f M17 13 C17 13.55 16.55 14 16 14 C15.45 14 15 13.55 15 13 C15 12.45 15.45 12 16 12 C16.55 12 17 12.45 17 13 Z;f M17 17 C17 17.55 16.55 18 16 18 C15.45 18 15 17.55 15 17 C15 16.45 15.45 16 16 16 C16.55 16 17 16.45 17 17 Z",
    ),
    // Ours, rain each side of two dots, after Lucide `cloud-snow`.
    (
        "weather-snowy-rainy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM9 18L8 21;f M15.1 20C15.1 20.61 14.61 21.1 14 21.1C13.39 21.1 12.9 20.61 12.9 20C12.9 19.39 13.39 18.9 14 18.9C14.61 18.9 15.1 19.39 15.1 20Z",
    ),
    (
        "weather-sunny",
        "v1 24 24;s2 M16 12C16 14.21 14.21 16 12 16C9.79 16 8 14.21 8 12C8 9.79 9.79 8 12 8C14.21 8 16 9.79 16 12ZM12 2L12 4M12 20L12 22M4.9 4.9L6.3 6.3M17.7 17.7L19.1 19.1M2 12L4 12M20 12L22 12M4.9 19.1L6.3 17.7M17.7 6.3L19.1 4.9",
    ),
    (
        "weather-windy",
        "v1 24 24;s2 M17.7 7.7C18.5 6.92 19.73 6.78 20.69 7.34C21.66 7.9 22.13 9.04 21.86 10.12C21.58 11.2 20.62 11.97 19.5 12L2 12M9.6 4.6C10.24 3.95 11.23 3.81 12.02 4.27C12.81 4.72 13.2 5.65 12.96 6.53C12.72 7.41 11.91 8.01 11 8L2 8M12.6 19.4C13.24 20.05 14.23 20.19 15.02 19.73C15.81 19.28 16.2 18.35 15.96 17.47C15.72 16.59 14.91 15.99 14 16L2 16",
    ),
    // Ours, a small cloud over two wind strokes, after Lucide `wind`.
    (
        "weather-windy-variant",
        "v1 24 24;s2 M21 4L3 4M18 8L6 8M19 12L9 12M16 16L10 16M11 20L9 20",
    ),
];

/// The weather conditions' icons are the last fifteen of `ICONS`.
pub const WEATHER: usize = 15;

#[derive(Clone, Copy)]
enum Style {
    Fill,
    EvenOdd,
    /// Drawn as wide as the caller says, whatever the icon's own width.
    Stroke,
}

struct Layer {
    style: Style,
    points: Vec<Point>,
    verbs: Vec<Verb>,
}

struct Icon {
    w: f32,
    h: f32,
    layers: Vec<Layer>,
}

/// A number of the form `-?digits[.digits]`, at most two decimals.
fn number(text: &mut &str) -> Result<f32, String> {
    let s = text.trim_start_matches([' ', ',']);
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(s.len());
    let (word, rest) = s.split_at(end);
    let digits = word.strip_prefix('-').unwrap_or(word);
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() + frac.len() == 0 || !plain(whole) || !plain(frac) || frac.len() > 2 {
        return Err(format!("bad number {word:?}"));
    }
    *text = rest;
    word.parse().map_err(|_| format!("bad number {word:?}"))
}

/// The layers of `text`, each a style with zeno's points and verbs.
fn parse(text: &str) -> Result<Icon, String> {
    let mut parts = text.trim().split(';');
    let mut head = parts.next().unwrap_or("").split_ascii_whitespace();
    if head.next() != Some("v1") {
        return Err("not version 1".into());
    }
    let mut side = || {
        head.next()
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|&s| s > 0)
            .map(f32::from)
            .ok_or("bad view box")
    };
    let (w, h) = (side()?, side()?);
    let mut layers = Vec::new();
    for part in parts {
        let (style, mut data) = part.trim().split_once(' ').ok_or("a layer ends early")?;
        let style = match style {
            "f" => Style::Fill,
            "e" => Style::EvenOdd,
            s if s.starts_with('s') => {
                number(&mut &s[1..])?;
                Style::Stroke
            }
            s => return Err(format!("unknown style {s:?}")),
        };
        let (mut points, mut verbs) = (Vec::new(), Vec::new());
        while let Some(letter) = data.trim_start().chars().next() {
            data = &data.trim_start()[letter.len_utf8()..];
            let (verb, n) = match letter {
                'M' => (Verb::MoveTo, 1),
                'L' => (Verb::LineTo, 1),
                'Q' => (Verb::QuadTo, 2),
                'C' => (Verb::CurveTo, 3),
                'Z' => (Verb::Close, 0),
                c => return Err(format!("unknown command {c:?}")),
            };
            for _ in 0..n {
                points.push(Point::new(number(&mut data)?, number(&mut data)?));
            }
            verbs.push(verb);
        }
        if verbs.first() != Some(&Verb::MoveTo) {
            return Err("a layer must start with M".into());
        }
        layers.push(Layer {
            style,
            points,
            verbs,
        });
    }
    if layers.is_empty() {
        return Err("no layers".into());
    }
    Ok(Icon { w, h, layers })
}

/// The icon scaled to a `size` px square, its strokes `stroke` px wide.
fn render(icon: &Icon, size: u32, stroke: f32, scratch: &mut Scratch) -> Vec<u8> {
    let n = (size * size) as usize;
    let mut out = vec![0u8; n];
    let mut layer = vec![0u8; n];
    for (i, l) in icon.layers.iter().enumerate() {
        let points: Vec<Point> = l
            .points
            .iter()
            .map(|p| Point::new(p.x * size as f32 / icon.w, p.y * size as f32 / icon.h))
            .collect();
        let mut mask = Mask::with_scratch((&points[..], &l.verbs[..]), scratch);
        let mut line = Stroke::new(stroke);
        line.cap(Cap::Round).join(Join::Round);
        match l.style {
            Style::Fill => mask.style(Fill::NonZero),
            Style::EvenOdd => mask.style(Fill::EvenOdd),
            Style::Stroke => mask.style(line),
        };
        mask.size(size, size);
        // The first layer goes straight to the output; the others are laid over it.
        let target = if i == 0 { &mut out } else { &mut layer };
        target.fill(0);
        mask.render_into(target, None);
        if i > 0 {
            for (o, &b) in out.iter_mut().zip(&layer) {
                let a = u32::from(*o);
                *o = (a + u32::from(b) - (a * u32::from(b) + 127) / 255) as u8;
            }
        }
    }
    out
}

/// `text` scaled to a `size` px square, its strokes `stroke` px wide: one coverage byte per pixel.
#[cfg(test)]
fn alpha(text: &str, size: u32, stroke: f32) -> Result<Vec<u8>, String> {
    Ok(render(&parse(text)?, size, stroke, &mut Scratch::new()))
}

/// The icons drawn so far, by (name, size, stroke) in px.
#[derive(Default)]
struct Cache {
    drawn: HashMap<(String, u32, u32), Image>,
    scratch: Scratch,
}

impl Cache {
    /// Black with the coverage as its alpha, for Slint's `colorize`. Empty for an unknown name.
    fn image(&mut self, name: &str, size: u32, stroke: u32) -> Image {
        let key = (name.to_string(), size, stroke);
        if let Some(image) = self.drawn.get(&key) {
            return image.clone();
        }
        let Some((_, text)) = ICONS.iter().find(|(n, _)| *n == name) else {
            return Image::default();
        };
        let Ok(icon) = parse(text) else {
            return Image::default();
        };
        if size == 0 {
            return Image::default();
        }
        let coverage = render(&icon, size, stroke as f32, &mut self.scratch);
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
        for (p, &a) in pixels.make_mut_slice().iter_mut().zip(&coverage) {
            *p = Rgba8Pixel::new(0, 0, 0, a);
        }
        let image = Image::from_rgba8_premultiplied(pixels);
        self.drawn.insert(key, image.clone());
        image
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.drawn.len()
    }
}

/// Answers the app's `Icons.image` from a cache of its own.
pub(crate) fn install(app: &crate::App) {
    let cache = RefCell::new(Cache::default());
    app.global::<crate::Icons>()
        .on_image(move |name, size, stroke| {
            let px = |v: f32| v.round().max(0.0) as u32;
            cache.borrow_mut().image(&name, px(size), px(stroke))
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_mask_is_square_and_inked() {
        let mask = alpha("v1 24 24;s2 M5 12L19 12", 54, 4.0).unwrap(); // the minus: a line across the middle
        assert_eq!(mask.len(), 54 * 54);
        assert_eq!(
            (mask[27 * 54 + 27], mask[0], mask[53 * 54 + 27]),
            (255, 0, 0)
        );
    }

    #[test]
    fn only_the_normalised_form_parses() {
        assert!(parse("v1 24 24;s2 M5 12L19 12;f M4 4L20 4L12 20Z").is_ok());
        for (name, text) in ICONS {
            assert!(parse(text).is_ok(), "{name}");
        }
        // A relative command, an arc, no header, a malformed number.
        for bad in [
            "v1 24 24;s2 M5 12h14",
            "v1 24 24;s2 M12 3A6 6 0 0 0 8 13.5",
            "s2 M5 12L19 12",
            "v1 24 24;s2 M5 1.2.3L19 12",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_icon_draws_at_each_size() {
        let mut scratch = Scratch::new();
        for (name, text) in ICONS {
            let icon = parse(text).unwrap();
            for (size, stroke) in [(24, 2.0), (56, 4.0), (112, 8.0)] {
                let mask = render(&icon, size, stroke, &mut scratch);
                assert!(mask.contains(&255), "{name} at {size}");
            }
        }
    }

    #[test]
    fn the_weather_icons_are_named_for_the_conditions() {
        let names: Vec<_> = ICONS[ICONS.len() - WEATHER..].iter().map(|i| i.0).collect();
        assert_eq!(
            names,
            [
                "weather-clear-night",
                "weather-cloudy",
                "weather-exceptional",
                "weather-fog",
                "weather-hail",
                "weather-lightning",
                "weather-lightning-rainy",
                "weather-partly-cloudy",
                "weather-pouring",
                "weather-rainy",
                "weather-snowy",
                "weather-snowy-rainy",
                "weather-sunny",
                "weather-windy",
                "weather-windy-variant",
            ]
        );
    }

    #[test]
    fn the_left_chevron_is_the_up_chevron_turned() {
        let text = |name| ICONS.iter().find(|i| i.0 == name).unwrap().1;
        let (up, left) = (
            parse(text("chevron-up")).unwrap(),
            parse(text("chevron-left")).unwrap(),
        );
        let swapped: Vec<_> = up.layers[0]
            .points
            .iter()
            .map(|p| Point::new(p.y, p.x))
            .collect();
        assert_eq!(left.layers[0].points, swapped);
        assert_eq!(left.layers[0].verbs, up.layers[0].verbs);
        assert_eq!(
            text("chevron-left").split(' ').next(),
            text("chevron-up").split(' ').next()
        );
        assert_eq!((left.layers.len(), left.w, left.h), (1, up.w, up.h));
    }

    #[test]
    fn an_icon_is_drawn_once_and_an_unknown_one_is_empty() {
        let mut cache = Cache::default();
        let (first, _again) = (cache.image("plus", 54, 4), cache.image("plus", 54, 4));
        assert_eq!((first.size().width, cache.len()), (54, 1));
        assert_eq!(cache.image("no-such-icon", 54, 4).size().width, 0);
    }
}

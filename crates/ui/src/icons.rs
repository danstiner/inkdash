//! The icons follow Lucide's conventions (a 24 grid, stroke 2, round caps and joins; the
//! licence is LICENSE-lucide.txt). Those taken from Lucide say so in a comment; the rest are our
//! own drawings in that style. The form is `v1 <w> <h>`, then layers separated by `;`. A layer is
//! `f` (a fill), `e` (an even-odd fill) or `s<width>` (a stroke), a space, and absolute
//! `M L Q C Z` commands whose numbers have at most two decimals.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use zeno::{Cap, Fill, Join, Mask, Point, Scratch, Stroke, Verb};

pub const ICONS: [(&str, &str); 24] = [
    ("plus", "v1 24 24;s2 M5 12L19 12M12 5L12 19"),
    ("minus", "v1 24 24;s2 M5 12L19 12"),
    // Lucide's lightbulb, its arc as cubics.
    (
        "bulb",
        "v1 24 24;s2 M15 14C15.2 13 15.7 12.3 16.5 11.5C17.5 10.6 18 9.3 18 8C18 4.69 15.31 2 12 2C8.69 2 6 4.69 6 8C6 9 6.2 10.2 7.5 11.5C8.2 12.2 8.8 13 9 14M9 18L15 18M10 22L14 22",
    ),
    // Lucide's check.
    ("check", "v1 24 24;s2 M20 6L9 17L4 12"),
    ("chevron-up", "v1 24 24;s2 M4 17L12 7L20 17"),
    ("chevron-down", "v1 24 24;s2 M4 7L12 17L20 7"),
    // The up chevron with x and y swapped.
    ("chevron-left", "v1 24 24;s2 M17 4L7 12L17 20"),
    (
        "close",
        "v1 24 24;s2 M4.63 4.63L19.38 19.38M19.38 4.63L4.63 19.38",
    ),
    // Lucide's cloud-off, its arcs as cubics.
    (
        "cloud-off",
        "v1 24 24;s2 M2 2L22 22M5.78 5.78C2.91 7.27 1.43 10.52 2.2 13.66C2.96 16.79 5.77 19 9 19L17.5 19C17.94 19 18.38 18.94 18.81 18.81M21.53 16.5C22.22 15.1 22.15 13.45 21.32 12.13C20.5 10.8 19.06 10 17.5 10L15.71 10C14.93 7.39 12.7 5.46 10 5.07",
    ),
    // The weather conditions, in the protocol's order; arcs as cubics, a dot as a
    // short round-capped stroke or a filled circle.
    // Lucide's moon in its earlier form.
    (
        "weather-clear-night",
        "v1 24 24;s2 M12 3C9.51 5.49 9.51 9.51 12 12C14.49 14.49 18.51 14.49 21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3Z",
    ),
    // Ours: a cloud drawn in Lucide's style, a little smaller than its own.
    (
        "weather-cloudy",
        "v1 24 24;s2 M7 18C4.51 17.83 2.63 15.69 2.8 13.2C2.97 10.71 5.11 8.83 7.6 9C8.72 6.99 10.98 5.88 13.26 6.24C15.54 6.6 17.35 8.34 17.8 10.6C19.51 11.07 20.67 12.65 20.59 14.42C20.52 16.19 19.24 17.67 17.5 18Z",
    ),
    // Lucide's triangle-exclamation-point, its arcs as cubics.
    (
        "weather-exceptional",
        "v1 24 24;s2 M21.73 18L13.73 4C13.37 3.37 12.71 2.99 11.99 2.99C11.27 2.99 10.61 3.37 10.25 4L2.25 18C1.89 18.62 1.89 19.39 2.25 20.01C2.62 20.63 3.28 21.01 4 21L20 21C20.71 21 21.37 20.62 21.73 20C22.09 19.38 22.09 18.62 21.73 18M12 9L12 13M12 17L12.01 17",
    ),
    // Ours: the cloud over two lines, after Lucide's cloud-fog.
    (
        "weather-fog",
        "v1 24 24;s2 M7 14C4.51 13.83 2.63 11.69 2.8 9.2C2.97 6.71 5.11 4.83 7.6 5C8.72 2.99 10.98 1.88 13.26 2.24C15.54 2.6 17.35 4.34 17.8 6.6C19.51 7.07 20.67 8.65 20.59 10.42C20.52 12.19 19.24 13.67 17.5 14ZM5 17L19 17M7 21L17 21",
    ),
    // Ours: the cloud over three dots, after Lucide's cloud-hail.
    (
        "weather-hail",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15Z;f M9.4 19C9.4 19.77 8.77 20.4 8 20.4C7.23 20.4 6.6 19.77 6.6 19C6.6 18.23 7.23 17.6 8 17.6C8.77 17.6 9.4 18.23 9.4 19Z;f M13.4 21C13.4 21.77 12.77 22.4 12 22.4C11.23 22.4 10.6 21.77 10.6 21C10.6 20.23 11.23 19.6 12 19.6C12.77 19.6 13.4 20.23 13.4 21Z;f M17.4 19C17.4 19.77 16.77 20.4 16 20.4C15.23 20.4 14.6 19.77 14.6 19C14.6 18.23 15.23 17.6 16 17.6C16.77 17.6 17.4 18.23 17.4 19Z",
    ),
    // Ours: the cloud over a bolt, after Lucide's cloud-lightning.
    (
        "weather-lightning",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM13 16L10.5 19L13.5 19L11 22",
    ),
    // Ours: the same with two rain strokes.
    (
        "weather-lightning-rainy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM13 16L10.5 19L13.5 19L11 22M8 18L7 21M17 18L16 21",
    ),
    // Ours: after Lucide's cloud-sun, smaller.
    (
        "weather-partly-cloudy",
        "v1 24 24;s2 M12 8C12 9.66 10.66 11 9 11C7.34 11 6 9.66 6 8C6 6.34 7.34 5 9 5C10.66 5 12 6.34 12 8ZM9 2L9 3.5M3 8L4.5 8M4.8 3.8L5.8 4.8M13.2 3.8L12.2 4.8M9 20C7.07 19.86 5.61 18.18 5.75 16.25C5.89 14.32 7.57 12.86 9.5 13C10.4 11.31 12.27 10.37 14.16 10.66C16.05 10.96 17.55 12.42 17.9 14.3C19.11 14.78 19.87 15.99 19.78 17.3C19.69 18.6 18.77 19.69 17.5 20Z",
    ),
    // Ours: the cloud over three strokes, after Lucide's cloud-rain.
    (
        "weather-pouring",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM8 18L6.5 22M12 18L10.5 22M16 18L14.5 22",
    ),
    // Ours: the cloud over two strokes, after Lucide's cloud-drizzle.
    (
        "weather-rainy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM9 18L8 21M14 18L13 21",
    ),
    // Ours: the cloud over three dots, after Lucide's cloud-snow.
    (
        "weather-snowy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15Z;f M9.1 19C9.1 19.61 8.61 20.1 8 20.1C7.39 20.1 6.9 19.61 6.9 19C6.9 18.39 7.39 17.9 8 17.9C8.61 17.9 9.1 18.39 9.1 19Z;f M13.1 21C13.1 21.61 12.61 22.1 12 22.1C11.39 22.1 10.9 21.61 10.9 21C10.9 20.39 11.39 19.9 12 19.9C12.61 19.9 13.1 20.39 13.1 21Z;f M17.1 19C17.1 19.61 16.61 20.1 16 20.1C15.39 20.1 14.9 19.61 14.9 19C14.9 18.39 15.39 17.9 16 17.9C16.61 17.9 17.1 18.39 17.1 19Z",
    ),
    // Ours: the snowy cloud with one stroke and one dot.
    (
        "weather-snowy-rainy",
        "v1 24 24;s2 M7 15C4.51 14.83 2.63 12.69 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.19 19.24 14.67 17.5 15ZM9 18L8 21;f M15.1 20C15.1 20.61 14.61 21.1 14 21.1C13.39 21.1 12.9 20.61 12.9 20C12.9 19.39 13.39 18.9 14 18.9C14.61 18.9 15.1 19.39 15.1 20Z",
    ),
    // Lucide's sun, its numbers rounded.
    (
        "weather-sunny",
        "v1 24 24;s2 M16 12C16 14.21 14.21 16 12 16C9.79 16 8 14.21 8 12C8 9.79 9.79 8 12 8C14.21 8 16 9.79 16 12ZM12 2L12 4M12 20L12 22M4.9 4.9L6.3 6.3M17.7 17.7L19.1 19.1M2 12L4 12M20 12L22 12M4.9 19.1L6.3 17.7M17.7 6.3L19.1 4.9",
    ),
    // Lucide's wind, its numbers rounded.
    (
        "weather-windy",
        "v1 24 24;s2 M17.7 7.7C18.5 6.92 19.73 6.78 20.69 7.34C21.66 7.9 22.13 9.04 21.86 10.12C21.58 11.2 20.62 11.97 19.5 12L2 12M9.6 4.6C10.24 3.95 11.23 3.81 12.02 4.27C12.81 4.72 13.2 5.65 12.96 6.53C12.72 7.41 11.91 8.01 11 8L2 8M12.6 19.4C13.24 20.05 14.23 20.19 15.02 19.73C15.81 19.28 16.2 18.35 15.96 17.47C15.72 16.59 14.91 15.99 14 16L2 16",
    ),
    // Lucide's tornado, a distinct drawing from windy.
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

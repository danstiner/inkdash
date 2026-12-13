//! The icons follow Lucide's conventions (a 24 grid, stroke 2, round caps and joins; the
//! licence is LICENSE-lucide.txt). Those taken from Lucide say so in a comment; the rest are our
//! own drawings in that style. The form is `v1 <w> <h>`, then layers separated by `;`. A layer is
//! `f` (a fill), `e` (an even-odd fill) or `s<width>` (a stroke), a space, and absolute
//! `M L Q C Z` commands whose numbers have at most two decimals.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use zeno::{Cap, Fill, Join, Mask, Point, Scratch, Stroke, Verb};

pub const ICONS: [(&str, &str); 10] = [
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
    // Lucide's download, an arrow into a tray, its corner arcs as cubics.
    (
        "download",
        "v1 24 24;s2 M21 15L21 19C21 20.1 20.1 21 19 21L5 21C3.9 21 3 20.1 3 19L3 15M7 10L12 15L17 10M12 15L12 3",
    ),
];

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

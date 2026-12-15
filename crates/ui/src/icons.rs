//! Our own icons follow Lucide's conventions (a 24 grid, stroke 2, round caps and joins). The icons
//! taken from Lucide itself, with its licence, are in the `lucide` module. The form is `v1 <w>
//! <h>`, then layers separated by `;`. A layer is `f` (a fill), `e` (an even-odd fill) or
//! `s<width>` (a stroke), a space, and absolute `M L Q C Z` commands whose numbers have at most two
//! decimals. A layer `d` lists dots instead: a space, then the centres as `x y` pairs. Each dot is a
//! filled circle as wide as the icon's strokes are at that size, which a zero-length stroke would
//! also give but only through the stroker's trigonometry, whose last bit differs between platforms.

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
    lucide::WEATHER_CLEAR_NIGHT,
    // Ours, a cloud in Lucide's style, smaller than its own.
    (
        "weather-cloudy",
        "v1 24 24;s2 M7 18C4.51 17.83 2.63 15.69 2.8 13.2C2.97 10.71 5.11 8.83 7.6 9C8.72 6.99 10.98 5.88 13.26 6.24C15.54 6.6 17.35 8.34 17.8 10.6C19.51 11.07 20.67 12.65 20.59 14.42C20.52 16.19 19.24 17.67 17.5 18Z",
    ),
    lucide::WEATHER_EXCEPTIONAL,
    // Ours, our cloud over two bars, after Lucide `cloud-fog`.
    (
        "weather-fog",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31M7.18 16L17.04 16M9.18 20L18.04 20",
    ),
    // Ours, our cloud over short strokes, after Lucide `cloud-hail`.
    (
        "weather-hail",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31M8 12L8 14M12 14L12 16M16 12L16 14;d 8 18 12 20 16 18",
    ),
    // Ours, our cloud over Lucide's `cloud-lightning` bolt shape, moved up one.
    (
        "weather-lightning",
        "v1 24 24;s2 M6.15 14.86C4.1 14.32 2.65 12.4 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.52 13.07 19.41 14.46 17.86 14.91M13 11L10 16L14 16L11 21",
    ),
    // Ours, the lightning cloud with a slanted rain stroke each side.
    (
        "weather-lightning-rainy",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31M13 11L10 16L14 16L11 21M6.6 17L4.89 21M18.2 17L16.49 21",
    ),
    // Ours, a small cloud and sun, after Lucide `cloud-sun`.
    (
        "weather-partly-cloudy",
        "v1 24 24;s2 M7 10.32C7.07 9.04 7.83 7.89 8.99 7.34C10.15 6.79 11.52 6.92 12.56 7.67M3.52 10.13L2.01 10.06M5.46 5.64L4.4 4.6M9.89 3.53L9.75 2.03M14.61 4.84L15.5 3.63M9 21C7.07 20.86 5.61 19.18 5.75 17.25C5.89 15.32 7.57 13.86 9.5 14C10.4 12.31 12.27 11.37 14.16 11.66C16.06 11.96 17.55 13.42 17.9 15.3C19.11 15.78 19.87 16.99 19.78 18.3C19.69 19.6 18.77 20.69 17.5 21Z",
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
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31;d 8 13 8 17 12 15 12 19 16 13 16 17",
    ),
    // Ours, rain each side of two dots, after Lucide `cloud-snow`.
    (
        "weather-snowy-rainy",
        "v1 24 24;s2 M4 13.58C3.18 12.7 2.71 11.5 2.8 10.2C2.97 7.71 5.11 5.83 7.6 6C8.72 3.99 10.98 2.88 13.26 3.24C15.54 3.6 17.35 5.34 17.8 7.6C19.51 8.07 20.67 9.65 20.59 11.42C20.56 12.11 20.35 12.76 20 13.31M6.6 17L4.89 21M18.2 17L16.49 21;d 13 15 11 19",
    ),
    lucide::WEATHER_SUNNY,
    lucide::WEATHER_WINDY,
    // Ours, a small cloud over two wind strokes, after Lucide `wind`.
    (
        "weather-windy-variant",
        "v1 24 24;s2 M5.26 11.4C3.33 11.26 1.87 9.58 2.01 7.65C2.15 5.72 3.83 4.26 5.76 4.4C6.66 2.71 8.53 1.77 10.42 2.06C12.31 2.36 13.81 3.82 14.16 5.7C15.37 6.18 16.13 7.39 16.04 8.7C15.95 10 15.03 11.09 13.76 11.4ZM18.8 11.4C19.49 10.88 20.45 10.86 21.16 11.37C21.87 11.87 22.17 12.78 21.91 13.61C21.64 14.44 20.87 15 20 15L2 15M14.6 21.7C15.12 22.09 15.83 22.1 16.37 21.72C16.9 21.35 17.13 20.67 16.93 20.04C16.73 19.42 16.15 19 15.5 19L2 19",
    ),
];

/// The weather conditions' icons are the last fifteen of `ICONS`, in the protocol's order. An
/// icon's name is `weather-` and the protocol condition's name in kebab case (`PartlyCloudy` is
/// `weather-partly-cloudy`); nothing derives it from Home Assistant's words.
pub const WEATHER: usize = 15;

/// The name of the icon that draws `condition`.
pub fn weather(condition: protocol::weather::Condition) -> &'static str {
    ICONS[ICONS.len() - WEATHER + condition as usize].0
}

#[derive(Clone, Copy)]
enum Style {
    Fill,
    EvenOdd,
    /// Drawn as wide as the caller says, whatever the icon's own width.
    Stroke,
    /// Circles as wide as the caller's stroke, at the layer's points.
    Dots,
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
            "d" => Style::Dots,
            s if s.starts_with('s') => {
                number(&mut &s[1..])?;
                Style::Stroke
            }
            s => return Err(format!("unknown style {s:?}")),
        };
        let (mut points, mut verbs) = (Vec::new(), Vec::new());
        if matches!(style, Style::Dots) {
            while !data.trim().is_empty() {
                points.push(Point::new(number(&mut data)?, number(&mut data)?));
            }
            layers.push(Layer {
                style,
                points,
                verbs,
            });
            continue;
        }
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

/// A circle of radius `r` around each centre, as four cubics each: no trigonometry, so the same
/// pixels on every platform.
fn circles(centres: &[Point], r: f32) -> (Vec<Point>, Vec<Verb>) {
    // The cubic through a quarter circle's ends has handles this fraction of the radius long.
    let k = 0.552_284_8 * r;
    let (mut points, mut verbs) = (Vec::new(), Vec::new());
    for c in centres {
        let p = |dx: f32, dy: f32| Point::new(c.x + dx, c.y + dy);
        points.push(p(r, 0.0));
        verbs.push(Verb::MoveTo);
        for (a, b, to) in [
            (p(r, k), p(k, r), p(0.0, r)),
            (p(-k, r), p(-r, k), p(-r, 0.0)),
            (p(-r, -k), p(-k, -r), p(0.0, -r)),
            (p(k, -r), p(r, -k), p(r, 0.0)),
        ] {
            points.extend([a, b, to]);
            verbs.push(Verb::CurveTo);
        }
        verbs.push(Verb::Close);
    }
    (points, verbs)
}

/// The icon scaled to a `size` px square, its strokes `stroke` px wide.
fn render(icon: &Icon, size: u32, stroke: f32, scratch: &mut Scratch) -> Vec<u8> {
    let n = (size * size) as usize;
    let mut out = vec![0u8; n];
    let mut layer = vec![0u8; n];
    for (i, l) in icon.layers.iter().enumerate() {
        let mut points: Vec<Point> = l
            .points
            .iter()
            .map(|p| Point::new(p.x * size as f32 / icon.w, p.y * size as f32 / icon.h))
            .collect();
        let mut verbs = l.verbs.clone();
        if matches!(l.style, Style::Dots) {
            (points, verbs) = circles(&points, stroke / 2.0);
        }
        let mut mask = Mask::with_scratch((&points[..], &verbs[..]), scratch);
        let mut line = Stroke::new(stroke);
        line.cap(Cap::Round).join(Join::Round);
        match l.style {
            Style::Fill | Style::Dots => mask.style(Fill::NonZero),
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

/// The update icon's size in the status tray, and its line.
const TRAY_ICON: u32 = 24;
const TRAY_STROKE: f32 = 2.0;
/// The paper around the icon in the update boot's box, on every side.
const MARK_PAD: u32 = 4;

/// What an update boot draws, with no dashboard: the update icon alone, at the spot the tray puts
/// it, in a small box of paper. `levels` is one panel level (0 black ..= 15 paper) a pixel, in
/// rows of `area.w`, the form `Panel::pack` takes.
pub struct Mark {
    pub area: render::Rect,
    pub levels: Vec<u8>,
}

/// The update icon as the tray draws it alone, which the layout centres across the screen and on
/// the bottom margin's middle (see `layouts/overview.slint`): a test holds the two together.
pub fn update_mark() -> Mark {
    let panel = render::E1003;
    let (_, text) = ICONS
        .iter()
        .find(|(name, _)| *name == "download")
        .expect("the update icon is listed");
    let icon = parse(text).expect("the update icon is well formed");
    let coverage = render(&icon, TRAY_ICON, TRAY_STROKE, &mut Scratch::new());
    // The margin is 32 px; the tray's x is the centre, rounded down to the panel's 4-px columns.
    let x = (u32::from(panel.width) - TRAY_ICON) / 8 * 4;
    let y = u32::from(panel.height) - 32 / 2 - TRAY_ICON / 2;
    let side = TRAY_ICON + 2 * MARK_PAD;
    let paper = panel.levels - 1;
    let mut levels = vec![paper; (side * side) as usize];
    for (i, &covered) in coverage.iter().enumerate() {
        let (col, row) = (i as u32 % TRAY_ICON, i as u32 / TRAY_ICON);
        // Black over paper, as Slint draws it, then reduced as the panel's plain areas are.
        let grey = 255 - u32::from(covered);
        levels[((row + MARK_PAD) * side + col + MARK_PAD) as usize] =
            ((grey * u32::from(paper) + 127) / 255) as u8;
    }
    Mark {
        area: render::Rect::new(
            (x - MARK_PAD) as u16,
            (y - MARK_PAD) as u16,
            side as u16,
            side as u16,
        ),
        levels,
    }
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

    /// The widths of the strokes at the sizes icons are drawn in (`Size.stroke-for`).
    const SIZES: [(u32, f32); 4] = [(24, 2.0), (32, 2.0), (56, 4.0), (112, 8.0)];

    #[test]
    fn every_icon_draws_at_each_size_inside_its_square() {
        let mut scratch = Scratch::new();
        for (name, text) in ICONS {
            let icon = parse(text).unwrap();
            for (size, stroke) in SIZES {
                let mask = render(&icon, size, stroke, &mut scratch);
                let side = size as usize;
                assert!(mask.contains(&255), "{name} at {size}");
                // No ink on the outer pixels: a clipped icon would have some.
                for i in 0..side {
                    let edges = [i, (side - 1) * side + i, i * side, i * side + side - 1];
                    assert!(
                        edges.iter().all(|&e| mask[e] == 0),
                        "{name} at {size} touches the edge"
                    );
                }
            }
        }
    }

    #[test]
    fn a_dot_is_as_wide_as_the_stroke() {
        let mut scratch = Scratch::new();
        let icon = parse("v1 24 24;d 12 12").unwrap();
        for (size, stroke) in SIZES {
            let mask = render(&icon, size, stroke, &mut scratch);
            let side = size as usize;
            let inked = |line: &dyn Fn(usize) -> u8| (0..side).filter(|&i| line(i) >= 128).count();
            let wide = inked(&|x| (0..side).map(|y| mask[y * side + x]).max().unwrap());
            let tall = inked(&|y| (0..side).map(|x| mask[y * side + x]).max().unwrap());
            assert_eq!(
                (wide, tall),
                (stroke as usize, stroke as usize),
                "at {size}"
            );
        }
    }

    #[test]
    fn the_weather_icons_are_named_for_the_protocol_conditions() {
        use protocol::weather::Condition;
        let kebab = |c: Condition| {
            let mut name = String::from("weather");
            for ch in format!("{c:?}").chars() {
                if ch.is_uppercase() {
                    name.push('-');
                }
                name.extend(ch.to_lowercase());
            }
            name
        };
        let names: Vec<_> = ICONS[ICONS.len() - WEATHER..]
            .iter()
            .map(|i| i.0.to_string())
            .collect();
        let conditions: Vec<_> = Condition::ALL.into_iter().map(kebab).collect();
        assert_eq!(names, conditions);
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
    fn the_update_mark_is_a_small_padded_box_on_the_panel_s_grid() {
        let mark = update_mark();
        let panel = render::E1003;
        assert_eq!(mark.levels.len(), usize::from(mark.area.w * mark.area.h));
        assert_eq!(
            (mark.area.x % panel.align_x, mark.area.w % panel.align_x),
            (0, 0)
        );
        assert!(panel.screen().holds(mark.area));
        // Paper at the corners, ink inside.
        assert_eq!(mark.levels[0], 15);
        assert!(mark.levels.contains(&0));
        let ink = |i: usize| mark.levels[i] != 15;
        let side = usize::from(mark.area.w);
        let pad = MARK_PAD as usize;
        assert!((0..side * pad).all(|i| !ink(i)), "ink in the top padding");
    }

    #[test]
    fn an_icon_is_drawn_once_and_an_unknown_one_is_empty() {
        let mut cache = Cache::default();
        let (first, _again) = (cache.image("plus", 54, 4), cache.image("plus", 54, 4));
        assert_eq!((first.size().width, cache.len()), (54, 1));
        assert_eq!(cache.image("no-such-icon", 54, 4).size().width, 0);
    }
}

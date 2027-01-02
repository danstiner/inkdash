//! Our own icons follow Lucide's conventions (a 24 grid, round caps and joins). The icons taken
//! from Lucide itself, with its licence, are in the `lucide` module. The form is `v1 <w> <h>`,
//! then layers separated by `;`. A layer is `f` (a fill), `e` (an even-odd fill), `s2` (a stroke
//! as wide as the caller says) or `w<units>` (a stroke `units` grid units wide, scaled with the
//! icon and never thinner than the caller's line), a space, and absolute `M L Q C Z` commands
//! whose numbers have at most three decimals. A layer `d<units>` lists dots instead: a space, then
//! the centres as `x y` pairs. Each dot is a filled circle `units` grid units across, at least as
//! wide as the caller's line, which a zero-length stroke would also give but only through the
//! stroker's trigonometry, whose last bit differs between platforms.
//!
//! An icon is drawn as wide as its box and as tall as its view box makes it at that scale, centred
//! in the box's height, so an icon may be taller than wide.

mod lucide;

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use zeno::{Cap, Fill, Join, Mask, Point, Scratch, Stroke, Verb};

/// Every icon by name, in the order the gallery shows them.
pub const ICONS: [(&str, &str); 32] = [
    lucide::PLUS,
    lucide::MINUS,
    lucide::BULB,
    lucide::CHECK,
    lucide::CIRCLE,
    ("chevron-up", "v1 24 24;s2 M4 17L12 7L20 17"),
    ("chevron-down", "v1 24 24;s2 M4 7L12 17L20 7"),
    // The up chevron with x and y swapped.
    ("chevron-left", "v1 24 24;s2 M17 4L7 12L17 20"),
    (
        "close",
        "v1 24 24;s2 M4.63 4.63L19.38 19.38M19.38 4.63L4.63 19.38",
    ),
    // Ours, in the close mark's line and box: a timer's pause and resume.
    ("pause", "v1 24 24;s2 M8 4.63L8 19.38M16 4.63L16 19.38"),
    ("play", "v1 24 24;s2 M6.5 4.63L19.38 12L6.5 19.38Z"),
    lucide::CLOUD_OFF,
    lucide::DOWNLOAD,
    lucide::COOKING_POT,
    // Ours: a robot vacuum from above, its bumper's line and its button.
    (
        "vacuum",
        "v1 24 24;s2 M21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3C16.97 3 21 7.03 21 12ZM3.51 9L20.49 9M14 15C14 16.105 13.105 17 12 17C10.895 17 10 16.105 10 15C10 13.895 10.895 13 12 13C13.105 13 14 13.895 14 15Z",
    ),
    lucide::FLAME,
    lucide::SNOWFLAKE,
    lucide::WEATHER_CLEAR_NIGHT,
    // Ours, a closed cloud in Lucide's style, smaller than its own. It is where the cloud of rain
    // and of snow is, not in the box's middle: beside one of them it is level with it.
    (
        "weather-cloudy",
        "v1 24 28;w1.5 M7.45 15C4.96 14.83 3.08 12.69 3.25 10.2C3.42 7.71 5.56 5.83 8.05 6C9.17 3.99 11.43 2.88 13.71 3.24C15.99 3.6 17.8 5.34 18.25 7.6C19.96 8.07 21.12 9.65 21.04 11.42C20.97 13.19 19.69 14.67 17.95 15Z",
    ),
    lucide::WEATHER_EXCEPTIONAL,
    // Ours, our closed cloud over two bars, after Lucide `cloud-fog`.
    (
        "weather-fog",
        "v1 24 28;w1.5 M7.45 16.5C4.96 16.33 3.08 14.19 3.25 11.7C3.42 9.21 5.56 7.33 8.05 7.5C9.17 5.49 11.43 4.38 13.71 4.74C15.99 5.1 17.8 6.84 18.25 9.1C19.96 9.57 21.12 11.15 21.04 12.92C20.97 14.69 19.69 16.17 17.95 16.5Z;w0.75 M6 20.125L18 20.125M6 23.625L18 23.625",
    ),
    // Ours, our closed cloud over three dashes and dots, after Lucide `cloud-hail`.
    (
        "weather-hail",
        "v1 24 28;w1.5 M7.45 15C4.96 14.83 3.08 12.69 3.25 10.2C3.42 7.71 5.56 5.83 8.05 6C9.17 3.99 11.43 2.88 13.71 3.24C15.99 3.6 17.8 5.34 18.25 7.6C19.96 8.07 21.12 9.65 21.04 11.42C20.97 13.19 19.69 14.67 17.95 15Z;w1 M7.75 18.51L7.75 20.51M12 20.5L12 22.5M16.25 18.51L16.25 20.51;d1.5 7.75 24 12 26 16.25 24",
    ),
    // Ours, our closed cloud over Lucide's `cloud-lightning` bolt shape.
    (
        "weather-lightning",
        "v1 24 28;w1.5 M7.45 14C4.96 13.83 3.08 11.69 3.25 9.2C3.42 6.71 5.56 4.83 8.05 5C9.17 2.99 11.43 1.88 13.71 2.24C15.99 2.6 17.8 4.34 18.25 6.6C19.96 7.07 21.12 8.65 21.04 10.42C20.97 12.19 19.69 13.67 17.95 14ZM13.5 17.5L10.75 21.75L14.25 21.75L11.5 26",
    ),
    // Ours, the lightning cloud with an upright rain line each side.
    (
        "weather-lightning-rainy",
        "v1 24 28;w1.5 M7.45 14C4.96 13.83 3.08 11.69 3.25 9.2C3.42 6.71 5.56 4.83 8.05 5C9.17 2.99 11.43 1.88 13.71 2.24C15.99 2.6 17.8 4.34 18.25 6.6C19.96 7.07 21.12 8.65 21.04 10.42C20.97 12.19 19.69 13.67 17.95 14ZM13.5 17.5L10.75 21.75L14.25 21.75L11.5 26;w1 M7 17.5L7 22M18 17.5L18 22",
    ),
    // Ours, a sun behind the upper left of our closed cloud, after Lucide `cloud-sun`.
    (
        "weather-partly-cloudy",
        "v1 24 28;w1.5 M7.45 25.5C4.96 25.33 3.08 23.19 3.25 20.7C3.42 18.21 5.56 16.33 8.05 16.5C9.17 14.49 11.43 13.38 13.71 13.74C15.99 14.1 17.8 15.84 18.25 18.1C19.96 18.57 21.12 20.15 21.04 21.92C20.97 23.69 19.69 25.17 17.95 25.5ZM7.4 13.05C6.06 11.69 5.87 9.58 6.94 8C8.01 6.43 10.05 5.82 11.8 6.56C13.56 7.3 14.55 9.18 14.17 11.05M16.7 10.25L18.5 10.25M3.8 10.25L2 10.25M5.69 5.69L4.42 4.42M10.25 3.8L10.25 2M14.81 5.69L16.08 4.42",
    ),
    // Ours, our closed cloud over four leaning strokes, after Lucide `cloud-rain-wind`.
    (
        "weather-pouring",
        "v1 24 28;w1.5 M7.45 14.5C4.96 14.33 3.08 12.19 3.25 9.7C3.42 7.21 5.56 5.33 8.05 5.5C9.17 3.49 11.43 2.38 13.71 2.74C15.99 3.1 17.8 4.84 18.25 7.1C19.96 7.57 21.12 9.15 21.04 10.92C20.97 12.69 19.69 14.17 17.95 14.5Z;w1 M7.875 18L5.625 24M10.625 20L8.375 26M14.875 18L12.625 24M17.625 20L15.375 26",
    ),
    // Ours, our closed cloud over three upright strokes, after Lucide `cloud-rain`.
    (
        "weather-rainy",
        "v1 24 28;w1.5 M7.45 15C4.96 14.83 3.08 12.69 3.25 10.2C3.42 7.71 5.56 5.83 8.05 6C9.17 3.99 11.43 2.88 13.71 3.24C15.99 3.6 17.8 5.34 18.25 7.6C19.96 8.07 21.12 9.65 21.04 11.42C20.97 13.19 19.69 14.67 17.95 15Z;w1 M7.75 18.51L7.75 23.01M12 20.5L12 25M16.25 18.51L16.25 23.01",
    ),
    // Ours, our closed cloud over six dots, after Lucide `cloud-snow`.
    (
        "weather-snowy",
        "v1 24 28;w1.5 M7.45 15C4.96 14.83 3.08 12.69 3.25 10.2C3.42 7.71 5.56 5.83 8.05 6C9.17 3.99 11.43 2.88 13.71 3.24C15.99 3.6 17.8 5.34 18.25 7.6C19.96 8.07 21.12 9.65 21.04 11.42C20.97 13.19 19.69 14.67 17.95 15Z;d1.5 7.75 19 7.75 23 12 21 12 25 16.25 19 16.25 23",
    ),
    // Ours, our closed cloud over two columns of dots and two of rain, after Lucide `cloud-snow`.
    (
        "weather-snowy-rainy",
        "v1 24 28;w1.5 M7.45 15C4.96 14.83 3.08 12.69 3.25 10.2C3.42 7.71 5.56 5.83 8.05 6C9.17 3.99 11.43 2.88 13.71 3.24C15.99 3.6 17.8 5.34 18.25 7.6C19.96 8.07 21.12 9.65 21.04 11.42C20.97 13.19 19.69 14.67 17.95 15Z;w1 M14 18.51L14 23.01M17.25 20.5L17.25 25;d1.5 6.75 19 6.75 23 10.5 21 10.5 25",
    ),
    lucide::WEATHER_SUNNY,
    lucide::WEATHER_WINDY,
    // Ours, our closed cloud over two curling wind strokes, after Lucide `wind`.
    (
        "weather-windy-variant",
        "v1 24 28;w1.5 M7.45 14C4.96 13.83 3.08 11.69 3.25 9.2C3.42 6.71 5.56 4.83 8.05 5C9.17 2.99 11.43 1.88 13.71 2.24C15.99 2.6 17.8 4.34 18.25 6.6C19.96 7.07 21.12 8.65 21.04 10.42C20.97 12.19 19.69 13.67 17.95 14ZM17.44 17.44C17.92 16.96 18.66 16.86 19.25 17.2C19.84 17.54 20.12 18.23 19.95 18.89C19.77 19.54 19.18 20 18.5 20L2.5 20M10.94 25.56C11.42 26.04 12.16 26.14 12.75 25.8C13.34 25.46 13.62 24.77 13.45 24.11C13.27 23.46 12.68 23 12 23L2.5 23",
    ),
];

/// A battery's body, 34 x 18 with a 4 x 8 nub, drawn in a 38 x 18 box with each of `segment`
/// filled: a 5 x 10 block, 2 px inside the outline and 2 px from the next.
macro_rules! battery {
    ($($segment:literal)*) => {
        concat!(
            "v1 38 18;s2 M4 1L30 1Q33 1 33 4L33 14Q33 17 30 17L4 17Q1 17 1 14L1 4Q1 1 4 1Z",
            ";f M34 5L38 5L38 13L34 13Z"
            $(, ";f ", $segment)*
        )
    };
}

/// The battery mark's icons, which the tray draws at their view box's size and the gallery does
/// not show: the body with its nub and `n` of its four segments lit, then the plugged-in bolt in
/// its own box. The outline is a stroke as wide as the caller says, 2 px at the tray's size.
pub const MARKS: [(&str, &str); 6] = [
    ("battery-0", battery!()),
    ("battery-1", battery!("M4 4L9 4L9 14L4 14Z")),
    (
        "battery-2",
        battery!("M4 4L9 4L9 14L4 14Z" "M11 4L16 4L16 14L11 14Z"),
    ),
    (
        "battery-3",
        battery!("M4 4L9 4L9 14L4 14Z" "M11 4L16 4L16 14L11 14Z" "M18 4L23 4L23 14L18 14Z"),
    ),
    (
        "battery-4",
        battery!("M4 4L9 4L9 14L4 14Z" "M11 4L16 4L16 14L11 14Z" "M18 4L23 4L23 14L18 14Z" "M25 4L30 4L30 14L25 14Z"),
    ),
    // An upright bolt, 10 x 18, with a unit of room each side.
    ("bolt", "v1 12 18;f M7 0L1 10L5.5 10L4.5 18L11 7L6.5 7Z"),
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
    /// Drawn as wide as the caller says.
    Stroke,
    /// Drawn this many grid units wide at the icon's scale, and no thinner than the caller says.
    Line(f32),
    /// Circles this many grid units across at the layer's points, and no narrower than the caller's
    /// line.
    Dots(f32),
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

/// A number of the form `-?digits[.digits]`, at most three decimals.
fn number(text: &mut &str) -> Result<f32, String> {
    let s = text.trim_start_matches([' ', ',']);
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(s.len());
    let (word, rest) = s.split_at(end);
    let digits = word.strip_prefix('-').unwrap_or(word);
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() + frac.len() == 0 || !plain(whole) || !plain(frac) || frac.len() > 3 {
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
            "s2" => Style::Stroke,
            s if s.starts_with('w') => Style::Line(number(&mut &s[1..])?),
            s if s.starts_with('d') => Style::Dots(number(&mut &s[1..])?),
            s => return Err(format!("unknown style {s:?}")),
        };
        let (mut points, mut verbs) = (Vec::new(), Vec::new());
        if matches!(style, Style::Dots(_)) {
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

/// The icon `size` px wide in a box `tall` px high, its drawing centred in the height, and its
/// strokes `stroke` px wide (the least width of a layer that has its own). The scale is the
/// box's width over the view box's, so a square icon in a square box is drawn as it always was.
fn render(icon: &Icon, size: u32, tall: u32, stroke: f32, scratch: &mut Scratch) -> Vec<u8> {
    let n = (size * tall) as usize;
    let mut out = vec![0u8; n];
    let mut layer = vec![0u8; n];
    let unit = size as f32 / icon.w;
    let dy = (tall as f32 - size as f32 * icon.h / icon.w) / 2.0;
    for (i, l) in icon.layers.iter().enumerate() {
        let mut points: Vec<Point> = l
            .points
            .iter()
            .map(|p| Point::new(p.x * size as f32 / icon.w, p.y * size as f32 / icon.w + dy))
            .collect();
        let mut verbs = l.verbs.clone();
        let mut width = stroke;
        match l.style {
            Style::Line(units) => width = stroke.max(units * unit),
            Style::Dots(units) => {
                width = stroke.max(units * unit);
                (points, verbs) = circles(&points, width / 2.0);
            }
            _ => {}
        }
        let mut mask = Mask::with_scratch((&points[..], &verbs[..]), scratch);
        let mut line = Stroke::new(width);
        line.cap(Cap::Round).join(Join::Round);
        match l.style {
            Style::Fill | Style::Dots(_) => mask.style(Fill::NonZero),
            Style::EvenOdd => mask.style(Fill::EvenOdd),
            Style::Stroke | Style::Line(_) => mask.style(line),
        };
        mask.size(size, tall);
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

/// The update icon as the tray draws it alone, in its place in the tray (see `StatusTray` in
/// `widgets/status.slint`): the slint tests `the_update_boot_draws_the_tray_s_icon` and
/// `the_update_icon_is_where_the_update_boot_draws_it_beside_the_battery` hold the two together.
pub fn update_mark() -> Mark {
    let panel = render::E1003;
    let (_, text) = ICONS
        .iter()
        .find(|(name, _)| *name == "download")
        .expect("the update icon is listed");
    let icon = parse(text).expect("the update icon is well formed");
    let coverage = render(
        &icon,
        TRAY_ICON,
        TRAY_ICON,
        TRAY_STROKE,
        &mut Scratch::new(),
    );
    // The battery's 38-px body is centred across the screen, rounded down to the panel's 4-px
    // columns. The tray's icons start 76 px after its own left edge, which is 20 px before the
    // body, and the update icon is the second of them, 32 px on. The margin is 32 px.
    let body = (u32::from(panel.width) - 38) / 8 * 4;
    let x = body - 20 + 76 + 32;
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

/// The icons drawn so far, by (name, width, height, stroke) in px.
#[derive(Default)]
struct Cache {
    drawn: HashMap<(String, u32, u32, u32), Image>,
    scratch: Scratch,
}

impl Cache {
    /// The icon as [`ink`]. Empty for an unknown name.
    fn image(&mut self, name: &str, size: u32, tall: u32, stroke: u32) -> Image {
        let key = (name.to_string(), size, tall, stroke);
        if let Some(image) = self.drawn.get(&key) {
            return image.clone();
        }
        let Some((_, text)) = ICONS.iter().chain(&MARKS).find(|(n, _)| *n == name) else {
            return Image::default();
        };
        let Ok(icon) = parse(text) else {
            return Image::default();
        };
        if size == 0 || tall == 0 {
            return Image::default();
        }
        let coverage = render(&icon, size, tall, stroke as f32, &mut self.scratch);
        let image = ink(&coverage, size, tall);
        self.drawn.insert(key, image.clone());
        image
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.drawn.len()
    }
}

/// Black with `coverage` as its alpha, `wide` by `tall`, for Slint's `colorize`.
pub(crate) fn ink(coverage: &[u8], wide: u32, tall: u32) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(wide, tall);
    for (p, &a) in pixels.make_mut_slice().iter_mut().zip(coverage) {
        *p = Rgba8Pixel::new(0, 0, 0, a);
    }
    Image::from_rgba8_premultiplied(pixels)
}

/// Answers the app's `Icons.image` from a cache of its own.
pub(crate) fn install(app: &crate::App) {
    let cache = RefCell::new(Cache::default());
    app.global::<crate::Icons>()
        .on_image(move |name, size, tall, stroke| {
            let px = |v: f32| v.round().max(0.0) as u32;
            cache
                .borrow_mut()
                .image(&name, px(size), px(tall), px(stroke))
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_normalised_form_parses() {
        assert!(parse("v1 24 24;s2 M5 12L19 12;f M4 4L20 4L12 20Z").is_ok());
        assert!(parse("v1 24 28;w1.5 M5 12L19 12;d1.5 12 12").is_ok());
        for (name, text) in ICONS {
            assert!(parse(text).is_ok(), "{name}");
        }
        // A relative command, an arc, no header, a malformed number.
        for bad in [
            "v1 24 24;s2 M5 12h14",
            "v1 24 24;s2 M12 3A6 6 0 0 0 8 13.5",
            "s2 M5 12L19 12",
            "v1 24 24;s2 M5 1.2.3L19 12",
            "v1 24 24;s3 M5 12L19 12",
            "v1 24 24;d 12 12",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// The widths of the strokes at the sizes icons are drawn in (`Size.stroke-for`).
    const SIZES: [(u32, f32); 4] = [(24, 2.0), (32, 2.0), (56, 4.0), (112, 8.0)];

    #[test]
    fn every_icon_draws_at_each_size_inside_its_square() {
        let mut scratch = Scratch::new();
        for (name, text) in &ICONS[..ICONS.len() - WEATHER] {
            let icon = parse(text).unwrap();
            for (size, stroke) in SIZES {
                let mask = render(&icon, size, size, stroke, &mut scratch);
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
    fn a_dot_is_as_wide_as_its_units_and_never_under_the_line() {
        let mut scratch = Scratch::new();
        let icon = parse("v1 24 24;d1.5 12 12").unwrap();
        // 1.5 units are 4 px at 64 and 6 px at 96; at 24 they are 1.5 px, so the line's 2.
        for (size, stroke, across) in [(24, 2.0, 2), (64, 2.0, 4), (96, 2.0, 6), (96, 8.0, 8)] {
            let mask = render(&icon, size, size, stroke, &mut scratch);
            let side = size as usize;
            let inked = |line: &dyn Fn(usize) -> u8| (0..side).filter(|&i| line(i) >= 128).count();
            let wide = inked(&|x| (0..side).map(|y| mask[y * side + x]).max().unwrap());
            let tall = inked(&|y| (0..side).map(|x| mask[y * side + x]).max().unwrap());
            assert_eq!((wide, tall), (across, across), "at {size}");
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

    /// The weather icons' boxes: today's and a row's, as the widget draws them, and the line.
    const BOXES: [(u32, u32); 2] = [(96, 112), (28, 32)];
    const WEATHER_LINE: f32 = 2.0;

    fn weather_icons() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
        ICONS[ICONS.len() - WEATHER..].iter()
    }

    #[test]
    fn every_weather_icon_stays_inside_its_box_at_both_sizes() {
        let mut scratch = Scratch::new();
        for (name, text) in weather_icons() {
            let icon = parse(text).unwrap();
            assert_eq!((icon.w, icon.h), (24.0, 28.0), "{name}");
            for (w, h) in BOXES {
                let mask = render(&icon, w, h, WEATHER_LINE, &mut scratch);
                assert!(mask.contains(&255), "{name} at {w} x {h}");
                let (w, h) = (w as usize, h as usize);
                let edges = (0..w)
                    .flat_map(|x| [x, (h - 1) * w + x])
                    .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
                assert!(
                    edges.clone().all(|e| mask[e] == 0),
                    "{name} at {w} x {h} touches the edge"
                );
            }
        }
    }

    /// The coverage of the weather icon `name` in today's box.
    fn today(name: &str) -> Vec<u8> {
        let (_, text) = ICONS.iter().find(|i| i.0 == name).unwrap();
        let (w, h) = BOXES[0];
        render(
            &parse(text).unwrap(),
            w,
            h,
            WEATHER_LINE,
            &mut Scratch::new(),
        )
    }

    /// The pixels of a row (`along` x) or a column (`across` y) of today's box that have ink.
    fn inked(mask: &[u8], from: (usize, usize), step: (usize, usize), len: usize) -> Vec<u8> {
        (0..len)
            .map(|k| mask[(from.1 + k * step.1) * 96 + from.0 + k * step.0])
            .filter(|&a| a > 0)
            .collect()
    }

    #[test]
    fn at_todays_size_a_rain_line_is_four_columns_a_fog_bar_three_rows_and_the_cloud_six() {
        // The ink is whole pixels: no grey either side.
        let solid = |v: &[u8], n: usize, what: &str| {
            assert_eq!(v.len(), n, "{what}: {v:?}");
            assert!(v.iter().all(|&a| a == 255), "{what} has grey: {v:?}");
        };
        // Three rain lines across row 84, under the cloud.
        solid(
            &inked(&today("weather-rainy"), (0, 84), (1, 0), 96),
            12,
            "rain",
        );
        // Down the middle of the cloud's bottom line and then the fog's bars.
        let fog = today("weather-fog");
        solid(
            &inked(&fog, (48, 40), (0, 1), 32),
            6,
            "the cloud's bottom line",
        );
        solid(&inked(&fog, (48, 72), (0, 1), 40), 6, "the fog bars");
        // The first bar is 3 rows: nothing between the bars but paper.
        let rows: Vec<_> = (72..112).filter(|&y| fog[y * 96 + 48] > 0).collect();
        assert_eq!(rows.windows(2).filter(|w| w[1] - w[0] > 1).count(), 1);
    }

    #[test]
    fn an_icon_is_drawn_once_and_an_unknown_one_is_empty() {
        let mut cache = Cache::default();
        let (first, _again) = (
            cache.image("plus", 54, 54, 4),
            cache.image("plus", 54, 54, 4),
        );
        assert_eq!((first.size().width, cache.len()), (54, 1));
        assert_eq!(cache.image("no-such-icon", 54, 54, 4).size().width, 0);
    }

    #[test]
    fn an_icon_is_as_wide_as_its_box_and_as_tall_as_it_says() {
        let mut cache = Cache::default();
        let image = cache.image("weather-rainy", 28, 32, 2);
        assert_eq!((image.size().width, image.size().height), (28, 32));
    }
}

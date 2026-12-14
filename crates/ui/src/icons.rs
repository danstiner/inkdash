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
pub const ICONS: [(&str, &str); 10] = [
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

use battery::Mark;
use golden::{Image, eq};
use render::{Pipeline, Rect, Waveform, Zones};
use ui::View;
use ui::dashboard::Seen;

use crate::looks::pipeline;
use crate::{Kept, say};

/// The tray's places in the bottom margin, on the E1003: the bolt's, the battery's body with its
/// nub, the offline mark's and the update icon's.
const BOLT: Rect = Rect::new(896, 1379, 12, 18);
const BODY: Rect = Rect::new(916, 1379, 38, 18);
const OFFLINE: Rect = Rect::new(972, 1376, 24, 24);
const UPDATE: Rect = Rect::new(1004, 1376, 24, 24);
const MARGIN: Rect = Rect::new(0, 1372, 1872, 32);

/// The battery mark's grey.
const GREY: u8 = 0xaa;

/// What the device has seen of itself. The looks have no clock, so the offline mark is in the
/// tray.
#[derive(Clone, Copy)]
struct Look {
    battery: Option<Mark>,
    offline: bool,
    updating: bool,
}

const fn mark(segments: u8, plugged_in: bool) -> Option<Mark> {
    Some(Mark {
        segments,
        plugged_in,
    })
}

const BARE: Look = Look {
    battery: None,
    offline: false,
    updating: false,
};

impl Look {
    fn of(segments: u8, plugged_in: bool) -> Look {
        Look {
            battery: mark(segments, plugged_in),
            ..BARE
        }
    }

    fn offline(self) -> Look {
        Look {
            offline: true,
            ..self
        }
    }

    fn updating(self) -> Look {
        Look {
            updating: true,
            ..self
        }
    }
}

/// The dashboard without a clock on a pipeline.
struct Panel {
    p: Pipeline<ui::App>,
    kept: Kept,
}

impl Panel {
    fn new(look: Look) -> Panel {
        let p = pipeline(View::Dashboard);
        let kept = Kept::new(p.next());
        let mut panel = Panel { p, kept };
        panel.say(look);
        let cut = ui::cuts(panel.p.next());
        panel.p.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        panel
    }

    fn say(&mut self, look: Look) {
        say_look(self.p.next(), look, &mut self.kept);
    }

    /// Says `look`; what the panel is sent.
    fn to(&mut self, look: Look) -> Vec<(Rect, Waveform)> {
        self.say(look);
        let cut = ui::cuts(self.p.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let sent = self.p.advance(|_| {}, &zones);
        sent.into_iter().map(|u| (u.area, u.waveform)).collect()
    }

    fn tray(&self, place: Rect) -> Image {
        Image::of(self.p.shown()).crop(place)
    }
}

fn say_look(app: &ui::App, look: Look, kept: &mut Kept) {
    let seen = Seen {
        battery: look.battery,
        offline: look.offline,
        updating: look.updating,
        pulling: false,
        ..Seen::default()
    };
    say(app, &seen, kept);
}

/// The tray's margin as the dashboard shows `look`.
fn margin(look: Look) -> Image {
    let (surface, app) = crate::show(View::Dashboard);
    let mut kept = Kept::new(&app);
    say_look(&app, look, &mut kept);
    crate::page(&surface).crop(MARGIN)
}

/// Segment `i`'s block, in the margin's pixels: 5 x 10, 7 px apart, inside the body.
fn segment(i: u16) -> Rect {
    Rect::new(BODY.x + 4 + 7 * i, BODY.y + 4 - MARGIN.y, 5, 10)
}

fn in_margin(r: Rect) -> Rect {
    Rect::new(r.x, r.y - MARGIN.y, r.w, r.h)
}

/// Whether each of the four segments is lit in `shown`.
fn lit_segments(shown: &Image) -> Vec<bool> {
    (0..4)
        .map(|i| shown.crop(segment(i)).grey.iter().all(|&g| g == GREY))
        .collect()
}

/// The body lights a segment per fifth of the charge, from the left.
pub fn the_body_lights_its_segments_from_the_left() -> Result<(), String> {
    for lit in 0..=4u16 {
        let shown = margin(Look::of(lit as u8, false));
        eq(
            lit_segments(&shown),
            (0..4).map(|i| i < lit).collect::<Vec<_>>(),
        )?;
        // An unlit segment is paper, not a fainter segment.
        for i in lit..4 {
            eq(shown.crop(segment(i)).ink(), None)?;
        }
    }
    Ok(())
}

/// The mark is light grey, and the body is as drawn: the outline is a 2 px line.
pub fn the_mark_is_light_grey_with_a_two_pixel_outline() -> Result<(), String> {
    let shown = margin(Look::of(0, false));
    let body = shown.crop(in_margin(BODY));
    // Along the top edge's middle: two rows of grey, then paper.
    let column: Vec<u8> = (0..5).map(|y| body.at(17, y)).collect();
    eq(column, vec![GREY, GREY, 255, 255, 255])?;
    // The nub is filled, 4 x 8.
    let nub = shown.crop(Rect::new(BODY.x + 34, BODY.y + 5 - MARGIN.y, 4, 8));
    eq(nub.grey.iter().all(|&g| g == GREY), true)?;
    // Nothing of the mark is darker than its grey.
    eq(
        shown.crop(in_margin(BODY)).grey.iter().all(|&g| g >= GREY),
        true,
    )
}

/// No reading, or a voltage that failed, draws nothing in the tray.
pub fn the_mark_is_hidden_when_the_battery_is_unknown() -> Result<(), String> {
    eq(margin(BARE).ink(), None)?;
    eq(
        margin(BARE.offline().updating())
            .crop(in_margin(BODY))
            .ink(),
        None,
    )
}

/// The bolt is in its own place left of the body, and shows whenever plugged in, with the
/// segments the mark holds.
pub fn the_bolt_shows_whenever_plugged_in() -> Result<(), String> {
    let bolt = |look| margin(look).crop(in_margin(BOLT)).ink();
    eq(bolt(Look::of(3, false)), None)?;
    let drawn = bolt(Look::of(3, true)).ok_or("no bolt while plugged in")?;
    // About 10 x 18, inside its place and clear of the body.
    eq((drawn.w, drawn.h), (10, 18))?;
    eq(BOLT.right() < BODY.x, true)?;
    // The bolt comes with an empty outline, and with any number of segments; an unknown
    // battery has neither.
    eq(bolt(Look::of(0, true)).is_some(), true)?;
    eq(lit_segments(&margin(Look::of(0, true))), vec![false; 4])?;
    eq(
        lit_segments(&margin(Look::of(2, true))),
        vec![true, true, false, false],
    )?;
    eq(bolt(Look::of(2, true)), Some(drawn))?;
    eq(bolt(BARE), None)?;
    // Charged and plugged in is four segments and the bolt.
    eq(lit_segments(&margin(Look::of(4, true))), vec![true; 4])?;
    eq(bolt(Look::of(4, true)), Some(drawn))?;
    eq(bolt(Look::of(4, false)), None)
}

/// A reading that changes nothing visible changes no property, and one that does changes only
/// the mark's own area.
pub fn the_properties_are_not_set_again_when_nothing_visible_changed() -> Result<(), String> {
    let (_surface, app) = crate::show(View::Dashboard);
    eq(ui::dashboard::show_battery(&app, None), false)?;
    eq(ui::dashboard::show_battery(&app, mark(3, false)), true)?;
    eq(ui::dashboard::show_battery(&app, mark(3, false)), false)?;
    eq(ui::dashboard::show_battery(&app, mark(2, false)), true)?;
    eq(ui::dashboard::show_battery(&app, mark(2, true)), true)?;
    eq(ui::dashboard::show_battery(&app, mark(2, true)), false)?;
    eq(ui::dashboard::show_battery(&app, mark(4, true)), true)?;
    eq(ui::dashboard::show_battery(&app, None), true)?;
    eq(ui::dashboard::show_battery(&app, None), false)?;

    // On the panel: the same look again is no update, a new level is one small update.
    let mut panel = Panel::new(Look::of(3, false));
    eq(panel.to(Look::of(3, false)).len(), 0)?;
    let sent = panel.to(Look::of(2, false));
    eq(sent.len(), 1)?;
    eq(BODY.holds(sent[0].0), true)?;
    // A segment lighting is grey ink, so GC16; one going out is paper, which DU can drive.
    eq(sent[0].1, Waveform::Du)?;
    let lit = panel.to(Look::of(3, false));
    eq(lit.len(), 1)?;
    eq(lit[0].1, Waveform::Gc16)
}

/// Every icon has its place: the body does not move, or change, when the update icon, the
/// offline mark or the bolt comes or goes, and each of them leaves the others' places alone.
pub fn the_battery_does_not_move_when_the_other_marks_come_and_go() -> Result<(), String> {
    for base in [Look::of(3, false), Look::of(3, true)] {
        let mut panel = Panel::new(base);
        let (body, bolt) = (panel.tray(BODY), panel.tray(BOLT));
        eq(body.ink().is_some(), true)?;
        for look in [
            base.updating(),
            base.updating().offline(),
            base.offline(),
            base,
        ] {
            panel.to(look);
            eq(&panel.tray(BODY), &body)?;
            eq(&panel.tray(BOLT), &bolt)?;
        }
    }
    // Each of the other two is only in its own place (no clock).
    let mut panel = Panel::new(Look::of(3, false));
    panel.to(Look::of(3, false).updating());
    eq(panel.tray(UPDATE).ink().is_some(), true)?;
    eq(panel.tray(OFFLINE), Image::white(24, 24))?;
    panel.to(Look::of(3, false).offline());
    eq(panel.tray(OFFLINE).ink().is_some(), true)?;
    eq(panel.tray(UPDATE), Image::white(24, 24))
}

/// Each change is one update inside its own icon's place, and nothing else is sent.
pub fn each_change_is_one_update_in_its_own_place() -> Result<(), String> {
    let mut panel = Panel::new(Look::of(3, false));
    for (look, place) in [
        (Look::of(3, true), BOLT),
        (Look::of(3, true).updating(), UPDATE),
        (Look::of(2, true).updating(), BODY),
        (Look::of(2, false).updating(), BOLT),
        (Look::of(2, false), UPDATE),
        // Done lights the remaining segments, with the bolt as it was.
        (Look::of(4, false), BODY),
        (Look::of(4, true), BOLT),
        // Unplugged at a lower level and plugged in again, then done.
        (Look::of(4, false), BOLT),
        (Look::of(2, false), BODY),
        (Look::of(2, true), BOLT),
        (Look::of(4, true), BODY),
    ] {
        let sent = panel.to(look);
        eq(sent.len(), 1)?;
        if !place.holds(sent[0].0) {
            return Err(format!("{:?} is not inside {place:?}", sent[0].0));
        }
    }
    Ok(())
}

/// The update boot draws the update icon where the dashboard puts it beside the battery mark.
pub fn the_update_icon_is_where_the_update_boot_draws_it_beside_the_battery() -> Result<(), String>
{
    let mark = ui::icons::update_mark();
    let (surface, app) = crate::show(View::Dashboard);
    let mut kept = Kept::new(&app);
    say_look(&app, Look::of(3, true).updating(), &mut kept);
    let frame = surface.render(&Zones::default());
    let packed = render::E1003.pack(mark.area.w, &mark.levels);
    eq(frame.area(mark.area) == packed, true)
}

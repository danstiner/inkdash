use golden::{Image, eq};
use render::Rect;
use ui::View;

use crate::{page, show, taps_of};

/// What the screen is made of, top to bottom, on the E1003: the mark 64 px tall, 48 px, the
/// heading's box (128), 8 px, the instruction's box (72), 24 px and the time's box (56), the
/// block centred on the screen. The pop-up's frame is 96 px outside the block, 1040 px wide,
/// and the bands are what is inside its 4 px outline.
const TOP: u16 = (1404 - 400) / 2;
const FRAME: Rect = Rect::new(416, TOP - 96, 1040, 400 + 192);
const INSIDE: u16 = FRAME.x + 4;
const WIDE: u16 = FRAME.w - 8;
const MARK: Rect = Rect::new(INSIDE, TOP, WIDE, 64);
const HEADING: Rect = Rect::new(INSIDE, TOP + 112, WIDE, 128);
const INSTRUCTION: Rect = Rect::new(INSIDE, TOP + 248, WIDE, 72);
const SINCE: Rect = Rect::new(INSIDE, TOP + 344, WIDE, 56);
const SCREEN: Rect = Rect::new(0, 0, 1872, 1404);

/// The mark's light grey.
const GREY: u8 = 0xaa;

const SINCE_TEXT: &str = "Since 11:15 pm Thu 1 January";

/// The screen, with the time or without.
fn screen(since: Option<&str>) -> (render::Surface, ui::App, Image) {
    let (surface, app) = show(View::Dashboard);
    ui::battery_empty::show(&app, None, since);
    let image = page(&surface);
    (surface, app, image)
}

/// How far the ink of `band` is from the middle of the screen, and its width.
fn centred(image: &Image, band: Rect) -> Result<(i32, u16), String> {
    let ink = image.crop(band).ink().ok_or("a band has no ink")?;
    let middle = i32::from(band.x + ink.x) + i32::from(ink.w) / 2 - 1872 / 2;
    Ok((middle, ink.w))
}

/// The mark is an empty outline in the battery's grey, 64 px tall, on the middle of the screen.
pub fn the_mark_is_a_large_empty_outline_in_light_grey() -> Result<(), String> {
    let (_, _, image) = screen(Some(SINCE_TEXT));
    let mark = image.crop(MARK);
    let ink = mark.ink().ok_or("no mark")?;
    // The crop starts at the mark's top.
    eq((ink.y, ink.h), (0, 64))?;
    eq(ink.w, 135)?;
    eq(
        i32::from(MARK.x + ink.x) + i32::from(ink.w) / 2 - 1872 / 2,
        0,
    )?;
    // Nothing darker than the grey, and the outline reaches it.
    eq(mark.grey.iter().all(|&g| g >= GREY), true)?;
    eq(mark.grey.contains(&GREY), true)?;
    // Empty: the middle of the body is paper.
    let body = Rect::new(MARK.x + ink.x + 14, TOP + 14, ink.w - 28 - 14, ink.h - 28);
    eq(image.crop(body).ink(), None)
}

/// The notice is in the pop-up's frame: a 4 px outline, and a 16 px shadow at the right and below
/// that starts 16 px in, with nothing else on the screen.
pub fn the_notice_is_in_the_pop_up_frame() -> Result<(), String> {
    let (_, _, image) = screen(Some(SINCE_TEXT));
    let Rect { x, y, w, h } = FRAME;
    eq(image.ink(), Some(Rect::new(x, y, w + 16, h + 16)))?;
    let black = |r: Rect| image.crop(r).grey.iter().all(|&g| g == 0);
    for edge in [
        Rect::new(x, y, w, 4),
        Rect::new(x, y, 4, h),
        Rect::new(x + w, y + 16, 16, h),
        Rect::new(x + 16, y + h, w, 16),
    ] {
        eq(black(edge), true)?;
    }
    // Inside the outline is paper, and so are the two corners the shadow leaves.
    eq(image.crop(Rect::new(x + 4, y + 4, w - 8, 88)).ink(), None)?;
    eq(image.crop(Rect::new(x + w, y, 16, 16)).ink(), None)?;
    eq(image.crop(Rect::new(x, y + h, 16, 16)).ink(), None)
}

/// The words are black, centred, and as wide as their styles set them.
pub fn the_words_are_centred_in_their_styles() -> Result<(), String> {
    let (_, app, image) = screen(Some(SINCE_TEXT));
    let (heading, width) = centred(&image, HEADING)?;
    eq(heading.abs() <= 6, true)?;
    // Headline: bold serif, 85 px.
    let said = app.headline_width("Battery empty");
    eq((f32::from(width) - said).abs() <= 6.0, true)?;
    let (plug, plug_width) = centred(&image, INSTRUCTION)?;
    eq(plug.abs() <= 6, true)?;
    eq(plug_width > 200, true)?;
    let (since, since_width) = centred(&image, SINCE)?;
    eq(since.abs() <= 6, true)?;
    let said = app.body_secondary_width(SINCE_TEXT);
    eq((f32::from(since_width) - said).abs() <= 6.0, true)?;
    // The text is ink, not grey: only the mark is light.
    eq(image.crop(HEADING).grey.contains(&0), true)?;
    eq(image.crop(SINCE).grey.contains(&0), true)
}

/// With no time the screen is the same without it: nothing else moves when it comes.
pub fn the_time_comes_alone() -> Result<(), String> {
    let (_, _, without) = screen(None);
    let (_, _, with) = screen(Some(SINCE_TEXT));
    eq(without.crop(SINCE).ink(), None)?;
    let changed = with.changed_from(&without).ok_or("the time drew nothing")?;
    eq(SINCE.holds(changed), true)?;
    // The rest of the screen is the same pixels.
    let above = Rect::new(0, 0, 1872, SINCE.y);
    eq(with.crop(above), without.crop(above))
}

/// The words come from the pack in use.
pub fn the_words_come_from_the_pack() -> Result<(), String> {
    use ui::strings::Key;
    let mut strings: Vec<Option<&str>> = vec![None; Key::PackBatterySince as usize + 1];
    strings[Key::PackBatteryEmpty as usize] = Some("Batterie vide");
    strings[Key::PackBatteryPlugIn as usize] = Some("Branchez maintenant");
    let bytes = localepack::pack("xx", "test", &[], &strings).map_err(|e| format!("{e:?}"))?;
    let pack = localepack::parse(&bytes).map_err(|e| format!("{e:?}"))?;
    let (surface, app) = show(View::Dashboard);
    ui::battery_empty::show(&app, pack.strings(), None);
    let image = page(&surface);
    let (_, width) = centred(&image, HEADING)?;
    let said = app.headline_width("Batterie vide");
    if (f32::from(width) - said).abs() > 12.0 {
        return Err(format!(
            "the heading is {width} px wide and Headline says {said}, pack strings: {}",
            pack.strings().is_some()
        ));
    }
    let (_, english) = centred(&screen(None).2, HEADING)?;
    if width == english {
        return Err(format!(
            "both headings are {width} px, pack strings: {}",
            pack.strings().is_some()
        ));
    }
    Ok(())
}

/// No control, no cut and no reaction to a touch: nothing on it takes a press.
pub fn taps_do_nothing() -> Result<(), String> {
    let (surface, app, before) = screen(Some(SINCE_TEXT));
    let taps = taps_of(&app);
    eq(ui::controls(&app).len(), 0)?;
    eq(ui::cuts(&app).len(), 0)?;
    for (x, y) in [(936, 702), (936, 534), (10, 10), (1860, 1390), (940, 870)] {
        surface.press(x, y);
        eq(page(&surface) == before, true)?;
        surface.release(x, y);
        eq(page(&surface) == before, true)?;
    }
    eq(taps.borrow().len(), 0)
}

/// Back to the view that was showing, it is the same frame as before.
pub fn leaving_restores_the_view() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::gallery::show(&app, View::Dashboard);
    let before = page(&surface);
    ui::battery_empty::show(&app, None, Some(SINCE_TEXT));
    eq(page(&surface) == before, false)?;
    app.set_view(View::Dashboard);
    eq(page(&surface) == before, true)
}

/// The screen is a whole screen: it draws over every pixel of the page it replaces.
pub fn it_covers_the_dashboard() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::gallery::show(&app, View::Dashboard);
    let dashboard = page(&surface);
    ui::battery_empty::show(&app, None, Some(SINCE_TEXT));
    let image = page(&surface);
    let ink = image.ink().ok_or("blank")?;
    eq(SCREEN.holds(ink), true)?;
    // Nothing of the dashboard is left: what both have in common is paper.
    let both = (0..image.grey.len())
        .filter(|&i| {
            image.grey[i] < 255 && dashboard.grey[i] < 255 && image.grey[i] == dashboard.grey[i]
        })
        .count();
    eq(both < 400, true)
}

/// The gallery shows it, with a sample time, on its own page.
pub fn the_gallery_has_the_screen_with_a_sample_time() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::gallery::show(&app, View::BatteryEmpty);
    let image = page(&surface);
    eq(image == screen(Some(SINCE_TEXT)).2, true)?;
    eq(
        ui::gallery::views()
            .iter()
            .any(|(n, v)| *n == "battery-empty" && *v == View::BatteryEmpty),
        true,
    )
}

/// Writes the screen with and without its time to target/tmp/battery-empty-*.png for people to
/// look at. No golden: the other cases check it.
pub fn the_screen_is_written_for_looking_at() -> Result<(), String> {
    for (name, since) in [("since", Some(SINCE_TEXT)), ("no-since", None)] {
        let image = screen(since).2;
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("battery-empty-{name}.png"));
        golden::write_png(&path, &image).map_err(|e| e.to_string())?;
    }
    Ok(())
}

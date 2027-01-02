use golden::{eq, golden};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{MARGIN, SPAN, STEP, cell, page, show, taps_of};

/// The nine slots of the overview layout, from the app's own `Grid`: two on top, three in the middle,
/// four at the bottom.
pub fn slots(app: &ui::App) -> Vec<Rect> {
    (0..ui::slots::SLOTS)
        .map(|slot| ui::slots::rect(app, slot))
        .collect()
}

/// The slots in pixels: 1184 x 152 and 560 x 152 at y 32, three of 560 x 836 at y 248, four of
/// 404 x 224 at y 1148.
pub fn the_slots_have_these_places() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let top = [
        Rect::new(MARGIN, MARGIN, 1184, 152),
        Rect::new(MARGIN + 2 * STEP, MARGIN, SPAN, 152),
    ];
    let middle = |k: u16| Rect::new(MARGIN + k * STEP, 248, SPAN, 836);
    let bottom = |k: u16| Rect::new(MARGIN + k * 468, 1148, 404, 224);
    let mut places = top.to_vec();
    places.extend([middle(0), middle(1), middle(2)]);
    places.extend([bottom(0), bottom(1), bottom(2), bottom(3)]);
    eq(slots(&app), places)
}

pub fn the_blocks_fill_the_screen() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let (g, s) = (app.global::<ui::Grid>(), app.global::<ui::Screen>());
    eq(g.get_top_y(), g.get_margin())?;
    eq(
        g.get_top_y() + g.get_top_height() + g.get_block_gap(),
        g.get_middle_y(),
    )?;
    eq(
        g.get_middle_y() + g.get_middle_height() + g.get_block_gap(),
        g.get_bottom_y(),
    )?;
    eq(
        g.get_bottom_y() + g.get_bottom_height() + g.get_margin(),
        s.get_height(),
    )?;
    // Multiples of 8, but the two heights the bottom row leaves over: only x and width are
    // constrained, so these are on the panel's 4.
    for v in [
        g.get_top_height(),
        g.get_middle_y(),
        g.get_bottom_height(),
        g.get_block_gap(),
    ] {
        eq(v % 8.0, 0.0)?;
    }
    for v in [g.get_middle_height(), g.get_bottom_y()] {
        eq(v % 4.0, 0.0)?;
    }
    let slots = slots(&app);
    let edge = s.get_width() - g.get_margin();
    eq(
        [slots[1], slots[4], slots[8]].map(|s| s.right() as f32),
        [edge; 3],
    )
}

/// `test-columns` is a test-only layout (one wide outline); `ui::layouts()` does not list it.
pub fn a_layout_is_picked_by_name() -> Result<(), String> {
    eq(ui::layouts(), &["overview"][..])?;
    let (surface, app) = show(View::Dashboard);
    let grid = page(&surface);
    app.show_layout("no-such-layout");
    // An unknown name shows the first.
    eq(&page(&surface), &grid)?;
    app.set_layout("test-columns".into());
    if page(&surface) == grid {
        return Err("a second layout drew the same page".into());
    }
    app.set_layout("overview".into());
    eq(&page(&surface), &grid)
}

/// View::ReachWidget is a fixture widget with a control at its left edge, in a slot whose reach
/// is 24 on every side.
pub fn a_slots_reach_reaches_the_edge_control() -> Result<(), String> {
    let (surface, app) = show(View::ReachWidget);
    let taps = taps_of(&app);
    let b = cell((SPAN, 836), 0);
    // Outside the widget, inside its slot's reach.
    surface.press(b.x - 12, b.y + b.h / 2);
    surface.release(b.x - 12, b.y + b.h / 2);
    eq(taps.borrow().clone(), vec!["edge".to_string()])
}

/// The overview's slots name their widgets by `App.widgets`, slot n by `widgets[n]`, in the
/// order of `protocol::overview`: top left to right, then middle, then bottom.
pub fn the_slots_take_their_widgets_in_protocol_order() -> Result<(), String> {
    use slint::Model;
    let (_surface, app) = show(View::Dashboard);
    let given: Vec<_> = app.get_widgets().iter().collect();
    eq(given, ui::slots::Layout::FRESH.widgets.to_vec())?;
    // A device that has seen no state says the same fresh layout.
    let mut kept = crate::Kept::new(&app);
    crate::say(&app, &ui::dashboard::Seen::default(), &mut kept);
    let given: Vec<_> = app.get_widgets().iter().collect();
    eq(given, ui::slots::Layout::FRESH.widgets.to_vec())?;
    let layout = include_str!("../../layouts/overview.slint");
    let field = |key: &str| -> Vec<String> {
        layout
            .lines()
            .filter_map(|l| l.trim().strip_prefix(key)?.strip_suffix(';'))
            .map(String::from)
            .collect()
    };
    let indexes = (0..9)
        .map(|n| format!("root.widgets[{n}]"))
        .collect::<Vec<_>>();
    eq(field("widget: "), indexes)
}

/// The state's slots with `widgets` placed in them, from the sample home's widgets.
fn placed(
    widgets: &[(protocol::SlotId, protocol::Widget<'static>)],
) -> protocol::DashState<'static> {
    let mut state = ui::dashboard::sample_state();
    state.slots = widgets
        .iter()
        .map(|&(id, widget)| protocol::Slot { id, widget })
        .collect::<Vec<_>>()
        .into();
    state
}

fn the_sample_widgets() -> (protocol::Widget<'static>, protocol::Widget<'static>) {
    let state = ui::dashboard::sample_state();
    let mut slots = state.slots.iter();
    (slots.next().unwrap().widget, slots.next().unwrap().widget)
}

fn kinds_after(state: &protocol::DashState<'_>) -> Vec<ui::WidgetKind> {
    use slint::Model;
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let seen = crate::clock::seen(state, 0);
    crate::say(&app, &seen, &mut kept);
    app.get_widgets().iter().collect()
}

/// A bottom slot draws the actions widget with the buttons this build knows; a middle slot
/// does not draw it, and a state without it takes the buttons away.
pub fn a_bottom_slot_draws_the_buttons_the_state_lists() -> Result<(), String> {
    use protocol::overview::{BOTTOM_2, MIDDLE_1, TOP_1};
    use protocol::{Action, Widget};
    use slint::Model;
    const LISTED: [Action; 3] = [Action::Cook, Action::Unknown, Action::Cook];
    let actions = Widget::Actions(LISTED[..].into());
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let state = placed(&[(BOTTOM_2, actions), (MIDDLE_1, actions)]);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    let kinds: Vec<_> = app.get_widgets().iter().collect();
    eq(
        (kinds[6], kinds[2]),
        (ui::WidgetKind::Actions, ui::WidgetKind::None),
    )?;
    // Two Cook buttons, none for the kind this build does not know.
    eq(ui::controls(&app).len(), 2)?;
    let (clock, _) = the_sample_widgets();
    let state = placed(&[(TOP_1, clock)]);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    eq(ui::controls(&app).len(), 0)
}

/// A tapped switch asks for its other state, and shows it and takes no press until the request
/// ends: then it shows the state's own again, which the add-on has changed or has not.
pub fn a_tapped_switch_shows_the_state_asked_for_until_its_request_ends() -> Result<(), String> {
    use protocol::overview::BOTTOM_2;
    use protocol::{Action, RequestKind, Switch, SwitchIcon, Widget};
    const SWITCH: Action = Action::Switch(Switch {
        id: 7,
        icon: SwitchIcon::Bulb,
        on: false,
        name: "Backyard",
    });
    // The switch is the second button drawn: the kind not known has none.
    const LISTED: [Action; 3] = [Action::Cook, Action::Unknown, SWITCH];
    let state = placed(&[(BOTTOM_2, Widget::Actions(LISTED[..].into()))]);
    let (surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let mut switches = ui::actions_widget::Shown::new(&app);
    let seen = crate::clock::seen(&state, 0);
    crate::say(&app, &seen, &mut kept);
    let requested = std::cell::RefCell::new(Vec::new());
    let look = |switches: &mut ui::actions_widget::Shown| {
        let asked = switches.asked();
        switches.update(&mut |kind| {
            requested.borrow_mut().push(kind);
            true
        });
        switches.apply(&app);
        asked
    };
    look(&mut switches);
    let button = ui::controls(&app)[1];
    // Inside the circle, over its icon: ink when the switch shows on. And the controls there are.
    let shows = || {
        let drawn = button.drawn;
        let at = (u32::from(drawn.x + drawn.w / 2), u32::from(drawn.y + 22));
        let on = page(&surface).at(at.0, at.1) == 0;
        (on, ui::controls(&app).len())
    };
    eq(shows(), (false, 2))?;

    let middle = button.tap;
    let (x, y) = (middle.x + middle.w / 2, middle.y + middle.h / 2);
    surface.press(x, y);
    surface.release(x, y);
    eq(look(&mut switches), true)?;
    let on = RequestKind::SetSwitch { id: 7, on: true };
    eq(requested.borrow().clone(), vec![on])?;
    eq(shows(), (true, 1))?;

    eq(switches.ended(on), true)?;
    look(&mut switches);
    eq(shows(), (false, 2))
}

/// Of two set points − and + change the one whose half of the card was tapped, and neither
/// before. The card asks for a change at once, and for what the taps have come to since when
/// that request ends; a change that failed drops them.
pub fn the_thermostat_s_taps_ask_for_one_change_at_a_time() -> Result<(), String> {
    use protocol::overview::BOTTOM_1;
    use protocol::{
        RequestKind, Setpoint, Temperature, TemperatureScale, Thermostat, ThermostatState, Widget,
    };
    let card = Thermostat {
        temperature: Some(Temperature(700)),
        scale_low: Temperature(600),
        scale_high: Temperature(800),
        heat_setpoint: Some(Temperature(675)),
        cool_setpoint: Some(Temperature(740)),
        state: ThermostatState::Idle,
        readings: [].as_slice().into(),
    };
    let state = placed(&[(BOTTOM_1, Widget::Thermostat(card))]);
    let (surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let mut taps = ui::thermostat_widget::Shown::new(&app);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    let requested = std::cell::RefCell::new(Vec::new());
    let slot = slots(&app)[5];
    // A tap at a place in the slot, and the poll after it.
    let tap = |taps: &mut ui::thermostat_widget::Shown, x: u16, y: u16| {
        surface.press(slot.x + x, slot.y + y);
        surface.release(slot.x + x, slot.y + y);
        taps.asked();
        let card = ui::slots::thermostat(&state);
        taps.update(card.as_ref(), TemperatureScale::Fahrenheit, &mut |kind| {
            requested.borrow_mut().push(kind);
            true
        });
        taps.apply(&app);
    };
    let heat = |tenths| RequestKind::SetThermostat {
        setpoint: Setpoint::Heat,
        temperature: Temperature(tenths),
        unit: TemperatureScale::Fahrenheit,
    };
    let (minus, plus, left_half) = ((14, 173), (390, 173), (140, 200));
    tap(&mut taps, plus.0, plus.1);
    eq(requested.borrow().len(), 0)?;
    // Up from 67.5 is 68, and 69 waits for 68's request.
    tap(&mut taps, left_half.0, left_half.1);
    tap(&mut taps, plus.0, plus.1);
    tap(&mut taps, plus.0, plus.1);
    eq(requested.borrow().clone(), vec![heat(680)])?;
    eq(taps.ended(heat(680), true), true)?;
    tap(&mut taps, minus.0, minus.1);
    eq(requested.borrow().clone(), vec![heat(680), heat(680)])?;
    // The second, for 68 again after the −, fails: the + after it is dropped with it.
    tap(&mut taps, plus.0, plus.1);
    eq(taps.ended(heat(680), false), true)?;
    tap(&mut taps, left_half.0, left_half.1);
    eq(requested.borrow().len(), 2)
}

/// A showcase with no title: nothing where its picture goes, at the slot's right, the caption
/// from the picture's left edge and the note ending at its right edge. With a title the row
/// stands under the title's lines, of which there are at most two.
pub fn a_showcase_s_words_stand_under_its_picture() -> Result<(), String> {
    use protocol::overview::MIDDLE_3;
    use protocol::{PictureId, Showcase, Widget};
    let (surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let slot = slots(&app)[4];
    let mut look = |width, height, title, caption, note| {
        let showcase = Showcase {
            picture: PictureId(1),
            width,
            height,
            title,
            caption,
            note,
        };
        let state = placed(&[(MIDDLE_3, Widget::Showcase(showcase))]);
        crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
        page(&surface).crop(slot)
    };
    let book = look(
        504,
        756,
        "",
        "\u{2605}\u{2605}\u{2605}\u{2bea}\u{2606}",
        "Read 2026",
    );
    eq(book.crop(Rect::new(0, 0, slot.w, 756 + 16)).ink(), None)?;
    let row = book.ink().ok_or("a book draws no words")?;
    let left = slot.w - 504;
    let sides = (left..=left + 8).contains(&row.x) && (slot.w - 8..=slot.w).contains(&row.right());
    if !sides || row.bottom() > slot.h {
        return Err(format!("the book's row is drawn at {row:?}"));
    }
    // The picture leaves three rows. The row under a title of one line ends a line above the
    // slot's end, and under two lines or more at it.
    let last_line = Rect::new(0, slot.h - 48, slot.w, 48);
    let mut under = |title| {
        look(560, 652, title, "Hokusai, 1831", "")
            .crop(last_line)
            .ink()
    };
    eq(under("The Great Wave").is_some(), false)?;
    let long = "Under the Wave off Kanagawa, from the series Thirty-six Views of Mount Fuji, a \
                print that is known by a much shorter name";
    eq(under(long).is_some(), true)
}

/// A picture that is not held is asked for once, and painted pixel for pixel at its slot's right
/// once the link has filled it in, where it is also held for the cache. Another view paints none.
pub fn a_showcase_s_picture_is_asked_for_and_painted() -> Result<(), String> {
    use protocol::overview::MIDDLE_3;
    use protocol::{Picture, PictureId, RequestKind, Showcase, Widget};
    let (surface, app) = Surface::tracking(E1003, ui::app);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    let mut kept = crate::Kept::new(&app);
    let slot = slots(&app)[4];
    let id = PictureId(7);
    let showcase = Showcase {
        picture: id,
        width: 8,
        height: 4,
        title: "",
        caption: "",
        note: "",
    };
    let state = placed(&[(MIDDLE_3, Widget::Showcase(showcase))]);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    let mut shown = ui::showcase_widget::Shown::new();
    let wanted = ui::showcase_widget::showcase(Some(&state));
    let asked = std::cell::RefCell::new(Vec::new());
    let mut request = |kind| {
        asked.borrow_mut().push(kind);
        true
    };
    eq(shown.update(wanted, true, |_, _| {}, &mut request), false)?;
    shown.update(wanted, false, |_, _| {}, &mut request);
    eq(asked.borrow().clone(), vec![RequestKind::Picture { id }])?;
    surface.settle();

    // Levels 0, 15, 5 and 10, twice a row.
    let rows = [[0x0f, 0x5a, 0x0f, 0x5a]; 4].concat();
    let pixels = miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6);
    ui::showcase_widget::fill(&Picture {
        id,
        width: 8,
        height: 4,
        pixels: pixels.as_slice().into(),
    });
    shown.ended(RequestKind::Picture { id });
    eq(shown.update(wanted, false, |_, _| {}, &mut request), true)?;
    shown.apply(&app);
    // Slint draws the picture's place again, though nothing it draws there has changed.
    let place = Rect::new(slot.x + slot.w - 8, slot.y, 8, 4);
    let (left, right) = (u32::from(slot.w) - 8, u32::from(slot.w));
    let again = surface.render_changed(&Zones::default());
    eq(again.iter().any(|(area, _)| area.holds(place)), true)?;
    let drawn = page(&surface).crop(slot);
    let last_row: Vec<u8> = (left..right).map(|x| drawn.at(x, 3)).collect();
    eq(last_row, vec![0, 255, 85, 170, 0, 255, 85, 170])?;
    eq((drawn.at(left - 1, 3), drawn.at(left, 4)), (255, 255))?;
    let held = ui::showcase_widget::held();
    eq(
        held.frame().map(|held| (held.etag, held.frame.len())),
        Some((7, 24)),
    )?;
    app.set_view(View::Controls);
    eq(page(&surface).crop(slot).at(left, 3) == 0, false)
}

/// A recipe's photo is asked for and painted in the recipe page's side column, where the third
/// middle slot is and under any timer's row, in the buffer the dashboard's picture had. That one then comes back from
/// the cache with no request.
pub fn a_recipe_s_photo_takes_the_buffer_and_the_cache_gives_the_showcase_s_back()
-> Result<(), String> {
    use protocol::{Picture, PictureId, RequestKind};
    use ui::showcase_widget::{Place, Shown};
    let (surface, app) = show(View::RecipePage);
    let slot = slots(&app)[4];
    let mut shown = Shown::new();
    let asked = std::cell::RefCell::new(Vec::new());
    let mut request = |kind| {
        asked.borrow_mut().push(kind);
        true
    };
    let id = PictureId(21);
    let photo = Some((id, Place::Recipe));
    shown.update(photo, false, |_, _| {}, &mut request);
    eq(asked.borrow().clone(), vec![RequestKind::Picture { id }])?;
    // Levels 0, 15, 5 and 10, twice a row: taller than a timer's row.
    let rows = [[0x0f, 0x5a, 0x0f, 0x5a]; 260].concat();
    let pixels = miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6);
    ui::showcase_widget::fill(&Picture {
        id,
        width: 8,
        height: 260,
        pixels: pixels.as_slice().into(),
    });
    shown.ended(RequestKind::Picture { id });
    eq(shown.update(photo, false, |_, _| {}, &mut request), true)?;
    shown.apply(&app);
    let row = |y| {
        let drawn = page(&surface).crop(slot);
        (0..8).map(|x| drawn.at(x, y)).collect::<Vec<u8>>()
    };
    let painted = vec![0, 255, 85, 170, 0, 255, 85, 170];
    eq((row(0), row(259)), (painted.clone(), painted.clone()))?;
    // A timer's row covers the photo and moves none of it.
    let timers = slint::VecModel::from(vec![ui::TimerRow::default()]);
    app.global::<ui::TimerRows>()
        .set_rows(slint::ModelRc::new(timers));
    eq((row(0), row(259)), (vec![255; 8], painted))?;
    app.global::<ui::TimerRows>().set_rows(Default::default());

    // The dashboard's picture as the cache holds it: its id, width and height, and a row.
    let cached = [&22u32.to_le_bytes()[..], &[2, 0, 1, 0, 0x0f]].concat();
    let load = |_, into: &mut Vec<u8>| {
        into.clear();
        into.extend_from_slice(&cached);
    };
    let cover = Some((PictureId(22), Place::Slot(4)));
    eq(shown.update(cover, false, load, &mut request), true)?;
    eq(asked.borrow().len(), 1)?;
    let held = ui::showcase_widget::held();
    eq(held.frame().map(|held| held.etag), Some(22))
}

/// Each slot draws the kind the state puts there; the slots it leaves out are empty.
pub fn the_state_names_each_slots_widget() -> Result<(), String> {
    use protocol::overview::{TOP_1, TOP_2};
    use ui::WidgetKind::{Clock, None as N, Weather};
    let (clock, weather) = the_sample_widgets();
    let both = placed(&[(TOP_1, clock), (TOP_2, weather)]);
    eq(
        kinds_after(&both),
        vec![Clock, Weather, N, N, N, N, N, N, N],
    )?;
    // No weather: Top 2 is empty. The clock alone is the same.
    let clock_only = placed(&[(TOP_1, clock)]);
    eq(
        kinds_after(&clock_only),
        vec![Clock, N, N, N, N, N, N, N, N],
    )?;
    // An unknown kind leaves its slot empty.
    let unknown = placed(&[(TOP_1, clock), (TOP_2, protocol::Widget::Unknown)]);
    eq(kinds_after(&unknown), vec![Clock, N, N, N, N, N, N, N, N])?;
    // The weather in Middle 2, which cannot draw it, leaves Middle 2 empty, and Top 2 is empty
    // because the weather is not there.
    let misplaced = placed(&[(TOP_1, clock), (protocol::overview::MIDDLE_2, weather)]);
    eq(kinds_after(&misplaced), vec![Clock, N, N, N, N, N, N, N, N])?;
    // A layout other than the overview is not placed by the overview's slot numbers.
    let mut other = placed(&[(TOP_1, clock), (TOP_2, weather)]);
    other.layout = protocol::LayoutId(1);
    eq(kinds_after(&other), vec![N; 9])
}

/// Showing the same state again changes no row, so nothing is redrawn.
pub fn the_same_state_twice_changes_no_row() -> Result<(), String> {
    let (tracking, app) = render::Surface::tracking(E1003, ui::app);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    tracking.settle();
    let mut kept = crate::Kept::new(&app);
    let state = ui::dashboard::sample_state();
    let seen = crate::clock::seen(&state, 9 * 60 + 41);
    crate::say(&app, &seen, &mut kept);
    tracking.settle();
    tracking.render_changed(&Zones::default());
    crate::say(&app, &seen, &mut kept);
    eq(tracking.render_changed(&Zones::default()).len(), 0)
}

/// A request that failed shows its toast on the bottom slots' row, in the pop-up frame, and hiding it
/// leaves the dashboard as it was. A request that was done, or that no tap made, has none.
pub fn a_failed_request_shows_a_toast_over_the_bottom_slots() -> Result<(), String> {
    use protocol::{PictureId, RequestKind, RequestResult};
    let (surface, app) = show(View::Dashboard);
    ui::dashboard::Sample::new(&app).show(&app, ui::dashboard::SAMPLE_MINUTE);
    let set = RequestKind::SetTodo { id: 1, done: true };
    eq(
        ui::toast::words(set, Some(RequestResult::Done)).is_none(),
        true,
    )?;
    let picture = RequestKind::Picture { id: PictureId(1) };
    eq(ui::toast::words(picture, None).is_none(), true)?;

    let before = page(&surface);
    let words = ui::toast::words(set, None).ok_or("no toast")?;
    ui::toast::show(&app, None, &words);
    let shown = page(&surface);
    // The middle half of the row: the toast, and not the widgets it is drawn over.
    golden!(shown.crop(Rect::new(468, 1136, 936, 268)), "toast")?;
    let changed = shown.changed_from(&before).ok_or("nothing drawn")?;
    // Centred on the panel's 4-px columns, with the shadow at its right and below it.
    let (left, right) = (changed.x, 1872 - changed.x - changed.w + 16);
    // The box's middle is the bottom row's, 1148 + 224 / 2.
    eq(
        (changed.y + 56, changed.h, left.abs_diff(right) <= 4),
        (1260, 112 + 16, true),
    )?;
    ui::toast::hide(&app);
    eq(page(&surface).changed_from(&before), None)
}

pub fn dashboard_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::dashboard::Sample::new(&app).show(&app, ui::dashboard::SAMPLE_MINUTE);
    // As the panel draws it, the digits black and white.
    let cut = ui::cuts(&app);
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    golden!(golden::Image::of(&surface.render(&zones)), "dashboard")
}

/// Measuring text leaves the screen as it was and Slint with nothing to draw.
pub fn measuring_dirties_nothing() -> Result<(), String> {
    let (tracking, app) = Surface::tracking(E1003, ui::app);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    tracking.settle();
    let advances = app.measure_clock_digits();
    app.display_width("10:08");
    eq(tracking.render_changed(&Zones::default()).len(), 0)?;
    // The ten digits are measured, and 8 is the widest.
    let widest = advances.0.iter().cloned().fold(0.0, f32::max);
    eq(advances.0[8], widest)
}

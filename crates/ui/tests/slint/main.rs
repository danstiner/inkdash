mod battery;
mod battery_empty;
mod buttons;
mod calendar;
mod calendar_page;
mod checkbox;
mod clock;
mod controls;
mod cookbook;
mod cooking_frame;
mod cuts;
mod dashboard;
mod four_bits;
mod glyphs;
mod icons;
mod looks;
mod measure;
mod navigation;
mod offline;
mod reach;
mod recipe;
mod runner;
mod text;
mod timers;
mod todo;
mod tokens;
mod touch;
mod update_notice;
mod weather;
mod weather_page;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use golden::{Case, Image, eq};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;

const GOLDENS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens");

fn show(view: ui::View) -> (Surface, ui::App) {
    let (surface, app) = Surface::new(E1003, ui::app);
    app.set_view(view);
    app.show().unwrap();
    (surface, app)
}

fn page(surface: &Surface) -> Image {
    Image::of(&surface.render(&Zones::default()))
}

/// The names `App.tapped` was called with.
fn taps_of(app: &ui::App) -> Rc<RefCell<Vec<String>>> {
    let taps = Rc::new(RefCell::new(Vec::new()));
    let log = taps.clone();
    app.on_tapped(move |name| log.borrow_mut().push(name.to_string()));
    taps
}

/// What the dashboard keeps between says: the clock's widest times, the weather's texts and the
/// calendars' lines.
struct Kept {
    widest: ui::clock::Widest,
    weather: ui::weather_widget::Shown,
    calendars: ui::calendar_widget::Shown,
    timers: ui::timers_widget::Shown,
}

impl Kept {
    fn new(app: &ui::App) -> Kept {
        Kept {
            widest: ui::clock::Widest::new(app.measure_clock_digits()),
            weather: ui::weather_widget::Shown::new(),
            calendars: ui::calendar_widget::Shown::new(app, None),
            timers: ui::timers_widget::Shown::new(app),
        }
    }
}

/// Says what `seen` has on the dashboard, as the firmware does.
fn say(app: &ui::App, seen: &ui::dashboard::Seen, kept: &mut Kept) {
    ui::dashboard::show(
        app,
        seen,
        &mut kept.widest,
        &mut kept.weather,
        &mut kept.calendars,
    );
    let layout = ui::slots::Layout::of(seen.state);
    kept.timers
        .update(seen, layout.has_timers(), None, &mut |_| false);
    kept.timers.apply(app);
}

/// A press: the bounds of what it changed on the page, and `within` before it and during it.
struct Press {
    changed: Rect,
    normal: Image,
    look: Image,
}

/// Presses `at` on `view`: only pixels inside `within` may change, the pressed look drawn with
/// `within` as a cut zone must be black and white, and the release must restore the frame and
/// fire `tapped(name)` once. The look is no golden: the caller checks it, and it is written to
/// target/tmp/pressed-<name>.png for people to look at.
fn pressed(view: ui::View, name: &str, at: (u16, u16), within: Rect) -> Result<Press, String> {
    pressed_in(|| show(view), name, at, within)
}

/// `pressed` on the page `make` shows.
fn pressed_in(
    make: impl FnOnce() -> (Surface, ui::App),
    name: &str,
    at: (u16, u16),
    within: Rect,
) -> Result<Press, String> {
    let (surface, app) = make();
    let (taps, before) = (taps_of(&app), page(&surface));
    surface.press(at.0, at.1);
    let cut = [within];
    let down = Image::of(&surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    }));
    let changed = down
        .changed_from(&before)
        .ok_or("the press changed nothing")?;
    let look = down.crop(within);
    eq(
        (
            within.holds(changed),
            look.is_black_and_white(),
            taps.borrow().len(),
        ),
        (true, true, 0),
    )?;
    let seen = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pressed-{name}.png"));
    golden::write_png(&seen, &look).map_err(|e| e.to_string())?;
    surface.release(at.0, at.1);
    eq(&page(&surface), &before)?;
    eq(taps.borrow().clone(), vec![name.to_string()])?;
    Ok(Press {
        changed,
        normal: before.crop(within),
        look,
    })
}

/// `part` of the pressed look is filled: its corners are ink, more than half of it is ink, and
/// its paper has the bounds its ink had before the press, give or take 2 px.
fn filled(press: &Press, part: Rect) -> Result<(), String> {
    let look = press.look.crop(part);
    let corners = [
        (0, 0),
        (part.w - 1, 0),
        (0, part.h - 1),
        (part.w - 1, part.h - 1),
    ];
    eq(corners.map(|(x, y)| look.at(x.into(), y.into())), [0; 4])?;
    let inked = look.grey.iter().filter(|&&g| g == 0).count();
    if inked * 2 <= look.grey.len() {
        return Err("less than half of it is ink".into());
    }
    let inverse = Image {
        grey: look.grey.iter().map(|g| 255 - g).collect(),
        ..look
    };
    let paper = inverse.ink().ok_or("no paper in the pressed look")?;
    let ink = press
        .normal
        .crop(part)
        .ink()
        .ok_or("no ink before the press")?;
    let near = |a: u16, b: u16| a.abs_diff(b) <= 2;
    if near(paper.x, ink.x) && near(paper.y, ink.y) && near(paper.w, ink.w) && near(paper.h, ink.h)
    {
        Ok(())
    } else {
        Err(format!("paper {paper:?}, ink was {ink:?}"))
    }
}

/// `r` of `view`, not pressed, drawn with `r` as a cut zone.
fn cut_look(view: ui::View, r: Rect) -> Image {
    let (surface, _app) = show(view);
    let cut = [r];
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    Image::of(&surface.render(&zones)).crop(r)
}

/// The grid, as `Grid` has it: the margin, a column of four spans, and the step to the next.
/// `the_grid_is_what_the_tests_assume` holds them to the tokens.
const MARGIN: u16 = 32;
const SPAN: u16 = 560;
const STEP: u16 = 624;

/// Shows a `sized-*` view with `App.probe-width` and `probe-height` set to `size`.
fn sized(view: ui::View, size: (u16, u16)) -> (Surface, ui::App) {
    let (surface, app) = show(view);
    app.set_probe_width(size.0.into());
    app.set_probe_height(size.1.into());
    (surface, app)
}

/// Box k of a `sized-*` view: the boxes are in a column, 48 apart.
fn cell(size: (u16, u16), k: u16) -> Rect {
    Rect::new(MARGIN, MARGIN + k * (size.1 + 48), size.0, size.1)
}

/// The ink of `p` inside `r`, in `p`'s px.
fn ink_in(p: &Image, r: Rect) -> Option<Rect> {
    let ink = p.crop(r).ink()?;
    Some(Rect::new(r.x + ink.x, r.y + ink.y, ink.w, ink.h))
}

/// The ink in `b`, relative to it. An error when there is ink within 9 px outside `b`.
fn ink_inside(p: &Image, b: Rect) -> Result<Rect, String> {
    let wide = Rect::new(b.x - 9, b.y - 9, b.w + 18, b.h + 18);
    let ink = p.crop(wide).ink().ok_or("nothing is drawn")?;
    let at = Rect::new(wide.x + ink.x, wide.y + ink.y, ink.w, ink.h);
    if !b.holds(at) {
        return Err(format!("ink {at:?} leaves its box {b:?}"));
    }
    Ok(Rect::new(at.x - b.x, at.y - b.y, at.w, at.h))
}

/// Presses and releases the last pixel of `r`.
fn tap_last(surface: &Surface, r: Rect) {
    let (x, y) = (r.right() - 1, r.bottom() - 1);
    surface.press(x, y);
    surface.release(x, y);
}

fn centre(r: Rect) -> (u16, u16) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn whole(r: Rect) -> Rect {
    Rect::new(0, 0, r.w, r.h)
}

fn main() {
    ui::fonts::install().expect("before the first Surface");
    assert_eq!(
        ui::fonts::builds(),
        1,
        "install built more than one font collection"
    );
    golden::run(
        GOLDENS.as_ref(),
        vec![
            Case::new(
                "only_our_families_are_known",
                glyphs::only_our_families_are_known,
            ),
            Case::new(
                "a_character_no_font_has_draws_nothing",
                glyphs::a_character_no_font_has_draws_nothing,
            ),
            Case::new(
                "merged_symbols_and_letters_draw",
                glyphs::merged_symbols_and_letters_draw,
            ),
            Case::new(
                "a_cake_and_a_sun_with_a_selector_draw_in_both_families",
                glyphs::a_cake_and_a_sun_with_a_selector_draw_in_both_families,
            ),
            Case::new("text_is_antialiased", glyphs::text_is_antialiased),
            Case::new(
                "the_three_sans_weights_differ",
                glyphs::the_three_sans_weights_differ,
            ),
            Case::new(
                "each_size_is_drawn_at_its_own_size",
                glyphs::each_size_is_drawn_at_its_own_size,
            ),
            Case::new(
                "the_numerals_are_drawn_large",
                glyphs::the_numerals_are_drawn_large,
            ),
            Case::new(
                "a_zero_width_space_draws_nothing",
                glyphs::a_zero_width_space_draws_nothing,
            ),
            Case::new(
                "a_zero_width_space_lets_a_line_break",
                glyphs::a_zero_width_space_lets_a_line_break,
            ),
            Case::new(
                "the_plus_is_narrower_than_zens_own",
                glyphs::the_plus_is_narrower_than_zens_own,
            ),
            Case::new("shippori_kerns_to", glyphs::shippori_kerns_to),
            Case::new(
                "composed_letters_draw_in_the_sans",
                glyphs::composed_letters_draw_in_the_sans,
            ),
            Case::new(
                "a_hair_space_is_narrower_than_a_space_and_not_nothing",
                glyphs::a_hair_space_is_narrower_than_a_space_and_not_nothing,
            ),
            Case::new(
                "the_other_family_is_the_fallback_in_latin",
                glyphs::the_other_family_is_the_fallback_in_latin,
            ),
            Case::new(
                "greek_and_cyrillic_draw_nothing",
                glyphs::greek_and_cyrillic_draw_nothing,
            ),
            Case::new("type_golden", glyphs::type_golden),
            Case::new("controls_golden", controls::controls_golden),
            Case::new(
                "the_tokens_are_for_this_panel",
                tokens::the_tokens_are_for_this_panel,
            ),
            Case::new(
                "the_grid_divides_the_screen_evenly_and_is_what_the_tests_assume",
                tokens::the_grid_divides_the_screen_evenly_and_is_what_the_tests_assume,
            ),
            Case::new(
                "every_text_style_names_a_registered_font",
                tokens::every_text_style_names_a_registered_font,
            ),
            Case::new(
                "rules_are_exact_and_have_no_grey_edge",
                tokens::rules_are_exact_and_have_no_grey_edge,
            ),
            Case::new(
                "every_style_holds_its_ink",
                tokens::every_style_holds_its_ink,
            ),
            Case::new(
                "every_style_s_baseline_is_its_token",
                tokens::every_style_s_baseline_is_its_token,
            ),
            Case::new(
                "display_is_tracked_two_pixels_tighter",
                tokens::display_is_tracked_two_pixels_tighter,
            ),
            Case::new(
                "tokens_keep_their_relations",
                tokens::tokens_keep_their_relations,
            ),
            Case::new(
                "a_long_title_stays_in_its_row",
                text::a_long_title_stays_in_its_row,
            ),
            Case::new(
                "a_section_label_is_capitals",
                text::a_section_label_is_capitals,
            ),
            Case::new(
                "the_more_line_hides_at_zero",
                text::the_more_line_hides_at_zero,
            ),
            Case::new("every_icon_draws", icons::every_icon_draws),
            Case::new(
                "an_icon_is_its_token_size",
                icons::an_icon_is_its_token_size,
            ),
            Case::new(
                "an_icon_is_antialiased_and_takes_its_colour",
                icons::an_icon_is_antialiased_and_takes_its_colour,
            ),
            Case::new(
                "an_icon_stroke_scales_with_its_size",
                icons::an_icon_stroke_scales_with_its_size,
            ),
            Case::new("pressed_icon", buttons::pressed_icon),
            Case::new("pressed_text", buttons::pressed_text),
            Case::new("pressed_circles", buttons::pressed_circles),
            Case::new(
                "disabled_and_pending_buttons_ignore_presses",
                buttons::disabled_and_pending_buttons_ignore_presses,
            ),
            Case::new(
                "a_disabled_button_loses_its_outline",
                buttons::a_disabled_button_loses_its_outline,
            ),
            Case::new(
                "a_pending_button_looks_like_its_state",
                buttons::a_pending_button_looks_like_its_state,
            ),
            Case::new("buttons_fit_any_size", buttons::buttons_fit_any_size),
            Case::new(
                "a_small_button_keeps_the_touch_minimum",
                buttons::a_small_button_keeps_the_touch_minimum,
            ),
            Case::new(
                "a_small_circle_shrinks_to_its_box",
                buttons::a_small_circle_shrinks_to_its_box,
            ),
            Case::new(
                "a_text_button_keeps_its_label",
                buttons::a_text_button_keeps_its_label,
            ),
            Case::new("pressed_checkbox", checkbox::pressed_checkbox),
            Case::new(
                "pressed_checkbox_checked",
                checkbox::pressed_checkbox_checked,
            ),
            Case::new(
                "the_whole_row_takes_the_press",
                checkbox::the_whole_row_takes_the_press,
            ),
            Case::new(
                "the_box_is_smaller_than_the_row",
                checkbox::the_box_is_smaller_than_the_row,
            ),
            Case::new(
                "disabled_and_pending_rows_ignore_presses",
                checkbox::disabled_and_pending_rows_ignore_presses,
            ),
            Case::new(
                "a_long_task_stays_in_its_row",
                checkbox::a_long_task_stays_in_its_row,
            ),
            Case::new(
                "a_checkbox_row_fits_any_size",
                checkbox::a_checkbox_row_fits_any_size,
            ),
            Case::new(
                "the_tick_is_centred_in_its_box",
                checkbox::the_tick_is_centred_in_its_box,
            ),
            Case::new(
                "a_page_keeps_its_bounds_at_any_size",
                navigation::a_page_keeps_its_bounds_at_any_size,
            ),
            Case::new(
                "navigation_controls_fit_any_size",
                navigation::navigation_controls_fit_any_size,
            ),
            Case::new(
                "a_pager_hides_the_way_it_cannot_go",
                navigation::a_pager_hides_the_way_it_cannot_go,
            ),
            Case::new(
                "a_pager_at_its_end_does_not_fire",
                navigation::a_pager_at_its_end_does_not_fire,
            ),
            Case::new("pressed_close", navigation::pressed_close),
            Case::new("pressed_chevrons", navigation::pressed_chevrons),
            Case::new(
                "the_pager_pages_the_today_list",
                navigation::the_pager_pages_the_today_list,
            ),
            Case::new("pressed_back", navigation::pressed_back),
            Case::new(
                "a_press_fires_exactly_within_the_reach",
                reach::a_press_fires_exactly_within_the_reach,
            ),
            Case::new(
                "a_small_control_outside_a_layout_keeps_the_touch_square",
                reach::a_small_control_outside_a_layout_keeps_the_touch_square,
            ),
            Case::new(
                "neighbours_split_their_gap",
                reach::neighbours_split_their_gap,
            ),
            Case::new(
                "a_press_in_the_reach_looks_pressed_only_in_the_box",
                reach::a_press_in_the_reach_looks_pressed_only_in_the_box,
            ),
            Case::new(
                "the_slots_have_these_places",
                dashboard::the_slots_have_these_places,
            ),
            Case::new(
                "the_blocks_fill_the_screen",
                dashboard::the_blocks_fill_the_screen,
            ),
            Case::new(
                "a_layout_is_picked_by_name",
                dashboard::a_layout_is_picked_by_name,
            ),
            Case::new(
                "a_slots_reach_reaches_the_edge_control",
                dashboard::a_slots_reach_reaches_the_edge_control,
            ),
            Case::new(
                "the_block_holds_the_widest_hours_and_minutes",
                clock::the_block_holds_the_widest_hours_and_minutes,
            ),
            Case::new(
                "measuring_dirties_nothing",
                dashboard::measuring_dirties_nothing,
            ),
            Case::new("dashboard_golden", dashboard::dashboard_golden),
            Case::new(
                "a_tapped_switch_shows_the_state_asked_for_until_its_request_ends",
                dashboard::a_tapped_switch_shows_the_state_asked_for_until_its_request_ends,
            ),
            Case::new(
                "the_thermostat_s_taps_ask_for_one_change_at_a_time",
                dashboard::the_thermostat_s_taps_ask_for_one_change_at_a_time,
            ),
            Case::new(
                "a_failed_request_shows_a_toast_over_the_bottom_slots",
                dashboard::a_failed_request_shows_a_toast_over_the_bottom_slots,
            ),
            Case::new(
                "the_state_names_each_slots_widget",
                dashboard::the_state_names_each_slots_widget,
            ),
            Case::new(
                "the_same_state_twice_changes_no_row",
                dashboard::the_same_state_twice_changes_no_row,
            ),
            Case::new(
                "a_bottom_slot_draws_the_buttons_the_state_lists",
                dashboard::a_bottom_slot_draws_the_buttons_the_state_lists,
            ),
            Case::new(
                "a_showcase_s_words_stand_under_its_picture",
                dashboard::a_showcase_s_words_stand_under_its_picture,
            ),
            Case::new(
                "a_showcase_s_picture_is_asked_for_and_painted",
                dashboard::a_showcase_s_picture_is_asked_for_and_painted,
            ),
            Case::new(
                "a_recipe_s_photo_takes_the_buffer_and_the_cache_gives_the_showcase_s_back",
                dashboard::a_recipe_s_photo_takes_the_buffer_and_the_cache_gives_the_showcase_s_back,
            ),
            Case::new(
                "the_list_wraps_dates_what_is_overdue_and_pages_what_does_not_fit",
                todo::the_list_wraps_dates_what_is_overdue_and_pages_what_does_not_fit,
            ),
            Case::new(
                "a_tap_requests_the_item_and_its_row_waits_for_the_request_to_end",
                todo::a_tap_requests_the_item_and_its_row_waits_for_the_request_to_end,
            ),
            Case::new(
                "the_slots_take_their_widgets_in_protocol_order",
                dashboard::the_slots_take_their_widgets_in_protocol_order,
            ),
            Case::new(
                "the_digits_touch_the_slot_s_top_and_stay_inside_it",
                clock::the_digits_touch_the_slot_s_top_and_stay_inside_it,
            ),
            Case::new(
                "the_digits_are_black_and_white_and_the_names_are_not",
                clock::the_digits_are_black_and_white_and_the_names_are_not,
            ),
            Case::new(
                "the_names_sit_32_px_after_the_block",
                clock::the_names_sit_32_px_after_the_block,
            ),
            Case::new(
                "the_separator_does_not_move_as_the_minutes_change",
                clock::the_separator_does_not_move_as_the_minutes_change,
            ),
            Case::new(
                "the_hours_do_not_move_as_the_minutes_change",
                clock::the_hours_do_not_move_as_the_minutes_change,
            ),
            Case::new(
                "a_minute_redraws_only_the_minute_digits",
                clock::a_minute_redraws_only_the_minute_digits,
            ),
            Case::new(
                "the_names_stay_as_the_minutes_change",
                clock::the_names_stay_as_the_minutes_change,
            ),
            Case::new(
                "the_hours_end_at_the_separator_at_every_minute",
                clock::the_hours_end_at_the_separator_at_every_minute,
            ),
            Case::new(
                "the_names_do_not_move_when_the_digit_count_changes",
                clock::the_names_do_not_move_when_the_digit_count_changes,
            ),
            Case::new(
                "the_weekday_s_capitals_are_level_with_the_digits_cap_line",
                clock::the_weekday_s_capitals_are_level_with_the_digits_cap_line,
            ),
            Case::new(
                "the_date_s_baseline_is_48_px_under_the_weekday_s",
                clock::the_date_s_baseline_is_48_px_under_the_weekday_s,
            ),
            Case::new(
                "the_names_end_inside_the_slot",
                clock::the_names_end_inside_the_slot,
            ),
            Case::new(
                "a_device_not_set_up_draws_nothing_in_top_1",
                clock::a_device_not_set_up_draws_nothing_in_top_1,
            ),
            Case::new(
                "top_1_shows_the_clock_top_2_the_weather_and_the_rest_nothing",
                clock::top_1_shows_the_clock_top_2_the_weather_and_the_rest_nothing,
            ),
            Case::new(
                "a_new_day_redraws_only_the_clock_the_weather_and_the_calendar",
                clock::a_new_day_redraws_only_the_clock_the_weather_and_the_calendar,
            ),
            Case::new(
                "the_clock_s_boxes_stay_clear_of_the_other_slots",
                clock::the_clock_s_boxes_stay_clear_of_the_other_slots,
            ),
            Case::new(
                "an_hour_of_minutes_is_sixty_du_updates",
                clock::an_hour_of_minutes_is_sixty_du_updates,
            ),
            Case::new(
                "a_minute_that_changes_the_width_is_still_du",
                clock::a_minute_that_changes_the_width_is_still_du,
            ),
            Case::new(
                "midnight_is_du_over_the_digits_and_gc16_over_the_names",
                clock::midnight_is_du_over_the_digits_and_gc16_over_the_names,
            ),
            Case::new(
                "ten_o_clock_is_one_du_update_and_leaves_no_grey_in_the_cut",
                clock::ten_o_clock_is_one_du_update_and_leaves_no_grey_in_the_cut,
            ),
            Case::new(
                "the_frame_after_many_minutes_equals_a_fresh_render",
                clock::the_frame_after_many_minutes_equals_a_fresh_render,
            ),
            Case::new(
                "the_mark_under_the_date_comes_and_goes_as_one_small_update",
                offline::the_mark_under_the_date_comes_and_goes_as_one_small_update,
            ),
            Case::new(
                "a_minute_and_the_mark_are_two_updates",
                offline::a_minute_and_the_mark_are_two_updates,
            ),
            Case::new(
                "the_mark_keeps_a_gap_wider_than_two_ink_bleeds_from_the_time",
                offline::the_mark_keeps_a_gap_wider_than_two_ink_bleeds_from_the_time,
            ),
            Case::new(
                "without_a_clock_the_mark_is_an_icon_in_the_margin_s_tray",
                offline::without_a_clock_the_mark_is_an_icon_in_the_margin_s_tray,
            ),
            Case::new(
                "the_mark_is_in_one_place_at_a_time",
                offline::the_mark_is_in_one_place_at_a_time,
            ),
            Case::new(
                "the_mark_is_in_the_tray_when_the_layout_draws_no_clock",
                offline::the_mark_is_in_the_tray_when_the_layout_draws_no_clock,
            ),
            Case::new(
                "the_tray_is_empty_unless_something_is_wrong",
                offline::the_tray_is_empty_unless_something_is_wrong,
            ),
            Case::new(
                "the_update_icon_is_in_the_tray_as_one_small_update",
                offline::the_update_icon_is_in_the_tray_as_one_small_update,
            ),
            Case::new(
                "the_update_boot_draws_the_tray_s_icon",
                offline::the_update_boot_draws_the_tray_s_icon,
            ),
            Case::new(
                "dashboard_offline_updating_golden",
                offline::dashboard_offline_updating_golden,
            ),
            Case::new(
                "the_body_lights_its_segments_from_the_left",
                battery::the_body_lights_its_segments_from_the_left,
            ),
            Case::new(
                "the_mark_is_light_grey_with_a_two_pixel_outline",
                battery::the_mark_is_light_grey_with_a_two_pixel_outline,
            ),
            Case::new(
                "the_mark_is_a_large_empty_outline_in_ink",
                battery_empty::the_mark_is_a_large_empty_outline_in_ink,
            ),
            Case::new(
                "the_notice_is_in_the_pop_up_frame",
                battery_empty::the_notice_is_in_the_pop_up_frame,
            ),
            Case::new(
                "the_words_are_centred_in_their_styles",
                battery_empty::the_words_are_centred_in_their_styles,
            ),
            Case::new("the_time_comes_alone", battery_empty::the_time_comes_alone),
            Case::new(
                "the_words_come_from_the_pack",
                battery_empty::the_words_come_from_the_pack,
            ),
            Case::new("taps_do_nothing", battery_empty::taps_do_nothing),
            Case::new(
                "leaving_restores_the_view",
                battery_empty::leaving_restores_the_view,
            ),
            Case::new(
                "it_covers_the_dashboard",
                battery_empty::it_covers_the_dashboard,
            ),
            Case::new(
                "the_gallery_has_the_screen_with_a_sample_time",
                battery_empty::the_gallery_has_the_screen_with_a_sample_time,
            ),
            Case::new(
                "the_screen_is_written_for_looking_at",
                battery_empty::the_screen_is_written_for_looking_at,
            ),
            Case::new(
                "the_update_pop_up_changes_only_its_box",
                update_notice::the_update_pop_up_changes_only_its_box,
            ),
            Case::new(
                "the_update_pop_up_is_written_for_looking_at",
                update_notice::the_update_pop_up_is_written_for_looking_at,
            ),
            Case::new(
                "the_mark_is_hidden_when_the_battery_is_unknown",
                battery::the_mark_is_hidden_when_the_battery_is_unknown,
            ),
            Case::new(
                "the_bolt_takes_the_battery_s_place_while_plugged_in",
                battery::the_bolt_takes_the_battery_s_place_while_plugged_in,
            ),
            Case::new(
                "the_properties_are_not_set_again_when_nothing_visible_changed",
                battery::the_properties_are_not_set_again_when_nothing_visible_changed,
            ),
            Case::new(
                "the_battery_does_not_move_when_the_other_marks_come_and_go",
                battery::the_battery_does_not_move_when_the_other_marks_come_and_go,
            ),
            Case::new(
                "each_change_is_one_update_in_its_own_place",
                battery::each_change_is_one_update_in_its_own_place,
            ),
            Case::new(
                "the_update_icon_is_where_the_update_boot_draws_it_beside_the_battery",
                battery::the_update_icon_is_where_the_update_boot_draws_it_beside_the_battery,
            ),
            Case::new(
                "every_temperature_and_weekday_fits_its_column",
                weather::every_temperature_and_weekday_fits_its_column,
            ),
            Case::new(
                "no_ink_crosses_a_column_s_edge",
                weather::no_ink_crosses_a_column_s_edge,
            ),
            Case::new(
                "the_rows_slashes_share_one_x_and_the_highs_end_together",
                weather::the_rows_slashes_share_one_x_and_the_highs_end_together,
            ),
            Case::new(
                "today_s_figure_and_its_high_and_low_are_centered_on_one_axis",
                weather::today_s_figure_and_its_high_and_low_are_centered_on_one_axis,
            ),
            Case::new(
                "today_s_high_and_low_are_drawn_like_a_row_s",
                weather::today_s_high_and_low_are_drawn_like_a_row_s,
            ),
            Case::new(
                "the_figure_and_the_rows_have_their_places",
                weather::the_figure_and_the_rows_have_their_places,
            ),
            Case::new(
                "the_sun_s_rays_touch_the_slot_s_left_edge",
                weather::the_sun_s_rays_touch_the_slot_s_left_edge,
            ),
            Case::new(
                "every_icon_stays_inside_its_box",
                weather::every_icon_stays_inside_its_box,
            ),
            Case::new(
                "no_icon_draws_in_today_s_box",
                weather::no_icon_draws_in_today_s_box,
            ),
            Case::new(
                "without_a_view_the_slot_is_empty",
                weather::without_a_view_the_slot_is_empty,
            ),
            Case::new(
                "with_no_reading_there_is_no_figure",
                weather::with_no_reading_there_is_no_figure,
            ),
            Case::new(
                "a_missing_high_or_low_is_a_dash",
                weather::a_missing_high_or_low_is_a_dash,
            ),
            Case::new(
                "after_midnight_the_forecast_s_second_day_is_today",
                weather::after_midnight_the_forecast_s_second_day_is_today,
            ),
            Case::new(
                "a_day_with_nothing_leaves_its_row_blank",
                weather::a_day_with_nothing_leaves_its_row_blank,
            ),
            Case::new(
                "a_changed_forecast_stays_in_top_2",
                weather::a_changed_forecast_stays_in_top_2,
            ),
            Case::new(
                "other_hours_draw_another_hill",
                weather::other_hours_draw_another_hill,
            ),
            Case::new(
                "the_same_forecast_again_sends_nothing",
                weather::the_same_forecast_again_sends_nothing,
            ),
            Case::new(
                "a_middle_and_a_bottom_slot_hold_their_rows",
                calendar::a_middle_and_a_bottom_slot_hold_their_rows,
            ),
            Case::new(
                "the_longest_titles_elide_inside_the_slot",
                calendar::the_longest_titles_elide_inside_the_slot,
            ),
            Case::new(
                "a_tentative_event_looks_as_a_confirmed_one",
                calendar::a_tentative_event_looks_as_a_confirmed_one,
            ),
            Case::new(
                "an_event_that_began_earlier_has_its_end_after_the_title",
                calendar::an_event_that_began_earlier_has_its_end_after_the_title,
            ),
            Case::new(
                "a_long_title_is_cut_short_before_the_words_after_it",
                calendar::a_long_title_is_cut_short_before_the_words_after_it,
            ),
            Case::new(
                "a_bottom_slot_draws_nothing_past_its_edge",
                calendar::a_bottom_slot_draws_nothing_past_its_edge,
            ),
            Case::new(
                "the_lead_column_fits_a_12_hour_time",
                calendar::the_lead_column_fits_a_12_hour_time,
            ),
            Case::new(
                "an_empty_day_says_so_and_draws_its_quote_at_the_foot",
                calendar::an_empty_day_says_so_and_draws_its_quote_at_the_foot,
            ),
            Case::new(
                "a_day_that_gains_and_loses_rows_updates_only_the_slot",
                calendar::a_day_that_gains_and_loses_rows_updates_only_the_slot,
            ),
            Case::new(
                "a_calendar_widget_is_one_control_over_its_slot",
                calendar::a_calendar_widget_is_one_control_over_its_slot,
            ),
            Case::new(
                "an_open_page_follows_taps_the_state_the_clock_and_the_idle_time",
                calendar::an_open_page_follows_taps_the_state_the_clock_and_the_idle_time,
            ),
            Case::new(
                "a_cut_reports_its_box_in_screen_pixels_and_only_while_shown",
                cuts::a_cut_reports_its_box_in_screen_pixels_and_only_while_shown,
            ),
            Case::new(
                "asking_for_cuts_draws_nothing",
                cuts::asking_for_cuts_draws_nothing,
            ),
            Case::new(
                "each_column_s_targets_are_exactly_its_size",
                touch::each_column_s_targets_are_exactly_its_size,
            ),
            Case::new(
                "a_target_takes_its_last_pixel_and_nothing_outside",
                touch::a_target_takes_its_last_pixel_and_nothing_outside,
            ),
            Case::new(
                "a_tap_flips_one_target_in_black_and_white",
                touch::a_tap_flips_one_target_in_black_and_white,
            ),
            Case::new(
                "a_tap_redraws_only_around_its_target",
                touch::a_tap_redraws_only_around_its_target,
            ),
            Case::new(
                "a_tap_in_the_gutter_lands_on_the_nearer_button",
                touch::a_tap_in_the_gutter_lands_on_the_nearer_button,
            ),
            Case::new(
                "the_controls_page_lists_its_live_controls",
                controls::the_controls_page_lists_its_live_controls,
            ),
            Case::new(
                "a_tap_box_is_the_drawn_box_and_its_reach_and_never_under_72",
                controls::a_tap_box_is_the_drawn_box_and_its_reach_and_never_under_72,
            ),
            Case::new(
                "every_control_is_drawn_on_the_panels_columns",
                controls::every_control_is_drawn_on_the_panels_columns,
            ),
            Case::new("tap_boxes_never_overlap", controls::tap_boxes_never_overlap),
            Case::new(
                "a_tap_anywhere_in_a_tap_box_fires_that_control",
                controls::a_tap_anywhere_in_a_tap_box_fires_that_control,
            ),
            Case::new(
                "the_list_follows_the_view",
                controls::the_list_follows_the_view,
            ),
            Case::new(
                "listing_disturbs_no_press_and_draws_nothing",
                controls::listing_disturbs_no_press_and_draws_nothing,
            ),
            Case::new(
                "a_hidden_or_absent_control_is_not_listed",
                controls::a_hidden_or_absent_control_is_not_listed,
            ),
            Case::new(
                "each_pressed_look_is_the_one_m1_drew",
                looks::each_pressed_look_is_the_one_m1_drew,
            ),
            Case::new(
                "a_look_stays_in_its_drawn_box_on_the_grid",
                looks::a_look_stays_in_its_drawn_box_on_the_grid,
            ),
            Case::new(
                "a_checkbox_row_s_look_is_its_box",
                looks::a_checkbox_row_s_look_is_its_box,
            ),
            Case::new(
                "normal_is_the_frame_before_the_press",
                looks::normal_is_the_frame_before_the_press,
            ),
            Case::new(
                "taking_looks_fires_nothing_and_leaves_the_frame",
                looks::taking_looks_fires_nothing_and_leaves_the_frame,
            ),
            Case::new("a_look_follows_an_update", looks::a_look_follows_an_update),
            Case::new(
                "no_page_has_overlapping_controls",
                looks::no_page_has_overlapping_controls,
            ),
            Case::new(
                "same_pixels_at_four_bits",
                four_bits::same_pixels_at_four_bits,
            ),
            Case::new(
                "on_every_view_looks_repeat_and_leave_nothing_to_draw",
                looks::on_every_view_looks_repeat_and_leave_nothing_to_draw,
            ),
            Case::new(
                "every_gallery_control_presses_and_taps_on_the_model",
                runner::every_gallery_control_presses_and_taps_on_the_model,
            ),
            Case::new(
                "the_kept_frame_equals_a_fresh_render_after_every_step",
                runner::the_kept_frame_equals_a_fresh_render_after_every_step,
            ),
            Case::new(
                "the_kept_frame_equals_a_fresh_render_across_the_ink_heavy_pages",
                runner::the_kept_frame_equals_a_fresh_render_across_the_ink_heavy_pages,
            ),
            Case::new(
                "an_ordinary_tap_changes_nothing_under_the_held_control",
                runner::an_ordinary_tap_changes_nothing_under_the_held_control,
            ),
            Case::new(
                "a_tap_in_a_gutter_goes_to_the_nearer_control",
                runner::a_tap_in_a_gutter_goes_to_the_nearer_control,
            ),
            Case::new(
                "a_press_that_strays_fires_nothing",
                runner::a_press_that_strays_fires_nothing,
            ),
            Case::new(
                "a_touch_during_a_long_load_is_stamped_when_it_happened",
                runner::a_touch_during_a_long_load_is_stamped_when_it_happened,
            ),
            Case::new(
                "looks_wait_for_an_update_queued_behind_a_waveform",
                runner::looks_wait_for_an_update_queued_behind_a_waveform,
            ),
            Case::new(
                "a_page_change_prepares_the_new_page_s_controls",
                runner::a_page_change_prepares_the_new_page_s_controls,
            ),
            Case::new(
                "a_page_turn_after_looks_were_prepared_shows_the_new_page",
                runner::a_page_turn_after_looks_were_prepared_shows_the_new_page,
            ),
            Case::new(
                "a_touch_read_before_the_tap_ahead_of_it_is_given_out_presses_the_old_page",
                runner::a_touch_read_before_the_tap_ahead_of_it_is_given_out_presses_the_old_page,
            ),
            Case::new(
                "a_change_retakes_only_the_looks_it_goes_over",
                runner::a_change_retakes_only_the_looks_it_goes_over,
            ),
            Case::new(
                "a_finger_held_through_a_page_load_is_one_touch",
                runner::a_finger_held_through_a_page_load_is_one_touch,
            ),
            Case::new(
                "a_refresh_sends_the_whole_screen_and_prepares_the_controls_again",
                runner::a_refresh_sends_the_whole_screen_and_prepares_the_controls_again,
            ),
            Case::new(
                "a_change_can_clear_ghosts",
                runner::a_change_can_clear_ghosts,
            ),
            Case::new(
                "paging_through_every_view_ends_on_a_fresh_render",
                runner::paging_through_every_view_ends_on_a_fresh_render,
            ),
            Case::new(
                "a_page_of_the_today_list_is_a_partial_update_over_its_card",
                runner::a_page_of_the_today_list_is_a_partial_update_over_its_card,
            ),
            Case::new(
                "the_update_pop_up_is_one_gc16_over_its_box",
                runner::the_update_pop_up_is_one_gc16_over_its_box,
            ),
            Case::new(
                "a_swipe_turns_the_page_and_taps_nothing",
                runner::a_swipe_turns_the_page_and_taps_nothing,
            ),
            Case::new(
                "a_minute_on_the_runner_is_one_load_and_one_du_show",
                runner::a_minute_on_the_runner_is_one_load_and_one_du_show,
            ),
            Case::new(
                "a_minute_behind_a_page_change_is_folded_into_its_gc16",
                runner::a_minute_behind_a_page_change_is_folded_into_its_gc16,
            ),
            Case::new(
                "a_minute_ahead_of_a_page_change_is_replaced_by_it",
                runner::a_minute_ahead_of_a_page_change_is_replaced_by_it,
            ),
            Case::new(
                "all_seven_weekday_turns_are_one_gc16",
                runner::all_seven_weekday_turns_are_one_gc16,
            ),
            Case::new(
                "weekday_turns_in_other_languages_are_one_gc16",
                runner::weekday_turns_in_other_languages_are_one_gc16,
            ),
            Case::new(
                "close_is_the_pages_only_control_and_is_where_page_puts_it",
                calendar_page::close_is_the_pages_only_control_and_is_where_page_puts_it,
            ),
            Case::new(
                "the_names_sit_in_their_columns_in_the_header",
                calendar_page::the_names_sit_in_their_columns_in_the_header,
            ),
            Case::new(
                "the_last_name_stops_before_closes_tap_area",
                calendar_page::the_last_name_stops_before_closes_tap_area,
            ),
            Case::new(
                "the_hour_rules_are_exact_faint_grey_rows",
                calendar_page::the_hour_rules_are_exact_faint_grey_rows,
            ),
            Case::new(
                "an_hour_label_is_centred_on_its_rule_in_its_column_for_every_hour_format",
                calendar_page::an_hour_label_is_centred_on_its_rule_in_its_column_for_every_hour_format,
            ),
            Case::new(
                "the_hour_labels_follow_the_locale_s_format_and_digits",
                calendar_page::the_hour_labels_follow_the_locale_s_format_and_digits,
            ),
            Case::new(
                "the_band_draws_each_bar_in_its_box",
                calendar_page::the_band_draws_each_bar_in_its_box,
            ),
            Case::new(
                "a_long_title_stays_inside_its_bar",
                calendar_page::a_long_title_stays_inside_its_bar,
            ),
            Case::new(
                "a_tentative_bar_has_a_ring_before_its_title",
                calendar_page::a_tentative_bar_has_a_ring_before_its_title,
            ),
            Case::new(
                "a_day_with_more_events_shows_its_count_in_the_second_row",
                calendar_page::a_day_with_more_events_shows_its_count_in_the_second_row,
            ),
            Case::new(
                "a_day_the_calendar_does_not_have_keeps_its_name_and_shows_cloud_off",
                calendar_page::a_day_the_calendar_does_not_have_keeps_its_name_and_shows_cloud_off,
            ),
            Case::new(
                "ink_is_only_where_the_view_says",
                calendar_page::ink_is_only_where_the_view_says,
            ),
            Case::new(
                "a_new_day_name_changes_only_its_header",
                calendar_page::a_new_day_name_changes_only_its_header,
            ),
            Case::new(
                "a_box_has_its_bar_its_fill_and_its_title_inside",
                calendar_page::a_box_has_its_bar_its_fill_and_its_title_inside,
            ),
            Case::new(
                "a_box_wraps_its_title_only_when_it_is_tall_enough",
                calendar_page::a_box_wraps_its_title_only_when_it_is_tall_enough,
            ),
            Case::new(
                "the_marks_are_before_the_title",
                calendar_page::the_marks_are_before_the_title,
            ),
            Case::new(
                "a_past_event_s_bar_and_title_are_grey",
                calendar_page::a_past_event_s_bar_and_title_are_grey,
            ),
            Case::new(
                "a_moved_now_line_changes_only_its_strip",
                calendar_page::a_moved_now_line_changes_only_its_strip,
            ),
            Case::new(
                "a_line_under_a_box_moves_only_its_block",
                calendar_page::a_line_under_a_box_moves_only_its_block,
            ),
            Case::new(
                "midnight_and_its_cleanup_are_one_gc16_over_the_digits_and_the_names",
                runner::midnight_and_its_cleanup_are_one_gc16_over_the_digits_and_the_names,
            ),
            Case::new(
                "long_texts_stay_in_their_areas_and_the_main_area_is_clear",
                cooking_frame::long_texts_stay_in_their_areas_and_the_main_area_is_clear,
            ),
            Case::new(
                "a_minute_is_du_inside_the_time_s_cut",
                cooking_frame::a_minute_is_du_inside_the_time_s_cut,
            ),
            Case::new(
                "an_action_button_has_the_same_tap_box_wherever_it_stands",
                cooking_frame::an_action_button_has_the_same_tap_box_wherever_it_stands,
            ),
            Case::new("the_rows_and_the_pager_keep_to_the_main_area_and_no_tap_boxes_meet", cookbook::the_rows_and_the_pager_keep_to_the_main_area_and_no_tap_boxes_meet),
            Case::new("a_page_turn_is_gc16_inside_the_main_area", cookbook::a_page_turn_is_gc16_inside_the_main_area),
            Case::new("a_press_inks_its_row_a_release_says_which_and_a_note_takes_none", cookbook::a_press_inks_its_row_a_release_says_which_and_a_note_takes_none),
            Case::new("a_swipe_turns_the_list_under_its_start_and_goes_up_from_the_header", cookbook::a_swipe_turns_the_list_under_its_start_and_goes_up_from_the_header),
            Case::new("the_cook_button_waits_for_the_cookbook_and_its_page_follows_its_taps", cookbook::the_cook_button_waits_for_the_cookbook_and_its_page_follows_its_taps),
            Case::new("a_page_opens_from_the_cache_and_the_pages_name_the_frames_they_hold", cookbook::a_page_opens_from_the_cache_and_the_pages_name_the_frames_they_hold),
            Case::new("a_chip_requests_its_timer_and_waits_pressed_until_the_request_ends", cookbook::a_chip_requests_its_timer_and_waits_pressed_until_the_request_ends),
            Case::new("a_pressed_row_is_crossed_off_and_back_in_du_and_a_second_look_sends_nothing", recipe::a_pressed_row_is_crossed_off_and_back_in_du_and_a_second_look_sends_nothing),
            Case::new("a_page_turn_is_gc16_over_its_own_column", recipe::a_page_turn_is_gc16_over_its_own_column),
            Case::new(
                "three_rows_fill_the_slot_and_a_fourth_brings_the_pager",
                timers::three_rows_fill_the_slot_and_a_fourth_brings_the_pager,
            ),
            Case::new("weather_page_golden", weather_page::weather_page_golden),
            Case::new(
                "a_changed_hour_is_repainted_by_a_partial_draw",
                weather_page::a_changed_hour_is_repainted_by_a_partial_draw,
            ),
            Case::new(
                "a_tap_on_a_day_brings_its_own_hill_by_a_partial_draw",
                weather_page::a_tap_on_a_day_brings_its_own_hill_by_a_partial_draw,
            ),
            Case::new(
                "nothing_is_painted_over_the_update_pop_up",
                weather_page::nothing_is_painted_over_the_update_pop_up,
            ),
            Case::new(
                "the_alerts_pop_up_covers_the_hill_and_gives_it_back",
                weather_page::the_alerts_pop_up_covers_the_hill_and_gives_it_back,
            ),
            Case::new(
                "a_pop_up_whose_alert_went_stays_closed",
                weather_page::a_pop_up_whose_alert_went_stays_closed,
            ),
            Case::new(
                "the_longest_texts_stay_in_their_places",
                weather_page::the_longest_texts_stay_in_their_places,
            ),
            Case::new(
                "a_tap_on_the_weather_asks_for_its_page_and_opens_it_when_it_comes",
                weather_page::a_tap_on_the_weather_asks_for_its_page_and_opens_it_when_it_comes,
            ),
            Case::new(
                "a_cooking_page_has_the_timers_where_the_third_middle_slot_has_them",
                timers::a_cooking_page_has_the_timers_where_the_third_middle_slot_has_them,
            ),
            Case::new(
                "a_mark_requests_its_change_and_waits_pressed_until_the_request_ends",
                timers::a_mark_requests_its_change_and_waits_pressed_until_the_request_ends,
            ),
            Case::new(
                "texts_wrap_in_each_columns_width_and_a_heading_in_the_one_it_is_given",
                measure::texts_wrap_in_each_columns_width_and_a_heading_in_the_one_it_is_given,
            ),
        ],
    )
}

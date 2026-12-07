mod glyphs;
mod icons;
mod text;
mod tokens;

use golden::{Case, Image};
use render::{E1003, Surface, Zones};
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

fn main() {
    ui::fonts::install().expect("before the first Surface");
    golden::run(
        GOLDENS.as_ref(),
        vec![
            Case::new(
                "only_our_two_families_are_known",
                glyphs::only_our_two_families_are_known,
            ),
            Case::new(
                "a_character_no_font_has_draws_nothing",
                glyphs::a_character_no_font_has_draws_nothing,
            ),
            Case::new(
                "a_character_one_family_lacks_comes_from_the_other",
                glyphs::a_character_one_family_lacks_comes_from_the_other,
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
            Case::new("glyphs_golden", glyphs::glyphs_golden),
            Case::new(
                "the_tokens_are_for_this_panel",
                tokens::the_tokens_are_for_this_panel,
            ),
            Case::new(
                "the_grid_divides_the_screen_evenly",
                tokens::the_grid_divides_the_screen_evenly,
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
            Case::new("tokens_golden", tokens::tokens_golden),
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
            Case::new("text_golden", text::text_golden),
            Case::new("every_icon_draws", icons::every_icon_draws),
            Case::new(
                "an_icon_is_its_token_size",
                icons::an_icon_is_its_token_size,
            ),
            Case::new(
                "an_icon_is_antialiased_and_takes_its_colour",
                icons::an_icon_is_antialiased_and_takes_its_colour,
            ),
            Case::new("icons_golden", icons::icons_golden),
        ],
    )
}

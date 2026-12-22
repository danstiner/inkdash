//! The cookbook and a recipe, shaped: order, categories, the plan, quantities, headings, split
//! steps, the caps and counts, `partial` and `rev`. Each case decodes what would be sent.

use addon::cooking::{Cookbook, Recipe, Refused};
use addon::ha::mealie::{
    self, Ingredient, Meal, Planned, RECIPE_LIMIT, RecipeRef, RecipeSummary, Recipes, Step,
};
use jiff::civil::{Date, date};
use protocol::cooking as wire;
use protocol::{Read, ToDevice, decode};

fn uuid(n: u32) -> String {
    format!("{n:08x}-0000-4000-8000-{n:012x}")
}

fn summary(n: u32, name: &str, categories: &[&str], tags: &[&str]) -> RecipeSummary {
    let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    RecipeSummary {
        id: uuid(n),
        name: name.into(),
        categories: own(categories),
        tags: own(tags),
    }
}

fn many(count: u32) -> Recipes {
    Recipes {
        items: (0..count)
            .map(|n| summary(n + 1, &format!("Recipe {n:04}"), &[], &[]))
            .collect(),
        partial: false,
    }
}

fn today() -> Date {
    date(2026, 12, 21)
}

fn planned(day: Date, meal: Meal, recipe: Option<(u32, &str)>) -> Planned {
    Planned {
        date: day,
        meal,
        title: None,
        recipe: recipe.map(|(n, name)| RecipeRef {
            id: uuid(n),
            name: name.into(),
        }),
    }
}

fn with_cookbook<R>(cookbook: &Cookbook, check: impl FnOnce(&wire::Cookbook) -> R) -> R {
    let bytes = cookbook.message().unwrap();
    match decode::<ToDevice>(&bytes).unwrap() {
        Read::Message(ToDevice::Cookbook(c)) => check(&c),
        other => panic!("not a cookbook: {other:?}"),
    }
}

fn with_recipe<R>(recipe: &Recipe, check: impl FnOnce(&wire::Recipe) -> R) -> R {
    let bytes = recipe.message().unwrap();
    match decode::<ToDevice>(&bytes).unwrap() {
        Read::Message(ToDevice::Recipe(r)) => check(&r),
        other => panic!("not a recipe: {other:?}"),
    }
}

fn recipe(ingredients: Vec<Ingredient>, steps: Vec<Step>) -> mealie::Recipe {
    mealie::Recipe {
        id: uuid(7),
        name: "Soup".into(),
        servings: None,
        yield_quantity: None,
        yield_text: None,
        total_time_seconds: None,
        ingredients,
        steps,
    }
}

fn ingredient() -> Ingredient {
    Ingredient {
        title: None,
        quantity: None,
        unit: None,
        food: None,
        linked_recipe: None,
        note: String::new(),
        display: None,
    }
}

fn step(text: &str) -> Step {
    Step {
        title: None,
        text: text.into(),
        duration_seconds: None,
    }
}

#[test]
fn a_cookbook_of_513_recipes_sends_512_and_counts_the_one_more_exactly() {
    let cookbook = Cookbook::shape(today(), &[], &many(513)).unwrap();
    with_cookbook(&cookbook, |c| {
        assert_eq!(c.recipes.len(), 512);
        assert_eq!(c.more, 1);
        assert!(!c.partial);
    });
    // Ids that are no UUID are left out and counted with the cap's.
    let mut recipes = many(513);
    recipes.items[3].id = "not-a-uuid".into();
    recipes.items[4].id = uuid(9).to_uppercase().replace('-', "");
    let cookbook = Cookbook::shape(today(), &[], &recipes).unwrap();
    with_cookbook(&cookbook, |c| {
        assert_eq!((c.recipes.len(), c.more), (511, 2));
    });
}

#[test]
fn exactly_1000_recipes_is_partial_and_999_is_not() {
    for (count, partial) in [(999, false), (RECIPE_LIMIT, true)] {
        let cookbook = Cookbook::shape(today(), &[], &many(count as u32)).unwrap();
        assert_eq!(cookbook.partial(), partial, "{count}");
        with_cookbook(&cookbook, |c| assert_eq!(c.partial, partial));
    }
    let mut cut = many(3);
    cut.partial = true;
    assert!(Cookbook::shape(today(), &[], &cut).unwrap().partial());
}

#[test]
fn recipes_run_a_to_z_with_categories_else_tags_as_bits() {
    let recipes = Recipes {
        items: vec![
            summary(1, "zucchini bread", &["Baking"], &["ignored"]),
            summary(2, "Apple pie", &["Baking", "Dessert"], &[]),
            summary(3, "borscht", &[], &["Soup"]),
            summary(4, "Plain", &[], &[]),
        ],
        partial: false,
    };
    let cookbook = Cookbook::shape(today(), &[], &recipes).unwrap();
    with_cookbook(&cookbook, |c| {
        let names: Vec<&str> = c.categories.iter().map(|c| c.0).collect();
        assert_eq!(names, ["Baking", "Dessert", "Soup"]);
        assert_eq!(c.more_categories, 0);
        let rows: Vec<(&str, u32)> = c.recipes.iter().map(|r| (r.name, r.categories)).collect();
        assert_eq!(
            rows,
            [
                ("Apple pie", 0b011),
                ("borscht", 0b100),
                ("Plain", 0),
                ("zucchini bread", 0b001)
            ]
        );
    });
}

#[test]
fn categories_past_32_are_counted_and_long_names_marked() {
    let recipes = Recipes {
        items: (0..40)
            .map(|n| summary(n + 1, "R", &[&format!("cat {n:02}")], &[]))
            .chain([summary(99, &"x".repeat(60), &[&"c".repeat(40)], &[])])
            .collect(),
        partial: false,
    };
    let cookbook = Cookbook::shape(today(), &[], &recipes).unwrap();
    with_cookbook(&cookbook, |c| {
        assert_eq!(c.categories.len(), 32);
        assert_eq!(c.more_categories, 9);
        let name = c.recipes.iter().map(|r| r.name).max_by_key(|n| n.len());
        assert!(name.unwrap().ends_with('…') && name.unwrap().len() <= wire::NAME_MAX);
    });
}

#[test]
fn the_plan_lists_two_days_by_meal_and_counts_a_note_only_entry() {
    let tomorrow = today().tomorrow().unwrap();
    let plan = [
        planned(today(), Meal::Dinner, Some((1, "Dinner dish"))),
        planned(today(), Meal::Other("side".into()), Some((4, "Side dish"))),
        planned(today(), Meal::Breakfast, Some((2, "Porridge"))),
        // A note, not a recipe: no id to send.
        Planned {
            title: Some("Eat out".into()),
            ..planned(today(), Meal::Lunch, None)
        },
        planned(tomorrow, Meal::Lunch, Some((3, "Soup"))),
        planned(
            tomorrow.tomorrow().unwrap(),
            Meal::Lunch,
            Some((5, "Later")),
        ),
    ];
    let cookbook = Cookbook::shape(today(), &plan, &many(0)).unwrap();
    with_cookbook(&cookbook, |c| {
        assert_eq!(c.date, protocol::Date(20808));
        let days: Vec<_> = c.planned.iter().collect();
        let names = |d: &wire::Day| {
            d.meals
                .iter()
                .map(|m| m.name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&days[0]), ["Porridge", "Dinner dish", "Side dish"]);
        assert_eq!(days[0].more, 1);
        assert_eq!(names(&days[1]), ["Soup"]);
        assert_eq!(days[1].more, 0);
    });
    let crowded: Vec<Planned> = (1..=10)
        .map(|n| planned(today(), Meal::Dinner, Some((n, "Dish"))))
        .collect();
    let cookbook = Cookbook::shape(today(), &crowded, &many(0)).unwrap();
    with_cookbook(&cookbook, |c| {
        let day = c.planned.iter().next().unwrap();
        assert_eq!((day.meals.len(), day.more), (8, 2));
    });
}

#[test]
fn the_same_answer_gives_the_same_rev_and_bytes_and_another_gives_another() {
    let recipes = many(5);
    let a = Cookbook::shape(today(), &[], &recipes).unwrap();
    let b = Cookbook::shape(today(), &[], &recipes.clone()).unwrap();
    assert_eq!(
        (a.rev(), a.message().unwrap()),
        (b.rev(), b.message().unwrap())
    );
    with_cookbook(&a, |c| assert_eq!(c.rev, a.rev()));
    let mut changed = recipes;
    changed.items[2].name = "Other".into();
    assert_ne!(
        a.rev(),
        Cookbook::shape(today(), &[], &changed).unwrap().rev()
    );
    assert_ne!(
        a.rev(),
        Cookbook::shape(today().tomorrow().unwrap(), &[], &many(5))
            .unwrap()
            .rev()
    );

    let r = recipe(vec![], vec![step("Stir.")]);
    let r1 = Recipe::shape(&r).unwrap();
    assert_eq!(r1.rev(), Recipe::shape(&r.clone()).unwrap().rev());
    with_recipe(&r1, |x| assert_eq!(x.rev, r1.rev()));
    let r2 = Recipe::shape(&recipe(vec![], vec![step("Stir!")])).unwrap();
    assert_ne!(r1.rev(), r2.rev());
}

#[test]
fn the_rev_is_the_fnv_1a_of_the_bytes_with_no_rev_so_it_stays_pinned() {
    let r = Recipe::shape(&recipe(vec![], vec![step("Stir.")])).unwrap();
    assert_eq!(r.rev(), 1_525_828_628);
}

#[test]
fn a_301_byte_step_is_split_at_a_sentence_end_then_a_space_then_a_character() {
    let first = format!("{}.", "a".repeat(199));
    let second = "b".repeat(100);
    let text = format!("{first} {second}"); // 301 bytes
    assert_eq!(text.len(), 301);
    let spaced = ["word"; 80].join(" "); // no sentence end
    let solid = "z".repeat(650);
    let shaped = Recipe::shape(&recipe(
        vec![],
        vec![step(&text), step(&spaced), step(&solid)],
    ))
    .unwrap();
    with_recipe(&shaped, |r| {
        let parts: Vec<(bool, &str)> = r.steps.iter().map(|s| (s.continues, s.text)).collect();
        assert_eq!(parts[0], (false, first.as_str()));
        assert_eq!(parts[1], (true, second.as_str()));
        // A space: whole words only.
        assert!(
            parts[2..4]
                .iter()
                .all(|(_, t)| t.len() <= 300 && t.split(' ').all(|w| w == "word"))
        );
        assert!(!parts[2].0);
        assert!(parts[3].0);
        // No break at all: by character, three parts of 300, 300 and 50.
        let solid: Vec<_> = parts[4..].iter().map(|(c, t)| (*c, t.len())).collect();
        assert_eq!(solid, [(false, 300), (true, 300), (true, 50)]);
        assert_eq!(r.more, 0);
    });
}

#[test]
fn a_steps_own_timer_comes_first_then_those_in_its_text_and_a_heading_has_none() {
    let mut own = step("Simmer for 10 minutes, then rest 5 minutes.");
    own.duration_seconds = Some(600);
    let mut short = step("Wait.");
    short.duration_seconds = Some(30);
    let mut headed = step("Bake 1 hour 20 minutes.");
    headed.title = Some("Bake".into());
    let split = format!("{} Cook 2 hours.", "x".repeat(290));
    let shaped = Recipe::shape(&recipe(vec![], vec![own, short, headed, step(&split)])).unwrap();
    with_recipe(&shaped, |r| {
        let rows: Vec<_> = r
            .steps
            .iter()
            .map(|s| (s.heading, s.continues, s.durations.as_slice().to_vec()))
            .collect();
        assert_eq!(
            rows,
            [
                (false, false, vec![600, 300]),
                (false, false, vec![]),
                (true, false, vec![]),
                (false, false, vec![4800]),
                (false, false, vec![7200]),
                (false, true, vec![]),
            ]
        );
    });
}

#[test]
fn ingredients_show_quantities_as_text_headings_and_a_linked_recipe_by_its_name() {
    let row = |q: Option<f64>, unit: Option<&str>, food: Option<&str>, note: &str| Ingredient {
        quantity: q,
        unit: unit.map(Into::into),
        food: food.map(Into::into),
        note: note.into(),
        ..ingredient()
    };
    let rows = vec![
        Ingredient {
            title: Some("Dough".into()),
            ..row(Some(2.5), Some("cups"), Some("flour"), "sifted")
        },
        row(Some(1.0 / 3.0), Some("cup"), Some("milk"), ""),
        row(Some(0.0), None, Some("salt"), "to taste"),
        row(None, Some("pinch"), Some("pepper"), ""),
        Ingredient {
            linked_recipe: Some("Tomato sauce".into()),
            ..row(Some(1.0), Some("cup"), None, "")
        },
        Ingredient {
            display: Some("2 eggs, beaten".into()),
            ..row(None, None, None, "")
        },
        row(Some(1.37), None, Some("honey"), ""),
        row(Some(0.5), None, Some("one"), ""),
        row(Some(3.0), None, Some("two"), ""),
        row(None, None, None, ""),
    ];
    let shaped = Recipe::shape(&recipe(rows, vec![])).unwrap();
    with_recipe(&shaped, |r| {
        let rows: Vec<_> = r
            .ingredients
            .iter()
            .map(|i| (i.heading, i.quantity, i.text))
            .collect();
        assert_eq!(
            rows,
            [
                (true, "", "Dough"),
                (false, "2½ cups", "flour, sifted"),
                (false, "⅓ cup", "milk"),
                (false, "", "salt, to taste"),
                (false, "pinch", "pepper"),
                (false, "1 cup", "Tomato sauce"),
                (false, "", "2 eggs, beaten"),
                (false, "1.37", "honey"),
                (false, "½", "one"),
                (false, "3", "two"),
            ]
        );
    });
    // A quantity that cannot be written exactly is marked.
    let odd = Ingredient {
        quantity: Some(1.2345),
        food: Some("x".into()),
        ..ingredient()
    };
    with_recipe(&Recipe::shape(&recipe(vec![odd], vec![])).unwrap(), |r| {
        assert_eq!(r.ingredients.iter().next().unwrap().quantity, "~1.23");
    });
}

#[test]
fn meta_names_servings_or_yield_then_the_total_time() {
    let meta = |servings, yield_text: Option<&str>, secs| {
        let mut r = recipe(vec![], vec![]);
        r.servings = servings;
        r.yield_text = yield_text.map(Into::into);
        r.total_time_seconds = secs;
        with_recipe(&Recipe::shape(&r).unwrap(), |r| r.meta.to_string())
    };
    assert_eq!(
        meta(Some(4.0), None, Some(4800)),
        "4 servings \u{b7} 1 h 20 min"
    );
    assert_eq!(
        meta(Some(4.0), Some("12 cookies"), Some(2700)),
        "12 cookies \u{b7} 45 min"
    );
    assert_eq!(meta(None, None, Some(7200)), "2 h");
    assert_eq!(meta(None, None, None), "");
}

#[test]
fn the_caps_drop_from_the_end_and_count_what_was_left_out() {
    let rows = (0..70)
        .map(|n| Ingredient {
            food: Some(format!("food {n}")),
            ..ingredient()
        })
        .collect();
    let steps = (0..50).map(|n| step(&format!("Step {n}."))).collect();
    let long = Recipe::shape(&recipe(rows, steps)).unwrap();
    with_recipe(&long, |r| {
        assert_eq!((r.ingredients.len(), r.steps.len()), (64, 48));
        assert_eq!(r.more, 6 + 2);
    });
}

#[test]
fn a_recipe_with_no_uuid_for_an_id_is_refused() {
    let mut r = recipe(vec![], vec![]);
    r.id = "42".into();
    assert_eq!(Recipe::shape(&r).unwrap_err(), Refused::NotUuid);
}

#[test]
fn meta_shows_a_yield_quantity_with_its_text_and_calls_only_servings_servings() {
    let meta = |servings, quantity, text: Option<&str>| {
        let mut r = recipe(vec![], vec![]);
        r.servings = servings;
        r.yield_quantity = quantity;
        r.yield_text = text.map(Into::into);
        with_recipe(&Recipe::shape(&r).unwrap(), |r| r.meta.to_string())
    };
    assert_eq!(meta(Some(4.0), Some(24.0), Some("cookies")), "24 cookies");
    assert_eq!(meta(None, Some(2.5), None), "2½");
    assert_eq!(meta(Some(6.0), None, None), "6 servings");
}

#[test]
fn an_ingredient_with_no_food_shows_mealies_line_and_one_with_a_food_shows_its_parts() {
    let unparsed = Ingredient {
        quantity: Some(2.0),
        unit: Some("cups".into()),
        note: "2 cups flour".into(),
        display: Some("2 cups flour".into()),
        ..ingredient()
    };
    // Mealie hides a default quantity of 1 on an unparsed line.
    let hidden = Ingredient {
        quantity: Some(1.0),
        note: "Salt".into(),
        display: Some("Salt".into()),
        ..ingredient()
    };
    let parsed = Ingredient {
        quantity: Some(1.0),
        unit: Some("tsp".into()),
        food: Some("salt".into()),
        display: Some("1 tsp salt".into()),
        ..ingredient()
    };
    let shaped = Recipe::shape(&recipe(vec![unparsed, hidden, parsed], vec![])).unwrap();
    with_recipe(&shaped, |r| {
        let rows: Vec<_> = r.ingredients.iter().map(|i| (i.quantity, i.text)).collect();
        assert_eq!(
            rows,
            [("", "2 cups flour"), ("", "Salt"), ("1 tsp", "salt")]
        );
    });
}

#[test]
fn clips_and_cuts_keep_whole_characters_at_the_edge() {
    let flag = "\u{1f1f8}\u{1f1ea}";
    let mut r = recipe(vec![], vec![]);
    // 58 + 8 bytes of flag: the cut at 61 would split it.
    r.name = format!("{}{flag}", "a".repeat(58));
    with_recipe(&Recipe::shape(&r).unwrap(), |r| {
        assert_eq!(r.name, format!("{}…", "a".repeat(58)));
    });
    r.name = format!("{}\u{1f44d}\u{fe0f}\u{1f3fd}!!!!", "a".repeat(55));
    with_recipe(&Recipe::shape(&r).unwrap(), |r| {
        assert_eq!(r.name, format!("{}…", "a".repeat(55)));
    });
    // The last-resort cut of a step.
    let solid = format!("{}{flag}{}", "z".repeat(296), "z".repeat(10));
    with_recipe(
        &Recipe::shape(&recipe(vec![], vec![step(&solid)])).unwrap(),
        |r| {
            let parts: Vec<&str> = r.steps.iter().map(|s| s.text).collect();
            assert_eq!(
                parts,
                ["z".repeat(296), format!("{flag}{}", "z".repeat(10))]
            );
        },
    );
}

#[test]
fn a_no_break_space_is_never_cut_at() {
    let text = format!("{}\u{a0}{}", "a".repeat(290), "b".repeat(20));
    with_recipe(
        &Recipe::shape(&recipe(vec![], vec![step(&text)])).unwrap(),
        |r| {
            let parts: Vec<_> = r.steps.iter().map(|s| s.text.len()).collect();
            assert_eq!(parts, [300, 12]);
        },
    );
}

#[test]
fn a_step_of_no_text_with_a_timer_is_still_sent() {
    let mut timer = step("");
    timer.duration_seconds = Some(900);
    let nothing = step("");
    with_recipe(
        &Recipe::shape(&recipe(vec![], vec![timer, nothing])).unwrap(),
        |r| {
            let rows: Vec<_> = r
                .steps
                .iter()
                .map(|s| (s.text, s.durations.as_slice().to_vec()))
                .collect();
            assert_eq!(rows, [("", vec![900])]);
        },
    );
}

#[test]
fn a_cap_never_ends_on_a_heading_and_counts_whole_steps_and_ingredients() {
    // 47 plain steps, then a headed step: its heading is row 48, its text the 49th.
    let mut steps: Vec<Step> = (0..47).map(|n| step(&format!("Step {n}."))).collect();
    let mut headed = step("Last.");
    headed.title = Some("Finish".into());
    steps.push(headed);
    // A step of three parts past the cap counts once.
    steps.push(step(&["word"; 200].join(" ")));
    steps.push(step("Extra."));
    let rows = (0..63)
        .map(|n| Ingredient {
            food: Some(format!("f{n}")),
            ..ingredient()
        })
        .chain([
            Ingredient {
                title: Some("Sauce".into()),
                food: Some("a".into()),
                ..ingredient()
            },
            Ingredient {
                food: Some("b".into()),
                ..ingredient()
            },
        ])
        .collect();
    with_recipe(&Recipe::shape(&recipe(rows, steps)).unwrap(), |r| {
        // 63 + heading = 64 rows: the heading ends the cut, so it goes, and "a" and "b" count.
        assert_eq!(r.ingredients.len(), 63);
        assert_eq!(r.steps.len(), 47);
        // Ingredients left out: a, b. Steps left out: the headed one, the long one, "Extra.".
        assert_eq!(r.more, 2 + 3);
    });
}

#[test]
fn a_rounded_quantity_is_marked_and_thirds_and_sixths_are_not() {
    let show = |q: f64| {
        let i = Ingredient {
            quantity: Some(q),
            food: Some("x".into()),
            ..ingredient()
        };
        with_recipe(&Recipe::shape(&recipe(vec![i], vec![])).unwrap(), |r| {
            r.ingredients.iter().next().unwrap().quantity.to_string()
        })
    };
    assert_eq!(show(0.0004), "<0.01");
    assert_eq!(show(0.3333), "⅓");
    assert_eq!(show(1.8333), "1⅚");
    assert_eq!(show(0.126), "~0.13");
    assert_eq!(show(2.0004), "~2");
    assert_eq!(show(0.125), "⅛");
    assert_eq!(show(0.25), "¼");
}

#[test]
fn a_step_that_does_not_fit_whole_is_left_out_whole_and_counted_once() {
    // 47 steps, then one of two parts: its first part would be row 48, its second the 49th.
    let mut steps: Vec<Step> = (0..47).map(|n| step(&format!("Step {n}."))).collect();
    let mut long = step(&format!("{}. {}", "a".repeat(250), "b".repeat(100)));
    long.title = Some("Long".into());
    steps.push(long);
    with_recipe(&Recipe::shape(&recipe(vec![], steps)).unwrap(), |r| {
        assert_eq!(r.steps.len(), 47);
        assert!(r.steps.iter().all(|s| !s.heading && !s.continues));
        assert_eq!(r.more, 1);
    });
}

#[test]
fn an_id_is_written_as_mealie_writes_it() {
    let id = wire::RecipeId([
        0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, 0x4a, 0x6b, 0x8c, 0x7d, 0x9e, 0x0f, 0x1a, 0x2b, 0x3c,
        0x4d,
    ]);
    assert_eq!(
        addon::cooking::hyphenated(id),
        "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d"
    );
}

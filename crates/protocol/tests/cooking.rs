//! The cookbook and a recipe on the wire: round trips, the bytes of a small one of each, the
//! largest of each, every bound refused when reading and when writing, and items a later minor
//! may add.

use minicbor::Encoder;
use protocol::cooking::*;
use protocol::{EncodeError, Error, List, PictureId, Read, ToDevice, decode, encode, encode_into};

const ID: RecipeId = RecipeId([7; 16]);

type Enc<'a> = Encoder<&'a mut Vec<u8>>;

/// How a raw message is laid out: with a field after the last each array knows, and with no
/// set length.
#[derive(Clone, Copy, Default)]
struct Style {
    later: bool,
    indefinite: bool,
}

impl Style {
    fn open(self, e: &mut Enc, items: u64) {
        if self.indefinite {
            e.begin_array().unwrap();
        } else {
            e.array(items + u64::from(self.later)).unwrap();
        }
    }

    fn close(self, e: &mut Enc) {
        if self.later {
            e.str("later").unwrap();
        }
        if self.indefinite {
            e.end().unwrap();
        }
    }

    /// A list takes no later items, only a set length or none.
    fn list(self, e: &mut Enc, items: usize) {
        if self.indefinite {
            e.begin_array().unwrap();
        } else {
            e.array(items as u64).unwrap();
        }
    }

    fn end_list(self, e: &mut Enc) {
        if self.indefinite {
            e.end().unwrap();
        }
    }
}

/// A cookbook's sizes. `Default` is a valid, small one.
#[derive(Clone)]
struct Cb {
    categories: usize,
    category: usize,
    more_categories: u16,
    entries: usize,
    entry_name: usize,
    bits: u32,
    id_len: usize,
}

impl Default for Cb {
    fn default() -> Self {
        Cb {
            categories: 3,
            category: 8,
            more_categories: 1,
            entries: 4,
            entry_name: 12,
            bits: 0b101,
            id_len: 16,
        }
    }
}

impl Cb {
    fn largest() -> Self {
        Cb {
            categories: CATEGORIES_MAX,
            category: CATEGORY_MAX,
            more_categories: u16::MAX,
            entries: RECIPES_MAX,
            entry_name: NAME_MAX,
            bits: u32::MAX,
            id_len: 16,
        }
    }

    fn raw(&self, s: Style) -> Vec<u8> {
        let mut out = vec![0x84, 1, 0, 6];
        let mut e = Encoder::new(&mut out);
        s.open(&mut e, 5);
        e.u32(u32::MAX).unwrap();
        s.list(&mut e, self.categories);
        for _ in 0..self.categories {
            e.str(&"c".repeat(self.category)).unwrap();
        }
        s.end_list(&mut e);
        e.u16(self.more_categories).unwrap();
        s.list(&mut e, self.entries);
        for _ in 0..self.entries {
            s.open(&mut e, 3);
            e.bytes(&vec![7; self.id_len]).unwrap();
            e.str(&"r".repeat(self.entry_name)).unwrap();
            e.u32(self.bits).unwrap();
            s.close(&mut e);
        }
        s.end_list(&mut e);
        e.u16(u16::MAX).unwrap();
        s.close(&mut e);
        out
    }

    /// The same cookbook as a value, which cannot have a wrong id length.
    fn with<R>(&self, f: impl FnOnce(&Cookbook) -> R) -> R {
        let category = "c".repeat(self.category);
        let entry_name = "r".repeat(self.entry_name);
        let categories: Vec<_> = (0..self.categories).map(|_| Category(&category)).collect();
        let entries: Vec<_> = (0..self.entries)
            .map(|_| Entry {
                id: ID,
                name: &entry_name,
                categories: self.bits,
            })
            .collect();
        f(&Cookbook {
            etag: u32::MAX,
            categories: List::from(&categories[..]),
            more_categories: self.more_categories,
            recipes: List::from(&entries[..]),
            more: u16::MAX,
        })
    }
}

/// A recipe's sizes. `Default` is a valid, small one.
#[derive(Clone)]
struct Rc {
    name: usize,
    yield_text: usize,
    times: usize,
    ingredients: usize,
    unit: usize,
    unit_plural: usize,
    ingredient: usize,
    steps: usize,
    step: usize,
    durations: Vec<u32>,
}

impl Default for Rc {
    fn default() -> Self {
        Rc {
            name: 20,
            yield_text: 6,
            times: 16,
            ingredients: 3,
            unit: 5,
            unit_plural: 6,
            ingredient: 30,
            steps: 3,
            step: 120,
            durations: vec![600],
        }
    }
}

impl Rc {
    fn largest() -> Self {
        Rc {
            name: TITLE_MAX,
            yield_text: YIELD_MAX,
            times: TITLE_MAX,
            ingredients: INGREDIENTS_MAX,
            unit: UNIT_MAX,
            unit_plural: UNIT_MAX,
            ingredient: INGREDIENT_MAX,
            steps: STEPS_MAX,
            step: STEP_MAX,
            durations: vec![DURATION_MAX_S; DURATIONS_MAX],
        }
    }

    fn raw(&self, s: Style) -> Vec<u8> {
        let mut out = vec![0x84, 1, 0, 7];
        let mut e = Encoder::new(&mut out);
        s.open(&mut e, 10);
        e.bytes(&[7; 16]).unwrap().u32(u32::MAX).unwrap();
        e.str(&"n".repeat(self.name)).unwrap();
        e.f32(4.0).unwrap();
        e.str(&"y".repeat(self.yield_text)).unwrap();
        e.str(&"é".repeat(self.times / 2)).unwrap();
        s.list(&mut e, self.ingredients);
        for _ in 0..self.ingredients {
            s.open(&mut e, 5);
            e.bool(false).unwrap().f32(1.5).unwrap();
            e.str(&"u".repeat(self.unit)).unwrap();
            e.str(&"p".repeat(self.unit_plural)).unwrap();
            e.str(&"i".repeat(self.ingredient)).unwrap();
            s.close(&mut e);
        }
        s.end_list(&mut e);
        s.list(&mut e, self.steps);
        for i in 0..self.steps {
            s.open(&mut e, 4);
            e.bool(false).unwrap().bool(i > 0).unwrap();
            e.str(&"s".repeat(self.step)).unwrap();
            s.list(&mut e, self.durations.len());
            for secs in &self.durations {
                e.u32(*secs).unwrap();
            }
            s.end_list(&mut e);
            s.close(&mut e);
        }
        s.end_list(&mut e);
        e.u16(u16::MAX).unwrap().u32(u32::MAX).unwrap();
        s.close(&mut e);
        out
    }

    fn with<R>(&self, f: impl FnOnce(&Recipe) -> R) -> R {
        let name = "n".repeat(self.name);
        let yield_text = "y".repeat(self.yield_text);
        let times = "é".repeat(self.times / 2);
        let unit = "u".repeat(self.unit);
        let unit_plural = "p".repeat(self.unit_plural);
        let ingredient = "i".repeat(self.ingredient);
        let step = "s".repeat(self.step);
        let ingredients: Vec<_> = (0..self.ingredients)
            .map(|_| Ingredient {
                heading: false,
                amount: 1.5,
                unit: &unit,
                unit_plural: &unit_plural,
                text: &ingredient,
            })
            .collect();
        let steps: Vec<_> = (0..self.steps)
            .map(|i| Step {
                heading: false,
                continues: i > 0,
                text: &step,
                durations: List::from(&self.durations[..]),
            })
            .collect();
        f(&Recipe {
            id: ID,
            etag: u32::MAX,
            name: &name,
            yields: 4.0,
            yield_text: &yield_text,
            times: &times,
            ingredients: List::from(&ingredients[..]),
            steps: List::from(&steps[..]),
            more: u16::MAX,
            photo: Some(PictureId(u32::MAX)),
        })
    }
}

fn read(bytes: &[u8]) -> Result<ToDevice<'_>, Error> {
    match decode::<ToDevice>(bytes)? {
        Read::Message(m) => Ok(m),
        other => panic!("read {other:?}"),
    }
}

fn write(message: &ToDevice) -> Result<Vec<u8>, EncodeError> {
    let mut buf = vec![0; 64 * 1024];
    let n = encode_into(message, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

#[test]
fn a_small_cookbook_is_these_bytes_and_reads_back() {
    let categories = [Category("Mains")];
    let entries = [Entry {
        id: ID,
        name: "Soup",
        categories: 1,
    }];
    let cookbook = Cookbook {
        etag: 1,
        categories: List::from(&categories[..]),
        more_categories: 2,
        recipes: List::from(&entries[..]),
        more: 0,
    };
    let message = ToDevice::Cookbook(cookbook);
    let item = [&[0x50][..], &[7; 16], &[0x64], b"Soup"].concat();
    let expected = [
        &[0x84, 1, 0, 6, 0x85, 1, 0x81, 0x65][..],
        b"Mains",
        &[2, 0x81, 0x83],
        &item,
        &[1, 0],
    ]
    .concat();
    assert_eq!(encode(&message), expected);
    assert_eq!(read(&expected).unwrap(), message);
}

#[test]
fn a_small_recipe_is_these_bytes_and_reads_back() {
    let ingredients = [Ingredient {
        heading: false,
        amount: 2.0,
        unit: "",
        unit_plural: "",
        text: "onions",
    }];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Chop.",
        durations: List::from(&[300][..]),
    }];
    let recipe = Recipe {
        id: ID,
        etag: 2,
        name: "Soup",
        yields: 4.0,
        yield_text: "",
        times: "1 h",
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
        photo: Some(PictureId(3)),
    };
    let message = ToDevice::Recipe(recipe);
    let expected = [
        &[0x84, 1, 0, 7, 0x8a, 0x50][..],
        &[7; 16],
        &[2, 0x64],
        b"Soup",
        // 4.0 as a float, no yield text.
        &[0xfa, 0x40, 0x80, 0, 0, 0x60, 0x63],
        b"1 h",
        // 2.0 as a float, no unit and no plural.
        &[0x81, 0x85, 0xf4, 0xfa, 0x40, 0, 0, 0, 0x60, 0x60, 0x66],
        b"onions",
        &[0x81, 0x84, 0xf4, 0xf4, 0x65],
        b"Chop.",
        // No more, and the photo.
        &[0x81, 0x19, 0x01, 0x2c, 0, 3],
    ]
    .concat();
    assert_eq!(encode(&message), expected);
    assert_eq!(read(&expected).unwrap(), message);
}

#[test]
fn the_largest_cookbook_is_this_many_bytes_and_reads_back() {
    let bytes = Cb::largest().with(|c| write(&ToDevice::Cookbook(*c)).unwrap());
    assert_eq!(bytes.len(), 38_485);
    assert!(bytes.len() <= 40 * 1024);
    assert_eq!(bytes, Cb::largest().raw(Style::default()));
    let ToDevice::Cookbook(c) = read(&bytes).unwrap() else {
        panic!("not a cookbook")
    };
    assert_eq!((c.categories.len(), c.recipes.len()), (32, 512));
    assert_eq!(c.recipes.iter().last().unwrap().name.len(), NAME_MAX);
}

#[test]
fn the_largest_recipe_is_this_many_bytes_and_reads_back() {
    let bytes = Rc::largest().with(|r| write(&ToDevice::Recipe(*r)).unwrap());
    assert_eq!(bytes.len(), 28_658);
    assert!(bytes.len() <= 28 * 1024);
    assert_eq!(bytes, Rc::largest().raw(Style::default()));
    let ToDevice::Recipe(r) = read(&bytes).unwrap() else {
        panic!("not a recipe")
    };
    assert_eq!((r.ingredients.len(), r.steps.len()), (64, 48));
    let last = r.steps.iter().last().unwrap();
    assert!(last.durations.iter().eq([DURATION_MAX_S; 3]));
}

#[test]
fn every_cookbook_bound_holds_at_the_bound_and_is_refused_one_past_it_both_ways() {
    type Set = fn(&mut Cb, usize);
    let bounds: [(&str, Set, usize); 4] = [
        ("categories", |c, n| c.categories = n, CATEGORIES_MAX),
        ("category name", |c, n| c.category = n, CATEGORY_MAX),
        ("recipes", |c, n| c.entries = n, RECIPES_MAX),
        ("recipe name", |c, n| c.entry_name = n, NAME_MAX),
    ];
    for (what, set, bound) in bounds {
        let mut at = Cb::default();
        set(&mut at, bound);
        at.bits = 0;
        let mut over = at.clone();
        set(&mut over, bound + 1);
        let bytes = at.raw(Style::default());
        assert_eq!(
            at.with(|c| write(&ToDevice::Cookbook(*c))),
            Ok(bytes.clone()),
            "{what}"
        );
        assert!(read(&bytes).is_ok(), "{what} at the bound");
        assert_eq!(
            over.with(|c| write(&ToDevice::Cookbook(*c))),
            Err(EncodeError::Invalid),
            "{what} written"
        );
        assert!(read(&over.raw(Style::default())).is_err(), "{what} read");
    }
}

#[test]
fn a_cookbook_id_that_is_not_16_bytes_is_refused() {
    for id_len in [0, 15, 17] {
        let cookbook = Cb {
            id_len,
            ..Cb::default()
        };
        assert!(read(&cookbook.raw(Style::default())).is_err(), "{id_len}");
    }
}

#[test]
fn every_recipe_bound_holds_at_the_bound_and_is_refused_one_past_it_both_ways() {
    type Set = fn(&mut Rc, usize);
    let bounds: [(&str, Set, usize); 9] = [
        ("name", |r, n| r.name = n, TITLE_MAX),
        ("yield text", |r, n| r.yield_text = n, YIELD_MAX),
        ("times", |r, n| r.times = n, TITLE_MAX),
        ("ingredients", |r, n| r.ingredients = n, INGREDIENTS_MAX),
        ("unit", |r, n| r.unit = n, UNIT_MAX),
        ("unit plural", |r, n| r.unit_plural = n, UNIT_MAX),
        ("ingredient text", |r, n| r.ingredient = n, INGREDIENT_MAX),
        ("steps", |r, n| r.steps = n, STEPS_MAX),
        ("step text", |r, n| r.step = n, STEP_MAX),
    ];
    for (what, set, bound) in bounds {
        let mut at = Rc::default();
        set(&mut at, bound);
        let mut over = at.clone();
        set(&mut over, bound + if what == "times" { 2 } else { 1 });
        let bytes = at.raw(Style::default());
        assert_eq!(
            at.with(|r| write(&ToDevice::Recipe(*r))),
            Ok(bytes.clone()),
            "{what}"
        );
        assert!(read(&bytes).is_ok(), "{what} at the bound");
        assert_eq!(
            over.with(|r| write(&ToDevice::Recipe(*r))),
            Err(EncodeError::Invalid),
            "{what} written"
        );
        assert!(read(&over.raw(Style::default())).is_err(), "{what} read");
    }
}

#[test]
fn a_step_takes_three_timers_of_ten_seconds_to_a_day_and_refuses_the_rest_both_ways() {
    let timers = |durations: &[u32]| Rc {
        durations: durations.to_vec(),
        ..Rc::default()
    };
    for ok in [&[][..], &[DURATION_MIN_S], &[60, 120, DURATION_MAX_S]] {
        let recipe = timers(ok);
        assert!(read(&recipe.raw(Style::default())).is_ok(), "{ok:?}");
        assert!(recipe.with(|r| write(&ToDevice::Recipe(*r))).is_ok());
    }
    for bad in [
        &[DURATION_MIN_S - 1][..],
        &[600, 0],
        &[60, 60, 60, 60],
        &[DURATION_MAX_S + 1],
    ] {
        let recipe = timers(bad);
        assert!(read(&recipe.raw(Style::default())).is_err(), "{bad:?}");
        assert_eq!(
            recipe.with(|r| write(&ToDevice::Recipe(*r))),
            Err(EncodeError::Invalid),
            "{bad:?}"
        );
    }
}

#[test]
fn later_fields_and_arrays_of_no_set_length_read_as_the_plain_message() {
    for (later, indefinite) in [(true, false), (false, true), (true, true)] {
        let style = Style { later, indefinite };
        let (cb, rc) = (Cb::default(), Rc::default());
        for (plain, varied) in [
            (cb.raw(Style::default()), cb.raw(style)),
            (rc.raw(Style::default()), rc.raw(style)),
        ] {
            assert_ne!(plain, varied);
            assert_eq!(
                read(&varied).unwrap(),
                read(&plain).unwrap(),
                "{later} {indefinite}"
            );
        }
    }
}

#[test]
fn a_cookbook_or_recipe_short_of_a_field_is_refused() {
    for bytes in [
        // Two of the cookbook's five fields.
        vec![0x84, 1, 0, 6, 0x82, 1, 0x80],
        // One of the recipe's seven.
        [&[0x84, 1, 0, 7, 0x81, 0x50][..], &[7; 16]].concat(),
    ] {
        assert!(read(&bytes).is_err(), "{bytes:?}");
    }
}

#[test]
fn a_heading_step_that_continues_or_has_timers_is_refused() {
    let step = |heading, continues, timers: &'static [u32]| Step {
        heading,
        continues,
        text: "Stir.",
        durations: List::from(timers),
    };
    let written = |steps: &[Step]| {
        write(&ToDevice::Recipe(Recipe {
            id: ID,
            etag: 1,
            name: "Soup",
            yields: 0.0,
            yield_text: "",
            times: "",
            ingredients: List::from(&[][..]),
            steps: List::from(steps),
            more: 0,
            photo: None,
        }))
    };
    let shown = [
        step(true, false, &[]),
        step(false, false, &[60]),
        step(false, true, &[]),
    ];
    assert!(read(&written(&shown).unwrap()).is_ok());
    assert_eq!(
        written(&[step(true, false, &[60])]),
        Err(EncodeError::Invalid)
    );
    assert_eq!(written(&[step(true, true, &[])]), Err(EncodeError::Invalid));
}

#[test]
fn a_list_counts_itself_however_it_was_sent() {
    for indefinite in [false, true] {
        let style = Style {
            later: false,
            indefinite,
        };
        let bytes = Cb::default().raw(style);
        let ToDevice::Cookbook(c) = read(&bytes).unwrap() else {
            panic!("not a cookbook")
        };
        assert_eq!((c.categories.len(), c.recipes.len()), (3, 4));
    }
}

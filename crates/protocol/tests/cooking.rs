//! The cookbook and a recipe on the wire: round trips, the bytes of a small one of each, the
//! largest of each, every bound refused when reading and when writing, items a later minor
//! may add, and a reader that predates them.

use minicbor::Encoder;
use minicbor::decode::Error as CborError;
use minicbor::encode::{self, Write};
use protocol::cooking::*;
use protocol::{Date, EncodeError, Error, Message, Read, ToDevice, decode, encode, encode_into};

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
    days: usize,
    meals: usize,
    meal_name: usize,
    categories: usize,
    category: usize,
    day_more: u16,
    more_categories: u16,
    entries: usize,
    entry_name: usize,
    bits: u32,
    id_len: usize,
}

impl Default for Cb {
    fn default() -> Self {
        Cb {
            days: 2,
            meals: 2,
            meal_name: 10,
            categories: 3,
            category: 8,
            day_more: 2,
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
            days: PLANNED_DAYS,
            meals: PLANNED_MAX,
            meal_name: NAME_MAX,
            categories: CATEGORIES_MAX,
            category: CATEGORY_MAX,
            day_more: u16::MAX,
            more_categories: u16::MAX,
            entries: RECIPES_MAX,
            entry_name: NAME_MAX,
            bits: u32::MAX,
            id_len: 16,
        }
    }

    fn raw(&self, s: Style) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(4)
            .unwrap()
            .u16(1)
            .unwrap()
            .u16(0)
            .unwrap()
            .u64(6)
            .unwrap();
        s.open(&mut e, 8);
        e.i32(19_000)
            .unwrap()
            .u32(u32::MAX)
            .unwrap()
            .bool(true)
            .unwrap();
        s.list(&mut e, self.days);
        for _ in 0..self.days {
            s.open(&mut e, 2);
            s.list(&mut e, self.meals);
            for _ in 0..self.meals {
                s.open(&mut e, 2);
                e.bytes(&vec![7; self.id_len]).unwrap();
                e.str(&"m".repeat(self.meal_name)).unwrap();
                s.close(&mut e);
            }
            s.end_list(&mut e);
            e.u16(self.day_more).unwrap();
            s.close(&mut e);
        }
        s.end_list(&mut e);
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
        let meal_name = "m".repeat(self.meal_name);
        let category = "c".repeat(self.category);
        let entry_name = "r".repeat(self.entry_name);
        let meals: Vec<_> = (0..self.meals)
            .map(|_| Planned {
                id: ID,
                name: &meal_name,
            })
            .collect();
        let days = vec![
            Day {
                meals: List::from(&meals[..]),
                more: self.day_more
            };
            self.days
        ];
        let categories: Vec<_> = (0..self.categories).map(|_| Category(&category)).collect();
        let entries: Vec<_> = (0..self.entries)
            .map(|_| Entry {
                id: ID,
                name: &entry_name,
                categories: self.bits,
            })
            .collect();
        f(&Cookbook {
            date: Date(19_000),
            rev: u32::MAX,
            partial: true,
            planned: List::from(&days[..]),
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
    meta: usize,
    ingredients: usize,
    quantity: usize,
    ingredient: usize,
    steps: usize,
    step: usize,
    durations: Vec<u32>,
    id_len: usize,
}

impl Default for Rc {
    fn default() -> Self {
        Rc {
            name: 20,
            meta: 16,
            ingredients: 3,
            quantity: 5,
            ingredient: 30,
            steps: 3,
            step: 120,
            durations: vec![600],
            id_len: 16,
        }
    }
}

impl Rc {
    fn largest() -> Self {
        Rc {
            name: TITLE_MAX,
            meta: TITLE_MAX,
            ingredients: INGREDIENTS_MAX,
            quantity: QUANTITY_MAX,
            ingredient: INGREDIENT_MAX,
            steps: STEPS_MAX,
            step: STEP_MAX,
            durations: vec![DURATION_MAX_S; DURATIONS_MAX],
            id_len: 16,
        }
    }

    fn raw(&self, s: Style) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(4)
            .unwrap()
            .u16(1)
            .unwrap()
            .u16(0)
            .unwrap()
            .u64(7)
            .unwrap();
        s.open(&mut e, 8);
        e.bytes(&vec![7; self.id_len])
            .unwrap()
            .u32(u32::MAX)
            .unwrap();
        e.str(&"n".repeat(self.name)).unwrap();
        e.str(&"é".repeat(self.meta / 2)).unwrap();
        e.u32(u32::MAX).unwrap();
        s.list(&mut e, self.ingredients);
        for _ in 0..self.ingredients {
            s.open(&mut e, 3);
            e.bool(false).unwrap();
            e.str(&"q".repeat(self.quantity)).unwrap();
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
        e.u16(u16::MAX).unwrap();
        s.close(&mut e);
        out
    }

    fn with<R>(&self, f: impl FnOnce(&Recipe) -> R) -> R {
        let name = "n".repeat(self.name);
        let meta = "é".repeat(self.meta / 2);
        let quantity = "q".repeat(self.quantity);
        let ingredient = "i".repeat(self.ingredient);
        let step = "s".repeat(self.step);
        let ingredients: Vec<_> = (0..self.ingredients)
            .map(|_| Ingredient {
                heading: false,
                quantity: &quantity,
                text: &ingredient,
            })
            .collect();
        let steps: Vec<_> = (0..self.steps)
            .map(|i| Step {
                heading: false,
                continues: i > 0,
                text: &step,
                // Out of bounds, a step's timers cannot be built: it stays empty and the
                // value is refused for what it can hold.
                durations: Durations::new(&self.durations).unwrap_or_default(),
            })
            .collect();
        f(&Recipe {
            id: ID,
            rev: u32::MAX,
            name: &name,
            meta: &meta,
            photo: Some(u32::MAX),
            ingredients: List::from(&ingredients[..]),
            steps: List::from(&steps[..]),
            more: u16::MAX,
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
    let planned = [Planned {
        id: ID,
        name: "Soup",
    }];
    let days = [
        Day {
            meals: List::from(&planned[..]),
            more: 0,
        },
        Day {
            meals: List::from(&[][..]),
            more: 3,
        },
    ];
    let categories = [Category("Mains")];
    let entries = [Entry {
        id: ID,
        name: "Soup",
        categories: 1,
    }];
    let cookbook = Cookbook {
        date: Date(3),
        rev: 1,
        partial: false,
        planned: List::from(&days[..]),
        categories: List::from(&categories[..]),
        more_categories: 2,
        recipes: List::from(&entries[..]),
        more: 0,
    };
    let message = ToDevice::Cookbook(cookbook);
    let item = [&[0x50][..], &[7; 16], &[0x64], b"Soup"].concat();
    let expected = [
        &[0x84, 1, 0, 6, 0x88, 3, 1, 0xf4, 0x82, 0x82, 0x81, 0x82][..],
        &item,
        &[0, 0x82, 0x80, 3, 0x81, 0x65],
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
        quantity: "2",
        text: "onions",
    }];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Chop.",
        durations: Durations::new(&[300]).unwrap(),
    }];
    let recipe = Recipe {
        id: ID,
        rev: 2,
        name: "Soup",
        meta: "Serves 4",
        photo: None,
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
    };
    let message = ToDevice::Recipe(recipe);
    let expected = [
        &[0x84, 1, 0, 7, 0x88, 0x50][..],
        &[7; 16],
        &[2, 0x64],
        b"Soup",
        &[0x68],
        b"Serves 4",
        &[0xf6, 0x81, 0x83, 0xf4, 0x61],
        b"2",
        &[0x66],
        b"onions",
        &[0x81, 0x84, 0xf4, 0xf4, 0x65],
        b"Chop.",
        &[0x81, 0x19, 0x01, 0x2c, 0],
    ]
    .concat();
    assert_eq!(encode(&message), expected);
    assert_eq!(read(&expected).unwrap(), message);
}

#[test]
fn the_largest_cookbook_is_this_many_bytes_and_reads_back() {
    let bytes = Cb::largest().with(|c| write(&ToDevice::Cookbook(*c)).unwrap());
    assert_eq!(bytes.len(), 39_588);
    assert!(bytes.len() <= 40 * 1024);
    assert_eq!(bytes, Cb::largest().raw(Style::default()));
    let ToDevice::Cookbook(c) = read(&bytes).unwrap() else {
        panic!("not a cookbook")
    };
    assert_eq!(
        (c.planned.len(), c.categories.len(), c.recipes.len()),
        (2, 32, 512)
    );
    assert_eq!(c.planned.iter().next().unwrap().meals.len(), 8);
    assert_eq!(c.recipes.iter().last().unwrap().name.len(), NAME_MAX);
}

#[test]
fn the_largest_recipe_is_this_many_bytes_and_reads_back() {
    let bytes = Rc::largest().with(|r| write(&ToDevice::Recipe(*r)).unwrap());
    assert_eq!(bytes.len(), 27_787);
    assert!(bytes.len() <= 28 * 1024);
    assert_eq!(bytes, Rc::largest().raw(Style::default()));
    let ToDevice::Recipe(r) = read(&bytes).unwrap() else {
        panic!("not a recipe")
    };
    assert_eq!((r.ingredients.len(), r.steps.len()), (64, 48));
    assert_eq!(
        r.steps.iter().last().unwrap().durations.as_slice(),
        [DURATION_MAX_S; 3]
    );
}

#[test]
fn every_cookbook_bound_holds_at_the_bound_and_is_refused_one_past_it_both_ways() {
    type Set = fn(&mut Cb, usize);
    let bounds: [(&str, Set, usize); 7] = [
        ("days", |c, n| c.days = n, PLANNED_DAYS),
        ("meals in a day", |c, n| c.meals = n, PLANNED_MAX),
        ("planned name", |c, n| c.meal_name = n, NAME_MAX),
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
fn a_recipe_in_a_category_that_is_not_listed_is_refused_both_ways() {
    let listed = Cb {
        categories: 3,
        bits: 0b111,
        ..Cb::default()
    };
    let unlisted = Cb {
        bits: 0b1000,
        ..listed.clone()
    };
    assert!(read(&listed.raw(Style::default())).is_ok());
    assert!(read(&unlisted.raw(Style::default())).is_err());
    assert_eq!(
        unlisted.with(|c| write(&ToDevice::Cookbook(*c))),
        Err(EncodeError::Invalid)
    );
    // No categories at all lists none.
    let none = Cb {
        categories: 0,
        bits: 1,
        ..Cb::default()
    };
    assert!(read(&none.raw(Style::default())).is_err());
}

#[test]
fn every_recipe_bound_holds_at_the_bound_and_is_refused_one_past_it_both_ways() {
    type Set = fn(&mut Rc, usize);
    let bounds: [(&str, Set, usize); 7] = [
        ("name", |r, n| r.name = n, TITLE_MAX),
        ("meta", |r, n| r.meta = n, TITLE_MAX),
        ("ingredients", |r, n| r.ingredients = n, INGREDIENTS_MAX),
        ("quantity", |r, n| r.quantity = n, QUANTITY_MAX),
        ("ingredient text", |r, n| r.ingredient = n, INGREDIENT_MAX),
        ("steps", |r, n| r.steps = n, STEPS_MAX),
        ("step text", |r, n| r.step = n, STEP_MAX),
    ];
    for (what, set, bound) in bounds {
        let mut at = Rc::default();
        set(&mut at, bound);
        let mut over = at.clone();
        set(&mut over, bound + if what == "meta" { 2 } else { 1 });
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
fn a_step_takes_three_timers_of_a_minute_or_more_and_refuses_the_rest_both_ways() {
    assert!(Durations::new(&[60, 61, DURATION_MAX_S]).is_some());
    assert!(Durations::new(&[60, 60, 60, 60]).is_none());
    assert!(Durations::new(&[DURATION_MAX_S + 1]).is_none());
    assert!(Durations::new(&[u32::MAX]).is_none());
    assert!(Durations::new(&[59]).is_none());
    assert!(Durations::new(&[0]).is_none());
    let timers = |durations: &[u32]| Rc {
        durations: durations.to_vec(),
        ..Rc::default()
    };
    for ok in [&[][..], &[60], &[60, 120, 180]] {
        assert!(read(&timers(ok).raw(Style::default())).is_ok(), "{ok:?}");
    }
    for bad in [
        &[59][..],
        &[600, 0],
        &[60, 60, 60, 60],
        &[DURATION_MAX_S + 1],
    ] {
        assert!(read(&timers(bad).raw(Style::default())).is_err(), "{bad:?}");
    }
    // The text of 301 bytes with a timer beside it is refused for the text, not the timer.
    let long = Rc {
        step: STEP_MAX + 1,
        ..Rc::default()
    };
    assert!(read(&long.raw(Style::default())).is_err());
}

#[test]
fn a_recipe_with_a_photo_and_without_one_reads_back() {
    for photo in [Some(0), Some(u32::MAX), None] {
        let recipe = Recipe {
            id: ID,
            rev: 9,
            name: "Soup",
            meta: "",
            photo,
            ingredients: List::from(&[][..]),
            steps: List::from(&[][..]),
            more: 0,
        };
        let message = ToDevice::Recipe(recipe);
        assert_eq!(read(&encode(&message)).unwrap(), message, "{photo:?}");
    }
}

#[test]
fn later_fields_and_arrays_of_no_set_length_read_as_the_plain_message() {
    for (later, indefinite) in [(true, false), (false, true), (true, true)] {
        let style = Style { later, indefinite };
        let cb = Cb {
            days: 2,
            ..Cb::default()
        };
        let plain = cb.raw(Style::default());
        let varied = cb.raw(style);
        assert_ne!(plain, varied);
        assert_eq!(
            read(&varied).unwrap(),
            read(&plain).unwrap(),
            "{later} {indefinite}"
        );
        let rc = Rc::default();
        let plain = rc.raw(Style::default());
        let varied = rc.raw(style);
        assert_ne!(plain, varied);
        assert_eq!(
            read(&varied).unwrap(),
            read(&plain).unwrap(),
            "{later} {indefinite}"
        );
    }
}

#[test]
fn a_cookbook_or_recipe_short_of_a_field_is_refused() {
    for bytes in [
        // Four of the cookbook's seven fields.
        [&[0x84, 1, 0, 6, 0x84, 3, 1, 0xf4, 0x80][..]].concat(),
        // One of the recipe's eight.
        [&[0x84, 1, 0, 7, 0x81, 0x50][..], &[7; 16]].concat(),
    ] {
        assert!(read(&bytes).is_err(), "{bytes:?}");
    }
}

/// A reader of today's messages: types 0 to 4, and nothing it does not know.
#[derive(Debug, PartialEq)]
struct Today;

impl<'b> Message<'b> for Today {
    fn type_id(&self) -> u64 {
        0
    }

    fn encode_body<W: Write>(
        &self,
        _: &mut minicbor::Encoder<W>,
    ) -> Result<(), encode::Error<W::Error>> {
        Ok(())
    }

    fn decode_body(type_id: u64, d: &mut minicbor::Decoder<'b>) -> Result<Option<Self>, CborError> {
        if type_id > 4 {
            return Ok(None);
        }
        d.skip()?;
        Ok(Some(Today))
    }
}

#[test]
fn a_reader_of_today_sees_a_cookbook_and_a_recipe_as_unknown() {
    let cookbook = Cb::default().raw(Style::default());
    let recipe = Rc::default().raw(Style::default());
    for bytes in [cookbook, recipe] {
        assert_eq!(decode::<Today>(&bytes).unwrap(), Read::Unknown);
    }
    let heartbeat = [0x84, 1, 0, 1, 0x80];
    assert_eq!(decode::<Today>(&heartbeat).unwrap(), Read::Message(Today));
}

/// A recipe from steps and ingredients as given, written and read.
fn shown(ingredients: &[Ingredient], steps: &[Step]) -> (Result<Vec<u8>, EncodeError>, bool) {
    let recipe = Recipe {
        id: ID,
        rev: 1,
        name: "Soup",
        meta: "",
        photo: None,
        ingredients: List::from(ingredients),
        steps: List::from(steps),
        more: 0,
    };
    let written = write(&ToDevice::Recipe(recipe));
    let readable = written.as_ref().is_ok_and(|bytes| read(bytes).is_ok());
    (written, readable)
}

fn step(heading: bool, continues: bool, timers: &[u32]) -> Step<'static> {
    Step {
        heading,
        continues,
        text: "Stir.",
        durations: Durations::new(timers).unwrap(),
    }
}

#[test]
fn steps_and_ingredients_the_page_cannot_show_are_refused_and_the_rest_read() {
    let ok = |ingredients: &[Ingredient], steps: &[Step]| {
        let (written, readable) = shown(ingredients, steps);
        assert!(written.is_ok() && readable);
    };
    let refused = |ingredients: &[Ingredient], steps: &[Step]| {
        assert_eq!(shown(ingredients, steps).0, Err(EncodeError::Invalid));
    };
    let heading = |quantity| Ingredient {
        heading: true,
        quantity,
        text: "For the sauce",
    };
    ok(
        &[heading("")],
        &[step(true, false, &[]), step(false, false, &[60])],
    );
    ok(
        &[],
        &[
            step(false, false, &[]),
            step(false, true, &[60]),
            step(false, true, &[]),
        ],
    );
    // A heading with timers, a heading that continues, a first step that continues, a part
    // that continues a heading, and a heading ingredient with a quantity.
    refused(&[], &[step(true, false, &[60])]);
    refused(&[], &[step(false, false, &[]), step(true, true, &[])]);
    refused(&[], &[step(false, true, &[])]);
    refused(&[], &[step(true, false, &[]), step(false, true, &[])]);
    refused(&[heading("2")], &[]);
}

#[test]
fn the_same_are_refused_when_read() {
    let raw = |ingredient: (bool, &str), steps: &[(bool, bool, u32)]| {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(4)
            .unwrap()
            .u16(1)
            .unwrap()
            .u16(0)
            .unwrap()
            .u64(7)
            .unwrap();
        e.array(8).unwrap().bytes(&[7; 16]).unwrap().u32(1).unwrap();
        e.str("Soup").unwrap().str("").unwrap().null().unwrap();
        e.array(1).unwrap().array(3).unwrap();
        e.bool(ingredient.0)
            .unwrap()
            .str(ingredient.1)
            .unwrap()
            .str("x")
            .unwrap();
        e.array(steps.len() as u64).unwrap();
        for (heading, continues, timer) in steps {
            e.array(4)
                .unwrap()
                .bool(*heading)
                .unwrap()
                .bool(*continues)
                .unwrap();
            e.str("Stir.").unwrap();
            e.array(u64::from(*timer > 0)).unwrap();
            if *timer > 0 {
                e.u32(*timer).unwrap();
            }
        }
        e.u16(0).unwrap();
        out
    };
    assert!(read(&raw((false, "2"), &[(false, false, 60), (false, true, 0)])).is_ok());
    assert!(read(&raw((true, ""), &[(true, false, 0)])).is_ok());
    for (ingredient, steps) in [
        ((true, "2"), &[][..]),
        ((false, "2"), &[(true, false, 60)][..]),
        ((false, "2"), &[(false, false, 0), (true, true, 0)][..]),
        ((false, "2"), &[(false, true, 0)][..]),
        ((false, "2"), &[(true, false, 0), (false, true, 0)][..]),
        ((false, "2"), &[(false, false, DURATION_MAX_S + 1)][..]),
    ] {
        assert!(
            read(&raw(ingredient, steps)).is_err(),
            "{ingredient:?} {steps:?}"
        );
    }
}

#[test]
fn a_cookbook_with_64_or_more_categories_is_refused_without_a_panic() {
    for categories in [CATEGORIES_MAX + 1, 64, 65, 70] {
        let cookbook = Cb {
            categories,
            bits: 0,
            ..Cb::default()
        };
        assert_eq!(
            cookbook.with(|c| write(&ToDevice::Cookbook(*c))),
            Err(EncodeError::Invalid),
            "{categories}"
        );
        assert!(
            read(&cookbook.raw(Style::default())).is_err(),
            "{categories}"
        );
    }
}

#[test]
fn what_a_cap_left_out_is_counted_and_a_list_counts_itself_however_it_was_sent() {
    for indefinite in [false, true] {
        let style = Style {
            later: false,
            indefinite,
        };
        let bytes = Cb::default().raw(style);
        let ToDevice::Cookbook(c) = read(&bytes).unwrap() else {
            panic!("not a cookbook")
        };
        assert_eq!((c.more_categories, c.more), (1, u16::MAX));
        assert_eq!(
            (c.categories.len(), c.recipes.len(), c.planned.len()),
            (3, 4, 2)
        );
        let days: Vec<_> = c.planned.iter().collect();
        assert_eq!(days.iter().map(|d| d.more).collect::<Vec<_>>(), [2, 2]);
        assert_eq!(days[0].meals.len(), 2);
        assert!(!days[0].meals.is_empty());
    }
    let empty = Cb {
        meals: 0,
        entries: 0,
        categories: 0,
        bits: 0,
        ..Cb::default()
    };
    let bytes = empty.raw(Style::default());
    let ToDevice::Cookbook(c) = read(&bytes).unwrap() else {
        panic!("not a cookbook")
    };
    assert!(c.recipes.is_empty() && c.categories.is_empty());
    assert!(c.planned.iter().all(|d| d.meals.is_empty()));
}

#[test]
fn a_small_photo_is_these_bytes_and_reads_back() {
    let photo = Photo {
        id: ID,
        rev: 0x0102_0304,
        width: 4,
        height: 2,
        pixels: &[0x78, 0x9c, 0xff],
    };
    let message = ToDevice::Photo(photo);
    let expected = [
        &[0x84, 1, 0, 8, 0x85, 0x50][..],
        &[7; 16],
        &[0x1a, 1, 2, 3, 4, 4, 2, 0x43, 0x78, 0x9c, 0xff],
    ]
    .concat();
    assert_eq!(encode(&message), expected);
    assert_eq!(read(&expected).unwrap(), message);
}

#[test]
fn a_photo_may_fill_its_cache_slot_and_no_more() {
    let photo = |pixels: &[u8]| {
        let message = ToDevice::Photo(Photo {
            id: ID,
            rev: u32::MAX,
            width: u16::MAX,
            height: u16::MAX,
            pixels,
        });
        let mut buf = vec![0; 128 * 1024];
        encode_into(&message, &mut buf)
    };
    assert_eq!(photo(&vec![9; PHOTO_PIXELS_MAX]), Ok(PHOTO_MESSAGE_MAX));
    assert_eq!(
        photo(&vec![9; PHOTO_PIXELS_MAX + 1]),
        Err(EncodeError::Invalid)
    );
    assert_eq!(photo(&[]), Err(EncodeError::Invalid));
}

#[test]
fn a_photo_with_no_size_or_no_pixels_or_too_many_or_too_few_fields_is_refused_on_reading() {
    let with = |width: u8, height: u8, pixels: usize| {
        let mut bytes = vec![0x84, 1, 0, 8, 0x85, 0x50];
        bytes.extend([7; 16]);
        bytes.extend([1, width, height, 0x5a]);
        bytes.extend(u32::try_from(pixels).unwrap().to_be_bytes());
        bytes.extend(vec![0; pixels]);
        bytes
    };
    assert!(read(&with(4, 2, 9)).is_ok());
    assert!(read(&with(4, 2, PHOTO_PIXELS_MAX)).is_ok());
    assert!(read(&with(0, 2, 9)).is_err());
    assert!(read(&with(4, 0, 9)).is_err());
    assert!(read(&with(4, 2, 0)).is_err());
    assert!(read(&with(4, 2, PHOTO_PIXELS_MAX + 1)).is_err());
    // Three of the five fields.
    let short = [&[0x84, 1, 0, 8, 0x83, 0x50][..], &[7; 16], &[1, 4]].concat();
    assert!(read(&short).is_err());
}

#[test]
fn a_photo_reads_with_a_later_field_after_it_and_in_an_array_of_no_set_length() {
    let plain = [
        &[0x84, 1, 0, 8, 0x85, 0x50][..],
        &[7; 16],
        &[1, 4, 2, 0x41, 5],
    ]
    .concat();
    let later = [
        &[0x84, 1, 0, 8, 0x86, 0x50][..],
        &[7; 16],
        &[1, 4, 2, 0x41, 5, 0x65],
        b"later",
    ]
    .concat();
    let open = [
        &[0x84, 1, 0, 8, 0x9f, 0x50][..],
        &[7; 16],
        &[1, 4, 2, 0x41, 5, 0xff],
    ]
    .concat();
    let want = read(&plain).unwrap();
    assert_eq!(read(&later).unwrap(), want);
    assert_eq!(read(&open).unwrap(), want);
}

#[test]
fn a_reader_of_today_sees_a_photo_as_unknown() {
    let photo = [
        &[0x84, 1, 0, 8, 0x85, 0x50][..],
        &[7; 16],
        &[1, 4, 2, 0x41, 5],
    ]
    .concat();
    assert_eq!(decode::<Today>(&photo).unwrap(), Read::Unknown);
}

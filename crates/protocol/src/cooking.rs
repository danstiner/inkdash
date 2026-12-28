//! The cookbook and a recipe: what the cook pages show, as the add-on shaped them.
//!
//! Each is one message, sent only in answer to the device's request. Every list and text has a
//! bound, checked on read and on encode. Lists are read in place ([`List`]): they allocate
//! nothing. Arrays may have no set length, and a reader skips items after the last it knows,
//! which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::ETag;
use crate::list::{Fields, List};

/// A recipe's id: the 16 bytes of its UUID. The add-on leaves out, and counts, a recipe whose id
/// is no UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(transparent)]
pub struct RecipeId(#[cbor(n(0), with = "minicbor::bytes")] pub [u8; 16]);

/// The most categories, one bit each in an [`Entry`]'s set.
pub const CATEGORIES_MAX: usize = 32;
/// The longest category name, in bytes.
pub const CATEGORY_MAX: usize = 32;
/// The most recipes a cookbook lists.
pub const RECIPES_MAX: usize = 512;
/// The longest name of a listed recipe, in bytes.
pub const NAME_MAX: usize = 48;
/// The longest name of the recipe itself, and its times, in bytes.
pub const TITLE_MAX: usize = 64;
/// The longest text of what a recipe yields, in bytes.
pub const YIELD_MAX: usize = 24;
/// The most ingredient rows, headings included.
pub const INGREDIENTS_MAX: usize = 64;
/// The longest unit, in bytes.
pub const UNIT_MAX: usize = 12;
/// The longest ingredient text, in bytes.
pub const INGREDIENT_MAX: usize = 160;
/// The most steps, headings and continued parts included.
pub const STEPS_MAX: usize = 48;
/// The longest step text, in bytes. The add-on splits a longer one.
pub const STEP_MAX: usize = 300;
/// The most timers one step offers.
pub const DURATIONS_MAX: usize = 3;
/// The shortest timer, in seconds.
pub const DURATION_MIN_S: u32 = 10;
/// The longest timer, in seconds: a day.
pub const DURATION_MAX_S: u32 = 24 * 60 * 60;

/// The recipes to browse, with what was left out.
///
/// Encoded as `[etag, categories, more_categories, recipes, more]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cookbook<'a> {
    pub etag: ETag,
    pub categories: List<'a, Category<'a>, CATEGORIES_MAX>,
    /// The categories left out by the cap.
    pub more_categories: u16,
    /// In the order they are shown. Each names the categories it is in by bit.
    pub recipes: List<'a, Entry<'a>, RECIPES_MAX>,
    /// The recipes left out by a cap or an id that is no UUID.
    pub more: u16,
}

/// One recipe in the list: `[id, name, categories]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub id: RecipeId,
    /// At most [`NAME_MAX`] bytes.
    pub name: &'a str,
    /// Bit *i* is set when the recipe is in category *i*.
    pub categories: u32,
}

/// A category's name: at most [`CATEGORY_MAX`] bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category<'a>(pub &'a str);

/// One recipe, to cook from.
///
/// Encoded as `[id, etag, name, yields, yield_text, times, ingredients, steps, more]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe<'a> {
    pub id: RecipeId,
    pub etag: ETag,
    /// At most [`TITLE_MAX`] bytes.
    pub name: &'a str,
    /// How many it makes, 0 when it does not say. The device scales the amounts by it.
    pub yields: f32,
    /// What it makes that many of, such as `loaves`; empty for servings. At most
    /// [`YIELD_MAX`] bytes.
    pub yield_text: &'a str,
    /// The times it takes, as text: at most [`TITLE_MAX`] bytes.
    pub times: &'a str,
    pub ingredients: List<'a, Ingredient<'a>, INGREDIENTS_MAX>,
    pub steps: List<'a, Step<'a>, STEPS_MAX>,
    /// The ingredients and steps left out by the caps.
    pub more: u16,
}

/// An ingredient row, or a heading over those after it:
/// `[heading, amount, unit, unit_plural, text]`. The device writes the amount, so it can scale
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ingredient<'a> {
    pub heading: bool,
    /// The number before the unit, 0 for none.
    pub amount: f32,
    /// The unit after an amount of one or less: at most [`UNIT_MAX`] bytes.
    pub unit: &'a str,
    /// The unit after a larger amount, when it differs from `unit`; else empty.
    pub unit_plural: &'a str,
    /// At most [`INGREDIENT_MAX`] bytes.
    pub text: &'a str,
}

/// A step, or a heading over those after it: `[heading, continues, text, durations]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step<'a> {
    pub heading: bool,
    /// The text goes on from the step before and takes no number.
    pub continues: bool,
    /// At most [`STEP_MAX`] bytes.
    pub text: &'a str,
    /// The timers it offers, in seconds, each from [`DURATION_MIN_S`] to [`DURATION_MAX_S`].
    pub durations: List<'a, u32, DURATIONS_MAX>,
}

impl Step<'_> {
    /// A heading is text alone, with no number to continue and no timer to start: the page
    /// leaves no room for either.
    fn timers_fit(&self) -> Result<(), &'static str> {
        if self.heading && (self.continues || !self.durations.is_empty()) {
            return Err("heading that continues or has timers");
        }
        let mut timers = self.durations.iter();
        if timers.any(|secs| !(DURATION_MIN_S..=DURATION_MAX_S).contains(&secs)) {
            return Err("timer outside a second to a day");
        }
        Ok(())
    }
}

/// An amount is a count: zero or more, and finite.
fn counts(amount: f32) -> Result<(), &'static str> {
    if amount.is_finite() && amount >= 0.0 {
        Ok(())
    } else {
        Err("amount is not a count")
    }
}

impl Recipe<'_> {
    fn yield_counts(&self) -> Result<(), &'static str> {
        counts(self.yields)
    }
}

impl Ingredient<'_> {
    fn amount_counts(&self) -> Result<(), &'static str> {
        counts(self.amount)
    }
}

impl Category<'_> {
    fn check(&self) -> Result<(), &'static str> {
        within(self.0, CATEGORY_MAX, "category name too long")
    }
}

fn within(text: &str, max: usize, too_long: &'static str) -> Result<(), &'static str> {
    if text.len() > max {
        return Err(too_long);
    }
    Ok(())
}

/// Encodes and decodes a struct as an array of its fields, in this order, each by its own
/// `Encode` and `Decode`. Each text is at most its bound, and the method `also` holds, checked
/// both ways.
macro_rules! record {
    ($ty:ident, $short:literal, [$($field:ident),+], [$($text:ident: $max:expr),*] $(, $also:ident)?) => {
        impl $ty<'_> {
            fn check(&self) -> Result<(), &'static str> {
                $(within(self.$text, $max, concat!(stringify!($text), " too long"))?;)*
                $(self.$also()?;)?
                Ok(())
            }
        }

        impl<C> Encode<C> for $ty<'_> {
            fn encode<W: Write>(
                &self,
                e: &mut Encoder<W>,
                _: &mut C,
            ) -> Result<(), encode::Error<W::Error>> {
                self.check().map_err(encode::Error::message)?;
                e.array([$(stringify!($field)),+].len() as u64)?;
                $(e.encode(&self.$field)?;)+
                Ok(())
            }
        }

        impl<'b, C> Decode<'b, C> for $ty<'b> {
            fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
                let mut f = Fields::open(d, $short)?;
                let start = f.start;
                $(let $field = f.read(d)?;)+
                f.close(d)?;
                let item = $ty { $($field),+ };
                item.check().map_err(|why| decode::Error::message(why).at(start))?;
                Ok(item)
            }
        }
    };
}

record!(
    Cookbook,
    "cookbook is short",
    [etag, categories, more_categories, recipes, more],
    []
);
record!(Entry, "entry is short", [id, name, categories], [name: NAME_MAX]);
record!(
    Recipe,
    "recipe is short",
    [id, etag, name, yields, yield_text, times, ingredients, steps, more],
    [name: TITLE_MAX, yield_text: YIELD_MAX, times: TITLE_MAX],
    yield_counts
);
record!(
    Ingredient,
    "ingredient is short",
    [heading, amount, unit, unit_plural, text],
    [unit: UNIT_MAX, unit_plural: UNIT_MAX, text: INGREDIENT_MAX],
    amount_counts
);
record!(
    Step,
    "step is short",
    [heading, continues, text, durations],
    [text: STEP_MAX],
    timers_fit
);

impl<C> Encode<C> for Category<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.str(self.0)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Category<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let at = d.position();
        let category = Category(d.str()?);
        category
            .check()
            .map_err(|why| decode::Error::message(why).at(at))?;
        Ok(category)
    }
}

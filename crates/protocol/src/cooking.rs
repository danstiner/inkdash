//! The cookbook and a recipe: what the cook pages show, as the add-on shaped them.
//!
//! Each is one message, sent only in answer to the device's request. Every list and text has a
//! bound. Reading checks them all, so a received message is always within them, and building
//! one that is not is refused when it is encoded. Lists are read in place: they allocate
//! nothing. Every array may have no set length, and a reader skips items after the last it
//! knows, which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::state::{has_item, skip_rest};
use crate::time::Date;

/// A recipe's id: the 16 bytes of its UUID. The add-on leaves out, and counts, a recipe whose id
/// is no UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeId(pub [u8; 16]);

/// The days the plan covers: the house's date and the next.
pub const PLANNED_DAYS: usize = 2;
/// The most meals one planned day lists.
pub const PLANNED_MAX: usize = 8;
/// The most categories, one bit each in an [`Entry`]'s set.
pub const CATEGORIES_MAX: usize = 32;
/// The longest category name, in bytes.
pub const CATEGORY_MAX: usize = 32;
/// The most recipes a cookbook lists.
pub const RECIPES_MAX: usize = 512;
/// The longest name of a listed or planned recipe, in bytes.
pub const NAME_MAX: usize = 48;
/// The longest name of the recipe itself, and its meta line, in bytes.
pub const TITLE_MAX: usize = 64;
/// The most ingredient rows, headings included.
pub const INGREDIENTS_MAX: usize = 64;
/// The longest quantity, in bytes.
pub const QUANTITY_MAX: usize = 24;
/// The longest ingredient text, in bytes.
pub const INGREDIENT_MAX: usize = 160;
/// The most steps, headings and continued parts included.
pub const STEPS_MAX: usize = 48;
/// The longest step text, in bytes. The add-on splits a longer one.
pub const STEP_MAX: usize = 300;
/// The most timers one step offers.
pub const DURATIONS_MAX: usize = 3;
/// The shortest timer, in seconds: the countdown shows minutes.
pub const DURATION_MIN_S: u32 = 60;
/// The longest timer, in seconds: a day.
pub const DURATION_MAX_S: u32 = 24 * 60 * 60;
/// The most a whole encoded [`Photo`] may take: the device's cache slot for one, 68 KiB, less its
/// 40-byte header.
pub const PHOTO_MESSAGE_MAX: usize = 68 * 1024 - 40;
/// The most pixel bytes a [`Photo`] may carry: what is left of [`PHOTO_MESSAGE_MAX`] after the
/// 38 bytes the rest of the largest message takes, so every photo that is written fits its slot.
pub const PHOTO_PIXELS_MAX: usize = PHOTO_MESSAGE_MAX - 38;

/// The recipes to browse and the meals planned, with what was left out.
///
/// Encoded as `[date, rev, partial, planned, categories, more_categories, recipes, more]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cookbook<'a> {
    /// The house's date. The first day of `planned` is that day, the second the next, so the device shows
    /// today's by its own clock.
    pub date: Date,
    /// A hash of the shaped bytes, so a device that holds this one can be told so.
    pub rev: u32,
    /// The home may have more recipes than it was asked for.
    pub partial: bool,
    /// Each day's meals, at most two days: breakfast, lunch, dinner, then the rest.
    pub planned: List<'a, Day<'a>, PLANNED_DAYS>,
    pub categories: List<'a, Category<'a>, CATEGORIES_MAX>,
    /// The categories left out by the cap.
    pub more_categories: u16,
    /// In the order they are shown, A to Z. Each names the categories it is in by bit.
    pub recipes: List<'a, Entry<'a>, RECIPES_MAX>,
    /// The recipes left out by a cap or an id that is no UUID.
    pub more: u16,
}

/// One day of the plan: `[meals, more]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day<'a> {
    pub meals: List<'a, Planned<'a>, PLANNED_MAX>,
    /// The meals left out by the cap.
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

/// One planned meal: `[id, name]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planned<'a> {
    pub id: RecipeId,
    /// At most [`NAME_MAX`] bytes.
    pub name: &'a str,
}

/// A category's name: at most [`CATEGORY_MAX`] bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category<'a>(pub &'a str);

/// One recipe, to cook from.
///
/// Encoded as `[id, rev, name, meta, photo, ingredients, steps, more]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipe<'a> {
    pub id: RecipeId,
    pub rev: u32,
    /// At most [`TITLE_MAX`] bytes.
    pub name: &'a str,
    /// Servings or yield, then the total time: at most [`TITLE_MAX`] bytes.
    pub meta: &'a str,
    /// The `rev` of its photo, when the add-on has one to send.
    pub photo: Option<u32>,
    pub ingredients: List<'a, Ingredient<'a>, INGREDIENTS_MAX>,
    pub steps: List<'a, Step<'a>, STEPS_MAX>,
    /// The ingredients and steps left out by the caps.
    pub more: u16,
}

/// A recipe's picture, ready to draw: the pixels of a picture zone.
///
/// Encoded as `[id, rev, width, height, pixels]`, with `pixels` a byte string: the zone's rows
/// in order, each pixel a 4-bit level (0 black to 15 white, the first of a pair in the high
/// nibble, a row ending on a whole byte), zlib-compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Photo<'a> {
    pub id: RecipeId,
    /// A hash of the picture, so a device that holds this one can be told so.
    pub rev: u32,
    /// The zone's size in pixels, neither of them 0.
    pub width: u16,
    pub height: u16,
    /// At most [`PHOTO_PIXELS_MAX`] bytes.
    pub pixels: &'a [u8],
}

/// An ingredient row, or a heading over those after it: `[heading, quantity, text]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ingredient<'a> {
    pub heading: bool,
    /// At most [`QUANTITY_MAX`] bytes.
    pub quantity: &'a str,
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
    pub durations: Durations,
}

/// The timers a step offers, in seconds, each from [`DURATION_MIN_S`] to [`DURATION_MAX_S`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Durations {
    secs: [u32; DURATIONS_MAX],
    len: u8,
}

impl Durations {
    /// `None` for more than [`DURATIONS_MAX`] or one outside [`DURATION_MIN_S`] to
    /// [`DURATION_MAX_S`].
    pub fn new(secs: &[u32]) -> Option<Self> {
        if secs.len() > DURATIONS_MAX
            || secs
                .iter()
                .any(|s| !(DURATION_MIN_S..=DURATION_MAX_S).contains(s))
        {
            return None;
        }
        let mut all = [0; DURATIONS_MAX];
        all[..secs.len()].copy_from_slice(secs);
        Some(Durations {
            secs: all,
            len: secs.len() as u8,
        })
    }

    pub fn as_slice(&self) -> &[u32] {
        &self.secs[..usize::from(self.len)]
    }
}

/// A list of at most `N` items, built in memory to send or left encoded in the received bytes.
/// Reading checks every item once, then walks the bytes again on demand.
#[derive(Clone, Copy)]
pub struct List<'a, T, const N: usize>(Repr<'a, T>);

#[derive(Clone, Copy)]
enum Repr<'a, T> {
    Slice(&'a [T]),
    /// The encoded array and the items in it, counted once when it was read.
    Wire(&'a [u8], usize),
}

/// What a list holds: it checks itself when it is read and when it is written.
pub trait Item<'a>: Copy + Encode<()> + Decode<'a, ()> {}

impl<'a, T: Copy + Encode<()> + Decode<'a, ()>> Item<'a> for T {}

impl<'a, T: Item<'a>, const N: usize> List<'a, T, N> {
    pub fn iter(&self) -> impl Iterator<Item = T> + use<'a, T, N> {
        match self.0 {
            Repr::Slice(items) => Iter::Slice(items.iter()),
            Repr::Wire(bytes, _) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(len) => Iter::Wire { d, len, read: 0 },
                    Err(_) => Iter::Slice([].iter()),
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        match self.0 {
            Repr::Slice(items) => items.len(),
            Repr::Wire(_, n) => n,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

enum Iter<'a, T> {
    Slice(std::slice::Iter<'a, T>),
    Wire {
        d: Decoder<'a>,
        len: Option<u64>,
        read: u64,
    },
}

impl<'a, T: Item<'a>> Iterator for Iter<'a, T> {
    type Item = T;

    /// Reading checked the bytes already, so this stops at the first fault.
    fn next(&mut self) -> Option<T> {
        match self {
            Iter::Slice(items) => items.next().copied(),
            Iter::Wire { d, len, read } => {
                if !has_item(d, *len, *read).ok()? {
                    return None;
                }
                *read += 1;
                d.decode().ok()
            }
        }
    }
}

impl<'a, T: Item<'a> + PartialEq, const N: usize> PartialEq for List<'a, T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<'a, T: Item<'a> + Eq, const N: usize> Eq for List<'a, T, N> {}

impl<'a, T: Item<'a> + std::fmt::Debug, const N: usize> std::fmt::Debug for List<'a, T, N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T, const N: usize> From<&'a [T]> for List<'a, T, N> {
    fn from(items: &'a [T]) -> Self {
        List(Repr::Slice(items))
    }
}

impl<'a, T: Item<'a>, const N: usize, C> Encode<C> for List<'a, T, N> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        if self.len() > N {
            return Err(encode::Error::message("list over its bound"));
        }
        e.array(self.len() as u64)?;
        for item in self.iter() {
            e.encode(item)?;
        }
        Ok(())
    }
}

impl<'b, T: Item<'b>, const N: usize, C> Decode<'b, C> for List<'b, T, N> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let too_many = || decode::Error::message("list over its bound").at(start);
        // A set length is refused before any item is read.
        if len.is_some_and(|n| n > N as u64) {
            return Err(too_many());
        }
        let mut read = 0;
        while has_item(d, len, read)? {
            if read == N as u64 {
                return Err(too_many());
            }
            d.decode::<T>()?;
            read += 1;
        }
        // The break that ends an array of no set length.
        if len.is_none() {
            d.skip()?;
        }
        Ok(List(Repr::Wire(
            &d.input()[start..d.position()],
            read as usize,
        )))
    }
}

impl Cookbook<'_> {
    /// No recipe is in a category the cookbook does not list.
    fn categories_listed(&self) -> Result<(), &'static str> {
        if self.categories.len() > CATEGORIES_MAX {
            return Err("too many categories");
        }
        let known = (1_u64 << self.categories.len()) - 1;
        if self
            .recipes
            .iter()
            .any(|r| u64::from(r.categories) & !known != 0)
        {
            return Err("recipe in a category that is not listed");
        }
        Ok(())
    }
}

impl Recipe<'_> {
    /// A part that continues has a step before it that is not a heading, as the page numbers
    /// and joins them.
    fn steps_follow(&self) -> Result<(), &'static str> {
        let mut before_is_step = false;
        for step in self.steps.iter() {
            if step.continues && !before_is_step {
                return Err("step continues from no step");
            }
            before_is_step = !step.heading;
        }
        Ok(())
    }
}

impl Ingredient<'_> {
    /// A heading is text alone: the page draws no quantity for it.
    fn heading_is_text(&self) -> Result<(), &'static str> {
        if self.heading && !self.quantity.is_empty() {
            return Err("heading with a quantity");
        }
        Ok(())
    }
}

impl Step<'_> {
    /// A heading is text alone: it has no number to continue and no timer to start.
    fn heading_is_alone(&self) -> Result<(), &'static str> {
        if self.heading && (self.continues || !self.durations.as_slice().is_empty()) {
            return Err("heading that continues or has timers");
        }
        Ok(())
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
                $(
                    f.next(d)?;
                    let $field = d.decode()?;
                )+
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
    [
        date,
        rev,
        partial,
        planned,
        categories,
        more_categories,
        recipes,
        more
    ],
    [],
    categories_listed
);
record!(Day, "day is short", [meals, more], []);
record!(Entry, "entry is short", [id, name, categories], [name: NAME_MAX]);
record!(Planned, "planned meal is short", [id, name], [name: NAME_MAX]);
record!(
    Recipe,
    "recipe is short",
    [id, rev, name, meta, photo, ingredients, steps, more],
    [name: TITLE_MAX, meta: TITLE_MAX],
    steps_follow
);
record!(
    Ingredient,
    "ingredient is short",
    [heading, quantity, text],
    [quantity: QUANTITY_MAX, text: INGREDIENT_MAX],
    heading_is_text
);
record!(
    Step,
    "step is short",
    [heading, continues, text, durations],
    [text: STEP_MAX],
    heading_is_alone
);

impl Photo<'_> {
    fn check(&self) -> Result<(), &'static str> {
        if self.width == 0 || self.height == 0 {
            return Err("photo with no size");
        }
        if self.pixels.is_empty() || self.pixels.len() > PHOTO_PIXELS_MAX {
            return Err("photo pixels empty or over the cache slot");
        }
        Ok(())
    }
}

impl<C> Encode<C> for Photo<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.array(5)?
            .encode(self.id)?
            .u32(self.rev)?
            .u16(self.width)?
            .u16(self.height)?
            .bytes(self.pixels)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Photo<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "photo is short")?;
        let start = f.start;
        f.next(d)?;
        let id = d.decode()?;
        f.next(d)?;
        let rev = d.u32()?;
        f.next(d)?;
        let width = d.u16()?;
        f.next(d)?;
        let height = d.u16()?;
        f.next(d)?;
        let pixels = d.bytes()?;
        f.close(d)?;
        let photo = Photo {
            id,
            rev,
            width,
            height,
            pixels,
        };
        photo
            .check()
            .map_err(|why| decode::Error::message(why).at(start))?;
        Ok(photo)
    }
}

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

impl<C> Encode<C> for RecipeId {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.bytes(&self.0)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for RecipeId {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let at = d.position();
        <[u8; 16]>::try_from(d.bytes()?)
            .map(RecipeId)
            .map_err(|_| decode::Error::message("id is not 16 bytes").at(at))
    }
}

impl<C> Encode<C> for Durations {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(self.as_slice().len() as u64)?;
        for secs in self.as_slice() {
            e.u32(*secs)?;
        }
        Ok(())
    }
}

/// Reads up to three timers, each from a minute to a day. More is refused, not skipped: a timer left
/// out would be a chip missing.
impl<'b, C> Decode<'b, C> for Durations {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let mut secs = [0; DURATIONS_MAX];
        let mut n = 0;
        while has_item(d, len, n as u64)? {
            if n == DURATIONS_MAX {
                return Err(decode::Error::message("too many timers in a step").at(start));
            }
            secs[n] = d.u32()?;
            n += 1;
        }
        if len.is_none() {
            d.skip()?;
        }
        Durations::new(&secs[..n])
            .ok_or_else(|| decode::Error::message("timer outside a minute to a day").at(start))
    }
}

/// Where a decoder is in an array whose items it must find.
struct Fields {
    start: usize,
    len: Option<u64>,
    read: u64,
    short: &'static str,
}

impl Fields {
    fn open(d: &mut Decoder<'_>, short: &'static str) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        Ok(Fields {
            start,
            len,
            read: 0,
            short,
        })
    }

    /// Before reading the next item: an error when the array has none.
    fn next(&mut self, d: &mut Decoder<'_>) -> Result<(), decode::Error> {
        if !has_item(d, self.len, self.read)? {
            return Err(decode::Error::message(self.short).at(self.start));
        }
        self.read += 1;
        Ok(())
    }

    /// After the last known item: skips those a later minor added.
    fn close(self, d: &mut Decoder<'_>) -> Result<(), decode::Error> {
        skip_rest(d, self.len, self.read)
    }
}

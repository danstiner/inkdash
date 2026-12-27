//! A to-do list, as the widget of a slot carries it.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::list::{Fields, List};
use crate::time::Date;

/// The most items in a to-do list.
pub const TODOS_MAX: usize = 32;

/// The most bytes in an item's title.
pub const TODO_TITLE_MAX: usize = 96;

/// The most bytes in a due date's label.
pub const TODO_DUE_MAX: usize = 16;

/// A to-do list: `[items, more]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TodoList<'a> {
    /// In the order to show them.
    #[b(0)]
    pub items: List<'a, Todo<'a>, TODOS_MAX>,
    /// The items left out by the cap.
    #[n(1)]
    pub more: u16,
}

/// One item: `[id, title, done, date, label]`. An item with no due date writes `null` for
/// `date` and no `label`. Index 4 is `label`'s either way, so a later minor adds at index 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Todo<'a> {
    /// Names the item in a request.
    pub id: u32,
    /// At most [`TODO_TITLE_MAX`] bytes.
    pub title: &'a str,
    pub done: bool,
    pub due: Option<Due<'a>>,
}

/// When an item is due. The add-on writes the label, as it does the clock's: the device never
/// writes a date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due<'a> {
    /// The local date.
    pub date: Date,
    /// The date as the house writes it, such as "25 Nov": at most [`TODO_DUE_MAX`] bytes.
    pub label: &'a str,
}

impl Todo<'_> {
    fn check(&self) -> Result<(), &'static str> {
        if self.title.len() > TODO_TITLE_MAX {
            return Err("to-do title too long");
        }
        if self.due.is_some_and(|due| due.label.len() > TODO_DUE_MAX) {
            return Err("to-do due label too long");
        }
        Ok(())
    }
}

impl<C> Encode<C> for Todo<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.array(if self.due.is_some() { 5 } else { 4 })?;
        e.u32(self.id)?.str(self.title)?.bool(self.done)?;
        match self.due {
            Some(due) => e.encode(due.date)?.str(due.label)?,
            None => e.null()?,
        };
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Todo<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "to-do is short")?;
        let start = f.start;
        let (id, title, done) = (f.read(d)?, f.read(d)?, f.read(d)?);
        let due = match f.read::<Option<Date>>(d)? {
            Some(date) => Some(Due {
                date,
                label: f.read(d)?,
            }),
            None => None,
        };
        f.close(d)?;
        let todo = Todo {
            id,
            title,
            done,
            due,
        };
        todo.check()
            .map_err(|why| decode::Error::message(why).at(start))?;
        Ok(todo)
    }
}

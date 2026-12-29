//! Arrays read where they lie: a bounded list of items, and the fields of a record.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::state::{has_item, skip_rest};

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

/// What a list can hold.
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
        skip_rest(d, len, read)?;
        Ok(List(Repr::Wire(
            &d.input()[start..d.position()],
            read as usize,
        )))
    }
}

/// Where a decoder is in an array whose items it must find.
pub(crate) struct Fields {
    pub(crate) start: usize,
    len: Option<u64>,
    read: u64,
    short: &'static str,
}

impl Fields {
    pub(crate) fn open(d: &mut Decoder<'_>, short: &'static str) -> Result<Self, decode::Error> {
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

    /// The next item, which the array must have.
    pub(crate) fn read<'b, T: Decode<'b, ()>>(
        &mut self,
        d: &mut Decoder<'b>,
    ) -> Result<T, decode::Error> {
        self.next(d)?;
        d.decode()
    }

    /// After the last known item: skips those a later minor added.
    pub(crate) fn close(self, d: &mut Decoder<'_>) -> Result<(), decode::Error> {
        skip_rest(d, self.len, self.read)
    }
}

pub(crate) fn within(text: &str, max: usize, too_long: &'static str) -> Result<(), &'static str> {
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
                $($crate::list::within(self.$text, $max, concat!(stringify!($text), " too long"))?;)*
                $(self.$also()?;)?
                Ok(())
            }
        }

        impl<C> minicbor::Encode<C> for $ty<'_> {
            fn encode<W: minicbor::encode::Write>(
                &self,
                e: &mut minicbor::Encoder<W>,
                _: &mut C,
            ) -> Result<(), minicbor::encode::Error<W::Error>> {
                self.check().map_err(minicbor::encode::Error::message)?;
                e.array([$(stringify!($field)),+].len() as u64)?;
                $(e.encode(&self.$field)?;)+
                Ok(())
            }
        }

        impl<'b, C> minicbor::Decode<'b, C> for $ty<'b> {
            fn decode(
                d: &mut minicbor::Decoder<'b>,
                _: &mut C,
            ) -> Result<Self, minicbor::decode::Error> {
                let mut f = $crate::list::Fields::open(d, $short)?;
                let start = f.start;
                $(let $field = f.read(d)?;)+
                f.close(d)?;
                let item = $ty { $($field),+ };
                item.check()
                    .map_err(|why| minicbor::decode::Error::message(why).at(start))?;
                Ok(item)
            }
        }
    };
}
pub(crate) use record;

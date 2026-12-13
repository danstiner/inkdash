//! Making a pack, for the tools and the tests.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::*;

/// One font as it goes in a pack.
pub struct Font<'a> {
    pub role: &'a str,
    pub weight: u16,
    pub bytes: &'a [u8],
}

/// Why `pack` refused its input.
#[derive(Debug, PartialEq, Eq)]
pub enum BuildError {
    /// The named text does not fit its field, or holds a NUL.
    Text(&'static str),
    /// A font with no bytes.
    Empty,
    /// Two fonts of the same role and weight.
    Duplicate,
    /// More entries than a u16 counts, or a pack longer than a u32.
    TooBig,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::Text(what) => write!(f, "{what} does not fit"),
            BuildError::Empty => write!(f, "a font has no bytes"),
            BuildError::Duplicate => write!(f, "two fonts share a role and weight"),
            BuildError::TooBig => write!(f, "too big"),
        }
    }
}

impl std::error::Error for BuildError {}

fn text<const N: usize>(what: &'static str, s: &str) -> Result<[u8; N], BuildError> {
    if s.len() > N || s.contains('\0') {
        return Err(BuildError::Text(what));
    }
    let mut out = [0; N];
    out[..s.len()].copy_from_slice(s.as_bytes());
    Ok(out)
}

/// The pack for `tag` made by `build`, holding `fonts` in order and then, if `strings` is not
/// empty, a strings table whose key `i` is `strings[i]` (`None` for a key it lacks).
pub fn pack(
    tag: &str,
    build: &str,
    fonts: &[Font<'_>],
    strings: &[Option<&str>],
) -> Result<Vec<u8>, BuildError> {
    for (i, font) in fonts.iter().enumerate() {
        if font.bytes.is_empty() {
            return Err(BuildError::Empty);
        }
        if fonts[..i]
            .iter()
            .any(|f| (f.role, f.weight) == (font.role, font.weight))
        {
            return Err(BuildError::Duplicate);
        }
    }
    let count = fonts.len() + usize::from(!strings.is_empty());
    let count16 = u16::try_from(count).map_err(|_| BuildError::TooBig)?;
    let mut out = vec![0u8; HEADER + ENTRY * count];
    out[..4].copy_from_slice(&MAGIC);
    out[40..42].copy_from_slice(&FORMAT.to_le_bytes());
    out[42..44].copy_from_slice(&count16.to_le_bytes());
    out[44..44 + TAG].copy_from_slice(&text::<TAG>("tag", tag)?);
    out[60..60 + BUILD].copy_from_slice(&text::<BUILD>("build", build)?);

    let table;
    let mut entries: Vec<(u16, u16, &str, &[u8])> = fonts
        .iter()
        .map(|f| (KIND_FONT, f.weight, f.role, f.bytes))
        .collect();
    if !strings.is_empty() {
        table = strings_table(strings);
        entries.push((KIND_STRINGS, 0, "strings", &table));
    }
    for (i, (kind, weight, name, bytes)) in entries.into_iter().enumerate() {
        let at = HEADER + ENTRY * i;
        let offset = u32::try_from(out.len()).map_err(|_| BuildError::TooBig)?;
        let length = u32::try_from(bytes.len()).map_err(|_| BuildError::TooBig)?;
        out[at..at + 2].copy_from_slice(&kind.to_le_bytes());
        out[at + 2..at + 4].copy_from_slice(&weight.to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&offset.to_le_bytes());
        out[at + 8..at + 12].copy_from_slice(&length.to_le_bytes());
        out[at + 12..at + 12 + NAME].copy_from_slice(&text::<NAME>("name", name)?);
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out.resize(out.len().next_multiple_of(PAGE), 0);
    let length = u32::try_from(out.len()).map_err(|_| BuildError::TooBig)?;
    out[36..40].copy_from_slice(&length.to_le_bytes());
    let hash = Sha256::digest(&out[BODY..]);
    out[4..BODY].copy_from_slice(&hash);
    Ok(out)
}

fn strings_table(strings: &[Option<&str>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    let next = 4 + 8 * strings.len();
    let mut text = Vec::new();
    for s in strings {
        let (offset, length) = match s {
            Some(s) => {
                let at = (next + text.len()) as u32;
                text.extend_from_slice(s.as_bytes());
                (at, s.len() as u32)
            }
            None => (0, 0),
        };
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
    }
    out.extend_from_slice(&text);
    out
}

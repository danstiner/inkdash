use crate::{Encoder, Totals, screen_row};

/// Codes a kept frame, the words of a load's packing in rows of `row_words`, into pieces handed
/// to `sink` as they finish, and returns the totals.
///
/// `piece` is the buffer a piece is built in, and `row` the room for one row's bytes in screen
/// order; it must be twice as long as `row_words`. A `sink` error stops the capture and comes
/// back. A frame is whole rows: anything else is the caller's bug and panics.
pub fn encode_rows<E>(
    words: &[u16],
    row_words: usize,
    mirror_x: bool,
    piece: &mut [u8],
    row: &mut [u8],
    mut sink: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<Totals, E> {
    assert!(
        row_words > 0 && words.len().is_multiple_of(row_words),
        "a frame is whole rows"
    );
    let mut encoder = Encoder::new(piece);
    for words in words.chunks(row_words) {
        screen_row(words, mirror_x, row);
        encoder.push(row, &mut sink)?;
    }
    encoder.finish(&mut sink)
}

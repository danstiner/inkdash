/// Turns one row of a load's words into the row's bytes in screen order: left to right, two
/// pixels a byte, the left one in the high nibble.
///
/// A word holds four pixels. On a mirrored panel its high nibble is the leftmost of them and a
/// row's words run right to left; otherwise its low nibble is the leftmost and they run left
/// to right. The panel's rows run top to bottom as loaded, so a caller handing rows over in
/// load order hands them in screen order. `out` must be twice as long as `words`; anything
/// else is the caller's bug and panics.
pub fn screen_row(words: &[u16], mirror_x: bool, out: &mut [u8]) {
    assert_eq!(out.len(), words.len() * 2, "a row's bytes are two a word");
    let (pairs, _) = out.as_chunks_mut::<2>();
    if mirror_x {
        for (w, pair) in words.iter().rev().zip(pairs) {
            *pair = [(w >> 8) as u8, *w as u8];
        }
    } else {
        for (w, pair) in words.iter().zip(pairs) {
            *pair = [
                (w << 4 & 0xF0 | w >> 4 & 0x0F) as u8,
                (w >> 4 & 0xF0 | w >> 12) as u8,
            ];
        }
    }
}

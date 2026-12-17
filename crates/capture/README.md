# capture

A 4-bit frame as run-length pieces, for reading the screen back over the link.

`screen_row` turns one row of a frame's words, as a load packs them, into that row's bytes in
screen order: left to right, two pixels a byte, the left one in the high nibble. `Encoder`
takes those bytes in pushes of any length and hands each finished piece, at most the size of a
buffer the caller lends, to a callback; `finish` hands over the last piece and returns the
totals (bytes, pieces, hash). It allocates nothing and never holds the frame. `Decoder` puts
the pieces back and checks the length, and `Fnv` (32-bit FNV-1a over the decoded bytes) lets
the receiver check the end.

A piece is a run of whole tokens, so it decodes on its own and the decoded pieces, joined in
order, are the frame. A run that continues across pushes is one run; one that meets the end of
a piece is coded again at the start of the next.

| first byte    | then                                  | decodes to                    |
|---------------|---------------------------------------|-------------------------------|
| `0x00..=0x7F` | `first + 1` bytes                     | those bytes                   |
| `0x80..=0xFE` | one byte `b`                          | `b`, `first - 0x7D` times (3 to 129) |
| `0xFF`        | `b`, then `m` as 16 bits, low byte first | `b`, `m + 130` times (130 to 65,665) |

The smallest piece the encoder works in is 2 bytes; the largest is the caller's buffer.

# capture

A 4-bit frame as run-length pieces, for reading the screen back over the link.

`Screen` reads a frame's words, as a load packs them, as rows in screen order: left to right,
two pixels a byte, the left one in the high nibble. `Encoder` codes those bytes into pieces of
at most a given size, one at a time into the caller's buffer, with no allocation. `Decoder`
puts the pieces back and checks the length, and `Fnv` (32-bit FNV-1a over the decoded bytes)
lets the receiver check the end.

A piece is a run of whole tokens, so it decodes on its own and the decoded pieces, joined in
order, are the frame:

| first byte    | then                                  | decodes to                    |
|---------------|---------------------------------------|-------------------------------|
| `0x00..=0x7F` | `first + 1` bytes                     | those bytes                   |
| `0x80..=0xFE` | one byte `b`                          | `b`, `first - 0x7D` times (3 to 129) |
| `0xFF`        | `b`, then `m` as 16 bits, low byte first | `b`, `m + 130` times (130 to 65,665) |

The smallest piece the encoder works in is 2 bytes; the link sends them at most 4,000 bytes.

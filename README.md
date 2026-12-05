# Slint on e-paper: spike

A throwaway experiment for inkWall: can [Slint](https://slint.dev) draw a 16-grey
e-paper dashboard on a Seeed reTerminal E1003 (ESP32-S3, IT8951 display controller,
GT911 touch, 1872 × 1404 at 226 ppi), fast enough and in little enough memory?

Licence: GPL-3.0-only (Slint's licence for embedded use).

## Verdict

**Slint is a workable choice, with the device-side pipeline written by us around it.**
It draws straight into grey, shows grey pictures without a colour step, tells us what
changed, handles touch, and its two UI instances fit in about 30 KB. True 1-bit text
needs a small patch (about 100 lines) to its build-time glyph rasteriser (in `patches/`). Its cost on
this chip is a fixed 27 ms for every draw, however small.

What the spike showed:

| Question | Answer | Evidence |
|---|---|---|
| Draw directly in grey, no colour step? | Yes. Slint's renderer is generic over the pixel type; ours is one byte of grey. Each line is then reduced to 16 levels with a Bayer dither indexed by absolute position. | `evidence/1-full.png` |
| Grey pictures? | Yes, with Slint's `image-pixel-format-gray8` feature: `Image::from_gray8`, one byte per pixel, copied 1:1 when shown at its own size, then dithered like everything else. | `evidence/2-picture-16-levels.png` |
| Text without antialiasing, per element? | Yes, with the patch. A `.slint` element names a "1bit" copy of a font family; the patched compiler hints those glyphs for monochrome output (FreeType's autohinter, ported in skrifa, since these fonts carry no hinting) and thresholds them. Stems come out an even width at every size, which plain thresholding of antialiased glyphs does not give. Without the patch, zones that threshold after drawing are the fallback. | `evidence/2-text-aa-threshold-hinted.png` (top: antialiased; middle: thresholded; bottom: hinted 1-bit) |
| Re-render two UI instances for a rectangle, diff, pick a waveform? | Yes. After three partial updates the simulated panel equals a fresh full render, pixel for pixel. | `evidence/3-*.png`, `evidence/desktop.log` |
| Same code on desktop and device? | Yes, the `inkcore` crate is shared unchanged. | `evidence/device.log` |

Measured on the E1003 (taps injected in software; ESP32-S3 at 240 MHz, SPI at 10 MHz):

| | |
|---|---|
| Tap to display command sent, toggle 608 × 161 px | 93 ms (draw 53, load 27–47, command 13) |
| Tap to update finished | 435 ms; 330 ms of it is the panel's fast (DU) waveform |
| Same, when the old pixels must also be drawn and compared | 185–205 ms to command, about 530–550 ms finished |
| Clock digits change | 62–77 ms to command, about 400 ms finished |
| Draw one rectangle | 27 ms fixed + about 0.4 µs per pixel (16 × 16: 27 ms; 608 × 161: 65 ms; 1872 × 108: 95 ms; the 586 × 470 grey picture: 143 ms; the 1-bit text block: 105 ms) |
| Full screen | draw 1.4 s, load 1.4 s, 16-grey waveform 0.64 s |
| Create both UI instances | 46 ms |
| Memory, both UI instances at rest | about 30 KB of internal RAM |
| Memory at peak | about 170 KB internal RAM in use (41 KB of 210 KB left) and 310 KB of PSRAM, plus the picture |
| The 585 × 468 grey picture | 278 KB of PSRAM, one copy shared by both UI instances |
| Firmware size | 6.1 MB, mostly pre-rendered glyphs: every font family at every text size the UI uses |

## What had to be worked around

- **Slint's `std` feature does not build for ESP-IDF** (it pulls in system-font loading,
  which needs memory-mapped files). Slint is built in its no-std form on both targets.
- **No way to ask Slint to draw an arbitrary rectangle.** Marking a region dirty is not
  public. The "old" instance therefore runs in full-redraw mode and we skip every line
  outside the rectangle; the "new" instance runs in partial mode and tells us what changed.
- **27 ms fixed cost per draw.** Slint walks the whole scene and lays out text again each
  time. Drawing old and new costs it twice, so a change whose new pixels are all black or
  white skips the old draw and goes out with the fast waveform as it is.
- **No element geometry from Rust.** The 1-bit zones are exported from the `.slint` file
  as properties.
- **No 4-bit output.** Our line handler reduces each grey line to 16 levels.
- **No switch for antialiasing.** Glyphs are rasterised at build time, unhinted, as 8-bit
  coverage. `patches/i-slint-compiler-1.19.1-1bit-glyphs.patch` renders the families
  listed in `SLINT_1BIT_FONTS` (set by `crates/inkcore/build.rs`) hinted and thresholded.
  A family can't be both, so `scripts/make_1bit_fonts.py` makes renamed copies cut to
  Latin (about 20-40 KB each). The patch is small enough to offer upstream.
- **Fonts are baked in at build time** at fixed sizes for one scale factor. Fine for a
  fixed screen; each family and size adds flash.

Board findings, independent of Slint:

- The controller needs the panel temperature declared (command `0x0040`); its own sensing
  is off. Without it the fast waveform took a fixed 1.07 s.
- VCOM must be set with selector 2. Reads from the controller are corrupt at 20 MHz;
  10 MHz works.
- The controller holds its ready line busy for the whole waveform, so the host cannot
  queue a second update while one runs.
- USB is a CH340K serial bridge: flashing is slow, and above 230400 baud it drops bytes.

## Fallback

If the fixed draw cost or the font baking becomes a problem: keep `DashState`, the
dither, the zones, the diff and the IT8951 driver, and replace only the drawing with a
small hand-written renderer (`embedded-graphics` plus our own layout and 1-bit and
grey glyph caches). A middle path is to keep Slint for whole screens and answer touches
with a pre-rendered inverted rectangle before Slint has drawn anything.

## Not covered

Sleep and power, Wi-Fi, pictures larger than one box, and how the text and picture look
on the real panel (that needs eyes on the device).

## Run it

Desktop (writes PNGs to `out/`):

    cargo run --release -p desktop

Both builds use the patched Slint compiler. Fetch it (checked against `Cargo.lock`'s
checksum) and patch it into `.patched/` first:

    ./patches/apply.sh

Device (needs the `esp` Rust toolchain from `espup`, `ldproxy` and `espflash`):

    cd firmware && source ~/export-esp.sh && cargo build --release && cd .. && ./flash.sh 60

`flash.sh` flashes over `/dev/cu.wchusbserial11130` and prints the device's log.

## Layout

- `crates/inkcore`: the shared pipeline, the test screen (`ui/screen.slint`) and its
  fonts and picture.
- `patches`: the Slint compiler patch and the script that applies it.
- `scripts/make_1bit_fonts.py`: makes the "1bit" font copies (needs fontTools).
- `desktop`: runs the pipeline and writes PNGs.
- `firmware`: ESP-IDF binary for the E1003 with a minimal IT8951 driver.
- `evidence`: the PNGs and logs the tables above quote.

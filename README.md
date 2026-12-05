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

Measured on the E1003 (touches simulated in software, see below; ESP32-S3 at 240 MHz,
SPI at 10 MHz, room at 22 °C):

| | |
|---|---|
| Touch report to waveform started, toggle 624 × 169 px | **0.6 ms**: the last two words of a display command armed while idle (13.6 ms for a whole command) |
| Touch report to redraw finished | **171–176 ms** with the fast touch waveform (below); about 330 ms with the waveform for the real temperature |
| Finger to redraw finished, estimated | about 172–188 ms: the touch controller reports every 10 ms, we poll every 1 ms, a read takes 0.4 ms |
| Next touch on the fast path | about 270 ms after the last (next state drawn during the waveform, loaded and armed after it) |
| Cost to other updates | 167 ms more each: finishing the armed command first (see below); a clock tick takes 597 ms instead of 431 |
| Clean-up of touched areas | one GC16 at the real temperature, 616 ms with a flash, once the screen has been left alone for 5 s |
| Without speculation | 93 ms to waveform start when only black and white changed; 185–205 ms when old pixels must be drawn and compared |
| Clock digits change | 77 ms to waveform start, about 410 ms finished |
| Draw one rectangle | 27 ms fixed + about 0.4 µs per pixel (16 × 16: 27 ms; 608 × 161: 65 ms; 1872 × 108: 95 ms; the 586 × 470 grey picture: 143 ms; the 1-bit text block: 105 ms) |
| Full screen | draw 1.4 s, load 1.4 s, 16-grey waveform 0.64 s |
| Create both UI instances | 46 ms |
| Memory, both UI instances at rest | about 30 KB of internal RAM |
| Memory at peak | about 170 KB internal RAM in use (41 KB of 210 KB left) and 310 KB of PSRAM, plus the picture |
| The 585 × 468 grey picture | 278 KB of PSRAM, one copy shared by both UI instances |
| Firmware size | 6.1 MB, mostly pre-rendered glyphs: every font family at every text size the UI uses |

## Touch latency

The aim was touch to redraw under 200 ms. From the touch controller's report it is now
185–189 ms to a finished redraw, and 13.6 ms to the ink starting to move. Getting under
200 ms means under-driving the ink, because of what this panel offers:

- **The waveform file holds three modes.** It is `3M29T`: INIT (0), DU (1) and GC16
  (2). Modes 3–7 (GL16, GLR16, GLD16, DU4, A2) return in 38 ms and drive nothing, so
  the faster A2 mode does not exist here, and grey updates must use GC16 (591 ms, with
  a flash). `evidence/device-waveforms.log`.
- **DU is fixed by temperature, not area.** 323 ms for 16 × 16 px, 322 ms for the
  toggle, 376 ms for the whole screen at 22 °C. Modes 8–15 drive nothing either.
- **The controller's table for a warmer panel is shorter.** Declared 25 °C: 297 ms; 30:
  236; 35: 212; 40: 187; 45 and 50: 175; then longer again (55: 200, 60: 236). Those
  waveforms give the ink less drive than it needs at the real temperature.

So "fast ink" runs DU from the 45 °C table (`FAST_CELSIUS` in `firmware/src/experiment.rs`).
Everything else uses the temperature the board's SHT40 measures, and once the screen has
been left alone for 5 s, the touched area gets one GC16 at the real temperature to restore
full contrast. The table is switched back for the next touch while idle (19 ms), never on
a touch's path. Whether the fast waveform's blacks and ghosts are acceptable, and whether
the clean-up flash is, needs eyes on the panel. `None` turns it off.
- **The controller takes about 2 ms per command word.** It holds its ready line low
  that long after each word and rejects words sent before then: 0.14 ms of SPI, 12.4 ms
  of waiting for a 6-word display command.

How the 0.6 ms to the ink moving is reached: while idle, the firmware draws what the toggle will look
like after a tap and loads it into the controller's image memory without displaying it.
A touch inside that area sends only the display command; Slint then processes the tap
during the waveform and its result is checked against the guess (right 6 of 6 times on
the device, so nothing more was sent). A speculation records only its change, so a clock
tick in between is kept; an update that overlaps the speculated area redoes it. The
desktop runs the same sequence against a model of the controller and ends pixel-identical
to a fresh render. `evidence/device-touch.log`.

The controller then spends about 2 ms digesting each command word before it takes the
next (measured: 0.03, 5.7, 0.01, 2.2, 2.2, 2.2 ms before the six words of a display
command). So while idle the firmware also sends the display command for the speculated
area up to its width and leaves it waiting; a touch sends only the height and the mode.
Before anything else can use the controller, the armed command is finished by driving
just the area's top row, which the speculation step checks is the same before and after
(the toggle's black border), so the fast waveform leaves it alone. That costs one
waveform (167 ms) on every other update, and the energy of one; the desktop model
asserts it changes no pixel.

This relies on the controller driving each waveform from its own record of what the
panel shows, so that loading without displaying changes nothing visible, and on DU not
driving pixels that do not change. That is how
partial loads work in the reference drivers, but it needs eyes on the panel to confirm.

The armed command was used while the buttons acted on the lift; the experiment's buttons
now change on the touch, which can land on any of them, so there is nothing to arm in
advance and it was removed (it is in commit `795faa7`).

Not tried, and each needs eyes on the panel: loading black-and-white updates at 1 bit
per pixel (4 times less data; ESPHome does this on this board); SPI writes at 20 MHz
(reads fail at 20 MHz). Keeping both looks of a button in controller memory and choosing
between them with the display-from-address command (0x0037) would remove the reload
before a release, but ESPHome's driver notes that this board's controller firmware drops
that command, so it was not tried.

## The touch latency experiment

The firmware boots into six buttons that change while you hold them, each driven a
different way, so the approaches can be compared by feel (`evidence/5-experiment.png`).
Under each button: its last press, timed from the touch controller's report to the ink
starting to move and to the waveform ending, and the same for the release from the lift.

| Button | Pressed | Ready in the controller | Waveform | Ink moves after the touch | Done |
|---|---|---|---|---|---|
| A Plain | black | no: drawn and loaded on the touch | DU, real temperature | 244 ms | 576 ms |
| B Ready | black | yes | DU, real temperature | 13 ms | 341 ms |
| C Fast press | black | yes | DU: the press from the 45 °C table, the release at the real temperature | 33 ms (20 switching tables) | 206 ms |
| D Grey, twice | all 16 greys, as columns | yes | GC16, then GC16 again over the same image | 33 ms (20 switching tables) | 1228 ms |
| E Grey waveform | all 16 greys, as columns | yes | GC16, real temperature | 66 ms (waited for D's release) | 654 ms |
| F Blank, then grey | all 16 greys, as columns | yes | DU to blank (the text goes), then GC16 | 12 ms (the text goes) | 1077 ms |

Simulated presses on the device, 2.5 s apart (`evidence/device-experiment.log`). The
release of every button is driven like its press, except C's.

- **A press during another redraw waits for it.** Touches are read every 4 ms
  throughout, including while pixels are being loaded, but this controller takes no
  command while a waveform runs. B pressed during another button's redraw: 186 ms.
- **A quick tap goes light later than a held press.** The controller holds one image
  per area, so the light look is loaded back once the dark waveform ends. Held for half
  a second, B goes light 13 ms after the lift; tapped for 90 ms, 380 ms.
- **Between presses the controller keeps the last button's press table**, so pressing it
  again starts in 13 ms (desktop model; the simulated presses on the device each follow a
  different button); a button that needs the other table pays 20 ms to switch. The
  timing lines are drawn with the table for the real temperature.
- D, E and F show the 16 levels exactly: each column is one level, no dithering
  (desktop check, `evidence/5-grey-columns.png`).

Nothing is ever redrawn to tidy up. An earlier build redrew fast-ink buttons with GC16
5 s after the last touch, which flashes. The black-and-white waveform cannot simply be
run again instead: it moves only pixels whose value changes, and the controller believes
an under-driven pixel is already right.

**On the panel, by eye**, across the last three builds:

- A's delay is noticeable, as expected. B feels good.
- Fast ink both ways felt only marginally better than B, and left a little grey behind,
  lighter than the lightest of the 16 greys.
- **The fast press with a full release (C) feels really good**: the press, where you wait
  for an answer, is as fast as it can be; by the release the interaction is over and it
  can take longer. Its release is driven fully, so it should leave nothing behind.
- GC16 at the real temperature (E) flashes before the greys settle, as GC16 does, and
  the 16 greys look right, but a ghost of the button's text stays under them after the
  waveform ends.
- **Driving GC16 a second time over the same image (D) clears that ghost**, at the cost
  of a second flash and about 1.2 s in all. Blanking to white with DU first (F) is no
  better than E: the ghost survives the trip through white.
- GC16 from the warm table (an earlier F) left nothing behind but under-drove the darker
  greys, so the darkest columns could not be told apart. Greys need the real temperature.

So the approach to keep is C: every pressed look waiting in the controller, the press
from the short waveform (its table kept loaded between presses), the release from the
one for the real temperature, no tidy-up. Grey changes need GC16 and flash; where a
ghost of the old content matters, such as a new picture over an old one, a second GC16
pass clears it.

To try it: power the device and wait about 35 s, for the page and the simulated
presses (their lines start "Simulated:"), then press the buttons. The serial log
(`./flash.sh` or `espflash monitor`) prints the same lines.

To see when the change actually becomes visible, which matters more than when the ink
starts moving, film a press with a phone's slow-motion camera (240 fps is about 4 ms a
frame) and count frames from the finger touching to the first visible change.

## What feels responsive

From published studies of tapping on touchscreens (all measured to the first visible
change, with instant full-contrast feedback):

- The smallest latency people notice when tapping averages 64 ms (range 20-100;
  [Jota et al., CHI 2013](https://www.tactuallabs.com/papers/howFastIsFastEnoughCHI13.pdf))
  and 69 ms ([Deber et al., CHI 2015](https://www.tactuallabs.com/papers/howMuchFasterIsFastEnoughCHI15.pdf)).
- For virtual buttons, feedback felt simultaneous with the touch around 30-85 ms; rated
  quality dropped between 100 and 150 ms, and 300 ms was rated worst
  ([Kaaresoja et al., 2014](https://www.dcs.gla.ac.uk/~stephen/papers/TAP%20-%20kaaresoja.pdf)).
- Guidelines agree on 0.1 s for a control's response
  ([Nielsen](https://www.nngroup.com/articles/response-times-3-important-limits/), MIL-STD-1472F).
- Platforms show the pressed state on touch and act on lift (Android's `View`, iOS
  buttons), so a lift-triggered action also waits for the finger.
- E Ink's own figures for Carta panels at 25 °C: A2 120 ms, DU 260, GC16 450, INIT 2000
  ([E Ink mode declaration](https://web.archive.org/web/20261121161038/https://www.waveshare.com/w/upload/c/c4/E-paper-mode-declaration.pdf)).

What that suggests here: aim for the first visible change within about 70 ms of the
finger touching, and do not worry about when the waveform finishes. C and E start the
ink well inside that; B and D wait for the lift. Whether the first frames of DU are
visible soon enough is the open question the slow-motion video answers. None of these
studies used e-paper's gradual change, so that last step is our inference.

## Faster modes on this hardware

Researched, not tried:

- This board's controller boots from a 4 MB SPI flash (U24) holding its firmware and the
  `3M29T` waveform, which has only INIT, DU and GC16
  ([E1003 schematic](https://files.seeedstudio.com/wiki/reterminal_e10xx/img/e1003/202004522_reTerminal_E1003_V1.0_SCH_251231.pdf)). Seeed's other IT8951 board runs the
  same image; [Seeed's own driver](https://github.com/Seeed-Studio/Seeed_GFX2/blob/main/src/driver/epaper/Driver_ED103TC2.cpp)
  and [ESPHome](https://esphome.io/components/display/it8951/) use only DU and GC16. No other Seeed image is
  published.
- The controller's USB pins and the flash's pins reach test points on the board (per the
  E1003 schematic), not a connector. Over USB, ITE's vendor commands read and write that
  flash ([it8951 tool](https://github.com/Seagate/it8951)); no documented SPI command from the ESP32 reaches it, and no command uploads a
  custom waveform ([IT8951 datasheet](https://www.waveshare.net/w/upload/1/18/IT8951_D_V0.2.4.3_20170728.pdf)).
- Waveshare's 10.3" IT8951 board carries a fuller waveform (`M841_TFA5210`, A2 as mode 6;
  [examples](https://github.com/waveshareteam/IT8951-ePaper)),
  but waveforms are matched to panel lots, the image is not public, and cross-flashing
  would bring that board's other settings too.
- Driving the panel directly from an ESP32-S3 (EPDiy, FastEPD) is not possible on this
  board: the ESP32 is not wired to the panel's 40-pin connector. On a separate driver
  board ([FastEPD](https://github.com/bitbank2/FastEPD) has an ED103TC2 profile;
  [EPDiy](https://github.com/vroland/epdiy)), black-and-white partial updates of roughly
  100-150 ms are plausible, with weaker greys.

Ranked for this device:

1. DU from a warmer table for touches, GC16 at the real temperature to tidy up: what the
   experiment's D and E do. Costs only image quality.
2. Ask Seeed for a firmware image with the full waveform for this panel. No risk.
3. Read the controller's flash through the test points, as a backup and to inspect.
   Needs fine soldering; reading is safe.
4. Write a fuller waveform image (e.g. from a Waveshare board) to that flash. Recoverable
   from the backup, but the panel match and licensing are uncertain.
5. Move the panel to a separate driver board for custom waveforms. Loses this board's
   touch, battery and enclosure.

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
- An ESP32 reset does not reset the controller; the firmware cuts both power rails for
  300 ms at boot so it always starts clean.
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
- `firmware`: ESP-IDF binary for the E1003: a minimal IT8951 driver and the touch latency
  experiment (`src/experiment.rs`; its buttons are defined in
  `crates/inkcore/src/experiment.rs`).
- `evidence`: the PNGs and logs the tables above quote.

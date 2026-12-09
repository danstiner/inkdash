# Hardware: Seeed reTerminal E1003

What inkDash knows about the board it runs on. Every fact names its source:

- **code**: the file that sets it or relies on it.
- **measured**: seen on the device; the entry says what was measured.

Timings are from one board at 22–25 °C. "Spike" means the `slint-spike` branch: its `README.md` and `evidence/device-waveforms.log`.

## Board

| Part | What we know | Source |
|---|---|---|
| MCU | ESP32-S3, run at 240 MHz | code: `firmware/sdkconfig.defaults`; measured: boot log, `cpu freq: 240000000 Hz` |
| PSRAM | 8 MB octal (AP Memory, 64 Mbit) at 40 MHz | measured: boot log. 40 MHz is the ESP-IDF default, not set in `sdkconfig.defaults` |
| Flash | 32 MB (Winbond), DIO | code: `firmware/sdkconfig.defaults` (size); measured: boot log |
| Flash clock | 80 MHz in the build's generated `sdkconfig` (ESP-IDF default), while the bootloader logs `Boot SPI Speed : 40MHz` | measured: both lines read; the running clock was not measured |
| Panel controller | IT8951, firmware `Seeed_d_0.1`, waveform file `3M29T` | measured: device info read at start |
| Panel | 1872 × 1404 px, 16 greys, mounted mirrored left to right | code: `E1003` in `crates/render/src/lib.rs`; measured: size from device info, mirroring seen on the panel |
| USB | CH340 serial bridge to the ESP32's UART; log at 115,200 baud (ESP-IDF default) | code: `scripts/flash.sh`; measured: flashing and logs work through it |

## Pins and buses

All from `firmware/src/board.rs`; the panel, touch and sensor work with them (measured).

| GPIO | Use |
|---|---|
| 7, 9, 8 | SPI clock, MOSI, MISO |
| 10 | IT8951 chip select |
| 13 | IT8951 ready, input with pull-up: high when it can take a word |
| 12 | IT8951 reset, active low |
| 14 | SD card chip select, held high: the card shares the SPI pins and is unused |
| 21, 11 | Outputs: low for 300 ms at start, then held high |
| 19, 20 | I²C SDA, SCL |
| 2 | GT911 INT |

| Bus | Setting | Source |
|---|---|---|
| SPI2 | 10 MHz, DMA, transfers up to 4,096 bytes | code: `firmware/src/board.rs` |
| | reads are corrupt at 20 MHz, fine at 10 MHz | measured: spike README |
| | the driver polls, so the CPU is busy for a whole transfer | measured: core 0 reads 100 % busy during a load |
| I²C0 | 400 kHz; GT911 and SHT40 | code: `firmware/src/board.rs` |

GPIO 21 and 11 go low for 300 ms at start so the IT8951 starts clean: an ESP32 reset does not reset it (measured: spike README).

## Panel controller (IT8951)

The protocol as the driver speaks it (code: `crates/it8951/src/lib.rs`):

- 16-bit words, high byte first. Preambles: `0x6000` command, `0x0000` data, `0x1000` read.
- Each command word and each argument goes in its own chip-select frame, once the ready line is high. Ready low for 5 s is an error.
- A read is the preamble, one dummy word, then the data.

| Command | Meaning | Arguments |
|---|---|---|
| `0x0001` | run | |
| `0x0003` | sleep | |
| `0x0011` | write register | register, value |
| `0x0021` | load area | format (`2 << 4`: 4 bits a pixel), x, y, w, h |
| `0x0022` | load end | |
| `0x0034` | display area | x, y, w, h, mode |
| `0x0039` | VCOM | 2, millivolts |
| `0x0040` | temperature | 1, °C |
| `0x0302` | device info | returns 20 words: width, height, image address (low, high), firmware name, waveform name |

- Register `0x0004` set to 1 turns on packed pixel writes; `0x0208` and `0x020A` take the image address before a load.
- Start-up: reset low 20 ms, high, wait 200 ms, run, VCOM, temperature, device info, packed writes. It takes about 2.2 s (measured: `panel:` log line).
- Pixels: four to a word; the high byte holds pixels 3 and 2, the low byte 1 and 0. A load is one chip-select frame, sent in chunks of 4,092 bytes.
- Mirroring: the driver flips the area's x and sends each row backwards.

Measured (spike README):

- The controller holds ready low about 2 ms after each command word; a 6-word display command costs 12–14 ms.
- The temperature must be declared; without it DU took a fixed 1.07 s.
- VCOM needs selector 2. The firmware sets 1400 mV (code: `E1003.vcom_mv`, and the same number in `firmware/src/main.rs`).

One waveform runs at a time (measured):

- Ready goes low within about 20 µs of a display command and rises when the waveform ends (DU: 312 ms).
- Two areas started back to back, waiting for ready: the second display command was taken only when the first waveform had ended, and both areas ended fully drawn. DU: taken after 320 ms, both done at 631 ms, against 617 ms one after the other. GC16: after 520 ms, 1,029 ms against 1,017 ms.
- A display command sent while a waveform runs, without waiting for ready, is ignored: its area stayed white.
- Register reads do work during a waveform: the engine-status register, `0x1224`, reads 1 while a DU runs and 0 after. The driver does not use this; it watches the ready line.

Load rotation (measured: four 160 × 160 loads with the format word's low two bits at 0–3, then one whole-screen show of the controller's memory):

- The low two bits of a load's format word rotate the image by 0, 90, 180 or 270°, and place the area in a frame rotated the same way.
- 90° and 270° treat the panel as 1404 × 1872: a load requested at (900, 150) with 90° landed at about controller x 150, y 1404 − 900 − 160.
- 180° puts an area requested at (x, y) at (1872 − x − w, 1404 − y − h).
- None of the four is a plain mirror, so the driver loads unrotated and mirrors in software (code: `crates/it8951/src/lib.rs`).

## Update areas

- x and width must be multiples of 4 px; the driver returns `Error::Area` otherwise. It puts no rule on y or height (code: `crates/it8951/src/lib.rs`).
- x, measured: 8 px stripes at x offsets 0, 4, 8 and 12 from a 16 px grid landed exactly on a reference band. Areas at x offsets of 1, 2, 3 and 5 px from the 4 px grid came out as diagonal hatching: the rows are misread.
- Width, measured: areas 100, 108, 116 and 124 px wide landed exactly. Widths of 101–103 px drew straight when each row was padded to a whole word (four pixels), but where the padding lands is not known, so the driver keeps widths to multiples of 4 too.
- `render` widens every area to that 4 px grid (code: `E1003.align_x`, `Rect::aligned` in `crates/render/src/lib.rs`).

## Waveforms

The waveform file holds three modes (measured: spike log; code: `Mode` in `crates/it8951/src/lib.rs`).

| Mode | Number | Time at 22–25 °C | Behaviour seen on the panel |
|---|---|---|---|
| INIT | 0 | 1.38 s, whole screen | clears to white |
| DU | 1 | 0.30–0.33 s | drives only the pixels that change |
| GC16 | 2 | 0.49–0.59 s | drives every pixel in its area, so white margins flash |
| none | 3–15 | 38 ms | nothing is driven |

Time by declared temperature (measured: spike log; the log does not give the area):

| Declared °C | DU ms | GC16 ms |
|---|---|---|
| 22–23 | 334 | 591 |
| 25 | 297 | |
| 30 | 236 | |
| 35 | 212 | |
| 40 | 187 | 493 |
| 45, 50 | 175 | 493 |
| 55 | 200 | 41, as long as an absent mode |
| 60 | 236 | 40, as long as an absent mode |

- Area matters little. DU at 22 °C: 323 ms for 16 × 16 px, 322 ms for 624 × 169 px, 376 ms for the whole screen (measured: spike log). GC16 at 25 °C: 544 ms for the whole screen, 493–503 ms for three smaller areas (measured: `show` log lines).
- The fast table: DU with 45 °C declared takes 175–189 ms and under-drives the ink at room temperature. The firmware uses it only for pressed looks (code: `E1003.fast_celsius`, `fast_table` in `firmware/src/device.rs`).
- Switching tables (measured): declaring a temperature (command `0x0040`) takes about 20 ms of host time whether or not the value changes: about 7.9 ms to send its three words, then ready stays low until about 19.6 ms (twice, about 29.6 ms). 25→45, 45→25, 25→25 and 45→45 °C all cost the same, ten alternations in a row got no cheaper, and the engine-status register (`0x1224`) read 0 after each.
- The first DU after a switch takes no longer than one without, so no table load is put off to the display (measured: a 200 × 100 px area, 308–309 ms at 25 °C and 187–189 ms at 45 °C either way).
- The declared temperature reads back: command `0x0040` with argument 0, then one word read, returns it (measured).
- DU straight after an INIT clear left 6 px black outlines grey; the same outlines were solid after INIT, GC16, then DU. Draw the first frame with GC16 (measured: by eye).
- On a page GC16 has settled, DU and GC16 look the same for black-and-white content; a 1 px line looks slightly grey under either (measured: side by side, by eye).
- Only updates whose changed pixels all end black or white go out as DU (code: `Zones` in `crates/render/src/lib.rs`).

## Loads

| What | Time | Source |
|---|---|---|
| Whole screen (1,314,144 bytes) | 1.66 s | measured: `load` log line |
| its parts | packing on the CPU 0.53 s; in the SPI driver 1.03 s (1.05 s on the wire at 10 MHz, computed); touch reads between chunks 0.1 s | measured: the same load into a bus that drops bytes, on the real bus, and with the touch reads |
| 736 × 828 px | 0.38 s | measured: `load` log line |
| 80 × 64 px | 4 ms | measured: `load` log line |

## Touch (GT911)

| Fact | Source |
|---|---|
| I²C address `0x5d`; the driver tries `0x5d`, then `0x14` | code: `crates/gt911/src/lib.rs`; measured: `touch:` log line |
| A report every 10 ms while touched | measured: register `0x8056` read at start |
| INT on GPIO 2, falling edge | measured: register `0x804D` read at start, and taps arrive on that edge |
| The firmware keeps INT an input, with the ESP32's pull-up on | code: `firmware/src/board.rs`, `firmware/src/touch.rs` |
| The firmware does not drive the GT911's reset line | code: `firmware/src/board.rs` |
| A report gives the finger count and the first finger's x and y | code: `crates/gt911/src/lib.rs` |
| Coordinates are screen pixels: no swap, no mirror | code: `E1003.touch`; measured: five targets tapped in three runs, worst miss 19–34 px, mean offset 3–8 px in x |

## Temperature (SHT40)

| Fact | Source |
|---|---|
| I²C address `0x44`; command `0xFD`, then 10 ms, then 6 bytes with a CRC-8 per word | code: `crates/sht4x/src/lib.rs`; measured: readings of 22–25 °C in a room at that temperature |
| The reading, clamped to 0–50 °C and rounded, is declared to the IT8951; it is read again when over a minute old | code: `firmware/src/device.rs` |
| A failed first read declares 20 °C | code: `firmware/src/main.rs` |

## Memory

| When | Internal RAM | PSRAM | Source |
|---|---|---|---|
| At start | about 226 KB free | 8.39 MB free | measured: `heap [start]` log line |
| Gallery at rest | lowest about 121 KB free | about 5 MB free | measured: `heap` log lines |

Allocations up to 256 bytes stay in internal RAM; larger ones go to PSRAM (code: `firmware/sdkconfig.defaults`).

## Flash layout and flashing

From `firmware/partitions.csv`; the boot log lists the same table (measured).

| Partition | Offset | Size |
|---|---|---|
| `nvs`, `otadata`, `phy_init` | `0x9000`, `0xF000`, `0x11000` | 24 KB, 8 KB, 4 KB |
| `ota_0`, `ota_1` | `0x20000`, `0x720000` | 7 MB each (7,340,032 bytes) |
| `coredump` | `0xE20000` | 384 KB |
| `log` | `0xE80000` | 512 KB |
| `cache` | `0xF00000` | 1 MB |
| `storage` | `0x1000000` | 16 MB |

- Code, crash dumps and anything memory-mapped sit below 16 MB (code: `firmware/partitions.csv`).
- The image may be up to 4,665,344 bytes (code: `firmware/image-budget`); `scripts/image-size.sh` checks it and keeps at least 1 MB of the slot free.
- `scripts/flash.sh` flashes with `espflash` at 230,400 baud and records the log in `out/device.log`. Above that rate the CH340 drops bytes (measured: spike README).
- The script looks for the port at `/dev/cu.wchusbserial*` (a Mac with the WCH driver); `ESPFLASH_PORT` names another. Every flash erases `otadata`, so the image just flashed, in `ota_0`, is the one that boots.

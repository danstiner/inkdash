# Hardware: Seeed reTerminal E1003

What inkDash knows about the board it runs on. Each fact is tagged **code** (the named file sets it) or **measured** (seen on the board). Timings are from one board at 22–25 °C.

## Board

| Part | What we know | Source |
|---|---|---|
| MCU | ESP32-S3 at 240 MHz | code: `firmware/sdkconfig.defaults`; measured |
| PSRAM | 8 MB octal at 40 MHz, the ESP-IDF default | measured: boot log |
| Flash | 32 MB, DIO. 80 MHz in the generated `sdkconfig`, though the bootloader logs a 40 MHz boot speed | measured: boot log; the running clock was not measured |
| Panel controller | IT8951, firmware `Seeed_d_0.1`, waveform file `3M29T` | measured: device info |
| Panel | 1872 × 1404 px, 16 greys, mounted mirrored left to right | code: `E1003` in `crates/render/src/lib.rs`; measured |
| USB | CH340 serial bridge to the ESP32's UART | code: `scripts/flash.sh`; measured |

## Pins and buses

From `firmware/src/board.rs` (code); the panel, touch and sensor work with them (measured).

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

- SPI2 runs at 10 MHz with DMA (code). Reads are corrupt at 20 MHz (measured). The driver polls, so the CPU is busy for a whole transfer (measured).
- I²C0 runs at 400 kHz and carries the GT911 and the SHT40 (code).
- An ESP32 reset does not reset the IT8951 (measured), which is why GPIO 21 and 11 go low at start.

## Panel controller (IT8951)

The driver is `crates/it8951/src/lib.rs`. What it and its callers work around (measured):

- Start-up takes about 2.2 s.
- Each command word costs about 2 ms: the controller holds ready low that long after it. A 6-word display command costs 12–14 ms.
- The temperature must be declared; without it DU took a fixed 1.07 s.
- One waveform runs at a time. Ready goes low within about 20 µs of a display command and rises when the waveform ends.
- A display command sent while a waveform runs, without waiting for ready, is ignored: its area stayed white.
- Starting a second area at once gains nothing: its command is taken only when the first waveform ends. Two DUs took 631 ms that way, against 617 ms one after the other; two GC16s 1,029 ms against 1,017 ms.
- Register reads do work during a waveform: register `0x1224` reads 1 while one runs and 0 after. The driver watches the ready line instead (code).
- A load can be rotated by 0, 90, 180 or 270° (the low two bits of its format word), which turns the area's frame too. None of these is a plain mirror, so the driver mirrors in software (code).

## Update areas

- x must be a multiple of 4 px. Areas 1, 2, 3 and 5 px off that grid came out as diagonal hatching (measured).
- Widths are kept to multiples of 4 px too. Widths of 101–103 px drew straight only with each row padded to a whole word, and where the padding lands is not known (measured).
- The driver returns `Error::Area` for either, and puts no rule on y or height (code).
- `render` widens every area to the grid (code: `E1003.align_x` in `crates/render/src/lib.rs`).

## Waveforms

The waveform file holds three modes; numbers 3–15 return in 38 ms and drive nothing (measured).

| Mode | Number | Time at 22–25 °C | Seen on the panel |
|---|---|---|---|
| INIT | 0 | 1.38 s | clears the whole screen to white |
| DU | 1 | 0.30–0.33 s | drives only the pixels that change |
| GC16 | 2 | 0.49–0.59 s | drives every pixel in its area, so white margins flash |

All measured unless tagged:

- The time follows the declared temperature and hardly the area. A whole screen takes about 50 ms longer than a small area: DU 376 against 322 ms at 22 °C, GC16 544 against 493–503 ms at 25 °C.
- The fast table: DU with 45 °C declared takes 175–189 ms and under-drives the ink at room temperature. The firmware uses it only for pressed looks (code: `E1003.fast_celsius`, `fast_table` in `firmware/src/device.rs`).
- Switching tables means declaring a temperature. That takes about 20 ms (twice, about 30 ms) whether or not the value changes, and the first DU after a switch is no slower.
- The declared temperature reads back: command `0x0040` with argument 0, then one word.
- With 55 or 60 °C declared, GC16 returned in 40 ms, like an absent mode. The firmware declares 0–50 °C (code: `firmware/src/device.rs`).
- DU straight after an INIT clear left 6 px black outlines grey. Draw the first frame with GC16.
- On a page GC16 has settled, DU and GC16 look the same for black-and-white content. A 1 px line looks slightly grey under either.
- Only updates whose changed pixels all end black or white go out as DU (code: `Zones` in `crates/render/src/lib.rs`).
- Times at other temperatures are in `evidence/device-waveforms.log` on the `slint-spike` branch.

## Loads

All measured, at 10 MHz:

- Whole screen: 1.66 s. Of that, 0.53 s is packing on the CPU, 1.03 s is in the SPI driver, and 0.1 s is touch reads between chunks.
- 736 × 828 px: 0.38 s. 80 × 64 px: 4 ms.

## Touch (GT911)

- I²C address `0x5d`; a report every 10 ms while touched (measured).
- INT is on GPIO 2 and falls when a report is ready (measured). The firmware keeps it an input with the ESP32's pull-up on (code: `firmware/src/touch.rs`).
- A report gives the finger count and the first finger's position (code: `crates/gt911/src/lib.rs`).
- Coordinates are screen pixels, with no swap or mirror (code: `E1003.touch`). Measured by tapping five targets in three runs: worst miss 19–34 px, mean offset 3–8 px in x.

## Temperature (SHT40)

- I²C address `0x44` (code: `crates/sht4x/src/lib.rs`). It reads 22–25 °C in a room at that temperature (measured).
- The reading, clamped to 0–50 °C and rounded, is declared to the IT8951, and read again when over a minute old. A failed first read declares 20 °C (code: `firmware/src/device.rs`, `firmware/src/main.rs`).

## Memory

| When | Internal RAM | PSRAM | Source |
|---|---|---|---|
| At start | about 226 KB free | 8.39 MB free | measured |
| Gallery at rest | lowest about 121 KB free | about 5 MB free | measured |

Allocations up to 256 bytes stay in internal RAM; larger ones go to PSRAM (code: `firmware/sdkconfig.defaults`).

## Flash and flashing

- The layout is `firmware/partitions.csv` (code); the boot log lists the same table (measured).
- There are two app slots of 7 MB (7,340,032 bytes) each. The image may be up to 4,665,344 bytes (code: `firmware/image-budget`); `scripts/image-size.sh` checks it and keeps at least 1 MB of the slot free.
- Code, crash dumps and anything memory-mapped sit below 16 MB (code: `firmware/partitions.csv`).
- `scripts/flash.sh` flashes with `espflash` at 230,400 baud and records the log in `out/device.log`. Above that rate the CH340 drops bytes (measured).
- The script looks for the port at `/dev/cu.wchusbserial*` (a Mac with the WCH driver); `ESPFLASH_PORT` names another. Every flash erases `otadata`, so the image just flashed, in `ota_0`, is the one that boots (code).

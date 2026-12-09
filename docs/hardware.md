# Hardware: Seeed reTerminal E1003

## Board

| Part | |
|---|---|
| MCU | ESP32-S3 |
| PSRAM | 8 MB, octal |
| Flash | 32 MB |
| Panel controller | IT8951, firmware `Seeed_d_0.1`, waveform file `3M29T` |
| Panel | 1872 × 1404 px, 16 greys, mounted mirrored left to right |
| USB | CH340 serial bridge to the ESP32's UART |

## Pins and buses

As set in `firmware/src/board.rs`.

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

- Reads from the IT8951 are corrupt at 20 MHz and fine at 10 MHz (measured); faster writes have not been tried.
- A whole screen is 1,314,144 bytes at 4 bits a pixel, so it spends about 1.05 s on the wire at 10 MHz.
- I²C carries the GT911 and the SHT40.
- An ESP32 reset does not reset the IT8951 (measured), which is why GPIO 21 and 11 go low at start.

## Panel controller (IT8951)

The driver is `crates/it8951/src/lib.rs`. What it and its callers work around, all measured on the board:

- Start-up takes about 2.2 s.
- Each command word costs about 2 ms: the controller holds ready low that long after it. A 6-word display command costs 12–14 ms.
- The temperature must be declared; without it DU took a fixed 1.07 s.
- One waveform runs at a time. Ready goes low within about 20 µs of a display command and rises when the waveform ends.
- A display command sent while a waveform runs, without waiting for ready, is ignored: its area stayed white.
- Starting a second area at once gains nothing: its command is taken only when the first waveform ends. Two DUs took 631 ms that way, against 617 ms one after the other; two GC16s 1,029 ms against 1,017 ms.
- Register reads do work during a waveform: register `0x1224` reads 1 while one runs and 0 after. The driver watches the ready line instead.
- A load can be rotated by 0, 90, 180 or 270° (the low two bits of its format word), which turns the area's frame too. None of these is a plain mirror, so the driver mirrors in software.

## Update areas

- x must be a multiple of 4 px (measured): areas 1, 2, 3 and 5 px off that grid came out as diagonal hatching.
- Widths are kept to multiples of 4 px too. Widths of 101–103 px drew straight only with each row padded to a whole word, and where the padding lands is not known (measured).
- The driver returns `Error::Area` for either, and puts no rule on y or height.
- `render` widens every area to the grid.

## Waveforms

The waveform file holds three modes; numbers 3–15 return in 38 ms and drive nothing.

| Mode | Number | Time at 22–25 °C (measured) | Seen on the panel |
|---|---|---|---|
| INIT | 0 | 1.38 s | clears the whole screen to white |
| DU | 1 | 0.30–0.33 s | drives only the pixels that change |
| GC16 | 2 | 0.49–0.59 s | drives every pixel in its area, so white margins flash |

All measured on the board:

- The time follows the declared temperature and hardly the area. A whole screen takes about 50 ms longer than a small area: DU 376 against 322 ms at 22 °C, GC16 544 against 493–503 ms at 25 °C.
- A warmer table is faster: DU with 45 °C declared takes 175–189 ms, and under-drives the ink at room temperature.
- Switching tables means declaring a temperature. That takes about 20 ms (twice, about 30 ms) whether or not the value changes, and the first DU after a switch is no slower.
- The declared temperature reads back: command `0x0040` with argument 0, then one word.
- With 55 or 60 °C declared, GC16 returned in 40 ms, like an absent mode; at 50 °C it still ran. Declare no more than 50 °C.
- DU straight after an INIT clear left 6 px black outlines grey. Draw the first frame with GC16.
- On a page GC16 has settled, DU and GC16 look the same for black-and-white content. A 1 px line looks slightly grey under either.
- Times at other temperatures are in `evidence/device-waveforms.log` on the `slint-spike` branch.

## Touch (GT911)

- I²C address `0x5d`; a report every 10 ms while touched (measured).
- INT is on GPIO 2 and falls when a report is ready. The firmware keeps it an input with the ESP32's pull-up on.
- Coordinates are screen pixels, with no swap or mirror. Measured by tapping five targets in three runs: worst miss 19–34 px, mean offset 3–8 px in x.

## Temperature (SHT40)

- I²C address `0x44`. It reads 22–25 °C in a room at that temperature (measured).
- Its reading is what the firmware declares to the IT8951.

## Flashing

- `scripts/flash.sh` builds, flashes with `espflash` and records the log in `out/device.log`.
- It flashes at 230,400 baud: above that rate the CH340 drops bytes (measured).
- On a Mac with the WCH driver the port is `/dev/cu.wchusbserial*`; `ESPFLASH_PORT` names another.

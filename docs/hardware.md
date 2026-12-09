# Hardware: Seeed reTerminal E1003

## Board

| Part | Notes |
|---|---|
| MCU | ESP32-S3 |
| PSRAM | 8 MB, octal |
| Flash | 32 MB |
| Panel controller | IT8951; it reports firmware version `Seeed_d_0.1` and waveform file `3M29T` |
| Panel | 1872 × 1404 px, 16 greys, mirrored left-to-right |
| USB | CH340 serial bridge to the ESP32's UART |

## ESP32 Pinout

Configured in `firmware/src/board.rs`.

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

- IT8951 reads are corrupt at 20 MHz and fine at 10 MHz (measured). Faster writes are untried.
- A whole screen at 4 bits a pixel takes about 1.05 s to send at 10 MHz.
- I²C carries the GT911 and the SHT40.
- An ESP32 reset does not reset the IT8951 (measured), so GPIO 21 and 11 go low at start.

## Panel controller (IT8951)

The driver is `crates/it8951/src/lib.rs`. Measured on the board:

- Start-up takes about 2.2 s.
- Each command word holds ready low for about 2 ms. A 6-word display command costs 12–14 ms.
- Ready goes low within about 20 µs of a display command and rises when the waveform ends.
- One waveform runs at a time. Display commands are ignored during a waveform, you must wait for ready to go high.
- The temperature must be declared for fast updates; without it DU took a fixed 1.07 s.
- Register reads do work during a waveform.
- A load can be rotated by 0, 90, 180 or 270° using the low two bits of its format word. Mirroring is done by the driver in software.

## Update areas

Measured on the board:

- x must be a multiple of 4 px. Off that grid an area comes out as diagonal hatching.
- Widths are kept to multiples of 4 px too. Other widths need each row padded to a whole word, and where the padding lands is not known.

The driver returns `Error::Area` for either and puts no rule on y or height. `render` widens every area to the grid.

## Waveforms

The waveform file holds three modes; numbers 3–15 drive nothing. Measured on the board:

| Mode | Number | Time at 22–25 °C | Effect |
|---|---|---|---|
| INIT | 0 | 1.38 s | clears the whole screen to white |
| DU | 1 | 0.30–0.33 s | drives only the pixels that change |
| GC16 | 2 | 0.49–0.59 s | drives every pixel in its area, so white margins flash |

- Time follows the declared temperature, not the area. A whole screen takes about 50 ms longer than a small area.
- A warmer table is faster but under-drives the ink at room temperature: DU with 45 °C declared takes about 180 ms.
- Declaring a temperature picks the table and takes about 20 ms, whether or not the value changes. The next update is no slower.
- The declared temperature can be read back: command `0x0040` with argument 0, then read one word.
- Declare at most 50 °C. At 55 °C GC16 does not run.
- The first frame after INIT must be GC16. DU straight after the clear leaves black outlines grey.
- On a page GC16 has drawn, DU and GC16 look the same for black-and-white content. A 1 px line looks slightly grey under either.
- Times at other temperatures are in `evidence/device-waveforms.log` on the `slint-spike` branch.

## Touch (GT911)

I²C address `0x5d`. INT falls when a report is ready; inkDash keeps it an input with the ESP32's pull-up on. Measured on the board:

- A report arrives every 10 ms while touched.
- Coordinates are screen pixels, with no swap or mirror.
- A tap lands within about 35 px of its target.

## Temperature (SHT40)

- I²C address `0x44`.
- It should be read periodically and the temperature declared to the IT8951.

## Flashing

- `scripts/flash.sh` builds, flashes with `espflash` and records the log in `out/device.log`.
- It flashes at 230,400 baud; above that the CH340 drops bytes (measured).
- On a Mac with the WCH driver the port is `/dev/cu.wchusbserial*`; `ESPFLASH_PORT` names another.

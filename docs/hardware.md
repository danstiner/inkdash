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
| 1 | Battery voltage, ADC1 channel 0: half the battery's voltage |
| 40 | Battery divider load switch, high to enable |

- IT8951 reads are corrupt at 20 MHz and fine at 10 MHz (measured). A load's pixels read back right at every clock the divider gives up to 40 MHz (measured, 22 C); the firmware sends them at 26.7 MHz, one step below, and does everything else at 10 MHz.
- A whole screen at 4 bits a pixel takes about 1.05 s to send at 10 MHz and 0.4 s at 26.7 MHz (measured).
- I²C carries the GT911, the SHT40, the PCF8563 clock (0x51) and the SY6974B battery charger (0x6B).
- The firmware reads the battery's voltage once an hour, and once right after it starts: it switches the divider on, waits 10 ms, averages four ADC readings at 12 dB with curve-fitting calibration, switches it off and doubles the result. It reads the charger's status register (0x08: charge state in bits 4:3, power good in bit 2) with each voltage reading, and again once a minute on the I/O thread's turn for the temperature sensor, keeping the voltage last read. The voltage reads high while the charger runs. The charger's USB detection pins are not wired to the USB-C data lines, which go to the CH340, so it always takes the unknown-adapter input limit of 500 mA: a full charge from empty takes roughly 6 to 7 hours on any supply. The firmware never writes to the charger, so it runs on its defaults. The charger's driver is `crates/sy6974b`, the rules for the battery are in `crates/battery`, and the pin, the divider and the glue between them are `firmware/src/gauge.rs`.
- An ESP32 reset does not reset the IT8951 (measured), so GPIO 21 and 11 go low at start.

## Panel controller (IT8951)

Measured on the board:

- Start-up takes about 2.2 s.
- Each command word holds ready low for about 2 ms. A 6-word display command costs 12–14 ms.
- The image address, written once at start-up, holds through loads, reads, temperature writes and waveforms (measured).
- Ready goes low within about 20 µs of a display command and rises when the waveform ends.
- One waveform runs at a time. Display commands are ignored during a waveform, you must wait for ready to go high.
- The temperature must be declared for fast updates; without it DU took a fixed 1.07 s.
- Register reads do work during a waveform.
- A load can be rotated by 0, 90, 180 or 270° using the low two bits of its format word. There is no mirror setting, so the left-to-right mirror has to be done in software.

### Reading the image memory

Measured on the board:

- The memory holds a byte a pixel, the level in the high nibble, in rows of the screen's width. A 16-bit word read holds two pixels, the first in the low byte.
- A whole screen (1,314,144 words) reads in about 2.7 s and a 400 x 100 area in about 180 ms.

`It8951::read_area` reads an area back at 10 MHz, a row at a time:

- It calls back once per row, top to bottom, with the row's words as a load sends them, four pixels to a word. The rows of an area just loaded are the loaded words, mirrored panel or not.
- A burst is a command with the address and the length in words, a start command, one frame of words, and an end command. The words from the area's first to its last are read in bursts of up to 4,096 words and those between its rows are dropped, so a narrow area costs the clock of the rows it spans, not a command pair a row.
- A row callback that fails ends the read with its error, after the burst in progress is read to its end and dropped.
- The callback runs inside a burst with chip-select held, so a caller that waits in it holds the bus.
- A read holds one row and keeps about 1.4 KB on the stack.
- The `bench,clock` build's clock steps use it to compare what each load left in the memory with a reference read.

## Update areas

Measured on the board:

- x must be a multiple of 4 px. Off that grid an area comes out as diagonal hatching.
- Widths should be multiples of 4 px too. Other widths need each row padded to a whole word, and where the padding lands is not known.
- y and height can be any value.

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

## Touch (GT911)

I²C address `0x5d`. INT falls when a report is ready. Measured on the board:

- A report arrives every 10 ms while touched.
- Coordinates are screen pixels, with no swap or mirror.
- A tap lands within about 35 px of its target.

## Temperature (SHT40)

- I²C address `0x44`.
- It should be read periodically and the temperature declared to the IT8951.

## Flashing

- Flash at 230,400 baud or less; above that the CH340 drops bytes (measured).
- On a Mac with the WCH driver the serial port is `/dev/cu.wchusbserial*`.
- `scripts/flash.sh` writes the bootloader esp-idf-sys builds, which has app rollback; espflash's own does not.
- A slot written by an update boots once as pending. It is confirmed (`ota: marked valid`) once the first frame is shown and, on a device with settings for the add-on, the add-on has made contact (its first state or a frame). A failed start-up marks it invalid and resets, and the bootloader boots the previous slot. A device without those settings confirms after the first frame.
- A pending slot has 1 hour from boot to be confirmed; otherwise it is marked invalid and the device resets into the previous slot. That one deadline covers an add-on out of reach and a hang before the first frame, with or without settings. A confirmed app on a device with settings that fails to reach the add-on for 1 hour reboots. Each reboot in a row doubles the wait (2 h, 4 h, up to 24 h), and contact resets it to 1 hour. The count lives in RTC memory, not flash. Only failed attempts count, so a device that reaches the add-on rarely is not rebooted for silence, and a device without settings never is. The `short-backoff` feature shortens the waits to 20 s and 80 s, and the pending deadline to 30 s, for testing.
- A language pack is written into `locale` in an update boot. A device offered a pack it can take (not pending, not too large, not the one it holds) sets a flag in RTC memory and restarts, sending nothing. The boot that finds the flag clears it at once, so a crash on the way leads to a normal boot. It maps no `locale`, draws no dashboard and skips the start-up INIT clear. It draws only the update icon, in a 32 px padded box at the tray's spot, with one GC16, and the rest of the panel keeps its last image. It connects, reports that it draws with the built-in font because it is updating, and takes the add-on's offer. It erases the first extent first, then ahead of the writes (64 KB blocks while a whole block of the pack remains, 4 KB sectors for the tail, each sector once), reads the pack back against its hash, and writes the header last. It restarts when the pack is written, when a transfer fails, or 60 s after boot with no offer. After 3 update boots in a row with no offer (kept in RTC memory, reset by an offer or a cold start) a normal boot stops restarting for a pack until the next cold start. Power lost midway leaves the old pack, no pack, or the new one. Signing comes later; until then the pack's own SHA-256 is the check.
- Before it restarts for an update (an app once it is written, a pack once its offer is taken) the device draws a pop-up over what is showing, "Updating / Back in a moment", with one GC16 over 1056 x 544 px, and takes no more touches. A finger resting on a control is released first, with no tap, and the boxes that earlier presses left black and white end in the same draw. The link thread asks, the UI thread draws and answers once the panel has it, and the restart follows; if the UI has not answered in 5 s the restart goes anyway (`update pop-up: not on the panel within 5000 ms`). No other restart draws it, and a bench build does not ask. Nothing takes the pop-up down: the next boot that clears the panel does.
- A pack that hashes right can still crash the font code. The device stores the pack's id in RTC memory before it hands the pack's fonts to that code and clears it after the first frame. A boot that finds the id of the pack in the partition still there, after a restart, a panic or a watchdog reset, draws with the built-in font and reports `guard`; a power-on or a flash over USB tries the pack again. Writing a pack clears it. The add-on does not offer the id the device already holds, and stops offering a pack after three starts in an update boot that did not finish.

## Flash layout

32 MB quad flash (`firmware/partitions.csv`). Anything mapped or executed sits below 16 MB, which the ESP32-S3 cannot map past; above it only data read through the partition API.

| Partition | Offset | Size |
|---|---|---|
| nvs, otadata, phy_init | 0x9000 | 24 KB, 8 KB, 4 KB |
| ota_0, ota_1 | 0x20000, 0x620000 | 6 MB each |
| locale (mapped) | 0xC20000 | 3.5 MB |
| coredump | 0xFA0000 | 384 KB |
| log, cache (above 16 MB) | 0x1000000, 0x1200000 | 2 MB, 12 MB |
| storage (above 16 MB) | 0x1E00000 | the rest (2 MB) |

At every start `firmware/src/flash_check.rs` verifies that addresses above 16 MB reach their own flash and do not wrap onto the same address 16 MB lower. When the check fails the firmware logs an error, and `flash_check::require()` tells every writer of `log`, `cache` and `storage` no.

The log is 2 MB for capacity: it is kept until it is sent, so it must cover days without contact. The cache holds content from the add-on (pictures, recipes, other pages), stored compressed so the device can show it without Wi-Fi; it is safe to lose.

# Power budgets for a battery e-paper dashboard (ED103TC2-class panel, 3000 mAh)

Research date: 2026-12-01. Companion to `docs/hardware.md` and `docs/epd-controller-research.md`; figures already sourced there are reused, not re-derived.

Evidence tags:

- **[V]** read in the cited source during this research (datasheet text, vendor docs, driver source code).
- **[D]** derived from [V] figures by arithmetic or reasoning; check before relying on it.
- **[U]** unverified: from memory, from a search-result summary only, or an assumption where no figure exists.

Access notes (nothing was worked around):

- esp32.com forum threads returned a bot-challenge page; their content is cited only where a search summary quoted it, and tagged [U].
- Nordic's `nrfconnectdocs.nordicsemi.com` returned HTTP 403 to a plain client; the same pages were readable through the normal web-fetch tool. The nRF54H20 product specification (current tables) could not be retrieved at all (404/403); nRF54H20 figures below come from Nordic's product page and SDK power-management guide.
- Good Display's DEJA-TC103 and GDEP103TC2 spec PDFs were not retried (`hardware.md` records HTTP 403).
- The model that produced every table is [`tools/power_budget.py`](../tools/power_budget.py) (`python3 tools/power_budget.py`); change a constant and rerun to redo the tables.

---

## 1. Executive summary

**Headline (base assumptions, 3000 mAh, mA average and battery life).** S1 = clock every minute, S2 = clock every 5 minutes, S3 = PIR-gated redraws (3 h/day near). All three include 100 data updates, 1 art change and 30 touches a day. Every custom-hardware row includes 0.41 mA for a GT911-class touch controller scanning 3 h/day (section 4.5); section 5.4 shows the table without it.

| Design | S1 | S2 | S3 |
|---|---|---|---|
| ESP A: S3 + C6 (S3 light sleep, PSRAM kept) | 2.78 mA, 45 d | 1.60 mA, 78 d | 1.41 mA, 89 d |
| ESP A: S3 + C5 | 2.83 mA, 44 d | 1.65 mA, 76 d | 1.46 mA, 85 d |
| ESP A: P4 + C6 | 2.66 mA, 47 d | 1.38 mA, 3.0 mo | 1.18 mA, 3.5 mo |
| ESP A: P4 + C5 | 2.71 mA, 46 d | 1.44 mA, 87 d | 1.23 mA, 3.3 mo |
| ESP B: S3 + C6 (S3 deep sleep) | 2.40 mA, 52 d | 1.08 mA, 3.8 mo | 0.86 mA, 4.8 mo |
| ESP B: S3 + C5 (C5 holds the screen in PSRAM) | 2.55 mA, 49 d | 1.22 mA, 3.4 mo | 1.01 mA, 4.1 mo |
| ESP B: P4 + C6 | 2.62 mA, 48 d | 1.14 mA, 3.6 mo | 0.90 mA, 4.6 mo |
| ESP B: P4 + C5 | 2.77 mA, 45 d | 1.28 mA, 3.2 mo | 1.04 mA, 3.9 mo |
| ESP B: IT8951 power-gated + C6 | 2.83 mA, 44 d | 1.18 mA, 3.5 mo | 0.91 mA, 4.5 mo |
| ESP B: IT8951 power-gated + C5 | 2.88 mA, 43 d | 1.23 mA, 3.3 mo | 0.97 mA, 4.2 mo |
| ESP hybrid: S3 + C6 (A while near, B while away) | 2.44 mA, 51 d | 1.14 mA, 3.6 mo | 0.90 mA, 4.5 mo |
| nRF54LM20 + STM32U5G9 (LTDC) | 1.31 mA, 3.1 mo | 0.68 mA, 6.0 mo | 0.58 mA, 7.0 mo |
| nRF54LM20A/B + IT8951 asleep, memory kept | 2.09 mA, 60 d | 1.26 mA, 3.3 mo | 1.12 mA, 3.7 mo |
| nRF54LM20A/B + IT8951 power-gated | 2.66 mA, 47 d | 1.06 mA, 3.9 mo | 0.80 mA, 5.1 mo |
| nRF54LM20A/B + IT8951 hybrid (asleep near, gated away) | 2.55 mA, 49 d | 1.05 mA, 3.9 mo | 0.69 mA, 5.9 mo |
| nRF54H20 + IT8951 asleep, memory kept | 2.12 mA, 59 d | 1.29 mA, 3.2 mo | 1.15 mA, 3.6 mo |
| nRF54H20 + IT8951 power-gated | 2.70 mA, 46 d | 1.09 mA, 3.8 mo | 0.83 mA, 5.0 mo |
| nRF54H20 + IT8951 hybrid | 2.59 mA, 48 d | 1.08 mA, 3.8 mo | 0.72 mA, 5.7 mo |
| reMarkable 2 today (awake) | 119 mA, 25 h | 119 mA, 25 h | 119 mA, 25 h |
| reMarkable 2 with suspend | 7.6 mA, 16 d | 4.0 mA, 31 d | not possible (no sensor input; touch cannot wake it); 3.2 mA, 40 d with no clock |

Every design except the rM2 meets the one-week goal by a wide margin, in every scenario. The differences between custom designs are a factor of two to three, not ten.

**What dominates.**

1. **The number of screen updates.** One DU update costs about 12 µAh in the panel alone (380 mW typical through a 75 % efficient PMIC for 0.32 s) [D]. A clock redrawn every minute is 1440 of them: 19.5 mAh/day, 0.8 mA, before the driver's share. S1 is 1.7-2.5 times S2 in every design. This is the same conclusion as the "no UI that changes just because time passes" rule, in mAh.
2. **The touch controller while someone is near.** A GT911 draws 3.3 mA in its idle-scan (Green) mode and 70-120 µA even in its Sleep mode [V]. Three hours a day in Green mode is 9.9 mAh/day (0.41 mA), the same in every design. In the low-floor designs it is the largest single line in S2 and S3.
3. **The driver's sleep current when it keeps its memory.** ESP32-S3 light sleep with PSRAM (0.38 mA by datasheet, 0.7-1.3 mA on real boards), ESP32-P4 light sleep with PSRAM (about 0.2-0.4 mA by datasheet, unmeasured), IT8951 Sleep mode (no published figure at all). At the base values each adds 8-15 mAh/day; at the high end of their ranges, 30 mAh/day or more.
4. **The driver's active current per update** in the ESP designs: an S3 or P4 drawing 120-140 mA for 0.4 s costs as much as the panel (12-18 µAh per update). The IT8951 costs about 5 µAh; the STM32U5G9 under 1 µAh.
5. The radio is not a dominant term in any design. The ESP32-C6's keep-alive (about 90 µA) is 2 mAh/day; the nRF54's is 0.1 mAh/day.

**Unknowns that could change the ranking** (detail in section 6): the IT8951's Sleep-mode current and its real start-up time; whether a power-gated IT8951 can do a DU update without re-driving the old image (it forgets what is on the glass); the panel's real energy for a small-region DU; the S3's real light-sleep current with PSRAM on the chosen board; the C5's light-sleep floor; whether a lower-power touch scan is available.

**Recommendation.** For the ESP path, variation B (or the hybrid) beats variation A by 0.4-0.55 mA with an S3 driver (up to 0.3 mA with a P4), and S3 + C6 is the cheapest pairing; the C5's higher sleep floor (and its PSRAM, if it holds the screen) costs 0.05-0.15 mA. The IT8951 designs land in the same band as the ESP variation B designs, so the E1003 is a fair prototype of the achievable battery life. The nRF54LM20 + STM32U5G9 design is 1.2-1.6 times better than the next-best design as budgeted, and about twice as good once the touch controller's cost is brought down (section 4.4).

---

## 2. Figures found

### 2.1 ESP32-C6 and ESP32-C5

| Item | ESP32-C6 | ESP32-C5 | Source |
|---|---|---|---|
| Deep sleep (RTC timer + LP memory) | 7 µA | 12 µA | [V] C6 datasheet v1.6 Table 5-11; C5 datasheet v1.5 Table 5-12 |
| Deep sleep, Espressif's measured average | about 6.7 µA | about 10.0 µA | [V] ESP-IDF low-power guide (Wi-Fi), each chip |
| Light sleep, CPU and peripherals powered down | 35 µA | 60 µA | [V] datasheets |
| Light sleep, CPU powered down only, peripheral clocks off | 180 µA | 250 µA | [V] datasheets |
| Light sleep floor seen with Wi-Fi association kept (minimum current in Espressif's auto-light-sleep test) | 52-53 µA | 217-219 µA | [V] ESP-IDF low-power guide |
| Light sleep measured on a board (XIAO, 3.8 V) | 220-233 µA | not found | [V] Qoitech blog |
| Deep sleep measured on a board (XIAO) | 16.9 µA | not found | [V] Qoitech blog |
| Power off (CHIP_PU low) | 1 µA | 2 µA | [V] datasheets |
| 802.15.4 RX | 74 mA | 78 mA | [V] datasheets |
| 802.15.4 TX at 0 dBm / 12 or 9 dBm / 20 dBm | 119 / 187 / 305 mA | 138 / 179 / 337 mA | [V] datasheets |
| Wi-Fi RX, 2.4 GHz HE20 | 78 mA | 87 mA | [V] datasheets |
| Wi-Fi RX, 5 GHz | n/a | 110 mA | [V] C5 datasheet Table 5-8 |
| Wi-Fi TX, 802.11ax | 252 mA (16.5 dBm) | 245 mA (2.4 GHz), 388 mA (5 GHz) | [V] datasheets |
| Bluetooth LE RX / TX at 0 dBm | 71 / 130 mA | 79 / 140 mA | [V] datasheets |
| Modem sleep, CPU idle | 14-17 mA (80-160 MHz) | 12-18 mA (80-240 MHz) | [V] datasheets |
| Wi-Fi associated, auto light sleep, shielded box: DTIM1 / DTIM3 / DTIM10 | 0.919 / 0.368 / 0.172 mA | 2.4 GHz 1.342 / 0.651 / 0.398 mA; 5 GHz 1.514 / 0.764 / 0.451 mA | [V] ESP-IDF low-power guide |

Notes:

- **LP core.** Neither datasheet gives a separate "light sleep with the LP core running" figure. The LP CPU and LP memory stay powered in deep sleep [V], so the 7 µA / 12 µA rows are with the LP domain on but the LP CPU idle. LP core active current: not found [U].
- **C5 against C6.** The C5's light-sleep floor is 1.7x (datasheet) to 4x (Espressif's Wi-Fi test) the C6's. That, not the radio, is the C5's power cost.
- **`hardware.md` correction.** Its "0.6-1.3 mA in auto light sleep, DTIM3" figure is the ESP32-S3/C3 class. The C6 page gives 0.368 mA at DTIM3 and 0.172 mA at DTIM10 [V].
- **Cost of one beacon wake, derived from Espressif's table** [D]: (0.172 - 0.052) mA x 1.024 s = 123 µC at DTIM10; 97 µC at DTIM3; 89 µC at DTIM1. About 1-1.5 ms of receive at 80 mA.
- **Thread sleepy end device average: not published** [V: absent]. ESP-IDF's `ot_sleepy_device/light_sleep` example supports C5, C6, H2 and S31, uses `ot pollperiod 3000`, and recommends light sleep over deep sleep (deep sleep reboots and must re-attach); its README gives no current figure. A forum thread asking Espressif for indicative SED numbers has no answer in the search summary [U]. A blog quotes "about 30 µA between polls, about 190 µA averaged while exchanging traffic" for an H2-class device with no method [U].
- **My estimate for a C6 sleepy end device** [D]: one data poll is about 350 µC (Nordic measures 15 µC per poll on the nRF54LM20A at 3.3-5 mA radio current; scaled to 74-119 mA, plus CPU wake). At a 9 s poll: 39 µA + 50 µA floor = about 90 µA. C5: about 143 µA. Range 60-300 µA depending on the board's floor.
- **CSL / SSED on ESP32 Thread.** ESP-IDF's OpenThread Kconfig has `CONFIG_OPENTHREAD_CSL_ENABLE` ("Enable CSL feature", default off) with accuracy and uncertainty settings [V]. So CSL exists in the stack; how well it works as an SSED on a C6, and its current, are unverified [U]. It will need the 32 kHz crystal for timing accuracy.
- **Wi-Fi 6 TWT average: not published** [V: absent]. ESP-IDF's `wifi/itwt` example README has empty "typical current consumption" sections and says light sleep with iTWT "will support". The low-power guide does not mention TWT. One hobbyist report of a C6 on a Wi-Fi 6 router in light sleep averaged 23 mA (search summary) [U]. Derived upper bound on the benefit [D]: with a 10 s TWT interval and the 123 µC wake above, the radio adds about 12 µA to the 52 µA floor, so roughly 65-100 µA if TWT worked perfectly; DTIM10 already achieves 172 µA without TWT.
- **ESP32-H2** (for reference): 802.15.4 RX 25 mA, TX 36 mA at 0 dBm; light sleep 25 µA (CPU and peripherals down) or 85 µA; deep sleep 7 µA [V] H2 datasheet v1.3. As a Thread-only keep-alive chip it would be about 3x cheaper per poll than a C6.
- Out of scope but worth knowing: the ESP32-H21 (announced March 2026: 8.2 mA RX, 9 µA light sleep) and ESP32-S31 (dual-core RISC-V with Wi-Fi 6, Bluetooth and 802.15.4, octal PSRAM; parallel LCD output not confirmed) appear in search summaries and ESP-IDF target lists [U].

### 2.2 ESP32-S3

| Item | Value | Source |
|---|---|---|
| Deep sleep, RTC memory on | 7 µA (8 µA with RTC peripherals) | [V] datasheet v2.2 Table 5-10 |
| Deep sleep, Espressif measured | 6.8-6.9 µA | [V] ESP-IDF low-power guide |
| Deep sleep on a board (XIAO S3) | 13.4 µA | [V] Qoitech |
| Deep sleep quoted by Seeed for the reTerminal E series | about 14 µA | [V] Seeed wiki, Arduino cookbook (generic E-series sketch, not stated as E1003-specific) |
| Light sleep, VDD_SPI and Wi-Fi powered down, GPIOs high-impedance | 240 µA | [V] datasheet |
| Add for PSRAM in light sleep | 140 µA (8 MB octal, 3.3 V), 200 µA (8 MB octal, 1.8 V), 40 µA (2 MB quad) | [V] datasheet Table 5-10 note 1 |
| Light sleep with 8 MB octal PSRAM, datasheet sum | 380 µA | [D] |
| Minimum current in Espressif's Wi-Fi auto-light-sleep test (no PSRAM stated) | 280 µA | [V] ESP-IDF low-power guide |
| Light sleep measured, XIAO S3 | 2.88 mA default; 692 µA with flash power-down | [V] Qoitech |
| Light sleep measured, Arduino Nano ESP32 (S3R8, 8 MB PSRAM) | 1.27 mA best case; poster expected about 400 µA | [V] Arduino forum |
| Light sleep on a custom board | about 700 µA with flash powered down, about 1.9 mA with it powered | [U] esp32.com, search summary |
| Powering the CPU down in light sleep | saves about 650 µA | [V] ESP Techpedia (AI-translated page) |
| Active, 240 MHz, both cores, 32-bit data access | 66.2 mA (peripheral clocks off) / 81.3 mA (on) | [V] datasheet Table 5-9 |
| Active, 240 MHz, both cores, 128-bit (vector) data access | 91.7 / 107.9 mA | [V] datasheet |
| Flash access adder | about 10 mA | [V] datasheet note |
| Wake from deep sleep to wake stub | 2.657 ms (logic-analyser example) | [V] ESP-IDF deep-sleep wake stub guide |
| Wake from deep sleep to `app_main` | not published; `CONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP` shortens it; PSRAM memory test adds about 1 s per 4 MB if left on | [V] ESP-IDF speed guide; total [U] |

**PSRAM retention in light sleep** [V] ESP-IDF low-power guide (S3 and P4 pages, same wording): "Due to the shared power pins between flash and PSRAM, cutting power to PSRAM would result in data loss. Therefore ... enabling this option [power down flash] requires that the system does not utilize PSRAM." So with PSRAM kept, VDD_SPI stays on, and the datasheet's 240 µA (which assumes VDD_SPI off) understates it: add the PSRAM, the flash's standby current, and any pin leakage. `CONFIG_ESP_SLEEP_PSRAM_LEAKAGE_WORKAROUND` and flash deep-power-down (`CONFIG_ESP_SLEEP_SET_FLASH_DPD`) exist to reduce this [V] sleep-modes guide. Also: a task whose stack is in PSRAM cannot request sleep [V].

Budget values: light sleep with PSRAM 600 µA base (380-1300); active while drawing 120 mA (vector workload plus PSRAM and flash access) [D]; boot from deep sleep to first SPI command 150 ms at 50 mA average, range 40-400 ms [U].

### 2.3 ESP32-P4

| Item | Value | Source |
|---|---|---|
| Active, 400 MHz, both cores, 32-bit data access | 97 mA (peripheral clocks off) / 150 mA (on) | [V] datasheet v0.7 Table 5-7 |
| Active, 400 MHz, one core CoreMark | 66 / 110 mA | [V] |
| Active, 200 MHz, both cores | 58 / 100 mA | [V] |
| Idle (WAITI), 400 MHz | 23 / 56 mA | [V] |
| Light sleep, all supplies enabled | 0.8 mA | [V] Table 5-8 |
| Light sleep, peripherals off, data kept in HP memory | 75 µA | [V] |
| PSRAM in light sleep | figures are with PSRAM unpowered; powering it adds "about 0.1 mA, in addition to the current required for the PSRAM's operating mode" | [V] Table 5-8 note 2 |
| Deep sleep (LP timer + LP memory) | 12 µA | [V] |
| Power off | 1 µA | [V] |
| In-package PSRAM | 16 or 32 MB, 16-line, 1.8 V, fed from the chip's own VDD_PSRAM LDO | [V] |
| PSRAM self-retention current | not in the datasheet | [U] |
| Boot time | not found | [U] |
| EPDiy on the P4 | not supported. Issue #430 ("About esp32p4 compatibility issues", closed July 2025): the maintainer says a port "would likely be a lot of work" and "may not be a lot faster (the S3 version is very optimized with its vector extensions)" | [V] GitHub issue |
| Other parallel e-paper on the P4 | none found | [U] |

Budget values: light sleep with PSRAM kept 350 µA base (175-1000) = 75 + 100 + an assumed 150 µA for the PSRAM itself and extra regulators [D/U]; active 140 mA; boot 200 ms at 60 mA [U].

### 2.4 IT8951

**Start-up time (the prominent unknown).** No published figure exists in any source read. What the sources do say:

| Evidence | Value | Source |
|---|---|---|
| Power-on sequence: 1.8 V core stable, then 3.3 V, then release reset | TS1 min 0 µs, TS2 min 10 µs; no maximum and no firmware boot time given (table text is scrambled by the PDF's watermark; values as extracted) | [V] ITE IT8951 datasheet V0.2.4.3, section 6.4 |
| Waveshare driver: reset | high 200 ms, low 10 ms, high, wait 200 ms, then every command waits on HRDY | [V] `EPD_IT8951.c` |
| M5Stack M5EPD driver: reset | 20 ms and 100 ms delays, then SYS_RUN | [V] `M5EPD_Driver.cpp` |
| ESPHome driver (2026.7+): reset | 10 ms pulse, then a 300 ms floor "SPI ROM boot ... 300ms matches what most IT8951 reference drivers use for safety", then HW_RDY gating, SYS_RUN, 10 ms | [V] `it8951.cpp` |
| Zephyr driver: reset | 5 ms + 20 ms pulse, 150 ms wait, then wait for HRDY with a 5 s timeout ("leaves margin for the IT8951 to become ready after reset") | [V] `display_it8951.c`, binding YAML |
| Wake from Sleep | SYS_RUN then 10 ms "clocks settle"; "SRAM/registers (packed-write mode, VCOM, LUT) are retained across sleep, so SYS_RUN + a short settle is all that's needed" | [V] ESPHome `it8951.cpp` comments |
| After power-on the controller does not know what is on the glass | "INIT: Full erase to white. Use after power-on or when display state is unknown." | [V] ESPHome IT8951 docs |

Derived start-up budget [D]:

| Path | Time to "ready for image data" | Basis |
|---|---|---|
| Power-gated: rails up, reset, firmware and waveform load from SPI flash, SYS_RUN, VCOM and temperature set | **about 0.15-0.4 s; 0.3 s used.** Could be longer: every driver waits on HRDY after a fixed 100-300 ms delay, and nobody publishes when HRDY actually rises | reset 10-25 ms + boot wait 100-300 ms + init commands 20-40 ms |
| From Sleep (PLL, oscillator and panel power off; SDRAM in self-refresh) | **about 10 ms** | SYS_RUN + 10 ms settle [V in code] |
| From Standby (clocks gated; PLL, oscillator and panel power still active) | **under about 1 ms** (asynchronous wake-up, nothing to relock) | datasheet Table 6-1 [V]; time [D] |

Effect on touch latency [D], adding the EPD rail ramp (20-35 ms, earlier report) and a DU of 220-294 ms:

| IT8951 state between updates | First frame after a tap | Update complete |
|---|---|---|
| Standby | 20-35 ms | 250-330 ms |
| Sleep, memory kept | 35-50 ms | 300-370 ms |
| Power-gated, prior image can be re-seeded and DU used | 200-400 ms | 450-700 ms |
| Power-gated, GC16-length drive needed (base assumption) | 200-400 ms | 750-1000 ms |

Effect on energy per update [D/U]: the boot itself is small (0.3 s at an assumed 40 mA = 3.3 µAh; 1.0 s would be 11 µAh). The larger cost is the lost state. A cold IT8951 believes the panel is in whatever state its buffer initialises to, so a DU update (which only drives pixels it thinks are changing) would leave old black pixels behind. Either the firmware offers a way to load the old image as the "previous" state without driving the panel (not found in any driver or document read [U]), or each update must use a mode that drives every pixel in the region (GC16: 450-540 ms, with a visible flash in that region), or the old image is driven first and then the new one. The base budget assumes the GC16-length drive: +9 µAh of panel energy and +3.6 µAh of IT8951 time per update compared with a warm DU, on top of the 3.3 µAh boot.

Screen reload: only the region being updated needs its old pixels, so a full-screen reload per update is not required. If it were, 1.31 MB (4-bit) takes 0.53 s at 20 MHz SPI (+8.4 µAh per update); a 1-bit copy (329 KB) takes 0.13 s (+2 µAh) [D]. The E1003 runs its IT8951 at 20 MHz (ESPHome preset) or 10 MHz (Zephyr devicetree) [V].

**Power.**

| Item | Value | Source |
|---|---|---|
| Power modes | Active; Standby (clocks gated, PLL/oscillator/panel power active, SDRAM self-refresh); Sleep (PLL, oscillator and panel power down, SDRAM self-refresh) | [V] datasheet section 6.2, Table 6-1 |
| Current in any mode | **not in the datasheet** | [V: absent] |
| Absolute maximum power dissipation | 300 mW | [V] datasheet section 8 |
| Memory | built-in 32 Mbit (4 MB) mobile SDRAM | [V] datasheet features |
| Waveshare 10.3" HAT (IT8951 board + this panel class), 5 V | "Total refresh power: 1.2 W (typ.)", "Total standby power: 0.1 W (typ.)"; full refresh 450 ms, partial about 0.3 s | [V] Waveshare product page; method not stated |
| M5Paper (ESP32 + IT8951E, 4.7"), everything but the RTC switched off | 10 µA at 3.7 V | [V] M5Stack docs |
| reTerminal E1003 | "up to 6 months" on 3000 mAh at one refresh a day (so under 0.7 mA average); two power-enable GPIOs, 1.8 V logic (GPIO 21) and the EPD supply (GPIO 11), "held low during deep_sleep" | [V] Seeed wiki; ESPHome `display.py` preset; Zephyr devicetree (`enable-gpios`, `ite-enable-gpios`) |
| Measured E1003 currents (deep sleep, per refresh) from Seeed or users | **none found** | [V: absent] |
| DEJA-TC103 power and start-up | not retrieved | [U] |

Budget values [U unless stated]: IT8951 active 0.2 W (54 mA at the battery), between Waveshare's 0.1 W idle board and the chip's 0.3 W ceiling; Sleep with memory kept 0.5 mA base, range 0.2-3 mA (SDRAM self-refresh plus core leakage plus the 1.8 V and 3.3 V regulators; nothing published); power-gated 0.5 µA (load-switch leakage); boot 0.3 s at 40 mA. Waveshare's "0.1 W standby" is the board idling with clocks running, not the Sleep command, and its 1.2 W "typical refresh" is more than twice the sum of this report's panel and IT8951 figures; section 5.5 shows the effect of doubling panel energy.

The E1003 is, electrically, a power-gated IT8951 design: ESPHome's preset sets `sleep_when_done: false` for it and relies on the enable pins [V].

### 2.5 Touch controllers and PIR

| Item | Value | Source |
|---|---|---|
| GT911 Normal mode (touch present) | 8 mA typ, 14.5 mA max | [V] GT911 datasheet section 10.4 (AVDD 2.8 V) |
| GT911 Green mode (idle scan, about 40 ms cycle; enters Normal on any touch) | 3.3 mA typ | [V] |
| GT911 Doze / Gesture mode (wakes on swipe, double-tap or letter; not a single tap) | 0.78 mA typ | [V] |
| GT911 Sleep mode (host must wake it through the INT pin; no touch detection) | 70-120 µA | [V] |
| GT911 response times | Green under 48 ms, Sleep under 200 ms, initialisation under 200 ms | [V] |
| GT9110H (the FT11 panel's controller) | not found; a larger-panel sibling, assume no better | [U] |
| Parade (rM2 type, PIP 1.7) idle or look-for-touch current | not published for this part. Older Parade briefs: TMA568 15 µW deep sleep, 12 mW average; TMA448 15 µW deep sleep, 8.5 mW average, "low-power look-for-touch mode" with no figure; TT41XXX up to 30 µW deep sleep | [U] search summaries of Parade product briefs |
| Panasonic EKMB PIR | 1, 2 or 6 µA standby versions; EKMB1301111K page: 6 µA, digital output, 5 m | [V] Panasonic page (6 µA part); 1 and 2 µA options [U] search summary. One summary says the 1 µA type averages 1.9 µA in standby |

Consequences [D]:

- "Touch controller hibernating until presence: about 0" in `hardware.md` only holds if the GT911's supply is switched off. Its own Sleep mode is 70-120 µA: 1.7-2.9 mAh/day, more than a whole nRF54 design's sleep floor.
- While someone is near, Green mode at 3.3 mA is the largest continuous draw in the device. 3 h/day is 9.9 mAh/day. Doze mode would cut that to 2.3 mAh/day but needs a double-tap or swipe to wake.
- Waking a powered-off GT911 takes up to 200 ms plus its configuration download, which is fine when the PIR gives seconds of warning.

### 2.6 nRF54LM20A/B and nRF54H20

| Item | nRF54LM20A / B | nRF54H20 | Source |
|---|---|---|---|
| RAM / NVM | 512 KB / 2 MB | 1 MB / 2 MB (about 760 KB for the application core in the default memory map) | [V] product pages; H20 map from earlier report |
| CPU | 128 MHz Cortex-M33, 503 CoreMark, 193 CoreMark/mA; RISC-V coprocessor | 320 MHz Cortex-M33 application core + 256 MHz radio core + two RISC-V cores; 1290 CoreMark (max performance), 515 (max efficiency) | [V] product pages |
| Radio RX | 3.3 mA | "as low as 1.7 mA" at 3 V, DC/DC | [V] product pages |
| Radio TX | 5.0 mA at 0 dBm; up to +7/+8 dBm | up to +10 dBm; TX current not on the page | [V]; H20 TX [U] |
| Sleep | 0.7-4.3 µA at 3 V (System OFF 0.7 µA; 1.0 µA with GRTC) | product specification not retrievable. SDK guide targets: application core under 10 µA in suspend-to-RAM and radio core under 10 µA in suspend-to-idle, at a 5 V supply; idle (not suspended) about 0.15 mA and 0.25 mA | [V] LM20B product page, search summary of the LM20 spec; [V] H20 power-management optimisation guide |
| System OFF, per-domain retention currents | see above | **not found** | [U] |
| Wake latency | not looked up (µs class) | suspend-to-RAM exit 33 µs; suspend-to-idle 7 µs; HFXO start about 800 µs | [V] H20 guide |
| Thread SED, measured by Nordic (3.0 V, 0 dBm, 1 s poll) | sleep 2.16 µA, 15.0 µC per data poll, 1030 µC/min (17 µA average at a 1 s poll) | **not in Nordic's table** (nRF5340, nRF54L15, nRF54LM20A, nRF54LC10A only) | [V] Nordic OpenThread power consumption page |
| Thread SSED (CSL 1 s) | sleep 2.15 µA, 12.4 µC per CSL receive, 918 µC/min (15 µA average) | not published | [V] same page |
| A vs B | same memory, CPU, radio, sleep range, packages, pin-compatible; the B adds the Axon NPU (128 MHz, "up to 15x faster" inference); no NPU current published | | [V] LM20B product page |

Derived [D]: nRF54LM20 at a 9 s poll = 2.16 + 15.0/9 = **3.8 µA** to stay reachable. With CSL at a 1 s period (sub-second push) it is 15 µA. nRF54H20: assumed 30 µA floor (two cores' sub-10 µA targets at 5 V, scaled to a 3.7 V cell, with 1 MB retained) + 25 µC per poll = **33 µA** [U]; treat as 20-60 µA until measured.

**How nRF54H20 + IT8951 differs from nRF54LM20 + IT8951.**

- RAM: the H20's roughly 760 KB of application RAM holds a 1-bit screen copy (329 KB) with room for compositing; the 4-bit screen (1.31 MB) fits neither chip. On the LM20's 512 KB a 329 KB copy leaves about 180 KB for Thread, Bluetooth and the application, which is marginal; it would more likely hold only the regions it redraws locally (clock, pressed states) or a compressed copy.
- Core: 320 MHz against 128 MHz makes decompression and compositing 2-3x faster, but the IT8951 does the waveform work in both designs, so this saves milliseconds, not energy that matters (host active time is under 1 % of an update's cost).
- Sleep floor: higher on the H20 (tens of µA against 4 µA). That is +0.03 mA: about 3 % of the S2 total, invisible next to the IT8951 or touch lines.
- Risk: the H20's datasheet currents could not be read, its package is WLCSP only, and its software is younger. Nothing in the budget rewards choosing it over the LM20 for this design; its case would be compute or RAM, not power.
- nRF54LM20B: same budget as the A. Its NPU enables the always-on wake word from `hardware.md`: add about 0.02 mA (microphone activity detection in a quiet room) to 0.2-0.3 mA (4-6 h of sound a day) [hardware.md estimate, U]. On the hybrid IT8951 design in S3 that turns 0.69 mA (5.9 months) into about 0.9-1.0 mA (4.2-4.6 months).

---

## 3. Assumptions and arithmetic

Battery: 3000 mAh at 3.7 V nominal, all of it usable; no self-discharge (2 %/month would be 82 µA equivalent, which matters for the rows under 0.5 mA and is not in the tables). A 90 % efficient buck from 3.7 V to 3.3 V makes battery current 0.99x the 3.3 V current, so datasheet currents are used 1:1 [D]. Conversions: 1 mA·s = 0.278 µAh; 1 J at the battery = 75.1 µAh.

| Quantity | Value used | Basis |
|---|---|---|
| Panel power while updating, at the battery | 0.507 W | 380 mW typ at the rails [V, Good Display] / 0.75 PMIC efficiency [U] |
| DU time with rails | 0.32 s | 0.26 s drive (220-294 ms [V/D earlier]) + 0.06 s rail ramp and discharge [D] |
| GC16 time with rails | 0.56 s | 0.50 s (450-541 ms) + 0.06 s |
| **Panel energy per DU** | **12.2 µAh** | 0.507 W x 0.32 s = 0.162 J |
| Panel energy per GC16-length regional update | 21.3 µAh | 0.507 W x 0.56 s |
| Panel energy per full-screen art change | 42.6 µAh (114 µAh under EPDiy's slower frames) | 2x typical power, 0.56 s (1.5 s) [U] |
| Board overhead, always on | 10 µA | regulators, protection IC, RTC, EPD PMIC off or asleep (TPS65185 sleep 3.5 µA [V earlier]) [U] |
| PIR | 2 µA | EKMB 2 µA type [U/V] |
| Touch controller | off (supply switched) except 3 h/day in Green mode at 3.3 mA = 9.9 mAh/day; +4.7 mA for 1 s per touch (1.3 µAh) | GT911 [V]; presence hours given |
| ESP32-C6, reachable (Thread, 9 s poll) | 89 µA | 50 µA light sleep + 350 µC / 9 s [D] |
| ESP32-C5, reachable | 143 µA; 243 µA if its PSRAM holds the screen | 100 µA + 390 µC / 9 s; PSRAM +100 µA [U] |
| nRF54LM20, reachable | 3.8 µA | Nordic table [V], 9 s poll [D] |
| nRF54H20, reachable | 33 µA | [U] |
| S3 light sleep, PSRAM kept | 600 µA | section 2.2 |
| P4 light sleep, PSRAM kept | 350 µA | section 2.3 |
| S3 / P4 deep sleep | 7 / 12 µA | [V] |
| STM32U5G9 Stop 3, 3 MB kept | 8.25 µA | [V earlier report] |
| IT8951 Sleep, memory kept / power-gated | 500 µA / 0.5 µA | [U] |
| S3 driving an update | 120 mA for 0.37 s = 12.3 µAh; from deep sleep add 0.15 s at 50 mA: 14.4 µAh | [D/U] |
| P4 driving an update | 140 mA for 0.37 s = 14.4 µAh; from deep sleep add 0.2 s at 60 mA: 17.7 µAh | [D/U] |
| IT8951, warm | 54 mA for 0.34 s = 5.1 µAh | [U] |
| IT8951, power-gated | 0.3 s at 40 mA + 0.58 s at 54 mA = 12.0 µAh, with the panel at 21.3 µAh | [U] |
| STM32U5G9 driving an update | 8 mA for 0.37 s = 0.8 µAh | 3 mA core [V earlier] + bus and peripheral I/O [D] |
| ESP brain awake per update (variation B) | 0.15 s at 25 mA = 1.0 µAh | [D] |
| Radio per data update (compressed region, about 1 KB) | ESP 2.7 µAh (5.4 µAh where the add-on must resend old pixels: S3 or P4 + C6 in variation B); nRF 0.1 µAh | about 60 ms radio at 80 mA + 0.2 s CPU at 25 mA [D] |
| Radio per touch (tap out, result in) | ESP 3.2 µAh; nRF 0.12 µAh | [D] |
| Radio for the art image (about 600 KB over Bluetooth LE or a Wi-Fi wake) | ESP 100 µAh; nRF 7 µAh | `hardware.md` estimates [U] |
| Clock redraw | drawn locally from cached digit bitmaps: no radio | design assumption |
| A touch | 2 DU updates (pressed state, then the add-on's result) + radio + touch-controller active | design assumption |

Scenario counts per day:

| | Clock DU | Data DU drawn | Data received by radio | Approach redraws | Touches (x2 DU) | Art (GC16) | Total DU |
|---|---|---|---|---|---|---|---|
| S1 | 1440 | 100 | 100 | 0 | 30 | 1 | 1600 |
| S2 | 288 | 100 | 100 | 0 | 30 | 1 | 448 |
| S3 | 180 (every minute for 3 h) | 13 (the 3/24 that arrive while near) | 100 | 10 | 30 | 1 | 263 |

Hybrid rows: the driver keeps its memory (S3 light sleep, or IT8951 Sleep) only for the 3 h/day someone is near and is in deep sleep or power-gated otherwise; updates while away use the cold path. In S3 every redraw is a warm one except the 10 approach redraws.

Daily average = sleep floor x 24 h + touch controller + updates x (panel + driver + host) + radio + art, divided by 24. Life = 3000 mAh / average.

---

## 4. Budgets

### 4.1 Per design: sleep floor and cost per event (µAh at the battery)

| Design | Sleep floor µA | Panel | Driver | Host | Radio per data update | Per update | Per touch response | Art change | Touch latency ms (first frame / done) |
|---|---|---|---|---|---|---|---|---|---|
| A: S3 + C6 | 701 | 12.2 | 12.3 | 0 | 2.7 | 24.5 | 53.5 | 281 | 20-35 / 300-350 |
| A: S3 + C5 | 755 | 12.2 | 12.3 | 0 | 2.7 | 24.5 | 53.5 | 281 | 20-35 / 300-350 |
| A: P4 + C6 | 451 | 12.2 | 14.4 | 0 | 2.7 | 26.6 | 57.6 | 174 | 20-35 / 300-350 |
| A: P4 + C5 | 505 | 12.2 | 14.4 | 0 | 2.7 | 26.6 | 57.6 | 174 | 20-35 / 300-350 |
| B: S3 + C6 | 108 | 12.2 | 14.4 | 1.0 | 5.4 | 27.6 | 59.8 | 281 | 60-450 / 350-750 |
| B: S3 + C5 | 262 | 12.2 | 14.4 | 1.0 | 2.7 | 27.6 | 59.8 | 281 | 60-450 / 350-750 |
| B: P4 + C6 | 113 | 12.2 | 17.7 | 1.0 | 5.4 | 30.9 | 66.4 | 174 | 100-450 / 400-750 |
| B: P4 + C5 | 267 | 12.2 | 17.7 | 1.0 | 2.7 | 30.9 | 66.4 | 174 | 100-450 / 400-750 |
| B: IT8951 gated + C6 | 101 | 21.3 | 12.0 | 1.0 | 2.7 | 34.4 | 73.3 | 162 | 200-400 / 750-1000 |
| B: IT8951 gated + C5 | 156 | 21.3 | 12.0 | 1.0 | 2.7 | 34.4 | 73.3 | 162 | 200-400 / 750-1000 |
| Hybrid: S3 + C6 | 182 | 12.2 | 12.3 | 0 | 5.4 | 24.5 near | 53.5 | 281 | 20-35 / 300-350 near |
| Hybrid: S3 + C5 | 336 | 12.2 | 12.3 | 0 | 2.7 | 24.5 near | 53.5 | 281 | 20-35 / 300-350 near |
| nRF54LM20 + STM32U5G9 | 24 | 12.2 | 0.8 | 0.04 | 0.10 | 13.0 | 27.5 | 61 | 20-35 / 300-350 |
| nRF54LM20A/B + IT8951 asleep | 516 | 12.2 | 5.1 | 0.04 | 0.10 | 17.3 | 36.1 | 69 | 35-50 / 300-370 |
| nRF54LM20A/B + IT8951 gated | 16 | 21.3 | 12.0 | 0.08 | 0.10 | 33.4 | 68.3 | 69 | 200-400 / 750-1000 |
| Hybrid: nRF54LM20A/B + IT8951 | 79 | 12.2 | 5.1 | 0.04 | 0.10 | 17.3 near | 36.1 | 69 | 35-50 / 300-370 near |
| nRF54H20 + IT8951 asleep | 545 | 12.2 | 5.1 | 0.08 | 0.10 | 17.4 | 36.1 | 69 | 35-50 / 300-370 |
| nRF54H20 + IT8951 gated | 45 | 21.3 | 12.0 | 0.17 | 0.10 | 33.5 | 68.4 | 69 | 200-400 / 750-1000 |
| Hybrid: nRF54H20 + IT8951 | 108 | 12.2 | 5.1 | 0.08 | 0.10 | 17.4 near | 36.1 | 69 | 35-50 / 300-370 near |
| reMarkable 2 today | 119,000 (never sleeps) | | | | | in the floor | in the floor | in the floor | tens of ms |
| reMarkable 2 with suspend | under 500 [V measured bound] | | | | | clock wake 50-100; data fetch about 500 | about 500 (power button, 11.4 s) | about 500 | 11.4 s to data; touch cannot wake |

Sleep floor includes the 10 µA board overhead and 2 µA PIR, and excludes the touch controller. Latencies for variation B assume a 40-400 ms S3/P4 boot [U]; all assume the pressed-state pixels are already on the device.

### 4.2 Daily average and battery life

The headline table in section 1. rM2 arithmetic [D from measured figures]: suspended under 0.5 mA = 12 mAh/day; clock-only wake 0.075 mAh (1440/day = 108 mAh; 288/day = 22 mAh); a data fetch every 15 minutes at 0.5 mAh = 48 mAh/day (it cannot be pushed to while suspended); 30 button wakes for interaction = 15 mAh/day. S1 = 183 mAh/day; S2 = 97 mAh/day. On its measured 2715 mAh full charge, today's 119 mA is 23 h.

### 4.3 Where the charge goes (mAh/day)

| Design | Scenario | Sleep floor | Touch IC (3 h Green) | Panel | Driver + host active | Radio | Art + touch-active | Total mAh/day | mA |
|---|---|---|---|---|---|---|---|---|---|
| A: S3 + C6 | S1 | 16.82 | 9.90 | 19.48 | 19.73 | 0.37 | 0.32 | 66.6 | 2.78 |
| A: S3 + C6 | S2 | 16.82 | 9.90 | 5.45 | 5.53 | 0.37 | 0.32 | 38.4 | 1.60 |
| A: S3 + C6 | S3 | 16.82 | 9.90 | 3.20 | 3.24 | 0.37 | 0.32 | 33.9 | 1.41 |
| A: S3 + C5 | S1 | 18.13 | 9.90 | 19.48 | 19.73 | 0.37 | 0.32 | 67.9 | 2.83 |
| A: S3 + C5 | S2 | 18.13 | 9.90 | 5.45 | 5.53 | 0.37 | 0.32 | 39.7 | 1.65 |
| A: S3 + C5 | S3 | 18.13 | 9.90 | 3.20 | 3.24 | 0.37 | 0.32 | 35.2 | 1.46 |
| A: P4 + C6 | S1 | 10.82 | 9.90 | 19.48 | 23.02 | 0.37 | 0.21 | 63.8 | 2.66 |
| A: P4 + C6 | S2 | 10.82 | 9.90 | 5.45 | 6.45 | 0.37 | 0.21 | 33.2 | 1.38 |
| A: P4 + C6 | S3 | 10.82 | 9.90 | 3.20 | 3.78 | 0.37 | 0.21 | 28.3 | 1.18 |
| A: P4 + C5 | S1 | 12.13 | 9.90 | 19.48 | 23.02 | 0.37 | 0.21 | 65.1 | 2.71 |
| A: P4 + C5 | S2 | 12.13 | 9.90 | 5.45 | 6.45 | 0.37 | 0.21 | 34.5 | 1.44 |
| A: P4 + C5 | S3 | 12.13 | 9.90 | 3.20 | 3.78 | 0.37 | 0.21 | 29.6 | 1.23 |
| B: S3 + C6 | S1 | 2.59 | 9.90 | 19.48 | 24.73 | 0.64 | 0.32 | 57.7 | 2.40 |
| B: S3 + C6 | S2 | 2.59 | 9.90 | 5.45 | 6.93 | 0.64 | 0.32 | 25.8 | 1.08 |
| B: S3 + C6 | S3 | 2.59 | 9.90 | 3.20 | 4.07 | 0.64 | 0.32 | 20.7 | 0.86 |
| B: S3 + C5 | S1 | 6.30 | 9.90 | 19.48 | 24.73 | 0.37 | 0.32 | 61.1 | 2.55 |
| B: S3 + C5 | S2 | 6.30 | 9.90 | 5.45 | 6.93 | 0.37 | 0.32 | 29.3 | 1.22 |
| B: S3 + C5 | S3 | 6.30 | 9.90 | 3.20 | 4.07 | 0.37 | 0.32 | 24.1 | 1.01 |
| B: P4 + C6 | S1 | 2.71 | 9.90 | 19.48 | 30.02 | 0.64 | 0.21 | 63.0 | 2.62 |
| B: P4 + C6 | S2 | 2.71 | 9.90 | 5.45 | 8.41 | 0.64 | 0.21 | 27.3 | 1.14 |
| B: P4 + C6 | S3 | 2.71 | 9.90 | 3.20 | 4.93 | 0.64 | 0.21 | 21.6 | 0.90 |
| B: P4 + C5 | S1 | 6.42 | 9.90 | 19.48 | 30.02 | 0.37 | 0.21 | 66.4 | 2.77 |
| B: P4 + C5 | S2 | 6.42 | 9.90 | 5.45 | 8.41 | 0.37 | 0.21 | 30.8 | 1.28 |
| B: P4 + C5 | S3 | 6.42 | 9.90 | 3.20 | 4.93 | 0.37 | 0.21 | 25.0 | 1.04 |
| B: IT8951 gated + C6 | S1 | 2.43 | 9.90 | 34.08 | 20.92 | 0.37 | 0.20 | 67.9 | 2.83 |
| B: IT8951 gated + C6 | S2 | 2.43 | 9.90 | 9.54 | 5.86 | 0.37 | 0.20 | 28.3 | 1.18 |
| B: IT8951 gated + C6 | S3 | 2.43 | 9.90 | 5.60 | 3.44 | 0.37 | 0.20 | 21.9 | 0.91 |
| B: IT8951 gated + C5 | S1 | 3.74 | 9.90 | 34.08 | 20.92 | 0.37 | 0.20 | 69.2 | 2.88 |
| B: IT8951 gated + C5 | S2 | 3.74 | 9.90 | 9.54 | 5.86 | 0.37 | 0.20 | 29.6 | 1.23 |
| B: IT8951 gated + C5 | S3 | 3.74 | 9.90 | 5.60 | 3.44 | 0.37 | 0.20 | 23.2 | 0.97 |
| nRF54LM20 + STM32U5G9 | S1 | 0.58 | 9.90 | 19.48 | 1.38 | 0.01 | 0.10 | 31.4 | 1.31 |
| nRF54LM20 + STM32U5G9 | S2 | 0.58 | 9.90 | 5.45 | 0.39 | 0.01 | 0.10 | 16.4 | 0.68 |
| nRF54LM20 + STM32U5G9 | S3 | 0.58 | 9.90 | 3.20 | 0.23 | 0.01 | 0.10 | 14.0 | 0.58 |
| nRF54LM20A/B + IT8951 asleep (RAM kept) | S1 | 12.38 | 9.90 | 19.48 | 8.23 | 0.01 | 0.11 | 50.1 | 2.09 |
| nRF54LM20A/B + IT8951 asleep (RAM kept) | S2 | 12.38 | 9.90 | 5.45 | 2.30 | 0.01 | 0.11 | 30.2 | 1.26 |
| nRF54LM20A/B + IT8951 asleep (RAM kept) | S3 | 12.38 | 9.90 | 3.20 | 1.35 | 0.01 | 0.11 | 27.0 | 1.12 |
| nRF54LM20A/B + IT8951 gated | S1 | 0.39 | 9.90 | 34.08 | 19.39 | 0.01 | 0.11 | 63.9 | 2.66 |
| nRF54LM20A/B + IT8951 gated | S2 | 0.39 | 9.90 | 9.54 | 5.43 | 0.01 | 0.11 | 25.4 | 1.06 |
| nRF54LM20A/B + IT8951 gated | S3 | 0.39 | 9.90 | 5.60 | 3.19 | 0.01 | 0.11 | 19.2 | 0.80 |
| nRF54H20 + IT8951 asleep (RAM kept) | S1 | 13.07 | 9.90 | 19.48 | 8.29 | 0.01 | 0.11 | 50.9 | 2.12 |
| nRF54H20 + IT8951 asleep (RAM kept) | S2 | 13.07 | 9.90 | 5.45 | 2.32 | 0.01 | 0.11 | 30.9 | 1.29 |
| nRF54H20 + IT8951 asleep (RAM kept) | S3 | 13.07 | 9.90 | 3.20 | 1.36 | 0.01 | 0.11 | 27.7 | 1.15 |
| nRF54H20 + IT8951 gated | S1 | 1.09 | 9.90 | 34.08 | 19.52 | 0.01 | 0.11 | 64.7 | 2.70 |
| nRF54H20 + IT8951 gated | S2 | 1.09 | 9.90 | 9.54 | 5.47 | 0.01 | 0.11 | 26.1 | 1.09 |
| nRF54H20 + IT8951 gated | S3 | 1.09 | 9.90 | 5.60 | 3.21 | 0.01 | 0.11 | 19.9 | 0.83 |
| Hybrid: S3 + C6 (A near, B away) | S1 | 4.37 | 9.90 | 19.48 | 23.94 | 0.64 | 0.32 | 58.6 | 2.44 |
| Hybrid: S3 + C6 (A near, B away) | S2 | 4.37 | 9.90 | 5.45 | 6.59 | 0.64 | 0.32 | 27.3 | 1.14 |
| Hybrid: S3 + C6 (A near, B away) | S3 | 4.37 | 9.90 | 3.20 | 3.27 | 0.64 | 0.32 | 21.7 | 0.90 |
| Hybrid: S3 + C5 (A near, B away) | S1 | 8.08 | 9.90 | 19.48 | 23.94 | 0.37 | 0.32 | 62.1 | 2.59 |
| Hybrid: S3 + C5 (A near, B away) | S2 | 8.08 | 9.90 | 5.45 | 6.59 | 0.37 | 0.32 | 30.7 | 1.28 |
| Hybrid: S3 + C5 (A near, B away) | S3 | 8.08 | 9.90 | 3.20 | 3.27 | 0.37 | 0.32 | 25.1 | 1.05 |
| Hybrid: nRF54LM20A/B + IT8951 (asleep near, gated away) | S1 | 1.89 | 9.90 | 31.78 | 17.63 | 0.01 | 0.11 | 61.3 | 2.55 |
| Hybrid: nRF54LM20A/B + IT8951 (asleep near, gated away) | S2 | 1.89 | 9.90 | 8.55 | 4.67 | 0.01 | 0.11 | 25.1 | 1.05 |
| Hybrid: nRF54LM20A/B + IT8951 (asleep near, gated away) | S3 | 1.89 | 9.90 | 3.29 | 1.42 | 0.01 | 0.11 | 16.6 | 0.69 |
| Hybrid: nRF54H20 + IT8951 (asleep near, gated away) | S1 | 2.59 | 9.90 | 31.78 | 17.75 | 0.01 | 0.11 | 62.1 | 2.59 |
| Hybrid: nRF54H20 + IT8951 (asleep near, gated away) | S2 | 2.59 | 9.90 | 8.55 | 4.70 | 0.01 | 0.11 | 25.9 | 1.08 |
| Hybrid: nRF54H20 + IT8951 (asleep near, gated away) | S3 | 2.59 | 9.90 | 3.29 | 1.43 | 0.01 | 0.11 | 17.3 | 0.72 |

### 4.4 The same budgets without the touch controller's 3 h/day scan

Shows how the designs separate once touch is solved (a controller with a µA-class look-for-touch mode, or touch armed only for seconds after motion).

| Design | S1 | S2 | S3 |
|---|---|---|---|
| A: S3 + C6 | 2.36 mA, 53 d | 1.19 mA, 3.5 mo | 1.00 mA, 4.1 mo |
| A: P4 + C6 | 2.25 mA, 56 d | 0.97 mA, 4.2 mo | 0.77 mA, 5.4 mo |
| B: S3 + C6 | 1.99 mA, 63 d | 0.66 mA, 6.2 mo | 0.45 mA, 9.1 mo |
| B: S3 + C5 | 2.13 mA, 59 d | 0.81 mA, 5.1 mo | 0.59 mA, 6.9 mo |
| B: P4 + C6 | 2.21 mA, 57 d | 0.73 mA, 5.7 mo | 0.49 mA, 8.4 mo |
| B: IT8951 gated + C6 | 2.42 mA, 52 d | 0.77 mA, 5.4 mo | 0.50 mA, 8.2 mo |
| Hybrid: S3 + C6 | 2.03 mA, 62 d | 0.72 mA, 5.7 mo | 0.49 mA, 8.4 mo |
| nRF54LM20 + STM32U5G9 | 0.90 mA, 4.6 mo | 0.27 mA, 15 mo | 0.17 mA, 24 mo |
| nRF54LM20A/B + IT8951 asleep | 1.68 mA, 75 d | 0.84 mA, 4.9 mo | 0.71 mA, 5.8 mo |
| nRF54LM20A/B + IT8951 gated | 2.25 mA, 56 d | 0.65 mA, 6.4 mo | 0.39 mA, 10.6 mo |
| Hybrid: nRF54LM20A/B + IT8951 | 2.14 mA, 58 d | 0.63 mA, 6.5 mo | 0.28 mA, 14.7 mo |
| nRF54H20 + IT8951 gated | 2.28 mA, 55 d | 0.68 mA, 6.1 mo | 0.42 mA, 9.8 mo |
| Hybrid: nRF54H20 + IT8951 | 2.18 mA, 57 d | 0.67 mA, 6.2 mo | 0.31 mA, 13.3 mo |

(C5 variants: add 0.05 mA to the matching C6 row, or 0.15 mA where the C5's PSRAM holds the screen. Lives beyond about a year ignore self-discharge and are optimistic.)

### 4.5 Sensitivity (mA for S1 / S2 / S3; touch controller included)

| Change | mA | Life |
|---|---|---|
| A: S3 + C6, base (S3 light sleep 600 µA) | 2.78 / 1.60 / 1.41 | 45 d / 78 d / 89 d |
| S3 light sleep 380 µA (datasheet sum) | 2.56 / 1.38 / 1.19 | 49 d / 3.0 mo / 3.5 mo |
| S3 light sleep 1300 µA (Nano ESP32 report) | 3.48 / 2.30 / 2.11 | 36 d / 54 d / 59 d |
| A: P4 + C6, P4 light sleep 175 µA | 2.48 / 1.21 / 1.00 | 50 d / 3.4 mo / 4.1 mo |
| A: P4 + C6, P4 light sleep 1000 µA | 3.31 / 2.03 / 1.83 | 38 d / 61 d / 68 d |
| B: S3 + C6, base | 2.40 / 1.08 / 0.86 | 52 d / 3.8 mo / 4.8 mo |
| B: S3 + C6, C6 at 260 µA (the 220 µA board measurement + polls) | 2.57 / 1.25 / 1.03 | 49 d / 3.3 mo / 4.0 mo |
| B: S3 + C6, S3 boot 0.4 s instead of 0.15 s | 2.63 / 1.14 / 0.90 | 47 d / 3.6 mo / 4.6 mo |
| LM20 + IT8951 asleep, base (500 µA) | 2.09 / 1.26 / 1.12 | 60 d / 3.3 mo / 3.7 mo |
| IT8951 Sleep at 200 µA | 1.79 / 0.96 / 0.82 | 70 d / 4.3 mo / 5.0 mo |
| IT8951 Sleep at 3000 µA | 4.59 / 3.76 / 3.62 | 27 d / 33 d / 35 d |
| LM20 + IT8951 gated, base (boot 0.3 s, GC16-length drive) | 2.66 / 1.06 / 0.80 | 47 d / 3.9 mo / 5.1 mo |
| Gated, prior state can be seeded so DU works | 1.81 / 0.82 / 0.66 | 69 d / 5.0 mo / 6.2 mo |
| Gated, boot 1.0 s | 3.18 / 1.20 / 0.89 | 39 d / 3.4 mo / 4.6 mo |
| Gated, plus a full 4-bit screen reload every update | 3.22 / 1.21 / 0.89 | 39 d / 3.4 mo / 4.6 mo |
| Panel energy x0.33 (a small-region DU really costs about 4 µAh): B S3 + C6 | 1.86 / 0.92 / 0.77 | 67 d / 4.5 mo / 5.3 mo |
| Panel energy x0.33: nRF54LM20 + STM32U5G9 (base 1.31 / 0.68 / 0.58) | 0.77 / 0.53 / 0.49 | 5.4 mo / 7.7 mo / 8.3 mo |
| Panel energy x2 (Waveshare's 1.2 W class): B S3 + C6 | 3.21 / 1.30 / 1.00 | 39 d / 3.2 mo / 4.1 mo |
| Panel energy x2: nRF54LM20 + STM32U5G9 | 2.12 / 0.91 / 0.72 | 59 d / 4.5 mo / 5.7 mo |
| Panel energy x2: LM20 + IT8951 gated | 4.08 / 1.46 / 1.03 | 31 d / 86 d / 4.0 mo |
| Touch controller in Doze (0.78 mA) while near: B S3 + C6 | 2.09 / 0.76 / 0.55 | 60 d / 5.4 mo / 7.5 mo |
| Touch controller in Doze while near: nRF54LM20 + STM32U5G9 | 1.00 / 0.37 / 0.27 | 4.1 mo / 11 mo / 15 mo |
| Touch controller left in its own Sleep (95 µA) instead of switched off: nRF54LM20 + STM32U5G9 | 1.39 / 0.77 / 0.67 | 90 d / 5.4 mo / 6.2 mo |

---

## 5. Reading the results

**Which numbers dominate.**

- S1: updates. Panel 19.5 mAh/day (34 mAh/day where a gated IT8951 needs GC16-length drives) plus the driver's active share (20-30 mAh/day for an S3 or P4, 8 mAh/day for a warm IT8951, 1.4 mAh/day for the STM32). Sleep floors are secondary. A warm IT8951 is the best of the off-the-shelf drivers here because it is cheap per update.
- S2: three roughly equal terms in the ESP and IT8951 designs: updates (10-15 mAh/day), the touch controller (9.9), and whichever part keeps its memory (S3 light sleep 14 mAh/day, IT8951 Sleep 12, P4 8).
- S3: the touch controller (9.9 mAh/day) is the largest line everywhere except variation A and the always-asleep IT8951 designs, where the retained driver is larger.
- Never dominant: radio traffic (under 0.7 mAh/day), the art change (under 0.3 mAh/day), touch responses themselves (30 a day is under 2.5 mAh/day even at the most expensive design), the host MCU's active time.

**Ranking logic.**

- Variation A costs 0.4-0.55 mA more than variation B with an S3 driver, and 0.04-0.3 mA more with a P4, for instant touch. The hybrid (keep the driver's memory only while the PIR says someone is near) gets variation A's latency when it matters at variation B's cost: +0.04-0.06 mA over B.
- S3 against P4: the P4 is better asleep with memory kept (if the datasheet holds up on a board) and worse per update and when cold-started. With no EPDiy port, the P4 is also the larger software job. Power does not argue for it.
- C6 against C5: the C6 is 0.05 mA cheaper as a keep-alive chip and 0.15 mA cheaper than a C5 that keeps the screen in PSRAM. The C5's benefits are 5 GHz and RAM, not power.
- Thread against Wi-Fi on the C6: about 90 µA (estimated) against 172 µA at DTIM10 or 368 µA at DTIM3 (Espressif, shielded box; a busy LAN costs more). Either is small beside the screen and touch lines. Push latency on Wi-Fi is up to the DTIM interval (about 1 s at DTIM10) against up to 9 s on a 9 s Thread poll.
- IT8951 asleep against gated: depends entirely on its unpublished Sleep current. At 0.5 mA, keeping it asleep wins in S1 (many updates, each cheaper and shorter), loses in S2 and S3. Break-even is about 1.1 mA of Sleep current in S1, 0.30 mA in S2 and 0.18 mA in S3 [D]. The hybrid is at or near the best in all three.
- nRF54H20 against nRF54LM20 (both with IT8951): within 0.04 mA of each other. Choose on RAM, toolchain and package, not power.

---

## 6. Unknowns, in order of how far they move the answer

| # | Unknown | Range considered | Effect |
|---|---|---|---|
| 1 | IT8951 Sleep-mode current with SDRAM in self-refresh (board level, regulators included) | 0.2-3 mA; nothing published | decides asleep vs gated vs hybrid; 0.3-2.5 mA swing in the "asleep" rows |
| 2 | Whether a cold IT8951 can be told what is on the glass without driving it (so DU works after power-gating) | yes / no | 0.14-0.85 mA in the gated rows; also decides whether gated updates flash |
| 3 | Panel energy for a small-region DU (the 380 mW "typical" is a full-screen test pattern; the sibling ES103TC1 lists 126 mW typ; Waveshare implies about 1 W) | 4-25 µAh per update | 0.5-0.8 mA in S1, 0.15-0.25 mA in S2 |
| 4 | Touch controller scan current while near, and whether its supply can be switched | 0 to 9.9 mAh/day | up to 0.41 mA in every row |
| 5 | S3 light-sleep current with octal PSRAM and flash on the actual board | 0.38-1.3 mA (2.9 mA unoptimised) | 0.2-0.7 mA in variation A |
| 6 | IT8951 start-up time (rails on to HRDY) and current | 0.15-1 s | touch latency of the gated designs; 0.1-0.5 mA in S1 |
| 7 | S3 active current and duration per DU under EPDiy at this resolution; boot time from deep sleep with PSRAM | 70-130 mA; 40-400 ms | 0.2 mA in S1 |
| 8 | P4 light sleep with PSRAM retained, on a board | 0.2-1 mA | 0.2-0.6 mA in P4 variation A |
| 9 | C6 / C5 light-sleep floor with 802.15.4 running, and the charge per Thread poll | 50-270 µA (C6); C5 unknown above 143 µA | 0.05-0.2 mA |
| 10 | nRF54H20 sleep floor with RAM retained | 20-60 µA | 0.03 mA |
| 11 | PMIC efficiency and rail overhead time; battery self-discharge | 65-85 %; 1-3 %/month | 10-20 % of the panel line; 0.04-0.12 mA |

---

## 7. What to measure on the reTerminal E1003 (ESP32-S3 + IT8951 + GT911)

Use a source-measure tool with µA-to-A range and at least 10 kHz sampling (Nordic PPK2 or Joulescope) in series with the battery connector; log charge (µC), not just average current.

1. **IT8951 start-up time.** Scope or logic analyser on GPIO 21 / GPIO 11 (enables), GPIO 12 (reset) and GPIO 13 (HRDY). Record enable-high to HRDY-high, and reset-release to HRDY-high. Then time to the end of the init commands (SYS_RUN, VCOM, temperature). This replaces the 0.3 s assumption and the 100-300 ms driver folklore.
2. **IT8951 Sleep current.** With the S3 in deep sleep and the enables held high: board current after the SLEEP command (0x0003), after STANDBY (0x0002), and idle-active; subtract the enables-low baseline. Confirm an update after Sleep needs only SYS_RUN + 10 ms and that the image buffer survived.
3. **Energy per update, IT8951 included.** Charge for: a clock-sized DU region, a full-screen DU, a full-screen GC16, each from (a) Sleep and (b) power-gated. Separately capture the panel-side share if the EPD supply (GPIO 11 rail) can be probed. This settles unknowns 3 and 6 for IT8951 designs, and unknown 3 for all designs.
4. **Cold-start DU behaviour.** After a power-gate cycle, with a known image on the glass, send a DU update of a region without an INIT or GC16 first. Check for leftover pixels. Try: loading the old image then displaying it in DU before the new one; any documented or vendor "load to previous buffer" path. Decides unknown 2.
5. **Baseline deep sleep** of the whole board (Seeed quotes about 14 µA for the E series): confirms what "gated" really costs, including the GT911, SHT4x, RTC and regulator.
6. **S3 light sleep with the 8 MB octal PSRAM kept**, GPIO wake armed: with and without `CONFIG_PM_POWER_DOWN_CPU_IN_LIGHT_SLEEP`, flash deep-power-down, and the PSRAM leakage workaround. This is variation A's floor (unknown 5).
7. **S3 start-up from deep sleep** to the first SPI command (GPIO toggle in a wake stub, in `app_main`, and before the first transfer), with bootloader validation skipped and the PSRAM memory test off; and its charge.
8. **GT911 currents on this panel:** Normal, Green, Doze/Gesture and Sleep, and whether its supply is switchable on this board; time from reset to first valid touch. Unknown 4.
9. **PIR on J2 (GPIO 6):** standing current of the chosen sensor, and wake-to-ready time of the touch path.
10. **With a C6 dev board on J2:** its light-sleep floor as a Thread sleepy end device, and charge per data poll at a 3 s and 9 s poll period; the same with CSL enabled if it attaches as an SSED. Optionally Wi-Fi at DTIM3/DTIM10 on the home access point, and iTWT if the access point supports it.

Not measurable on the E1003: the S3 driving the panel directly (EPDiy needs a bare panel and a v7 board), anything about the P4, and the STM32U5G9 path.

---

## 8. Recommended next steps

1. Run measurements 1-5 on the E1003 first; they resolve the three largest unknowns for every IT8951 design and the panel line for all designs.
2. Decide the clock policy before the hardware: S1 against S2 is a bigger difference than any choice of chips.
3. Treat touch as its own power problem: plan a load switch on the touch controller's supply, measure Green and Doze, and look for a controller with a µA-class look-for-touch mode before committing to the GT9110H panel.
4. On the ESP path, build variation B first on S3 + C6 and add "keep memory while near" (the hybrid) if taps feel slow; do not pay for variation A's light sleep around the clock.
5. Re-run `tools/power_budget.py` with measured values; the model is small enough to keep beside `hardware.md`.

---

## 9. References

Espressif
- ESP32-C6 datasheet v1.6: https://www.espressif.com/sites/default/files/documentation/esp32-c6_datasheet_en.pdf
- ESP32-C5 datasheet v1.5: https://www.espressif.com/sites/default/files/documentation/esp32-c5_datasheet_en.pdf
- ESP32-S3 datasheet v2.2: https://www.espressif.com/sites/default/files/documentation/esp32-s3_datasheet_en.pdf
- ESP32-P4 datasheet v0.7: https://www.espressif.com/sites/default/files/documentation/esp32-p4_datasheet_en.pdf
- ESP32-H2 datasheet v1.3: https://www.espressif.com/sites/default/files/documentation/esp32-h2_datasheet_en.pdf
- Low power mode in Wi-Fi scenarios: C6 https://docs.espressif.com/projects/esp-idf/en/latest/esp32c6/api-guides/low-power-mode/low-power-mode-wifi.html ; C5 https://docs.espressif.com/projects/esp-idf/en/latest/esp32c5/api-guides/low-power-mode/low-power-mode-wifi.html ; S3 https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/low-power-mode/low-power-mode-wifi.html
- Low power mode, system: S3 https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/low-power-mode/low-power-mode-soc.html ; P4 https://docs.espressif.com/projects/esp-idf/en/latest/esp32p4/api-guides/low-power-mode/low-power-mode-soc.html
- Sleep modes: S3 https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-reference/system/sleep_modes.html ; P4 https://docs.espressif.com/projects/esp-idf/en/latest/esp32p4/api-reference/system/sleep_modes.html
- Deep-sleep wake stubs (S3): https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/deep-sleep-stub.html
- Speed and startup-time guide (S3): https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/performance/speed.html
- ESP Techpedia, low power parameter configuration: https://docs.espressif.com/projects/esp-techpedia/en/latest/esp-friends/advanced-development/performance/lowpower/lowpower-demo.html
- OpenThread sleepy device examples: https://github.com/espressif/esp-idf/tree/master/examples/openthread/ot_sleepy_device (light_sleep and deep_sleep READMEs, `sdkconfig.defaults`)
- OpenThread Kconfig (CSL): https://github.com/espressif/esp-idf/blob/master/components/openthread/Kconfig
- iTWT example: https://github.com/espressif/esp-idf/tree/master/examples/wifi/itwt
- Unanswered SED power question (bot-challenged, search summary only): https://esp32.com/viewtopic.php?p=148254 ; S3 light sleep thread: https://esp32.com/viewtopic.php?p=135260

Measurements by others
- Qoitech, ESP32-S3/C3/C6 sleep power: https://www.qoitech.com/blog/esp32-s3-c3-c6-sleep-power-consumption/
- Arduino forum, Nano ESP32 light sleep: https://forum.arduino.cc/t/light-sleep-current-of-stock-nano-esp32-board/1205192
- Hackaday.io, C6 light sleep on a Wi-Fi 6 router (search summary): https://hackaday.io/project/191398/log/223940
- EPDiy issue #430, ESP32-P4: https://github.com/vroland/epdiy/issues/430 ; EPDiy README: https://github.com/vroland/epdiy

IT8951 and the E1003
- ITE IT8951 datasheet V0.2.4.3 (Waveshare mirror): https://www.waveshare.com/w/upload/1/18/IT8951_D_V0.2.4.3_20170728.pdf
- Waveshare driver: https://github.com/waveshareteam/IT8951-ePaper/blob/master/Raspberry/lib/e-Paper/EPD_IT8951.c
- Waveshare 10.3" HAT (D): https://www.waveshare.com/10.3inch-e-paper-hat-d.htm
- ESPHome IT8951 component: https://esphome.io/components/display/it8951/ ; source https://github.com/esphome/esphome/tree/dev/esphome/components/it8951
- Zephyr IT8951 driver and binding: https://github.com/zephyrproject-rtos/zephyr/blob/main/drivers/display/display_it8951.c ; https://github.com/zephyrproject-rtos/zephyr/blob/main/dts/bindings/display/ite,it8951.yaml ; board: https://github.com/zephyrproject-rtos/zephyr/tree/main/boards/seeed/reterminal_e1003
- M5EPD driver: https://github.com/m5stack/M5EPD/blob/master/src/M5EPD_Driver.cpp ; M5Paper v1.1: https://docs.m5stack.com/en/core/m5paper_v1.1
- Seeed: https://wiki.seeedstudio.com/getting_started_with_reterminal_e1003/ ; https://wiki.seeedstudio.com/reterminal_e10xx_with_arduino_peripherals_2/ ; https://wiki.seeedstudio.com/reterminal_e10xx_with_esphome_advanced/

Touch and PIR
- GT911 datasheet: https://files.waveshare.com/wiki/common/GT911_Datasheet.pdf
- Parade product briefs (search summaries): https://www.paradetech.com/wp-content/uploads/2015/07/TMA568_PB_001-90891.pdf ; https://www.paradetech.com/wp-content/uploads/2015/07/TMA448_PB_001-90890.pdf ; https://www.paradetech.com/wp-content/uploads/2015/11/TT41XXX_TT42XXX_PB_65_88_r0.pdf
- Panasonic EKMB1301111K: https://industrial.panasonic.com/ww/products/pt/papirs/models/EKMB1301111K

Nordic
- OpenThread power consumption (SED/SSED tables): https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/protocols/thread/overview/power_consumption.html
- nRF54H20 power management optimisation: https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/app_dev/device_guides/nrf54h/ug_nrf54h20_pm_optimization.html ; architecture: https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/app_dev/device_guides/nrf54h/ug_nrf54h20_architecture_pm.html
- Product pages: https://www.nordicsemi.com/Products/nRF54H20 ; https://www.nordicsemi.com/Products/nRF54LM20B
- nRF54LM20A electrical specification (index only readable): https://docs.nordicsemi.com/r/bundle/ps_nrf54lm20a/page/elspec.html-unique_703450561

Reused from the project's own documents: panel power and refresh times (Good Display GDEP103TC2-FT11 spec), STM32U5G9 Stop 3 and run currents (DS14102), TPS65185 timings, rM2 measurements, radio transfer estimates.

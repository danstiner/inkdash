# Low-power MCU/SoC as a software TCON for the E Ink ED103TC2 (10.3", 1872 x 1404)

Research date: 2026-12-01. Evidence tags used throughout:

- **[V]** read in the cited source during this research (datasheet text, source code, app note).
- **[D]** derived by me from [V] figures (arithmetic or reasoning); check before relying on it.
- **[U]** unverified: from memory, from a search-result snippet only, or not found.

Documents that refused automated access (not worked around): the ED103TC2 spec on data-modul.com (HTTP 403), the ED113TC2 spec on the same host (403), Nordic's nRF54H20 datasheet PDFs (403), the Good Display GDEP103TC2 spec download (404 to a plain client), and the "Sharpie" blog page (404). Where those mattered, a sibling document or the vendor's public source code was used instead and is named.

---

## 1. Executive summary

**Short answer.** Yes, several µA-sleep microcontrollers can clock the ED103TC2's bus. No public project does it yet on any of them, so every "low-power MCU as TCON" option is new firmware. The best fit is a two-chip design: **nRF54LM20 (always on: Thread, touch interrupt, PIR) + STM32U5G9 (asleep in Stop 3 at 8.25 µA with all 3 MB of SRAM retained, woken only to compute and clock out an update)**.

**What the research changed about the problem statement.**

1. **The bus is not the hard part for any chip with a parallel RGB (DPI) display controller.** The reMarkable 2 drives this exact panel from a generic LCD controller at a 34.7-40 MHz pixel clock, with the EPD control signals carried as pixel data or sync signals. STM32U5G9's LTDC is specified to 100 MHz, i.MX RT500/RT700 LCDIF to 60/62.5 MHz, Apollo510 DPI-2 to 48 MHz.
2. **The hard part is the per-pixel waveform lookup, and only for full-screen 16-grey updates.** At 85 Hz that is 223 million lookups per second. No MCU-class core here does that in real time (the rM2 uses a dual 1 GHz Cortex-A7 with NEON; EPDiy drops this panel class to about 32 Hz on a dual-core 240 MHz ESP32-S3).
3. **For dashboard content the lookup problem mostly disappears.** Unchanged pixels are sent as "no drive", so compute scales with the changed area. For 1-bit DU updates the frame data is the same on every phase, so one precomputed frame is replayed.
4. **Touch latency is set by the EPD power rails, not by the MCU.** STM32U5 wakes from Stop 3 in 31-131 µs; a TPS65185 needs roughly 15-30 ms to sequence the rails. First frame can start about 20-35 ms after the touch, and a DU update completes about 250-330 ms after it, provided the new pixels are already on the device.

**Ranked recommendation (detail in section 9).**

| Rank | Design | Why | Main risk |
|---|---|---|---|
| 1 | nRF54LM20 + STM32U5G9 (LTDC) | 8.25 µA with 3 MB retained; 0.03-0.13 ms wake; LTDC 100 MHz; 3.3 V I/O; LQFP; best tooling | LTDC-as-TCON unproven; 16-grey full screen needs PSRAM precompute or a reduced frame rate |
| 2 | nRF54LM20 + Apollo510 (DPI-2) | Cortex-M55 with Helium for the lookup; 3.75 MB; 57 µW with all RAM retained | BGA only, DPI on BGA only, small community, unproven |
| 3 | nRF54LM20 + i.MX RT700 or RT595 (LCDIF) | Most RAM (5-7.5 MB), 275-325 MHz, about 0.1 ms wake | External flash and PMIC, BGA/WLCSP, 50-125 µA retained, unproven |
| 4 | nRF54LM20 + ESP32-S3 running EPDiy, power-gated | Only proven open-source path at this resolution; cheapest | Cold boot hurts touch latency; frame state lost when gated; about 0.25 W while active |
| 5 | nRF54LM20 + IT8951 board, power-gated | Proven hardware waveform engine | 0.1 W standby unless gated; boot time unknown |
| 6 | i.MX 8ULP (hardware EPDC) + nRF54 | Only part with a real EPDC and an always-on M33 domain; NXP-proven | Linux, LPDDR4, PMIC, 0.4-0.5 mm BGA; 0.77 mW suspended; 453 mW updating; $770 EVK |
| 7 | nRF54H20 alone | Thread/BLE on chip, 320 MHz cores | 1 MB RAM, no parallel peripheral, ports at most 14 pins wide; research project |
| - | RP2350, small FPGA | See sections 5.3 and 5.4 | No µA retained sleep (RP2350); build-your-own IT8951 (FPGA) |

**Single chip or nRF54 + one of these?** Two chips. No single chip has a radio, µA retained sleep, a parallel display output and enough RAM. Apollo510B has BLE but drops the DPI interface; nRF54H20 has the radio but not the bus or RAM; i.MX 8ULP has no radio at all.

---

## 2. The panel and what a TCON has to do

### 2.1 Bus width, pinout, timing

The ED103TC2's own datasheet could not be fetched (data-modul.com returned 403). The figures below come from the E Ink spec for the **ES103TC1**, the flexible sibling with the same resolution and connector, cross-checked against two independent sources for the ED103TC2 itself (reMarkable 2 code and Linux). Treat pin numbers as "very likely identical" until checked against the real ED103TC2 or GDEP103TC2 spec.

| Item | Value | Source |
|---|---|---|
| Connector | 40 positions, type 196033-40041 | [V] ES103TC1 spec 5.1 |
| Source data bus | **16-bit**, D0-D15 (pins 14-21, 23-30) | [V] ES103TC1 spec 5.1 |
| Source control | XCL (clock, pin 13), XSTL (start pulse, 31), XLE (latch, 32), XOE (output enable, 33) | [V] ES103TC1 spec |
| Gate control | MODE (6), CKV (clock, 7), SPV (start pulse, 8) | [V] ES103TC1 spec |
| Power pins | VGL 1, VGH 3, VDD 5/11, VCOM 10, VPOS 36, VNEG 38, Border 40 | [V] ES103TC1 spec |
| Source outputs / gate lines | 1872 source outputs ("OUT1~OUT1872"), so 1404 gate lines | [V] ES103TC1 spec 6.3 |
| XCL cycle time | min 16.67 ns (60 MHz), typ 50 ns (20 MHz) | [V] ES103TC1 spec 6.3 |
| Data setup / hold | 8 ns / 8 ns | [V] ES103TC1 spec 6.3 |
| CKV | max 200 kHz, high and low each at least 500 ns | [V] ES103TC1 spec 6.3 |
| Max refresh | 85 Hz | [V] ES103TC1 spec 6.4 |
| Rails | VDD 3.0-3.6 V; VPOS/VNEG +/-15 V; VGH +28 V; VGL -20 V; VCOM adjusted | [V] ES103TC1 spec 6.2 |
| Panel power (ES103TC1) | 126 mW typ, 6480 mW max, measured with an 85 Hz waveform; standby 0.3 mW max | [V] ES103TC1 spec 6.2 |
| Power-on sequencing minimums | about 2.3 ms in total (30 µs, 100 µs, 1000 µs, 100 µs, 100 µs, 1000 µs, 100 µs steps) | [V] ES103TC1 spec 7 |
| Refresh times (GDEP103TC2, 25 C) | GC 450 ms, GL 450 ms, DU 220 ms, A2 120 ms | [V] Good Display product page |

The name mapping used by other projects: SDCLK = XCL, SDLE = XLE, SDOE = XOE, SDCE = XSTL, GDCLK = CKV, GDSP = SPV, GDOE = MODE. The Glider README gives the LCD analogy directly: CKV and XLE behave like HSYNC, SPV like VSYNC, XCL like the pixel clock, XSTL like data enable [V].

Cross-checks for the ED103TC2 specifically:

- reMarkable 2 waveform file is named `320_R327_AFEC21_ED103TC2M1_VB3300-KCD_TC.wbf`, and the rM2 framebuffer is 260 words x 1408 lines at 32 bpp with a 28,800 ps pixel clock (34.7 MHz), 17 frame slots of 1,464,320 bytes [V] yobert/swtcon README; timower/rM2-stuff `libs/swtcon/swtcon.cpp` and `init.h`. 234 data words plus blanking fits in 260.
- Mainline Linux describes the rM2 panel (`eink,vb3300-kca`) as a 24-bit DPI panel with a 40 MHz pixel clock, 334 x 1405 active, RGB888 bus [V] `drivers/gpu/drm/panel/panel-simple.c`. Total 337 x 1408 clocks gives 84.3 Hz [D].
- EPDiy defines both 1872 x 1404 panels it knows (ED078KC1, ED103MC2) with `bus_width = 16` [V] `src/displays.c`.

### 2.2 Data volume (your numbers confirmed)

| Quantity | Value | Basis |
|---|---|---|
| Bits per line | 1872 x 2 = 3744 bits = 468 bytes = 234 words | [D] |
| Bytes per frame | 468 x 1404 = 657,072 | [D], matches your 657 KB |
| Bus rate at 85 Hz | 55.9 MB/s, 27.9 M words/s payload; 34.7-40 MHz clock with blanking | [D]; rM2 values [V] |
| Bus rate at 50 Hz | 32.9 MB/s | [D] |
| Frame period on the rM2 | 11,762 µs | [V] rM2-stuff `doc/swtcon_architecture.md` |
| Phases at 24 C (rM2 WBF) | DU 25, GC16 46, GC16Fast 46, GLF 10, "A2" slot 38 | [V] yobert/swtcon README |
| Duration at 85 Hz | DU about 294 ms, GC16 about 541 ms | [D] |
| Old + new image at 4 bpp | 2 x 1.314 MB = 2.63 MB | [D] |
| Full-screen lookups per second at 85 Hz | 2,628,288 x 85 = 223 million | [D]; Glider lists 243 MP/s with blanking [V] |
| Full GC16 stream if precomputed | 46 x 657 KB = 30.2 MB | [D] |

Drive encoding is 2 bits per pixel: 00 no drive, 01 and 10 the two polarities, 11 high-impedance [V] Glider README.

### 2.3 Three facts that shape the design

1. **Unchanged pixels cost nothing to compute.** The scan still clocks every line, but a pixel that is not changing is sent as 00. A fixed-raster display controller keeps scanning a buffer that is zero outside the changed rows. Compute scales with the changed area, not the screen [D].
2. **DU (1-bit) data does not change between phases** in the simple case: a pixel going white to black is driven the same way on every phase. One 657 KB frame is computed once and scanned N times [D]. Real DU tables may differ in a few phases; the swtcon code shows the general per-phase table lookup [V].
3. **The frame rate is a design choice, with a quality cost.** Drive impulse is voltage times time, so fewer, longer frames reach black and white fine but quantise greys more coarsely. EPDiy drives 1872 x 1404 panels with an 11 MHz clock on a 16-bit bus, which works out to about 22 µs per line and 31 ms per frame, roughly 32 Hz, using its own waveform tables [V] `displays.c`, `lcd_driver.c`; rate [D]. E Ink's vendor waveforms assume the panel's native rate (85 Hz here) [V] Glider README.

---

## 3. Checking the starting assumptions

| Your statement | Verdict |
|---|---|
| 2 bits per pixel, every pixel, every frame, 50-85 Hz, 10-60 frames, about 657 KB per frame, 30-55 MB/s | **Confirmed** (section 2.2). Bus is 16-bit. Signal names on this panel family are XCL/XLE/XOE/XSTL/CKV/SPV/MODE. |
| Controller needs old + new images (2.6 MB at 4 bpp) or a precomputed stream | **Confirmed**, with the refinement that a precomputed GC16 stream is 30 MB, so "precomputed" means computed on the device into PSRAM, not sent by the server. |
| nRF54LM20 can't do it; bus bandwidth is the blocker | **Mostly confirmed.** It has no parallel display peripheral and 512 KB RAM is less than one 657 KB frame [V/U: specs from Nordic overview and CNX Software]. Nuance: this is true for the nRF54L, but for chips with an LCD controller the bus is easy and the lookup compute is the blocker. A slow bit-banged 1-bit drive at EPDiy-class frame rates is not physically impossible on an nRF54L, but it is unproven and I do not recommend it [D/U]. |
| RRAM unsuitable as a framebuffer | Agreed on principle; I did not verify write-speed or endurance numbers [U]. |
| Server can precompute or send region deltas, but bytes must still reach the panel at bus rate | **Confirmed.** The useful server-side help is: send only changed regions, keep most content 1-bit so DU applies, and restrict grey transitions (section 8). |
| Known approaches: IT8951, EPDiy, rM2 SWTCON, Modos Caster/Glider, NXP EPDC | **Confirmed.** rM2 reads temperature from the SY7636A [V] swtcon README. Glider is a Spartan-6 LX16 with DDR3; Caster uses about 1704 FF, 2531 LUT6, 60 KB BRAM [V] Glider README. EPDiy lists ED078KC1 (1872 x 1404, 16 data lines) as tested on v7; **ED103TC2 is not in EPDiy's list** [V]. |

---

## 4. How an LCD controller becomes an EPD TCON

Two mappings work on any DPI-style controller:

- **Control signals as pixel bits (the rM2 method).** Use a 24-bit RGB output: 16 bits carry source data, the spare bits carry XLE, XOE, XSTL, CKV, SPV, MODE. The framebuffer then contains the entire signal waveform, including blanking. The rM2 does this with 32 bpp words, 260 x 1408 per frame [V].
- **Control signals from the sync generator.** Use a 16 bpp framebuffer (RGB565 gives 16 independent pins) so one frame is exactly the packed 657 KB, and derive XLE/CKV from HSYNC, SPV from VSYNC, XSTL from DE [D], following Glider's analogy [V]. EPDiy is a variant: ESP32-S3 LCD_CAM for data and clock, RMT for CKV [V] `lcd_driver.c`.

What I could not find: any published project that drives an EPD from STM32 LTDC, NXP LCDIF on an RT part, or Ambiq's display controller. The nearest STM32 prior art is zephray's NekoCal (STM32F2/F4 using FSMC plus GPIO, 6" 800 x 600) [V: gist and repo exist; details from search snippets U].

---

## 5. Candidates from the original list

### 5.1 STM32U5G9 (and U5A9)

| Item | Value | Source |
|---|---|---|
| Core | Cortex-M33, 160 MHz, 655 CoreMark, no SIMD | [V] DS14102 Rev 5 |
| SRAM | 3026 KB (2962 KB with SRAM3 ECC on) | [V] |
| Sleep, full retention | **Stop 3: 8.25 µA with 3 MB SRAM**; Stop 2: 15.5 µA; Stop 3 with 40 KB: 2.05 µA | [V] |
| Run current | 18.6 µA/MHz at 3.3 V, so about 3 mA / 10 mW at 160 MHz | [V]; product [D] |
| Wake from Stop 3 (SMPS, all SRAM retained) | 31.5 µs typ with fast start, 131.4 µs without (to flash at 24 MHz MSI); 25.4 µs to SRAM2 | [V] Table 75 |
| PLL lock | 25 µs typ, 50 µs max (integer mode) | [V] Table 87 |
| LTDC | 24-bit RGB, 2 layers, 256-entry CLUT, formats incl. RGB888, RGB565, L8 | [V] section 3.41 |
| LTDC pixel clock | max 100 MHz at 2.7-3.6 V (116 MHz at 20 pF), 66.5 MHz at 1.71 V | [V] Table 125 |
| LTDC data valid / hold | 2.5 ns max / 0.5 ns min at 2.7-3.6 V | [V] |
| External memory | 2 x Octo-SPI, HSPI up to 160 MHz | [V] |
| Other | PSSI 8/16-bit parallel slave, DMA2D, NeoChrom GPU | [V] |
| Packages | LQFP100, LQFP144, UFBGA144, WLCSP208, TFBGA216 | [V] |
| Price | about $12.8-14 at 1k (aggregator snapshot, undated); about EUR 15.6 single | [U] search snippet |
| Dev kit | STM32U5G9J-DK2, 5" 800 x 480 panel on a 24-bit RGB interface; listed from about $75 to $123 | [U] search snippets |

**Bus path.** LTDC with a 35-40 MHz pixel clock is well inside the 100 MHz limit, and the panel's 8 ns setup/hold is met comfortably at 3.3 V [D]. 3.3 V I/O matches the panel's 3.0-3.6 V logic supply with no level shifting.

**Can the GPU or DMA2D do the waveform lookup?** Not usefully. DMA2D can run an L8 through a CLUT, but its output formats are 16 bits per pixel or wider, not 2-bit packed, and the panel needs 8 pixels per clock [D from the format list V]. The LTDC CLUT has the same mismatch. The lookup is CPU work.

**Compute.** [D, estimates] A scalar M33 lookup-and-pack costs roughly 4-7 cycles per pixel, so about 25-40 million pixels per second at 160 MHz:

- 1-bit DU, any size: one 657 KB frame computed in tens of milliseconds, then replayed. Real time at 85 Hz.
- Partial updates in any mode: real time while the changed area stays under roughly 10-15% of the screen per frame.
- Full-screen GC16 at 85 Hz: needs 223 Mpx/s, about 6-9 times more than the core has. Options are in section 8.

**RAM.** [D] One packed frame is 657 KB. Old + new at 4 bpp is 2.63 MB, so 16-grey full-screen state plus a frame buffer (3.29 MB) does not fit in 3.03 MB. What fits: old + new at 2 bpp (1.31 MB) plus two frame buffers (1.31 MB); or the current image at 4 bpp (1.31 MB) retained through sleep with PSRAM used only during a 16-grey update and powered off otherwise.

**Prior art.** None found for LTDC. Concept proven by the rM2 on the same panel.

**Radio.** None. Tooling: STM32CubeIDE, Zephyr; the strongest ecosystem of the candidates.

### 5.2 Ambiq Apollo4 Blue Plus, Apollo510, Apollo510B

| Item | Apollo510 | Source |
|---|---|---|
| Core | Cortex-M55 with Helium, 96 MHz low-power or 250 MHz high-performance mode | [V] DS-A510 v1.1.0 |
| Memory | 3.75 MB TCM + system RAM, 4 MB NVM | [V] |
| Run power | 35.3 µW/MHz at 96 MHz (3.4 mW); 46.8 µW/MHz at 250 MHz (11.7 mW) | [V] Table 39; products [D] |
| Deep sleep, all 3.84 MB retained | **57.0 µW** (about 32 µA at 1.8 V); 36.0 µW with 768 KB; 23.8 µW with 160 KB | [V] Table 39 |
| DPI-2 parallel RGB | PCLK up to **48 MHz**, DISP_D0-D23, HS, VS; **not offered on the WLCSP package** | [V] Table 51, section 1.3.2 |
| DBI-B (8080) | WRX up to 48 MHz, 16 data lines | [V] Table 52 |
| MSPI | Two controllers support hex (x16) mode, DDR to 125 MHz | [V] |
| I/O supply | VDDH rails 1.71-3.63 V | [V] |
| Package | 6.6 mm BGA (183 GPIO) or 4.9 x 4.7 mm WLCSP | [V] |
| Price | about EUR 9.6 on a 4000 reel; $25.87 single; EVB $250-365 | [U] search snippets |

- **Bus path:** DPI-2 at 48 MHz covers the 35-40 MHz needed [D]. Unproven for EPD.
- **Compute:** Helium has vector gather loads, the natural fit for a table lookup. My estimate is 2-4 times a scalar M33 per MHz, which makes about 30 Hz full-screen 16-grey plausible and 85 Hz not [D, unmeasured].
- **Wake latency:** not found in the datasheet text I searched [U].
- **Apollo510B (adds BLE 5.4):** the datasheet states "The DPI-2, Parallel RGB and DBI-Type B display interfaces are not offered on the Apollo510B" [V] DS-A510B v1.1.0. Its MSPI0 still has hex mode, so a 16-line HexSPI could in theory be abused as a clocked 16-bit bus. That is speculation; I found no evidence anyone has done it [U].
- **Apollo4 Blue Plus:** Cortex-M4F, 2.75 MB SRAM, BLE. The datasheet says use of the DPI-2 pads "is not recommended or supported" [V] DS-A4BP v1.3.0. Display paths are MIPI DSI and SPI. Rule it out.

### 5.3 RP2350

| Item | Value | Source |
|---|---|---|
| Low-power state, all SRAM retained (P1.0) | 548 µW total, about 166 µA at 3.3 V | [V] RP2350 datasheet Table 1692 |
| Low-power state, SRAM off (P1.7) | 188 µW, about 57 µA | [V] |
| Active, CoreMark single core at 150 MHz | 38.7 mW | [V] Table 1693 |
| RAM | 520 KB on chip; QSPI PSRAM shares the flash interface | [U] not re-read this session |

- **Bus path:** PIO executes one instruction per system clock, so a 16-bit `out` with a side-set clock takes two cycles per word: up to 75 M words/s at 150 MHz in principle, DMA-fed [D from PIO architecture; not measured]. The bus is easy.
- **Why it ranks low:** no µA-class retained sleep (57-166 µA), 520 KB is less than one frame, and compute is the same class as the STM32U5.
- **Prior art:** none found for raw EPD. The "Sharpie" project drives a Sharp memory LCD, which needs no waveform tables (per search snippet; the page itself returned 404) [U]. `tinkerator/pio` is a TinyGo PIO library with an 8-pin parallel driver, unrelated to e-paper [V]. zephray's PIO gist drives an EL panel, not EPD [V].
- **Use:** a cheap bench tool for learning the panel protocol, not the product MCU.

### 5.4 Small FPGAs

- An FPGA TCON needs its own RAM holding old and new images and must read it at lookup rate. Glider's analysis puts 1872 x 1404 at 85 Hz at 243 MP/s and shows which memory types keep up [V]. That means DDR or fast octal PSRAM, not QSPI [D].
- iCE40 UP5K: 75 µA static, 120 kbit block RAM + 1 Mbit SPRAM [U: Lattice product page via search snippet]. Too little RAM alone, and no fast DDR I/O for octal PSRAM [U].
- Prior art: Modos Caster/Glider (Spartan-6 LX16 + DDR3, open source) [V]; `julbouln/ice40_eink_controller` (iCE40, 6" panels, about 2017-2019) [U snippet]; two Hackaday FPGA controllers listed by Glider [V].
- Verdict: this is "build your own IT8951". It can be power-gated between updates, but the engineering cost is the highest on the list.

### 5.5 Others checked

| Part | Finding | Source |
|---|---|---|
| i.MX RT500 (RT595) | M33 up to 275 MHz; 5 MB SRAM; LCDIF 60 MHz, LCD_D0-D23; deep sleep with 5 MB retained 52 µA on VDDCORE (0.6 V) plus about 20 µA on 1.8 V at 25 C, rising to 350 µA at 70 C; 192 MHz active 19 mA at 0.9 V; boots from external flash; most I/O rails 1.71-1.89 V, only VDDIO_3 goes to 3.6 V | [V] IMXRT500EC Rev 4 |
| i.MX RT700 | section 6.1 | |
| Alif Ensemble E3 | Dual M55 (400 + 160 MHz) with Helium; DPI up to 24-bit, 50 MHz; up to 13.5 MB SRAM; STOP 1.7-4 µA. **Bulk SRAM is off in STOP, STANDBY and IDLE; only 256/512 KB of TCM is retained**, so the old image would not survive sleep | [V] ADTS0007 v2.12 |
| Alif Balletto B1 (M55 + BLE/802.15.4) | Display interface and retention not verified | [U] |
| ESP32-S3 | Deep sleep 7-8 µA (main RAM and PSRAM not retained); power-off 1 µA; dual core at 240 MHz 66-88 mA with radio off | [V] ESP32-S3 datasheet v2.2 |
| ESP32-P4 | Dual RISC-V 400 MHz; 768 KB L2MEM + 16/32 MB PSRAM in package; LCD and PARLIO peripherals; deep sleep 12 µA; light sleep with data kept 75 µA (+0.1 mA if PSRAM powered); active 97-150 mA at 400 MHz dual core; no radio. EPDiy support for P4 not checked | [V] ESP32-P4 datasheet v0.7; EPDiy [U] |
| Renesas RA8D1 | M85 480 MHz with Helium, GLCDC, 1 MB SRAM; standby current not checked | [V] features; rest [U] |
| IT8951 board | Waveshare 10.3" HAT: about 1.2 W refreshing, about 0.1 W standby | [U] Waveshare pages via search snippet |
| SiLabs, Infineon PSoC Edge, STM32N6/H7 | Not researched in depth | [U] |

---

## 6. Heterogeneous options requested in the first refinement

Target: a tap starts a visible update within a few hundred ms; µA sleep otherwise; a slow always-on part for Thread, touch interrupt and PIR; a fast part powered only for updates.

### 6.1 NXP i.MX RT700

| Item | Value | Source |
|---|---|---|
| Structure | Compute domain (CPU0 M33 up to 325 MHz, 5.5 MB SRAM) + sense domain (CPU1 M33 up to 250 MHz, 2 MB SRAM), independent power control | [V] IMXRT700EC Rev 6; 325 MHz also NXP product page |
| LCDIF | Dot clock max **62.5 MHz** at VDD2 = 1.0/0.9 V, 28.75 MHz at 0.8 V; LCD_D0-D23 pads | [V] Table 59, pin tables |
| Compute active | 30.4 mA at 325 MHz/1.1 V; 20.9 mA at 250 MHz/1.0 V (CoreMark, sense domain asleep) | [V] Table 18 |
| Sense CPU active | 8.1 mA at 160 MHz/0.9 V up to 16.0 mA at 250 MHz/1.1 V | [V] Table 20 |
| Both domains deep sleep, all 7.5 MB retained | VDD2 76 µA + VDD1 24 µA + VDDN 13.5 µA + VDD1V8 9 µA (plus small I/O rails) | [V] Table 24 |
| Full DSR, all RAM retained | VDD2 30 µA + VDD1 9 µA + VDD1V8 9 µA | [V] Table 26 |
| Measured on EVK, 1 MB retained | 14.6 µW across the three core rails at 0.5-0.6 V | [V] AN14852 Table 5 |
| Wake from deep sleep to 325 MHz, 5.5 MB retained | **126.5 µs**, or **95.1 µs** with FRO fast start | [V] AN14852 section 3 |

- **Can the display path drive a parallel EPD?** Yes in the same sense as the STM32: a 24-bit DPI output at up to 62.5 MHz. Unproven. The 2D GPU does not help with the lookup [D].
- **Fit:** the sense domain duplicates what the nRF54 already does, because the RT700 has no radio. What it adds over the STM32U5G9 is RAM (old + new at 4 bpp plus two frame buffers fit in the compute domain's 5.5 MB) and about twice the CPU.
- **Costs:** multi-rail PMIC, external flash [U: not re-verified for RT700], BGA/WLCSP, I/O voltage compatibility with the 3.3 V panel not checked [U], sleep current several times the STM32's.

### 6.2 NXP i.MX 8ULP (dedicated section, as requested)

**Does it have a hardware EPDC?** Yes.

- The datasheet lists "EPDC" in the LPAV domain: "a feature-rich, low power and high performance direct drive active matrix EPD controller... designed to drive E-INK EPD panels supporting a wide variety of TFT backplanes", alongside a "PXP E-Ink Display Engine" [V] IMX8ULPCEC Rev 1.
- Not every part number has it: the ordering table has "Full featured", "No EPDC" and "No GPU, No EPDC" variants [V].
- Pin functions include EPDC0_D0-D15, SDCLK, SDLE, SDOE, SDCE0-9, GDCLK, GDSP, GDOE, GDRL, BDR0-1, PWR and VCOM signals, so a **16-bit source bus is available** [V] `imx8ulp-pinfunc.h` in nxp-imx/linux-imx. The EVK device tree only muxes D0-D7 [V].
- Maximum resolution: not found in the datasheet. The same EPDC generation on i.MX 7 is documented for 10"-class panels; I did not verify a number for 8ULP [U].
- Waveforms: NXP's EPDC consumes E Ink waveforms converted to its own firmware format; the panel's .wbf has to come from E Ink or the panel vendor [U: NXP community threads via search snippet].

**Domains.**

| Domain | Contents | Source |
|---|---|---|
| Real-time (RTD) | Cortex-M33 at 216 MHz, Fusion F1 DSP at 200 MHz, 768 KB shared SRAM, FlexSPI, FlexIO, I2C/SPI/UART | [V] datasheet Table 1 |
| Application (APD) | Dual Cortex-A35 at 800 MHz with NEON, USB, eMMC/SD, Ethernet | [V] |
| LPAV | LPDDR3/4/4X controller, HiFi4 DSP, GPUs, DCNano, MIPI DSI, PXP, **EPDC**; can be powered off when unused | [V] |

AN13951 lists "RTD active with LPAV" as a supported scenario ("low-power display"), with APD powered down [V]. In principle the M33 could therefore own the EPDC while the A35s are off. In practice the EPDC's working buffers for 1872 x 1404 need megabytes, which means DDR, and I found no EPDC driver in the M33 SDK [U]. Treat EPDC use as a Linux-on-A35 feature.

**Power (MCIMX8ULP-EVK, SoM totals).**

| State | Power | Source |
|---|---|---|
| Linux suspended, APD and LPAV powered down, DDR in self-refresh, **RTD active** | 52.9 mW | [V] AN13914 Table 4 |
| Same, RTD in sleep | 46.7 mW | [V] |
| Same, **RTD in deep sleep** | **0.77 mW** | [V] |
| Same, **RTD powered down** | **60.7 µW** | [V] |
| System idle, screen off | 178.6 mW | [V] |
| **Parallel E Ink page flip** | **453 mW** | [V] |
| Parallel E Ink partial update | 463 mW | [V] |
| Guidance | power-down under 300 µW, deep sleep under 1 mW, sleep under 50 mW | [V] AN13951 |

**Resume latency.** RTD wake: about 160 ns from sleep, about 4.3 ms from deep sleep, about 8 ms from power-down (unoptimised SDK demo figures) [V] AN13951. Linux resume on the A35 side from suspend: **not found**; an NXP marketing sheet claims a wake time under 50 µs without saying for which path [U]. Expect the A35/DDR/EPDC path to cost tens to hundreds of ms on top; that needs measuring on an EVK.

**Memory.** LPDDR3/4/4X is the only bulk memory; the RTD has 768 KB. EPDC frames need the DDR [D].

**Software.** NXP's BSP kernel (linux-imx lf-6.6.y and lf-6.12.y) has an `epdc@2db30000` node with compatible `fsl,imx7d-epdc`, a board file `imx8ulp-evk-epdc.dts` with an FP9931 EPD PMIC, and the fbdev driver `mxc_epdc_v2_fb.c` [V]. A community post reports the 6.12 BSP has only this fbdev EPDC driver and no DRM one, and I found no mainline driver [U snippet]. Zephyr or FreeRTOS EPDC support on the M33: none found [U].

**Proven?** Yes, by NXP: the EVK power note runs EPDC tests on a "VB3300-FOC" panel; the IMXEBOOKDC5 daughter card is for that 6" 1024 x 758 panel; NXP has a "Color eReader" reference design using the built-in EPDC for Gallery 3 and Kaleido 3 [V AN13914; U for the product pages, via search snippets]. I found no shipping e-reader that names the i.MX 8ULP [U]. Driving the ED103TC2 specifically is unverified.

**Board complexity and price.** 485-ball 15 mm BGA at 0.5 mm pitch or 512-ball 9.4 mm at 0.4 mm [V]; needs LPDDR4, a multi-rail PMIC, boot storage. EVK about $770, e-paper daughter card about $800 [U snippet]. Chip price not found.

**Is an nRF54 still needed?** Yes. The 8ULP has no 802.15.4 or BLE radio [V feature table].

**Verdict.** It is the only part that matches the "always-on M33 + powered-on-demand hardware EPDC" picture, and the vendor waveform path is the highest-quality one. But its retained-sleep floor with the M33 alive is 0.77 mW (about 66 J/day [D], comparable to the whole update budget), it burns 453 mW during an update, and it turns a microcontroller project into an embedded Linux product. Not recommended here.

**Other NXP EPDC parts with a low-power always-on domain:** none found. i.MX 6ULL/6SLL/6SL/7D/50 have EPDCs [V Glider list] but no comparable ultra-low-power MCU domain; i.MX 7ULP's EPDC status was not verified [U].

### 6.3 Nordic nRF54H20 (dedicated section, as requested)

Nordic's datasheet PDFs refused download (403). Hardware facts below come from Zephyr's devicetree for the part, Nordic's SDK documentation and Nordic's product page.

**Cores and clocks** [V] `dts/vendor/nordic/nrf54h20.dtsi`:

| Core | Type | Clock |
|---|---|---|
| Application | Cortex-M33 | 320 MHz |
| Radio | Cortex-M33 | 256 MHz |
| FLPR | RISC-V (Nordic VPR) | 320 MHz |
| PPR | RISC-V (Nordic VPR) | 16 MHz |

Benchmarks on Nordic's page: 1290 CoreMark in the max-performance configuration [V product page].

**Memory.** 1 MB RAM and 2 MB non-volatile (MRAM) [V product page; MRAM per Zephyr]. The default DK memory map gives the application core 760 KB of global RAM plus 32 KB local; the radio core has 192 KB local; FLPR and PPR get 46 KB and 62 KB [V] `nrf54h20dk_nrf54h20-memory_map.dtsi`. So **about 760 KB is usable as frame memory**: one packed ED103TC2 frame (657 KB) fits with almost nothing left, and old + new at 1 bpp (658 KB) fits only if frames are generated line by line [D].

**External memory.** One EXMIF: a Synopsys DesignWare SSI block with a 400 MHz clock, memory-mapped write support and an XIP region at 0x6000_0000 [V devicetree]. Number of data lines, PSRAM support in the SDK and achievable bandwidth were not verified [U]. Port P6 (14 pins) carries it on the DK [U].

**GPIO and parallel output.**

- Ports: P0, P1, P2 (12 pins each), P6 (14), P7 (8), P9 (6) [V devicetree]. **No port is 16 pins wide**, so a 16-bit word cannot be written to pins in one register write.
- No parallel display, 8080 or RGB peripheral exists in the devicetree [V]. Hardware SPI tops out at 32 MHz on the fast instance and 8 Mbps on the slow-domain ones [V devicetree; U DevZone].
- FLPR "software peripherals": Nordic ships sQSPI (quad SPI on FLPR), rated 80 MHz SCLK on the nRF54H20 with a 320 MHz base clock [V sQSPI timing doc], and HPF GPIO and MSPI applications. **I found no parallel, 8080 or RGB soft peripheral** [V: none listed in the SDK navigation].
- The VPR's VIO block has 16 pins with buffered outputs applied together on a timer event, described as allowing "high-speed parallel GPIO updates" [V rt_peripherals doc]. That page documents the nRF54L mapping (VIO 0-10 on P2); the nRF54H20 mapping is not given there [U]. The H20 sQSPI port uses P7.0-P7.5 [U snippet], and P7 has only 8 pins, so more than 8 parallel data lines from FLPR looks unlikely [D/U].

**Low-power modes.** CPU states are active, idle, idle with cache disabled, and local suspend-to-RAM; the system can also enter System Off [V PM architecture doc]. Published targets: application core in suspend-to-RAM under 10 µA and radio core under 10 µA, measured at a 5 V supply; suspend-to-RAM exit latency 33 µs; HFXO start about 800 µs [V PM optimisation doc]. Datasheet System Off and RAM-retention currents: not retrievable [U]. Global-domain coprocessors can stay active while a local domain is suspended [V].

**Radio.** Bluetooth LE, Thread, Matter, 2.4 GHz proprietary; RX from 1.7 mA; up to +10 dBm [V product page].

**Availability and price.** Package listed as 4.7 x 4.3 mm WLCSP [V product page]. Module eval boards (Ezurio BL54H20) around GBP 73 / EUR 82 with long lead times; one distributor showed zero DK stock [U snippets]. SoC and DK prices not found.

**Could it drive the ED103TC2?**

- At 85 Hz with 16 data lines: no hardware path [D].
- Bit-banged from the 320 MHz application core: each word needs two port writes plus a clock edge. A rough 8-10 M words/s gives 23-30 µs per line and 33-42 ms per frame, about 25-30 Hz, the same class as EPDiy, with the core fully occupied [D, unmeasured].
- RAM limits it to 1-bit (possibly 2-bit) content unless PSRAM on EXMIF works.
- With server-side help (region deltas, 1-bit content), a DU partial update of a small region is plausible at about 4-8 long frames (150-300 ms), but waveform timing would be home-made [D].
- A smaller **8-bit** panel (for example a 6" 1024 x 758: 256 bytes per line, 194 KB per frame, 16.5 MB/s at 85 Hz [D]) is a much better match for an FLPR soft peripheral.

**Verdict.** Attractive on paper as the only single chip with Thread and fast cores, but for this panel it is a research project with a real chance of ending at "too slow or too little RAM". Not recommended for the ED103TC2.

### 6.4 Ambiq Apollo510

Figures in section 5.2. As the fast side behind an nRF54: 57 µW asleep with everything retained, 3.4 mW at 96 MHz or 11.7 mW at 250 MHz while working, DPI-2 at 48 MHz. Helium is the one feature here that directly attacks the lookup bottleneck. Wake latency not found [U]. EPD path unproven.

### 6.5 Two chips: nRF54LM20 + STM32U5G9

- **Always-on part:** nRF54LM20 runs Thread as a sleepy end device, the touch controller's interrupt and the PIR. Its datasheet sleep figures are about 4 µA in System ON idle with 512 KB retained and 0.7-1.0 µA in System OFF [U: quoted from the product specification in search snippets, not read directly].
- **Fast part:** STM32U5G9 in Stop 3, 8.25 µA with all RAM, woken by a GPIO from the nRF54.
- **Wake chain after a touch** [V figures, D sum]:

| Step | Time |
|---|---|
| nRF54 wakes on touch interrupt, reads the touch controller over I2C | about 1 ms [D] |
| STM32 Stop 3 to run | 0.03-0.13 ms |
| PLL lock | 0.025-0.05 ms |
| TPS65185 sleep to I2C-ready | 1.8 ms minimum |
| TPS65185 rail sequencing | four strobes at 3 ms each minimum (default 6 ms), plus about 1 ms soft start per rail: about 15-30 ms |
| Panel sequencing minimums | about 2.3 ms, inside the PMIC time |
| **First frame starts** | **about 20-35 ms after the touch** |
| DU update complete (220-294 ms of driving) | **about 250-330 ms after the touch** |

TPS65185 figures: [V] TI datasheet (1.8 ms wake, UDLY 3/6/9/12 ms, default 6 ms, 1 ms soft start, sleep 3.5 µA typ, standby 130 µA). The frame computation for a touch-sized region overlaps the rail ramp [D].

- **EPD path proven?** No (section 5.1).

---

## 7. Comparison for the touch-response requirement

| Design | Sleep of always-on part | Fast part asleep (state kept) | Wake to first frame | Fast part active during update | EPD path proven? |
|---|---|---|---|---|---|
| nRF54LM20 + STM32U5G9 | about 4 µA [U] | 8.25 µA, 3 MB [V] | 20-35 ms, PMIC-limited [D] | about 10 mW core [D] plus I/O | No; technique proven on rM2 |
| nRF54LM20 + Apollo510 | about 4 µA [U] | 57 µW, 3.84 MB [V] | PMIC-limited; MCU wake not found [U] | 11.7 mW at 250 MHz [D] | No |
| i.MX RT700 (+ nRF54 for radio) | sense domain; full DSR about 50 µA across sub-1 V and 1.8 V rails [V] | included | 0.1 ms MCU [V] + PMIC | about 33 mW at 325 MHz/1.1 V [D] | No |
| i.MX 8ULP (+ nRF54 for radio) | 0.77 mW with M33 in deep sleep, 60.7 µW with it off [V] | DDR self-refresh, included | M33 4.3-8 ms [V]; A35 resume not found [U] | 453 mW [V] | Yes (NXP, 6" panel) |
| nRF54H20 alone | under 10 µA per core target [V] | same chip | 33 µs [V] + PMIC | not found [U] | No |
| nRF54LM20 + ESP32-S3/EPDiy | about 4 µA [U] | 1 µA powered off, 7-8 µA deep sleep, **frame state lost** [V] | cold boot, typically hundreds of ms [U] + PMIC | 220-290 mW [D from 66-88 mA V] | Yes at 1872 x 1404 (other panels) |
| nRF54LM20 + IT8951 | about 4 µA [U] | about 0.1 W unless power-gated [U] | boot time unknown [U] | about 1.2 W board total [U] | Yes |

**A requirement that follows from the latency target.** The pixels for the touch response must already be on the device. Thread's radio is 250 kbit/s [U, standard figure], so fetching even a compressed region from the server after the tap will take longer than the update itself. Keep pre-rendered pressed/alternate states (or simple local drawing: invert, outline) on the fast MCU, show that immediately with DU, and let the server-rendered result follow.

---

## 8. Update modes and what they change

| Content / mode | Frames at 85 Hz | Compute per update | What it needs from the chip |
|---|---|---|---|
| Clock digits, touch feedback: DU or A2, 1-bit, small region | 10-25 | Trivial: region pixels only, one frame replayed | Any candidate. Meets the latency target. |
| Full-screen 1-bit page: DU | about 25 | One 657 KB frame, tens of ms on an M33 | Any DPI candidate with 0.66 MB for the frame. |
| 4-grey UI: DU4 or 2-bit | not measured | Per-phase recompute of changed pixels | Fits the STM32's 3 MB (old + new at 2 bpp + two frame buffers) [D]. |
| Full-screen 16-grey art: GC16 | about 46 | 121 million lookups in total | The bottleneck. See options below. |

Options for full-screen GC16 on an MCU [D]:

1. **Precompute, then play.** Compute all 46 frames into about 30 MB of octal PSRAM, then scan them out. Roughly 3-6 s of compute on a 160 MHz M33 (about 30-60 mJ), less with Helium. Latency is irrelevant for art that changes every few minutes. Open risk: whether the display controller can read frames from PSRAM fast enough (about 56 MB/s) or needs a DMA copy into internal RAM each frame [U].
2. **Run 16-grey at a lower frame rate with adapted tables**, as EPDiy does (about 32 Hz). Grey accuracy and ghosting will not match the vendor waveform.
3. **Restrict transitions.** If art always passes through white, only 16 transition classes exist per step, and each frame becomes an OR of a few precomputed bitmaps, which an M33 can do in real time. Costs a second flash and about 5 MB of bitmaps [D, untested idea].
4. **Update in bands** from internal RAM only: correct but slow and visibly sequential.

The server can make all of this cheaper: render the dashboard chrome 1-bit (dithered where needed) so DU applies, confine 16-grey to an art rectangle, send only changed regions, and schedule art changes when nobody is interacting.

Partial updates do not reduce the bus rate (every line is still clocked), only the compute and the amount of non-zero data [D].

---

## 9. Ranked recommendation

Use case: battery dashboard, updates every few minutes, panel rails off between updates, touch response in a few hundred ms.

1. **nRF54LM20 + STM32U5G9, EPD PMIC (TPS65185 or SY7636A), optional 32 MB octal PSRAM for 16-grey art.** Lowest retained sleep of any candidate with enough RAM (8.25 µA), wake far faster than the power rails, 3.3 V I/O, LQFP, mature tools, about $13-15. Everything the dashboard does routinely (DU/A2 partial and full 1-bit updates) is comfortably real time. Accept that it is new firmware and that full-screen GC16 needs option 1 or 2 from section 8.
2. **nRF54LM20 + Apollo510.** Choose this instead if 16-grey speed matters more than ease of build: Helium, 3.75 MB, 57 µW retained. BGA only; verify DPI behaviour and wake latency on the EVB first.
3. **nRF54LM20 + i.MX RT700 (or RT595).** Choose for RAM headroom (no PSRAM needed for old + new at 4 bpp). More rails, external flash, higher sleep current, 1.8 V I/O questions.
4. **nRF54LM20 + ESP32-S3 with EPDiy, power-gated.** The fallback if firmware effort must be minimal. It is the only proven open path at this resolution, though ED103TC2 itself is not in EPDiy's list and needs a display definition and adapter. It conflicts with the touch target unless kept in a retained sleep state whose current I did not verify.
5. **nRF54LM20 + IT8951, power-gated.** Proven and simplest logically, but it is the separate controller board you wanted to remove, and its standby draw forces gating.
6. **i.MX 8ULP.** Technically the "right" architecture (always-on M33 plus hardware EPDC) at the wrong scale for this project.
7. **nRF54H20 alone.** Not for this panel.

**Energy sanity check** [D, rough; assumptions stated]. Panel at 380 mW typical (your figure) for 0.3-0.55 s is 0.11-0.21 J per update before PMIC losses; call it 0.2-0.35 J at the battery. At 288 updates per day that is 58-100 J/day. STM32U5G9 adds about 0.01-0.02 J per update and about 2.4 J/day asleep. An ESP32-S3 at 0.25 W for about 0.8 s including boot adds about 0.2 J per update, roughly 58 J/day. So the panel dominates in the STM32 design, and an ESP32-S3 roughly doubles per-update energy rather than multiplying it by ten. A 10 Wh cell (36 kJ) lasts on the order of a year in the first case and seven to nine months in the second, before radio and PMIC standby are counted.

---

## 10. Recommended next steps

1. **Get the real ED103TC2 / GDEP103TC2 spec** (from Good Display or a distributor) and confirm the pin table and timing against section 2.1. The sibling ES103TC1 spec is a strong hint, not a guarantee.
2. **Prove the LTDC path on an STM32U5G9J-DK2 before designing a board.** Check in UM3223 that the 24-bit RGB signals are reachable. First milestone: a static frame buffer scanned at about 35 MHz with correct XLE/CKV/SPV/XSTL relationships on a logic analyser, no panel attached. Second: a full-white/full-black DU with a TPS65185 or SY7636A board.
3. **Port the frame encoder from an existing implementation** rather than writing one from the datasheet. `yobert/swtcon` (Rust, MIT) and `timower/rM2-stuff` document the WBF parser and the exact wire format for this panel; EPDiy shows the lookup-table packing tricks.
4. **Measure lookup throughput** on the M33 with real 1-bit and 4-bit images before choosing between STM32U5G9 and Apollo510. This one number decides whether PSRAM precompute is needed.
5. **Measure wake-to-first-frame** with the chosen PMIC, including VCOM settling. The 20-35 ms estimate assumes the minimum strobe delays are acceptable for this panel.
6. **Waveform source.** A vendor .wbf for the ED103TC2 is needed for vendor-quality greys. The rM2 file is specific to reMarkable's panel lot; licensing and suitability for a different unit are your call. Otherwise plan on EPDiy-style tables.
7. **If touch feedback must come from the server,** measure Thread round-trip and transfer time for a small region early; it is likely to dominate the budget.

Risks to keep in view: no public LTDC/LCDIF-on-MCU EPD project exists to copy; DC balance and ghosting are the firmware's responsibility in a software TCON; EPD rails at 5.5 W peak need a PMIC and layout sized for it; several figures above are tagged [U] and should be checked before they drive a decision.

---

## 11. Sources

Panel and prior art
- ES103TC1 specification (E Ink, P-511-754 V1): https://community.nxp.com/pwmxy87654/attachments/pwmxy87654/imx-processors/128415/1/P-511-754-V1_ES103TC1.pdf
- ED103TC2 / VB3300-KCD specification (refused, HTTP 403): https://www.data-modul.com/sites/default/files/products/VB3300-KCD-specification-12051789.pdf
- Good Display GDEP103TC2: https://www.good-display.com/product/682.html
- Linux `panel-simple.c` (`eink_vb3300_kca_timing`): https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/panel/panel-simple.c
- timower/rM2-stuff (`libs/swtcon/swtcon.cpp`, `libs/swtcon/init.h`, `doc/swtcon_architecture.md`): https://github.com/timower/rM2-stuff
- yobert/swtcon: https://github.com/yobert/swtcon
- EPDiy (`src/displays.c`, `src/output_common/lut.c`, `src/output_lcd/lcd_driver.c`, README): https://github.com/vroland/epdiy
- Modos Glider README (EPD primer, pixel-rate tables, Caster resources): https://github.com/Modos-Labs/Glider
- zephray NekoCal: https://github.com/zephray/NekoCal ; FSMC EPD driver gist: https://gist.github.com/Lukelectro/29857324e392116e9f2726e1025e3ae2
- zephray PIO gist (EL display, not EPD): https://gist.github.com/zephray/cb9340d278ed2ab6eb47398d2ca29b3c
- tinkerator/pio: https://github.com/tinkerator/pio
- iCE40 EPD controller: https://github.com/julbouln/ice40_eink_controller ; https://hackaday.io/project/21168-fpga-eink-controller
- Waveshare 10.3" IT8951 HAT: https://www.waveshare.com/wiki/10.3inch_e-Paper_HAT_(D)

Microcontrollers
- STM32U5Gxxx datasheet DS14102 Rev 5: https://www.st.com/resource/en/datasheet/stm32u5g9zj.pdf
- STM32U5G9J-DK2: https://www.st.com/en/evaluation-tools/stm32u5g9j-dk2.html
- Apollo510 datasheet v1.1.0: https://contentportal.ambiq.com/documents/20123/2877485/Apollo510-SoC-Datasheet.pdf
- Apollo510B datasheet v1.1.0: https://contentportal.ambiq.com/documents/20123/4530417/Apollo510B-SoC-Datasheet.pdf
- Apollo4 Blue Plus datasheet v1.3.0 (mirror): https://wordpress-courses2425.wolfware.ncsu.edu/ece-461561-sprg-2025/wp-content/uploads/sites/79/2025/03/Apollo4-Blue-Plus-SoC-Datasheet.pdf
- RP2350 datasheet: https://datasheets.raspberrypi.com/rp2350/rp2350-datasheet.pdf
- i.MX RT500 datasheet Rev 4: https://www.nxp.com/docs/en/data-sheet/IMXRT500EC.pdf
- i.MX RT700 datasheet Rev 6: https://www.nxp.com/docs/en/data-sheet/IMXRT700EC.pdf
- AN14852, RT700 deep sleep and wake-up time: https://www.nxp.com/docs/en/application-note/AN14852.pdf
- Alif Ensemble E3 datasheet v2.12: https://alifsemi.com/download/ADTS0007
- ESP32-S3 datasheet: https://www.espressif.com/sites/default/files/documentation/esp32-s3_datasheet_en.pdf
- ESP32-P4 datasheet: https://www.espressif.com/sites/default/files/documentation/esp32-p4_datasheet_en.pdf
- Renesas RA8D1 datasheet: https://www.renesas.com/en/document/dst/ra8d1-group-datasheet
- Lattice iCE40 UltraPlus: https://www.latticesemi.com/products/fpgaandcpld/ice40ultraplus
- TPS65185 datasheet: https://www.ti.com/lit/ds/symlink/tps65185.pdf

i.MX 8ULP
- Datasheet IMX8ULPCEC Rev 1: https://www.nxp.com/docs/en/data-sheet/IMX8ULPCEC.pdf
- AN13914, power consumption measurement: https://www.nxp.com/docs/en/application-note/AN13914.pdf
- AN13951, optimising power consumption: https://www.nxp.com/docs/en/application-note/AN13951.pdf
- BSP kernel (`imx8ulp.dtsi`, `imx8ulp-evk-epdc.dts`, `imx8ulp-pinfunc.h`, `drivers/video/fbdev/mxc/mxc_epdc_v2_fb.c`): https://github.com/nxp-imx/linux-imx (branches lf-6.6.y, lf-6.12.y)
- Color eReader reference design: https://www.nxp.com/design/design-center/development-boards-and-designs/color-ereader-reference-design-based-on-i-mx-8ulp:IMX8ULP-COLOR-EREADER
- EVK: https://www.nxp.com/iMX8ULPEVK

Nordic
- nRF54H20 devicetree: https://github.com/zephyrproject-rtos/zephyr/blob/main/dts/vendor/nordic/nrf54h20.dtsi
- nRF54H20 DK memory map: https://github.com/zephyrproject-rtos/zephyr/blob/main/boards/nordic/nrf54h20dk/nrf54h20dk_nrf54h20-memory_map.dtsi
- nRF54H20 product page: https://www.nordicsemi.com/Products/nRF54H20
- sQSPI timing: https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrfxlib/softperipheral/doc/sQSPI/timing.html
- VPR real-time peripherals (VIO): https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/app_dev/device_guides/coprocessors/rt_peripherals.html
- nRF54H20 power management: https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/app_dev/device_guides/nrf54h/ug_nrf54h20_architecture_pm.html
- nRF54H20 power optimisation: https://nrfconnectdocs.nordicsemi.com/ncs/latest/nrf/app_dev/device_guides/nrf54h/ug_nrf54h20_pm_optimization.html
- nRF54LM20A overview: https://docs.nordicsemi.com/r/bundle/ps_nrf54lm20a/page/overview.html ; https://www.cnx-software.com/2025/09/26/nordic-nrf54lm20a-cortex-m33-wireless-mcu-doubles-the-sram-to-512-kb-increases-flash-capacity/

Prices (all from search-result snippets, undated, [U])
- STM32U5G9ZJT6Q: https://www.digikey.com/en/products/detail/stmicroelectronics/STM32U5G9ZJT6Q/21700744
- STM32U5G9J-DK2: https://www.futureelectronics.com/p/development-tools--microcontroller-microprocessor--32-bit-eval-board/stm32u5g9j-dk2-stmicroelectronics-9181492
- Apollo510 EVB: https://www.digikey.ca/en/products/detail/ambiq-micro-inc/AP510EVB/24712055
- Ezurio BL54H20 boards: https://www.digikey.co.uk/en/products/detail/ezurio/453-00198-K1/26226346

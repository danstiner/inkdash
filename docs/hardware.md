# Hardware: from the reMarkable 2 to a panel of our own

Status: plan and exploration notes (2026-12-01), not a design. They collect what we measured on
the reMarkable 2, what we looked up while asking how far our own hardware could go, and the
plan for getting there through a reTerminal E1003 prototype. Figures
marked *measured* come from the tablet; *published* ones are vendor figures (sources at the end);
*estimate* means a back-of-envelope number to check with Nordic's Online Power Profiler and a
prototype before relying on it.

## Why

The goal from the start is a week or more on battery. The reMarkable 2 can't get there while it
stays awake, and staying awake is what instant updates and touch need on it. A panel of our
own could keep push updates, touch and even a wake word, and still last months.

## The plan

Update 2026-12-02: the next device is a fresh Rust codebase on an ESP32-S3, designed for low
power from the start. The rM2 stays as it is: we stopped optimising its power (see "Power
experiments on the reMarkable 2"). The steps below predate that decision.

1. **Keep the reMarkable 2 as the working dashboard.** It runs the Qt app and everything built so
   far. Its battery life only improves by suspending between updates (see below); whether that's
   worth doing while the rest happens is still open.
2. **Render on the add-on.** Teach the add-on to produce the dashboard as images and take touches
   back, so a display doesn't need to run Qt. One option keeps every line of QML: run the inkdash
   app itself offscreen on the Home Assistant side as the renderer (it already renders to PNG
   with `--screenshot`), inject the touches it receives as Qt touch events, and send the
   rectangles that changed. Each display then needs only to draw images and report touches.
3. **Prototype on the reTerminal E1003** (bought 2026-12-01; details below) as a thin client of
   that renderer: same panel class and resolution as the rM2, real battery, touch, microphone
   and a header for a PIR. It proves the render-and-draw split, PIR-gated touch, the wake-word
   flow and Bluetooth bulk transfer, and lets us measure energy per refresh on a 10.3" panel with
   an IT8951 controller. Thread can be added with an nRF54 dev board on its header.
4. **Build our own panel** on an nRF54LM20: Thread for push, Bluetooth LE for bulk and audio, a
   PIR, a microphone with sound detection. The size is still open (7.5", 10.3" or 13.3"; see
   "Choosing the e-paper panel"), but 10.3" comes first, since the E1003 is that size: likely
   an ED103TC2 with touch (an rM2 replacement screen).
5. **Retire the reMarkable 2**, or keep it as a second, wall-powered display.

## What the reMarkable 2 costs today (measured, 2026-12-01)

- 119 mA on average with the app idle on the dashboard (10 minutes, a sample every 10 s):
  a floor of 86–95 mA, with bursts of 180–280 mA about one sample in six (Wi-Fi traffic and
  screen updates). Full charge is 2715 mAh, so about 23 hours.
- The app keeps the tablet awake (a systemd sleep inhibitor), so the i.MX7 and Wi-Fi never
  suspend. inkdash itself used 0.2% CPU and wakes about once a second (its clock check).
- The CPU wakes about 115 times a second. The sources: the Wi-Fi driver (traffic and its
  watchdog), kernel workers polling the power chip and fuel gauge on I²C, and the touch
  controller (about 7 interrupts a second with nothing touching it). It has never entered its
  deepest idle state, but the wakes aren't the reason: drivers hold the memory bus at full speed
  (see "Why the rM2 never idles deeply").
- Wi-Fi is a Broadcom/Cypress BCM4345/9 (CYW43455, Wi-Fi 5), associated on 5 GHz with DTIM 2
  (a wake about every 205 ms). It receives about 1.3 small packets a second, mostly LAN chatter
  (ARP, IPv6 neighbour discovery, mDNS, SSDP); the dashboard's own traffic is a heartbeat a
  minute and a push per change.
- Suspended (`mem`, woken by the RTC), the draw is under 0.5 mA: over a 1-hour suspend the
  fuel gauge's charge didn't move (it reports in 0.5 mAh steps; awake, it counted 3 mAh in
  90 s, ~120 mA, as expected). After waking, Wi-Fi reassociates in 5.3 s and the add-on is
  reachable after 11.4 s (both tests), so a wake that fetches data costs roughly 0.5 mAh.
- Only the power button and the RTC wake it; touch can't. So on the rM2, battery life comes
  from suspending between updates: roughly 2.5–3.5 mA, about 4–6 weeks (*estimate*: under
  0.5 mA asleep, a clock-only wake every 5 minutes at ~0.05–0.1 mAh each, a data fetch every
  15 minutes at ~0.5 mAh), at the cost of instant updates and tap-to-wake.

## Power experiments on the reMarkable 2 (2026-12-01 to 12-02)

We stopped optimising the rM2's power here (user, 2026-12-02). It was only ever a prototype, and
the next device is a fresh Rust codebase on an ESP32-S3, built for low power from the start.
These are the results that led there.

- **Wi-Fi off, touch on (*measured*).** With the radio blocked (`rfkill`) and the app idle, the
  tablet drew 107 mA, against 123 mA with Wi-Fi up, so the radio costs about 15 mA. Reconnecting
  drew 136 mA and cost about 0.6 mAh in all. That's the most a "Wi-Fi off for 1–5 minutes"
  scheme could save, because rfkill only turns off the radio: the driver stays loaded, and so
  does everything below.
- **Tap to wake from suspend: doesn't work.** The touch controller (Parade, `/sys/bus/i2c/devices/2-0024`,
  irq 75) has an `easy_wakeup_gesture` setting. Set to 0x01, it didn't wake the suspended
  tablet with a tap or a double tap: it woke on the RTC (irq 41), the touch interrupt's wakeup
  count stayed 0, and the driver logged "Failed to set power to state:0". Making it work needs
  kernel or device-tree changes, and perhaps touch firmware support. The setting is back at 0x00.
- **Midnight is the only timed full refresh** (2026-12-01). The app no longer counts partial
  updates or refreshes at 03:00; page changes still get one.

### Why the rM2 never idles deeply (kernel source and sysfs, 2026-12-02)

Read from reMarkable's published kernel for the version the tablet runs (5.4.70, branch
`rm1xx_5.4.70_v1.6.x` of github.com/reMarkable/linux; the rM2's device tree is
`zero-sugar.dts`, and `zero-gravitas` is the rM1).

- **The deepest idle state needs a slow bus.** The i.MX7D's LOW-POWER-IDLE (12 ms exit,
  `cpuidle-imx7d.c`) is used only when NXP's bus-frequency driver (`busfreq-imx.c`) has the
  DDR and AXI clocks down at 24 MHz. Otherwise the request quietly falls back to the shallower
  WAIT state. The bus drops only when no driver holds a "high" request. On the tablet DRAM sat
  at 533 MHz and AXI at 332 MHz, and LOW-POWER-IDLE's use count was 0. The board's LPDDR3 is
  supported by the downclocking code, so nothing in software stops it except the holders.
- **The holders:**

  | Holder | Holds the bus high | Way out |
  |---|---|---|
  | Wi-Fi SD host (`30b50000.usdhc`, brcmfmac) | Always while the Wi-Fi driver is loaded. The chip signals interrupts over the SD bus itself, so the host stays runtime-active (`sdhci.c`, `sdhci_enable_sdio_irq`). The device tree wires no separate host-wake line (only power-enable and the 32 kHz clock). | Unload the driver (`rmmod brcmfmac_ampak brcmfmac`), which means no Wi-Fi |
  | Keyboard connector's serial port (`ttymxc5`, `30a80000.serial`, the `pogo` driver) | From the first keyboard-detection event until reboot: the driver opens the port (`pogo_fsm.c`, `fsm_entry_enumerate`) and never closes it, not on return to idle nor on removal. An open non-console i.MX serial port uses DMA, which asks for the high bus and a zero CPU wake-up latency (`imx.c`, `imx_uart_dma_init`). | Reboot (until the next detection event); unloading `pogo` doesn't close it |
  | USB controller (`30b20000.usb`, the USB-network gadget) | While a cable is connected; the code releases it on unplug (`udc.c`, `ci_hdrc_gadget_connect`). Unplugged, it reads runtime-suspended (checked 2026-12-02). | Unplug |
  | eMMC (`30b60000.usdhc`) | Only while busy; it runtime-suspends when idle | none needed |

- **The zero-latency request blocks the middle state too.** `/sys/kernel/debug/pm_qos/cpu_dma_latency`
  showed one request at 0 (the serial port's), so the idle governor could only use WFI: over
  10 s, WFI +310, WAIT +0. The WAIT counter shows about 8.6 hours in WAIT this boot, so the port
  opened some time after boot.
- **A reboot brings WAIT back and saves about 16–21 mA (*measured*, 2026-12-02).** Eight hours
  after a reboot, on battery, USB unplugged, Wi-Fi up and the app idle: the latency list was
  empty, nothing had the keyboard port open, and over 5 minutes the CPU spent 288 s in WAIT and
  12 s in WFI. The tablet drew 102 mA (mean of `current_now` every 2 s) or 107 mA (the charge
  counter fell 9 mAh in 302 s), against 123 mA in the same state before the reboot: about 15%.
  One sample each, at different times. LOW-POWER-IDLE was still unused and DRAM still at
  533 MHz, with the USB controller and eMMC runtime-suspended and the Wi-Fi SD host active, so
  Wi-Fi alone keeps the bus fast. The saving lasts until the next keyboard-detection event opens
  the port.
- **Not the cause:** the CPU frequency driver is `cpufreq-dt` (no bus request), and the CPU spends
  99% of its time at 792 MHz already. Running at 792 MHz or turning the pen digitizer off would
  save only about 3–8 mA (*estimate*).
- **So:** deep idle with Wi-Fi connected is impossible on the stock kernel and hardware. It's
  reachable only in Wi-Fi-off windows with the driver unloaded, the keyboard port never opened
  and USB unplugged, at the cost of live updates and a driver reload, firmware load and
  reconnect each window (more than rfkill's 0.6 mAh; risk of the tablet staying offline if the
  driver doesn't come back). How much it would save was never measured. reMarkable's own answer
  is suspending the tablet, which explains why none of this is fixed.
- **After a resume, SSH over Wi-Fi refuses connections** until `systemctl restart dropbear-wlan.socket`:
  the socket is bound to `wlan0` (`BindToDevice=wlan0`), and brcmfmac recreates the interface on
  resume. Suspend tests: no `rtcwake` on the tablet, so use
  `echo +N > /sys/class/rtc/rtc0/wakealarm; echo mem > /sys/power/state`.
- **Fuel gauge:** `/sys/class/power_supply/max77818_battery` (`charge_now` in µAh,
  `current_now`, `current_avg`).

## Inside the reMarkable 2 (read off the tablet, 2026-12-01)

Read-only, from the device tree, sysfs and the filesystem.

- **The panel is driven in software.** The display output is the i.MX7's generic LCD
  controller (`fb0` is `mxs-lcdif`), not its e-paper controller (EPDC, which the rM2 doesn't
  use; the rM1's i.MX6 did). The framebuffer is 260 × 23,936 at 32 bits: no image size, but the
  raw panel-timing stream, many frames of drive data stacked up. A software timing controller
  ("SWTCON") on the two Cortex-A7 cores looks each changing pixel up in the waveform every frame
  and writes the drive data; the LCD controller clocks it out. It lives in reMarkable's Qt
  `epaper` platform plugin (`libepaper.so`, `QT_QUICK_BACKEND=epaper`), which inkdash runs on.
  Why: pen latency (pixels under the pen tip can start changing at once), many small regions
  updating independently, control over the waveforms, and no extra chip beside a processor they
  already need. The cost is power: the A7s and DDR are busy for every update.
- **E-paper power chip:** Silergy SY7636A (I²C bus 3, 0x62), with its own temperature sensor;
  VCOM −1.450 V.
- **Waveform:** `/usr/share/remarkable/320_R467_AF4731_ED103TC2C6_VB3300-KCD_TC.wbf`: panel
  ED103TC2C6, front plane VB3300-KCD. E Ink's file, on a device we own: fine for our own use,
  not to redistribute.
- **Finger touch:** Parade controller on I²C bus 2 at 0x24 (`parade,pt_i2c_adapter`), Parade's
  TTDL driver 04.11, PIP protocol 1.7 (HID-over-I²C descriptor), firmware 3.0.950520, JTAG ID
  0x1600 13A6. Interrupt falling-edge on GPIO 14 and reset on GPIO 13 of one bank; a `vdd`
  supply. Sensor 159.25 × 211.66 mm, 28 × 37 electrodes, reporting in the display's own
  1404 × 1872 coordinates, up to 10 touches, pressure to 255. The driver has an "easy wake-up
  gesture" setting (off) and sleep control. Idle, it interrupts about 7 times a second.
- **Pen:** a Wacom EMR digitizer (`wacom-i2c`, I²C bus 0, 0x09), a separate sheet behind the
  panel.
- **A replacement panel** (sold for the rM2) is this display with the Parade touch layer bonded on
  (two cables: the wide parallel display one and a small touch one with its own little board).
  Driving it from our own hardware needs a controller for the display, and a port of Parade's PIP
  protocol for touch (the GPL TTDL driver in reMarkable's published kernel shows it); harder than
  a Goodix GT911's simple registers.

## The architecture we'd aim for

- **Display device:** an e-paper panel, a touch controller, a PIR sensor, a microphone, and an
  nRF54LM20 SoC (the B variant if we want the wake word; the A otherwise). A battery.
- **Home Assistant side:** the existing add-on, reaching the device over Thread through a border
  router (Home Assistant's own OpenThread border router, or a Nest Wifi Pro), and over Bluetooth
  LE for bulk data and audio, through an nRF54LM20A on USB as a base station (or a Bluetooth
  proxy). The nRF54L runs Thread and Bluetooth LE concurrently (Nordic's multiprotocol support;
  to confirm for our exact combination).
- **Render on the add-on, draw on the device.** With Bluetooth LE's bandwidth, the add-on could
  render the screen (or the regions that changed) and send compressed images; the device only
  draws them and sends touches back. The firmware stays small (no Qt), and the layout stays in
  one place. This is the same split the E1003 idea in TODO.md needs. An 800 × 480 frame at 16
  greys is 192 KB raw, much less compressed.

## Radios

| | Thread | Bluetooth LE to a base station | Wi-Fi (ESP32-C6 class) |
|---|---|---|---|
| Push latency | ~1 s with CSL (scheduled listening) | ≤ the connection interval (e.g. 1 s, with peripheral latency to skip empty intervals) | instant while associated |
| Idle cost | tens of µA (*estimate*); nRF54LM20 ~3.8 µA polling every 9 s (Nordic's OpenThread table, via docs/power-budgets.md) | ~10–50 µA (*estimate*) | ESP32-C6 0.37 mA in auto light sleep at DTIM3, 0.17 mA at DTIM10; S3/C3 class 0.6–1.3 mA (*published*); more on a chatty LAN |
| Bulk transfer | slow: 250 kbit/s raw, ~20–50 kbit/s in practice | fast: 2M PHY, ~1 Mbit/s in practice | fastest, but ~150 mA while awake |
| Infrastructure | a Thread border router; mesh extends range | our own base station; one hop | the existing Wi-Fi |

- The nRF54LM20's radio draws about 3.3 mA receiving and 5 mA transmitting at 0 dBm, and the
  chip sleeps at 0.7–4.3 µA (*published*). Wi-Fi radios run at 100+ mA while active.
- Wi-Fi 6's Target Wake Time (TWT) would let an ESP32-C6 stay associated while sleeping for
  seconds at a time, but it needs the access point to support it; we found no measured C6 TWT
  figure.
- **Thread for changes, Bluetooth LE for bulk.** Thread carries "something changed" and small
  values, with no base station needed. Artwork and audio go over Bluetooth LE: a 600 KB image
  takes about 5 s at about 5 mA (~0.007 mAh, *estimate*), against 2–3 minutes and ~1 mAh over
  Thread, or a Wi-Fi wake (~0.02 mAh plus 0.05–0.1 mAh to associate).
- Nordic's proprietary 2.4 GHz mode (up to 4 Mbit/s) is the fastest and leanest, but we'd write
  both ends; Bluetooth LE gets close with standard stacks.

### ESP32-C6 or nRF54, for push in under 10 s

Both stay reachable the same way: a sleepy Thread device polls its parent every few seconds
(the parent holds messages in between), or a Bluetooth connection skips empty events with
peripheral latency. Each check is a few milliseconds of radio. Only the cost of a check and the
sleep between them differ (*estimate*, a ~5 ms check every 9 s; radio and sleep figures
*published*):

| | ESP32-C6 | nRF54LM20 |
|---|---|---|
| Radio receiving | 74 mA (802.15.4) | 3.3 mA |
| Asleep with RAM kept | 35–180 µA by datasheet configuration; 220 µA measured on one board | 1–4 µA |
| Deep sleep (the ESP32 reboots from it) | 7 µA; 17 µA measured on one board | 0.7–1 µA |
| Checks, averaged | ~50 µA (~5 ms at ~90 mA) | ~2 µA (~5 ms at ~4 mA) |
| **Staying reachable** | **~85–270 µA** | **~5–10 µA** |
| Whole device, PIR-gated touch, no voice | ~0.25–0.5 mA: ~6–11 months on 2000 mAh | ~0.12–0.25 mA: ~1–2 years |
| With an always-on wake word | ~5–8 mA (no NPU: the S3 runs it at tens of mA while there's sound) | ~0.4–0.6 mA |

- The link alone is 10–40× cheaper on the nRF54; the whole device about 2×, because the screen
  (~0.1–0.2 mA) costs the same on either. Both beat the week target by far.
- The ESP32-C6's sleep floor is most of its cost and depends on the board and firmware: measure
  it. Thread's scheduled listening (CSL, near-instant delivery cheaply) is well supported on
  Nordic's stack; whether the C6 supports it is unconfirmed.
- For a no-voice panel with push under 10 s, an ESP32-C6 is a fine choice at about half the
  battery life, with Espressif's tooling, ESPHome, and Wi-Fi for bulk downloads. The nRF54 is
  for the wake word, sub-second push, or the longest battery. The ESP32-H2 (Thread and
  Bluetooth only) would be the fairer comparison; not looked up yet.

## Touch, gated by presence

- The nRF54 has no controller for a full touch panel; an I²C capacitive controller (Goodix
  GT911 or FocalTech FT6336 class) does the scanning and raises an interrupt that wakes the
  nRF54. In their slow "monitor"/"gesture" scan, expect tens to low hundreds of µA for a full
  panel (*estimate*; the datasheets' figures to confirm; TI quotes 4–10 µA for small
  wake-on-touch button designs).
- **The touch controller is a big line item:** the GT911 datasheet gives Normal 8 mA, Green (idle
  scan) 3.3 mA, Doze 0.78 mA, Sleep 70–120 µA (*published*). Three hours a day of Green scanning
  is ~10 mAh a day, ~0.41 mA on average, in every design; even its Sleep mode isn't "about zero",
  so its supply should be switched off when nobody is near.
- **A PIR sensor turns touch on only when someone is near.** PIR modules such as Panasonic's
  EKMB series draw single-digit µA (from memory; to confirm). The touch controller can then
  hibernate until someone approaches. PIR sees movement, not someone standing still, but someone
  walking up to the panel is exactly when to wake. Cheap mmWave radars (the HLK-LD2410 class)
  draw tens of mA and don't suit a battery.
- The same signal can gate updates: with nobody around, skip clock and data redraws, and redraw
  when someone approaches. The cost is a visible refresh (about a second) as you walk up.
- The rM2 can't do this: there's no spare input for a sensor, and touch can't wake it.

## Voice: a wake word on the device

- **Two stages.** A microphone with built-in acoustic activity detection watches for sound
  alone (TDK T5838, PDM: about 20 µA, *published*; Vesper VM1010, analog piezo: about 10 µA,
  *published*). Only when there's sound does the nRF54 wake and run a keyword model on the
  nRF54LM20B's Axon NPU: about 4.5 ms per inference for the MLPerf Tiny DS-CNN keyword model,
  against about 70 ms on the CPU (*published*), at roughly 2.7–3.5 mA while it runs (a user's
  reading of the datasheet, unconfirmed).
- **Cost (*estimate*):** about 20 µA in a quiet room; about 1 mA while there's speech or a TV;
  over 4–6 hours of sound a day, about 0.2–0.3 mA on average, comparable to the screen updates.
- **After the wake word,** stream the audio over Bluetooth LE to the base station, compressed
  with LC3 (LE Audio's codec) at about 32 kbit/s, and hand it to Home Assistant's Assist
  pipeline, the way ESPHome and Wyoming voice satellites do. Replies as text on the screen;
  a speaker and amplifier cost far more than listening.

## Choosing the e-paper panel (2026-12-01)

What matters, in order:

The size is undecided between 7.5", 10.3" and 13.3". 10.3" comes first, because the E1003 (on
its way) is that size and the current layout fits it; the others stay open.

1. **Bonded capacitive touch.** Taps are how the dashboard is used; a loose overlay adds glare
   and a gap above the ink.
2. **Size, sharpness and greys.** At 10.3" and rM2 sharpness with 16 greys, the 800 × 600 design
   grid and the artwork carry over unchanged. A 7.5" panel means a new layout and 4 greys; 13.3"
   means a new layout and $400 or more.
3. **Price and stock, in ones.** We'll buy a few, not fifty.
4. **What it takes to drive.** A panel with its own controller on SPI goes straight to the
   nRF54; a parallel panel needs an IT8951 or an ESP32-S3 driver (see "Driving a parallel
   panel"). A Goodix touch controller has simple registers; Parade's PIP protocol takes a port.
5. **Energy per update and standby**, which sets the screen line in the budgets below.

| | ED103TC2 with touch (an rM2 replacement screen) | reTerminal E1003 | GDEP103TC2-FT11 | GDEY075T7-T01 |
|---|---|---|---|---|
| Size, greys | 10.3", 1872 × 1404, 16 | the same 10.3" class | 10.3", 1872 × 1404, 16 | 7.5", 800 × 480, 4 |
| Touch | Parade, bonded; its own small cable (8-pin, 0.5 mm: power, ground, I²C, interrupt, reset) | Goodix GT911 | Goodix GT9110H, plus a front light | Goodix GT911 |
| Drive | parallel: IT8951 board or ESP32-S3 (EPDiy) | IT8951 built in, on SPI | parallel: DEJA-TC103 (IT8951) | SPI, own controller (UC8179) |
| Price | **$70–100 on eBay or AliExpress** | $159.90, the whole device (battery, mic, S3) | $129.55 + $106.84 TCON; out of stock | not checked |
| For us | the cheapest 10.3" with bonded touch; the very panel the rM2 runs, whose waveform file we already have (for our own use) | owned; the prototype | Goodix touch and a front light, if stock returns | simplest build, smallest screen |

- **If our own build is 10.3", the ED103TC2 replacement screen is the pick.** It costs about half the
  FT11 and its board, ships in ones, and is the panel the dashboard already looks right on. What
  it costs us: a parallel driver (an IT8951 board, or an S3 on an EPDiy-style board, which also
  needs the waveform), and a port of Parade's PIP protocol for touch (reMarkable's published GPL
  kernel has the driver; registers and power modes are to check against the GT911's).
- **Check a listing before buying:** the touch version has the second, small touch cable. Some
  "ED103TC2" listings are the bare panel, or carry a Wacom EMR sheet, which senses only the pen.
- **Prototype on the E1003 first** (on its way): same panel class, IT8951 and GT911 already wired.
  Its numbers decide whether the IT8951 or an S3 drives the ED103TC2.
- **7.5" and 13.3" stay open.** The 7.5" GDEY075T7-T01 is the simplest build, with nothing between
  panel and nRF54; 13.3" is the biggest and costs $400 or more with touch (see the panel notes
  below).

## Panels with capacitive touch (7–13")

An nRF54 has SPI, I²C and GPIO, but no parallel e-paper interface, and 512 KB of RAM. So a
panel either has its own controller on SPI, or needs a timing-controller (TCON) board between
them. Looked up 2026-12-01; no power figures could be read for any of them (the spec PDFs
refused downloads), so their energy per update and standby draw are still open.

| | Good Display GDEY075T7-T01 | Good Display GDEP103TC2-FT11 | Good Display GDEP133UT3-T |
|---|---|---|---|
| Size, resolution | 7.5", 800 × 480 | 10.3", 1872 × 1404 (227 dpi): the rM2's panel class | 13.3", 1600 × 1200 |
| Greys | 4 | 16 (E Ink Carta 1000) | 16 |
| Interface to the nRF54 | SPI, own controller (UltraChip UC8179) | parallel (TTL): needs the DEJA-TC103 TCON board (IT8951), which takes SPI at up to 20 MHz on a 14-pin FPC | parallel: needs a TCON (the DEJA-TC103 lists the 13.3" GDEP133UT3; the -T variant isn't stated) |
| Touch | Goodix GT911, I²C + interrupt, 5 points | Goodix GT9110H, 3.3 V (bus not stated) | GT911 datasheet listed (controller not stated) |
| Refresh (published) | ~1.5 s fast, ~3 s full | at 25 °C: GC and GL (full, 16 greys) 450 ms, DU (partial) 220 ms, A2 (fast partial) 120 ms | ~1 s full |
| Extras | — | front light, 18 LEDs on 27 V, warm and cool | — |
| Price, stock (buy-lcd.com) | price not checked; one retailer showed it sold out | $129.55 panel + $106.84 TCON board; both 0 in stock | no listing found; likely the most expensive |
| Fit | simplest: nothing between it and the nRF54; Zephyr has a UC8179-family driver; but 4 greys and a new 800 × 480 layout (TODO.md: "7.3" layout") | the current 800 × 600 design grid and 16-grey artwork carry over; the TCON adds cost, power and parts | bigger than the brief; same TCON question as the 10.3" |

- **GDEP103TC2-FT11 power (*published*, spec section 6.2, read 2026-12-01):** panel power while
  updating 379.77 mW typical, 5525.15 mW max (content-dependent); standby 1.22 mW max; logic
  3.3 V at 3.6 mA typical (9.1 max); drive rails the TCON must make: source ±15 V, gate +28 V and
  −20 V. The panel shows 2–16 greys "depending on the display controller and the associated
  waveform file". Front light 27 V; touch 3.3 V, GT9110H. 1.93 mm thick with both bonded; 110 g.
  - *Estimate* per update, panel only at typical power from a 3.7 V cell, before the PMIC's
    losses and the IT8951's own draw: full GC (450 ms) ~13 µAh; partial DU (220 ms) ~6 µAh;
    fast A2 (120 ms) ~3.4 µAh; worst case (max power, 450 ms) ~0.19 mAh.
  - A clock redraw every minute in DU is ~9 mAh a day, ~0.35 mA for the panel alone: more than
    the smaller-panel screen line in the budget below. Every 2–5 minutes, or PIR gating, brings it
    down.
  - Standby has to be power-gated: left powered, 1.22 mW is ~0.33 mA, as much as the whole radio
    budget. Switch off the rails and the panel between updates (the image stays); the E1003 must
    do the same to reach its 6 months.
- **The 10.3" also comes plain:** the GDEP103TC2 is the same panel (active area 157.25 ×
  209.66 mm) without touch or front light, with both offered as customisations. The
  GDEP103TC2-FT11, GDEP103TC2 and DEJA-TC103 spec PDFs hold the electrical figures; their links
  refuse automated downloads (HTTP 403); the FT11's opens in Good Display's online viewer, which
  is where the figures above come from. The DEJA-TC103's (the IT8951 board: its draw while
  updating and switched off) is still to read.
- **The TCON's power is the open question for the 10.3" and 13.3".** The DEJA-TC103 is
  "powered via USB-C"; for a battery we'd feed it from our own regulator and either switch it
  off between updates (it then loses its frame, so each update re-sends the image: about
  1.3 MB at 16 greys, ~0.5 s at 20 MHz, streamed from the radio or external flash, since it
  won't fit the nRF54's RAM) or keep the IT8951 in its sleep mode, at a cost no page states.
- **A first prototype on the GDEY075T7-T01** proves the radio, touch, PIR and power design with
  nothing between the panel and the nRF54. Then decide whether the 10.3" panel's greys and
  layout match are worth the TCON's power and parts.
- **Where to get a 10.3" touch panel with its TCON (checked 2026-12-01):** buy-lcd's
  GDEP103TC2-FT11 is out of stock, and with the DEJA-TC103 it would be about $236. A second
  reTerminal E1003 ($159.90) is cheaper and includes the touch panel, the IT8951 controller, a
  3000 mAh battery and a microphone. Alibaba lists the FT11 at $73.50–117 but with a minimum
  order of 50; Good Display also sells samples directly. Bare ED103TC2 panels (~$60–105) have no
  touch or front light; the rM2 replacement version with Parade touch bonded on is $70–100 on
  eBay or AliExpress (see "Choosing the e-paper panel"), and Waveshare's 10.3" HAT (~$198, IT8951) has no
  touch.
- **13.3" with touch costs $400 or more everywhere:** the GDEP133UT3-FL (front light) is end of
  life at $399 plus $118 shipping; Waveshare's 13.3" black and white (1600 × 1200) is ~$365 raw
  or ~$403 with its IT8951 HAT, without touch; 13.3" colour panels (Spectra 6, ACeP, ~$250) have
  no touch and refresh far too slowly; Good Display offers touch on its Spectra 6 GDEP133C02 on
  request. Not worth it for now.
- Waveshare has no 7.5" or larger panel with touch (its touch e-paper stops at 2.9"), and Good
  Display's larger SPI panels (10.2" GDEM102T91, 13.3" GDEM133T91) have no touch.

**Other panels around 10" (checked 2026-12-01).** None has bonded touch you can buy in ones:

| Panel | Size, resolution | Interface | Touch | Notes |
|---|---|---|---|---|
| Good Display GDEM102T91 | 10.2", 960 × 640 (~113 dpi) | SPI, own controller (SSD1677): straight from the nRF54 | none | the most direct big panel; about half the rM2's sharpness, black and white with few greys; the GDEQ102T90 it replaces is end of life |
| E Ink ED097TC2 | 9.7", 1200 × 825, 16 greys | parallel: needs an IT8951 (Waveshare's 9.7" HAT, ~$158) | no reliable module found | Newegg "touch" listings ($118, $224) are labelled as LCDs and look doubtful |
| Pervasive Displays 9.7" / 12" iTC | ~121 dpi | SPI, with their EXT3 kit | an optional EXT3 touch board exists; fit at these sizes unconfirmed | industrial supplier, good documentation; low resolution, mostly tri-colour at large sizes |
| E Ink Kaleido 3, 10.3" colour | 10.3" | — | — | listed by E Ink; no module found for sale |

A generic 10.1" GT911 capacitive overlay (made for 10.1" LCDs, cheap and common) on the
GDEM102T91 would give SPI display plus I²C touch, all direct to the nRF54, with no TCON. But the
overlays are 16:10 against the panel's 3:2, and a loose overlay adds glare and a gap above the
e-paper that e-readers avoid by bonding. For about 10" with bonded touch and rM2 sharpness, the
10.3" panels above (the E1003, or a GDEP103TC2-FT11 sample) remain the choice.

## The reTerminal E1003 as a prototype

From Seeed's wiki and product page (its ESPHome example names the controllers); $159.90.

- **Panel:** 10.3", 1404 × 1872, 16 greys, "integrated T-CON" (the IT8951) on SPI (GPIO 7, 8, 9);
  about 3 s full refresh, partial refresh supported.
- **Touch:** Goodix GT911 on the I²C bus (GPIO 19, 20), interrupt on GPIO 2, reset on GPIO 48.
- **Also on board:** a PDM microphone ("reserved for voice interaction"), a buzzer (GPIO 45),
  three buttons (GPIO 3, 4, 5; GPIO 3 wakes it from deep sleep), an SHT4x temperature and
  humidity sensor, probably a PCF8563 RTC (unconfirmed), microSD, a status LED.
- **Expansion header J2:** 3.3 V, GND, GPIO 47, GPIO 6, and the I²C pair. GPIO 6 is one of the
  ESP32-S3's RTC pins, so it can wake it from deep sleep: the PIR goes there.
- **Processor and radio:** ESP32-S3, 8 MB PSRAM, 32 MB flash; 2.4 GHz Wi-Fi and Bluetooth 5.
  No 802.15.4, so no Thread on its own.
- **Battery:** 3000 mAh, "up to 6 months … under a once-per-day refresh". That bounds its
  sleeping draw, IT8951 included, at about 0.7 mA on average, so the controller must be switched
  off or deeply asleep between updates: encouraging for the 10.3"-plus-TCON question. No
  currents are published.
- **Software:** Seeed's SenseCraft firmware by default; Arduino/PlatformIO; ESPHome 2026.7.0 or
  later has its display driver (`it8951`, model `seeed-reterminal-e1003`); ESPHome's
  microWakeWord runs on the ESP32-S3.

What to prototype on it:

| Experiment | How | What it proves or measures |
|---|---|---|
| Thin client | firmware that draws the rectangles the add-on sends and reports touches | the render-on-add-on split; latency; energy per refresh, IT8951 included |
| PIR-gated touch | a PIR on J2 (GPIO 6) as a deep-sleep wake source; the GT911 asleep until then | touch and redraws only when someone is near |
| Wake word | microWakeWord + the PDM mic, as a Home Assistant voice satellite | the voice flow end to end (not the power: the S3 listening draws tens of mA) |
| Bluetooth bulk transfer | images over Bluetooth 5 to a base station | throughput and energy against Wi-Fi |
| Thread push | an nRF54 dev board on J2 as a radio co-processor (Thread/Bluetooth), waking the S3 on GPIO 6 when a change arrives | the push path on the real panel, with the S3 asleep |

### Intermediate prototype: the E1003 plus an ESP32-H2 dev board (plan, 2026-12-01)

A step toward the custom board using parts on hand: the H2 (802.15.4 Thread and Bluetooth, no
Wi-Fi) as the always-on side, the E1003's S3 as the panel host.

| Part | Role |
|---|---|
| ESP32-H2 (always on) | Thread sleepy end device; the PIR's input; wakes the S3 |
| E1003's ESP32-S3 | woken by the H2 or by touch; drives the IT8951 over SPI; uses its own Wi-Fi only for big downloads (the daily art) |
| IT8951 | switched off between updates (the E1003 already does this), or kept in its Sleep mode while someone is near |
| GT911 | its interrupt is on the S3's GPIO 2, a deep-sleep wake pin; scanning only while someone is near |

- **Wiring (J2):** 3.3 V and GND; GPIO 6 as the H2's wake line to the S3 (an RTC pin, so it wakes
  deep sleep); the shared I²C pair (GPIO 19/20) or GPIO 47 for data. The PIR goes on the H2:
  GPIO 47 can't wake the S3.
- **Data paths:** small updates (the clock, a changed card at 1 bit) over Thread and I²C; full-screen
  art over the S3's Wi-Fi.
- **Hybrid mode:** when the PIR sees someone, the H2 wakes the S3; while they're near, the S3 keeps
  the IT8951 in its memory-kept Sleep and the GT911 scanning, so a tap shows in ~0.3–0.4 s. When
  the PIR goes quiet, everything goes back to sleep and the H2 stays reachable alone.
- **Expected power** (`tools/power_budget.py`, rows "E1003 + H2"; *estimates*): asleep and nobody
  near ~90 µA (the H2's floor ~63 µA is unpublished, plus ~14 µA E1003 deep sleep); per update
  ~45 µAh with the IT8951 off (it boots, ~0.3 s, and redraws at GC16 length) or ~21 µAh warm.
  S1 / S2 / S3: 3.54 / 1.37 / 1.02 mA with the IT8951 always off (35 days / 3.0 / 4.0 months);
  3.42 / 1.40 / 0.91 mA as the hybrid (37 days / 89 days / 4.5 months). Without the GT911's scanning
  the hybrid's S3 is 0.49 mA, ~8 months.
- **Touch latency:** while someone is near, first frame 35–50 ms, done 300–370 ms; with everything
  asleep a tap wakes the S3, which starts the IT8951: first frame ~0.45–0.7 s, done ~1–1.3 s.
- **What it measures for the real design:** the IT8951's Sleep current and start-up time; a DU after
  a cold start; the S3's light sleep with PSRAM; the GT911's real scan current; a real Thread
  sleepy-end-device average (from the H2). These are the unknowns that decide between every row
  of the budget table.

**Taking it apart for an nRF54:** possible, but the IT8951 and the GT911 are most likely on the
E1003's own main board next to the ESP32-S3, not on the panel. An nRF54 would have to take over
their SPI and I²C lines (ESP32 held in reset, wires to test points; J2 doesn't carry SPI). Seeed
calls the device open source: find its schematics before opening it. The co-processor route on
J2 gets most of the learning without a soldering iron.

## Driving a parallel panel: what it takes

The rM2's panel (and the GDEP103TC2 family) has no controller of its own. During an update
something must re-send 2 bits per pixel (push black, push white, or leave alone) for every pixel
on every frame: ~657 KB a frame at 1872 × 1404, at roughly 50–85 frames a second (the waveforms
are tuned to the frame time), for ~10–60 frames per 16-grey change: ~30–55 MB/s on an 8- or
16-bit bus (bus width to confirm). Each pixel's drive per frame is a waveform lookup on its old
and new grey (and the temperature), so the controller needs both images (~2.6 MB at 4 bits).

- **An nRF54LM20 alone can't:** 512 KB of RAM, no parallel display peripheral, and software
  GPIO is far short of the bus rate. The add-on could precompute the drive data (it knows old and
  new), but the bytes still have to reach the panel at the bus rate: too much to stream over a
  1–2 Mbit/s radio or to hold (6–40 MB per update). Even a clock-sized partial update needs
  ~10 MB/s, because each changed row clocks in a full 1872-pixel line. RRAM (2 MB) won't serve as
  a framebuffer: slow writes and limited endurance, and the bus problem remains.
- **So a panel driver is unavoidable** for a raw parallel panel; the single-chip alternative is an
  SPI panel with its own controller (the 7.5" GDEY075T7, the 10.2" GDEM102T91), where the nRF54
  sends one image (48–150 KB) and everything sleeps.

| | ESP32-S3 drives it (EPDiy-style) + nRF54 | IT8951 controller board + nRF54LM20 |
|---|---|---|
| Parts | S3 module with 8 MB PSRAM ~$4–6, a power chip (TPS65185 or SY7636A); ~$15–20; EPDiy is a reference design | DEJA-TC103 ~$107 off the shelf; your own IT8951 board means a BGA, SDRAM, flash and a power chip, ~$25–40 |
| Power during an update | panel ~380 mW typ. + S3 at full speed ~0.2–0.4 W (*estimate*) | panel + the IT8951 (unknown; also a processor with SDRAM) |
| Between updates | both switched off; the add-on sends the region's old and new pixels, since a switched-off S3 forgets the old image | switched off; the image is re-sent after power-up |
| Effort, quality | the panel's waveform file needed (the rM2 has one); two processors, two firmwares | works out of the box with the panel's waveform; one well-documented SPI protocol |

Prototype on the IT8951 route (the E1003 is one; a DEJA-TC103 drives an rM2 replacement panel
with no driver work). For a product, the ESP32-S3 route wins on cost and flexibility at about the
same power, if we own the panel driving. Measure the IT8951's update energy on the E1003 first.

**What we want:** fast-ish response to touch (a tap starts a visible update within a few hundred
ms) while sleeping at µA: a slow always-on side for Thread, touch, the PIR and background work, and
a fast side powered only to compute and clock out updates.

### Which chip drives the panel (research, 2026-12-01)

Full report, with every figure tagged verified / derived / unverified and sourced:
[`epd-controller-research.md`](epd-controller-research.md). The main findings:

- **The bus is easy for any chip with a parallel RGB (DPI) display controller.** The panel's bus
  is 16 bits wide: 234 words a line, 657,072 bytes a frame, 55.9 MB/s at 85 Hz. The rM2 drives it
  from a plain LCD controller at 34.7–40 MHz; the STM32U5G9's LTDC is rated to 100 MHz.
- **The hard part is the per-pixel waveform lookup for full-screen 16-grey updates:** 223 million
  lookups a second at 85 Hz, beyond any microcontroller here (EPDiy runs this resolution at about
  32 Hz on an ESP32-S3; the rM2 uses two 1 GHz Cortex-A7s).
- **Dashboard content mostly avoids it.** Unchanged pixels cost no compute, and a 1-bit DU update
  replays one precomputed frame. Full-screen 16-grey art (GC16: 46 phases, a 30 MB stream) needs
  on-device precompute into PSRAM (~3–6 s on an M33, *estimate*) or a slower frame rate. Keeping
  the UI 1-bit and confining greys to an art rectangle removes most of the cost.
- **Touch latency is set by the panel's power rails, not the processor:** first frame ~20–35 ms
  after a tap, a DU update complete ~250–330 ms after it (*derived*), provided the new pixels are
  already on the device: Thread is too slow to fetch them on demand.

| Rank | Design | Why | Main risk |
|---|---|---|---|
| 1 | nRF54LM20 (always on) + STM32U5G9 (LTDC) | 8.25 µA in Stop 3 with all 3 MB retained; wakes in 0.03–0.13 ms; ~10 mW at 160 MHz; LQFP; ~$13–15 | LTDC as an EPD controller is unproven; 16-grey old + new images plus a frame don't fit 3 MB, so art needs PSRAM |
| 2 | nRF54LM20 + Ambiq Apollo510 (DPI-2) | Cortex-M55 with Helium for the lookups; 3.75 MB; 57 µW with all RAM retained | BGA only; small community; unproven; wake latency not found |
| 3 | nRF54LM20 + NXP i.MX RT700 / RT595 (LCDIF) | most RAM (5–7.5 MB); ~0.1 ms wake | external flash and PMIC; BGA; 50–125 µA retained; its sense domain duplicates the nRF54 |
| 4 | nRF54LM20 + ESP32-S3 (EPDiy), power-gated | the only proven open path at this resolution (though the ED103TC2 isn't in EPDiy's list); cheapest | 66–88 mA active; cold boot hurts touch latency; frame state lost when gated |
| 5 | nRF54LM20 + IT8951 board, power-gated | proven waveform engine | ~0.1 W standby unless gated (*unverified*) |
| 6 | NXP i.MX 8ULP | a real hardware EPDC (LPAV domain, 16-bit source bus, NXP BSP driver) and an always-on M33 | Linux, LPDDR4, PMIC, 0.4–0.5 mm BGA; 0.77 mW suspended, 453 mW during an E Ink page flip (EVK); proven only on a 6" panel; no radio; EVK ~$770 |
| 7 | nRF54H20 alone | Thread and Bluetooth on chip; 320 MHz cores | 1 MB RAM (~760 KB usable), no parallel peripheral, no GPIO port wider than 14 pins; at best ~25–30 Hz 1-bit bit-banged (*estimate*) |

Ruled out: Apollo4 Blue Plus and Apollo510B (no parallel RGB output), RP2350 (57–166 µA asleep,
520 KB), Alif E3 (bulk SRAM not retained in sleep), an FPGA (building our own IT8951).

**Two chips, not one:** no single chip combines a radio, µA sleep with its state kept, a parallel
display output and enough RAM. **Next step:** prove LTDC timing on an STM32U5G9J-DK2 with a logic
analyser before any board design, and get the ED103TC2's own spec to confirm the pin table (the
report's pinout comes from its sibling, the ES103TC1).

## The ESP32 path: a panel driver plus a C6/C5 for connectivity (plan, 2026-12-01)

For ease of development and cost, an all-Espressif design: one chip drives the panel, a second
keeps the link (Thread, Wi-Fi 6, Bluetooth) and is always on. Same toolchain (ESP-IDF, ESPHome)
on both. Espressif uses this split itself: its Thread border router pairs an S3 with an H2, and its
P4 boards pair the P4 with a C6 over SDIO (ESP-Hosted).

**The chips** (*published* unless marked):

| | Role | What matters |
|---|---|---|
| ESP32-S3 | panel driver | LCD_CAM parallel output (8/16-bit) with DMA; octal PSRAM (8 MB+); two 240 MHz cores with vector instructions; EPDiy v7 is built on it and drives 1872 × 1404 panels at ~32 Hz frames. Deep sleep ~7 µA; light sleep 240 µA in the datasheet, ~700 µA reported on a board with PSRAM kept (forum, anecdotal); powering the CPU down in light sleep saves ~650 µA |
| ESP32-P4 | panel driver | two 400 MHz RISC-V cores plus a low-power core; parallel RGB and MIPI DSI; a pixel-processing accelerator and 2D DMA; 16 or 32 MB PSRAM in the package; no radio. Sleep currents not found; EPDiy support not found (a port) |
| ESP32-C6 | connectivity | 2.4 GHz Wi-Fi 6 (with Target Wake Time), Bluetooth 5, Thread; 512 KB SRAM, no PSRAM (from memory); light sleep 35–180 µA (datasheet configurations), 220 µA measured on one board |
| ESP32-C5 | connectivity | dual-band (2.4 and 5 GHz) Wi-Fi 6, Bluetooth 5, Thread 1.4; 384 KB SRAM plus PSRAM support (up to 16 MB per Zephyr's notes); newer, less mature software. Light-sleep floor 60–250 µA, 2–4× the C6's (docs/power-budgets.md) |

The panel side here is the rM2's (ED103TC2 class, 1872 × 1404, 16-bit bus); the old image is
1.3 MB at 4 bits, 329 KB at 1 bit.

### Variation A: the driver keeps its RAM and reacts at once

- **Driver (S3 or P4) in light sleep, PSRAM kept:** it holds what's on screen (the old image the
  waveform needs) and "pressed" versions of the tap targets, sent ahead by the add-on with each
  page.
- **Touch goes to the driver.** The touch interrupt wakes it in about a millisecond; it draws the
  pressed state from PSRAM at once (DU: first frame ~20–35 ms after the tap, done in ~0.3 s), then
  tells the C5/C6, which forwards the tap to the add-on.
- **Updates:** the C5/C6 receives compressed changed regions over Thread or Wi-Fi and passes them
  to the driver over SPI; the driver composes them onto its copy and draws.
- **Power (*estimate*):** the driver's light sleep dominates, ~0.25–0.7 mA for the S3 (P4 unknown,
  probably more), plus the C5/C6 staying reachable ~0.1–0.3 mA, plus the screen. ~0.5–1.2 mA:
  roughly 3–8 months on 3000 mAh.

### Variation B: the driver is a dumb engine; the C5/C6 is the brain

- **Driver (S3, P4 or an IT8951) switched off between updates** (S3 deep sleep at ~7 µA, or
  power-gated).
- **The C5/C6 holds the screen state and handles touch.** It keeps the current image (or the
  regions it manages) and composes local changes itself: a pressed button, the clock. The add-on
  still renders the pages.
- **Updates:** the C5/C6 powers the driver up, sends the region's old and new pixels over SPI
  (the full screen is ~0.15–0.3 s at 40–80 MHz), the driver draws and goes back off. With an
  IT8951 the driver keeps its own copy and the C5/C6 sends only the new pixels, but it boots from
  scratch each time (boot time unknown).
- **Touch latency** adds the driver's start-up: tens to a few hundred ms for an S3 from deep
  sleep (*estimate*; a deep-sleep wake stub can shorten it), unknown for an IT8951.
- **Power (*estimate*):** only the C5/C6 stays on, ~0.1–0.3 mA plus the screen and each
  start-up: roughly 6–12 months on 3000 mAh.
- **The C5 fits this better than the C6:** with PSRAM it can keep the whole 4-bit screen (1.3 MB)
  and compose anywhere on it. The C6's 512 KB holds a 1-bit copy (329 KB) at most, so with a C6
  the add-on would resend old pixels with each region, or an IT8951 keeps the image.

### The four pairings

| | Variation A (instant touch) | Variation B (dumb driver) | Notes |
|---|---|---|---|
| **S3 + C6** | good: EPDiy-proven driver, mature C6 | weak: the C6 can't hold the screen; the add-on resends old pixels, or use an IT8951 | the safest start |
| **S3 + C5** | good | good: the C5 keeps the screen in PSRAM | dual-band Wi-Fi (5 GHz is quieter); C5 software is newer |
| **P4 + C6** | strongest driver: faster lookups, 16–32 MB PSRAM, so full-screen 16-grey art at native frame rates is likelier | possible, but a P4 is a lot of chip to keep switching on and off | Espressif's standard pairing (ESP-Hosted over SDIO); EPDiy port needed; sleep current unknown |
| **P4 + C5** | as P4 + C6, plus dual-band | as above | the most capable, the least proven; the C5's PSRAM is redundant beside the P4's |

**Leaning:** S3 + C5 covers both variations, and the firmware can start as B (lowest power) and
move to A if the S3's start-up makes taps feel slow. S3 + C6 is the safest if the C5's software
proves immature (with an IT8951, or the add-on resending old pixels, for B). The P4 only if 16-grey
art at native speed matters more than sleep current.

**On the E1003 now:** it is an S3 plus an IT8951, so it already prototypes variation B, with the S3
standing in for the C5/C6 brain; a C6 dev board on J2 adds Thread. Measure there: the S3's light
sleep with PSRAM kept (variation A's floor), its start-up time from deep sleep to the first SPI
command, and the IT8951's power-up time and energy per update. Variation A's direct driving needs
a bare ED103TC2 (an rM2 replacement panel) and an EPDiy v7 board.

## Power budgets for every design (research, 2026-12-01)

Full report, with every figure tagged and sourced: [`power-budgets.md`](power-budgets.md); the
model behind every table: [`tools/power_budget.py`](../tools/power_budget.py) (change a constant,
rerun). Scenarios: **S1** clock redrawn every minute + 100 data updates + 1 art change + 30 touches
a day; **S2** the clock every 5 minutes, otherwise the same; **S3** redraws only while the PIR sees
someone (3 h a day), 1 art change, 30 touches. Every custom row includes 0.41 mA for a GT911
scanning 3 h a day. Average current and life on 3000 mAh:

| Design | S1 | S2 | S3 |
|---|---|---|---|
| ESP A: S3 + C6 (S3 light sleep, PSRAM kept) | 2.78 mA, 45 d | 1.60 mA, 78 d | 1.41 mA, 89 d |
| ESP A: P4 + C6 | 2.66 mA, 47 d | 1.38 mA, 3.0 mo | 1.18 mA, 3.5 mo |
| ESP B: S3 + C6 (S3 deep sleep) | 2.40 mA, 52 d | 1.08 mA, 3.8 mo | 0.86 mA, 4.8 mo |
| ESP B: P4 + C6 | 2.62 mA, 48 d | 1.14 mA, 3.6 mo | 0.90 mA, 4.6 mo |
| ESP B: IT8951 switched off + C6 | 2.83 mA, 44 d | 1.18 mA, 3.5 mo | 0.91 mA, 4.5 mo |
| ESP hybrid: S3 + C6 (A while someone is near, B otherwise) | 2.44 mA, 51 d | 1.14 mA, 3.6 mo | 0.90 mA, 4.5 mo |
| nRF54LM20 + STM32U5G9 | 1.31 mA, 3.1 mo | 0.68 mA, 6.0 mo | 0.58 mA, 7.0 mo |
| nRF54LM20A/B + IT8951 asleep, memory kept | 2.09 mA, 60 d | 1.26 mA, 3.3 mo | 1.12 mA, 3.7 mo |
| nRF54LM20A/B + IT8951 switched off | 2.66 mA, 47 d | 1.06 mA, 3.9 mo | 0.80 mA, 5.1 mo |
| nRF54LM20A/B + IT8951 hybrid (asleep while near, off otherwise) | 2.55 mA, 49 d | 1.05 mA, 3.9 mo | 0.69 mA, 5.9 mo |
| nRF54H20 + IT8951: asleep / off / hybrid | 2.12 / 2.70 / 2.59 mA | 1.29 / 1.09 / 1.08 mA | 1.15 / 0.83 / 0.72 mA |
| E1003 + ESP32-H2: S3 deep sleep, IT8951 off (intermediate prototype) | 3.54 mA, 35 d | 1.37 mA, 3.0 mo | 1.02 mA, 4.0 mo |
| E1003 + ESP32-H2 hybrid: S3 and IT8951 ready while near, off otherwise | 3.42 mA, 37 d | 1.40 mA, 89 d | 0.91 mA, 4.5 mo |
| rM2 today | 119 mA, 25 h | | |
| rM2 with suspend | 7.6 mA, 16 d | 4.0 mA, 31 d | no sensor input; 3.2 mA, 40 d with no clock |

- A C5 instead of a C6 adds ~0.05 mA, or ~0.15 mA where its PSRAM holds the screen. The LM20B
  is electrically the LM20A; its wake word is an optional +0.02–0.3 mA. Without the touch
  controller's line, S3 drops to 0.17 mA (nRF54LM20 + STM32U5G9, ~24 months), 0.28 mA (nRF54LM20
  + IT8951 hybrid), 0.45 mA (ESP B, S3 + C6). Battery self-discharge (~82 µA at 2 %/month) isn't
  in the tables.
- **What dominates:** the number of updates (a DU costs ~12 µAh in the panel alone; a clock every
  minute is ~19.5 mAh a day, ~0.8 mA, before the driver: S1 is 1.7–2.5× S2 everywhere); the touch
  controller's scanning; a driver that keeps its memory (S3 light sleep + octal PSRAM 380 µA by
  datasheet, 0.7–1.3 mA on real boards; P4 ~75 µA + ~0.1 mA + PSRAM; the IT8951's sleep is
  unpublished, 0.5 mA assumed); the driver's own energy per update (S3/P4 12–18 µAh, as much as the
  panel; a warm IT8951 ~5 µAh; the STM32U5G9 under 1 µAh). The radio never dominates: the C6
  ~90 µA to stay reachable on Thread, the nRF54LM20 ~3.8 µA, the nRF54H20 ~33 µA (*unverified*).
- **IT8951 start-up:** no published figure. Drivers wait 100–300 ms after reset and then poll its
  ready line (Waveshare 200 ms, M5EPD 100 ms, ESPHome 300 ms, Zephyr 150 ms with a 5 s timeout);
  0.3 s assumed. Waking from its Sleep mode is a SYS_RUN command plus ~10 ms, with registers and
  SDRAM kept. Switched off, it also forgets what's on the glass, so a GC16-length drive was
  budgeted per update. Touch latency (first frame / done): asleep 35–50 / 300–370 ms; switched off
  200–400 / 750–1000 ms. The E1003 switches it off (enable GPIOs 21 and 11, held low in deep sleep).
- **The unknowns that move the answer most:** the IT8951's Sleep current (it decides asleep versus
  switched off; break-even ~1.1 / 0.30 / 0.18 mA for S1 / S2 / S3); whether a cold IT8951 can do a
  DU without re-driving the old image (0.14–0.85 mA in the switched-off rows); the panel's energy
  for a small-region DU (4–25 µAh); the touch controller's scan current; the S3's real light sleep
  with PSRAM.
- **Measure first on the E1003:** enable-to-ready time; board current after the IT8951's SLEEP and
  STANDBY commands; charge per DU and GC16, from Sleep and from off; a DU after a cold start
  (leftover pixels?); the S3's light sleep with PSRAM; the GT911's mode currents.
- Not found: Espressif's Thread sleepy-device or Wi-Fi 6 TWT averages (CSL exists as
  `CONFIG_OPENTHREAD_CSL_ENABLE`, unproven); measured E1003 currents beyond Seeed's ~14 µA deep
  sleep for the E series; the nRF54H20's datasheet currents; EPDiy on the P4 (the maintainer
  declined, issue #430).

## Power budget (*estimate*)

*Superseded by "Power budgets for every design" above: this first sketch left out the touch
controller's scanning (~0.41 mA for 3 h a day) and under-counted screen updates (~12 µAh per DU
at 10.3").*

| Part | Average |
|---|---|
| nRF54 asleep | ~4 µA |
| Thread (CSL) or Bluetooth LE link, idle | ~10–50 µA |
| PIR | single-digit µA |
| Touch controller, hibernating until presence | ~0 most of the day |
| Microphone in activity detection | ~20 µA |
| Wake word during sound (4–6 h a day) | ~0.2–0.3 mA |
| Screen updates (clock each minute plus changes; less with PIR gating) | ~0.1–0.2 mA |
| **Total** | **roughly 0.3–0.6 mA**, under 0.3 mA without voice |

A 2000–3000 mAh battery would then last several months, against a day on the rM2 today.

## Open questions

- The suspended rM2's real draw (the 1-hour test), and whether the rM2 is worth a suspend mode
  while custom hardware is built.
- Which panel (see "Panels with capacitive touch"), and its energy per partial and full update,
  which sets the screen line above; for the 10.3" and 13.3", the DEJA-TC103 board's supply,
  sleep current and whether it can be powered from the battery side. Good Display's spec
  downloads (GDEP103TC2-FT11, GDEP133UT3-T) and the DEJA-TC103 PDF would answer these; they
  couldn't be fetched automatically.
- Thread and Bluetooth LE concurrently on one nRF54LM20, and the stack (nRF Connect SDK).
- Render-on-add-on: image format, compression and how changed regions are found.
- Whether a Nest Wifi Pro or Home Assistant's own border router is the Thread path, and how the
  add-on talks to a Thread device (CoAP/UDP over IPv6, or Matter).
- Measured currents for the touch controller in monitor mode, the PIR, and the microphone in
  activity detection, from datasheets and then the bench.

## Sources

- Espressif, Low Power Mode in Wi-Fi Scenarios: [ESP32-C3](https://docs.espressif.com/projects/esp-idf/en/v5.5/esp32c3/api-guides/low-power-mode/low-power-mode-wifi.html), [ESP32-S3](https://docs.espressif.com/projects/esp-idf/en/v5.5/esp32s3/api-guides/low-power-mode/low-power-mode-wifi.html), [ESP32-C6](https://docs.espressif.com/projects/esp-idf/en/latest/esp32c6/api-guides/low-power-mode/low-power-mode-wifi.html); [ESP32-C6 datasheet](https://www.espressif.com/sites/default/files/documentation/esp32-c6_datasheet_en.pdf)
- [Hackaday.io: ESP32 light-sleep measurements](https://hackaday.io/project/191398/log/223940); [esp32.com: Wi-Fi 6 weather station](https://esp32.com/viewtopic.php?p=114885)
- [CYW43455 datasheet (mirror)](https://www.radiolocman.com/datasheet/pdf.html?di=173719)
- Nordic: [nRF54LM20A](https://www.nordicsemi.com/Products/nRF54LM20A), [nRF54LM20B](https://www.nordicsemi.com/Products/nRF54LM20B?lang=en), [nRF54LM20 key features](https://docs.nordicsemi.com/r/bundle/ps_nrf54lm20a/page/keyfeatures_html5.html), [electrical specifications](https://docs.nordicsemi.com/r/bundle/ps_nrf54lm20a/page/elspec.html-unique_703450561), [nRF54L15 key features](https://docs.nordicsemi.com/r/bundle/ps_nrf54l15/page/keyfeatures_html5.html)
- Axon NPU: [Nordic blog](https://devzone.nordicsemi.com/nordic/nordic-blog/b/blog/posts/meet-the-axon-npu), [DevZone performance thread](https://devzone.nordicsemi.com/f/nordic-q-a/127431/nrf54lm20b-axon-npu-performance-specs), [CNX Software](https://www.cnx-software.com/2026/01/07/nordic-semi-nrf54lm20b-wireless-soc-integrates-128-mhz-axon-npu-for-edge-ai-workloads/)
- Touch: [GT911 datasheet](https://files.waveshare.com/wiki/common/GT911_Datasheet.pdf), [FT6336G](https://crystalfontz.com/controllers/FocalTech/FT6336G/455), [TI wake-on-touch consumption](https://e2e.ti.com/cfs-file/__key/communityserver-discussions-components-files/166/Wake-on-touch-Comsumption.pdf)
- Panels: [GDEY075T7-T01](https://www.good-display.com/product/483.html) ([buy-lcd](https://www.buy-lcd.com/products/gdey075t7-t01), [GDEY075T7 datasheet](https://v4.cecdn.yun300.cn/100001_2104235158/GDEY075T7.pdf)); [GDEP103TC2-FT11](https://www.good-display.com/product/716.html) ([buy-lcd](https://buy-lcd.com/products/gdep103tc2-ft11)); [DEJA-TC103 TCON board](https://www.good-display.com/product/472.html) ([buy-lcd](https://buy-lcd.com/products/deja-tc103)); [GDEP133UT3-T](https://www.good-display.com/product/576.html); [Good Display large panels](https://www.good-display.com/product/91/); [Waveshare 10.3" IT8951 HAT](https://www.waveshare.com/10.3inch-e-paper-hat-d.htm); [Seeed forum: nRF54L15 Zephyr e-paper example](https://forum.seeedstudio.com/t/nrf54l15-zephyr-epaper-example-with-epaper-breakout-board/293768); [Zephyr Waveshare e-paper shields](https://docs.zephyrproject.org/latest/boards/shields/waveshare_epaper/doc/index.html)
- Panel prices: [Alibaba GDEP103TC2-FT11](https://www.alibaba.com/product-detail/Goodisplay-GDEP103TC2-FT11-10-3-Front_1601841802200.html), [eBay ED103TC2](https://www.ebay.com/itm/177581257956), [XSRUPB ED103TC2](https://xsrupb.com/index.php?product_id=22&route=product%2Fproduct), [Waveshare e-paper range](https://www.waveshare.com/product/displays/e-paper.htm?dir=asc&p=4), [Waveshare 13.3" e-Paper](https://www.waveshare.com/13.3inch-e-Paper.htm), [Good Display GDEP133C02](https://en.buyepaper.com/products/gdep133c02)
- ESP32-C6 and others: [ESP32-C6 datasheet](https://www.espressif.com/sites/default/files/documentation/esp32-c6_datasheet_en.pdf), [ESP32-C6-WROOM-1 datasheet](https://cdn.sparkfun.com/assets/e/e/4/2/1/ESP32-C6-WROOM-1-Datasheet.pdf), [Qoitech: S3/C3/C6 sleep power, measured](https://www.qoitech.com/blog/esp32-s3-c3-c6-sleep-power-consumption/), [Seeed XIAO ESP32-C6](https://manuals.plus/m/6ac38bcc33219965df93a0a0b5162defa7da2e79257d75c36d8d6859f020fd63)
- ~10" panels: [GDEM102T91](https://www.good-display.com/product/485.html) ([datasheet](https://v4.cecdn.yun300.cn/100001_1909185148/GDEM102T91.pdf)), [GDEP103TC2](https://www.good-display.com/product/682.html), [AERI ED097TC2](https://www.aeri.com/pn/e-ink/ed097tc2), [Waveshare 9.7" HAT](https://www.robotshop.com/products/waveshare-1200x825-97-in-e-ink-display-hat-raspberry-pi), [Pervasive EXT3 kit](https://www.digikey.com/en/product-highlight/p/pervasive-displays/epd-extension-kit-gen-3), [E Ink Kaleido 3](https://www.eink.com/brand/detail/Kaleido3)
- ESP32 variants: [ESP32-C5 datasheet](https://documentation.espressif.com/esp32-c5_datasheet_en.html), [ESP32-C5 (Zephyr features)](https://docs.zephyrproject.org/latest/boards/espressif/common/soc-esp32c5-features.html), [ESP32-P4 datasheet](https://documentation.espressif.com/esp32-p4_datasheet_en.html), [ESP32-P4 sleep modes](https://docs.espressif.com/projects/esp-idf/en/stable/esp32p4/api-reference/system/sleep_modes.html), [ESP32-S3 low-power guide](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/low-power-mode/low-power-mode-soc.html), [esp32.com: S3 light-sleep current](https://esp32.com/viewtopic.php?p=135260), [ESP32-P4 Function EV board](https://espressif2022.github.io/esp-bsp/bsp/esp32_p4_function_ev_board)
- reTerminal E1003: [Seeed wiki](https://wiki.seeedstudio.com/getting_started_with_reterminal_e1003/), [product page](https://www.seeedstudio.com/reTerminal-E1003-p-6731.html), [ESPHome advanced guide](https://wiki.seeedstudio.com/reterminal_e10xx_with_esphome_advanced/)
- Microphones: [TDK InvenSense SmartSound](https://invensense.tdk.com/smartsound/), [Vesper VM1010 datasheet](https://www.mouser.com/datasheet/2/960/vesper_tech_06182019_VM1010-1605563.pdf), [DigiKey: always-on voice power](https://www.digikey.com/en/articles/how-to-reduce-power-consumption-in-always-on-voice-interface-designs)

# Custom hardware: notes toward a low-power inkdash panel

Status: exploration notes (2026-12-01), not a design. They collect what we measured on the
reMarkable 2 and what we looked up while asking how far our own hardware could go. Figures
marked *measured* come from the tablet; *published* ones are vendor figures (sources at the end);
*estimate* means a back-of-envelope number to check with Nordic's Online Power Profiler and a
prototype before relying on it.

## Why

The goal from the start is a week or more on battery. The reMarkable 2 can't get there while it
stays awake, and staying awake is what instant updates and touch need on it. A panel of our
own could keep push updates, touch and even a wake word, and still last months.

## What the reMarkable 2 costs today (measured, 2026-12-01)

- 119 mA on average with the app idle on the dashboard (10 minutes, a sample every 10 s):
  a floor of 86–95 mA, with bursts of 180–280 mA about one sample in six (Wi-Fi traffic and
  screen updates). Full charge is 2715 mAh, so about 23 hours.
- The app keeps the tablet awake (a systemd sleep inhibitor), so the i.MX7 and Wi-Fi never
  suspend. inkdash itself used 0.2% CPU and wakes about once a second (its clock check).
- The CPU wakes about 115 times a second, too often for its deepest idle state (12 ms
  latency), which it has never entered. The sources: the Wi-Fi driver (traffic and its
  watchdog), kernel workers polling the power chip and fuel gauge on I²C, and the touch
  controller (about 7 interrupts a second with nothing touching it).
- Wi-Fi is a Broadcom/Cypress BCM4345/9 (CYW43455, Wi-Fi 5), associated on 5 GHz with DTIM 2
  (a wake about every 205 ms). It receives about 1.3 small packets a second, mostly LAN chatter
  (ARP, IPv6 neighbour discovery, mDNS, SSDP); the dashboard's own traffic is a heartbeat a
  minute and a push per change.
- Suspended (`mem`, woken by the RTC), the draw is under about 3 mA (10-minute test; the fuel
  gauge reports in 0.5 mAh steps). A 1-hour test is running to pin it down. After waking, Wi-Fi
  reassociates in 5.3 s and the add-on is reachable after 11.5 s, so a wake that fetches data
  costs roughly 0.5 mAh.
- Only the power button and the RTC wake it; touch can't. So on the rM2, battery life comes
  from suspending between updates: roughly 3–6 mA (3–5 weeks) with the clock redrawn every
  5 minutes and data fetched every 15 (*estimate*), at the cost of instant updates and
  tap-to-wake.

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
| Idle cost | tens of µA (*estimate*) | ~10–50 µA (*estimate*) | ~0.6–1.3 mA in auto light sleep, DTIM3, shielded box (*published*); more on a chatty LAN |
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

## Touch, gated by presence

- The nRF54 has no controller for a full touch panel; an I²C capacitive controller (Goodix
  GT911 or FocalTech FT6336 class) does the scanning and raises an interrupt that wakes the
  nRF54. In their slow "monitor"/"gesture" scan, expect tens to low hundreds of µA for a full
  panel (*estimate*; the datasheets' figures to confirm; TI quotes 4–10 µA for small
  wake-on-touch button designs).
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

## Power budget (*estimate*)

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
- Which e-paper panel and controller (TODO.md: "The panel", "7.3" layout"), and its energy per
  partial and full update, which sets the screen line above.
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
- Microphones: [TDK InvenSense SmartSound](https://invensense.tdk.com/smartsound/), [Vesper VM1010 datasheet](https://www.mouser.com/datasheet/2/960/vesper_tech_06182019_VM1010-1605563.pdf), [DigiKey: always-on voice power](https://www.digikey.com/en/articles/how-to-reduce-power-consumption-in-always-on-voice-interface-designs)

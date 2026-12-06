# inkDash

A beautiful home dashboard for e-paper screens. See your calendar and the weather at a glance. Touch to cross off to-dos, open a recipe, or turn up your thermostat.

Designed to run for months on a battery, so you can put it wherever it's most useful.

- **Hardware** Prototyping on a Seeed reTerminal E1003: a 10.3" e-paper screen (1872 × 1404, 16 greys) with touch, driven by an ESP32-S3.
- **Firmware** Written in Rust on ESP-IDF, with the interface in [Slint](https://slint.dev).
- **Home Assistant integration** Add-on written in Rust that gathers what the screen will show and carries out what you tap.

## Status

- The initial prototype, a Qt app on the reMarkable 2 with a Python Home Assistant add-on, is on the `vibed-prototype` branch.
- An experiment to measure Slint and panel properties is on the `slint-spike` branch (touch latency, text anti-aliasing, the controller's waveforms).

## Develop

`cargo test` runs the tests for the shared crates.

The firmware in `firmware/` builds with the `esp` Rust toolchain: `cargo install espup espflash@4 ldproxy`, then `espup install --toolchain-version 1.97.0.0`.

`espup` writes `~/export-esp.sh`; source it in each shell that builds the firmware (or from your shell profile). The ESP-IDF build also needs git and Python 3.

## Licence

GPL-3.0 ([`LICENSE`](LICENSE)), compatible with Slint's community licence.

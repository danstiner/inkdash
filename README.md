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

`cargo test -p addon` runs the add-on's tests.

`cargo run -p addon -- --release out/release --home addon/tests/fixtures/home.json --options <file>` runs the add-on on the Mac without Home Assistant: the file gives the time zone, and `--options` points at a JSON file with a `device_token` of at least 32 characters. It listens on port 8766; `--port` changes that.

`scripts/release.sh` builds the firmware and writes the tree's release (`app.bin` and the English locale pack) to `out/release/`. `scripts/addon-bundle.sh` writes the add-on to `out/inkdash-addon/`, a static `x86_64-unknown-linux-musl` binary beside its app files and that release (or the directory it is given); it needs `rustup target add x86_64-unknown-linux-musl`. Copy the folder into Home Assistant's `addons` share to install it.

`INKDASH_HA_SSH=<destination> scripts/ha-dev.sh [SECONDS]` develops through the Home Assistant add-on with the board unplugged. The device is provisioned to the add-on, which offers the release bundled with it; one cycle builds the release (`FEATURES` goes to the firmware build, so `FEATURES=debug-log` works), bundles and copies the add-on to the VM, rebuilds and starts it, waits for the device to take the new app and confirm it, and records the device's lines from the add-on's log in `out/device.log` for SECONDS (30 by default) or until `UNTIL` matches. `INKDASH_HA_SSH` is the SSH destination of the Home Assistant OS VM (root, key login); keep it in your shell profile, not in the repository. The script refuses when the bootloader or partition table differs from the last USB flash. Those changes, the bench, and provisioning still need the cable.

`cargo run -p desktop -- all out/gallery` draws every gallery page as the panel will show it, one PNG each.

The firmware in `firmware/` builds with `cd firmware && cargo build --release` after `scripts/patch-crates.sh` (run once) has made the patched crates in `.patched/`, using the `esp` Rust toolchain: `cargo install espup espflash@4 ldproxy`, then `espup install --toolchain-version 1.97.0.0`.

`scripts/provision.sh`, run in your own terminal with the E1003 plugged in, writes the Wi-Fi network's name and password and the add-on's host, port and token to the device's `nvs` partition. It prints no value, and `scripts/flash.sh` never erases that partition.

```
scripts/provision.sh --options ~/.inkdash-options.json
scripts/provision.sh host
scripts/provision.sh token --options ~/.inkdash-options.json
scripts/provision.sh ssid psk
scripts/provision.sh --show
```

With no keys it asks for every setting; `--options <file>` takes the token from the add-on options file's `device_token` instead (needs jq). Naming keys (`ssid`, `psk`, `host`, `port`, `token`) changes only those: the script reads the partition from the device, asks for the named values, and checks that nothing else changed before writing. That needs a fully provisioned device. Either way the Wi-Fi driver's own namespaces are dropped, and the firmware re-creates them.
`KEY=-` reads one value from stdin (`scripts/provision.sh token=- < file`) and `port=9000` sets the port. The other values are never taken from the command line, which keeps them out of shell history.
`--dummy` writes made-up values without asking, `--pin <file>` stores a certificate (when naming keys, name `pin` too; without `--pin` the device's pin is kept), and `--show` lists which settings the device has, never a value.

After changing `firmware/sdkconfig.defaults`, delete the generated `firmware/sdkconfig` so the build picks the change up.

`espup` writes `~/export-esp.sh`; source it in each shell that builds the firmware (or from your shell profile). The ESP-IDF build also needs git and Python 3.

The E1003's USB serial chip is a CH340, which macOS needs the WCH driver for; the device then appears as `/dev/cu.wchusbserial*`.

macOS's built-in CH34x driver names the port `/dev/cu.usbserial-*` instead; set `ESPFLASH_PORT` to use it.

`scripts/flash.sh --first` builds and flashes the firmware; the first flash needs `--first`, after that `scripts/flash.sh` is enough.

Every flash resets the update slot to `ota_0` and writes the `locale` partition with the English locale pack (espflash skips the write when the flash already holds the same pack); `--first` also clears the crash-dump and log partitions.

The partition layout changed (`locale`, a larger cache, `coredump` and `log` moved), so a device flashed under the old layout needs `--first` once: its new `coredump` and `log` partitions sit over stale bytes of the old `cache` and `storage`.

The device's log goes to `out/device.log` (`scripts/flash.sh [--first] [SECONDS]` records SECONDS of it, 30 by default) and is printed when the script ends.

A line reads `     8.406 I firmware: page start -> dashboard: 2919 ms in all`: seconds since boot, the level (`E W I D T`), the module path, the message. The log shows info and above; `FEATURES=debug-log scripts/flash.sh` shows debug for everything.

`scripts/bench.sh [SECONDS]` flashes a build with the benchmark cases, which run without a finger, records `out/bench.log` until `bench: done`, prints the `bench`, `turn`, `load`, `hash` and `cores` lines and fails if a page's hash differs from the desktop's. `FEATURES=bench,clock scripts/bench.sh 1500` adds the SPI clock test, which reads loads back at each clock and takes about ten minutes.

### Updating over Wi-Fi

Flash over USB once, then update the app without the cable. Provision the device's host to this machine once (`scripts/provision.sh host`), start the add-on here in one terminal, and run `flash.sh --wifi` in another:

```
scripts/release.sh
scripts/addon-local.sh
scripts/flash.sh --wifi [SECONDS]
```

`addon-local.sh` runs the add-on with `out/release` and `updates` set to `all`, taking the device token from `~/.inkdash-options.json`, and logs to the terminal and `out/addon-local.log`. `flash.sh --wifi` builds, moves the release in, and waits (600 seconds by default) for the add-on's log to show the device on this build, confirmed. It refuses when the bootloader or the partition table differs from the last USB flash; flash over USB then. Waiting for the language pack as well comes with pack updates (`WAIT_PACK=1`). To point the device back, run `scripts/provision.sh host` with Home Assistant's address.

[`tools/ppk2`](tools/ppk2/README.md) records a Nordic PPK2 in the battery path and reports energy per phase.

[`docs/hardware.md`](docs/hardware.md) lists the E1003's pins and buses and what we measured of its panel controller.

[`docs/rendering.md`](docs/rendering.md) explains how the renderer and the driver keep the panel fast.

## On the panel

The firmware shows the dashboard at start. A dev build with the design gallery (`FEATURES=gallery scripts/flash.sh`) shows the gallery's first page instead. In it, tap with two fingers, or swipe left, to show the next page; swipe right to show the previous one. Every control on a page looks pressed within about 20 ms of the touch and fires when the finger lifts; the log has a `press` line for each (build with `--features clear-ghost` to clear ghosts after each page change). A finger held on the screen at start shows the touch calibration page instead.

Each page's draw time, send time and memory go to the log.

## Licence

GPL-3.0 ([`LICENSE`](LICENSE)), compatible with Slint's community licence.

The fonts in `crates/ui/fonts/` are under the SIL Open Font License; their licence files sit beside them.
The patched fonts include glyphs from Source Sans 3 and Source Serif 4 (SIL OFL 1.1, Reserved Font Name "Source").

The icons in `crates/ui/src/icons.rs` follow Lucide's (ISC); its licence is `crates/ui/LICENSE-lucide.txt`.

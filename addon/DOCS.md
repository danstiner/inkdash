# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date and the weather for your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.
- `log_level`: how much the add-on logs: `debug`, `info` (the default), `warning` or `error`.
- `updates`: what the add-on hands the screen from the release it carries: `off` (nothing), `packs` (the default: language packs only) or `all` (packs and the app itself). Any other value stops the add-on at start.
- `weather_entity`: the Home Assistant weather entity whose forecast the screen shows, such as `weather.home`. It needs a twice-daily forecast. Empty (the default) means no weather. Any other form stops the add-on at start.

## Install

Copy the folder `scripts/addon-bundle.sh` writes to `/local_apps/inkdash` (as the SSH add-on sees it), run `ha store reload`, then install and start the local inkDash add-on with `device_token` set in its options. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day. With `weather_entity` set, the add-on reads that entity's forecast and temperature and sends today and the next three days. Once an hour it compares them with what the screen was last sent, and sends them again if a day of the forecast or the whole degree of the temperature changed. When a temperature turns two hours old without an update from Home Assistant, the next hourly check leaves it out, and from then the screen shows no temperature. To run it elsewhere for development, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token.

The add-on listens on port 8766.

## Screen captures

A temporary debugging aid. Create a file named `capture-request` in `/share/inkdash` (the add-on's `/share` mapping), and within a couple of seconds the add-on removes it and asks each connected screen for a capture of what its panel shows. Each capture is saved as a 4-bit greyscale PNG, `/share/inkdash/captures/<device>-<UTC time>.png`, and the log says `capture: <device> saved <path>`; a capture that fails says `capture: <device> failed: <reason>` and leaves no file. Run without `--captures <dir>`, the add-on makes no captures.

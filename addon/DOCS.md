# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date for your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.

## Install

Copy the folder `scripts/addon-bundle.sh` writes into Home Assistant's `addons` share, then reload the add-on store and install inkDash under Local add-ons. Set `device_token` in its Configuration tab, then start it. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day. To run it elsewhere for development, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token.

The add-on listens on port 8766.

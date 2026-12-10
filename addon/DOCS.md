# inkDash

The add-on for the inkDash e-paper screen. It gathers what the screen shows and carries out what you tap.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the house's time zone. To run it elsewhere for development, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token.

The add-on listens on port 8766.

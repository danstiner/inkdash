# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date, the weather and the calendars of your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.
- `log_level`: how much the add-on logs: `debug`, `info` (the default), `warning` or `error`.
- `updates`: what the add-on hands the screen from the release it carries: `off` (nothing), `packs` (the default: language packs only) or `all` (packs and the app itself). Any other value stops the add-on at start.
- `layout`: which widget fills which slot of the screen, and what it shows. See below. Without it the screen shows the clock alone.

### Layout

One entry per slot, naming its widget and that widget's settings:

```yaml
layout:
  top_1:
    widget: clock
  top_2:
    widget: weather
    entity: weather.home
  middle_1:
    widget: calendar
    calendars:
      - calendar.family
      - calendar.work
  bottom_2:
    widget: calendar
    calendars:
      - calendar.garden
```

- Slots: `top_1`, `top_2`, `middle_1` to `middle_3` and `bottom_1` to `bottom_4`. A slot left out stays empty, except `top_1`: the Supervisor fills a slot you leave out from the defaults, and `top_1` defaults to the clock.
- `clock` goes in `top_1` and takes no settings.
- `weather` goes in `top_2`. Its `entity` is a weather entity with a twice-daily forecast, such as `weather.home`.
- `calendar` goes in any middle or bottom slot. Its `calendars` is a list of one or more calendar entities, such as `calendar.family`. Two slots may name the same calendar.

An unknown slot or widget, a widget in a slot that cannot draw it, a calendar with no calendars and an entity ID of the wrong kind stop the add-on at start. The message names the option and the slot, never the value.

The `layout` option replaces `weather_entity`. The add-on won't start while `weather_entity` is set and `layout` has no weather: move the entity into `layout`, as `top_2` with `widget: weather` and `entity`, and clear `weather_entity`.

## Install

Copy the folder `scripts/addon-bundle.sh` writes to `/local_apps/inkdash` (as the SSH add-on sees it), run `ha store reload`, then install and start the local inkDash add-on with `device_token` set in its options. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day. With a `weather` widget, the add-on reads that entity's forecast and temperature and sends today and the next three days. Once an hour it compares them with what the screen was last sent, and sends them again if a day of the forecast or the whole degree of the temperature changed. The temperature is dated by the later of the entity's last update and its last report, which Home Assistant moves each time the weather integration reports, even when nothing changed; the add-on reads it every 30 minutes. A temperature that stays the same is sent again before the screen would stop showing it. The temperature is left out at the first hourly check after the last report the add-on read is over two hours old, which can be up to about three hours after the integration last reported; from then the screen shows no temperature. With `calendar` widgets, the add-on follows each calendar they name once, for the four local days from today, and sends each widget the events of its calendars: a widget's days are today's and the next three. The screen is sent a state again when what a widget shows differs from what was last sent, at most once in 30 seconds. After a start, the first state waits until every calendar has answered or been refused, or 30 seconds have passed, and a calendar that has not counts as failed. A state at the end of the day or after a change of the home's zone waits as long for the calendars to answer for the new days; if Home Assistant is away, it carries the calendars last sent. While Home Assistant is connected, a calendar that has not answered after 30 seconds counts as failed, so the others still reach the screen. The hourly weather check sends the calendars as they are with the weather. If the home's clocks change twice within the four days, the days from the second change are not sent, and the add-on logs it. To run it elsewhere for development, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token.

The add-on listens on port 8766.

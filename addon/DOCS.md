# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date, the weather and the calendars of your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.
- `log_level`: how much the add-on logs: `debug`, `info` (the default), `warning` or `error`.
- `updates`: what the add-on hands the screen from the release it carries: `off` (nothing), `packs` (the default: language packs only) or `all` (packs and the app itself). Any other value stops the add-on at start.
- `mealie_url`: where the add-on fetches recipe pictures from, such as `http://192.168.1.20:9000`: the address of Mealie itself, over plain HTTP (`https` is refused), with no login. Leave it empty and recipes have no picture. See Cookbook.
- `widgets`: a list of the widgets on the screen, one entry for each slot in order, and what each shows. See below. The default is the clock alone.

### Widgets

The screen has nine slots. Each entry of the list is the widget of the slot at its position, naming the widget and its settings; an entry `{}` leaves its slot empty:

```yaml
widgets:
  - widget: clock
  - widget: weather
    entity: weather.home
  - widget: calendar
    calendars:
      - calendar.family
      - calendar.work
  - {}
  - {}
  - {}
  - widget: calendar
    calendars:
      - calendar.garden
```

The positions, drawn as the screen's three rows:

```
 1 clock       2 weather
 3 calendar    4 calendar    5 calendar
 6 calendar   7 calendar   8 calendar   9 calendar
```

- Position 1 takes the clock, position 2 the weather, positions 3 to 9 a calendar and positions 6 to 9 also the Cook button. The top row has two slots, the middle row three and the bottom row four. Slots past the end of the list are empty, and a list of more than nine entries stops the add-on at start.
- `clock` takes no settings.
- `weather` takes an `entity`: a weather entity with a twice-daily forecast, such as `weather.home`.
- `calendar` takes `calendars`: a list of one or more calendar entities, such as `calendar.family`. Two slots may name the same calendar.
- `cook` takes no settings and may appear once. It puts the Cook button in its slot, which opens the cookbook and recipes from Home Assistant's Mealie integration. Leave it out and the screen has no cookbook.

Your list replaces the default whole, so a list without a `clock` in its first entry has no clock. Leave the option alone for the clock alone.

A widget at a position that cannot draw it, a calendar with no calendars, an entity ID of the wrong kind and an unknown widget or setting stop the add-on at start. The message names the option, the position and its slot, never the value.

The `widgets` option replaces `weather_entity`. The add-on won't start while `weather_entity` is set, even with a weather widget: move the entity into `widgets`, as the entry at position 2 with `widget: weather` and `entity`, and clear `weather_entity`.

## Install

Copy the folder `scripts/addon-bundle.sh` writes to `/local_apps/inkdash` (as the SSH add-on sees it), run `ha store reload`, then install and start the local inkDash add-on with `device_token` set in its options. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day.

### Weather

With a `weather` widget, the add-on reads that entity's forecast and temperature and sends today and the next three days. Once an hour it compares them with what the screen was last sent, and sends them again if a day of the forecast or the whole degree of the temperature changed.

The temperature is dated by the later of the entity's last update and its last report, which Home Assistant moves each time the weather integration reports, even when nothing changed. The add-on reads it every 30 minutes. A temperature that stays the same is sent again before the screen would stop showing it.

The temperature is left out at the first hourly check after the last report the add-on read is over two hours old, which can be up to about three hours after the integration last reported. From then the screen shows no temperature.

### Calendars

With `calendar` widgets, the add-on follows each calendar they name once, for the four local days from today. It sends each widget the events of its calendars: today's and the next three days.

The screen is sent a state again when what a widget shows differs from what was last sent, at most once in 30 seconds. The hourly weather check sends the calendars as they are with the weather.

Every state waits until every calendar has answered or been refused for the days it covers. That holds for the first state after a start, for the state at the end of the day and for the one after a change of the home's zone. The hourly weather check waits the same way, and sends the calendars as they are with the weather.

While Home Assistant is connected, a calendar that has not answered 30 seconds after its days were asked counts as failed, so the others still reach the screen. While Home Assistant is away, or before it has answered, the add-on sends no new state and the screen keeps the one it has.

If the home's clocks change twice within the four days, the days from the second change are not sent, and the add-on logs it.

### Cookbook

With a `cook` widget, the add-on answers the screen's requests for the cookbook (the recipes to browse and the meal plan for today and tomorrow) and for one recipe. It reads them from the Mealie integration's loaded entry in Home Assistant, and sends them only when the screen asks. A screen that already holds the current copy is told so and sent nothing. A read that takes over 30 seconds, or finds no loaded Mealie entry, fails on the screen.

With `mealie_url` set, the add-on also answers the screen's request for a recipe's picture. It fetches `/api/media/recipes/<id>/images/original.webp` from that address, crops it to the picture's frame, and sends it in 16 greys. A recipe with no picture, an address that answers with a login page or anything but a WebP picture, or a picture too big to send gets no picture, and the add-on logs why. Mealie must answer that address without a login.

### Development

To run it elsewhere, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token. Without Home Assistant, `--home` takes a file with the home's time zone: the screen then shows the clock if `widgets` has one, and no weather or calendars. A `cook` entry still shows the button, with canned answers: the cookbook is empty, and a recipe and a picture fail.

The add-on listens on port 8766.

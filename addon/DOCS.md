# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date, the weather and the calendars of your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.
- `log_level`: how much the add-on logs: `debug`, `info` (the default), `warning` or `error`.
- `updates`: what the add-on hands the screen from the release it carries: `off` (nothing), `packs` (the default: language packs only) or `all` (packs and the app itself). Any other value stops the add-on at start.
- `timers_entity`: optional. Without it the timers are the add-on's own, which a recipe step starts and a restart of the add-on forgets. With a timer list entity of Home Assistant's, such as a voice satellite's (`timer_list.kitchen_timers`, Home Assistant 2026.12 or later), they are that list's: its running and paused timers, and those finished in the last 10 minutes. A recipe step then starts its timer on the list, so the satellite announces it, and the screen's pause, resume and dismiss act on the list. The add-on reads the list when its entity changes, after each of its own requests, and every 30 seconds while it has timers. A `timers` widget that still has an `entity` stops the add-on at start: move the entity here.
- `sources`: what the add-on asks outside Home Assistant. See below. By default nothing.
- `widgets`: a list of the widgets on the screen, one entry for each slot in order, and what each shows. See below. The default is the clock alone.

### Sources

Everything the add-on asks that is not your Home Assistant is listed under `sources`, and each is off until you set it. With the section empty the add-on talks to Home Assistant and the screen and to nothing else.

```yaml
sources:
  open_meteo: true
  hardcover_token: "..."
  mealie_url: "http://192.168.1.20:9000"
```

- `open_meteo`: `false` (the default) or `true`. When on, the `weather` widget draws today's hours as a hill, read from Open-Meteo, a service outside your home that is told roughly where the home is. See the weather widget below. Off, the add-on never asks it anything.
- `hardcover_token`: optional. An API token from your Hardcover account (Settings, Hardcover API), for the books you have read and rated. The add-on reads your library with it and nothing else; it is never logged. The `showcase` widget shows them.
- `mealie_url`: optional. Mealie's address as the add-on reaches it, such as `http://192.168.1.20:9000`, for the recipes' photos. The recipes come through Home Assistant's Mealie integration; the photos do not, so the add-on reads each from Mealie when the screen asks for it, with no login. Without the option a recipe shows no photo.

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

- Position 1 takes the clock, position 2 the weather and positions 3 to 9 a calendar. Positions 3 to 5 also take the timers, the to-do list and the showcase, and positions 6 to 9 the actions widget and the thermostat. The top row has two slots, the middle row three and the bottom row four. Slots past the end of the list are empty, and a list of more than nine entries stops the add-on at start.
- `clock` takes no settings.
- `weather` takes an `entity`: a weather entity with a twice-daily forecast, such as `weather.home`.
- `calendar` takes `calendars`: a list of one or more calendar entities, such as `calendar.family`. Two slots may name the same calendar.
- `timers` takes no settings. It shows the timers, three to a page: the add-on's own, or those of the timer list `timers_entity` names.
- `actions` takes `buttons`, `switches` or both: three in all at most, the buttons first. `buttons` is a list of button names. The only button is `cook`, which opens the cookbook: the recipes of Home Assistant's Mealie integration, the most recently made first. The add-on reads the list when the button is tapped, and a recipe when it is opened. Without that integration set up, the tap reports a failure.
  - `switches` is a list of things to turn on and off, each the entity ID of a light, a switch or a vacuum, such as `light.porch`. A switch's button is filled while it is on, and a tap turns it the other way with Home Assistant's `homeassistant.turn_on` and `turn_off`. A vacuum's is filled while it cleans: a tap starts it (`vacuum.start`), or sends it back to its base (`vacuum.return_to_base`). Under its button is the entity's name in Home Assistant, cut at 16 bytes, or the name that follows the ID after a space: `light.porch Porch`. A vacuum has the vacuum's icon and anything else the bulb. A button appears once Home Assistant has said its entity's state, and stays as it last was while Home Assistant is away or the entity is unavailable. A tap that Home Assistant refuses or does not answer, and a light or switch that does not change within a few seconds of its tap, says so on the screen.
- `todo` takes an `entity`: one of Home Assistant's to-do lists, such as `todo.shopping_list`. The screen shows one list, so only one entry may be a `todo`.
- `thermostat` takes an `entity`: one of Home Assistant's thermostats, such as `climate.home`. The add-on sends the room's temperature, what the thermostat heats to, cools to or both, as it reports them, and whether it is heating or cooling now, each when it changes. The room's temperature is sent to the whole degree Fahrenheit or the half degree Celsius, and a change of it no sooner than five minutes after the one before. One that is off has no set point. Only one entry may be a `thermostat`. The screen draws it as a dial, with what it heats to and what it cools to always in the same two places on it and the room's temperature as ink between; its − and + change a set point by a degree with `climate.set_temperature`, and the thermostat's own limits are Home Assistant's to refuse.
- `showcase` takes no settings and needs `hardcover_token` in `sources`. At start, and then at each midnight, the add-on asks Hardcover for the books you have read and rated, picks one at random, fetches its cover (your edition's, or the book's own when your edition has none) and makes it ready for the screen, and sends the book's rating as stars and the year you read it, where Hardcover has one. The screen asks for the cover when it shows the slot. A cover that cannot be fetched or read is passed over for another book, three times at most. Only one entry may be a `showcase`. If Hardcover cannot be reached the add-on keeps the book it had, or an empty slot when it had none, and asks again in an hour. While a timer is listed, a paused or a finished one too, the timers take the showcase's slot, unless another position already has the `timers` widget.

Your list replaces the default whole, so a list without a `clock` in its first entry has no clock. Leave the option alone for the clock alone.

A widget at a position that cannot draw it, a calendar with no calendars, an actions widget with no buttons or switches, or more than three, a switch that is no light, switch or vacuum, a second to-do list, showcase or thermostat, a showcase with no `hardcover_token`, an entity ID of the wrong kind and an unknown widget, button or setting stop the add-on at start. The message names the option, the position and its slot, never the value.

The `widgets` option replaces `weather_entity`. The add-on won't start while `weather_entity` is set, even with a weather widget: move the entity into `widgets`, as the entry at position 2 with `widget: weather` and `entity`, and clear `weather_entity`.

## Install

Copy the folder `scripts/addon-bundle.sh` writes to `/local_apps/inkdash` (as the SSH add-on sees it), run `ha store reload`, then install and start the local inkDash add-on with `device_token` set in its options. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day.

### Weather

With a `weather` widget, the add-on reads that entity's forecast and temperature and sends today and the next three days. Once an hour it compares them with what the screen was last sent, and sends them again if a day of the forecast or the whole degree of the temperature changed.

With `open_meteo` on in `sources`, the add-on also reads the hours of today and the four days after it from [Open-Meteo](https://open-meteo.com/) for a `weather` widget, every half hour. It sends today's for the screen to draw as a hill, and the weather page gets each of its days' hours: the temperature from midnight to midnight, with the rain and the snow of each hour over it, and each hour's wind. Open-Meteo is asked with the place Home Assistant has for your home, rounded to a twentieth of a degree (a few kilometres) and its height to ten metres; the place is never logged. While Open-Meteo cannot be reached the hours stay as they were, and with none for today, as with the option off, the screen shows today and the next three days instead. Weather data by [Open-Meteo.com](https://open-meteo.com/), under CC BY 4.0, free for non-commercial use.

A screen that asks for the weather page is sent one made then: five days from today, each with the chance of precipitation the entity's forecast gives it. With `open_meteo` on in `sources` each day also has its hours, which the page draws as one hill; the hill ends at the first day Open-Meteo has no hours for, and with the option off the page has none.

With the option `weather_alerts_entity` the page also shows the alerts of the National Weather Service: set it to the alerts sensor of the [NWS Alerts](https://github.com/finity69x2/nws_alerts) integration. The page shows up to three alerts that are not over, the most severe first, each with the what, when and impacts parts of its text. A new alert is read when the page is opened; it does not reach the screen by itself.

The page has room for up to six figures beside the weather now, which the option `weather_figures` lists. Each takes an `entity`, a `label` of at most 16 bytes and, if wanted, an `attribute` to show in place of the entity's state and a `unit` to follow a number:

```yaml
weather_figures:
  - entity: weather.home
    attribute: humidity
    label: Humidity
    unit: "%"
  - entity: weather.home
    attribute: dew_point
    label: Dew point
    unit: "°"
  - entity: sensor.wind
    label: Wind
  - entity: sun.sun
    attribute: next_setting
    label: Sunset
```

A number is rounded to a whole one, which suits temperatures, humidity and wind but not rain in inches; a template sensor whose state is text, such as "0.04 in", is shown as it is, cut to 12 bytes. A time is shown as hours and minutes in the home's time zone. An entity with no value shows a dash. The figures are read when the page is asked for.

A day on the page can carry a flag, such as "AQI 112", when a figure for that day is high. The option `weather_flags` lists them: a `label` of at most 7 bytes, a `threshold`, an `entity` and the `attribute` of it that lists the figures. The entity's attribute `time` lists their days or hours, in the home's time. A day has the flag when its highest figure, rounded, is at or over the threshold. A day has room for two flags, the first two in the option's order.

```yaml
weather_flags:
  - label: UV
    threshold: 8
    entity: sensor.uv_forecast
    attribute: uv_index_max
  - label: AQI
    threshold: 101
    entity: sensor.aqi_forecast
    attribute: us_aqi
```

UV 8 is where the index is called very high, and 101 where the United States' air quality index is first called unhealthy, for sensitive groups. Home Assistant can read such figures from Open-Meteo, which is free for a home and asks for no key. This goes in its `configuration.yaml`, with the home's latitude and longitude:

```yaml
rest:
  - resource: https://api.open-meteo.com/v1/forecast?latitude=0&longitude=0&daily=uv_index_max&timezone=auto&forecast_days=5
    scan_interval: 3600
    sensor:
      - name: UV forecast
        value_template: "{{ value_json.daily.uv_index_max[0] }}"
        json_attributes_path: "$.daily"
        json_attributes: [time, uv_index_max]
  - resource: https://air-quality-api.open-meteo.com/v1/air-quality?latitude=0&longitude=0&hourly=us_aqi&timezone=auto&forecast_days=5
    scan_interval: 3600
    sensor:
      - name: AQI forecast
        value_template: "{{ value_json.hourly.us_aqi[0] }}"
        json_attributes_path: "$.hourly"
        json_attributes: [time, us_aqi]
```

The temperature is dated by the later of the entity's last update and its last report, which Home Assistant moves each time the weather integration reports, even when nothing changed. The add-on reads it every 30 minutes. A temperature that stays the same is sent again before the screen would stop showing it.

The temperature is left out at the first hourly check after the last report the add-on read is over two hours old, which can be up to about three hours after the integration last reported. From then the screen shows no temperature.

### Calendars

With `calendar` widgets, the add-on follows each calendar they name once, for the four local days from today. It sends each widget the events of its calendars: today's and the next three days.

The screen is sent a state again when what a widget shows differs from what was last sent, at most once in 30 seconds. The hourly weather check sends the calendars as they are with the weather.

Every state waits until every calendar has answered or been refused for the days it covers. That holds for the first state after a start, for the state at the end of the day and for the one after a change of the home's zone. The hourly weather check waits the same way, and sends the calendars as they are with the weather.

While Home Assistant is connected, a calendar that has not answered 30 seconds after its days were asked counts as failed, so the others still reach the screen. While Home Assistant is away, or before it has answered, the add-on sends no new state and the screen keeps the one it has.

If the home's clocks change twice within the four days, the days from the second change are not sent, and the add-on logs it.

### To-do list

With a `todo` widget, the add-on subscribes to the list: Home Assistant sends it whole, done items included, at once and each time it changes, and the add-on sends the screen a state when it differs. The first state after a start waits for the list, for at most 30 seconds.

An item due after today is left out; one with no due date is kept. Open items that are overdue come first, the longest overdue at the top, then the other open items and then the done ones, each in the list's own order. The screen is sent 32 items and the count of the rest. An overdue item shows its due date. A done item stays on the screen for as long as Home Assistant lists it: some lists drop a done item at once, and a local list keeps it until its completed items are cleared.

While Home Assistant is away, or refuses the subscription because the list is not loaded yet, the screen keeps the list it has. The add-on subscribes again on each connection, 30 seconds after a refusal (then 60, up to 10 minutes), and when the list's entity is back after being unavailable.

### Development

To run it elsewhere, set `SUPERVISOR_TOKEN` in the environment and pass `--ha-url` with Home Assistant's WebSocket address; no flag takes a token. Without Home Assistant, `--home` takes a file with the home's time zone: the screen then shows the clock if `widgets` has one, and no weather or calendars.

The add-on listens on port 8766.

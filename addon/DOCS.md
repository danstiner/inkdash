# inkDash

The add-on for the inkDash e-paper screen. It sends the screen the date, the weather and the calendars of your home.

## Options

- `device_token`: the secret the screen presents when it connects. At least 32 characters; the add-on won't start without it.
- `log_level`: how much the add-on logs: `debug`, `info` (the default), `warning` or `error`.
- `updates`: what the add-on hands the screen from the release it carries: `off` (nothing), `packs` (the default: language packs only) or `all` (packs and the app itself). Any other value stops the add-on at start.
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

- Position 1 takes the clock, position 2 the weather and positions 3 to 9 a calendar. Positions 3 to 5 also take the timers and the to-do list, and positions 6 to 9 the actions widget. The top row has two slots, the middle row three and the bottom row four. Slots past the end of the list are empty, and a list of more than nine entries stops the add-on at start.
- `clock` takes no settings.
- `weather` takes an `entity`: a weather entity with a twice-daily forecast, such as `weather.home`.
- `calendar` takes `calendars`: a list of one or more calendar entities, such as `calendar.family`. Two slots may name the same calendar.
- `timers` shows the timers, three to a page. Without settings they are the add-on's own, which a recipe step starts and a restart of the add-on forgets. With `entity`, a timer list entity of Home Assistant's such as a voice satellite's (`timer_list.kitchen_timers`, Home Assistant 2026.12 or later), they are that list's: its running and paused timers, and those finished in the last 10 minutes. A recipe step then starts its timer on the list, so the satellite announces it, and the screen's pause, resume and dismiss act on the list. The add-on reads the list when its entity changes, after each of its own requests, and every 30 seconds while it has timers. The screen shows one timer list.
- `actions` takes `buttons`: a list of one or more button names. The only button is `cook`, which opens the cookbook: the recipes of Home Assistant's Mealie integration, the most recently made first. The add-on reads the list when the button is tapped, and a recipe when it is opened. Without that integration set up, the tap reports a failure.
- `todo` takes an `entity`: one of Home Assistant's to-do lists, such as `todo.shopping_list`. The screen shows one list, so only one entry may be a `todo`.

Your list replaces the default whole, so a list without a `clock` in its first entry has no clock. Leave the option alone for the clock alone.

A widget at a position that cannot draw it, a calendar with no calendars, an actions widget with no buttons, a second to-do list, an entity ID of the wrong kind and an unknown widget, button or setting stop the add-on at start. The message names the option, the position and its slot, never the value.

The `widgets` option replaces `weather_entity`. The add-on won't start while `weather_entity` is set, even with a weather widget: move the entity into `widgets`, as the entry at position 2 with `widget: weather` and `entity`, and clear `weather_entity`.

## Install

Copy the folder `scripts/addon-bundle.sh` writes to `/local_apps/inkdash` (as the SSH add-on sees it), run `ha store reload`, then install and start the local inkDash add-on with `device_token` set in its options. The device connects to the add-on on port 8766 and presents that token.

## How it works

The add-on signs in to Home Assistant with the token the Supervisor gives it, and reads the home's time zone. The date the screen is sent follows the home's time zone and day.

### Weather

With a `weather` widget, the add-on reads that entity's forecast and temperature and sends today and the next three days. Once an hour it compares them with what the screen was last sent, and sends them again if a day of the forecast or the whole degree of the temperature changed.

The temperature is dated by the later of the entity's last update and its last report, which Home Assistant moves each time the weather integration reports, even when nothing changed. The add-on reads it every 30 minutes. A temperature that stays the same is sent again before the screen would stop showing it.

Tapping the widget opens a page with the next days by the hour. With the option `weather_alerts_entity` it also shows the alerts of the National Weather Service: set it to the alerts sensor of the [NWS Alerts](https://github.com/finity69x2/nws_alerts) integration. The page shows up to three alerts that are not over, the most severe first, each with the what, when and impacts parts of its text. A new alert is read when the page is opened; it does not reach the screen by itself. Update the device's firmware before setting this option: an older one drops a state that the alerts make too long, and its screen stops following the house.

The page's top has room for up to six readings, which the option `weather_readings` lists. Each takes an `entity`, a `label` of at most 16 bytes and, if wanted, an `attribute` to show in place of the entity's state and a `unit` to put after a number:

```yaml
weather_readings:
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

A number is rounded to a whole one, which suits temperatures, humidity and wind but not rain in inches; a template sensor whose state is text, such as "0.04 in", is shown as it is. Without a `unit`, a state has its entity's own and an attribute has none. A time is shown as hours and minutes, and an entity without a value as a dash. A value has 12 bytes. One made of two, such as "9 mph SW", needs a template sensor in Home Assistant (`sensor.wind` above). Readings are read when the page is opened, and go with each state that is sent anyway.

A day on the page can carry a flag, such as "AQI 112", when a figure for that day is high. The option `weather_flags` lists them: a `label` of at most 7 bytes, a `threshold`, and as `days` one entity for each day, today first, up to five. A day has the flag when its entity's state, rounded, is at or over the threshold. A day has room for two flags, the first two in the list's order.

```yaml
weather_flags:
  - label: UV
    threshold: 8
    days: [sensor.uv_day_1, sensor.uv_day_2, sensor.uv_day_3, sensor.uv_day_4, sensor.uv_day_5]
  - label: AQI
    threshold: 101
    days: [sensor.aqi_day_1, sensor.aqi_day_2, sensor.aqi_day_3, sensor.aqi_day_4, sensor.aqi_day_5]
```

UV 8 is where the index is called very high, and 101 where the United States' air quality index is first called unhealthy, for sensitive groups. Home Assistant can read such figures from Open-Meteo, which is free for a home and asks for no key. This goes in its `configuration.yaml`, with the home's latitude and longitude, and one sensor for each day:

```yaml
rest:
  - resource: https://api.open-meteo.com/v1/forecast?latitude=0&longitude=0&daily=uv_index_max&timezone=auto&forecast_days=5
    scan_interval: 3600
    sensor:
      - name: UV day 1
        value_template: "{{ value_json.daily.uv_index_max[0] }}"
      - name: UV day 2
        value_template: "{{ value_json.daily.uv_index_max[1] }}"
  - resource: https://air-quality-api.open-meteo.com/v1/air-quality?latitude=0&longitude=0&hourly=us_aqi&timezone=auto&forecast_days=5
    scan_interval: 3600
    sensor:
      - name: AQI day 1
        value_template: "{{ value_json.hourly.us_aqi[0:24] | select('number') | max }}"
      - name: AQI day 2
        value_template: "{{ value_json.hourly.us_aqi[24:48] | select('number') | max }}"
```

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

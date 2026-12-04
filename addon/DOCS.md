# inkdash

Serves the data for an e-ink dashboard from Home Assistant as one JSON document,
`/dashboard.json`, behind a bearer token.

## Installing as a local add-on

1. Run `scripts/addon-bundle.sh`, then copy `out/inkdash-addon/` to
   `/local_apps/inkdash/` on your Home Assistant host (`/addons/inkdash/` before Home
   Assistant 2026 renamed add-ons to apps), with the Samba or SSH add-on. With the SSH
   add-on, `scripts/addon-bundle.sh root@<host>` copies it for you. Don't copy all of
   `addon/`: `addon/dev/` holds your development options, tokens included.
2. In Home Assistant, open Settings, Apps (Add-ons), the store, the menu (three dots),
   and choose Check for updates (or run `ha store reload`). It appears under Local apps.
   To update it later, copy the new bundle the same way, then Rebuild it
   (`ha apps rebuild local_inkdash`).
3. Install it, fill in the Configuration tab, and start it.
4. The dashboard reads `http://<home-assistant-host>:8765/dashboard.json` with the
   header `Authorization: Bearer <dashboard_token>`. The container port is fixed at
   8765; to change the host port, use the Network section of the add-on.

The display itself uses the live socket, `ws://<home-assistant-host>:8765/live`, with
the same `Authorization: Bearer <dashboard_token>` header. The add-on pushes a new
dashboard whenever something visible changes, and a heartbeat every 60 seconds. The
display sends taps back over it (thermostat set points, lights and switches, completing a task, the cooking view).
`/dashboard.json` stays available for checking the data by hand.

At startup the add-on logs one warning for every configured entity ID that does not
exist in Home Assistant, listing up to 15 entities of the same domain.

## Options

| Option | Meaning |
| --- | --- |
| `dashboard_token` | Required. Secret the display sends as a bearer token. |
| `weather` | Required. Weather entity, e.g. `weather.home`. |
| `climate` | Optional. Thermostat entity for the climate card. |
| `climate_humidity` | Optional. Humidity sensor for the climate card, for thermostats that report it separately (Google Nest does). Without it, the card uses the thermostat's own humidity, if any. |
| `todoist_token` | Optional. Todoist API token; leave empty to hide tasks. |
| `todoist_filter` | Todoist filter for the task list. Default `today \| overdue`. |
| `calendars_exclude` | Calendar entity IDs to leave out. All other calendars are shown, except Todoist's (those tasks are in the to-do list). |
| `media_exclude` | Media player entity IDs to leave out of the activity panel (a TV that reports playing whenever an app is open). Players are read at startup. |
| `actions` | List of buttons for the Actions card, in order. Each is a `button` (`cook`, or a `light.`, `switch.` or `vacuum.` entity) and an optional `name` (the label; an entity falls back to its Home Assistant name, `cook` to "Cook"). A vacuum's button is solid while it cleans: a tap starts it, or sends it back to its dock. Three buttons show; list the ones you want first. Example: `- button: switch.eve_plug_1` with `name: Backyard`, then `- button: cook`. |
| `lights` | The old form of `actions`: a list of `entity` (a light entity) and `name` (the label shown). It still works while `actions` is empty, showing the lights only (a "Lights" card, no Cook button). |
| `mealie_url` | Optional. Your Mealie address, used only for recipe photos. On Home Assistant OS with the Mealie add-on: `http://a0d7b954-mealie:9001`. Without it, recipes show no photo. |
| `timer_speaker` | Optional. Media player that announces finished recipe timers (through a TTS entity: `tts.piper` if you have it, else the first one found). Without it, finished timers are silent. |
| `shopping_list` | Optional. To-do entity (for example `todo.shopping_list`) that a long press on a recipe's ingredient adds it to. Without it, a long press does nothing. |
| `car.battery` | Battery level sensor. Set it to enable the car card. |
| `car.limit` | AC charge limit number entity (shown while charging at home or on AC). |
| `car.dc_limit` | DC charge limit number entity (shown while DC fast charging). |
| `car.charging` | Binary sensor: charging. |
| `car.plugged` | Binary sensor: plugged in. |
| `car.time_to_full` | Sensor: estimated time to full. |
| `car.updated` | Sensor: when the car last reported. |
| `car.charger_power` | Sensor: the home charger's power draw. Above 0.5 kW the car counts as charging (AC). |
| `car.charging_power` | Sensor: the car's own charging power. Above 20 kW with the car charging counts as DC fast charging. |
| `car.lock` | Optional. The car's door lock entity (for example `lock.ioniq_5_door_lock`). The card's status line starts with "Locked" or "Unlocked" (bold); "open" counts as unlocked. Without it, or while the lock is unavailable, unknown, locking, unlocking or jammed, the line shows only the plug state. |
| `power.entity` | Whole-home power sensor. Set it to enable the Home card's "Last hour 2 kW" row (whole kW): the add-on averages it (less `power.exclude`) over the last hour itself, so the row moves slowly instead of with every wobble. After the add-on restarts, the average covers only the time since. |
| `power.exclude` | Power sensors to subtract (for example the car charger). |
| `power.notify_above_kw` | Show the row while the last hour's average is at least this many kW (default 1.5). |
| `garage.door` | Garage door cover entity. Set it to enable the garage notice. |
| `garage.after_minutes` | Minutes open before the notice appears (1 to 120, default 5). |
| `printer.state` | 3D printer status sensor. Set it to enable the printer card. |
| `printer.printing_states` | States that mean printing (default `printing`, `running`). |
| `printer.finishes_at` | Sensor: finish time. |
| `printer.remaining_minutes` | Sensor: minutes remaining. |
| `vacuum.entity` | Robot vacuum entity. Set it to enable the vacuum row. |
| `vacuum.battery` | Sensor: battery percent. "Ron charging" shows only while this (or the vacuum's `battery_level` attribute) is known and below 100. The level itself is never shown. |
| `litter_box.status` | Litter box status sensor. Set it to enable the litter box row. |
| `litter_box.waste_drawer` | Sensor: waste drawer fullness, percent. |
| `litter_box.litter_level` | Sensor: litter level, percent. |
| `litter_box.pet_weight` | Sensor: last pet weight. With a pet profile in the Whisker app, use the pet's own (`sensor.barry_weight`): its device carries the pet's name. |
| `litter_box.pet_visits` | Sensor: the pet's visits today (`sensor.barry_visits_today`), for the summary. |
| `litter_box.full_above` | Waste drawer percent at or above which "Empty litter box" shows (default 90). |
| `litter_box.litter_below` | Litter level percent below which "Add litter" shows (default 70). |
| `litter_box.pet_name` | Name shown for the pet. Default: the pet weight sensor's device name (a pet profile's name), else `Cat`. |
| `plants` | List of `name` (the label shown), `moisture` (soil moisture sensor, percent) and `below` (default 20). A plant is thirsty below `below` and stays thirsty until it reaches `below` + 5. An unavailable sensor shows no row and keeps its saved time. |
| `summary.models` | `ai_task` entities to try, in order, for the morning summary. |
| `summary.timeout_s` | Seconds to wait for each model. Default 90. |
| `summary.fallback` | `rules` (built-in summary) or `none`. |
| `summary.at` | Times of day (`HH:MM`) to generate the summary. Default `05:30`. |
| `summary.instructions` | The prompt the model gets before today's facts, replacing the built-in one (in `summary.py`). Leave it empty to use the built-in prompt, which follows the add-on's updates. The fit checks (three lines, 160 characters) apply either way. |

The display's Actions card shows at most three buttons; list the ones you want first. Each name shows under its button, and long ones are shortened (about 7 letters fit).

Home Assistant notifications show on the Home card until they are cleared in Home Assistant or until the midnight after they turn 12 hours old, whichever comes first. A print in progress shows in regular text: its finish time with am/pm, or "Printing" when there is none. With `vacuum` set, "Ron stuck" shows in bold, and "Ron vacuuming", "returning" or "charging" in regular text. With `litter_box` set, a full drawer, a fault or low litter shows in bold ("Empty litter box", "Add litter"), and "Litter box busy" and the pet's weight in regular text. Rows are in three priorities: first the safety rows (a garage open or unknown, "Ron stuck" or in error, a litter box fault), then the other bold rows (notifications, thirsty plants, "Empty litter box", "Add litter", a low EV), then the regular ones. Within each, the newest change comes first. Plant and litter times survive an add-on restart.

## Cooking

The Cook button on the Actions card (list `cook` in `actions`) opens a recipe
picker on the display: today's meal plan, recently opened recipes, and Mealie's
categories. Tapping a recipe opens it as a card with a photo, the ingredients
and the method. While it is open the time, timers, music and the Home card stay
on screen; the other cards are hidden.

- **Needs** Home Assistant's Mealie integration, with your Mealie set up in it.
  The add-on reads recipes through it, so it needs no Mealie login. It looks for
  the Mealie entry when it starts, and again when Cook is tapped (at most every
  30 seconds), so there is no need to restart it after adding the integration.
  Without it, tapping Cook shows "Cook failed" on the Home card, and the add-on's
  log says "Mealie not set up".
- **Photos** come straight from Mealie's web server, so set `mealie_url`. On
  Home Assistant OS with the Mealie add-on that is `http://a0d7b954-mealie:9001`.
  The add-on serves the photo greyscale; it keeps only the open recipe's.
- **Crossing off** an ingredient is kept with the recipe. Reopening the same
  recipe within 12 hours keeps it; another recipe starts fresh.
- **Shopping list:** with `shopping_list` set, a long press on an ingredient adds
  it (quantity and name) to that Home Assistant to-do list.
- **Timers:** a time in a step (such as "8 minutes"; for a range like "2 to 3
  hours", the shorter) starts a timer named "Step 5". It shows in the timers
  panel like a voice timer and can be paused, resumed, cancelled or dismissed.
  The add-on runs it, so it survives a restart. When it finishes, the add-on has
  `timer_speaker` say "Step 5 timer is done", once. A finished timer drops off
  after 12 hours.
- **Back to the picker:** a swipe in from the left edge on a recipe returns to the
  picker; reopening that recipe within 12 hours keeps its crossed-off ingredients.
- **Closing:** tap ×. A recipe or picker nobody has tapped for 12 hours closes
  itself, unless a timer started from it is still running.

## Timers and media

While a timer runs or media plays, the display shows it in place of the artwork.

- **Timers** come from voice devices. The device must be an ESPHome voice device with timers enabled: in Home Assistant 2026.12 only ESPHome devices get a timer list. Timers set on a phone aren't shown. A timer without a name is shown by its length ("10 min", "1 hr 31 min"). Timers are listed by when they finish, those already finished first. Tapping a finished timer dismisses it in Home Assistant; a running timer can be paused, resumed or cancelled. A finished timer drops off after 12 hours.
- **Media** is every media player that is playing, or paused for less than 15 minutes. List a player in `media_exclude` to leave it out. A player is named by its device; a Spotify player is named "Spotify · <the device it plays on>" (its `source`).

The add-on fetches each cover from Home Assistant and serves it, greyscale, at `/media/<player>-row.png` (157 px square) and `/media/<player>-hero.png` (543 px square), with the same token as the dashboard data. It keeps only the covers of the players shown.

The lists of calendars, timer lists (voice devices) and media players are read once
when the add-on starts. After adding a calendar, a voice device or a player to Home
Assistant, restart the add-on to pick it up.

The add-on keeps a 30-day log of the summaries it wrote in `/data/summary-log.jsonl`.
It contains calendar event titles and house facts, so it stays inside the add-on's
private `/data` folder; it is not served anywhere.

## Artwork

The add-on also serves the display's artwork: 289 CC0 and public-domain
works (prints, drawings, paintings, naturalist plates) listed in
`inkdash_bridge/art/catalog.json`. The catalog's `schedule` names the work of
each day from its start date (`ids[0]` on `start`, `ids[1]` the day after); on a
day it doesn't cover, the display picks a random work from the date. A work is downloaded from its museum when the
display first asks for it, rendered greyscale, and kept in `/data/art` (about 1 MB
a work: a 600 × 682 panel and a 1696 × 1000 gallery image; the source scan is not
kept). When it serves a work, the add-on also fetches the schedule's next work and
the works either side of it in the catalog, one download at a time, so tomorrow's
work and the gallery's next step are ready. It never fetches the whole list at once, which got it rate limited.
The cache holds at most 10 MB (some 9 works); past that, the works used least
recently are deleted. The add-on needs internet access for this.

When a museum refuses a download (rate limited, a server error, or no answer),
the add-on leaves that museum alone for a minute, doubling up to an hour (with
some jitter), or as long as its `Retry-After` asks; a download that works resets
the wait. Meanwhile the works the display asked for are downloaded by the add-on
itself as soon as the wait is over, and requests for the same work share one
download. Downloads identify themselves with a descriptive User-Agent, as
Wikimedia asks, that names no person or house.

The display reads `/art/catalog.json`, `/art/<id>-panel.png` and `/art/<id>-full.png`
with the same token as the dashboard data. While the work's museum is being left
alone, an image request gets 503 with `Retry-After` set to the time left; a work
the museum refuses for good (such as a 404) gets 502. The display keeps the
artwork it is showing and asks again: after `Retry-After`, or else after a minute,
doubling up to 30 minutes.

Turn on the add-on's Watchdog (Info tab) so Home Assistant restarts it if it stops
responding.

A device section (`car`, `power`, `garage`, `printer`, `vacuum`, `litter_box`) with none of its keys set is
treated as not configured.

## Tablet battery

The tablet reads its own battery. The dashboard doesn't show it yet (a place for
the tablet's own status is being designed). At 5% the tablet shows a full-screen
"Battery empty" and stops updating, to save what is left. It leaves that screen when
it is charging or back above 10%.

The tablet also reports its battery to the add-on, which publishes three entities in
Home Assistant:

| Entity | State | Attributes |
|---|---|---|
| `sensor.inkdash_tablet_battery` | charge, 0 to 100 (%) | unit `%`, device_class `battery` |
| `binary_sensor.inkdash_tablet_charging` | `on` while charging | device_class `battery_charging` |
| `binary_sensor.inkdash_tablet_connected` | `on` while the tablet's live connection is open | device_class `connectivity` |

Battery and charging update when the tablet connects and then once an hour. Connected
goes `off` as soon as the tablet's last connection closes, or within a few minutes if
the tablet goes silent.

These entities are not stored by Home Assistant, so a Home Assistant restart loses
them until the add-on publishes them again. It does so automatically when it
reconnects.

Example automation. Replace `notify.mobile_app_<your_phone>` with your phone's notify action:

```yaml
alias: inkdash tablet battery
mode: queued
triggers:
  - trigger: numeric_state
    entity_id: sensor.inkdash_tablet_battery
    below: 20
    id: low
  - trigger: state
    entity_id: binary_sensor.inkdash_tablet_charging
    from: "on"
    to: "off"
    id: unplugged
  - trigger: state
    entity_id: binary_sensor.inkdash_tablet_connected
    to: "off"
    for: "00:15:00"
    id: offline
actions:
  - choose:
      - conditions:
          - condition: trigger
            id: low
          - condition: state
            entity_id: binary_sensor.inkdash_tablet_charging
            state: "off"
        sequence:
          - action: notify.mobile_app_<your_phone>
            data:
              message: "The inkdash tablet is below 20%. Charge it."
      - conditions:
          - condition: trigger
            id: unplugged
          - condition: numeric_state
            entity_id: sensor.inkdash_tablet_battery
            below: 20
        sequence:
          - action: notify.mobile_app_<your_phone>
            data:
              message: "The inkdash tablet is below 20%. Charge it."
      - conditions:
          - condition: trigger
            id: offline
        sequence:
          - action: notify.mobile_app_<your_phone>
            data:
              message: "The inkdash tablet has been offline for 15 minutes."
```

## Finding entity IDs: the `inventory` command

`inventory` lists candidate entities by domain, with state and friendly name. Run it
on a computer with the bridge installed, using a long-lived access token from your
Home Assistant profile page:

```
HA_TOKEN=<token> python3 -m inkdash_bridge inventory --ha-url http://homeassistant.local:8123
```

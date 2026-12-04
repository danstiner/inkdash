# Plan: real data for inkdash

How the dashboard gets its data: Home Assistant, Google Calendar, Todoist,
weather, the thermostat, lights, car and house sensors, and a summary written
by a language model. It also covers how taps on the screen get back to them, and
the cooking view (recipes from Mealie, step timers).

The app already defines what it needs: `data/fake-data.json` is the whole
contract (see README, *Data*). This plan is about producing that JSON from real
sources, keeping it live, and carrying actions back.

## Decisions so far

| Topic | Decision |
|---|---|
| Hub | Home Assistant, running Home Assistant OS in a VM |
| Service | an **inkdash add-on** next to Home Assistant, with its own port and its own token |
| Calendars | every Google calendar Home Assistant knows about, minus an exclude list. All-day events appear as **untimed rows** |
| To-dos | **Todoist's Today view**: what its home page shows, in its order |
| Thermostat | Nest, through Home Assistant's Google Nest integration. The Heat card also shows **indoor humidity** |
| Car | Hyundai Ioniq 5 (Hyundai Bluelink) and its **Emporia Level 2 charger**, both through Home Assistant |
| Power | Emporia Vue, through Home Assistant |
| Garage | ratgdo, through Home Assistant |
| Printer | yes, through Home Assistant (entities picked in Phase 0) |
| Vacuum | Ron, an iRobot Roomba, through Home Assistant's Roomba integration |
| Litter box | Litter-Robot 4, through Home Assistant |
| Smart locks | none |
| Plant sensors | later: thirsty plants become Home exceptions |
| Action cards | the four from the design for v0; the contract is shaped so cards become configurable later. The second is the **Actions** card: lights, switches and a Cook button, picked in the options |
| Recipes | **Mealie**, read through Home Assistant's Mealie integration; the add-on keeps the open recipe and runs the step timers |
| Weather | NWS |
| Summary | Home Assistant **AI Task** entities tried in order: Ollama on the desktop, then Claude; a rule-based sentence if both fail |
| Panel | partial refresh under 100 ms, so updates show promptly. A full refresh after **30 partial updates** (a guess, tunable) and once overnight |

## Architecture

```
 Google Calendar ─┐     ┌──────────────── Home Assistant OS (VM) ─────────────────┐
 Weather (NWS) ───┤     │                                                         │
 Nest, lights ────┼────>│  HA Core ──ws://supervisor/core/websocket──> inkdash    │── :8765 (LAN only) ──> inkdash app (e-ink)
 Ioniq 5 ─────────┤     │  integrations                                 add-on    │<── actions ──────────   holds only the
 Emporia, ratgdo ─┤     └──────────────────────────────────────────────┬──────────┘                          inkdash token
 printer, Ron ────┤                                                    │
 Ollama, Claude ──┘                             Todoist API <──────────┘  (Today view: read + complete)
```

- **Home Assistant does most integrations.** Google Calendar, NWS, Nest, the
  lights, the Ioniq 5, the Emporia monitor and the ratgdo are all there
  already. Each upstream account is set up once, there.
- **The inkdash add-on** is a small Python service in its own container, which
  Home Assistant starts, restarts, backs up and shows logs for. Recent Home
  Assistant docs call add-ons "apps".
  - It reads Home Assistant through the public WebSocket API, using the token
    the Supervisor gives every add-on (`SUPERVISOR_TOKEN`).
  - It builds the dashboard JSON and serves it on its own port, behind its own
    token.
  - It carries out the dashboard's actions, and only for the entities it is
    configured with.
- **One direct connection, where Home Assistant falls short: Todoist.** Home
  Assistant splits Todoist into one list per project, and drops priorities and
  the Today view's order, so it can't reproduce that view. The summary models
  go through Home Assistant too: its Ollama and Anthropic integrations both
  provide AI Task entities.
- **No Home Assistant token leaves the VM.** The Supervisor token acts as an
  administrator, but it exists only inside the add-on's container. The screen
  holds an inkdash token that can do nothing beyond the dashboard's actions.

### Why an add-on

| | **Add-on** (chosen) | **Custom integration** (fallback for non-OS installs) |
|---|---|---|
| What it is | Its own container, supervised by Home Assistant | Python code inside Home Assistant's own process |
| If our code has a bug | Only the add-on is affected | It can slow down or crash Home Assistant and every automation |
| Home Assistant upgrades | The public WebSocket API rarely breaks | Internal Python APIs change between monthly releases |
| How the screen reaches it | Its own port, LAN only; Nabu Casa doesn't forward it | Paths on Home Assistant's port, so it's reachable wherever Home Assistant is |
| Development | The same code runs on a laptop against Home Assistant | Every change means restarting Home Assistant |
| Setup | An options form where you type entity IDs | A native setup screen with entity pickers |

Options ruled out:

- **A read-only Home Assistant token.** Home Assistant doesn't offer one.
  - A long-lived token carries all of its user's rights, and a non-admin user
    can still control every device.
  - The hidden *Read only* group can only be assigned by editing
    `.storage/auth`, and it only restricts APIs whose code checks it. A
    community test found such a user's token could still read history.
  - The dashboard needs writes anyway.
- **A separate container on another machine.** It needs a full-power
  long-lived token stored on that machine.
- **The app talking to Home Assistant directly.** That puts a full-power token
  on the device and the shaping logic in QML.

## Source by source

The add-on connects to `ws://supervisor/core/websocket` and authenticates with
`SUPERVISOR_TOKEN`. During development, it connects to
`ws://<ha>:8123/api/websocket` with a personal token instead.

- It subscribes to its entities with `subscribe_entities` and an
  `entity_ids` list. The first message carries their full states, and later
  ones only the changes.
- For calendar events and forecasts, it uses `call_service` with
  `"return_response": true`.
- It sends a `ping` every 30 s, and reconnects with backoff when the connection
  drops, for example while Home Assistant restarts.

### Weather (NWS)

| Field | Source | Refresh | Notes |
|---|---|---|---|
| `condition`, `temperature` | `weather.<nws>`: its state and its `temperature` attribute | live | The state is already one of HA's condition names, which the icons use. |
| `high`, `low`, `daily[3]` | `weather.get_forecasts`, `type: twice_daily` | when the weather entity changes, and hourly | NWS has no `daily` forecast, so the add-on pairs each day and night into a high and low. Match by **local date**, not position: in the evening, the first entry may already be tomorrow. |
| (for the summary) | `weather.get_forecasts`, `type: hourly`, for the rest of today | same | Needed for "showers ease by mid-afternoon". |

### Calendar (Google, through Home Assistant)

- **Which calendars.** One Google account usually has several calendars:
  your own, shared ones (family), work, and subscribed ones (Birthdays,
  "Holidays in United States", a school or sports calendar). Home Assistant's
  Google Calendar integration creates one `calendar.*` entity for each. The
  add-on reads **all of them** and drops duplicates (same title and start).
  The `calendars_exclude` option lists any that shouldn't appear, such as
  work. Calendars from Home Assistant's Todoist integration (one per
  project) are always skipped, since those tasks are already in the to-do list.
- **Fetching:** `calendar.get_events` for three local days, from today's
  00:00 to 00:00 three days later, in Home Assistant's time zone
  (`get_config`). Every 5 minutes, and whenever a calendar entity changes.
- **Three days.** The contract has `calendar.days`: 3 entries, today first,
  each `{"date": "YYYY-MM-DD", "events": [...]}`. An event looks like one in
  `calendar.today`: `title` and `allDay`, or `start` and `end` as "HH:MM",
  clamped to "00:00" and "23:59". An event cut at the day's start also has
  `from`, its real start, and one cut at the day's end `until`, its real end
  ("HH:MM", or "YYYY-MM-DD HH:MM" when that is on another day); one cut at
  both has both. An event ending exactly at midnight isn't cut: it ends
  "23:59", with no `until`. The app's three-day view (tap TODAY) reads it.
  `calendar.today` is unchanged. The summary's event details still come only
  from today's events.
- **All-day events** (holidays, birthdays, "Mom visiting") become **untimed
  rows** at the top of Today, starting at the left edge without the time
  column. They also go to the summary.
  - In the contract they appear as `{"title": "Thanksgiving", "allDay": true}`.
  - They count as lasting all day, so they are never treated as finished
    while the day lasts. When rows run short, finished timed events still drop
    off first.

### To-dos (Todoist's Today view)

- **What shows:** the add-on reads the tasks straight from Todoist's API, using
  the filter `today | overdue`. This is what Todoist's Today view shows, across
  all projects.
  - The `todoist_filter` option takes any Todoist filter, in case your home
    view is a project or a saved filter instead.
  - Results are sorted the way the Today view sorts them: overdue first, then
    by its manual order (`day_order`). Check the order against the Todoist app
    in Phase 0.
- **Overdue:** each task carries its `due` date (ISO, or `null`) and `overdue`
  (due before today). The app shows an overdue task's due date beside it.
- **Ticking off a task** closes it in Todoist, which also advances recurring
  tasks the way Todoist does.
- **Refresh:** every 60 s, and right after a completion.
- **Why not through Home Assistant:** Home Assistant's Todoist integration
  splits tasks into one to-do list per project, and drops priority and the
  Today view's order, so the Today view can't be rebuilt from it. It stays a
  fallback.
- **Cost:** a Todoist API token (Todoist → Settings → Integrations →
  Developer). It gives full access to the Todoist account, so it lives in the
  add-on's options as a password field and never reaches the screen.

### Thermostat (Nest, through Home Assistant)

- **Source:** the `climate.*` entity from Home Assistant's Google Nest
  integration. Nest's own setup requires Google's Device Access program and a
  Pub/Sub subscription, done once in Home Assistant.
- **Fields:**
  - the state (`hvac_mode`: heat, cool, heat_cool or off),
  - `hvac_action`, `current_temperature` and `current_humidity`, or a separate
    humidity sensor (`climate_humidity`, needed for Google Nest). The grey line
    reads "Heating · RH 38%".
  - the set point: `temperature`, or `target_temp_low` / `target_temp_high` in
    `heat_cool` mode.

  The card already follows the mode: it is **Heat**, or **Cool** while
  cooling.
- **Changing the set point:** taps are gathered until they stop for about
  1.5 s, then sent as one `climate.set_temperature`. That also stays clear of
  Nest's command rate limits.
- **Confirmation:** Nest reports the new state a few seconds later, which is
  well inside the 15 s window the screen waits.

### Actions card (lights, switches, Cook)

The `actions` option lists up to three buttons, in order. Each is a `button`
(`cook`, or a `light.`, `switch.` or `vacuum.` entity) with an optional `name`.

- A light or switch button shows the entity's on/off state. The name is the
  option's `name`, else the entity's friendly name, else its object id.
- A vacuum button (`"kind": "vacuum"`) is on while the vacuum's state is `cleaning`,
  and named the same way.
- The `cook` button opens the cooking view (see Cooking). Its name is "Cook"
  unless the option says otherwise.
- The card is labelled "Actions". More than three buttons are cut.
- **The old `lights` option** (`entity`, `name`) still works while `actions`
  is empty: the card is then labelled "Lights", has those lights only and no
  Cook button. With neither option there is no card.

### Car (Ioniq 5, through Hyundai Bluelink)

This assumes the usual integration for Hyundai, *Kia Uvo / Hyundai Bluelink*
(`kia_uvo`, from HACS). Its entities, by key (Home Assistant prefixes the IDs
with the car's name):

| Card field | Entity | Notes |
|---|---|---|
| `battery` | sensor `ev_battery_percentage` | % |
| `limit` | number `ev_charge_limits_ac`, or `ev_charge_limits_dc` while DC fast charging | Only while charging; `null` otherwise. AC is the home charger drawing power; DC is the car reporting more than 20 kW (`charging_power`). 50–100 in steps of 10. |
| charging | the Emporia charger's power sensor, over 0.5 kW; otherwise binary_sensor `ev_battery_is_charging` | The charger reports every minute; the car's flag can be 30 minutes old. |
| plugged in | binary_sensor `ev_battery_is_plugged_in` | |
| time to full | sensor `ev_estimated_current_charge_duration` | minutes |
| data time | sensor `last_updated_at` | when the car last reported |

- **The data lags.** The integration reads Hyundai's cloud copy of the car's
  status every 30 minutes by default. It asks the car itself for fresh data
  much less often (by default about once a day, and never 22:00–07:00),
  because waking the car drains its 12 V battery. So the card can be half an
  hour or more behind while charging.
- **`readyAt` is the data time plus time to full**, not now plus time to full.
  Otherwise a stale reading would push the finish time later at every
  refresh. It is rounded to 5 minutes.
- The battery figure is the last one reported. The add-on doesn't estimate
  the charge in between, and it never asks the car to wake up.
- **The line:** "To 80% · 11:40 pm" while charging, "Plugged in" when plugged
  in and not charging (at the limit, or waiting for a schedule), otherwise
  "Not plugged in".

### Power (Emporia Vue)

- **Source:** the HACS *Emporia Vue* integration (`emporia_vue`, through
  Emporia's cloud). Its "Power Minute Average" sensors are in W and update
  once a minute. The whole-house figure is the sensor on the monitor's own
  device; each branch circuit gets a device of its own.
- **Shown as** "Using 1.8 kW": converted to kW and rounded to 0.1. It appears
  above `notify_above_kw` and goes away below the threshold minus 0.2 kW, so
  it doesn't flicker around the line.
- **The car.** The Emporia Level 2 charger draws about 7–11 kW while the
  Ioniq 5 charges, and that load shows up in the house total. The add-on
  subtracts the charger's power sensor (`power.exclude`), so the alert means
  the house, not the car. (If the house total turns out not to include the
  charger, `exclude` stays empty.)
- **The threshold:** pick it in Phase 0 from a week of Emporia history, so the
  row means "more than usual" rather than "the furnace fan is on".
- If the Vue is ever flashed with ESPHome, power arrives every few seconds
  instead. The rounding and the visible-change filter keep that from
  redrawing more often.

### Garage (ratgdo)

This assumes ratgdo's ESPHome firmware, its default. The entities used:

- `cover.<ratgdo>_door`: open, closed, opening or closing.
- `binary_sensor.<ratgdo>_obstruction`: not shown. The beam breaks every time
  someone walks through.
- `lock.<ratgdo>_lock_remotes` locks out the wireless remotes; it isn't a door
  lock. Locks are listed explicitly in the options, so it never counts as
  one, and it shouldn't be listed there.

On the Home card:

- **"Garage open since 3:10"**, bold, with the garage icon. A clock time
  rather than "12 min" means the row doesn't redraw every minute.
- It appears only once the door has been open for `after_minutes` (default 5),
  so driving out doesn't flash the screen twice. Opening and closing count as
  open until the door reports closed.
- **A closed garage shows nothing.** The Home card lists only exceptions, and
  shows just its label when all is well.
- Closing the door from the screen isn't in v0. Later it could be a tap on the
  row with a confirmation, for closing only, never opening.

### Printer

- **Source:** any state sensor plus either an end-time (timestamp) sensor or a
  remaining-minutes sensor. Bambu Lab, Prusa and OctoPrint integrations all
  have both; Phase 0 picks the entities.
- **Shown as** "Printing" with the finish time ("3:50", or only the day, "Sat", when it isn't today; the summary still gets the date and time) right-aligned as the row's `detail` (just "Printing" without an end time), regular weight (see DESIGN.md for the tiers), while the state
  is one of `printing_states` (default `printing`, `running`). The end time is
  rounded to 5 minutes, so the row doesn't redraw as the estimate wobbles.

### Vacuum (Ron, a Roomba)

- **Source:** one `vacuum.<x>` entity (Home Assistant's Roomba integration).
  Rows are labelled with its friendly name ("Ron"), else the object id.
- **"Ron stuck"**, bold, when the state is `error` or the `status` attribute
  contains "stuck". With an `error` attribute and no "stuck", it reads
  "Ron: <error>".
- **"Ron vacuuming"**, **"Ron returning"** (state `cleaning`, `returning`) and
  **"Ron charging"**, regular weight. Charging needs the state `docked`, a
  `status` containing "charg" and a known battery level below 100: the Roomba
  integration says "Charging" for as long as it sits on the dock, even full.
  The level comes from the optional `battery` sensor, else the entity's
  `battery_level` attribute; with neither, there is no charging row.
- Anything else (docked and full, idle, paused, unavailable) shows nothing.
  The battery level is never shown: it would redraw every few percent.

### Litter box (Litter-Robot 4)

- **Source:** the `status_code` sensor, plus optional sensors for the waste
  drawer (percent), litter level (percent) and last pet weight.
- **Bold:** "Empty litter box" (`df1`, `df2`, or the drawer at or above
  `full_above`, default 90); "Litter box full" instead of that for `dfs`,
  `sdf`; "Litter box stuck" (`otf`, `dpf`, `hpf`, `dhf`); "Litter box pinch"
  (`pd`, `spf`); "Litter box fault" (`csf`, `scf`, `br`); "Litter box off"
  (`off`, `offline`); "Add litter" when the litter level is below
  `litter_below` (default 70); once shown it stays until the level reaches
  `litter_below` + 5, so a level near the threshold doesn't flap. Several can
  show at once.
- **Regular weight:** "Litter box busy" (`ccp`, `ec`: a clean or empty
  cycle), and the pet's weight, "Barry 10.5 lb" (one decimal, the sensor's
  unit), only when the weight is above 0 (the Litter-Robot reports 0 before any
  weighing). The name is `pet_name`, else the weight sensor's device's name (a
  Whisker pet profile makes a device per pet: `sensor.barry_weight`), else
  "Cat". The pet's visits today (`pet_visits`) go only to the summary: on the
  card they would redraw after every visit.
- Ready, cycle-complete, paused, powering up and unknown codes show nothing.

**Order of the Home rows.** The tiers stay: the app's own rows ("Offline
since …", "Couldn't reach …") first, then bold rows, then regular rows. Within
the add-on's two tiers, the row whose state changed most recently comes first.
A new reading of the same state (power from 1.8 to 1.9 kW, the charge from 72%
to 73%) isn't a change, so rows don't reshuffle on every reading. Where the
add-on gets each time:

- Bold rows: a notification's `created_at`; the garage door's `last_changed`;
  a plant from when it became thirsty (kept by the add-on); the vacuum's and
  the litter box's `last_changed`.
- Regular rows: the printer state's last change, power's threshold crossing,
  Ron's state change, the litter status change for "busy", and the last change
  of the weight row's displayed text (a re-weigh that rounds to the same text
  doesn't move it).
- Times the add-on records itself reset to its start time after a restart.

Ties keep this order: notifications, garage, plants, printer, power, Ron,
litter box, EV.

**The EV row.** With the `car` option set and the battery known, the Home card
gets a row: "EV 72%", or "EV 72% → 80%" while charging with a limit (no finish
time: it wouldn't fit the card). The icon is a car seen from the side, with
a bolt above it while charging. Below 20% the row is bold; otherwise it is a regular row. Its time
is when the charge state or the 20% line last changed. No row when the charge
is unknown.

The row carries `"hideWith": "car"`: the app leaves out any row whose
`hideWith` card type is on screen, before counting "+N more". So the EV row
shows only while the EV card is hidden (while cooking). The summary's house
facts leave such rows out, since the car has its own facts.

### Locks

None. Lock rows aren't built until there's a lock.

### Activity: timers and media

Shown in place of the artwork while something is active (DESIGN.md has the look). It is the contract's `activity` key, absent when nothing is active.

- **Timers:** voice timers through Home Assistant's `timer_list` entities. At startup the add-on finds every `timer_list.*` and subscribes to each with `timer_list/item/subscribe`: a snapshot, then change events. A failed subscription is logged once and leaves that list empty. A list added later needs an add-on restart. Phone timers and `timer.*` helpers are not followed.
  - Counts: active and paused timers; a finished timer for 12 hours after `ended_at`, unless removed sooner. Never cancelled.
  - Name: the timer's `name`, else its length in words ("45 sec", "10 min", "90 min", "1 hr 31 min", "2 hr").
  - Order: by completion time: finished timers first, oldest-finished first, then the rest by when each would finish, soonest first (paused: now plus what remains).
  - `finishesAt` is ISO with the house's offset; `remaining` (seconds) only when paused. The tablet works the countdown out itself on its minute tick, so nothing is pushed for it.
- **Media:** every `media_player.*` not in `media_exclude`, from the state feed. A player counts while `playing`, and while `paused` for 15 minutes after its state changed (`last_changed`). Most recent first. Name: the device's name, else `friendly_name`; for a Spotify player (entity platform `spotify`, read from the entity registry with the device names) with a non-empty `source` attribute, `Spotify · <source>`. `canPrevious` / `canNext` come from `supported_features` (bits 16 and 32), `canVolume` from bit 4 (VOLUME_SET) or 1024 (VOLUME_STEP).
- **15-minute and 12-hour rules:** neither moment is a state change, so after each build the add-on schedules one rebuild for the soonest of them. When a player passes its 15 minutes, or a finished timer its 12 hours, `activity` changes and is pushed.
- **Covers:** `entity_picture` is fetched from Home Assistant (its token goes only to Home Assistant's own origin), rendered greyscale, square and centre-cropped, at 157 px (`row`) and 543 px (`hero`), and served at `/media/<key>-<kind>.png?v=<rev>` (`key` the player's object id; `rev` the first 10 hex of the picture URL's sha1) behind the dashboard token. The contract carries `cover: {key, rev}`, or null when there is none. Only covers of players shown are kept.
- **Actions:** the entity must be a discovered timer list or a watched player.

  | Tap | Message | Carried out as |
  |---|---|---|
  | Finished timer | `timer.dismiss` `{entity, timer}` | `timer_list.remove_timer` |
  | Cancel | `timer.cancel` `{entity, timer}` | `timer_list.cancel_timer` |
  | Pause | `timer.pause` `{entity, timer}` | `timer_list.pause_timer` |
  | Resume | `timer.resume` `{entity, timer}` | `timer_list.unpause_timer` |
  | Play/pause, next, previous | `media.play_pause` / `media.next` / `media.previous` `{entity}` | `media_player.media_play_pause` / `media_next_track` / `media_previous_track` |
  | Volume down, up | `media.volume_down` / `media.volume_up` `{entity}` | `media_player.volume_down` / `volume_up` |

  The timer's id travels as `timer`: the app uses `id` for its own request id.

- **Kitchen timers** (started from a recipe step, see Cooking) appear in
  `activity.timers` like voice timers, with `entity: "inkdash.kitchen"`, ids
  `k1`, `k2`, … and the name "Step N" (the 1-based step number). The same four
  timer actions with that entity go to the add-on, not to a `timer_list`.

### Plants (later)

- **Source:** a moisture sensor per plant, with a threshold.
- **Shown as** one Home row, so several plants don't crowd out the rest:
  "Fern needs water", "Fern and Basil need water", "3 plants need water".
- A plant counts as thirsty below `below` and stops counting 5 points above
  it, so a reading near the line doesn't flicker.

The artwork comes from the add-on too: `GET /art/catalog.json` and `GET /art/<id>-panel.png` / `-full.png`,
behind the same token. The catalog's `schedule` (`start`, an ISO date, and `ids`) names the artwork of each day: `ids[n]` shows n days after `start`, by the house's date; on other days the display picks a random work from the date. Cover pictures are at `GET /media/<key>-row.png` and `-hero.png`. See the Artwork section of [`addon/DOCS.md`](addon/DOCS.md).

## Cooking (recipes from Mealie)

The add-on keeps the cooking state, so the tablet only shows it and taps
change it. DESIGN.md has the look; `docs/superpowers/specs/2026-11-28-recipe-card-design.md`
has the reasons.

- **Source:** Home Assistant's Mealie integration, through three actions with
  responses over the existing WebSocket: `mealie.get_recipes`,
  `mealie.get_recipe` and `mealie.get_mealplan`. The Mealie config entry is
  looked up at startup and again on a Cook tap while there is none (at most
  every 30 s), so adding the integration needs no restart. Without an entry
  `cooking.picker` is refused with "Mealie not set up" (in the add-on's log);
  the app shows its own "Cook failed" row. A meal plan that can't be read
  leaves PLANNED TODAY out rather than failing the picker.
- **Categories** come from the recipe summaries (tags if there are no
  categories; "All recipes" if neither). When "All recipes" is the only list,
  the picker shows its recipes directly under BROWSE.
- **Durations** are found in each step's text: numbers, decimals, fractions
  and mixed numbers ("1 1/2", "1-1/2", "1 ½"); minutes, hours and seconds;
  compounds ("1 hour 30 minutes", "1 hour and 30 minutes", "1 hr, 30 min");
  ranges ("2 to 3 hours"), which count as the shorter time.
- **Photos:** Mealie serves its images from its own web server, which the
  tablet can't reach. The `mealie_url` option gives the add-on its address (on
  Home Assistant OS, `http://a0d7b954-mealie:9001`). The add-on downloads
  `<mealie_url>/api/media/recipes/<id>/images/original.webp` once, without a
  login (Mealie doesn't ask for one), renders it grey at 549 × 789 (scaled to
  cover the largest box the side column gives it, centre-cropped; the app crops
  it further when timer rows take room), and serves it at
  `GET /recipe/<key>-side.png` behind the dashboard token. Only the open recipe's photo is kept. Without `mealie_url`, no photos.
- **State** is kept in `cooking.json` in `/data`: the view, the open recipe,
  what is crossed off, the last 10 recipes opened. Reopening the same recipe
  within 12 hours of closing it keeps what was crossed off; another recipe
  starts fresh. A view with no tap on it for 12 hours closes, unless a timer
  started from it is still running.

### The `cooking` key

Absent when nothing is open. Two shapes:

```json
{"view": "picker",
 "planned": [{"id": "…", "name": "Short ribs", "meal": "dinner"}],
 "recent": [{"id": "…", "name": "Short ribs"}],
 "categories": [{"name": "Mains", "recipes": [{"id": "…", "name": "Short ribs"}]}]}

{"view": "recipe", "canShop": true,
 "recipe": {"id": "…", "name": "Short ribs", "meta": "Serves 4 · 3 hr 30 min",
            "photo": {"key": "…", "rev": "…"},
            "ingredients": [{"id": "…", "quantity": "2 cups", "text": "dry red wine", "crossed": false}],
            "steps": [{"text": "Simmer for about 8 minutes.",
                       "durations": [{"start": 17, "end": 26, "seconds": 480}]}]}}
```

- `planned` is today's meal plan entries that have a recipe (house time zone),
  in breakfast, lunch, dinner, side order. `recent` is newest first.
  `categories` hold Mealie's categories, names sorted, recipes A to Z.
- `meta` is "" when there is nothing to show. It reads "Serves 4" from
  Mealie's servings, else "12 pretzels" from its yield quantity and unit (a
  unit with no quantity is left out), then the total time. `photo` is `null` without one;
  the app fetches `recipe/<key>-side.png?v=<rev>` relative to the data's address.
- `canShop` is true when `shopping_list` is set (it turns on the long press that adds an ingredient).
- `start` and `end` are offsets of the duration in `text` in UTF-16 code
  units (as JavaScript strings count them, so an emoji counts two), `end`
  exclusive. `seconds` is for the add-on's use; the app sends step and
  duration indexes, never seconds.

### Cooking actions

All allowlisted, and each one counts as a tap for the 12-hour idle rule.

| Tap | Message | Carried out as |
|---|---|---|
| Cook | `cooking.picker` `{}` | Fetch recipes and today's plan, show the picker. Refused with "Mealie not set up" without a Mealie entry. |
| A recipe title | `cooking.open` `{recipe}` | The id must be in the picker's lists or the recent list. The card appears only after the recipe has been fetched, and not at all if the view was closed or changed meanwhile (the reply is still ok). |
| × | `cooking.close` `{}` | Close the picker or recipe. |
| An ingredient | `cooking.cross` `{ingredient, crossed}` | Cross it off or bring it back; an unknown id is refused. |
| + | `cooking.shop` `{ingredient}` | `todo.add_item` on `shopping_list`, the item being quantity and text. Refused with "No shopping list" when unset. |
| A duration | `cooking.timer` `{step, duration}` | Start a kitchen timer named "Step N". The indexes must exist in the open recipe. Starting one that is already running or paused does nothing. |

### Kitchen timers

There is no Home Assistant voice satellite yet, and the tablet can't make a
sound, so the add-on runs the step timers itself (`kitchen_timers.py`).

- They show in `activity.timers` (see Activity: timers and media), in the same
  order as voice timers. A finished one stays until dismissed, or 12 hours.
- They are kept in `kitchen-timers.json` in `/data` and survive a restart.
  One that finished while the add-on was down shows as finished, and is
  announced only if it finished less than 2 minutes before the add-on came back.
- When one finishes the add-on calls `tts.speak` on a TTS entity (`tts.piper`
  if there is one, else the first `tts.*`), with `media_player_entity_id` set
  to the `timer_speaker` option and the message "Step 5 timer is done". Once
  only. Without `timer_speaker` or a TTS entity it is silent and the row just
  inverts.

## The contract, shaped for configurable cards

For v0, the bottom row stays the four cards from the design. To let it become
configurable later without breaking the screen, the contract describes the
cards as an ordered, typed list, and the add-on does the deciding:

```json
"cards": [
  {"type": "climate", "entity": "climate.hallway", "mode": "heat", "action": "heating",
   "current": 66, "humidity": 38, "heatTo": 68, "coolTo": 76},
  {"type": "actions", "label": "Actions", "buttons": [
    {"kind": "light", "entity": "light.kitchen", "name": "Kitchen", "on": true},
    {"kind": "cook", "name": "Cook"}]},
  {"type": "car", "battery": 72, "limit": 80, "line": "To 80% · 11:40 pm"},
  {"type": "status", "label": "Home", "rows": [
    {"icon": "bolt", "text": "Using 1.8 kW", "strong": false},
    {"icon": "battery", "text": "EV 72%", "strong": false, "hideWith": "car"}]}
]
```

The Actions card replaces the old `lights` type, which the app no longer draws
(the app and add-on ship together). Its `label` is "Actions", or "Lights" for
the old `lights` option; `buttons` has at most three, in option order. Besides
`cards`, the contract has the optional keys `activity` and `cooking`.

- **The app draws the first four cards, in order, by `type`.** An unknown type
  draws nothing rather than breaking the screen.
- **Display-ready text comes from the add-on.** Text such as the Home
  exceptions and the car's line is built there, so a new kind of exception is
  a Python change with tests, not a device update.

**Later: configurable cards.** The add-on's options gain a `cards:` list that
picks the types, their order and their entities. New types would follow the
design's card pattern: label, a 44 px control row, one grey line. Candidates:

- a scene or button row,
- a single switch or fan,
- a media player,
- a timer,
- a plain sensor value.

Beyond the options form, an Ingress page in the Home Assistant UI could offer
proper entity pickers.

## The add-on

It lives in `addon/` in this repo, as a Python service (asyncio, aiohttp):

```
addon/
  config.yaml        slug, version, arch [amd64, aarch64], homeassistant_api: true,
                     ports {8765/tcp: 8765}, options + schema
  Dockerfile, run.sh
  inkdash_bridge/
    ha.py            WebSocket client: auth, subscribe_entities, call_service, ping, reconnect
    todoist.py       Today view: filter query, ordering, close task
    sources/         weather, calendar, climate, lights, car, home: data -> contract pieces
    contract.py      the dashboard JSON (schema 1, with cards[])
    build.py         assembles the contract (pure functions, no I/O)
    summary.py       facts, the AI Task chain, checks, rule-based fallback, log
    server.py        the screen-facing HTTP/WebSocket API: token check, push, actions
    __main__.py      serve | inventory | once
  tests/             recorded responses -> expected contract JSON (golden files)
repository.yaml      (repo root) lets Home Assistant add this repo to its add-on store
```

**Installing it.**

- **During development**, copy `addon/` into the VM's `/addons` folder (with
  the Samba or SSH add-on), and it appears under *Local add-ons*.
- **Later**, add this repository's URL to the add-on store.

**Developing it** doesn't need the VM. Run `python -m inkdash_bridge serve
--ha-url http://<ha>:8123 --ha-token <personal token>` on a laptop.

**Options** (the add-on's Configuration tab):

```yaml
dashboard_token: "…"                 # password; generate with: openssl rand -hex 24
weather: weather.nws_home
calendars_exclude: []                # e.g. [calendar.work]
media_exclude: []                    # media players to leave out of the activity panel
todoist_token: "…"                   # password
todoist_filter: "today | overdue"
climate: climate.living_room         # Nest
actions:                             # up to three buttons, in order
  - {button: light.living_room, name: Living}
  - {button: switch.eve_plug_1, name: Backyard}
  - {button: cook}
# lights: [{entity: light.kitchen, name: Kitchen}]   # old form, used while actions is empty
mealie_url: http://a0d7b954-mealie:9001   # recipe photos (Home Assistant OS Mealie add-on)
timer_speaker: media_player.kitchen_display   # announces finished recipe timers
shopping_list: todo.shopping_list    # where a long press on an ingredient adds it
car:                                 # Ioniq 5 (kia_uvo); IDs are examples
  battery: sensor.ioniq_5_ev_battery_level
  limit: number.ioniq_5_ac_charging_limit
  charging: binary_sensor.ioniq_5_ev_battery_charge
  plugged: binary_sensor.ioniq_5_ev_battery_plug
  time_to_full: sensor.ioniq_5_estimated_charge_duration
  updated: sensor.ioniq_5_last_updated_at
  charger_power: sensor.<charger>_power_minute_average   # Emporia L2 charger, W
power:                               # Emporia Vue
  entity: sensor.<vue>_power_minute_average
  exclude: [sensor.<charger>_power_minute_average]
  notify_above_kw: 1.5               # pick from a week of history
garage: {door: cover.<ratgdo>_door, after_minutes: 5}
printer:                             # entities picked in Phase 0
  state: sensor.<printer>_print_status
  printing_states: [printing, running]
  finishes_at: sensor.<printer>_end_time      # or remaining_minutes: sensor.…
vacuum: {entity: vacuum.ron}
litter_box:
  status: sensor.litter_robot_4_status_code
  waste_drawer: sensor.litter_robot_4_waste_drawer
  litter_level: sensor.litter_robot_4_litter_level
  pet_weight: sensor.litter_robot_4_pet_weight
# plants: [{name: Fern, moisture: sensor.fern_moisture, below: 20}]   # later
summary:
  models: [ai_task.ollama_desktop, ai_task.claude]   # AI Task entities, tried in order
  timeout_s: 90                      # per model; a cold local model can be slow
  fallback: rules                    # rules | none
  at: ["05:30"]                      # scheduled runs; changes trigger the others
```

The options form takes entity IDs as text. The add-on logs the candidate
entities by domain, ready to paste, whenever an option is empty or names an
entity that doesn't exist.

**What it serves** on `http://<ha-vm>:8765`, LAN only:

| Path | Purpose |
|---|---|
| `GET /dashboard.json` | The current contract. With this alone, the app works today with `--data … --refresh 60`. |
| `GET /live` (WebSocket) | `{"type": "dashboard", "data": {...}}` whenever something visible changes, plus `{"type": "heartbeat"}` every 60 s. |
| action over the same socket | `{"type": "action", "id": 7, "action": "climate.set", "value": 69}` returns `{"type": "result", "id": 7, "ok": true}`. |

Every request needs `Authorization: Bearer <dashboard_token>`, compared in
constant time, and repeated bad tokens get a short lockout.

**Pushing only what's visible.** The contract is built after rounding the way
the screen does: whole degrees, 0.1 kW, times to the minute and `readyAt` to 5
minutes. It is deep-compared with the last push, and nothing is sent if they're
equal. Each push is a partial e-ink refresh, and partial refreshes add up to
ghosting, so fewer is better even when they're fast.

## Actions (taps going back)

| Tap | Message | Carried out as |
|---|---|---|
| Heat or cool – / + | `climate.set` with the new set point, once taps stop for about 1.5 s | `climate.set_temperature`, with `temperature`, or `target_temp_low` / `target_temp_high` in `heat_cool` mode |
| Light or switch button | `light.set` with the desired on/off state | `light.turn_on` / `light.turn_off`, in the entity's own domain (`switch.turn_on` for a switch). Sending the desired state rather than a toggle means a retry can't flip it twice. Allowed for the `actions` buttons and the old `lights`. |
| Vacuum button | `vacuum.set` with the desired state: on to clean, off to go home | `vacuum.start` / `vacuum.return_to_base`. Allowed for the `actions` buttons that are vacuums. |
| Tick a to-do | `todo.complete` with the Todoist task id, sent when the 2.5 s "leaving" delay ends, so un-ticking within that window sends nothing | Close the task through Todoist's API |

The activity panel's taps are listed under Activity: timers and media, and the cooking taps under Cooking.

The screen updates the moment it's tapped, which it already does. It then
keeps that local value until one of three things happens:

- an update arrives that agrees with it,
- the action fails, in which case it reverts and shows a one-line Home
  exception for a minute, such as "Couldn't reach Porch",
- 15 s pass without either.

## The summary (Ollama on the desktop, or Claude)

The serif line ("A slow, wet Thanksgiving. Showers ease by mid-afternoon;
dinner at four.") is written by a model, through Home Assistant's AI Task.

- **Which model:** `summary.models` lists AI Task entities, tried in order
  until one passes the checks below.
  - **Ollama on the desktop**, through Home Assistant's Ollama integration,
    which provides AI Task entities. The job runs at most about 10 times a
    day and needs a couple of short sentences, so a small model (around 4–8B
    parameters) is enough. If the desktop is asleep or off, the call times
    out and the next entry runs.
  - **Claude**, through Home Assistant's Anthropic integration, which also
    provides an AI Task entity. The API key stays in Home Assistant; the
    add-on never sees it.
  - Put either one first, or list only one.
- **How it's called:** `ai_task.generate_data` with `task_name`,
  `instructions` and `entity_id`, over the WebSocket with
  `"return_response": true`. The text comes back in the response's `data`.
- **When:** at 05:30 for the day, then again only when something material
  changes: an event added or cancelled, the rest of the day's forecast moving
  to a different condition, or a new alert. At most once every 30 minutes and
  about 10 times a day. After midnight, yesterday's line is hidden until the
  new one is written.
- **Input:** the instructions carry the rules: one to three plain sentences,
  about 25 words and at most 160 characters, only what's unusual today, calm
  tone, 12-hour times in words ("at four"), no emoji, no greetings, and the
  summary alone (models otherwise count characters out loud in the reply). Then a compact JSON of today's
  facts:
  - the date and the time now;
  - the next sunset and sunrise (Home Assistant's `sun.sun`, when present);
  - today's all-day and timed events, with the calendars they're on and their
    descriptions and locations (all of today's: the model compares them with now);
  - the open to-dos, each with what Todoist knows that's set: project, due date
    (or time), recurrence ("every day"), deadline, priority (`p1`–`p3`),
    labels and description. Project names come from Todoist's project list,
    fetched when a task names a project not yet seen;
  - the litter box's pet: its name, last weight and visits today;
  - the rest of the day's hourly forecast;
  - anything unusual in the house, split like the Home card: `warnings` (the
    bold rows, to mention first) and `active` (the grey rows, worth a word
    only when they matter today). Each is `{device, status}`: the device's name
    from Home Assistant's device registry (else the entity's own name; none for
    a notification). A print's finish time carries its date when it isn't today.

  The facts are data, not a digest of it: every time is local, today's written
  "2:25 pm" and another day's with its date ("Friday 27 November, 2:25 pm"),
  weekdays spelled out, so the model neither converts formats nor works out
  days of the week.
- **Checks before it's used:**
  - at most 160 characters;
  - it wraps to at most three lines at the line's 501 px, measured with fontTools (pure
    Python, so nothing to compile in the add-on) and the
    `ShipporiMinchoB1-Medium.ttf` the app bundles.

  On failure it retries the same model once, saying what was wrong, then moves
  to the next.
- **Fallback:** if every model is unreachable or fails, the add-on uses
  `fallback`. The default, `rules`, writes a plain sentence from the facts
  ("Thanksgiving. Rain until 3; dinner at 4.") so the line is never stale.
- **Judging models:** the add-on keeps 30 days of summary inputs and outputs
  in its `/data` folder, so models and prompts can be compared on real days.
  Small models are weaker at telling what's unusual, so check them against a
  week of real data.
- **Cost:** Ollama is free. With Claude, each summary is about 1–2k tokens in
  and 50 out, around 300 a month: a few cents a month on Haiku 5.5 ($0.10 /
  $0.50 per million tokens), about $1–3 on Opus 5.5 ($4 / $20). The model is
  chosen in Home Assistant's Anthropic integration.

## Changes in the app

1. **Live data:** `DataSource` accepts `ws://` / `wss://` URLs through Qt
   WebSockets, which the reMarkable SDK ships. It also sends the bearer token,
   taken from `--token` or `INKDASH_TOKEN`.
2. **Actions:** add `DataSource.send(action)`, which matches results to
   requests by id. The cards gain the "pending until confirmed, then revert on
   failure" rule above.
3. **Reset only on real changes:** today, any new data object resets the
   cards' local values. With live pushes, a power update would wipe out a set
   point you're in the middle of adjusting. Reset a card only when *its*
   reported value changes or its action resolves.
4. **Cards from `cards[]`**, drawn by type. The Home and Car cards show the
   rows and line they're given instead of building them.
5. **Untimed rows** for all-day events at the top of Today.
6. **Humidity on the Heat card:** in the grey line, "Heating · RH 38%".
7. **Prompt updates, with ghosting under control:**
   - With partial refreshes under 100 ms, pushed data can apply right away,
     batched over about a second so a burst becomes one refresh.
   - A full refresh clears ghosting: after 30 partial updates, and at 03:00.
     The clock alone makes one partial update a minute, so that's roughly
     every half hour. 30 is a guess to tune by eye on the real panel
     (`--full-refresh-after`). A due full refresh waits until nobody has
     touched the screen for 30 s.
   - The "Clean screen" menu item does the same on demand.
8. **Offline as an exception:** with no message for 5 minutes, the Home card
   shows **"Offline since 2:47"** in bold with an icon, rather than a ticking
   clock next to stale data.

## Phases

| Phase | Work | Done when |
|---|---|---|
| 0. Inventory | Confirm Home Assistant OS and the real entity IDs: Google Calendar, NWS, Nest, lights, the Ioniq 5, the Emporia monitor and charger, the ratgdo and the printer. Check that the house total includes the charger, and pick the power threshold from a week of history. Get a Todoist API token and check the Today view's order. Set up the Ollama integration (desktop) and/or the Anthropic integration, and note their AI Task entities. | There's a real source for every card. |
| 1. Read-only, on a laptop | HA client, Todoist, sources, the contract with `cards[]` and all-day events, `GET /dashboard.json`, token check, golden tests. App: cards by type, untimed rows. | The app, pointed at the laptop with `--refresh 60`, shows the real house, calendar and Today view. |
| 2. Add-on | `config.yaml`, Dockerfile, Supervisor-token connection, the entity hints in the log. Install as a local add-on, then delete the personal token. | The same, served from the VM on `:8765`, surviving a reboot of the VM. |
| 3. Live | `/live` push, the visible-change filter, heartbeat. App: WebSocket `DataSource`, batched updates, scheduled full refresh, offline exception | Switching a light from the HA app shows on the dashboard within a couple of seconds, and nothing redraws when nothing visible changed. |
| 4. Actions | Action allowlist and mapping, Todoist close. App: `send`, pending/confirm/revert, debounced set point | Set point (Nest), lights and to-dos work from the screen, and stopping the add-on mid-tap reverts the change and shows the exception. |
| 5. Summary | AI Task chain, triggers, the width check, rule-based fallback, the 30-day log | A week of summaries reads well and never overflows. |
| 6. Deploy | `repository.yaml` so updates come through the add-on store. Device: start at boot, config file with the URL and token | Both sides restart and reconnect without anyone touching them. |
| Later | Plant rows on the Home card. Configurable cards: a `cards:` option, new card types, maybe an Ingress setup page | |

## Still open

1. **The panel:** 30 partial updates per full refresh is a guess until the
   panel is in hand.
2. **Ollama or Claude first:** the order of `summary.models`, decided after
   comparing a week of each in the summary log.

## References

- Add-ons talking to Core (`homeassistant_api`, `SUPERVISOR_TOKEN`,
  `ws://supervisor/core/websocket`, "acts as an administrator"):
  <https://contributors.home-assistant.io/apps/guides/communication/>
- Add-on security guide: <https://contributors.home-assistant.io/apps/guides/security/>
- Home Assistant WebSocket API:
  <https://contributors.home-assistant.io/core/internals/websocket-api/>
- Home Assistant permissions:
  <https://contributors.home-assistant.io/core/internals/permissions/>
- Community: a read-only user's token could still read history:
  <https://community.home-assistant.io/t/read-only-access-to-api/522340>
- Todoist filters (`today | overdue`): <https://todoist.com/help/articles/205248842>
- Todoist API v1: <https://developer.todoist.com/api/v1/>
- Todoist integration in Home Assistant: <https://www.home-assistant.io/integrations/todoist>
- Ollama integration (provides AI Task entities): <https://www.home-assistant.io/integrations/ollama>
- AI Task `generate_data` (text in the response's `data`): <https://www.home-assistant.io/actions/ai_task.generate_data/>
- Add-on (app) configuration, options in `/data/options.json`:
  <https://contributors.home-assistant.io/apps/reference/configuration/>
- Add-on Dockerfile and base images (`ghcr.io/home-assistant/base-python`):
  <https://contributors.home-assistant.io/apps/guides/dockerfile/>
- Anthropic integration: <https://www.home-assistant.io/integrations/anthropic>
- Kia Uvo / Hyundai Bluelink (entities in `sensor.py`, `binary_sensor.py`,
  `number.py`; intervals in `const.py`): <https://github.com/Hyundai-Kia-Connect/kia_uvo>
- Emporia Vue for Home Assistant (minute power in W, polled every minute):
  <https://github.com/magico13/ha-emporia-vue>
- ratgdo ESPHome firmware (entities in `base.yaml`):
  <https://github.com/ratgdo/esphome-ratgdo>

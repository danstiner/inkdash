# Tablet battery: warnings and Home Assistant sensors

Status: approved (2026-11-29).

## Why

The reMarkable's battery ran flat unnoticed (2026-11-29). The user wants to know in
time to plug it in, on the dashboard and on their phone. This is also the first step
of a power project (goal: a week off the charger); the sensors here are how that
work will measure itself.

## Goals

- At 20% and below, unplugged: a warning on the dashboard.
- At 5% and below, unplugged: one full-screen "Battery empty" picture, then no more
  redraws, so the e-ink keeps saying "charge me" after the battery dies instead of
  showing a frozen dashboard.
- Home Assistant sensors (user's choice, option A): battery level, charging, and
  whether the tablet is connected. The phone notification is the user's own
  automation; the add-on docs carry an example.

## Non-goals

- The add-on sending notifications itself (option B, not chosen).
- Starting inkdash at boot (user: "This is just a prototype, I do not want" it).
- Reducing power use. That is the next piece of work; nothing here may add wakeups
  or radio traffic beyond the hourly report.

## Anti-goals

- Redraws as the percentage falls. The warning text changes only at fixed steps.
- A report whose age varies. The user: "I don't like the report being variable age,
  why not just report once an hour."

## Design

### The tablet reads its battery (app)

- A small C++ object (`Battery`) reads `capacity` and `status` from
  `/sys/class/power_supply/max77818_battery`, and `online` from
  `/sys/class/power_supply/max77818-charger`. The directory is a constructor
  argument so tests can point it at a fake. Where it doesn't exist (the desktop),
  the battery is unknown and nothing below shows.
- It reads when the clock's minute changes (the existing 1 s timer in `Main.qml`
  already notices that); no timer of its own. A file read is local: no radio.
- Exposes `known`, `level` (0-100), `charging` (status `Charging` or `Full`, or the
  charger `online`).

### 20% warning

- A bold row at the top of the Home card, from the app like "Offline since …"
  (so it shows even when the add-on is unreachable), on the dashboard and the
  cooking view's Home card.
- Text by step, not the live number: "Tablet battery under 20%", "… under 15%",
  "… under 10%". So it redraws at most three times on the way down.
- Hidden while charging, and from 5% down (the full-screen warning takes over).
- Icon: Lucide `battery-low` (or `battery-warning`), added beside the other Lucide
  icons in `assets/icons`, with its `-grey`/`-white` variants if the row needs them.

(2026-11-30: the user replaced the Home-card row with a battery icon in the header, in 20% steps, and kept the label HOME. Later the same day the header icon was taken out too: it floated between the time and the weather. The battery level waits for the folio line in the contents-page design.)

### 5% full-screen warning

- At 5% and below, unplugged: everything else hides and one screen shows, drawn
  with a full refresh:

  ```
              [ battery icon ]
              Battery empty
     Plug in the tablet to bring the dashboard back.
              Since 10:42 pm Sun
  ```

  (2026-11-30: the user shortened the second line to "Plug in now".)

  "Since" is the house time it appeared (`houseTime`), fixed.
- After that full refresh, nothing redraws: the clock, the add-on's pushes and taps
  change nothing on screen. Taps do nothing.
- It keeps reading the battery each minute and keeps the connection and the
  hourly report.
- Back to the dashboard, with a full refresh, when charging starts, or when the
  level is above 10% (so it doesn't flicker around 5%).

### Reports to the add-on

- Over the existing live WebSocket, the tablet sends
  `{"type": "device", "battery": {"level": 87, "charging": false}}`:
  once when the connection opens, then once an hour on a fixed timer. Nothing else
  triggers a report.
- The add-on's live handler accepts `device` messages alongside `action`.

### Sensors in Home Assistant (add-on)

- Published with the REST API (`POST /api/states/<entity_id>`, the Supervisor's
  `http://supervisor/core` and token, as the cover store already uses):
  - `sensor.inkdash_tablet_battery`: level, `unit_of_measurement: "%"`,
    `device_class: battery`, `state_class: measurement`.
  - `binary_sensor.inkdash_tablet_charging`: `on`/`off`, `device_class: battery_charging`.
  - `binary_sensor.inkdash_tablet_connected`: `on` while a live WebSocket is open,
    `off` when the last one closes, `device_class: connectivity`.
- A dead tablet doesn't close its socket. The add-on notices within about 5 minutes
  (WebSocket ping/pong, or no traffic) and sets connected `off`. How is the
  builder's call; it must not add tablet wakeups beyond what the connection already
  costs.
- States set over REST don't survive a Home Assistant restart: the add-on publishes
  them again when its Home Assistant connection comes back. After an add-on restart
  connected starts `off` and battery unknown until the tablet reconnects and reports.
  (2026-11-29: not what happens. Home Assistant keeps the last battery and charging
  values until the tablet reports, usually within seconds.)
- `/dashboard.json` polling doesn't count as connected.
- A failed publish is logged once and retried with the next report; it never
  affects the dashboard.

### Docs

- `addon/DOCS.md`: the three sensors and an example automation (notify the phone
  when the battery is below 20% and not charging, and when connected has been off
  for 15 minutes).
- `DESIGN.md`: the Home card row and the full-screen warning.
- `TODO.md`: close the battery item.

## Tests

- App: `Battery` parsing (levels, `Charging`/`Full`/`Discharging`/`Not charging`,
  charger online, missing directory); the Home card row by step (21, 20, 15, 10, 6,
  charging); the full-screen warning (enters at 5, ignores the clock and pushes,
  leaves on charging and above 10, not at 6-10 while unplugged); the hourly timer
  and the report on connect.
- Add-on: `device` messages accepted and validated (level 0-100, charging boolean;
  anything else ignored and logged); the three states published with the right
  attributes; connected on/off with one and two sockets; republish after Home
  Assistant reconnects.

## Left to the builder

- The exact look of the full-screen warning within the existing type scale.
- Where `Battery` lives in the object tree and how QML reaches it.
- The dead-socket detection mechanism (within the constraint above).

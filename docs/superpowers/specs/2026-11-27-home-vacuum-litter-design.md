# Home card: Ron the robot vacuum and the Litter-Robot — design

Approved 2026-11-27 (short design: worked out in conversation with the user).

## Intent

Two more things in the house report on the Home card, in the tiers it already
uses (bold warnings first, grey things in progress after, nothing
uninteresting): Ron, an iRobot Roomba (`vacuum.ron`, Home Assistant's Roomba
integration), and a Litter-Robot 4 (Home Assistant's Litter-Robot
integration). With more grey rows about, the grey ones are ordered newest
first.

## Approaches

- **Chosen:** two new optional add-on options and two row sources in
  `sources/home.py`, like the printer and plants; three new icons.
- Rejected: a generic "any entity, any rule" option (YAGNI: two devices).
- Rejected: shuffling grey rows daily (the user chose "newest first (i.e. last
  changed)").

## The design

**Options** (both optional; `config.yaml`, `options.py`, DOCS.md, the dev
example):

```yaml
vacuum:
  entity: vacuum.ron            # its friendly name labels the rows ("Ron")
litter_box:
  status: sensor.litter_robot_4_status_code       # required
  waste_drawer: sensor.litter_robot_4_waste_drawer
  litter_level: sensor.litter_robot_4_litter_level
  pet_weight: sensor.litter_robot_4_pet_weight
  full_above: 90                # drawer % at or above: "Empty litter box"
  litter_below: 70              # litter % below: "Add litter"
  pet_name: Cat                 # the weight row's label
```

**Ron** (`vacuum.<x>`; `status` is the Roomba integration's attribute; the
name is the entity's `friendly_name`, else the object id):

| Condition | Row | Tier |
|---|---|---|
| state `error`, or `status` contains "stuck" | "Ron stuck"; with an `error` attribute and no "stuck", "Ron: <error>" | bold |
| state `cleaning` | "Ron vacuuming" | grey |
| state `returning` | "Ron returning" | grey |
| state `docked` and `status` contains "charg" | "Ron charging" | grey |
| anything else (docked and full, idle, paused, unavailable) | nothing | — |

No battery percentage: it would redraw every few percent.

**Litter-Robot** (status codes from the integration's `status_code` sensor):

| Condition | Row | Tier |
|---|---|---|
| `ccp`, `ec` (clean or empty cycle) | "Litter box busy" | grey |
| `df1`, `df2`, or the drawer ≥ `full_above` | "Empty litter box" | bold |
| `dfs`, `sdf` | "Litter box full" (instead of "Empty litter box") | bold |
| `otf`, `dpf`, `hpf`, `dhf` | "Litter box stuck" | bold |
| `pd`, `spf` | "Litter box pinch" | bold |
| `csf`, `scf`, `br` | "Litter box fault" | bold |
| `off`, `offline` | "Litter box off" | bold |
| litter level below `litter_below` | "Add litter" | bold |
| pet weight known | "Cat 10.5 lb" (one decimal, the sensor's unit) | grey |
| `rdy`, `ccc`, `cd`, `csi`, `cst`, `p`, `pwrd`, `pwru`, unknown | nothing | — |

Several litter rows can show at once (e.g. "Empty litter box" and "Add
litter"). Every wording above fits the 276 px of text beside an icon
(measured with the app's fonts at the tablet's size).

**Icons:** `vacuum`, `litter` and `paw` (the weight row), black and grey, from
`tools/make_icons.py` in the set's style. Every row keeps an icon (the existing
guard test covers the new ones).

**Order:** notifications (newest first), then the bold warnings in a fixed
order (garage, plants, Ron, litter box), then the grey rows **newest first by
when they last changed**: the printer's state entity's `last_changed`; for
power, the time it crossed the threshold (kept in the memo: the reading
itself changes every few seconds); Ron's entity's `last_changed`; the litter
status sensor's `last_changed` for "busy"; the weight sensor's `last_changed`
for the weight. Ties keep the fixed order.

**Inventory:** `inventory` lists the `vacuum` domain too.

**Summary:** unchanged; the new rows fall into `warnings` / `inProgress` like
the others.

## Left to the builder

Icon drawings (in the set's 24×24, 2-unit-stroke style), test names, the
user's dev `options.json` update (by a script that doesn't print it).

## Changed after review (2026-11-27)

- **Ron's battery:** an optional `vacuum.battery` sensor (else the entity's
  `battery_level`). "Ron charging" shows only when docked, status contains
  "charg" and the level is known and below 100: the Roomba says "Charging"
  while docked even when full. The level is never shown.
- **Summary digest:** hashes the house kinds sorted, and leaves out "Litter box
  busy" (a clean cycle after every visit). The `house` facts are unchanged.
- **Weight:** the row shows only when the weight is above 0.
- **Weight order:** the memo keeps the weight row's text and when that text
  last changed; a re-weigh with the same text keeps its place.
- **"Add litter":** hysteresis like plants: shown below `litter_below`, kept
  until the level reaches `litter_below` + 5.

# inkdash

A calm home dashboard for the reMarkable 2's 10.3" e-ink touch screen (1872 × 1404,
landscape). The 7.3" panel comes later, with a layout of its own.
At the top are the time, date and weather, today's events and to-dos, and the
artwork of the day; a one- or two-line summary of the day sits under the header, above the lists.
Along the bottom, four touch cards: the thermostat set point, actions (lights,
switches and a Cook button), the car's charge and the house (exceptions only).
Cook opens a recipe card from Mealie, with ingredients to cross off, tappable
step timers and a shopping-list button, while the time, timers, music and the
house card stay in view.

The design lives in [`DESIGN.md`](DESIGN.md), and the Qt Quick app in `app/`
implements it. The app lays out the tablet's own 1872 × 1404 pixels and draws
them 1:1; DESIGN.md's sizes are on an 800 × 600 grid, × 2.34. [`dashboard.html`](dashboard.html) is the older 800 × 480
reference render. All data comes from a Home Assistant add-on on the network,
or from a fake file (`data/fake-data.json`) when you run it on a desktop.

## 1. Run it on a desktop

```sh
brew install qt qtwebsockets        # Qt 6.5+; the tablet runs Qt 6.10
cmake -S app -B build-desktop -DCMAKE_PREFIX_PATH="$(brew --prefix)"
cmake --build build-desktop
./build-desktop/inkdash             # 936x702 window: half the canvas
```

Useful options (`--help` lists them all):

| Option | Effect |
|--------|--------|
| `--size WxH` | window size (default 936 × 702; 1872 × 1404 with `--screenshot`); the 1872 × 1404 canvas scales to fit, and a portrait size turns it on its side, as on the tablet |
| `--simulate-inches N [--dpi 226]` | draw the canvas at the physical size of an N" screen |
| `--data PATH\|URL --refresh SECONDS` | load and poll dashboard JSON from a file or http(s) URL |
| `--art PATH/catalog.json`, `--artwork ID` | use your own artwork (default: the add-on's, with an http(s) or ws(s) `--data`, else the built-in three); pin one instead of the artwork of the day |
| `--freeze-clock` | show the data's snapshot time (for screenshots) |
| `--grey-levels N` | dither the artwork to N greys at the screen's own pixels (default 16 on the tablet, 0 elsewhere: grey, not dithered) |
| `--full-refresh-after N` | also do a full black/white refresh after N partial updates (default 0: off). The full refresh comes anyway about 10 s after the house's midnight; neither comes within 30 s of a touch |
| `--show contents\|calendar\|gallery\|touch --screenshot out.png` | render a state to PNG and exit |

## 2. Preview it on the reMarkable as a PDF

```sh
python3 -m venv .venv && .venv/bin/pip install pillow
.venv/bin/python tools/preview_pdf.py        # -> out/inkdash-preview.pdf
```

This renders the desktop build off-screen at the tablet's resolution, so every
page is exactly what the app draws:

1. the dashboard, filling the screen
2. the gallery view, filling the screen

Both are dithered to 16 grey levels, as the tablet draws them.

Copy the PDF to the tablet with the reMarkable app and view it in landscape.

## 3. Build for the reMarkable 2

```sh
scripts/build-rm2.sh                # -> build-rm2/inkdash (ARMv7)
```

This runs in Docker. On first use it downloads the official reMarkable SDK and
builds a toolchain image from `docker/rm2-sdk.Dockerfile`, then it
cross-compiles. The default SDK is 3.29.1.0, which ships Qt 6.10.3. Match it to
your tablet's software version; other versions are listed at
<https://developer.remarkable.com/links>.

## 4. Deploy and run on the tablet

Connect the tablet over USB. The root password is shown under
**Settings › Help › Copyrights and licenses**.

```sh
scripts/deploy.sh --run                         # fill the tablet's screen
```

`device/inkdash.sh` stops the reMarkable UI (`xochitl`) and starts inkdash with
the settings from reMarkable's
[Qt ePaper guide](https://developer.remarkable.com/documentation/qt_epaper):
`QT_QUICK_BACKEND=epaper`, `-platform epaper` and
`QT_QPA_EVDEV_TOUCHSCREEN_PARAMETERS=rotate=180:invertx`. The UI comes back
when inkdash exits, whether from Ctrl-C, the menu or a crash.

### Touch

Visible buttons are 36 px circles in 44 px hit areas (about 11.6 mm on the tablet).
They invert while pressed, which is the quickest feedback e-ink can give.

- **Heat:** – / + change the set point, and "Heating" / "Idle" follows. When
  the system is cooling, the card becomes **Cool** and adjusts that set point.
- **Actions:** tap a bulb to switch a light or switch. Solid means on. Tap Cook
  to pick a recipe.
- **Cooking:** tap a recipe to open it. Tap an ingredient to cross it off, a
  bold underlined time in a step to start a timer, a "+" to add the ingredient
  to the shopping list, and × to close. Long recipes have pages (˄ ˅); swiping a column up or down turns its page.
- **Calendar:** tap the TODAY list to open a three-day view (today and the
  next two days). × closes it, and so does 15 minutes without a touch.
- **To-dos:** tap one to tick it. It leaves the list a moment later.
- **Artwork:** tap it to open the gallery. In the gallery, tap the left or
  right third to browse, or the middle to return. The gallery closes after
  15 minutes without a touch.
- **Contents:** swipe up from the bottom centre (on a desktop, with no touch,
  use `--show contents`). It lists Cook, Calendar and Art, and has Refresh data, Clean
  screen (a black/white flash that clears ghosting), Rotate 180° and Exit to
  reMarkable; long-press its tablet heading for the touch test.
- **Swipes:** swipe down from the top edge to close, and swipe in from the
  left edge to go back.

With a `ws://` data source (the add-on's `/live`), taps go back to Home Assistant
as actions: the thermostat's set points, a light's or switch's on/off, completing a
task, and the cooking view (Mealie recipes, through Home Assistant).
A tap shows at once and settles when the add-on confirms it; if the add-on can't
be reached or doesn't answer, the control reverts and a "Couldn't reach …" row
appears. With a file or http(s) source, changes stay local.

## Data

`data/fake-data.json` is an instance of the contract, schema 1. Times are
local `HH:MM`. Any number may be `null`, which shows as "—".

| Key | Shape | Shown as |
|-----|-------|----------|
| `schema` | `1` | |
| `snapshot` | `{date, time}` | the moment the data describes (used by `--freeze-clock`) |
| `timeZone` | IANA name, e.g. `America/Los_Angeles` | Home Assistant's zone: the clock and dates show the house's time whatever zone the device runs in (optional; without it, the device's own) |
| `summary` | string, ≤ 160 characters (three lines) | the serif line under the masthead (LLM-written: only what's unusual today) |
| `weather` | `null`, or `condition`, `temperature`, `high`, `low`, `daily[3] {day, condition, high, low}` | the masthead's weather block (omitted when `null`); conditions use Home Assistant names (`rainy`, `partlycloudy`, …) |
| `calendar.today` | `[{start, end, title}]`, or `{title, allDay: true}` for an all-day event | timed rows (all-day events are untimed rows); finished events drop off first when space runs out |
| `calendar.days` | `[{date, events}]`, 3 entries, today first; events like `today`'s, plus `from` / `until` when clipped at midnight | the three-day view (tap TODAY) |
| `tasks` | `[{id, title, done, due, overdue}]` | open to-dos with checkboxes; done ones are hidden. `due` is an ISO date or `null`; an overdue task shows its due date |
| `cards` | up to four typed cards | the bottom row, left to right; an unknown type leaves its column empty |
| `cards[]` `climate` | `entity`, `mode` (heat/cool/heat_cool/off), `action`, `current`, `humidity`, `heatTo`, `coolTo` | Heat card |
| `cards[]` `actions` | `label` ("Actions", or "Lights" for the old lights-only form), `buttons: [{kind: "light", entity, name, on} \| {kind: "cook", name}]` | Actions card (first three buttons) |
| `cards[]` `car` | `battery`, `limit`, `line` | Car card: percentage, bar with a tick at the limit, and `line` verbatim ("To 80% · 11:40 pm") |
| `cards[]` `status` | `label`, `rows: [{icon, text, strong, detail?, hideWith?}]` | Home card: the rows as given, `detail` (e.g. a time) right-aligned in grey; a row with `hideWith` (a card type) is left out while that card is on screen; with more than three, the first two and "+N more" |
| `activity` | `timers: [{entity, id, name, status, finishesAt, remaining}]`, `media: [{entity, player, title, artist, state, cover {key, rev} \| null, canPrevious, canNext, canVolume}]` | Replaces the artwork with voice timers and playing media; present only when a timer or player is active, otherwise absent. Covers are fetched relative to the data's address, as `media/<key>-row.png?v=<rev>` (`-hero` for the large cover) |
| `cooking` | `{view: "picker", planned, recent, categories}` or `{view: "recipe", canShop, recipe {id, name, meta, photo, ingredients, steps}}`; absent when closed | The recipe picker or recipe card, in place of the dashboard's left two columns. Shapes in [`DATA-PLAN.md`](DATA-PLAN.md) |

Anything that can serve this JSON can drive the dashboard via
`--data http://… --refresh 60`, for example a Home Assistant automation or a
small bridge service.

## Live data

The tablet reads its data from the Home Assistant add-on in
[`addon/DOCS.md`](addon/DOCS.md), which builds the dashboard JSON from the
house and serves it over a websocket behind a token. The laptop builds and
copies inkdash, the Home Assistant VM serves the data, and the tablet connects
to the VM over Wi-Fi.

1. **Run the add-on.** Install and configure it as [`addon/DOCS.md`](addon/DOCS.md)
   describes. Note the dashboard token and the add-on's `ws://` address
   (port 8765, path `/live`).
2. **Write the device config.** The first `scripts/deploy.sh` creates
   `/home/root/.config/inkdash/inkdash.conf` from
   [`device/inkdash.conf.example`](device/inkdash.conf.example). Later deploys
   never overwrite it, so edit it on the tablet. The copied file has
   placeholders, and inkdash refuses to start until both are replaced:

   ```sh
   INKDASH_DATA=ws://homeassistant.local:8765/live
   INKDASH_TOKEN=paste-the-dashboard-token
   INKDASH_ARGS=
   ```

   | Variable | Use |
   |----------|-----|
   | `INKDASH_DATA` | the add-on's `ws://` URL; without it, inkdash runs on its built-in fake data |
   | `INKDASH_TOKEN` | the dashboard token; passed to inkdash in its environment, never printed |
   | `INKDASH_ARGS` | extra inkdash options, split on spaces with no quoting, e.g. `--grey-levels 4` |

3. **Start at boot (optional).** `scripts/deploy.sh --enable-boot` installs
   `inkdash.service`, enables it and disables `xochitl.service`, so inkdash
   starts instead of the reMarkable UI. To undo it, run
   `systemctl disable inkdash.service && systemctl enable xochitl.service` on
   the tablet. Without `--enable-boot`, the service is installed but not
   enabled, and a deploy only starts it if it is already enabled.
4. **Keep it awake.** While inkdash runs, it asks systemd to inhibit sleep and
   idle (`systemd-inhibit`), if the tablet has it. Nothing changes once inkdash
   exits.

Set `INKDASH_DRY_RUN=1` to print the command inkdash would run on the tablet,
without stopping the reMarkable UI.

To get the reMarkable UI back over SSH:

```sh
systemctl stop inkdash.service; systemctl start xochitl.service
```

A reMarkable OS update replaces the root partition, so
`/etc/systemd/system/inkdash.service` and the boot setting can disappear. Run
`scripts/deploy.sh --enable-boot` again afterwards. The config lives under
`/home/root/.config/inkdash/`, so it survives.

## Assets

The tools below regenerate everything under `assets/`. Their outputs are
checked in, so you only need them to make changes.

```sh
.venv/bin/pip install pillow fonttools
.venv/bin/python tools/prepare_art.py     # artwork renditions
.venv/bin/python tools/prepare_fonts.py   # font subsets
python3 tools/make_icons.py               # icon set
```

- **Artwork:** the add-on serves it (`addon/inkdash_bridge/art/catalog.json`,
  CC0 and public-domain works; see [`addon/DOCS.md`](addon/DOCS.md)). Each work is
  converted to greyscale with its tones stretched so aged paper reads as white,
  then made into a `-panel.png` for the art box (0.80 wide to 1 tall) and a
  `-full.png` for the gallery. The panel shows the whole work on white paper,
  sitting on its bottom edge. A work whose crop looks better can set `zoom`
  instead: the panel is then cut to fill the box around the entry's `focus` (by
  default the centre of the ink), showing 1 / `zoom` more below 1. The app shows a random work at boot, then the next one each day. It
  decodes each image at the screen's pixel size, then dithers it
  (Floyd–Steinberg) to the panel's grey levels: dithering any earlier would be
  smeared again by the rescale. The
  app also carries the works marked `builtin`, for when the add-on can't be
  reached; `prepare_art.py` renders those into `assets/art/`. To use your own
  artwork, put a catalog and its PNGs in one folder and pass
  `--art /that/folder/catalog.json`.
- **Fonts:** Shippori Mincho B1 (500, 700, 800) and Zen Kaku Gothic Antique
  (400, 500, 700). These are Japanese families of 2–15 MB per file.
  `prepare_fonts.py` keeps only Latin text plus the CJK characters used in the
  catalog, which brings each file down to 30–140 KB. It also makes two fixes:
  - it gives ExtraBold its own family name, because macOS otherwise confuses it
    with Bold;
  - it makes Shippori's ellipsis sit on the baseline.

  Re-run it after adding a non-Latin title.
- **Icons:** 24 px outline SVGs with 2-unit strokes, named after Home Assistant
  weather conditions where relevant, plus `-white`/`-grey` variants for icons
  drawn on black or next to grey text.

## Layout of the repo

```
DESIGN.md, dashboard.html   the design spec and the old 800 × 480 reference render
app/                        Qt Quick app (C++ entry point + QML views)
data/                       fake dashboard snapshot
assets/                     fonts, icons, artwork (+ catalog)
tools/                      asset preparation, PDF preview
docker/, scripts/, device/  cross-compile, deploy, on-device launcher
```

## Status

Verified on the desktop:

- The layout fills the tablet's screen 1:1, with the screenshot baseline (1872 × 1404) in `app/tests/baseline/`.
- An edge-case data set renders correctly: long dates, overflowing lists, cool
  mode and several Home alerts.

Verified for the reMarkable 2:

- The cross-compiled ARM binary runs under emulation against the tablet's own
  Qt 6.10.3 libraries, and renders with the right fonts and no QML errors.

Not yet verified on hardware:

- e-ink refresh and ghosting
- the touch orientation (use **Touch test**)
- how the artwork's greys render on the panel (dithered to 16 levels; compare `--grey-levels 0`)

## Next steps

- Pick the 7.3" panel. Its controller and host board decide the Qt platform
  plugin (`linuxfb`, `eglfs`) and the refresh strategy.
- Taps going back to Home Assistant work over the add-on's `/live` socket; with
  a file or http(s) source, changes stay local. See [`DATA-PLAN.md`](DATA-PLAN.md).
- Kiosk mode: sleep overnight and wake for the day.

## Credits

- [Shippori Mincho B1](https://github.com/fontdasu/ShipporiMincho) and
  [Zen Kaku Gothic Antique](https://github.com/googlefonts/zen-kakugothic),
  SIL Open Font License (subsetted)
- Icons drawn for the design, partly adapted from [Lucide](https://lucide.dev), ISC
- Artwork: CC0 and public-domain works from [The Met Open Access](https://www.metmuseum.org/about-the-met/policies-and-documents/open-access),
  [The Cleveland Museum of Art Open Access](https://www.clevelandart.org/open-access)
  and Wikimedia Commons; each work's credit and source are in the catalog. Built
  in: Hokusai, *Under the Wave off Kanagawa*; Rembrandt, *The Three Trees*;
  Dürer, *The Rhinoceros* (all The Met, CC0)

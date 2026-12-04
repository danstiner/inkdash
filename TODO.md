# TODO

Follow-ups from the real-data work: the Home Assistant add-on, live data, and
taps going back. The spec is [`DATA-PLAN.md`](DATA-PLAN.md); the plan is
[`docs/superpowers/plans/2026-11-26-inkdash-real-data.md`](docs/superpowers/plans/2026-11-26-inkdash-real-data.md).

## Verify on the real house and the tablet

None of this has run against the real Home Assistant, Supervisor or tablet yet.

- [x] **Real house from the laptop.** Done (2026-11-27).
- [ ] **Add-on in the VM.** Installed and running as the local app `local_inkdash` on Home Assistant OS (amd64 VM, 192.168.86.31), with the options from `addon/dev/options.json`; the tablet reads `ws://192.168.86.31:8765/live` (2026-11-27). Left:
  1. Reboot the VM and check that it comes back.
  2. Then delete the laptop's HA token.
- [ ] **Live updates.**
  - A light switched in Home Assistant shows on the dashboard within about 2 s.
  - Nothing redraws between clock minutes when nothing changed.
  - A full refresh happens about every half hour.
- [ ] **Taps.**
  - The set point, lights and to-dos work from the screen.
  - Stopping the add-on mid-tap reverts the change and shows "Couldn't reach …".
- [ ] **Summary.** Collect a week of `/data/summary-log.jsonl`, compare Ollama with Claude, and set the order of `summary.models`.
- [ ] **Tablet.**
  - Keep-awake works (`systemd-inhibit` exists on the device).
  - `deploy.sh --enable-boot` and the handover to and from the reMarkable UI work, including after a crash.
  - Qt WebSockets is on the device's root filesystem.
  - The device's time zone matches Home Assistant's.
- [ ] **Ghosting with one full refresh a day.** Full refreshes now happen just after midnight and on view changes only. If ghosting builds up during the day, turn the count back on with `--full-refresh-after N` (it was 30).

## Known issues

- [ ] **Heat card side unlock** (`app/qml/HeatCard.qml`).
  - **Problem:** when an earlier set-point change fails or times out during a re-tap's 1.5 s debounce, `revert()`/`fail()` unlock the side. If the system then switches between heating and cooling inside that window, the send pairs the new side with the old side's value. The add-on clamps it, but it is still the wrong set point.
  - **Fix:** in `revert()`, when the debounce is running, only clear `pending`, and keep the lock and `target`.
- [ ] **Startup retry gives up too early** (`_fetch_states_retrying`, `addon/inkdash_bridge/__main__.py`).
  - **Problem:** it gives up on aiohttp's `WSMessageTypeError`, which happens when Home Assistant closes the socket mid-login (for example while it restarts).
  - **Fix:** catch `Exception` except `auth_invalid`, as `HAClient.run` does.
- [x] **Retry log line shows "()"** for exceptions with no text. Use `str(e) or type(e).__name__`. Done 2026-12-01: `fmt.error_text`, used by the startup retry and the other warnings that log a generic exception (`ha.py`, `bridge.py`).
- [ ] **Docs wording.**
  - README says "Couldn't reach …" appears when the add-on doesn't answer, but an unconfirmed change reverts silently after 15 s.
  - README also says taps all go to Home Assistant, but to-dos go to Todoist.
  - `addon/DOCS.md` says the Watchdog restarts a hung add-on. It only restarts on crash or exit, unless a `watchdog:` health URL is added to `config.yaml`.
- [ ] **Boot unit restarts.** `ExecStopPost` starts the reMarkable UI, and that cancels `Restart=on-failure`. The UI comes back after the first crash, and the `StartLimit*` lines are mostly inert. `systemctl restart inkdash` may also race. Decide on the device.
- [ ] **Stopping the reMarkable UI while it starts reboots the tablet.** `systemctl stop inkdash` starts xochitl (`ExecStopPost`); stopping xochitl again a second or two later, before it has finished starting (e.g. running `inkdash.sh` right after), made it crash, and its `OnFailure=` handler rebooted the tablet (2026-11-27). Seen once. `inkdash.sh` could wait until xochitl is fully up before stopping it; meanwhile, `systemctl mask --runtime xochitl` before stopping the service avoids the race.
- [ ] **Weather row's fit depends on font load order** (2026-11-30). Adding any property to Theme.qml makes `Weather::test_hot_and_cold_still_fit` fail: for 100°/85° with 102°/88° forecasts the row measures 549.8 against the 549 column (gap at its 14 px minimum), even after waiting; with the file unchanged it measures 549. The FontMetrics in Weather.qml likely resolve a different face depending on when fonts load. Investigate before the next Theme change.

## Smaller follow-ups

The reviews deferred these as fine to leave for now.

### Add-on

- [ ] **Lockout key.** The lockout is keyed by `request.remote`. Check that HA OS's Docker networking doesn't give every client the same address.
- [ ] **Lockout memory.** The lockout maps grow with distinct addresses; prune expired entries.
- [ ] **Summary log writes.** Rewriting the log isn't atomic; write to a temp file and `replace` it.
- [ ] **Shutdown.** The background summary write and the Todoist refresh aren't cancelled at shutdown.
- [ ] **Entity hints.**
  - They skip `plants` and `summary.models`, so a typo in an `ai_task.*` ID silently falls back to the rules sentence.
  - The spec also wants a hint when an option is empty.
- [ ] **HA client.**
  - The initial `"a"` event after a reconnect doesn't purge entities that vanished.
  - `auth_invalid` is matched by string.
- [ ] **Todoist.** There's no page cap on the cursor loop, and the task ID isn't URL-quoted.
- [ ] **Extreme readings.** Huge finite values (such as 1e308) can overflow `timedelta` or the tenths rounding (car, printer). A negative time-to-full isn't handled.
- [ ] **Climate.**
  - `auto`, `dry` and `fan_only` modes null out `current` and `humidity`.
  - The heat_cool clamps can cross at extreme set points.
- [ ] **Plants.**
  - Duplicate names share one memo slot.
  - Removed plants leave stale names in the memo.
  - The exact `below` boundary is untested.
  - The Home card can now have up to five rows, of which three are shown.
- [ ] **Units.** The set-point limits assume °F.

### App

- [ ] **DataSource.**
  - It emits `dataChanged` for identical data.
  - Switching from a WebSocket source to a file source leaves `live` stale.
  - The error isn't cleared after a reconnect.
  - There's no destructor that closes the socket before the members are destroyed.
- [ ] **Confirm timers.**
  - The lights and to-dos share one confirm timer per card, so a later tap extends the earlier ones' timeouts.
  - A quick double toggle of one light isn't handled.
- [ ] **Failure rows** live in `Dashboard` and are lost if it reloads.
- [ ] **Missing forecast day.** A day missing from `weather.daily` shows the "cloudy" icon; a blank would be clearer.
- [ ] **Test warnings.** `tst_cards` (icons) and `tst_datasource` print QWARNs that were there before this work. Suppress the expected ones with `QTest::ignoreMessage`.
- [ ] **Suspended device.** A device that is asleep at midnight misses that full refresh.
- [ ] **House time as shifted Dates.** `houseTime()` (`Fmt.inZone`) makes Date objects moved by the zone offset, so their `getTime()` isn't a real instant (19 uses in Main, Dashboard, ActivityPanel, LowBattery). Keep instants internally and convert to house time only for display text.

### Device

- [ ] **`INKDASH_ARGS`.** Globs in it expand.
- [ ] **`deploy.sh` flags.** Flags given after `--run` are taken by `deploy.sh` itself.
- [ ] **Unit ordering.** `device/inkdash.service` has `After=network-online.target` without `Wants=`.

## Not built yet

- [x] **Show when the EV's doors are unlocked** (user, 2026-11-27). Likely a bold Home card row ("EV unlocked"), like the garage, from the car integration's lock entity (e.g. `lock.ioniq_5_door_lock`); maybe with a grace period so walking away doesn't flash it. 2026-11-30, user: the EV card's "Not plugged in" isn't very useful; showing locked / unlocked there would be more useful. Done 2026-12-01: on the EV card's status line, "Unlocked" in bold; no Home row.
- [ ] **A shopping list page** (user, 2026-11-30). A section on the contents page showing the list (the add-on's `shopping_list` to-do entity, e.g. `todo.shopping_list`, which a long press on an ingredient already adds to). Design with mockups first: at least what's on the list, and probably ticking items off.
- [x] **The print's end time is ambiguous** (user, 2026-11-30). The Home card's "Printing" row shows its finish as "3:50", with no am or pm, so an overnight print reads either way. Make it unambiguous within the row's width. Done 2026-12-01: "12:50 pm" with a narrow no-break space (U+202F), used for every am/pm; Home card gaps 6 and 9 design px.
- [ ] **TODOs through Home Assistant's Todoist integration** instead of the add-on's own Todoist token (user, 2026-11-28: "for now keep the custom Todoist integration"). HA makes one `todo.*` list per project (`todo.get_items`, `todo.update_item` closes the task in Todoist; HA polls Todoist every minute and the list's state is its open count). It would drop `todoist_token`/`todoist_filter`, but loses priority, labels, Todoist's day order, sub-tasks and custom filters.
- [x] **Tablet battery monitoring and a low-battery warning** (user, 2026-11-29, after the reMarkable's battery ran flat unnoticed). The app reads its own charge (on the reMarkable 2, `/sys/class/power_supply/max77818_battery/capacity` and `status`), shows a bold Home-card row below a threshold (e.g. "Tablet battery 15%", hidden while charging), and reports it to the add-on so Home Assistant can notify a phone before it dies. The add-on should also notice when the tablet stops connecting and say so. Done 2026-11-29: see `docs/superpowers/specs/2026-11-29-tablet-battery-design.md`.
- [x] **Contents page and folio line** (user, 2026-11-30). Many features and settings to come (cook, calendar, media, news, tablet settings) and no room on the dashboard for their actions. Paper-like design, not a phone status bar: a contents page listing every section (with a Tablet section for battery, last update, storage, refresh, reconnect, exit to reMarkable), reached by a swipe in from the right edge or a small edge tab; each entry opens a full page, back by a swipe from the left edge or an x. A folio line in the bottom margin carries the tablet's own state: battery, "AS OF 10:42" when stale, "NOT UPDATED SINCE 10:42" when offline (replacing the Home card's offline row); tapping it opens the contents at Tablet. Design with mockups first. Done 2026-11-30: the folio line became the battery mark (DESIGN.md, Pages) and the masthead's last-updated line; the contents open by swiping up from the bottom centre (DESIGN.md, Swipes), and the battery tap was later removed (swipe only).
- [x] **A TOMORROW section under TODAY** (user, 2026-11-30). When TODAY's events leave room in its box, show tomorrow's events below, in the same format; leave it out when there's no space. The add-on already sends three days (`calendar.days`). Done 2026-12-01 (`EventList.qml`).
- [x] **Home card rows expire** (user, 2026-11-29). Most Home card rows shouldn't show for longer than 24 hours; a row with a defined end time (such as the print, "Printing · Mon") stays until then. Look at the rows' priority together with this. Done 2026-12-01: Home rows in three priorities, newest first; rows swept at the midnight after 12 to 36 hours (kept: safety rows, print, EV); Home card changes published on 5-minute marks.
- [ ] **Finished timers count up and make noise** (user, 2026-11-29). A finished timer counts negative minutes ("−3 min") so it shows how long ago it ended; the redraw rides on the clock's minute update. Finishing still doesn't make a noise anyone notices, so an ending gets missed (see the kitchen timer sound work).
- [x] **Fewer updates; home power from a last-hour average** (user, 2026-11-30). Reduce how often the dashboard changes. The Home card's "Using 2.3 kW" row reads the instantaneous power sensor (`power.entity`, minus `exclude`) to the tenth, so every 0.1 kW wobble is a push and a redraw while it shows. Base it, and the `notify_above_kw` threshold, on a last-hour average sensor instead (a Home Assistant statistics helper the user points `power` at, or an average the add-on keeps itself). Then look for other values that change more often than anyone reads them. Power done 2026-12-01: the add-on keeps the mean itself, and the row reads "Last hour 2 kW", to the nearest kW (user). The survey of other values is still to do.
- [ ] **Smaller pushes, for the tablet's battery.** Every change sends the whole dashboard over the WebSocket, and radio time costs power. Options: permessage-deflate (if Qt's WebSocket client supports it), or sending only what changed (a diff against the last push). Not needed for the activity panel's v1 (user, 2026-11-27).
- [ ] **Tapping a cover opens a screen for that media player.** The activity panel doesn't do it yet (user: "eventually").
- [ ] **Phone timers.** Once Home Assistant's mobile app has a timer list (core PR #193497), they show like voice timers.
- [ ] **`timer.*` helpers** in the activity panel. They can't be dismissed in Home Assistant, which is why they are left out.
- [ ] **Start a timer from the dashboard.**
- [ ] **Weather alerts and a forecast page** (user, 2026-11-30). Wind advisories and other weather alerts show in the weather widget as important info (bold, like the Home card's warnings). Tapping the weather opens a full-screen page with the alert's full text, an hourly forecast and the week's forecast; it is also a section on the contents page.
- [ ] **Device-local errors as a toast, not Home card rows** (user, 2026-12-01: "Home is for general home things"). The app's own failures ("Cross-off failed", "Close failed", "Couldn't reach …", "List failed" and the rest of `Dashboard.failureRows`) show as bold rows at the top of the Home card (and the cooking view's Home card); seen when a cross-off failed while the add-on restarted. Move them to their own quiet toast for the tablet's own problems, in the spirit of the battery mark (bottom margin, no redraw as time passes beyond appearing and going), and keep the Home card for the house. Design with mockups first: where it sits, how long it stays (today 60 s), several at once, and that it never covers a tap target. Also covers the "Failure rows live in Dashboard" follow-up.
- [ ] **Every piece of text does something when tapped.** The user's goal: e.g. the weather opens a full-screen forecast; other blocks to follow.
- [ ] **`repository.yaml`**, so add-on updates come through the add-on store. This needs the repo hosted.
- [ ] **Configurable cards:** a `cards:` option, new card types, maybe an Ingress setup page.
  - User, 2026-12-01: settings hold a list of devices / things / data sources; separately, each dashboard widget has its own configuration. The Home status widget would have priority lists, and you choose which things show in each. Home ranking already reads its tiers and sweep survivors from two kind-keyed tables, `_TIERS` and `_KEEP` in `sources/home.py` (kinds not in `_TIERS` take their tier from bold/grey), ready to be fed from this. A larger change; not started.
- [ ] **The panel.** Pick the 7.3" panel and its controller and host board. Notes toward a low-power design (Thread, Bluetooth LE, PIR-gated touch, a wake word, measured rM2 power): [`docs/hardware.md`](docs/hardware.md).
- [ ] **Check the dithered artwork on the tablet** (16 levels by default). If the display stack dithers on its own, or the panel shows fewer greys in partial updates, change `--grey-levels`. The 7.3" panel will need its own value.
- [ ] **Art from a web service.** One central service hands out fresh works daily, instead of each add-on's fixed catalog. It would also show how many displays are out there.
- [x] **Wikimedia rate limits the art download.** On a fresh cache the add-on got HTTP 429 from upload.wikimedia.org (five works come from there; the Met and Cleveland, with the other 93, never refused), and the display's art then stayed blank all day: neither side tried again. Fixed 2026-11-29: the add-on backs off a refusing host (1 min doubling to 1 h, with jitter, honouring `Retry-After`), downloads the wanted work itself when the wait ends, shares one download between requests, answers 503 with the time left, and sends a descriptive User-Agent in the shape Wikimedia's policy asks for; the app keeps the artwork it is showing and retries (`Retry-After`, else 1 min doubling to 30 min). Still an option if 429s go on: ask for Wikimedia's standard thumbnail sizes instead of the originals, or find those five works at a museum.
- [ ] **7.3" layout.** The 800 × 600 layout needs its height, so the 7.3" panel (800 × 480) needs a layout of its own.
- [ ] **E1003.** It can't run the Qt app. The dashboard would be rendered elsewhere and sent to it as an image, with touch sent back. Bought 2026-12-01; the prototype plan (thin client, PIR, wake word, Bluetooth, Thread via an nRF54 on its header) is in [`docs/hardware.md`](docs/hardware.md).
- [x] **Two car lines overflow the card.** "No data from the car" and "Charged · plugged in" (from the add-on) are about 146-148 px wide on the 144 px card and spill 2-4 px into the gutter. Shorten the wording in the add-on. Done 2026-12-01: "No data from car"; the charged line is now "Locked, charged" etc.
- [x] **Add-on art comments are out of date.** `addon/inkdash_bridge/artrender.py` still describes the 800 × 480 canvas and a 234.7 × 267.4 art box. Update them next time the add-on changes. Done 2026-12-01: the docstring now gives the 800 × 600 design grid on the 1872 × 1404 screen; the art box figure (234.6 × 292) was already current.
- [x] **Gallery artwork is scaled up a little** (found 2026-12-01). The add-on's full rendition is at most 1760 × 1000 (`artrender.FULL`), but the gallery's picture box is 1798 × 1188 screen px, so the tablet scales a gallery image up by about 2% (wide works) to 19% (tall ones), softening it. Raise `FULL` to the box (1798 × 1188) and bump `RENDER_VERSION`, which re-renders the art cache once. Done 2026-12-01: `FULL` is the box, `RENDER_VERSION` 4; the built-in works re-rendered.
- [ ] **Re-read device names now and then** (user, 2026-12-04). The add-on reads Home Assistant's device and entity registries once, at startup (`Bridge._main`, `HAClient.device_registry`), so a device renamed in Home Assistant keeps its old name until the add-on restarts. Seen when the car was renamed: its name is the EV card's label, and also feeds the summary's facts and the Spotify players' names. Re-read on a slow interval, or subscribe to the registries' update events (`device_registry_updated`, `entity_registry_updated`) and re-read when one fires.
- [ ] **The home's location in the summary's facts** (user, 2026-12-04). The facts given to the model that writes the summary line don't say where the house is (checked: `summary.py` passes no place; Home Assistant's `get_config` has `location_name`, the coordinates and the country, and the bridge already calls it for the time zone). Add the place name, so the line can tell a local event from a trip ("in Tacoma tonight") and put the weather in context.

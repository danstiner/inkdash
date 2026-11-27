# inkdash real data: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Feed the inkdash screen real data from Home Assistant, Todoist and a language model through an inkdash add-on, with live updates and taps going back.

**Architecture:** A Python service (`addon/inkdash_bridge`) reads Home Assistant over its WebSocket API and Todoist over its REST API. Pure functions build one JSON contract (schema 1), which the service serves on port 8765 behind its own token: `GET /dashboard.json`, plus a `/live` WebSocket that pushes visible changes and carries actions back. The Qt app reads that contract from a file, http or ws, draws the bottom row from `cards[]`, and sends actions with an optimistic UI.

**Tech Stack:**
- Python 3.14, aiohttp, fontTools; pytest and pytest-asyncio; uv for the venv.
- Qt 6.5+: Homebrew 6.12 on the desktop, 6.10.3 on the rM2. Modules: Quick, Network, WebSockets, QuickTest, Test.
- CMake.
- Docker, for the add-on image and the rM2 cross build.

**Spec:**
- `DATA-PLAN.md`: what to build and why.
- `DESIGN.md` and `dashboard.html`: the visual spec.
- `README.md`: the current app.

## Global Constraints

- **Contract schema 1.** The add-on produces it, the app consumes it, and `data/fake-data.json` is an instance of it:

  ```json
  {
    "schema": 1,
    "snapshot": {"date": "2026-11-26", "time": "14:47"},
    "summary": "A slow, wet Thanksgiving. Showers ease by mid-afternoon; dinner at four.",
    "weather": {"condition": "rainy", "temperature": 52, "high": 54, "low": 41,
                "daily": [{"day": "Fri", "condition": "rainy", "high": 50, "low": 39}]},
    "calendar": {"today": [{"title": "Thanksgiving", "allDay": true},
                           {"start": "10:00", "end": "14:00", "title": "Turkey in the oven"}]},
    "tasks": [{"id": "6Xg2", "title": "Chill the cider", "done": false}],
    "cards": [
      {"type": "climate", "entity": "climate.hallway", "mode": "heat", "action": "heating",
       "current": 66, "humidity": 38, "heatTo": 68, "coolTo": null},
      {"type": "lights", "lights": [{"entity": "light.living_room", "name": "Living", "on": true}]},
      {"type": "car", "battery": 72, "limit": 80, "line": "To 80% · 11:40 pm"},
      {"type": "status", "label": "Home", "rows": [{"icon": "printer", "text": "Print done 3:50", "strong": true}]}
    ]
  }
  ```

  - `weather` is `null` when the weather entity is unavailable. `daily` has at most 3 entries.
  - Any number may be `null` when its source is unavailable; the app shows "—" for it.
  - `summary` is `""` from midnight until the day's first summary is written.
  - Times are 24 h `HH:MM`, local to Home Assistant's time zone (`get_config`).
  - Rounding: whole degrees and percent, 0.1 kW, and the car's ready time and the print end time to the nearest 5 minutes.
  - `snapshot` is excluded when checking whether anything visible changed.
- **Exact display strings:**
  - car: "To 80% · 11:40 pm", "Charging", "Charged · plugged in", "Plugged in", "Not plugged in", "No data from the car";
  - garage: "Garage open since 3:10", "Garage status unknown", "Garage closed";
  - printer: "Print done 3:50", "Printing";
  - power: "Using 1.8 kW";
  - app-side: "Offline since 2:47", "Couldn't reach Porch", "Couldn't reach the thermostat", "Couldn't reach Todoist";
  - Heat card: "38% RH".

  Times use a 12-hour clock without am/pm, except the car's ready time.
- **Messages on `/live`.**
  - From the app:
    - `{"type":"action","id":7,"action":"climate.set","entity":"climate.hallway","target":"heat","value":69}`, where `target` is `"heat"` or `"cool"`;
    - `{"type":"action","id":8,"action":"light.set","entity":"light.porch","on":true}`;
    - `{"type":"action","id":9,"action":"todo.complete","task":"6Xg2"}`.
  - Replies: `{"type":"result","id":7,"ok":true}` or `{"type":"result","id":7,"ok":false,"error":"…"}`.
  - From the add-on: `{"type":"dashboard","data":{…}}`, and `{"type":"heartbeat"}` every 60 s.
- **Set-point limits, on both sides:** heat 45–80 °F, cool 60–90 °F. In `heat_cool`, cool stays at least heat + 2.
- **Secrets:**
  - The Home Assistant token never leaves the add-on (it's the Supervisor token) or the developer's laptop, where it's the `HA_TOKEN` environment variable and never stored in a repo file.
  - The Todoist token lives only in the add-on options (`password` type) or in the gitignored `addon/dev/options.json`.
  - The device holds only `dashboard_token`.
  - No token appears in a log.
- **rM2 build:** the app must still build with `scripts/build-rm2.sh` (Qt 6.10.3), so test targets exist only when not cross-compiling.
- **Visual spec:** `DESIGN.md` rules. The dashboard stays pixel-identical to the Task 1 baseline except where a task says otherwise. No "Home Assistant" text and no "last updated" line on screen.
- **Python:** runtime dependencies are only `aiohttp` and `fonttools`. Everything that shapes data is a pure function with no I/O (`sources/`, `build.py`, `textfit.py`, the summary rules), so it can be tested with plain inputs.
- **Commits:** at least one per task. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never commit `addon/dev/options.json`, `addon/dev/data/`, virtual environments, build directories or `out/`.

**User decisions (already made):**
- Home Assistant runs Home Assistant OS in a VM. The service is an add-on with its own port and token; there's no read-only HA token.
- Calendars: every Google calendar Home Assistant knows, minus `calendars_exclude`. All-day events are untimed rows.
- To-dos: Todoist's Today view (`today | overdue`), read and closed directly through Todoist's API.
- Thermostat: Nest, through HA's Google Nest integration. Indoor humidity is shown on the Heat card.
- Weather: NWS.
- Car: Ioniq 5 through Hyundai Bluelink (`kia_uvo`), plus its Emporia Level 2 charger, both in Home Assistant.
- Power: Emporia Vue. Garage: ratgdo. There is a printer and no smart lock.
- Summary: Home Assistant AI Task entities, tried in order (Ollama on the desktop, or Claude), then a rule-based sentence. The models are configurable.
- Panel: partial refresh under 100 ms. A full refresh after 30 partial updates is a guess, and tunable.
- v0 keeps the design's four cards. The contract is shaped for configurable cards later. Plant sensors come later.

## Review Focus

1. **Home Assistant restarts mid-session.** The add-on reconnects and resubscribes, and never publishes a dashboard built from an empty state map in between. Tests: `test_reconnect_resubscribes` (Task 6) and `test_no_rebuild_while_disconnected` (Task 13).
2. **Entities unavailable or unknown** (the car asleep, the ratgdo offline, a sensor reading `unknown`). Cards degrade to the defined text and nothing raises. Tests: `test_climate_unavailable` (Task 10), `test_car_unavailable` (Task 11), and `test_garage_unavailable` and `test_power_unknown_hides_row` (Task 12).
3. **Midnight.** The calendar window, the weather pairing and the summary roll over at local midnight. Tests: `test_window_follows_local_date` (Task 8), `test_overnight_period_belongs_to_previous_day` (Task 7) and `test_summary_blank_after_midnight_until_written` (Task 23).
4. **Todoist failing** (network error, 401, 429). The screen keeps the last good list. Test: `test_todoist_failure_keeps_last_tasks` (Task 13).
5. **Taps while the add-on is unreachable.** They revert at once and show "Couldn't reach …". With no confirmation, they revert after 15 s. Tests: `test_setpoint_failure_reverts_and_reports` and `test_setpoint_timeout_reverts` (Task 21).

## File structure

| Path | Responsibility |
|---|---|
| `addon/pyproject.toml` | the package and its dependencies, pytest settings |
| `addon/inkdash_bridge/options.py` | typed options, validation that lists every problem |
| `addon/inkdash_bridge/model.py`, `fmt.py` | entity state, numeric helpers, clock formatting |
| `addon/inkdash_bridge/ha.py` | Home Assistant WebSocket client |
| `addon/inkdash_bridge/todoist.py` | Todoist v1: filter, order, close |
| `addon/inkdash_bridge/sources/{weather,calendar,climate,lights,car,home}.py` | raw data in, pieces of the contract out (pure) |
| `addon/inkdash_bridge/build.py` | `build_contract` (pure), fixture loader |
| `addon/inkdash_bridge/bridge.py` | runtime: subscriptions, refresh timers, visible-change publishing |
| `addon/inkdash_bridge/server.py` | `/dashboard.json`, `/live`, auth, lockout |
| `addon/inkdash_bridge/actions.py` | action allowlist and mapping |
| `addon/inkdash_bridge/textfit.py`, `summary.py` | width check; facts, rules, AI Task runner |
| `addon/inkdash_bridge/hints.py` | log hints for entity IDs that don't exist |
| `addon/inkdash_bridge/__main__.py` | `serve`, `once`, `inventory` |
| `addon/config.yaml`, `addon/Dockerfile` | the add-on |
| `addon/tests/` | `fakeha.py`, fixtures, golden files, tests |
| `app/qml/CardSlot.qml` | picks a card component by `type` |
| `app/qml/RefreshPolicy.qml` | when to do a full refresh |
| `app/src/datasource.*` | file, http and ws sources; token; batching; `send` |
| `app/tests/` | Qt Quick tests, the DataSource C++ test, the screenshot baseline |
| `tools/screenshot_diff.py` | compares a screenshot with the baseline |
| `device/inkdash.conf.example`, `device/inkdash.service` | device config and boot |

Commands used throughout:

- **Python venv, once:** `uv venv addon/.venv --python 3.14 && uv pip install --python addon/.venv -e 'addon[dev]'`
- **Python tests:** `addon/.venv/bin/pytest -q addon/tests`
- **App build:** `cmake -S app -B build-desktop -DCMAKE_PREFIX_PATH="$(brew --prefix)" && cmake --build build-desktop`
- **App tests:** `ctest --test-dir build-desktop --output-on-failure`
- **Screenshot:** `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png`

## User checkpoints

These are not tasks. The executor stops at each one and asks the user, because they need the user's Home Assistant, tokens or panel.

- **A, after Task 6:** the user runs `HA_TOKEN=… addon/.venv/bin/python -m inkdash_bridge inventory --ha-url http://<ha>:8123`. They then copy `addon/dev/options.example.json` to `addon/dev/options.json` and fill in the real entity IDs, the Todoist token and a dashboard token (`openssl rand -hex 24`). Tasks 7–13 don't need this.
- **B, after Task 14 (Phase 1):** the user runs `serve --options addon/dev/options.json --ha-url …` on the laptop and points the app at it. They confirm that the calendar, Today view, weather, Nest, car, power, garage and printer are right, and adjust the options until they are.
- **C, after Task 15 (Phase 2):**
  1. The user copies `addon/` to the VM's `/addons/inkdash` and installs it from *Local add-ons*.
  2. They paste the options and start it.
  3. They point the app at `http://<ha-vm>:8765/dashboard.json` and reboot the VM to check that it comes back.
  4. They delete the personal HA token.
- **D, after Task 19 (Phase 3):**
  - A light switched in the HA app shows on the dashboard within about 2 s.
  - Nothing redraws between clock minutes when nothing changed.
  - A full refresh happens about every half hour.
- **E, after Task 21 (Phase 4):**
  - The set point, lights and to-dos work from the screen.
  - Stopping the add-on mid-tap reverts the change and shows "Couldn't reach …".
- **F, after Task 23 (Phase 5):** a week of summaries in the log, Ollama compared with Claude, and the order of `summary.models` chosen.

---

## Milestone 0: groundwork

### Task 0: Git repository and ignores

**Goal:** Put the project under git with build outputs and secrets ignored, so every later task can commit.

**Files:**
- Create: `.gitignore`

**Acceptance Criteria:**
- [ ] `git status --porcelain` is empty after the first commit, and `git check-ignore` matches `build-desktop/x`, `build-rm2/x`, `.venv/x`, `addon/.venv/x`, `out/x`, `addon/dev/options.json` and `addon/dev/data/x`.
- [ ] The first commit contains `DESIGN.md`, `dashboard.html`, `DATA-PLAN.md`, `README.md`, `app/`, `assets/` (fonts, icons, art PNGs), `data/`, `tools/`, `docker/`, `scripts/`, `device/` and `docs/`.

**Verify:** `git log --oneline | wc -l` → `1`, and `git status --porcelain` → no output.

**Steps:**

- [ ] **Step 1:** Run `git init -b main`.
- [ ] **Step 2:** Write `.gitignore` with these lines:

  ```
  build-*/
  .venv/
  addon/.venv/
  out/
  addon/dev/options.json
  addon/dev/data/
  __pycache__/
  *.pyc
  .pytest_cache/
  .DS_Store
  ```
- [ ] **Step 3:** Run `git add -A`. Check that `git status` shows no ignored paths, and that `assets/art/*.png` and `assets/fonts/*.ttf` are staged.
- [ ] **Step 4:** Commit "Initial import of inkdash".

```json:metadata
{"files": [".gitignore"], "verifyCommand": "git log --oneline | wc -l && git status --porcelain", "acceptanceCriteria": ["tree clean after first commit; build dirs, venvs, out/, addon/dev/options.json and addon/dev/data/ ignored", "first commit holds the spec, app, assets, data, tools, docker, scripts, device and docs"], "modelTier": "mechanical"}
```

### Task 1: App test harness and screenshot baseline

**Goal:** A Qt Quick Test runner for the app's QML module, with the earlier scratch checks ported into it, plus a pixel baseline of the dashboard and a tool that compares against it.

**Files:**
- Modify: `app/CMakeLists.txt`
  - Move the QML module into a static library, `inkdash_ui` (URI `inkdash`; the plugin target is `inkdash_uiplugin`), and attach the resources to it.
  - `inkdash` links `inkdash_uiplugin`.
  - Add `tst_qml` only when `NOT CMAKE_CROSSCOMPILING` and `Qt6::QuickTest` is found, along with `enable_testing()` and `add_test(NAME qml COMMAND tst_qml -input ${CMAKE_CURRENT_SOURCE_DIR}/tests)`, with the environment `QT_QPA_PLATFORM=offscreen`.
- Modify: `app/src/main.cpp` (`Q_IMPORT_QML_PLUGIN(inkdashPlugin)`)
- Create: `app/tests/tst_qml.cpp`, `app/tests/tst_cards.qml`, `app/tests/tst_today.qml`
- Create: `tools/screenshot_diff.py`, `app/tests/baseline/dashboard.png`

**Acceptance Criteria:**
- [ ] `ctest` runs `qml` and it passes. The checks below are ported as `TestCase` functions.
- [ ] `scripts/build-rm2.sh` still produces `build-rm2/inkdash`.
- [ ] `python3 tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` prints `identical` for a fresh screenshot.

**Verify:** app build plus `ctest --test-dir build-desktop --output-on-failure` → `100% tests passed`. Then the screenshot command, then `screenshot_diff.py` → `identical`.

**Steps:**

- [ ] **Step 1: Port the checks** from the earlier scratch harness. Each one becomes a test function, with these exact values:
  - **HeatCard** with `{mode: "heat", action: "heating", current: 66, heatTo: 68, coolTo: 76}`:

    | Do | Then `target`, `action` |
    |---|---|
    | `step(1)` | `69`, `"Heating"` |
    | `step(-4)` | `65`, `"Idle"` |
    | 40 × `step(1)` | `80` |
    | replace `climate` with `{mode: "heat", action: "idle", current: 67, heatTo: 66, coolTo: 76}` | `66`, `"Idle"` |
  - **HeatCard** with `{mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: 70}`:
    - `step(1)` → `target` stays `68`;
    - `step(-1)` → `67`, `"Idle"`.
  - **LightsCard** with `[{name: "A", on: true}, {name: "B", on: false}]`:
    - `toggle(1)` → `on` is `[true, true]`;
    - `toggle(0)` → `[false, true]`;
    - assigning the same lights again → `[true, false]`.
  - **TodayList** at 232×247, now 2026-11-26 14:47.
    - Events: b 13:30–14:30, a 10:00–11:00, c 16:00–19:00. Tasks: `{id: "1", title: "x"}` open, `{id: "2", title: "y"}` done.
    - Rows as `[title, bold]`: `[["a",false],["b",false],["c",true],["x",false]]`.
    - `toggle("1")` → ticked, still 4 rows. After 3 s, the row titles are `["a","b","c"]`.
  - **TodayList** at 232×100, with events a 10:00–11:00 and c 16:00–19:00, and tasks x and z open: `maxRows` is 3, and the rows are `["c","x","z"]`.
  - **HomeCard**:
    - with `{power: {value: 0.4, unit: "kW", notifyAbove: 1.5}, garage: "closed", locks: [{name: "Front door", state: "locked"}]}` → `["Everything locked"]`;
    - with printer printing until 15:50, power 2 kW, garage open and "Back door" unlocked → `["Garage open", "Back door unlocked", "+2 more"]`.

    Task 2 replaces these two.
- [ ] **Step 2: Restructure CMake** as described under Files. In `tst_qml.cpp`:

  ```cpp
  #include <QtQuickTest>
  #include <QtQml/QQmlExtensionPlugin>
  Q_IMPORT_QML_PLUGIN(inkdashPlugin)
  QUICK_TEST_MAIN(inkdash)
  ```

  Then build, run `ctest` (expected: passes) and run `scripts/build-rm2.sh` (expected: builds).
- [ ] **Step 3: Write `tools/screenshot_diff.py A B [--allow x0,y0,x1,y1 …]`.**
  - It uses Pillow: `ImageChops.difference`, with the allowed boxes blacked out before `getbbox()`.
  - It prints `identical`, `differs within allowed areas`, or `differs at x0,y0,x1,y1` (exit code 1).
- [ ] **Step 4: Take the baseline** with the screenshot command, saving it to `app/tests/baseline/dashboard.png`. The baseline comes from macOS's font rasteriser; retake it on another OS.
- [ ] **Step 5:** Commit "App: Qt Quick test harness and screenshot baseline".

```json:metadata
{"files": ["app/CMakeLists.txt", "app/src/main.cpp", "app/tests/tst_qml.cpp", "app/tests/tst_cards.qml", "app/tests/tst_today.qml", "tools/screenshot_diff.py", "app/tests/baseline/dashboard.png"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["ctest qml passes with the ported checks", "scripts/build-rm2.sh still builds", "screenshot_diff prints identical for a fresh screenshot"], "modelTier": "standard"}
```

## Milestone 1: read-only, on a laptop (Phase 1)

### Task 2: The app reads contract schema 1

**Goal:** The app draws the bottom row from `cards[]`, and shows the add-on's text (the car's line, the Home rows) instead of building it.

**Files:**
- Create: `app/qml/CardSlot.qml`
- Modify: `app/qml/Dashboard.qml`, `CarCard.qml`, `HomeCard.qml`, `HeatCard.qml`, `LightsCard.qml`, `Masthead.qml`, `Fmt.js`, `app/CMakeLists.txt`, `data/fake-data.json`, `README.md` (the *Data* section)
- Test: `app/tests/tst_cards.qml`

**Acceptance Criteria:**
- [ ] Four fixed `CardSlot`s, at columns 0–3, show `cards[0..3]`.
  - The type picks the component: `climate` → HeatCard, `lights` → LightsCard, `car` → CarCard, `status` → HomeCard.
  - An unknown type or a missing card leaves its column empty.
  - When the data is replaced and a slot's type is unchanged, the slot keeps the same item, and with it the item's local state.
- [ ] **CarCard** shows `line` verbatim. A `null` battery shows "—" and an empty bar; a `null` limit draws no tick.
- [ ] **HomeCard** shows `rows` in order (icon, text, bold when `strong`). With more than 3 rows, it shows the first 2 and then "+N more", where N = rows − 2.
- [ ] `weather: null` draws the masthead without the weather block and without QML warnings.
- [ ] `Fmt.deg(null) === "—"`.
- [ ] `fake-data.json` is schema 1 and renders pixel-identical to the baseline.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → pass. The screenshot command, then `python3 tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical`.

**Steps:**

- [ ] **Step 1: Write the failing tests in `tst_cards.qml`.** Each card's root sets `objectName` to its type.
  - `test_slot_picks_component`: `{type: "car", battery: 72, limit: 80, line: "To 80% · 11:40 pm"}` gives `slot.item.objectName === "car"`. `{type: "media"}` gives `slot.item === null`.
  - `test_slot_keeps_item_when_type_same`: assigning a new car object keeps the same `slot.item`.
  - `test_car_line_verbatim`: the line text is `"To 80% · 11:40 pm"`.
  - `test_car_null_battery`: the percentage text is `"—"`.
  - `test_home_rows`: four rows (printer, power, garage, check) show as texts `["Print done 3:50", "Using 1.8 kW", "+2 more"]`; three rows show as given.
  - `test_deg_null`: `Fmt.deg(null) === "—"` and `Fmt.deg(66.4) === "66°"`.
  - Replace the old HomeCard checks.
- [ ] **Step 2: Implement `CardSlot.qml`.**
  - Its interface: `Item { required property var card; readonly property Item item; width: 168; height: 95 }`.
  - Inside it, a `Loader` whose `sourceComponent` is chosen by `card.type`.
  - Each card component binds its data property (`climate`, `lights`, `car`, `status`) to `slot.card`.
  - HomeCard's property becomes `status: {label, rows}`, and its row-building logic is removed.
- [ ] **Step 3: Update `fake-data.json`.**
  - Add `"schema": 1`, and replace `climate`, `lights`, `car` and `home` with `cards`:
    - climate: `climate.hallway`, heat, heating, 66, humidity 38, heatTo 68, coolTo 76;
    - the same three lights;
    - car: battery 72, limit 80, line "To 80% · 11:40 pm";
    - status: label "Home", rows printer "Print done 3:50" (strong), bolt "Using 1.8 kW" (strong), and check "Everything locked" (not strong). That's the design sample.
  - Update `_comment`.
  - The humidity isn't drawn until Task 4, so the baseline still matches.
- [ ] **Step 4:** Rewrite the README's *Data* table for schema 1: one row per top-level key, plus one per card type.
- [ ] **Step 5:** Run the tests and the screenshot diff, then commit "App: draw cards from contract schema 1".

```json:metadata
{"files": ["app/qml/CardSlot.qml", "app/qml/Dashboard.qml", "app/qml/CarCard.qml", "app/qml/HomeCard.qml", "app/qml/HeatCard.qml", "app/qml/LightsCard.qml", "app/qml/Masthead.qml", "app/qml/Fmt.js", "app/CMakeLists.txt", "data/fake-data.json", "README.md", "app/tests/tst_cards.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["cards[0..3] drawn by type in fixed slots; unknown type empty; item kept when type unchanged", "car line verbatim; null battery shows a dash", "home rows as given, +N more past 3", "weather null renders without warnings", "fake data schema 1 renders identical to baseline"], "modelTier": "standard"}
```

### Task 3: Untimed rows for all-day events

**Goal:** All-day events show at the top of Today, with an empty time column.

**Files:**
- Modify: `app/qml/TodayList.qml`
- Test: `app/tests/tst_today.qml`

**Acceptance Criteria:**
- [ ] `{title, allDay: true}` rows come first, in the order given. Their time column is empty, they're never bold, and they're never dropped as finished.
- [ ] The bold "next" event is chosen among timed events only.
- [ ] When rows run out, finished timed events still drop first, then tasks are cut from the end.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → pass.

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_all_day_first`, at now 14:47.
    - Events in this order: c 16:00–19:00, `{title: "Thanksgiving", allDay: true}`, a 10:00–11:00.
    - Rows as `[title, time, bold]`: `[["Thanksgiving","",false],["a","10:00",false],["c","4:00",true]]`.
  - `test_all_day_kept_when_tight`.
    - At height 100 (3 rows), with events "T" (all-day), a 10:00–11:00 (finished) and c 16:00–19:00, and task x.
    - Rows: `["T","c","x"]`.
- [ ] **Step 2: Implement.** Build the all-day rows separately, then concatenate them ahead of the timed rows. Only timed rows take part in `next` and `over`.
- [ ] **Step 3:** Run the tests, then commit "App: all-day events as untimed rows".

```json:metadata
{"files": ["app/qml/TodayList.qml", "app/tests/tst_today.qml"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["all-day rows first with empty time, never bold, never dropped", "next-bold among timed events only", "finished timed events drop first when tight"], "modelTier": "mechanical"}
```

### Task 4: Humidity on the Heat card

**Goal:** "38% RH" in label style, at the right end of the Heat card's label row. On the grey line it would be 167 px of the card's 168.

**Files:**
- Modify: `app/qml/HeatCard.qml`, `app/tests/baseline/dashboard.png`
- Test: `app/tests/tst_cards.qml`

**Acceptance Criteria:**
- [ ] With `humidity: 38`, a `SectionLabel` with `objectName: "rh"` and the text "38% RH" sits right-aligned to the card's edge (`x + width == 168`), on the same `boxTop` as "Heat".
- [ ] With `humidity` `null` or absent, nothing is drawn.
- [ ] The new screenshot differs from the old baseline only inside the Heat card's label row, the canvas box `28,357,196,375`. It then replaces the baseline.

**Verify:** `python3 tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png --allow 28,357,196,375` → `differs within allowed areas`. Then `ctest` → pass.

**Steps:**

- [ ] **Step 1: Write the failing tests.**
  - `test_rh_shown`: the `"rh"` child's text is `"38% RH"`, and `x + width` is within 0.5 of 168.
  - `test_rh_hidden_without_humidity`: `visible` is false.
- [ ] **Step 2:** Implement, with the text `Math.round(climate.humidity) + "% RH"`.
- [ ] **Step 3:** Run the tests and the screenshot diff with `--allow`, copy `out/check.png` over the baseline, and commit "App: indoor humidity on the Heat card".

```json:metadata
{"files": ["app/qml/HeatCard.qml", "app/tests/tst_cards.qml", "app/tests/baseline/dashboard.png"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure && python3 tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png --allow 28,357,196,375", "acceptanceCriteria": ["38% RH right-aligned in the label row", "hidden without humidity", "screenshot changes only in the Heat label row; baseline updated"], "modelTier": "mechanical"}
```

### Task 5: Add-on Python project, options and shared helpers

**Goal:** An installable `inkdash_bridge` package with typed options, an entity-state model and formatting helpers, all tested.

**Files:**
- Create: `addon/pyproject.toml`, `addon/inkdash_bridge/__init__.py`, `options.py`, `model.py`, `fmt.py`, `addon/dev/options.example.json`
- Test: `addon/tests/conftest.py`, `test_options.py`, `test_model.py`, `test_fmt.py`

**Acceptance Criteria:**
- [ ] The venv command (see *Commands*) installs the package on Python 3.14.
- [ ] `load_options` returns an `Options` for the example file. For a bad file, it raises `OptionsError`, whose `problems` list every problem at once.
- [ ] `EntityState.from_ha` parses `get_states`-style dicts.
  - `num` returns `None` for unavailable, unknown or non-numeric states.
  - `power_kw` converts W to kW by `unit_of_measurement`.
- [ ] `fmt` produces the strings in the tests.

**Verify:** `addon/.venv/bin/pytest -q addon/tests` → all pass.

**Interfaces:**

```python
# options.py: frozen dataclasses
LightOpt(entity: str, name: str)
CarOpt(battery: str, limit: str | None = None, charging: str | None = None, plugged: str | None = None,
       time_to_full: str | None = None, updated: str | None = None, charger_power: str | None = None)
PowerOpt(entity: str, exclude: tuple[str, ...] = (), notify_above_kw: float = 1.5)
GarageOpt(door: str, after_minutes: int = 5)
PrinterOpt(state: str, printing_states: tuple[str, ...] = ("printing", "running"),
           finishes_at: str | None = None, remaining_minutes: str | None = None)
SummaryOpt(models: tuple[str, ...] = (), timeout_s: int = 90, fallback: str = "rules", at: tuple[str, ...] = ("05:30",))
Options(dashboard_token: str, weather: str, climate: str | None, lights: tuple[LightOpt, ...],
        car: CarOpt | None, power: PowerOpt | None, garage: GarageOpt | None, printer: PrinterOpt | None,
        summary: SummaryOpt, todoist_token: str | None, todoist_filter: str = "today | overdue",
        calendars_exclude: tuple[str, ...] = (), port: int = 8765)
class OptionsError(ValueError): problems: list[str]
def parse_options(raw: dict) -> Options          # an empty or absent device section -> None
def load_options(path: Path) -> Options          # JSON file
def configured_entities(opts: Options) -> list[str]   # every entity named, sorted, unique

# model.py
@dataclass(frozen=True)
class EntityState:
    entity_id: str; state: str; attributes: Mapping[str, Any]; last_changed: datetime; last_updated: datetime
    @classmethod
    def from_ha(cls, d: dict) -> "EntityState"   # ISO last_changed/last_updated -> aware datetimes
States = Mapping[str, EntityState]
def num(states: States, entity_id: str | None) -> float | None
def is_on(states: States, entity_id: str | None) -> bool | None    # "on" True, "off" False, else None
def power_kw(states: States, entity_id: str | None) -> float | None  # W -> /1000; kW as is

# fmt.py
def hhmm(dt: datetime) -> str        # "15:10"
def clock(dt: datetime) -> str       # "3:10"; 00:05 -> "12:05"
def clock_ampm(dt: datetime) -> str  # "11:40 pm"; 09:05 -> "9:05 am"; 12:00 -> "12:00 pm"
def round5(dt: datetime) -> datetime # nearest 5 min, seconds dropped: 23:37:29 -> 23:35, 23:37:30 -> 23:40
```

**Steps:**

- [ ] **Step 1: Write `pyproject.toml`.**
  - `name = "inkdash-bridge"`, `version = "0.1.0"`, `requires-python = ">=3.12"`.
  - `dependencies = ["aiohttp>=3.10", "fonttools>=4.50"]`.
  - `[project.optional-dependencies] dev = ["pytest>=8", "pytest-asyncio>=0.24"]`.
  - `[tool.pytest.ini_options] asyncio_mode = "auto"`, `testpaths = ["tests"]`.
- [ ] **Step 2: Write the failing tests:**
  - `test_example_options_load`;
  - `test_all_problems_reported`: missing `dashboard_token`, a light without `name`, and `notify_above_kw: "lots"` give 3 problems, each naming its key;
  - `test_empty_section_is_none`: `car: {}` gives `opts.car is None`;
  - `test_configured_entities`: includes `car.charger_power` and `power.exclude`;
  - `test_num_unavailable`;
  - `test_power_kw_units`: 1800 W → 1.8; 1.8 kW → 1.8; `unknown` → `None`;
  - `test_clock`, `test_clock_ampm` and `test_round5`, with the values shown in the interfaces.
- [ ] **Step 3: Implement** the three modules. `options.example.json` mirrors the YAML options in DATA-PLAN.md, as JSON, with its example entity IDs.
- [ ] **Step 4:** Run the tests, then commit "Add-on: package, options and helpers".

```json:metadata
{"files": ["addon/pyproject.toml", "addon/inkdash_bridge/__init__.py", "addon/inkdash_bridge/options.py", "addon/inkdash_bridge/model.py", "addon/inkdash_bridge/fmt.py", "addon/dev/options.example.json", "addon/tests/conftest.py", "addon/tests/test_options.py", "addon/tests/test_model.py", "addon/tests/test_fmt.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests", "acceptanceCriteria": ["package installs on Python 3.14", "load_options reports every problem at once", "EntityState/num/is_on/power_kw behave per tests", "fmt helpers produce the pinned strings"], "modelTier": "standard"}
```

### Task 6: Home Assistant WebSocket client, and `inventory`

**Goal:** An asyncio client that authenticates, keeps a live state map for a list of entities, calls services with responses, and survives restarts. Plus a command that lists candidate entities.

**Files:**
- Create: `addon/inkdash_bridge/ha.py`, `addon/inkdash_bridge/__main__.py` (only `inventory` for now)
- Create: `addon/tests/fakeha.py`, the fake Home Assistant server that later tests reuse
- Test: `addon/tests/test_ha.py`

**Acceptance Criteria:**
- [ ] Authenticates with `auth`, and raises `HAError("auth_invalid")` without retrying on a bad token.
- [ ] `subscribe_entities` keeps `states` current and calls `on_change` with the IDs that changed.
- [ ] `call_service(..., return_response=True)` returns the response, and raises `HAError` with HA's message on failure.
- [ ] After the connection drops, it reconnects with backoff and resubscribes. `states` keep their last values in the gap, and `connected` is cleared during the gap.
- [ ] It sends `ping` every `ping_interval`.
- [ ] `inventory` prints `entity_id  state  "friendly name"` lines, grouped by domain.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_ha.py` → pass.

**Interfaces:**

```python
def ws_url(ha_url: str) -> str        # "http://h:8123" -> "ws://h:8123/api/websocket"; ws:// kept as is
def apply_compressed(states: dict[str, EntityState], event: dict) -> set[str]
class HAError(Exception): ...
class HAClient:
    def __init__(self, url: str, token: str, *, ping_interval: float = 30, backoff: tuple[float, float] = (1, 60))
    states: dict[str, EntityState]
    connected: asyncio.Event
    async def run(self, entity_ids: Iterable[str], on_change: Callable[[set[str]], None]) -> None   # runs until cancelled
    async def call_service(self, domain: str, service: str, data: dict | None = None, *,
                           target: dict | None = None, return_response: bool = False, timeout: float = 30) -> dict | None
    async def get_config(self) -> dict
    async def get_states(self) -> list[dict]
```

The compressed format used by `subscribe_entities`:
- `"a"` adds full states, keyed by entity ID: `s` is the state, `a` the attributes, `lc` the last-changed time (epoch float), and `lu` the last-updated time, absent when equal to `lc`.
- `"c"` carries changes: `"+"` merges keys, and `"-": {"a": [keys]}` removes attributes.
- `"r"` lists removed entity IDs.

**Steps:**

- [ ] **Step 1: Write `fakeha.py`,** an aiohttp server that handles:
  - `auth_required`, then `auth` with token `"test-token"`, answered by `auth_ok` or `auth_invalid`;
  - `subscribe_entities`: a result, then an `"a"` event built from its `states` dict;
  - `call_service`: it records the call in `.calls`, and replies with `.responses[(domain, service)]`, or `.errors[...]` as an error result;
  - `get_config`: `{"time_zone": "America/Los_Angeles"}`;
  - `get_states`, and `ping`/`pong`.

  Helpers: `await set_state(entity_id, state, attrs)`, which sends a `"c"` event; and `await drop()`, which closes every socket. It also counts `subscribe_count` and `pings`.
- [ ] **Step 2: Write the failing tests:**
  - `test_auth_and_initial_states`;
  - `test_bad_token_raises`;
  - `test_change_event_updates_state_and_calls_back`;
  - `test_apply_compressed`, covering `"a"`, `"c"` with `"+"` and `"-"`, `"r"` and an `lc` update;
  - `test_call_service_with_response`: `calendar.get_events` returns the response, and the fake recorded `target`, `service_data` and `return_response: true`;
  - `test_call_service_error`;
  - `test_reconnect_resubscribes`: with backoff `(0.05, 0.2)`, after `drop()` the client sees `subscribe_count == 2`, kept its states, and set `connected` again;
  - `test_ping`: `ping_interval=0.05` gives at least 1 ping;
  - `test_inventory_output`: contains `light.porch  off  "Porch"`.
- [ ] **Step 3: Implement** `ha.py` and `inventory`.
  - Usage: `python -m inkdash_bridge inventory --ha-url URL`, with the token from the `HA_TOKEN` environment variable.
  - It covers the domains calendar, weather, climate, light, sensor, binary_sensor, number, cover and ai_task, sorted.
- [ ] **Step 4:** Run the tests, then commit "Add-on: Home Assistant WebSocket client and inventory".

```json:metadata
{"files": ["addon/inkdash_bridge/ha.py", "addon/inkdash_bridge/__main__.py", "addon/tests/fakeha.py", "addon/tests/test_ha.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_ha.py", "acceptanceCriteria": ["auth ok and auth_invalid raises without retry", "subscribe_entities keeps states and reports changed ids", "call_service returns response or raises HAError", "reconnects with backoff and resubscribes, keeping states", "pings", "inventory lists entities by domain"], "modelTier": "standard"}
```

### Task 7: Weather (NWS)

**Goal:** Turn the NWS weather entity and its twice-daily and hourly forecasts into the contract's `weather`, plus a rest-of-day forecast for the summary.

**Files:**
- Create: `addon/inkdash_bridge/sources/__init__.py`, `sources/weather.py`
- Test: `addon/tests/test_weather.py`

**Acceptance Criteria:**
- [ ] Day and night periods are paired by **local date**. A night period that starts before 06:00 belongs to the previous date.
- [ ] Today's `high` comes from its daytime period, which is remembered in `memo`.
  - In the evening, once the daytime period is gone, it comes from `memo`.
  - With no memo either, it's the maximum of the current temperature and the rest-of-day hourly temperatures.
- [ ] `daily` covers the next 3 dates as `{"day": "Fri", "condition", "high", "low"}`. The condition comes from the daytime period, or else the night period.
- [ ] An unavailable or unknown weather state gives `None`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_weather.py` → pass.

**Interfaces:**

```python
def pair_twice_daily(forecast: list[dict], tz: ZoneInfo) -> dict[date, dict]   # {"high": int|None, "low": int|None, "condition": str|None}
def weather_piece(state: EntityState | None, twice_daily: list[dict], hourly: list[dict],
                  tz: ZoneInfo, now: datetime, memo: dict[date, int]) -> dict | None
def rest_of_day(hourly: list[dict], tz: ZoneInfo, now: datetime) -> list[dict]
    # [{"hour": "14:00", "condition": "rainy", "temperature": 52, "precip": 80}], from the current hour to 23:00
```

**Steps:**

- [ ] **Step 1: Write the failing tests.**
  - The fixtures use `America/Los_Angeles`, with periods `{"datetime", "is_daytime", "condition", "temperature"}`. Thursday is 54/41 rainy, then Friday rainy 50/39, Saturday cloudy 47/36 and Sunday partlycloudy 49/38.
  - Tests:
    - `test_pairs_by_local_date`;
    - `test_overnight_period_belongs_to_previous_day`: a night period starting at 2026-11-27T00:00 counts as the 26th's low;
    - `test_weather_piece_afternoon`: the state is `rainy`, with `temperature: 52.4`, at now 14:47. It gives `{"condition": "rainy", "temperature": 52, "high": 54, "low": 41, "daily": [Fri rainy 50/39, Sat cloudy 47/36, Sun partlycloudy 49/38]}`, each daily entry shaped `{"day", "condition", "high", "low"}`;
    - `test_evening_uses_memo`;
    - `test_evening_without_memo`;
    - `test_unavailable_returns_none`;
    - `test_rest_of_day_starts_at_current_hour`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: NWS weather".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/__init__.py", "addon/inkdash_bridge/sources/weather.py", "addon/tests/test_weather.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_weather.py", "acceptanceCriteria": ["pairs by local date; overnight periods belong to the previous date", "today's high from daytime period, memo, or max of current and hourly", "daily has next 3 dates", "unavailable weather gives None"], "modelTier": "mechanical"}
```

### Task 8: Calendar

**Goal:** Merge today's events from every calendar entity into the contract's `calendar.today`.

**Files:**
- Create: `addon/inkdash_bridge/sources/calendar.py`
- Test: `addon/tests/test_calendar.py`

**Acceptance Criteria:**
- [ ] `calendar_ids` lists every `calendar.*` entity minus the excluded ones, sorted.
- [ ] A `start` with no time (`"YYYY-MM-DD"`) is all-day, and is included while `start ≤ day < end`.
- [ ] Timed events are clipped to the day: a start before midnight becomes `"00:00"`, and an end after it becomes `"23:59"`.
- [ ] Duplicates are dropped: on (title, start, end), or on title alone for all-day events.
- [ ] Output order: all-day events by title, then timed events by start, then title. Each is exactly `{"title", "allDay": true}` or `{"start", "end", "title"}`. A missing title becomes "Busy".

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_calendar.py` → pass.

**Interfaces:**

```python
def today_window(tz: ZoneInfo, now: datetime) -> tuple[str, str]   # local midnight .. next midnight, ISO with offset
def calendar_ids(states: States, exclude: Iterable[str]) -> list[str]
def merge_events(response: dict[str, dict], tz: ZoneInfo, day: date) -> list[dict]   # response: {"calendar.x": {"events": [...]}}
```

**Steps:**

- [ ] **Step 1: Write the failing tests.**
  - The fixture has two calendars:
    - `calendar.family`: Thanksgiving (all-day), "Turkey in the oven" 10:00–14:00 and "Thanksgiving dinner" 16:00–19:00;
    - `calendar.personal`: "Pick up Grandma" 13:30–14:30, plus "Thanksgiving dinner" again.
  - Tests:
    - `test_merge_dedupes_and_orders`: Thanksgiving first, then the three timed events in order;
    - `test_calendar_ids_excludes`: `calendar.work` excluded;
    - `test_multi_day_all_day_included`: 2026-11-25 to 2026-11-28;
    - `test_event_crossing_midnight_clipped`: yesterday 22:00 to today 01:00 gives `00:00`–`01:00`;
    - `test_window_follows_local_date`: at now 2026-11-26T00:30 local, the window is `2026-11-26T00:00:00-08:00` to `2026-11-27T00:00:00-08:00`;
    - `test_missing_title_is_busy`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: calendar".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/calendar.py", "addon/tests/test_calendar.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_calendar.py", "acceptanceCriteria": ["all calendar entities minus exclude", "all-day detection and multi-day inclusion", "timed events clipped to the day", "dedupe", "ordering and exact keys"], "modelTier": "mechanical"}
```

### Task 9: Todoist's Today view

**Goal:** Read Todoist's Today view and close tasks through Todoist's API v1.

**Files:**
- Create: `addon/inkdash_bridge/todoist.py`
- Test: `addon/tests/test_todoist.py`

**Acceptance Criteria:**
- [ ] `fetch` calls `GET {base}/tasks/filter?query=<filter>&limit=200` with `Authorization: Bearer <token>`, and follows `next_cursor` (passed as `cursor`) until it's `null`.
- [ ] `order_today` puts overdue tasks first, ordered by `(due, day_order, child_order)`, then the rest by `(day_order, child_order)`.
- [ ] `close` posts to `{base}/tasks/{id}/close` and expects 204.
- [ ] Any other status, or a network error, raises `TodoistError` carrying the status.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_todoist.py` → pass.

**Interfaces:**

```python
@dataclass(frozen=True)
class TodoTask: id: str; title: str; due: date | None; day_order: int; child_order: int
def order_today(tasks: list[TodoTask], today: date) -> list[TodoTask]
def tasks_piece(tasks: list[TodoTask]) -> list[dict]        # [{"id", "title", "done": False}]
class TodoistError(Exception): status: int | None
class Todoist:
    def __init__(self, token: str, query: str = "today | overdue", *,
                 base: str = "https://api.todoist.com/api/v1", session: aiohttp.ClientSession | None = None)
    async def fetch(self, today: date) -> list[TodoTask]
    async def close(self, task_id: str) -> None
```

API fields: `id` (a string), `content` (becomes `title`), `due.date` (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS[Z]`; keep the date part), `day_order` and `child_order`.

**Steps:**

- [ ] **Step 1: Write the failing tests,** against an aiohttp `TestServer` standing in for Todoist:
  - `test_fetch_follows_cursor`: two pages;
  - `test_bearer_header`;
  - `test_order_overdue_first`;
  - `test_close_posts`: path `/tasks/6Xg2/close`;
  - `test_errors_raise`: 401, 429 and 500;
  - `test_due_datetime_parsed`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: Todoist Today view".

```json:metadata
{"files": ["addon/inkdash_bridge/todoist.py", "addon/tests/test_todoist.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_todoist.py", "acceptanceCriteria": ["filter endpoint with bearer and cursor paging", "overdue first then day_order", "close posts and expects 204", "errors raise TodoistError with status"], "modelTier": "standard"}
```

### Task 10: Climate and Lights cards

**Goal:** The climate and lights cards from the thermostat and light states, and the service data for a set-point change.

**Files:**
- Create: `addon/inkdash_bridge/sources/climate.py`, `sources/lights.py`
- Test: `addon/tests/test_climate.py`, `test_lights.py`

**Acceptance Criteria:**
- [ ] `climate_card` maps the HA climate entity onto the contract's climate card.
  - `mode` is the state: heat, cool, heat_cool or off.
  - `action` is `hvac_action`, or `"idle"`, or `"off"` when the mode is off.
  - `current` and `humidity` are rounded.
  - `heatTo` is `temperature` in heat mode and `target_temp_low` in heat_cool. `coolTo` is `temperature` in cool mode and `target_temp_high` in heat_cool. Otherwise each is `null`.
  - An unavailable entity gives mode `"off"`, action `"off"` and null numbers.
- [ ] `set_temperature_data` clamps to the set-point limits.
  - In heat or cool mode it returns `{"temperature": v}`.
  - In heat_cool it returns `{"target_temp_low", "target_temp_high"}`, changing one of them and keeping the other.
- [ ] `lights_card` lists the lights in option order, as `{"entity", "name", "on"}`. A light that isn't `on` (including unavailable) is `on: false`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_climate.py addon/tests/test_lights.py` → pass.

**Interfaces:**

```python
def climate_card(state: EntityState | None) -> dict
def set_temperature_data(state: EntityState, target: Literal["heat", "cool"], value: float) -> dict
def lights_card(states: States, lights: Sequence[LightOpt]) -> dict
```

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_climate_heat`:
    - `heat` with `{hvac_action: heating, current_temperature: 66.2, current_humidity: 38, temperature: 68}`
    - gives `{"type":"climate","entity":"climate.hallway","mode":"heat","action":"heating","current":66,"humidity":38,"heatTo":68,"coolTo":null}`;
  - `test_climate_heat_cool`: low 68, high 76 gives `heatTo` 68 and `coolTo` 76;
  - `test_climate_unavailable`;
  - `test_set_heat_mode`: 69 gives `{"temperature": 69}`;
  - `test_set_heat_cool_heat`: 69, with low 68 and high 76, gives `{"target_temp_low": 69, "target_temp_high": 76}`;
  - `test_set_heat_cool_cool_clamped`: cool 69, with low 68, gives high 70;
  - `test_set_clamps_heat_80`: 90 gives 80;
  - `test_lights_card`, and `test_light_unavailable_off`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: climate and lights cards".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/climate.py", "addon/inkdash_bridge/sources/lights.py", "addon/tests/test_climate.py", "addon/tests/test_lights.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_climate.py addon/tests/test_lights.py", "acceptanceCriteria": ["climate card mapping incl. humidity and heat_cool", "unavailable climate gives off and nulls", "set_temperature_data clamps and keeps the other set point", "lights in option order, unavailable as off"], "modelTier": "mechanical"}
```

### Task 11: Car card

**Goal:** The car card from the Ioniq 5's Bluelink entities, and the Emporia charger's power.

**Files:**
- Create: `addon/inkdash_bridge/sources/car.py`
- Test: `addon/tests/test_car.py`

**Acceptance Criteria:**
- [ ] `charging` is true when `charger_power` is configured, available and over 0.5 kW. Otherwise it falls back to `is_on(charging)`.
- [ ] The ready time is `updated` plus `time_to_full` minutes, rounded to 5 minutes, in local time.
  - `updated` is the state of the timestamp sensor.
  - If that sensor is missing, the `time_to_full` sensor's `last_changed` is used instead.
- [ ] `line` follows the first rule that applies:

  | Condition | `line` |
  |---|---|
  | battery `null` | "No data from the car" |
  | charging, with a limit | "To {limit}%", plus " · {clock_ampm(ready)}" when the ready time is known |
  | charging, no limit | "Charging" |
  | plugged in, battery ≥ limit | "Charged · plugged in" |
  | plugged in | "Plugged in" |
  | otherwise | "Not plugged in" |
- [ ] `battery` and `limit` are rounded integers, or `null`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_car.py` → pass.

**Interfaces:** `def car_card(states: States, opt: CarOpt, tz: ZoneInfo) -> dict   # {"type": "car", "battery", "limit", "line"}`

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_charging_from_charger`:
    - charger 7300 W while the car's own flag is off (stale), updated 14:21 local, time to full 559 min, limit 80, battery 72;
    - gives `{"type":"car","battery":72,"limit":80,"line":"To 80% · 11:40 pm"}`.
  - `test_ready_time_rounds`: 23:37 gives 11:35 pm, and 23:38 gives 11:40 pm.
  - `test_charged_plugged_in`: 80 of 80.
  - `test_plugged_in`.
  - `test_not_plugged_in`.
  - `test_car_unavailable`: battery `unavailable` gives battery `null` and "No data from the car".
  - `test_no_charger_uses_car_flag`.
  - `test_charger_unavailable_uses_car_flag`.
  - `test_charging_without_time_to_full`: "To 80%".
  - `test_charging_without_limit`: "Charging".
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: car card".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/car.py", "addon/tests/test_car.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_car.py", "acceptanceCriteria": ["charging from charger power over 0.5 kW, else the car flag", "ready time from data time plus minutes, rounded to 5", "line texts per the table", "unavailable battery gives No data from the car"], "modelTier": "mechanical"}
```

### Task 12: Home card

**Goal:** The Home card's exception rows (garage, printer, power), and its grey line.

**Files:**
- Create: `addon/inkdash_bridge/sources/home.py`
- Test: `addon/tests/test_home.py`

**Acceptance Criteria:**
- [ ] Rows come in this order: garage, printer, power, then the grey line.
- [ ] **Garage** (the cover's state, with `since` = its `last_changed`, and N = `after_minutes`):
  - Any state other than `closed`, held for at least N minutes, gives `{"icon":"garage","text":"Garage open since {clock(since)}","strong":true}`.
  - In the first N minutes, it gives neither that row nor the grey line.
  - `unavailable` or `unknown` for at least N minutes gives "Garage status unknown", strong.
  - `closed` gives the grey line, `{"icon":"check","text":"Garage closed","strong":false}`.
- [ ] **Printer:** while the state is in `printing_states`, the row is "Print done {clock(round5(end))}". The end is the `finishes_at` timestamp, or now + `remaining_minutes`. With neither, the row is "Printing". The icon is `printer`, strong.
- [ ] **Power:**
  - The house total is `entity` minus the sum of `exclude`. Unavailable excludes count as 0, and the result is clamped at 0 or more.
  - The row is shown from `notify_above_kw` upward, and stays shown while the total is at least the threshold minus 0.2. The memo remembers whether it's shown.
  - The text is "Using {kw:.1f} kW", with the icon `bolt`, strong.
  - An unknown house total gives no row.
- [ ] No garage option means no garage row and no grey line.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_home.py` → pass.

**Interfaces:**

```python
@dataclass
class HomeMemo: power_shown: bool = False
def home_card(states: States, opts: Options, now: datetime, tz: ZoneInfo, memo: HomeMemo) -> dict
    # {"type": "status", "label": "Home", "rows": [...]}
```

**Steps:**

- [ ] **Step 1: Write the failing tests,** at now 15:20 local:
  - `test_garage_open_row`: open since 15:10;
  - `test_garage_grace_period_shows_neither`: open since 15:17;
  - `test_garage_closed_calm`;
  - `test_garage_unavailable`: for 10 minutes;
  - `test_printer_finishes_at`: `2026-11-26T23:48:30+00:00` gives "Print done 3:50";
  - `test_printer_remaining`: 32 minutes gives 3:50;
  - `test_printer_idle_no_row`;
  - `test_power_excludes_charger`: 9.1 kW minus 7.3 gives "Using 1.8 kW";
  - `test_power_hysteresis`: with the threshold at 1.5, the sequence 1.6, 1.4, 1.2, 1.4 is shown, shown, hidden, hidden;
  - `test_power_watts`: 1800 W;
  - `test_power_unknown_hides_row`;
  - `test_row_order`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: Home card".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/home.py", "addon/tests/test_home.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_home.py", "acceptanceCriteria": ["garage open since / grace period / unknown / Garage closed", "printer row from end time or remaining minutes, rounded to 5", "power minus excluded charger with 0.2 kW hysteresis", "row order"], "modelTier": "mechanical"}
```

### Task 13: Building the contract, and the bridge runtime

**Goal:** Assemble the sources into the contract with a pure `build_contract`, prove it against a golden file, and run it live from Home Assistant and Todoist with the visible-change filter. Also add `once`.

**Files:**
- Create: `addon/inkdash_bridge/build.py`, `addon/inkdash_bridge/bridge.py`
- Modify: `addon/inkdash_bridge/__main__.py` (`once`)
- Create the fixture, `addon/tests/fixtures/thanksgiving/`: `options.json`, `states.json`, `twice_daily.json`, `hourly.json`, `calendar.json` and `todoist.json`
- Create: `addon/tests/golden/thanksgiving.json`
- Test: `addon/tests/test_build.py`, `test_bridge.py`

**Acceptance Criteria:**
- [ ] `build_contract` on the fixture equals `golden/thanksgiving.json`. Running with `UPDATE_GOLDEN=1` rewrites the golden file.
- [ ] The golden file renders in the app with no QML warnings, and looks like the design sample with these differences:
  - "Thanksgiving" is an all-day row;
  - the Home rows are "Print done 3:50", "Using 1.8 kW" and "Garage closed".
- [ ] **Bridge, on connect:** it reads `get_config` (for the time zone) and `get_states` (for the calendar IDs), then subscribes to the configured entities, the weather entity and the calendar IDs.
- [ ] **Bridge, refreshing:**
  - The calendar: at start, every `calendar_s`, and whenever a calendar entity changes.
  - Both forecasts: at start, every `forecast_s`, and whenever the weather entity changes.
  - Todoist: at start, and every `todoist_s`.
- [ ] **Bridge, publishing:** it rebuilds on any input change and every `rebuild_s`. It publishes only when `visible()` differs from the last published contract. It never rebuilds while HA is disconnected.
- [ ] **Bridge, failures:** if a Todoist, calendar or forecast fetch fails, it keeps the last good value and logs once per run of failures.
- [ ] **`once`:** `python -m inkdash_bridge once [--options PATH] (--ha-url URL | --fixture DIR)` prints the contract JSON. With `--fixture`, the options default to the fixture's `options.json`, and `--options` overrides them.

**Verify:** `addon/.venv/bin/pytest -q addon/tests` → pass. Then:

```bash
addon/.venv/bin/python -m inkdash_bridge once --fixture addon/tests/fixtures/thanksgiving > out/golden.json
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --data out/golden.json --freeze-clock --screenshot out/golden.png
```

Expected: no QML warnings.

**Interfaces:**

```python
@dataclass
class Inputs: states: States; tz: ZoneInfo; twice_daily: list[dict]; hourly: list[dict]
              calendar: dict[str, dict]; tasks: list[TodoTask]; summary: str = ""
@dataclass
class Memo: weather: dict[date, int] = field(default_factory=dict); home: HomeMemo = field(default_factory=HomeMemo)
def build_contract(inputs: Inputs, opts: Options, now: datetime, memo: Memo) -> dict
def visible(contract: dict) -> dict                                   # without "snapshot"
def load_fixture(path: Path) -> tuple[Inputs, Options, datetime]      # now = 2026-11-26T14:47 local
@dataclass
class Intervals: calendar_s: float = 300; forecast_s: float = 3600; todoist_s: float = 60; rebuild_s: float = 60
class Bridge:
    def __init__(self, opts: Options, ha: HAClient, todoist: Todoist | None, *,
                 clock: Callable[[], datetime] = lambda: datetime.now(UTC), intervals: Intervals = Intervals())
    contract: dict | None
    def subscribe(self, callback: Callable[[dict], None]) -> Callable[[], None]
    async def run(self) -> None
    async def refresh_todoist(self) -> None
    def set_summary(self, text: str) -> None
```

**Steps:**

- [ ] **Step 1: Write the fixture.** It mirrors the design sample:
  - weather: rainy 52, 54/41; Fri rainy 50/39, Sat cloudy 47/36, Sun partlycloudy 49/38. Hourly: rainy through 14:00, cloudy from 15:00;
  - calendars: the Task 8 fixture;
  - Todoist: "Chill the cider" and "Set the table for eight";
  - Nest: heat, heating, 66 °F, 38%, set to 68;
  - lights: Living on, Kitchen on, Porch off;
  - car: battery 72, limit 80, charger 7300 W, updated 14:21, 559 minutes to full;
  - garage: closed;
  - printer: printing until 15:48 local;
  - house power: 9.1 kW, with the charger excluded.
- [ ] **Step 2: Write the failing tests:**
  - `test_golden_thanksgiving`;
  - `test_bridge_publishes_on_light_change`: with FakeHA, switching the porch on gives one publish, with `lights[2].on` true;
  - `test_bridge_ignores_invisible_change`: house power 0.41 → 0.43 kW, below the threshold, gives no publish;
  - `test_no_rebuild_while_disconnected`;
  - `test_todoist_failure_keeps_last_tasks`: the fake Todoist returns 500 on the second fetch;
  - `test_calendar_refetch_on_entity_change`.
- [ ] **Step 3: Implement** `build.py`, `bridge.py` and `once`.
- [ ] **Step 4:** Run the tests and the Verify commands, then commit "Add-on: contract builder, bridge runtime and once".

```json:metadata
{"files": ["addon/inkdash_bridge/build.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/__main__.py", "addon/tests/fixtures/thanksgiving/options.json", "addon/tests/fixtures/thanksgiving/states.json", "addon/tests/fixtures/thanksgiving/twice_daily.json", "addon/tests/fixtures/thanksgiving/hourly.json", "addon/tests/fixtures/thanksgiving/calendar.json", "addon/tests/fixtures/thanksgiving/todoist.json", "addon/tests/golden/thanksgiving.json", "addon/tests/test_build.py", "addon/tests/test_bridge.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests", "acceptanceCriteria": ["build_contract matches the golden file", "golden contract renders in the app without QML warnings", "bridge subscribes, refreshes on schedule and on entity changes", "publishes only visible changes; no rebuild while disconnected", "fetch failures keep the last good value", "once prints the contract"], "modelTier": "standard"}
```

### Task 14: Serving `/dashboard.json`, and the app's token

**Goal:** The add-on serves the contract on its own port behind its own token, and the app sends that token.

**Files:**
- Create: `addon/inkdash_bridge/server.py`
- Modify: `addon/inkdash_bridge/__main__.py` (`serve`)
- Modify: `app/src/datasource.h`, `app/src/datasource.cpp` (`setToken`, and the header on http(s) requests)
- Modify: `app/src/main.cpp` (`--token`, defaulting to the `INKDASH_TOKEN` environment variable)
- Test: `addon/tests/test_server.py`

**Acceptance Criteria:**
- [ ] `GET /dashboard.json` returns 200 with the contract, `Content-Type: application/json; charset=utf-8` and `Cache-Control: no-store`. Before the first build it returns 503 `{"error":"starting"}`.
- [ ] Every route requires `Authorization: Bearer <dashboard_token>`, checked with `hmac.compare_digest`. A missing or wrong token gets 401 `{"error":"unauthorized"}`.
- [ ] 5 failures from one address within 60 s get that address 429 for 60 s, even with the right token.
- [ ] No token appears in the logs.
- [ ] `serve [--options PATH] (--ha-url URL | --fixture DIR) [--port 8765]` binds `0.0.0.0`. The options follow the same rule as `once`.
- [ ] The app sends `Authorization: Bearer <token>` on http(s) requests when a token is set.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_server.py` → pass. Then, by hand:

```bash
addon/.venv/bin/python -m inkdash_bridge serve --options addon/dev/options.example.json --fixture addon/tests/fixtures/thanksgiving &
./build-desktop/inkdash --data http://localhost:8765/dashboard.json --token <the example's dashboard_token> --refresh 60
```

Expected: the dashboard appears. With a wrong token, the app shows the error text instead.

**Interfaces:**

```python
def make_app(bridge: Bridge, opts: Options, *, clock: Callable[[], float] = time.monotonic) -> web.Application
```

```cpp
void DataSource::setToken(const QString &token);
```

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_requires_token`: none, and wrong;
  - `test_serves_contract`;
  - `test_lockout`: 5 wrong tokens, then the right one gets 429. After 60 s on the fake clock, it gets 200;
  - `test_starting_503`;
  - `test_token_not_logged`, with caplog.
- [ ] **Step 2:** Implement `server.py` and `serve`, plus the app's token support. Then rebuild the app.
- [ ] **Step 3:** Run the tests and the manual check, then commit "Add-on: /dashboard.json behind its own token; app sends the token".

```json:metadata
{"files": ["addon/inkdash_bridge/server.py", "addon/inkdash_bridge/__main__.py", "app/src/datasource.h", "app/src/datasource.cpp", "app/src/main.cpp", "addon/tests/test_server.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_server.py", "acceptanceCriteria": ["GET /dashboard.json 200 with headers, 503 before first build", "bearer token required, compared in constant time", "5 failures in 60 s give 429 for 60 s", "tokens never logged", "app sends the bearer token on http(s)"], "modelTier": "standard"}
```

> **User checkpoint B:** Phase 1 is done when the user confirms the real house on the laptop.

## Milestone 2: the add-on (Phase 2)

### Task 15: Add-on packaging

**Goal:** The bridge runs as a Home Assistant add-on, using the Supervisor token and the options from the Configuration tab, and logs hints for entity IDs that don't exist.

**Files:**
- Create: `addon/config.yaml`, `addon/Dockerfile`, `addon/.dockerignore`, `addon/DOCS.md`
- Create: `addon/inkdash_bridge/hints.py`
- Modify: `addon/inkdash_bridge/__main__.py` (Supervisor mode)
- Test: `addon/tests/test_hints.py`, `addon/tests/test_config_yaml.py`

**Acceptance Criteria:**
- [ ] `config.yaml` has:
  - `name: inkdash`, `version: "0.1.0"`, `slug: inkdash`, a `description`, and `arch: [aarch64, amd64]`;
  - `init: false`, `startup: application`, `boot: auto` and `homeassistant_api: true`;
  - `ports: {"8765/tcp": 8765}` and a `ports_description`.

  Its `options` hold a default for every key in `Options`, and its `schema` types match them:
  - `password` for the two tokens (`todoist_token` optional);
  - `str?` for every entity inside a device section, so a section can stay empty;
  - `float?` and `int(1,120)?` for numbers.
- [ ] `test_config_yaml` passes: every option key has a schema entry, and `parse_options` accepts the defaults plus `dashboard_token: "x"` and `weather: "weather.x"`.
- [ ] Supervisor mode: when `SUPERVISOR_TOKEN` is set and there's no `--ha-url`, it connects to `ws://supervisor/core/websocket` with that token, reads `/data/options.json`, and uses `/data` as its data directory.
- [ ] At startup, `entity_hints` logs one line per configured entity that's missing from Home Assistant, listing up to 15 entities of the same domain, sorted.
- [ ] The Dockerfile is:

  ```dockerfile
  FROM ghcr.io/home-assistant/base-python:3.14-alpine3.24
  WORKDIR /app
  COPY pyproject.toml ./
  COPY inkdash_bridge ./inkdash_bridge
  RUN pip install --no-cache-dir .
  CMD ["python3", "-m", "inkdash_bridge", "serve"]
  ```

  The image builds, and `--help` runs in it.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_hints.py addon/tests/test_config_yaml.py` → pass. Then `docker build -t inkdash-addon addon && docker run --rm inkdash-addon python3 -m inkdash_bridge --help` → the usage lists `serve`, `once` and `inventory`.

**Interfaces:** `def entity_hints(opts: Options, states: list[dict]) -> list[str]`, giving lines like `car.battery: sensor.x not found. sensor entities: sensor.a, sensor.b, … (12 more)`.

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_hint_for_missing_entity`;
  - `test_no_hint_when_present`;
  - `test_config_yaml_options_parse`, which reads `config.yaml` with a tiny loader. PyYAML is a dev-only dependency: add `pyyaml` to the `dev` extra.
- [ ] **Step 2:** Implement, then run the tests and the Docker build.
- [ ] **Step 3: Write `DOCS.md`:** installing as a local add-on, every option, and the `inventory` command.
- [ ] **Step 4:** Commit "Add-on: packaging, Supervisor mode and entity hints".

```json:metadata
{"files": ["addon/config.yaml", "addon/Dockerfile", "addon/.dockerignore", "addon/DOCS.md", "addon/inkdash_bridge/hints.py", "addon/inkdash_bridge/__main__.py", "addon/pyproject.toml", "addon/tests/test_hints.py", "addon/tests/test_config_yaml.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_hints.py addon/tests/test_config_yaml.py && docker build -t inkdash-addon addon && docker run --rm inkdash-addon python3 -m inkdash_bridge --help", "acceptanceCriteria": ["config.yaml keys, options and schema per the list", "Supervisor mode uses SUPERVISOR_TOKEN, /data/options.json and /data", "missing entities logged with same-domain candidates", "image builds and --help runs"], "modelTier": "standard"}
```

> **User checkpoint C:** install the add-on in the VM and check that it survives a reboot.

## Milestone 3: live (Phase 3)

### Task 16: `/live` push

**Goal:** Screens get the contract over a WebSocket the moment something visible changes, plus a heartbeat.

**Files:**
- Modify: `addon/inkdash_bridge/server.py`
- Test: `addon/tests/test_live.py`

**Acceptance Criteria:**
- [ ] `GET /live` requires the token, with the same auth and lockout, before it upgrades.
- [ ] On connect, the add-on sends `{"type":"dashboard","data":…}` straight away if a contract exists. It sends the same to every client on each Bridge publish.
- [ ] It sends `{"type":"heartbeat"}` every `heartbeat_s`.
- [ ] An incoming `{"type":"action"}` goes to `actions.handle(msg)` and the reply is sent back. Without an actions handler, the reply is `{"type":"result","id":…,"ok":false,"error":"actions not enabled"}`.
- [ ] Malformed messages are logged and ignored. Disconnected clients are removed.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_live.py` → pass.

**Interfaces:** `make_app(bridge, opts, *, actions: "Actions | None" = None, heartbeat_s: float = 60, clock=time.monotonic)`

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_live_requires_token`;
  - `test_live_sends_current_then_changes`;
  - `test_live_heartbeat`, with `heartbeat_s=0.05`;
  - `test_action_without_handler_replies_not_enabled`;
  - `test_many_clients_all_receive`;
  - `test_malformed_ignored`.
- [ ] **Step 2:** Implement, then run the tests.
- [ ] **Step 3:** Commit "Add-on: /live push and heartbeat".

```json:metadata
{"files": ["addon/inkdash_bridge/server.py", "addon/tests/test_live.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_live.py", "acceptanceCriteria": ["token required before upgrade", "current contract on connect, then every publish to all clients", "heartbeat", "actions routed or answered not enabled", "malformed messages ignored"], "modelTier": "standard"}
```

### Task 17: App: WebSocket data source

**Goal:** `DataSource` reads `ws://` and `wss://` sources with the bearer token, batches pushes over 1 s, reconnects, reports whether it's online, and can send actions.

**Files:**
- Modify: `app/src/datasource.h`, `app/src/datasource.cpp`
- Modify: `app/CMakeLists.txt`: `Qt6::WebSockets` for the app; and `tst_datasource` (`Qt6::Test`) plus its `add_test`, only when not cross-compiling
- Create: `app/tests/tst_datasource.cpp`
- Modify: `README.md`: `brew install qtwebsockets` among the desktop prerequisites

**Acceptance Criteria:**
- [ ] It connects with `Authorization: Bearer <token>`. The server sees the header.
- [ ] The first dashboard applies at once. Later pushes are batched: the latest is applied `batchMs` after the first push of a burst, as one `dataChanged`.
- [ ] Any message updates `lastMessageAt`. `online` is true for a file source; for http, after a successful load within `offlineAfterMs`; for ws, after a message within `offlineAfterMs`.
- [ ] It reconnects after a close, with a doubling backoff between `minMs` and `maxMs`.
- [ ] `send()` adds `type` and an `id`, and returns the id. A matching result emits `actionResult(id, ok, error)`. `send()` returns -1 when it isn't connected.
- [ ] `live` is true for ws sources.
- [ ] `scripts/build-rm2.sh` still builds. The rM2 sysroot has `libQt6WebSockets.so.6.10.3`.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → `qml` and `datasource` pass. Then `scripts/build-rm2.sh` → builds.

**Interfaces:**

```cpp
Q_PROPERTY(bool online READ online NOTIFY onlineChanged)
Q_PROPERTY(QDateTime lastMessageAt READ lastMessageAt NOTIFY onlineChanged)
Q_PROPERTY(bool canSend READ canSend NOTIFY onlineChanged)   // ws source and connected
Q_PROPERTY(bool live READ live NOTIFY dataChanged)            // the source is ws:// or wss://
void setBatchMs(int ms);                      // default 1000
void setOfflineAfterMs(int ms);               // default 300000
void setReconnectMs(int minMs, int maxMs);    // default 1000, 60000
Q_INVOKABLE int send(const QVariantMap &action);
signals: void onlineChanged(); void actionResult(int id, bool ok, const QString &error);
```

**Steps:**

- [ ] **Step 1: Write the failing tests** in `tst_datasource.cpp`, against a `QWebSocketServer` on `127.0.0.1:0`:
  - `connectsWithBearerToken`: the server checks `request().rawHeader("Authorization") == "Bearer secret"`;
  - `firstDashboardImmediate`;
  - `batchesBurst`: 3 pushes within 100 ms with `batchMs` 300 give one `dataChanged`, with the third push's data;
  - `heartbeatKeepsOnline`;
  - `goesOfflineAfterSilence`: `offlineAfterMs` 200;
  - `reconnectsAfterClose`: reconnect at 50–200 ms;
  - `sendMatchesResults`;
  - `sendWhenDisconnectedReturnsMinusOne`.
- [ ] **Step 2:** Implement, then run `brew install qtwebsockets` if it's missing.
- [ ] **Step 3:** Build, run the tests and the rM2 build, then commit "App: WebSocket data source with batching and actions".

```json:metadata
{"files": ["app/src/datasource.h", "app/src/datasource.cpp", "app/CMakeLists.txt", "app/tests/tst_datasource.cpp", "README.md"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure && scripts/build-rm2.sh", "acceptanceCriteria": ["bearer header on ws connect", "first dashboard immediate, bursts batched into one dataChanged", "online and lastMessageAt per source kind", "reconnect with doubling backoff", "send ids and actionResult; -1 when disconnected", "rM2 build still works"], "modelTier": "standard"}
```

### Task 18: App: offline row; local state survives pushes

**Goal:** Live pushes don't wipe out local changes in progress, and lost contact shows as a Home exception.

**Files:**
- Modify: `app/qml/HeatCard.qml`, `LightsCard.qml`, `TodayList.qml`, `HomeCard.qml`, `Dashboard.qml`, `Main.qml`
- Modify: `tools/make_icons.py`: add `offline`, a cloud with a slash, and its white and grey variants
- Create: `assets/icons/offline.svg`, `offline-white.svg`, `offline-grey.svg`
- Test: `app/tests/tst_cards.qml`, `tst_today.qml`

**Acceptance Criteria:**
- [ ] **HeatCard** resets `target` only when the reported `{mode, heatTo, coolTo}` differ from what it last saw.
- [ ] **LightsCard** resets a light only when that light's reported `on` changes.
- [ ] **TodayList** forgets its tick and hide state only for task IDs that are no longer present.
- [ ] **HomeCard** gains `property var extraRows: []`, shown ahead of `rows`.
- [ ] **Dashboard** gains `online` and `lastMessageAt`, bound from `DataSource` in Main. While `online` is false, `extraRows` starts with `{"icon":"offline","text":"Offline since " + clock(lastMessageAt),"strong":true}`.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → pass.

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_heat_keeps_target_on_same_data`: `step(1)`, then a new but equal climate object, leaves `target` at 69;
  - `test_heat_resets_on_new_setpoint`: `heatTo` 70 gives 70;
  - `test_light_keeps_toggle_on_same_data`;
  - `test_light_resets_only_changed_light`;
  - `test_today_keeps_tick_on_same_tasks`;
  - `test_offline_row`: `online` false and `lastMessageAt` 14:47 give the first row "Offline since 2:47".
- [ ] **Step 2:** Implement, and regenerate the icons with `python3 tools/make_icons.py`.
- [ ] **Step 3:** Run the tests, then commit "App: keep local state across pushes; offline row".

```json:metadata
{"files": ["app/qml/HeatCard.qml", "app/qml/LightsCard.qml", "app/qml/TodayList.qml", "app/qml/HomeCard.qml", "app/qml/Dashboard.qml", "app/qml/Main.qml", "tools/make_icons.py", "assets/icons/offline.svg", "assets/icons/offline-white.svg", "assets/icons/offline-grey.svg", "app/tests/tst_cards.qml", "app/tests/tst_today.qml"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["cards reset only when their own reported values change", "extraRows shown before rows", "Offline since row while offline"], "modelTier": "standard"}
```

### Task 19: App: scheduled full refresh

**Goal:** Clear ghosting with a full refresh after 30 partial updates and at 03:00, but never within 30 s of a touch.

**Files:**
- Create: `app/qml/RefreshPolicy.qml`
- Modify: `app/qml/Main.qml`:
  - `onFrameSwapped` → `policy.frame(Date.now())`;
  - a passive `PointHandler` on the canvas → `policy.touched(Date.now())`;
  - the existing 1 s timer → `policy.tick(new Date())`;
  - `onFullRefreshDue` → `cleanScreen()`;
  - the end of the flash → `policy.reset()`.
- Modify: `app/src/main.cpp`: `--full-refresh-after N`, default 30, where 0 disables it
- Modify: `app/CMakeLists.txt`, `README.md` (the option)
- Test: `app/tests/tst_refresh.qml`

**Acceptance Criteria:**
- [ ] Frames less than `coalesceMs` (1000) after the last counted frame belong to the same update.
- [ ] After `partialsBeforeFull` counted updates, `due` becomes true. 03:00 makes it due once a day.
- [ ] A due refresh emits `fullRefreshDue` only once there's been no touch for `idleMs` (30000).
- [ ] `reset()` sets the count to 0 and clears `due`.
- [ ] With `partialsBeforeFull` 0, nothing is counted, but 03:00 still applies.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → pass.

**Interfaces:**

```qml
QtObject {
    property int partialsBeforeFull: 30
    property int idleMs: 30000
    property int coalesceMs: 1000
    readonly property int partials
    readonly property bool due
    signal fullRefreshDue()
    function frame(ms) {}
    function touched(ms) {}
    function tick(date) {}
    function reset() {}
}
```

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_coalesces_frames`;
  - `test_due_after_30`;
  - `test_waits_for_idle`;
  - `test_three_am`;
  - `test_disabled_when_zero`;
  - `test_reset`.

  Each one passes explicit times in milliseconds.
- [ ] **Step 2:** Implement, wire it into Main and `main.cpp`, and document the option.
- [ ] **Step 3:** Run the tests, then commit "App: scheduled full refresh".

```json:metadata
{"files": ["app/qml/RefreshPolicy.qml", "app/qml/Main.qml", "app/src/main.cpp", "app/CMakeLists.txt", "README.md", "app/tests/tst_refresh.qml"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["frames coalesce within 1 s", "due after 30 updates and at 03:00", "waits for 30 s without touch", "reset clears", "0 disables counting"], "modelTier": "standard"}
```

> **User checkpoint D:** live updates on the real house.

## Milestone 4: actions (Phase 4)

### Task 20: Add-on actions

**Goal:** Carry out the screen's actions in Home Assistant and Todoist, and only for configured entities and listed tasks.

**Files:**
- Create: `addon/inkdash_bridge/actions.py`
- Modify: `addon/inkdash_bridge/__main__.py`: build `Actions` and pass it to `make_app`
- Test: `addon/tests/test_actions.py`

**Acceptance Criteria:**
- [ ] **`climate.set`:**
  - Allowed only when `entity == opts.climate`.
  - Carried out as `climate.set_temperature` with `entity_id` plus `set_temperature_data(state, target, value)`.
- [ ] **`light.set`:**
  - Allowed only for entities in `opts.lights`.
  - Carried out as `light.turn_on` or `light.turn_off`.
- [ ] **`todo.complete`:**
  - Allowed only when `task` is an `id` in `bridge.contract["tasks"]`.
  - Carried out as `todoist.close(task)` followed by `bridge.refresh_todoist()`.
- [ ] Errors come back in `error`:
  - `"unknown action"`, `"not allowed"`, `"timed out"` (after `timeout`, 10 s);
  - `"Home Assistant: <message>"`, `"Todoist: <status>"`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_actions.py` → pass.

**Interfaces:**

```python
class Actions:
    def __init__(self, opts: Options, ha: HAClient, bridge: Bridge, todoist: Todoist | None, *, timeout: float = 10)
    async def handle(self, msg: dict) -> dict
```

**Steps:**

- [ ] **Step 1: Write the failing tests,** with FakeHA recording the calls and a fake Todoist recording the closes:
  - `test_climate_heat_mode`;
  - `test_climate_heat_cool_keeps_other`;
  - `test_light_on_off`;
  - `test_rejects_unconfigured_entity`;
  - `test_todo_complete_closes_and_refreshes`;
  - `test_todo_unknown_id_rejected`;
  - `test_ha_error_reported`;
  - `test_timeout`.
- [ ] **Step 2:** Implement, wire it in, then run the tests.
- [ ] **Step 3:** Commit "Add-on: actions with allowlist".

```json:metadata
{"files": ["addon/inkdash_bridge/actions.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_actions.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_actions.py", "acceptanceCriteria": ["climate.set maps to set_temperature with clamping", "light.set maps to turn_on/turn_off", "todo.complete closes and refreshes", "only configured entities and listed tasks", "error strings per the list"], "modelTier": "standard"}
```

### Task 21: App: sending actions, with confirm and revert

**Goal:** Taps on the set point, the lights and the to-dos go to the add-on. The screen keeps its local value until the data agrees, the action fails (it reverts and shows a Home row for a minute), or 15 s pass (it reverts).

**Files:**
- Modify: `app/qml/HeatCard.qml`, `LightsCard.qml`, `TodayList.qml`, `HomeCard.qml`, `Dashboard.qml`, `Main.qml`. Main passes the `DataSource` to `Dashboard` as `actions`.
- Modify: `tools/make_icons.py`: add `alert`, a circle with "!"
- Create: `assets/icons/alert*.svg`
- Test: `app/tests/tst_actions.qml`

**Acceptance Criteria:**
- [ ] **The `actions` object** has `live`, `send(map) → id` and the signal `actionResult(id, ok, error)`.
  - When `live` is false (file or http source), nothing is sent and the behaviour stays local, as now.
  - When `live` is true and `send` returns -1, it's an immediate failure.
- [ ] **HeatCard:**
  - Each step restarts the `debounceMs` timer (1500).
  - When the timer fires, it sends `climate.set` with `{entity, target: cooling ? "cool" : "heat", value}` and remembers the pending value.
  - When the reported value equals the pending one, the pending value is cleared.
  - On failure, `target` reverts to the reported value and the card calls `failed("Couldn't reach the thermostat")`.
  - With no confirmation within `confirmTimeoutMs` (15000), it reverts silently.
- [ ] **LightsCard:**
  - A toggle sends `light.set` `{entity, on}` at once, and keeps a pending state per light.
  - Agreement confirms it.
  - Failure reverts it and calls `failed("Couldn't reach " + name)`.
  - The 15 s timeout reverts it.
- [ ] **TodayList:**
  - When the `leaveMs` timer (2500) fires for a ticked task, it sends `todo.complete` `{task: id}`. Un-ticking before then sends nothing.
  - The task leaving `tasks` confirms it.
  - Failure un-ticks and un-hides it, and calls `failed("Couldn't reach Todoist")`.
  - The 15 s timeout un-hides it.
- [ ] **Dashboard** turns each `failed(text)` into `{"icon":"alert","text":text,"strong":true}` in `extraRows`, after the offline row, for 60 s.

**Verify:** `ctest --test-dir build-desktop --output-on-failure` → pass.

**Steps:**

- [ ] **Step 1: Write the failing tests.**
  - The fake `actions` is a `QtObject` with `live: true`, a `sent` list, `send(a)` that records `a` and returns an id, and a `signal actionResult(int id, bool ok, string error)`.
  - The timers are set short: `debounceMs` 50, `confirmTimeoutMs` 300, `leaveMs` 50.
  - Tests:
    - `test_setpoint_debounced_single_send`: 3 steps from 68 give a single send with value 71;
    - `test_setpoint_confirmed_clears_pending`;
    - `test_setpoint_failure_reverts_and_reports`;
    - `test_setpoint_timeout_reverts`;
    - `test_light_send_and_revert`;
    - `test_todo_sent_after_leave_and_not_if_unticked`;
    - `test_todo_failure_unhides`;
    - `test_failure_row_expires`: 60 s, set to 200 ms in the test via `Dashboard.failureMs`;
    - `test_local_only_when_not_live`.
- [ ] **Step 2:** Implement, and regenerate the icons.
- [ ] **Step 3:** Run the tests, then commit "App: send actions with confirm and revert".

```json:metadata
{"files": ["app/qml/HeatCard.qml", "app/qml/LightsCard.qml", "app/qml/TodayList.qml", "app/qml/HomeCard.qml", "app/qml/Dashboard.qml", "app/qml/Main.qml", "tools/make_icons.py", "assets/icons/alert.svg", "assets/icons/alert-white.svg", "assets/icons/alert-grey.svg", "app/tests/tst_actions.qml"], "verifyCommand": "ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["set point debounced 1.5 s into one climate.set", "lights and to-dos send per the rules", "confirm on agreement, revert plus Couldn't reach row on failure, silent revert after 15 s", "failure rows expire after 60 s", "local-only when the source is not live"], "modelTier": "standard"}
```

> **User checkpoint E:** taps work on the real house.

## Milestone 5: the summary (Phase 5)

### Task 22: Summary building blocks

**Goal:** Today's facts for the model, a width check that matches the screen, and a rule-based sentence.

**Files:**
- Create: `addon/inkdash_bridge/textfit.py`, `addon/inkdash_bridge/summary.py` (facts, digest, rules and `INSTRUCTIONS`)
- Create: `addon/inkdash_bridge/fonts/ShipporiMinchoB1-Medium.ttf` and `OFL-ShipporiMinchoB1.txt`, copied from `assets/fonts/`
- Modify: `tools/prepare_fonts.py`, which also writes those two files; `addon/pyproject.toml` (package data)
- Test: `addon/tests/test_textfit.py`, `addon/tests/test_summary_rules.py`

**Acceptance Criteria:**
- [ ] `TextFit().lines(SAMPLE)` returns `["A slow, wet Thanksgiving. Showers ease by", "mid-afternoon; dinner at four."]`, at 18 px and 488 px. `SAMPLE` is the contract's summary.
- [ ] `check()` returns `None` when the text fits. Otherwise it returns `"longer than 100 characters"` or `"wraps to N lines at W px"`.
- [ ] `facts()` returns, with values from the golden fixture:
  - `date`: `"Thursday 26 November"`;
  - `allDay`: `["Thanksgiving"]`;
  - `events`: the events not yet ended, as `[{"time": "4:00 pm", "title": "Thanksgiving dinner"}]`;
  - `forecast`: `rest_of_day(...)`;
  - `openTodos`: `2`;
  - `house`: the strong Home rows, `["Print done 3:50", "Using 1.8 kW"]`.
- [ ] `digest()` changes when an all-day event, an event, the forecast's sequence of conditions, or a house row changes. It ignores temperatures and the to-do count.
- [ ] `rules_summary()` for the fixture returns `"Thanksgiving. Rain until 3; Thanksgiving dinner at 4."`. On a day with nothing to say, it returns `"A quiet Thursday."`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_textfit.py addon/tests/test_summary_rules.py` → pass.

**Interfaces:**

```python
class TextFit:
    def __init__(self, font_path: Path = DEFAULT_FONT, px: float = 18, width: float = 488)
    def width(self, text: str) -> float              # sum of hmtx advances * px / unitsPerEm
    def lines(self, text: str) -> list[str]          # greedy wrap at spaces
    def check(self, text: str, max_lines: int = 2, max_chars: int = 100) -> str | None
def facts(contract: dict, hourly: list[dict], tz: ZoneInfo, now: datetime) -> dict
def digest(facts: dict) -> str                       # sha1 hex of the material parts
def rules_summary(facts: dict, fit: TextFit) -> str
INSTRUCTIONS: str
```

**Rules for `rules_summary`:**
1. **Parts:**
   - (a) the first all-day title;
   - (b) the weather, from the rest-of-day conditions. Wet conditions are rainy, pouring, lightning-rainy, snowy, snowy-rainy and hail, worded "Rain", "Rain", "Storms", "Snow", "Sleet" and "Hail".
     - Wet now and dry from hour h: "{Word} until {h}".
     - Dry now and wet from hour h: "{Word} from {h}".
     - Wet all day: "{Word} all day".
     - Otherwise there's no weather part.
   - (c) the next event that hasn't started: "{title} at {h}".

   Hours are 12-hour: "3", or "3:30" when there are minutes.
2. **Joining:** "(a). " followed by the remaining parts joined with "; ", ending in ".". Capitalise the first letter.
3. **Fitting:** while it doesn't fit, drop (c), then (b).
4. **Nothing to say:** "A quiet {weekday}."

**`INSTRUCTIONS`, exact copy:**

```
Write the one- or two-sentence summary shown under the clock on a home dashboard. Mention only what is unusual or worth planning around today, from the facts below. Calm, plain tone. At most 100 characters. Use 12-hour times in words where natural ("at four"). No emoji, no greeting, no quotation marks, no list. Reply with the summary only.
```

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_sample_wraps_to_two_lines`;
  - `test_check_ok`;
  - `test_check_too_long`;
  - `test_check_too_many_lines`: `TextFit(width=200).check(SAMPLE)` starts with "wraps to";
  - `test_facts_shape`;
  - `test_digest_ignores_temperature_and_todo_count`;
  - `test_digest_changes_with_event`;
  - `test_rules_thanksgiving`;
  - `test_rules_drops_parts_to_fit`;
  - `test_rules_quiet_day`.
- [ ] **Step 2:** Implement, and copy the font files.
- [ ] **Step 3:** Run the tests, then commit "Add-on: summary facts, width check and rules".

```json:metadata
{"files": ["addon/inkdash_bridge/textfit.py", "addon/inkdash_bridge/summary.py", "addon/inkdash_bridge/fonts/ShipporiMinchoB1-Medium.ttf", "addon/inkdash_bridge/fonts/OFL-ShipporiMinchoB1.txt", "tools/prepare_fonts.py", "addon/pyproject.toml", "addon/tests/test_textfit.py", "addon/tests/test_summary_rules.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_textfit.py addon/tests/test_summary_rules.py", "acceptanceCriteria": ["sample wraps into the two pinned lines", "check reasons", "facts shape", "digest material parts only", "rules sentence for the fixture and the quiet day"], "modelTier": "standard"}
```

### Task 23: Summary runner

**Goal:** Write the summary through the AI Task chain, on schedule and when something material changes. Check it, fall back to the rules, and keep 30 days of logs.

**Files:**
- Modify: `addon/inkdash_bridge/summary.py` (`SummaryRunner`), `bridge.py` (the hook), `__main__.py` (`--data-dir`, which defaults to `addon/dev/data` on a laptop and `/data` in the add-on)
- Test: `addon/tests/test_summary_runner.py`

**Acceptance Criteria:**
- [ ] **`due(now, digest)`** is true in these cases:
  - for the day's first run, at or after the first `at` time, or straight away if the add-on starts later than that;
  - at each later `at` time;
  - when the digest changes, provided at least 30 minutes have passed since the last run and fewer than 10 runs have happened today.
- [ ] **`write(facts)`** tries each entity in `models` in turn, calling `ai_task.generate_data` with:
  - `task_name: "inkdash summary"`;
  - `instructions: INSTRUCTIONS + "\n\nFacts:\n" + json.dumps(facts, ensure_ascii=False)`;
  - `entity_id`, `return_response`, and a timeout of `timeout_s`.

  Handling each answer:
  - The text is `response["data"]`, with whitespace and any surrounding quotes stripped and newlines turned into spaces.
  - If `check()` fails, it retries the same model once, appending `"\n\nYour previous answer was rejected: {reason}. Try again."`. Then it moves to the next model.
  - After the last model, it uses `rules_summary` when `fallback` is `rules`, or `""` when it's `none`.

  It returns `(text, source)`, where `source` is the entity ID, `"rules"` or `"none"`.
- [ ] **The log:** one JSON line per write, `{at, source, facts, attempts: [{model, output, reason}], text}`, appended to `summary-log.jsonl` in the data directory. Lines older than 30 days are removed on each write.
- [ ] **The bridge:**
  - after each rebuild, it computes the facts and digest. When the summary is due, it writes it in a background task and then calls `set_summary(text)`;
  - at local midnight, it calls `set_summary("")`.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_summary_runner.py` → pass. Then all the add-on tests → pass.

**Interfaces:**

```python
class SummaryRunner:
    def __init__(self, ha: HAClient, opts: SummaryOpt, fit: TextFit, log_path: Path, *,
                 clock: Callable[[], datetime] = lambda: datetime.now(UTC))
    def due(self, now: datetime, digest: str) -> bool
    async def write(self, facts: dict) -> tuple[str, str]
```

**Steps:**

- [ ] **Step 1: Write the failing tests,** with FakeHA responses for `("ai_task", "generate_data")`:
  - `test_first_model_used`;
  - `test_falls_through_on_timeout`: the first model never answers, with `timeout_s` 0.1;
  - `test_retry_with_reason`: a 150-character answer, then a good one, logs 2 attempts;
  - `test_rules_when_all_fail`;
  - `test_none_fallback_blank`;
  - `test_due_schedule`: 05:30, then a digest change after 30 minutes, and the cap of 10;
  - `test_summary_blank_after_midnight_until_written`;
  - `test_log_pruned_after_30_days`.
- [ ] **Step 2:** Implement, then run all the add-on tests.
- [ ] **Step 3:** Commit "Add-on: summary through the AI Task chain".

```json:metadata
{"files": ["addon/inkdash_bridge/summary.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_summary_runner.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests", "acceptanceCriteria": ["due at scheduled times and on digest change, 30 min apart, at most 10 a day", "AI Task chain with one retry per model, then rules or blank", "30-day JSONL log", "blank after midnight until written"], "modelTier": "standard"}
```

> **User checkpoint F:** a week of summaries, and the order of the models chosen.

## Milestone 6: deploy (Phase 6)

### Task 24: Device config file and start at boot

**Goal:** The screen finds its URL and token in a config file, and can start at boot.

**Files:**
- Modify: `device/inkdash.sh`, `scripts/deploy.sh`, `README.md` (sections: the add-on, the device config, boot)
- Create: `device/inkdash.conf.example`, `device/inkdash.service`

**Acceptance Criteria:**
- [ ] **`inkdash.sh`** sources `${INKDASH_CONF:-/home/root/.config/inkdash/inkdash.conf}` if it exists.
  - It exports `INKDASH_TOKEN`.
  - It passes `--data "$INKDASH_DATA"` when that's set, then `$INKDASH_ARGS`, then `"$@"`.
  - With `INKDASH_DRY_RUN=1`, it prints the command instead of stopping xochitl and running.
- [ ] **`inkdash.conf.example`** contains:

  ```sh
  INKDASH_DATA=ws://<ha-vm>:8765/live
  INKDASH_TOKEN=<dashboard_token>
  INKDASH_ARGS=
  ```
- [ ] **`inkdash.service`:**
  - `[Unit]`: `Description=inkdash dashboard`, `Conflicts=xochitl.service`, `After=network-online.target`;
  - `[Service]`: `ExecStart=/home/root/inkdash/inkdash.sh`, `Restart=on-failure`, `RestartSec=5`;
  - `[Install]`: `WantedBy=multi-user.target`.
- [ ] **`deploy.sh`** copies the example config and the unit file. It enables the unit only with `--enable-boot`, which on the rM2 replaces the reMarkable UI at boot.

**Verify:** `sh -n device/inkdash.sh && printf 'INKDASH_DATA=ws://h:8765/live\nINKDASH_TOKEN=t\n' > out/test.conf && INKDASH_CONF=out/test.conf INKDASH_DRY_RUN=1 sh device/inkdash.sh` → prints `./inkdash -platform epaper --data ws://h:8765/live`.

**Steps:**

- [ ] **Step 1:** Edit the scripts, and write the example config and the unit file.
- [ ] **Step 2:** Run Verify. Then document the add-on install, the device config, and enabling boot in the README.
- [ ] **Step 3:** Commit "Device: config file and optional start at boot".

```json:metadata
{"files": ["device/inkdash.sh", "device/inkdash.conf.example", "device/inkdash.service", "scripts/deploy.sh", "README.md"], "verifyCommand": "sh -n device/inkdash.sh && INKDASH_CONF=out/test.conf INKDASH_DRY_RUN=1 sh device/inkdash.sh", "acceptanceCriteria": ["inkdash.sh reads the conf and passes --data and the token", "dry run prints the command", "unit file per the spec; enabled only with --enable-boot"], "modelTier": "mechanical"}
```

## Later

### Task 25: Plant rows

**Goal:** Thirsty plants show as one Home row.

**Files:**
- Modify: `addon/inkdash_bridge/options.py` (`PlantOpt`, `Options.plants`), `addon/inkdash_bridge/sources/home.py`, `addon/config.yaml` (options and schema), `addon/dev/options.example.json`
- Modify: `tools/make_icons.py`: add `plant`
- Create: `assets/icons/plant*.svg`
- Test: `addon/tests/test_home.py`

**Acceptance Criteria:**
- [ ] A plant is thirsty when its moisture is below `below`. Once thirsty, it stays thirsty until its moisture reaches `below` + 5. The thirsty set lives in `HomeMemo`. An unavailable sensor doesn't count.
- [ ] The row goes after printer and power, before the grey line. It reads "Fern needs water", "Fern and Basil need water", or "3 plants need water" for 3 or more. Its icon is `plant`, strong.

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_home.py` → pass.

**Interfaces:** `PlantOpt(name: str, moisture: str, below: float = 20)`. `HomeMemo` gains `thirsty: set[str]`.

**Steps:**

- [ ] **Step 1: Write the failing tests:**
  - `test_one_plant`;
  - `test_two_plants`;
  - `test_three_plants`;
  - `test_plant_hysteresis`;
  - `test_plant_unavailable_ignored`.
- [ ] **Step 2:** Implement, and regenerate the icons.
- [ ] **Step 3:** Run the tests, then commit "Home card: thirsty plants".

```json:metadata
{"files": ["addon/inkdash_bridge/options.py", "addon/inkdash_bridge/sources/home.py", "addon/config.yaml", "addon/dev/options.example.json", "tools/make_icons.py", "assets/icons/plant.svg", "assets/icons/plant-white.svg", "assets/icons/plant-grey.svg", "addon/tests/test_home.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_home.py", "acceptanceCriteria": ["thirsty below threshold, cleared 5 points above", "one row with the 1/2/3+ wording", "unavailable sensors ignored"], "modelTier": "mechanical"}
```

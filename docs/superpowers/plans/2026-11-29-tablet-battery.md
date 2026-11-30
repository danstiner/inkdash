# Tablet Battery Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The tablet warns about its own battery: a Home card row under 20%, a frozen full-screen "Battery empty" picture at 5%. It reports its level hourly to the add-on, which publishes three Home Assistant sensors.

**Architecture:**
- **App, reading:** a C++ `Battery` object reads sysfs on the clock's minute tick.
- **App, rules:** pure functions in `Power.js` decide the warning step and the low screen. `Main.qml` swaps the dashboard for `LowBattery.qml`, and `Dashboard.qml` adds the row.
- **App, reports:** `DataSource.report()` sends a `device` message on connect and hourly.
- **Add-on:**
  - the live socket handler accepts `device` messages, tracks open sockets and closes dead ones;
  - `tablet.py` (`TabletSensors`) publishes the states over Home Assistant's REST API, and again after each Home Assistant reconnect.

**Tech Stack:** Qt 6 / QML / C++ (app), Python 3 / aiohttp (add-on), pytest, Qt Test / Qt Quick Test.

**Spec:** `docs/superpowers/specs/2026-11-29-tablet-battery-design.md`

## Global Constraints

- **No new tablet wakeups or radio traffic beyond the hourly report.**
  - The battery is read inside the existing 1 s timer in `Main.qml`, only when the minute changes. There is no new timer, except the hourly report timer.
  - Dead-peer detection sends its ping in the same heartbeat turn as the existing app-level heartbeat (every `heartbeat_s`, 60 s). There is no separate schedule.
- **Reports:**
  - The message is exactly `{"type": "device", "battery": {"level": <int 0-100>, "charging": <bool>}}`.
  - It is sent once when `canSend` becomes true, then every 3,600,000 ms on a fixed timer.
  - Nothing else sends one.
- **Warning row:**
  - The steps are `level < 20` → 20, `< 15` → 15, `< 10` → 10.
  - The text is `"Tablet battery under N%"`. If that doesn't fit the Home card row, use `"Battery under N%"` (Task 2 measures it).
  - The row is bold, first in `extraRows` on both Home cards, with icon `battery-low`.
  - It is hidden while charging, when the battery is unknown, and at `level <= 5`.
- **Low screen:**
  - It enters at `level <= 5` while not charging. It leaves when charging, or at `level > 10`.
  - While it shows:
    - the Dashboard `Loader` is inactive;
    - the overlay state is `""`;
    - policy full refreshes are skipped;
    - taps do nothing.
  - Entering does one full refresh (`cleanScreen()`). Leaving does `policy.refreshSoon()`.
  - The copy is "Battery empty", then "Plug in the tablet to bring the dashboard back.", then "Since <Fmt.clock time> <Mon…Sun>". The time is the house time at entry, and stays fixed.
- **Sensors (exact IDs and attributes):**
  - `sensor.inkdash_tablet_battery`: state `"<level>"`, attributes `{"unit_of_measurement": "%", "device_class": "battery", "state_class": "measurement", "friendly_name": "inkdash tablet battery"}`.
  - `binary_sensor.inkdash_tablet_charging`: state `"on"`/`"off"`, attributes `{"device_class": "battery_charging", "friendly_name": "inkdash tablet charging"}`.
  - `binary_sensor.inkdash_tablet_connected`: state `"on"`/`"off"`, attributes `{"device_class": "connectivity", "friendly_name": "inkdash tablet connected"}`.
- **How the sensors are published:**
  - With `POST <http base>/api/states/<entity_id>`, body `{"state": …, "attributes": …}`, header `Authorization: Bearer <token>`.
  - The http base is `SUPERVISOR_HTTP_URL` when `ha_url == SUPERVISOR_URL`, else `ha_url`, the same as `CoverStore`.
  - Never log the token.
- **Connected:**
  - It is `on` while at least one `/live` WebSocket is open. `/dashboard.json` doesn't count.
  - A socket with no frame from the tablet (text or pong) for `3 * heartbeat_s` is closed by the add-on.
- **Process:** commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Don't push.

**User decisions (already made):**
- "A, I like having sensors for this": the add-on publishes sensors, and the phone notification is the user's own automation.
- "at 20%… a warning of some kind, and maybe at like 5% stop updating after rendering a full screen warning".
- "I don't like the report being variable age, why not just report once an hour."
- No start-at-boot: "This is just a prototype, I do not want 2".
- Power reduction is the next piece of work, not this one.

**Ruling (plan author):** the row shows from `level < 20`, not `<= 20`, so that "under 20%" is literally true. The cost if wrong: the row appears one percent later.

## Review Focus

1. **The battery directory is missing or unreadable (the desktop, tests):**
   - `known` is false;
   - no row, no low screen, no report;
   - no warnings spammed every minute.
   - Pinned in Task 1 (`missingDirectory`) and Task 3 (`noReportWhenUnknown`).
2. **The tablet restarts already at 3% unplugged:** the low screen shows from the first read, not only after a downward crossing. Pinned in Task 2 (`test_low_from_start`).
3. **Unplugged at 7% after charging from 4%:** the dashboard stays. Only `<= 5` enters. Pinned in Task 2 (`test_low_hysteresis`).
4. **A malformed `device` message** (level `"87"`, `true`, `101`, `-1`, a missing `charging`, `battery` not an object):
   - it is ignored, with one log line;
   - the socket stays open;
   - nothing is published.
   - Pinned in Task 4 and Task 5.
5. **Two sockets open, one closes:** connected stays `on`. It goes `off` when the last one closes. Pinned in Task 5.

---

### Task 1: Battery reader (app)

**Goal:** A `Battery` QML object that reads the reMarkable's sysfs battery on demand, wired into `Main.qml`'s minute tick.

**Files:**
- Create: `app/src/battery.h`, `app/src/battery.cpp`, `app/tests/tst_battery.cpp`
- Modify: `app/CMakeLists.txt` (SOURCES, plus a `tst_battery` test like `tst_inputactivity`), `app/src/main.cpp` (create it and pass it as the initial property `battery`), `app/qml/Main.qml` (`required property Battery battery`, `battery.read()` at start and when the minute changes)

**Acceptance Criteria:**
- [ ] `Battery(const QString &powerSupplyDir = "/sys/class/power_supply", QObject *parent = nullptr)` reads `<dir>/max77818_battery/capacity`, `<dir>/max77818_battery/status` and `<dir>/max77818-charger/online`.
- [ ] Its properties are `bool known`, `int level` and `bool charging`, all with NOTIFY `changed()`. `changed()` is emitted only when a value differs.
- [ ] `known` is true only when `capacity` parses to an integer from 0 to 100.
- [ ] `charging` is true when status is `Charging` or `Full`, or when the charger's `online` is `1`.
- [ ] `main.cpp` takes the directory from `$INKDASH_POWER_SUPPLY` when it's set (for desktop testing), else the default.
- [ ] `Main.qml` calls `battery.read()` in `Component.onCompleted`, and in the existing 1 s timer only on the branch where the minute changed.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → 6 suites pass.

**Steps:**

- [ ] **Step 1: Write the failing tests** in `tst_battery.cpp`, using `QTemporaryDir` with the two subdirectories:
  - `discharging`: capacity `"87\n"`, status `Discharging`, online `0` → known, 87, not charging.
  - `charging`: status `Charging` → charging.
  - `full`: status `Full` → charging.
  - `chargerOnlineNotCharging`: status `Not charging`, online `1` → charging.
  - `missingDirectory`: no files → known false, level 0, and no `qWarning`.
  - `garbage`: capacity `"abc"` or `"150"` → known false.
  - `changedOnlyOnChange`: two identical reads → `QSignalSpy(changed)` count 1.
- [ ] **Step 2: Run them and see them fail** (`tst_battery` doesn't build).
- [ ] **Step 3: Implement `Battery`**: `QML_ELEMENT`, `QML_UNCREATABLE`, and `Q_INVOKABLE void read()`. Read each file with `QFile`, then trim.
- [ ] **Step 4: Wire `main.cpp` and `Main.qml`.** Run the tests and the screenshot baseline check (`QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → identical).
- [ ] **Step 5: Commit** ("App: read the tablet's battery from sysfs on the minute tick").

```json:metadata
{"files": ["app/src/battery.h", "app/src/battery.cpp", "app/tests/tst_battery.cpp", "app/CMakeLists.txt", "app/src/main.cpp", "app/qml/Main.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["Battery reads capacity/status/online from the given dir", "known only for 0-100", "charging = Charging|Full|online", "changed() only on change", "INKDASH_POWER_SUPPLY override", "read at start and on minute change only"], "modelTier": "standard"}
```

### Task 2: Warning row and low-battery screen (app)

**Goal:** The Home card's battery row and the frozen full-screen warning, driven by pure rules.

**Files:**
- Create: `app/qml/Power.js`, `app/qml/LowBattery.qml`, `app/tests/tst_power.qml`, `assets/icons/battery-low.svg` (Lucide, the same licence and stroke style as the others; add `-grey`/`-white` only if used)
- Modify: `app/CMakeLists.txt` (QML_FILES, the icon resource), `app/qml/Main.qml`, `app/qml/Dashboard.qml`, `DESIGN.md` (the row and the screen)

**Interfaces:**
- `Power.warningStep(known, level, charging)` returns `0 | 20 | 15 | 10`.
- `Power.warningText(step)` returns `""` or the row text (see Global Constraints).
- `Power.lowScreen(wasLow, known, level, charging)` returns `bool`.
- `Dashboard.batteryWarning`: a `string`. When it's non-empty, `{icon: "battery-low", text, strong: true}` goes first in `extraRows`, on both the `CardSlot` repeater's status card and `cookingHome`.
- `LowBattery.qml`: `property date since`. It fills the 800 × 600 canvas.

**Acceptance Criteria:**
- [ ] `warningStep`:
  - (true, 20, false) → 0; (true, 19, false) → 20; (true, 14, false) → 15; (true, 9, false) → 10;
  - (true, 6, false) → 10; (true, 5, false) → 0; (true, 12, true) → 0; (false, 12, false) → 0.
- [ ] `lowScreen`:
  - (false, true, 5, false) → true; (false, true, 6, false) → false;
  - (true, true, 9, false) → true; (true, true, 11, false) → false;
  - (true, true, 3, true) → false; (true, false, 3, false) → false.
- [ ] `test_low_from_start`: a first read at 3% unplugged gives `lowScreen(false, …)` true.
- [ ] `test_low_hysteresis`: once out of the low screen (charging at 4%), unplugging at 7% stays out.
- [ ] Dashboard: with `batteryWarning` set, the Home card's first row has that text, and it's bold. It's absent when empty. The text fits the row: its `implicitWidth` is no wider than the row's text width. If the long form doesn't fit, use the short form and update DESIGN.md.
- [ ] Main:
  - while `lowBattery` is true, the Dashboard Loader is inactive, the overlay state is `""`, `LowBattery` is visible, and `policy` full refreshes are ignored;
  - entering calls `cleanScreen()` once, and leaving calls `policy.refreshSoon()`;
  - `since` is set at entry and doesn't change while the screen shows.
- [ ] Screenshot: `INKDASH_POWER_SUPPLY=<fake dir at 4%, Discharging>` with `--freeze-clock --screenshot` shows the low screen, and the default run still matches the baseline.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` passes, and the baseline diff → identical.

**Steps:**

- [ ] **Step 1: Write the failing `tst_power.qml`** with the cases above, plus Dashboard row cases in `tst_cards.qml`, next to the existing "Offline since" test (line ~156).
- [ ] **Step 2: Run them and see them fail.**
- [ ] **Step 3: Implement `Power.js` and `LowBattery.qml`**, in serif/sans from the existing type scale, centred, with a 48-64 px battery icon. Then the `Dashboard.qml` row and the `Main.qml` state: `property bool lowBattery`, updated in a `Connections { target: win.battery; function onChanged() … }`, plus `property date lowSince`.
- [ ] **Step 4: Run the tests, the baseline, and the low-screen screenshot.** Look at the PNG.
- [ ] **Step 5: Commit** ("App: battery warning row under 20% and a frozen low-battery screen at 5%").

```json:metadata
{"files": ["app/qml/Power.js", "app/qml/LowBattery.qml", "app/tests/tst_power.qml", "app/tests/tst_cards.qml", "assets/icons/battery-low.svg", "app/CMakeLists.txt", "app/qml/Main.qml", "app/qml/Dashboard.qml", "DESIGN.md"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["warningStep/lowScreen tables pass", "row first and bold on both Home cards, fits", "low screen replaces dashboard, no redraws, taps inert", "entry cleanScreen once, exit refreshSoon", "baseline identical"], "modelTier": "standard"}
```

### Task 3: Hourly report (app)

**Goal:** The tablet sends its battery to the add-on when it connects and then every hour.

**Files:**
- Modify: `app/src/datasource.h`, `app/src/datasource.cpp`, `app/tests/tst_datasource.cpp`, `app/qml/Main.qml`

**Interfaces:** `Q_INVOKABLE bool DataSource::report(const QVariantMap &message)` sends `message` as compact JSON, unchanged (no `id`, no added `type`). It returns false and sends nothing when `!canSend()`.

**Acceptance Criteria:**
- [ ] `tst_datasource`:
  - `report` sends the exact JSON over the test socket server;
  - it returns false while not connected;
  - it doesn't touch `m_outstanding` or produce `actionResult`.
- [ ] `Main.qml`:
  - on `canSend` going false → true, it sends `{"type": "device", "battery": {"level": battery.level, "charging": battery.charging}}`;
  - a `Timer { interval: 3600000; repeat: true; running: win.dataSource.canSend }` sends the same thing;
  - nothing is sent when `!battery.known` (`noReportWhenUnknown`, as a `tst_qml` case, or a small `Main`-less helper `Power.reportMessage(battery)` returning `null` when unknown, with tests).
- [ ] The `onlineChanged` notify fires on every message, so the connect report goes out only on the transition. Track the previous `canSend`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all pass.

**Steps:**

- [ ] **Step 1: Write the failing tests** (`report` in `tst_datasource`, `reportMessage` in `tst_power.qml`).
- [ ] **Step 2: Run them and see them fail.**
- [ ] **Step 3: Implement `DataSource::report`, `Power.reportMessage`, and the `Main.qml` transition handler and timer.**
- [ ] **Step 4: Run the tests.**
- [ ] **Step 5: Commit** ("App: report the battery to the add-on on connect and hourly").

```json:metadata
{"files": ["app/src/datasource.h", "app/src/datasource.cpp", "app/tests/tst_datasource.cpp", "app/qml/Main.qml", "app/qml/Power.js", "app/tests/tst_power.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["report sends JSON unchanged, false when not connected", "sent on canSend false->true and hourly", "nothing when battery unknown"], "modelTier": "standard"}
```

### Task 4: TabletSensors (add-on)

**Goal:** One object that holds the tablet's last report and socket count, and publishes the three states to Home Assistant.

**Files:**
- Create: `addon/inkdash_bridge/tablet.py`, `addon/tests/test_tablet.py`

**Interfaces:**
```python
Post = Callable[[str, dict], Awaitable[None]]  # (entity_id, {"state", "attributes"}); raises on failure

class TabletSensors:
    def __init__(self, post: Post) -> None: ...
    @classmethod
    def over_http(cls, base_url: str, token: str) -> "TabletSensors": ...  # aiohttp POST to {base}/api/states/{id}, 10 s timeout, raise on non-2xx
    def report(self, msg: dict) -> bool: ...   # validates msg["battery"]; stores; schedules publish of battery+charging; False (and one log line) when invalid
    def socket_opened(self) -> None: ...       # count += 1; publish connected "on" when it goes 0 -> 1
    def socket_closed(self) -> None: ...       # count -= 1; publish connected "off" when it reaches 0
    def republish(self) -> None: ...           # schedule all known states (connected always; battery/charging once reported)
    async def drain(self) -> None: ...         # await scheduled publishes (tests, shutdown)
    async def aclose(self) -> None: ...        # drain, then close the http session
```

**Acceptance Criteria:**
- [ ] Valid: `level` is an `int` and not a `bool`, from 0 to 100. `charging` is a `bool`.
  - These are rejected: `"87"`, `87.0`, `True`, `101`, `-1`, a missing key, and `battery` not being a dict.
- [ ] The posted bodies match the Global Constraints exactly, for the three entity IDs.
- [ ] A failing `post` is logged at most once per run of failures, with the exception type and no token. It never raises out of `report`, `socket_opened`, `socket_closed` or `republish`. The next publish tries again.
- [ ] Publishes are fire-and-forget tasks kept in a set, so they aren't garbage-collected. `drain()` awaits them.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass.

**Steps:**

- [ ] **Step 1: Write the failing `test_tablet.py`**, with a recording fake `post`:
  - `test_report_publishes_battery_and_charging`;
  - `test_invalid_reports_ignored` (parametrised over the rejects);
  - `test_connected_counts_sockets` (open, open, close → only `on`; close → `off`);
  - `test_republish_before_any_report_sends_connected_only`;
  - `test_republish_after_report_sends_all_three`;
  - `test_post_failure_logged_once_and_retried`;
  - `test_over_http_posts_with_bearer`: an aiohttp test server records the path, the JSON and the Authorization header. Don't print the token.
- [ ] **Step 2: Run them and see them fail.**
- [ ] **Step 3: Implement `tablet.py`.**
- [ ] **Step 4: Run the full add-on suite.**
- [ ] **Step 5: Commit** ("Add-on: publish the tablet's battery, charging and connection to Home Assistant").

```json:metadata
{"files": ["addon/inkdash_bridge/tablet.py", "addon/tests/test_tablet.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["validation rejects listed inputs", "exact entity ids/bodies", "connected counts sockets", "republish semantics", "failures logged once, never raised, retried", "Bearer over HTTP"], "modelTier": "standard"}
```

### Task 5: Live socket and wiring (add-on)

**Goal:** `/live` accepts `device` messages, tracks connection, and closes dead peers. The add-on republishes after Home Assistant reconnects.

**Files:**
- Modify: `addon/inkdash_bridge/server.py` (`make_app(..., tablet: TabletSensors | None = None)`), `addon/inkdash_bridge/ha.py` (`HAClient.add_connected_listener(cb: Callable[[], None])`, called after each successful subscribe, next to `on_connected()`), `addon/inkdash_bridge/__main__.py` (build `TabletSensors.over_http(...)` in `_serve_live`, register `tablet.republish` with the HA client, pass it through `_serve` to `make_app`, and `aclose` it at shutdown after `runner.cleanup()`), `addon/tests/test_live.py`, `addon/tests/test_ha.py`

**Acceptance Criteria:**
- [ ] A `{"type": "device", …}` frame goes to `tablet.report(msg)`. There's no reply, and `action` handling is unchanged. With `tablet=None` it's logged and ignored.
- [ ] `socket_opened()` is called after `prepare`, and `socket_closed()` in the `finally`, exactly once per socket.
- [ ] Dead peers:
  - the WebSocket is created with `autoping=False`;
  - PING frames are answered with `pong`, and PONG frames update `last_heard` without the "ignoring" log;
  - every text frame updates `last_heard` too;
  - the heartbeat coroutine puts the heartbeat, then `await ws.ping()`, then closes the socket if `clock() - last_heard > 3 * heartbeat_s`. It uses the injected `clock`.
- [ ] `HAClient` listeners run after each (re)connect, and an exception in one is logged, not raised.
- [ ] `once` and fixture serving still work without a tablet.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass.

**Steps:**

- [ ] **Step 1: Write the failing tests** in `test_live.py`, using a recording fake tablet:
  - `test_live_device_message_reported`;
  - `test_live_device_invalid_keeps_socket`;
  - `test_live_connected_open_close` (two clients);
  - `test_live_closes_silent_peer`: the client uses `autoping=False` and never answers, with a small `heartbeat_s` and a fake clock;
  - `test_live_pong_keeps_peer`.

  In `test_ha.py`: `test_connected_listener_runs_on_reconnect` (`FakeHA.drop()`).
- [ ] **Step 2: Run them and see them fail.**
- [ ] **Step 3: Implement the changes.**
- [ ] **Step 4: Run the full suite.**
- [ ] **Step 5: Commit** ("Add-on: device reports and connection tracking on /live; republish on reconnect").

```json:metadata
{"files": ["addon/inkdash_bridge/server.py", "addon/inkdash_bridge/ha.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_live.py", "addon/tests/test_ha.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["device frames reach tablet.report", "open/close counted once", "silent peer closed after 3 heartbeats; pong keeps it", "listeners on reconnect", "no tablet still works"], "modelTier": "standard"}
```

### Task 6: Docs and on-device check

**Goal:** Users can find the sensors and an example automation, and the feature works on the real tablet and add-on.

**Files:**
- Modify: `addon/DOCS.md` (a "Tablet battery" section: the three sensors, when they update, and an example automation in YAML that notifies `notify.mobile_app_<phone>` when the battery sensor is below 20 and charging is `off`, and when connected has been `off` for 15 minutes), `addon/config.yaml` (bump the version to `0.3.0`), `TODO.md` (close the battery item, pointing at the spec), `README.md` (only where it lists what the tablet shows, if it does)

**Acceptance Criteria:**
- [ ] DOCS.md's YAML parses: check it with `python -c "import yaml…"` on the extracted block.
- [ ] The full app and add-on suites pass, and the baseline is identical.
- [ ] Deployed:
  - the add-on (`scripts/addon-bundle.sh root@192.168.86.31` plus `ha apps rebuild local_inkdash`);
  - the tablet (the mask, deploy, unmask sequence from the README or the conversation);
  - the add-on log shows no errors after the tablet connects.
- [ ] The user confirms the three entities appear in Home Assistant with the tablet's level. The controller asks; it doesn't read Home Assistant with a token.

**Verify:**
- `addon/.venv/bin/pytest -q addon/tests -W error && cmake --build build-desktop && ctest --test-dir build-desktop` → all pass.
- `ha apps logs local_inkdash -n 50` (tokens redacted) → no tracebacks.

**Steps:**

- [ ] **Step 1: Write the docs, then validate the YAML.**
- [ ] **Step 2: Run the full suites and the baseline.**
- [ ] **Step 3: Commit** ("Docs: tablet battery sensors and an example automation").
- [ ] **Step 4: Deploy both, and check the logs.**
- [ ] **Step 5: Ask the user to confirm the entities in Home Assistant.**

```json:metadata
{"files": ["addon/DOCS.md", "addon/config.yaml", "TODO.md", "README.md"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error && cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["DOCS sensors + valid automation YAML", "suites pass, baseline identical", "deployed, add-on log clean", "user confirms entities"], "modelTier": "standard"}
```

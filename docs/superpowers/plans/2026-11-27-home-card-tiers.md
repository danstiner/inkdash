# Home Card Tiers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Home card shows Home Assistant notifications and warnings in bold first, things in progress in regular weight after them, and nothing uninteresting.

**Architecture:** The add-on (`addon/inkdash_bridge`, Python) subscribes to Home Assistant's notifications on its existing WebSocket connection (`ha.py`). `sources/home.py` turns notifications and entity states into ordered rows with `strong` set per tier. The app already draws rows in order and bolds `strong` ones, after its own "Offline since …" and "Couldn't reach …" rows, so it doesn't change apart from sample data.

**Tech Stack:** Python 3 (aiohttp, pytest with `-W error`), Qt Quick app for the sample data and screenshot baseline.

**Spec:** `docs/superpowers/specs/2026-11-27-home-card-tiers-design.md`

## Global Constraints

- Contract shape unchanged: the status card is `{"type": "status", "label": "Home", "rows": [{"icon", "text", "strong"}]}`.
- Row order from the add-on: notifications (newest first), garage, plants, printer, power. Notifications, garage and plants are `strong: true`; printer and power are `strong: false`. The app puts its own offline/failure rows ahead of these (unchanged).
- Notification row: `icon: "alert"`, text = the title stripped, or (null/empty title) the first non-empty line of the message; in both, `[text](url)` becomes `text`, and `**`, `__` and `` ` `` are removed.
- Printing with no finish time shows no row. Garage, plants and power keep their rules and thresholds.
- Home Assistant: after `subscribe_entities`, send `{"type": "persistent_notification/subscribe"}`. Events: `{"type": "current"|"added"|"updated"|"removed", "notifications": {id: {notification_id, title, message, created_at}}}`. `current` replaces the set, `added`/`updated` upsert, `removed` deletes. If the subscription fails, log once and carry on without notifications; it must never break the entity subscription.
- Summary facts (`summary.py`): `house` and `_house_kinds` cover every Home row the add-on sends, bold or not.
- Never print or log the Home Assistant token or the dashboard token.
- Tests: `addon/.venv/bin/pytest -q addon/tests -W error` (all pass); app: `cmake --build build-desktop && ctest --test-dir build-desktop` (5/5).
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` (or your own model's attribution line). No git remote; never push.

**User decisions (already made):**
- "1. Show HA notifications in first bold, or other warnings. 2. Show in-progress things like printer status, print completion time, current power use, etc in non-bold. 3. Do not show uninteresting things"
- Notifications: "Let it be cleared via HA" (no tap-to-dismiss).

## Review Focus

1. **A notification with no title and a Markdown message** ("**Login attempt failed**\nfrom 10.0.0.5", or a `[link](url)`): the row should read cleanly, not show raw Markdown. Test in Task 2.
2. **An older Home Assistant without `persistent_notification/subscribe`** (`unknown_command`): the entities keep flowing and the dashboard keeps working. Test in Task 1.
3. **A notification dismissed while the add-on was disconnected:** after reconnecting, the `current` event replaces the set, so the dismissed one is gone. Test in Task 1.
4. **Many notifications** (5): newest first, so the most recent warnings fill the card's rows. Test in Task 2.
5. **Printer printing with no finish time:** no row at all, where it used to be a bold "Printing". Test in Task 2.

---

### Task 1: Home Assistant notifications in the add-on's client

**Goal:** `HAClient` keeps `notifications` up to date from `persistent_notification/subscribe` and signals a change, and an older Home Assistant without that command doesn't break anything.

**Files:**
- Modify: `addon/inkdash_bridge/ha.py`
- Modify: `addon/tests/fakeha.py` (the fake learns the command)
- Test: `addon/tests/test_ha.py`

**Acceptance Criteria:**
- [ ] `HAClient.notifications: dict[str, dict]` (keyed by `notification_id`) holds Home Assistant's notifications
- [ ] `apply_notifications(store: dict[str, dict], event: dict) -> bool` in `ha.py` applies one event (current replaces, added/updated upsert, removed deletes) and returns whether anything changed
- [ ] After `subscribe_entities` succeeds, the client sends `persistent_notification/subscribe`; each change calls the change callback with `{NOTIFICATIONS}`, where `NOTIFICATIONS = "persistent_notification"` is exported from `ha.py`
- [ ] A failed subscription (`success: false`, e.g. `unknown_command`) is logged once per connection at WARNING and the connection carries on with entities only
- [ ] On reconnect, the `current` event replaces the set
- [ ] FakeHA: `notifications_supported` (default True), `add_notification(id, title, message, created_at)`, `dismiss_notification(id)`, both broadcasting to subscribed sockets

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_ha.py -W error` → all pass; then `addon/.venv/bin/pytest -q addon/tests -W error`

**Steps:**

- [ ] **Step 1: Write the failing tests** in `test_ha.py`, in the file's existing style (FakeHA as an async context manager; `HAClient.run` in a task; wait on events):

```python
def test_apply_notifications():
    store = {}
    n = lambda i, t: {"notification_id": i, "title": t, "message": "m", "created_at": "2026-11-27T10:00:00+00:00"}
    assert apply_notifications(store, {"type": "current", "notifications": {"a": n("a", "A"), "b": n("b", "B")}})
    assert set(store) == {"a", "b"}
    assert apply_notifications(store, {"type": "updated", "notifications": {"a": n("a", "A2")}})
    assert store["a"]["title"] == "A2"
    assert apply_notifications(store, {"type": "removed", "notifications": {"b": n("b", "B")}})
    assert set(store) == {"a"}
    assert not apply_notifications(store, {"type": "removed", "notifications": {"zz": n("zz", "Z")}})
    assert apply_notifications(store, {"type": "current", "notifications": {}})
    assert store == {}

async def test_notifications_arrive_and_leave(): ...
    # FakeHA with one notification before connect: after connected, client.notifications has it;
    # add_notification -> change callback receives {NOTIFICATIONS} and the store has 2;
    # dismiss_notification -> gone.

async def test_old_home_assistant_without_notifications():
    # FakeHA(notifications_supported=False): connected is set, states arrive,
    # client.notifications == {}, one WARNING logged (caplog), and a later set_state still reaches the callback.

async def test_reconnect_replaces_notifications():
    # connect with "a"; fake.drop(); dismiss "a" and add "b" while down; after reconnect, set(client.notifications) == {"b"}.
```

- [ ] **Step 2: Run them to see them fail** (`apply_notifications` doesn't exist).
- [ ] **Step 3: Implement.** In `_connection`, after the entity subscription succeeds, `await self._request({"type": "persistent_notification/subscribe"})` and keep its id as `self._notif_sub_id` (a failed reply logs and sets it to `None`). `_read` routes events whose id is `self._notif_sub_id` through `apply_notifications` and calls `self._on_change({NOTIFICATIONS})` when it returns True. Reset `_notif_sub_id` with `_sub_id` in the `finally`. In FakeHA, answer the command (or `unknown_command` when not supported), send the `current` event, and broadcast `added`/`removed` events from the new methods.
- [ ] **Step 4: Run the tests to see them pass**, then the full add-on suite.
- [ ] **Step 5: Commit** — `Add-on: subscribe to Home Assistant's notifications`

```json:metadata
{"files": ["addon/inkdash_bridge/ha.py", "addon/tests/fakeha.py", "addon/tests/test_ha.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["HAClient.notifications keyed by notification_id", "apply_notifications: current replaces, added/updated upsert, removed deletes, returns changed", "subscribe after subscribe_entities; change callback gets {NOTIFICATIONS}", "failed subscription logged once, entities keep flowing", "reconnect: current replaces the set", "FakeHA supports the command, add/dismiss, and old-HA mode"], "modelTier": "standard"}
```

---

### Task 2: Home rows in tiers

**Goal:** `home_card` puts notification rows first, then garage and plants (bold), then printer and power (regular), hides printing without a finish time, and the summary still sees every row.

**Files:**
- Modify: `addon/inkdash_bridge/sources/home.py`, `addon/inkdash_bridge/build.py` (`Inputs.notifications`), `addon/inkdash_bridge/bridge.py` (pass `self._ha.notifications`), `addon/inkdash_bridge/summary.py` (`house`, `_house_kinds`)
- Test: `addon/tests/test_home.py`, `addon/tests/test_summary_rules.py` or `test_summary_runner.py` (wherever facts are tested), `addon/tests/golden/thanksgiving.json` (regenerated)

**Acceptance Criteria:**
- [ ] `notification_text(n: dict) -> str` and `notification_rows(notifications: Iterable[dict]) -> list[dict]` in `home.py` follow the Global Constraints (newest first by `created_at`, icon `alert`, `strong: true`)
- [ ] `home_card(states, opts, now, tz, memo, notifications=())` orders rows: notifications, garage, plants, printer, power; printer and power rows have `strong: false`
- [ ] Printing with no finish time returns no row
- [ ] `Inputs` has `notifications: list[dict] = field(default_factory=list)`; `build_contract` passes it; the bridge passes `list(self._ha.notifications.values())`
- [ ] Summary facts `house` / `_house_kinds` include every status row, bold or not
- [ ] Golden contract regenerated (`UPDATE_GOLDEN=1`), and its diff only changes the Home rows' `strong`/order

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** in `test_home.py`:

```python
def test_notification_text():
    assert notification_text({"title": "  Garage left open ", "message": "x"}) == "Garage left open"
    assert notification_text({"title": None, "message": "\n**Login attempt failed**\nfrom 10.0.0.5"}) == "Login attempt failed"
    assert notification_text({"title": "", "message": "See [the logs](/config/logs) now"}) == "See the logs now"
    assert notification_text({"title": "`sensor.x` is __unavailable__", "message": ""}) == "sensor.x is unavailable"

def test_notifications_newest_first():
    ns = [{"notification_id": str(i), "title": f"N{i}", "message": "",
           "created_at": f"2026-11-27T1{i}:00:00+00:00"} for i in range(5)]
    rows = notification_rows(ns)
    assert [r["text"] for r in rows] == ["N4", "N3", "N2", "N1", "N0"]
    assert all(r["icon"] == "alert" and r["strong"] for r in rows)

def test_tiers_order_and_weight():
    # states with an open garage past its grace, a thirsty plant, a print with a finish time and power above
    # the threshold, plus one notification: texts in order
    # [notification, "Garage open since …", "… needs water", "Print done …", "Using … kW"]
    # and strong == [True, True, True, False, False]

def test_printing_without_end_time_shows_nothing():
    # replaces test_printer_printing_without_end_time: the row list is empty
```

Update `test_row_order` and any test asserting `strong: True` on printer or power rows. In the summary tests, add one asserting that a `strong: false` row's text appears in `facts(...)["house"]`.

- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement** in `home.py` (the order change, `strong` per tier, the printer change, and the two notification functions), wire `notifications` through `Inputs`, `build_contract` and the bridge, and drop the `if r.get("strong")` filters in `summary.py`. Regenerate the golden file with `UPDATE_GOLDEN=1 addon/.venv/bin/pytest -q addon/tests/test_build.py`, then read its diff.
- [ ] **Step 4: Run the full add-on suite.**
- [ ] **Step 5: Commit** — `Home card: notifications and warnings bold first, things in progress after`

```json:metadata
{"files": ["addon/inkdash_bridge/sources/home.py", "addon/inkdash_bridge/build.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/summary.py", "addon/tests/test_home.py", "addon/tests/golden/thanksgiving.json"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["notification_text and notification_rows per the rules, newest first, alert icon, strong", "home_card order notifications, garage, plants, printer, power; printer/power not strong", "printing without finish time: no row", "Inputs.notifications wired from the bridge through build_contract", "summary house facts include every row", "golden regenerated; only Home rows changed"], "modelTier": "standard"}
```

---

### Task 3: Sample data, docs, baseline

**Goal:** The sample dashboard shows the tiers, and DESIGN.md, addon/DOCS.md and the screenshot baseline match.

**Files:**
- Modify: `data/fake-data.json`, `DESIGN.md` (Home component), `addon/DOCS.md` (notifications; printer without finish time), `app/tests/baseline/dashboard.png`

**Acceptance Criteria:**
- [ ] `data/fake-data.json`'s status rows: a notification row first (`icon: "alert"`, `strong: true`, text "Front door lock battery low"), then "Print done 3:50" and "Using 1.8 kW" with `strong: false`
- [ ] DESIGN.md's Home section states the three tiers, their order, notifications cleared in Home Assistant, and printing without a finish time hidden
- [ ] addon/DOCS.md says Home Assistant notifications show on the Home card until they're cleared in Home Assistant
- [ ] The baseline is regenerated at 1872 × 1404 and a fresh render compares identical; the app suite passes

**Verify:** `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical`; `ctest --test-dir build-desktop` → 5/5

**Steps:**

- [ ] **Step 1: Update the sample data** and render at 1872 × 1404 (`--screenshot out/home.png`); view the Home card: the notification bold, the other two regular.
- [ ] **Step 2: Regenerate the baseline** (`./build-desktop/inkdash --freeze-clock --screenshot app/tests/baseline/dashboard.png`, offscreen env) and run the Verify diff.
- [ ] **Step 3: Update DESIGN.md and addon/DOCS.md** in their existing voice (short, plain, present tense).
- [ ] **Step 4: Run the app suite** and the add-on suite once more.
- [ ] **Step 5: Commit** — `Home card tiers: sample data, docs and baseline`

```json:metadata
{"files": ["data/fake-data.json", "DESIGN.md", "addon/DOCS.md", "app/tests/baseline/dashboard.png"], "verifyCommand": "QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png", "acceptanceCriteria": ["sample status rows: notification bold first, then print and power regular", "DESIGN.md Home section states the tiers", "addon/DOCS.md: notifications until cleared in HA", "baseline regenerated and identical to a fresh render; app suite 5/5"], "modelTier": "standard"}
```

# Home Card Ranking and Midnight Sweep Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rank the Home card's rows in three priorities by recency, sweep rows older than noon yesterday at midnight, and publish Home-only changes on 5-minute marks.

**Architecture:** All of it is in the add-on (`addon/inkdash_bridge`); the tablet app is unchanged (it already shows rows in the order sent and slices to three). `home_card()` gains a tier and a keep flag per row and a date-based cutoff. `Bridge._rebuild` holds a contract whose only visible difference is the Home card until the next 5-minute mark. A small JSON file in the add-on's data dir keeps the plant and litter crossing times across restarts.

**Tech Stack:** Python 3.12, asyncio, pytest (`cd addon && .venv/bin/python -m pytest -q`).

**Spec:** `docs/superpowers/specs/2026-12-01-home-ranking-design.md`

## Global Constraints

- **Tiers, in order:**
  - 0 = safety: garage open or unknown, vacuum stuck or in error, litter faults ("Litter box stuck/pinch/fault/off");
  - 1 = every other bold (`strong: True`) row;
  - 2 = everything else.
  - Within a tier, newest `since` first; ties keep today's listing order (notifications, garage, plants, printer, power, vacuum, litter box, EV).
- **Sweep cutoff:** `datetime.combine(local_today - 1 day, time(12, 0), tzinfo=tz)`, where `local_today = now.astimezone(tz).date()`.
  - A row with `since < cutoff` is dropped unless it is kept.
  - Kept rows: tier 0, the printer row, the EV row.
  - The cutoff is a function of the local date only, so between midnights it changes nothing.
- **Hold:** `Intervals.home_hold_s: float = 300`.
  - Marks are multiples of `home_hold_s` seconds since the Unix epoch, i.e. :00, :05 … for 300.
  - `home_hold_s = 0` disables the hold.
  - The test harness's `FAST` sets it to 0, so existing bridge tests keep publishing at once.
- **Garage text:** when the door's `last_changed`, in local time, falls before today's local date, the row reads `f"Garage open since {since:%a} {clock(since)}"` ("Garage open since Fri 3:10"). Otherwise it stays as today ("Garage open since 3:10").
  - Keep `clock()` (no am/pm), as the row does today.
  - This is a ruling: "Fri 3:10 pm" risks the 234.7 px width.
- **Persistence file:** `<data_dir>/home-memo.json`.
  - Best effort: an OSError is logged as a warning and the add-on runs on from memory, as `kitchen_timers.py:165-176` does.
- **Commits:** every commit message ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push.
- **Logging:** never log tokens.

**User decisions (already made):**
- "Yes I like dropping anything over 12 hours old at midnight with our redraw, and try to draw new things then when possible."
- "If we start a print or another change surfaces, we should draw it, maybe on a 5min interval check instead of one minute to limit redraws."
- "Yes add day if garage is open past midnight."
- "Safety rows first, then other bold important rows, then everything else, ordered by last updated timestamp within each of the three priorities."
- These were approved in the spec: the survivors list (safety, print, EV); the sweep includes HA notifications still uncleared in HA; Home Assistant restarts may bring rows back for a day.

## Review Focus

1. **A notification whose `created_at` is missing or unparseable** gets `since = now` (`home.py:312`). It must not be swept, and must not jump around on every rebuild.
   - Test in Task 1: `test_unparseable_notification_is_not_swept`.
2. **DST night.** The cutoff must be local noon yesterday on 2026-11-01 (the fall-back day).
   - Test in Task 1: `test_cutoff_on_dst_change`.
3. **A held Home change that goes back before the mark** (garage opened, then closed within 5 minutes). Nothing should be published at the mark.
   - Test in Task 4: `test_home_change_undone_before_the_mark_publishes_nothing`.
4. **A corrupt or missing `home-memo.json`.** The add-on must start with an empty memo and log once, not crash.
   - Test in Task 3: `test_corrupt_memo_file_starts_empty`.
5. **The first publish after startup** must never be held.
   - Test in Task 4: `test_first_publish_is_not_held`.

---

### Task 1: Three-tier ranking and the midnight sweep

**Goal:** `home_card()` orders rows by tier then newest `since`, and drops unkept rows older than the cutoff.

**Files:**
- Modify: `addon/inkdash_bridge/sources/home.py`
  - the row builders at 39-51, 196-219, 237-282 and 324-336;
  - `home_card` at 339-364.
- Test: `addon/tests/test_home.py`

**Acceptance Criteria:**
- [ ] Rows come out in the order tier 0, then 1, then 2, newest `since` first within each tier.
- [ ] Unkept rows with `since` before yesterday 12:00 local are absent. Tier 0, printer and EV rows are present whatever their age.
- [ ] Private keys (`since`, plus any tier or keep markers) never reach the output rows.
- [ ] The full add-on suite passes. Existing tests whose rows are older than the cutoff are updated to fresh times, keeping their intent.

**Verify:** `cd addon && .venv/bin/python -m pytest -q` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** in `addon/tests/test_home.py`, using the file's `NOW` (2026-11-26 15:20 Los Angeles), so the cutoff is 2026-11-25 12:00.
  - `test_safety_then_bold_then_grey_newest_first`:
    - garage open since `NOW - 2 h`;
    - a notification created `NOW - 10 min`;
    - a thirsty plant (memo `plant_since = NOW - 1 h`);
    - a print started `NOW - 5 min`;
    - power above threshold.

    Assert the texts' order is garage, notification, plant, then the grey rows newest first.
  - `test_vacuum_stuck_and_litter_fault_rank_with_the_garage`: a stuck vacuum from `NOW - 3 h` comes before a notification from `NOW - 1 min`.
  - `test_rows_from_before_noon_yesterday_are_swept`:
    - present: a notification created at 2026-11-25 12:00 (exactly the cutoff);
    - absent: one created at 11:59 the same day, and the pet weight, plant and "Empty litter box" rows dated 2026-11-25 11:00.
  - `test_safety_print_and_ev_survive_the_sweep`: the garage open since 2026-11-20, a print started 2026-11-24 and the EV row (`memo.ev_since` 2026-11-23) are all present.
  - `test_cutoff_on_dst_change`: with `now = 2026-11-02 08:00` local (the morning after the fall-back), a row from 2026-11-01 12:00 local is present and one from 11:59 is gone.
  - `test_unparseable_notification_is_not_swept`: a notification with `created_at: "garbage"` is present, ranked in tier 1.

- [ ] **Step 2: Run them to see them fail**

  Run: `cd addon && .venv/bin/python -m pytest -q tests/test_home.py -k "tier or swept or survive or cutoff or unparseable or safety"`
  Expected: FAIL (wrong order, swept rows still present).

- [ ] **Step 3: Implement.**
  - Mark safety rows at their builders with a private `"safety": True`:
    - `_garage`: both texts;
    - `_vacuum`: the stuck/error branch;
    - `_litter_box`: the `_LITTER_FAULTS` rows.
  - Mark the printer and EV rows with a private `"keep": True`.
  - In `home_card`:
    - compute the cutoff (Global Constraints);
    - filter out rows that are not safety, not keep, and have `since < cutoff`;
    - sort with a stable key `(tier, -since.timestamp())`;
    - strip every private key (`since`, `safety`, `keep`) before returning.
  - Update the `home_card` docstring to the new rule.
  - `notification_rows()` (318) is unaffected.

- [ ] **Step 4: Run the full suite**

  Run: `cd addon && .venv/bin/python -m pytest -q`
  Expected: all pass, after fixing any existing test whose fixture times now fall before the cutoff (move them to fresh times; don't weaken assertions). `tests/golden/thanksgiving.json` must stay byte-identical; if it doesn't, stop and report.

- [ ] **Step 5: Commit** with the message "Home card: three priorities by recency; sweep rows from before noon yesterday".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/home.py", "addon/tests/test_home.py"], "verifyCommand": "cd addon && .venv/bin/python -m pytest -q", "acceptanceCriteria": ["tier 0/1/2 order, newest since first within each", "unkept rows before yesterday 12:00 local swept; safety, printer, EV kept", "no private keys in output", "full suite passes, golden unchanged"], "modelTier": "standard"}
```

### Task 2: Litter crossing times and the garage's day

**Goal:** The drawer-level and add-litter rows date from when they crossed their threshold. The garage row names the day once it has been open past midnight.

**Files:**
- Modify: `addon/inkdash_bridge/sources/home.py`
  - `HomeMemo` at 23-36;
  - `_garage` at 39-51;
  - `_litter_box` at 237-282.
- Test: `addon/tests/test_home.py`

**Acceptance Criteria:**
- [ ] New `HomeMemo` fields `drawer_since: datetime | None = None` and `litter_low_since: datetime | None = None`.
  - Each is set to `now` when its condition first becomes true and cleared when it ends.
  - The row's `since` is that value, not the sensor's `last_changed`.
- [ ] "Empty litter box" from the status codes (`_LITTER_EMPTY`) and "Litter box full" keep using the status sensor's `last_changed`.
- [ ] Garage: "Garage open since Fri 3:10" when opened on an earlier local date, and "Garage open since 3:10" when opened today.

**Verify:** `cd addon && .venv/bin/python -m pytest -q tests/test_home.py` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests.**
  - `test_drawer_row_dates_from_the_crossing`:
    - The drawer reads 80% (at or above `full_above`), with the sensor's `last_changed` at `NOW`, through three `home_card` calls at `NOW`, `NOW + 1 h` and `NOW + 2 h`.
    - The level reads 81, then 82, with `last_changed` moving each time.
    - Assert `memo.drawer_since == NOW` throughout.
    - Then the drawer reads 10: assert `memo.drawer_since is None`.
  - `test_add_litter_dates_from_the_crossing`: the same shape for `litter_low_since`.
  - `test_garage_names_the_day_after_midnight`:
    - The door has been open since 2026-11-25 15:10 local, with `NOW` on the 26th.
    - Text: "Garage open since Wed 3:10".
    - With the door opened at 2026-11-26 15:10 instead: "Garage open since 3:10".

- [ ] **Step 2: Run them to see them fail.**

  Run: `cd addon && .venv/bin/python -m pytest -q tests/test_home.py -k "crossing or names_the_day"`
  Expected: FAIL.

- [ ] **Step 3: Implement** in `home.py`.
  - `_litter_box` already takes the memo. It sets and clears the two fields alongside the existing `memo.litter_low` logic, and passes them as `since`.
  - `_garage` already gets `now` and `tz`. Compare `since.date()` with `now.astimezone(tz).date()`.

- [ ] **Step 4: Run** `cd addon && .venv/bin/python -m pytest -q` → all pass.

- [ ] **Step 5: Commit** with the message "Home card: litter rows date from the crossing; garage names the day after midnight".

```json:metadata
{"files": ["addon/inkdash_bridge/sources/home.py", "addon/tests/test_home.py"], "verifyCommand": "cd addon && .venv/bin/python -m pytest -q", "acceptanceCriteria": ["drawer_since and litter_low_since set on crossing, cleared on recovery, used as since", "status-code litter rows keep last_changed", "garage text gains weekday when opened before today's local date"], "modelTier": "mechanical"}
```

### Task 3: Keep plant and litter crossing times across restarts

**Goal:** `thirsty`, `plant_since`, `drawer_since` and `litter_low_since` survive an add-on restart.

**Files:**
- Create: `addon/inkdash_bridge/home_store.py`
- Modify: `addon/inkdash_bridge/bridge.py`
  - `__init__` at about 50-100;
  - `_rebuild` at about 412-430.
- Modify: `addon/inkdash_bridge/__main__.py:95-130` (pass `data_dir / "home-memo.json"` when `data_dir` is set).
- Test: `addon/tests/test_home_store.py` (new); one test in `addon/tests/test_bridge.py`.

**Acceptance Criteria:**
- [ ] `load_home_memo(path: Path, memo: HomeMemo) -> None` fills those four fields from the file. A missing file leaves the memo as it is. A corrupt or wrong-shaped file leaves it as it is and logs one warning.
- [ ] `save_home_memo(path: Path, memo: HomeMemo) -> None` writes them atomically (temp file plus `os.replace`), with ISO-8601 timestamps. An OSError logs a warning.
- [ ] `Bridge(..., memo_path: Path | None = None)` loads the file at construction. After each successful build it saves, only when the four fields differ from the last save.
- [ ] Without `memo_path`, nothing is read or written. Existing tests are unchanged.

**Verify:** `cd addon && .venv/bin/python -m pytest -q` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** in `tests/test_home_store.py`.
  - `test_round_trip`: set `thirsty={"Fern"}`, `plant_since={"Fern": aware dt}`, and both litter times. Save to `tmp_path / "home-memo.json"`, load into a fresh `HomeMemo`, and assert equal.
  - `test_missing_file_starts_empty`.
  - `test_corrupt_memo_file_starts_empty`: the file holds `"{not json"`. The memo stays empty and caplog has one WARNING.

  In `tests/test_bridge.py`:
  - `test_plant_since_survives_a_restart`:
    - Run a Harness with `memo_path=tmp_path/"home-memo.json"` and a thirsty plant in the options/states. Wait for the publish.
    - Start a second Bridge on the same file. Assert its memo's `plant_since` equals the first one's.
    - Extend `Harness.__init__` with a `memo_path=None` passthrough.

- [ ] **Step 2: Run them to see them fail** (`ImportError` / `TypeError`).

- [ ] **Step 3: Implement.**
  - `home_store.py` follows `kitchen_timers.py:165-190`'s save/load shape.
  - `Bridge` keeps `self._memo_path` and the last saved tuple, and saves after `self.contract = contract` in `_rebuild`.

- [ ] **Step 4: Run** `cd addon && .venv/bin/python -m pytest -q` → all pass.

- [ ] **Step 5: Commit** with the message "Add-on: keep plant and litter crossing times across restarts".

```json:metadata
{"files": ["addon/inkdash_bridge/home_store.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_home_store.py", "addon/tests/test_bridge.py"], "verifyCommand": "cd addon && .venv/bin/python -m pytest -q", "acceptanceCriteria": ["load/save round-trip of thirsty, plant_since, drawer_since, litter_low_since", "missing or corrupt file starts empty with one warning", "Bridge memo_path loads at start and saves on change only", "no memo_path means no file I/O"], "modelTier": "standard"}
```

### Task 4: Hold Home-only changes until the next 5-minute mark

**Goal:** A rebuild whose only visible difference from the published contract is the Home (`type: "status"`) card is published at the next 5-minute mark. Any other visible change publishes everything at once.

**Files:**
- Modify: `addon/inkdash_bridge/bridge.py`
  - `Intervals` at 27-40;
  - `_rebuild` at about 412-450;
  - a scheduled rebuild like `_schedule_activity` / `_rebuild_at` at 355-363.
- Test: `addon/tests/test_bridge.py` (also set `FAST`'s `home_hold_s=0` at line 25).

**Acceptance Criteria:**
- [ ] The first publish is never held.
- [ ] Home-only difference, before the mark: nothing is published; one rebuild is scheduled for the mark, `ceil(now / home_hold_s) * home_hold_s` seconds since the epoch, strictly after now.
- [ ] At or after that mark, the current contract is published.
- [ ] Any non-Home visible difference publishes the whole current contract (including the newest Home card) at once, and clears the pending mark.
- [ ] If the Home card returns to what was published before the mark, nothing is published.
- [ ] `self.contract` and the summary still follow every rebuild; only publishing waits.
- [ ] `home_hold_s = 0` publishes at once (today's behaviour).

**Verify:** `cd addon && .venv/bin/python -m pytest -q` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests.** Use `now = [FIXTURE_NOW]` with `clock=lambda: now[0]` and `iv = dataclasses.replace(FAST, home_hold_s=300, activity_poll_s=0.05)`. `FIXTURE_NOW` is 22:47 UTC, so the next mark is 22:50.
  - `test_home_change_waits_for_the_mark`:
    - Add a notification ("Lock battery low", created 2026-11-26T22:46Z) after the first publish.
    - Settle and assert `len(h.published) == 1`.
    - Set `now[0]` to 22:50:00 and wait until the last publish's Home rows contain the notification.
  - `test_other_change_carries_the_home_change`: add the notification, then `ha.set_state("light.porch", "on")` before the mark. One new publish holds both the light on and the notification.
  - `test_home_change_undone_before_the_mark_publishes_nothing`: add the notification, then dismiss it. Move to 22:50, settle, and assert `len(h.published) == 1`.
  - `test_first_publish_is_not_held`: with `home_hold_s=300`, the Harness's first publish arrives (the existing `__aenter__` wait passes).
  - `test_bridge_shows_and_clears_notifications` must keep passing with `FAST.home_hold_s = 0`.

- [ ] **Step 2: Run them to see them fail.**

  Run: `cd addon && .venv/bin/python -m pytest -q tests/test_bridge.py -k "mark or carries or not_held"`
  Expected: FAIL.

- [ ] **Step 3: Implement** in `bridge.py`.
  - Add `home_hold_s: float = 300` to `Intervals`.
  - Add `def _home_only(new: dict, old: dict) -> bool`: true when `visible(new) != visible(old)` but they are equal after the status card in `new["cards"]` is replaced by `old`'s.
  - In `_rebuild`, after the existing equality check:
    - if `home_hold_s` and `_home_only(contract, self._published)` and now is before the pending mark: set the mark if unset, schedule a rebuild at it (its own task, reusing the `_rebuild_at` wait loop), and return;
    - otherwise publish as today and clear the mark.

- [ ] **Step 4: Run** `cd addon && .venv/bin/python -m pytest -q` → all pass.

- [ ] **Step 5: Commit** with the message "Add-on: publish Home-only changes on 5-minute marks".

```json:metadata
{"files": ["addon/inkdash_bridge/bridge.py", "addon/tests/test_bridge.py"], "verifyCommand": "cd addon && .venv/bin/python -m pytest -q", "acceptanceCriteria": ["first publish never held", "home-only change published at next 5-minute epoch mark", "other visible change publishes everything at once and clears the mark", "home change undone before the mark publishes nothing", "contract and summary still follow every rebuild", "home_hold_s=0 publishes at once"], "modelTier": "standard"}
```

### Task 5: Docs, TODO and version

**Goal:** The spec, the add-on docs and the TODO describe the new behaviour, and the add-on version is 0.3.9.

**Files:**
- Modify:
  - `DESIGN.md:62-75` (Home section);
  - `addon/DOCS.md:86`;
  - `TODO.md:105`;
  - `addon/config.yaml` (version);
  - `addon/tests/test_config_yaml.py`.

**Acceptance Criteria:**
- [ ] DESIGN.md's Home section states:
  - the three priorities with their members, and recency within each;
  - the midnight sweep (cutoff, survivors, gone until the state changes again);
  - the 5-minute marks, with Home changes riding along with any other redraw;
  - the garage's day ("Garage open since Fri 3:10").

  It removes "shown until cleared in Home Assistant" and the old "Within the tier…" ordering sentences.
- [ ] DOCS.md line 86 says notifications show until cleared or until the midnight after they turn 12 hours old, and states the new order.
- [ ] TODO.md item "Home card rows expire" is ticked with "Done 2026-12-01" and a one-line summary.
- [ ] `config.yaml` version "0.3.9"; `test_config_yaml.py` asserts "0.3.9".

**Verify:** `cd addon && .venv/bin/python -m pytest -q` → all pass

**Steps:**

- [ ] **Step 1:** Edit the five files as above, in DESIGN.md's existing terse style.
- [ ] **Step 2:** Run `cd addon && .venv/bin/python -m pytest -q` → all pass.
- [ ] **Step 3: Commit** with the message "Docs: Home card ranking, midnight sweep, 5-minute marks; add-on 0.3.9".

```json:metadata
{"files": ["DESIGN.md", "addon/DOCS.md", "TODO.md", "addon/config.yaml", "addon/tests/test_config_yaml.py"], "verifyCommand": "cd addon && .venv/bin/python -m pytest -q", "acceptanceCriteria": ["DESIGN.md Home section describes tiers, sweep, 5-minute marks, garage day", "DOCS.md notification line updated", "TODO item ticked Done 2026-12-01", "version 0.3.9 in config.yaml and its test"], "modelTier": "mechanical"}
```

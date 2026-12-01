# Battery Mark, "Last updated" and Grey Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Part 2 of the contents-page design:
- a faint battery in the bottom padding of every view;
- the masthead's day and date moved up, with a "Last updated 10:42" line when the add-on has gone quiet (also in the cooking view), replacing the Home card's "Offline since" row;
- every ✕ and the timer/media controls in grey;
- the shared pager kept above y 584.

**Architecture:**
- **Rules:** pure functions in `Power.js` (battery parts, low) and `Fmt.js` (the last-updated text), tested on their own.
- **Battery:** `BatteryMark.qml` draws the battery in QML rectangles. `Main.qml` places one instance above every page.
- **Last updated:** `Dashboard.qml` computes the text once and hands it to `Masthead.qml` and `CookingView.qml`.
- **Icons:** they come from `tools/make_icons.py`. Views switch to its `-grey` variants and a new thinner `close` icon.

**Tech Stack:** Qt 6 / QML, Qt Quick Test (`tst_qml`), Python icon generator.

**Spec:** `docs/superpowers/specs/2026-11-30-contents-page-design.md`, section "Part 2". Read it first; this plan implements only Part 2.

## Global Constraints

- **Battery mark:**
  - **Shape:** the body is 15 × 7.5 design px, outline `Theme.px(1.1)` thick, corner radius `Theme.px(1.6)`. The nub is 1.2 × 2.7 design px, 0.6 right of the body, vertically centred.
  - **Parts:** 4 equal parts inside, inset 1.1 + 0.625 from the body's outer edge, with 0.625 gaps, lit from the left. Unlit parts aren't drawn.
  - **Colour:** `Theme.track` (#cccccc). `Theme.ink` (#000000) when `level <= 20` and not charging. Charging looks like not charging.
  - **Rules:** parts = `ceil(level / 25)`, clamped to 0..4. Hidden when the battery is unknown or the 5% low screen shows.
  - **Placement:** the body is centred across the 1872 px canvas. Its vertical centre is at `Theme.canvasHeight - Theme.pad / 2` (design y 592: the body spans 588.25 to 595.75).
- **No new timers.** The mark redraws only when its parts count or colour changes. `Battery` already re-reads every minute.
- **Nothing but the battery below y 584:** content and the pager's chevron ink stay at or above `Theme.canvasHeight - Theme.pad`.
- **Last updated:**
  - The text is `""` while `online`.
  - `"Not updated yet"` when there's no valid `lastMessageAt`.
  - `"Last updated " + Fmt.clock(Fmt.hhmm(last))` when `last` is on `now`'s calendar day.
  - Otherwise `"Last updated " + <3-letter day, e.g. "Sun"> + " " + clock`.
  - Sans 16 (`Theme.text`), `Font.Bold`, `Theme.ink`.
- **Masthead:**
  - The day's capitals sit on the masthead's top: `day.boxTop = -Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.serifCap)`.
  - The date stays one `Theme.h2[1]` below the day.
  - The last-updated line is one `Theme.text[1]` below the date, at `day.x`.
- **Cooking view:** the same line, right-aligned to column 3 like the date, one `Theme.text[1]` below it. The photo and the panel start below it while it shows.
- **The Home card loses its "Offline since" rows** on both the dashboard and the cooking view. The "Couldn't reach …" failure rows stay.
- **Grey icons:**
  - `close-grey` (#555555, the `x` geometry at stroke 2) for every ✕ on white: WeekView, RecipeCard and RecipePicker closes, and TimerRow's cancel.
  - `-grey` variants for pause, play, skip-back, skip-forward, volume-down and volume-up in TimerRow, MediaRow and MediaHero.
  - The finished timer keeps `x-white`.
  - Shapes are unchanged: the pause bars stay 3 wide.
- **Out of scope for this plan:** taps on the battery, the contents page, the page model, removing the long-press, and swipes (Parts 3 and 4).

**User decisions (already made):**
- "15x7.5 sounds good to me" (the battery, in the existing padding; no extra margin).
- "#ccc, 4 parts" and "Lock it in".
- B for the masthead (day and date up, third line), with the text "Last updated X".
- "I agree with normal icon line 555" (the ✕).
- "B, keep 3" (grey controls, pause unchanged): "The skip / back triangles are bold enough we need the pause to balance with them".
- "Yes switch the calendar etc X so we are consistent".
- "split it up into multiple merges and do some testing": this merge is tested on the tablet before Part 3.

## Review Focus

1. **Offline before the first message:** the dashboard says "Not updated yet", not "Last updated 4:00" from an epoch date or "Invalid Date". *Test: Task 4, `lastUpdated` with `undefined` and `new Date(NaN)`.*
2. **Last update on an earlier day** (the tablet was off overnight): the line names the day, so "10:42" isn't read as today. *Test: Task 4, a previous-day case.*
3. **The battery level wobbling inside one quarter** (74 → 51 → 60): no property change, so no partial e-ink redraw. *Test: Task 3, `SignalSpy` on `partsChanged` and `colorChanged`.*
4. **A long cooking-view column with a pager while offline:** the last-updated line pushes the photo and panel down. The panel must still end above 457 and not overlap the Home card. *Test: Task 4, the cooking view with the status set and the activity panel active.*
5. **The finished timer's black row:** its ✕ must stay white. The black-to-grey switch must not hit the one icon that sits on black. *Test: Task 1, a finished timer's `cancelButton.iconName === "x-white"`.*

---

### Task 1: Grey ✕ and grey timer and media controls

**Goal:** Every ✕ on white uses a new thin grey `close-grey` icon, and the timer and media controls use their grey variants.

**Files:**
- Modify: `tools/make_icons.py`; this regenerates `assets/icons/close.svg`, `close-grey.svg`, `volume-down-grey.svg` and `volume-up-grey.svg`.
- Modify: `app/qml/WeekView.qml:49`, `app/qml/RecipeCard.qml:352`, `app/qml/RecipePicker.qml:86`, `app/qml/TimerRow.qml:126,134`, `app/qml/MediaRow.qml:79,86,94`, `app/qml/MediaHero.qml:107,116,124,133,142`.
- Test: `app/tests/tst_activity.qml`, `app/tests/tst_cooking.qml`, `app/tests/tst_week.qml`.

**Acceptance Criteria:**
- [ ] `make_icons.py` has a `close` entry: the `x` path `M4.625 4.625 19.375 19.375M19.375 4.625 4.625 19.375` at the default stroke 2, with a `["grey"]` variant. `volume-down` and `volume-up` gain `"grey"`. `x` and `x-white` are unchanged.
- [ ] Running `python3 tools/make_icons.py` writes the new files and changes no other icon file.
- [ ] Each listed `iconName` uses the `-grey` name (`close-grey` for the ✕s). TimerRow's cancel is `row.finished ? "x-white" : "close-grey"`.
- [ ] A test walks the activity panel (timers active, paused and finished, one media row and the hero), the recipe card, the picker and the week view. Every `IconButton` not on a black row has an `iconName` ending in `-grey`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all tests pass.

**Steps:**

- [ ] **Step 1: Update the tests first.** In `tst_activity.qml`, the existing `compare(... .iconName, "pause"/"play")` lines expect `"pause-grey"` and `"play-grey"`. Add:
  - `test_controls_are_grey`: for a running, a paused and a finished timer plus a media row, every `IconButton`'s `iconName` ends with `-grey`, except the finished row's `cancelButton`, which is `"x-white"`;
  - `test_hero_controls_are_grey`: the same for the hero's five buttons.

  In `tst_cooking.qml` and `tst_week.qml`, assert that the close button's `iconName` is `"close-grey"`.
- [ ] **Step 2: Run `ctest --test-dir build-desktop -R qml`.** Expect FAIL on the new comparisons.
- [ ] **Step 3: Generate the icons and switch the views.** Edit `make_icons.py`, run it, and change the `iconName`s listed above.
- [ ] **Step 4: Build and run the tests.** `cmake --build build-desktop && ctest --test-dir build-desktop` → PASS. `git status` shows only the four new SVGs under `assets/icons`.
- [ ] **Step 5: Commit.** Message: "Grey ✕ (thin close icon) and grey timer and media controls".

```json:metadata
{"files": ["tools/make_icons.py", "assets/icons/close.svg", "assets/icons/close-grey.svg", "assets/icons/volume-down-grey.svg", "assets/icons/volume-up-grey.svg", "app/qml/WeekView.qml", "app/qml/RecipeCard.qml", "app/qml/RecipePicker.qml", "app/qml/TimerRow.qml", "app/qml/MediaRow.qml", "app/qml/MediaHero.qml", "app/tests/tst_activity.qml", "app/tests/tst_cooking.qml", "app/tests/tst_week.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["close + close-grey icons at stroke 2; volume grey variants; x/x-white unchanged", "make_icons.py changes only the new files", "all listed iconNames grey; finished cancel x-white", "test: every IconButton on white ends -grey"], "modelTier": "mechanical"}
```

### Task 2: Keep the shared pager above y 584

**Goal:** The pager's chevron ink ends on its parent's bottom edge instead of hanging below it, on the recipe card and in the picker.

**Files:**
- Modify: `app/qml/Pager.qml`, `app/qml/RecipeCard.qml:57-58,487,497`, `app/qml/RecipePicker.qml:56,185`.
- Test: `app/tests/tst_cooking.qml` (around line 716 and a new test).

**Acceptance Criteria:**
- [ ] `Pager` exposes `readonly property real inkBottom`: the distance from the pager's top to the lowest ink of its ‹ and › glyphs, measured with `TextMetrics.tightBoundingRect` in the chevrons' font. `countBaseline` stays.
- [ ] Each parent places its pager at `y: <parent>.height - inkBottom`.
- [ ] `RecipeCard.pagerTop` and the picker's room both use `height - pager.inkBottom`, so a column that pages stops above the pager's new top.
- [ ] Test: for each pager shown, the chevron's lowest ink (`pager.y + pager.inkBottom`) is within 1 px of the frame's height, never below it, on the recipe card's two columns and in the picker.
- [ ] The existing paging tests pass. The line at 716 uses `inkBottom`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all tests pass.

**Steps:**

- [ ] **Step 1: Write `test_pager_ink_on_bottom_edge`** in `tst_cooking.qml`. Use a recipe that pages both columns and a picker with more recipes than fit, and assert the within-1-px criterion above for every visible `Pager`.
- [ ] **Step 2: Run it.** Expect FAIL: the ink is below the edge today.
- [ ] **Step 3: Add `inkBottom` to `Pager.qml`** and switch the three parents. Update the comment at the top of `Pager.qml`: the pager's ink ends at `inkBottom`, and parents place that on their bottom edge.
- [ ] **Step 4: Run the tests.** PASS. Also render the recipe card and look at the pager:

  ```
  QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --data <a cooking data file with a paging method> --screenshot out/pager.png
  ```

  The scratch `fake-cooking.json` from the brainstorm is not in the repo. Build the data from `tst_cooking.qml`'s fixtures, or use any data with `cooking.view: "recipe"`.
- [ ] **Step 5: Commit.** Message: "Pager: chevron ink ends on the frame's bottom edge".

```json:metadata
{"files": ["app/qml/Pager.qml", "app/qml/RecipeCard.qml", "app/qml/RecipePicker.qml", "app/tests/tst_cooking.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["Pager.inkBottom from tightBoundingRect", "parents place pager at height - inkBottom; pagerTop/room follow", "test: chevron ink within 1 px of the bottom edge, never below", "existing paging tests pass"], "modelTier": "standard"}
```

### Task 3: The battery mark

**Goal:** A faint 15 × 7.5 battery in 4 parts, centred in the bottom padding above every view. It turns black at 20% and below while unplugged.

**Files:**
- Modify: `app/qml/Power.js` (add two functions).
- Create: `app/qml/BatteryMark.qml`, and add it to `QML_FILES` in `app/CMakeLists.txt`.
- Modify: `app/qml/Main.qml`: one instance in `canvas`, above the `overlay` item and below `flash`.
- Test: `app/tests/tst_power.qml`.

**Interfaces:**
- `Power.batteryParts(level: int) -> int`: 0..4.
- `Power.batteryLow(level: int, charging: bool) -> bool`.
- `BatteryMark`:
  - inputs: `property bool known`, `property int level`, `property bool charging`;
  - derived: `readonly property int parts`, `readonly property bool low`, `readonly property color color`;
  - children: `objectName`s `"body"` and `"part0"`..`"part3"`;
  - its own size is the body plus the nub.

**Acceptance Criteria:**
- [ ] `batteryParts` maps 100, 76, 75, 51, 50, 26, 25, 1, 0 to 4, 4, 3, 3, 2, 2, 1, 1, 0. It returns 0 below 0 and 4 above 100.
- [ ] `batteryLow(20, false)` is true; `(21, false)` false; `(20, true)` false; `(0, false)` true.
- [ ] `BatteryMark`:
  - its geometry and colours follow Global Constraints;
  - `part<i>.visible` is `i < parts`;
  - it is invisible when `!known`.
- [ ] **No redraw inside a quarter:** a `SignalSpy` on `partsChanged` and `colorChanged` records 0 signals for level 74 → 51 → 60, and 1 `partsChanged` for 51 → 50.
- [ ] **In `Main.qml`:**
  - `known` is `win.battery.known && !win.lowBattery`, with `level` and `charging` from `win.battery`;
  - `x` centres the body on the canvas;
  - the body's vertical centre is at `Theme.canvasHeight - Theme.pad / 2`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all tests pass. Then make a fake sysfs tree and screenshot it:

```
mkdir -p out/ps/max77818_battery out/ps/max77818-charger
echo 60 > out/ps/max77818_battery/capacity; echo Discharging > out/ps/max77818_battery/status; echo 0 > out/ps/max77818-charger/online
INKDASH_POWER_SUPPLY=$PWD/out/ps QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/battery.png
```

The screenshot shows a grey battery with 3 parts at the bottom centre. Repeat at 18 for a black one with 1 part. (Check `app/src/battery.cpp` for the exact file names it reads.)

**Steps:**

- [ ] **Step 1: Write the tests in `tst_power.qml`:** `test_batteryParts` (data-driven, the table above), `test_batteryLow`, and these `BatteryMark` tests:
  - `test_mark_parts_visible`;
  - `test_mark_colour` (60 → `Theme.track`; 20 unplugged → `Theme.ink`; 20 charging → `Theme.track`);
  - `test_mark_hidden_unknown`;
  - `test_mark_no_change_within_quarter`;
  - `test_mark_size`: body `width == Theme.px(15)`, `height == Theme.px(7.5)`, `border.width == Theme.px(1.1)`.
- [ ] **Step 2: Run the tests.** Expect FAIL: the functions and the component don't exist yet.
- [ ] **Step 3: Implement.** Add the two functions to `Power.js`, write `BatteryMark.qml` (Rectangles; the body uses `border` with a transparent fill), register it in CMake, and place it in `Main.qml`.
- [ ] **Step 4: Run the tests** and take the fake-sysfs screenshots at 60 and 18. Look at both, and at the default screenshot (no battery on the desktop).
- [ ] **Step 5: Commit.** Message: "Battery mark in the bottom padding: 15 x 7.5, 4 parts, black at 20% unplugged".

```json:metadata
{"files": ["app/qml/Power.js", "app/qml/BatteryMark.qml", "app/CMakeLists.txt", "app/qml/Main.qml", "app/tests/tst_power.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["batteryParts table incl. clamps", "batteryLow cases", "BatteryMark geometry/colour/parts/hidden", "no partsChanged/colorChanged within a quarter", "Main.qml placement centred, vertical centre at canvasHeight - pad/2, hidden on low screen", "fake-sysfs screenshots at 60 and 18 look right"], "modelTier": "standard"}
```

### Task 4: "Last updated" in the masthead and the cooking view; the Home card loses "Offline since"

**Goal:** When nothing has come from the add-on for 5 minutes, a bold "Last updated 10:42" line shows under the date in the masthead and in the cooking view. The masthead's day and date move up to make room, and the Home card's offline row goes.

**Files:**
- Modify: `app/qml/Fmt.js` (add `lastUpdated`), `app/qml/Masthead.qml`, `app/qml/CookingView.qml:69-112`, `app/qml/Dashboard.qml` (remove `offlineRows` at 242-248; lines 283 and 298 become `dash.failureRows`; add the text and pass it on).
- Test: `app/tests/tst_header.qml`, `app/tests/tst_cards.qml:152-162`, `app/tests/tst_cooking.qml`.

**Interfaces:**
- `Fmt.lastUpdated(online: bool, last: Date|undefined, now: Date) -> string`.
- `Masthead.status: string`: `""` hides the line. The line's `objectName` is `"lastUpdated"`. (`"status"` is already the Home card's `objectName` in `Dashboard`.)
- `CookingView.status: string`. The line's `objectName` is `"sideLastUpdated"`.
- `Dashboard`: `readonly property string lastUpdatedText: Fmt.lastUpdated(online, lastMessageAt, now)`, bound to both views.

**Acceptance Criteria:**
- [ ] `lastUpdated` gives exactly:
  - `""` while online;
  - `"Not updated yet"` for `undefined` or an invalid Date;
  - `"Last updated 10:42"` for 10:42 on the same calendar day;
  - `"Last updated Sun 10:42"` for an earlier day that was a Sunday;
  - `"Last updated 11:05"` for 23:05 (the clock is 12-hour without am/pm, as elsewhere).
- [ ] **Masthead:**
  - `day.boxTop == -Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.serifCap)`;
  - `date.boxTop == day.boxTop + Theme.h2[1]`;
  - `lastUpdated` is hidden while `status` is `""`;
  - when shown: `x == day.x`, `boxTop == date.boxTop + Theme.text[1]`, `font.bold`, `color == Theme.ink`;
  - the existing header tests (day beside the time, never colliding) still pass.
- [ ] **Cooking view:**
  - `sideLastUpdated` is right-aligned to column 3 like `sideDate`, `boxTop == sideDate.boxTop + Theme.text[1]`, and bold;
  - while it shows, `photoTop` and `panelTop` move down by exactly `Theme.text[1]`;
  - with the activity panel active, the panel still ends at or above `panelBottom`.
- [ ] **Home card:**
  - offline (with or without `lastMessageAt`), the dashboard and cooking Home cards show no "Offline…" row;
  - failure rows still lead.
  - `test_offline_row` is rewritten to assert this, and the masthead's `lastUpdated.text`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all tests pass.

**Steps:**

- [ ] **Step 1: Write the tests:**
  - `test_lastUpdated` (data-driven, the cases above, with `now` = Thursday 26 Nov 2026 14:47 and the Sunday case 22 Nov) and the masthead geometry tests in `tst_header.qml`;
  - the rewritten `test_offline_row` in `tst_cards.qml`;
  - `test_side_last_updated` in `tst_cooking.qml`.
- [ ] **Step 2: Run them.** Expect FAIL.
- [ ] **Step 3: Implement.** `Fmt.lastUpdated` takes the 3-letter day from `DAYS[d].slice(0, 3)`. Then change `Masthead`, `CookingView` and `Dashboard`. Update the comments that mention "Offline since" (`HomeCard.qml:18`).
- [ ] **Step 4: Run the tests.** Then screenshot the dashboard offline. The `--freeze-clock` default data is online, so set `online: false` through a scratch QML change or a test-only data file, and don't commit it. Look: the day's capitals sit on the masthead's top, and the third line's baseline sits about on the time's baseline.
- [ ] **Step 5: Commit.** Message: "Last updated line under the date (masthead and cooking view); no Offline row on the Home card".

```json:metadata
{"files": ["app/qml/Fmt.js", "app/qml/Masthead.qml", "app/qml/CookingView.qml", "app/qml/Dashboard.qml", "app/qml/HomeCard.qml", "app/tests/tst_header.qml", "app/tests/tst_cards.qml", "app/tests/tst_cooking.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["lastUpdated exact strings incl. undefined/invalid/earlier day/pm", "masthead day capitals at top, date and lastUpdated line positions, bold ink", "cooking side line right-aligned; photo/panel move by text[1]; panel ends <= panelBottom", "no Offline rows on either Home card; failures still lead"], "modelTier": "standard"}
```

### Task 5: DESIGN.md and the baseline screenshot

**Goal:** `DESIGN.md` describes what Parts 2 built, and the baseline screenshot matches the new masthead and grey controls.

**Files:**
- Modify: `DESIGN.md` and `app/tests/baseline/dashboard.png`.

**Acceptance Criteria:**
- [ ] **DESIGN.md:**
  - the masthead: the day at the top, and the last-updated line with its exact strings;
  - the Home card: no "Offline since" row (line 60's "The app's own 'Offline since …'" goes, and so does line 101's mention);
  - the battery mark at the foot of every view, with its geometry, colours and rules. This replaces line 69's "folio line" note;
  - the grey ✕ and controls, with the finished timer's white ✕;
  - the pager rule: nothing but the battery below y 584. Update the recipe card's pager text at line 111 ("its count's baseline on the card's bottom edge") to say the chevrons' ink ends on the edge.
- [ ] **Baseline:**
  - the new screenshot differs from the old baseline only in the masthead box and any timer or media controls in the default data. Run `tools/screenshot_diff.py` and check its box before replacing the baseline;
  - after replacing it, the check prints `identical`.

**Verify:** `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical`.

**Steps:**

- [ ] **Step 1: Edit `DESIGN.md`.** Keep its style: short bullets with exact values.
- [ ] **Step 2: Screenshot, diff against the old baseline, and look at the image.** Confirm the diff box covers only the expected areas, then copy `out/check.png` to `app/tests/baseline/dashboard.png`.
- [ ] **Step 3: Run the full app suite and the check.** `cmake --build build-desktop && ctest --test-dir build-desktop` → PASS. The baseline check prints `identical`.
- [ ] **Step 4: Commit.** Message: "DESIGN.md: battery mark, last-updated line, grey controls, pager rule; new baseline".

```json:metadata
{"files": ["DESIGN.md", "app/tests/baseline/dashboard.png"], "verifyCommand": "QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png", "acceptanceCriteria": ["DESIGN.md covers masthead line, no Offline row, battery mark, grey controls, pager rule", "baseline diff confined to masthead + controls before replacing", "suite passes, check identical"], "modelTier": "mechanical"}
```

### Task 6: Try it on the tablet

**Goal:** The user sees Part 2 on the reMarkable before Part 3 starts.

> **USER-ORDERED GATE — NON-SKIPPABLE.** This task was requested by the user in the current conversation. It MUST NOT be closed by walking around it, by declaring it "verified inline", or by substituting a cheaper check. Close only after every item in `acceptanceCriteria` has been re-validated independently, with output captured.

**Files:** none (build and deploy only).

**Acceptance Criteria:**
- [ ] `scripts/build-rm2.sh` succeeds.
- [ ] The tablet runs the new build. Deploy with the sequence used for the battery merge:
  1. mask `xochitl` at runtime and stop `inkdash`;
  2. `RM_HOST=root@192.168.86.79 scripts/deploy.sh`;
  3. unmask, then start `inkdash`.

  Never stop `xochitl` while it is starting.
- [ ] A capture of the tablet's screen (the framebuffer capture used earlier in the conversation) shows:
  - the grey battery at the bottom centre, with parts matching `capacity`;
  - the masthead's day at the top;
  - grey ✕s and controls.
- [ ] The user has looked at the tablet and said whether it's right. Their answer is recorded in the ledger.

**Verify:** `ssh root@192.168.86.79 'cat /sys/class/power_supply/max77818_battery/capacity; systemctl is-active inkdash'`. This should print a level and `active`. Then the user's confirmation.

**Steps:**

- [ ] **Step 1: Build for the tablet.**
- [ ] **Step 2: Deploy** with the mask, deploy, unmask sequence.
- [ ] **Step 3: Capture the screen** and send it to the user.
- [ ] **Step 4: Ask the user to look at the tablet** and record their answer.

```json:metadata
{"files": [], "verifyCommand": "ssh root@192.168.86.79 'cat /sys/class/power_supply/max77818_battery/capacity; systemctl is-active inkdash'", "acceptanceCriteria": ["build-rm2 succeeds", "deployed with mask/stop, deploy, unmask/start", "screen capture shows grey battery with correct parts, masthead day at top, grey controls", "user confirms on the tablet"], "modelTier": "standard", "userGate": true, "tags": ["user-gate"]}
```

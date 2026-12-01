# Contents Page and Page Model Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Part 3 of the contents-page design. One page model drives every page (contents, calendar, gallery, touch test). A paper-like contents page, opened by tapping the battery, replaces the long-press system menu.

**Architecture:**
- A new `Pages.qml` holds the page on screen, where it was opened from, and the rules the calendar has today (idle close, a finished timer closes it, cooking closes it). The rules now apply to every page.
- `Dashboard` owns one `Pages` and hosts the calendar and contents layers, so the existing Dashboard-level tests keep working. `Main` renders the gallery and touch test from `dash.pages.page`, because they need Main's art index.
- `ContentsPage.qml` is a pure view. It takes snapshot values and emits what was tapped.

**Tech Stack:** Qt 6 Quick/QML, QtTest QML tests (`app/tests/tst_*.qml`, run through ctest), CMake.

**Spec:** `docs/superpowers/specs/2026-11-30-contents-page-design.md`, section "Part 3: the contents page and the page model". The spec has the binding layout values, and the mockups are in `docs/superpowers/specs/assets/2026-11-30-contents-page-1.png` and `-2.png`.

**Branch:** `contents-page-3` off `main`, made at execution time.

## Global Constraints

**Coordinates and theme**
- All geometry is in design px through `Theme.px(v)`, on the 800 × 600 canvas (1872 × 1404 screen px).
- Use whole screen pixels: round any position or size that is derived.
- Do not edit `Theme.qml`. Adding a property there breaks `Weather::test_hot_and_cold_still_fit`, a known fragility listed in TODO.md. Use literals or local properties.
- Colours: text is `Theme.ink` (#000) or `Theme.grey` (#555); rules are `Theme.track` (#ccc) at `Theme.stroke` thickness. No other colours.

**E-ink**
- Nothing redraws as time passes, and no new timers. The page idle timer is the calendar's existing one, made general.
- Contents values are read when the page opens and don't change while it's open.

**Refreshes**
- Every page change (open, close, switching page) calls `policy.refreshSoon()` exactly once.
- A page closed because cooking opened makes no call of its own, because the cooking view's refresh covers it (as `test_cooking_closes_week` pins today).

**Page model**
- Pages are `"contents"`, `"calendar"`, `"gallery"` and `"touch"`; `""` is the dashboard.
- `from` is `"contents"` when a page was opened from the contents page, otherwise `"dashboard"`.
- Close rules:
  - 15 minutes without a press closes any page.
  - A timer that finishes while a page is open closes it; one already finished when the page opened doesn't.
  - Cooking opening closes any page.
- Every ✕ goes to the dashboard. There is no back icon.

**Ruling (made at planning time, recorded for review): cooking and pages.** The spec says both "none shows with cooking" and "the battery tap opens contents from the cooking view too". Resolved as follows:
- A page opened while cooking shows over the cooking view, which hides underneath it as the dashboard does. This is what the old menu did.
- Cooking opening (false → true) closes any open page.
- The Cook row while cooking is already shown just closes the contents page.

**Ruling: battery tap area reach.** The tap area works on the dashboard, the cooking view and the calendar. The gallery and touch test are full-screen views in `Main` with their own taps: the gallery's middle third already closes it, so they keep their taps. Cost if wrong: one extra tap from the gallery.

**Ruling: values that are missing.**
- The Battery row is left out while the battery is unknown (the desktop).
- Updated shows "Never" before the first message.

**User decisions (already made):**
- "I lean towards B. Probably no subtitle, we'll need space for other pages later. So also make it paginate. E.g. plants, HVAC, power use, etc": layout B, no subtitles, 8 rows a page.
- "On the dashboard, x is different than back" / "let's not put a back icon for now": ✕ goes to the dashboard, and there is no back icon.
- "I think saying contents will be confusing with the page title": no "Contents" link text; the way in is the battery.
- "I think the X should be a medium grey": every ✕ uses `close-grey` at normal weight (already merged).
- "Swipe up from the bottom centerish to open the contents page is good": that is Part 4. This plan makes only the tap.

## Review Focus

1. **A battery-area tap must not steal a neighbouring target's tap.** The nearest ones are the actions card (card 2), the car card (card 3) and the cooking view's column 2. Taps on those keep working (Task 4 test `test_battery_tap_spares_neighbours`).
2. **The add-on closes cooking while contents is open over it.** Contents stays open. Its ✕ then shows the dashboard, not a blank cooking view (Task 4 test `test_contents_over_cooking_then_cooking_closes`).
3. **Contents opened before the first message or with the battery unknown.** It shows "Never", leaves out the Battery row, and raises no QML warnings (Task 3 test `test_missing_values`).
4. **A data push while contents is open changes nothing on screen.** This covers the section list and the tablet values (Task 4 test `test_values_frozen_while_open`).
5. **Tapping a section row while a cooking request is pending.** For example, the Cook row tapped twice, or Cook while `nav.pending`. The second tap must not send a second `cooking.picker` (Task 4 test `test_cook_row_twice_sends_once`).

---

### Task 1: Pages model

**Goal:** `app/qml/Pages.qml`, the navigation object with the open, close, idle, finished-timer and cooking rules, fully unit-tested.

**Files:**
- Create: `app/qml/Pages.qml`
- Modify: `app/CMakeLists.txt` (register the QML file wherever the other `app/qml/*.qml` are listed)
- Test: `app/tests/tst_pages.qml` (new), and register it like the other `tst_*.qml` if registration is explicit

**Interfaces (used by Tasks 2–5):**
```qml
// Pages.qml: an Item (it owns a Timer), never visible.
property string page: ""            // "", "contents", "calendar", "gallery", "touch"
property string from: "dashboard"   // "dashboard" | "contents"
property bool cooking: false        // input: the cooking view is shown
property var finishedTimers: []     // input: keys of finished timers (Dashboard's existing list)
property int idleMs: 15 * 60000
property var policy: null           // RefreshPolicy-like: refreshSoon()
property bool cookFromContents: false   // one-time flag for Part 4's back swipe
function open(name, from)           // from defaults to "dashboard"
function close()
function touched()                  // a press inside a page: restarts the idle timer
```

**Acceptance Criteria:**
- [ ] `open("calendar")` sets the page and from ("dashboard"), restarts the idle timer and calls refreshSoon once.
  - Opening the page already shown does nothing, with no refresh.
  - Opening another page while one is open switches with one refresh and sets `from` as given.
- [ ] `close()` sets the page to `""`, stops the idle timer, calls refreshSoon once, and does nothing when no page is open.
- [ ] After `idleMs` without `touched()`, the page closes with one refresh. `touched()` restarts the timer, and does nothing when no page is open.
- [ ] A key that appears in `finishedTimers` while a page is open closes it. Keys already present at `open()` don't.
- [ ] `cooking` going true closes the open page with no refresh call. A page may be opened while `cooking` is already true.
- [ ] `cooking` going false clears `cookFromContents`.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure` → 100% passed, with the new `Pages::` cases listed.

**Steps:**

- [ ] **Step 1: Write the failing tests** in `app/tests/tst_pages.qml`.
  - Use a `TestCase` named `Pages`, `init()` with `failOnWarning(/.?/)`, and a policy stub `QtObject { property int soon: 0; function refreshSoon() { soon++ } }`.
  - Tests:
    - `test_open_sets_page_from_and_refreshes`
    - `test_open_same_page_is_noop`
    - `test_switch_page_refreshes_once`
    - `test_close_and_close_twice`
    - `test_idle_closes` (`idleMs: 400`, `tryVerify` within 2000)
    - `test_touched_restarts_idle` (as `tst_week.qml`'s `test_tap_restarts_idle`)
    - `test_finished_timer_closes_only_new` (the same sequence as `test_finished_timer_closes_week`, using key strings)
    - `test_cooking_closes_without_refresh`
    - `test_open_while_cooking`
    - `test_cooking_ends_clears_cook_flag`
- [ ] **Step 2: Run them to see them fail** (Pages is not defined).
- [ ] **Step 3: Implement `Pages.qml`** by moving the logic of Dashboard's `openWeek`/`closeWeek`/`weekIdle`/`weekFinished` (`app/qml/Dashboard.qml:51-87`) into it, generalised. Dashboard isn't changed yet.
- [ ] **Step 4: Run them to see them pass,** along with the whole qml suite.
- [ ] **Step 5: Commit** with "Pages: one navigation model for every page".

```json:metadata
{"files": ["app/qml/Pages.qml", "app/tests/tst_pages.qml", "app/CMakeLists.txt"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure", "acceptanceCriteria": ["open sets page/from, refreshes once; same page no-op; switch refreshes once", "close refreshes once, no-op when closed", "idle closes; touched restarts", "only newly finished timers close", "cooking true closes without refresh; open allowed while cooking", "cooking false clears cookFromContents"], "modelTier": "standard"}
```

---

### Task 2: Dashboard and Main run on Pages

**Goal:** The calendar, gallery and touch test are pages of one `Pages` owned by `Dashboard`. Any open page hides the dashboard and the cooking view, as the calendar does today.

**Files:**
- Modify: `app/qml/Dashboard.qml`
  - Replace `weekOpen`, `openWeek`, `closeWeek`, `weekIdle`, `weekFinished` and `weekIdleMs` with `readonly property alias pages` to a `Pages { id: pages; cooking: dash.cooking; finishedTimers: dash.finishedTimers; policy: dash.policy }`.
  - Add `readonly property bool covered: pages.page !== ""` and use it everywhere `weekOpen` hid things today. The cooking view and the cooking Home card now hide too.
  - `ActivityPanel.policy: dash.covered ? null : dash.policy`.
  - The TODAY tap becomes `pages.open("calendar")`. `artTapped` becomes `pages.open("gallery")` (keep the signal only if Main still needs it).
  - The week layer is visible when `pages.page === "calendar"`, and its `onPressed` calls `pages.touched()`.
- Modify: `app/qml/Main.qml`
  - The overlay's gallery and touch Loaders become active on `dashLoader.item && dashLoader.item.pages.page === "gallery"` (or `"touch"`). Their close signals call `pages.close()`. Add `id: dashLoader` to the dashboard Loader.
  - `inputActivity`'s `onInput` also calls `pages.touched()` when a page is open, so presses in the gallery and touch test keep them open.
  - `--show` (`initialOverlay`): once the dashboard loads, call `pages.open(initialOverlay)` for `contents`, `calendar`, `gallery` or `touch`. Ignore anything else. Update the `--show` help text in `app/src/main.cpp` to "Open a page at startup: contents, calendar, gallery or touch."
  - The `overlay.state` "gallery" and "touch" states go. "menu" stays until Task 4.
- Modify: `app/tests/tst_week.qml`
  - Port the `WeekDashboard` cases: `dash.weekOpen` becomes `dash.pages.page === "calendar"`, and `weekIdleMs` becomes `pages.idleMs`, set after creation.
  - The 15-minute default is asserted on `pages.idleMs`.
  - Every assertion and refresh count stays as it is.

**Acceptance Criteria:**
- [ ] All existing `WeekDashboard` tests pass, ported. Refresh counts and visibility assertions are unchanged.
- [ ] New `test_covered_hides_cooking_view`: open the calendar while `d.cooking` is set (`pages.open("calendar")`). `cookingView` and `cookingHome` are hidden and the week layer is visible.
- [ ] New `test_art_tap_opens_gallery_page`: tap `art`, and `pages.page === "gallery"` with one refresh.
- [ ] The dashboard screenshot baseline is still identical.
- [ ] Low battery needs no code: the dashboard Loader goes inactive under it, so `Pages` is destroyed and the page is `""` when it comes back (say so in a comment by the Loader).

**Verify:**
- `cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure` → 100% passed.
- `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical`.
- `--show gallery` and `--show calendar` screenshots open those pages.

**Steps:**

- [ ] **Step 1: Port the tst_week cases and add the two new tests.** Run them to see them fail.
- [ ] **Step 2: Rewire Dashboard and Main** as listed under Files.
- [ ] **Step 3: Run the whole suite and the baseline check.** Run the `--show` screenshots for gallery and calendar and look at them.
- [ ] **Step 4: Commit** with "Dashboard: calendar, gallery and touch test as pages".

```json:metadata
{"files": ["app/qml/Dashboard.qml", "app/qml/Main.qml", "app/src/main.cpp", "app/tests/tst_week.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["WeekDashboard tests pass ported, counts unchanged", "test_covered_hides_cooking_view", "test_art_tap_opens_gallery_page", "baseline identical"], "modelTier": "standard"}
```

---

### Task 3: ContentsPage view

**Goal:** `app/qml/ContentsPage.qml`, the full-screen contents page as the spec lays it out. It's a pure view: values come in as properties and taps go out as signals.

**Files:**
- Create: `app/qml/ContentsPage.qml`, and register it in `app/CMakeLists.txt`
- Test: `app/tests/tst_contents.qml` (new)

**Interfaces:**
```qml
property var sections: []        // [{ key: "cook" | "calendar" | "art" | …, name: "Cook" }], in order
property var battery: null       // { known, level, charging } or null
property var lastMessageAt       // Date (house time) or undefined
property bool online: false
property string info: ""         // the old menu's info line
signal sectionTapped(string key)
signal action(string name)       // "refresh" | "clean" | "rotate" | "exit"
signal touchTestRequested()
signal closed()
```

**Layout (spec values, design px):**
- **Paper:** paper white, full canvas.
- **Title:** "Contents", serif Bold `Theme.h2`, its capitals' top on y 16 (use `Theme.capTop` with `Theme.serifCap`, as other serif titles do), at x 16.
- **✕:** `IconButton` `objectName: "close"`, `iconName: "close-grey"`. Its x is placed as `WeekView`'s close. Its y is centred on the title's capitals.
- **List:** x 16 to 517.4, from y 84. Rows are 54 tall and each whole row is a tap target (`objectName: "row" + i`).
  - The name is serif Bold 24, vertically centred.
  - A `Theme.grey` › glyph, 18 px, sits at the right edge.
  - A `Theme.track` rule `Theme.stroke` thick lies above each row and under the last.
- **Paging:** 8 rows a page; it always opens on page 1.
  - With more than 8 rows, a `Pager` (`objectName: "pager"`) sits at the list's bottom right. Place it as `RecipeCard`'s method pager: `y: height - inkBottom`, with its right glyph about level with the list's right edge.
- **Tablet column:** x 549.3, width 234.7.
  - A rule level with the list's first rule.
  - `SectionLabel` "TABLET" (`objectName: "tabletLabel"`) 14 below the rule. A long-press (800 ms) on it emits `touchTestRequested`.
  - Rows, sans 16 (`Theme.text`), with the label in grey and the value in ink at x + 76:
    - "Battery": "60%" or "60%, charging", and no row when the battery is unknown or null.
    - "Updated": `Fmt.clockAmPm` of `lastMessageAt`'s "HH:MM" ("2:46 pm"), or "Never".
    - "Connection": "Connected" or "Not connected".
  - 20 below the rows, full-width `TextButton`s 8 apart: Refresh data, Clean screen, Rotate 180° and Exit to reMarkable. They emit `action("refresh" | "clean" | "rotate" | "exit")`.
  - The info line, sans 14 grey (`Theme.label`), with its bottom at y 584.

**Acceptance Criteria:**
- [ ] With three sections, three rows appear with their names in order and no pager. Tapping row 1 emits `sectionTapped("calendar")` (for the list cook, calendar, art).
- [ ] With 9 sections there are 2 pages and the pager is visible. A turn shows row 9 alone. The view is created on page 1.
- [ ] Each button emits its action. The ✕ emits `closed`. An 800 ms press on TABLET emits `touchTestRequested`, and a short tap doesn't.
- [ ] Geometry tests:
  - the first row's top rule is at y `Theme.px(84)`;
  - rows are `Theme.px(54)` apart;
  - the list's width ends at x `Theme.px(517.4)`;
  - the tablet column's x is `Theme.px(549.3)`;
  - nothing of the page except the pager's tap area extends below `Theme.px(584)`.
- [ ] `test_missing_values`: with `battery: null`, `lastMessageAt: undefined` and `online: false`, there is no Battery row, Updated shows "Never", Connection shows "Not connected", and there are no warnings (`failOnWarning`).

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure` → 100% passed, with the `Contents::` cases listed.

**Steps:**

- [ ] **Step 1: Write the failing tests** in `app/tests/tst_contents.qml`. Tests:
  - `test_rows_and_taps`
  - `test_pages_of_eight`
  - `test_buttons_and_close`
  - `test_long_press_tablet`
  - `test_geometry`
  - `test_battery_rows` ("60%", "60%, charging")
  - `test_missing_values`
- [ ] **Step 2: Implement `ContentsPage.qml`.** Reuse `IconButton`, `Pager`, `SectionLabel`, `TextButton`, `Txt` and `Icon` (if the › is an icon; otherwise use a `Txt` glyph). Copy the title and close placement from `WeekView.qml`/`RecipePicker.qml`, which have the same structure.
- [ ] **Step 3: Run the suite.** Render the page in isolation, either with a quick `--show contents` once Task 4 is in, or with a throwaway `grabImage`. Compare it to `docs/superpowers/specs/assets/2026-11-30-contents-page-1.png`.
- [ ] **Step 4: Commit** with "ContentsPage: the contents page view".

```json:metadata
{"files": ["app/qml/ContentsPage.qml", "app/tests/tst_contents.qml", "app/CMakeLists.txt"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure", "acceptanceCriteria": ["rows in order, tap emits key, no pager at 3", "9 sections: 2 pages, pager, opens on page 1", "buttons emit actions, close emits closed, 800ms TABLET press emits touchTestRequested", "geometry values from spec", "missing values: no Battery row, Never, Not connected, no warnings"], "modelTier": "standard"}
```

---

### Task 4: Contents wired in; the system menu goes

**Goal:** Tapping the battery opens the contents page from the dashboard, the cooking view and the calendar. Its rows and buttons work, and the system menu and its long-presses are removed.

**Files:**
- Modify: `app/qml/Dashboard.qml`
  - New inputs: `property var battery: null`, `property string info: ""`, `property int artCount: 0`, and `signal menuAction(string name)`.
  - A contents layer (`objectName: "contentsLayer"`) is visible while `pages.page === "contents"`. It holds a `MouseArea` whose `onPressed` calls `pages.touched()`, and a `Loader` of `ContentsPage`.
    - The Loader is active only while open, so the page reads its values once at creation. Assign `sections`, `battery`, `lastMessageAt` and `online` in `onLoaded` as plain values, not bindings, so pushes don't change them.
    - `sections`: Cook when an `actions` card has a button with `kind: "cook"`; Calendar when `d.calendar.days` is non-empty; Art when `artCount > 0`.
    - Its `sectionTapped`:
      - "cook": `pages.cookFromContents = true; nav.cook()`. If cooking still isn't shown, clear the flag. Then `pages.close()` unless `cooking` already closed it. If cooking is already shown, just `pages.close()`.
      - "calendar": `pages.open("calendar", "contents")`.
      - "art": `pages.open("gallery", "contents")`.
    - `action` re-emits as `menuAction(name)`, `touchTestRequested` calls `pages.open("touch", "contents")`, and `closed` calls `pages.close()`.
  - A battery tap area (`objectName: "batteryTap"`), declared last so it's on top.
    - It is `Theme.px(44)` × `Theme.px(44)`, centred across the canvas, with its bottom on the canvas bottom.
    - It is enabled while the page is `""` or `"calendar"`, and `onClicked: pages.open("contents")`.
  - `Masthead` and `CookingView` lose `menuRequested` and their long-press `MouseArea`s. Delete the `pressAndHold` handlers and the signal, and drop `Dashboard.menuRequested`.
- Modify: `app/qml/Masthead.qml`, `app/qml/CookingView.qml` (as above).
- Modify: `app/qml/Main.qml`
  - Pass `battery: win.battery`, `info: <the existing info string>` and `artCount: win.artItems.length` to the Dashboard.
  - `onMenuAction: name => win.handleMenu(name)`.
  - In `handleMenu`, `overlay.state = ""` becomes `pages.close()` (where pages comes from `dashLoader.item`). Drop the "touch" branch.
  - Remove the menu Loader and the `"menu"` state.
- Delete: `app/qml/SystemMenu.qml` (and its CMake entry); `app/qml/Sheet.qml` only if nothing else uses it.
- Modify: `app/tests/tst_header.qml`
  - Delete `test_long_press_opens_the_menu`.
  - Add `test_long_press_does_nothing`: an 800 ms press on the masthead emits nothing and raises no warning.
- Test: add to `app/tests/tst_week.qml` (it has the Dashboard harness), or to a new `app/tests/tst_contents_nav.qml` using the same `dashC`/`dashData` helpers. Tests:
  - `test_battery_tap_opens_contents`: one refresh, with `from` set to `"dashboard"`.
  - `test_battery_tap_from_cooking_and_calendar`: it works in both, and the calendar → contents switch is one refresh.
  - `test_battery_tap_spares_neighbours`: taps at the actions card's and the car card's points nearest the area, and at column 2's bottom in the cooking view, still reach their own targets.
  - `test_sections_shown`: Cook, Calendar and Art present or absent by the rules above.
  - `test_calendar_row_from_contents`: `page === "calendar"` and `from === "contents"`.
  - `test_cook_row_opens_picker`: the stub `actions` receives `cooking.picker`, contents closes, and the cooking view shows.
  - `test_cook_row_twice_sends_once`
  - `test_contents_over_cooking_then_cooking_closes`
  - `test_values_frozen_while_open`
  - `test_buttons_reach_menuAction`

**Acceptance Criteria:**
- [ ] All of the tests listed above pass.
- [ ] No `SystemMenu`, `menuRequested` or `pressAndHold` remains in `Masthead.qml`, `CookingView.qml`, `Dashboard.qml` or `Main.qml`. Check with grep.
- [ ] `--show contents` renders the contents page (screenshot), and the dashboard baseline is still identical.

**Verify:**
- `cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure` → 100% passed.
- Run the baseline diff from Task 2 → `identical`.
- `grep -n "SystemMenu\|menuRequested\|pressAndHold" app/qml/Masthead.qml app/qml/CookingView.qml app/qml/Dashboard.qml app/qml/Main.qml` → no output.

**Steps:**

- [ ] **Step 1: Write the failing tests** listed above.
- [ ] **Step 2: Wire Dashboard, Main, Masthead and CookingView. Remove the menu.**
- [ ] **Step 3: Run the suite and the baseline check, and render `--show contents`.**
- [ ] **Step 4: Commit** with "Contents page: battery tap opens it; system menu removed".

```json:metadata
{"files": ["app/qml/Dashboard.qml", "app/qml/Main.qml", "app/qml/Masthead.qml", "app/qml/CookingView.qml", "app/qml/SystemMenu.qml", "app/CMakeLists.txt", "app/tests/tst_header.qml", "app/tests/tst_week.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop --output-on-failure", "acceptanceCriteria": ["battery tap opens contents from dashboard, cooking, calendar", "neighbouring taps unaffected", "section rows: cook/calendar/art rules and actions", "cook row twice sends once", "contents over cooking survives cooking closing", "values frozen while open", "buttons reach handleMenu", "menu and long-presses removed", "--show contents renders; baseline identical"], "modelTier": "standard"}
```

---

### Task 5: Cooking ✕ while offline

**Goal:** While the add-on is unreachable, the cooking view's ✕ shows the dashboard locally instead of failing with "Close failed". A later push that still has cooking shows it again.

**Files:**
- Modify: `app/qml/CookingNav.qml`
  - Add `property bool dismissed: false`. While it's true, `shown` is `null`.
  - Add `function dismiss()`, which sets it and clears any pending request.
  - `onCookingChanged` clears `dismissed`: any push re-decides what shows.
- Modify: `app/qml/Dashboard.qml`: `onCloseRequested: dash.online ? nav.close() : nav.dismiss()`.
- Test: `app/tests/tst_cooking.qml`. Tests:
  - `test_offline_close_shows_dashboard`: no `send` call and no failure row.
  - `test_push_after_offline_close_shows_cooking_again`.
  - `test_online_close_unchanged`: it still sends `cooking.close`.

**Acceptance Criteria:**
- [ ] With `online: false`, tapping the cooking view's ✕ hides it immediately, sends nothing, and adds no "Close failed" row.
- [ ] A later push with `cooking` set shows the cooking view again.
- [ ] Online behaviour is unchanged, and all existing `tst_cooking` cases pass.

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure` → 100% passed.

**Steps:**

- [ ] **Step 1: Write the three failing tests,** using `tst_cooking.qml`'s existing harness and stub actions.
- [ ] **Step 2: Implement `dismiss()`** and the Dashboard switch.
- [ ] **Step 3: Run the suite.**
- [ ] **Step 4: Commit** with "Cooking: ✕ shows the dashboard while offline".

```json:metadata
{"files": ["app/qml/CookingNav.qml", "app/qml/Dashboard.qml", "app/tests/tst_cooking.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop -R qml --output-on-failure", "acceptanceCriteria": ["offline close hides cooking, sends nothing, no failure row", "later push with cooking shows it again", "online close unchanged"], "modelTier": "standard"}
```

---

### Task 6: Docs

**Goal:** DESIGN.md describes the contents page, the page model and the battery tap, and no longer describes the system menu or the long-presses.

**Files:**
- Modify: `DESIGN.md`
  - The Header and cooking-time entries: remove "Long-press … opens the system menu".
  - Add a "Contents page" section with the spec's layout values, the sections rules and the tablet panel.
  - Add "Pages" rules (idle 15 min, a finished timer and cooking close any page, ✕ to the dashboard, the battery tap and where it works).
  - The gallery now closes after 15 minutes idle.
- Modify: `app/qml/Dashboard.qml`'s header comment (lines 22-26) so it describes pages rather than "the calendar view" alone.

**Acceptance Criteria:**
- [ ] `grep -n "system menu\|Long-press" DESIGN.md` shows no stale mention of the menu. Long-press for the recipe card's shopping list stays.
- [ ] DESIGN.md's contents section matches the values in Task 3.

**Verify:** `grep -n "system menu" DESIGN.md app/qml/*.qml` → no output.

**Steps:**

- [ ] **Step 1: Edit DESIGN.md and the comment.**
- [ ] **Step 2: Commit** with "DESIGN: contents page and pages".

```json:metadata
{"files": ["DESIGN.md", "app/qml/Dashboard.qml"], "verifyCommand": "grep -n \"system menu\" DESIGN.md app/qml/*.qml", "acceptanceCriteria": ["no stale system-menu or long-press-menu mentions", "contents section matches Task 3 values"], "modelTier": "mechanical"}
```

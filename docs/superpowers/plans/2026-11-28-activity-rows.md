# Activity panel as rows — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rebuild the activity panel (column 3's timers and media) as the agreed stack of timer and player rows, with the add-on changes it needs, then put it on the user's Home Assistant and reMarkable.

**Architecture:** The add-on keeps sending the contract's `activity` piece; it changes the unnamed-timer name, the timer order, the timer actions (pause/resume instead of +1 min) and renders covers at one size. The app replaces `TimerView`/`MediaView` and the panel's shape logic with two fixed-height row components and a simple stacking rule, reusing the panel's pending/confirm machinery.

**Tech Stack:** Python 3.14 add-on (aiohttp, Pillow, pytest), Qt 6 Quick app (QML, QtQuickTest), SVG icons from `tools/make_icons.py`.

**Spec:** `docs/superpowers/specs/2026-11-27-activity-panel-design.md`, section **"Redesign: rows"** (binding; it supersedes "What the panel shows" and "Layout" in the same file). Visual references: `docs/superpowers/specs/assets/2026-11-28-activity-rows.png` (Set AC, the middle frame is the agreed pause gap) and `…-finished-row.png` (Set O: the inverted finished row with the half-gap; its pause icon and countdown are older).

## Global Constraints

- All sizes are design px through `Theme.px(v)`; 1 design px = 2.34 screen px. Panel = column 3, `dash.col3` (234.7) wide, `dash.topBottom - dash.summaryTop` (324.6) tall.
- Rows: left/right inset `Theme.px(4)`; timer row `Theme.px(92)` tall, player row `Theme.px(108)`; rows `Theme.px(16)` apart; "+k more" line `Theme.px(12)` under the last row, sans 16 grey (`Txt`, `Theme.grey`); a row is shown only whole; room for the "+k more" line is reserved only when rows remain.
- Type: title = `SectionLabel` (sans caps 14, grey; `Theme.paper` when inverted). Big countdown = `Theme.serifTime`, `Font.ExtraBold`, `Theme.h1` (80), letter-spacing `-Theme.px(1)`. "min" = `Theme.serif`, `Font.Bold`, `Theme.h2` (36), ~`Theme.px(10)` after the number, capitals level with the digit tops (`Theme.capTop` with `Theme.timeCap` / `Theme.serifCap`). Hours line = 36 px: numbers `serifTime` ExtraBold, "hr"/"min" `serif` Bold, word spaces ~`Theme.px(9)`, tops at the same level as the big digits' tops, from the left inset. Song title `Theme.serif` `Font.Medium` 16; artist sans 16 `Theme.grey`.
- Countdown words (exact): minutes left = `Fmt.minutesLeft(ms)` (ceil, min 1) for running, from `remaining` for paused, `0` for finished. `≤ 90` → big number + "min". `91..599` → "H hr M min", or "H hr" when M = 0. `≥ 600` → `ceil(minutes / 60)` + " hr" ("11 hr" for 645).
- Title: `<BASE> TIMER`; BASE = name with a trailing `timer` removed (`/\s*timer\s*$/i`), trimmed, upper-cased; BASE is elided (`Qt.ElideRight`) to the row width minus 2 insets minus the advance of `" TIMER"`. A name that is only "timer" gives `"TIMER"`.
- Icons: bare (no circles), `Icon` at `Theme.px(24)`, each centred in a `Theme.px(54)` × `Theme.px(44)` tap area. Timer: two areas flush right (first at `width - Theme.px(108)`), the areas' top at `digitBaseline - Theme.px(31)` (pause glyph bottom, unit 21 of 24, on the digits' baseline) — the same y on every timer row, whichever countdown form. Player: three areas from `x = inset - Theme.px(9)` on a `Theme.px(54)` step, top `Theme.px(41.6)` below the song title's line-box top.
- Cover: `Theme.px(67)` square, right-aligned at the inset, top at the song title's capital top; the add-on renders it at 157 px (`media/<key>-row.png?v=<rev>`); no cover (or a cover that fails to load) → nothing drawn, nothing moves. Title/artist elide `Theme.px(8)` before the cover, or at the right inset without one.
- Finished row: `Theme.ink` fill, `Theme.paper` text and `x-white`; the fill extends `Theme.px(8)` above when a row is above and `Theme.px(8)` below when a row or the "+k more" line follows, never beyond the panel's top or bottom. The pause slot is empty. Tap anywhere on it → `timer.dismiss`.
- Taps: running/paused timer — pause → `timer.pause`, play → `timer.resume`, × → `timer.cancel`, anywhere else on the row → pause/resume as the button would. Player — `media.previous` / `media.play_pause` / `media.next`. Actions carry `{action, entity, timer}` for timers (the timer's id travels as `timer`: `DataSource::send` overwrites `id`) and `{action, entity}` for players.
- Order is the add-on's: timers by completion time ascending (finished by `ended_at`, running by `finishes_at`, paused as `now + remaining`), then players most recent first; the app keeps the order it is given.
- E-ink: nothing redraws between clock minutes; the countdown changes only on `now` (the minute tick). Keep `policy.refreshSoon()` when the last finished timer goes.
- Never print or log tokens; never push (no git remote). Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

**User decisions (already made):**
- "keep the title (or <x min> TIMER if no title was set)"; expand to "PASTA TIMER / LAUNDRY TIMER"; "ellipse long names for timers/devices/artists/song titles", keeping the "TIMER" ending.
- Big number + "min" in H1/H2; "any timer <= 90 min remaining switches to the minutes only format"; above that "1 hr 30 min" all at 36 px ("the all small one looks too much like a time" — so words, not h:mm); from 10 hours whole hours (agreed with the rest of the mock).
- Delete the "done" text; no "paused" text; no "+1 min".
- Timer buttons: bare pause and ×, "Middle alignment is right here, as if they were circular buttons just with no circle"; "Tapping anywhere else than that x will implicitly pause the timer."
- × at a stroke "half way between" 2 and 4.5 (3.25), "as tall as the pause icon"; pause "a smidge less bold" (3-unit bars), bars "a tiny bit further apart" — "I agree on 4" (ink gap 4).
- Finished: "stays in the same place, same format, and inverts"; "half the padding between the timer and the next row should also invert".
- Media: device name title; title/artist in the artwork caption fonts; "bare 24px icons for media", spread to the action card's 54 px tap width; cover "back to the right side", aligned to the title's capitals and the icons' bottoms; "If there is no album art then show nothing".
- No collapsed views; overflow shows "+k more" like the Home card; "Timers are ordered by completion timestamp".
- Deploy "against my spotify so we can see it on the remarkable" (`media_player.spotify_dan`).

## Review Focus

1. **The 90-minute boundary on a minute tick** (91 → 90 left): the row switches from the small hours line to the big number without its icons or height moving. Test in Task 3.
2. **A running timer with no `finishesAt`** (null from Home Assistant): no crash, no "NaN"; the title and icons show, the countdown is blank. Test in Task 3.
3. **A timer named just "timer" or "Timer"**: title "TIMER", not " TIMER" or "TIMER TIMER". Test in Task 3.
4. **A second tap on pause while the first is pending**: one `timer.pause` sent; the second tap is ignored until the add-on confirms or it reverts. Test in Task 4.
5. **A player with no title, no artist, or a cover that fails to load** (TV inputs, radio): blank lines, no broken image, nothing moves. Test in Task 3 (title/artist) and Task 3 (cover `Image.Error` → hidden).

---

### Task 1: Add-on — timer names, order, pause/resume, one cover size

**Goal:** The add-on sends the unnamed-timer length in countdown words, orders timers by completion time, accepts `timer.pause`/`timer.resume` instead of `timer.add`, and renders covers once at 157 px as `media/<key>-row.png`.

**Files:**
- Modify: `addon/inkdash_bridge/sources/activity.py` (`_timer_name`, `_timers` sort)
- Modify: `addon/inkdash_bridge/actions.py` (`ACTIONS`, the timer service table)
- Modify: `addon/inkdash_bridge/covers.py` (`SIZES`)
- Modify: `addon/inkdash_bridge/server.py` (the `/media/{key}-{kind}.png` route's kinds)
- Test: `addon/tests/test_activity.py`, `addon/tests/test_actions.py`, `addon/tests/test_covers.py`, `addon/tests/test_server.py`
- Docs: `addon/DOCS.md` ("Timers and media", covers line), `DATA-PLAN.md` (Activity: covers at 157 px `row`, actions list), `README.md` (contract row for `activity`: `media/<key>-row.png`)

**Acceptance Criteria:**
- [ ] `_timer_name` for an unnamed timer returns `"30 sec"` (30 s), `"10 min"` (600 s), `"90 min"` (5400 s), `"1 hr 31 min"` (5460 s), `"2 hr"` (7200 s); a named timer keeps its name.
- [ ] `activity_piece` lists finished timers oldest-finished first, then running/paused by when they'd finish (paused = now + remaining).
- [ ] `timer.pause` → `timer_list.pause_timer`, `timer.resume` → `timer_list.unpause_timer`, both with `{timer_id}`; `timer.add` is rejected as an unknown action.
- [ ] `CoverStore` writes and serves only kind `row` at 157 × 157; `/media/<key>-row.png` serves it; `-full`/`-strip` give 404.
- [ ] Docs describe the new names, actions and cover kind; nothing mentions "+1 min", `-full`/`-strip` covers or the music icon.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests**

```python
# test_activity.py
@pytest.mark.parametrize("seconds,words", [(30, "30 sec"), (600, "10 min"), (5400, "90 min"),
                                           (5460, "1 hr 31 min"), (7200, "2 hr")])
def test_unnamed_timer_is_named_by_its_length(seconds, words): ...   # status active, name None, created_duration=seconds → item["name"] == words

def test_timers_ordered_by_completion_time():
    # finished A ended 10 min ago, finished B ended 2 min ago, active C finishes in 30 min,
    # paused D with 300 s remaining → names in order A, B, D, C

# test_actions.py
def test_timer_pause_and_resume_call_timer_list(): ...   # service calls ("timer_list", "pause_timer", {"timer_id": "t1", ...entity target as for cancel})
def test_timer_add_is_no_longer_an_action(): ...         # rejected like any unknown action

# test_covers.py / test_server.py
def test_cover_rendered_once_at_157(): ...               # SIZES == {"row": 157}; written file is 157×157 greyscale
def test_media_route_serves_row_only(): ...              # -row.png 200, -full.png and -strip.png 404
```

Adapt existing tests that use `full`/`strip`, `timer.add`, the `"10-minute timer"` fallback or finished-newest-first order to the new behaviour rather than deleting their coverage.

- [ ] **Step 2: Run them — expect failures** (`addon/.venv/bin/pytest -q addon/tests -W error`).

- [ ] **Step 3: Implement**
  - `_timer_name(timer)`: name if non-empty, else `_length_words(seconds)`: `< 60` → `f"{round(s)} sec"`; minutes `m = round(s / 60)`; `m <= 90` → `f"{m} min"`; else `h, r = divmod(m, 60)` → `f"{h} hr"` or `f"{h} hr {r} min"`. Missing length → `"Timer"` (as now).
  - `_timers`: sort finished ascending by `(ended or now)`, then running/paused ascending as today; finished first.
  - `actions.py`: `ACTIONS` drops `timer.add`, adds `timer.pause`, `timer.resume`; the service table maps them to `("pause_timer", {})` and `("unpause_timer", {})`.
  - `covers.py`: `SIZES = {"row": 157}`; `server.py` route `{kind:row}`.

- [ ] **Step 4: Run tests — all pass.**

- [ ] **Step 5: Docs, then commit**

```bash
git add addon/inkdash_bridge addon/tests addon/DOCS.md DATA-PLAN.md README.md
git commit -m "Add-on: activity rows — length names, completion order, pause/resume, 157 px covers"
```

```json:metadata
{"files": ["addon/inkdash_bridge/sources/activity.py", "addon/inkdash_bridge/actions.py", "addon/inkdash_bridge/covers.py", "addon/inkdash_bridge/server.py", "addon/tests/test_activity.py", "addon/tests/test_actions.py", "addon/tests/test_covers.py", "addon/tests/test_server.py", "addon/DOCS.md", "DATA-PLAN.md", "README.md"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["unnamed timer names: 30 sec, 10 min, 90 min, 1 hr 31 min, 2 hr", "finished oldest first, then running/paused by finish", "timer.pause/resume map to pause_timer/unpause_timer; timer.add rejected", "covers only kind row at 157 px; full/strip 404", "docs updated"], "modelTier": "standard"}
```

---

### Task 2: Icons — the bare × and the new pause

**Goal:** `tools/make_icons.py` draws the agreed × (with a white variant) and pause, and `assets/icons/` is regenerated. (The music icon goes in Task 4, with the view that uses it.)

**Files:**
- Modify: `tools/make_icons.py` (`UI`: `pause`, new `x`)
- Regenerate: `assets/icons/*.svg` (`python3 tools/make_icons.py`)

**Acceptance Criteria:**
- [ ] `assets/icons/x.svg` and `x-white.svg`: one path `M4.625 4.625 19.375 19.375M19.375 4.625 4.625 19.375`, `stroke-width="3.25"` on the path (the generator's root keeps 2), round caps.
- [ ] `assets/icons/pause.svg` (and its `-white`/`-grey`): rects `x="6"` and `x="15"`, `width="3"`, `y="4"`, `height="16"`, `rx="1"`, filled.
- [ ] The app still builds and all app tests pass.

**Verify:** `python3 tools/make_icons.py && cmake --build build-desktop && ctest --test-dir build-desktop` → all pass

**Steps:**

- [ ] **Step 1:** Edit `UI`: `"pause": ('<rect x="6" y="4" width="3" height="16" rx="1" fill="#000000"/><rect x="15" y="4" width="3" height="16" rx="1" fill="#000000"/>', ["white", "grey"])`; `"x": ('<path d="M4.625 4.625 19.375 19.375M19.375 4.625 4.625 19.375" stroke-width="3.25"/>', ["white"])`.
- [ ] **Step 2:** Run the generator; check the three SVGs' text as above; build.
- [ ] **Step 3: Commit**

```bash
git add tools/make_icons.py assets/icons
git commit -m "Icons: bare × (3.25 stroke), pause bars 4 apart"
```

```json:metadata
{"files": ["tools/make_icons.py", "assets/icons/"], "verifyCommand": "python3 tools/make_icons.py && cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["x.svg/x-white.svg geometry and 3.25 stroke", "pause rects x=6/15 width 3", "app builds and tests pass"], "modelTier": "mechanical"}
```

---

### Task 3: App — the timer row and the player row

**Goal:** Two new fixed-height components, `TimerRow.qml` and `MediaRow.qml`, draw one timer and one player exactly as the spec's "Redesign: rows" says, with `Fmt` helpers for the countdown and the title. The old `TimerView`/`MediaView` stay until Task 4 switches the panel over.

**Files:**
- Create: `app/qml/TimerRow.qml`, `app/qml/MediaRow.qml`
- Modify: `app/qml/Fmt.js` (add `countdown`, `timerTitleBase`)
- Modify: `app/CMakeLists.txt` only if QML files are listed by name
- Test: `app/tests/tst_activity.qml` (new `TestCase { name: "Rows" }`; the existing `Activity` TestCase keeps passing)

**Interfaces (Task 4 relies on these):**
- `Fmt.countdown(minutes)` → `{ big: "40" }` when `minutes <= 90`; else `{ parts: ["1","hr","31","min"] }`, `["2","hr"]`, or for `>= 600` `[String(Math.ceil(minutes/60)),"hr"]`. `minutes === null` → `{}` (blank).
- `Fmt.timerTitleBase(name)` → upper-cased name without a trailing "timer".
- `TimerRow { required property var t; property real extTop; property real extBottom; signal action(string name) }` with `t = { key, name, status: "active"|"paused"|"finished", minutes: int|null, removing: bool }`; height `Theme.px(92)`. objectNames: `timerTitle` (the label), `timerNumber`, `timerUnit`, `timerHours` (the small line's container), `pauseButton` (has `iconName`), `cancelButton`, `finishedFill`.
- `MediaRow { required property var m; signal action(string name) }` with `m = { entity, player, title, artist, playing, canPrevious, canNext, cover }` (`cover` = resolved URL string or `""`); height `Theme.px(108)`. objectNames: `mediaTitle`, `mediaArtist`, `cover`, `previousButton`, `playPauseButton` (has `iconName`), `nextButton`.

**Acceptance Criteria:**
- [ ] Countdown words and forms exactly as Global Constraints (≤ 90 big, 91–599 "H hr M min"/"H hr", ≥ 600 ceil hours).
- [ ] Title rules (suffix, no doubling, "TIMER" alone, elision keeps " TIMER").
- [ ] Icons, tap areas, cover and alignment as Global Constraints; the icon row's y is identical for the big and small countdown forms.
- [ ] Finished: fill visible with `extTop`/`extBottom`, "0" "min", pause hidden, `x-white`, any tap → `action("timer.dismiss")`.
- [ ] Running: pause → `timer.pause`, × → `timer.cancel`, tap elsewhere → `timer.pause`; paused: play icon, play or elsewhere → `timer.resume`; `removing` → no taps.
- [ ] Player: skip buttons hidden when unsupported (slot kept), play icon when not playing, elided title/artist, no cover → nothing, cover `Image.Error` → hidden.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** (in a new `TestCase { name: "Rows" }`, creating rows with `createTemporaryObject` at `width: Theme.px(234.7)`):

```qml
function test_countdown_words() {
    compare(Fmt.countdown(40), { big: "40" });
    compare(Fmt.countdown(90), { big: "90" });
    compare(Fmt.countdown(91).parts, ["1", "hr", "31", "min"]);
    compare(Fmt.countdown(120).parts, ["2", "hr"]);
    compare(Fmt.countdown(599).parts, ["9", "hr", "59", "min"]);
    compare(Fmt.countdown(645).parts, ["11", "hr"]);
}
function test_title_base() {
    compare(Fmt.timerTitleBase("Pasta"), "PASTA");
    compare(Fmt.timerTitleBase("Pasta timer"), "PASTA");
    compare(Fmt.timerTitleBase("Timer"), "");
    compare(Fmt.timerTitleBase("10 min"), "10 MIN");
}
function test_timer_title() { /* "Pasta" → find(r,"timerTitle").text === "PASTA TIMER"; "Timer" → "TIMER";
    "Bread dough proofing for the long weekend" → text ends with " TIMER", contains "…", fits the row width */ }
function test_big_and_small_forms_keep_the_icons_still() { /* minutes 91 then 90 on the same row: timerHours visible → timerNumber visible;
    pauseButton.y and cancelButton.y unchanged; row height unchanged */ }
function test_null_minutes_shows_title_and_icons() { /* minutes null: no "NaN"/"undefined" in texts(); pauseButton visible */ }
function test_running_taps() { /* pause → "timer.pause"; × → "timer.cancel"; tap at (Theme.px(20), Theme.px(60)) → "timer.pause" */ }
function test_paused_shows_play_and_taps_resume() { /* iconName "play"; tap → "timer.resume" */ }
function test_finished_row() { /* finishedFill visible, y === -Theme.px(8) with extTop 8, height === row + 16; texts contain "0","min";
    pauseButton not visible; tap anywhere → "timer.dismiss" */ }
function test_removing_ignores_taps() { /* removing: true → no action emitted */ }
function test_player_row() { /* title/artist texts; long title elided before the cover; canPrevious false → previousButton not visible,
    playPauseButton.x unchanged; playing false → iconName "play"; cover "" → cover not visible */ }
function test_player_without_title_or_artist() { /* title "", artist "" → no crash, row height 108 */ }
function test_cover_load_error_hides_it() { /* cover "file:///nonexistent.png" → cover not visible once status is Image.Error */ }
```

- [ ] **Step 2: Run — expect failures.**
- [ ] **Step 3: Implement** `Fmt.countdown`, `Fmt.timerTitleBase`, `TimerRow.qml`, `MediaRow.qml` per Global Constraints (reuse `Txt`, `SectionLabel`, `Icon`, `Theme.capTop`, `Theme.baselineIn`). The small hours line is a row of `Txt` items alternating number/word fonts.
- [ ] **Step 4: Run — the `Rows` TestCase and all app tests pass.** Render a quick offscreen screenshot of a finished + running + hours + player stack (a throwaway test or `grabImage`) and compare it by eye with `docs/superpowers/specs/assets/2026-11-28-activity-rows.png`; attach the PNG path in the report.
- [ ] **Step 5: Commit**

```bash
git add app/qml/TimerRow.qml app/qml/MediaRow.qml app/qml/Fmt.js app/tests/tst_activity.qml
git commit -m "App: timer and player rows"
```

```json:metadata
{"files": ["app/qml/TimerRow.qml", "app/qml/MediaRow.qml", "app/qml/Fmt.js", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["countdown words and forms", "title rules incl. elision keeping TIMER", "icons/tap areas/cover alignment; icon row y same for both forms", "finished row fill with half-gap, dismiss on any tap", "running/paused taps", "player row rules incl. missing cover and load error"], "modelTier": "frontier"}
```

---

### Task 4: App — the panel stacks the rows

**Goal:** `ActivityPanel.qml` stacks `TimerRow`s then `MediaRow`s in the add-on's order with the agreed overflow and finished-row extension, and its taps (pause/resume/cancel/dismiss, media) are optimistic with the existing confirm/revert.

**Files:**
- Modify: `app/qml/ActivityPanel.qml` (replace the shape/`heights`/`layout` logic and the `finishedStyle`, `added`/`seen` "+1 min" state; keep `removing`, `pending`, `mstate`, `skipIds`, the confirm `Timer`, `realNow`, `refreshSoon`)
- Modify: `app/qml/Dashboard.qml` only if it passes removed properties
- Delete: `app/qml/TimerView.qml`, `app/qml/MediaView.qml`; `Fmt.doneAt` if nothing else uses it
- Modify: `tools/make_icons.py` (remove `music`), regenerate `assets/icons/`
- Test: `app/tests/tst_activity.qml` (the `Activity` TestCase: rewrite tests that assumed the old shapes; keep the behaviours that still apply)

**Acceptance Criteria:**
- [ ] Layout: rows in given order (timers, then media), `Theme.px(16)` apart from the top; a row shows only if it fits with room left for the "+k more" line when more rows follow; the "+k more" line counts the rest. Two timers + a player: all shown. Three timers: all shown. A timer + two players: one timer, one player, "+1 more". Four timers: two shown, "+2 more".
- [ ] A finished row gets `extTop = Theme.px(8)` unless first, `extBottom = Theme.px(8)` when a row or the more line follows.
- [ ] Pause/resume: the icon and countdown switch at once (paused freezes the minutes; resumed counts from them); one action per tap; a second tap while pending is ignored; settles when the add-on's `status` matches; reverts and emits `failed("Couldn't reach <name>")` on failure or after `confirmTimeoutMs`.
- [ ] Cancel/dismiss: the row stays in place, unchanged and inert, until the add-on drops the timer; reverts on failure/timeout (as today).
- [ ] Media: play/pause optimistic as today; skips send and report failure; cover URL = `actions.resolve("media/<key>-row.png?v=<rev>")`.
- [ ] `policy.refreshSoon()` when the last finished timer goes (as today).
- [ ] `TimerView.qml`, `MediaView.qml` and the music icon are gone; nothing in `app/` references them.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** (in `TestCase { name: "Activity" }`, using the existing `panelC`, `fakeC`, `timer()`, `find`, `texts`, `count` helpers; rows found by objectName `timerRow` / `mediaRow`, the more line by `moreLine`):

```qml
function test_two_timers_and_a_player_fit() { /* count timerRow 2, mediaRow 1, moreLine not visible */ }
function test_three_timers_fit() { /* count timerRow 3 */ }
function test_timer_and_two_players_overflow() { /* timerRow 1, mediaRow 1, moreLine text "+1 more" */ }
function test_four_timers_show_two_and_more() { /* timerRow 2, "+2 more" */ }
function test_order_is_the_add_ons() { /* given [finished B, active A], rows read B then A */ }
function test_finished_row_extends_half_the_gap() { /* finished first of two: extTop 0, extBottom Theme.px(8); finished second: extTop Theme.px(8) */ }
function test_pause_is_optimistic_and_settles() { /* tap pause → sent timer.pause {entity, timer}; icon "play" at once; activity with status paused → pending cleared */ }
function test_second_pause_tap_while_pending_is_ignored() { /* two taps → one sent */ }
function test_pause_reverts_on_failure_and_timeout() { /* actionResult(id,false) → icon back to "pause", failedSpy 1; and unconfirmed after confirmTimeoutMs */ }
function test_resume_from_paused() { /* paused timer: tap → timer.resume */ }
function test_cancel_keeps_the_row_until_confirmed() { /* tap × → sent once; second tap does nothing; row still at the same y; dropped from activity → row gone */ }
function test_finished_tap_dismisses() { /* sent timer.dismiss */ }
function test_cover_address() { /* media cover {key:"spotify_dan", rev:"abc"} → cover source "http://stub/media/spotify_dan-row.png?v=abc" */ }
```

Keep (adapted to the rows) the existing tests for: no activity shows the artwork; countdown changes on the minute; real-time countdown across a DST change; refused send restores at once; tap ignored when actions aren't live; media play/pause optimistic and revert; skip sends and reports failure; refreshSoon after the finished timer clears. Remove tests for behaviour the spec dropped ("+1 min", done time, strips, full player, music icon, "Cancelling…", outline style, H2 long countdown).

- [ ] **Step 2: Run — expect failures.**
- [ ] **Step 3: Implement** the panel: `shownTimers` maps to `TimerRow.t` (minutes from `realNow`, `remaining`, or 0; optimistic status from a `tstate` map like `mstate`), `shownMedia` maps to `MediaRow.m` (cover via `resolve`, kind `row`); a `layout` list `[{kind: "timer"|"media"|"more", item, y, h, extTop, extBottom}]` per Global Constraints; `act(t, action)` handles `timer.pause`/`timer.resume` (optimistic, pending), `timer.cancel`/`timer.dismiss` (removing, pending). Give each delegate `objectName` `timerRow`/`mediaRow`, the more line `moreLine`. Delete `TimerView.qml`, `MediaView.qml` (and `Fmt.doneAt` if unused); remove `music` from `tools/make_icons.py` and regenerate the icons.
- [ ] **Step 4: Run — all app tests pass; baseline unchanged:** `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical`.
- [ ] **Step 5: Commit**

```bash
git add app/qml/ActivityPanel.qml app/qml/Dashboard.qml app/qml/Fmt.js app/tests/tst_activity.qml tools/make_icons.py assets/icons
git rm app/qml/TimerView.qml app/qml/MediaView.qml
git commit -m "App: activity panel stacks timer and player rows"
```

```json:metadata
{"files": ["app/qml/ActivityPanel.qml", "app/qml/Dashboard.qml", "app/qml/TimerView.qml", "app/qml/MediaView.qml", "app/qml/Fmt.js", "tools/make_icons.py", "assets/icons/", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["stacking and overflow cases", "finished row half-gap extension", "pause/resume optimistic with single send, settle, revert", "cancel/dismiss keep the row until confirmed", "media actions and row cover URL", "refreshSoon kept", "old views and music icon removed", "baseline identical"], "modelTier": "standard"}
```

---

### Task 5: Fake data, design doc and a reference render

**Goal:** The desktop fake activity data, `DESIGN.md` and `TODO.md` match the rows, and a rendered screenshot of the panel with real app code is saved for the user.

**Files:**
- Modify: `data/fake-activity.json` (a finished timer, a running "Laundry" at 40 min, an unnamed running timer > 90 min, one player with cover `{key: "cover-a", ...}` — match its existing shape)
- Create: `data/media/cover-a-row.png` (157 × 157, from `cover-a-full.png`, greyscale); Delete: `data/media/cover-a-full.png`, `cover-a-strip.png`
- Modify: `DESIGN.md` (the activity panel bullets: rows, countdown forms, icons, finished row, overflow), `TODO.md` (drop done items; keep "player screen on cover tap", phone timers, `timer.*` helpers, starting timers, smaller pushes, EV unlocked)

**Acceptance Criteria:**
- [ ] `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --source data/fake-activity.json --freeze-clock --screenshot out/activity.png` (use the app's actual option for a data file; check `--help`) renders the panel with the cover and no warnings about missing files.
- [ ] `DESIGN.md` describes the rows as the spec's "Redesign: rows" (no strips, full player, music icon, done time, "+1 min").
- [ ] Baseline still `identical`.

**Verify:** `ctest --test-dir build-desktop && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → pass / `identical`; `out/activity.png` exists.

**Steps:**
- [ ] **Step 1:** Update the fake data and cover; render `out/activity.png`; look at it next to the reference PNG.
- [ ] **Step 2:** Update `DESIGN.md` and `TODO.md`.
- [ ] **Step 3: Commit**

```bash
git add data DESIGN.md TODO.md
git commit -m "Docs and fake data: activity rows"
```

```json:metadata
{"files": ["data/fake-activity.json", "data/media/", "DESIGN.md", "TODO.md"], "verifyCommand": "ctest --test-dir build-desktop", "acceptanceCriteria": ["fake activity renders with the row cover", "DESIGN.md matches the rows", "baseline identical"], "modelTier": "mechanical"}
```

---

### Task 6: Deploy to Home Assistant and the reMarkable (controller, not a subagent)

**Goal:** The user's Home Assistant runs the new add-on and the reMarkable runs the new app, showing `media_player.spotify_dan` in the panel while Spotify plays.

**Files:** none (deployment).

**Acceptance Criteria:**
- [ ] `ssh root@192.168.86.31 'ha apps rebuild local_inkdash'` succeeds and `ha apps logs local_inkdash` shows it serving with no tracebacks (read logs without printing tokens).
- [ ] `/media/spotify_dan-row.png` is fetched by the tablet (add-on log or a 200 from the tablet's request) while Spotify plays.
- [ ] The tablet runs the new build; the user sees the player row (and can tap pause/next) on the reMarkable.

**Verify:** add-on logs clean; the user confirms on the tablet.

**Steps:**
- [ ] **Step 1:** Full suites green on the branch (Tasks 1–5).
- [ ] **Step 2:** `scripts/addon-bundle.sh root@192.168.86.31` then `ssh root@192.168.86.31 'ha apps rebuild local_inkdash'`; check `ha apps logs local_inkdash | tail -50`.
- [ ] **Step 3:** `scripts/build-rm2.sh`; on the tablet `systemctl mask --runtime xochitl.service` (never stop xochitl while it is starting), stop inkdash, `RM_HOST=root@192.168.86.79 scripts/deploy.sh`, `systemctl unmask --runtime xochitl.service`, start inkdash.
- [ ] **Step 4:** Ask the user to play Spotify and look at the tablet; fix what they report.

```json:metadata
{"files": [], "verifyCommand": "ssh root@192.168.86.31 'ha apps logs local_inkdash' | tail -50", "acceptanceCriteria": ["add-on rebuilt and serving", "row cover fetched", "tablet runs the new build; user sees the player row"], "modelTier": "standard", "controllerOnly": true}
```

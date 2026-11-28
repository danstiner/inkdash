# Hero media player — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When only one player is active (no timers) and it has a cover, the activity panel shows a large "hero" player (label, 209 px cover, title/artist, five buttons with volume), and the artwork panel's caption gap matches it.

**Architecture:** The add-on renders a second cover size and adds volume support/actions to the existing `activity` contract. The app adds a `MediaHero.qml` component next to `MediaRow.qml`; `ActivityPanel` picks it for the lone-player case and falls back to the rows otherwise, reusing its media action and pending machinery.

**Tech Stack:** Python add-on (aiohttp, Pillow, pytest), Qt 6 Quick (QML, QtQuickTest), SVG icons from `tools/make_icons.py`.

**Spec:** `docs/superpowers/specs/2026-11-27-activity-panel-design.md`, section **"Hero player (one player, no timers)"** (binding). Reference render: `docs/superpowers/specs/assets/2026-11-28-activity-hero.png`.

## Global Constraints

- Sizes in design px via `Theme.px(v)`; panel 234.7 × 324.6 (549 × 760 screen px); insets `Theme.px(4)` left and right.
- **When:** no timers AND exactly one shown player AND it has a cover AND the hero cover hasn't failed to load. Otherwise the existing rows. A timer appearing turns the hero into a row under it; the hero returns when the timer goes.
- **Label:** `SectionLabel` with the player's name, line-box top at the inset (as `MediaRow`'s title).
- **Cover:** `Theme.px(209)` square, x = inset, top = label baseline + `Theme.px(10)` (label baseline = inset + `Theme.baselineIn(Theme.label[0], Theme.label[1])`). Source `media/<key>-hero.png?v=<rev>`, 489 × 489 greyscale from the add-on.
- **Title/artist:** `MediaRow`'s styles (title `Theme.serif` `Font.Medium` 16; artist sans 16 `Theme.grey`), one line each, elided at the right inset; the title's capital top = cover bottom + `Theme.px(10)` (`Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap)`); artist line directly under the title line (line boxes `Theme.text[1]`).
- **Buttons:** five slots of width `(width - 2·inset) / 5` (≈ 45.3), 44 tall, from x = inset: volume-down, previous, play/pause, next, volume-up. Play/pause is a `CircleButton` (action-card circle: 36 px, 1.5 px stroke, 18 px icon; `pause` while playing, `play` while paused); the others `IconButton`-style bare 24 px icons centred in their slots. The play circle's top = artist baseline + `Theme.px(8)`; with the values above its bottom lands on the panel bottom (324.6); tap areas may hang ≤ `Theme.px(4)` below. Unsupported actions (no previous/next/volume) leave their slot empty; nothing moves.
- **Icons:** `volume-down` = filled speaker `M10 6 6 9.5H2.5v5H6l4 3.5z` + wave `M14 9.5a3.5 3.5 0 0 1 0 5`; `volume-up` = the same + `M20 5.5a9 9 0 0 1 0 13`; round strokes `stroke-width="3.25"` on the paths.
- **Actions:** `media.volume_down` / `media.volume_up` {action, entity} → `media_player.volume_down` / `volume_up`; sent per tap, not optimistic, failure → `failed("Couldn't reach <player>")` (as previous/next). Play/pause/previous/next exactly as the rows.
- **Contract:** each media item gains `canVolume` (bool): `supported_features & (4 | 1024)` (VOLUME_SET or VOLUME_STEP). Covers: kinds `row` (157) and `hero` (489).
- **E-ink:** nothing redraws between minute ticks; volume changes draw nothing; `policy.refreshSoon()` when the hero goes away (to rows or to the artwork).
- **Artwork panel:** its title's capital top 10 px below the image (image bottom = titleTop + capTop(text, serif) − `Theme.px(10)`), instead of 10 px to the line box. The dashboard reference screenshot (`app/tests/baseline/dashboard.png`) is regenerated for this change only.
- Never print tokens; never push; commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

**User decisions (already made):**
- "a 'hero' media player that shows when there are no timers and only media is playing … take roughly most of column 3"; layout "title Spotify, then square cover art, then name/artist in the normal artwork fonts, then the same buttons".
- "for consistency we have to go A" (left-aligned); "Left align the album art"; "I want to keep the service title for clarity".
- "add two extra buttons to help fill out that row"; "Volume controls"; play/pause "circle outline as a call to action" with "Same circle button sizing as the action cards".
- "Use the 10px gap"; "Keep the space similar below/above the album art to text" (10 above, 10 below, on the visible letters).
- No cover → the ordinary row (agreed with the design summary: "Good enough, go for it").

## Review Focus

1. **The hero cover fails to load** (404, bad image): the panel falls back to the player row — no empty square. Test in Task 4.
2. **The track changes to one without a cover** (or back): hero ↔ row switch on the push, and `refreshSoon` when the hero goes. Test in Task 4.
3. **A timer starts while the hero shows, then ends:** row under the timer, then the hero again. Test in Task 4.
4. **A player without volume (or skip) support:** those slots stay empty and the play circle stays centred in the middle slot. Test in Task 3.
5. **Several quick volume taps:** each sends one action (no pending block), and a failure reports once per failed id. Test in Task 4.

---

### Task 1: Add-on — hero covers, volume support and actions

**Goal:** The add-on renders covers at 157 and 489 px, reports `canVolume` per player, and accepts `media.volume_down` / `media.volume_up`.

**Files:**
- Modify: `addon/inkdash_bridge/covers.py` (`SIZES`), `addon/inkdash_bridge/server.py` (route kinds), `addon/inkdash_bridge/sources/activity.py` (`canVolume`), `addon/inkdash_bridge/actions.py` (`ACTIONS`, media services)
- Test: `addon/tests/test_covers.py`, `addon/tests/test_server.py`, `addon/tests/test_activity.py`, `addon/tests/test_actions.py`
- Docs: `addon/DOCS.md` (Timers and media), `DATA-PLAN.md` (Activity: covers, `canVolume`, actions), `README.md` (`activity` contract row)

**Acceptance Criteria:**
- [ ] `SIZES == {"row": 157, "hero": 489}`; both files written greyscale square; `/media/<key>-hero.png` and `-row.png` serve 200, other kinds 404.
- [ ] `canVolume` is true for `supported_features` with bit 4 or bit 1024, false otherwise (and when the attribute is missing).
- [ ] `media.volume_down` → `media_player.volume_down`, `media.volume_up` → `media_player.volume_up`, target the entity; only watched players accepted (as the other media actions).
- [ ] Docs list the hero cover, `canVolume` and the two actions.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**
- [ ] **Step 1: Failing tests:** `test_covers_rendered_at_row_and_hero_sizes` (157 and 489 square greyscale files), `test_media_route_serves_row_and_hero` (200, 200, `-full` 404), `test_can_volume_from_supported_features` (parametrized: 4 → True, 1024 → True, 4|1024 → True, 16|32 → False, missing → False), `test_volume_actions_call_media_player` (both services with the entity), `test_volume_action_rejects_unwatched_player`.
- [ ] **Step 2: Run — expect failures.**
- [ ] **Step 3: Implement** per Global Constraints.
- [ ] **Step 4: Run — all pass.**
- [ ] **Step 5: Docs; commit** `git add addon/inkdash_bridge addon/tests addon/DOCS.md DATA-PLAN.md README.md && git commit -m "Add-on: hero covers, volume support and actions"`

```json:metadata
{"files": ["addon/inkdash_bridge/covers.py", "addon/inkdash_bridge/server.py", "addon/inkdash_bridge/sources/activity.py", "addon/inkdash_bridge/actions.py", "addon/tests/", "addon/DOCS.md", "DATA-PLAN.md", "README.md"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["row 157 and hero 489 covers rendered and served", "canVolume from features 4 or 1024", "volume_down/up actions", "docs updated"], "modelTier": "standard"}
```

---

### Task 2: Icons — volume down and up

**Goal:** `tools/make_icons.py` draws `volume-down` and `volume-up` as in Global Constraints, and `assets/icons/` is regenerated.

**Files:**
- Modify: `tools/make_icons.py` (`UI`)
- Regenerate: `assets/icons/`

**Acceptance Criteria:**
- [ ] `assets/icons/volume-down.svg` and `volume-up.svg` contain exactly the spec's paths, the speaker body filled, each path with `stroke-width="3.25"`, round caps and joins (from the root).
- [ ] App builds; all app tests pass.

**Verify:** `python3 tools/make_icons.py && cmake --build build-desktop && ctest --test-dir build-desktop` → all pass

**Steps:**
- [ ] **Step 1:** Add `"volume-down"` and `"volume-up"` entries (no colour variants) with the paths above; run the generator; check the SVG text.
- [ ] **Step 2: Commit** `git add tools/make_icons.py assets/icons && git commit -m "Icons: volume down and up"`

```json:metadata
{"files": ["tools/make_icons.py", "assets/icons/"], "verifyCommand": "python3 tools/make_icons.py && cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["volume-down/up SVGs with spec paths and 3.25 strokes", "app builds and tests pass"], "modelTier": "mechanical"}
```

---

### Task 3: App — the hero component

**Goal:** `MediaHero.qml` draws one player as the spec's hero, with the exact geometry of Global Constraints, emitting the same actions as `MediaRow` plus the volume steps.

**Files:**
- Create: `app/qml/MediaHero.qml`
- Modify: `app/CMakeLists.txt` (QML files list)
- Test: `app/tests/tst_activity.qml` (new `TestCase { name: "Hero" }`)

**Interfaces (Task 4 relies on these):**
- `MediaHero { required property var m; signal action(string name); signal coverFailed() }`, `m = { entity, player, title, artist, playing, canPrevious, canNext, canVolume, coverHero }` (`coverHero` = resolved URL string; wrap it for the image path the way `MediaRow` wraps `cover`); height = the panel's. `action` names: `media.volume_down`, `media.previous`, `media.play_pause`, `media.next`, `media.volume_up`. `coverFailed()` fires once when the cover image's status becomes `Image.Error`.
- objectNames: `heroLabel`, `heroCover`, `heroTitle`, `heroArtist`, `volumeDownButton`, `previousButton`, `playPauseButton` (a `CircleButton`; `iconName`), `nextButton`, `volumeUpButton`.

**Acceptance Criteria:**
- [ ] Geometry: cover 209 px at x = inset, top = label baseline + 10; title capital top = cover bottom + 10; play circle top = artist baseline + 8 and its bottom within 1 px of 324.6; five slots of `(width − 2·inset)/5` from the inset; play/pause in the middle slot.
- [ ] Play/pause is a `CircleButton` (action-card size) showing `pause`/`play`; the others bare 24 px icons.
- [ ] Unsupported previous/next/volume → those buttons invisible, the others don't move.
- [ ] Taps emit the five action names; long title/artist elide at the right inset; `coverFailed` on a broken cover.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop` → all pass

**Steps:**
- [ ] **Step 1: Failing tests** (`Hero` TestCase, hero created at 549 × 760):
  - `test_hero_geometry` — cover x/y/size, title cap top, play circle top and bottom (as AC 1);
  - `test_hero_buttons_and_slots` — five slots' x and widths, play/pause middle and a CircleButton, iconName `pause` playing / `play` paused;
  - `test_hero_without_volume_or_skips` — `canVolume:false, canPrevious:false, canNext:false`: those invisible, `playPauseButton.x` unchanged;
  - `test_hero_taps` — each button emits its action name;
  - `test_hero_elides_long_text` — title/artist widths ≤ width − 2·inset, texts contain "…";
  - `test_hero_cover_error_signals` — broken `coverHero` → `coverFailed` once.
- [ ] **Step 2: Run — expect failures.**
- [ ] **Step 3: Implement `MediaHero.qml`.** Reuse `SectionLabel`, `Txt`, `IconButton`, `CircleButton`, `Theme.artSource` as `MediaRow` does. Save an offscreen render of a playing and a paused-long hero and compare it with the reference PNG; note differences in the report.
- [ ] **Step 4: Run — pass.**
- [ ] **Step 5: Commit** `git add app/qml/MediaHero.qml app/CMakeLists.txt app/tests/tst_activity.qml && git commit -m "App: hero player component"`

```json:metadata
{"files": ["app/qml/MediaHero.qml", "app/CMakeLists.txt", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["geometry per spec", "CircleButton play/pause, bare others", "unsupported slots empty, nothing moves", "taps emit actions; text elides; coverFailed"], "modelTier": "frontier"}
```

---

### Task 4: App — the panel shows the hero; the artwork's caption gap

**Goal:** `ActivityPanel` shows `MediaHero` in the lone-player case with the fallbacks and refresh rule of Global Constraints, sends the volume actions, and `Artwork.qml` uses the 10 px visible caption gap.

**Files:**
- Modify: `app/qml/ActivityPanel.qml` (shownMedia adds `canVolume`, `coverHero`; layout kind `hero`; `heroFailed` state; volume in `actMedia`; refreshSoon when the hero goes)
- Modify: `app/qml/Artwork.qml` (caption gap)
- Regenerate: `app/tests/baseline/dashboard.png` (only the artwork caption gap changes)
- Modify: `data/fake-activity.json` only if needed for a hero render (one player, no timers, with cover) — or render the hero from a temp file outside the repo
- Docs: `DESIGN.md` (activity panel: the hero; artwork caption gap)
- Test: `app/tests/tst_activity.qml` (`Activity` TestCase), any artwork test that pins the old gap

**Acceptance Criteria:**
- [ ] One player with a cover and no timers → one `hero` layout item (objectName `mediaHero`), no `mediaRow`.
- [ ] Two players, or a timer, or no cover → rows as before.
- [ ] Hero cover error → rows; a new cover (key/rev change) gets a new hero try.
- [ ] Timer starts → row under the timer; timer goes → hero back.
- [ ] Hero goes (to rows or nothing) → `policy.refreshSoon()`.
- [ ] Volume taps send `{action: "media.volume_down"|"media.volume_up", entity}`, each tap one send; a failure → `failed("Couldn't reach <player>")`.
- [ ] Artwork: title capital top 10 px below the image; baseline regenerated and the diff limited to the artwork caption area; `DESIGN.md` updated.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop` → all pass; `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical` after regenerating

**Steps:**
- [ ] **Step 1: Failing tests:** `test_lone_player_with_cover_is_the_hero`, `test_two_players_or_a_timer_are_rows`, `test_no_cover_is_a_row`, `test_hero_cover_error_falls_back_to_the_row` (drive `coverFailed`), `test_timer_turns_the_hero_into_a_row_and_back`, `test_refresh_when_the_hero_goes`, `test_volume_taps_send_each_time_and_report_failure`, `test_hero_cover_address` (`http://stub/media/<key>-hero.png?v=<rev>`); an artwork test asserting the 10 px visible gap (in the file that tests `Artwork`, or `tst_activity.qml` if none).
- [ ] **Step 2: Run — expect failures.**
- [ ] **Step 3: Implement.** Layout: when the hero case holds, `layout` is `[{kind: "hero", item: m, y: 0, h: height}]`; `heroFailed` keyed by the cover URL. Artwork: box height `fig.titleTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap) - Theme.px(10)`.
- [ ] **Step 4: Run — pass; regenerate the baseline** with the screenshot command into `app/tests/baseline/dashboard.png`, check by eye that only the artwork caption area moved; render a hero dashboard screenshot (fake data or a temp file via `--data`) and save its path in the report.
- [ ] **Step 5: Commit** `git add app/qml/ActivityPanel.qml app/qml/Artwork.qml app/tests DESIGN.md data && git commit -m "App: the panel shows the hero player; artwork caption gap"`

```json:metadata
{"files": ["app/qml/ActivityPanel.qml", "app/qml/Artwork.qml", "app/tests/baseline/dashboard.png", "app/tests/tst_activity.qml", "DESIGN.md", "data/fake-activity.json"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["hero for one player with cover and no timers", "rows otherwise", "cover error falls back", "timer turns hero to row and back", "refreshSoon when hero goes", "volume taps send and report failure", "artwork caption gap 10 visible; baseline regenerated; DESIGN.md"], "modelTier": "standard"}
```

---

### Task 5: Deploy (controller, not a subagent)

**Goal:** The user's Home Assistant add-on and reMarkable run the hero build, and the user sees the hero with Spotify playing.

**Files:** none.

**Acceptance Criteria:**
- [ ] `ha apps rebuild local_inkdash` succeeds and the add-on logs show it serving, no tracebacks.
- [ ] The tablet runs the new build (xochitl masked at runtime around the swap, then unmasked).
- [ ] The user confirms the hero on the tablet with Spotify playing.

**Verify:** `ssh root@192.168.86.31 'ha apps logs local_inkdash' | tail -20` clean; the user's confirmation.

**Steps:**
- [ ] `scripts/addon-bundle.sh root@192.168.86.31` → `ssh root@192.168.86.31 'ha apps rebuild local_inkdash'`; `scripts/build-rm2.sh`; on the tablet `systemctl mask --runtime xochitl.service; systemctl stop inkdash.service`, `RM_HOST=root@192.168.86.79 scripts/deploy.sh`, `systemctl unmask --runtime xochitl.service; systemctl start inkdash.service`.

```json:metadata
{"files": [], "verifyCommand": "ssh root@192.168.86.31 'ha apps logs local_inkdash' | tail -20", "acceptanceCriteria": ["add-on rebuilt and serving", "tablet runs the new build", "user sees the hero"], "modelTier": "standard", "controllerOnly": true}
```

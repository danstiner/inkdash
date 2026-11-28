# Hero revision — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Apply the agreed revision: 32 px gutters above and below the top block, the hero edge to edge with its label level with the summary and a 232 px cover with centred controls, 12 px caption gaps (hero and artwork), art panels re-rendered at 0.80, a 543 px hero cover, and Spotify's title naming the device it plays on.

**Architecture:** Constants and geometry changes in the app (`Theme`, `Artwork`, `MediaHero`, `ActivityPanel`) and the add-on (`covers`, `artrender`, `activity`), with the reference screenshot regenerated once.

**Tech Stack:** Qt 6 Quick (QML, QtQuickTest), Python add-on (pytest).

**Spec:** `docs/superpowers/specs/2026-11-27-activity-panel-design.md`, section **"Hero revision: gutters 32, label level with the summary"** (binding; it supersedes the hero's geometry in "Hero player"). Renders: `docs/superpowers/specs/assets/2026-11-28-activity-hero-v2.png`, `…-artwork-v2.png`.

## Global Constraints

- `Theme.headerGap = px(32)` (was 34), `Theme.cardsGap = px(32)` (was 48). Everything that derives from them follows; comments quoting the old numbers (116.4, 441, 489-48, 324.6) are updated. No summary title; the summary stays at `summaryTop`.
- Hero: no inset (label, title, artist at x = 0). Label (`SectionLabel`) capitals level with the summary's first-line capitals (`summaryTop + Theme.capTop(Theme.para[0], Theme.para[1], Theme.serifCap)`), drawn above/around the panel's top as needed (not clipped). Cover `Theme.px(232)` square at x = 0, its top `Theme.px(12)` below the label's baseline. Title capitals `Theme.px(12)` below the cover; artist line under the title; both elide at the column's right edge. Play circle top `Theme.px(12)` below the artist baseline. Five slots of `cover width / 5` (46.4) from x = 0, so the controls are centred under the cover; tap areas end ≤ half the cards gutter (16) below `topBottom` (≈ 15.4 with these values).
- Artwork: the title's capitals `Theme.px(12)` below the image (was 10).
- Add-on: `covers.SIZES = {"row": 157, "hero": 543}`; `artrender.PANEL_ASPECT = 0.80`, `RENDER_VERSION` bumped by one.
- Spotify player name: when a media player's entity belongs to the `spotify` integration (entity registry `platform`) and its `source` attribute is a non-empty string, the contract's `player` is `"Spotify · <source>"`; otherwise as now (device name, else friendly name, else object id). The app shows `player` as is (the label upper-cases it).
- Never print tokens; never push; commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

**User decisions (already made):** "Go gutter 32, but no SUMMARY title"; "Let's go with d2" (label level with the summary, summary at the column top); "The hero should be edge to edge"; "Grow the cover to 232px … Center the controls"; label/cover spacing "The 12"; caption "gap 12 … This would also apply to artwork"; play circle 12 below the artist; "Yeah I think we do re-renders"; Spotify title with the device it plays on ("SPOTIFY · KITCHEN SPEAKER").

## Review Focus

1. **A Spotify player with no `source`** (nothing active on Connect, or a fresh start): title falls back to the device name. Test in Task 1.
2. **A non-Spotify player with a `source`** (a TV input "HDMI 1"): title unchanged. Test in Task 1.
3. **The hero's label** isn't clipped and its capitals stay level with the summary's when the summary text changes. Test in Task 3.
4. **Two-line artwork captions** still fit with the 12 px gap (image shorter, nothing overlaps). Test in Task 2.
5. **Rows layout under the new panel height** (two timers + a player still fit; overflow unchanged). Test in Task 3 (existing tests pass with the new height).

---

### Task 1: Add-on — hero cover 543, art at 0.80, Spotify device in the title

**Goal:** The add-on renders hero covers at 543 px and art panels at 0.80 (render version bumped), and names Spotify players by the device they play on.

**Files:**
- Modify: `addon/inkdash_bridge/covers.py`, `addon/inkdash_bridge/artrender.py`, `addon/inkdash_bridge/sources/activity.py`, `addon/inkdash_bridge/ha.py` (entity platforms from the entity registry, alongside `device_names`), `addon/inkdash_bridge/build.py` / `bridge.py` / `__main__.py` only as needed to pass the platforms in
- Test: `addon/tests/test_covers.py`, `addon/tests/test_artrender.py` (or wherever PANEL_ASPECT is tested), `addon/tests/test_activity.py`, `addon/tests/test_ha.py`
- Docs: `addon/DOCS.md`, `DATA-PLAN.md`, `README.md` where they state 489, 0.88 or the player name rule

**Acceptance Criteria:**
- [ ] `SIZES == {"row": 157, "hero": 543}`; a hero file is 543 × 543.
- [ ] `PANEL_ASPECT == 0.80`; `RENDER_VERSION` one higher; a rendered panel is `PANEL_WIDTH` × `round(PANEL_WIDTH / 0.80)`.
- [ ] Spotify entity with `source: "Kitchen speaker"` → `player == "Spotify · Kitchen speaker"`; Spotify without `source` → device name; non-Spotify with `source: "HDMI 1"` → device name.
- [ ] The platforms are read once with the device names (same registry call), and a failed read leaves the old naming.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**
- [ ] Failing tests for each criterion; run; implement; run; docs; commit `"Add-on: hero cover 543, art at 0.80, Spotify device in the title"`.

```json:metadata
{"files": ["addon/inkdash_bridge/covers.py", "addon/inkdash_bridge/artrender.py", "addon/inkdash_bridge/sources/activity.py", "addon/inkdash_bridge/ha.py", "addon/tests/", "addon/DOCS.md", "DATA-PLAN.md", "README.md"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["hero cover 543", "PANEL_ASPECT 0.80 and RENDER_VERSION bumped", "Spotify player named by source, fallbacks", "platforms read with device names"], "modelTier": "standard"}
```

---

### Task 2: App — 32 px gutters and the artwork's 12 px caption gap

**Goal:** `Theme.headerGap` and `Theme.cardsGap` are 32, the artwork's caption capitals sit 12 px below the image, docs and the reference screenshot match.

**Files:**
- Modify: `app/qml/Theme.qml`, `app/qml/Artwork.qml`, `app/qml/Dashboard.qml` (comments), `DESIGN.md` (spacing table, art box size, artwork line, activity panel size)
- Regenerate: `app/tests/baseline/dashboard.png`
- Test: the test files that pin the old gaps or the artwork gap (`app/tests/tst_activity.qml` has `test_artwork_caption_gap`; search the tests for 34, 48, 116.4, 441)

**Acceptance Criteria:**
- [ ] `headerGap` and `cardsGap` are `px(32)`; `summaryTop` ≈ 115 and `topBottom` ≈ 457 design px.
- [ ] Artwork title capitals 12 px below the image with one- and two-line captions; nothing overlaps.
- [ ] DESIGN.md states the new numbers (32/32, art box ≈ 234.6 × 292 (0.80), panels rendered at 0.80); comments updated.
- [ ] The baseline is regenerated after checking the diff by eye (changes: everything between the header and the cards shifts; the cards themselves don't move).

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → all pass; baseline check → `identical` after regenerating

**Steps:**
- [ ] Update/extend tests (gaps, artwork caption gap 12 with one and two lines); run (fail); change constants and Artwork; run (pass); docs; regenerate the baseline; commit `"App: 32 px gutters, artwork caption gap 12"`.

```json:metadata
{"files": ["app/qml/Theme.qml", "app/qml/Artwork.qml", "app/qml/Dashboard.qml", "DESIGN.md", "app/tests/baseline/dashboard.png", "app/tests/"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["gaps 32/32", "artwork caption gap 12, one and two lines", "DESIGN.md and comments updated", "baseline regenerated"], "modelTier": "standard"}
```

---

### Task 3: App — the hero edge to edge, label level with the summary

**Goal:** `MediaHero` (and its placement in `ActivityPanel`) follows the revision's geometry exactly.

**Files:**
- Modify: `app/qml/MediaHero.qml`, `app/qml/ActivityPanel.qml` (no clipping of the hero's label above the panel), `DESIGN.md` (hero section)
- Test: `app/tests/tst_activity.qml` (`Hero` TestCase and any panel tests pinning hero geometry)

**Acceptance Criteria:**
- [ ] Label capitals level with the summary's first-line capitals, x = 0, not clipped; cover 232 square at x = 0, top 12 below the label baseline.
- [ ] Title capitals 12 below the cover; play circle top 12 below the artist baseline; five slots of 232/5 from x = 0 (centred under the cover); tap areas end ≤ 16 below `topBottom`; unsupported buttons leave empty slots.
- [ ] All existing activity tests pass at the new panel height (rows, overflow, hero switching).
- [ ] A dashboard render with the hero matches `docs/superpowers/specs/assets/2026-11-28-activity-hero-v2.png` in layout (report differences).

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop` → all pass

**Steps:**
- [ ] Update the Hero geometry tests to the new values (and add the label-not-clipped / below-the-weather check); run (fail); implement; run (pass); render and compare; DESIGN.md; commit `"App: hero edge to edge, label level with the summary"`.

```json:metadata
{"files": ["app/qml/MediaHero.qml", "app/qml/ActivityPanel.qml", "DESIGN.md", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_activity.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["label caps level with summary caps, not clipped; cover 232 at x=0, 12 below the label baseline", "caption 12, circle 12, five slots of 232/5, tap areas within half the gutter", "existing activity tests pass", "render matches the reference"], "modelTier": "frontier"}
```

---

### Task 4: Deploy (controller)

**Goal:** The add-on (re-rendering the art at 0.80) and the tablet run this build; the user checks it on the reMarkable.

**Files:** none.

**Acceptance Criteria:**
- [ ] Add-on rebuilt and serving; the first art request re-renders at 0.80 (log shows no errors).
- [ ] Tablet runs the new build; a screen capture from the device shows the new layout.

**Verify:** add-on logs clean; device screen capture.

```json:metadata
{"files": [], "verifyCommand": "ssh root@192.168.86.31 'ha apps logs local_inkdash' | tail -20", "acceptanceCriteria": ["add-on rebuilt, art re-rendered", "tablet runs the new build; screen capture shows it"], "modelTier": "standard", "controllerOnly": true}
```

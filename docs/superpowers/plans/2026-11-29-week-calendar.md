# Three-day Calendar View Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tap TODAY on the dashboard to open a full-screen view of today and the next two days: all-day events in a band, timed events as bars placed by their real times, a quarter-hourly now line.

**Architecture:** The add-on's calendar fetch widens from one day to three and the contract gains `calendar.days` (today's `calendar.today` unchanged). The app adds a WeekView (layout + a small JS module for the hour range and lane packing) that Dashboard shows in place of everything when opened; open/closed is tablet-local.

**Tech Stack:** Python 3 add-on (pytest), Qt 6 Quick (QML, QtQuickTest).

**Spec:** `docs/superpowers/specs/2026-11-29-week-calendar-design.md` (binding). Renders: `docs/superpowers/specs/assets/2026-11-29-week-busy.png`, `…-week-quiet.png`. A throwaway spike implementation exists at `/private/tmp/claude-501/-Users-dan-git-danstiner/a208c3cc-4a6b-403d-bba5-c09e1397a610/scratchpad/wkwt/app/qml/WeekView.qml` — a reference for the look, not code to copy (it has no tests and a debug data path).

## Global Constraints

- `calendar.today` stays byte-for-byte what it is today for the same inputs (dashboard and summary read it). `calendar.days`: exactly 3 entries, today first: `{"date": "YYYY-MM-DD", "events": [...]}`; each event like `today`'s (`title`, `allDay: true` or `start`/`end` "HH:MM", same "00:00"/"23:59" clamps) plus, when clipped at the day's start or end, `"from"`/`"until"` holding the real start/end as "HH:MM" (prefixed with the date "YYYY-MM-DD " when not that day). An event ending exactly at midnight is not clipped.
- Fetch window: today 00:00 to the end of the day after tomorrow, house time zone; same calendar set as today.
- View: full screen, 16 px padding, no title, no clock. Day headers sans 16 ("Sun 29", "Tue 1 Dec" on the 1st), today bold ink, others grey; × (24 px icon in 54 × 44) at the far right of the header row. Hour gutter x 16 to 59; 3 equal columns, 6 px apart. All-day band: `Theme.ground` boxes, sans 14, max 2 rows, "+N more" (sans 14 grey), same title on consecutive days joined into one bar. Timed grid: hour labels sans 14 grey ("7 am", "noon"), `Theme.track` hour rules; one shared hour range: start = earliest timed start rounded down, ≤ 8 am; end = max(latest end of events ending the day they start, latest real start + 1 h) rounded up, ≥ 8 pm. Events: 3 px left bar of true length (min one line under 25 min), title sans 14 on a white backing, time grey after the title or on the next line, else start only, else none; wrap at spaces when tall, elide when short. Lanes only for real overlaps, max 3, then "+N"; back-to-back stack 2 px apart. Past events (ended before the now line's time) grey. Clipped events: open bar edge, "10 pm ↓ until 1 am" / "from 10 pm" (arrow from the app's fonts or an icon).
- Now line: today's column only, 2 px ink with a dot, at the wall-clock quarter hour (:00/:15/:30/:45) — the view binds only to a quarter-hour-snapped time, never the per-minute clock.
- Open: tap anywhere on the TODAY list (EventList has no taps). Close: ×, or 15 min without a tap. Opening/closing → `policy.refreshSoon()`; nothing else in the view triggers a full refresh. Open state is tablet-local. If `calendar.days` is missing, show today alone from `calendar.today`.
- Tests with `-W error` (add-on); QML tests fail on warnings. Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push. Dashboard screenshot baseline stays identical.

**User decisions (already made):**
- "We might only be able to fit 5 columns, will need to test" → after renders: "Should we start with a 3 day layout? … maybe we just need a bigger screen before trying to fit more" → 3 days.
- "cut out the 'this week' to free up vertical space".
- Now line over grey shading; left bars for all events; clipped late range ("Yep sounds good").
- Data: "Fetch 3 days" (the regular fetch widens; always in the contract).

## Review Focus

1. **The morning summary must not change** because the fetch now covers three days: `event_details` merges details by title across the whole response, so a same-titled event tomorrow could lend today's event its description or calendar name. Test in Task 1 (details come only from today's events).
2. **Midnight rollover:** after the existing midnight refetch, `days[0]` is the new today and `today` matches it; a view left open across midnight shows the new three days and the now line moves to the new first column. Tests in Tasks 1 and 3.
3. **Events at the edges of the window:** an event starting yesterday and ending today, or starting the day after tomorrow and running past the window, are clipped with correct `from`/`until`; a 3-day all-day event fully covering the window shows in all three days. Test in Task 1.
4. **Every event visible:** no event starts outside the shown hour range (a 6 am event pulls the start to 6 am; a 23:30 event pushes the end to midnight, not past it). Test in Task 2.
5. **A tap on TODAY while offline or with no events** still opens the view (it needs no add-on round trip) and shows empty columns. Test in Task 3.

---

### Task 1: Add-on — three days in the contract

**Goal:** The calendar fetch covers three days and the contract carries `calendar.days`, with `calendar.today` and the summary unchanged.

**Files:**
- Modify: `addon/inkdash_bridge/sources/calendar.py` (`days_window(tz, now, days=3) -> tuple[str, str]` replacing the use of `today_window` in the bridge; `day_events(response, tz, day) -> list[dict]` = `merge_events` plus `from`/`until`; `events_on(response, tz, day) -> dict[str, dict]` returning the response filtered to events overlapping `day`), `addon/inkdash_bridge/bridge.py` (`refresh_calendar` uses `days_window`), `addon/inkdash_bridge/build.py` (`"calendar": {"today": …, "days": [ {"date", "events"} ×3 ]}`), `addon/inkdash_bridge/summary.py` (`event_details(events_on(inputs.calendar, tz, today), …)`)
- Test: `addon/tests/test_calendar.py`, `addon/tests/test_build.py`, `addon/tests/test_summary_rules.py` (or where summary facts are tested), golden files if they change (only by adding `days`)

**Acceptance Criteria:**
- [ ] `days_window` spans local 00:00 today to 00:00 three days later, ISO with offset (DST-safe: built from local dates, not +72 h).
- [ ] `day_events(r, tz, d)` equals `merge_events(r, tz, d)` for every event that isn't clipped; a clipped one adds `from`/`until` per Global Constraints; an event ending exactly at 00:00 the next day has neither.
- [ ] `contract["calendar"]["today"]` is unchanged for the existing fixtures; `contract["calendar"]["days"]` has 3 entries with dates today, +1, +2 and `days[0]["events"]` equals `today` apart from the added `from`/`until` fields.
- [ ] Summary event details for today come only from events overlapping today.

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**
- [ ] **Step 1: Failing tests:** `test_days_window_three_local_days` (incl. a DST-change week), `test_day_events_adds_from_until_for_overnight` (an event 2026-11-30 22:00 – 2026-12-01 01:00 → on Mon 30 `{"start": "22:00", "end": "23:59", "title": …, "until": "2026-12-01 01:00"}`, on Tue 1 `{"start": "00:00", "end": "01:00", "title": …, "from": "2026-11-30 22:00"}`), `test_event_ending_at_midnight_not_clipped`, `test_multi_day_all_day_in_each_day`, `test_event_from_yesterday_clipped_from`, `test_contract_days_three_entries_today_first`, `test_today_unchanged_by_wider_window`, `test_summary_details_ignore_other_days` (same title tomorrow with a different description).
- [ ] **Step 2:** run → fail. **Step 3:** implement. **Step 4:** run → pass. **Step 5:** commit `"Add-on: three days of calendar in the contract"`.

```json:metadata
{"files": ["addon/inkdash_bridge/sources/calendar.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/build.py", "addon/inkdash_bridge/summary.py", "addon/tests/"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["3-day DST-safe window", "day_events with from/until, midnight end not clipped", "calendar.days 3 entries, today unchanged", "summary details only from today"], "modelTier": "standard"}
```

---

### Task 2: App — WeekView layout

**Goal:** `WeekView.qml` draws three days from `calendar.days` exactly per the spec's Layout section, with the hour range and lane packing in a tested JS module.

**Files:**
- Create: `app/qml/Week.js` (pure functions), `app/qml/WeekView.qml`, `app/tests/tst_week.qml`, `data/fake-week.json` (fake-data.json + `calendar.days` with the spike's busy sample)
- Modify: `app/CMakeLists.txt`

**Acceptance Criteria:**
- [ ] `Week.js`: `hourRange(days) -> {start, end}` (hours, per Global Constraints); `lanes(events) -> [{event, lane, lanes}]` (real-time overlaps only, max 3, overflow → a `{more: N}` entry in lane 3); `allDayRows(days, maxRows) -> [{title, firstDay, lastDay, row}] + per-day more counts` (consecutive same titles joined); `timeText(event)` ("9:30–10 am", "1–3 pm", "noon–1 pm", "10 pm ↓ until 1 am", "from 10 pm").
- [ ] WeekView properties: `days` (the contract array), `nowQuarter` (a Date snapped to the quarter hour), `todayDate`; signal `closed()`. Geometry per Global Constraints, matching `docs/superpowers/specs/assets/2026-11-29-week-busy.png` (report differences).
- [ ] Past events grey; now line only in today's column at `nowQuarter`; clipped events open-edged.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_week.qml && ctest --test-dir build-desktop` → all pass

**Steps:**
- [ ] **Step 1: Failing tests** (`tst_week.qml`): `test_hour_range_defaults_8_to_20`, `test_hour_range_early_and_late` (6:15 start → 6; 23:30 start → end 24 not 25), `test_hour_range_ignores_continuations` (an event "from" yesterday at 00:00 doesn't pull the start to 0), `test_lanes_overlap_vs_back_to_back`, `test_lanes_cap_three_plus_more`, `test_all_day_joined_and_more`, `test_time_text_forms`, `test_short_event_min_height`, `test_past_events_grey`, `test_now_line_only_today_at_quarter`, `test_geometry` (gutter 59, 3 columns ≈ 237.6 wide, × at the right of the header row, within 1 px).
- [ ] **Step 2:** run → fail. **Step 3:** implement. **Step 4:** run → pass; render `--data data/fake-week.json` (via Task 3's wiring if needed, or a test-harness screenshot) and compare with the spec render. **Step 5:** commit `"App: three-day calendar view"`.

```json:metadata
{"files": ["app/qml/Week.js", "app/qml/WeekView.qml", "app/tests/tst_week.qml", "data/fake-week.json", "app/CMakeLists.txt"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_week.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["hourRange, lanes, allDayRows, timeText tested", "layout matches spec numbers and render", "past grey, now line today only at quarter, clipped open edges"], "modelTier": "frontier"}
```

---

### Task 3: App — opening, closing, the quarter-hour clock

**Goal:** Tapping TODAY opens the view; ×, or 15 minutes without a tap, closes it; the now line moves on the quarter hour; refreshes happen only on open/close.

**Files:**
- Modify: `app/qml/Dashboard.qml` (a `weekOpen` state; a MouseArea over the EventList; WeekView shown over everything when open; `nowQuarter` derived from `now`; 15-min idle Timer reset by taps inside the view; `policy.refreshSoon()` on open/close; fallback to `[{date: today, events: calendar.today}]` when `days` is missing), `DESIGN.md` (a "Calendar view" section with the spec's numbers), `data/fake-data.json` only if needed for tests (baseline must stay identical)
- Test: `app/tests/tst_week.qml` (Dashboard-level cases)

**Acceptance Criteria:**
- [ ] A tap on the TODAY list opens the view (also with no events and while offline); one `refreshSoon` per open and per close.
- [ ] × closes; 15 minutes without a tap closes (with the refresh); a tap in the view restarts the 15 minutes.
- [ ] `nowQuarter` changes only at :00/:15/:30/:45 even though `now` changes every minute; at midnight the view shows the new three days.
- [ ] Missing `calendar.days` → one column of today.
- [ ] The cooking view and the week view can't both be open (opening cooking closes the week view; TODAY isn't shown while cooking).
- [ ] Dashboard baseline identical.

**Verify:** `cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_week.qml && ctest --test-dir build-desktop` → all pass; baseline check → `identical`

**Steps:**
- [ ] **Step 1: Failing tests:** `test_tap_today_opens_and_refreshes`, `test_opens_offline_and_empty`, `test_close_button_and_refresh`, `test_idle_close_after_15_min` (short interval property), `test_tap_restarts_idle`, `test_now_quarter_steps`, `test_midnight_rolls_days`, `test_fallback_without_days`, `test_cooking_closes_week`.
- [ ] **Step 2:** run → fail. **Step 3:** implement; DESIGN.md. **Step 4:** run → pass; baseline `identical`; render `out/week.png` with `--data data/fake-week.json` after opening (a test hook is not allowed in production; render via the test harness or a temporary local edit you revert). **Step 5:** commit `"App: open the calendar view from TODAY"`.

```json:metadata
{"files": ["app/qml/Dashboard.qml", "DESIGN.md", "app/tests/tst_week.qml"], "verifyCommand": "cmake --build build-desktop && QT_QPA_PLATFORM=offscreen build-desktop/tst_qml -input app/tests/tst_week.qml && ctest --test-dir build-desktop", "acceptanceCriteria": ["tap TODAY opens, one refresh", "close by × or 15 min idle", "quarter-hour now", "midnight roll", "fallback without days", "exclusive with cooking", "baseline identical"], "modelTier": "standard"}
```

---

### Task 4: Docs and deploy (controller)

**Goal:** DATA-PLAN.md and README describe `calendar.days` and the view; the add-on and tablet run it.

**Files:**
- Modify: `DATA-PLAN.md` (contract `calendar.days`, the 3-day fetch), `README.md` (feature line, tap TODAY)

**Acceptance Criteria:**
- [ ] Docs state the window, the `days` shape and that `today` is unchanged.
- [ ] Add-on rebuilt (`scripts/addon-bundle.sh root@192.168.86.31` + `ha apps rebuild local_inkdash`), logs clean; tablet deployed (xochitl masked around it); a device capture after opening the view (the controller may open it only by asking the user to tap TODAY — the view is tablet-local, there is no add-on action for it).

**Verify:** add-on logs; device capture.

```json:metadata
{"files": ["DATA-PLAN.md", "README.md"], "verifyCommand": "ssh root@192.168.86.31 'ha apps logs local_inkdash' | tail -20", "acceptanceCriteria": ["docs updated", "add-on rebuilt, logs clean", "tablet deployed, capture of the open view"], "modelTier": "standard", "controllerOnly": true}
```

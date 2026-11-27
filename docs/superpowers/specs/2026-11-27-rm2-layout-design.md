# Fill the reMarkable 2's screen — design

Approved 2026-11-27. Worked out with the user on renders of a throwaway spike
(branch `spike/rm2-canvas`, commits 459adc4..a89b0aa; no tests, not for merging).

## Intent

The tablet is the test device for now. The app lays out an 800 × 480 canvas and
scales it 2.34× to the tablet's width, which leaves a 140 px band unused top and
bottom (the tablet is 4:3, the canvas 5:3). Size the app for exactly this
screen: the reMarkable 2's 10.3" 1872 × 1404 (226 ppi) panel. The Seeed
reTerminal E1003 has the same panel size and pixels (1404 × 1872 portrait, 16
greys), so the result is also what it would show in landscape.

- **Goal:** the dashboard fills the screen, with the layout the user approved on
  the spike renders.
- **Non-goals:** other screen sizes (the 7.3" panel gets its own layout later);
  running on the E1003 (an ESP32-S3: it can't run this app).
- **Anti-goals:** text or controls physically smaller than today on the tablet;
  re-cutting the 100 artworks (the add-on would download them all again).

## Approaches

1. **Fixed 800 × 600 canvas, scaled 2.34× (chosen).** Everything stays the size
   it is on the tablet today; the extra 120 px of height goes to the top block.
2. Canvas height follows the screen's shape (480 on the 7.3", 600 here).
   Rejected: the new layout needs the height; at 480 the art box would shrink to
   about 146 px. The 7.3" panel needs its own layout, not a squeezed one.
3. The 7.3" panel's physical sizes (1.77×, about 1059 × 794). The user chose 1.
4. Designing in device pixels (1872 × 1404 at 1×): every size restated, no
   visible gain.

## The design

Canvas 800 × 600. Values are canvas px (1 px = 2.34 device px ≈ 0.26 mm).

**Spacing**
- Padding 16 all round.
- 32 between the three top columns (each 234.7 wide).
- 64 between the four cards (each 144 wide: the cards follow the column width
  instead of a fixed 168).
- 48 between the top block and the cards: cards top 489, top block bottom 441.
- 34 under the header (the weather's bottom edge): the summary and the art start
  at 116.4.

**Header (columns 1–2, 501.3 wide, from y 16)**
- The time (H1) at the left. The day name (H2, serif bold) beside it, 16 px to
  the right of the digits, its capitals level with the top of the digits; the
  date ("26 November", sans 16, grey) on a second line under the day name. The
  full month always fits now, so the short-month fallback goes.
- Long-press on the header opens the system menu, as today.

**Weather (column 3, top, 234.7 wide, 66.4 tall)**
- Today: icon (30 px) and temperature (H2) on the first row; today's high/low
  (grey) under them, right-aligned to the temperature.
- The next three days to the right: day name (grey), icon (18 px), high/low.
  The width left over is shared equally between three gaps: after today, after
  the day names, after the icons. The block fills the column.

**Summary (columns 1–2)**
- Starts at 116.4, level with the top of the art; up to two lines (serif 18 /
  25.2); top-anchored. The line is 501.3 wide, as before the spike, so the
  add-on's fit check stays at 488 px.

**Lists (columns 1–2)**
- Start at a fixed height under the summary: label top = summary top + two
  summary lines + 24 (= 190.8), whether the summary takes one line, two or
  none. They run down to the top block's bottom (441).
- TODAY over the events, TODO over the tasks (section labels, as before the
  layout changes of 2026-11-27). The two lists' labels and rows share their y.
- Events: all-day first, then an 18 px gap, then timed events. The gap is only
  there when both kinds are listed, and it counts against the rows that fit.
- Everything else about the lists stays (time column fitted to the widest time,
  overdue dates, "+N more", events that are over dropped first).

**Art (column 3)**
- From 116.4 down to the top block's bottom, caption at the bottom as today.
  Box 234.7 × 271 (0.87): the current 0.88 panels fit, nothing is re-cut.

**Cards**: unchanged apart from their width (144).

## What it touches

- QML: Theme (canvas height, the spacing values), Dashboard, Masthead, Weather,
  EventList, TodoList, the five card files (width from the slot), Main (default
  window 800 × 600). Check Gallery, SystemMenu and TouchTest at 800 × 600.
- `main.cpp` help and description strings that say 800x480.
- Tests: `tst_today.qml`, `tst_cards.qml`, `tst_actions.qml` (800 × 480 roots,
  `maxRows`, `test_lists_use_the_summary_space_when_there_is_none`, which no
  longer holds: the lists stay put), the screenshot baseline.
- Docs: DESIGN.md (display: the 10.3" screen; layout and components as above;
  `dashboard.html` is now only the old 800 × 480 reference), README (screen,
  `--size`, the reference-render claim), TODO.md (the 7.3" layout; the E1003
  would need the dashboard rendered elsewhere and sent as a picture).

## Left to the builder

- Check the weather with wide values (100°, −10°, "Wed") still fits 234.7, and
  light names at 144 px (about 8 px apart with "Kitchen").
- Exact test assertions and the order of the work.

# E-ink home dashboard — design spec (board 30)

`dashboard.html` is the old 800 × 480 reference (board 30) and no longer the layout. It stays for the type, colour and component styling. Where it and this spec disagree, the spec wins.

## Display
- 10.3" reMarkable 2 (the test device), 1872 × 1404 px landscape, 226 ppi, touch. The Seeed reTerminal E1003 has the same panel.
- The app lays out the screen's own 1872 × 1404 pixels and draws them 1:1. Sizes below are design px, an 800 × 600 grid: 1 design px = 2.34 screen px ≈ 0.26 mm, and the app rounds each size to whole screen pixels (`Theme.px()`). The tablet's e-paper renderer resamples images at their item size, so a canvas scaled up to the screen made icons and artwork blocky.
- Colour: black `#000`, white `#fff`, greys `#555` (secondary text), `#ccc` (bar track), `#ececec` (art ground). No other values.
- Strokes ≥ 1.5 px; avoid thin/light weights (e-ink breaks up hairlines).

## Type — two families, six sizes
The headline sizes step by 1.5× from the 16 px text: 16 → 24 → 36 → (54) → 81 ≈ 80. Each level reads as a clear step from the next, so a new size should land on the scale. Two sizes sit just off it on purpose: 18 for reading text (the summary, read as sentences) and 14 for the small caps labels.

| Role | Family | Weight | Size / line-height | Used for |
|---|---|---|---|---|
| Serif H1 | Shippori Mincho B1 | 800 | 80 / 0.78 | Time |
| Serif H2 | Shippori Mincho B1 | 700 | 36 / 1.1 | Day name, current temp (also the gallery's clock, the system menu's title) |
| Serif H3 | Shippori Mincho B1 | 700 | 24 / 1.1 | Setpoint, charge % |
| Serif paragraph | Shippori Mincho B1 | 500 | 18 / 1.4 | Daily summary |
| Serif small | Shippori Mincho B1 | 500 | 16 / 1.3 | Artwork title (same size as its sans credit) |
| Sans label | Zen Kaku Gothic Antique | 500, UPPERCASE, +0.1em | 14 / 1.3 | Section labels (TODO, HEAT…) |
| Sans text | Zen Kaku Gothic Antique | 400 (700 for emphasis) | 16 / 1.3 | Everything else |

Rule: serif for what you *read* (masthead, summary, art title); sans for what you *scan or tap*.
Text of different sizes side by side levels its capitals, not its line boxes: both fonts' ascent (1.16 em) sits far above Latin capitals (~0.73 em), so the space above the capitals grows with the size (`Theme.capTop`).
Fonts: Google Fonts (`Shippori+Mincho+B1:wght@500;700;800`, `Zen+Kaku+Gothic+Antique:wght@400;500;700`). Bundle them for an offline device.

## Layout
Spacing:

| Where | px |
|---|---|
| Padding, all round | 16 |
| Between the three top columns (each 234.7 wide) | 32 |
| Between the four cards (each 144 wide, the column width) | 64 |
| Top block to cards (top block bottom 441, cards top 489) | 48 |
| Under the header (summary and art start at y 116.4) | 34 |

- Top block: 3 equal columns, from y 16 to 441.
  - Columns 1–2: header, summary, then the TODAY and TODO lists.
  - Column 3: weather, then artwork and caption.
- Column 3 swaps its artwork box for the activity panel while a timer or media is active (below).
- Bottom row: 4 cards, bottom-aligned: Heat · Lights · EV · Home.

## Components
- **Header** (columns 1–2, 501.3 wide, from y 16): the time (H1) at the left. The day name (H2) sits 16 px after the widest time with as many digits, so the day and date don't move as the minutes change; its capitals level with the top of the digits; the date ("26 November", sans 16, grey) is on a second line under it. Long-press on the header opens the system menu.
- **Weather** (column 3, 234.7 × 66.4): today's icon and temperature (H2) on the first row: the digits' tops level with the first forecast row's capitals, the icon a little over the digits' em (30:28, ~39 px) and centred on them. On a day whose reading wouldn't fit ("100°" or "-10°" with wide forecast temperatures), the temperature and icon shrink just enough (to about 30 px). Today's `H°/ L°` (grey) sits under it, its capitals 8 px below the digits, right-aligned to the temperature. To the right, the next three days: day name (grey), icon (18 px), `H°/ L°`. The spare width is shared equally between three gaps: after today, after the day names, after the icons.
- **Summary** (columns 1–2): top-anchored at y 116.4, at most three lines (serif 18 / 25.2), 501 px wide.
- **Lists** (columns 1–2): the labels sit at y 216 (summary top + three summary lines + 24) whether the summary takes one line, three or none. The lists run down to y 441. TODAY (events) is at the left, TODO (tasks) beside it; the two lists' labels and rows share their y.
  - **Events:** all-day events first, starting at the left edge (no time column); then timed events (time in grey, in a column as wide as the widest time listed, then a 10 px gap). An 18 px gap separates the two kinds, only when both are listed; it counts against the rows that fit. No event is bold: marking the next one would cost a partial refresh each time an event starts. When rows run out, events that are over go first.
  - **TODO:** open tasks, a 14 px checkbox then the title. An overdue task shows its due date in grey at the right ("25 Nov"). Completed tasks hidden. Past the rows that fit, the last row reads "+N more" in grey.
- **Art** (column 3): from y 116.4 down to 441, caption at the bottom (title 16 serif, credit 16 sans grey). The box is 234.7 × 271 (0.87).
- **Action card** (144 wide): label, 44 px control row, one grey text line.
  - Visible buttons are 36 px circles (1.5 px outline, or solid black when on); hit area 44×44 (~11.6 mm on the tablet). Edge buttons bleed 4 px outside the card so circles align with the label.
  - Heat: − / setpoint (H3, centred on the buttons) / +; line "Heating · RH 38%" (action, indoor humidity; the humidity is left out when unknown). The current temperature isn't shown. Section labels are titles only.
  - Lights: three bulb circles, name under each; solid = on.
  - EV (the car; labelled EV): charge % (H3, centred on the bar) + 4 px bar; line "To 80% · 11:40 pm". The tick at the charge limit, and the "To 80%", show only while charging: the AC limit on AC, the DC limit on DC fast charging.
- **Home (exceptions only):** rows in three tiers, each with an icon.
  - Warnings, bold black, first: Home Assistant notifications (newest first, shown until cleared in Home Assistant), then garage open or unknown, plants that need water (e.g. "Garage open since 3:10"), Ron stuck or in error ("Ron stuck"), and the litter box needing attention (the drawer: "Empty litter box" or "Litter box full"; then a fault: stuck, pinch, fault, off; then "Add litter"), in that order. The app's own "Offline since …" and "Couldn't reach …" rows lead.
  - Things in progress, regular weight, grey, with a grey icon, after the warnings: the print's finish time, power above the threshold, Ron vacuuming, returning or charging (charging only while the battery is known to be below 100%), the litter box busy ("Litter box busy"), and the pet's weight ("Cat 10.5 lb", paw icon). They are ordered newest first by when each last changed; power counts from when it crossed the threshold. Any icon used on such a row needs a "-grey" variant in tools/make_icons.py.
  - Nothing else shows: a closed garage, power below the threshold, and Ron docked and full or idle add no row. Ron's battery percentage is never shown: it would redraw every few percent. A print always shows, regular weight: "Printing" with its finish time right-aligned in grey (like TODO's due dates), or only the day when it isn't today ("Sat"), or just "Printing" without one.
  - "+N more" is text only, at the card's left edge, so it stands out.
  - When everything is normal the card shows only its label: no "all clear" line.
  - The label sits at the top like the other cards'. Rows hang from just under it, so a full card's third row lines up with the other cards' grey lines.
  - At most three rows; past that, the third becomes "+N more".

## Activity panel (column 3)
While a voice timer runs or media plays, the artwork box (y 116.4 to 441) shows them instead. With nothing active the artwork is back. While it is hidden the gallery isn't reachable. Taps outside the controls do nothing.
- **Timers** (active, paused, finished; never cancelled), each with its name (else its length, "10-minute timer"):
  - Running: the minutes left in H1 digits with "min" in H2 (H2 digits when "NNN min" would not fit the column; "12 min", rounded up, so the last minute reads "1 min"), "done 6:42" in grey, and two 44 px buttons, "+1 min" and "Cancel".
  - Paused: the frozen minutes and "paused".
  - Finished: inverted, white on black, with the name and "done 6:42". Tapping it dismisses it in Home Assistant. It also goes when it is dismissed in Home Assistant, or 24 hours after it finished. An outline style (heavy border, no fill) is in the code (`finishedStyle`) for comparison; inverted is the look.
- **Pending taps:** dismissing or cancelling a timer doesn't remove it at once (nothing moves under the finger). It keeps its slot, inert, until the add-on stops listing it; a running timer shows "Cancelling…" in grey meanwhile. A failure or 15 s of silence restores it. Names show with a capital first letter.
- **Media players**, each with the player's name, title (serif), artist (grey), the cover in greyscale (a music icon without one), and play/pause, plus previous and next where the player has them.
- **Layouts:** nothing active, the artwork. One player, no timer: the full panel (name label, large cover, title, artist, previous / play-pause / next). Two or more players: stacked strips (small cover, title, player name, play/pause), most recent first. Timers: the soonest running or paused one is large with its buttons, the others are one line each (name, minutes). Timers and players: timers on top, strips below.
- **When it doesn't all fit,** in this order: finished timers (one is a full block; two or more are inverted lines, at most two, then "+N more done"), then running and paused timers (every one a one-line row, without buttons, while a finished timer shows), then player strips. What is left is one last grey line, "+N more".
- **Countdown:** it moves only on the clock's minute tick. Nothing counts in seconds, and the add-on doesn't push for it.
- **Refresh:** when the last inverted block goes, the app does a full refresh about 2 s later so the black doesn't ghost.

## Behaviour notes
- Summary is LLM-written, ≤ 3 lines (≤ 160 chars, asked for as about 25 words); mention only what's unusual. The add-on checks the fit at the line's 501 px.
- Artwork: a random work at boot, then the next one each day; the panel is cut 0.88 wide to 1 tall; the art box is 0.87, so the panels fit. The art column shows timers and media while they are active (Activity panel).
- The summary is capped at three lines and top-anchored under the header. The lists start at a fixed height below it, so they don't move when the summary is one line, three or none.

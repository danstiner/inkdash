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
| Top block to cards (top block bottom 457, cards top 489) | 32 |
| Under the header (summary and art start at y 114.4) | 32 |

- Top block: 3 equal columns, from y 16 to 457.
  - Columns 1–2: header, summary, then the TODAY and TODO lists.
  - Column 3: weather, then artwork and caption.
- Column 3 swaps its artwork box for the activity panel while a timer or media is active (below).
- Bottom row: 4 cards, bottom-aligned: Heat · Actions · EV · Home.

## Components
- **Header** (columns 1–2, 501.3 wide, from y 16): the time (H1) at the left. The day name (H2) sits 16 px after the widest time with as many digits, so the day and date don't move as the minutes change; its capitals level with the top of the digits; the date ("26 November", sans 16, grey) is on a second line under it. Long-press on the header opens the system menu.
- **Weather** (column 3, 234.7 × 66.4): today's icon and temperature (H2) on the first row: the digits' tops level with the first forecast row's capitals, the icon a little over the digits' em (30:28, ~39 px) and centred on them. On a day whose reading wouldn't fit ("100°" or "-10°" with wide forecast temperatures), the temperature and icon shrink just enough (to about 30 px). Today's `H°/ L°` (grey) sits under it, its capitals 8 px below the digits, right-aligned to the temperature. To the right, the next three days: day name (grey), icon (18 px), `H°/ L°`. The spare width is shared equally between three gaps: after today, after the day names, after the icons.
- **Summary** (columns 1–2): top-anchored at y 114.4, at most three lines (serif 18 / 25.2), 501 px wide.
- **Lists** (columns 1–2): the labels sit at y 214 (summary top + three summary lines + 24) whether the summary takes one line, three or none. The lists run down to y 457. TODAY (events) is at the left, TODO (tasks) beside it; the two lists' labels and rows share their y.
  - **Events:** all-day events first, starting at the left edge (no time column); then timed events (time in grey, in a column as wide as the widest time listed, then a 10 px gap). An 18 px gap separates the two kinds, only when both are listed; it counts against the rows that fit. No event is bold: marking the next one would cost a partial refresh each time an event starts. When rows run out, events that are over go first.
  - **TODO:** open tasks, a 14 px checkbox then the title. An overdue task shows its due date in grey at the right ("25 Nov"). Completed tasks hidden. Past the rows that fit, the last row reads "+N more" in grey.
- **Art** (column 3): from y 114.4 down to 457, caption at the bottom (title 16 serif, credit 16 sans grey). The box is 234.6 × 292 (0.80) with a one-line caption; the title's capitals sit 12 px below the image.
- **Action card** (144 wide): label, 44 px control row, one grey text line.
  - Visible buttons are 36 px circles (1.5 px outline, or solid black when on); hit area 44×44 (~11.6 mm on the tablet). Edge buttons bleed 4 px outside the card so circles align with the label.
  - Heat: − / setpoint (H3, centred on the buttons) / +; line "Heating · RH 38%" (action, indoor humidity; the humidity is left out when unknown). The current temperature isn't shown. Section labels are titles only.
  - Actions: up to three round buttons, name under each, configured in the add-on: lights and switches (solid = on) and Cook, which opens the recipe picker.
  - EV (the car; labelled EV): charge % (H3, centred on the bar) + 4 px bar; line "To 80% · 11:40 pm". The tick at the charge limit, and the "To 80%", show only while charging: the AC limit on AC, the DC limit on DC fast charging.
- **Home (exceptions only):** rows in three tiers, each with an icon.
  - Warnings, bold black, first: Home Assistant notifications (shown until cleared in Home Assistant), garage open or unknown (e.g. "Garage open since 3:10"), plants that need water (one row; counts from when the latest of them became thirsty), Ron stuck or in error ("Ron stuck"), and the litter box needing attention (the drawer: "Empty litter box" or "Litter box full"; then a fault: stuck, pinch, fault, off; then "Add litter"). Within the tier, the newest state change comes first (a notification's creation, the door's last change, and so on); ties keep that listing order. The app's own "Offline since …" and "Couldn't reach …" rows lead.
  - Things in progress, regular weight, grey, with a grey icon, after the warnings: the print's finish time, power above the threshold, Ron vacuuming, returning or charging (charging only while the battery is known to be below 100%), the litter box busy ("Litter box busy"), and the pet's weight ("Cat 10.5 lb", paw icon). They are ordered newest first by when each last changed; power counts from when it crossed the threshold. Any icon used on such a row needs a "-grey" variant in tools/make_icons.py.
  - The EV row, "EV 72%" ("EV 72% → 80%" while charging with a known limit), only shows while the EV card is not on screen (e.g. a recipe is open): the app drops it otherwise. Icon: `battery-charging` while charging, `plug` when plugged in, else `battery`. It is grey, and bold below 20%. It is placed by when its state (charging, plugged, unplugged, or low) last changed; a new percentage alone does not move it. Not part of the daily summary's house facts.
  - Nothing else shows: a closed garage, power below the threshold, and Ron docked and full or idle add no row. Ron's battery percentage is never shown: it would redraw every few percent. A print always shows, regular weight: "Printing" with its finish time right-aligned in grey (like TODO's due dates), or only the day when it isn't today ("Sat"), or just "Printing" without one.
  - "+N more" is text only, at the card's left edge, so it stands out.
  - When everything is normal the card shows only its label: no "all clear" line.
  - The label sits at the top like the other cards'. Rows hang from just under it, so a full card's third row lines up with the other cards' grey lines.
  - At most three rows; past that, the third becomes "+N more".

## Activity panel (column 3)
While a voice timer runs or media plays, the artwork box (y 114.4 to 457) shows them instead. With nothing active the artwork is back. While it is hidden the gallery isn't reachable. Taps on a row's controls act as labelled; a timer row also takes a tap anywhere else (pause/resume, or dismiss when finished), and a player row's other areas do nothing. The panel (234.7 x 342.3 design px) is a stack of rows, one per timer and per player, in one format: no strips; the one larger form is the hero player below. Rows have a 4 px inset left and right. Sizes below are design px.
- **Order:** timers by completion time, earliest first (finished by when they finished; running by when they will finish; paused as if resumed now), so a timer that finishes keeps its place. Then players, most recent first.
- **Timer row** (92 tall, never cancelled ones):
  - Title in the section-label style (sans caps 14, grey): the base name in capitals plus " TIMER", "PASTA TIMER". A trailing "timer" in the name is dropped, so "Pasta timer" isn't doubled. An unnamed timer's base name is its length, from the add-on ("10 MIN", "2 HR"). A long name is elided, keeping " TIMER".
  - Countdown, minutes rounded up (the last minute reads "1 min"; finished "0 min"; paused shows the frozen time). Up to 90 min: the number in H1 and "min" in H2 beside it. Over 90 min: one 36 px line, "1 hr 31 min", "2 hr"; from 10 hours only the hours, "11 hr".
  - Two bare 24 px icons in 54 x 44 tap areas at the right edge: pause (play while paused), then x, both centred on one line, the pause glyph's bottom on the digits' baseline. Pause pauses, play resumes, x cancels. A tap elsewhere on a running or paused row also pauses or resumes it.
  - Finished: the row inverted (black, white text), "0 min", no pause slot. The black reaches half the gap (8 px) to a neighbouring row or the "+k more" line, not past the panel's edge. A tap anywhere on it, x included, dismisses it in Home Assistant. It also goes when dismissed in Home Assistant, or 12 hours after it finished.
  - No "done 3:27" line, no "paused" line, no "+1 min".
- **Player row** (108 tall): the player's name as the title (one line); the song (serif 16) and the artist (sans 16, grey), one line each, elided before the cover; below them previous, play/pause and next as bare icons in 54 x 44 areas on a 54 px step, previous and next only when the player has them (their slots stay empty). The cover is 67 px square at the right, greyscale, and sits level with the song's capitals and the icons' bottom. No cover: nothing there, and nothing else moves. There is no music-icon placeholder.
- **Hero player** (one player, no timers): when music is the only thing going on and the player has a cover that loads, it takes the panel's place instead of a row, edge to edge (no inset): the player's name (section-label style, at x = 0, its capitals level with the summary's first-line capitals), a 232 px square cover (543 screen px) at x = 0 with its top 12 px below the label's baseline, the song (serif 16) with its capitals 12 px below the cover and the artist (sans 16, grey) on the line under it, both elided at the column's right edge, then five buttons in slots splitting the cover's width (232 / 5 = 46.4, from x = 0, so they are centred under the cover), the play circle's top 12 px below the artist's baseline: volume down, previous, play/pause (the action cards' circle, 36 px), next, volume up. Nothing follows the panel's bottom: the circle ends about 11.5 px into the cards' gutter and its tap area about 15.4 (tap areas may reach half the gutter, 16). Unsupported buttons leave their slots empty. Volume taps send `media.volume_down` / `media.volume_up` once each, with no optimistic state. Two players, any timer, no cover or a cover that fails to load use the rows; when a timer appears the hero becomes a player row under it, and it comes back when the timer goes. When the hero goes, the app does a full refresh about 2 s later.
- **Pending taps:** a tap shows at once and nothing moves under the finger. A cancelled or dismissed timer keeps its row, inert, until the add-on stops listing it, so a second tap can't land on the row below. A failure or 15 s of silence restores it.
- **When it doesn't all fit:** rows are 16 px apart from the panel's top and shown only whole, in the order above. What is left is counted in one grey line, "+k more" (sans 16), 12 px under the last row; room for it is kept only when needed. In the 342.3 px panel, two timers and a player fit, three timers, and a timer and two players; three players don't (the third becomes "+1 more"), and four timers show three, then "+1 more".
- **Countdown:** it moves only on the clock's minute tick. Nothing counts in seconds, and the add-on doesn't push for it.
- **Refresh:** when the last inverted row goes, the app does a full refresh about 2 s later so the black doesn't ghost.

## Behaviour notes
- Summary is LLM-written, ≤ 3 lines (≤ 160 chars, asked for as about 25 words); mention only what's unusual. The add-on checks the fit at the line's 501 px.
- Artwork: a random work at boot, then the next one each day; the panel is cut 0.80 wide to 1 tall; the caption's title has its capitals 12 px below the image (not 12 px to the line box); the art box is about 0.80; panels are rendered at 0.80. The art column shows timers and media while they are active (Activity panel).
- The summary is capped at three lines and top-anchored under the header. The lists start at a fixed height below it, so they don't move when the summary is one line, three or none.

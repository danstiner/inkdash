# E-ink home dashboard — design spec (board 30)

`dashboard.html` is the old 800 × 480 reference (board 30) and no longer the layout. It stays for the type, colour and component styling. Where it and this spec disagree, the spec wins.

## Display
- 10.3" reMarkable 2 (the test device), 1872 × 1404 px landscape, 226 ppi, touch. The Seeed reTerminal E1003 has the same panel.
- The app lays out the screen's own 1872 × 1404 pixels and draws them 1:1. Sizes below are design px, an 800 × 600 grid: 1 design px = 2.34 screen px ≈ 0.26 mm, and the app rounds each size to whole screen pixels (`Theme.px()`). The tablet's e-paper renderer resamples images at their item size, so a canvas scaled up to the screen made icons and artwork blocky.
- Colour: black `#000`, white `#fff`, greys `#555` (secondary text), `#ccc` (bar track), `#aaa` (battery mark), `#ececec` (art ground). No other values.
- Strokes ≥ 1.5 px; avoid thin/light weights (e-ink breaks up hairlines).

## Type — two families, six sizes
The headline sizes step by 1.5× from the 16 px text: 16 → 24 → 36 → (54) → 81 ≈ 80. Each level reads as a clear step from the next, so a new size should land on the scale. Two sizes sit just off it on purpose: 18 for reading text (the summary, read as sentences) and 14 for the small caps labels.

| Role | Family | Weight | Size / line-height | Used for |
|---|---|---|---|---|
| Serif H1 | Shippori Mincho B1 | 800 | 80 / 0.78 | Time |
| Serif H2 | Shippori Mincho B1 | 700 | 36 / 1.1 | Day name, current temp (also the gallery's clock) |
| Serif H3 | Shippori Mincho B1 | 700 | 24 / 1.1 | Setpoint, charge % |
| Serif paragraph | Shippori Mincho B1 | 500 | 18 / 1.4 | Daily summary |
| Serif small | Shippori Mincho B1 | 500 | 16 / 1.3 | Artwork title (same size as its sans credit) |
| Sans label | Zen Kaku Gothic Antique | 500, UPPERCASE, +0.1em | 14 / 1.3 | Section labels (TODO, HEAT…) |
| Sans text | Zen Kaku Gothic Antique | 400 (700 for emphasis) | 16 / 1.3 | Everything else |

Rule: serif for what you *read* (masthead, summary, art title); sans for what you *scan or tap*.
Text of different sizes side by side levels its capitals, not its line boxes: both fonts' ascent (1.16 em) sits far above Latin capitals (~0.73 em), so the space above the capitals grows with the size (`Theme.capTop`).
Times: am/pm always follows the time after a narrow no-break space (U+202F, CLDR's US English format), in lower case: "12:50 pm", "9 am" (written here with the narrow space); "noon" and "midnight" stay words.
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
- **Header** (columns 1–2, 501.3 wide, from y 16): the time (H1) at the left. The day name (H2) sits 16 px after the widest time with as many digits, so the day and date don't move as the minutes change; its capitals are level with the tops of the digits; the date ("26 November", sans 16, grey) is on a second line under it.
  - **Last updated:** while `DataSource.online` is false (nothing from the add-on for 5 minutes), a third line one text line under the date, hanging a little below the time's baseline (nothing above it moves): sans 16 bold black, "Last updated 10:42" (house time). When that time isn't today: "Last updated Sun 10:42". Before any message has arrived: "Not updated yet". It shows and hides with `online`, nothing else. The cooking view's side column gets the same line under its date.
- **Weather** (column 3, 234.7 × 66.4): today's icon and temperature (H2) on the first row: the digits' tops level with the first forecast row's capitals, the icon a little over the digits' em (30:28, ~39 px) and centred on them. On a day whose reading wouldn't fit ("100°" or "-10°" with wide forecast temperatures), the temperature and icon shrink just enough (to about 30 px). Today's `H°/ L°` (grey) sits under it, its capitals 8 px below the digits, right-aligned to the temperature. To the right, the next three days: day name (grey), icon (18 px), `H°/ L°`. The spare width is shared equally between three gaps: after today, after the day names, after the icons.
- **Summary** (columns 1–2): top-anchored at y 114.4, at most three lines (serif 18 / 25.2), 501 px wide.
- **Lists** (columns 1–2): the labels sit at y 214 (summary top + three summary lines + 24) whether the summary takes one line, three or none. The lists run down to y 457. TODAY (events) is at the left, TODO (tasks) beside it; the two lists' labels and rows share their y.
  - **Events:** all-day events first, starting at the left edge (no time column); then timed events (time in grey, in a column as wide as the widest time listed, then a 10 px gap). An 18 px gap separates the two kinds, only when both are listed; it counts against the rows that fit. No event is bold: marking the next one would cost a partial refresh each time an event starts. When rows run out, events that are over go first.
    - **An empty day** (once the calendar has loaded): "Nothing scheduled" (sans 14 grey) where the first row goes, its capitals level with TODO's first row. Under it, a short public-domain quote (serif 16 grey, upright: the serif has no italic), its capitals 24 px below the baseline of "Nothing scheduled", then "— Author" (sans 14 grey) 6 px under the quote. The quote is picked by the date (day of the year, through a fixed list of ten), so it changes once a day and never with the minute. When the quote and author wouldn't fit in the list's area, they are left out. Without calendar data at all (offline before the first push) the list shows only its label.
  - **TODO:** open tasks, a 14 px checkbox then the title. An overdue task shows its due date in grey at the right ("25 Nov"). Completed tasks hidden. Past the rows that fit, the last row reads "+N more" in grey.
- **Art** (column 3): from y 114.4 down to 457, caption at the bottom (title 16 serif, credit 16 sans grey). The box is 234.6 × 292 (0.80) with a one-line caption; the title's capitals sit 12 px below the image.
- **Action card** (144 wide): label, 44 px control row, one grey text line.
  - Visible buttons are 36 px circles (1.5 px outline, or solid black when on); hit area 44×44 (~11.6 mm on the tablet). Edge buttons bleed 4 px outside the card so circles align with the label.
  - Heat: − / setpoint (H3, centred on the buttons) / +; line "Heating · RH 38%" (action, indoor humidity; the humidity is left out when unknown). The current temperature isn't shown. Section labels are titles only.
  - Actions: up to three round buttons, name under each, configured in the add-on: lights and switches (solid = on) and Cook, which opens the recipe picker.
  - EV (the car; labelled EV): charge % (H3, centred on the bar) + 4 px bar with a tick at the charge limit (shown only while charging: the AC limit on AC, the DC limit on DC fast charging). The grey status line leads with the lock: "Locked", or "Unlocked" in bold black (only that word is bold; "open" counts as unlocked), then ", " and the plug state: "plugged in", "charging" or "charged" (nothing when unplugged). "charged" means plugged in, not charging, and at or above the AC limit; charging wins. With the lock unknown (no entity, unavailable, unknown, locking, unlocking, jammed) the line is the plug state alone, capitalised ("Plugged in"), empty when unplugged. No battery data: "No data from car". No charge time or "To 80%": there is no room. "Unlocked, plugged in" is 337 px on the 337 px card (0 spare).
- **Home (exceptions only):** rows in three tiers, each with an icon. The text starts 6 px after the icon; a right-aligned detail keeps at least 9 px from the text.
  - Warnings, bold black, first: Home Assistant notifications (shown until cleared in Home Assistant), garage open or unknown (e.g. "Garage open since 3:10"), plants that need water (one row; counts from when the latest of them became thirsty), Ron stuck or in error ("Ron stuck"), and the litter box needing attention (the drawer: "Empty litter box" or "Litter box full"; then a fault: stuck, pinch, fault, off; then "Add litter"). Within the tier, the newest state change comes first (a notification's creation, the door's last change, and so on); ties keep that listing order. The app's own "Couldn't reach …" rows lead (there is no "Offline since" row; the masthead's last-updated line says it).
  - Things in progress, regular weight, grey, with a grey icon, after the warnings: the print's finish time, power above the threshold, Ron vacuuming, returning or charging (charging only while the battery is known to be below 100%), the litter box busy ("Litter box busy"), and the pet's weight ("Cat 10.5 lb", paw icon). They are ordered newest first by when each last changed; power counts from when it crossed the threshold. Any icon used on such a row needs a "-grey" variant in tools/make_icons.py.
  - The EV row, "EV 72%" ("EV 72% → 80%" while charging with a known limit), only shows while the EV card is not on screen (e.g. a recipe is open): the app drops it otherwise. Icon: `car-charging` (a side-view car with a bolt) while charging, else `car`. It is grey, and bold below 20%. It is placed by when its state (charging, plugged, unplugged, or low) last changed; a new percentage alone does not move it. Not part of the daily summary's house facts.
  - Nothing else shows: a closed garage, power below the threshold, and Ron docked and full or idle add no row. Ron's battery percentage is never shown: it would redraw every few percent. A print always shows, regular weight, with its finish in the text like the other rows' numbers: "Printing 12:50 pm" when it finishes today, "Printing Sat" when it doesn't (a day with a time doesn't fit), or just "Printing" without one.
  - "+N more" is text only, at the card's left edge, so it stands out.
  - When everything is normal the card shows only its label: no "all clear" line.
  - The label sits at the top like the other cards'. Rows hang from just under it, so a full card's third row lines up with the other cards' grey lines.
  - At most three rows; past that, the third becomes "+N more".
- **Tablet battery:** the tablet's own charge, read once a minute with the clock.
  - **Battery mark** (every view, the bottom padding; `BatteryMark.qml`): body 15 × 7.5 design px, a rounded outline 1.1 px thick (radius 1.6), with a nub 1.2 × 2.7 px 0.6 px to its right. Centred across the page, and its middle on the padding's middle (y 592; body y 588.25 to 595.75), rounded to whole screen pixels. Nothing else moves for it.
    - Four parts, 0.625 px apart and inset 1.725 px from the outline, lit from the left: `ceil((level − 20) / 20)` of them, one per 20% above 20 (81–100% shows 4, 70% shows 3, 60% shows 2, 21% shows 1, 20% and below an empty outline).
    - Colour: always #aaa.
    - Badge, 5.1 × 7.5 design px (12 × 18 screen px), 1.7 px left of the body, in the battery's grey: an upright lightning bolt while charging (the level still shows). With the badge, the badge and body together are centred instead of the body alone, so the battery moves 8 px right when it appears.
    - Hidden when the battery is unknown (the desktop) and on the 5% "Battery empty" screen. It is drawn above whatever page is open.
    - It redraws only when the number of parts or the badge changes.
    - Pagers: nothing but the battery goes below y 584 (the chevrons' ink ends there), so every view keeps the area around the battery free of its own tap targets.
  - At 5% or below, unplugged, the dashboard is replaced by a still full screen, centred: the battery icon (64 px), "Battery empty" (serif, bold), "Plug in now" (serif), and "Since 11:15 pm Sun 29 Nov" (sans, grey; the house time and date at entry, fixed, and never updated; left out until the house time zone is known, then it appears once). Entering does one full refresh; while it shows there are no ghost refreshes, no overlays and taps do nothing. It leaves when plugged in or above 10%, with a full refresh soon after, and the dashboard comes back.

- **Grey ✕ and controls:** the ✕ on white is #555 at the normal icon weight (2 px; `close-grey`) on every close: the calendar, the contents page, the recipe card, the picker, and a timer row's dismiss. The timer and media controls are #555 with their shapes unchanged (`*-grey`): pause (bars still 3 wide), play, skip back, skip forward, and the media hero's volume down and up. The finished timer row's ✕ stays white (`x-white`, 3.25 px) on its black row, so the row stands out.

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

## Cooking (recipe card and picker)
While the data has `cooking` (Cook on the Actions card opens the picker), the dashboard keeps its three columns but uses them differently. The masthead, weather, summary, TODAY/TODO, artwork and the four cards are hidden. Opening, switching (picker to card) and closing do a full refresh about 2 s later; turning a page doesn't.
- **Switching at once:** a tap changes the view before the add-on answers, and the add-on's push fills it in. That push doesn't refresh again: one full refresh per view change.
  - Cook: the picker's title and ×, and "Loading recipes…" (sans 16 grey, its capitals level with the section labels') where the lists go, until the add-on pushes `cooking`.
  - A recipe title: the card with that title, room for the meta line, and "Loading…" (sans 16 grey) where the first step goes; no labels, ingredients or pager. Pushes that still show the picker are ignored until the recipe comes.
  - ×: the dashboard. Pushes that still have `cooking` are ignored until one without it. Cook does nothing until then, so a stale push can't bring the old view back. While the add-on is offline (`DataSource.online` false, so nothing can be sent) the ✕ shows the dashboard locally, with no "Close failed"; a later push with `cooking` shows cooking again.
  - A failure (refused, a failed result, or 35 s of silence; the add-on allows cooking actions 30 s) goes back to what the add-on shows, with "Cook failed", "Recipe failed" or "Close failed" on the Home card. Going back is a view change too (one refresh). A close with no answer in 35 s also follows the add-on, with "Close failed" if it still shows a view. One switch at a time.
- **Frame:** columns 1–2 (x 16 to 517.4, y 16 to 584) hold the recipe card or the picker; column 3 (x 549.3, 234.7 wide) is the side column, the same for both.
- **Side column,** top to bottom:
  - Time: serif ExtraBold 80 (as the masthead), right-aligned to the column's right edge, its capitals level with the title's.
  - Date: "Thursday, 26 November", sans 16 grey, right-aligned, its capitals 12 below the time's baseline.
  - Photo (recipe card only): the recipe's photo from the add-on (`/recipe/<key>-side.png?v=<rev>`), full column width, cropped to fill, grey and dithered like the artwork. Its top 16 below the date's baseline; it gets only the height the activity panel's rows don't need. Hidden when there is no photo or under 60 px is left.
  - Activity panel, unchanged rows, 16 below the photo (or the date's baseline), down to 457 (32 above the Home card). Never the hero while cooking: one player shows as a row.
  - Home card at y 489, at column 3's left edge, with its rows and the app's failure rows. The car card is off screen, so the EV row shows.
- **Recipe card:**
  - Title serif Bold 24, one line, elided before the ×; the × (bare 24 px icon in a 54 × 44 area) has its glyph's right edge on the card's right edge, centred on the title's capitals. Tap × to close.
  - Meta line, sans 16 grey, from the add-on ("Serves 4 · 3 hr 30 min", or "12 pretzels · 40 min" from Mealie's yield), 4 below the title's line; left out when empty, and the sections move up.
  - INGREDIENTS (x 16) and METHOD (x 228) level, 18 under the meta line (14 under the title without it). A label over an empty list is left out.
  - Ingredients: x 16, 180 wide, sans 16, the quantity bold then the text; wraps to a second line, then elides. Row pitch: its lines + 6. Tap a row to cross it off (grey, strike-through) or back; it shows at once, and a failure or 15 s without the add-on agreeing puts it back with a "Cross-off failed" row.
  - Long-press a row (800 ms) to add it to the shopping list (`cooking.shop`; twice adds twice), only when the add-on has one (`canShop`); a long press never crosses off, and without a list it does nothing. There are no "+" marks (user: "just use the long tap"), so the text has the row's full 180. A grey check (18 px) shows for 3 s in the gutter, 6 right of the column, centred on the first line's capitals; a failure takes it away with "List failed".
  - Method: x 228 to 517.4; the number serif Bold 16 at the left, the text serif Medium 16 on a 22 px line 20 px in (more when two-digit numbers need it: their width + 8); 12 px between steps; the first step's capitals level with the first ingredient's.
  - Durations (from the add-on's character offsets) are bold and underlined. A tap starts that step's timer (`cooking.timer {step, duration}`, the add-on names it "Step N"); a failure shows "Timer failed". Each duration takes taps up to 22 px above and below its line's centre (44 tall), on every line it wraps onto; where two steps' targets meet in the 12 px gap the nearer line wins. Other text takes no taps.
  - Pages: the ingredients and the method page separately (user: "separate pagination"). Each ingredient and step is laid out at its column's width, and each column is cut where the next one wouldn't fit. A step never splits; one taller than the column sits alone on its page, cut to whole lines (elided) above the pager. A column that pages stops above its pager's tap areas; one that doesn't runs to the card's bottom. Turning one column's page leaves the other's; both go back to 1 when another recipe opens.
  - Pagers "˄ 1 / 2 ˅", one per column, only on a column with more than one page: the count sans 16 grey, centred in the 44 px tap areas and moving with the chevrons; up and down chevron icons (`chevron-up`, `chevron-down`: 20 design px, 2-unit stroke on a 24 grid) in 44 × 44 tap areas, their ink ending on the card's bottom edge (y 584; nothing but the battery goes below it), ink when there is a page that way, track grey (#cccccc) when not. The method's at the card's bottom right, the down chevron's right edge about level with the card's. The ingredients' right-aligned inside its column (tap areas end at x 196, so the down chevron sits about 15 short of the column's edge).
- **Picker:** "What's cooking?" and × placed as the recipe's title and ×. Below it one column, the picker's full width (x 16 to 517.4; user: "Make the picker one column, but 2/3 of the screen"). Titles serif Medium 18 on a 25.2 line, pitch 31.2, elided only at that width.
  - PLANNED TODAY first, its label 56 below the frame's top; left out when nothing is planned; at most three rows.
  - No RECENT yet (user: "Recent is a good idea but let's not do it yet"). The add-on still sends it.
  - BROWSE under it, 12 below the planned rows' pitch (at 56 with nothing planned): the categories with their recipe counts (sans 16 grey, right-aligned). A tap shows that category's recipes A–Z in its place, with "‹ <Category>" in the label's place (44 tall) to go back. Local; it starts over when the view changes. With only one list (no categories: "All recipes"), BROWSE shows its recipes straight away, with no "‹".
  - When the list doesn't fit, it pages like the card's method: the pager at the frame's bottom right, the list stopping above it. Filtering and categories are to come, for long lists.
  - A tap on a recipe title sends `cooking.open` and shows its card at once (above). A failure brings the picker back, starting over, with "Recipe failed".
- **Failure rows** while cooking: "Cook failed" (on the dashboard), "Recipe failed", "Cross-off failed", "List failed", "Timer failed", "Close failed" (each fits the Home card's row).

## Pages
The calendar, the gallery, the contents page and the Touch test are pages. One model (`Pages.qml`) holds the open one; the dashboard, or the cooking view, is hidden under it so nothing redraws there.
- Opening and closing a page each do a full refresh about 2 s later.
- A page closes to the dashboard after 15 minutes without a touch (any touch restarts the 15 minutes; the gallery's close is new), when a timer finishes (one already finished when the page opened doesn't count), and when cooking opens.
- A page opened while cooking shows over the cooking view, which hides under it.
- A page's ✕ closes it: to the dashboard, or to the cooking view when one is open.
- **Opening the contents page:** a swipe up from the bottom centre, from the dashboard, the cooking view, the calendar and the gallery (see Swipes). The battery mark is not a control.
- **Swipes** (touch only; no mouse swipes on a desktop). They act on lift and nothing moves or redraws during one.
  - A swipe is a lift after more than 60 design px (140 px) of travel on its main axis, the main axis at least 2× the other. A movement that becomes a swipe never also fires a tap or a long-press; shorter movements stay taps and long-presses.
  - Start regions (canvas px, 1872 × 1404): the bottom edge, y ≥ 1395 (within 4 design px of the bottom) and x 702–1170 (within 100 design px of the centre); the top edge, y < 37 (the 16 px padding); and the left edge, x < 37 (the 16 px padding), full height (back only).
  - Up from the bottom edge opens the contents page, from every view but the contents page.
  - Down from the top edge closes an open page. With no page open and cooking shown, it does what the cooking ✕ does (sends `cooking.close`, or offline shows the dashboard locally). On the dashboard it does nothing.
  - Left to right from the left edge is back, one level up like a phone. An open page goes to where it was opened from: the contents page, otherwise the dashboard. A recipe goes up to the picker (the picker shows at once and `cooking.picker` is sent; the add-on keeps the recipe's cross-offs for 12 hours; a failure shows the recipe again with "Cook failed"). A picker inside a category goes to the category list (local, as "‹ <Category>"). The picker at its top level does what the ✕ does, then the contents page if cooking was opened from it. A recipe while the add-on is offline does what the ✕ does. On the dashboard it does nothing.
  - Up or down on a paging list turns its page: up the next page, down the previous, nothing at the first or last page. The lists are the contents list, the recipe card's ingredients and method columns (each on its own) and the picker's list. Page turns are ordinary partial updates.
  - The Touch test takes no swipes. The gallery takes the edge swipes; its tap thirds are unchanged. The low-battery screen and the clean-screen flash take no swipes.

## Contents page
Opened by a swipe up from the bottom centre (see Pages). Full screen, paper white, 16 px padding; it always opens on page 1, and the values are read when it opens and don't change while it's open (spec: `docs/superpowers/specs/2026-11-30-contents-page-design.md`, "Part 3").
- **Title:** "Contents" (serif Bold 36), its capitals at y 16, at x 16. The grey ✕ at the top right, its glyph's right edge on the padding.
- **Section list:** x 16 to 517.4, from y 84. Rows 54 tall, 8 a page: the name (serif Bold 24) at x 16, vertically centred, and a grey chevron (18 px) at the row's right edge. #ccc rules (`Theme.stroke`) above each row and under the last. The whole row is the tap target. More than 8 sections page with the shared pager, at the list's bottom right, its down chevron about level with the list's right edge; nothing below y 584.
  - Sections, in order, each only when it has something to show: Cook (the add-on has a `cook` button), Calendar (`calendar.days`), Art (at least one artwork). No placeholder rows. While cooking is shown, the Cook row just closes the contents page.
- **Tablet column:** x 549.3, 234.7 wide.
  - A #ccc rule level with the list's first rule, then the label TABLET (14 below it), and a long-press on it (800 ms) opens the Touch test.
  - Rows (sans 16, label grey, value black, 3.2 px apart): Battery ("60%", or "60%, charging"; left out when the battery is unknown), Updated ("2:46 pm"; "Never" before the first message), Connection ("Connected" or "Not connected", from `DataSource.online`). The values start at the column's x + max(76, the width of "Connection" + 8), because "Connection" is wider than 76.
  - 20 below, full-width buttons 8 apart: Refresh data, Clean screen, Rotate 180°, Exit to reMarkable.
  - The info line (Qt version, platform, screen, dpi; sans 14 grey) at the column's bottom, its last line's bottom at y 584.

## Calendar view
Tap the TODAY list (its label or anywhere in it) to open a three-day calendar over the whole screen (full spec: `docs/superpowers/specs/2026-11-29-week-calendar-design.md`). The state is the tablet's own; nothing is sent to the add-on.
- **Closing:** × at the top right (a bare 24 px icon in a 54 × 44 area, as on the recipe card), or the page rules (Pages): 15 minutes without a touch, or a timer finishing. Opening and closing do a full refresh about 2 s later; nothing else in the view does.
- **Underneath:** the dashboard is hidden while the view is open, so the clock, countdowns and the rest don't redraw under it, and the activity panel's own refreshes (a finished row or the hero going) wait for the close's.
- **Frame:** no title, no clock, 16 px padding. The top row is the day headers (sans 16, "Sun 29", "Tue 1 Dec" on the 1st; today's ink and bold, the others grey). Under it the all-day band (at most 2 rows of 20, "+N more" past that), then the timed grid: hour gutter x 16 to 59, three columns about 237.6 wide with 6 px between.
- **Hours:** one range for all three days, labels sans 14 grey ("8 am", "noon", "1 pm") with `#ccc` rules across the columns, to the bottom padding. It starts at the earliest start, rounded down, no later than 8 am, and ends at the later of the latest end of an event that ends the day it starts and the latest start + 1 h, rounded up, no earlier than 8 pm and no later than midnight. A part continued from the day before has no start of its own, so it doesn't widen the range. 8 am to 8 pm is about 40 px an hour.
- **Events:** a box filled `#ececec` across its lane, the event's length (ending 2 px short, so back-to-back boxes don't touch), with a 3 px bar down its left; the hour rules don't show through it. The title (sans 14) and the time sit on the fill. The time in grey follows the title when both fit on the line ("Standup 9:30–10 am"), else takes a line of its own when the event is tall enough, else just the start ("1:30"), else nothing. Long titles wrap at spaces in tall events and elide in short ones. Every event is at least one text line tall (22 px: the line's capitals and descenders inside the fill), never into the next event below. "+N" is the same box.
- **Side by side:** events that overlap as drawn share the column in equal lanes, so a short event and one starting within its line sit side by side; back-to-back events stack. At most 3 lanes: what would need a 4th, and the third-lane event beside it, become one "+N" in the third lane.
- **Past events** (ended by the now line's quarter hour, and every event on a day before today): grey bar and grey text on the same fill.
- **Cut at the grid's edge:** an event running past the day's end has its box open to the grid's bottom, "10 pm↓until 1 am"; the next day's part sits open at the grid's top, "from 10 pm", one line tall if it ends before the first hour. An event ending exactly at midnight isn't cut ("10 pm–midnight").
- **Now line:** 2 px ink with a dot at its left, in today's column only, at the wall-clock quarter hour (:00, :15, :30, :45), not each minute; the rest of the view changes only when the data does. Outside the hour range there is no line. After midnight it shows the old three days until the add-on's midnight push brings the new ones, with today's bold header in the second column meanwhile.
- **Without `calendar.days`** (an older add-on) it shows today alone, from `calendar.today`.
- **Cooking:** opening cooking closes any page, the calendar included, and TODAY isn't shown while cooking. A calendar opened from the contents page while cooking shows over the cooking view (see Pages).

## Behaviour notes
- Summary is LLM-written, ≤ 3 lines (≤ 160 chars, asked for as about 25 words); mention only what's unusual. The add-on checks the fit at the line's 501 px.
- Artwork: a random work at boot, then the next one each day; the panel is cut 0.80 wide to 1 tall; the caption's title has its capitals 12 px below the image (not 12 px to the line box); the art box is about 0.80; panels are rendered at 0.80. The art column shows timers and media while they are active (Activity panel).
- The summary is capped at three lines and top-anchored under the header. The lists start at a fixed height below it, so they don't move when the summary is one line, three or none.

# Contents page, bottom-margin battery, out-of-date line and swipes

Status: draft (2026-11-30), for the user's review.

## Why

Many sections and settings are coming: cooking, the calendar, art, and later things like
plants, heating and cooling, and power use. The dashboard has no room for ways into them,
and the long-press menu on the time is hidden. The user wants a paper-like way in: no phone
status bar ("This dashboard is meant to be paper like, a status bar across the top is not
that"), and the tablet's own state (battery, out-of-date data) shown quietly.

## Goals

- A contents page listing every section, reached from the bottom margin, that grows to
  many sections by paging.
- The tablet's battery level always visible but nearly invisible, loud only when low.
- One clear sign when the data is out of date, in words.
- Swipes as shortcuts alongside taps: turning a list's pages, going back, closing a page
  and opening the contents page.
- Every ✕ and the timer and media controls the same quiet grey.

## Non-goals

- New sections (Plants, Media and so on). This builds the contents page and moves the
  existing views behind it; sections are added as they're built.
- A visible back control. The user tried three ("‹ BACK", "‹" before the title,
  "‹ ALL SECTIONS") and rejected them all: "let's not put a back icon for now". Back is
  a swipe only.
- Configuring which sections show or their order.
- Battery work beyond showing the level (the power project is separate).

## Anti-goals

- Anything that redraws because time passes. The icon changes at most 4 times on the
  way down, and the out-of-date line appears and goes once each.
- New timers or wakeups (the power goal is a week on battery).
- Pages that follow the finger during a swipe. On e-ink that's a stream of partial
  redraws and ghosting; a swipe acts once, when the finger lifts.
- A text folio line under the cards ("I don't like text right below similar text on the
  bottom of the action cards").

## Constraints

- e-ink: a full refresh on every page change, as the existing views do.
- Design px on the 800 × 600 grid (`Theme.px`), the existing type scale and greys
  (`Theme.grey` #555555, `Theme.track` #cccccc).
- The 5% "Battery empty" screen (`LowBattery`) still takes over everything.

## Approaches considered

1. **Add to what's there.** A `"contents"` state joins `Main.qml`'s overlay; each entry
   opens its view the way it opens now (`openWeek()`, the gallery state,
   `cooking.picker`). Smallest, but where you are stays split across `Main.qml`,
   `Dashboard.qml` (`weekOpen`) and the add-on, and every new section wires its own
   open and close.
2. **One page model (chosen).** A small navigation object owns which page shows and
   where it was opened from. The calendar's open flag and close rules, and the gallery and
   menu states, move into it. Costs moving the calendar's open/close logic and its tests;
   in return a new section is one list entry plus one page, and every page behaves the same.
3. **Qt Quick Controls StackView.** Dropped: it pulls in Controls and animated
   transitions that would have to be turned off for e-ink, for a stack one level deep.

## Design

Built as four merges, each tested on the tablet before the next (user: "we'll probably
want to split it up into multiple merges and do some testing"). Parts 2 and 3 don't
depend on the spike; if swipes prove unreliable only part 4 changes.

### Part 1: swipe spike (throwaway)

A test page on the tablet (alongside or inside Touch test) that reports each gesture it
sees: tap, swipe up, swipe down, swipe left-to-right, swipe up from the bottom edge,
swipe down from the top edge. Its job is to find the thresholds that never mistake a tap
for a swipe or the reverse on the real panel (minimum distance, maximum sideways drift,
how near an edge counts as "from the edge") and to confirm the existing taps and
long-presses still work. The thresholds go into part 4. Not merged.

### Part 2: the battery, the out-of-date line, grey ✕ and controls

**Battery icon**

- On every view (the dashboard, the cooking view, the calendar, the gallery, the contents
  page and future sections), in the existing 16 px bottom padding: nothing else moves.
  (User, after seeing both: a 12 px extra margin cost 12 px off every view; the battery
  fits the padding as it is.)
- The battery's body is 15 × 7.5 design px (user: "I like even ratios"), plus a small nub
  on the right, centred across the page and centred in the padding (y 588.25 to 595.75).
- Drawn in #aaaaaa (user, on the tablet, 2026-11-30: #ccc too faint; tried #bbb and #999, chose #aaa): a rounded outline about 1.1 design px thick (the weight of a 1.5 line
  on a 24 px icon). Inside, 4 equal parts with small gaps, lit from the left:
  `ceil((level − 20) / 20)` of them, one per 20% above 20 (81–100% shows 4, 70% shows 3, 60% shows 2, 21% shows 1, 20% and below an empty outline). Mockup:
  `assets/2026-11-30-battery-15x7.5.png` (top to bottom: 12, 14 and 15 wide; 15 chosen).
- **Nothing but the battery goes below y 584.** The shared `Pager` (recipe card, picker,
  contents page) moves up so its chevron glyphs end at 584 instead of hanging below it
  (about 6 px); its count moves with it. Every view keeps the area around the battery free of
  its own tap targets.
- At 20% and below: an empty outline, still grey (the black low state and a "!" badge were tried and dropped for now).
- Charging draws in grey, with the bolt badge (next line); the Tablet panel says "charging".
- Ruling (after Part 2, chosen on mocks): a badge 12 × 18 screen px left of the body, in the battery's colour. While charging, an upright bolt (grey, the level kept). Badge and body are centred together.
- Battery unknown (the desktop): no icon.
- It redraws only when the number of parts or the badge changes. It reads from
  `Battery`, which already updates each minute; no new timer.
- It is drawn above whatever page is open, so views don't each draw their own. On the
  5% "Battery empty" screen it doesn't show.

**Out-of-date line (the masthead)**

- The day and date stay where they are (the day's capitals level with the digit tops;
  the date one h2 line below it).
- When `DataSource.online` is false (nothing from the add-on for 5 minutes; that rule and
  its timer exist already, `m_offlineAfterMs`), a third line shows under the date: sans 16
  Bold black, "Last updated 10:42", the time from `lastMessageAt` in house time
  (`Fmt.clock`). When that time isn't today: "Last updated Sun 10:42". Before any message
  has arrived: "Not updated yet". (Calls: the day and the no-message text.)
- The line hangs one text line under the date, a little below the time's baseline (user,
  2026-11-30, after the visual diff: option A, "I like the alignment of the day name from
  before").
- It shows and hides with `online`, nothing else.
- The cooking view's column 3 (its time and date) gets the same line under its date. The
  photo and panel below follow it down while it shows.
- The Home card's "Offline since …" row (`offlineRows`) goes, on the dashboard and in
  the cooking view. The "Couldn't reach …" failure rows stay.

**Grey ✕ and grey controls** (mockups: `assets/2026-11-30-grey-x.png`,
`assets/2026-11-30-grey-controls.png`, column B)

- The ✕ becomes #555555 at the normal icon line weight (2; today's `x` is 3.25), wherever
  it shows on white: every page close (the calendar's `WeekView`, the recipe card, the
  picker, the contents page, every section page) and the timer row's dismiss.
- The timer and media controls become #555555 with their shapes unchanged (user chose
  "B, keep 3"; the pause has to balance the solid skip triangles): pause (bars still 3 wide), play, skip back, skip forward, and the media
  hero's volume down and up.
- The finished timer's white ✕ on its black row stays as it is: that row is meant to
  stand out. (Call.)
- Whether the existing `x`/`pause`/… files change or grey variants are added is the
  builder's call; nothing should still use the black versions on white afterwards.

### Part 3: the contents page and the page model

**The page model**

- One navigation object (QML; where it lives is the builder's call) holds the page on
  screen, `""` for the dashboard or one of `"contents"`, `"calendar"`, `"gallery"`,
  `"touch"`, plus later sections. It also holds `from`: `"contents"` when the page was
  opened from the contents page, otherwise `"dashboard"` (used by part 4's back swipe).
- Opening and closing go through it. Every change does the full refresh the views do
  today, about 2 s later, through the existing `RefreshPolicy`.
- The calendar's `weekOpen` and its rules move here and now cover every page: a page
  closes to the dashboard after 15 minutes without a tap and when a timer finishes (one
  already finished when it opened doesn't), opening cooking closes it, and none shows with
  cooking. This generalises the calendar's existing idle timer rather than adding one; it
  runs only while a page is open. It is new for the gallery, which today stays open.
  (Call: a wall display should come back to the dashboard, and the contents page's values
  would otherwise go stale.) The calendar's tests move with it.
- The gallery and Touch test become pages of it. `SystemMenu` and the long-press on the
  time are removed.
- Cooking stays driven by the add-on and isn't a page of the model. Opening Cook sends
  `cooking.picker` through `CookingNav` and closes the contents page; the cooking view's ✕
  still sends `cooking.close`. When the add-on opens cooking by itself, any open page
  closes, as the calendar does today.
- Opening Cook from contents sets a one-time "back to contents" flag, used only by part
  4's back swipe. It is cleared whenever cooking closes by any other route (the ✕, the
  add-on, another device, a `CookingNav` failure), and those all land on the dashboard.
  (Call.)
- While the add-on is unreachable (`DataSource.online` false, so nothing can be sent),
  the cooking view's ✕ (and part 4's swipe down) shows the dashboard locally instead of
  failing with "Close failed". If the add-on still has cooking open when it comes back,
  its push shows cooking again. (Call: otherwise an offline tablet is stuck in the
  cooking view.)
- The low-battery screen still hides everything, and a page open when it appears is
  closed.

**Ways in**

- A tap on the battery, from every view. The padding is only 16 tall, so the tap area
  (at least 44 × 44, centred across the page, its bottom on the screen's edge) reaches up
  into the empty space above the icon: on the dashboard the gutter between the second and
  third cards. It must not overlap any view's tap targets; the builder checks each view
  (exact size: builder's call). On the contents page itself the battery does nothing.
- From the cooking view too, which replaces the long-press on its time; the long-press
  goes from both the masthead and the cooking view.
- Part 4 adds a swipe up from the bottom centre, also from every view.

**The page** (mockups: `assets/2026-11-30-contents-page-1.png` and `-2.png`, with
made-up sections to show paging; the bottom-margin, masthead and ✕ choices are in
`assets/2026-11-30-battery-icon.png`, `-out-of-date.png` and `-grey-x.png`)

- Full screen, paper white. Title "Contents" serif Bold 36, its capitals on y 16, at x 16.
  The grey ✕ top right, placed as the calendar's (its glyph's right edge on the padding,
  in a 44 × 44 tap area).
- **Section list,** x 16 to 517.4 (columns 1-2), starting at y 84. One row per section,
  54 tall: the name serif Bold 24 at x 16, vertically centred, and a grey (#555555) › chevron
  18 px at the right edge. A #cccccc rule (`Theme.stroke`) above each row and under the
  last. The whole row is the tap target.
- **Pages:** 8 rows a page. With more, the list pages with the shared pager (`Pager`, as on
  the recipe card), at the list's bottom right, placed as on the recipe card (with part 2's
  rule: nothing below y 584); changed to up/down chevrons in part 4. One page: no pager. It always opens on page 1.
- **Sections at first,** in this order, each only when it has something to show:
  - Cook: when the add-on has a `cook` button (the actions card's buttons include
    `kind: "cook"`).
  - Calendar: when the data has `calendar.days`.
  - Art: when there's at least one artwork.
  - No placeholder rows for sections not built yet.
- **Tablet panel,** column 3 (x 549.3, 234.7 wide):
  - A #cccccc rule level with the list's first rule.
  - The label TABLET (`SectionLabel`) 14 below it.
  - Rows, sans 16, label grey and value black at +76: Battery ("60%", "60%, charging"),
    Updated (`lastMessageAt`, "2:46 pm"), Connection ("Connected" / "Not connected",
    from `DataSource.online`).
  - 20 below, full-width `TextButton`s 8 apart: Refresh data, Clean screen, Rotate 180°,
    Exit to reMarkable. They do what the menu's buttons do today (`handleMenu`).
  - At the bottom of the column, the menu's info line (Qt version, platform, screen,
    dpi), sans 14 grey.
  - A long-press on TABLET (800 ms, as the time today) opens Touch test.
- The values are read when the page opens and don't change while it's open.
- The mockups' Wi-Fi and Storage rows are dropped: the app doesn't know the Wi-Fi state
  apart from its own connection, and storage isn't needed. (Call.)

### Part 4: swipes

(2026-11-30, user) The battery tap is removed; the swipe up from the bottom centre is the only way to the contents page.
(2026-12-01, user) Back is a swipe in from the left edge (full height), not across the title; it goes up one level like a phone: recipe → picker → category list → dashboard or contents.

Thresholds from part 1. A swipe acts when the finger lifts; nothing moves during it.
Each tap target keeps working; a movement that is a swipe never also counts as a tap or
a long-press.

Part 1 results (2026-11-30, 59 gestures on the tablet, canvas px; 2.34 per design px; the
spike is branch `swipe-spike`, not merged):

- Taps moved 0–17 px (one sloppy tap 38), 43–104 ms; long-presses 2–7 px, 823–1460 ms.
- Swipes travelled 380–1391 px in 182–624 ms, sideways drift at most 15% of the travel.
- So: a swipe is a lift after more than 60 design px (140 px) of travel with its main
  direction at least twice the other; anything shorter stays a tap or long-press as today.
- Down from the top edge: every attempt started at y 0–2, ordinary downward swipes at 193
  or more. "From the top edge" = starting in the top padding (16 design px).
- Left to right across the title band (y 116–192) was always recognised.
- Up from the bottom edge (second round, 2026-11-30): six of seven attempts started on the
  screen's last row (y 1403, x 927–956); the seventh started at y 1344 and moved only 108,
  short of a swipe anyway. Eleven ordinary swipes up, started low as if scrolling a list,
  began at y 1255 or higher (x anywhere). With round 1 (1403, 1403, 1310 for the edge; an
  ordinary one at 1360), the rule is: "from the bottom edge" = starting within 4 design px
  of the bottom (y ≥ 1394), within 100 design px of the centre (x 702–1170), then a swipe
  up as above. 8 of 10 edge attempts pass, no ordinary swipe does; the misses started
  well up the screen and read as ordinary swipes (on a list they turn its page, elsewhere
  nothing).

- **Swipe up from the bottom centre** (starting in the bottom padding, around the
  battery's tap area) opens the contents page, from every view but the contents page.
- **Swipe down from the top edge** on any page closes it to the dashboard, the same as its
  ✕. On the cooking view it sends `cooking.close`, as its ✕ does. On the dashboard it
  does nothing.
- **Swipe left to right across a page's title area** goes back: to the contents page
  when `from` is `"contents"`, otherwise to the dashboard. The title area is the page's top
  band, from the padding to below the title (the calendar's day-header row; the recipe
  card's title; "Contents" itself, where back goes to the dashboard). From the cooking
  view opened from contents, back sends `cooking.close` and shows the contents page.
- **Swipe up or down on a list column that pages** turns its page: up shows the next
  page, down the previous. It does nothing on the first or last page. This applies to the
  contents list and to the recipe card's ingredients and method columns, each on its own,
  and to the picker's list.
- **Pagers change to up/down.** The shared `Pager` shows ˄ and ˅ (or up/down chevron
  icons) around the count instead of ‹ and ›, still tappable, ink when there's a page that
  way and track grey when not. Placement as part 2 left it (nothing below y 584).
- The gallery's tap thirds stay as they are.

### Docs

- `DESIGN.md`: the battery icon, the masthead's third line, the contents page, the grey ✕,
  the swipes, the pagers, and the Home card without "Offline since"; remove the long-press
  menu and the "folio line" note.
- `TODO.md`: close the contents page item.

## Tests

- Part 2: the battery on every view, in the padding, and no view's content or pager below
  y 584; the icon's parts at 100, 81, 80, 61, 60, 41, 40, 21, 20, 0 (4 4 3 3 2 2 1 1 0 0);
  always grey, the bolt badge while charging; hidden when unknown; no redraw from 79 to 61.
  The third line hidden while online, shown with today's time, with the day name for an
  earlier day, and "Not updated yet" without a message; the same in the cooking view; no
  "Offline since" row. The baseline screenshot updated.
- Part 3: the page model's transitions (open, close, from), with the calendar's existing
  close rules passing in their new home; the contents rows by data (no cook button, no
  calendar, no art); 9 sections page as 8 + 1; the Tablet panel's buttons call the same
  handlers; long-press on TABLET opens Touch test; the battery margin opens contents.
- Part 4: each gesture recognised from synthetic touch sequences at the thresholds and just
  under them; a swipe never fires a tap; up/down pager turns at first and last pages; back
  goes to `from`.

## Left to the builder

- Where the navigation object lives and how pages register.
- The battery icon as generated SVGs (5 levels × grey/black) or drawn in QML.
- The bottom-margin tap area's exact size, within the constraint above.
- How swipes are detected (a `MouseArea`/handler per region or one input layer), within
  "acts on lift, never also a tap".
- The up/down pager glyphs (text glyphs or icons), matching the current pager's weight.

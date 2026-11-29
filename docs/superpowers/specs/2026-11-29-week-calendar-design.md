# Calendar: a three-day view — design

Agreed with the user in conversation, 2026-11-29. Renders from a throwaway
spike of the real app: `assets/2026-11-29-week-busy.png` (a busy sample week,
7 am–11 pm), `assets/2026-11-29-week-quiet.png` (a normal week, 8 am–8 pm),
`assets/2026-11-29-week-3v5.png` (the 3-day vs 5-day comparison that settled
the column count). Sample data, frozen at Sunday 29 Nov 2026, 10:20 am.

## Intent

The user asked for "a large calendar view … one column per day, vertical
spacing by actual scheduled start/end, all day events at the top. The standard
stuff". It is the second "pop open the details" view after cooking: tap the
dashboard's TODAY list and see the next few days laid out like a paper
planner. 5 or 7 days were too cramped on the 10.3" panel; the user: "Should we
start with a 3 day layout? … maybe we just need a bigger screen before trying
to fit more."

## Goals

- Today and the next two days side by side, timed events placed by their real
  start and end, all-day events in a band at the top.
- Readable from a step back: titles not cut to a few letters in the normal case.
- Clear at a glance what's already done today (a now line; past events grey).
- Calm on e-ink: nothing redraws more than once every 15 minutes.

## Non-goals (this version)

- More than three days, paging to later days, a month view.
- Tapping an event for details; creating or editing events.
- Moving the open/closed state into the add-on (voice can come later, as with
  cooking).

## Approaches considered

**Data.**
1. **Chosen (user: "Fetch 3 days"):** the add-on's existing calendar fetch
   (every 5 minutes and on calendar changes) widens from today to today and the
   next two days, and the contract always carries them. The view opens
   instantly, even offline; the cost is a slightly bigger push.
2. Fetch the three days only when the view opens (like Cook's recipes): smaller
   everyday pushes, but every open waits on Home Assistant.

**Layout** (all rendered): 5 and 7 columns (too narrow: titles cut to ~12
characters at 7, overlapping events to 2 letters at 5); now line vs light grey
shading of past time (shading too faint on e-ink); outlined event boxes vs
left bars (boxes don't fit half-hour events) → **3 columns, a now line, left
bars**.

## The design

Sizes are design px (`Theme.px`), type from the existing scale. Reference
render: `assets/2026-11-29-week-busy.png`.

### Opening and closing

- Tap the TODAY list (its label or anywhere in it) on the dashboard to open the
  view. EventList has no taps of its own today, so one tap area over the whole
  list takes it *(checked in review)*. The open/closed state is the tablet's own
  (not sent to the add-on).
- × at the top right closes it. Opening and closing do a full refresh, as the
  cooking view does.
- The view replaces the whole dashboard (no side column): full width, 16 px
  page padding. It closes by itself after 15 minutes with no tap *(builder's
  call; a forgotten view shouldn't hide the dashboard)*, with the same full
  refresh as ×.
- While the cooking view is open the TODAY list isn't shown, so the two views
  never meet.

### Layout

- **No title.** The top row is the three day headers; × (a bare 24 px icon in a
  54 × 44 tap area, as on the recipe card) at its far right.
- **Day headers:** sans 16, "Sun 29", "Mon 30", "Tue 1 Dec" (the month is added
  on the 1st); today's in ink and bold, the others grey.
- **Columns:** an hour-label gutter at the left (x 16 to 59), then three equal
  columns (≈ 237.6 wide) with 6 px between them.
- **All-day band** under the headers: one-line boxes filled `Theme.ground`, sans
  14, elided. A multi-day all-day event is one continuous bar across its days.
  At most 2 rows; a day with more shows "+N more" (sans 14 grey) in its column
  on the last row. The app joins the same all-day title on consecutive days into
  one bar (no span field needed); all-day events stay deduplicated by title per
  day, as today.
- **Timed grid** below the band, to the bottom padding:
  - Hour labels sans 14 grey ("7 am", "noon", "1 pm"); faint hour rules
    (`Theme.track`) across the columns.
  - **Hour range** (one range shared by all three columns): start = earliest
    start among the three days' timed events, rounded down to the hour, no
    later than 8 am; end = the later of the latest end among events that end on
    the day they start and the latest real start of any event within the three
    days + 1 h (a continuation from the day before doesn't count as a start),
    rounded up, no earlier than 8 pm. In a normal week this
    gives ≈ 40 px an hour (8 am–8 pm); a 7 am–11 pm week ≈ 30.
  - **Events** are filled boxes *(changed 2026-11-29, see "Changes after the
    tablet")*: a box filled `Theme.ground` (#ececec) across its lane, the
    event's true length but at least one text line (22 px, so the line's
    capitals and descenders sit inside the fill), with a 3 px ink bar down its
    left; the hour rules are hidden under it. Title sans 14 on the fill (no
    white backing), the time in grey after the title ("Standup 9:30–10 am")
    when it fits on the first line, else on the next line when the event is
    tall enough, else the start only, else none. Long titles wrap in tall
    events (at spaces), elide in short ones. A "+N" is the same box. Lane
    packing treats every event as at least that line tall.
  - **Overlaps:** events whose real times overlap sit side by side in equal
    lanes; back-to-back events stack (2 px apart). At most 3 lanes; a 4th or
    later overlapping event shows as "+N" in the last lane.
  - **Past events** (ended before the now line's time): grey bar and grey text.
  - **An empty day** is just its header (and any all-day events) over the empty
    grid; blank is accurate, so no "nothing scheduled" text *(builder's call)*.
  - **Events past the grid's end** (late or overnight): the bar runs open to the
    grid's bottom edge, time text "10 pm ↓ until 1 am"; the next day's part
    starts open at the grid top with "from 10 pm". (Draw the arrow from a glyph
    the app's fonts have, or as a small icon; the spike's CJK-width arrow
    spaced oddly.)
- **Now line:** in today's column only, a 2 px ink line with a dot at its left
  at the current time, moved on the wall-clock quarter hour (:00, :15, :30,
  :45), not every minute: the view derives a quarter-hour time from the
  dashboard's per-minute clock and binds only to that. The rest of the view
  changes only when the data does.

### Data (add-on)

- The calendar fetch asks Home Assistant for today 00:00 through the day after
  tomorrow's end (three local days, the house time zone), same calendars as
  today (Todoist's excluded, `calendars_exclude` honoured; Mealie's meal-plan
  calendars included).
- Contract: `calendar.today` stays exactly as it is (the dashboard and the
  summary use it). New `calendar.days`: three entries, today first:
  `{"date": "2026-11-29", "events": [...]}`, each event as in `today`
  (`title`, `allDay` or `start`/`end` "HH:MM") plus, for an event clipped at a
  day boundary, `"from"`/`"until"` with the real start/end as "HH:MM" (and its
  date when not that day). An event ending exactly at midnight is not clipped.
  Exact field names are the builder's.
- `calendar.days[0]` must describe today exactly as `calendar.today` does today
  (same events, same "00:00"/"23:59" clamps); the new fields are additions, so
  the dashboard and the summary are unaffected *(settled in review)*.
- Add-on and app ship together; if `calendar.days` is missing anyway, the view
  shows today alone from `calendar.today` *(builder's call)*.
- Deduplication and ordering as `merge_events` does today, per day.
- At midnight the window moves with the existing midnight refetch.

## Changes after the tablet (2026-11-29)

The user saw the view on the tablet the same day and changed the events'
look: from left bars on a white backing to filled boxes ("Events" above),
picked from rendered options (bars, filled boxes, outlined boxes, a backing
under the rule). A box is drawn whatever the event's length, so the minimum
height grew from 18 to 22 px to keep one line of text inside it. A one-hour
tail under the last event (grid ending the hour after it) was tried and
dropped: the hour range is unchanged, and a box ending at the grid's end sits
2 px above the last rule. On the dashboard, an empty TODAY now reads "Nothing
scheduled" with a daily quote at the list's bottom (DESIGN.md, "Lists").

## Anti-goals

- Anything redrawing every minute. The now line moves at most every 15 minutes.
- A day that looks free because its events fall outside the shown hours: the
  range always covers every event's start.

## Left to the builder

- The tablet-side structure (a WeekView next to CookingView; how Dashboard
  switches).
- The lane-packing algorithm, within the rules above.
- Test fixtures: an empty day, a day of only all-day events, 3+ all-day events,
  a multi-day all-day event, overlapping and back-to-back events, a 15-minute
  event, an overnight event, events before 8 am / after 8 pm, now before the
  first and after the last event.

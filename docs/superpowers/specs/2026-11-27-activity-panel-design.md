# Activity panel: timers and media in place of the artwork — design

Agreed with the user in conversation, 2026-11-27.

## Intent

The artwork panel (column 3, from under the weather down to the cards) is the
calmest part of the dashboard. When something is going on that you'd glance
at from across the room, it should show that instead:

- **a timer** you set by voice (the kitchen timer use), counting down, and
  standing out when it's done, until it's dismissed;
- **media that's playing**: what, where, and the controls to pause or skip.

When nothing is going on, the day's artwork is back, exactly as today.

## Goals

- Timers set on a voice device show within a second or two, with a minute
  countdown and their finish time.
- A finished timer is unmissable (inverted) until dismissed, by tapping the
  panel or anywhere in Home Assistant.
- Media shows the player's name, title, artist and cover, with controls.
- Several timers and several players fit, in a predictable order.

## Non-goals (v1)

- `timer.*` helpers (no way to dismiss them in Home Assistant; the user doesn't
  use them). Phone-app timers until Home Assistant gives the app a timer list
  (core PR #193497, open).
- A media progress bar, volume, source or queue controls.
- Starting or pausing timers from the dashboard.
- Mentioning timers or media in the LLM summary.
- Compressing or diffing pushes (see Later).

## Anti-goals

- Anything that redraws on its own between clock minutes. The countdown moves
  only on the clock's minute tick (the same partial refresh the clock already
  costs); nothing ticks in seconds.
- The tablet talking to Home Assistant directly, or holding a Home Assistant
  token.
- A push from the add-on every minute while a timer runs.

## Constraints

- E-ink: every change is a refresh; large black areas ghost when they go
  white again. Partial updates on the minute tick are acceptable (the user
  said so of a progress bar).
- The panel is 234.7 × ~325 design px (column 3, `summaryTop` to `topBottom`;
  1 design px = 2.34 screen px). The tablet's e-paper renderer resamples images
  at their item size, so images are rendered at the exact screen size they're
  drawn at (the artwork's rule).
- Type: the 1.5× scale (DESIGN.md): 16 text, 24 (H3), 36 (H2), 80 (H1); 14 caps
  labels. Strokes ≥ 1.5 px; hit targets ≥ 44 px.
- Home Assistant 2026.12 (beta on the user's VM). Voice timers are visible only
  through the new `timer_list` platform (in 2026.12.0b0+): today only ESPHome
  voice devices that advertise timer support get one (`EsphomeTimerList`);
  Wyoming, VoIP and the phone apps are open PRs. The user will set up a
  reSpeaker XVF3800 with a XIAO ESP32-S3 on ESPHome; until then they use their
  phone, whose timers stay invisible.
- `timer_list` facts (verified in source): websocket `timer_list/item/subscribe`
  (per `entity_id`: a `timers` snapshot, then `change` events: created, paused,
  unpaused, time_changed, finished, cancelled, removed) and
  `timer_list/item/list`; read permission only. Timer dicts: `timer_id`,
  `name` (may be null), `status` (active | paused | finished | cancelled),
  `created_duration`, `total_duration`, `created_at`, `finishes_at`,
  `paused_remaining`, `ended_at`, `remaining`. Services: `timer_list.remove_timer`,
  `cancel_timer`, `add_time` (`timer_id`, `duration`), and others. Timers are
  in memory: a Home Assistant restart loses them. A list keeps the 10 most
  recent finished or cancelled timers until removed; the device does the
  ringing, Home Assistant only records `finished`.

## Approaches

- **Chosen: the add-on decides, the tablet draws.** The add-on follows every
  `timer_list.*` entity through `timer_list/item/subscribe` and media players
  through the state feed it already has, and adds one new piece to the
  dashboard data: what's active, with each timer's finish time and each
  player's details and cover address. The tablet works out the countdown
  itself on its clock tick, so the add-on pushes only on real changes. Covers
  are fetched and rendered by the add-on, served like the artwork. Taps go
  back over the existing action route.
- Rejected: the add-on sending the countdown text ("12 min") every minute.
  Simpler drawing, but a push a minute while a timer runs, for the same redraw
  the tablet's clock already does.
- Rejected: the tablet reading Home Assistant directly for covers or timers. It
  needs a Home Assistant token on the tablet and a second connection; all other
  data goes through the add-on.

## The design

### Redesign: rows (supersedes the panel's look below)

Agreed with the user after the first build, from rendered spikes (Sets A to
AC, 2026-11-27/28; the last ones are Set O for the rows, Set AB for the
countdown). It replaces the look and the taps of "What the panel shows" and
"Layout" below; the data, the add-on and the e-ink rules below still hold,
except where this section says otherwise.

The panel (column 3, 234.7 × 324.6 design px, ≈ 342.3 since the hero revision) is a stack of rows, one per
timer and per player, in one format. No collapsed or strip forms; the one
larger form is the hero player (below), for a lone player.

```
 PASTA TIMER                 ███  finished: the row inverted in place
 0 min                       ███  (and half the gap above and below)
                          ×  ███
 LAUNDRY TIMER
 40 min                           ≤ 90 min: big number + "min"
              ⏸        ×          pause (play while paused) and ×
 ROAST TIMER
 1 hr 31 min                      > 90 min: one small line
              ⏸        ×
 KITCHEN SPEAKER
 Kind of Blue             ┌────┐  song (serif), artist (grey)
 Miles Davis              │art │  cover right, 67 px
 ⏮       ⏸       ⏭      └────┘
```

All sizes are design px (× 2.34 for screen px). Rows have a 4 px inset on
the left and right.

**Timer row** (92 px tall):

- **Title**, the section-label style (sans caps 14, grey; white when
  inverted): the base name in capitals plus " TIMER" — "PASTA TIMER". The
  base name is the timer's name with a trailing "timer" removed (any case), so
  "Pasta timer" isn't doubled. An unnamed timer's base name is its length,
  from the add-on: "10 MIN", "1 HR 30 MIN", "2 HR", "30 SEC". A long base name
  is elided to fit and keeps the ending: "BREAD DOUGH PROO… TIMER".
- **The countdown**, from the minutes left, rounded up (the last minute reads
  "1 min"; a finished timer "0 min"); a paused timer shows its frozen
  remaining time the same way:
  - **90 minutes or less:** the number in H1 (the clock's face,
    Shippori Mincho B1 ExtraBold, 80 px, letter-spacing −1), then "min" in H2
    (serif Bold, 36 px) about 10 px after it, the capitals of "min" level with
    the digits' tops.
  - **More than 90 minutes:** one line at 36 px, its tops at that same level,
    from the left inset: the numbers in the clock's face at 36 px, "hr" and
    "min" in the "min" style, word spaces between: "1 hr 31 min"; "2 hr" when
    the minutes are 0. From 10 hours (600 minutes) only the hours, rounded up:
    "11 hr". (The small line tells a timer hours away from one minutes away at
    a glance; h:mm was rejected because it reads as a clock time.)
- No "done 3:27" line and no "paused" line (the play icon says paused).
- **Two bare icons** (no circles), 24 px, each centred in a 54 × 44 px tap
  area; the two areas are flush with the row's right edge (the first starts at
  width − 108), and both icons are centred on one line, placed so the pause
  glyph's bottom sits on the big digits' baseline (the same place on every
  timer row, whichever countdown form it shows): pause (play while paused),
  then ×.
- **Taps:** pause → pause the timer; play → resume it; × → cancel it. A tap
  anywhere else on a running or paused row also pauses or resumes it.
- **Finished:** the row inverted (black fill, white text and ×), "0 min", the
  pause slot empty. The black also covers half the gap to a neighbouring row
  or the "+k more" line (8 px), but not past the panel's top or bottom. A tap
  anywhere on it, × included, dismisses it.
- **Pending** (as in the first build): a tap shows at once; a cancelled or
  dismissed timer keeps its row until the add-on confirms, so a second tap
  can't land on the row below.
- "+1 min" is gone (nowhere on the dashboard).

**Player row** (108 px tall):

- **Title:** the player's name (as before), section-label style, one line,
  elided.
- **The song title** (serif Medium 16) and **the artist** (sans 16, grey),
  one line each, elided 8 px before the cover (or the right inset when there's
  no cover).
- **⏮ ⏯ ⏭** as bare 24 px icons, each centred in a 54 × 44 tap area, the
  first area starting 9 px left of the inset so its glyph lines up with the
  text, on a 54 px step (the Lights card's rhythm), below the artist with room
  for the full 44 px areas. ⏯ shows play while the player is paused.
  Previous and next only when the player supports them; their slots stay
  empty otherwise.
- **The cover:** 67 px square (157 screen px), right-aligned at the inset,
  its top level with the song title's capitals and its bottom level with the
  icons' glyphs, clear of the third tap area. No cover: nothing there (no
  placeholder), and nothing else moves.

**Icons** (all bare 24-unit icons; `tools/make_icons.py`):

- × : two diagonals from (4.625, 4.625) to (19.375, 19.375), 3.25-unit round
  stroke, so it is 18 units tall ink to ink, the pause glyph's height; plus a
  `-white` variant.
- pause: two filled bars, 3-unit rects with rounded corners (rx 1) at x 6
  and 15, y 4 to 20, drawn with the 2-unit stroke: 5 units of ink each, an
  ink gap of 4 units, centred.
- play, skip-back, skip-forward: the existing solid ones.

**Stack and overflow:** rows 16 px apart from the panel's top. A row is shown
only whole; when rows are left over, a last "+k more" line (sans 16, grey) 12
px under the last row counts them, as on the Home card, and room for it is kept
only when it's needed. In the 342.3 px panel, two timers and a player fit (324
px), three timers (308) and a timer and two players (340); three players don't
(the third becomes "+1 more"), and four timers show three, then "+1 more"
(340.8).

**Order:** timers by completion time, earliest first — finished ones by when
they finished, then running ones by when they'll finish and paused ones as if
resumed now — so a timer that finishes stays where it was. Then players, most
recent first. Timers above players.

**Add-on changes:**

- the unnamed timer's name: its length in the countdown's words, "10 min",
  "1 hr 30 min", "2 hr", "30 sec";
- the order above;
- actions `timer.pause` and `timer.resume` {entity, timer} →
  `timer_list.pause_timer` / `timer_list.unpause_timer`; `timer.add` goes;
- covers rendered at one size, 157 px square (`media/<key>-row.png`),
  instead of full and strip.

### Hero player (one player, no timers)

Agreed with the user from rendered spikes (2026-11-28; the last is
`assets/2026-11-28-activity-hero.png`). When music is the only thing going
on, the player gets most of column 3, like the artwork it replaces.

**When:** no timers, exactly one active player, and that player has a cover.
Anything else uses the rows above: two players, any timer, no cover, or a
cover that fails to load. When a timer appears, the hero becomes a player
row under it; when the timer goes, the hero comes back.

```
 SPOTIFY
 ┌──────────────────┐
 │                  │   cover, 209 px square, at the left inset
 │      cover       │
 │                  │
 └──────────────────┘
 Kind of Blue           title (serif), artist (grey), one line each
 Miles Davis
 🔉   ⏮   (⏸)   ⏭   🔊  five buttons across the column
```

All sizes design px; the panel is 234.7 × 324.6; insets 4 px left and right.

- **Label:** the player's name in the section-label style, at the top like a
  row's title (line-box top at the inset).
- **Cover:** 209 px square, left edge at the inset, its top **10 px below the
  label's baseline** (visible gap). Rendered by the add-on at 489 screen px.
- **Title and artist:** the row's styles (serif Medium 16; sans 16 grey),
  one line each, elided at the right inset. The title's capitals start
  **10 px below the cover** (the same visible gap as above the cover).
- **Buttons:** five slots splitting the width between the insets (226.7 /
  5 ≈ 45.3 px each, 44 tall), icons centred: volume down, previous,
  play/pause, next, volume up. Play/pause is the action cards' circle button
  (36 px circle, 1.5 px stroke, 18 px icon), the others bare 24 px icons.
  The play circle's top is **8 px below the artist's baseline**; its bottom
  is the panel's bottom (324.6). The tap areas may hang up to 4 px below the
  panel, as the rows' do; the text isn't tappable, so the tap areas may also
  overlap the space under the artist line.
- **Volume:** a tap steps the volume (`media_player.volume_down` /
  `volume_up`, Home Assistant's own step). The volume buttons show only when
  the player supports volume (`supported_features` has VOLUME_SET 4 or
  VOLUME_STEP 1024); their slots stay empty otherwise, like previous/next
  without support. Nothing about the volume is drawn, so a volume change
  doesn't redraw anything.
- **Icons:** volume-down and volume-up are new: a solid speaker body
  (`M10 6 6 9.5H2.5v5H6l4 3.5z`, filled) and one wave
  (`M14 9.5a3.5 3.5 0 0 1 0 5`) or two (`… M20 5.5a9 9 0 0 1 0 13`), round
  3.25-unit strokes, matching the × and the solid skips.
- **Taps:** as the row's: play/pause optimistic with confirm/revert; previous,
  next and the volume steps send and report a failure ("Couldn't reach
  Spotify").
- **E-ink** *(my call)*: when the hero goes (to rows or to the artwork), a
  full refresh soon after, as when black goes, so the cover doesn't ghost.

**The artwork panel** gets the same caption gap: its title's capitals 10 px
below the image (today 10 px to the line box, about 15.6 visible). The
dashboard's reference screenshot changes accordingly.

**Add-on changes:** covers are rendered at two sizes, `row` (157) and `hero`
(489), served as `media/<key>-row.png` and `media/<key>-hero.png`; each
player carries `canVolume` (bool) in the contract; actions
`media.volume_down` and `media.volume_up` {entity}.

#### Hero revision: gutters 32, label level with the summary (supersedes the hero's geometry above)

Agreed with the user after seeing the hero on the tablet and many full-dashboard
renders (2026-11-28; `assets/2026-11-28-activity-hero-v2.png` and
`assets/2026-11-28-artwork-v2.png`). Design px.

- **Gutters:** the gap under the weather (`Theme.headerGap`, was 34) and the
  gap above the cards (`Theme.cardsGap`, was 48) are both **32**, the same as
  the gap between the columns. The summary paragraph stays at the column top
  (no summary title). Column 3 becomes ≈ 234.7 × 342.3.
- **Artwork:** the image from the column top (as now), its caption's title
  capitals **12** below the image (was 10). With a one-line caption the box is
  ≈ 234.6 × 292 (0.80); the add-on renders the art panels at **0.80** (was
  0.88) and bumps its render version, so cached works are re-rendered once.
- **Hero, edge to edge** (no 4 px inset): label, title and artist at x = 0.
  - **Label** ("SPOTIFY · <device>", see below): its capitals level with the
    summary's first-line capitals.
  - **Cover:** **232** square (543 screen px), left edge at x = 0, its top
    **12** below the label's baseline. (A full-width cover doesn't fit with this
    spacing; 232 is the largest whole size whose controls' tap areas stay within
    half the cards gutter, and divides more evenly than 232.5.)
  - **Caption:** the title's capitals **12** below the cover; the artist line
    under the title. Both elide at the column's right edge.
  - **Controls:** the play circle's top **12** below the artist's baseline;
    the five slots split the **cover's width** (232 / 5 = 46.4), from x = 0, so the
    controls are centred under the cover. The circle ends ≈ 11.5 into the cards
    gutter and its tap area ≈ 15.4 (tap areas may reach half the gutter, 16).
- **Add-on:** the hero cover is rendered at **543** px (was 489).
- **Spotify's title** names the device it plays on: for a player of the
  `spotify` integration with a `source`, the player name is "Spotify ·
  <source>" ("SPOTIFY · KITCHEN SPEAKER"); without one, the device name as
  before. Other players' `source` (a TV's input) is never used.

### What the panel shows (first build; see the redesign above)

The panel shows the artwork when there's nothing active. Otherwise:

**Timers** (only `active`, `paused` and `finished`; never `cancelled`), each:

- its name: the timer's `name`, else its length ("10-minute timer", from
  `created_duration`);
- running: a large minute countdown ("12 min", rounded up, so the last minute
  reads "1 min" until it finishes) and "done 6:42" (the finish time in the
  house's time zone, the clock's style);
- paused: the frozen remaining time and "paused";
- finished: the block inverted (white on black), "PASTA" and "done 6:42",
  until dismissed, or until 24 hours after it finished (`ended_at`), when it
  drops off on its own (user: "clearing after 24 hours seems like a safe
  default"). Stopping the ringing on the device may not dismiss it in Home
  Assistant, and a list keeps up to ten finished timers, so without the limit
  stale ones would pile up and come back after every add-on restart. The user
  wants rendered alternatives (inverted, heavy outline, …) compared during the
  build before the look is final.

Order: finished first, then running and paused by finish time, soonest first.
The first running timer is the large one; further timers are one line each
(name, minutes). Taps (each ≥ 44 px):

- a finished timer: anywhere on it dismisses it (`timer_list.remove_timer`);
- a running timer: "+1 min" (`add_time`, 1 minute) and "Cancel"
  (`cancel_timer`);
- anywhere else on the panel (a cover, a title, empty space) does nothing.
  While the artwork is hidden, the gallery isn't reachable; the user is fine
  with that.

**When it doesn't all fit** *(my call)*, in this order of importance:

1. Finished timers. One is a full inverted block; with two or more, each is an
   inverted line ("PASTA · done 6:42"), at most two, then "+N more done".
2. Running and paused timers. The soonest is the large one, with its buttons,
   unless a finished timer is showing: then every running timer is a one-line
   row (name, minutes), without buttons.
3. Player strips, most recent first.

Whatever doesn't fit is counted in a last "+N more" line. The add-on sends
everything active; the tablet decides what fits.

**Media players**, each:

- the player's name: its device's name (Home Assistant's device registry, as
  the summary facts already use), else the entity's `friendly_name`;
- the title (`media_title`) and artist (`media_artist`); the cover
  (`entity_picture`), in greyscale; a music icon when there's no cover;
- controls: previous / play-pause / next on the full panel; play-pause on a
  strip. Previous and next only when the player supports them
  (`supported_features`).

Which players: every `media_player.*`, minus an optional `media_exclude` list
(like `calendars_exclude`). A player counts while `playing`, and while
`paused` for up to 15 minutes after it paused (then the artwork returns); not
when `idle`, `off`, `standby`, unavailable. Order: most recently started (or
paused) first.

**Layout**, by what's active:

| Active | Panel |
|---|---|
| nothing | the artwork |
| one player, no timer | full media panel: name label, large cover, title (serif), artist (grey), ⏮ ⏯ ⏭ |
| two or more players, no timer | strips: small cover, title, player name, ⏯; stacked, most recent first |
| timers, no player | the timers, full panel |
| timers and players | the timers at the top, player strips below |
| a finished timer | its inverted block at the top of whatever else shows |

When strips run out of room, the last line reads "+N more" (like the to-do
list). Rough capacity: about four strips alone, two under a running timer.

Sketches (not to scale):

```
 one player               timers and players         finished
 ┌─────────────────────┐  ┌─────────────────────┐   ┌█████████████████████┐
 │  LIVING ROOM SONOS  │  │  PASTA              │   █  PASTA              █
 │  ┌───────────────┐  │  │  12 min             │   █  done 6:42          █
 │  │  cover        │  │  │  done 6:42          │   └█████████████████████┘
 │  └───────────────┘  │  │  [+1 min] [Cancel]  │    ▣ So What          ⏯
 │  So What            │  │  ─────────────────  │      Living Room
 │  Miles Davis        │  │  ▣ So What        ⏯ │
 │   ⏮     ⏯     ⏭    │  │    Living Room      │
 └─────────────────────┘  └─────────────────────┘
```

### Data: one new piece

`activity` in the dashboard data (contract), alongside `cards`:

```json
"activity": {
  "timers": [{"entity": "timer_list.kitchen_satellite", "id": "01J…", "name": "Pasta",
              "status": "active", "finishesAt": "2026-11-27T18:42:00-08:00",
              "remaining": null}],
  "media":  [{"entity": "media_player.living_room", "player": "Living Room Sonos",
              "title": "So What", "artist": "Miles Davis", "state": "playing",
              "cover": "/media/<id>-strip.png?v=<rev>", "canSkip": true}]
}
```

- `name` is already the display name (the fallback "10-minute timer" made by
  the add-on).
- `finishesAt` is ISO with offset; the tablet converts to the house's zone
  (the `timeZone` it already uses). `remaining` (whole seconds) only when
  paused.
- `activity` is omitted (or empty) when nothing is active; the tablet then
  shows the artwork. Older tablets ignore the key.
- A timer moving between states, a track changing, or a player starting,
  stopping or crossing its 15 paused minutes, changes `activity` and so
  pushes. Nothing else does: no pushes for the countdown.

### Add-on

- **Timer lists:** at startup and on every reconnect, find the `timer_list.*`
  entities (from the states it reads) and `timer_list/item/subscribe` to each;
  keep each list's timers from the snapshot and change events. A new voice
  device added later needs an add-on restart (documented). A failed or
  refused subscription is logged once and leaves that list empty.
- **Media players:** watch every `media_player.*` not excluded, through the
  existing state subscription. The 15-minute paused cut-off needs a rebuild
  at that moment: schedule one when a player pauses. Likewise the 24-hour
  limit on finished timers.
- **Covers:** fetch `entity_picture` from Home Assistant (a relative
  `/api/media_player_proxy/…` URL with its own token, under the same base URL
  the add-on uses for Home Assistant), render it greyscale like the artwork at
  the two sizes it's drawn (full panel and strip), and serve them at
  `/media/<id>-full.png` and `/media/<id>-strip.png` behind the dashboard
  token, with `rev` = a hash of the picture URL so the tablet refetches per
  track. Keep only the covers currently shown (a small cache, cleared as
  players stop). A cover that fails shows the music icon.
- **Actions** (the existing `/action` route and its confirm/revert flow):
  - `timer.dismiss` {entity, id} → `timer_list.remove_timer`
  - `timer.cancel` {entity, id} → `timer_list.cancel_timer`
  - `timer.add` {entity, id} → `timer_list.add_time` (1 minute)
  - `media.play_pause` / `media.next` / `media.previous` {entity} →
    `media_player.media_play_pause` / `media_next_track` /
    `media_previous_track`.
- **Options:** `media_exclude: []` (media player entity ids to leave out).
  Timer lists need no option.

### Tablet

- A new panel component in place of `Artwork` when `activity` has anything;
  the artwork otherwise. The countdown recomputes on the clock's minute tick.
- The inverted block is a black fill with white text and icon variants
  (`-white` icons exist for that). When it clears, the tablet does a full
  refresh about 2 s later, without waiting for the usual 30 s of idle
  (a new "refresh soon" request to `RefreshPolicy`), so the black doesn't
  ghost. *(My call.)*
- A tap shows at once and settles when the add-on confirms, like the other
  controls; a dismissed finished timer disappears at once.
- Covers draw through the same image path as the artwork (dithered at screen
  pixels).

## Later

- Compress or diff pushes to save the tablet's radio time (the whole dashboard
  goes over the wire on every change today): permessage-deflate if Qt's
  WebSocket client supports it, or sending only what changed.
- `timer.*` helpers, and phone timers once the mobile app has a timer list.
- Starting a timer from the dashboard.
- Tapping a cover opens a screen for that media player (user: "eventually",
  not now).

## Left to the builder

The exact sizes and positions within the panel (on the type scale and spacing
tokens), the inverted alternatives to render for the user, the music icon, how
covers are cropped (square, centred), the cover cache's size, names for code
and tests, and how the add-on finds new timer lists if a restart proves
annoying.

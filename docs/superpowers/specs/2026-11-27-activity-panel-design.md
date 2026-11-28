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

### What the panel shows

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

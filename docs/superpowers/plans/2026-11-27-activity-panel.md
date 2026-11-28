# Activity Panel Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers-extended-cc:subagent-driven-development (recommended) or superpowers-extended-cc:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** While a voice timer runs or media plays, the artwork panel shows the timers and players instead, with controls; a finished timer is inverted until dismissed.

**Architecture:** The add-on follows every `timer_list.*` entity (websocket `timer_list/item/subscribe`) and every media player (the existing state subscription), and adds an `activity` piece to the dashboard data, pushed only on real changes. It renders media covers like the artwork and serves them under `/media/`. The app draws an activity panel in place of `Artwork`, works out countdowns on its clock tick, and sends taps over the existing action route.

**Tech Stack:** Python 3 add-on (aiohttp, Pillow, pytest `-W error`), Qt 6 Quick app (QML, Qt Quick Test), Home Assistant websocket API.

**Spec:** `docs/superpowers/specs/2026-11-27-activity-panel-design.md`

## Global Constraints

- **Contract** (exact; omitted when nothing is active):
  ```json
  "activity": {
    "timers": [{"entity": "timer_list.kitchen", "id": "01J…", "name": "Pasta", "status": "active",
                "finishesAt": "2026-11-27T18:42:00-08:00", "remaining": null}],
    "media":  [{"entity": "media_player.living_room", "player": "Living Room Sonos", "title": "So What",
                "artist": "Miles Davis", "state": "playing", "cover": {"key": "living_room", "rev": "3f9a01c2be"},
                "canPrevious": true, "canNext": true}]
  }
  ```
  This refines the spec's example: `cover` is `{key, rev}` (not one address) because the tablet draws two sizes, and
  `canSkip` is split into `canPrevious`/`canNext` because the spec shows each button only when supported.
  `status` ∈ active | paused | finished (never cancelled). `finishesAt`: ISO 8601 with the house's offset; for a finished timer, when it finished. `remaining`: whole seconds, only when paused, else null. `cover`: null when the player has no picture. Strings may be null except `entity`, `id`, `name`, `status`, `player`, `state`.
- **What counts:** a timer while active or paused; a finished timer for 24 hours after it finished (`ended_at`), unless removed sooner; a media player while `playing`, or `paused` for up to 15 minutes after its state changed (`last_changed`). Never `cancelled` timers or `idle`/`off`/`standby`/`unavailable` players.
- **Order:** timers: finished first (most recently finished first), then active and paused by when they'd finish (paused: now + remaining), soonest first. Media: most recent `last_changed` first.
- **Names:** a timer's `name`, else its length: "10-minute timer" (`created_duration` rounded to minutes; under a minute "45-second timer"). A player's device name (registry), else `friendly_name`, else its object id.
- **Covers:** served at `/media/<key>-<kind>.png?v=<rev>`, `kind` ∈ full | strip, behind the dashboard token. `key` = the player's object id; `rev` = first 10 hex chars of sha1 of its `entity_picture`. Rendered greyscale, square, centre-cropped, at exactly 374 × 374 (full, `Theme.px(160)`) and 94 × 94 (strip, `Theme.px(40)`) screen px. Only covers of players currently in `activity` are kept.
- **Actions** (allowlisted: the entity must be a discovered timer list or a watched media player):
  `timer.dismiss` {entity, timer} → `timer_list.remove_timer`; `timer.cancel` {entity, timer} → `timer_list.cancel_timer`; `timer.add` {entity, timer} → `timer_list.add_time` with `duration` 60 s
  (the timer's id travels as `timer`: the app's `DataSource::send` uses `id` for its own request id); `media.play_pause` / `media.next` / `media.previous` {entity} → `media_player.media_play_pause` / `media_next_track` / `media_previous_track`. Service data for timer_list: `{"timer_id": id}` (+ `duration`), target the entity.
- **Option:** `media_exclude: []` (media player entity ids to leave out), like `calendars_exclude`.
- **E-ink:** nothing redraws between clock minutes. Countdowns update only on the clock's minute tick. Covers and taps follow existing patterns (`Theme.artSource` image provider; actions `send` → `actionResult`, optimistic then revert with "Couldn't reach …").
- **Type and size:** the 1.5× scale (16, 24, 36, 80; 14 caps labels; 18 reading); strokes ≥ 1.5 px; hit targets ≥ 44 design px; the panel is column 3 from `summaryTop` to `topBottom` (234.7 × ~324.6 design px).
- Never print or log tokens. No remote; never push. Commit trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Tests: `addon/.venv/bin/pytest -q addon/tests -W error`; app `cmake --build build-desktop && ctest --test-dir build-desktop`; baseline check `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software ./build-desktop/inkdash --freeze-clock --screenshot out/check.png && .venv/bin/python tools/screenshot_diff.py app/tests/baseline/dashboard.png out/check.png` → `identical` (the sample data has no activity, so the dashboard must not change).

**User decisions (already made):**
- "If there are active timers etc, I think I want the artwork to swap out for showing the timer. Similar for actively playing media."
- Media: "just the artwork and controls is enough" (no progress bar); "include the name of the device playing media"; "If there are multiple players, can we stack the smaller versions?"
- Finished timer: "inverting the colors? Until it's dismissed in HA or we tap it which would trigger the dismiss in HA"; "Inverted is probably the way to go, but we can compare some different options rendered out once we get to that point."
- "Clearing after 24 hours seems like a safe default."
- "While artwork is hidden, it's okay the gallery is not reachable. Taps on album covers should eventually pop a screen for that media player, but we don't need that now."
- Timer source: voice timers via `timer_list` (the user will set up a reSpeaker XVF3800 on ESPHome; phone timers stay invisible for now). Compression of pushes: "Not a v1 need".

## Review Focus

1. **Home Assistant restarts or the connection drops:** timer lists are resubscribed and the snapshot replaces stale timers (no ghost timers). Test in Task 1.
2. **A timer list is unavailable** (the voice device offline, subscribe refused): logged once, that list is empty, everything else works. Test in Task 1.
3. **A paused player crosses 15 minutes, or a finished timer 24 hours, with no other event:** the panel still changes at that moment. Test in Task 4.
4. **A player without a picture, or whose picture fails to download:** shows the music icon; no crash, no endless retries. Tests in Tasks 5 and 9.
5. **A timer whose `finishes_at` is in UTC:** shown in the house's time ("done 6:42"), whatever the tablet's zone. Test in Task 8.

---

### Task 1: Follow timer lists in the Home Assistant client

**Goal:** `HAClient` subscribes to given `timer_list.*` entities and keeps each list's timers current, across reconnects.

**Files:**
- Modify: `addon/inkdash_bridge/ha.py`
- Modify: `addon/tests/fakeha.py`
- Test: `addon/tests/test_ha.py`

**Acceptance Criteria:**
- [ ] `TIMER_LISTS = "timer_list"` is the change-callback key; `HAClient.timer_lists: dict[str, dict[str, dict]]` (entity id → timer id → timer dict as Home Assistant sends it)
- [ ] `HAClient.run(entity_ids, on_change, timer_lists: Iterable[str] = ())` subscribes `{"type": "timer_list/item/subscribe", "entity_id": eid}` for each, after the notification subscription, on every connection
- [ ] `apply_timer_list(store: dict[str, dict], event: dict) -> bool`: a `{"type": "timers", "timers": [...]}` event replaces the store; `{"type": "change", "event_type": e, "timer": t}` sets `store[t["timer_id"]] = t`, except `removed`, which deletes it; returns whether anything changed
- [ ] A refused or unanswered subscription logs one warning (no token in it), leaves that list empty (clearing what an earlier connection held, with a change callback), and keeps the connection
- [ ] Reconnecting resubscribes; the new snapshot replaces the old timers

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Extend the fake.** In `FakeHA`: `self.timer_lists: dict[str, list[dict]] = {}` (served as the snapshot), `self.timer_lists_supported = True` (False → `unknown_command` error), and `async def timer_change(self, entity_id: str, event_type: str, timer: dict)` that sends `{"id": sub_id, "type": "event", "event": {"type": "change", "event_type": event_type, "timer": timer}}` to every socket subscribed to that list. A subscribe for an entity not in `timer_lists` gets `{"success": false, "error": {"code": "not_found", …}}`.
- [ ] **Step 2: Write the failing tests** in `test_ha.py`:
  - `test_timer_list_snapshot_and_changes`: snapshot with one active timer → `client.timer_lists["timer_list.kitchen"]` has it by `timer_id`; a `created` change adds one; `finished` replaces its status; `removed` deletes it; each triggers the callback with `{TIMER_LISTS}`.
  - `test_timer_list_unavailable_is_empty_and_harmless`: a subscribe error → that list is `{}`, one warning logged, states still flow.
  - `test_timer_lists_resubscribe_on_reconnect`: after the fake drops the socket and the list's timers change on the fake, the client's list equals the new snapshot (the old timer is gone).
  - `test_apply_timer_list` (pure): the three event shapes and the `False` returns when nothing changes.
- [ ] **Step 3: Run them to see them fail.**
- [ ] **Step 4: Implement** following the notification subscription's pattern (`_notif_sub_id` → a `dict[int, str]` of subscription id → entity id; `_read` routes `event` messages by id).
- [ ] **Step 5: Run the suite.**
- [ ] **Step 6: Commit** — `HA client: follow timer lists`

```json:metadata
{"files": ["addon/inkdash_bridge/ha.py", "addon/tests/fakeha.py", "addon/tests/test_ha.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["TIMER_LISTS key and HAClient.timer_lists store", "run(..., timer_lists=) subscribes timer_list/item/subscribe per entity each connection", "apply_timer_list handles timers snapshot, change, removed", "refused subscription: one warning, empty list, connection kept", "reconnect resubscribes and the snapshot replaces old timers"], "modelTier": "standard"}
```

---

### Task 2: The activity piece (pure)

**Goal:** A pure function turns timer lists and media player states into the contract's `activity` piece, and says when it will next change on its own.

**Files:**
- Create: `addon/inkdash_bridge/sources/activity.py`
- Test: `addon/tests/test_activity.py`

**Acceptance Criteria:**
- [ ] `activity_piece(states: States, timer_lists: Mapping[str, Mapping[str, dict]], media_players: Sequence[str], now: datetime, tz: ZoneInfo, device_names: Mapping[str, str]) -> tuple[dict | None, datetime | None]` returns `(piece, next_change)`: `piece` is `None` when nothing counts
- [ ] Timers and media exactly as the Global Constraints' contract, "what counts", order and names
- [ ] `next_change` is the soonest future moment a paused player passes 15 minutes or a finished timer 24 hours; `None` if neither
- [ ] `created_duration` and `paused_remaining` are accepted as numbers of seconds or "H:MM:SS" strings; timestamps as ISO strings with offset (UTC or not)
- [ ] `canPrevious`/`canNext` from `supported_features` bits 16 and 32; `cover` null without `entity_picture`

**Verify:** `addon/.venv/bin/pytest -q addon/tests/test_activity.py -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** (`NOW = 2026-11-27 18:30 local`, `TZ = America/Los_Angeles`; helpers `timer(id, status, name=None, finishes=…, ended=…, created=600, remaining=None)` and `player(eid, state, since=NOW, **attrs)`):
  ```python
  def test_nothing_active_is_none():
      assert activity_piece({}, {}, [], NOW, TZ, {}) == (None, None)

  def test_running_and_paused_timers_soonest_first():
      lists = {"timer_list.k": {"a": timer("a", "active", "Pasta", finishes=at(+12)),
                                "b": timer("b", "paused", remaining=300),          # would finish at +5
                                "c": timer("c", "cancelled")}}
      piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
      assert [t["id"] for t in piece["timers"]] == ["b", "a"]
      assert piece["timers"][1] == {"entity": "timer_list.k", "id": "a", "name": "Pasta", "status": "active",
                                    "finishesAt": "2026-11-27T18:42:00-08:00", "remaining": None}
      assert piece["timers"][0]["remaining"] == 300 and piece["timers"][0]["name"] == "10-minute timer"

  def test_finished_first_and_dropped_after_24_hours():
      # finished 2 h ago and 25 h ago; the old one is gone, next_change is when the new one turns 24 h
  def test_unnamed_short_timer_is_named_in_seconds():   # created 45 → "45-second timer"
  def test_utc_timestamps_come_out_in_house_time():     # finishes_at "...Z" → "-08:00" string, same instant
  def test_media_playing_and_recently_paused():
      # playing (since -2 min), paused since -10 min (counts), paused since -20 min (doesn't), idle (doesn't)
      # order: most recent last_changed first; next_change = the -10 min one's +15 min
  def test_media_fields():
      # device name wins over friendly_name; cover {"key": "living_room", "rev": sha1(picture)[:10]};
      # supported_features 32 only → canNext True, canPrevious False; no entity_picture → cover None
  ```
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement `activity_piece`** in `sources/activity.py`, beside the other sources; `PAUSED_FOR = timedelta(minutes=15)`, `FINISHED_FOR = timedelta(hours=24)` as module constants.
- [ ] **Step 4: Run them.**
- [ ] **Step 5: Commit** — `Activity: timers and media as a contract piece`

```json:metadata
{"files": ["addon/inkdash_bridge/sources/activity.py", "addon/tests/test_activity.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests/test_activity.py -W error", "acceptanceCriteria": ["activity_piece signature returns (piece|None, next_change|None)", "contract fields, counting rules, order and names exactly as Global Constraints", "next_change is the soonest 15-min paused or 24-h finished crossing", "durations as seconds or H:MM:SS; timestamps with any offset", "canPrevious/canNext from supported_features 16/32; cover null without entity_picture"], "modelTier": "standard"}
```

---

### Task 3: `activity` in the contract, and the `media_exclude` option

**Goal:** The contract carries `activity` when something is active, and the add-on accepts `media_exclude`.

**Files:**
- Modify: `addon/inkdash_bridge/build.py` (`Inputs`, `Memo`, `build_contract`)
- Modify: `addon/inkdash_bridge/options.py`, `addon/config.yaml`, `addon/DOCS.md` (options table), `addon/dev/options.example.json`
- Modify: `README.md` (the contract table)
- Test: `addon/tests/test_build.py`, `addon/tests/test_options.py`

**Acceptance Criteria:**
- [ ] `Inputs.timer_lists: dict[str, dict[str, dict]] = {}` and `Inputs.media_players: list[str] = []`; `Memo.activity_next: datetime | None = None`
- [ ] `build_contract` adds `"activity"` (after `"cards"`) only when `activity_piece` returns a piece, and stores its `next_change` in `memo.activity_next`
- [ ] The golden contract is unchanged (the fixture has no timers or players)
- [ ] `Options.media_exclude: tuple[str, ...] = ()`, parsed like `calendars_exclude`; schema `media_exclude: [str]`, default `[]`
- [ ] README's contract table has an `activity` row describing the shape and when it's present

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass, golden unchanged

**Steps:**

- [ ] **Step 1: Write the failing tests:** `test_activity_in_the_contract_only_when_active` (fixture inputs plus one active timer list → `contract["activity"]["timers"][0]["name"]`; without → `"activity" not in contract`; `list(contract)` ends with `"cards", "activity"` when present); `test_memo_keeps_the_next_activity_change`; `test_media_exclude_parses` (`{"media_exclude": ["media_player.tv"]}` → `("media_player.tv",)`; absent → `()`).
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement**, then the schema, default, DOCS row ("Media player entity IDs to leave out of the activity panel (a TV that reports playing whenever an app is open)."), example and README row.
- [ ] **Step 4: Run the suite** (golden unchanged).
- [ ] **Step 5: Commit** — `Contract: activity; option media_exclude`

```json:metadata
{"files": ["addon/inkdash_bridge/build.py", "addon/inkdash_bridge/options.py", "addon/config.yaml", "addon/DOCS.md", "addon/dev/options.example.json", "README.md", "addon/tests/test_build.py", "addon/tests/test_options.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["Inputs.timer_lists, Inputs.media_players, Memo.activity_next", "activity after cards only when present; next_change kept in memo", "golden unchanged", "media_exclude option parsed, in schema and defaults", "README contract row for activity"], "modelTier": "standard"}
```

---

### Task 4: Wire timer lists and players into the bridge

**Goal:** The live bridge discovers timer lists and media players, follows them, rebuilds on their changes, and rebuilds again at `next_change`.

**Files:**
- Modify: `addon/inkdash_bridge/bridge.py`, `addon/inkdash_bridge/__main__.py` (`_live_bridge`)
- Test: `addon/tests/test_bridge.py`

**Acceptance Criteria:**
- [ ] `Bridge(..., timer_lists: Sequence[str] = (), media_players: Sequence[str] = ())`; `_live_bridge` passes every `timer_list.*` and every `media_player.*` not in `opts.media_exclude`, from the states it reads at startup (a device added later needs a restart, as for calendars)
- [ ] The media players join the state subscription; the timer lists go to `HAClient.run(..., timer_lists=)`; a `{TIMER_LISTS}` change rebuilds
- [ ] `Inputs` gets `timer_lists=self._ha.timer_lists` and `media_players`
- [ ] After each build, one pending rebuild is scheduled for `memo.activity_next` (replacing any earlier one; none when `None`)

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** with `FakeHA` and the bridge's injectable `clock`:
  - `test_bridge_shows_a_voice_timer_then_its_removal`: a timer list with one active timer → the published contract's `activity.timers[0].id`; `ha.timer_change(..., "removed", t)` → `"activity" not in` the next contract.
  - `test_bridge_shows_a_playing_player`: `media_player.living_room` playing → `activity.media[0].entity`; an excluded player never appears.
  - `test_paused_player_drops_off_after_15_minutes_without_other_events` (Review Focus 3): paused at T; advancing the clock past T+15 min and letting the scheduled rebuild run removes it, with no state change from the fake.
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.** Schedule with the running loop (`loop.call_at` against the bridge's clock offset, or an `asyncio` task that sleeps until the moment, cancelled when replaced); keep it testable with the injected clock (an existing test pattern for timed behaviour in `test_bridge.py` shows how).
- [ ] **Step 4: Run the suite.**
- [ ] **Step 5: Commit** — `Bridge: follow timer lists and media players; rebuild when activity expires`

```json:metadata
{"files": ["addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_bridge.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["Bridge takes timer_lists and media_players discovered at startup, minus media_exclude", "players in the state subscription, timer lists to HAClient.run, TIMER_LISTS change rebuilds", "Inputs carry timer_lists and media_players", "a rebuild is scheduled at memo.activity_next, replacing earlier ones"], "modelTier": "standard"}
```

---

### Task 5: Media covers: fetch, render, serve

**Goal:** The add-on fetches each active player's picture from Home Assistant, renders it greyscale at the two sizes, and serves it under `/media/`.

**Files:**
- Create: `addon/inkdash_bridge/covers.py`
- Modify: `addon/inkdash_bridge/server.py` (route), `addon/inkdash_bridge/bridge.py` (hand the store the current pictures after each build), `addon/inkdash_bridge/__main__.py` (create the store with the HA base URL and token, data dir `covers/`)
- Test: `addon/tests/test_covers.py`

**Acceptance Criteria:**
- [ ] `CoverStore(cache_dir: Path, base_url: str, token: str, fetch: Callable[[str, dict], Awaitable[bytes]] | None = None)`; `set_current(pictures: Mapping[str, str]) -> None` (key → `entity_picture`); `async get(key: str, kind: str) -> Path | None` (None for an unknown key or kind; raises `FetchError` when the download fails)
- [ ] Downloads `base_url` + `entity_picture` (relative pictures are joined; absolute ones used as given) with `Authorization: Bearer <token>`; renders square centre crop, greyscale, 374 × 374 (`full`) and 94 × 94 (`strip`), PNG; files named `<key>-<rev>-<kind>.png`
- [ ] `set_current` deletes files of keys no longer current and of older revs
- [ ] Route `/media/{key}-{kind:full|strip}.png` behind the dashboard token: 200 image/png (immutable cache headers like `/art/`), 404 unknown, 503 + `Retry-After: 60` on a failed download
- [ ] The bridge calls `set_current` with the pictures of the players in the latest `activity`; base URL is the HA HTTP base the add-on already uses (`http://supervisor/core` in the add-on, the `--ha-url` otherwise)

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests:** `test_cover_rendered_at_both_sizes_greyscale` (a colour JPEG in → sizes `(374, 374)` and `(94, 94)`, mode `L`); `test_cover_request_carries_the_token_and_joins_the_base`; `test_unknown_key_or_kind_is_none`; `test_set_current_drops_old_keys_and_revs`; `test_media_route_needs_the_token_and_serves` (401 without, 200 with); `test_media_route_when_the_picture_fails` (503, Retry-After 60) — Review Focus 4.
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement** reusing `artrender.png_bytes` and `art.FetchError`; per-key `asyncio.Lock` so concurrent requests fetch once.
- [ ] **Step 4: Run the suite.**
- [ ] **Step 5: Commit** — `Covers: render active players' pictures and serve them under /media/`

```json:metadata
{"files": ["addon/inkdash_bridge/covers.py", "addon/inkdash_bridge/server.py", "addon/inkdash_bridge/bridge.py", "addon/inkdash_bridge/__main__.py", "addon/tests/test_covers.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["CoverStore signature, set_current, get", "fetch with bearer token, base joined; greyscale square 374 and 94 PNGs named key-rev-kind", "set_current deletes stale keys and revs", "/media route: token, 200/404/503 Retry-After 60", "bridge feeds current pictures; base URL is the HA HTTP base"], "modelTier": "standard"}
```

---

### Task 6: Timer and media actions

**Goal:** The action route carries out the six new actions, allowlisted.

**Files:**
- Modify: `addon/inkdash_bridge/actions.py`
- Test: `addon/tests/test_actions.py`

**Acceptance Criteria:**
- [ ] `ACTIONS` gains `timer.dismiss`, `timer.cancel`, `timer.add`, `media.play_pause`, `media.next`, `media.previous`
- [ ] Each calls the service in the Global Constraints, targeting the entity; timer actions need a string `id`, sent as `timer_id`; `timer.add` sends `duration` 60 (seconds)
- [ ] An entity that isn't a discovered timer list (for `timer.*`) or a watched media player (for `media.*`) is refused "not allowed"; a missing or non-string `id` is "bad request"
- [ ] After a successful action the contract refreshes as for the existing actions (no new mechanism)

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass

**Steps:**

- [ ] **Step 1: Write the failing tests** in the file's style: one per action asserting the exact `call_service` (domain, service, data, target); `test_timer_action_on_an_unknown_list_is_refused`; `test_media_action_on_an_excluded_player_is_refused`; `test_timer_action_without_an_id_is_a_bad_request`.
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement**, reading the allowed entities from the bridge (the lists and players it was built with).
- [ ] **Step 4: Run the suite.**
- [ ] **Step 5: Commit** — `Actions: dismiss, cancel and extend timers; play, pause and skip media`

```json:metadata
{"files": ["addon/inkdash_bridge/actions.py", "addon/tests/test_actions.py"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["six new actions allowlisted", "exact services, timer_id, duration 60", "unknown list or excluded player refused; bad id is bad request", "refresh after success as existing actions"], "modelTier": "standard"}
```

---

### Task 7: Icons for media controls and covers

**Goal:** The icon set gains play, pause, previous, next and a music note, in the set's style.

**Files:**
- Modify: `tools/make_icons.py`
- Create (generated): `assets/icons/play*.svg`, `pause*.svg`, `skip-back*.svg`, `skip-forward*.svg`, `music*.svg`

**Acceptance Criteria:**
- [ ] `play`, `pause`, `skip-back`, `skip-forward` with `["white", "grey"]` variants (buttons go solid black when pressed); `music` with `["grey", "white"]`
- [ ] 24 × 24 viewBox, 2-unit round strokes, ≥ 2 units between strokes; read clearly at 16 design px (37 screen px) inside a 36 px circle button, rendered and looked at beside `plus` and `minus`
- [ ] `python3 tools/make_icons.py` changes only the new files

**Verify:** `python3 tools/make_icons.py && git status --short assets/icons` → only the new SVGs

**Steps:**

- [ ] **Step 1: Add the entries** to the `UI` table (Lucide shapes are fine, ISC like the rest).
- [ ] **Step 2: Run the tool;** check `git status`.
- [ ] **Step 3: Render** them at the tablet's size beside `plus`/`minus` (e.g. a scratch QML or the desktop app) and adjust until each reads.
- [ ] **Step 4: Commit** — `Icons: play, pause, skip, music`

```json:metadata
{"files": ["tools/make_icons.py", "assets/icons/"], "verifyCommand": "python3 tools/make_icons.py && git status --short assets/icons", "acceptanceCriteria": ["play, pause, skip-back, skip-forward with white and grey; music with grey and white", "set style, read at 16 px in a 36 px button", "tool changes only the new files"], "modelTier": "standard"}
```

---

### Task 8: The activity panel in the app: timers

**Goal:** The app shows the activity panel in place of the artwork when `activity` has anything, with timers drawn, counted down on the clock tick, tappable, and the finished state inverted.

**Files:**
- Create: `app/qml/ActivityPanel.qml`, `app/qml/TimerView.qml` (one timer, large or one-line, running/paused/finished)
- Modify: `app/qml/Dashboard.qml` (swap `Artwork` for `ActivityPanel` when active), `app/qml/RefreshPolicy.qml` (`refreshSoon()`), `app/qml/Main.qml` (wire it), `app/qml/Fmt.js` (countdown text), `app/CMakeLists.txt`
- Create: `data/fake-activity.json` (the sample data plus timers, for screenshots)
- Test: `app/tests/tst_activity.qml`

**Acceptance Criteria:**
- [ ] `Dashboard` shows `ActivityPanel` in the artwork's box when `d.activity` has timers or media, else `Artwork` exactly as today (baseline screenshot `identical`)
- [ ] Layout and overflow as the spec's "When it doesn't all fit": one finished timer is a full inverted block; two or more are inverted lines (at most two, then "+N more done"); the soonest running/paused timer is large with "+1 min" and "Cancel" unless a finished one shows (then all running are one-line, no buttons); a last "+N more" counts what didn't fit (media strips come in Task 9)
- [ ] Countdown "12 min" (minutes rounded up; "1 min" in the last minute) from `finishesAt` against `now`, updating on the existing minute tick only; paused: "5 min · paused" from `remaining`; finished: "done 6:42" in the house's time
- [ ] Taps: a finished timer anywhere → `timer.dismiss`, hidden at once, restored with "Couldn't reach …" on failure (as `LightsCard`); "+1 min" → `timer.add` (the shown finish time moves 1 minute at once); "Cancel" → `timer.cancel` (hidden at once); other taps do nothing
- [ ] When the last inverted block disappears, `RefreshPolicy.refreshSoon()` asks for a full refresh about 2 s later regardless of the idle rule
- [ ] Rendered comparison of the finished state for the user: `out/finished-variants.png` with at least "inverted" and "heavy outline" (`ActivityPanel.finishedStyle: "inverted" | "outline"`, default "inverted")

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → 100% passed; baseline `identical`

**Steps:**

- [ ] **Step 1: Write the failing tests** in `tst_activity.qml` (with `Dashboard`/`ActivityPanel` components and a `now` property): `test_no_activity_shows_the_artwork`; `test_running_timer_counts_down_on_the_minute` (finishes in 11 min 30 s → "12 min"; one minute later "11 min"; no change between); `test_finish_time_in_house_time` (finishesAt "…Z", timeZone America/Los_Angeles → "done 6:42", Review Focus 5); `test_finished_is_inverted_and_tap_dismisses` (fake actions object records `timer.dismiss` with entity and id; the block hides); `test_dismiss_failure_restores_it`; `test_overflow_rules` (one finished + two running → one inverted block and two one-line rows, no buttons; three finished → two lines + "+1 more done"); `test_refresh_soon_after_the_inverted_block_clears` (a spy on `RefreshPolicy.fullRefreshDue` within 2.5 s).
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.** Sizes on the type scale and spacing tokens (the large countdown on H1 or H2, the name a caps label; buttons via `TextButton`/`CircleButton`); use `Fmt` for times and the house-time helper `Main.qml` already has (`houseTime`).
- [ ] **Step 4: Run all app tests and the baseline check.**
- [ ] **Step 5: Render the comparison:** `out/finished-variants.png` from `data/fake-activity.json` with each `finishedStyle` (desktop app `--data … --screenshot`, cropped to column 3, side by side). The controller shows it to the user and applies their pick as the default.
- [ ] **Step 6: Commit** — `App: activity panel with timers`

```json:metadata
{"files": ["app/qml/ActivityPanel.qml", "app/qml/TimerView.qml", "app/qml/Dashboard.qml", "app/qml/RefreshPolicy.qml", "app/qml/Main.qml", "app/qml/Fmt.js", "app/CMakeLists.txt", "data/fake-activity.json", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["panel replaces artwork only when activity has anything; baseline identical", "overflow rules as spec", "countdown minutes rounded up on the minute tick; paused; finished done time in house time", "taps dismiss/add/cancel optimistic with revert", "refreshSoon full refresh ~2 s after the inverted block clears", "out/finished-variants.png with inverted and outline"], "modelTier": "standard"}
```

---

### Task 9: The activity panel in the app: media

**Goal:** The panel shows media: one player as a full panel, several as strips, and strips under timers, with covers and controls.

**Files:**
- Create: `app/qml/MediaView.qml` (full and strip forms)
- Modify: `app/qml/ActivityPanel.qml`, `app/src/datasource.h`, `app/src/datasource.cpp` (`Q_INVOKABLE QUrl resolve(const QString &path) const` = `baseUrl().resolved(QUrl(path))`), `app/CMakeLists.txt`, `data/fake-activity.json` (add players)
- Test: `app/tests/tst_activity.qml`

**Acceptance Criteria:**
- [ ] One player, no timers: full panel: the player name as a caps label, the cover at `Theme.px(160)` square, title (serif), artist (grey), and ⏮ ⏯ ⏭ (⏮/⏭ only when `canPrevious`/`canNext`)
- [ ] Two or more players, or any timers: strips (cover `Theme.px(40)`, title, player name in grey, ⏯), most recent first, below the timers; the panel's last "+N more" counts strips that didn't fit
- [ ] Covers load from `dataSource.resolve("/media/<key>-<kind>.png?v=<rev>")` through `Theme.artSource(…, "crop")`; `cover: null` or a failed load shows the `music` icon (Review Focus 4)
- [ ] Taps: ⏯ → `media.play_pause` (the icon flips at once; reverts with "Couldn't reach <player>" on failure); ⏮/⏭ → `media.previous`/`media.next`; the cover and text do nothing
- [ ] Baseline `identical`

**Verify:** `cmake --build build-desktop && ctest --test-dir build-desktop` → 100% passed; baseline `identical`

**Steps:**

- [ ] **Step 1: Write the failing tests:** `test_one_player_is_the_full_panel`; `test_skip_buttons_follow_capabilities`; `test_two_players_are_strips_newest_first`; `test_strips_under_a_timer_and_more_line` (a running timer + three players → the timer large, strips that fit, "+N more"); `test_missing_cover_shows_the_music_icon`; `test_play_pause_is_optimistic_and_reverts`; `test_cover_address_resolves_against_the_data_source` (a stub `resolve`).
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run all app tests and the baseline; render `data/fake-activity.json` to `out/activity.png` and look at it (every layout in the spec's table: one player, strips, timers with strips).**
- [ ] **Step 5: Commit** — `App: media in the activity panel`

```json:metadata
{"files": ["app/qml/MediaView.qml", "app/qml/ActivityPanel.qml", "app/src/datasource.h", "app/src/datasource.cpp", "app/CMakeLists.txt", "data/fake-activity.json", "app/tests/tst_activity.qml"], "verifyCommand": "cmake --build build-desktop && ctest --test-dir build-desktop", "acceptanceCriteria": ["full panel for one player with name label, 160 cover, title, artist, controls by capability", "strips for several players and under timers, newest first, +N more", "covers via resolve and artSource; music icon when null or failed", "play/pause optimistic with revert; skip buttons; other taps nothing", "baseline identical"], "modelTier": "standard"}
```

---

### Task 10: Docs

**Goal:** DESIGN.md, DATA-PLAN.md, the add-on's DOCS.md and TODO.md describe the activity panel as built.

**Files:**
- Modify: `DESIGN.md` (a section for the activity panel in column 3), `DATA-PLAN.md` (sources: timer lists, media players, covers, actions), `addon/DOCS.md` (timer lists need an ESPHome voice device with timers; a new device needs an add-on restart; `/media/`), `TODO.md` (later: media player screen on cover tap, phone timers, `timer.*` helpers)

**Acceptance Criteria:**
- [ ] DESIGN.md states what the panel shows, the layouts and overflow order, the finished style the user picked, and the countdown rule (minute tick only)
- [ ] DATA-PLAN.md describes the sources, the 15-minute and 24-hour rules, covers and actions
- [ ] DOCS.md: how voice timers reach the dashboard (ESPHome voice device with timers enabled; restart after adding one), `media_exclude`, `/media/`
- [ ] TODO.md lists the later items from the spec

**Verify:** `addon/.venv/bin/pytest -q addon/tests -W error` → all pass (some tests read docs)

**Steps:**

- [ ] **Step 1: Write the sections** in each file's voice.
- [ ] **Step 2: Run the add-on suite.**
- [ ] **Step 3: Commit** — `Docs: the activity panel`

```json:metadata
{"files": ["DESIGN.md", "DATA-PLAN.md", "addon/DOCS.md", "TODO.md"], "verifyCommand": "addon/.venv/bin/pytest -q addon/tests -W error", "acceptanceCriteria": ["DESIGN.md activity section with layouts, overflow, finished style, minute-tick rule", "DATA-PLAN sources, 15-min and 24-h rules, covers, actions", "DOCS voice timers prerequisites, media_exclude, /media/", "TODO later items"], "modelTier": "standard"}
```

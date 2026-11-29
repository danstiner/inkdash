# Cooking: a recipe card on the dashboard — design

Agreed with the user in conversation, 2026-11-28. Renders from a throwaway
spike of the real app: `assets/2026-11-28-recipe-card.png` (the card, layout
E1), `assets/2026-11-28-recipe-picker-mock.png` (an earlier picker mock, in the
old middle-only frame; the content carries over, the frame doesn't). The
spike's grey box stands in for the recipe photo, its timer reads "1 min"
because of how the sample timer was set up, and its bottom card is the old
Lights card where the design now has the Home card.

## Intent

The user wants an interactive cooking assistant on the dashboard. It should
look mostly like a paper recipe card, set in the dashboard's own type, with a
few things paper can't do: cross off ingredients, start a timer by tapping a
time in a step, and add an ingredient to the shopping list. While cooking they
still want the time, their timers, the music controls and the Home card (where
problems and "Couldn't reach …" messages show) in view.

This is the first of several "pop open the details" views the user wants
(calendar, to-dos, heat, EV come later). Recipes go first because they are the
most involved. Build what recipes need; don't build a general detail-view
framework ahead of the others.

The reMarkable is a prototype. The real device will be custom hardware with a
microphone and speaker that is itself a Home Assistant voice satellite. Nothing
here should depend on the device being silent or deaf, and voice ("show the
short ribs recipe") should later be able to drive the same state that taps do.

## Goals

- Pick a recipe on the tablet by tapping alone (no typing): today's meal plan
  if there is one, recently cooked, or browse by category.
- The recipe card shows the title, servings and time, the photo, every
  ingredient and the numbered method, readable at counter distance.
- Tap an ingredient to cross it off; tap again to bring it back.
- Times in the method ("about **8 minutes**") are tappable and start a timer
  that shows in the activity panel like a voice timer and is announced aloud
  when it finishes.
- Add an ingredient to a Home Assistant to-do list (the shopping list).
- While a recipe is open: the time, the activity panel (timers, media) and the
  Home card stay on screen.
- Long recipes page; nothing scrolls.

## Non-goals (this version)

- Oven and cooktop status or control. The Samsung oven and cooktop come
  through SmartThings, which now needs a paid API plan; the user chose to leave
  them out.
- Voice control. Designed for (state lives in the add-on), not built.
- Real Home Assistant voice-satellite timers. There is no satellite in the
  house yet; see Timers.
- Scaling servings, unit conversion, nutrition, editing recipes, typed search.
- Detail views for calendar, to-dos, heat, EV.
- Importing from RecipeSage. The user does that once with Mealie's own importer
  (RecipeSage exports JSON-LD; Mealie imports it).

## Anti-goals

- Anything that redraws between minute ticks, or flashes (e-ink partial
  refreshes; see the project's refresh rules). A running timer updates once a
  minute like today.
- A screen you have to read closely to operate with wet hands: every tap
  target at least 44 px tall, as elsewhere.

## Approaches considered

**Recipe source.**

1. **Mealie through Home Assistant — chosen.** Home Assistant's core Mealie
   integration offers `mealie.get_recipes`, `mealie.get_recipe` and
   `mealie.get_mealplan` (actions with responses). The add-on already holds a
   Home Assistant connection, so no new login, and it is the same path voice
   will use later. The user installed Mealie (Home Assistant app
   `a0d7b954_mealie`, Mealie v3.29) and set up the integration.
2. Mealie's own REST API with an API token, like the add-on's Todoist client.
   Everything Mealie has, but a second credential and it bypasses Home
   Assistant, which the user is moving toward.
3. RecipeSage's API (the user's current app). No Home Assistant story; API not
   well documented. The user is "not set on Mealie" either: keep the recipe
   source behind one small interface so it can be swapped.

**Layout** (all rendered; see the conversation's renders):

- A/B: the card in the middle area only (summary + TODAY/TODO), keeping the
  header, artwork column and cards. Too small: 4 of 7 steps per page, 2 in the
  labelled variant.
- C: full screen with a timer/music strip at the bottom. Room for everything,
  but loses the dashboard entirely.
- **E1 — chosen:** the recipe over the left two of the dashboard's three
  columns at full height, ingredients beside the method; column 3 holds the
  time, photo, activity panel and one card. 6 of the sample's 7 steps
  fit on page 1. The user preferred it to E2 for "simpler and consistent
  pagination for long ingredient lists".
- E2: the same frame with the ingredients in two columns above a full-width
  method. Longer lines, but only 5 steps fit.
- F: four columns (ingredients one, method two, side column one, 168 wide).
  The whole sample fits on one page, but the timers, player rows and clock
  need smaller sizes at 168 px. The user went back to three columns "so we're
  not adding complexity of more sizes for cards".

## The design

Sizes are design px on the 800 × 600 grid (`Theme.px`), type from the existing
scale. Spacing is judged on visible ink (capitals, baselines), as elsewhere.

### Frame

While cooking (picker or recipe open) the dashboard keeps its three columns
(234.7 wide, 32 gutters, 16 px page padding) but uses them differently:

- Columns 1–2 (x 16 to 517.4, y 16 to 584, full height): the picker or the
  recipe card.
- Column 3 (x 549.3, 234.7 wide): the side column, the same for picker and
  card.

The masthead, weather, summary, TODAY/TODO, artwork and the four action cards
are not shown. Opening and closing either view does a full refresh (as when
the hero player goes).

### Side column

Top to bottom:

1. **Time:** serif ExtraBold 80 (as the masthead), right-aligned to the
   column's right edge, its capitals level with the recipe title's capitals.
2. **Date:** sans 16 grey, right-aligned, e.g. "Thursday, 26 November", its
   capitals 12 px below the time's baseline.
3. **Photo:** the recipe's photo, full column width, cropped to fill, grey and
   dithered like the artwork. Its top 16 px below the date's baseline; it takes
   whatever height is left above the activity panel. Hidden when there is no
   photo or less than 60 px is left. Not shown in the picker.
4. **Activity panel,** unchanged in its rows and sizes (timer rows 92, player
   rows 108, "+k more"), 16 px below the photo (or the date), down to 32 px
   above the Home card. While cooking it never takes the hero form: one
   player shows as a row *(builder's call: the hero needs the panel's full
   height, which the photo and card take)*. The photo gives way first: it only
   gets the height the panel's rows don't need.
5. **The Home card** at the cards' usual top (y 489), at column 3's left edge,
   with its usual rows, including the "Couldn't reach …" failure rows. The
   other cards (heat, Actions, EV) aren't shown while cooking (user: "Put just
   the home card in the column. We can figure out swipe gestures or something
   for bringing up the full action bar later"). Its rows are 144 px wide, so
   new failure texts must be short ("Couldn't reach Mealie" already elides;
   the builder picks wording that fits).

### Recipe card

In columns 1–2 (x 16 to 517.4).

- **Title:** serif Bold 24, one line, elided before the ×. The × (a bare 24 px
  icon in a 54 × 44 tap area, like the activity rows) at the card's right edge,
  centred on the title's capitals. Tap × to close the recipe.
- **Meta line:** sans 16 grey under the title, "Serves 4 · 3 hr 30 min", from
  Mealie's servings/yield and total time; a missing part is left out, and the
  line is left out when both are.
- **INGREDIENTS** (section label, x 16) and **METHOD** (section label, x 228),
  level, under the meta line.
- **Ingredients** (x 16, 180 wide, as rendered): sans 16, one per row, the quantity and
  unit in bold, then the rest ("**2 cups** dry red wine"). A long ingredient
  wraps to a second line rather than eliding. Row pitch line + 6.
  - Tap an ingredient: crossed off (grey, strike-through); tap again to undo.
    The change shows at once and goes to the add-on like other taps.
  - A long press on an ingredient adds it to the shopping list (user, after
    the first build: "Get rid of the little + by every ingredient, just use
    the long tap"). A long press never crosses off. A confirmation is a grey
    check beside the row for a few seconds; this state is the tablet's only
    (no contract field). Adding the same ingredient twice adds it twice. On a
    failure the check goes and a failure row shows on the Home card.
- **Method** (x 228 to 517.4, about 289 wide): numbered steps, the number serif Bold 16,
  the text serif Medium 16 on a 22 px line, 12 px between steps.
  - Durations in a step are bold and underlined and tappable: a tap starts a
    timer for that duration, named "Step N" (shows as "STEP 5 TIMER"). A range
    ("2½ to 3 hours") starts the shorter time.
- **Pages:** each column pages separately (user, after the first build:
  "method and ingredients should have separate pagination"). When the
  ingredients or the method don't fit, that column gets its own pager
  "‹ 1 / 2 ›" (chevrons in 44 px tap areas, the count grey) at its bottom:
  the method's at the card's bottom right, the ingredients' right-aligned in
  its column. A pager shows only when its column has more than one page, and
  turning one doesn't move the other. Steps don't split across pages. Where
  the pages break is measured at run time from the laid-out text (the
  render's 6-of-7 steps on page 1 is a measurement, not a budget). Turning a
  page is a partial refresh.

### EV on the Home card

Whenever the EV card isn't on screen (today: while cooking), the Home card
gets an EV row, so the charge is still visible (user: "try adding EV charge
percentage under HOME if the action card ev is not visible"). Rendered in
`assets/2026-11-28-recipe-ev-rows.png`.

- **Text:** "EV 72%"; while charging, "EV 72% → 80%" (the charge limit after
  an arrow; user picked the arrow over "to"). No finish time: it doesn't fit
  the card's 144 px.
- **Icon:** a car seen from the side (Lucide "car"), with a bolt above its
  back while charging (user picked the side view over a front view; plugged in
  but not charging shows the plain car, since the text already says it isn't
  charging). Icons `car`, `car-charging` (with `-grey` variants) in
  `tools/make_icons.py`.
- **Tier:** below 20% the row is bold (strong), a warning like the others;
  otherwise it is an ordinary row *(builder's call that charging alone stays
  grey)*.
- **Order: by last state change** (user: "Do it by last state change"). This
  changes the Home card for every row, not only EV:
  - The tiers stay: the app's own rows ("Offline since …", "Couldn't reach …")
    first, then bold rows, then ordinary rows.
  - Within each tier, the row whose *state* changed most recently comes first.
    A state change is the row appearing or its status changing (EV: charging,
    plugged in, unplugged, dropping below 20%; printer: printing, done; garage:
    opened; a plant: needs water; power: crossing the threshold; a
    notification: created). A new reading of the same state (the charge going
    from 72% to 73%, power from 1.8 to 1.9 kW) is not a change, so rows don't
    reshuffle on every reading.
  - So the EV row rises to the top of its tier when charging starts, as the
    user wanted ("while charging it will naturally bump up"), and sinks as
    other things change after it.
  - The add-on orders the rows. It takes each state-change time from Home
    Assistant's `last_changed` where one entity carries the state, and records
    it itself otherwise (power threshold, a plant's thirst, the EV state and
    the 20% line); times it records reset to the add-on's start time after a
    restart *(builder's call)*.
  - This replaces the fixed order in `2026-11-27-home-card-tiers-design.md`
    ("Rows, in order", items 2–6); DESIGN.md's Home section follows.
- No row when the car's charge is unknown ("No data from the car").
- The render (`assets/2026-11-28-recipe-ev-rows.png`) predates the ordering
  rule: it shows the EV row's look, not its place.
- The add-on builds the row and places it by the ordering rule, tagged
  `"hideWith": "car"`; the app leaves out any row whose `hideWith` card type is
  on screen, before counting "+N more" *(settled in planning: keeps all
  ordering in the add-on and needs no timestamps in the contract)*. The
  summary's house facts leave such rows out (the car has its own facts).

### Picker

In columns 1–2, with the same side column (no photo).

- Title "What's cooking?" (serif Bold 24) and × (closes back to the dashboard),
  placed as the recipe title and ×.
- One column, the picker's full width (x 16 to 517.4). The first build
  split it in two (PLANNED/RECENT, then BROWSE); with no categories, BROWSE's
  one long list elided heavily in its 234.7 px. User: "Make the picker one
  column, but 2/3 of the screen. We'll add filtering and categories later to
  help deal with the overflow."
- **PLANNED TODAY** (top): today's Mealie meal-plan entries that have a
  recipe (text-only notes are skipped), in breakfast, lunch, dinner, side
  order, at most three; the section is left out when there are none.
  *(builder's call, settled in review)*
- **RECENT** isn't shown yet (user: "Recent is a good idea but let's not do
  it yet"). The add-on still sends the last recipes opened, for later.
- **BROWSE** (under it): Mealie's categories with their recipe counts.
  Tapping a category shows its recipes, A–Z, in serif 18, paged like the card,
  with "‹ <Category>" to go back. With one list only, its recipes straight away.
- Recipe titles are serif Medium 18 and elide at the column's full width.
  Tapping one opens its card.

### How a recipe gets opened

The Lights card becomes the **Actions** card (label "ACTIONS"; user:
"Rename lights to actions and add a cook button"). It keeps its bulb buttons
and gains a **Cook** button (a pot icon, "Cook" under it) in the same
circle-and-name style.

**Which buttons, in which order, is configurable** (user: "Make the actions
card configurable which buttons it has and in which order"). A new add-on
option `actions` replaces `lights`: an ordered list of up to three buttons,
each `button:` either a light or switch entity, or `cook`, with an optional
`name:` (the label under it; for `cook` it defaults to "Cook"). For example:

```yaml
actions:
  - button: switch.eve_plug_1
    name: Backyard
  - button: cook
```

The card shows them in that order; more than three are cut, as lights are
today. While `actions` is unset, an existing `lights` list still works as
before (lights only, no Cook) *(builder's call, so today's setup doesn't
break)*; DOCS.md describes `actions` and marks `lights` as the old form.

- On the dashboard, tap Cook to open the picker. The Actions card isn't shown
  while cooking; to switch recipes, close the card (×) and tap Cook again.

Later the user wants a swipe gesture (or similar) to bring up the full row of
cards while cooking; not in this version.

### Opening a recipe, and failures

- Tapping a recipe title marks it pending (as other taps do); the card
  appears when the add-on pushes `view: "recipe"`, which it does only after
  the recipe has been fetched. After the usual 15 s with no push, or on a
  failure, the title un-marks and a failure row shows.
- **Failures** while cooking (Mealie unreachable, adding to the list failed,
  Home Assistant unreachable) go on the Home card as "Couldn't reach …" rows,
  as other failures do today.

### Data and state (add-on)

The add-on owns the cooking state, so the tablet only shows it and taps change
it, voice can later change it the same way, and it survives an app restart.

- **Contract:** a new top-level key `cooking`, absent when nothing is open.
  - `{"view": "picker", "planned": [...], "recent": [...], "categories": [{name, count, recipes: [{id, name}]}]}`
  - `{"view": "recipe", "recipe": {id, name, servings, totalTime, photo, ingredients: [{id, quantity, text, crossed}], steps: [{text, durations: [{start, end, seconds}]}]}}`
    where `start`/`end` index the duration's characters in `text`.
  - Exact field names are the builder's; the shape above is the intent.
- **Actions** (through the existing action channel, with the same
  pending/confirm behaviour as other taps): open picker, open recipe, close,
  toggle an ingredient, add an ingredient to the shopping list, start a step
  timer.
- **Mealie through Home Assistant:** `mealie.get_recipes`, `mealie.get_recipe`
  and `mealie.get_mealplan`, called as actions with responses over the
  existing WebSocket. The Mealie config entry is found at startup, like
  calendars and players.
- **First step of the build:** capture real `mealie.get_recipes`,
  `mealie.get_recipe` and `mealie.get_mealplan` responses (and one image
  request) from the user's Mealie as test fixtures, and check the fields
  below against them.
- **Categories:** from the recipe summaries Mealie returns. Not yet checked
  against a real response (an attempt to read the user's example recipe was
  blocked, correctly, because it went through Home Assistant's stored token).
  The builder checks the real `mealie.get_recipes` response first; if it has
  no categories, use tags; if neither, Browse is one "All recipes" list.
- **Durations** are found by the add-on in the step text: whole numbers,
  decimals and fractions (½ ¼ ¾, "1 1/2"); minutes, hours and seconds with
  their abbreviations ("min", "mins", "hr", "hrs", "sec"); compounds ("1 hour 30
  minutes"); ranges ("2 to 3 hours", "8–10 minutes"), which start the shorter
  time.
- **Photo:** Mealie serves recipe images from its own web server, which the
  tablet can't reach. The add-on fetches the image and serves it grey and
  sized for the column, as it does for album covers. It needs Mealie's address:
  a new option `mealie_url` (on Home Assistant OS,
  `http://a0d7b954-mealie:9001`). Without it, no photos. Whether Mealie serves
  images without a login is to be checked; if it needs one, photos are left out
  of this version.
- **Crossed-off ingredients** belong to the open recipe and are kept in
  `/data` with it. Opening a different recipe starts fresh. Reopening the same
  recipe within 12 hours of closing it keeps what was crossed off.
- **Recent:** the last 10 recipes opened, kept in `/data`.
- **Auto-close:** an open recipe or picker closes after 12 hours with no tap on
  it and no timer it started still running, so a forgotten recipe doesn't hide
  the dashboard for days.

### Timers started from the card

There is no Home Assistant voice satellite yet (the Kitchen display is a
Google Nest Hub, which can't run Home Assistant voice timers), and the
reMarkable can't make a sound. So for now:

- The add-on runs the timer itself. It shows in `activity.timers` with the same
  fields as a voice timer, in the same order, and the existing pause, resume,
  cancel and dismiss taps work on it: its `entity` is a fixed pseudo-id (e.g.
  `inkdash.kitchen`) that the timer actions route to the add-on instead of a
  `timer_list` service. A finished one stays until dismissed, or 12 hours.
- Tapping a duration whose step timer is already running or paused does
  nothing; once it has finished and been dismissed, a tap starts a new one.
- When it finishes, the row inverts as today, and the add-on has Home
  Assistant say "<Name> timer is done" on a speaker (`tts.speak` with the
  Piper TTS entity, on a media player from a new option `timer_speaker`; the
  user's candidate is the Kitchen display). Once only. Without
  `timer_speaker` it is silent and only inverts.
- Add-on timers are kept in `/data` and survive an add-on restart. A timer
  that finished while the add-on was down shows as finished; it is announced
  only if it finished less than 2 minutes before the add-on came back.
- Later, on the real hardware, the same tap starts a Home Assistant voice timer
  on the device's own satellite instead. Keep the add-on timer behind one
  interface so that swap is local.

### Shopping list

A new option `shopping_list` names a Home Assistant to-do entity. A long press on
an ingredient calls `todo.add_item` with its text (quantity included). Without
the option, a long press does nothing.

### New add-on options

`mealie_url`, `timer_speaker`, `shopping_list`, and `actions` (replacing
`lights`). The Mealie config entry and the TTS entity are discovered.

**Every long timeout in this design is 12 hours** (user: "Use a consistent 12
hours for all timeouts"): crossed-off ingredients kept after closing, the
auto-close, and how long a finished add-on timer stays. The existing rule for
finished voice timers changes from 24 to 12 hours to match (user: "Yes, 12
hours too"); DESIGN.md, DATA-PLAN.md and the add-on's activity code follow.

## What's left to the builder

- Exact contract field names and action names.
- How durations are tokenised, within the rules above.
- The shopping check's exact place.
- The tablet-side code structure (a new view next to `Dashboard`, how it
  reuses `ActivityPanel` in the side column).
- Test fixtures: a recipe with many ingredients (pages), long ingredient
  names, steps with each duration form, no photo, no meal plan, no categories.

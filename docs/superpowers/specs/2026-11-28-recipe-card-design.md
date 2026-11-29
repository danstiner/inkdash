# Cooking: a recipe card on the dashboard — design

Agreed with the user in conversation, 2026-11-28. Renders from a throwaway
spike of the real app: `assets/2026-11-28-recipe-card-f.png` (the card),
`assets/2026-11-28-recipe-side-timers.png` (the side column with a 90 min and a
2 hr 30 min timer), `assets/2026-11-28-recipe-picker-mock.png` (an earlier
picker mock, in the old middle-only frame; the content carries over, the frame
doesn't). The spike's grey box stands in for the recipe photo, and its timer
reads "1 min" because of how the sample timer was set up.

## Intent

The user wants an interactive cooking assistant on the dashboard. It should
look mostly like a paper recipe card, set in the dashboard's own type, with a
few things paper can't do: cross off ingredients, start a timer by tapping a
time in a step, and add an ingredient to the shopping list. While cooking they
still want the time, their timers, the music controls and a light switch in
reach.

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
- While a recipe is open: the time, the activity panel (timers, media) and one
  action card stay on screen.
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
- E1/E2: the recipe over the left two of three columns at full height, time
  and activity in column 3.
- **F — chosen:** four columns. Ingredients one column, method two, and a side
  column with the time, photo, activity and one action card. The whole sample
  recipe (12 ingredients, 7 steps) fits on one page.

## The design

Sizes are design px on the 800 × 600 grid (`Theme.px`), type from the existing
scale. Spacing is judged on visible ink (capitals, baselines), as elsewhere.

### Frame

While cooking (picker or recipe open) the dashboard's normal layout is
replaced by four columns, 168 wide with 32 gutters, inside the 16 px page
padding: x = 16, 216, 416, 616.

- Columns 1–3 (x 16 to 584, y 16 to 584): the picker or the recipe card.
- Column 4 (x 616, 168 wide): the side column, the same for picker and card.

The masthead, weather, summary, TODAY/TODO, artwork and the four action cards
are not shown. Opening and closing either view does a full refresh (as when
the hero player goes).

### Side column

Top to bottom:

1. **Time:** serif ExtraBold 80 (as the masthead), right-aligned to the
   column's right edge, its capitals level with the recipe title's capitals.
   Four-digit times (10:00–12:59) don't fit 168 px at 80: they use 54 px, caps
   still level with the title.
2. **Date:** sans 16 grey, right-aligned, e.g. "Thursday, 26 November", its
   capitals 12 px below the time's baseline. If a long day and month don't fit
   the column, use the short day ("Wed, 30 September").
3. **Photo:** the recipe's photo, full column width, cropped to fill, grey and
   dithered like the artwork. Its top 16 px below the date's baseline; it takes
   whatever height is left above the activity panel. Hidden when there is no
   photo or less than 60 px is left. Not shown in the picker.
4. **Activity panel, narrow form:** 16 px below the photo (or the date), down to
   32 px above the action card. Same data, order and overflow ("+k more") as
   today, with these differences at this width:
   - Timer rows about 70 px tall (not 92). The minutes number in serif
     ExtraBold 54 (not 80) with "min" in serif 24; past 90 minutes the
     "1 hr 31 min" line in 24 (not 36).
   - Only the × button (54 × 44) at the right; no pause button. A tap anywhere
     else on the row pauses or resumes it, as rows already allow. A paused
     timer's title reads "<NAME> TIMER · PAUSED" (the name elides, the suffix
     stays).
   - Player rows: the label is the device only ("SOUNDBAR", not
     "SPOTIFY · SOUNDBAR"), so it fits.
   - No hero player in the narrow form: one player shows as a row.
5. **One action card** at the cards' usual top (y 489), x 616: the Actions
   card (see below), fixed (no swapping in this version).

### Recipe card

In columns 1–3 (x 16 to 584).

- **Title:** serif Bold 24, one line, elided before the ×. The × (a bare 24 px
  icon in a 54 × 44 tap area, like the activity rows) at the card's right edge,
  centred on the title's capitals. Tap × to close the recipe.
- **Meta line:** sans 16 grey under the title, "Serves 4 · 3 hr 30 min", from
  Mealie's servings/yield and total time; a missing part is left out, and the
  line is left out when both are.
- **INGREDIENTS** (section label, x 16) and **METHOD** (section label, x 216),
  level, under the meta line.
- **Ingredients** (column 1, 168 wide): sans 16, one per row, the quantity and
  unit in bold, then the rest ("**2 cups** dry red wine"). A long ingredient
  wraps to a second line rather than eliding. Row pitch line + 6.
  - Tap an ingredient: crossed off (grey, strike-through); tap again to undo.
    The change shows at once and goes to the add-on like other taps.
  - A faint "+" (track grey) at the right of each ingredient not crossed off
    adds it to the shopping list. A confirmation is the "+" turning to a check
    for a few seconds; this state is the tablet's only (no contract field).
    Adding the same ingredient twice adds it twice. On a failure the "+"
    comes back and the failure line shows (see Failures). This mark was shown in an earlier mock and not objected
    to; it is not in the F render.
- **Method** (columns 2–3, 368 wide): numbered steps, the number serif Bold 16,
  the text serif Medium 16 on a 22 px line, 12 px between steps.
  - Durations in a step are bold and underlined and tappable: a tap starts a
    timer for that duration, named "Step N" (shows as "STEP 5 TIMER"). A range
    ("2½ to 3 hours") starts the shorter time.
- **Pages:** when the ingredients or the method don't fit, one pager pages both
  columns together: page n shows the n-th chunk of each, and the card has as
  many pages as the longer of the two needs. Steps don't split across pages.
  Where the pages break is measured at run time from the laid-out text
  (the sample's fitting on one page was measured on the render, not a
  budget). The pager "‹ 1 / 2 ›" (chevrons in 44 px tap areas, the count grey) sits at
  the card's bottom right, only when there is more than one page. Turning a
  page is a partial refresh.

### Picker

In columns 1–3, with the same side column (no photo).

- Title "What's cooking?" (serif Bold 24) and × (closes back to the dashboard),
  placed as the recipe title and ×.
- **PLANNED TODAY** (column 1): today's Mealie meal-plan entries that have a
  recipe (text-only notes are skipped), in breakfast, lunch, dinner, side
  order; the section is left out when there are none. *(builder's call,
  settled in review)*
- **RECENT** (column 1, under it): the last recipes opened on the dashboard,
  newest first, as many as fit.
- **BROWSE** (columns 2–3): Mealie's categories with their recipe counts.
  Tapping a category shows its recipes, A–Z, in serif 18, paged like the card,
  with "‹ <Category>" to go back.
- Recipe titles are serif Medium 18 and elide. Tapping one opens its card.

### How a recipe gets opened

The Lights card becomes the **Actions** card (label "ACTIONS"; user:
"Rename lights to actions and add a cook button"). It keeps its bulb buttons
and gains a **Cook** button (a pot icon, "Cook" under it) in the same
circle-and-name style. The card still holds three buttons, so Cook takes the
last place and at most two lights show beside it *(builder's call; the user has
one light configured today)*.

- On the dashboard, tap Cook to open the picker.
- While cooking, the Actions card is the one in the side column. Cook shows
  solid (like a light that's on, meaning "cooking is open") and tapping it opens
  the picker, to switch recipes.

Later the user may want a swipe-activated menu instead; not in this version.

### Opening a recipe, and failures

- Tapping a recipe title marks it pending (as other taps do); the card
  appears when the add-on pushes `view: "recipe"`, which it does only after
  the recipe has been fetched. After the usual 15 s with no push, or on a
  failure, the title un-marks and the failure line shows.
- **Failures** while cooking ("Couldn't reach Mealie", "Couldn't add to the
  list", "Couldn't reach Home Assistant") can't go on the Home card, which
  isn't shown. They show as one bold line with the alert icon under the meta
  line (in the picker, under its title) for 60 s. *(builder's call, settled in
  review)*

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
- **Auto-close:** an open recipe or picker closes after 6 hours with no tap on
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
  `timer_list` service. Like a voice timer, a finished one stays until
  dismissed, or 24 hours.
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

A new option `shopping_list` names a Home Assistant to-do entity. The "+" calls
`todo.add_item` with the ingredient's text (quantity included). Without the
option, no "+" marks.

### New add-on options

`mealie_url`, `timer_speaker`, `shopping_list`. The Mealie config entry and the
TTS entity are discovered.

## What's left to the builder

- Exact contract field names and action names.
- How durations are tokenised, within the rules above.
- How the narrow timer row's ~70 px divides; the "+" mark's exact place.
- The tablet-side code structure (a new view next to `Dashboard`, how it
  reuses `ActivityPanel`/`TimerRow`/`MediaRow` with a narrow mode).
- Test fixtures: a recipe with many ingredients (pages), long ingredient
  names, steps with each duration form, no photo, no meal plan, no categories.

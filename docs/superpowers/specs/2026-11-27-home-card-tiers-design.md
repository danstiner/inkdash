# Home card: warnings, things in progress, nothing else — design

Approved 2026-11-27 (short design: a small change).

## Intent

The Home card shows exceptions. Today every row is bold, so a print in
progress looks as urgent as an open garage, and Home Assistant's own
notifications don't show at all. The user wants three tiers:

1. **Warnings, bold, first:** Home Assistant notifications, and the existing
   warnings.
2. **Things in progress, regular weight:** printer status and finish time,
   current power use.
3. **Nothing uninteresting.**

Notifications are cleared in Home Assistant; the dashboard only shows them.

## Approaches

- **Chosen:** the add-on orders the rows and sets each row's `strong`; the app
  keeps drawing what it gets (it already bolds by `strong` and puts its own
  "Offline since …" / "Couldn't reach …" rows first). Notifications come from
  a second subscription on the add-on's existing Home Assistant connection.
- Rejected: tiers decided in the app (the app would need to know each row's
  kind; the contract would grow for no gain).
- Rejected: tap a notification to dismiss it (the user chose clearing in Home
  Assistant).

## The design

**Rows, in order** (the card shows three; past that the third reads "+N more",
as today):

The order below is superseded by 2026-11-28-recipe-card-design.md ("EV on the Home card"): each tier is ordered by last state change.

1. The app's own rows: "Offline since …", "Couldn't reach …" (bold; unchanged).
2. Home Assistant notifications, newest first: icon `alert`, bold. The text
   is the notification's title, or, without one, the first non-empty line of
   its message, with simple Markdown removed (`**`, `__`, `` ` ``, and
   `[text](url)` becomes `text`).
3. Garage open / status unknown (bold; unchanged rules).
4. Plants that need water (bold; unchanged rules).
5. Printer: "Print done 3:50", regular weight. Printing with no finish time
   shows nothing (it was a bold "Printing").
6. Power: "Using 1.8 kW" above the threshold, regular weight (same threshold
   and hysteresis).

**Notifications from Home Assistant.** After `subscribe_entities`, the add-on
sends `persistent_notification/subscribe`. Home Assistant replies with a
result, then an event `{"type": "current", "notifications": {id: {...}}}`
with them all, later `added` / `updated` (upsert those) and `removed` (drop
those). Each has `notification_id`, `title` (may be null), `message`,
`created_at`. A change rebuilds the contract like an entity change does. If
the subscription fails (an old Home Assistant), the add-on logs it once and
carries on without notifications. On reconnect the `current` event replaces
the list.

**Summary.** Its house facts are every Home row the add-on sends (both
tiers), as before this change when every row was bold. Controller's call:
dropping in-progress rows from the summary would change it silently.

**Contract:** unchanged shape (`rows: [{icon, text, strong}]`).

**Sample data** (`data/fake-data.json`): the printer and power rows become
regular weight; the screenshot baseline follows.

**Docs:** DESIGN.md's Home section states the tiers; addon/DOCS.md says
notifications show until cleared in Home Assistant.

## Left to the builder

The fake Home Assistant in the tests learns the subscription; test names and
the order of the work.

## Later (not this change)

The user's goal: every piece of text does something when tapped (e.g. the
weather opens a full-screen forecast). Noted in TODO.md.

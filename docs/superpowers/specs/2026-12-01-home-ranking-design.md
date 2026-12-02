# Home card ranking and midnight sweep (short design)

Date: 2026-12-01. Covers the TODO items "Home card rows expire" and the user's "redo all the ranking".

## Intent
The Home card should show what's new around the house, with old things falling away, and never redraw just because time has passed (e-ink). User: "primarily recency based, with the time drop off from most things."

## Decisions (user)
- **Midnight sweep:** at midnight, drop any row whose state changed more than 12 hours earlier (before noon yesterday, local time), in the redraw midnight already does. A row that started at 1 pm yesterday stays all day today and goes tonight. Lifetime is 12 to 36 hours.
- **New things on a 5-minute check:** a new print or other change still shows, but Home card changes are published on 5-minute marks (:00, :05, ...) rather than straight away, to limit redraws.
- **Garage past midnight:** "Garage open since 3:10 pm" gains its day once it has been open past midnight ("Garage open since Fri 3:10 pm").

## Design
- **Who survives the sweep (my call, approved):**
  - Garage open or unknown, Ron stuck or in error, and litter box faults (stuck, pinch, fault, off) stay until fixed.
  - The print stays while printing.
  - The EV row stays (it shows only while the EV card is off screen).
  - Everything else is swept: HA notifications (even while uncleared in HA), thirsty plants, litter chores (empty or full drawer, add litter), the pet weight, power, Ron running/returning/charging, litter box busy.
- **A swept row stays gone until its state changes again** (a new notification, a new weighing, a plant watered and dry again). The sweep is a pure function of a row's `since` and today's local date: shown when `since >= yesterday 12:00`. It changes nothing between midnights.
- **Order (user):** three priorities, each ordered by its rows' last update (`since`), newest first:
  1. Safety and faults: garage open or unknown, Ron stuck or in error, litter box faults.
  2. Other bold rows: HA notifications, thirsty plants, litter chores, the EV row when low.
  3. Everything else (grey): the print, power, Ron running, litter box busy, the pet weight, the EV row.
  Ties keep today's listing order. The app keeps its slicing (three rows, or two and "+N more").
- **5-minute hold (my call on the mechanism):** the add-on keeps the Home card it last published. When a rebuild differs from the published contract only in the Home card, it holds the old card and rebuilds again at the next 5-minute mark. When anything else visible changes (a timer, the calendar, midnight), the current Home card goes out with it. This covers rows appearing and going. Garage and Ron stuck wait too (up to 5 minutes; the garage already waits its `after_minutes` grace).
- **Fixes that come with it:**
  - "Empty litter box" (by drawer level) and "Add litter" remember when they first crossed their threshold. Today they use the level sensor's `last_changed`, which moves with every reading.
  - The time each plant became thirsty survives an add-on restart (persisted with the memo), so an old plant doesn't come back as new.
- **Summary:** its home facts follow the rows after the sweep.

## Approaches considered
- **A. Today's tiers plus a rolling 24 h expiry:** smallest change, but rows vanish at odd hours (1 to 2 extra redraws a day, plus summary rewrites).
- **B. Pure recency plus a rolling 24 h expiry:** the same redraw cost; grey rows bury chores.
- **C. Bands that change only at midnight (chosen, adapted):** no extra redraws. The user chose dropping old rows at midnight over demoting them.

## Non-goals and known limits
- A Home Assistant restart resets `last_changed`, so swept rows tied to it (the weight, the litter status) can come back for a day. Accepted.
- The tablet's own failure rows are moving to a toast (separate TODO) and are not part of this ranking.

## Left to the builder
How the hold is wired into `bridge.py`'s publish path and scheduler, the persistence format for plant times, test layout.

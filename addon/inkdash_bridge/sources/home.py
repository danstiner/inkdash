import math
import re
from dataclasses import dataclass, field
from collections.abc import Iterable, Mapping
from datetime import UTC, datetime, time, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import clock, clock_ampm, round5
from inkdash_bridge.model import States, num, power_kw
from inkdash_bridge.sources.car import ev_status
from inkdash_bridge.options import (
    CarOpt, GarageOpt, LitterBoxOpt, Options, PlantOpt, PowerOpt, PrinterOpt, VacuumOpt,
)

_HYSTERESIS_TENTHS = 2
_POWER_WINDOW = timedelta(hours=1)
_NO_DATA = ("unavailable", "unknown")
_PLANT_RECOVER_POINTS = 5
_LITTER_RECOVER_POINTS = 5
LITTER_BUSY = "Litter box busy"


@dataclass
class HomeMemo:
    power_shown: bool = False
    power_since: datetime | None = None
    # (time, kW or None while the sensor had no reading), oldest first: the readings seen in the
    # last hour, plus the one before it, which held at the window's start.
    power_samples: list[tuple[datetime, float | None]] = field(default_factory=list)
    thirsty: set[str] = field(default_factory=set)
    litter_low: bool = False
    weight_text: str | None = None
    weight_since: datetime | None = None
    plant_since: dict[str, datetime] = field(default_factory=dict)
    ev_key: tuple[str, bool] | None = None
    ev_since: datetime | None = None
    drawer_since: datetime | None = None
    litter_low_since: datetime | None = None


def _garage(states: States, opt: GarageOpt, now: datetime, tz: ZoneInfo) -> list[dict]:
    """The garage only shows when it needs attention: open, or its state unknown."""
    if opt.door not in states:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True, "kind": "garage"}]
    entity = states[opt.door]
    held = now - entity.last_changed
    grace = timedelta(minutes=opt.after_minutes)
    if entity.state == "closed" or held < grace:
        return []
    if entity.state in _NO_DATA:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True, "kind": "garage"}]
    since = entity.last_changed.astimezone(tz)
    # Past midnight, the day goes in too: "Wed 3:10", not a time that could be read as today's.
    when = f"{since:%a} {clock(since)}" if since.date() < now.astimezone(tz).date() else clock(since)
    return [{"icon": "garage", "text": f"Garage open since {when}", "strong": True, "kind": "garage"}]


def printing(states: States, opt: PrinterOpt) -> bool:
    return opt.state in states and states[opt.state].state in opt.printing_states


def printer_end(states: States, opt: PrinterOpt, now: datetime, tz: ZoneInfo) -> datetime | None:
    """When the print finishes (local, to 5 minutes), or None when unknown."""
    end = None
    if opt.finishes_at in states:
        try:
            parsed = datetime.fromisoformat(states[opt.finishes_at].state)
        except ValueError:
            parsed = None
        if parsed is not None and parsed.tzinfo is not None:
            end = parsed.astimezone(tz)
    if end is None:
        minutes = num(states, opt.remaining_minutes)
        if minutes is not None:
            end = now + timedelta(minutes=minutes)
    return round5(end.astimezone(tz)) if end is not None else None


def _printer(states: States, opt: PrinterOpt, now: datetime, tz: ZoneInfo) -> list[dict]:
    if not printing(states, opt):
        return []
    end = printer_end(states, opt, now, tz)
    if end is None:
        return [{"icon": "printer", "text": "Printing", "strong": False, "kind": "printer"}]
    # The finish goes in the text, like the other rows' numbers: today as a time with
    # am/pm ("Printing 2:25\u202fpm"), so an overnight print can't read either way;
    # another day as the day alone ("Printing Sat"), as a day with a time doesn't fit.
    if end.date() != now.astimezone(tz).date():
        when = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")[end.weekday()]
    else:
        when = clock_ampm(end)
    return [{"icon": "printer", "text": f"Printing {when}", "strong": False, "kind": "printer"}]


def _tenths(kw: float) -> int:
    return math.floor(kw * 10 + 0.5)


def _record_power(samples: list[tuple[datetime, float | None]], now: datetime, kw: float | None) -> None:
    """Add a reading, then drop those that ended before the window began."""
    if samples and now < samples[-1][0]:      # the clock went back: start over
        samples.clear()
    if samples and samples[-1][0] == now:
        samples[-1] = (now, kw)
    elif not samples or samples[-1][1] != kw:
        samples.append((now, kw))
    start = now - _POWER_WINDOW
    while len(samples) >= 2 and samples[1][0] <= start:
        samples.pop(0)


def _hour_mean(samples: list[tuple[datetime, float | None]], now: datetime) -> float | None:
    """The time-weighted mean over the last hour, each reading holding until the next one. Gaps
    (no reading) don't count; with no time covered yet (just started), the latest reading."""
    start = now - _POWER_WINDOW
    total = covered = 0.0
    for i, (t, kw) in enumerate(samples):
        end = samples[i + 1][0] if i + 1 < len(samples) else now
        seconds = (end - max(t, start)).total_seconds()
        if kw is None or seconds <= 0:
            continue
        total += kw * seconds
        covered += seconds
    if covered > 0:
        return total / covered
    return samples[-1][1] if samples else None


def _power(states: States, opt: PowerOpt, memo: HomeMemo, now: datetime) -> list[dict]:
    """The house's use over the last hour (less the excluded loads), shown from the threshold:
    an average moves slowly, so the row doesn't redraw with every wobble of the meter."""
    house = power_kw(states, opt.entity)
    excluded = sum(power_kw(states, eid) or 0.0 for eid in opt.exclude)
    _record_power(memo.power_samples, now, None if house is None else max(0.0, house - excluded))
    mean = _hour_mean(memo.power_samples, now)
    if house is None or mean is None:
        memo.power_shown = False
        memo.power_since = None
        return []
    kw_t = _tenths(mean)
    threshold_t = _tenths(opt.notify_above_kw)
    shown = kw_t >= threshold_t or (memo.power_shown and kw_t >= threshold_t - _HYSTERESIS_TENTHS)
    if shown and memo.power_since is None:
        memo.power_since = now
    elif not shown:
        memo.power_since = None
    memo.power_shown = shown
    if not shown:
        return []
    # Whole kW: the threshold still works in tenths, but the text changes less often.
    return [{"icon": "bolt", "text": f"Last hour {math.floor(mean + 0.5)} kW", "strong": False, "kind": "power"}]


def _plants(states: States, plants: tuple[PlantOpt, ...], memo: HomeMemo, now: datetime) -> list[dict]:
    """One row naming the thirsty plants, in option order. Its private "since" is when the
    latest of them became thirsty."""
    names: list[str] = []
    for plant in plants:
        value = num(states, plant.moisture)
        if value is None:  # unknown, not watered: keep the persisted crossing, show no row
            continue
        if plant.name in memo.thirsty:
            if value >= plant.below + _PLANT_RECOVER_POINTS:
                memo.thirsty.discard(plant.name)
                memo.plant_since.pop(plant.name, None)
        elif value < plant.below:
            memo.thirsty.add(plant.name)
            memo.plant_since[plant.name] = now
        if plant.name in memo.thirsty:
            names.append(plant.name)
    if not names:
        return []
    if len(names) == 1:
        text = f"{names[0]} needs water"
    elif len(names) == 2:
        text = f"{names[0]} and {names[1]} need water"
    else:
        text = f"{len(names)} plants need water"
    since = max(memo.plant_since.get(n, now) for n in names)
    return [{"icon": "plant", "text": text, "strong": True, "kind": "plants", "since": since}]


def _text(states: States, entity_id: str | None) -> str:
    """The entity's state, lower-cased; empty when missing or without data."""
    if entity_id is None or entity_id not in states:
        return ""
    value = states[entity_id].state.strip().lower()
    return "" if value in _NO_DATA else value


def _number(value) -> float | None:
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def _vacuum(states: States, opt: VacuumOpt) -> list[dict]:
    """Rows carry private "since" and "kind" keys (when the entity last changed) that home_card removes.
    The Roomba reports "Charging" while docked even when full, so "charging" needs a known
    level below 100. The row shows it in steps of 5, rounded down ("Ron charging 60%"), so a
    charge redraws the row a few times, not with every percent."""
    entity = states.get(opt.entity)
    if entity is None:
        return []
    name = entity.attributes.get("friendly_name") or opt.entity.split(".", 1)[-1]
    state = entity.state.strip().lower()
    status = str(entity.attributes.get("status") or "").lower()
    if state == "error" or "stuck" in status:
        error = entity.attributes.get("error")
        text = f"{name}: {error}" if error and "stuck" not in status else f"{name} stuck"
        return [{"icon": "vacuum", "text": text, "strong": True, "kind": "vacuum_stuck", "since": entity.last_changed}]
    text = {"cleaning": "vacuuming", "returning": "returning"}.get(state)
    if text is None and state == "docked" and "charg" in status:
        level = num(states, opt.battery) if opt.battery else None
        if level is None:
            level = _number(entity.attributes.get("battery_level"))
        if level is not None and level < 100:
            text = f"charging {int(level // 5 * 5)}%"
    if text is None:
        return []
    return [{"icon": "vacuum", "text": f"{name} {text}", "strong": False, "kind": "vacuum", "since": entity.last_changed}]


_LITTER_FULL = {"dfs", "sdf"}
_LITTER_EMPTY = {"df1", "df2"}
_LITTER_FAULTS = (
    ({"otf", "dpf", "hpf", "dhf"}, "Litter box stuck"),
    ({"pd", "spf"}, "Litter box pinch"),
    ({"csf", "scf", "br"}, "Litter box fault"),
    ({"off", "offline"}, "Litter box off"),
)


def pet_name(opt: LitterBoxOpt, device_names: Mapping[str, str]) -> str:
    """The option, else the weight sensor's device's name (a Whisker pet profile's), else "Cat"."""
    return opt.pet_name or (opt.pet_weight and device_names.get(opt.pet_weight)) or "Cat"


def _litter_box(states: States, opt: LitterBoxOpt, memo: HomeMemo, device_names: Mapping[str, str],
                now: datetime) -> list[dict]:
    """Grey rows carry a private "since" that home_card removes: when the sensor last changed, or for the
    drawer and add-litter rows, when their level crossed its threshold."""
    def row(icon, text, strong=True, since=None, kind="litter"):
        out = {"icon": icon, "text": text, "strong": strong, "kind": kind}
        if since is not None:
            out["since"] = since
        return out

    def changed(entity_id):
        return states[entity_id].last_changed if entity_id in states else None

    code = _text(states, opt.status)
    drawer = num(states, opt.waste_drawer)
    litter = num(states, opt.litter_level)
    weight = num(states, opt.pet_weight)
    rows = []
    drawer_full = drawer is not None and drawer >= opt.full_above
    drawer_shown = drawer_full and code not in _LITTER_FULL | _LITTER_EMPTY
    if drawer is not None:  # unknown leaves the persisted crossing alone
        if not drawer_full:
            memo.drawer_since = None
        elif memo.drawer_since is None:
            memo.drawer_since = now
    if code in _LITTER_FULL:
        rows.append(row("litter", "Litter box full", since=changed(opt.status)))
    elif code in _LITTER_EMPTY:
        rows.append(row("litter", "Empty litter box", since=changed(opt.status)))
    elif drawer_shown:
        rows.append(row("litter", "Empty litter box", since=memo.drawer_since))
    rows += [row("litter", text, since=changed(opt.status), kind="litter_fault") for codes, text in _LITTER_FAULTS if code in codes]
    low = False
    if litter is not None:  # unknown leaves the persisted crossing alone and shows no row
        low = litter < opt.litter_below or (memo.litter_low and litter < opt.litter_below + _LITTER_RECOVER_POINTS)
        memo.litter_low = low
        if not low:
            memo.litter_low_since = None
        elif memo.litter_low_since is None:
            memo.litter_low_since = now
    if low:
        rows.append(row("litter", "Add litter", since=memo.litter_low_since))
    if code in ("ccp", "ec"):
        rows.append(row("litter", LITTER_BUSY, False, states[opt.status].last_changed, "litter_busy"))
    if weight is not None and weight > 0:  # the Litter-Robot reports 0 before any weighing
        unit = states[opt.pet_weight].attributes.get("unit_of_measurement")
        text = f"{pet_name(opt, device_names)} {weight:.1f}" + (f" {unit}" if unit else "")
        if text != memo.weight_text or memo.weight_since is None:
            memo.weight_text, memo.weight_since = text, states[opt.pet_weight].last_changed
        rows.append(row("paw", text, False, memo.weight_since, "pet_weight"))
    else:
        memo.weight_text = memo.weight_since = None
    return rows


_LINK = re.compile(r"!?\[([^\]]*)\]\([^)]*\)")
_LINE_MARKER = re.compile(r"^(#{1,6}\s+|[-*+]\s+)")
_MARKUP = re.compile(r"\*\*|__|`")


def notification_text(n: dict) -> str:
    """One plain line: the title, else the message's first non-empty line, markdown removed."""
    title = (n.get("title") or "").strip()
    raw = title
    if not raw:
        raw = next((ln.strip() for ln in (n.get("message") or "").splitlines() if ln.strip()), "")
        raw = _LINE_MARKER.sub("", raw)
    return " ".join(_MARKUP.sub("", _LINK.sub(r"\1", raw)).split())


def _created(n: dict):
    raw = n.get("created_at") or ""
    try:
        parsed = datetime.fromisoformat(raw)
    except ValueError:
        return (1, 0.0, raw)
    if parsed.tzinfo is None:
        return (1, 0.0, raw)
    return (0, parsed.timestamp(), "")


def _notification_items(notifications: Iterable[dict], now: datetime) -> list[dict]:
    """Newest first; every notification is a warning. Rows carry private "since" and "kind" keys (when created)."""
    rows = []
    for n in sorted(notifications, key=_created, reverse=True):
        text = notification_text(n)
        if text:
            kind, stamp, _ = _created(n)
            since = datetime.fromtimestamp(stamp, UTC) if kind == 0 else now
            rows.append({"icon": "alert", "text": text, "strong": True, "kind": "notification", "since": since})
    return rows


_PRIVATE = ("since", "kind")


def _public(row: dict) -> dict:
    return {k: v for k, v in row.items() if k not in _PRIVATE}


def notification_rows(notifications: Iterable[dict]) -> list[dict]:
    """Newest first; every notification is a warning."""
    return [_public(r)
            for r in _notification_items(notifications, datetime.now(UTC))]


def _ev(states: States, opt: CarOpt, memo: HomeMemo, now: datetime, name: str | None = None) -> list[dict]:
    """The EV row, led by the car's name in Home Assistant ("EV" without one); the app shows
    it only while the EV card is hidden. Its since is when the charge state or the low flag
    last changed (a new percentage alone is not a change)."""
    battery, state, limit = ev_status(states, opt)
    if battery is None:
        memo.ev_key = memo.ev_since = None
        return []
    low = battery < 20
    if memo.ev_key != (state, low) or memo.ev_since is None:
        memo.ev_key, memo.ev_since = (state, low), now
    text = f"{(name or '').strip() or 'EV'} {battery}%" + (f" \u2192 {limit}%" if limit is not None else "")
    icon = "car-charging" if state == "charging" else "car"
    return [{"icon": icon, "text": text, "strong": low, "hideWith": "car", "kind": "ev", "since": memo.ev_since}]


# Display priority: tier 0 (safety) first, then other bold rows (tier 1), then grey rows (tier 2).
# A kind missing from _TIERS is tier 1 if bold, else tier 2. Rows of a _KEEP kind survive the sweep
# (tier 0 rows always do).
_TIERS = {"garage": 0, "vacuum_stuck": 0, "litter_fault": 0}
_KEEP = {"garage", "vacuum_stuck", "litter_fault", "printer", "ev"}


def home_card(states: States, opts: Options, now: datetime, tz: ZoneInfo, memo: HomeMemo,
              notifications: Iterable[dict] = (), device_names: Mapping[str, str] | None = None) -> dict:
    """Rows rank by tier (_TIERS), each tier newest state change first (ties: notifications, garage,
    plants, printer, power, Ron, litter box, EV). Rows older than noon yesterday (local) are
    dropped unless their kind is in _KEEP."""
    rows = _notification_items(notifications, now)
    if opts.garage is not None:
        door = states.get(opts.garage.door)
        since = door.last_changed if door is not None else now
        rows += [dict(r, since=since) for r in _garage(states, opts.garage, now, tz)]
    if opts.plants:
        rows += _plants(states, opts.plants, memo, now)
    if opts.printer is not None:
        since = states[opts.printer.state].last_changed if opts.printer.state in states else now
        rows += [dict(r, since=since) for r in _printer(states, opts.printer, now, tz)]
    if opts.power is not None:
        rows += [dict(r, since=memo.power_since) for r in _power(states, opts.power, memo, now)]
    if opts.vacuum is not None:
        rows += _vacuum(states, opts.vacuum)
    if opts.litter_box is not None:
        rows += _litter_box(states, opts.litter_box, memo, device_names or {}, now)
    if opts.car is not None:
        rows += _ev(states, opts.car, memo, now, (device_names or {}).get(opts.car.battery))
    rows = [r if r.get("since") is not None else dict(r, since=now) for r in rows]
    cutoff = datetime.combine(now.astimezone(tz).date() - timedelta(days=1), time(12, 0), tzinfo=tz)

    def tier(r):
        return _TIERS.get(r["kind"], 1 if r["strong"] else 2)

    rows = [r for r in rows if tier(r) == 0 or r["kind"] in _KEEP or r["since"] >= cutoff]
    ordered = sorted(rows, key=lambda r: (tier(r), -r["since"].timestamp()))  # stable
    return {"type": "status", "label": "Home",
            "rows": [_public(r) for r in ordered]}

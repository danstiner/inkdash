import math
import re
from dataclasses import dataclass, field
from collections.abc import Iterable
from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import clock, round5
from inkdash_bridge.model import States, num, power_kw
from inkdash_bridge.options import GarageOpt, Options, PlantOpt, PowerOpt, PrinterOpt

_HYSTERESIS_TENTHS = 2
_NO_DATA = ("unavailable", "unknown")
_PLANT_RECOVER_POINTS = 5


@dataclass
class HomeMemo:
    power_shown: bool = False
    thirsty: set[str] = field(default_factory=set)


def _garage(states: States, opt: GarageOpt, now: datetime, tz: ZoneInfo) -> list[dict]:
    """The garage only shows when it needs attention: open, or its state unknown."""
    if opt.door not in states:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True}]
    entity = states[opt.door]
    held = now - entity.last_changed
    grace = timedelta(minutes=opt.after_minutes)
    if entity.state == "closed" or held < grace:
        return []
    if entity.state in _NO_DATA:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True}]
    since = entity.last_changed.astimezone(tz)
    return [{"icon": "garage", "text": f"Garage open since {clock(since)}", "strong": True}]


def _printer(states: States, opt: PrinterOpt, now: datetime, tz: ZoneInfo) -> list[dict]:
    if opt.state not in states or states[opt.state].state not in opt.printing_states:
        return []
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
    if end is None:
        return [{"icon": "printer", "text": "Printing", "strong": False}]
    return [{"icon": "printer", "text": "Print done", "detail": clock(round5(end)), "strong": False}]


def _tenths(kw: float) -> int:
    return math.floor(kw * 10 + 0.5)


def _power(states: States, opt: PowerOpt, memo: HomeMemo) -> list[dict]:
    house = power_kw(states, opt.entity)
    if house is None:
        memo.power_shown = False
        return []
    excluded = sum(power_kw(states, eid) or 0.0 for eid in opt.exclude)
    kw_t = _tenths(max(0.0, house - excluded))
    threshold_t = _tenths(opt.notify_above_kw)
    shown = kw_t >= threshold_t or (memo.power_shown and kw_t >= threshold_t - _HYSTERESIS_TENTHS)
    memo.power_shown = shown
    if not shown:
        return []
    return [{"icon": "bolt", "text": f"Using {kw_t / 10:.1f} kW", "strong": False}]


def _plants(states: States, plants: tuple[PlantOpt, ...], memo: HomeMemo) -> list[dict]:
    """One row naming the thirsty plants, in option order."""
    names: list[str] = []
    for plant in plants:
        value = num(states, plant.moisture)
        if value is None:
            memo.thirsty.discard(plant.name)
            continue
        if plant.name in memo.thirsty:
            if value >= plant.below + _PLANT_RECOVER_POINTS:
                memo.thirsty.discard(plant.name)
        elif value < plant.below:
            memo.thirsty.add(plant.name)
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
    return [{"icon": "plant", "text": text, "strong": True}]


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


def notification_rows(notifications: Iterable[dict]) -> list[dict]:
    """Newest first; every notification is a warning."""
    rows = []
    for n in sorted(notifications, key=_created, reverse=True):
        text = notification_text(n)
        if text:
            rows.append({"icon": "alert", "text": text, "strong": True})
    return rows


def home_card(states: States, opts: Options, now: datetime, tz: ZoneInfo, memo: HomeMemo,
              notifications: Iterable[dict] = ()) -> dict:
    """Warnings (bold) first: notifications, garage, plants. Things in progress after: printer, power."""
    rows = notification_rows(notifications)
    if opts.garage is not None:
        rows += _garage(states, opts.garage, now, tz)
    if opts.plants:
        rows += _plants(states, opts.plants, memo)
    if opts.printer is not None:
        rows += _printer(states, opts.printer, now, tz)
    if opts.power is not None:
        rows += _power(states, opts.power, memo)
    return {"type": "status", "label": "Home", "rows": rows}

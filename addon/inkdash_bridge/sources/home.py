import math
from dataclasses import dataclass, field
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


def _garage(states: States, opt: GarageOpt, now: datetime, tz: ZoneInfo) -> tuple[list[dict], bool]:
    """Returns (exception rows, whether the grey 'Garage closed' line applies)."""
    if opt.door not in states:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True}], False
    entity = states[opt.door]
    held = now - entity.last_changed
    grace = timedelta(minutes=opt.after_minutes)
    if entity.state == "closed":
        return [], True
    if held < grace:
        return [], False
    if entity.state in _NO_DATA:
        return [{"icon": "garage", "text": "Garage status unknown", "strong": True}], False
    since = entity.last_changed.astimezone(tz)
    return [{"icon": "garage", "text": f"Garage open since {clock(since)}", "strong": True}], False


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
        return [{"icon": "printer", "text": "Printing", "strong": True}]
    return [{"icon": "printer", "text": f"Print done {clock(round5(end))}", "strong": True}]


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
    return [{"icon": "bolt", "text": f"Using {kw_t / 10:.1f} kW", "strong": True}]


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


def home_card(states: States, opts: Options, now: datetime, tz: ZoneInfo, memo: HomeMemo) -> dict:
    rows: list[dict] = []
    closed_line = False
    if opts.garage is not None:
        garage_rows, closed_line = _garage(states, opts.garage, now, tz)
        rows += garage_rows
    if opts.printer is not None:
        rows += _printer(states, opts.printer, now, tz)
    if opts.power is not None:
        rows += _power(states, opts.power, memo)
    if opts.plants:
        rows += _plants(states, opts.plants, memo)
    if closed_line:
        rows.append({"icon": "check", "text": "Garage closed", "strong": False})
    return {"type": "status", "label": "Home", "rows": rows}

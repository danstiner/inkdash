from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import clock_ampm, round5, whole
from inkdash_bridge.model import States, is_on, num, power_kw
from inkdash_bridge.options import CarOpt

_CHARGING_KW = 0.5


def _data_time(states: States, opt: CarOpt) -> datetime | None:
    """When the car last reported: the updated sensor, else time_to_full's last_changed."""
    if opt.updated in states:
        try:
            parsed = datetime.fromisoformat(states[opt.updated].state)
        except ValueError:
            parsed = None
        if parsed is not None and parsed.tzinfo is not None:
            return parsed
    if opt.time_to_full in states:
        return states[opt.time_to_full].last_changed
    return None


def _ready(states: States, opt: CarOpt, tz: ZoneInfo) -> datetime | None:
    minutes = num(states, opt.time_to_full)
    start = _data_time(states, opt)
    if minutes is None or start is None:
        return None
    return round5((start + timedelta(minutes=minutes)).astimezone(tz))


def _charging(states: States, opt: CarOpt) -> bool:
    kw = power_kw(states, opt.charger_power)
    if kw is not None:
        return kw > _CHARGING_KW
    return is_on(states, opt.charging) is True


def car_card(states: States, opt: CarOpt, tz: ZoneInfo) -> dict:
    battery = whole(num(states, opt.battery))
    limit = whole(num(states, opt.limit))
    charging = _charging(states, opt)
    plugged = is_on(states, opt.plugged) is True

    if battery is None:
        line = "No data from the car"
    elif charging and limit is not None:
        line = f"To {limit}%"
        ready = _ready(states, opt, tz)
        if ready is not None:
            line += f" · {clock_ampm(ready)}"
    elif charging:
        line = "Charging"
    elif plugged and limit is not None and battery >= limit:
        line = "Charged · plugged in"
    elif plugged:
        line = "Plugged in"
    else:
        line = "Not plugged in"

    return {"type": "car", "battery": battery, "limit": limit, "line": line}

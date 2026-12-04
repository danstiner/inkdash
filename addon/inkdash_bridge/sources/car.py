from datetime import datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import whole
from inkdash_bridge.model import States, is_on, num, power_kw
from inkdash_bridge.options import CarOpt

_CHARGING_KW = 0.5
# Home Level 2 tops out near 19 kW; above this the car is on a DC fast charger.
_DC_KW = 20.0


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


def _charging(states: States, opt: CarOpt) -> str | None:
    """"ac", "dc" or None.

    DC: the car reports charging at more than 20 kW (a fast charger anywhere).
    AC: the home charger is drawing power. Only without a home-charger reading
    does the car's own charging flag count as AC; next to an idle home charger
    it is usually just stale (the car reports every 30 minutes or so).
    """
    car_on = is_on(states, opt.charging) is True
    car_kw = power_kw(states, opt.charging_power)
    if car_on and car_kw is not None and car_kw > _DC_KW:
        return "dc"
    home_kw = power_kw(states, opt.charger_power)
    if home_kw is not None:
        return "ac" if home_kw > _CHARGING_KW else None
    return "ac" if car_on else None


def _limits(states: States, opt: CarOpt, mode: str | None) -> tuple[int | None, int | None]:
    """(AC limit, the limit that applies now). The limit (and its tick on the screen) only
    shows while charging: the AC limit on AC, the DC limit on DC."""
    ac_limit = whole(num(states, opt.limit))
    return ac_limit, {"ac": ac_limit, "dc": whole(num(states, opt.dc_limit))}.get(mode)


def ev_status(states: States, opt: CarOpt) -> tuple[int | None, str, int | None]:
    """(battery, "charging" | "plugged" | "unplugged", limit while charging)."""
    mode = _charging(states, opt)
    state = "charging" if mode else "plugged" if is_on(states, opt.plugged) is True else "unplugged"
    return whole(num(states, opt.battery)), state, _limits(states, opt, mode)[1]


def _lock(states: States, opt: CarOpt) -> str | None:
    """"Locked", "Unlocked" (open counts), or None when the lock is unknown or in transit."""
    if opt.lock is None or opt.lock not in states:
        return None
    return {"locked": "Locked", "unlocked": "Unlocked", "open": "Unlocked"}.get(states[opt.lock].state)


def car_card(states: States, opt: CarOpt, tz: ZoneInfo, name: str | None = None) -> dict:
    """`name`: the car's name in Home Assistant, for the card's label (the display says "EV" without one)."""
    battery = whole(num(states, opt.battery))
    mode = _charging(states, opt)
    charging = mode is not None
    plugged = is_on(states, opt.plugged) is True
    ac_limit, limit = _limits(states, opt, mode)

    if battery is None:
        status = [{"text": "No data from car", "strong": False}]
    else:
        lock = _lock(states, opt)
        if charging:
            plug = "charging"
        elif plugged and ac_limit is not None and battery >= ac_limit:
            plug = "charged"
        else:
            plug = "plugged in" if plugged else None
        parts = [] if lock is None else [(lock, lock == "Unlocked")]
        if plug is not None:
            parts.append((plug if parts else plug.capitalize(), False))
        status = [{"text": t, "strong": strong} for t, strong in parts]

    card = {"type": "car", "battery": battery, "limit": limit, "status": status}
    if name and name.strip():
        card["label"] = name.strip()
    return card

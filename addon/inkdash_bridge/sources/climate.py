import math
from typing import Literal

from inkdash_bridge.fmt import whole
from inkdash_bridge.model import EntityState

_MODES = ("heat", "cool", "heat_cool", "off")
_HEAT_LIMITS = (45, 80)
_COOL_LIMITS = (60, 90)
_MIN_GAP = 2


def _num(x) -> float | None:
    """A finite number from an arbitrary attribute value, else None."""
    try:
        v = float(x)
    except (TypeError, ValueError):
        return None
    return v if math.isfinite(v) else None


def _whole(x) -> int | None:
    return whole(_num(x))


def _clamp(v: int, lo: int, hi: int) -> int:
    return max(lo, min(hi, v))


def _mode(state: EntityState | None) -> str:
    if state is None:
        return "off"
    return state.state if state.state in _MODES else "off"


def climate_card(state: EntityState | None, entity_id: str, humidity: float | None = None) -> dict:
    """`humidity` (from a separate sensor, e.g. Google Nest's) wins over the
    thermostat's own `current_humidity` attribute when it is known."""
    mode = _mode(state)
    card = {
        "type": "climate",
        "entity": entity_id,
        "mode": mode,
        "action": "off",
        "current": None,
        "humidity": None,
        "heatTo": None,
        "coolTo": None,
    }
    if state is None or state.state not in _MODES:
        return card

    attrs = state.attributes
    card["current"] = _whole(attrs.get("current_temperature"))
    card["humidity"] = _whole(humidity if humidity is not None else attrs.get("current_humidity"))
    if mode == "off":
        return card

    card["action"] = attrs.get("hvac_action") or "idle"
    if mode == "heat":
        card["heatTo"] = _whole(attrs.get("temperature"))
    elif mode == "cool":
        card["coolTo"] = _whole(attrs.get("temperature"))
    else:
        card["heatTo"] = _whole(attrs.get("target_temp_low"))
        card["coolTo"] = _whole(attrs.get("target_temp_high"))
    return card


def set_temperature_data(state: EntityState, target: Literal["heat", "cool"],
                         value: float) -> dict:
    mode = _mode(state)
    if mode == "off":
        raise ValueError("thermostat is off")

    v = _num(value)
    if v is None:
        raise ValueError("set point must be a finite number")
    v = whole(v)

    attrs = state.attributes
    if mode == "heat":
        return {"temperature": _clamp(v, *_HEAT_LIMITS)}
    if mode == "cool":
        return {"temperature": _clamp(v, *_COOL_LIMITS)}

    low = _whole(attrs.get("target_temp_low"))
    high = _whole(attrs.get("target_temp_high"))
    if target == "heat":
        if high is None:
            raise ValueError("thermostat reports no cool set point")
        low = _clamp(v, _HEAT_LIMITS[0], min(_HEAT_LIMITS[1], high - _MIN_GAP))
    else:
        if low is None:
            raise ValueError("thermostat reports no heat set point")
        high = _clamp(v, max(_COOL_LIMITS[0], low + _MIN_GAP), _COOL_LIMITS[1])
    return {"target_temp_low": low, "target_temp_high": high}

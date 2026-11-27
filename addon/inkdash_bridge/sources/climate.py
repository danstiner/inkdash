from typing import Literal

from inkdash_bridge.fmt import whole
from inkdash_bridge.model import EntityState

_MODES = ("heat", "cool", "heat_cool", "off")
_NO_VALUE = {"unavailable", "unknown", ""}
_HEAT_LIMITS = (45, 80)
_COOL_LIMITS = (60, 90)
_MIN_GAP = 2


def _clamp(v: float, lo: float, hi: float) -> float:
    return max(lo, min(hi, v))


def _mode(state: EntityState | None) -> str:
    if state is None:
        return "off"
    return state.state if state.state in _MODES else "off"


def climate_card(state: EntityState | None, entity_id: str) -> dict:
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
    card["current"] = whole(attrs.get("current_temperature"))
    card["humidity"] = whole(attrs.get("current_humidity"))
    if mode == "off":
        return card

    card["action"] = attrs.get("hvac_action") or "idle"
    if mode == "heat":
        card["heatTo"] = whole(attrs.get("temperature"))
    elif mode == "cool":
        card["coolTo"] = whole(attrs.get("temperature"))
    else:
        card["heatTo"] = whole(attrs.get("target_temp_low"))
        card["coolTo"] = whole(attrs.get("target_temp_high"))
    return card


def set_temperature_data(state: EntityState, target: Literal["heat", "cool"],
                         value: float) -> dict:
    mode = _mode(state)
    if mode == "off":
        raise ValueError("thermostat is off")

    v = whole(value)
    attrs = state.attributes
    if mode == "heat":
        return {"temperature": _clamp(v, *_HEAT_LIMITS)}
    if mode == "cool":
        return {"temperature": _clamp(v, *_COOL_LIMITS)}

    low = whole(attrs.get("target_temp_low"))
    high = whole(attrs.get("target_temp_high"))
    if target == "heat":
        hi_limit = min(_HEAT_LIMITS[1], high - _MIN_GAP) if high is not None else _HEAT_LIMITS[1]
        low = _clamp(v, _HEAT_LIMITS[0], hi_limit)
    else:
        lo_limit = max(_COOL_LIMITS[0], low + _MIN_GAP) if low is not None else _COOL_LIMITS[0]
        high = _clamp(v, lo_limit, _COOL_LIMITS[1])
    return {"target_temp_low": low, "target_temp_high": high}

from collections.abc import Mapping
from dataclasses import dataclass
import math
from datetime import datetime
from typing import Any


@dataclass(frozen=True)
class EntityState:
    entity_id: str
    state: str
    attributes: Mapping[str, Any]
    last_changed: datetime
    last_updated: datetime

    @classmethod
    def from_ha(cls, d: dict) -> "EntityState":
        return cls(
            entity_id=d["entity_id"],
            state=str(d["state"]),
            attributes=d.get("attributes") or {},
            last_changed=datetime.fromisoformat(d["last_changed"]),
            last_updated=datetime.fromisoformat(d["last_updated"]),
        )


States = Mapping[str, EntityState]

_NO_VALUE = {"unavailable", "unknown", ""}


def num(states: States, entity_id: str | None) -> float | None:
    if entity_id is None or entity_id not in states:
        return None
    raw = states[entity_id].state
    if raw.strip().lower() in _NO_VALUE:
        return None
    try:
        value = float(raw)
    except ValueError:
        return None
    return value if math.isfinite(value) else None


def is_on(states: States, entity_id: str | None) -> bool | None:
    if entity_id is None or entity_id not in states:
        return None
    return {"on": True, "off": False}.get(states[entity_id].state)


def power_kw(states: States, entity_id: str | None) -> float | None:
    value = num(states, entity_id)
    if value is None:
        return None
    unit = states[entity_id].attributes.get("unit_of_measurement")
    if unit == "W":
        return value / 1000
    if unit == "kW":
        return value
    return None

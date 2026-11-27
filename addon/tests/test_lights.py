from datetime import datetime, timezone

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import LightOpt
from inkdash_bridge.sources.lights import lights_card

T = datetime(2026, 11, 26, tzinfo=timezone.utc)


def ent(entity_id: str, state: str) -> EntityState:
    return EntityState(entity_id, state, {}, T, T)


def test_lights_card():
    states = {
        "light.kitchen": ent("light.kitchen", "on"),
        "light.porch": ent("light.porch", "off"),
    }
    lights = [
        LightOpt("light.porch", "Porch"),
        LightOpt("light.kitchen", "Kitchen"),
    ]
    assert lights_card(states, lights) == {
        "type": "lights",
        "lights": [
            {"entity": "light.porch", "name": "Porch", "on": False},
            {"entity": "light.kitchen", "name": "Kitchen", "on": True},
        ],
    }


def test_light_unavailable_off():
    states = {"light.den": ent("light.den", "unavailable")}
    assert lights_card(states, [LightOpt("light.den", "Den")]) == {
        "type": "lights",
        "lights": [{"entity": "light.den", "name": "Den", "on": False}],
    }


def test_light_missing_from_states_off():
    assert lights_card({}, [LightOpt("light.gone", "Gone")]) == {
        "type": "lights",
        "lights": [{"entity": "light.gone", "name": "Gone", "on": False}],
    }

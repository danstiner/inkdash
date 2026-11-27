from collections.abc import Sequence

from inkdash_bridge.model import States
from inkdash_bridge.options import LightOpt


def lights_card(states: States, lights: Sequence[LightOpt]) -> dict:
    out = []
    for light in lights:
        s = states.get(light.entity)
        out.append({
            "entity": light.entity,
            "name": light.name,
            "on": s is not None and s.state == "on",
        })
    return {"type": "lights", "lights": out}

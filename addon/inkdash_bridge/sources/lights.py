from inkdash_bridge.model import States
from inkdash_bridge.options import Options

MAX_BUTTONS = 3


def _light_button(states: States, entity: str, name: str | None) -> dict:
    s = states.get(entity)
    if not name:
        friendly = s.attributes.get("friendly_name") if s is not None else None
        name = friendly if isinstance(friendly, str) and friendly else entity.split(".", 1)[1]
    return {"kind": "light", "entity": entity, "name": name, "on": s is not None and s.state == "on"}


def actions_card(states: States, opts: Options) -> dict | None:
    """The Actions card; the legacy `lights` option still gives lights alone, labelled "Lights"."""
    if opts.actions:
        label = "Actions"
        buttons = [{"kind": "cook", "name": a.name or "Cook"} if a.button == "cook"
                   else _light_button(states, a.button, a.name) for a in opts.actions]
    elif opts.lights:
        label = "Lights"
        buttons = [_light_button(states, light.entity, light.name) for light in opts.lights]
    else:
        return None
    return {"type": "actions", "label": label, "buttons": buttons[:MAX_BUTTONS]}

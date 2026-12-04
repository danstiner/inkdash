from inkdash_bridge.model import States
from inkdash_bridge.options import Options

MAX_BUTTONS = 3


def _light_button(states: States, entity: str, name: str | None) -> dict:
    s = states.get(entity)
    if not name:
        friendly = s.attributes.get("friendly_name") if s is not None else None
        name = friendly if isinstance(friendly, str) and friendly else entity.split(".", 1)[1]
    return {"kind": "light", "entity": entity, "name": name, "on": s is not None and s.state == "on"}


def _button(states: States, entity: str, name: str | None) -> dict:
    """A light or switch is on when on; a vacuum is on while it is cleaning (a tap then sends it home)."""
    button = _light_button(states, entity, name)
    if entity.startswith("vacuum."):
        s = states.get(entity)
        button.update(kind="vacuum", on=s is not None and s.state.strip().lower() == "cleaning")
    return button


def actions_card(states: States, opts: Options) -> dict | None:
    """The Actions card; the legacy `lights` option still gives lights alone, labelled "Lights"."""
    if opts.actions:
        label = "Actions"
        buttons = [{"kind": "cook", "name": a.name or "Cook"} if a.button == "cook"
                   else _button(states, a.button, a.name) for a in opts.actions]
    elif opts.lights:
        label = "Lights"
        buttons = [_light_button(states, light.entity, light.name) for light in opts.lights]
    else:
        return None
    return {"type": "actions", "label": label, "buttons": buttons[:MAX_BUTTONS]}

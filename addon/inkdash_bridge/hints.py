import re
from dataclasses import fields

from .options import Options

MAX_CANDIDATES = 15
_ENTITY_ID = re.compile(r"[a-z_]+\.[a-z0-9_]+")  # not a pet name like "Mr. Whiskers"


def _labelled(opts: Options) -> list[tuple[str, str]]:
    """(option path, entity id) for every configured entity."""
    out: list[tuple[str, str | None]] = [("weather", opts.weather), ("climate", opts.climate)]
    out += [(f"lights[{i}]", light.entity) for i, light in enumerate(opts.lights)]
    out += [(f"actions[{i}]", a.button) for i, a in enumerate(opts.actions) if a.button != "cook"]
    out += [("timer_speaker", opts.timer_speaker), ("shopping_list", opts.shopping_list)]
    for name in ("car", "power", "garage", "printer", "vacuum", "litter_box"):
        section = getattr(opts, name)
        if section is None:
            continue
        for f in fields(section):
            v = getattr(section, f.name)
            if isinstance(v, str) and _ENTITY_ID.fullmatch(v):
                out.append((f"{name}.{f.name}", v))
            elif f.name == "exclude":
                out += [(f"{name}.exclude", e) for e in v]
    return [(label, e) for label, e in out if e]


def entity_hints(opts: Options, states: list[dict]) -> list[str]:
    """One line per configured entity missing from Home Assistant."""
    known = {s["entity_id"] for s in states}
    lines = []
    for label, entity in _labelled(opts):
        if entity in known:
            continue
        domain = entity.split(".", 1)[0]
        same = sorted(e for e in known if e.split(".", 1)[0] == domain)
        shown = ", ".join(same[:MAX_CANDIDATES]) or "none"
        if len(same) > MAX_CANDIDATES:
            shown += f", … ({len(same) - MAX_CANDIDATES} more)"
        lines.append(f"{label}: {entity} not found. {domain} entities: {shown}")
    return lines

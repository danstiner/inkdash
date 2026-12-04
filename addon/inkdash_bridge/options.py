import json
from dataclasses import dataclass, fields
from pathlib import Path
from typing import Any


@dataclass(frozen=True)
class LightOpt:
    entity: str
    name: str


@dataclass(frozen=True)
class ActionOpt:
    button: str                        # "cook", or a light.* / switch.* / vacuum.* entity
    name: str | None = None


@dataclass(frozen=True)
class CarOpt:
    battery: str
    limit: str | None = None
    charging: str | None = None
    plugged: str | None = None
    time_to_full: str | None = None
    updated: str | None = None
    charger_power: str | None = None
    dc_limit: str | None = None
    charging_power: str | None = None
    lock: str | None = None


@dataclass(frozen=True)
class PowerOpt:
    entity: str
    exclude: tuple[str, ...] = ()
    notify_above_kw: float = 1.5


@dataclass(frozen=True)
class GarageOpt:
    door: str
    after_minutes: int = 5


@dataclass(frozen=True)
class PrinterOpt:
    state: str
    printing_states: tuple[str, ...] = ("printing", "running")
    finishes_at: str | None = None
    remaining_minutes: str | None = None


@dataclass(frozen=True)
class VacuumOpt:
    entity: str
    battery: str | None = None


@dataclass(frozen=True)
class LitterBoxOpt:
    status: str
    waste_drawer: str | None = None
    litter_level: str | None = None
    pet_weight: str | None = None
    full_above: float = 90
    litter_below: float = 70
    pet_name: str | None = None        # else the pet weight sensor's device's name (a Whisker pet profile), else "Cat"
    pet_visits: str | None = None      # visits today, for the summary


@dataclass(frozen=True)
class PlantOpt:
    name: str
    moisture: str
    below: float = 20


@dataclass(frozen=True)
class SummaryOpt:
    models: tuple[str, ...] = ()
    timeout_s: int = 90
    fallback: str = "rules"
    at: tuple[str, ...] = ("05:30",)
    instructions: str | None = None    # replaces summary.INSTRUCTIONS when set


@dataclass(frozen=True)
class Options:
    dashboard_token: str
    weather: str
    climate: str | None
    lights: tuple[LightOpt, ...]
    car: CarOpt | None
    power: PowerOpt | None
    garage: GarageOpt | None
    printer: PrinterOpt | None
    summary: SummaryOpt
    todoist_token: str | None
    todoist_filter: str = "today | overdue"
    calendars_exclude: tuple[str, ...] = ()
    media_exclude: tuple[str, ...] = ()
    port: int = 8765
    plants: tuple[PlantOpt, ...] = ()
    climate_humidity: str | None = None
    vacuum: VacuumOpt | None = None
    litter_box: LitterBoxOpt | None = None
    actions: tuple[ActionOpt, ...] = ()
    mealie_url: str | None = None
    timer_speaker: str | None = None
    shopping_list: str | None = None


class OptionsError(ValueError):
    def __init__(self, problems: list[str]):
        super().__init__("\n".join(problems))
        self.problems = problems


class _Reader:
    """Typed access to one dict that records problems under a key path."""

    def __init__(self, raw: Any, path: str, problems: list[str]):
        self.raw, self.path, self.problems = raw, path, problems

    def _key(self, key: str) -> str:
        return f"{self.path}.{key}" if self.path else key

    def _bad(self, key: str, msg: str) -> None:
        self.problems.append(f"{self._key(key)}: {msg}")

    def _get(self, key: str, kind: str, ok) -> Any:
        v = self.raw.get(key)
        if v is None:
            return None
        if not ok(v):
            self._bad(key, f"must be {kind}")
            return None
        return v

    def string(self, key: str, required: bool = False, default: str | None = None) -> str | None:
        v = self._get(key, "a string", lambda x: isinstance(x, str))
        if v is None or v == "":
            if required and not any(p.startswith(self._key(key) + ":") for p in self.problems):
                self._bad(key, "required")
            return default
        return v

    def number(self, key: str, default: float) -> float:
        v = self._get(key, "a number",
                      lambda x: isinstance(x, (int, float)) and not isinstance(x, bool))
        return default if v is None else float(v)

    def integer(self, key: str, default: int) -> int:
        v = self._get(key, "an integer", lambda x: isinstance(x, int) and not isinstance(x, bool))
        return default if v is None else v

    def strings(self, key: str, default: tuple[str, ...]) -> tuple[str, ...]:
        v = self._get(key, "a list of strings",
                      lambda x: isinstance(x, list) and all(isinstance(i, str) for i in x))
        return default if v is None else tuple(v)


def _section(raw: dict, key: str, problems: list[str]) -> _Reader | None:
    """The section's reader, or None when absent, null or empty."""
    v = raw.get(key)
    if v is None or v == {}:
        return None
    if not isinstance(v, dict):
        problems.append(f"{key}: must be an object")
        return None
    return _Reader(v, key, problems)


def _simple(r: _Reader | None, cls, required: str):
    """Build a dataclass of optional strings plus one required string."""
    if r is None:
        return None
    kwargs = {}
    for f in fields(cls):
        kwargs[f.name] = r.string(f.name, required=f.name == required)
    return kwargs


_BUTTON_DOMAINS = ("light.", "switch.", "vacuum.")


def parse_options(raw: dict) -> Options:
    problems: list[str] = []
    top = _Reader(raw, "", problems)

    token = top.string("dashboard_token", required=True)
    weather = top.string("weather", required=True)
    climate = top.string("climate")
    climate_humidity = top.string("climate_humidity")
    todoist_token = top.string("todoist_token")
    todoist_filter = top.string("todoist_filter", default="today | overdue")
    exclude = top.strings("calendars_exclude", ())
    media_exclude = top.strings("media_exclude", ())
    port = top.integer("port", 8765)

    lights: list[LightOpt] = []
    raw_lights = raw.get("lights") or []
    if not isinstance(raw_lights, list):
        problems.append("lights: must be a list")
        raw_lights = []
    for i, item in enumerate(raw_lights):
        if not isinstance(item, dict):
            problems.append(f"lights[{i}]: must be an object")
            continue
        r = _Reader(item, f"lights[{i}]", problems)
        entity, name = r.string("entity", required=True), r.string("name", required=True)
        if entity and name:
            lights.append(LightOpt(entity, name))

    actions: list[ActionOpt] = []
    raw_actions = raw.get("actions")
    if raw_actions is None:
        raw_actions = []
    if not isinstance(raw_actions, list):
        problems.append("actions: must be a list")
        raw_actions = []
    for i, item in enumerate(raw_actions):
        if not isinstance(item, dict):
            problems.append(f"actions[{i}]: must be an object")
            continue
        r = _Reader(item, f"actions[{i}]", problems)
        button, name = r.string("button", required=True), r.string("name")
        if button and button != "cook" and not button.startswith(_BUTTON_DOMAINS):
            problems.append(f"actions[{i}].button: must be cook or a light, switch or vacuum entity")
        elif button:
            actions.append(ActionOpt(button, name))

    mealie_url = top.string("mealie_url")
    timer_speaker = top.string("timer_speaker")
    shopping_list = top.string("shopping_list")

    car = power = garage = printer = None
    if (r := _section(raw, "car", problems)) is not None:
        kw = _simple(r, CarOpt, "battery")
        car = CarOpt(**kw) if kw["battery"] else None
    if (r := _section(raw, "power", problems)) is not None:
        entity = r.string("entity", required=True)
        ex, thr = r.strings("exclude", ()), r.number("notify_above_kw", 1.5)
        power = PowerOpt(entity, ex, thr) if entity else None
    if (r := _section(raw, "garage", problems)) is not None:
        door = r.string("door", required=True)
        mins = r.integer("after_minutes", 5)
        garage = GarageOpt(door, mins) if door else None
    if (r := _section(raw, "printer", problems)) is not None:
        state = r.string("state", required=True)
        ps = r.strings("printing_states", PrinterOpt.__dataclass_fields__["printing_states"].default)
        fin, rem = r.string("finishes_at"), r.string("remaining_minutes")
        printer = PrinterOpt(state, ps, fin, rem) if state else None

    vacuum = litter_box = None
    if (r := _section(raw, "vacuum", problems)) is not None:
        entity = r.string("entity", required=True)
        vacuum = VacuumOpt(entity, r.string("battery")) if entity else None
    if (r := _section(raw, "litter_box", problems)) is not None:
        status = r.string("status", required=True)
        drawer, level, weight = (r.string(k) for k in ("waste_drawer", "litter_level", "pet_weight"))
        d = LitterBoxOpt("")
        full, low = r.number("full_above", d.full_above), r.number("litter_below", d.litter_below)
        pet = r.string("pet_name", default=d.pet_name)
        visits = r.string("pet_visits")
        if status:
            litter_box = LitterBoxOpt(status, drawer, level, weight, full, low, pet, visits)

    plants: list[PlantOpt] = []
    raw_plants = raw.get("plants")
    if raw_plants is None:
        raw_plants = []
    if not isinstance(raw_plants, list):
        problems.append("plants: must be a list")
        raw_plants = []
    for i, item in enumerate(raw_plants):
        if not isinstance(item, dict):
            problems.append(f"plants[{i}]: must be an object")
            continue
        r = _Reader(item, f"plants[{i}]", problems)
        name, moisture = r.string("name", required=True), r.string("moisture", required=True)
        below = r.number("below", 20)
        if name and moisture:
            plants.append(PlantOpt(name, moisture, below))

    summary = SummaryOpt()
    if (r := _section(raw, "summary", problems)) is not None:
        d = SummaryOpt()
        summary = SummaryOpt(
            models=r.strings("models", d.models),
            timeout_s=r.integer("timeout_s", d.timeout_s),
            fallback=r.string("fallback", default=d.fallback) or d.fallback,
            at=r.strings("at", d.at),
            instructions=r.string("instructions"),
        )
        if summary.fallback not in ("rules", "none"):
            problems.append("summary.fallback: must be rules or none")

    if problems:
        raise OptionsError(problems)
    return Options(
        dashboard_token=token, weather=weather, climate=climate, lights=tuple(lights),
        car=car, power=power, garage=garage, printer=printer, summary=summary,
        todoist_token=todoist_token, todoist_filter=todoist_filter or "today | overdue",
        calendars_exclude=exclude, media_exclude=media_exclude, port=port, plants=tuple(plants),
        climate_humidity=climate_humidity, vacuum=vacuum, litter_box=litter_box,
        actions=tuple(actions), mealie_url=mealie_url, timer_speaker=timer_speaker,
        shopping_list=shopping_list,
    )


def load_options(path: Path) -> Options:
    try:
        raw = json.loads(Path(path).read_text())
    except (OSError, json.JSONDecodeError) as e:
        raise OptionsError([f"{path}: {e}"]) from e
    if not isinstance(raw, dict):
        raise OptionsError([f"{path}: must contain a JSON object"])
    return parse_options(raw)


def configured_entities(opts: Options) -> list[str]:
    ids: set[str | None] = {opts.weather, opts.climate, opts.climate_humidity}
    ids.update(light.entity for light in opts.lights)
    ids.update(a.button for a in opts.actions if a.button != "cook")
    ids.update((opts.timer_speaker, opts.shopping_list))
    if opts.car:
        ids.update(getattr(opts.car, f.name) for f in fields(opts.car))
    if opts.power:
        ids.add(opts.power.entity)
        ids.update(opts.power.exclude)
    if opts.garage:
        ids.add(opts.garage.door)
    if opts.printer:
        ids.update((opts.printer.state, opts.printer.finishes_at, opts.printer.remaining_minutes))
    if opts.vacuum:
        ids.update((opts.vacuum.entity, opts.vacuum.battery))
    if opts.litter_box:
        lb = opts.litter_box
        ids.update((lb.status, lb.waste_drawer, lb.litter_level, lb.pet_weight, lb.pet_visits))
    ids.update(plant.moisture for plant in opts.plants)
    return sorted(i for i in ids if i)

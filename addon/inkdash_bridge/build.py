"""Assemble the dashboard contract (schema 1) from fetched inputs. Pure: no I/O except load_fixture."""

import json
import logging
from dataclasses import dataclass, field
from datetime import date, datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from .fmt import hhmm
from .model import EntityState, States, num
from .options import Options, load_options
from .sources.activity import activity_piece
from .sources.calendar import day_events, merge_events
from .sources.car import car_card
from .sources.climate import climate_card
from .sources.home import HomeMemo, home_card
from .sources.lights import actions_card
from .sources.weather import weather_piece
from .todoist import TodoTask, _parse, order_today, tasks_piece

log = logging.getLogger(__name__)

FIXTURE_NOW = "2026-11-26T14:47:00"
FIXTURE_TZ = "America/Los_Angeles"


@dataclass
class Inputs:
    states: States
    tz: ZoneInfo
    twice_daily: list[dict]
    hourly: list[dict]
    calendar: dict[str, dict]
    tasks: list[TodoTask]
    summary: str = ""
    notifications: list[dict] = field(default_factory=list)
    device_names: dict[str, str] = field(default_factory=dict)   # entity id -> its device's name
    platforms: dict[str, str] = field(default_factory=dict)      # entity id -> its integration
    timer_lists: dict[str, dict[str, dict]] = field(default_factory=dict)   # entity id -> timer id -> timer
    media_players: list[str] = field(default_factory=list)
    cooking: dict | None = None       # the open picker or recipe, as the contract shows it
    calendar_stale: bool = False      # a calendar is unavailable: its events are the last it gave


@dataclass
class Memo:
    weather: dict[date, int] = field(default_factory=dict)
    home: HomeMemo = field(default_factory=HomeMemo)
    activity_next: datetime | None = None
    activity_failing: bool = False


def build_contract(inputs: Inputs, opts: Options, now: datetime, memo: Memo) -> dict:
    tz, states = inputs.tz, inputs.states
    local = now.astimezone(tz)

    cards: list[dict] = []
    if opts.climate:
        humidity = num(states, opts.climate_humidity)
        cards.append(climate_card(states.get(opts.climate), opts.climate, humidity=humidity))
    if (actions := actions_card(states, opts)) is not None:
        cards.append(actions)
    if opts.car:
        # The car is the device its battery sensor belongs to.
        cards.append(car_card(states, opts.car, tz, inputs.device_names.get(opts.car.battery)))
    cards.append(home_card(states, opts, now, tz, memo.home, inputs.notifications, inputs.device_names))

    try:
        activity, memo.activity_next = activity_piece(
            states, inputs.timer_lists, inputs.media_players, now, tz, inputs.device_names,
            inputs.platforms)
        memo.activity_failing = False
    except Exception:
        # Timers and players must never take the dashboard down.
        if not memo.activity_failing:
            log.exception("building the activity panel failed; showing the dashboard without it")
        memo.activity_failing = True
        activity, memo.activity_next = None, None

    contract = {
        "schema": 1,
        "snapshot": {"date": local.date().isoformat(), "time": hhmm(local)},
        # Home Assistant's zone: displays show the house's time whatever their own zone.
        "timeZone": getattr(tz, "key", None) or str(tz),
        "summary": inputs.summary,
        "weather": weather_piece(states.get(opts.weather), inputs.twice_daily, inputs.hourly,
                                 tz, now, memo.weather),
        "calendar": {
            "today": merge_events(inputs.calendar, tz, local.date()),
            "days": [
                {"date": d.isoformat(), "events": day_events(inputs.calendar, tz, d)}
                for d in (local.date() + timedelta(days=i) for i in range(3))
            ],
        },
        "tasks": tasks_piece(inputs.tasks, local.date()),
        "cards": cards,
    }
    if inputs.calendar_stale:
        contract["calendar"]["stale"] = True
    if activity:
        contract["activity"] = activity
    if inputs.cooking:
        contract["cooking"] = inputs.cooking
    return contract


def visible(contract: dict) -> dict:
    """The contract without the snapshot, which changes every minute without being news."""
    return {k: v for k, v in contract.items() if k != "snapshot"}


def load_fixture(path: Path) -> tuple[Inputs, Options, datetime]:
    path = Path(path)

    def read(name: str):
        return json.loads((path / name).read_text())

    tz = ZoneInfo(FIXTURE_TZ)
    states = {s["entity_id"]: EntityState.from_ha(s) for s in read("states.json")}
    now = datetime.fromisoformat(FIXTURE_NOW).replace(tzinfo=tz)
    tasks = order_today([_parse(r) for r in read("todoist.json")["results"]], now.date())
    inputs = Inputs(states, tz, read("twice_daily.json"), read("hourly.json"),
                    read("calendar.json"), tasks)
    return inputs, load_options(path / "options.json"), now

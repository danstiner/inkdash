"""Building blocks for the daily summary: facts, change digest, rules, instructions."""
import hashlib
import json
from datetime import datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import clock, clock_ampm, hhmm
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.textfit import TextFit

INSTRUCTIONS = (
    "Write the one- or two-sentence summary shown under the clock on a home dashboard. "
    "Mention only what is unusual or worth planning around today, from the facts below. "
    "Calm, plain tone. At most 100 characters. "
    "Use 12-hour times in words where natural (\"at four\"). "
    "No emoji, no greeting, no quotation marks, no list. Reply with the summary only."
)

_WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
_MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August",
           "September", "October", "November", "December"]
_WET = {"rainy": "Rain", "pouring": "Rain", "lightning-rainy": "Storms",
        "snowy": "Snow", "snowy-rainy": "Sleet", "hail": "Hail"}


def _hour12(hour: int, minute: int = 0) -> str:
    h = hour % 12 or 12
    return f"{h}:{minute:02d}" if minute else str(h)


def facts(contract: dict, hourly: list[dict], tz: ZoneInfo, now: datetime) -> dict:
    local = now.astimezone(tz)
    entries = contract["calendar"]["today"]
    now_hm = hhmm(local)
    events, upcoming = [], None
    for e in entries:
        if e.get("allDay"):
            continue
        start = datetime.strptime(e["start"], "%H:%M")
        if e["end"] > now_hm:
            events.append({"time": clock_ampm(start), "title": e["title"]})
        if upcoming is None and e["start"] > now_hm:
            upcoming = {"hour": _hour12(start.hour, start.minute), "title": e["title"]}
    status = next((c for c in contract["cards"] if c["type"] == "status"), None)
    return {
        "date": f"{_WEEKDAYS[local.weekday()]} {local.day} {_MONTHS[local.month - 1]}",
        "allDay": [e["title"] for e in entries if e.get("allDay")],
        "events": events,
        "forecast": rest_of_day(hourly, tz, now),
        "openTodos": sum(1 for t in contract["tasks"] if not t["done"]),
        "house": [r["text"] for r in (status["rows"] if status else []) if r.get("strong")],
        "_next": upcoming,
    }


def public_facts(f: dict) -> dict:
    return {k: v for k, v in f.items() if not k.startswith("_")}


def _condition_runs(forecast: list[dict]) -> list[list[str]]:
    runs: list[list[str]] = []
    for h in forecast:
        if not runs or runs[-1][0] != h["condition"]:
            runs.append([h["condition"], h["hour"]])
    return runs


def digest(f: dict) -> str:
    material = {
        "allDay": f["allDay"],
        "events": f["events"],
        "conditions": _condition_runs(f["forecast"]),
        "house": f["house"],
    }
    return hashlib.sha1(json.dumps(material, sort_keys=True).encode()).hexdigest()


def _weather_part(forecast: list[dict]) -> str | None:
    if not forecast:
        return None
    wet = [h["condition"] in _WET for h in forecast]
    if wet[0]:
        word = _WET[forecast[0]["condition"]]
        if all(wet):
            return f"{word} all day"
        i = wet.index(False)
        return f"{word} until {_hour_label(forecast[i]['hour'])}"
    if any(wet):
        i = wet.index(True)
        return f"{_WET[forecast[i]['condition']]} from {_hour_label(forecast[i]['hour'])}"
    return None


def _hour_label(hhmm_text: str) -> str:
    h, m = hhmm_text.split(":")
    return _hour12(int(h), int(m))


def rules_summary(f: dict, fit: TextFit) -> str:
    first = f["allDay"][0] if f["allDay"] else None
    weather = _weather_part(f["forecast"])
    nxt = f.get("_next")
    event = f"{nxt['title']} at {nxt['hour']}" if nxt else None

    rest = [weather, event]
    while True:
        parts = [p for p in rest if p]
        if first and parts:
            text = f"{first}. {'; '.join(parts)}."
        elif first:
            text = f"{first}."
        elif parts:
            text = f"{'; '.join(parts)}."
        else:
            return f"A quiet {f['date'].split()[0]}."
        text = text[0].upper() + text[1:]
        if fit.check(text) is None or not parts:
            return text
        rest[1 if rest[1] else 0] = None

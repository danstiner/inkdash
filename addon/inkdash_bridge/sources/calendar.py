from collections.abc import Iterable
from datetime import date, datetime, time, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import hhmm
from inkdash_bridge.model import States


def today_window(tz: ZoneInfo, now: datetime) -> tuple[str, str]:
    """Local midnight of today through next midnight, as ISO strings with offset."""
    day = now.astimezone(tz).date()
    start = datetime.combine(day, time(0), tzinfo=tz)
    end = datetime.combine(day + timedelta(days=1), time(0), tzinfo=tz)
    return start.isoformat(), end.isoformat()


def calendar_ids(states: States, exclude: Iterable[str]) -> list[str]:
    skip = set(exclude)
    return sorted(
        eid for eid in states if eid.startswith("calendar.") and eid not in skip
    )


def _title(event: dict) -> str:
    return str(event.get("summary") or "").strip() or "Busy"


def _is_date_only(value: str) -> bool:
    return "T" not in value and " " not in value


def merge_events(response: dict[str, dict], tz: ZoneInfo, day: date) -> list[dict]:
    """Events overlapping the local `day` from all calendars, deduped and ordered."""
    day_start = datetime.combine(day, time(0), tzinfo=tz)
    day_end = datetime.combine(day + timedelta(days=1), time(0), tzinfo=tz)
    all_day: dict[str, dict] = {}
    timed: dict[tuple[str, str, str], dict] = {}

    for calendar in response.values():
        for event in calendar.get("events", []):
            title = _title(event)
            raw_start = event["start"]
            raw_end = event.get("end") or raw_start

            if _is_date_only(raw_start):
                first = date.fromisoformat(raw_start)
                last = (
                    date.fromisoformat(event["end"])  # exclusive
                    if event.get("end")
                    else first + timedelta(days=1)
                )
                if first <= day < last:
                    all_day.setdefault(title, {"title": title, "allDay": True})
                continue

            start = datetime.fromisoformat(raw_start).astimezone(tz)
            end = datetime.fromisoformat(raw_end).astimezone(tz)
            overlaps = start < day_end and (end > day_start or start >= day_start)
            if not overlaps:
                continue
            start_str = "00:00" if start < day_start else hhmm(start)
            end_str = "23:59" if end >= day_end else hhmm(end)
            key = (title, start_str, end_str)
            timed.setdefault(
                key, {"start": start_str, "end": end_str, "title": title}
            )

    ordered_all_day = sorted(all_day.values(), key=lambda e: e["title"])
    ordered_timed = sorted(timed.values(), key=lambda e: (e["start"], e["title"]))
    return ordered_all_day + ordered_timed


def _plain(text: object, limit: int = 300) -> str:
    words = " ".join(str(text or "").split())
    return words if len(words) <= limit else words[: limit - 1].rstrip() + "…"


def event_details(response: dict[str, dict], calendar_names: dict[str, str] | None = None) -> dict[str, dict]:
    """Each event title's calendars ("Family, Personal"), and its description and location
    (the first given) as plain one-line text."""
    out: dict[str, dict] = {}
    for cid, calendar in response.items():
        name = (calendar_names or {}).get(cid) or cid.split(".", 1)[-1]
        for event in calendar.get("events", []):
            d = out.setdefault(_title(event), {"calendar": []})
            if name not in d["calendar"]:
                d["calendar"].append(name)
            for key in ("description", "location"):
                if key not in d and (text := _plain(event.get(key))):
                    d[key] = text
    for d in out.values():
        d["calendar"] = ", ".join(d["calendar"])
    return out

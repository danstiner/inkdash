import unicodedata
from collections.abc import Iterable
from datetime import date, datetime, time, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import hhmm
from inkdash_bridge.model import States


def days_window(tz: ZoneInfo, now: datetime, days: int = 3) -> tuple[str, str]:
    """Local midnight of today through midnight `days` later, as ISO strings with offset."""
    day = now.astimezone(tz).date()
    start = datetime.combine(day, time(0), tzinfo=tz)
    end = datetime.combine(day + timedelta(days=days), time(0), tzinfo=tz)
    return start.isoformat(), end.isoformat()


def calendar_ids(states: States, exclude: Iterable[str]) -> list[str]:
    skip = set(exclude)
    return sorted(
        eid for eid in states if eid.startswith("calendar.") and eid not in skip
    )


# Trimmed from both ends of a title: whitespace, invisible format characters (zero-width space and joiner, BOM,
# direction marks) and emoji (symbols, skin-tone modifiers, variation
# selectors). The tablet has no emoji font: a leading emoji draws as nothing
# but keeps its width, so the title looks pushed away from its bar. A title
# of nothing else stays as it is.
_EDGE = {"Zs", "Zl", "Zp", "Cc", "Cf", "Cn", "Co", "So", "Sk", "Mn", "Me"}


def _title(event: dict) -> str:
    raw = str(event.get("summary") or "")
    end = len(raw)
    start = 0
    while start < end and unicodedata.category(raw[start]) in _EDGE:
        start += 1
    while end > start and unicodedata.category(raw[end - 1]) in _EDGE:
        end -= 1
    return raw[start:end] or raw.strip() or "Busy"


def _is_date_only(value: str) -> bool:
    return "T" not in value and " " not in value


def _bounds(day: date, tz: ZoneInfo) -> tuple[datetime, datetime]:
    return (datetime.combine(day, time(0), tzinfo=tz),
            datetime.combine(day + timedelta(days=1), time(0), tzinfo=tz))


def _all_day_overlaps(event: dict, day: date) -> bool:
    first = date.fromisoformat(event["start"])
    last = (
        date.fromisoformat(event["end"])  # exclusive
        if event.get("end")
        else first + timedelta(days=1)
    )
    return first <= day < last


def _timed_span(event: dict, tz: ZoneInfo) -> tuple[datetime, datetime]:
    start = datetime.fromisoformat(event["start"]).astimezone(tz)
    end = datetime.fromisoformat(event.get("end") or event["start"]).astimezone(tz)
    return start, end


def _overlaps(event: dict, tz: ZoneInfo, day: date) -> bool:
    if _is_date_only(event["start"]):
        return _all_day_overlaps(event, day)
    day_start, day_end = _bounds(day, tz)
    start, end = _timed_span(event, tz)
    return start < day_end and (end > day_start or start >= day_start)


def events_on(response: dict[str, dict], tz: ZoneInfo, day: date) -> dict[str, dict]:
    """The response with only the events overlapping the local `day`."""
    return {
        cid: {**calendar, "events": [e for e in calendar.get("events", []) if _overlaps(e, tz, day)]}
        for cid, calendar in response.items()
    }


def _merge(response: dict[str, dict], tz: ZoneInfo, day: date, clips: bool) -> list[dict]:
    day_start, day_end = _bounds(day, tz)
    all_day: dict[str, dict] = {}
    timed: dict[tuple, dict] = {}

    def real(moment: datetime) -> str:
        return hhmm(moment) if moment.date() == day else f"{moment.date().isoformat()} {hhmm(moment)}"

    for calendar in response.values():
        for event in calendar.get("events", []):
            if not _overlaps(event, tz, day):
                continue
            title = _title(event)
            if _is_date_only(event["start"]):
                all_day.setdefault(title, {"title": title, "allDay": True})
                continue

            start, end = _timed_span(event, tz)
            item = {
                "start": "00:00" if start < day_start else hhmm(start),
                "end": "23:59" if end >= day_end else hhmm(end),
                "title": title,
            }
            if clips and start < day_start:
                item["from"] = real(start)
            if clips and end > day_end:
                item["until"] = real(end)
            key = (title, item["start"], item["end"], item.get("from"), item.get("until"))
            timed.setdefault(key, item)

    ordered_all_day = sorted(all_day.values(), key=lambda e: e["title"])
    ordered_timed = sorted(timed.values(), key=lambda e: (e["start"], e["title"]))
    return ordered_all_day + ordered_timed


def merge_events(response: dict[str, dict], tz: ZoneInfo, day: date) -> list[dict]:
    """Events overlapping the local `day` from all calendars, deduped and ordered."""
    return _merge(response, tz, day, clips=False)


def day_events(response: dict[str, dict], tz: ZoneInfo, day: date) -> list[dict]:
    """merge_events, plus "from"/"until" (the real start/end, dated when not `day`)
    on an event cut off at the day's start or end."""
    return _merge(response, tz, day, clips=True)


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

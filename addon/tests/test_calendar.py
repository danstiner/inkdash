from datetime import date, datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.sources.calendar import (
    calendar_ids,
    merge_events,
    day_events,
    days_window,
    events_on,
)

TZ = ZoneInfo("America/Los_Angeles")
DAY = date(2026, 11, 26)

RESPONSE = {
    "calendar.family": {
        "events": [
            {"start": "2026-11-26", "end": "2026-11-27", "summary": "Thanksgiving"},
            {
                "start": "2026-11-26T10:00:00-08:00",
                "end": "2026-11-26T14:00:00-08:00",
                "summary": "Turkey in the oven",
                "description": "Baste at noon",
                "location": "Kitchen",
            },
            {
                "start": "2026-11-26T16:00:00-08:00",
                "end": "2026-11-26T19:00:00-08:00",
                "summary": "Thanksgiving dinner",
            },
        ]
    },
    "calendar.personal": {
        "events": [
            {
                "start": "2026-11-26T13:30:00-08:00",
                "end": "2026-11-26T14:30:00-08:00",
                "summary": "Pick up Grandma",
            },
            {
                "start": "2026-11-26T16:00:00-08:00",
                "end": "2026-11-26T19:00:00-08:00",
                "summary": "Thanksgiving dinner",
            },
        ]
    },
}


def st(entity_id: str) -> EntityState:
    return EntityState.from_ha({
        "entity_id": entity_id,
        "state": "on",
        "attributes": {},
        "last_changed": "2026-11-26T00:00:00-08:00",
        "last_updated": "2026-11-26T00:00:00-08:00",
    })


def test_merge_dedupes_and_orders():
    assert merge_events(RESPONSE, TZ, DAY) == [
        {"title": "Thanksgiving", "allDay": True},
        {"start": "10:00", "end": "14:00", "title": "Turkey in the oven"},
        {"start": "13:30", "end": "14:30", "title": "Pick up Grandma"},
        {"start": "16:00", "end": "19:00", "title": "Thanksgiving dinner"},
    ]


def test_calendar_ids_excludes():
    states = {
        "calendar.family": st("calendar.family"),
        "calendar.personal": st("calendar.personal"),
        "calendar.work": st("calendar.work"),
        "sensor.temp": st("sensor.temp"),
    }
    assert calendar_ids(states, exclude=["calendar.work"]) == [
        "calendar.family",
        "calendar.personal",
    ]


def test_multi_day_all_day_included():
    response = {
        "calendar.family": {
            "events": [
                {"start": "2026-11-25", "end": "2026-11-28", "summary": "Trip"},
            ]
        }
    }
    assert merge_events(response, TZ, date(2026, 11, 24)) == []
    assert merge_events(response, TZ, date(2026, 11, 26)) == [
        {"title": "Trip", "allDay": True}
    ]
    assert merge_events(response, TZ, date(2026, 11, 27)) == [
        {"title": "Trip", "allDay": True}
    ]
    assert merge_events(response, TZ, date(2026, 11, 28)) == []


def test_event_crossing_midnight_clipped():
    response = {
        "calendar.family": {
            "events": [
                {
                    "start": "2026-11-25T22:00:00-08:00",
                    "end": "2026-11-26T01:00:00-08:00",
                    "summary": "Late show",
                },
                {
                    "start": "2026-11-26T23:00:00-08:00",
                    "end": "2026-11-27T02:00:00-08:00",
                    "summary": "Late night",
                },
            ]
        }
    }
    assert merge_events(response, TZ, DAY) == [
        {"start": "00:00", "end": "01:00", "title": "Late show"},
        {"start": "23:00", "end": "23:59", "title": "Late night"},
    ]


def test_window_follows_local_date():
    start, end = days_window(TZ, datetime.fromisoformat("2026-11-26T00:30:00-08:00"))
    assert start == "2026-11-26T00:00:00-08:00"
    assert end == "2026-11-29T00:00:00-08:00"


def test_days_window_three_local_days():
    start, end = days_window(TZ, datetime.fromisoformat("2026-11-26T14:47:00-08:00"))
    assert (start, end) == ("2026-11-26T00:00:00-08:00", "2026-11-29T00:00:00-08:00")
    # DST ends Sun 2026-11-01: three local days are 72 h + 1 h.
    start, end = days_window(TZ, datetime.fromisoformat("2026-10-31T09:00:00-07:00"))
    assert (start, end) == ("2026-10-31T00:00:00-07:00", "2026-11-03T00:00:00-08:00")
    # DST starts Sun 2026-03-08.
    start, end = days_window(TZ, datetime.fromisoformat("2026-03-07T09:00:00-08:00"))
    assert (start, end) == ("2026-03-07T00:00:00-08:00", "2026-03-10T00:00:00-07:00")


def test_missing_title_is_busy():
    response = {
        "calendar.family": {
            "events": [
                {"start": "2026-11-26", "end": "2026-11-27"},
                {
                    "start": "2026-11-26T09:00:00-08:00",
                    "end": "2026-11-26T10:00:00-08:00",
                    "summary": "   ",
                },
            ]
        }
    }
    assert merge_events(response, TZ, DAY) == [
        {"title": "Busy", "allDay": True},
        {"start": "09:00", "end": "10:00", "title": "Busy"},
    ]


def test_title_trims_emoji_and_invisible_characters():
    # Seen on the tablet: the leading emoji drew as nothing but kept its width.
    def title(summary):
        response = {"calendar.family": {"events": [
            {"start": "2026-11-26T18:00:00-08:00", "end": "2026-11-26T22:00:00-08:00", "summary": summary}]}}
        return merge_events(response, TZ, DAY)[0]["title"]

    assert title("\U0001F423 Eastravaganza") == "Eastravaganza"
    assert title("\u00a0\u200bEastravaganza\ufeff ") == "Eastravaganza"
    assert title("\U0001F468\u200d\U0001F469\u200d\U0001F467 Family dinner \U0001F44D\U0001F3FD") == "Family dinner"
    assert title("\u2764\ufe0f Date night") == "Date night"
    # Inside a title, and digits or punctuation at its ends, stay.
    assert title("Bake \U0001F35E bread") == "Bake \U0001F35E bread"
    assert title("#1 pick-up (school)") == "#1 pick-up (school)"
    assert title("\U0001F382") == "\U0001F382"


def test_all_day_without_end_is_one_day():
    response = {
        "calendar.family": {"events": [{"start": "2026-11-26", "summary": "Birthday"}]}
    }
    assert merge_events(response, TZ, DAY) == [{"title": "Birthday", "allDay": True}]
    assert merge_events(response, TZ, date(2026, 11, 27)) == []


def _one(start, end, title="Event"):
    return {"calendar.family": {"events": [{"start": start, "end": end, "summary": title}]}}


def test_day_events_adds_from_until_for_overnight():
    r = _one("2026-11-30T22:00:00-08:00", "2026-12-01T01:00:00-08:00")
    assert day_events(r, TZ, date(2026, 11, 30)) == [
        {"start": "22:00", "end": "23:59", "title": "Event", "until": "2026-12-01 01:00"}]
    assert day_events(r, TZ, date(2026, 12, 1)) == [
        {"start": "00:00", "end": "01:00", "title": "Event", "from": "2026-11-30 22:00"}]


def test_event_ending_at_midnight_not_clipped():
    r = _one("2026-11-30T22:00:00-08:00", "2026-12-01T00:00:00-08:00")
    assert day_events(r, TZ, date(2026, 11, 30)) == [
        {"start": "22:00", "end": "23:59", "title": "Event"}]
    assert day_events(r, TZ, date(2026, 12, 1)) == []


def test_multi_day_all_day_in_each_day():
    r = _one("2026-11-30", "2026-12-03")
    for d in (date(2026, 11, 30), date(2026, 12, 1), date(2026, 12, 2)):
        assert day_events(r, TZ, d) == [{"title": "Event", "allDay": True}]
    assert day_events(r, TZ, date(2026, 12, 3)) == []


def test_event_from_yesterday_clipped_from():
    r = _one("2026-11-29T23:00:00-08:00", "2026-11-30T08:00:00-08:00")
    assert day_events(r, TZ, date(2026, 11, 30)) == [
        {"start": "00:00", "end": "08:00", "title": "Event", "from": "2026-11-29 23:00"}]


def test_clipped_both_ends_and_unclipped_equal_merge():
    r = _one("2026-11-29T20:00:00-08:00", "2026-12-01T10:00:00-08:00")
    assert day_events(r, TZ, date(2026, 11, 30)) == [
        {"start": "00:00", "end": "23:59", "title": "Event",
         "from": "2026-11-29 20:00", "until": "2026-12-01 10:00"}]
    assert day_events(RESPONSE, TZ, DAY) == merge_events(RESPONSE, TZ, DAY)


def test_events_on_keeps_only_overlapping_events():
    r = {"calendar.family": {"events": [
        {"start": "2026-11-26T10:00:00-08:00", "end": "2026-11-26T11:00:00-08:00", "summary": "A"},
        {"start": "2026-11-27T10:00:00-08:00", "end": "2026-11-27T11:00:00-08:00", "summary": "B"},
        {"start": "2026-11-26", "end": "2026-11-27", "summary": "C"},
        {"start": "2026-11-27", "end": "2026-11-28", "summary": "D"}]}, "calendar.x": {"events": []}}
    out = events_on(r, TZ, DAY)
    assert [e["summary"] for e in out["calendar.family"]["events"]] == ["A", "C"]
    assert out["calendar.x"]["events"] == []

from datetime import date, datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.sources.calendar import (
    calendar_ids,
    merge_events,
    today_window,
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
    start, end = today_window(TZ, datetime.fromisoformat("2026-11-26T00:30:00-08:00"))
    assert start == "2026-11-26T00:00:00-08:00"
    assert end == "2026-11-27T00:00:00-08:00"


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


def test_all_day_without_end_is_one_day():
    response = {
        "calendar.family": {"events": [{"start": "2026-11-26", "summary": "Birthday"}]}
    }
    assert merge_events(response, TZ, DAY) == [{"title": "Birthday", "allDay": True}]
    assert merge_events(response, TZ, date(2026, 11, 27)) == []

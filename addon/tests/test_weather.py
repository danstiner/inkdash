from datetime import date, datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.sources.weather import (
    pair_twice_daily,
    rest_of_day,
    weather_piece,
)

TZ = ZoneInfo("America/Los_Angeles")


def st(state, **attrs):
    return EntityState.from_ha({
        "entity_id": "weather.home", "state": state, "attributes": attrs,
        "last_changed": "2026-11-26T10:00:00+00:00",
        "last_updated": "2026-11-26T10:00:00+00:00",
    })


def day(dt, condition, temp, precip=None):
    return {"datetime": dt, "is_daytime": True, "condition": condition,
            "temperature": temp, "precipitation_probability": precip}


def night(dt, condition, temp, precip=None):
    return {"datetime": dt, "is_daytime": False, "condition": condition,
            "temperature": temp, "precipitation_probability": precip}


TWICE_DAILY = [
    day("2026-11-26T06:00:00-08:00", "rainy", 54, 80),
    night("2026-11-26T18:00:00-08:00", "cloudy", 42),
    night("2026-11-27T00:00:00-08:00", "rainy", 41),
    day("2026-11-27T06:00:00-08:00", "rainy", 50),
    night("2026-11-27T18:00:00-08:00", "cloudy", 40),
    night("2026-11-28T00:00:00-08:00", "cloudy", 39),
    day("2026-11-28T06:00:00-08:00", "cloudy", 47),
    night("2026-11-28T18:00:00-08:00", "cloudy", 38),
    night("2026-11-29T00:00:00-08:00", "cloudy", 36),
    day("2026-11-29T06:00:00-08:00", "partlycloudy", 49),
    night("2026-11-30T00:00:00-08:00", "clear-night", 38),
]

HOURLY = [
    {"datetime": "2026-11-26T13:00:00-08:00", "condition": "rainy", "temperature": 53, "precipitation_probability": 70},
    {"datetime": "2026-11-26T14:00:00-08:00", "condition": "rainy", "temperature": 52, "precipitation_probability": 80},
    {"datetime": "2026-11-26T15:00:00-08:00", "condition": "rainy", "temperature": 56, "precipitation_probability": 60},
    {"datetime": "2026-11-26T23:00:00-08:00", "condition": "cloudy", "temperature": 44, "precipitation_probability": 10},
    {"datetime": "2026-11-27T00:00:00-08:00", "condition": "cloudy", "temperature": 43, "precipitation_probability": 5},
]

NOW = datetime(2026, 11, 26, 14, 47, tzinfo=TZ)
DAILY = [
    {"day": "Fri", "condition": "rainy", "high": 50, "low": 39},
    {"day": "Sat", "condition": "cloudy", "high": 47, "low": 36},
    {"day": "Sun", "condition": "partlycloudy", "high": 49, "low": 38},
]


def test_pairs_by_local_date():
    pairs = pair_twice_daily(TWICE_DAILY, TZ)
    assert pairs[date(2026, 11, 26)] == {"high": 54, "low": 41, "condition": "rainy"}
    assert pairs[date(2026, 11, 27)] == {"high": 50, "low": 39, "condition": "rainy"}


def test_overnight_period_belongs_to_previous_day():
    pairs = pair_twice_daily(TWICE_DAILY, TZ)
    assert pairs[date(2026, 11, 26)]["low"] == 41
    assert date(2026, 11, 27) in pairs
    assert pairs[date(2026, 11, 27)]["low"] == 39


def test_weather_piece_afternoon():
    memo = {}
    piece = weather_piece(st("rainy", temperature=52.4), TWICE_DAILY, HOURLY, TZ, NOW, memo)
    assert piece == {
        "condition": "rainy", "temperature": 52, "high": 54, "low": 41, "daily": DAILY,
    }
    assert memo == {date(2026, 11, 26): 54}


def test_evening_uses_memo():
    memo = {date(2026, 11, 26): 54}
    evening = datetime(2026, 11, 26, 19, 30, tzinfo=TZ)
    later = [p for p in TWICE_DAILY if "2026-11-26T06" not in p["datetime"]]
    piece = weather_piece(st("cloudy", temperature=44), later, HOURLY, TZ, evening, memo)
    assert piece["high"] == 54
    assert piece["low"] == 41


def test_evening_without_memo():
    evening = datetime(2026, 11, 26, 13, 30, tzinfo=TZ)
    later = [p for p in TWICE_DAILY if "2026-11-26T06" not in p["datetime"]]
    piece = weather_piece(st("rainy", temperature=50), later, HOURLY, TZ, evening, {})
    # max of current 50 and rest-of-day hourly temps (53, 52, 56, 44, 43 from 13:00)
    assert piece["high"] == 56


def test_unavailable_returns_none():
    memo = {}
    assert weather_piece(st("unavailable", temperature=52), TWICE_DAILY, HOURLY, TZ, NOW, memo) is None
    assert weather_piece(st("unknown"), TWICE_DAILY, HOURLY, TZ, NOW, memo) is None
    assert weather_piece(None, TWICE_DAILY, HOURLY, TZ, NOW, memo) is None


def test_rest_of_day_starts_at_current_hour():
    rest = rest_of_day(HOURLY, TZ, NOW)
    assert rest == [
        {"hour": "14:00", "condition": "rainy", "temperature": 52, "precip": 80},
        {"hour": "15:00", "condition": "rainy", "temperature": 56, "precip": 60},
        {"hour": "23:00", "condition": "cloudy", "temperature": 44, "precip": 10},
    ]


def test_night_only_day_takes_condition_from_night():
    forecast = [night("2026-11-26T18:00:00-08:00", "cloudy", 42)]
    assert pair_twice_daily(forecast, TZ) == {
        date(2026, 11, 26): {"high": None, "low": 42, "condition": "cloudy"},
    }


def test_empty_forecast():
    assert pair_twice_daily([], TZ) == {}
    piece = weather_piece(st("rainy", temperature=52.4), [], [], TZ, NOW, {})
    assert piece == {
        "condition": "rainy", "temperature": 52, "high": 52, "low": None,
        "daily": [
            {"day": "Fri", "condition": None, "high": None, "low": None},
            {"day": "Sat", "condition": None, "high": None, "low": None},
            {"day": "Sun", "condition": None, "high": None, "low": None},
        ],
    }


def test_period_with_none_temperature():
    forecast = [
        day("2026-11-26T06:00:00-08:00", "rainy", None),
        night("2026-11-27T00:00:00-08:00", "cloudy", None),
    ]
    assert pair_twice_daily(forecast, TZ) == {
        date(2026, 11, 26): {"high": None, "low": None, "condition": "rainy"},
    }


def test_fewer_than_three_future_dates_fills_none():
    # Forecast ends after Friday's night; Saturday and Sunday have no periods.
    partial = TWICE_DAILY[:6]
    piece = weather_piece(st("rainy", temperature=52.4), partial, HOURLY, TZ, NOW, {})
    assert piece["daily"] == [
        {"day": "Fri", "condition": "rainy", "high": 50, "low": 39},
        {"day": "Sat", "condition": None, "high": None, "low": None},
        {"day": "Sun", "condition": None, "high": None, "low": None},
    ]

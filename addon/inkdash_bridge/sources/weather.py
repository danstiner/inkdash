from datetime import date, datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.fmt import whole
from inkdash_bridge.model import EntityState

_DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
_NO_VALUE = {"unavailable", "unknown", ""}


def _float(value) -> float | None:
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def _local_date(dt: datetime, tz: ZoneInfo) -> date:
    return dt.astimezone(tz).date()


def pair_twice_daily(forecast: list[dict], tz: ZoneInfo) -> dict[date, dict]:
    """Pair day and night periods by local date.

    A night period starting before 06:00 belongs to the previous date.
    Low is the coldest night temperature; condition is the daytime one, or
    the night's when there is no daytime period.
    """
    days: dict[date, dict] = {}
    nights: dict[date, list[dict]] = {}
    for period in forecast:
        local = datetime.fromisoformat(period["datetime"]).astimezone(tz)
        if period.get("is_daytime"):
            days[local.date()] = period
        else:
            owner = local.date() - timedelta(days=1) if local.hour < 6 else local.date()
            nights.setdefault(owner, []).append(period)

    result: dict[date, dict] = {}
    for d in sorted(set(days) | set(nights)):
        day = days.get(d)
        night = [p for p in nights.get(d, []) if _float(p.get("temperature")) is not None]
        coldest = min(night, key=lambda p: _float(p["temperature"])) if night else None
        if day is not None:
            condition = day.get("condition")
            high = whole(_float(day.get("temperature")))
        else:
            condition = coldest.get("condition") if coldest else None
            high = None
        low = whole(_float(coldest["temperature"])) if coldest else None
        result[d] = {"high": high, "low": low, "condition": condition}
    return result


def rest_of_day(hourly: list[dict], tz: ZoneInfo, now: datetime) -> list[dict]:
    """Hourly entries from the current local hour through 23:00 today."""
    current = now.astimezone(tz)
    out = []
    for period in hourly:
        local = datetime.fromisoformat(period["datetime"]).astimezone(tz)
        if local.date() != current.date() or not (current.hour <= local.hour <= 23):
            continue
        out.append({
            "hour": f"{local.hour:02d}:00",
            "condition": period.get("condition"),
            "temperature": whole(_float(period.get("temperature"))),
            "precip": period.get("precipitation_probability"),
        })
    return out


def weather_piece(state: EntityState | None, twice_daily: list[dict], hourly: list[dict],
                  tz: ZoneInfo, now: datetime, memo: dict[date, int]) -> dict | None:
    if state is None or state.state.strip().lower() in _NO_VALUE:
        return None

    today = now.astimezone(tz).date()
    pairs = pair_twice_daily(twice_daily, tz)
    today_pair = pairs.get(today, {})

    # Today's high: daytime period, else memo, else the max of now and the rest of the day.
    has_daytime = any(
        p.get("is_daytime") and _local_date(datetime.fromisoformat(p["datetime"]), tz) == today
        for p in twice_daily
    )
    if has_daytime and today_pair.get("high") is not None:
        memo[today] = today_pair["high"]
        high = today_pair["high"]
    elif today in memo:
        high = memo[today]
    else:
        candidates = [_float(state.attributes.get("temperature"))]
        candidates += [_float(p["temperature"]) for p in rest_of_day(hourly, tz, now)
                       if p.get("temperature") is not None]
        values = [v for v in candidates if v is not None]
        high = whole(max(values)) if values else None

    daily = []
    for offset in range(1, 4):
        d = today + timedelta(days=offset)
        entry = pairs.get(d, {})
        daily.append({
            "day": _DAYS[d.weekday()],
            "condition": entry.get("condition"),
            "high": entry.get("high"),
            "low": entry.get("low"),
        })

    return {
        "condition": state.state,
        "temperature": whole(_float(state.attributes.get("temperature"))),
        "high": high,
        "low": today_pair.get("low"),
        "daily": daily,
    }

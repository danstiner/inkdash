import hashlib
import math
from collections.abc import Mapping, Sequence
from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.model import States

PAUSED_FOR = timedelta(minutes=15)
FINISHED_FOR = timedelta(hours=24)
_PREVIOUS_TRACK = 16
_NEXT_TRACK = 32
_VOLUME = 4 | 1024      # VOLUME_SET or VOLUME_STEP
_REV_LENGTH = 10


def _seconds(value) -> float | None:
    """A length as seconds, from a number or an "H:MM:SS" string."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return float(value)
    if isinstance(value, str):
        try:
            parts = [float(p) for p in value.split(":")]
        except ValueError:
            return None
        if not 1 <= len(parts) <= 3:
            return None
        total = 0.0
        for part in parts:
            total = total * 60 + part
        return total
    return None


def _moment(value) -> datetime | None:
    if not isinstance(value, str):
        return None
    try:
        parsed = datetime.fromisoformat(value)
    except ValueError:
        return None
    return parsed if parsed.tzinfo is not None else None


def _text(value) -> str | None:
    return value if isinstance(value, str) and value else None


def _timer_name(timer: Mapping) -> str:
    name = _text(timer.get("name"))
    if name is not None:
        return name
    length = _seconds(timer.get("created_duration"))
    return "Timer" if length is None else _length_words(length)


def _length_words(seconds: float) -> str:
    if math.ceil(seconds) < 60:      # rounded up, as the app's countdown is
        return f"{math.ceil(seconds)} sec"
    minutes = math.ceil(seconds / 60)
    if minutes <= 90:
        return f"{minutes} min"
    hours, rest = divmod(minutes, 60)
    return f"{hours} hr" if rest == 0 else f"{hours} hr {rest} min"


def _timers(timer_lists: Mapping[str, Mapping[str, dict]], now: datetime, tz: ZoneInfo):
    """Timers that count, sorted by when they finish: those already finished (oldest first), then the rest."""
    finished: list[tuple[datetime, dict]] = []
    running: list[tuple[datetime, dict]] = []
    next_change = None
    for entity, timers in timer_lists.items():
        for timer_id, timer in timers.items():
            status = timer.get("status")
            if status not in ("active", "paused", "finished"):
                continue
            ends = _moment(timer.get("finishes_at"))
            item = {
                "entity": entity,
                "id": timer.get("timer_id", timer_id),
                "name": _timer_name(timer),
                "status": status,
                "finishesAt": None,
                "remaining": None,
            }
            if status == "finished":
                ended = _moment(timer.get("ended_at")) or ends
                when = ended or now
                if ended is not None:
                    if now - ended >= FINISHED_FOR:
                        continue
                    drop = ended + FINISHED_FOR
                    next_change = drop if next_change is None else min(next_change, drop)
                shown = ended
                item["finishesAt"] = shown.astimezone(tz).isoformat() if shown else None
                finished.append((when, item))
                continue
            if status == "paused":
                left = _seconds(timer.get("paused_remaining"))
                if left is None:
                    left = _seconds(timer.get("remaining"))
                left = max(0, int(left)) if left is not None else 0
                item["remaining"] = left
                running.append((now + timedelta(seconds=left), item))
                continue
            item["finishesAt"] = ends.astimezone(tz).isoformat() if ends else None
            running.append((ends or now, item))
    finished.sort(key=lambda pair: pair[0])
    running.sort(key=lambda pair: pair[0])
    return [i for _, i in finished] + [i for _, i in running], next_change


def _player_name(eid: str, attrs: Mapping, device_names: Mapping[str, str], platform: str | None) -> str | None:
    """Spotify players are named by the device they play on; the rest by their own device."""
    source = _text(attrs.get("source"))
    if platform == "spotify" and source:
        return f"Spotify \u00b7 {source}"
    return device_names.get(eid) or _text(attrs.get("friendly_name"))


def _media(states: States, media_players: Sequence[str], now: datetime,
           device_names: Mapping[str, str], platforms: Mapping[str, str]):
    """Players playing, or paused for less than PAUSED_FOR, most recent change first."""
    counted: list[tuple[datetime, dict]] = []
    next_change = None
    for eid in media_players:
        entity = states.get(eid)
        if entity is None:
            continue
        if entity.state == "paused":
            drop = entity.last_changed + PAUSED_FOR
            if now >= drop:
                continue
            next_change = drop if next_change is None else min(next_change, drop)
        elif entity.state != "playing":
            continue
        attrs = entity.attributes
        object_id = eid.split(".", 1)[-1]
        picture = _text(attrs.get("entity_picture"))
        cover = None
        if picture is not None:
            rev = hashlib.sha1(picture.encode()).hexdigest()[:_REV_LENGTH]
            cover = {"key": object_id, "rev": rev}
        features = attrs.get("supported_features")
        features = features if isinstance(features, int) else 0
        counted.append((entity.last_changed, {
            "entity": eid,
            "player": _player_name(eid, attrs, device_names, platforms.get(eid)) or object_id,
            "title": _text(attrs.get("media_title")),
            "artist": _text(attrs.get("media_artist")),
            "state": entity.state,
            "cover": cover,
            "canPrevious": bool(features & _PREVIOUS_TRACK),
            "canNext": bool(features & _NEXT_TRACK),
            "canVolume": bool(features & _VOLUME),
        }))
    counted.sort(key=lambda pair: pair[0], reverse=True)
    return [i for _, i in counted], next_change


def activity_piece(
    states: States,
    timer_lists: Mapping[str, Mapping[str, dict]],
    media_players: Sequence[str],
    now: datetime,
    tz: ZoneInfo,
    device_names: Mapping[str, str],
    platforms: Mapping[str, str] | None = None,
) -> tuple[dict | None, datetime | None]:
    """The contract's `activity`, or None when nothing counts, and when it next changes alone."""
    timers, timer_next = _timers(timer_lists, now, tz)
    media, media_next = _media(states, media_players, now, device_names, platforms or {})
    if not timers and not media:
        return None, None
    changes = [c for c in (timer_next, media_next) if c is not None]
    return {"timers": timers, "media": media}, min(changes) if changes else None

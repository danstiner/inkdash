"""Keeps the Home card's plant and litter crossing times across add-on restarts."""

import json
import logging
import os
from datetime import datetime
from pathlib import Path

from .sources.home import HomeMemo

log = logging.getLogger(__name__)


def home_state(memo: HomeMemo) -> tuple:
    """The persisted fields, comparable, to tell whether a save is due."""
    return (frozenset(memo.thirsty), tuple(sorted(memo.plant_since.items())),
            memo.drawer_since, memo.litter_low_since)


def save_home_memo(path: Path, memo: HomeMemo) -> None:
    data = {
        "thirsty": sorted(memo.thirsty),
        "plant_since": {name: t.isoformat() for name, t in memo.plant_since.items()},
        "drawer_since": _iso(memo.drawer_since),
        "litter_low_since": _iso(memo.litter_low_since),
    }
    temp = path.with_name(path.name + ".tmp")
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        temp.write_text(json.dumps(data))
        os.replace(temp, path)
    except OSError:
        # Best effort: the add-on runs on from memory, the times just won't survive a restart.
        log.warning("could not save the home memo to %s", path, exc_info=True)


def load_home_memo(path: Path, memo: HomeMemo) -> None:
    try:
        data = json.loads(path.read_text())
        if not isinstance(data["thirsty"], list):
            raise ValueError("thirsty is not a list")
        thirsty = {str(name) for name in data["thirsty"]}
        plant_since = {str(name): _moment(t) for name, t in data["plant_since"].items()}
        if None in plant_since.values():
            raise ValueError("null plant time")
        drawer_since = _moment(data["drawer_since"])
        litter_low_since = _moment(data["litter_low_since"])
    except FileNotFoundError:
        return
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        log.warning("ignoring unreadable home memo file %s", path)
        return
    memo.thirsty = thirsty
    memo.plant_since = plant_since
    memo.drawer_since = drawer_since
    memo.litter_low_since = litter_low_since
    # The litter hysteresis reads litter_low; keep it consistent with the restored time.
    memo.litter_low = litter_low_since is not None


def _iso(moment: datetime | None) -> str | None:
    return moment.isoformat() if moment is not None else None


def _moment(text: str | None) -> datetime | None:
    if text is None:
        return None
    moment = datetime.fromisoformat(text)
    if moment.tzinfo is None:  # home_card compares these with an aware "now"
        raise ValueError("naive timestamp")
    return moment

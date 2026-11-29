"""Step timers the add-on runs itself, shown in the activity panel like Home Assistant timers."""
import asyncio
import json
import logging
import math
import os
from collections.abc import Awaitable, Callable
from datetime import datetime, timedelta
from pathlib import Path

log = logging.getLogger(__name__)

KITCHEN = "inkdash.kitchen"
FINISHED_FOR = timedelta(hours=12)
LATE_ANNOUNCE = timedelta(minutes=2)


class KitchenTimers:
    """Timers kept in a JSON file at `path`, which the constructor loads.

    Timers that ran out while the add-on was down are marked finished at once and announced by `run()`,
    but only if they ended less than two minutes ago.
    """

    def __init__(self, path: Path, clock: Callable[[], datetime],
                 announce: Callable[[str], Awaitable[None]], on_change: Callable[[], None],
                 poll_s: float = 30):
        self._path = path
        self._clock = clock
        self._announce = announce
        self._on_change = on_change
        self._poll_s = poll_s
        self._timers: dict[str, dict] = {}
        self._next = 1
        self._due: list[str] = []          # names to announce
        self._wake = asyncio.Event()
        self._task: asyncio.Task | None = None
        self._load()

    # --- actions

    def start(self, name: str, seconds: int, key: str) -> str | None:
        if key in self.running_keys():
            return None
        timer_id = f"k{self._next}"
        self._next += 1
        self._timers[timer_id] = {
            "key": key, "name": name, "status": "active",
            "finishes_at": self._clock() + timedelta(seconds=seconds),
            "paused_remaining": None, "ended_at": None,
        }
        self._changed()
        return timer_id

    def pause(self, timer_id: str) -> bool:
        timer = self._timers.get(timer_id)
        if timer is None or timer["status"] != "active":
            return False
        left = (timer["finishes_at"] - self._clock()).total_seconds()
        timer.update(status="paused", paused_remaining=max(0, math.ceil(left)), finishes_at=None)
        self._changed()
        return True

    def resume(self, timer_id: str) -> bool:
        timer = self._timers.get(timer_id)
        if timer is None or timer["status"] != "paused":
            return False
        timer.update(status="active", finishes_at=self._clock() + timedelta(seconds=timer["paused_remaining"]),
                     paused_remaining=None)
        self._changed()
        return True

    def cancel(self, timer_id: str) -> bool:
        return self._remove(timer_id)

    def dismiss(self, timer_id: str) -> bool:
        return self._remove(timer_id)

    def running_keys(self) -> set[str]:
        return {t["key"] for t in self._timers.values() if t["status"] != "finished"}

    def view(self) -> dict[str, dict]:
        """The timers as a Home Assistant timer list, for `sources.activity`."""
        return {
            timer_id: {
                "timer_id": timer_id, "name": t["name"], "status": t["status"],
                "finishes_at": _iso(t["finishes_at"]), "paused_remaining": t["paused_remaining"],
                "ended_at": _iso(t["ended_at"]),
            }
            for timer_id, t in self._timers.items()
        }

    # --- waiting

    async def run(self) -> None:
        """Finish timers as their time comes; runs until `aclose()`."""
        self._task = asyncio.current_task()
        while True:
            wait = self._poll_s
            self._wake.clear()          # before the work, so a change made meanwhile is not lost
            try:
                self._settle()
                await self._flush()
                # The injected clock decides when it is; real time only drives the waiting.
                soonest = self._soonest()
                if soonest is not None:
                    wait = min(wait, max(0.0, (soonest - self._clock()).total_seconds()))
            except Exception:
                log.exception("kitchen timer loop failed; carrying on")
                await asyncio.sleep(self._poll_s)       # never spin on a persistent failure
            try:
                await asyncio.wait_for(self._wake.wait(), wait)
            except asyncio.TimeoutError:
                pass

    async def aclose(self) -> None:
        if self._task is not None:
            self._task.cancel()
            self._task = None

    # --- internals

    def _soonest(self) -> datetime | None:
        moments = [t["finishes_at"] for t in self._timers.values() if t["status"] == "active"]
        moments += [t["ended_at"] + FINISHED_FOR for t in self._timers.values() if t["status"] == "finished"]
        return min(moments) if moments else None

    def _settle(self, notify: bool = True) -> None:
        """Finish what has run out and drop what is old; queue the announcements."""
        now = self._clock()
        changed = False
        for timer_id, t in list(self._timers.items()):
            if t["status"] == "active" and t["finishes_at"] <= now:
                t.update(status="finished", ended_at=t["finishes_at"], finishes_at=None)
                if now - t["ended_at"] < LATE_ANNOUNCE:
                    self._due.append(t["name"])
                changed = True
            if t["status"] == "finished" and now - t["ended_at"] >= FINISHED_FOR:
                del self._timers[timer_id]
                changed = True
        if changed:
            self._save()
            if notify:
                self._on_change()

    async def _flush(self) -> None:
        due, self._due = self._due, []
        for name in due:
            try:
                await self._announce(f"{name} timer is done")
            except Exception:
                log.exception("announcing the %s timer failed", name)

    def _remove(self, timer_id: str) -> bool:
        if self._timers.pop(timer_id, None) is None:
            return False
        self._changed()
        return True

    def _changed(self) -> None:
        self._save()
        self._wake.set()
        self._on_change()

    def _save(self) -> None:
        data = {"next": self._next, "timers": {
            timer_id: {**t, "finishes_at": _iso(t["finishes_at"]), "ended_at": _iso(t["ended_at"])}
            for timer_id, t in self._timers.items()}}
        temp = self._path.with_name(self._path.name + ".tmp")
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            temp.write_text(json.dumps(data))
            os.replace(temp, self._path)
        except OSError:
            # Best effort: the timers keep running from memory, they just won't survive a restart.
            log.warning("could not save kitchen timers to %s", self._path, exc_info=True)

    def _load(self) -> None:
        try:
            data = json.loads(self._path.read_text())
            timers = {
                timer_id: {**t, "finishes_at": _moment(t["finishes_at"]), "ended_at": _moment(t["ended_at"])}
                for timer_id, t in data["timers"].items()}
            self._next = int(data["next"])
        except FileNotFoundError:
            return
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            log.warning("ignoring unreadable kitchen timers file %s", self._path)
            return
        self._timers = timers
        self._settle(notify=False)


def _iso(moment: datetime | None) -> str | None:
    return moment.isoformat() if moment is not None else None


def _moment(text: str | None) -> datetime | None:
    return datetime.fromisoformat(text) if text is not None else None

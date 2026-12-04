"""Keeps the contract live: reads HA and Todoist, rebuilds, publishes visible changes."""

import asyncio
import logging
import time
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import UTC, date, datetime
from pathlib import Path
from zoneinfo import ZoneInfo

from .build import Inputs, Memo, build_contract, visible
from .cooking import Cooking
from .fmt import error_text
from .home_store import home_state, load_home_memo, save_home_memo
from .ha import HAClient, HAError
from .kitchen_timers import KITCHEN, KitchenTimers
from .mealie import Mealie, find_entry
from .model import States
from .options import Options, configured_entities
from .photos import RecipePhotos
from .sources.calendar import days_window
from .summary import SummaryRunner, digest, facts, public_facts
from .todoist import TodoTask, Todoist

log = logging.getLogger(__name__)


@dataclass
class Intervals:
    calendar_s: float = 300
    forecast_s: float = 3600
    todoist_s: float = 60
    rebuild_s: float = 60
    # A fetch woken by an entity change waits until this long after the previous fetch
    # of the same input; wakes inside the gap collapse into one fetch.
    forecast_min_gap_s: float = 60
    calendar_min_gap_s: float = 30
    # How often the wait for an activity to expire re-reads the clock (the wait is otherwise exact).
    activity_poll_s: float = 30
    # Looking for the Mealie integration again (on a Cook tap) waits at least this long after the last look.
    mealie_retry_s: float = 30
    # A change that only touches the Home card waits for the next multiple of this many seconds
    # since the epoch (:00, :05 ...) so the tablet redraws less. 0 publishes at once.
    home_hold_s: float = 300


def _home_only(new: dict, old: dict) -> bool:
    """True when the Home (status) card is the only visible difference."""
    if visible(new) == visible(old):
        return False
    old_home = next((c for c in old.get("cards", []) if c.get("type") == "status"), None)
    if old_home is None:
        return False
    swapped = {**new, "cards": [old_home if c.get("type") == "status" else c
                                for c in new.get("cards", [])]}
    return visible(swapped) == visible(old)


class Bridge:
    def __init__(
        self,
        opts: Options,
        ha: HAClient,
        todoist: Todoist | None,
        *,
        calendar_ids: Sequence[str] = (),
        timer_lists: Sequence[str] = (),
        media_players: Sequence[str] = (),
        clock: Callable[[], datetime] = lambda: datetime.now(UTC),
        intervals: Intervals = Intervals(),
        summary: SummaryRunner | None = None,
        covers=None,
        cooking: Cooking | None = None,
        kitchen: KitchenTimers | None = None,
        photos: RecipePhotos | None = None,
        tts_entity: str | None = None,
        memo_path: Path | None = None,
    ) -> None:
        self._opts = opts
        self._ha = ha
        self._todoist = todoist
        # Fixed at startup: a calendar added to Home Assistant later needs a restart.
        self._calendar_ids = list(calendar_ids)
        self._timer_lists = tuple(timer_lists)
        self._media_players = tuple(media_players)
        self._covers = covers
        # Cooking: what the tablet shows, the step timers the add-on runs, the open recipe's
        # photo, and Mealie once its config entry is found (None until then, or without one).
        self.cooking = cooking
        self.kitchen = kitchen
        self.mealie: Mealie | None = None
        self._mealie_looked: float | None = None      # time.monotonic() of the last look for it
        self._photos = photos
        self._tts_entity = tts_entity
        self._activity_task: asyncio.Task | None = None
        self._home_mark: float | None = None  # epoch seconds a held Home-only change publishes at
        self._home_task: asyncio.Task | None = None
        self._clock = clock
        self._intervals = intervals
        self.contract: dict | None = None
        self._published: dict | None = None
        self._inputs: Inputs | None = None    # what the last contract was built from
        self._subscribers: list[Callable[[dict], None]] = []
        self._memo = Memo()
        # The plant and litter crossing times, kept so a restart doesn't reset them.
        self._memo_path = memo_path
        if memo_path is not None:
            load_home_memo(memo_path, self._memo.home)
        self._memo_saved = home_state(self._memo.home)
        self._tz: ZoneInfo | None = None
        self._ready = False
        self._summary = ""
        self._summary_runner = summary
        self._summary_task: asyncio.Task | None = None
        self._twice_daily: list[dict] = []
        self._hourly: list[dict] = []
        self._calendar: dict[str, dict] = {}
        self._calendar_stale = False      # a calendar is unavailable in Home Assistant
        self._device_names: dict[str, str] = {}
        self._platforms: dict[str, str] = {}
        self._tasks: list[TodoTask] = []
        self._failing: set[str] = set()
        self._build_failing = False
        self._covers_failing = False
        self._day = None
        self._day_pending: set[str] = set()
        self._calendar_dirty = asyncio.Event()
        self._forecast_dirty = asyncio.Event()

    @property
    def timer_list_ids(self) -> tuple[str, ...]:
        return self._timer_lists

    @property
    def media_player_ids(self) -> tuple[str, ...]:
        return self._media_players

    def today(self) -> date:
        """The house's date (Home Assistant's time zone)."""
        return self._local_date()

    async def ensure_mealie(self) -> Mealie | None:
        """Mealie, looking for its config entry if not found yet (it may still be loading).

        Only with a Cook button, and at most once per `mealie_retry_s`, so a missing integration
        warns rarely."""
        if self.mealie is not None or self.cooking is None \
                or not any(a.button == "cook" for a in self._opts.actions):
            return self.mealie
        now = time.monotonic()
        if self._mealie_looked is not None and now - self._mealie_looked < self._intervals.mealie_retry_s:
            return None
        self._mealie_looked = now
        try:
            entry = await find_entry(self._ha)          # warns when there is none
        except Exception as e:
            log.warning("looking up the Mealie integration failed: %s", error_text(e))
            return None
        if entry:
            self.mealie = Mealie(self._ha, entry)
        return self.mealie

    async def announce(self, text: str) -> None:
        """Say `text` on the timer speaker; silent without one or without a TTS entity."""
        speaker = self._opts.timer_speaker
        if not speaker or not self._tts_entity:
            log.debug("no timer speaker or TTS entity; not announcing %r", text)
            return
        try:
            await self._ha.call_service("tts", "speak", {"media_player_entity_id": speaker, "message": text},
                                        target={"entity_id": self._tts_entity})
        except Exception as e:
            log.warning("announcing %r on %s failed: %s", text, speaker, error_text(e))

    def summary_facts(self) -> dict:
        """What the summary model would be given now, from the last contract."""
        return public_facts(facts(self.contract, self._inputs, self._opts, self._clock()))

    def subscribe(self, callback: Callable[[dict], None]) -> Callable[[], None]:
        self._subscribers.append(callback)

        def unsubscribe() -> None:
            if callback in self._subscribers:
                self._subscribers.remove(callback)

        return unsubscribe

    def set_summary(self, text: str) -> None:
        self._summary = text
        self.rebuild()

    @property
    def _active_calendar_ids(self) -> list[str]:
        # Todoist's integration makes a calendar per project; those tasks already show in TODO
        return [c for c in self._calendar_ids if self._platforms.get(c) != "todoist"]

    # -- running -------------------------------------------------------------

    async def run(self) -> None:
        # sun.sun: sunrise and sunset for the summary's facts
        entities = sorted({*configured_entities(self._opts), self._opts.weather, "sun.sun", *self._calendar_ids,
                           *self._media_players})
        tasks = [asyncio.create_task(self._ha.run(entities, self._on_change, self._timer_lists)),
                 asyncio.create_task(self._main())]
        if self.kitchen is not None:
            tasks.append(asyncio.create_task(self.kitchen.run()))
        try:
            done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for task in done:
                task.result()
        finally:
            self._schedule_activity(None)
            self._clear_home_mark()
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)

    async def _main(self) -> None:
        await self._ha.connected.wait()
        while self._tz is None:
            try:
                self._tz = ZoneInfo((await self._ha.get_config())["time_zone"])
            except Exception as e:
                log.warning("Home Assistant config unavailable: %s", error_text(e))
                await asyncio.sleep(1)
        try:
            self._device_names, self._platforms = await self._ha.device_registry()   # context for the summary's facts and player names
        except Exception as e:
            log.warning("Home Assistant's device names unavailable (%s); the summary goes without them, Spotify players lose their device naming, and Todoist calendars may show in TODAY as well as TODO", error_text(e))
        await self.ensure_mealie()
        # The initial state dump (delivered before get_config's reply) marks everything dirty;
        # the fetches below cover it.
        self._calendar_dirty.clear()
        self._forecast_dirty.clear()
        await asyncio.gather(self.refresh_calendar(), self.refresh_forecasts(), self.refresh_todoist())
        self._day = self._local_date()
        if self._summary_runner and self._summary_runner.tz is None:
            self._summary_runner.tz = self._tz
        self._ready = True
        self.rebuild()
        iv = self._intervals
        await asyncio.gather(
            self._every(iv.calendar_s, self._calendar_dirty, iv.calendar_min_gap_s,
                        self.refresh_calendar, "calendar"),
            self._every(iv.forecast_s, self._forecast_dirty, iv.forecast_min_gap_s,
                        self.refresh_forecasts, "forecast"),
            self._every(iv.todoist_s, None, 0, self.refresh_todoist),
            self._every(iv.rebuild_s, None, 0, self._rebuild_async),
        )

    def _local_date(self):
        return self._clock().astimezone(self._tz).date()

    async def _every(self, interval: float, wake: asyncio.Event | None, min_gap: float,
                     fn, name: str | None = None) -> None:
        last = time.monotonic()
        while True:
            woken = False
            if wake is None:
                await asyncio.sleep(interval)
            else:
                try:
                    await asyncio.wait_for(wake.wait(), interval)
                    woken = True
                except TimeoutError:
                    pass
            if woken and name not in self._day_pending:
                delay = last + min_gap - time.monotonic()
                if delay > 0:
                    await asyncio.sleep(delay)
            if wake is not None:
                wake.clear()
            last = time.monotonic()
            try:
                await fn()
            finally:
                if name in self._day_pending:
                    self._day_pending.discard(name)
                    self.rebuild()

    def _on_change(self, ids: set[str]) -> None:
        if ids.intersection(self._active_calendar_ids):
            self._calendar_dirty.set()
        if self._opts.weather in ids:
            self._forecast_dirty.set()
        self.rebuild()

    # -- fetching: a failure keeps the last good value ---------------------------

    def _succeeded(self, name: str) -> None:
        if name in self._failing:
            self._failing.discard(name)
            log.info("%s recovered", name)

    def _failed(self, name: str, error: Exception) -> None:
        if name not in self._failing:
            self._failing.add(name)
            log.warning("%s fetch failed, keeping the last value: %s: %s", name, type(error).__name__, error)

    async def refresh_todoist(self) -> None:
        if self._todoist is None:
            return
        today = (self._tz and self._clock().astimezone(self._tz) or self._clock()).date()
        try:
            self._tasks = await self._todoist.fetch(today)
        except Exception as e:
            self._failed("Todoist", e)
            return
        self._succeeded("Todoist")
        self.rebuild()

    async def refresh_calendar(self) -> None:
        calendar_ids = self._active_calendar_ids
        if not calendar_ids or self._tz is None:
            return
        start, end = days_window(self._tz, self._clock())
        try:
            response = await self._ha.call_service(
                "calendar", "get_events", {"start_date_time": start, "end_date_time": end},
                target={"entity_id": calendar_ids}, return_response=True)
            if not isinstance(response, dict):
                raise ValueError("no calendar response")
        except Exception as e:
            self._failed("calendar", e)
            return
        # Home Assistant leaves an unavailable calendar (its integration down, a lapsed
        # sign-in) out of the response without an error: that is no answer, not an empty
        # day, so the calendar keeps the events it last gave.
        missing = [c for c in calendar_ids if c not in response]
        self._calendar = {**{c: self._calendar[c] for c in missing if c in self._calendar}, **response}
        self._calendar_stale = bool(missing)
        if missing:
            self._failed("calendar", HAError("unavailable in Home Assistant: " + ", ".join(missing)))
        else:
            self._succeeded("calendar")
        self.rebuild()

    async def refresh_forecasts(self) -> None:
        for kind in ("twice_daily", "hourly"):
            name = f"{kind} forecast"
            try:
                response = await self._ha.call_service(
                    "weather", "get_forecasts", {"type": kind},
                    target={"entity_id": self._opts.weather}, return_response=True)
                forecast = response[self._opts.weather]["forecast"]
                if kind == "hourly":
                    self._hourly = forecast
                else:
                    self._twice_daily = forecast
            except Exception as e:
                self._failed(name, e)
            else:
                self._succeeded(name)
        self.rebuild()

    # -- the summary line ----------------------------------------------------

    def _maybe_write_summary(self, contract: dict, inputs: Inputs) -> None:
        runner = self._summary_runner
        if runner is None or (self._summary_task and not self._summary_task.done()):
            return
        try:
            now = self._clock()
            f = facts(contract, inputs, self._opts, now)
            if not runner.due(now, digest(f)):
                return
        except Exception:
            log.exception("checking whether the summary is due failed")
            return
        day = self._day
        self._summary_task = asyncio.create_task(self._write_summary(runner, f, day))

    async def _write_summary(self, runner: SummaryRunner, f: dict, day) -> None:
        try:
            text, source = await runner.write(f)
        except Exception:
            log.exception("writing the summary failed")
            return
        if day == self._day and source != "error":  # on error keep what is on screen
            self.set_summary(text)

    # -- building and publishing ---------------------------------------------

    def _schedule_activity(self, when: datetime | None) -> None:
        """One pending rebuild for when an activity next changes alone; replaces any earlier one."""
        if self._activity_task is not None:
            self._activity_task.cancel()
            self._activity_task = None
        if when is not None:
            self._activity_task = asyncio.create_task(self._rebuild_at(when))

    async def _wait_until(self, when: datetime) -> None:
        # The injected clock decides when it is; real time only drives the waiting.
        while (left := (when - self._clock()).total_seconds()) > 0:
            await asyncio.sleep(min(left, self._intervals.activity_poll_s))

    async def _rebuild_at(self, when: datetime) -> None:
        await self._wait_until(when)
        self._activity_task = None
        self.rebuild()

    async def _rebuild_at_home_mark(self, when: datetime) -> None:
        await self._wait_until(when)
        self._home_task = None
        self.rebuild()

    def _clear_home_mark(self) -> None:
        self._home_mark = None
        if self._home_task is not None:
            self._home_task.cancel()
            self._home_task = None

    async def _rebuild_async(self) -> None:
        self.rebuild()

    def _feed_covers(self, contract: dict) -> None:
        """Tell the cover store which pictures the players showing now have."""
        if self._covers is None:
            return
        pictures = {}
        for item in ((contract.get("activity") or {}).get("media") or []):
            cover = item.get("cover")
            state = self._ha.states.get(item.get("entity"))
            picture = state.attributes.get("entity_picture") if state is not None else None
            if cover and isinstance(picture, str) and picture:
                pictures[cover["key"]] = picture
        self._covers.set_current(pictures)

    def _cooking_piece(self) -> dict | None:
        """The contract's `cooking`, after closing a view left idle (and no step timer of its running)."""
        if self.cooking is None:
            return None
        recipe = self.cooking.recipe
        running = recipe is not None and self.kitchen is not None and any(
            k.startswith(f"{recipe.id}:") for k in self.kitchen.running_keys())
        self.cooking.expire(running)
        recipe = self.cooking.recipe
        photo = None
        if self._photos is not None:
            self._photos.set_current(recipe)
            photo = self._photos.photo_ref(recipe) if recipe is not None else None
        return self.cooking.piece(photo, bool(self._opts.shopping_list))

    def rebuild(self) -> None:
        """Rebuild the contract and publish it if anything visible changed."""
        if not self._ready or self._tz is None or not self._ha.connected.is_set():
            return
        today = self._local_date()
        if today != self._day:
            # Midnight: the calendar window and forecasts describe yesterday. Refetch now
            # (ignoring the min gap) and hold rebuilds until both have been tried.
            self._day = today
            self._summary = ""  # yesterday's line stays blank until today's first write
            self._day_pending = {"calendar", "forecast"}
            self._calendar_dirty.set()
            self._forecast_dirty.set()
        if self._day_pending:
            return
        timer_lists = self._ha.timer_lists
        if self.kitchen is not None:
            timer_lists = {**timer_lists, KITCHEN: self.kitchen.view()}
        inputs = Inputs(self._ha.states, self._tz, self._twice_daily, self._hourly,
                        self._calendar, self._tasks, self._summary,
                        calendar_stale=self._calendar_stale,
                        notifications=list(self._ha.notifications.values()),
                        device_names=self._device_names, platforms=self._platforms,
                        timer_lists=timer_lists, media_players=list(self._media_players))
        self._inputs = inputs
        try:
            inputs.cooking = self._cooking_piece()
            contract = build_contract(inputs, self._opts, self._clock(), self._memo)
        except Exception:
            if not self._build_failing:
                self._build_failing = True
                log.exception("building the contract failed; keeping the last one")
            return
        self._build_failing = False
        self._schedule_activity(self._memo.activity_next)
        self.contract = contract
        if self._memo_path is not None and home_state(self._memo.home) != self._memo_saved:
            self._memo_saved = home_state(self._memo.home)
            save_home_memo(self._memo_path, self._memo.home)
        try:
            self._feed_covers(contract)
        except Exception:
            if not self._covers_failing:
                self._covers_failing = True
                log.exception("telling the cover store about the players failed")
        else:
            self._covers_failing = False
        self._maybe_write_summary(contract, inputs)
        if self._published is not None and visible(contract) == visible(self._published):
            self._clear_home_mark()
            return
        if (self._intervals.home_hold_s and self._published is not None
                and _home_only(contract, self._published)):
            now = self._clock().timestamp()
            if self._home_mark is None:
                hold = self._intervals.home_hold_s
                self._home_mark = (now // hold + 1) * hold
                self._home_task = asyncio.create_task(
                    self._rebuild_at_home_mark(datetime.fromtimestamp(self._home_mark, UTC)))
                return
            if now < self._home_mark:
                return
        self._clear_home_mark()
        self._published = contract
        for callback in list(self._subscribers):
            try:
                callback(contract)
            except Exception:
                log.exception("subscriber failed")

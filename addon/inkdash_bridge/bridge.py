"""Keeps the contract live: reads HA and Todoist, rebuilds, publishes visible changes."""

import asyncio
import logging
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime
from zoneinfo import ZoneInfo

from .build import Inputs, Memo, build_contract, visible
from .ha import HAClient
from .model import States
from .options import Options, configured_entities
from .sources.calendar import today_window
from .todoist import TodoTask, Todoist

log = logging.getLogger(__name__)


@dataclass
class Intervals:
    calendar_s: float = 300
    forecast_s: float = 3600
    todoist_s: float = 60
    rebuild_s: float = 60


class Bridge:
    def __init__(
        self,
        opts: Options,
        ha: HAClient,
        todoist: Todoist | None,
        *,
        calendar_ids: Sequence[str] = (),
        clock: Callable[[], datetime] = lambda: datetime.now(UTC),
        intervals: Intervals = Intervals(),
    ) -> None:
        self._opts = opts
        self._ha = ha
        self._todoist = todoist
        # Fixed at startup: a calendar added to Home Assistant later needs a restart.
        self._calendar_ids = list(calendar_ids)
        self._clock = clock
        self._intervals = intervals
        self.contract: dict | None = None
        self._published: dict | None = None
        self._subscribers: list[Callable[[dict], None]] = []
        self._memo = Memo()
        self._tz: ZoneInfo | None = None
        self._ready = False
        self._summary = ""
        self._twice_daily: list[dict] = []
        self._hourly: list[dict] = []
        self._calendar: dict[str, dict] = {}
        self._tasks: list[TodoTask] = []
        self._failing: set[str] = set()
        self._build_failing = False
        self._calendar_dirty = asyncio.Event()
        self._forecast_dirty = asyncio.Event()

    def subscribe(self, callback: Callable[[dict], None]) -> Callable[[], None]:
        self._subscribers.append(callback)

        def unsubscribe() -> None:
            if callback in self._subscribers:
                self._subscribers.remove(callback)

        return unsubscribe

    def set_summary(self, text: str) -> None:
        self._summary = text
        self.rebuild()

    # -- running -------------------------------------------------------------

    async def run(self) -> None:
        entities = sorted({*configured_entities(self._opts), self._opts.weather, *self._calendar_ids})
        ha_task = asyncio.create_task(self._ha.run(entities, self._on_change))
        main_task = asyncio.create_task(self._main())
        try:
            done, _ = await asyncio.wait({ha_task, main_task}, return_when=asyncio.FIRST_COMPLETED)
            for task in done:
                task.result()
        finally:
            for task in (ha_task, main_task):
                task.cancel()
            await asyncio.gather(ha_task, main_task, return_exceptions=True)

    async def _main(self) -> None:
        await self._ha.connected.wait()
        while self._tz is None:
            try:
                self._tz = ZoneInfo((await self._ha.get_config())["time_zone"])
            except Exception as e:
                log.warning("Home Assistant config unavailable: %s", e)
                await asyncio.sleep(1)
        # The initial state dump (delivered before get_config's reply) marks everything dirty;
        # the fetches below cover it.
        self._calendar_dirty.clear()
        self._forecast_dirty.clear()
        await asyncio.gather(self.refresh_calendar(), self.refresh_forecasts(), self.refresh_todoist())
        self._ready = True
        self.rebuild()
        iv = self._intervals
        await asyncio.gather(
            self._every(iv.calendar_s, self._calendar_dirty, self.refresh_calendar),
            self._every(iv.forecast_s, self._forecast_dirty, self.refresh_forecasts),
            self._every(iv.todoist_s, None, self.refresh_todoist),
            self._every(iv.rebuild_s, None, self._rebuild_async),
        )

    @staticmethod
    async def _every(interval: float, wake: asyncio.Event | None, fn) -> None:
        while True:
            try:
                if wake is None:
                    await asyncio.sleep(interval)
                else:
                    await asyncio.wait_for(wake.wait(), interval)
            except TimeoutError:
                pass
            if wake is not None:
                wake.clear()
            await fn()

    def _on_change(self, ids: set[str]) -> None:
        if self._calendar_ids and ids.intersection(self._calendar_ids):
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
        if not self._calendar_ids or self._tz is None:
            return
        start, end = today_window(self._tz, self._clock())
        try:
            response = await self._ha.call_service(
                "calendar", "get_events", {"start_date_time": start, "end_date_time": end},
                target={"entity_id": self._calendar_ids}, return_response=True)
            if not isinstance(response, dict):
                raise ValueError("no calendar response")
            self._calendar = response
        except Exception as e:
            self._failed("calendar", e)
            return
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

    # -- building and publishing ---------------------------------------------

    async def _rebuild_async(self) -> None:
        self.rebuild()

    def rebuild(self) -> None:
        """Rebuild the contract and publish it if anything visible changed."""
        if not self._ready or self._tz is None or not self._ha.connected.is_set():
            return
        inputs = Inputs(self._ha.states, self._tz, self._twice_daily, self._hourly,
                        self._calendar, self._tasks, self._summary)
        try:
            contract = build_contract(inputs, self._opts, self._clock(), self._memo)
        except Exception:
            if not self._build_failing:
                self._build_failing = True
                log.exception("building the contract failed; keeping the last one")
            return
        self._build_failing = False
        self.contract = contract
        if self._published is not None and visible(contract) == visible(self._published):
            return
        self._published = contract
        for callback in list(self._subscribers):
            try:
                callback(contract)
            except Exception:
                log.exception("subscriber failed")

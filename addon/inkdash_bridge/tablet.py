"""The tablet's battery, charging and connection as Home Assistant sensors.

Published with POST <base>/api/states/<entity_id>. Nothing logs the token.
"""

import asyncio
import logging
from collections.abc import Awaitable, Callable

BATTERY = "sensor.inkdash_tablet_battery"
CHARGING = "binary_sensor.inkdash_tablet_charging"
CONNECTED = "binary_sensor.inkdash_tablet_connected"

_BATTERY_ATTRS = {"unit_of_measurement": "%", "device_class": "battery",
                  "state_class": "measurement", "friendly_name": "inkdash tablet battery"}
_CHARGING_ATTRS = {"device_class": "battery_charging", "friendly_name": "inkdash tablet charging"}
_CONNECTED_ATTRS = {"device_class": "connectivity", "friendly_name": "inkdash tablet connected"}

log = logging.getLogger(__name__)

Post = Callable[[str, dict], Awaitable[None]]


def _valid(battery) -> bool:
    if not isinstance(battery, dict):
        return False
    level, charging = battery.get("level"), battery.get("charging")
    return (type(level) is int and 0 <= level <= 100) and isinstance(charging, bool)


def _on(flag: bool) -> str:
    return "on" if flag else "off"


class TabletSensors:
    def __init__(self, post: Post) -> None:
        self._post = post
        self._session = None
        self._battery: dict | None = None
        self._sockets = 0
        self._tasks: set[asyncio.Task] = set()
        self._failing = False
        self._order = asyncio.Lock()      # FIFO: publishes reach Home Assistant in the order scheduled

    @classmethod
    def over_http(cls, base_url: str, token: str) -> "TabletSensors":
        base = base_url.rstrip("/")
        self: TabletSensors

        async def post(entity_id: str, body: dict) -> None:
            import aiohttp
            if self._session is None:
                self._session = aiohttp.ClientSession()
            async with self._session.post(
                    f"{base}/api/states/{entity_id}", json=body,
                    headers={"Authorization": f"Bearer {token}"},
                    timeout=aiohttp.ClientTimeout(total=10)) as r:
                r.raise_for_status()

        self = cls(post)
        return self

    def report(self, msg: dict) -> bool:
        battery = msg.get("battery")
        if not _valid(battery):
            log.info("ignoring an invalid tablet battery report")
            return False
        self._battery = {"level": battery["level"], "charging": battery["charging"]}
        self._publish(self._battery_states())
        return True

    def socket_opened(self) -> None:
        self._sockets += 1
        if self._sockets == 1:
            self._publish([self._connected_state()])

    def socket_closed(self) -> None:
        self._sockets = max(0, self._sockets - 1)
        if self._sockets == 0:
            self._publish([self._connected_state()])

    def republish(self) -> None:
        self._publish([self._connected_state(), *self._battery_states()])

    async def drain(self) -> None:
        while self._tasks:
            await asyncio.gather(*list(self._tasks), return_exceptions=True)

    async def aclose(self) -> None:
        await self.drain()
        if self._session is not None:
            await self._session.close()
            self._session = None

    def _battery_states(self) -> list[tuple[str, dict]]:
        if self._battery is None:
            return []
        return [
            # Charging first: an automation triggered by the battery state then sees it.
            (CHARGING, {"state": _on(self._battery["charging"]), "attributes": dict(_CHARGING_ATTRS)}),
            (BATTERY, {"state": str(self._battery["level"]), "attributes": dict(_BATTERY_ATTRS)}),
        ]

    def _connected_state(self) -> tuple[str, dict]:
        return CONNECTED, {"state": _on(self._sockets > 0), "attributes": dict(_CONNECTED_ATTRS)}

    def _publish(self, states: list[tuple[str, dict]]) -> None:
        task = asyncio.get_running_loop().create_task(self._send(states))
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)

    async def _send(self, states: list[tuple[str, dict]]) -> None:
        async with self._order:
            for entity_id, body in states:
                try:
                    await self._post(entity_id, body)
                except Exception as e:
                    if not self._failing:
                        log.warning("publishing %s failed: %s", entity_id, type(e).__name__)
                    self._failing = True
                else:
                    self._failing = False

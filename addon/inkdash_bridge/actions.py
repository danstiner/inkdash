"""Carry out the screen's actions in Home Assistant and Todoist, allowlisted."""

import asyncio
import logging

from .bridge import Bridge
from .ha import HAClient, HAError
from .options import Options
from .sources.climate import set_temperature_data
from .todoist import Todoist, TodoistError

log = logging.getLogger(__name__)

ACTIONS = ("climate.set", "light.set", "todo.complete")


class _Refused(Exception):
    """An action that can't be carried out; the message goes back to the app."""


def _is_number(v) -> bool:
    return isinstance(v, (int, float)) and not isinstance(v, bool)


class Actions:
    def __init__(self, opts: Options, ha: HAClient, bridge: Bridge, todoist: Todoist | None,
                 *, timeout: float = 10) -> None:
        self._opts = opts
        self._ha = ha
        self._bridge = bridge
        self._todoist = todoist
        self._timeout = timeout
        self._refreshes: set[asyncio.Task] = set()

    async def handle(self, msg: dict) -> dict:
        action = msg.get("action")
        subject = msg.get("entity") if isinstance(msg.get("entity"), str) else msg.get("task")
        error: str | None = None
        try:
            async with asyncio.timeout(self._timeout):
                await self._run(action, msg)
        except _Refused as e:
            error = str(e)
        except HAError as e:
            error = f"Home Assistant: {e}"
        except TodoistError as e:
            error = f"Todoist: {e.status}" if e.status is not None else "Todoist: unreachable"
        except TimeoutError:
            error = "timed out"
        except Exception:
            log.exception("action %s failed", action)
            error = "internal error"
        log.info("action %s %s %s", action, subject if isinstance(subject, str) else "-",
                 "error" if error else "ok")
        reply: dict = {"type": "result", "id": msg.get("id"), "ok": error is None}
        if error is not None:
            reply["error"] = error
        return reply

    async def _run(self, action, msg: dict) -> None:
        if action == "climate.set":
            await self._climate(msg)
        elif action == "light.set":
            await self._light(msg)
        elif action == "todo.complete":
            await self._todo(msg)
        else:
            raise _Refused("unknown action")

    async def _climate(self, msg: dict) -> None:
        entity, target, value = msg.get("entity"), msg.get("target"), msg.get("value")
        if not isinstance(entity, str) or target not in ("heat", "cool") or not _is_number(value):
            raise _Refused("bad request")
        if entity != self._opts.climate:
            raise _Refused("not allowed")
        state = self._ha.states.get(entity)
        if state is None:
            raise HAError("thermostat unavailable")
        try:
            data = set_temperature_data(state, target, value)
        except ValueError as e:
            raise _Refused(str(e)) from None
        await self._ha.call_service("climate", "set_temperature", data, target={"entity_id": entity})

    async def _light(self, msg: dict) -> None:
        entity, on = msg.get("entity"), msg.get("on")
        if not isinstance(entity, str) or not isinstance(on, bool):
            raise _Refused("bad request")
        if entity not in {light.entity for light in self._opts.lights}:
            raise _Refused("not allowed")
        await self._ha.call_service("light", "turn_on" if on else "turn_off",
                                    target={"entity_id": entity})

    async def _todo(self, msg: dict) -> None:
        task = msg.get("task")
        if not isinstance(task, str):
            raise _Refused("bad request")
        contract = self._bridge.contract
        if task not in {t["id"] for t in (contract or {}).get("tasks", [])}:
            raise _Refused("not allowed")
        if self._todoist is None:
            raise _Refused("Todoist not configured")
        await self._todoist.close(task)
        # The close is done; don't hold the reply (or risk a false "timed out") on the re-fetch.
        refresh = asyncio.create_task(self._bridge.refresh_todoist())
        self._refreshes.add(refresh)
        refresh.add_done_callback(self._refresh_done)

    def _refresh_done(self, task: asyncio.Task) -> None:
        self._refreshes.discard(task)
        if not task.cancelled() and task.exception() is not None:
            log.warning("Todoist refresh after close failed: %r", task.exception())

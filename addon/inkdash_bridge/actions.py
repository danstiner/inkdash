"""Carry out the screen's actions in Home Assistant, Todoist and the add-on's cooking view, allowlisted."""

import asyncio
import logging

from .bridge import Bridge
from .ha import HAClient, HAError
from .kitchen_timers import KITCHEN
from .options import Options
from .sources.climate import set_temperature_data
from .todoist import Todoist, TodoistError

log = logging.getLogger(__name__)

_COOKING_ACTIONS = ("cooking.picker", "cooking.open", "cooking.close", "cooking.cross", "cooking.shop",
                    "cooking.timer")
ACTIONS = ("climate.set", "light.set", "vacuum.set", "todo.complete", "timer.dismiss", "timer.cancel",
           "timer.pause", "timer.resume", "media.play_pause", "media.next", "media.previous",
           "media.volume_down", "media.volume_up", *_COOKING_ACTIONS)

# action -> (service, extra service data)
_TIMER_SERVICES = {
    "timer.dismiss": ("remove_timer", {}),
    "timer.cancel": ("cancel_timer", {}),
    "timer.pause": ("pause_timer", {}),
    "timer.resume": ("unpause_timer", {}),
}
_MEDIA_SERVICES = {
    "media.play_pause": "media_play_pause",
    "media.next": "media_next_track",
    "media.previous": "media_previous_track",
    "media.volume_down": "volume_down",
    "media.volume_up": "volume_up",
}


class _Refused(Exception):
    """An action that can't be carried out; the message goes back to the app."""


def _view_of(cooking) -> tuple:
    return cooking.view, cooking.recipe.id if cooking.recipe is not None else None


def _is_number(v) -> bool:
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _is_index(v) -> bool:
    return isinstance(v, int) and not isinstance(v, bool)


class Actions:
    def __init__(self, opts: Options, ha: HAClient, bridge: Bridge, todoist: Todoist | None,
                 *, timeout: float = 10, cooking_timeout: float = 30) -> None:
        self._opts = opts
        self._ha = ha
        self._bridge = bridge
        self._todoist = todoist
        self._timeout = timeout
        # Cooking goes tablet -> add-on -> Home Assistant -> Mealie, and a Mealie that
        # has sat idle can take several seconds to answer its first call.
        self._cooking_timeout = cooking_timeout
        self._refreshes: set[asyncio.Task] = set()

    async def handle(self, msg: dict) -> dict:
        action = msg.get("action")
        subject = msg.get("entity") if isinstance(msg.get("entity"), str) else msg.get("task")
        error: str | None = None
        try:
            cooking = isinstance(action, str) and action.startswith("cooking.")
            async with asyncio.timeout(self._cooking_timeout if cooking else self._timeout):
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
        # The reason is our own refusal text or Home Assistant's message: no secrets in either.
        log.info("action %s %s %s", action, subject if isinstance(subject, str) else "-",
                 f"error: {error}" if error else "ok")
        reply: dict = {"type": "result", "id": msg.get("id"), "ok": error is None}
        if error is not None:
            reply["error"] = error
        return reply

    async def _run(self, action, msg: dict) -> None:
        if action == "climate.set":
            await self._climate(msg)
        elif action == "light.set":
            await self._light(msg)
        elif action == "vacuum.set":
            await self._vacuum(msg)
        elif action == "todo.complete":
            await self._todo(msg)
        elif action in _TIMER_SERVICES:
            await self._timer(action, msg)
        elif action in _MEDIA_SERVICES:
            await self._media(action, msg)
        elif action in _COOKING_ACTIONS:
            await self._cooking(action, msg)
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
        allowed = {light.entity for light in self._opts.lights}
        allowed.update(a.button for a in self._opts.actions if a.button.startswith(("light.", "switch.")))
        if entity not in allowed:
            raise _Refused("not allowed")
        await self._ha.call_service(entity.split(".", 1)[0], "turn_on" if on else "turn_off",
                                    target={"entity_id": entity})

    async def _vacuum(self, msg: dict) -> None:
        # on: start cleaning; off: go back to the dock. The wanted state, not a toggle, so a retry is harmless.
        entity, on = msg.get("entity"), msg.get("on")
        if not isinstance(entity, str) or not isinstance(on, bool):
            raise _Refused("bad request")
        if entity not in {a.button for a in self._opts.actions if a.button.startswith("vacuum.")}:
            raise _Refused("not allowed")
        await self._ha.call_service("vacuum", "start" if on else "return_to_base", target={"entity_id": entity})

    async def _timer(self, action: str, msg: dict) -> None:
        # The timer's id travels as "timer": "id" is the request id the app stamps on every message.
        entity, timer = msg.get("entity"), msg.get("timer")
        if not isinstance(entity, str) or not isinstance(timer, str) or not timer:
            raise _Refused("bad request")
        kitchen = self._bridge.kitchen
        if entity == KITCHEN and kitchen is not None:
            # The add-on's own step timers.
            run = {"timer.dismiss": kitchen.dismiss, "timer.cancel": kitchen.cancel,
                   "timer.pause": kitchen.pause, "timer.resume": kitchen.resume}[action]
            if not run(timer):
                raise _Refused("not allowed")
            return
        if entity not in self._bridge.timer_list_ids:
            raise _Refused("not allowed")
        service, extra = _TIMER_SERVICES[action]
        await self._ha.call_service("timer_list", service, {"timer_id": timer, **extra},
                                    target={"entity_id": entity})

    async def _media(self, action: str, msg: dict) -> None:
        entity = msg.get("entity")
        if not isinstance(entity, str):
            raise _Refused("bad request")
        if entity not in self._bridge.media_player_ids:
            raise _Refused("not allowed")
        await self._ha.call_service("media_player", _MEDIA_SERVICES[action],
                                    target={"entity_id": entity})

    # --- cooking

    async def _cooking(self, action: str, msg: dict) -> None:
        cooking = self._bridge.cooking
        if cooking is None:
            raise _Refused("cooking not set up")
        cooking.touch()             # any tap keeps the view from closing as idle
        run = {"cooking.picker": self._cooking_picker, "cooking.open": self._cooking_open,
               "cooking.close": self._cooking_close, "cooking.cross": self._cooking_cross,
               "cooking.shop": self._cooking_shop, "cooking.timer": self._cooking_timer}[action]
        await run(cooking, msg)
        self._bridge.rebuild()

    async def _mealie(self):
        mealie = await self._bridge.ensure_mealie()
        if mealie is None:
            raise _Refused("Mealie not set up")
        return mealie

    async def _cooking_picker(self, cooking, msg: dict) -> None:
        mealie = await self._mealie()
        summaries, planned = await asyncio.gather(mealie.recipes(), self._planned(mealie))
        cooking.show_picker(planned, summaries)

    async def _planned(self, mealie) -> list:
        """Today's plan; one that can't be read leaves the picker without PLANNED TODAY."""
        try:
            return await mealie.planned(self._bridge.today())
        except Exception as e:      # an HA error, or a plan shaped other than expected
            log.warning("reading today's meal plan failed, showing none: %s: %s", type(e).__name__, e)
            return []

    async def _cooking_open(self, cooking, msg: dict) -> None:
        recipe_id = msg.get("recipe")
        if not isinstance(recipe_id, str):
            raise _Refused("bad request")
        allowed = {s.id for s in cooking.summaries} | {p.id for p in cooking.planned} \
            | {rid for rid, _ in cooking.recent}
        if recipe_id not in allowed:
            raise _Refused("not allowed")
        mealie = await self._mealie()
        # The card appears only once the recipe is here: a failed fetch leaves the picker up.
        before = _view_of(cooking)
        recipe = await mealie.recipe(recipe_id)
        if _view_of(cooking) != before:
            # Closed, or moved on, while the recipe was on its way: don't bring it back.
            log.info("recipe %s arrived after the view changed; not opening it", recipe_id)
            return
        cooking.open(recipe)

    async def _cooking_close(self, cooking, msg: dict) -> None:
        cooking.close()

    async def _cooking_cross(self, cooking, msg: dict) -> None:
        ingredient, crossed = msg.get("ingredient"), msg.get("crossed")
        if not isinstance(ingredient, str) or not isinstance(crossed, bool):
            raise _Refused("bad request")
        if not cooking.cross(ingredient, crossed):
            raise _Refused("not allowed")

    async def _cooking_shop(self, cooking, msg: dict) -> None:
        ingredient = msg.get("ingredient")
        if not isinstance(ingredient, str):
            raise _Refused("bad request")
        if not self._opts.shopping_list:
            raise _Refused("No shopping list")
        recipe = cooking.recipe if cooking.view == "recipe" else None
        found = next((i for i in (recipe.ingredients if recipe else ()) if i.id == ingredient), None)
        if found is None:
            raise _Refused("not allowed")
        item = f"{found.quantity} {found.text}" if found.quantity else found.text
        await self._ha.call_service("todo", "add_item", {"item": item},
                                    target={"entity_id": self._opts.shopping_list})

    async def _cooking_timer(self, cooking, msg: dict) -> None:
        step, duration = msg.get("step"), msg.get("duration")
        if not _is_index(step) or not _is_index(duration):
            raise _Refused("bad request")
        recipe = cooking.recipe if cooking.view == "recipe" else None
        kitchen = self._bridge.kitchen
        if recipe is None or kitchen is None or not 0 <= step < len(recipe.steps) \
                or not 0 <= duration < len(recipe.steps[step].durations):
            raise _Refused("not allowed")
        # The seconds come from the recipe, never from the app. A timer for this step already
        # running or paused makes this a no-op.
        seconds = recipe.steps[step].durations[duration].seconds
        kitchen.start(f"Step {step + 1}", seconds, f"{recipe.id}:{step}")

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

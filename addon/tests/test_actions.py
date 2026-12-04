"""Actions: allowlisted set-points, lights and to-do completions."""

import asyncio
import logging
from dataclasses import replace
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

import aiohttp
import pytest
from aiohttp.test_utils import TestClient, TestServer
from fakeha import FakeHA
from faketodoist import FakeTodoist
from test_cooking import recipe

from inkdash_bridge.actions import Actions
from inkdash_bridge.cooking import Cooking
from inkdash_bridge.durations import Duration
from inkdash_bridge.ha import HAClient, HAError
from inkdash_bridge.kitchen_timers import KITCHEN, KitchenTimers
from inkdash_bridge.mealie import PlanEntry, RecipeSummary, Step
from inkdash_bridge.model import EntityState
from inkdash_bridge.options import ActionOpt, load_options
from inkdash_bridge.server import make_app
from inkdash_bridge.todoist import Todoist, TodoistError

OPTS = load_options(Path(__file__).parent / "fixtures" / "thanksgiving" / "options.json")
T = datetime(2026, 11, 26, tzinfo=timezone.utc)
CLIMATE = OPTS.climate


class StubBridge:
    def __init__(self, tasks=("a1", "b2")):
        self.contract = {"tasks": [{"id": t, "title": t, "done": False} for t in tasks]}
        self.refreshes = 0
        self.timer_list_ids = ("timer_list.kitchen",)
        self.media_player_ids = ("media_player.den",)
        self.cooking = self.kitchen = self.mealie = None

    async def refresh_todoist(self):
        self.refreshes += 1

    def subscribe(self, callback):
        return lambda: None


class FakeClose:
    def __init__(self, error=None):
        self.closed = []
        self.error = error

    async def close(self, task_id):
        if self.error:
            raise self.error
        self.closed.append(task_id)


@pytest.fixture
async def ha():
    async with FakeHA() as fake:
        client = HAClient(fake.url, fake.token)
        run = asyncio.create_task(client.run([], lambda ids: None))
        await asyncio.wait_for(client.connected.wait(), 5)
        fake.client = client
        yield fake
        run.cancel()
        await asyncio.gather(run, return_exceptions=True)


def climate(ha, state, **attrs):
    ha.client.states[CLIMATE] = EntityState(CLIMATE, state, attrs, T, T)


def make(ha, todoist="none", bridge=None, **kw):
    td = FakeClose() if todoist == "none" else todoist
    bridge = bridge or StubBridge()
    return Actions(OPTS, ha.client, bridge, td, **kw), bridge, td


def climate_msg(**kw):
    return {"type": "action", "id": 7, "action": "climate.set", "entity": CLIMATE,
            "target": "heat", "value": 69, **kw}


async def test_climate_heat_mode(ha):
    climate(ha, "heat", temperature=68)
    actions, _, _ = make(ha)
    assert await actions.handle(climate_msg()) == {"type": "result", "id": 7, "ok": True}
    call = ha.calls[-1]
    assert (call["domain"], call["service"]) == ("climate", "set_temperature")
    assert call["service_data"] == {"temperature": 69}
    assert call["target"] == {"entity_id": CLIMATE}


async def test_climate_clamps(ha):
    climate(ha, "heat", temperature=68)
    actions, _, _ = make(ha)
    await actions.handle(climate_msg(value=95))
    assert ha.calls[-1]["service_data"] == {"temperature": 80}


async def test_climate_heat_cool_keeps_other(ha):
    climate(ha, "heat_cool", target_temp_low=68, target_temp_high=74)
    actions, _, _ = make(ha)
    r = await actions.handle(climate_msg(target="cool", value=76))
    assert r["ok"] is True
    assert ha.calls[-1]["service_data"] == {"target_temp_low": 68, "target_temp_high": 76}


async def test_climate_off_reports_value_error(ha):
    climate(ha, "off")
    actions, _, _ = make(ha)
    r = await actions.handle(climate_msg())
    assert r == {"type": "result", "id": 7, "ok": False, "error": "thermostat is off"}
    assert ha.calls == []


async def test_climate_unavailable(ha):
    actions, _, _ = make(ha)
    r = await actions.handle(climate_msg())
    assert r["error"] == "Home Assistant: thermostat unavailable"


async def test_light_on_off(ha):
    actions, _, _ = make(ha)
    for on, service in ((True, "turn_on"), (False, "turn_off")):
        r = await actions.handle({"action": "light.set", "id": 8, "entity": "light.porch", "on": on})
        assert r == {"type": "result", "id": 8, "ok": True}
        assert (ha.calls[-1]["domain"], ha.calls[-1]["service"]) == ("light", service)
        assert ha.calls[-1]["target"] == {"entity_id": "light.porch"}


async def test_light_set_allows_action_button_entity_in_its_own_domain(ha):
    opts = replace(OPTS, actions=(ActionOpt("switch.eve_plug_1", "Backyard"), ActionOpt("cook", None)))
    actions = Actions(opts, ha.client, StubBridge(), FakeClose())
    for on, service in ((True, "turn_on"), (False, "turn_off")):
        r = await actions.handle({"action": "light.set", "id": 9, "entity": "switch.eve_plug_1", "on": on})
        assert r == {"type": "result", "id": 9, "ok": True}
        assert (ha.calls[-1]["domain"], ha.calls[-1]["service"]) == ("switch", service)
        assert ha.calls[-1]["target"] == {"entity_id": "switch.eve_plug_1"}


async def test_vacuum_set_starts_and_sends_home(ha):
    opts = replace(OPTS, actions=(ActionOpt("vacuum.ron", None), ActionOpt("switch.eve_plug_1", "Backyard")))
    actions = Actions(opts, ha.client, StubBridge(), FakeClose())
    for on, service in ((True, "start"), (False, "return_to_base")):
        r = await actions.handle({"action": "vacuum.set", "id": 3, "entity": "vacuum.ron", "on": on})
        assert r == {"type": "result", "id": 3, "ok": True}
        assert (ha.calls[-1]["domain"], ha.calls[-1]["service"]) == ("vacuum", service)
        assert ha.calls[-1]["target"] == {"entity_id": "vacuum.ron"}
    calls = len(ha.calls)
    # Only a vacuum button's own vacuum, and never through light.set.
    for msg in ({"action": "vacuum.set", "entity": "vacuum.other", "on": True},
                {"action": "vacuum.set", "entity": "switch.eve_plug_1", "on": True},
                {"action": "light.set", "entity": "vacuum.ron", "on": True}):
        assert (await actions.handle(msg))["error"] == "not allowed"
    assert (await actions.handle({"action": "vacuum.set", "entity": "vacuum.ron", "on": "yes"}))["error"] == "bad request"
    assert len(ha.calls) == calls


async def test_rejects_unconfigured_entity(ha):
    climate(ha, "heat", temperature=68)
    actions, _, _ = make(ha)
    r1 = await actions.handle({"action": "light.set", "id": 1, "entity": "light.garage", "on": True})
    r2 = await actions.handle(climate_msg(entity="climate.other"))
    assert r1 == {"type": "result", "id": 1, "ok": False, "error": "not allowed"}
    assert r2["error"] == "not allowed"
    assert ha.calls == []


async def test_unknown_action(ha):
    actions, _, _ = make(ha)
    for msg in ({"id": 1}, {"id": 1, "action": "cover.open"}, {"id": 1, "action": 5}):
        assert (await actions.handle(msg))["error"] == "unknown action"


@pytest.mark.parametrize("msg", [
    {"action": "light.set", "entity": "light.porch", "on": "yes"},
    {"action": "light.set", "entity": "light.porch"},
    {"action": "light.set", "entity": 5, "on": True},
    {"action": "climate.set", "entity": CLIMATE, "target": "heat", "value": True},
    {"action": "climate.set", "entity": CLIMATE, "target": "heat", "value": "69"},
    {"action": "climate.set", "entity": CLIMATE, "target": "warm", "value": 69},
    {"action": "todo.complete", "task": 12},
])
async def test_bad_request(ha, msg):
    actions, _, td = make(ha)
    r = await actions.handle({"id": 3, **msg})
    assert r == {"type": "result", "id": 3, "ok": False, "error": "bad request"}
    assert ha.calls == [] and td.closed == []


async def test_todo_complete_closes_and_refreshes(ha):
    actions, bridge, td = make(ha)
    r = await actions.handle({"action": "todo.complete", "id": 9, "task": "a1"})
    assert r == {"type": "result", "id": 9, "ok": True}
    assert td.closed == ["a1"]
    await asyncio.gather(*actions._refreshes)
    assert bridge.refreshes == 1


async def test_todo_unknown_id_rejected(ha):
    actions, bridge, td = make(ha)
    r = await actions.handle({"action": "todo.complete", "id": 9, "task": "zzz"})
    assert r["error"] == "not allowed"
    assert td.closed == [] and bridge.refreshes == 0


async def test_todo_no_contract_rejected(ha):
    bridge = StubBridge()
    bridge.contract = None
    actions, _, td = make(ha, bridge=bridge)
    assert (await actions.handle({"action": "todo.complete", "task": "a1"}))["error"] == "not allowed"


async def test_todo_not_configured(ha):
    actions = Actions(OPTS, ha.client, StubBridge(), None)
    r = await actions.handle({"action": "todo.complete", "task": "a1"})
    assert r["error"] == "Todoist not configured"


async def test_todoist_error_reported(ha):
    for err, text in ((TodoistError(404), "Todoist: 404"), (TodoistError(None), "Todoist: unreachable")):
        actions, bridge, _ = make(ha, todoist=FakeClose(err))
        r = await actions.handle({"action": "todo.complete", "task": "a1"})
        assert r["error"] == text
        assert bridge.refreshes == 0


async def test_todo_with_real_todoist_client(ha):
    async with FakeTodoist() as fake:
        td = Todoist("tok", base=fake.base)
        try:
            actions, bridge, _ = make(ha, todoist=td)
            assert (await actions.handle({"action": "todo.complete", "task": "a1"}))["ok"] is True
            assert ("POST", "/tasks/a1/close") == fake.requests[0][:2]
            fake.status = 500
            r = await actions.handle({"action": "todo.complete", "task": "a1"})
            assert r["error"] == "Todoist: 500"
        finally:
            await td.aclose()


async def test_ha_error_reported(ha):
    ha.errors[("light", "turn_on")] = {"code": "x", "message": "Entity not found"}
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "light.set", "id": 4, "entity": "light.porch", "on": True})
    assert r == {"type": "result", "id": 4, "ok": False, "error": "Home Assistant: Entity not found"}


async def test_timeout(ha):
    class Slow(FakeClose):
        async def close(self, task_id):
            await asyncio.sleep(10)

    actions, _, _ = make(ha, todoist=Slow(), timeout=0.05)
    r = await actions.handle({"action": "todo.complete", "id": 2, "task": "a1"})
    assert r == {"type": "result", "id": 2, "ok": False, "error": "timed out"}


async def test_slow_refresh_does_not_delay_or_fail_reply(ha):
    class SlowBridge(StubBridge):
        async def refresh_todoist(self):
            self.started = True
            await asyncio.sleep(0.3)
            self.refreshes += 1

    bridge = SlowBridge()
    actions, _, td = make(ha, bridge=bridge, timeout=0.05)
    r = await asyncio.wait_for(actions.handle({"action": "todo.complete", "id": 2, "task": "a1"}), 0.2)
    assert r == {"type": "result", "id": 2, "ok": True}
    assert td.closed == ["a1"]
    await asyncio.wait_for(asyncio.gather(*actions._refreshes), 2)
    assert bridge.refreshes == 1


async def test_refresh_failure_logged_not_reported(ha, caplog):
    class BadBridge(StubBridge):
        async def refresh_todoist(self):
            raise RuntimeError("fetch down")

    actions, _, _ = make(ha, bridge=BadBridge())
    with caplog.at_level(logging.WARNING):
        r = await actions.handle({"action": "todo.complete", "task": "a1"})
        await asyncio.gather(*actions._refreshes, return_exceptions=True)
        await asyncio.sleep(0)
    assert r["ok"] is True
    assert any("refresh" in rec.getMessage() and rec.levelno == logging.WARNING for rec in caplog.records)


async def test_internal_error_logged(ha, caplog):
    class Boom(FakeClose):
        async def close(self, task_id):
            raise RuntimeError("secret-token-xyz")

    actions, _, _ = make(ha, todoist=Boom())
    with caplog.at_level(logging.INFO):
        r = await actions.handle({"action": "todo.complete", "id": 2, "task": "a1"})
    assert r == {"type": "result", "id": 2, "ok": False, "error": "internal error"}
    assert any(rec.exc_info for rec in caplog.records)


async def test_logs_action_line(ha, caplog):
    actions, _, _ = make(ha)
    with caplog.at_level(logging.INFO):
        await actions.handle({"action": "light.set", "entity": "light.porch", "on": True})
        await actions.handle({"action": "light.set", "entity": "light.nope", "on": True})
    msgs = [r.getMessage() for r in caplog.records]
    assert "action light.set light.porch ok" in msgs
    assert "action light.set light.nope error: not allowed" in msgs


async def test_logs_the_home_assistant_error(ha, caplog):
    ha.errors[("light", "turn_on")] = {"code": "x", "message": "Entity not found"}
    actions, _, _ = make(ha)
    with caplog.at_level(logging.INFO):
        await actions.handle({"action": "light.set", "entity": "light.porch", "on": True})
    assert "action light.set light.porch error: Home Assistant: Entity not found" in \
        [r.getMessage() for r in caplog.records]


async def test_live_end_to_end(ha):
    actions, _, _ = make(ha)
    client = TestClient(TestServer(make_app(StubBridge(), OPTS, actions=actions)))
    await client.start_server()
    try:
        headers = {"Authorization": f"Bearer {OPTS.dashboard_token}"}
        async with client.ws_connect("/live", headers=headers) as ws:
            await ws.send_json({"type": "action", "id": 8, "action": "light.set",
                                "entity": "light.porch", "on": True})
            while True:
                msg = await asyncio.wait_for(ws.receive_json(), 5)
                if msg.get("type") == "result":
                    break
        assert msg == {"type": "result", "id": 8, "ok": True}
        assert ha.calls[-1]["service"] == "turn_on"
    finally:
        await client.close()


TIMER = "timer_list.kitchen"
PLAYER = "media_player.den"


@pytest.mark.parametrize("action,service,extra", [
    ("timer.dismiss", "remove_timer", {}),
    ("timer.cancel", "cancel_timer", {}),
    ("timer.pause", "pause_timer", {}),
    ("timer.resume", "unpause_timer", {}),
])
async def test_timer_action_calls_service(ha, action, service, extra):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": action, "id": 5, "entity": TIMER, "timer": "01J"})
    assert r == {"type": "result", "id": 5, "ok": True}
    call = ha.calls[-1]
    assert (call["domain"], call["service"]) == ("timer_list", service)
    assert call["service_data"] == {"timer_id": "01J", **extra}
    assert call["target"] == {"entity_id": TIMER}


async def test_timer_add_is_no_longer_an_action(ha):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "timer.add", "id": 5, "entity": TIMER, "timer": "01J"})
    assert r == {"type": "result", "id": 5, "ok": False, "error": "unknown action"}


@pytest.mark.parametrize("action,service", [
    ("media.play_pause", "media_play_pause"),
    ("media.next", "media_next_track"),
    ("media.previous", "media_previous_track"),
    ("media.volume_down", "volume_down"),
    ("media.volume_up", "volume_up"),
])
async def test_media_action_calls_service(ha, action, service):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": action, "id": 4, "entity": PLAYER})
    assert r == {"type": "result", "id": 4, "ok": True}
    call = ha.calls[-1]
    assert (call["domain"], call["service"]) == ("media_player", service)
    assert call["target"] == {"entity_id": PLAYER}


async def test_timer_action_on_an_unknown_list_is_refused(ha):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "timer.dismiss", "id": 1, "entity": "timer_list.other", "timer": "t"})
    assert r["error"] == "not allowed" and ha.calls == []


async def test_volume_action_rejects_unwatched_player(ha):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "media.volume_up", "id": 1, "entity": "media_player.excluded"})
    assert r["error"] == "not allowed" and ha.calls == []


async def test_media_action_on_an_excluded_player_is_refused(ha):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "media.next", "id": 1, "entity": "media_player.excluded"})
    assert r["error"] == "not allowed" and ha.calls == []


@pytest.mark.parametrize("timer", [None, 7, ""])
async def test_timer_action_without_an_id_is_a_bad_request(ha, timer):
    actions, _, _ = make(ha)
    msg = {"action": "timer.cancel", "id": 1, "entity": TIMER}
    if timer is not None:
        msg["timer"] = timer
    r = await actions.handle(msg)
    assert r["error"] == "bad request" and ha.calls == []


# --- cooking -----------------------------------------------------------------

TODAY = date(2026, 11, 26)


class StubMealie:
    def __init__(self, recipes=None, error=None):
        self.recipes_by_id = recipes or {
            "a": recipe("a", "Apple pie"),
            "b": recipe("b", "Bread", steps=(Step("Bake 30 min, rest 1 hour.",
                                                 (Duration(5, 11, 1800), Duration(18, 24, 3600))),
                                            Step("Slice.", ()))),
            "p": recipe("p", "Pasta"),
        }
        self.error = error
        self.calls = []

    async def recipes(self):
        self.calls.append(("recipes",))
        return [RecipeSummary("a", "Apple pie", ("Dessert",)), RecipeSummary("b", "Bread", ())]

    async def planned(self, day):
        self.calls.append(("planned", day))
        return [PlanEntry("p", "Pasta", "dinner")]

    async def recipe(self, rid):
        self.calls.append(("recipe", rid))
        if self.error:
            raise self.error
        return self.recipes_by_id[rid]


class CookingBridge(StubBridge):
    def __init__(self, tmp_path, mealie="stub"):
        super().__init__()
        self.now = T
        clock = lambda: self.now  # noqa: E731
        self.cooking = Cooking(tmp_path / "cooking.json", clock)
        self.announced = []
        self.kitchen = KitchenTimers(tmp_path / "kitchen-timers.json", clock,
                                     self._announce, lambda: None)
        self.mealie = StubMealie() if mealie == "stub" else mealie
        self.rebuilds = 0

    async def _announce(self, text):
        self.announced.append(text)

    async def ensure_mealie(self):
        return self.mealie

    def today(self):
        return TODAY

    def rebuild(self):
        self.rebuilds += 1


def cook(ha, tmp_path, opts=OPTS, **kw):
    bridge = CookingBridge(tmp_path, **kw)
    return Actions(opts, ha.client, bridge, FakeClose()), bridge


async def _open(actions, rid="b"):
    assert (await actions.handle({"action": "cooking.picker", "id": 1}))["ok"]
    assert (await actions.handle({"action": "cooking.open", "id": 2, "recipe": rid}))["ok"]


async def test_cooking_picker_fetches_today_and_shows(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r == {"type": "result", "id": 3, "ok": True}
    assert bridge.cooking.view == "picker"
    assert [p.id for p in bridge.cooking.planned] == ["p"]
    assert [s.id for s in bridge.cooking.summaries] == ["a", "b"]
    assert ("planned", TODAY) in bridge.mealie.calls
    assert bridge.rebuilds == 1


async def test_cooking_picker_without_mealie_refused(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path, mealie=None)
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r == {"type": "result", "id": 3, "ok": False, "error": "Mealie not set up"}
    assert bridge.cooking.view is None and bridge.rebuilds == 0


async def test_cooking_open_fetches_then_opens(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions, "a")
    assert bridge.mealie.calls[-1] == ("recipe", "a")
    assert bridge.cooking.view == "recipe" and bridge.cooking.recipe.id == "a"
    assert bridge.rebuilds == 2


async def test_cooking_open_allows_planned_and_recent(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions, "p")                              # from today's plan
    await actions.handle({"action": "cooking.close", "id": 3})
    bridge.cooking.summaries, bridge.cooking.planned = [], []
    r = await actions.handle({"action": "cooking.open", "id": 4, "recipe": "p"})   # from the recent list
    assert r["ok"] and bridge.cooking.recipe.id == "p"


@pytest.mark.parametrize("rid", ["zzz", None, 7])
async def test_cooking_open_unknown_refused(ha, tmp_path, rid):
    actions, bridge = cook(ha, tmp_path)
    await actions.handle({"action": "cooking.picker", "id": 1})
    calls = list(bridge.mealie.calls)
    r = await actions.handle({"action": "cooking.open", "id": 2, "recipe": rid})
    assert r["error"] == ("not allowed" if rid == "zzz" else "bad request")
    assert bridge.mealie.calls == calls and bridge.cooking.view == "picker"


async def test_cooking_picker_survives_a_failing_plan(ha, tmp_path, caplog):
    class NoPlan(StubMealie):
        async def planned(self, day):
            raise HAError("no mealplan service")

    actions, bridge = cook(ha, tmp_path, mealie=NoPlan())
    with caplog.at_level(logging.WARNING):
        r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r["ok"]
    assert bridge.cooking.view == "picker" and bridge.cooking.planned == []
    assert [s.id for s in bridge.cooking.summaries] == ["a", "b"]
    assert any("meal plan" in rec.getMessage() and rec.levelno == logging.WARNING for rec in caplog.records)


class SlowMealie(StubMealie):
    async def recipes(self):
        await asyncio.sleep(0.2)            # a Mealie waking up from idle
        return await super().recipes()


async def test_cooking_actions_get_the_longer_timeout(ha, tmp_path):
    bridge = CookingBridge(tmp_path, mealie=SlowMealie())
    actions = Actions(OPTS, ha.client, bridge, FakeClose(), timeout=0.05, cooking_timeout=2)
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r == {"type": "result", "id": 3, "ok": True}
    assert bridge.cooking.view == "picker"


async def test_cooking_actions_still_time_out(ha, tmp_path):
    bridge = CookingBridge(tmp_path, mealie=SlowMealie())
    actions = Actions(OPTS, ha.client, bridge, FakeClose(), timeout=2, cooking_timeout=0.05)
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r == {"type": "result", "id": 3, "ok": False, "error": "timed out"}


async def test_cooking_picker_fails_when_the_recipes_do(ha, tmp_path):
    class NoRecipes(StubMealie):
        async def recipes(self):
            raise HAError("mealie down")

    actions, bridge = cook(ha, tmp_path, mealie=NoRecipes())
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r["error"] == "Home Assistant: mealie down"
    assert bridge.cooking.view is None


class GatedMealie(StubMealie):
    """recipe(rid) waits for gates[rid] when there is one, so other actions can land meanwhile."""

    def __init__(self, *gated):
        super().__init__()
        self.gates = {rid: asyncio.Event() for rid in gated}

    async def recipe(self, rid):
        if rid in self.gates:
            await self.gates[rid].wait()
        return await super().recipe(rid)


async def test_cooking_open_closed_while_fetching_stays_closed(ha, tmp_path):
    mealie = GatedMealie("a")
    actions, bridge = cook(ha, tmp_path, mealie=mealie)
    await actions.handle({"action": "cooking.picker", "id": 1})
    opening = asyncio.create_task(actions.handle({"action": "cooking.open", "id": 2, "recipe": "a"}))
    await asyncio.sleep(0)
    assert (await actions.handle({"action": "cooking.close", "id": 3}))["ok"]
    mealie.gates["a"].set()
    assert (await opening) == {"type": "result", "id": 2, "ok": True}
    assert bridge.cooking.view is None and bridge.cooking.recipe is None
    assert bridge.cooking.recent == []


async def test_cooking_open_superseded_while_fetching(ha, tmp_path):
    mealie = GatedMealie("a")
    actions, bridge = cook(ha, tmp_path, mealie=mealie)
    await actions.handle({"action": "cooking.picker", "id": 1})
    slow = asyncio.create_task(actions.handle({"action": "cooking.open", "id": 2, "recipe": "a"}))
    await asyncio.sleep(0)
    assert (await actions.handle({"action": "cooking.open", "id": 3, "recipe": "b"}))["ok"]
    mealie.gates["a"].set()
    assert (await slow)["ok"]
    assert bridge.cooking.view == "recipe" and bridge.cooking.recipe.id == "b"


async def test_cooking_open_failure_keeps_the_picker(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path, mealie=StubMealie(error=HAError("mealie down")))
    await actions.handle({"action": "cooking.picker", "id": 1})
    r = await actions.handle({"action": "cooking.open", "id": 2, "recipe": "a"})
    assert r["error"] == "Home Assistant: mealie down"
    assert bridge.cooking.view == "picker" and bridge.rebuilds == 1


async def test_cooking_close(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions)
    r = await actions.handle({"action": "cooking.close", "id": 5})
    assert r["ok"] and bridge.cooking.view is None and bridge.rebuilds == 3


async def test_cooking_cross(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions)
    r = await actions.handle({"action": "cooking.cross", "id": 5, "ingredient": "i1", "crossed": True})
    assert r["ok"] and bridge.cooking.crossed == {"i1"}
    await actions.handle({"action": "cooking.cross", "id": 6, "ingredient": "i1", "crossed": False})
    assert bridge.cooking.crossed == set()


@pytest.mark.parametrize("fields,error", [
    ({"ingredient": "nope", "crossed": True}, "not allowed"),
    ({"ingredient": "i1", "crossed": 1}, "bad request"),
    ({"ingredient": 3, "crossed": True}, "bad request"),
])
async def test_cooking_cross_refused(ha, tmp_path, fields, error):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions)
    r = await actions.handle({"action": "cooking.cross", "id": 5, **fields})
    assert r["error"] == error and bridge.cooking.crossed == set()


async def test_cooking_shop_without_list_refused(ha, tmp_path):
    actions, _ = cook(ha, tmp_path, opts=replace(OPTS, shopping_list=None))
    await _open(actions)
    r = await actions.handle({"action": "cooking.shop", "id": 5, "ingredient": "i1"})
    assert r["error"] == "No shopping list" and ha.calls == []


@pytest.mark.parametrize("ingredient,item", [("i1", "2 onions"), ("i2", "salt")])
async def test_cooking_shop_adds_to_the_list(ha, tmp_path, ingredient, item):
    actions, _ = cook(ha, tmp_path, opts=replace(OPTS, shopping_list="todo.shopping"))
    await _open(actions)
    r = await actions.handle({"action": "cooking.shop", "id": 5, "ingredient": ingredient})
    assert r["ok"]
    call = ha.calls[-1]
    assert (call["domain"], call["service"]) == ("todo", "add_item")
    assert call["service_data"] == {"item": item}
    assert call["target"] == {"entity_id": "todo.shopping"}


async def test_cooking_shop_unknown_ingredient_refused(ha, tmp_path):
    actions, _ = cook(ha, tmp_path, opts=replace(OPTS, shopping_list="todo.shopping"))
    await _open(actions)
    r = await actions.handle({"action": "cooking.shop", "id": 5, "ingredient": "nope"})
    assert r["error"] == "not allowed" and ha.calls == []


async def test_cooking_timer_starts_a_kitchen_timer_once(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions, "b")
    r = await actions.handle({"action": "cooking.timer", "id": 5, "step": 0, "duration": 1,
                              "seconds": 5})
    assert r["ok"]
    [timer] = bridge.kitchen.view().values()
    assert timer["name"] == "Step 1" and timer["status"] == "active"
    assert timer["finishes_at"] == (T + timedelta(hours=1)).isoformat()   # its seconds, not the app's
    assert bridge.kitchen.running_keys() == {"b:0"}
    again = await actions.handle({"action": "cooking.timer", "id": 6, "step": 0, "duration": 1})
    assert again["ok"] and len(bridge.kitchen.view()) == 1


@pytest.mark.parametrize("step,duration,error", [
    (1, 0, "not allowed"),       # step 2 has no durations
    (2, 0, "not allowed"),
    (-1, 0, "not allowed"),
    (0, -1, "not allowed"),
    (0, 2, "not allowed"),
    (True, 0, "bad request"),
    (0, "1", "bad request"),
])
async def test_cooking_timer_bad_indexes_refused(ha, tmp_path, step, duration, error):
    actions, bridge = cook(ha, tmp_path)
    await _open(actions, "b")
    r = await actions.handle({"action": "cooking.timer", "id": 5, "step": step, "duration": duration})
    assert r["error"] == error and bridge.kitchen.view() == {}


async def test_cooking_timer_without_an_open_recipe_refused(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    r = await actions.handle({"action": "cooking.timer", "id": 5, "step": 0, "duration": 0})
    assert r["error"] == "not allowed" and bridge.kitchen.view() == {}


async def test_kitchen_timer_actions_route_to_add_on(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path)
    tid = bridge.kitchen.start("Step 1", 600, "b:0")

    async def act(action, timer=tid):
        return await actions.handle({"action": action, "id": 9, "entity": KITCHEN, "timer": timer})

    assert (await act("timer.pause"))["ok"]
    assert bridge.kitchen.view()[tid]["status"] == "paused"
    assert (await act("timer.resume"))["ok"]
    assert bridge.kitchen.view()[tid]["status"] == "active"
    assert (await act("timer.cancel"))["ok"]
    assert bridge.kitchen.view() == {}
    assert (await act("timer.dismiss"))["error"] == "not allowed"      # gone
    assert (await act("timer.pause", "k99"))["error"] == "not allowed"
    assert ha.calls == []


async def test_kitchen_timer_actions_refused_without_kitchen_timers(ha):
    actions, _, _ = make(ha)
    r = await actions.handle({"action": "timer.pause", "id": 9, "entity": KITCHEN, "timer": "k1"})
    assert r["error"] == "not allowed" and ha.calls == []


async def test_every_cooking_action_touches(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path, opts=replace(OPTS, shopping_list="todo.shopping"))
    await _open(actions, "b")
    for msg in ({"action": "cooking.cross", "ingredient": "i1", "crossed": True},
                {"action": "cooking.shop", "ingredient": "i1"},
                {"action": "cooking.timer", "step": 0, "duration": 0},
                {"action": "cooking.cross", "ingredient": "nope", "crossed": True},   # refused, still a tap
                {"action": "cooking.picker"}):
        bridge.now += timedelta(minutes=5)
        await actions.handle({"id": 1, **msg})
        assert bridge.cooking.last_touch == bridge.now, msg


async def test_cooking_picker_asks_the_bridge_to_find_mealie(ha, tmp_path):
    actions, bridge = cook(ha, tmp_path, mealie=None)

    async def found_late():
        bridge.mealie = StubMealie()
        return bridge.mealie

    bridge.ensure_mealie = found_late
    r = await actions.handle({"action": "cooking.picker", "id": 3})
    assert r["ok"] and bridge.cooking.view == "picker"

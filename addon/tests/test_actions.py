"""Actions: allowlisted set-points, lights and to-do completions."""

import asyncio
import logging
from dataclasses import replace
from datetime import datetime, timezone
from pathlib import Path

import aiohttp
import pytest
from aiohttp.test_utils import TestClient, TestServer
from fakeha import FakeHA
from faketodoist import FakeTodoist

from inkdash_bridge.actions import Actions
from inkdash_bridge.ha import HAClient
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
    assert "action light.set light.nope error" in msgs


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

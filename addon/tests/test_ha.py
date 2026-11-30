import asyncio
import logging
import os
import sys
from datetime import datetime, timezone
from pathlib import Path

import pytest
from fakeha import TOKEN, FakeHA

from inkdash_bridge.ha import (
    NOTIFICATIONS,
    TIMER_LISTS,
    HAClient,
    HAError,
    apply_compressed,
    apply_notifications,
    apply_timer_list,
    ws_url,
)
from inkdash_bridge.model import EntityState

ROOT = Path(__file__).resolve().parent.parent

PORCH = {"state": "off", "attributes": {"friendly_name": "Porch"}, "last_changed": 1_700_000_000.0}


def utc(epoch: float) -> datetime:
    return datetime.fromtimestamp(epoch, tz=timezone.utc)


@pytest.fixture
async def ha():
    async with FakeHA() as fake:
        yield fake


class Harness:
    """Runs HAClient.run() in a task and records on_change calls."""

    def __init__(self, fake: FakeHA, entity_ids: list[str], timer_lists: list[str] = (), **kwargs) -> None:
        self.timer_lists = list(timer_lists)
        kwargs.setdefault("backoff", (0.05, 0.2))
        self.client = HAClient(fake.url, TOKEN, **kwargs)
        self.entity_ids = entity_ids
        self.changes: list[set[str]] = []
        self._seen = asyncio.Event()
        self.task: asyncio.Task | None = None

    def on_change(self, ids: set[str]) -> None:
        self.changes.append(ids)
        self._seen.set()

    async def next_change(self) -> set[str]:
        async with asyncio.timeout(5):
            await self._seen.wait()
        self._seen.clear()
        return self.changes[-1]

    async def __aenter__(self) -> "Harness":
        self.task = asyncio.create_task(self.client.run(self.entity_ids, self.on_change, self.timer_lists))
        async with asyncio.timeout(5):
            await self.client.connected.wait()
        return self

    async def __aexit__(self, *exc: object) -> None:
        assert self.task is not None
        self.task.cancel()
        await asyncio.gather(self.task, return_exceptions=True)


def test_ws_url():
    assert ws_url("http://h:8123") == "ws://h:8123/api/websocket"
    assert ws_url("https://h/") == "wss://h/api/websocket"
    assert ws_url("ws://h:1/api/websocket") == "ws://h:1/api/websocket"


async def test_auth_and_initial_states(ha):
    ha.states["light.porch"] = dict(PORCH)
    async with Harness(ha, ["light.porch"]) as h:
        await h.next_change()
        assert h.client.states["light.porch"].state == "off"
        assert h.client.states["light.porch"].attributes["friendly_name"] == "Porch"
        assert h.client.states["light.porch"].last_changed == utc(1_700_000_000.0)
        assert h.changes == [{"light.porch"}]
    assert ha.subscribe_count == 1


async def test_bad_token_raises(ha):
    client = HAClient(ha.url, "wrong", backoff=(0.01, 0.01))
    with pytest.raises(HAError, match="auth_invalid"):
        async with asyncio.timeout(5):
            await client.run(["light.porch"], lambda ids: None)
    assert ha.subscribe_count == 0


async def test_change_event_updates_state_and_calls_back(ha):
    ha.states["light.porch"] = dict(PORCH)
    async with Harness(ha, ["light.porch"]) as h:
        await h.next_change()  # initial "a"
        await ha.set_state("light.porch", "on", {"brightness": 200})
        assert await h.next_change() == {"light.porch"}
        st = h.client.states["light.porch"]
        assert st.state == "on"
        assert st.attributes == {"friendly_name": "Porch", "brightness": 200}
        await ha.remove_state("light.porch")
        assert await h.next_change() == {"light.porch"}
        assert "light.porch" not in h.client.states


def test_apply_compressed():
    states: dict[str, EntityState] = {}
    changed = apply_compressed(
        states,
        {
            "a": {
                "light.a": {"s": "off", "a": {"x": 1, "y": 2}, "lc": 100.0},
                "light.b": {"s": "on", "a": {}, "lc": 100.0, "lu": 150.0},
            }
        },
    )
    assert changed == {"light.a", "light.b"}
    assert states["light.a"].last_changed == utc(100.0)
    assert states["light.a"].last_updated == utc(100.0)  # lu absent -> lc
    assert states["light.b"].last_updated == utc(150.0)

    changed = apply_compressed(
        states, {"c": {"light.a": {"+": {"s": "on", "lc": 200.0, "lu": 200.0, "a": {"z": 3}}, "-": {"a": ["x"]}}}}
    )
    assert changed == {"light.a"}
    a = states["light.a"]
    assert a.state == "on"
    assert dict(a.attributes) == {"y": 2, "z": 3}
    assert a.last_changed == utc(200.0)
    assert a.last_updated == utc(200.0)

    # "+" without lc keeps last_changed; lu updates last_updated
    apply_compressed(states, {"c": {"light.a": {"+": {"lu": 300.0, "a": {"y": 9}}}}})
    assert states["light.a"].last_changed == utc(200.0)
    assert states["light.a"].last_updated == utc(300.0)
    assert states["light.a"].attributes["y"] == 9
    # ... and without lu keeps the old last_updated
    apply_compressed(states, {"c": {"light.a": {"+": {"s": "off"}}}})
    assert states["light.a"].last_updated == utc(300.0)

    # "c" for an entity we don't know is ignored
    assert apply_compressed(states, {"c": {"light.zzz": {"+": {"s": "on"}}}}) == set()
    assert "light.zzz" not in states

    changed = apply_compressed(states, {"r": ["light.b", "light.nope"]})
    assert changed == {"light.b"}
    assert set(states) == {"light.a"}


async def test_call_service_with_response(ha):
    ha.responses[("calendar", "get_events")] = {"calendar.family": {"events": [{"summary": "Dentist"}]}}
    async with Harness(ha, []) as h:
        result = await h.client.call_service(
            "calendar",
            "get_events",
            {"duration": {"days": 1}},
            target={"entity_id": "calendar.family"},
            return_response=True,
        )
    assert result == {"calendar.family": {"events": [{"summary": "Dentist"}]}}
    call = ha.calls[0]
    assert call["target"] == {"entity_id": "calendar.family"}
    assert call["service_data"] == {"duration": {"days": 1}}
    assert call["return_response"] is True


async def test_call_service_without_response_returns_none(ha):
    async with Harness(ha, []) as h:
        assert await h.client.call_service("light", "turn_on", target={"entity_id": "light.porch"}) is None
    assert ha.calls[0]["return_response"] is False


async def test_call_service_error(ha):
    ha.errors[("ai_task", "generate_data")] = {"code": "home_assistant_error", "message": "model exploded"}
    async with Harness(ha, []) as h:
        with pytest.raises(HAError, match="model exploded"):
            await h.client.call_service("ai_task", "generate_data", {}, return_response=True)


async def test_get_config_and_states(ha):
    ha.states["light.porch"] = dict(PORCH)
    async with Harness(ha, []) as h:
        assert (await h.client.get_config())["time_zone"] == "America/Los_Angeles"
        listed = await h.client.get_states()
        assert listed[0]["entity_id"] == "light.porch"
        assert EntityState.from_ha(listed[0]).state == "off"


async def test_device_names(ha):
    ha.entity_registry = [
        {"entity_id": "sensor.printer_print_status", "device_id": "d1"},
        {"entity_id": "vacuum.ron", "device_id": "d2"},
        {"entity_id": "sensor.loose", "device_id": None},
    ]
    ha.device_registry = [
        {"id": "d1", "name": "Bambu Lab P1S", "name_by_user": None},
        {"id": "d2", "name": "Roomba j7", "name_by_user": "Ron"},
    ]
    async with Harness(ha, []) as h:
        assert (await h.client.device_registry())[0] == {
            "sensor.printer_print_status": "Bambu Lab P1S", "vacuum.ron": "Ron"}


async def test_registry_gives_names_and_platforms_from_one_read(ha):
    ha.entity_registry = [
        {"entity_id": "media_player.spotify_dan", "device_id": None, "platform": "spotify"},
        {"entity_id": "vacuum.ron", "device_id": "d2", "platform": "roomba"},
    ]
    ha.device_registry = [{"id": "d2", "name": "Roomba j7", "name_by_user": "Ron"}]
    async with Harness(ha, []) as h:
        names, platforms = await h.client.device_registry()
        assert names == {"vacuum.ron": "Ron"}
        assert platforms == {"media_player.spotify_dan": "spotify", "vacuum.ron": "roomba"}


async def test_device_registry_unavailable_is_an_error(ha):
    ha.registries_supported = False
    async with Harness(ha, []) as h:
        with pytest.raises(HAError):
            await h.client.device_registry()


async def test_reconnect_resubscribes(ha):
    ha.states["light.porch"] = dict(PORCH)
    async with Harness(ha, ["light.porch"]) as h:
        await h.next_change()
        await ha.drop()
        async with asyncio.timeout(5):
            while h.client.connected.is_set():
                await asyncio.sleep(0)
        assert h.client.states["light.porch"].state == "off"  # kept in the gap
        assert await h.next_change() == {"light.porch"}  # new initial event
        assert h.client.connected.is_set()
        assert ha.subscribe_count == 2
        assert h.client.states["light.porch"].state == "off"
        await ha.set_state("light.porch", "on")
        await h.next_change()
        assert h.client.states["light.porch"].state == "on"


async def test_command_waits_for_reconnect(ha):
    async with Harness(ha, []) as h:
        await ha.drop()
        async with asyncio.timeout(5):
            while h.client.connected.is_set():
                await asyncio.sleep(0)
        assert (await h.client.get_config(), ha.subscribe_count)[0]["time_zone"]
        assert ha.subscribe_count == 2


async def test_ping(ha):
    async with Harness(ha, [], ping_interval=0.05):
        async with asyncio.timeout(5):
            while ha.pings < 2:
                await asyncio.sleep(0.01)


async def test_inventory_output(ha):
    ha.states["light.porch"] = dict(PORCH)
    ha.states["light.attic"] = {"state": "on", "attributes": {}, "last_changed": 1.0}
    ha.states["sensor.t"] = {"state": "21.5", "attributes": {"friendly_name": "Temp"}, "last_changed": 1.0}
    ha.states["switch.ignored"] = {"state": "on", "attributes": {}, "last_changed": 1.0}
    proc = await asyncio.create_subprocess_exec(
        sys.executable, "-m", "inkdash_bridge", "inventory", "--ha-url", ha.url,
        env={**os.environ, "HA_TOKEN": TOKEN}, cwd=ROOT,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
    )
    out, err = await asyncio.wait_for(proc.communicate(), 20)
    assert proc.returncode == 0, err
    lines = out.decode().splitlines()
    assert 'light.porch  off  "Porch"' in lines
    assert 'light.attic  on  ""' in lines
    assert lines.index("light") < lines.index('light.attic  on  ""') < lines.index('light.porch  off  "Porch"')
    assert lines.index("light") < lines.index("sensor")
    assert 'sensor.t  21.5  "Temp"' in lines
    assert "switch.ignored" not in out.decode()
    assert TOKEN not in out.decode() + err.decode()


async def test_inventory_requires_token(ha):
    env = {k: v for k, v in os.environ.items() if k != "HA_TOKEN"}
    proc = await asyncio.create_subprocess_exec(
        sys.executable, "-m", "inkdash_bridge", "inventory", "--ha-url", ha.url,
        env=env, cwd=ROOT, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
    )
    _, err = await asyncio.wait_for(proc.communicate(), 20)
    assert proc.returncode != 0
    assert b"HA_TOKEN" in err


async def _connected_within(h: Harness, seconds: float = 5) -> None:
    async with asyncio.timeout(seconds):
        await h.client.connected.wait()


async def test_drop_before_subscribe_result_reconnects(ha):
    ha.states["light.porch"] = dict(PORCH)
    ha.drop_subscribes = 1
    async with Harness(ha, ["light.porch"]) as h:
        await h.next_change()
        assert ha.subscribe_count == 2
        assert h.client.states["light.porch"].state == "off"


async def test_unanswered_subscribe_times_out_and_reconnects(ha):
    ha.silent_subscribes = 1
    async with Harness(ha, [], handshake_timeout=0.1) as h:
        assert ha.subscribe_count == 2
        assert h.client.connected.is_set()


async def test_rejected_subscribe_is_retried_not_connected(ha):
    ha.subscribe_error = {"code": "not_ready", "message": "starting up"}
    client = HAClient(ha.url, TOKEN, backoff=(0.02, 0.05))
    task = asyncio.create_task(client.run([], lambda ids: None))
    try:
        async with asyncio.timeout(5):
            while ha.subscribe_count < 3:
                await asyncio.sleep(0.01)
        assert not client.connected.is_set()
        ha.subscribe_error = None
        async with asyncio.timeout(5):
            await client.connected.wait()
    finally:
        task.cancel()
        await asyncio.gather(task, return_exceptions=True)


async def test_unexpected_error_in_connection_is_logged_and_retried(ha, caplog):
    client = HAClient(ha.url, TOKEN, backoff=(0.01, 0.02))
    real = client._connection
    calls = []

    async def flaky(session, ids, on_connected):
        calls.append(1)
        if len(calls) == 1:
            raise ValueError("unexpected")
        await real(session, ids, on_connected)

    client._connection = flaky
    task = asyncio.create_task(client.run([], lambda ids: None))
    try:
        async with asyncio.timeout(5):
            await client.connected.wait()
        assert len(calls) == 2
        assert any(r.exc_info and r.exc_info[0] is ValueError for r in caplog.records)
    finally:
        task.cancel()
        await asyncio.gather(task, return_exceptions=True)


def test_apply_notifications():
    store = {}
    n = lambda i, t: {"notification_id": i, "title": t, "message": "m", "created_at": "2026-11-27T10:00:00+00:00"}
    assert apply_notifications(store, {"type": "current", "notifications": {"a": n("a", "A"), "b": n("b", "B")}})
    assert set(store) == {"a", "b"}
    assert apply_notifications(store, {"type": "updated", "notifications": {"a": n("a", "A2")}})
    assert store["a"]["title"] == "A2"
    assert apply_notifications(store, {"type": "removed", "notifications": {"b": n("b", "B")}})
    assert set(store) == {"a"}
    assert not apply_notifications(store, {"type": "removed", "notifications": {"zz": n("zz", "Z")}})
    assert apply_notifications(store, {"type": "current", "notifications": {}})
    assert store == {}


async def _changes_until(h: Harness, predicate) -> None:
    async with asyncio.timeout(5):
        while not predicate():
            await h.next_change()


async def test_notifications_arrive_and_leave(ha):
    await ha.add_notification("a", "A", "first", "2026-11-27T10:00:00+00:00")
    async with Harness(ha, []) as h:
        await _changes_until(h, lambda: "a" in h.client.notifications)
        assert h.client.notifications["a"]["title"] == "A"
        await ha.add_notification("b", None, "second", "2026-11-27T11:00:00+00:00")
        await _changes_until(h, lambda: set(h.client.notifications) == {"a", "b"})
        assert h.changes[-1] == {NOTIFICATIONS}
        await ha.dismiss_notification("a")
        await _changes_until(h, lambda: set(h.client.notifications) == {"b"})
        assert h.changes[-1] == {NOTIFICATIONS}


async def test_old_home_assistant_without_notifications(ha, caplog):
    ha.notifications_supported = False
    ha.states["light.porch"] = dict(PORCH)
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, ["light.porch"]) as h:
            await h.next_change()
            assert h.client.states["light.porch"].state == "off"
            assert h.client.notifications == {}
            await ha.set_state("light.porch", "on")
            await _changes_until(h, lambda: h.client.states["light.porch"].state == "on")
            assert h.changes[-1] == {"light.porch"}
            async with asyncio.timeout(5):
                while not any(r.levelno == logging.WARNING for r in caplog.records):
                    await asyncio.sleep(0.01)
            assert h.client.connected.is_set()
            assert ha.subscribe_count == 1
    warnings = [r for r in caplog.records if r.levelno == logging.WARNING]
    assert len(warnings) == 1


async def test_reconnect_replaces_notifications(ha):
    await ha.add_notification("a", "A", "m", "2026-11-27T10:00:00+00:00")
    async with Harness(ha, []) as h:
        await _changes_until(h, lambda: set(h.client.notifications) == {"a"})
        await ha.drop()
        await ha.dismiss_notification("a")
        await ha.add_notification("b", "B", "m", "2026-11-27T10:00:00+00:00")
        await _changes_until(h, lambda: set(h.client.notifications) == {"b"})


async def test_silent_notification_subscribe_keeps_entities_flowing(ha, caplog):
    ha.silent_notification_subscribes = 1
    ha.states["light.porch"] = dict(PORCH)
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, ["light.porch"], handshake_timeout=0.2) as h:
            await h.next_change()
            async with asyncio.timeout(5):
                while not any(r.levelno == logging.WARNING for r in caplog.records):
                    await asyncio.sleep(0.01)
            assert h.client.connected.is_set()
            await ha.set_state("light.porch", "on")
            await _changes_until(h, lambda: h.client.states["light.porch"].state == "on")
            assert h.client.notifications == {}
            assert h.client.connected.is_set()
    assert ha.subscribe_count == 1
    assert len([r for r in caplog.records if r.levelno == logging.WARNING]) == 1


async def test_failed_resubscribe_clears_stale_notifications(ha):
    await ha.add_notification("a", "A", "m", "2026-11-27T10:00:00+00:00")
    async with Harness(ha, []) as h:
        await _changes_until(h, lambda: set(h.client.notifications) == {"a"})
        ha.notifications_supported = False
        await ha.drop()
        ha.notifications.pop("a")  # dismissed while the client is away: no event reaches it
        await _changes_until(h, lambda: h.client.notifications == {})
        assert h.changes[-1] == {NOTIFICATIONS}


KITCHEN = "timer_list.kitchen"


def timer(tid: str, status: str = "active", name: str | None = "Pasta") -> dict:
    return {
        "timer_id": tid,
        "name": name,
        "status": status,
        "created_duration": 600,
        "total_duration": 600,
        "created_at": "2026-11-27T10:00:00+00:00",
        "finishes_at": "2026-11-27T10:10:00+00:00",
        "paused_remaining": None,
        "ended_at": None,
        "remaining": 600,
    }


def test_apply_timer_list():
    store: dict[str, dict] = {}
    assert apply_timer_list(store, {"type": "timers", "timers": [timer("a"), timer("b")]})
    assert set(store) == {"a", "b"}
    assert not apply_timer_list(store, {"type": "timers", "timers": [timer("a"), timer("b")]})
    assert apply_timer_list(store, {"type": "timers", "timers": [timer("a")]})
    assert set(store) == {"a"}
    assert apply_timer_list(store, {"type": "change", "event_type": "created", "timer": timer("c")})
    assert not apply_timer_list(store, {"type": "change", "event_type": "created", "timer": timer("c")})
    assert apply_timer_list(store, {"type": "change", "event_type": "finished", "timer": timer("c", "finished")})
    assert store["c"]["status"] == "finished"
    assert apply_timer_list(store, {"type": "change", "event_type": "removed", "timer": timer("c")})
    assert set(store) == {"a"}
    assert not apply_timer_list(store, {"type": "change", "event_type": "removed", "timer": timer("zz")})
    assert not apply_timer_list(store, {"type": "other"})


async def test_timer_list_snapshot_and_changes(ha):
    ha.timer_lists[KITCHEN] = [timer("a")]
    async with Harness(ha, [], [KITCHEN]) as h:
        await _changes_until(h, lambda: "a" in h.client.timer_lists[KITCHEN])
        assert h.changes[-1] == {TIMER_LISTS}
        assert h.client.timer_lists[KITCHEN]["a"] == timer("a")
        await ha.timer_change(KITCHEN, "created", timer("b"))
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a", "b"})
        assert h.changes[-1] == {TIMER_LISTS}
        await ha.timer_change(KITCHEN, "finished", timer("a", "finished"))
        await _changes_until(h, lambda: h.client.timer_lists[KITCHEN]["a"]["status"] == "finished")
        assert h.changes[-1] == {TIMER_LISTS}
        await ha.timer_change(KITCHEN, "removed", timer("a", "finished"))
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"b"})
        assert h.changes[-1] == {TIMER_LISTS}


async def test_timer_list_unavailable_is_empty_and_harmless(ha, caplog):
    ha.states["light.porch"] = dict(PORCH)
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, ["light.porch"], ["timer_list.missing"]) as h:
            await _changes_until(h, lambda: "light.porch" in h.client.states)
            assert h.client.timer_lists["timer_list.missing"] == {}
            await ha.set_state("light.porch", "on")
            await _changes_until(h, lambda: h.client.states["light.porch"].state == "on")
            assert h.client.connected.is_set()
            async with asyncio.timeout(5):
                while not any(r.levelno == logging.WARNING for r in caplog.records):
                    await asyncio.sleep(0.01)
    warnings = [r for r in caplog.records if r.levelno == logging.WARNING]
    assert len(warnings) == 1
    assert TOKEN not in warnings[0].getMessage()


async def test_timer_list_silent_subscribe_keeps_connection(ha, caplog):
    ha.timer_lists[KITCHEN] = [timer("a")]
    ha.silent_timer_subscribes = 1
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, [], [KITCHEN], handshake_timeout=0.2) as h:
            async with asyncio.timeout(5):
                while not any(r.levelno == logging.WARNING for r in caplog.records):
                    await asyncio.sleep(0.01)
            assert h.client.timer_lists[KITCHEN] == {}
            assert h.client.connected.is_set()
    assert len([r for r in caplog.records if r.levelno == logging.WARNING]) == 1


async def test_timer_lists_resubscribe_on_reconnect(ha):
    ha.timer_lists[KITCHEN] = [timer("a")]
    async with Harness(ha, [], [KITCHEN]) as h:
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a"})
        await ha.drop()
        ha.timer_lists[KITCHEN] = [timer("b")]
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"b"})


async def test_failed_resubscribe_clears_stale_timers(ha):
    ha.timer_lists[KITCHEN] = [timer("a")]
    async with Harness(ha, [], [KITCHEN]) as h:
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a"})
        ha.timer_lists_supported = False
        await ha.drop()
        await _changes_until(h, lambda: h.client.timer_lists[KITCHEN] == {})
        assert h.changes[-1] == {TIMER_LISTS}


def test_apply_timer_list_skips_bad_items_and_never_raises():
    store: dict = {}
    snapshot = {"type": "timers", "timers": [timer("a"), {"name": "no id"}, "junk", None, timer("b")]}
    assert apply_timer_list(store, snapshot)
    assert set(store) == {"a", "b"}
    assert not apply_timer_list(store, {"type": "change", "event_type": "created"})
    assert not apply_timer_list(store, {"type": "change", "event_type": "created", "timer": None})
    assert not apply_timer_list(store, {"type": "change", "event_type": "created", "timer": {"name": "x"}})
    assert not apply_timer_list(store, {"type": "change", "event_type": "removed", "timer": "junk"})
    assert not apply_timer_list(store, {"type": "timers", "timers": "junk"})
    assert set(store) == {"a", "b"}


async def test_malformed_timer_messages_keep_the_connection(ha, caplog):
    ha.timer_lists[KITCHEN] = [timer("a"), {"name": "no id"}]
    ha.states["light.porch"] = dict(PORCH)
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, ["light.porch"], [KITCHEN]) as h:
            await _changes_until(h, lambda: "a" in h.client.timer_lists[KITCHEN])
            assert set(h.client.timer_lists[KITCHEN]) == {"a"}
            await ha.timer_push(KITCHEN, {"type": "change", "event_type": "created"})
            await ha.timer_change(KITCHEN, "created", timer("b"))
            await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a", "b"})
            await ha.set_state("light.porch", "on")
            await _changes_until(h, lambda: h.client.states["light.porch"].state == "on")
            assert h.client.connected.is_set()
    assert TOKEN not in caplog.text


async def test_timer_changes_after_a_reconnect_reach_the_right_list(ha):
    other = "timer_list.office"
    ha.timer_lists[KITCHEN] = [timer("a")]
    ha.timer_lists[other] = [timer("x")]
    async with Harness(ha, [], [KITCHEN, other]) as h:
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a"}
                             and set(h.client.timer_lists[other]) == {"x"})
        await ha.drop()
        ha.timer_lists[KITCHEN] = [timer("a")]
        ha.timer_lists[other] = [timer("x"), timer("z")]
        await _changes_until(h, lambda: set(h.client.timer_lists[other]) == {"x", "z"})
        await ha.timer_change(other, "created", timer("y"))
        await _changes_until(h, lambda: set(h.client.timer_lists[other]) == {"x", "y", "z"})
        await ha.timer_change(KITCHEN, "created", timer("b"))
        await _changes_until(h, lambda: set(h.client.timer_lists[KITCHEN]) == {"a", "b"})
        assert set(h.client.timer_lists[other]) == {"x", "y", "z"}


async def test_config_entries(ha):
    ha.config_entries = [
        {"entry_id": "e1", "domain": "mealie", "state": "loaded"},
        {"entry_id": "e2", "domain": "mealie", "state": "setup_error"},
    ]
    async with Harness(ha, []) as h:
        assert await h.client.config_entries("mealie") == ha.config_entries


async def test_config_entries_default_empty(ha):
    async with Harness(ha, []) as h:
        assert await h.client.config_entries("mealie") == []


async def test_connected_listener_runs_on_reconnect(ha):
    ha.states["light.porch"] = dict(PORCH)
    calls = []

    def boom():
        raise RuntimeError("bad listener")

    h = Harness(ha, ["light.porch"])
    h.client.add_connected_listener(boom)  # logged, doesn't stop the next one
    h.client.add_connected_listener(lambda: calls.append(1))
    async with h:
        assert calls == [1]
        await ha.drop()
        async with asyncio.timeout(5):
            while len(calls) < 2:
                await asyncio.sleep(0.01)

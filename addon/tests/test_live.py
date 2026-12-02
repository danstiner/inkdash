"""The /live WebSocket: auth, push on change, heartbeat, actions, coalescing, shutdown."""

import asyncio
import logging
from pathlib import Path

import aiohttp
import pytest
from aiohttp.test_utils import TestClient, TestServer

from inkdash_bridge.options import load_options
from inkdash_bridge.server import make_app

OPTS = load_options(Path(__file__).parent / "fixtures" / "thanksgiving" / "options.json")
GOOD = {"Authorization": f"Bearer {OPTS.dashboard_token}"}
T = 5.0


class StubBridge:
    def __init__(self, contract=None):
        self.contract = contract
        self.callbacks = []

    def subscribe(self, callback):
        self.callbacks.append(callback)
        return lambda: self.callbacks.remove(callback) if callback in self.callbacks else None

    def publish(self, contract):
        self.contract = contract
        for cb in list(self.callbacks):
            cb(contract)


class Actions:
    def __init__(self):
        self.seen = []
        self.gate = None

    async def handle(self, msg):
        self.seen.append(msg)
        if msg.get("action") == "boom":
            raise RuntimeError("bad")
        if self.gate is not None and msg.get("action") == "slow":
            await self.gate.wait()
        return {"type": "result", "id": msg.get("id"), "ok": True}


async def _start(bridge, **kw):
    client = TestClient(TestServer(make_app(bridge, OPTS, **kw)))
    await client.start_server()
    return client


async def _recv(ws):
    return await asyncio.wait_for(ws.receive_json(), T)


async def _wait(cond):
    async with asyncio.timeout(T):
        while not cond():
            await asyncio.sleep(0.005)


async def test_live_requires_token():
    client = await _start(StubBridge({"a": 1}))
    try:
        with pytest.raises(aiohttp.WSServerHandshakeError) as e:
            await client.ws_connect("/live")
        assert e.value.status == 401
        with pytest.raises(aiohttp.WSServerHandshakeError):
            await client.ws_connect("/live", headers={"Authorization": "Bearer nope"})
        ws = await client.ws_connect("/live", headers=GOOD)
        await ws.close()
    finally:
        await client.close()


async def test_live_lockout_applies():
    client = await _start(StubBridge({"a": 1}))
    try:
        for _ in range(5):
            with pytest.raises(aiohttp.WSServerHandshakeError):
                await client.ws_connect("/live")
        with pytest.raises(aiohttp.WSServerHandshakeError) as e:
            await client.ws_connect("/live", headers=GOOD)
        assert e.value.status == 429
    finally:
        await client.close()


async def test_live_sends_current_then_changes():
    bridge = StubBridge({"v": 1})
    client = await _start(bridge)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        assert await _recv(ws) == {"type": "dashboard", "data": {"v": 1}}
        await _wait(lambda: len(bridge.callbacks) == 1)
        bridge.publish({"v": 2})
        assert await _recv(ws) == {"type": "dashboard", "data": {"v": 2}}
        await ws.close()
        await _wait(lambda: not bridge.callbacks)
    finally:
        await client.close()


async def test_live_skips_a_push_that_matches_what_it_sent():
    bridge = StubBridge({"v": 1, "snapshot": "a"})
    client = await _start(bridge)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        assert await _recv(ws) == {"type": "dashboard", "data": {"v": 1, "snapshot": "a"}}
        await _wait(lambda: len(bridge.callbacks) == 1)
        bridge.publish({"v": 1, "snapshot": "b"})  # visibly the same: no redraw
        await asyncio.sleep(0.05)  # let the outbox drain rather than coalesce
        bridge.publish({"v": 2, "snapshot": "b"})
        assert await _recv(ws) == {"type": "dashboard", "data": {"v": 2, "snapshot": "b"}}
    finally:
        await client.close()


async def test_live_no_contract_sends_nothing_first():
    bridge = StubBridge(None)
    client = await _start(bridge)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _wait(lambda: len(bridge.callbacks) == 1)
        bridge.publish({"v": 1})
        assert await _recv(ws) == {"type": "dashboard", "data": {"v": 1}}
    finally:
        await client.close()


async def test_live_heartbeat():
    client = await _start(StubBridge(None), heartbeat_s=0.05)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        assert await _recv(ws) == {"type": "heartbeat"}
        assert await _recv(ws) == {"type": "heartbeat"}
    finally:
        await client.close()


async def test_action_without_handler_replies_not_enabled():
    client = await _start(StubBridge(None))
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await ws.send_json({"type": "action", "id": 7, "action": "light.set"})
        assert await _recv(ws) == {"type": "result", "id": 7, "ok": False,
                                   "error": "actions not enabled"}
    finally:
        await client.close()


async def test_action_routed_and_slow_action_does_not_block():
    actions = Actions()
    actions.gate = asyncio.Event()
    client = await _start(StubBridge(None), actions=actions)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await ws.send_json({"type": "action", "id": 1, "action": "slow"})
        await ws.send_json({"type": "action", "id": 2, "action": "fast"})
        assert await _recv(ws) == {"type": "result", "id": 2, "ok": True}
        actions.gate.set()
        assert await _recv(ws) == {"type": "result", "id": 1, "ok": True}
    finally:
        await client.close()


async def test_action_exception_replies_internal_error(caplog):
    client = await _start(StubBridge(None), actions=Actions())
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        with caplog.at_level(logging.INFO):
            await ws.send_json({"type": "action", "id": 3, "action": "boom"})
            assert await _recv(ws) == {"type": "result", "id": 3, "ok": False,
                                       "error": "internal error"}
        assert any(r.exc_info for r in caplog.records)
    finally:
        await client.close()


async def test_many_clients_all_receive():
    bridge = StubBridge({"v": 0})
    client = await _start(bridge)
    try:
        sockets = [await client.ws_connect("/live", headers=GOOD) for _ in range(4)]
        for ws in sockets:
            assert (await _recv(ws))["data"] == {"v": 0}
        await _wait(lambda: len(bridge.callbacks) == 4)
        bridge.publish({"v": 1})
        for ws in sockets:
            assert await _recv(ws) == {"type": "dashboard", "data": {"v": 1}}
    finally:
        await client.close()


async def test_malformed_ignored(caplog):
    client = await _start(StubBridge(None), actions=Actions())
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        with caplog.at_level(logging.INFO):
            await ws.send_str("not json")
            await ws.send_str("[1, 2]")
            await ws.send_json({"type": "mystery"})
            await ws.send_bytes(b"\x00\x01")
            await ws.send_json({"type": "action", "id": 9, "action": "x"})
            assert await _recv(ws) == {"type": "result", "id": 9, "ok": True}
        assert len([r for r in caplog.records if r.levelno == logging.INFO]) >= 4
    finally:
        await client.close()


async def test_slow_reader_gets_latest_not_every_dashboard():
    bridge = StubBridge({"v": 0})
    client = await _start(bridge)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        assert (await _recv(ws))["data"] == {"v": 0}
        await _wait(lambda: len(bridge.callbacks) == 1)
        # Burst with no await in between: the server's sender cannot run until we
        # yield, so every intermediate dashboard is superseded while still queued.
        for v in range(1, 51):
            bridge.publish({"v": v})
        seen = []
        while not seen or seen[-1] != 50:
            seen.append((await _recv(ws))["data"]["v"])
        assert seen == [50]
    finally:
        await client.close()


async def test_shutdown_closes_open_sockets():
    client = await _start(StubBridge({"v": 1}))
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _recv(ws)
        pending = asyncio.ensure_future(ws.receive())
        await asyncio.sleep(0)
        # Stop the server side while the client is still connected and reading.
        await asyncio.wait_for(client.server.close(), T)
        msg = await asyncio.wait_for(pending, T)
        assert msg.type == aiohttp.WSMsgType.CLOSE
    finally:
        await client.close()


class BadActions:
    async def handle(self, msg):
        return {"type": "result", "id": msg.get("id"), "bad": object()}


async def test_send_failure_closes_and_logs(caplog):
    bridge = StubBridge(None)
    client = await _start(bridge, actions=BadActions())
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _wait(lambda: len(bridge.callbacks) == 1)
        with caplog.at_level(logging.WARNING):
            await ws.send_json({"type": "action", "id": 1})
            msg = await asyncio.wait_for(ws.receive(), T)
            assert msg.type == aiohttp.WSMsgType.CLOSE
            await _wait(lambda: not bridge.callbacks)
        assert any("send failed" in r.getMessage() for r in caplog.records)
    finally:
        await client.close()


async def test_action_cap_and_pruning():
    actions = Actions()
    actions.gate = asyncio.Event()
    client = await _start(StubBridge(None), actions=actions)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        for i in range(9):
            await ws.send_json({"type": "action", "id": i, "action": "slow"})
        assert await _recv(ws) == {"type": "result", "id": 8, "ok": False, "error": "busy"}
        actions.gate.set()
        done = {(await _recv(ws))["id"] for _ in range(8)}
        assert done == set(range(8))
        # Finished tasks are pruned: another full batch is accepted.
        actions.gate.clear()
        for i in range(10, 18):
            await ws.send_json({"type": "action", "id": i, "action": "slow"})
        actions.gate.set()
        assert {(await _recv(ws))["id"] for _ in range(8)} == set(range(10, 18))
    finally:
        await client.close()


class FakeTablet:
    def __init__(self):
        self.reports, self.opened, self.closed = [], 0, 0

    def report(self, msg):
        self.reports.append(msg)
        return True

    def socket_opened(self):
        self.opened += 1

    def socket_closed(self):
        self.closed += 1


DEVICE = {"type": "device", "battery": {"level": 80, "charging": False}}


async def test_live_device_message_reported():
    tablet = FakeTablet()
    client = await _start(StubBridge({"a": 1}), tablet=tablet)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _recv(ws)
        await ws.send_json(DEVICE)
        await _wait(lambda: tablet.reports)
        assert tablet.reports == [DEVICE]
        await ws.close()
    finally:
        await client.close()


async def test_live_device_invalid_keeps_socket():
    class Rejecting(FakeTablet):
        def report(self, msg):
            super().report(msg)
            return False

    tablet = Rejecting()
    actions = Actions()
    client = await _start(StubBridge({"a": 1}), tablet=tablet, actions=actions)
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _recv(ws)
        await ws.send_json({"type": "device", "battery": "nope"})
        await ws.send_json({"type": "action", "id": 1, "action": "x"})
        assert (await _recv(ws))["id"] == 1  # no reply to the device frame, socket alive
        assert len(tablet.reports) == 1
        await ws.close()
    finally:
        await client.close()


async def test_live_device_without_tablet_ignored():
    client = await _start(StubBridge({"a": 1}))
    try:
        ws = await client.ws_connect("/live", headers=GOOD)
        await _recv(ws)
        await ws.send_json(DEVICE)
        await ws.send_json({"type": "action", "id": 2, "action": "x"})
        assert (await _recv(ws))["ok"] is False
        await ws.close()
    finally:
        await client.close()


async def test_live_connected_open_close():
    tablet = FakeTablet()
    client = await _start(StubBridge({"a": 1}), tablet=tablet)
    try:
        a = await client.ws_connect("/live", headers=GOOD)
        b = await client.ws_connect("/live", headers=GOOD)
        await _recv(a), await _recv(b)
        assert tablet.opened == 2 and tablet.closed == 0
        await a.close()
        await _wait(lambda: tablet.closed == 1)
        await b.close()
        await _wait(lambda: tablet.closed == 2)
        assert tablet.opened == 2
    finally:
        await client.close()


async def _closed_by_server(ws) -> bool:
    async with asyncio.timeout(T):
        while True:
            m = await ws.receive()
            if m.type in (aiohttp.WSMsgType.CLOSE, aiohttp.WSMsgType.CLOSED, aiohttp.WSMsgType.CLOSING):
                return True


async def test_live_closes_silent_peer():
    now = [0.0]
    tablet = FakeTablet()
    client = await _start(StubBridge({"a": 1}), tablet=tablet, heartbeat_s=0.05, clock=lambda: now[0])
    try:
        ws = await client.ws_connect("/live", headers=GOOD, autoping=False)
        await _recv(ws)
        now[0] = 1.0  # far past 3 heartbeats with nothing heard
        assert await _closed_by_server(ws)
        await _wait(lambda: tablet.closed == 1)
    finally:
        await client.close()


async def test_live_pong_keeps_peer():
    now = [0.0]
    tablet = FakeTablet()
    client = await _start(StubBridge({"a": 1}), tablet=tablet, heartbeat_s=0.05, clock=lambda: now[0])
    try:
        ws = await client.ws_connect("/live", headers=GOOD)  # autoping answers
        beats = 0
        async with asyncio.timeout(T):
            while beats < 6:
                if (await ws.receive_json()).get("type") == "heartbeat":
                    beats += 1
                    now[0] += 0.1  # under 3 * heartbeat_s per turn, but well over it in total
        assert tablet.closed == 0 and not ws.closed
        await ws.close()
    finally:
        await client.close()

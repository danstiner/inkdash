"""TabletSensors: validation, the three sensor bodies, failure handling, HTTP."""

import asyncio
import logging

import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer

from inkdash_bridge.tablet import TabletSensors

BATTERY = "sensor.inkdash_tablet_battery"
CHARGING = "binary_sensor.inkdash_tablet_charging"
CONNECTED = "binary_sensor.inkdash_tablet_connected"

BATTERY_ATTRS = {"unit_of_measurement": "%", "device_class": "battery",
                 "state_class": "measurement", "friendly_name": "inkdash tablet battery"}
CHARGING_ATTRS = {"device_class": "battery_charging", "friendly_name": "inkdash tablet charging"}
CONNECTED_ATTRS = {"device_class": "connectivity", "friendly_name": "inkdash tablet connected"}


class Recorder:
    def __init__(self, fail=False):
        self.calls, self.fail = [], fail

    async def __call__(self, entity_id, body):
        if self.fail:
            raise ConnectionError("boom")
        self.calls.append((entity_id, body))


def msg(level=87, charging=False):
    return {"type": "device", "battery": {"level": level, "charging": charging}}


async def test_report_publishes_battery_and_charging():
    rec = Recorder()
    t = TabletSensors(rec)
    assert t.report(msg(87, True)) is True
    await t.drain()
    assert dict(rec.calls) == {
        BATTERY: {"state": "87", "attributes": BATTERY_ATTRS},
        CHARGING: {"state": "on", "attributes": CHARGING_ATTRS}}
    assert len(rec.calls) == 2
    assert [e for e, _ in rec.calls] == [CHARGING, BATTERY]     # automations on battery see the new charging
    await t.aclose()


@pytest.mark.parametrize("bad", [
    {"battery": {"level": "87", "charging": False}},
    {"battery": {"level": 87.0, "charging": False}},
    {"battery": {"level": True, "charging": False}},
    {"battery": {"level": 101, "charging": False}},
    {"battery": {"level": -1, "charging": False}},
    {"battery": {"charging": False}},
    {"battery": {"level": 50}},
    {"battery": {"level": 50, "charging": 1}},
    {"battery": [87, False]},
    {"battery": None},
    {},
])
async def test_invalid_reports_ignored(bad, caplog):
    rec = Recorder()
    t = TabletSensors(rec)
    with caplog.at_level(logging.INFO):
        assert t.report({"type": "device", **bad}) is False
    await t.drain()
    assert rec.calls == []
    assert len(caplog.records) == 1
    await t.aclose()


async def test_connected_counts_sockets():
    rec = Recorder()
    t = TabletSensors(rec)
    t.socket_opened()
    t.socket_opened()
    t.socket_closed()
    await t.drain()
    assert rec.calls == [(CONNECTED, {"state": "on", "attributes": CONNECTED_ATTRS})]
    t.socket_closed()
    await t.drain()
    assert rec.calls[-1] == (CONNECTED, {"state": "off", "attributes": CONNECTED_ATTRS})
    assert len(rec.calls) == 2
    await t.aclose()


async def test_republish_before_any_report_sends_connected_only():
    rec = Recorder()
    t = TabletSensors(rec)
    t.republish()
    await t.drain()
    assert rec.calls == [(CONNECTED, {"state": "off", "attributes": CONNECTED_ATTRS})]
    await t.aclose()


async def test_republish_after_report_sends_all_three():
    rec = Recorder()
    t = TabletSensors(rec)
    t.report(msg(40, False))
    await t.drain()
    rec.calls.clear()
    t.socket_opened()
    await t.drain()
    rec.calls.clear()
    t.republish()
    await t.drain()
    assert dict(rec.calls) == {
        BATTERY: {"state": "40", "attributes": BATTERY_ATTRS},
        CHARGING: {"state": "off", "attributes": CHARGING_ATTRS},
        CONNECTED: {"state": "on", "attributes": CONNECTED_ATTRS}}
    assert len(rec.calls) == 3
    await t.aclose()


async def test_post_failure_logged_once_and_retried(caplog):
    rec = Recorder(fail=True)
    t = TabletSensors(rec)
    with caplog.at_level(logging.INFO):
        t.report(msg())
        t.republish()
        await t.drain()
        assert len(caplog.records) == 1
        assert "ConnectionError" in caplog.records[0].getMessage()
        rec.fail = False
        t.republish()
        await t.drain()
        assert len(rec.calls) == 3
        rec.fail = True
        t.republish()
        await t.drain()
    assert len(caplog.records) == 2          # a new run of failures logs again
    await t.aclose()


async def test_over_http_posts_with_bearer():
    seen = []

    async def handler(request):
        seen.append((request.path, await request.json(), request.headers.get("Authorization")))
        return web.json_response({})

    app = web.Application()
    app.router.add_post("/api/states/{id}", handler)
    server = TestServer(app)
    await server.start_server()
    try:
        t = TabletSensors.over_http(f"http://{server.host}:{server.port}/", "sekrit")
        t.report(msg(55, False))
        await t.drain()
        await t.aclose()
    finally:
        await server.close()
    assert {p: b for p, b, _ in seen} == {
        f"/api/states/{BATTERY}": {"state": "55", "attributes": BATTERY_ATTRS},
        f"/api/states/{CHARGING}": {"state": "off", "attributes": CHARGING_ATTRS}}
    assert all(h == "Bearer sekrit" for _, _, h in seen)


async def test_over_http_non_2xx_is_a_logged_failure(caplog):
    async def handler(request):
        return web.Response(status=401)

    app = web.Application()
    app.router.add_post("/api/states/{id}", handler)
    server = TestServer(app)
    await server.start_server()
    try:
        t = TabletSensors.over_http(f"http://{server.host}:{server.port}", "sekrit")
        with caplog.at_level(logging.INFO):
            t.republish()
            await t.drain()
        await t.aclose()
    finally:
        await server.close()
    mine = [r for r in caplog.records if r.name == "inkdash_bridge.tablet"]
    assert len(mine) == 1
    assert "sekrit" not in mine[0].getMessage()


class SlowFirst(Recorder):
    """The first post waits for `release`; later ones would finish first without ordering."""

    def __init__(self):
        super().__init__()
        self.release, self.first = asyncio.Event(), True

    async def __call__(self, entity_id, body):
        if self.first:
            self.first = False
            await self.release.wait()
        await super().__call__(entity_id, body)


async def test_connected_latest_state_wins_when_first_post_is_slow():
    rec = SlowFirst()
    t = TabletSensors(rec)
    t.socket_opened()
    t.socket_closed()
    await asyncio.sleep(0)
    rec.release.set()
    await t.drain()
    states = [b["state"] for e, b in rec.calls if e == CONNECTED]
    assert states == ["on", "off"]
    await t.aclose()


async def test_latest_battery_report_wins_when_first_post_is_slow():
    rec = SlowFirst()
    t = TabletSensors(rec)
    t.report(msg(80, False))
    t.report(msg(70, True))
    await asyncio.sleep(0)
    rec.release.set()
    await t.drain()
    battery = [b["state"] for e, b in rec.calls if e == BATTERY]
    charging = [b["state"] for e, b in rec.calls if e == CHARGING]
    assert battery[-1] == "70" and charging[-1] == "on"
    await t.aclose()

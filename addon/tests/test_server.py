"""The /dashboard.json server: bearer auth, lockout, 503 before the first build."""

import logging
from pathlib import Path

import pytest
from aiohttp.test_utils import TestClient, TestServer

from inkdash_bridge.options import load_options
from inkdash_bridge.server import make_app

OPTS = load_options(Path(__file__).parent / "fixtures" / "thanksgiving" / "options.json")
TOKEN = OPTS.dashboard_token
GOOD = {"Authorization": f"Bearer {TOKEN}"}


class StubBridge:
    def __init__(self, contract):
        self.contract = contract

    def subscribe(self, callback):
        return lambda: None


class Clock:
    def __init__(self):
        self.t = 1000.0

    def __call__(self):
        return self.t


async def _client(contract, clock=None):
    app = make_app(StubBridge(contract), OPTS, clock=clock or Clock())
    client = TestClient(TestServer(app))
    await client.start_server()
    return client


async def test_requires_token():
    client = await _client({"a": 1})
    try:
        for headers in ({}, {"Authorization": "Bearer nope"}, {"Authorization": TOKEN}):
            r = await client.get("/dashboard.json", headers=headers)
            assert r.status == 401
            assert await r.json() == {"error": "unauthorized"}
        assert (await client.get("/anything")).status == 401
    finally:
        await client.close()


async def test_serves_contract():
    client = await _client({"a": 1, "b": "é"})
    try:
        r = await client.get("/dashboard.json", headers=GOOD)
        assert r.status == 200
        assert r.headers["Content-Type"] == "application/json; charset=utf-8"
        assert r.headers["Cache-Control"] == "no-store"
        assert await r.json() == {"a": 1, "b": "é"}
    finally:
        await client.close()


async def test_starting_503():
    client = await _client(None)
    try:
        r = await client.get("/dashboard.json", headers=GOOD)
        assert r.status == 503
        assert await r.json() == {"error": "starting"}
    finally:
        await client.close()


async def test_lockout():
    clock = Clock()
    client = await _client({"a": 1}, clock)
    try:
        for _ in range(5):
            assert (await client.get("/dashboard.json", headers={"Authorization": "Bearer x"})).status == 401
        r = await client.get("/dashboard.json", headers=GOOD)
        assert r.status == 429
        assert await r.json() == {"error": "too many attempts"}
        clock.t += 30
        assert (await client.get("/dashboard.json", headers=GOOD)).status == 429
        clock.t += 31
        assert (await client.get("/dashboard.json", headers=GOOD)).status == 200
    finally:
        await client.close()


async def test_failures_outside_window_do_not_lock():
    clock = Clock()
    client = await _client({"a": 1}, clock)
    try:
        for _ in range(4):
            await client.get("/dashboard.json")
        clock.t += 61
        await client.get("/dashboard.json")
        assert (await client.get("/dashboard.json", headers=GOOD)).status == 200
    finally:
        await client.close()


async def test_token_not_logged(caplog):
    caplog.set_level(logging.DEBUG)
    client = await _client({"a": 1})
    try:
        await client.get("/dashboard.json", headers=GOOD)
        await client.get("/dashboard.json", headers={"Authorization": "Bearer secret-wrong"})
    finally:
        await client.close()
    assert TOKEN not in caplog.text
    assert "secret-wrong" not in caplog.text

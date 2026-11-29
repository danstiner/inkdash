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


async def test_recipe_photo_route_404_and_auth(tmp_path):
    import io

    from PIL import Image
    from test_cooking import recipe
    from test_photos import MEALIE, Fetcher

    from inkdash_bridge.photos import RecipePhotos

    photos = RecipePhotos(tmp_path, MEALIE, Fetcher())
    photos.set_current(recipe("6f1c-9a"))
    client = TestClient(TestServer(make_app(StubBridge({}), OPTS, photos=photos)))
    await client.start_server()
    try:
        assert (await client.get("/recipe/6f1c-9a-side.png")).status == 401
        r = await client.get("/recipe/6f1c-9a-side.png?v=v1", headers=GOOD)
        assert r.status == 200 and r.headers["Content-Type"] == "image/png"
        assert "immutable" in r.headers["Cache-Control"]
        with Image.open(io.BytesIO(await r.read())) as img:
            assert img.width == 549
        assert (await client.get("/recipe/other-side.png", headers=GOOD)).status == 404
        assert (await client.get("/recipe/6f1c-9a-full.png", headers=GOOD)).status == 404
    finally:
        await client.close()


async def test_recipe_photo_fetch_failure_is_503(tmp_path):
    from test_cooking import recipe
    from test_photos import MEALIE, Fetcher

    from inkdash_bridge.art import FetchError
    from inkdash_bridge.photos import RecipePhotos

    photos = RecipePhotos(tmp_path, MEALIE, Fetcher(error=FetchError(None, "ClientError")))
    photos.set_current(recipe())
    client = TestClient(TestServer(make_app(StubBridge({}), OPTS, photos=photos)))
    await client.start_server()
    try:
        r = await client.get("/recipe/r1-side.png", headers=GOOD)
        assert r.status == 503 and r.headers["Retry-After"] == "60"
    finally:
        await client.close()


async def test_no_recipe_route_without_a_photo_store():
    client = await _client({})
    try:
        assert (await client.get("/recipe/r1-side.png", headers=GOOD)).status == 404
    finally:
        await client.close()

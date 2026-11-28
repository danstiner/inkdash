"""The media covers: download, render, cache and the /media/ routes."""

import asyncio
import io
import logging

import pytest
from aiohttp import web
from aiohttp.test_utils import TestClient, TestServer
from PIL import Image

from inkdash_bridge import covers
from inkdash_bridge.art import FetchError
from inkdash_bridge.covers import SIZES, CoverStore, picture_rev
from inkdash_bridge.server import make_app

from test_server import GOOD, OPTS, StubBridge


def jpeg(w=400, h=300) -> bytes:
    img = Image.new("RGB", (w, h), (200, 30, 30))
    img.paste((0, 0, 255), (0, 0, w // 4, h))
    out = io.BytesIO()
    img.save(out, format="JPEG")
    return out.getvalue()


class Fetcher:
    def __init__(self, data=None, error=None):
        self.data, self.error, self.calls = data or jpeg(), error, []

    async def __call__(self, url, headers):
        self.calls.append((url, headers))
        await asyncio.sleep(0)
        if self.error:
            raise self.error
        return self.data


def store(tmp_path, fetch, base="http://ha:8123"):
    return CoverStore(tmp_path / "covers", base, "tok", fetch)


def test_cover_sizes():
    assert SIZES == {"row": 157, "hero": 543}


def test_rev_follows_the_picture_and_the_cover_format(monkeypatch):
    rev = picture_rev("/a?token=1")
    assert picture_rev("/a?token=2") != rev
    monkeypatch.setattr(covers, "COVER_FORMAT", covers.COVER_FORMAT + 1)
    assert picture_rev("/a?token=1") != rev


async def test_covers_rendered_at_row_and_hero_sizes(tmp_path):
    fetch = Fetcher()
    s = store(tmp_path, fetch)
    s.set_current({"living_room": "/api/media_player_proxy/media_player.living_room?token=abc"})
    rev = picture_rev("/api/media_player_proxy/media_player.living_room?token=abc")
    for kind, size in (("row", 157), ("hero", 543)):
        path = await s.get("living_room", kind)
        assert path.name == f"living_room-{rev}-{kind}.png"
        with Image.open(path) as img:
            assert img.mode == "L" and img.size == (size, size)
    assert len(fetch.calls) == 1                       # one download


async def test_relative_picture_is_joined_with_the_bearer_token(tmp_path):
    fetch = Fetcher()
    s = store(tmp_path, fetch, base="http://supervisor/core/")
    s.set_current({"a": "/api/p/a?token=abc"})
    await s.get("a", "row")
    assert fetch.calls == [("http://supervisor/core/api/p/a?token=abc", {"Authorization": "Bearer tok"})]


async def test_absolute_picture_used_as_given_and_token_stays_home(tmp_path):
    fetch = Fetcher()
    s = store(tmp_path, fetch)
    s.set_current({"a": "https://cdn.example/a.jpg", "b": "http://ha:8123/api/b"})
    await s.get("a", "row")
    await s.get("b", "row")
    assert fetch.calls[0] == ("https://cdn.example/a.jpg", {})
    assert fetch.calls[1] == ("http://ha:8123/api/b", {"Authorization": "Bearer tok"})


async def test_unknown_key_or_kind_is_none(tmp_path):
    s = store(tmp_path, Fetcher())
    s.set_current({"a": "/p"})
    assert await s.get("zz", "row") is None
    assert await s.get("a", "huge") is None


async def test_concurrent_gets_download_once(tmp_path):
    fetch = Fetcher()
    s = store(tmp_path, fetch)
    s.set_current({"a": "/p"})
    await asyncio.gather(s.get("a", "row"), s.get("a", "row"), s.get("a", "row"))
    assert len(fetch.calls) == 1


async def test_failures_raise_fetch_error_and_cache_nothing(tmp_path):
    s = store(tmp_path, Fetcher(error=FetchError(404, "HTTP 404")))
    s.set_current({"a": "/p"})
    try:
        await s.get("a", "row")
        raise AssertionError("expected FetchError")
    except FetchError as e:
        assert e.status == 404
    bad = store(tmp_path, Fetcher(data=b"not an image"))
    bad.set_current({"a": "/p"})
    try:
        await bad.get("a", "row")
        raise AssertionError("expected FetchError")
    except FetchError:
        pass
    assert not list((tmp_path / "covers").glob("*.png"))


async def test_set_current_deletes_stale_keys_and_revs(tmp_path):
    s = store(tmp_path, Fetcher())
    s.set_current({"a": "/p1", "b": "/q"})
    for key in ("a", "b"):
        await s.get(key, "row")
    s.set_current({"a": "/p2"})                         # b gone, a has a new picture
    assert list((tmp_path / "covers").glob("*.png")) == []
    await s.get("a", "row")
    s.set_current({"a": "/p2"})                         # unchanged: kept
    assert len(list((tmp_path / "covers").glob("*.png"))) == len(SIZES)


async def _client(s):
    client = TestClient(TestServer(make_app(StubBridge({}), OPTS, covers=s)))
    await client.start_server()
    return client


async def test_media_route_serves_row_and_hero(tmp_path):
    s = store(tmp_path, Fetcher())
    s.set_current({"living_room": "/p"})
    client = await _client(s)
    try:
        assert (await client.get("/media/living_room-row.png")).status == 401
        r = await client.get("/media/living_room-row.png", headers=GOOD)
        assert r.status == 200 and r.headers["Content-Type"] == "image/png"
        assert "immutable" in r.headers["Cache-Control"]
        with Image.open(io.BytesIO(await r.read())) as img:
            assert img.size == (157, 157)
        r = await client.get("/media/living_room-hero.png", headers=GOOD)
        assert r.status == 200
        with Image.open(io.BytesIO(await r.read())) as img:
            assert img.size == (543, 543)
        assert (await client.get("/media/nope-row.png", headers=GOOD)).status == 404
        for old in ("full", "strip"):
            assert (await client.get(f"/media/living_room-{old}.png", headers=GOOD)).status == 404
    finally:
        await client.close()


async def test_media_route_503_when_the_download_fails(tmp_path, caplog):
    s = store(tmp_path, Fetcher(error=FetchError(500, "HTTP 500")))
    s.set_current({"a": "/p?token=secret"})
    client = await _client(s)
    try:
        r = await client.get("/media/a-row.png", headers=GOOD)
        assert r.status == 503 and r.headers["Retry-After"] == "60"
        assert "cover a" in caplog.text and "HTTP 500" in caplog.text
        assert "secret" not in caplog.text
    finally:
        await client.close()


async def test_no_media_route_without_a_store():
    client = TestClient(TestServer(make_app(StubBridge({}), OPTS)))
    await client.start_server()
    try:
        assert (await client.get("/media/a-row.png", headers=GOOD)).status == 404
    finally:
        await client.close()


async def test_transparent_picture_renders_on_white(tmp_path):
    img = Image.new("RGBA", (50, 50), (0, 0, 0, 0))
    img.paste((0, 0, 0, 255), (0, 0, 10, 50))
    out = io.BytesIO()
    img.save(out, format="PNG")
    s = store(tmp_path, Fetcher(data=out.getvalue()))
    s.set_current({"a": "/p"})
    with Image.open(await s.get("a", "row")) as r:
        assert r.getpixel((150, 78)) == 255
        assert r.getpixel((2, 78)) == 0


async def test_urls_are_joined_by_parsing_not_by_substring(tmp_path):
    fetch = Fetcher()
    s = store(tmp_path, fetch, base="http://supervisor/core")
    s.set_current({"a": "/api/proxy?url=https://x/y.jpg", "b": "//cdn.example/b.jpg"})
    await s.get("a", "row")
    await s.get("b", "row")
    assert fetch.calls[0][0] == "http://supervisor/core/api/proxy?url=https://x/y.jpg"
    assert fetch.calls[0][1] == {"Authorization": "Bearer tok"}
    assert fetch.calls[1] == ("http://cdn.example/b.jpg", {})


async def test_default_download_sends_bearer_and_hides_the_query(tmp_path, caplog):
    seen = []

    async def pic(request):
        seen.append((request.headers.get("Authorization"), request.query_string))
        if request.path == "/api/bad":
            return web.Response(status=403)
        return web.Response(body=jpeg(), content_type="image/jpeg")

    app = web.Application()
    app.router.add_get("/{tail:.*}", pic)
    server = TestServer(app)
    await server.start_server()
    s = CoverStore(tmp_path / "covers", str(server.make_url("")), "tok")
    s.set_current({"ok": "/api/ok?token=secret", "bad": "/api/bad?token=secret"})
    try:
        assert (await s.get("ok", "row")).exists()
        assert seen[0] == ("Bearer tok", "token=secret")
        try:
            await s.get("bad", "row")
            raise AssertionError("expected FetchError")
        except FetchError as e:
            assert e.status == 403
            assert "secret" not in str(e) and "token" not in str(e)
        client = await _client(s)
        try:
            with caplog.at_level(logging.INFO):
                r = await client.get("/media/bad-row.png", headers=GOOD)
            assert r.status == 503
            assert "cover bad" in caplog.text and "403" in caplog.text
            assert "secret" not in caplog.text and "token=" not in caplog.text
        finally:
            await client.close()
    finally:
        await s.aclose()
        await server.close()


async def test_corrupt_image_is_a_fetch_error(tmp_path):
    img = jpeg()
    s = store(tmp_path, Fetcher(data=img[: len(img) // 2]))
    s.set_current({"a": "/p"})
    with pytest.raises(FetchError):
        await s.get("a", "row")

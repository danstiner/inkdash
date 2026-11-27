"""The artwork: catalog rules, rendering, the cache and the /art/ routes."""

import asyncio
import io
import re

import pytest
from aiohttp.test_utils import TestClient, TestServer
from PIL import Image

from inkdash_bridge import artrender
from inkdash_bridge.art import ArtStore, FetchError, load_catalog, public_catalog
from inkdash_bridge.server import make_app

from test_server import GOOD, OPTS, StubBridge

CATALOG = load_catalog()


def jpeg(w=400, h=300, dark_left=True) -> bytes:
    img = Image.new("RGB", (w, h), "white")
    if dark_left:
        img.paste((0, 0, 0), (0, 0, w // 4, h))
    out = io.BytesIO()
    img.save(out, format="JPEG")
    return out.getvalue()


# ---- the catalog

def test_catalog_ids_unique_and_url_safe():
    ids = [i["id"] for i in CATALOG]
    assert len(ids) == len(set(ids))
    assert all(re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", i) for i in ids)


def test_catalog_has_what_the_caption_and_credits_need():
    for item in CATALOG:
        for key in ("title", "artist", "shortArtist", "date", "credit", "source", "image"):
            assert item.get(key), (item["id"], key)
        assert item["image"].startswith("https://"), item["id"]


def test_catalog_crop_and_focus_are_fractions():
    for item in CATALOG:
        l, t, r, b = item.get("crop", [0, 0, 1, 1])
        assert 0 <= l < r <= 1 and 0 <= t < b <= 1, item["id"]
        if "focus" in item:
            assert all(0 <= v <= 1 for v in item["focus"]), item["id"]


def test_catalog_zoom_only_zooms_out():
    for item in CATALOG:
        if "zoom" in item:
            assert 0 < item["zoom"] < 1, item["id"]


def test_catalog_licenses_are_open():
    for item in CATALOG:
        assert "CC0" in item["credit"] or "public domain" in item["credit"].lower(), item["id"]


def test_builtin_works_are_in_the_catalog():
    assert {i["id"] for i in CATALOG if i.get("builtin")} == {"great-wave", "three-trees", "rhinoceros"}


def test_public_catalog_hides_the_render_settings():
    item = public_catalog(CATALOG)["items"][0]
    assert {"id", "title", "rev"} <= item.keys()
    assert not {"image", "crop", "focus", "builtin"} & item.keys()


def test_rev_follows_the_render_inputs():
    item = {"image": "https://x/a.jpg", "crop": [0, 0, 1, 1], "focus": [0.5, 0.5]}
    assert artrender.rev(item) == artrender.rev(dict(item))
    assert artrender.rev(item) != artrender.rev({**item, "focus": [0.4, 0.5]})
    assert artrender.rev(item) != artrender.rev({**item, "crop": [0, 0, 1, 0.9]})
    assert artrender.rev(item) != artrender.rev({**item, "image": "https://x/b.jpg"})
    assert artrender.rev(item) != artrender.rev({**item, "zoom": 0.66})


def test_rev_unchanged_without_zoom():
    # Works that don't zoom keep their rev, so their cached renders stay valid.
    item = {"image": "https://x/a.jpg", "crop": [0, 0, 1, 1], "focus": [0.5, 0.5]}
    assert artrender.rev(item) == artrender.rev({**item, "zoom": 1})


# ---- rendering

def test_renditions_sizes_and_greyscale():
    with Image.open(io.BytesIO(jpeg())) as src:
        out = artrender.renditions(src, {"image": "x"})
    assert out["panel"].size == (600, 682)
    assert out["panel"].mode == "L"
    assert out["full"].size[0] <= 1760 and out["full"].size[1] <= 1000
    assert out["full"].size == (1333, 1000)


def test_png_drops_the_colour_profile():
    img = Image.new("L", (4, 4))
    img.info["icc_profile"] = b"rgb profile"
    with Image.open(io.BytesIO(artrender.png_bytes(img))) as out:
        assert "icc_profile" not in out.info


def test_default_focus_is_the_ink():
    # A wide image with the ink at the left: the panel takes the left end.
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        panel = artrender.renditions(src, {"image": "x"})["panel"]
    assert panel.getpixel((10, 300)) < 50
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        panel = artrender.renditions(src, {"image": "x", "focus": [1, 0.5]})["panel"]
    assert panel.getpixel((10, 300)) > 200


def test_cut_around_zooms_out_onto_white_paper():
    img = Image.new("L", (1000, 500), 0)                 # all ink
    cut = artrender.cut_around(img, (0.5, 0.5), 0.88, zoom=0.5)
    assert cut.size == (880, 1000)                       # (440 x 500) / 0.5
    assert cut.getpixel((440, 10)) == 255                # paper above the image
    assert cut.getpixel((440, 990)) == 255               # and below
    assert cut.getpixel((440, 500)) == 0                 # the image, centred
    assert cut.getpixel((5, 500)) == 0                   # still 880 of its 1000 px wide


def test_zoom_shows_more_of_a_wide_work():
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        plain = artrender.renditions(src, {"image": "x"})["panel"]
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        zoomed = artrender.renditions(src, {"image": "x", "zoom": 0.5})["panel"]
    assert zoomed.size == plain.size == (600, 682)
    assert zoomed.getpixel((300, 5)) > 250               # paper at the top
    ink = lambda im: sum(1 for v in im.tobytes() if v < 128)
    assert ink(zoomed) < ink(plain)                       # the dark quarter is smaller in a wider view


def test_cut_around_keeps_the_aspect_inside_the_image():
    img = Image.new("L", (1000, 500))
    cut = artrender.cut_around(img, (0.0, 0.5), 0.88)
    assert cut.size == (440, 500)
    tall = artrender.cut_around(Image.new("L", (400, 1000)), (0.5, 1.0), 0.88)
    assert tall.size == (400, 455)


# ---- the store

class Fetcher:
    def __init__(self, fail: dict | None = None):
        self.calls: list[str] = []
        self.fail = fail or {}

    async def __call__(self, url):
        self.calls.append(url)
        status = self.fail.get(url)
        if status:
            if isinstance(status, list):
                s = status.pop(0)
                if s is None:
                    return jpeg()
                raise FetchError(s, f"HTTP {s}")
            raise FetchError(status, f"HTTP {status}")
        return jpeg()


ITEMS = [{"id": "a-one", "title": "A", "image": "https://x/a.jpg", "rev": "r1"},
         {"id": "b-two", "title": "B", "image": "https://x/b.jpg", "rev": "r2"}]


async def test_store_renders_once_for_both_kinds(tmp_path):
    fetch = Fetcher()
    store = ArtStore(ITEMS, tmp_path, fetch)
    panel = await store.get("a-one", "panel")
    full = await store.get("a-one", "full")
    assert panel.name == "a-one-r1-panel.png" and full.name == "a-one-r1-full.png"
    with Image.open(panel) as img:
        assert img.size == (600, 682)
    assert fetch.calls == ["https://x/a.jpg"]


async def test_store_concurrent_requests_fetch_once(tmp_path):
    fetch = Fetcher()
    store = ArtStore(ITEMS, tmp_path, fetch)
    await asyncio.gather(store.get("a-one", "panel"), store.get("a-one", "full"))
    assert fetch.calls == ["https://x/a.jpg"]


async def test_store_unknown_id_or_kind(tmp_path):
    store = ArtStore(ITEMS, tmp_path, Fetcher())
    assert await store.get("nope", "panel") is None
    assert await store.get("a-one", "thumb") is None


async def test_store_drops_other_revs_of_the_same_work(tmp_path):
    (tmp_path / "a-one-old-panel.png").write_bytes(b"x")
    (tmp_path / "a-one-old-full.png").write_bytes(b"x")
    (tmp_path / "a-one-two-old-panel.png").write_bytes(b"x")     # another work's file
    store = ArtStore(ITEMS, tmp_path, Fetcher())
    await store.get("a-one", "panel")
    assert sorted(p.name for p in tmp_path.iterdir()) == [
        "a-one-r1-full.png", "a-one-r1-panel.png", "a-one-two-old-panel.png"]


async def test_warm_renders_all_and_skips_failures(tmp_path):
    fetch = Fetcher(fail={"https://x/a.jpg": 404})
    naps = []

    async def sleep(s):
        naps.append(s)

    store = ArtStore(ITEMS, tmp_path, fetch, sleep=sleep)
    await store.warm(pause_s=1)
    assert not store.cached(ITEMS[0])
    assert store.cached(ITEMS[1])
    await store.warm(pause_s=1)                       # a second pass retries only what's missing
    assert fetch.calls == ["https://x/a.jpg", "https://x/b.jpg", "https://x/a.jpg"]


async def test_warm_backs_off_when_rate_limited(tmp_path):
    fetch = Fetcher(fail={"https://x/a.jpg": [429, None]})
    naps = []

    async def sleep(s):
        naps.append(s)

    store = ArtStore(ITEMS, tmp_path, fetch, sleep=sleep)
    await store.warm(pause_s=1, backoff_s=300)
    assert store.cached(ITEMS[0]) and store.cached(ITEMS[1])
    assert naps[0] == 300


# ---- the routes

async def _client(store):
    client = TestClient(TestServer(make_app(StubBridge({}), OPTS, art=store)))
    await client.start_server()
    return client


async def test_art_routes_need_the_token(tmp_path):
    client = await _client(ArtStore(ITEMS, tmp_path, Fetcher()))
    try:
        assert (await client.get("/art/catalog.json")).status == 401
        assert (await client.get("/art/a-one-panel.png")).status == 401
    finally:
        await client.close()


async def test_art_catalog_route(tmp_path):
    client = await _client(ArtStore(ITEMS, tmp_path, Fetcher()))
    try:
        r = await client.get("/art/catalog.json", headers=GOOD)
        assert r.status == 200
        assert await r.json() == {"items": [{"id": "a-one", "title": "A", "rev": "r1"},
                                            {"id": "b-two", "title": "B", "rev": "r2"}]}
    finally:
        await client.close()


async def test_art_image_route(tmp_path):
    client = await _client(ArtStore(ITEMS, tmp_path, Fetcher()))
    try:
        r = await client.get("/art/a-one-panel.png?v=r1", headers=GOOD)
        assert r.status == 200
        assert r.headers["Content-Type"] == "image/png"
        assert "immutable" in r.headers["Cache-Control"]
        with Image.open(io.BytesIO(await r.read())) as img:
            assert img.size == (600, 682)
        assert (await client.get("/art/a-one-full.png", headers=GOOD)).status == 200
        assert (await client.get("/art/nope-panel.png", headers=GOOD)).status == 404
        assert (await client.get("/art/a-one-thumb.png", headers=GOOD)).status == 404
    finally:
        await client.close()


async def test_art_image_route_when_the_source_is_down(tmp_path):
    client = await _client(ArtStore(ITEMS, tmp_path, Fetcher(fail={"https://x/a.jpg": 503})))
    try:
        r = await client.get("/art/a-one-panel.png", headers=GOOD)
        assert r.status == 503
        assert r.headers["Retry-After"] == "60"
    finally:
        await client.close()


def test_no_art_routes_without_a_store():
    app = make_app(StubBridge({}), OPTS)
    assert not [r for r in app.router.routes() if "/art/" in str(r.resource)]

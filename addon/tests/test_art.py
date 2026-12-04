"""The artwork: catalog rules, rendering, the cache and the /art/ routes."""

import asyncio
import io
import re

import pytest
from aiohttp.test_utils import TestClient, TestServer
from PIL import Image, ImageOps

from inkdash_bridge import artrender
from inkdash_bridge.art import ArtStore, FetchError, load_catalog, load_schedule, public_catalog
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
            assert 0 < item["zoom"] <= 1, item["id"]


def test_catalog_focus_only_with_a_cut():
    # Without zoom the panel shows the whole work, so a focus would do nothing.
    for item in CATALOG:
        if "focus" in item:
            assert "zoom" in item, item["id"]


def test_catalog_licenses_are_open():
    for item in CATALOG:
        assert "CC0" in item["credit"] or "public domain" in item["credit"].lower(), item["id"]


def test_builtin_works_are_in_the_catalog():
    assert {i["id"] for i in CATALOG if i.get("builtin")} == {"great-wave", "three-trees", "rhinoceros"}


def test_schedule_names_catalog_works_once_each_from_its_start():
    from datetime import date
    schedule = load_schedule()
    assert schedule["start"] == "2026-12-04" and date.fromisoformat(schedule["start"])
    ids = schedule["ids"]
    assert ids[:2] == ["hokusai-asakusa-honganji", "great-wave"]     # these days have shown: never reorder
    assert set(ids) <= {i["id"] for i in CATALOG}
    assert len(ids) == len(set(ids))
    assert public_catalog(CATALOG, schedule)["schedule"] == {"start": "2026-12-04", "ids": ids}
    assert "schedule" not in public_catalog(CATALOG)


def test_no_schedule_in_a_catalog_without_one(tmp_path):
    for body in ('{"items": []}', '{"items": [], "schedule": {"start": "2026-12-04", "ids": []}}'):
        (tmp_path / "c.json").write_text(body)
        assert load_schedule(tmp_path / "c.json") is None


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
    assert artrender.rev(item) != artrender.rev({**item, "zoom": 1})     # the whole work vs a cut
    assert artrender.rev(item) != artrender.rev({**item, "panelCrop": [0, 0, 1, 0.9]})
    assert artrender.rev(item) != artrender.rev({**item, "tone": "none"})
    assert artrender.rev({**item, "panelCrop": [0, 0, 1, 0.9]}) != artrender.rev({**item, "panelCrop": [0, 0, 1, 0.8]})
    # Works without the newer fields keep the key they have always had: adding the
    # fields re-downloaded nothing.
    import hashlib, json
    old_key = [artrender.RENDER_VERSION, "https://x/a.jpg", None, None, None]
    assert artrender.rev({"image": "https://x/a.jpg"}) == hashlib.sha1(json.dumps(old_key).encode()).hexdigest()[:10]


def test_panel_crop_cuts_the_panel_only():
    # Left half black, right half white: the panel is cut to the black half, the full view keeps both.
    src = Image.new("RGB", (400, 300), "white")
    src.paste((0, 0, 0), (0, 0, 200, 300))
    out = artrender.renditions(src, {"image": "x", "tone": "none", "panelCrop": [0, 0, 0.5, 1]})
    panel = out["panel"]                                        # the black half, white paper at its sides
    assert {panel.getpixel((panel.width // 2, y)) for y in (5, panel.height // 2, panel.height - 5)} == {0}
    assert out["full"].getpixel((5, 5)) == 0 and out["full"].getpixel((out["full"].width - 5, 5)) == 255
    assert out["full"].width / out["full"].height == pytest.approx(400 / 300, rel=0.01)
    # With crop too, the full view takes crop and the panel takes panelCrop.
    both = artrender.renditions(src, {"image": "x", "tone": "none", "crop": [0.25, 0, 1, 1], "panelCrop": [0.5, 0, 1, 1]})
    assert both["panel"].getextrema() == (255, 255)
    assert both["full"].getpixel((5, 5)) == 0 and both["full"].getpixel((both["full"].width - 5, 5)) == 255


def test_tone_none_keeps_the_scans_greys():
    src = Image.new("RGB", (400, 500), (200, 190, 170))          # aged paper
    src.paste((60, 60, 60), (100, 100, 300, 400))                # grey ink
    kept = artrender.renditions(src, {"image": "x", "tone": "none"})["full"]
    paper, ink = ImageOps.grayscale(src).getpixel((5, 5)), ImageOps.grayscale(src).getpixel((200, 250))
    assert (kept.getpixel((5, 5)), kept.getpixel((kept.width // 2, kept.height // 2))) == (paper, ink)
    # By default the greys are stretched a quarter of the way: the paper a little lighter, the ink a little darker.
    part = artrender.renditions(src, {"image": "x"})["full"]
    assert artrender.BRIGHTEN == 0.25
    assert abs(part.getpixel((5, 5)) - (paper + (255 - paper) * 0.25)) <= 1
    assert abs(part.getpixel((part.width // 2, part.height // 2)) - ink * 0.75) <= 1
    whole = artrender.tone(src)
    assert (whole.getpixel((5, 5)), whole.getpixel((200, 250))) == (255, 0)


def test_a_cut_stays_put_whatever_the_tone():
    # Faint ink low on aged paper: the cut is found on the stretched greys for both tones.
    src = Image.new("RGB", (400, 1600), (200, 190, 170))
    src.paste((120, 120, 120), (100, 1300, 300, 1500))
    a = artrender.renditions(src, {"image": "x", "zoom": 1})["panel"]
    b = artrender.renditions(src, {"image": "x", "zoom": 1, "tone": "none"})["panel"]
    dark = lambda im: [y for y in range(im.height) if im.getpixel((300, y)) < 150][:1]      # noqa: E731
    assert dark(a) == dark(b) != []


# ---- rendering

def test_renditions_sizes_and_greyscale():
    with Image.open(io.BytesIO(jpeg())) as src:
        out = artrender.renditions(src, {"image": "x"})
    assert out["panel"].size == (600, 450)     # a 4:3 source at its own height
    assert out["panel"].mode == "L"
    assert out["full"].size[0] <= 1798 and out["full"].size[1] <= 1188     # the gallery's picture box
    assert out["full"].size == (1584, 1188)


def test_png_drops_the_colour_profile():
    img = Image.new("L", (4, 4))
    img.info["icc_profile"] = b"rgb profile"
    with Image.open(io.BytesIO(artrender.png_bytes(img))) as out:
        assert "icc_profile" not in out.info


def test_default_panel_is_the_whole_work():
    # A wide image, ink on its left half: all of it shows, full width, at its own
    # height (the display sets it at the top of its column).
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        panel = artrender.renditions(src, {"image": "x"})["panel"]
    assert panel.size == (600, 150)
    assert panel.getpixel((10, 10)) < 50 and panel.getpixel((10, 140)) < 50      # the ink, at the left edge
    assert panel.getpixel((590, 75)) > 200                                       # the paper half, at the right edge


def test_whole_work_centres_a_tall_one():
    img = Image.new("L", (200, 1000), 0)
    assert artrender.whole(Image.new("L", (1000, 200), 0), 0.80).size == (1000, 200)     # a wide one: as it is
    out = artrender.whole(img, 0.80)
    assert out.size == (800, 1000)
    assert out.getpixel((10, 500)) == 255 and out.getpixel((790, 500)) == 255
    assert out.getpixel((400, 500)) == 0


def test_cut_focus_defaults_to_the_ink():
    # With zoom set, the panel is a cut: a wide image with the ink at the left
    # gives its left end, unless the focus says otherwise.
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        panel = artrender.renditions(src, {"image": "x", "zoom": 1})["panel"]
    assert panel.getpixel((10, 300)) < 50
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        panel = artrender.renditions(src, {"image": "x", "zoom": 1, "focus": [1, 0.5]})["panel"]
    assert panel.getpixel((10, 300)) > 200


def test_cut_around_zooms_out_onto_white_paper():
    img = Image.new("L", (1000, 500), 0)                 # all ink
    cut = artrender.cut_around(img, (0.5, 0.5), 0.80, zoom=0.5)
    assert cut.size == (800, 1000)                       # (400 x 500) / 0.5
    assert cut.getpixel((400, 10)) == 255                # paper above the image
    assert cut.getpixel((400, 990)) == 255               # and below
    assert cut.getpixel((400, 500)) == 0                 # the image, centred
    assert cut.getpixel((5, 500)) == 0                   # still 800 of its 1000 px wide


def test_zoom_shows_more_of_a_wide_work():
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        plain = artrender.renditions(src, {"image": "x", "zoom": 1})["panel"]
    with Image.open(io.BytesIO(jpeg(1200, 300))) as src:
        zoomed = artrender.renditions(src, {"image": "x", "zoom": 0.5})["panel"]
    assert zoomed.size == plain.size == (600, 750)
    assert zoomed.getpixel((300, 5)) > 250               # paper at the top
    ink = lambda im: sum(1 for v in im.tobytes() if v < 128)
    assert ink(zoomed) < ink(plain)                       # the dark quarter is smaller in a wider view


def test_cut_around_keeps_the_aspect_inside_the_image():
    img = Image.new("L", (1000, 500))
    cut = artrender.cut_around(img, (0.0, 0.5), 0.80)
    assert cut.size == (400, 500)
    tall = artrender.cut_around(Image.new("L", (400, 1000)), (0.5, 1.0), 0.80)
    assert tall.size == (400, 500)


# ---- the store

class Fetcher:
    def __init__(self, fail: dict | None = None):
        self.calls: list[str] = []
        self.fail = fail or {}

    async def __call__(self, url):
        self.calls.append(url)
        status = self.fail.get(url)
        if status:
            if isinstance(status, FetchError):
                raise status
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
        assert img.size == (600, 450)     # a 4:3 source at its own height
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


THREE = ITEMS + [{"id": "c-three", "title": "C", "image": "https://x/c.jpg", "rev": "r3"}]


async def test_prefetch_fetches_the_next_work_then_the_previous(tmp_path):
    fetch = Fetcher()
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0))
    store.prefetch_around("b-two")
    await store.drained()
    assert fetch.calls == ["https://x/c.jpg", "https://x/a.jpg"]          # tomorrow's first
    assert all(store.cached(i) for i in (THREE[0], THREE[2])) and not store.cached(THREE[1])


async def test_prefetch_takes_the_schedules_next_work_first(tmp_path):
    fetch = Fetcher()
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0),
                     schedule={"start": "2026-12-04", "ids": ["c-three", "a-one"]})
    store.prefetch_around("c-three")                                      # tomorrow is a-one by the schedule
    await store.drained()
    assert fetch.calls == ["https://x/a.jpg", "https://x/b.jpg"]          # a-one is also the catalog's next
    store.prefetch_around("a-one")                                        # the schedule's last day: neighbours only
    await store.drained()
    assert fetch.calls == ["https://x/a.jpg", "https://x/b.jpg", "https://x/c.jpg"]


async def test_prefetch_wraps_and_skips_what_is_cached(tmp_path):
    fetch = Fetcher()
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0))
    await store.get("a-one", "panel")
    store.prefetch_around("c-three")                                      # next is a-one: cached
    await store.drained()
    assert fetch.calls == ["https://x/a.jpg", "https://x/b.jpg"]


async def test_rate_limited_prefetch_stops_quietly(tmp_path):
    fetch = Fetcher(fail={"https://x/c.jpg": 429})
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0))
    store.prefetch_around("b-two")
    await store.drained()
    assert fetch.calls == ["https://x/c.jpg"]                             # gave up on a-one too
    assert not store.cached(THREE[2]) and not store.cached(THREE[0])


async def test_a_failing_neighbour_does_not_stop_the_other(tmp_path):
    fetch = Fetcher(fail={"https://x/c.jpg": 404})
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0))
    store.prefetch_around("b-two")
    await store.drained()
    assert fetch.calls == ["https://x/c.jpg", "https://x/a.jpg"] and store.cached(THREE[0])


async def test_cache_stays_under_its_limit_dropping_the_least_recently_used(tmp_path):
    import os
    one = ArtStore(THREE, tmp_path / "probe", Fetcher())
    await one.get("a-one", "panel")
    work = sum(f.stat().st_size for f in (tmp_path / "probe").iterdir())    # one work's two files
    store = ArtStore(THREE, tmp_path / "cache", Fetcher(), limit_bytes=int(work * 2.5))
    await store.get("a-one", "panel")
    await store.get("b-two", "panel")
    for f in (tmp_path / "cache").iterdir():                               # both used an hour ago
        os.utime(f, (f.stat().st_atime - 3600, f.stat().st_mtime - 3600))
    await store.get("a-one", "full")                                       # a-one used again now
    await store.get("c-three", "panel")                                    # over the limit: b-two goes
    assert store.cached(THREE[0]) and store.cached(THREE[2]) and not store.cached(THREE[1])


async def test_a_work_larger_than_the_limit_is_still_kept(tmp_path):
    store = ArtStore(THREE, tmp_path, Fetcher(), limit_bytes=1)
    assert await store.get("a-one", "panel") is not None and store.cached(THREE[0])
    await store.get("b-two", "panel")
    assert store.cached(THREE[1]) and not store.cached(THREE[0])


async def test_trim_at_startup_brings_an_old_cache_under_the_limit(tmp_path):
    big = ArtStore(THREE, tmp_path, Fetcher())
    for i in THREE:
        await big.get(i["id"], "panel")
    store = ArtStore(THREE, tmp_path, Fetcher(), limit_bytes=1)
    store.trim()
    assert list(tmp_path.glob("*.png")) == []


async def test_store_has_no_warm_up(tmp_path):
    assert not hasattr(ArtStore(THREE, tmp_path, Fetcher()), "warm")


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
            assert img.size == (600, 450)     # a 4:3 source at its own height
        assert (await client.get("/art/a-one-full.png", headers=GOOD)).status == 200
        assert (await client.get("/art/nope-panel.png", headers=GOOD)).status == 404
        assert (await client.get("/art/a-one-thumb.png", headers=GOOD)).status == 404
    finally:
        await client.close()


async def test_serving_a_work_prefetches_its_neighbours(tmp_path):
    fetch = Fetcher()
    store = ArtStore(THREE, tmp_path, fetch, sleep=lambda s: asyncio.sleep(0))
    client = await _client(store)
    try:
        assert (await client.get("/art/b-two-panel.png", headers=GOOD)).status == 200
        await store.drained()
        assert fetch.calls == ["https://x/b.jpg", "https://x/c.jpg", "https://x/a.jpg"]
    finally:
        await client.close()


async def test_art_image_route_when_the_source_is_down(tmp_path):
    store = ArtStore(ITEMS, tmp_path, Fetcher(fail={"https://x/a.jpg": 503}), rand=lambda: 0.0)
    client = await _client(store)
    try:
        r = await client.get("/art/a-one-panel.png", headers=GOOD)
        assert r.status == 503
        assert r.headers["Retry-After"] == "60"
    finally:
        await client.close()
        await store.aclose()


async def test_art_image_route_while_backing_off_gives_the_time_left(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": 429})
    store = ArtStore(ITEMS, tmp_path, fetch, clock=clock, sleep=clock.sleep, rand=lambda: 0.0)
    client = await _client(store)
    try:
        assert (await client.get("/art/a-one-panel.png", headers=GOOD)).headers["Retry-After"] == "60"
        clock.t += 20.5
        r = await client.get("/art/a-one-full.png", headers=GOOD)
        assert r.status == 503 and r.headers["Retry-After"] == "40"     # rounded up
        assert fetch.calls == ["https://x/a.jpg"]                         # not asked again
    finally:
        await client.close()
        await store.aclose()


async def test_art_image_route_when_the_source_refuses_the_work(tmp_path):
    store = ArtStore(ITEMS, tmp_path, Fetcher(fail={"https://x/a.jpg": 404}))
    client = await _client(store)
    try:
        r = await client.get("/art/a-one-panel.png", headers=GOOD)
        assert r.status == 502 and "Retry-After" not in r.headers        # the display backs off itself
    finally:
        await client.close()
        await store.aclose()


def test_no_art_routes_without_a_store():
    app = make_app(StubBridge({}), OPTS)
    assert not [r for r in app.router.routes() if "/art/" in str(r.resource)]


# ---- failures: backoff per host, retries, the shared download

class Clock:
    """A fake monotonic clock. Its sleep() waits until release(), or passes the time
    at once with auto=True."""

    def __init__(self, auto=False):
        self.t = 1000.0
        self.auto = auto
        self.sleeps: list[float] = []
        self._wake = asyncio.Event()

    def __call__(self):
        return self.t

    async def sleep(self, s):
        self.sleeps.append(s)
        if self.auto:
            self.t += s
        else:
            await self._wake.wait()
            self._wake.clear()
        await asyncio.sleep(0)

    def release(self):
        self._wake.set()


WIKI = [{"id": "a-one", "title": "A", "image": "https://x/a.jpg", "rev": "r1"},
        {"id": "b-two", "title": "B", "image": "https://x/b.jpg", "rev": "r2"},
        {"id": "y-one", "title": "Y", "image": "https://y/y.jpg", "rev": "r3"}]


def store_with(tmp_path, fetch, clock, items=WIKI):
    return ArtStore(items, tmp_path, fetch, clock=clock, sleep=clock.sleep, rand=lambda: 0.0)


async def unavailable(store, art_id, kind="panel") -> FetchError:
    with pytest.raises(FetchError) as e:
        await store.get(art_id, kind)
    return e.value


async def test_a_rate_limited_host_is_left_alone_while_it_backs_off(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": 429})
    store = store_with(tmp_path, fetch, clock)
    try:
        assert (await unavailable(store, "a-one")).retry_after == 60
        clock.t += 30
        assert (await unavailable(store, "b-two")).retry_after == 30          # same host: not asked
        assert fetch.calls == ["https://x/a.jpg"]
        assert await store.get("y-one", "panel") is not None                  # another host is fine
    finally:
        await store.aclose()


async def test_backoff_honours_retry_after_seconds(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": FetchError(429, "HTTP 429", retry_after=900)})
    store = store_with(tmp_path, fetch, clock)
    try:
        assert (await unavailable(store, "a-one")).retry_after == 900
    finally:
        await store.aclose()


async def test_backoff_doubles_to_an_hour_and_success_resets_it(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": [503] * 8 + [None, 503]})
    store = store_with(tmp_path, fetch, clock)
    try:
        waits = []
        for _ in range(8):
            waits.append((await unavailable(store, "a-one")).retry_after)
            clock.t += waits[-1]
        assert waits == [60, 120, 240, 480, 960, 1920, 3600, 3600]
        assert await store.get("a-one", "panel") is not None
        store.path(WIKI[0], "panel").unlink()                                 # gone again
        assert (await unavailable(store, "a-one")).retry_after == 60
    finally:
        await store.aclose()


async def test_backoff_has_jitter(tmp_path):
    clock = Clock()
    store = ArtStore(WIKI, tmp_path, Fetcher(fail={"https://x/a.jpg": 429}),
                     clock=clock, sleep=clock.sleep, rand=lambda: 1.0)
    try:
        assert 60 < (await unavailable(store, "a-one")).retry_after <= 75
    finally:
        await store.aclose()


async def test_network_errors_back_off_too(tmp_path):
    clock = Clock()
    store = store_with(tmp_path, Fetcher(fail={"https://x/a.jpg": FetchError(None, "TimeoutError")}), clock)
    try:
        assert (await unavailable(store, "a-one")).retry_after == 60
    finally:
        await store.aclose()


async def test_a_refused_work_does_not_back_off_its_host(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": 404})
    store = store_with(tmp_path, fetch, clock)
    try:
        assert (await unavailable(store, "a-one")).retry_after is None
        assert await store.get("b-two", "panel") is not None
        await asyncio.sleep(0)
        assert clock.sleeps == []                                             # and no retry
    finally:
        await store.aclose()


async def test_the_wanted_work_is_retried_once_the_backoff_ends(tmp_path):
    clock = Clock(auto=True)
    fetch = Fetcher(fail={"https://x/a.jpg": [429, 503, None]})
    store = store_with(tmp_path, fetch, clock)
    try:
        await unavailable(store, "a-one")
        await store.retried()
        assert clock.sleeps == [60, 120]                                      # waited out each backoff
        assert fetch.calls == ["https://x/a.jpg"] * 3
        assert store.cached(WIKI[0])
        assert await store.get("a-one", "full") is not None and len(fetch.calls) == 3
    finally:
        await store.aclose()


async def test_a_work_asked_for_while_backing_off_is_fetched_when_it_ends(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": [429, None]})
    store = store_with(tmp_path, fetch, clock)
    try:
        await unavailable(store, "a-one")
        await unavailable(store, "b-two")                                     # failed fast
        assert fetch.calls == ["https://x/a.jpg"]
        clock.t += 60
        clock.release()
        await store.retried()
        assert fetch.calls == ["https://x/a.jpg", "https://x/a.jpg", "https://x/b.jpg"]
        assert store.cached(WIKI[0]) and store.cached(WIKI[1])
    finally:
        await store.aclose()


async def test_a_refused_work_is_not_retried(tmp_path):
    clock = Clock(auto=True)
    fetch = Fetcher(fail={"https://x/a.jpg": 404})
    store = store_with(tmp_path, fetch, clock)
    try:
        await unavailable(store, "a-one")
        await store.retried()
        assert fetch.calls == ["https://x/a.jpg"]
    finally:
        await store.aclose()


async def test_prefetching_is_not_retried_in_the_background(tmp_path):
    clock = Clock(auto=True)
    fetch = Fetcher(fail={"https://x/b.jpg": 429})
    store = store_with(tmp_path, fetch, clock)
    try:
        store.prefetch_around("a-one")                                        # next b-two, then y-one
        await store.drained()
        await store.retried()
        assert fetch.calls == ["https://x/b.jpg", "https://y/y.jpg"]          # other host still fetched
    finally:
        await store.aclose()


class Gate:
    """A fetch that waits until opened, then fails (or succeeds) for every caller."""

    def __init__(self, error=None):
        self.calls = 0
        self.error = error
        self.open = asyncio.Event()

    async def __call__(self, url):
        self.calls += 1
        await self.open.wait()
        if self.error:
            raise self.error
        return jpeg()


async def test_waiting_requests_share_one_failed_download(tmp_path):
    clock = Clock()
    fetch = Gate(FetchError(429, "HTTP 429"))
    store = store_with(tmp_path, fetch, clock)
    try:
        waits = [asyncio.create_task(store.get("a-one", k)) for k in ("panel", "full", "panel")]
        await asyncio.sleep(0.01)
        fetch.open.set()
        results = await asyncio.gather(*waits, return_exceptions=True)
        assert fetch.calls == 1
        assert all(isinstance(r, FetchError) and r.retry_after == 60 for r in results)
    finally:
        await store.aclose()


async def test_waiting_requests_share_one_download(tmp_path):
    clock = Clock()
    fetch = Gate()
    store = store_with(tmp_path, fetch, clock)
    try:
        waits = [asyncio.create_task(store.get("a-one", k)) for k in ("panel", "full")]
        await asyncio.sleep(0.01)
        fetch.open.set()
        panel, full = await asyncio.gather(*waits)
        assert fetch.calls == 1 and panel.exists() and full.exists()
    finally:
        await store.aclose()


async def test_a_cancelled_request_does_not_cancel_the_download(tmp_path):
    clock = Clock()
    fetch = Gate()
    store = store_with(tmp_path, fetch, clock)
    try:
        first = asyncio.create_task(store.get("a-one", "panel"))
        await asyncio.sleep(0.01)
        first.cancel()                                                       # the display hung up
        second = asyncio.create_task(store.get("a-one", "full"))
        await asyncio.sleep(0.01)
        fetch.open.set()
        assert (await second).exists() and fetch.calls == 1
    finally:
        await store.aclose()


# ---- the download itself

def test_retry_after_seconds_or_date():
    from datetime import datetime, timezone
    from inkdash_bridge.art import retry_after_s
    now = datetime(2026, 11, 29, 12, 0, 0, tzinfo=timezone.utc)
    assert retry_after_s("120", now) == 120
    assert retry_after_s("Sun, 29 Nov 2026 12:05:00 GMT", now) == 300
    assert retry_after_s("Sun, 29 Nov 2026 11:00:00 GMT", now) == 0          # already past
    assert retry_after_s(None, now) is None
    assert retry_after_s("soon", now) is None
    assert retry_after_s("-5", now) is None


async def _upstream(handler):
    from aiohttp import ClientSession, web
    app = web.Application()
    app.router.add_get("/{name}", handler)
    server = TestServer(app)
    await server.start_server()
    return server, ClientSession()


async def test_downloads_say_who_is_asking(tmp_path):
    from aiohttp import web
    from inkdash_bridge.art import http_fetcher
    seen = {}

    async def handler(request):
        seen["ua"] = request.headers.get("User-Agent")
        return web.Response(body=b"img")

    server, session = await _upstream(handler)
    try:
        assert await http_fetcher(session)(str(server.make_url("/a.jpg"))) == b"img"
    finally:
        await session.close()
        await server.close()
    ua = seen["ua"]
    # Wikimedia's policy: a name and version, then what the client is.
    assert re.fullmatch(r"[a-z][a-z-]+/\d+\.\d+ \([^()]{10,}\)", ua), ua
    for private in ("inkdash", "dan", "stiner", "@", "http", ".com", ".lan", "local"):
        assert private not in ua.lower(), ua


async def test_a_refusal_carries_retry_after_and_no_query_string(tmp_path):
    from aiohttp import web
    from inkdash_bridge.art import http_fetcher

    async def handler(request):
        return web.Response(status=429, headers={"Retry-After": "120"})

    server, session = await _upstream(handler)
    try:
        with pytest.raises(FetchError) as e:
            await http_fetcher(session)(str(server.make_url("/a.jpg")) + "?token=s3cret")
    finally:
        await session.close()
        await server.close()
    assert e.value.status == 429 and e.value.retry_after == 120
    assert "s3cret" not in str(e.value) and "a.jpg" in str(e.value)


# ---- fix round 1

async def test_a_newer_work_is_retried_before_an_old_failing_one(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": 503})                          # yesterday's: always fails
    store = store_with(tmp_path, fetch, clock)
    try:
        await unavailable(store, "a-one")
        clock.t += 30
        await unavailable(store, "b-two")                                     # today's, queued behind it
        clock.t += 30
        clock.release()
        for _ in range(200):
            await asyncio.sleep(0.01)
            if store.cached(WIKI[1]):
                break
        assert store.cached(WIKI[1])
        assert fetch.calls[:2] == ["https://x/a.jpg", "https://x/b.jpg"]      # b-two first on retry
    finally:
        await store.aclose()


async def test_works_no_longer_asked_for_are_given_up(tmp_path):
    clock = Clock(auto=True)
    fetch = Fetcher(fail={"https://x/a.jpg": 503})
    store = store_with(tmp_path, fetch, clock)
    try:
        await unavailable(store, "a-one")
        await asyncio.wait_for(store.retried(), 1)                           # ends: not asked for in 2 h
        assert 1 < len(fetch.calls) < 10
        assert clock.t - 1000 <= 2 * 3600 + 3600
    finally:
        await store.aclose()


async def test_a_closed_store_starts_nothing(tmp_path):
    clock = Clock()
    fetch = Fetcher(fail={"https://x/a.jpg": 429})
    store = store_with(tmp_path, fetch, clock)
    await store.aclose()
    with pytest.raises(FetchError):
        await store.get("b-two", "panel")
    store.prefetch_around("a-one")
    store._retry_later(WIKI[0])
    assert fetch.calls == []
    assert store._worker is None and not store._retriers and not store._downloads


def test_retry_after_ignores_non_ascii_digits():
    from datetime import datetime, timezone
    from inkdash_bridge.art import retry_after_s
    assert retry_after_s("²", datetime(2026, 11, 29, tzinfo=timezone.utc)) is None


class Garbage:
    def __init__(self):
        self.calls = 0

    async def __call__(self, url):
        self.calls += 1
        return b"not an image"


async def test_an_unreadable_image_is_a_502_and_not_a_backoff(tmp_path):
    from inkdash_bridge.art import BackingOff
    clock = Clock()
    fetch = Garbage()
    store = store_with(tmp_path, fetch, clock)
    client = await _client(store)
    try:
        r = await client.get("/art/a-one-panel.png", headers=GOOD)
        assert r.status == 502 and "Retry-After" not in r.headers          # the display backs off itself
        with pytest.raises(FetchError) as e:
            await store.get("b-two", "panel")
        assert not isinstance(e.value, BackingOff) and fetch.calls == 2       # its host isn't blamed
        await asyncio.sleep(0)
        assert clock.sleeps == []                                             # nor retried
    finally:
        await client.close()
        await store.aclose()

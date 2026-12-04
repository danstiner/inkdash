"""The artwork catalog and its rendered images, served to the dashboard.

The catalog (art/catalog.json in this package) lists works with their source
images: CC0 or public domain scans from museum open-access collections. Each
image is downloaded once, rendered (artrender) and cached as
<cache>/<id>-<rev>-panel.png and -full.png; the source is not kept. A
background pass fills the cache one download at a time, and a request for an
image not yet cached renders it on the spot.

A host that refuses a download (429, 5xx, no answer) is left alone for a while:
a minute, doubling to an hour, longer if it sends Retry-After. Requests for its
works fail at once meanwhile, and the works the display asked for are
downloaded when the wait is over.
"""

import asyncio
import io
import json
import logging
import math
import random
import time
from collections.abc import Awaitable, Callable
from datetime import date, datetime, timezone
from email.utils import parsedate_to_datetime
from pathlib import Path
from urllib.parse import urlsplit

from PIL import Image

from . import artrender

CATALOG = Path(__file__).parent / "art" / "catalog.json"
KINDS = ("panel", "full")
# About 1 MB a work (a 600 x 682 panel, ~280 KB, and a 1696 x 1000 gallery image,
# ~790 KB): some 9 works, today's and its neighbours with room for browsing.
CACHE_LIMIT_BYTES = 10 * 1024 * 1024
# What the app needs for the caption and the gallery; image, crop and focus stay here.
PUBLIC = ("id", "title", "artist", "shortArtist", "date", "medium", "credit", "source")
# Sent with every art download. Wikimedia asks for "name/version (what it is)"; this
# names no one, so it carries no contact details either.
USER_AGENT = "home-art-frame/1.0 (self-hosted e-ink picture frame; a few images a day)"
BACKOFF_FIRST_S = 60.0
BACKOFF_CAP_S = 3600.0
BACKOFF_JITTER = 0.25                     # up to this fraction longer, below the cap
RETRY_AFTER_MAX_S = 24 * 3600.0           # a longer Retry-After is taken as this
RETRY_WANTED_S = 2 * 3600.0               # a work not asked for in this long isn't retried

log = logging.getLogger(__name__)


class FetchError(Exception):
    """A download that failed: its HTTP status (None: no answer) and, for a refusal,
    the seconds the server asked us to wait (Retry-After)."""

    def __init__(self, status: int | None, message: str, retry_after: float | None = None):
        super().__init__(message)
        self.status = status
        self.retry_after = retry_after

    @property
    def transient(self) -> bool:
        """Worth trying again later: no answer, rate limited, or a server error."""
        return self.status is None or self.status == 429 or self.status >= 500


class BadImage(FetchError):
    """Downloaded, but not an image that renders: trying again soon won't help."""

    def __init__(self, message: str):
        super().__init__(None, message)

    @property
    def transient(self) -> bool:
        return False


class BackingOff(FetchError):
    """The work's host is being left alone; retry_after is the time left."""

    def __init__(self, host: str, retry_after: float):
        super().__init__(None, f"{host} is backing off for {math.ceil(retry_after)} s", retry_after)


def retry_after_s(value: str | None, now: datetime) -> float | None:
    """A Retry-After header's wait in seconds: delay-seconds or an HTTP date."""
    if not value:
        return None
    value = value.strip()
    if value.isascii() and value.isdigit():
        return float(value)
    try:
        when = parsedate_to_datetime(value)
    except (TypeError, ValueError):
        return None
    if when.tzinfo is None:
        when = when.replace(tzinfo=timezone.utc)
    return max(0.0, (when - now).total_seconds())


def safe_url(url: str) -> str:
    """The URL as logged: without its query or fragment, which may hold a key."""
    return urlsplit(url)._replace(query="", fragment="").geturl()


class HostBackoff:
    """Exponential backoff per host: BACKOFF_FIRST_S after a refusal, doubling to
    BACKOFF_CAP_S, with jitter; a Retry-After makes it at least that long. Reset by
    a success."""

    def __init__(self, clock: Callable[[], float], rand: Callable[[], float]):
        self._clock = clock
        self._rand = rand
        self._failures: dict[str, int] = {}
        self._until: dict[str, float] = {}

    def remaining(self, host: str) -> float:
        return max(0.0, self._until.get(host, 0.0) - self._clock())

    def failed(self, host: str, retry_after: float | None = None) -> float:
        n = self._failures.get(host, 0)
        self._failures[host] = n + 1
        step = BACKOFF_FIRST_S * 2 ** min(n, 32)
        wait = min(BACKOFF_CAP_S, step * (1 + BACKOFF_JITTER * self._rand()))
        if retry_after is not None:
            wait = max(wait, min(retry_after, RETRY_AFTER_MAX_S))
        self._until[host] = self._clock() + wait
        return wait

    def succeeded(self, host: str) -> None:
        self._failures.pop(host, None)
        self._until.pop(host, None)


def load_catalog(path: Path = CATALOG) -> list[dict]:
    items = json.loads(Path(path).read_text())["items"]
    return [{**item, "rev": artrender.rev(item)} for item in items]


def load_schedule(path: Path = CATALOG) -> dict | None:
    """The artwork of each day, {"start": ISO date, "ids": [...]}: ids[n] is the work for n days
    after start. None without one."""
    schedule = json.loads(Path(path).read_text()).get("schedule")
    if not schedule or not schedule.get("ids"):
        return None
    date.fromisoformat(schedule["start"])     # a bad date fails here, at startup
    return {"start": schedule["start"], "ids": list(schedule["ids"])}


def public_catalog(items: list[dict], schedule: dict | None = None) -> dict:
    out: dict = {"items": [{k: item[k] for k in (*PUBLIC, "rev") if k in item} for item in items]}
    if schedule:
        out["schedule"] = schedule
    return out


class ArtStore:
    def __init__(self, items: list[dict], cache_dir: Path,
                 fetch: Callable[[str], Awaitable[bytes]],
                 sleep: Callable[[float], Awaitable[None]] = asyncio.sleep,
                 limit_bytes: int = CACHE_LIMIT_BYTES,
                 clock: Callable[[], float] = time.monotonic,
                 rand: Callable[[], float] = random.random,
                 schedule: dict | None = None):
        self.items = items
        self.schedule = schedule          # the artwork of each day, or None (load_schedule)
        self._by_id = {item["id"]: item for item in items}
        self._cache = Path(cache_dir)
        self._fetch = fetch
        self._sleep = sleep
        self._limit = limit_bytes
        self._clock = clock
        self._backoff = HostBackoff(clock, rand)
        self._downloads: dict[str, asyncio.Task] = {}   # one download per work at a time
        self._wanted: list[str] = []                     # neighbours waiting to be prefetched
        self._worker: asyncio.Task | None = None
        self._retry: dict[str, dict[str, float]] = {}    # host -> {work: last asked for}
        self._retriers: dict[str, asyncio.Task] = {}
        self._closed = False

    def path(self, item: dict, kind: str) -> Path:
        return self._cache / f"{item['id']}-{item['rev']}-{kind}.png"

    def cached(self, item: dict) -> bool:
        return all(self.path(item, k).exists() for k in KINDS)

    async def get(self, art_id: str, kind: str) -> Path | None:
        """The rendered file, rendering it first if needed; None for an unknown id or kind.
        Raises FetchError when the source can't be downloaded: BackingOff, with the
        time left, while its host is left alone. The work is then downloaded by
        itself once the host's wait is over."""
        item = self._by_id.get(art_id)
        if item is None or kind not in KINDS:
            return None
        if self.cached(item):
            for k in KINDS:                                # last used now, for the cache limit
                self.path(item, k).touch()
        else:
            try:
                await self._ensure(item)
            except FetchError as e:
                if isinstance(e, BackingOff):
                    self._retry_later(item)
                raise
        return self.path(item, kind)

    async def _ensure(self, item: dict) -> None:
        """Download and render the work unless cached. Callers waiting at the same
        time share one download, and its failure."""
        if self.cached(item):
            return
        if self._closed:
            raise FetchError(None, "the art store is closed")
        task = self._downloads.get(item["id"])
        if task is None:
            host = urlsplit(item["image"]).netloc.lower()
            left = self._backoff.remaining(host)
            if left > 0:
                raise BackingOff(host, left)
            task = asyncio.create_task(self._download(item, host))
            self._downloads[item["id"]] = task
            task.add_done_callback(lambda t, art_id=item["id"]: self._download_done(art_id, t))
        # Shielded: a caller that goes away doesn't cancel the others' download.
        await asyncio.shield(task)

    def _download_done(self, art_id: str, task: asyncio.Task) -> None:
        self._downloads.pop(art_id, None)
        if not task.cancelled():
            task.exception()                               # seen, even if every caller left

    async def _download(self, item: dict, host: str) -> None:
        try:
            data = await self._fetch(item["image"])
        except FetchError as e:
            if not e.transient:
                raise
            wait = self._backoff.failed(host, e.retry_after)
            log.info("art: %s; leaving %s alone for %d s", e, host, math.ceil(wait))
            raise BackingOff(host, wait) from e
        self._backoff.succeeded(host)
        try:
            await asyncio.to_thread(self._write, item, data)
        except Exception as e:
            raise BadImage(f"no usable image from {safe_url(item['image'])} ({type(e).__name__})") from e
        await asyncio.to_thread(self.trim, item["id"])

    def trim(self, keep: str | None = None) -> None:
        """Delete the least recently used works until the cache is under its limit, never
        the work `keep` (just rendered, about to be served). Also run at startup."""
        works: dict[str, list[Path]] = {}
        for f in self._cache.glob("*.png"):
            works.setdefault(f.name.rsplit("-", 2)[0], []).append(f)
        size = {w: sum(f.stat().st_size for f in fs) for w, fs in works.items()}
        used = {w: max(f.stat().st_mtime for f in fs) for w, fs in works.items()}
        total = sum(size.values())
        for w in sorted(works, key=used.__getitem__):
            if total <= self._limit:
                break
            if w == keep:
                continue
            for f in works[w]:
                f.unlink(missing_ok=True)
            total -= size[w]

    def _write(self, item: dict, data: bytes) -> None:
        self._cache.mkdir(parents=True, exist_ok=True)
        with Image.open(io.BytesIO(data)) as src:
            out = artrender.renditions(src, item)
        for kind, img in out.items():
            dest = self.path(item, kind)
            tmp = dest.with_suffix(".tmp")
            tmp.write_bytes(artrender.png_bytes(img))
            tmp.replace(dest)
        # Earlier renditions of this item (another rev) are no longer served.
        for old in self._cache.glob(f"{item['id']}-*.png"):
            art_id, art_rev, _ = old.name.rsplit("-", 2)
            if art_id == item["id"] and art_rev != item["rev"]:
                old.unlink(missing_ok=True)

    # ---- retrying: the works the display asked for while their host was refusing
    # One task per host waits out its backoff, then downloads the most recently asked
    # for first, so yesterday's work that keeps failing can't hold up today's. A work
    # not asked for in RETRY_WANTED_S is dropped (the display has moved on). The
    # display asks again by itself (the 503's Retry-After is the time left), and then
    # finds the work cached, or joins the download in flight.

    def _retry_later(self, item: dict) -> None:
        if self._closed:
            return
        host = urlsplit(item["image"]).netloc.lower()
        self._retry.setdefault(host, {})[item["id"]] = self._clock()
        task = self._retriers.get(host)
        if task is None or task.done():
            self._retriers[host] = asyncio.create_task(self._retry_host(host))

    async def _retry_host(self, host: str) -> None:
        wanted = self._retry[host]
        while True:
            for art_id, asked in list(wanted.items()):
                if self._clock() - asked > RETRY_WANTED_S:
                    log.info("art: no longer retrying %s: not asked for lately", art_id)
                    del wanted[art_id]
            if not wanted:
                break
            left = self._backoff.remaining(host)
            if left > 0:
                await self._sleep(left)
                continue
            art_id = max(wanted, key=wanted.__getitem__)
            try:
                await self._ensure(self._by_id[art_id])
            except BackingOff:
                continue                                    # refused again: wait again
            except Exception as e:                         # refused for good, or a bad image
                log.warning("art: retrying %s: %s: %s", art_id, type(e).__name__, e)
            else:
                log.info("art: %s downloaded on retry", art_id)
            wanted.pop(art_id, None)
        self._retry.pop(host, None)

    async def retried(self) -> None:
        """Wait until the works waiting for a retry are downloaded (or given up on)."""
        while tasks := [t for t in self._retriers.values() if not t.done()]:
            await asyncio.gather(*tasks, return_exceptions=True)

    # ---- prefetching: the works the display may want next, nothing more
    # The display shows one work a day, stepping through the catalog, and its gallery
    # steps one either way. So when a work is served, its neighbours are fetched in the
    # background, the next (tomorrow's) first, one download at a time. Fetching every
    # work at once is what got the add-on rate limited. A neighbour that can't be
    # fetched is not retried: it is asked for again when the display moves on.
    # With a schedule, tomorrow's work is the one it lists after this one, and
    # that goes first.

    def prefetch_around(self, art_id: str) -> None:
        if self._closed or art_id not in self._by_id or len(self.items) < 2:
            return
        k = next(i for i, item in enumerate(self.items) if item["id"] == art_id)
        ids = (self.schedule or {}).get("ids", [])
        after = ids[ids.index(art_id) + 1] if art_id in ids[:-1] else None
        scheduled = [self._by_id[after]] if after in self._by_id else []
        for item in (*scheduled, self.items[(k + 1) % len(self.items)], self.items[k - 1]):
            if item["id"] != art_id and item["id"] not in self._wanted and not self.cached(item):
                self._wanted.append(item["id"])
        if self._wanted and (self._worker is None or self._worker.done()):
            self._worker = asyncio.create_task(self._prefetch())

    async def _prefetch(self, pause_s: float = 2.0) -> None:
        while self._wanted:
            art_id = self._wanted.pop(0)
            pause = True
            try:
                await self._ensure(self._by_id[art_id])
            except BackingOff as e:                        # its host is refusing: on to the next
                log.info("art: not prefetching %s: %s", art_id, e)
                pause = False
            except FetchError as e:
                log.warning("art: prefetching %s: %s", art_id, e)
            except Exception as e:                         # a bad image must not stop the rest
                log.warning("art: prefetching %s: %s: %s", art_id, type(e).__name__, e)
            if self._wanted and pause:
                await self._sleep(pause_s)

    async def drained(self) -> None:
        """Wait for any prefetching to finish."""
        if self._worker is not None:
            await asyncio.gather(self._worker, return_exceptions=True)

    async def aclose(self) -> None:
        """Stop for good: nothing new starts after this."""
        self._closed = True
        self._wanted.clear()
        self._retry.clear()
        tasks = [t for t in (self._worker, *self._retriers.values(), *self._downloads.values()) if t]
        for t in tasks:
            t.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


def http_fetcher(session) -> Callable[[str], Awaitable[bytes]]:
    """Downloads with an aiohttp session; raises FetchError on anything but 200."""
    import aiohttp

    async def fetch(url: str) -> bytes:
        try:
            async with session.get(url, headers={"User-Agent": USER_AGENT},
                                   timeout=aiohttp.ClientTimeout(total=180)) as r:
                if r.status != 200:
                    wait = retry_after_s(r.headers.get("Retry-After"), datetime.now(timezone.utc))
                    raise FetchError(r.status, f"HTTP {r.status} from {safe_url(url)}", wait)
                return await r.read()
        except (aiohttp.ClientError, TimeoutError) as e:
            raise FetchError(None, f"{type(e).__name__} fetching {safe_url(url)}") from e

    return fetch

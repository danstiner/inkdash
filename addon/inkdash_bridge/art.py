"""The artwork catalog and its rendered images, served to the dashboard.

The catalog (art/catalog.json in this package) lists works with their source
images: CC0 or public domain scans from museum open-access collections. Each
image is downloaded once, rendered (artrender) and cached as
<cache>/<id>-<rev>-panel.png and -full.png; the source is not kept. A
background pass fills the cache one download at a time, and a request for an
image not yet cached renders it on the spot.
"""

import asyncio
import io
import json
import logging
from collections.abc import Awaitable, Callable
from pathlib import Path

from PIL import Image

from . import artrender

CATALOG = Path(__file__).parent / "art" / "catalog.json"
KINDS = ("panel", "full")
# About 1 MB a work (a 600 x 682 panel, ~280 KB, and a 1696 x 1000 gallery image,
# ~790 KB): some 9 works, today's and its neighbours with room for browsing.
CACHE_LIMIT_BYTES = 10 * 1024 * 1024
# What the app needs for the caption and the gallery; image, crop and focus stay here.
PUBLIC = ("id", "title", "nativeTitle", "artist", "shortArtist", "date", "medium", "credit", "source")

log = logging.getLogger(__name__)


class FetchError(Exception):
    def __init__(self, status: int | None, message: str):
        super().__init__(message)
        self.status = status


def load_catalog(path: Path = CATALOG) -> list[dict]:
    items = json.loads(Path(path).read_text())["items"]
    return [{**item, "rev": artrender.rev(item)} for item in items]


def public_catalog(items: list[dict]) -> dict:
    return {"items": [{k: item[k] for k in (*PUBLIC, "rev") if k in item} for item in items]}


class ArtStore:
    def __init__(self, items: list[dict], cache_dir: Path,
                 fetch: Callable[[str], Awaitable[bytes]],
                 sleep: Callable[[float], Awaitable[None]] = asyncio.sleep,
                 limit_bytes: int = CACHE_LIMIT_BYTES):
        self.items = items
        self._by_id = {item["id"]: item for item in items}
        self._cache = Path(cache_dir)
        self._fetch = fetch
        self._sleep = sleep
        self._locks: dict[str, asyncio.Lock] = {}
        self._limit = limit_bytes
        self._wanted: list[str] = []                     # neighbours waiting to be prefetched
        self._worker: asyncio.Task | None = None

    def path(self, item: dict, kind: str) -> Path:
        return self._cache / f"{item['id']}-{item['rev']}-{kind}.png"

    def cached(self, item: dict) -> bool:
        return all(self.path(item, k).exists() for k in KINDS)

    async def get(self, art_id: str, kind: str) -> Path | None:
        """The rendered file, rendering it first if needed; None for an unknown id or kind.
        Raises FetchError when the source can't be downloaded."""
        item = self._by_id.get(art_id)
        if item is None or kind not in KINDS:
            return None
        lock = self._locks.setdefault(art_id, asyncio.Lock())
        async with lock:
            if not self.cached(item):
                data = await self._fetch(item["image"])
                await asyncio.to_thread(self._write, item, data)
                await asyncio.to_thread(self.trim, item["id"])
            else:
                for k in KINDS:                            # last used now, for the cache limit
                    self.path(item, k).touch()
        return self.path(item, kind)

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

    # ---- prefetching: the works the display may want next, nothing more
    # The display shows one work a day, stepping through the catalog, and its gallery
    # steps one either way. So when a work is served, its neighbours are fetched in the
    # background, the next (tomorrow's) first, one download at a time. Fetching every
    # work at once is what got the add-on rate limited.

    def prefetch_around(self, art_id: str) -> None:
        if art_id not in self._by_id or len(self.items) < 2:
            return
        k = next(i for i, item in enumerate(self.items) if item["id"] == art_id)
        for item in (self.items[(k + 1) % len(self.items)], self.items[k - 1]):
            if item["id"] != art_id and item["id"] not in self._wanted and not self.cached(item):
                self._wanted.append(item["id"])
        if self._wanted and (self._worker is None or self._worker.done()):
            self._worker = asyncio.create_task(self._prefetch())

    async def _prefetch(self, pause_s: float = 2.0) -> None:
        while self._wanted:
            art_id = self._wanted.pop(0)
            try:
                await self.get(art_id, "panel")
            except FetchError as e:
                if e.status == 429:
                    # Rate limited: stop. The display's next request asks again.
                    log.info("art: rate limited while prefetching %s; stopping for now", art_id)
                    self._wanted.clear()
                    return
                log.warning("art: prefetching %s: %s", art_id, e)
            except Exception as e:                         # a bad image must not stop the rest
                log.warning("art: prefetching %s: %s: %s", art_id, type(e).__name__, e)
            if self._wanted:
                await self._sleep(pause_s)

    async def drained(self) -> None:
        """Wait for any prefetching to finish."""
        if self._worker is not None:
            await asyncio.gather(self._worker, return_exceptions=True)

    async def aclose(self) -> None:
        self._wanted.clear()
        if self._worker is not None:
            self._worker.cancel()
            await asyncio.gather(self._worker, return_exceptions=True)


def http_fetcher(session) -> Callable[[str], Awaitable[bytes]]:
    """Downloads with an aiohttp session; raises FetchError on anything but 200."""
    import aiohttp

    async def fetch(url: str) -> bytes:
        try:
            async with session.get(url, headers={"User-Agent": "art-cache/1.0"},
                                   timeout=aiohttp.ClientTimeout(total=180)) as r:
                if r.status != 200:
                    raise FetchError(r.status, f"HTTP {r.status} from {url}")
                return await r.read()
        except (aiohttp.ClientError, TimeoutError) as e:
            raise FetchError(None, f"{type(e).__name__} fetching {url}") from e

    return fetch

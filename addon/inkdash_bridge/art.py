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
                 sleep: Callable[[float], Awaitable[None]] = asyncio.sleep):
        self.items = items
        self._by_id = {item["id"]: item for item in items}
        self._cache = Path(cache_dir)
        self._fetch = fetch
        self._sleep = sleep
        self._locks: dict[str, asyncio.Lock] = {}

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
        return self.path(item, kind)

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

    async def warm(self, pause_s: float = 2.0, backoff_s: float = 300.0) -> None:
        """Render everything not yet cached, one download at a time. A 429 (rate
        limited) waits backoff_s and retries; other failures are logged and skipped."""
        for item in self.items:
            if self.cached(item):
                continue
            while True:
                try:
                    await self.get(item["id"], "panel")
                except FetchError as e:
                    if e.status == 429:
                        log.info("art: rate limited by %s, waiting %.0f s", item["image"].split("/")[2], backoff_s)
                        await self._sleep(backoff_s)
                        continue
                    log.warning("art: %s: %s", item["id"], e)
                except Exception as e:                     # a bad image must not stop the rest
                    log.warning("art: %s: %s: %s", item["id"], type(e).__name__, e)
                break
            await self._sleep(pause_s)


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

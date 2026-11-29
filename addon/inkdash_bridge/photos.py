"""The open recipe's photo, fetched from Mealie and served grey for the side column.

Mealie serves recipe images without a login, so no credentials go with the download. The photo
is rendered at 549 x 789 (scaled to cover, centre-cropped): the largest box the side column gives
it at the tablet's resolution, from under the date down to the activity panel's bottom when there
are no timer or music rows. The app crops it further when rows take some of that height, without
decoding it again. It is cached as <cache>/<key>-<rev>-side.png; only the open recipe's photo is
kept.
"""

import asyncio
import io
import re
from collections.abc import Awaitable, Callable
from pathlib import Path
from urllib.parse import quote

from PIL import Image, ImageOps

from .art import FetchError
from .artrender import png_bytes
from .covers import _flatten
from .mealie import Recipe

WIDTH = 549
HEIGHT = 789

Fetch = Callable[[str], Awaitable[bytes]]


def _slug(text: str) -> str:
    return re.sub(r"[^a-z0-9_-]", "_", text.lower())


class RecipePhotos:
    def __init__(self, cache_dir: Path, mealie_url: str | None, fetch: Fetch | None = None):
        self._cache = Path(cache_dir)
        self._base = mealie_url.rstrip("/") if mealie_url else None
        self._fetch = fetch
        self._session = None
        self._lock = asyncio.Lock()
        self.current: tuple[str, str, str] | None = None     # (key, recipe id, rev) of the open recipe
        self._cleaned = False

    def photo_ref(self, recipe: Recipe) -> dict | None:
        """The contract's `photo` for this recipe, or None when there is none to show."""
        if self._base is None or recipe.image_rev is None:
            return None
        return {"key": _slug(recipe.id), "rev": recipe.image_rev}

    def path(self, key: str, rev: str) -> Path:
        return self._cache / f"{key}-{_slug(rev)}-side.png"

    def set_current(self, recipe: Recipe | None) -> None:
        """The open recipe (or None); the cached photos of any other are deleted."""
        ref = self.photo_ref(recipe) if recipe is not None else None
        current = (ref["key"], recipe.id, ref["rev"]) if ref else None
        if current == self.current and self._cleaned:
            return
        self.current, self._cleaned = current, True
        if not self._cache.is_dir():
            return
        keep = self.path(current[0], current[2]).name if current else None
        for f in self._cache.glob("*.png"):
            if f.name != keep:
                f.unlink(missing_ok=True)

    async def get(self, key: str) -> Path | None:
        """The rendered photo, downloading it first if needed; None unless `key` is the open recipe's.
        Raises FetchError when the download fails."""
        entry = self.current
        if entry is None or entry[0] != key:
            return None
        _, recipe_id, rev = entry
        dest = self.path(key, rev)
        async with self._lock:
            if self.current != entry:                       # replaced while waiting
                return None
            if not dest.exists():
                url = f"{self._base}/api/media/recipes/{quote(recipe_id, safe='')}/images/original.webp"
                data = await self._download(url)
                await asyncio.to_thread(self._write, dest, data)
        return dest

    async def _download(self, url: str) -> bytes:
        if self._fetch is not None:
            return await self._fetch(url)
        import aiohttp
        if self._session is None:
            self._session = aiohttp.ClientSession()
        try:
            async with self._session.get(url, timeout=aiohttp.ClientTimeout(total=30)) as r:
                if r.status != 200:
                    raise FetchError(r.status, f"HTTP {r.status}")
                return await r.read()
        except (aiohttp.ClientError, TimeoutError) as e:
            raise FetchError(None, type(e).__name__) from e

    def _write(self, dest: Path, data: bytes) -> None:
        try:
            with Image.open(io.BytesIO(data)) as src:
                src.load()
                grey = _flatten(ImageOps.exif_transpose(src))
        except (OSError, ValueError, SyntaxError, Image.DecompressionBombError) as e:
            raise FetchError(None, "not a usable image") from e
        self._cache.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(".tmp")
        tmp.write_bytes(png_bytes(ImageOps.fit(grey, (WIDTH, HEIGHT), Image.LANCZOS)))
        tmp.replace(dest)

    async def aclose(self) -> None:
        if self._session is not None:
            await self._session.close()
            self._session = None

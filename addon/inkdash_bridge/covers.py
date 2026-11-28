"""Cover pictures of the players showing in the activity panel.

Each player's `entity_picture` is downloaded from Home Assistant, cropped square,
greyscaled and cached as <cache>/<key>-<rev>-<kind>.png (rev as in the contract's
`cover`). Only the pictures of the current players are kept. Nothing logs a picture
URL: its query string carries an access token.
"""

import asyncio
import hashlib
import io
import logging
from collections.abc import Awaitable, Callable, Mapping
from pathlib import Path
from urllib.parse import urlsplit

from PIL import Image, ImageOps

from .art import FetchError
from .artrender import png_bytes

# Theme.px(67) in the app for the row; the hero is Theme.px(232).
SIZES = {"row": 157, "hero": 543}
REV_LENGTH = 10
COVER_FORMAT = 2        # bump when the rendered covers change for the same picture (the app caches by rev)

log = logging.getLogger(__name__)

Fetch = Callable[[str, dict], Awaitable[bytes]]


def picture_rev(picture: str) -> str:
    return hashlib.sha1(f"{picture}|{COVER_FORMAT}".encode()).hexdigest()[:REV_LENGTH]


def _origin(url: str) -> tuple[str, str]:
    parts = urlsplit(url)
    return parts.scheme, parts.netloc


def _flatten(img: Image.Image) -> Image.Image:
    """Greyscale, with any transparency shown on white (logos are often transparent PNGs)."""
    rgba = img.convert("RGBA")
    page = Image.new("RGBA", rgba.size, (255, 255, 255, 255))
    return Image.alpha_composite(page, rgba).convert("L")


class CoverStore:
    def __init__(self, cache_dir: Path, base_url: str, token: str, fetch: Fetch | None = None):
        self._cache = Path(cache_dir)
        self._base = base_url.rstrip("/")
        self._token = token
        self._fetch = fetch
        self._session = None
        self._current: dict[str, tuple[str, str]] = {}   # key -> (picture, rev)
        self._locks: dict[str, asyncio.Lock] = {}

    def path(self, key: str, rev: str, kind: str) -> Path:
        return self._cache / f"{key}-{rev}-{kind}.png"

    def set_current(self, pictures: Mapping[str, str]) -> None:
        self._current = {k: (p, picture_rev(p)) for k, p in pictures.items()}
        self._locks = {k: v for k, v in self._locks.items() if k in self._current}
        if not self._cache.is_dir():
            return
        for f in self._cache.glob("*.png"):
            try:
                key, rev, _ = f.name[:-4].rsplit("-", 2)
            except ValueError:
                continue
            if key not in self._current or self._current[key][1] != rev:
                f.unlink(missing_ok=True)

    def _url(self, picture: str) -> str:
        parts = urlsplit(picture)
        if parts.scheme and parts.netloc:
            return picture
        if picture.startswith("//") and parts.netloc:      # protocol-relative
            return f"{urlsplit(self._base).scheme}:{picture}"
        return self._base + (picture if picture.startswith("/") else "/" + picture)

    async def get(self, key: str, kind: str) -> Path | None:
        """The rendered file, downloading it first if needed; None for an unknown key or kind.
        Raises FetchError when the download fails."""
        entry = self._current.get(key)
        if entry is None or kind not in SIZES:
            return None
        picture, rev = entry
        lock = self._locks.setdefault(key, asyncio.Lock())
        async with lock:
            if self._current.get(key) != entry:            # replaced while waiting
                return None
            if not all(self.path(key, rev, k).exists() for k in SIZES):
                url = self._url(picture)
                # The token goes only to Home Assistant, never to another host.
                headers = {"Authorization": f"Bearer {self._token}"} if _origin(url) == _origin(self._base) else {}
                data = await self._download(url, headers)
                await asyncio.to_thread(self._write, key, rev, data)
        return self.path(key, rev, kind)

    async def _download(self, url: str, headers: dict) -> bytes:
        if self._fetch is not None:
            return await self._fetch(url, headers)
        import aiohttp
        if self._session is None:
            self._session = aiohttp.ClientSession()
        try:
            async with self._session.get(url, headers=headers,
                                         timeout=aiohttp.ClientTimeout(total=30)) as r:
                if r.status != 200:
                    raise FetchError(r.status, f"HTTP {r.status}")
                return await r.read()
        except (aiohttp.ClientError, TimeoutError) as e:
            raise FetchError(None, type(e).__name__) from e

    def _write(self, key: str, rev: str, data: bytes) -> None:
        try:
            with Image.open(io.BytesIO(data)) as src:
                src.load()
                grey = _flatten(ImageOps.exif_transpose(src))
        except (OSError, ValueError, SyntaxError, Image.DecompressionBombError) as e:
            raise FetchError(None, "not a usable image") from e
        self._cache.mkdir(parents=True, exist_ok=True)
        for kind, size in SIZES.items():
            dest = self.path(key, rev, kind)
            tmp = dest.with_suffix(".tmp")
            tmp.write_bytes(png_bytes(ImageOps.fit(grey, (size, size), Image.LANCZOS)))
            tmp.replace(dest)

    async def aclose(self) -> None:
        if self._session is not None:
            await self._session.close()
            self._session = None

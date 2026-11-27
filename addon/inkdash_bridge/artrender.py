"""Greyscale renditions of an artwork for the e-ink screen.

Pillow only, so tools/prepare_art.py can share it. For a catalog item and its
source image this makes:

  panel  the dashboard's art box: a PANEL_ASPECT cut around the item's focus,
         PANEL_WIDTH wide
  full   the whole (cropped) work for the gallery, within FULL

Both are large enough for the reMarkable 2, which draws the 800x480 canvas
2.34x larger. Item fields used: crop [left, top, right, bottom] as fractions of
the source; focus [x, y] as fractions of the cropped image (default: the
centre of the ink).
"""

import hashlib
import io
import json

from PIL import Image, ImageOps

Image.MAX_IMAGE_PIXELS = 150_000_000      # museum scans run large; still refuse absurd ones

# The art box with a one-line caption is 234.7 x 267.4 px (DESIGN.md, Layout).
PANEL_ASPECT = 0.88                       # width / height
PANEL_WIDTH = 600
FULL = (1760, 1000)
RENDER_VERSION = 2                        # bump when the output changes for the same inputs


def tone(img: Image.Image) -> Image.Image:
    """Greyscale, then stretch so aged paper becomes white and ink stays black."""
    return ImageOps.autocontrast(ImageOps.grayscale(img), cutoff=(0.5, 2.5))


def crop_frac(img: Image.Image, box) -> Image.Image:
    w, h = img.size
    l, t, r, b = box
    return img.crop((round(l * w), round(t * h), round(r * w), round(b * h)))


def ink_focus(img: Image.Image) -> tuple[float, float]:
    """The centre of the ink: darkness-weighted centroid, as fractions."""
    small = img.convert("L").resize((64, 64), Image.Resampling.BOX)
    total = sx = sy = 0.0
    for i, v in enumerate(small.tobytes()):
        ink = 255 - v
        total += ink
        sx += ink * (i % 64)
        sy += ink * (i // 64)
    if total == 0:
        return 0.5, 0.5
    return (sx / total + 0.5) / 64, (sy / total + 0.5) / 64


def cut_around(img: Image.Image, focus, aspect: float) -> Image.Image:
    """The largest width/height = aspect region, as centred on focus as fits."""
    w, h = img.size
    cw, ch = (w, round(w / aspect)) if w / h <= aspect else (round(h * aspect), h)
    fx, fy = focus
    left = min(max(round(fx * w - cw / 2), 0), w - cw)
    top = min(max(round(fy * h - ch / 2), 0), h - ch)
    return img.crop((left, top, left + cw, top + ch))


def renditions(src: Image.Image, item: dict) -> dict[str, Image.Image]:
    img = tone(crop_frac(src, item.get("crop", [0, 0, 1, 1])))
    focus = item.get("focus") or ink_focus(img)
    panel = cut_around(img, focus, PANEL_ASPECT).resize(
        (PANEL_WIDTH, round(PANEL_WIDTH / PANEL_ASPECT)), Image.Resampling.LANCZOS)
    return {"panel": panel, "full": ImageOps.contain(img, FULL, Image.Resampling.LANCZOS)}


def png_bytes(img: Image.Image) -> bytes:
    """PNG without the source's metadata: an RGB colour profile on a greyscale
    image is invalid (libpng warns about it)."""
    clean = img.copy()
    clean.info = {}
    out = io.BytesIO()
    clean.save(out, format="PNG", optimize=True)
    return out.getvalue()


def rev(item: dict) -> str:
    """Changes whenever the renditions would: the source, the crop, the focus, the renderer."""
    key = [RENDER_VERSION, item.get("image"), item.get("crop"), item.get("focus")]
    return hashlib.sha1(json.dumps(key).encode()).hexdigest()[:10]

"""Greyscale renditions of an artwork for the e-ink screen.

Pillow only, so tools/prepare_art.py can share it. For a catalog item and its
source image this makes:

  panel  the dashboard's art box, PANEL_WIDTH wide: the whole work at its own
         height when it is wider than PANEL_ASPECT (the display sets it at the top
         of its column, the caption under it), on white paper in that shape when
         it is narrower, or a cut of it in that shape
  full   the whole (cropped) work for the gallery, within FULL

Sizes are the reMarkable 2's screen px (the app lays out an 800 x 600 design grid
at 2.34 screen px each, on the 1872 x 1404 screen). The panel is larger than its
box (549 x 683); the full rendition fits the gallery's picture box (1798 x 1188)
exactly, so neither is scaled up on the tablet.

Item fields used: crop [left, top, right, bottom] as fractions of the source;
panelCrop, the same but for the panel alone: the dashboard shows that cut and the
gallery still shows the whole (cropped) work; tone "none" keeps the scan's own
greys, paper included, instead of brightening them (BRIGHTEN);
zoom: without it the panel shows the whole (cropped) work, a narrow one with
white paper at its sides (the works are prints and drawings on paper). With it
the panel is a cut around
focus: 1 fills the panel's shape, below 1 shows more (the cut grows by
1 / zoom, the overhang white). focus [x, y] as fractions of the cropped image
(default: the centre of the ink), used only with zoom.
"""

import hashlib
import io
import json

from PIL import Image, ImageOps

Image.MAX_IMAGE_PIXELS = 150_000_000      # museum scans run large; still refuse absurd ones

# The art box's picture, above a one-line caption, is 234.6 x 292 design px (549 x 683
# screen px): PANEL_ASPECT is its shape (DESIGN.md, Layout).
PANEL_ASPECT = 0.80                       # width / height
PANEL_WIDTH = 600
FULL = (1798, 1188)                       # the gallery's picture box, screen px
BRIGHTEN = 0.25                           # how far the greys are stretched: 1 takes aged paper to white.
                                          # A quarter (user, 2026-12-04): the original is changed only a little
RENDER_VERSION = 8                        # bump when the output changes for the same inputs


def tone(img: Image.Image, strength: float = 1.0) -> Image.Image:
    """Greyscale, stretched towards aged paper as white and ink as black: all the
    way at strength 1, part of the way below it (the paper keeps its tone)."""
    grey = ImageOps.grayscale(img)
    stretched = ImageOps.autocontrast(grey, cutoff=(0.5, 2.5))
    return stretched if strength >= 1 else Image.blend(grey, stretched, strength)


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


def whole(img: Image.Image, aspect: float) -> Image.Image:
    """All of img, no shorter than the width/height = aspect shape: a wide work as
    it is, a tall one centred on white paper of that shape."""
    w, h = img.size
    if w / h >= aspect:
        return img
    cw = round(h * aspect)
    out = Image.new(img.mode, (cw, h), 255)
    out.paste(img, ((cw - w) // 2, 0))
    return out


def cut_around(img: Image.Image, focus, aspect: float, zoom: float = 1.0) -> Image.Image:
    """The largest width/height = aspect region, as centred on focus as fits.

    zoom < 1 enlarges the region by 1 / zoom; where it then overhangs the
    image, the image is centred and the overhang is white paper."""
    w, h = img.size
    cw, ch = (w, round(w / aspect)) if w / h <= aspect else (round(h * aspect), h)
    cw, ch = round(cw / zoom), round(ch / zoom)
    fx, fy = focus
    left = (w - cw) // 2 if cw >= w else min(max(round(fx * w - cw / 2), 0), w - cw)
    top = (h - ch) // 2 if ch >= h else min(max(round(fy * h - ch / 2), 0), h - ch)
    if 0 <= left and left + cw <= w and 0 <= top and top + ch <= h:
        return img.crop((left, top, left + cw, top + ch))
    out = Image.new(img.mode, (cw, ch), 255)
    out.paste(img, (-left, -top))
    return out


def renditions(src: Image.Image, item: dict) -> dict[str, Image.Image]:
    def shade(part: Image.Image) -> Image.Image:
        return ImageOps.grayscale(part) if item.get("tone") == "none" else tone(part, BRIGHTEN)
    full = shade(crop_frac(src, item.get("crop", [0, 0, 1, 1])))
    panel_src = crop_frac(src, item["panelCrop"]) if "panelCrop" in item else None
    img = shade(panel_src) if panel_src is not None else full
    if "zoom" in item:
        # The ink is found on the fully stretched greys, whatever the tone shown, so a cut stays where it was.
        focus = item.get("focus") or ink_focus(tone(panel_src if panel_src is not None else crop_frac(src, item.get("crop", [0, 0, 1, 1]))))
        shaped = cut_around(img, focus, PANEL_ASPECT, item["zoom"])
    else:
        shaped = whole(img, PANEL_ASPECT)
    panel = shaped.resize((PANEL_WIDTH, max(1, round(PANEL_WIDTH * shaped.height / shaped.width))), Image.Resampling.LANCZOS)
    return {"panel": panel, "full": ImageOps.contain(full, FULL, Image.Resampling.LANCZOS)}


def png_bytes(img: Image.Image) -> bytes:
    """PNG without the source's metadata: an RGB colour profile on a greyscale
    image is invalid (libpng warns about it)."""
    clean = img.copy()
    clean.info = {}
    out = io.BytesIO()
    clean.save(out, format="PNG", optimize=True)
    return out.getvalue()


def rev(item: dict) -> str:
    """Changes whenever the renditions would: the source, the crop, the focus,
    the zoom, the renderer; and the panel's own crop and the tone, which join the
    key only when set, so works without them keep the rev they had."""
    key = [RENDER_VERSION, item.get("image"), item.get("crop"), item.get("focus"), item.get("zoom")]
    if "panelCrop" in item or "tone" in item:
        key += [item.get("panelCrop"), item.get("tone")]
    return hashlib.sha1(json.dumps(key).encode()).hexdigest()[:10]

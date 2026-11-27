#!/usr/bin/env python3
"""Prepare greyscale artwork renditions for the reMarkable 2 dashboard.

For every entry in assets/art/catalog.json this downloads the source image
(cached in .cache/art-src/), crops it, converts to greyscale and stretches the
tones so the paper reads as white on e-ink, then writes two renditions:

  assets/art/<id>-panel.png   a square cut around the entry's "focus" point,
                              for the dashboard's art box (about 232 px square
                              on an 800x480 screen)
  assets/art/<id>-full.png    the whole (cropped) work, for the gallery view

Both are large enough for the reMarkable 2, which draws the 800x480 canvas
2.34x larger; the app decodes them straight to the screen's pixel size.

The rM2 panel shows 16 grey levels. Pass --levels 16 --dither to pre-quantize
with Floyd-Steinberg dithering instead of leaving that to the display stack.

Usage: .venv/bin/python tools/prepare_art.py [--only ID] [--levels 16 --dither]
Needs Pillow (pip install pillow).
"""
import argparse
import json
import urllib.request
from pathlib import Path

from PIL import Image, ImageOps

ROOT = Path(__file__).resolve().parent.parent
ART = ROOT / "assets/art"
CACHE = ROOT / ".cache/art-src"

PANEL = 600                # square side, px
FULL = (1760, 1000)        # bounding box, px


def fetch(item: dict) -> Path:
    CACHE.mkdir(parents=True, exist_ok=True)
    path = CACHE / f"{item['id']}{Path(item['image']).suffix or '.jpg'}"
    if not path.exists():
        print(f"downloading {item['image']}")
        req = urllib.request.Request(item["image"], headers={"User-Agent": "inkdash-prepare-art"})
        with urllib.request.urlopen(req, timeout=60) as r:
            path.write_bytes(r.read())
    return path


def tone(img: Image.Image) -> Image.Image:
    """Greyscale, then stretch so aged paper becomes white and ink stays black."""
    g = ImageOps.grayscale(img)
    return ImageOps.autocontrast(g, cutoff=(0.5, 2.5))


def square_around(img: Image.Image, focus) -> Image.Image:
    """The largest square that contains the focus point, as centred on it as fits."""
    w, h = img.size
    side = min(w, h)
    fx, fy = focus
    left = min(max(round(fx * w - side / 2), 0), w - side)
    top = min(max(round(fy * h - side / 2), 0), h - side)
    return img.crop((left, top, left + side, top + side))


def quantize(img: Image.Image, levels: int, dither: bool) -> Image.Image:
    palette = []
    for i in range(levels):
        v = round(i * 255 / (levels - 1))
        palette += [v, v, v]
    pal = Image.new("P", (1, 1))
    pal.putpalette(palette + [0, 0, 0] * (256 - levels))
    mode = Image.Dither.FLOYDSTEINBERG if dither else Image.Dither.NONE
    return img.convert("RGB").quantize(palette=pal, dither=mode).convert("L")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", help="process a single artwork id")
    ap.add_argument("--levels", type=int, default=0, help="quantize to N grey levels (rM2: 16)")
    ap.add_argument("--dither", action="store_true", help="Floyd-Steinberg dither when quantizing")
    args = ap.parse_args()

    catalog = json.loads((ART / "catalog.json").read_text())
    for item in catalog["items"]:
        if args.only and item["id"] != args.only:
            continue
        src = Image.open(fetch(item))
        w, h = src.size
        l, t, r, b = item.get("crop", [0, 0, 1, 1])
        img = tone(src.crop((round(l * w), round(t * h), round(r * w), round(b * h))))
        renditions = {
            "panel": square_around(img, item.get("focus", [0.5, 0.5])).resize(
                (PANEL, PANEL), Image.Resampling.LANCZOS),
            "full": ImageOps.contain(img, FULL, Image.Resampling.LANCZOS),
        }
        for name, out in renditions.items():
            if args.levels:
                out = quantize(out, args.levels, args.dither)
            dest = ART / f"{item['id']}-{name}.png"
            out.save(dest, optimize=True)
            print(f"{dest.relative_to(ROOT)}  {out.size[0]}x{out.size[1]}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Build the app's built-in artwork: the catalog items marked "builtin".

The add-on serves the full catalog (addon/inkdash_bridge/art/catalog.json).
The app also carries a few works of its own, shown when the add-on can't be
reached and in screenshots. For each builtin item this downloads the source
(cached in .cache/art-src/), renders it exactly as the add-on does
(addon/inkdash_bridge/artrender.py) and writes:

  assets/art/<id>-panel.png   the dashboard's art box
  assets/art/<id>-full.png    the whole work, for the gallery
  assets/art/catalog.json     those items, without the render settings

Usage: .venv/bin/python tools/prepare_art.py [--only ID]
Needs Pillow (pip install pillow).
"""
import argparse
import hashlib
import json
import sys
import urllib.request
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "addon"))
from inkdash_bridge import artrender                       # noqa: E402
from inkdash_bridge.art import CATALOG, PUBLIC              # noqa: E402

ART = ROOT / "assets/art"
CACHE = ROOT / ".cache/art-src"


def fetch(url: str) -> Path:
    CACHE.mkdir(parents=True, exist_ok=True)
    path = CACHE / (hashlib.sha1(url.encode()).hexdigest()[:16] + (Path(url.split("?")[0]).suffix or ".jpg"))
    if not path.exists():
        print(f"downloading {url}")
        req = urllib.request.Request(url, headers={"User-Agent": "art-cache/1.0"})
        with urllib.request.urlopen(req, timeout=120) as r:
            path.write_bytes(r.read())
    return path


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", help="render a single artwork id")
    args = ap.parse_args()

    catalog = json.loads(CATALOG.read_text())
    builtin = [item for item in catalog["items"] if item.get("builtin")]
    for item in builtin:
        if args.only and item["id"] != args.only:
            continue
        with Image.open(fetch(item["image"])) as src:
            out = artrender.renditions(src, item)
        for kind, img in out.items():
            dest = ART / f"{item['id']}-{kind}.png"
            dest.write_bytes(artrender.png_bytes(img))
            print(f"{dest.relative_to(ROOT)}  {img.size[0]}x{img.size[1]}")
    (ART / "catalog.json").write_text(json.dumps({
        "_comment": "Built-in artwork, written by tools/prepare_art.py from the catalog items marked "
                    "builtin in addon/inkdash_bridge/art/catalog.json. Edit that catalog, not this file.",
        "items": [{k: item[k] for k in PUBLIC if k in item} for item in builtin],
    }, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Download and subset the dashboard fonts (see DESIGN.md, "Type").

Shippori Mincho B1 and Zen Kaku Gothic Antique are Japanese families: the
full files are 2-15 MB each because of their kanji. The dashboard needs Latin
text plus the few CJK characters used in artwork titles, so this keeps:

  - Basic Latin, Latin-1, Latin Extended-A, common punctuation and symbols
  - every CJK character that appears in the add-on's artwork catalog
    (addon/inkdash_bridge/art/catalog.json), since any of its works can be
    shown, not only the ones built into the app

Sources are cached in .cache/fonts-src/; subsets go to assets/fonts/.
Re-run after adding artwork with non-Latin titles.

Usage: .venv/bin/python tools/prepare_fonts.py
Needs fontTools (pip install fonttools).
"""
import json
import urllib.request
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._g_l_y_f import Glyph, GlyphComponent

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets/fonts"
BRIDGE_FONTS = ROOT / "addon/inkdash_bridge/fonts"
CACHE = ROOT / ".cache/fonts-src"
BASE = "https://raw.githubusercontent.com/google/fonts/main/ofl"

FAMILIES = {
    # directory: (file prefix, weights)
    "shipporiminchob1": ("ShipporiMinchoB1", ["Medium", "Bold", "ExtraBold"]),
    "zenkakugothicantique": ("ZenKakuGothicAntique", ["Regular", "Medium", "Bold"]),
}

# Faces that get a family of their own. macOS reports Shippori's Bold and
# ExtraBold as the same weight, so whichever loads first answers for both;
# the time (the only ExtraBold text) asks for this family by name instead.
OWN_FAMILY = {"ShipporiMinchoB1-ExtraBold": "Shippori Mincho B1 ExtraBold"}

LATIN = (
    list(range(0x20, 0x7F))         # Basic Latin
    + list(range(0xA0, 0x180))      # Latin-1 Supplement, Latin Extended-A
    + list(range(0x2010, 0x2028))   # dashes, quotes, bullet, ellipsis
    + list(range(0x2030, 0x203B))   # per mille, primes, guillemets
    + [0x2009, 0x202F, 0x2122, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x00D7]
)


def fetch(url: str, dest: Path) -> Path:
    if not dest.exists():
        print(f"downloading {url}")
        dest.parent.mkdir(parents=True, exist_ok=True)
        req = urllib.request.Request(url, headers={"User-Agent": "inkdash-prepare-fonts"})
        with urllib.request.urlopen(req, timeout=120) as r:
            dest.write_bytes(r.read())
    return dest


def rename_family(font: TTFont, family: str) -> None:
    """Make `font` the only (Regular) face of `family` on every platform."""
    name = font["name"]
    name.names = [n for n in name.names if n.nameID not in (16, 17, 21, 22)]
    for n in name.names:
        if n.nameID == 1:
            n.string = family
        elif n.nameID == 2:
            n.string = "Regular"
        elif n.nameID == 4:
            n.string = family
    font["OS/2"].fsSelection = (font["OS/2"].fsSelection & ~0b1100001) | 0b1000000   # REGULAR


def latin_ellipsis(font: TTFont) -> None:
    """Shippori's U+2026 is the full-width Japanese one, centred on the line;
    in Latin text (and when Qt elides) it should be three periods on the
    baseline."""
    cmap = font.getBestCmap()
    glyf, hmtx = font["glyf"], font["hmtx"]
    name, period = cmap[0x2026], cmap[0x2E]
    advance, lsb = hmtx[period]
    glyph = Glyph()
    glyph.numberOfContours = -1
    glyph.components = []
    for i in range(3):
        c = GlyphComponent()
        c.glyphName, c.x, c.y, c.flags = period, i * advance, 0, 0
        glyph.components.append(c)
    glyf[name] = glyph
    glyph.recalcBounds(glyf)
    hmtx[name] = (3 * advance, lsb)


def catalog_chars() -> set:
    """Non-Latin characters used anywhere in the add-on's artwork catalog."""
    text = json.dumps(json.loads((ROOT / "addon/inkdash_bridge/art/catalog.json").read_text()), ensure_ascii=False)
    return {ord(c) for c in text if ord(c) >= 0x2E80}


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    unicodes = sorted(set(LATIN) | catalog_chars())
    options = subset.Options()
    options.layout_features = ["*"]   # keep kerning, ligatures, tabular figures
    options.name_IDs = ["*"]          # keep typographic family names (IDs 16/17)
    options.name_languages = ["*"]
    options.notdef_outline = True

    for directory, (prefix, weights) in FAMILIES.items():
        lic = fetch(f"{BASE}/{directory}/OFL.txt", CACHE / directory / "OFL.txt")
        (OUT / f"OFL-{prefix}.txt").write_bytes(lic.read_bytes())
        for weight in weights:
            name = f"{prefix}-{weight}.ttf"
            src = fetch(f"{BASE}/{directory}/{name}", CACHE / directory / name)
            font = TTFont(src)
            sub = subset.Subsetter(options)
            sub.populate(unicodes=unicodes)
            sub.subset(font)
            if prefix == "ShipporiMinchoB1":
                latin_ellipsis(font)
            if name[:-4] in OWN_FAMILY:
                rename_family(font, OWN_FAMILY[name[:-4]])
            dest = OUT / name
            font.save(dest)
            print(f"{dest.relative_to(ROOT)}  {dest.stat().st_size // 1024} KB")

    # The add-on measures summary text with the Medium face; ship it in the package.
    BRIDGE_FONTS.mkdir(parents=True, exist_ok=True)
    for name in ("ShipporiMinchoB1-Medium.ttf", "OFL-ShipporiMinchoB1.txt"):
        (BRIDGE_FONTS / name).write_bytes((OUT / name).read_bytes())


if __name__ == "__main__":
    main()

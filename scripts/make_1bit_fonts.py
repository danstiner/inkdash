"""Make the "1bit" copies of the UI fonts: cut to Latin, family renamed with " 1bit".

The patched Slint compiler renders families listed in SLINT_1BIT_FONTS hinted for
monochrome and without antialiasing, so a .slint element picks crisp 1-bit text just
by naming the 1bit family. Needs fontTools.
"""
import sys
from pathlib import Path
from fontTools import subset
from fontTools.ttLib import TTFont

FONTS = Path(__file__).resolve().parent.parent / "crates/inkcore/ui/fonts"
LATIN = "U+0020-007E,U+00A0-00FF,U+2013-2014,U+2018-201D,U+2022,U+2026,U+2212"

for name in ["ZenKakuGothicAntique-Regular", "ZenKakuGothicAntique-Medium", "ShipporiMinchoB1-Medium"]:
    font = TTFont(FONTS / f"{name}.ttf")
    opts = subset.Options()
    opts.hinting = True
    opts.name_IDs = ["*"]
    opts.layout_features = ["kern", "liga"]
    sub = subset.Subsetter(opts)
    sub.populate(unicodes=subset.parse_unicodes(LATIN))
    sub.subset(font)
    names = font["name"]
    for rec in names.names:
        if rec.nameID in (1, 3, 4, 16):
            base = rec.toUnicode()
            if rec.nameID == 1 and names.getDebugName(16):
                # The style lives in name 1 for these fonts ("... Medium"); keep it there.
                rec.string = base.replace(names.getDebugName(16), names.getDebugName(16) + " 1bit")
            elif rec.nameID == 16:
                rec.string = base + " 1bit"
            elif rec.nameID == 1:
                rec.string = base + " 1bit"
            else:
                rec.string = base + " 1bit"
        if rec.nameID == 6:
            rec.string = rec.toUnicode() + "-1bit"
    out = FONTS / f"{name}-1bit.ttf"
    font.save(out)
    print(out.name, out.stat().st_size, "bytes:", TTFont(out)["name"].getDebugName(16) or TTFont(out)["name"].getDebugName(1))

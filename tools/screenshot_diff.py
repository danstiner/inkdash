#!/usr/bin/env python3
"""Compare two screenshots pixel for pixel.

Usage: screenshot_diff.py A B [--allow x0,y0,x1,y1 ...]

Prints "identical", "differs within allowed areas" (every difference lies inside
an --allow box) or "differs at x0,y0,x1,y1" (bounding box of the differences;
exit code 1).
"""
import argparse
import sys

from PIL import Image, ImageChops, ImageDraw


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("--allow", action="append", default=[], metavar="x0,y0,x1,y1",
                    help="box where differences are tolerated (repeatable)")
    args = ap.parse_args()

    a = Image.open(args.a).convert("RGB")
    b = Image.open(args.b).convert("RGB")
    if a.size != b.size:
        print(f"differs: sizes {a.size} and {b.size}")
        return 1

    diff = ImageChops.difference(a, b)
    if diff.getbbox() is None:
        print("identical")
        return 0

    draw = ImageDraw.Draw(diff)
    for box in args.allow:
        x0, y0, x1, y1 = (int(v) for v in box.split(","))
        draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=(0, 0, 0))
    bbox = diff.getbbox()
    if bbox is None:
        print("differs within allowed areas")
        return 0
    print("differs at " + ",".join(str(v) for v in bbox))
    return 1


if __name__ == "__main__":
    sys.exit(main())

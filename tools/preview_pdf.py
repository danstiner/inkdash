#!/usr/bin/env python3
"""Render the app to a PDF for previewing on the reMarkable 2.

Runs the desktop build of inkdash off-screen at the tablet's resolution
(1872 x 1404, landscape) and puts each screenshot on its own page at the
tablet's 226 dpi, so the pages are pixel-for-pixel what the app would draw:

  1. the dashboard at the physical size of the 7.3" target screen
  2. the gallery view, same size
  3. the dashboard scaled to fill the reMarkable's screen

Copy out/inkdash-preview.pdf to the tablet and view it in landscape.

Usage: .venv/bin/python tools/preview_pdf.py [--app build-desktop/inkdash] [--data FILE]
Needs a desktop build (see README) and Pillow.
"""
import argparse
import os
import subprocess
import sys
import zlib
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT, DPI = 1872, 1404, 226     # reMarkable 2 panel, landscape

PAGES = [
    ("7in3", ["--simulate-inches", "7.3"]),
    ("7in3-gallery", ["--simulate-inches", "7.3", "--show", "gallery"]),
    ("fill", []),
]


def render(app: Path, png: Path, extra: list, common: list) -> Image.Image:
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software")
    cmd = [str(app), "--size", f"{WIDTH}x{HEIGHT}", "--dpi", str(DPI), "--freeze-clock",
           "--screenshot", str(png)] + common + extra
    result = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if result.returncode != 0 or not png.exists():
        sys.exit(f"{' '.join(cmd)} failed:\n{result.stderr}")
    img = Image.open(png).convert("L")
    if img.size != (WIDTH, HEIGHT):
        sys.exit(f"{png}: expected {WIDTH}x{HEIGHT}, got {img.size[0]}x{img.size[1]}")
    return img


def write_pdf(images: list, path: Path, dpi: int) -> None:
    """Minimal PDF: one losslessly compressed greyscale image per page."""
    objs = [b"", b""]                       # 1: catalog, 2: page tree

    def add(obj: bytes) -> int:
        objs.append(obj)
        return len(objs)

    def stream(header: bytes, data: bytes) -> bytes:
        return header[:-2] + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"

    kids = []
    for img in images:
        w, h = img.size
        pw, ph = w * 72 / dpi, h * 72 / dpi
        image = add(stream(b"<< /Type /XObject /Subtype /Image /Width %d /Height %d /ColorSpace /DeviceGray "
                           b"/BitsPerComponent 8 /Filter /FlateDecode >>" % (w, h),
                           zlib.compress(img.tobytes(), 9)))
        content = add(stream(b"<< >>", b"q %.3f 0 0 %.3f 0 0 cm /Im Do Q" % (pw, ph)))
        kids.append(add(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %.3f %.3f] "
                        b"/Resources << /XObject << /Im %d 0 R >> >> /Contents %d 0 R >>" % (pw, ph, image, content)))
    objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>"
    objs[1] = b"<< /Type /Pages /Kids [%s] /Count %d >>" % (b" ".join(b"%d 0 R" % k for k in kids), len(kids))

    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, obj in enumerate(objs, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + obj + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    out += b"".join(b"%010d 00000 n \n" % off for off in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    path.write_bytes(out)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", default=str(ROOT / "build-desktop/inkdash"))
    ap.add_argument("--data", help="dashboard JSON (default: the built-in fake data)")
    ap.add_argument("--artwork", default="great-wave")
    ap.add_argument("--out", default=str(ROOT / "out"))
    args = ap.parse_args()

    app = Path(args.app)
    if not app.exists():
        sys.exit(f"{app} not found; build the desktop app first (see README)")
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    common = ["--artwork", args.artwork] + (["--data", args.data] if args.data else [])

    images = []
    for name, extra in PAGES:
        png = out / f"preview-{name}.png"
        images.append(render(app, png, extra, common))
        print(png.relative_to(ROOT) if png.is_relative_to(ROOT) else png)
    pdf = out / "inkdash-preview.pdf"
    write_pdf(images, pdf, DPI)
    print(f"{pdf.relative_to(ROOT) if pdf.is_relative_to(ROOT) else pdf}: {len(images)} pages")


if __name__ == "__main__":
    main()

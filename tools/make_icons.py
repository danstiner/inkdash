#!/usr/bin/env python3
"""Write the dashboard's icon set to assets/icons/ (see DESIGN.md).

24x24 outline icons with 2-unit round strokes, so they keep a >= 1.5 px stroke
at the 18 px they are mostly drawn at. The weather, light, printer, power and
check shapes are taken from the design reference (dashboard.html); the rest
follow the same style and are adapted from Lucide (ISC, LICENSE-lucide.txt).

Weather icons are named after Home Assistant conditions. "-hero" variants are
drawn at 30 px and may carry more detail (three rain streaks instead of two).
"-white" variants exist for icons drawn on a black fill (lights that are on,
pressed buttons, ticked boxes), "-grey" ones for icons beside grey text.

Usage: python3 tools/make_icons.py   (also removes icons no longer listed)
"""
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets/icons"

CLOUD = '<path d="M7 15a4.5 4.5 0 0 1 .6-9 5.5 5.5 0 0 1 10.2 1.6A3.8 3.8 0 0 1 17.5 15z"/>'
CLOUD_LOW = '<path d="M7 18a4.5 4.5 0 0 1 .6-9 5.5 5.5 0 0 1 10.2 1.6A3.8 3.8 0 0 1 17.5 18z"/>'
RAIN_2 = '<path d="M9 18l-1 3M14 18l-1 3"/>'
RAIN_3 = '<path d="M8 18l-1 3M12 18l-1 3M16 18l-1 3"/>'


def dots(*pts, r=1.1):
    return "".join(f'<circle cx="{x}" cy="{y}" r="{r}" fill="#000000" stroke="none"/>' for x, y in pts)


SUN = ('<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4'
       'M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>')
WIND = ('<path d="M17.7 7.7a2.5 2.5 0 1 1 1.8 4.3H2"/><path d="M9.6 4.6A2 2 0 1 1 11 8H2"/>'
        '<path d="M12.6 19.4A2 2 0 1 0 14 16H2"/>')

WEATHER = {
    # condition: (small, hero); hero defaults to small
    "sunny": (SUN, None),
    "clear-night": ('<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9z"/>', None),
    "partlycloudy": ('<circle cx="9" cy="8" r="3"/><path d="M9 2v1.5M3 8h1.5M4.8 3.8l1 1M13.2 3.8l-1 1"/>'
                     '<path d="M9 20a3.5 3.5 0 0 1 .5-7 4.5 4.5 0 0 1 8.4 1.3A3 3 0 0 1 17.5 20z"/>', None),
    "cloudy": (CLOUD_LOW, None),
    "rainy": (CLOUD + RAIN_2, CLOUD + RAIN_3),
    "pouring": (CLOUD + '<path d="M8 18l-1.5 4M12 18l-1.5 4M16 18l-1.5 4"/>', None),
    "lightning": (CLOUD + '<path d="M13 16l-2.5 3.5h3L11 23"/>', None),
    "lightning-rainy": (CLOUD + '<path d="M13 16l-2.5 3.5h3L11 23"/><path d="M8 18l-1 3M17 18l-1 3"/>', None),
    "snowy": (CLOUD + dots((8, 19), (12, 21), (16, 19)), None),
    "snowy-rainy": (CLOUD + '<path d="M9 18l-1 3"/>' + dots((14, 20)), None),
    "hail": (CLOUD + dots((8, 19.5), (12, 21.5), (16, 19.5), r=1.6), None),
    "fog": ('<path d="M7 12a4.5 4.5 0 0 1 .6-9 5.5 5.5 0 0 1 10.2 1.6A3.8 3.8 0 0 1 17.5 12z"/>'
            '<path d="M5 16h14M7 20h10"/>', None),
    "windy": (WIND, None),
    "windy-variant": (WIND, None),
    "exceptional": ('<path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/>'
                    '<path d="M12 9v4M12 17h.01"/>', None),
}

COLOURS = {"": "#000000", "white": "#ffffff", "grey": "#555555", "track": "#cccccc"}

UI = {
    # name: (paths, extra colour variants)
    "minus": ('<path d="M5 12h14"/>', ["white"]),
    "plus": ('<path d="M5 12h14M12 5v14"/>', ["white"]),
    "bulb": ('<path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-4 10.5c.8.8 1 1.5 1 2.5h6c0-1 .2-1.7 1-2.5A6 6 0 0 0 12 3z"/>',
             ["white"]),
    "cook": ('<path d="M2 12h20M20 12v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-8M4 8l16-4M8.86 6.78l-.45-1.81a2 2 0 0 1 1.45-2.43l1.94-.48a2 2 0 0 1 2.43 1.46l.45 1.8"/>',
             ["white"]),
    "printer": ('<path d="M4 3h16v18H4zM4 8h16"/><path d="M10 8v3l2 2 2-2V8"/><path d="M8 18h8"/>', ["grey"]),
    "bolt": ('<path d="M13 2 5 13.5h6L10 22l8-11.5h-6z"/>', ["grey"]),
    "vacuum": ('<circle cx="12" cy="12" r="9"/><path d="M3.6 9h16.8"/><circle cx="12" cy="15" r="2"/>', ["white", "grey"]),
    "litter": ('<path d="M3 20v-7a9 9 0 0 1 18 0v7z"/><path d="M9 20v-3.5a3 3 0 0 1 6 0V20"/>', ["grey"]),
    "paw": ('<circle cx="11" cy="4" r="2"/><circle cx="18" cy="8" r="2"/><circle cx="20" cy="16" r="2"/>'
            '<path d="M9 10a5 5 0 0 1 5 5v3.5a3.5 3.5 0 0 1-6.84 1.045Q6.52 17.48 4.46 16.84A3.5 3.5 0 0 1 5.5 10Z"/>',
            ["grey"]),
    "car": ('<path d="M19 17h2c.6 0 1-.4 1-1v-3c0-.9-.7-1.7-1.5-1.9C18.7 10.6 16 10 16 10s-1.3-1.4-2.2-2.3c-.5-.4-1.1-.7-1.8-.7H5c-.6 0-1.1.4-1.4.9l-1.4 2.9A3.7 3.7 0 0 0 2 12v4c0 .6.4 1 1 1h2"/><circle cx="7" cy="17" r="2"/><path d="M9 17h6"/><circle cx="17" cy="17" r="2"/>', ["grey"]),
    "car-charging": ('<path d="M19 17h2c.6 0 1-.4 1-1v-3c0-.9-.7-1.7-1.5-1.9C18.7 10.6 16 10 16 10s-1.3-1.4-2.2-2.3c-.5-.4-1.1-.7-1.8-.7H5c-.6 0-1.1.4-1.4.9l-1.4 2.9A3.7 3.7 0 0 0 2 12v4c0 .6.4 1 1 1h2"/><circle cx="7" cy="17" r="2"/><path d="M9 17h6"/><circle cx="17" cy="17" r="2"/><path d="m19.5 1.5-2 3h3l-2 3" stroke-width="1.6"/>', ["grey"]),
    "check": ('<path d="M5 12.5l4.5 4.5L19 7.5"/>', ["white", "grey"]),
    "garage": ('<path d="M3 21V9l9-6 9 6v12"/><path d="M7 21v-9h10v9M7 15h10M7 18h10"/>', []),
    "offline": ('<path d="M7 19a4.5 4.5 0 0 1-.4-9A6 6 0 0 1 17.8 8.6a5.2 5.2 0 0 1 .2 10.4z"/><path d="M3 3l18 18"/>',
                ["white", "grey"]),
    "alert": ('<circle cx="12" cy="12" r="9"/><path d="M12 7.5v5.5M12 16.5h.01"/>', ["white", "grey"]),
    "battery-low": ('<rect width="16" height="10" x="2" y="7" rx="2" ry="2"/><line x1="22" x2="22" y1="11" y2="13"/>'
                    '<line x1="6" x2="6" y1="11" y2="13"/>', []),
    "close": ('<path d="M4.625 4.625 19.375 19.375M19.375 4.625 4.625 19.375"/>', ["grey"]),
    "chevron-right": ('<path d="m9 18 6-6-6-6"/>', ["grey"]),
    "chevron-up": ('<path d="M4 17l8-10 8 10"/>', ["track"]),
    "chevron-down": ('<path d="M4 7l8 10 8-10"/>', ["track"]),
    "plant": ('<path d="M12 14v-4"/><path d="M12 10c0-3.5 2-5.5 5.5-5.5 0 3.5-2 5.5-5.5 5.5z"/>'
              '<path d="M12 10c0-2.5-2-4.5-5.5-4.5 0 2.5 2 4.5 5.5 4.5z"/><path d="M7 14h10l-1.5 7h-7z"/>',
              ["white", "grey"]),
    "play": ('<path d="M7 4l12 8-12 8z" fill="#000000"/>', ["white", "grey"]),
    "pause": ('<rect x="6" y="4" width="3" height="16" rx="1" fill="#000000"/>'
              '<rect x="15" y="4" width="3" height="16" rx="1" fill="#000000"/>', ["white", "grey"]),
    "x": ('<path d="M4.625 4.625 19.375 19.375M19.375 4.625 4.625 19.375" stroke-width="3.25"/>', ["white"]),
    "skip-back": ('<path d="M19 5 9 12l10 7z" fill="#000000"/><path d="M5 5v14"/>', ["white", "grey"]),
    "skip-forward": ('<path d="M5 5l10 7-10 7z" fill="#000000"/><path d="M19 5v14"/>', ["white", "grey"]),
    "unlock": ('<rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 7.8-1.2"/>', []),
    "volume-down": ('<path d="M10 6 6 9.5H2.5v5H6l4 3.5z" fill="#000000" stroke-width="3.25"/>'
                    '<path d="M14 9.5a3.5 3.5 0 0 1 0 5" stroke-width="3.25"/>', ["grey"]),
    "volume-up": ('<path d="M10 6 6 9.5H2.5v5H6l4 3.5z" fill="#000000" stroke-width="3.25"/>'
                  '<path d="M14 9.5a3.5 3.5 0 0 1 0 5" stroke-width="3.25"/>'
                  '<path d="M20 5.5a9 9 0 0 1 0 13" stroke-width="3.25"/>', ["grey"]),
}


def svg(body: str, colour: str) -> str:
    body = body.replace("#000000", colour)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" '
            f'fill="none" stroke="{colour}" stroke-width="2" stroke-linecap="round" '
            f'stroke-linejoin="round">{body}</svg>\n')


def main() -> None:
    files = {}
    for cond, (small, hero) in WEATHER.items():
        files[f"weather-{cond}.svg"] = svg(small, "#000000")
        files[f"weather-{cond}-hero.svg"] = svg(hero or small, "#000000")
    for name, (body, variants) in UI.items():
        for v in [""] + variants:
            files[f"{name}{'-' + v if v else ''}.svg"] = svg(body, COLOURS[v])

    OUT.mkdir(parents=True, exist_ok=True)
    for stale in OUT.glob("*.svg"):
        if stale.name not in files:
            stale.unlink()
    for name, text in files.items():
        (OUT / name).write_text(text)
    print(f"wrote {len(files)} icons to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()

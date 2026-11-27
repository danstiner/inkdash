"""Width check matching the screen's text layout (no kerning)."""
from pathlib import Path

from fontTools.ttLib import TTFont

DEFAULT_FONT = Path(__file__).parent / "fonts" / "ShipporiMinchoB1-Medium.ttf"


class TextFit:
    # The summary on the dashboard: serif 18 across columns 1-2, 501.3 design px (DESIGN.md).
    def __init__(self, font_path: Path = DEFAULT_FONT, px: float = 18, width: float = 501.3):
        font = TTFont(font_path)
        self._cmap = font.getBestCmap()
        self._hmtx = font["hmtx"]
        self._upem = font["head"].unitsPerEm
        self.px = px
        self.line_width = width

    def _advance(self, ch: str) -> int:
        glyph = self._cmap.get(ord(ch)) or self._cmap[ord("?")]
        return self._hmtx[glyph][0]

    def width(self, text: str) -> float:
        return sum(self._advance(c) for c in text) * self.px / self._upem

    def lines(self, text: str) -> list[str]:
        out: list[str] = []
        current = ""
        for word in text.split(" "):
            candidate = f"{current} {word}" if current else word
            if current and self.width(candidate) > self.line_width:
                out.append(current)
                current = word
            else:
                current = candidate
        if current or not out:
            out.append(current)
        return out

    def check(self, text: str, max_lines: int = 3, max_chars: int = 150) -> str | None:
        if len(text) > max_chars:
            return f"longer than {max_chars} characters"
        n = len(self.lines(text))
        if n > max_lines:
            return f"wraps to {n} lines at {self.line_width:g} px"
        return None

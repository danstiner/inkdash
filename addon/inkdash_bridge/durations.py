import re
from dataclasses import dataclass

_FRACTIONS = {"½": 0.5, "¼": 0.25, "¾": 0.75, "⅓": 1 / 3, "⅔": 2 / 3}
_UNIT_SECONDS = {"s": 1, "m": 60, "h": 3600}

_NUM = r"(?:\d+\s+\d+/\d+|\d*[½¼¾⅓⅔]|\d+(?:\.\d+)?)"
_UNIT = r"(?:seconds?|secs?|minutes?|mins?|hours?|hrs?)\b"
_SPAN = rf"{_NUM}(?:\s*(?:to|or|-|–)\s*{_NUM})?\s*{_UNIT}"
_RE = re.compile(
    rf"(?<![\w./])(?P<first>{_SPAN})(?:\s+(?P<second>{_SPAN}))?", re.IGNORECASE
)
_PARTS = re.compile(rf"(?P<a>{_NUM})(?:\s*(?:to|or|-|–)\s*(?P<b>{_NUM}))?\s*(?P<unit>\w+)", re.IGNORECASE)


@dataclass(frozen=True)
class Duration:
    start: int
    end: int
    seconds: int


def _number(s: str) -> float:
    s = s.strip()
    if "/" in s:
        whole, frac = s.split()
        num, den = frac.split("/")
        return int(whole) + int(num) / int(den)
    if s[-1] in _FRACTIONS:
        return (int(s[:-1]) if s[:-1] else 0) + _FRACTIONS[s[-1]]
    return float(s)


def _span_seconds(span: str) -> float:
    m = _PARTS.fullmatch(span)
    shorter = min(_number(m["a"]), _number(m["b"]) if m["b"] else float("inf"))
    return shorter * _UNIT_SECONDS[m["unit"][0].lower()]


def find_durations(text: str) -> list[Duration]:
    """Timer-worthy durations in `text`, sorted by start and non-overlapping.

    Each span covers the number(s) and unit only; ranges use the shorter end
    and compounds ("1 hour 30 minutes") are summed.
    """
    out = []
    for m in _RE.finditer(text):
        total = _span_seconds(m["first"])
        if m["second"]:
            total += _span_seconds(m["second"])
        out.append(Duration(m.start(), m.end(), round(total)))
    return out

import re
from dataclasses import dataclass

_FRACTIONS = {"½": 0.5, "¼": 0.25, "¾": 0.75, "⅓": 1 / 3, "⅔": 2 / 3}
_UNIT_SECONDS = {"s": 1, "m": 60, "h": 3600}

# A number as recipes write it. Mixed numbers ("1 1/2", "1-1/2", "1 ½", "1½") come first, so
# that "1-1/2" is one and a half rather than a range from 1 to ½.
NUMBER = r"(?:\d+\s*-\s*\d+/\d+|\d+\s+\d+/\d+|\d+\s*[½¼¾⅓⅔]|[½¼¾⅓⅔]|\d+/\d+|\d+(?:\.\d+)?)"
_NUM = NUMBER
_UNIT = r"(?:seconds?|secs?|minutes?|mins?|hours?|hrs?)(?![^\W\d_])"
_SPAN = rf"{_NUM}(?:\s*(?:to|or|-|–)\s*{_NUM})?\s*{_UNIT}"
# A compound's parts may be joined by "and" or a comma, on the same line.
_JOIN = r"[ \t]*(?:(?:,|\band\b)[ \t]*)?"
_RE = re.compile(
    rf"(?<![\w./])(?P<first>{_SPAN})(?:{_JOIN}(?P<second>{_SPAN}))?", re.IGNORECASE
)
_MIXED = re.compile(r"(?:(?P<whole>\d+)(?:\s+|\s*-\s*))?(?P<num>\d+)/(?P<den>\d+)")
_PARTS = re.compile(rf"(?P<a>{_NUM})(?:\s*(?:to|or|-|–)\s*(?P<b>{_NUM}))?\s*(?P<unit>\w+)", re.IGNORECASE)


@dataclass(frozen=True)
class Duration:
    start: int
    end: int
    seconds: int


def _number(s: str) -> float:
    s = s.strip()
    if m := _MIXED.fullmatch(s):
        return int(m["whole"] or 0) + int(m["num"]) / int(m["den"])
    if s[-1] in _FRACTIONS:
        whole = s[:-1].strip()
        return (int(whole) if whole else 0) + _FRACTIONS[s[-1]]
    return float(s)


def _unit_seconds(span: str) -> int:
    return _UNIT_SECONDS[_PARTS.fullmatch(span)["unit"][0].lower()]


def _span_seconds(span: str) -> float:
    m = _PARTS.fullmatch(span)
    shorter = min(_number(m["a"]), _number(m["b"]) if m["b"] else float("inf"))
    return shorter * _unit_seconds(span)


def find_durations(text: str) -> list[Duration]:
    """Timer-worthy durations in `text`, sorted by start and non-overlapping.

    Each span covers the number(s) and unit only; ranges use the shorter end.
    A compound ("1 hour 30 minutes", "1 hour and 30 minutes", "1 hr, 30 min")
    needs a strictly smaller second unit on the same line; anything else is
    emitted as separate durations.
    """
    out = []
    pos = 0
    while m := _RE.search(text, pos):
        first, second = m["first"], m["second"]
        end = m.end()
        total = _span_seconds(first)
        if second and _unit_seconds(second) < _unit_seconds(first):
            total += _span_seconds(second)
        else:
            end = m.start("first") + len(first)
        out.append(Duration(m.start(), end, round(total)))
        pos = end
    return out

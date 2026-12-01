import math
from datetime import datetime, timedelta


# CLDR's US English time format puts a narrow no-break space before am/pm.
NNBSP = "\u202f"


def hhmm(dt: datetime) -> str:
    return f"{dt.hour:02d}:{dt.minute:02d}"


def _h12(dt: datetime) -> int:
    return dt.hour % 12 or 12


def clock(dt: datetime) -> str:
    return f"{_h12(dt)}:{dt.minute:02d}"


def clock_ampm(dt: datetime) -> str:
    """"3:50\u202fpm": a time with its am/pm, after NNBSP."""
    return f"{clock(dt)}{NNBSP}{'pm' if dt.hour >= 12 else 'am'}"


def round5(dt: datetime) -> datetime:
    """Nearest 5 minutes, halves up; seconds and microseconds become 0."""
    base = dt.replace(minute=dt.minute - dt.minute % 5, second=0, microsecond=0)
    rest = (dt - base).total_seconds()
    return base + timedelta(minutes=5) if rest >= 150 else base


def error_text(e: BaseException) -> str:
    """An exception for a log line: its text, or its type when it has none (a bare TimeoutError())."""
    return str(e) or type(e).__name__


def whole(x: float | None) -> int | None:
    """Nearest integer, halves up (not banker's rounding); None passes through."""
    return None if x is None else math.floor(x + 0.5)

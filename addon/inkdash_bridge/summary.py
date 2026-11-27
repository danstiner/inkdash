"""Building blocks for the daily summary: facts, change digest, rules, instructions."""
import hashlib
import json
import logging
from collections.abc import Callable
from datetime import UTC, datetime, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from inkdash_bridge.ha import HAClient
from inkdash_bridge.options import SummaryOpt

from inkdash_bridge.fmt import clock, clock_ampm, hhmm
from inkdash_bridge.sources.home import LITTER_BUSY
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.textfit import TextFit

INSTRUCTIONS = (
    "Write the short summary shown under the clock on a home dashboard: one to three sentences. "
    "Mention only what is unusual or worth planning around today, from the facts below. "
    "In house, warnings need someone's attention: mention them before anything else; "
    "inProgress items are routine, worth a word only when they matter today. "
    "Calm, plain tone. About 25 words, at most 160 characters. "
    "Use 12-hour times in words where natural (\"at four\"). "
    "No emoji, no greeting, no quotation marks, no list. "
    "Reply with the summary only: no notes, no counting, no drafts."
)

_WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
_MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August",
           "September", "October", "November", "December"]
_WET = {"rainy": "Rain", "pouring": "Rain", "lightning-rainy": "Storms",
        "snowy": "Snow", "snowy-rainy": "Sleet", "hail": "Hail"}


def _hour12(hour: int, minute: int = 0) -> str:
    """"7pm", "4:30pm": the fallback summary's times."""
    h = hour % 12 or 12
    return (f"{h}:{minute:02d}" if minute else str(h)) + ("pm" if hour >= 12 else "am")


def facts(contract: dict, hourly: list[dict], tz: ZoneInfo, now: datetime) -> dict:
    local = now.astimezone(tz)
    entries = contract["calendar"]["today"]
    now_hm = hhmm(local)
    events, upcoming = [], None
    for e in entries:
        if e.get("allDay"):
            continue
        start = datetime.strptime(e["start"], "%H:%M")
        if e["end"] > now_hm:
            events.append({"time": clock_ampm(start), "title": e["title"]})
        if upcoming is None and e["start"] > now_hm:
            upcoming = {"hour": _hour12(start.hour, start.minute), "title": e["title"]}
    status = next((c for c in contract["cards"] if c["type"] == "status"), None)
    rows = status["rows"] if status else []
    return {
        "date": f"{_WEEKDAYS[local.weekday()]} {local.day} {_MONTHS[local.month - 1]}",
        "allDay": [e["title"] for e in entries if e.get("allDay")],
        "events": events,
        "forecast": rest_of_day(hourly, tz, now),
        "openTodos": sum(1 for t in contract["tasks"] if not t["done"]),
        # The Home card's tiers: bold rows need attention, the rest are in progress.
        "house": {"warnings": [_row_text(r) for r in rows if r.get("strong")],
                  "inProgress": [_row_text(r) for r in rows if not r.get("strong")]},
        "_next": upcoming,
        # What the digest hashes: today's timed events whole (not only those still to come)
        # and the kinds of the house exceptions, not their text.
        "_timed": [[e["title"], e["start"]] for e in entries if not e.get("allDay")],
        "_house_kinds": [r.get("icon") or "" for r in rows if r["text"] != LITTER_BUSY],
    }


def _row_text(row: dict) -> str:
    """A Home row as one phrase. The right-hand detail is an end time ("Printing 3:50"
    on the card), so the model reads "Printing until 3:50"."""
    return f"{row['text']} until {row['detail']}" if row.get("detail") else row["text"]


def public_facts(f: dict) -> dict:
    return {k: v for k, v in f.items() if not k.startswith("_")}


def _conditions(forecast: list[dict]) -> list[str]:
    """Distinct consecutive conditions for the rest of today, without hours."""
    out: list[str] = []
    for h in forecast:
        if not out or out[-1] != h["condition"]:
            out.append(h["condition"])
    return out


def digest(f: dict) -> str:
    """Hashes only material facts, so the summary is rewritten for real changes and not
    for the clock moving, an event ending, or a power reading or print ETA shifting."""
    material = {
        "allDay": f["allDay"],
        "timed": f.get("_timed", []),
        "conditions": _conditions(f["forecast"]),
        "house": sorted(f.get("_house_kinds", [])),
    }
    return hashlib.sha1(json.dumps(material, sort_keys=True).encode()).hexdigest()


def _weather_part(forecast: list[dict]) -> str | None:
    if not forecast:
        return None
    wet = [h["condition"] in _WET for h in forecast]
    if wet[0]:
        word = _WET[forecast[0]["condition"]]
        if all(wet):
            return f"{word} all day"
        i = wet.index(False)
        return f"{word} until {_hour_label(forecast[i]['hour'])}"
    if any(wet):
        i = wet.index(True)
        return f"{_WET[forecast[i]['condition']]} from {_hour_label(forecast[i]['hour'])}"
    return None


def _hour_label(hhmm_text: str) -> str:
    h, m = hhmm_text.split(":")
    return _hour12(int(h), int(m))


def rules_summary(f: dict, fit: TextFit) -> str:
    first = f["allDay"][0] if f["allDay"] else None
    weather = _weather_part(f["forecast"])
    nxt = f.get("_next")
    event = f"{nxt['title']} at {nxt['hour']}" if nxt else None

    rest = [weather, event]
    while True:
        parts = [p for p in rest if p]
        # A title that ends in its own punctuation ("Binksy!") takes no extra full stop.
        lead = first if first and first[-1] in ".!?" else f"{first}."
        if first and parts:
            text = f"{lead} {'; '.join(parts)}."
        elif first:
            text = lead
        elif parts:
            text = f"{'; '.join(parts)}."
        else:
            return f"A quiet {f['date'].split()[0]}."
        text = text[0].upper() + text[1:]
        if fit.check(text) is None or not parts:
            return text
        rest[1 if rest[1] else 0] = None


log = logging.getLogger(__name__)

MIN_GAP = timedelta(minutes=30)
MAX_WRITES_PER_DAY = 10
LOG_KEEP = timedelta(days=30)


_PAIRS = {'"': '"', "'": "'", "\u201c": "\u201d", "\u2018": "\u2019"}


def _clean(text: str) -> str:
    text = " ".join(text.split())
    if len(text) >= 2 and _PAIRS.get(text[0]) == text[-1]:
        text = text[1:-1].strip()
    return text


class SummaryRunner:
    """Decides when to write the summary and writes it through the AI Task chain."""

    def __init__(self, ha: HAClient, opts: SummaryOpt, fit: TextFit, log_path: Path, *,
                 tz: ZoneInfo | None = None,
                 clock: Callable[[], datetime] = lambda: datetime.now(UTC)) -> None:
        self._ha = ha
        self._opts = opts
        self._fit = fit
        self.log_path = log_path
        self.tz = tz  # the bridge sets it once Home Assistant's time zone is known
        self._clock = clock
        self._at = sorted(time.fromisoformat(t) for t in opts.at)
        self._last_at: datetime | None = None
        self._last_digest: str | None = None
        self._writes: dict = {}  # local date -> number of writes

    def _local(self, now: datetime) -> datetime:
        return now.astimezone(self.tz or UTC)

    def due(self, now: datetime, digest: str) -> bool:
        local = self._local(now)
        count = self._writes.get(local.date(), 0)
        if count == 0:
            return bool(self._at) and local.time() >= self._at[0]
        last = self._local(self._last_at)
        if any(last.time() < t <= local.time() for t in self._at if last.date() == local.date()):
            return True
        return (digest != self._last_digest and now - self._last_at >= MIN_GAP
                and count < MAX_WRITES_PER_DAY)

    async def write(self, facts: dict) -> tuple[str, str]:
        started = self._clock()
        attempts: list[dict] = []
        public: dict = {}
        try:
            try:
                public = public_facts(facts)
                text, source = await self._chain(public, attempts)
            except Exception:
                log.exception("building or sending the summary request failed; using the fallback")
                text, source = None, ""
            if text is None:
                text, source = self._fallback(facts)
        except Exception:
            log.exception("writing the summary failed")
            text, source = "", "error"
        finally:
            # A write was attempted: advance the state even on failure, so a failing write
            # is not retried on every rebuild.
            day = self._local(started).date()
            self._writes[day] = self._writes.get(day, 0) + 1
            self._last_at = started
            try:
                self._last_digest = digest(facts)
            except Exception:
                self._last_digest = None
        try:
            self._append_log(started, source, public, attempts, text)
        except (OSError, TypeError, ValueError):
            log.exception("could not write the summary log")
        return text, source

    def _fallback(self, facts: dict) -> tuple[str, str]:
        if self._opts.fallback == "rules":
            return rules_summary(facts, self._fit), "rules"
        return "", "none"

    async def _chain(self, public: dict, attempts: list[dict]) -> tuple[str, str] | tuple[None, str]:
        base = (self._opts.instructions or INSTRUCTIONS) + "\n\nFacts:\n" + json.dumps(public, ensure_ascii=False)
        for model in self._opts.models:
            instructions = base
            for _ in range(2):
                try:
                    response = await self._ha.call_service(
                        "ai_task", "generate_data",
                        {"task_name": "inkdash summary", "instructions": instructions, "entity_id": model},
                        return_response=True, timeout=self._opts.timeout_s)
                    data = response.get("data") if isinstance(response, dict) else None
                except Exception as e:
                    reason = f"{type(e).__name__}: {e}" if str(e) else type(e).__name__
                    attempts.append({"model": model, "output": None, "reason": reason})
                    break
                if not isinstance(data, str):
                    output, reason = None, "not text"
                else:
                    output = _clean(data)
                    reason = "empty" if not output else self._fit.check(output)
                attempts.append({"model": model, "output": output, "reason": reason})
                if reason is None:
                    return output, model
                instructions = base + f"\n\nYour previous answer was rejected: {reason}. Try again."
        return None, ""

    def _append_log(self, now: datetime, source: str, public: dict, attempts: list[dict], text: str) -> None:
        self.log_path.parent.mkdir(parents=True, exist_ok=True)
        cutoff = now - LOG_KEEP
        kept = []
        if self.log_path.exists():
            for line in self.log_path.read_text().splitlines():
                try:
                    if datetime.fromisoformat(json.loads(line)["at"]) >= cutoff:
                        kept.append(line)
                except (ValueError, KeyError, TypeError):
                    continue
        kept.append(json.dumps({"at": now.isoformat(), "source": source, "facts": public,
                                "attempts": attempts, "text": text}, ensure_ascii=False))
        self.log_path.write_text("\n".join(kept) + "\n")

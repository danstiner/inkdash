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
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.textfit import TextFit

INSTRUCTIONS = (
    "Write the one- or two-sentence summary shown under the clock on a home dashboard. "
    "Mention only what is unusual or worth planning around today, from the facts below. "
    "Calm, plain tone. At most 100 characters. "
    "Use 12-hour times in words where natural (\"at four\"). "
    "No emoji, no greeting, no quotation marks, no list. Reply with the summary only."
)

_WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
_MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August",
           "September", "October", "November", "December"]
_WET = {"rainy": "Rain", "pouring": "Rain", "lightning-rainy": "Storms",
        "snowy": "Snow", "snowy-rainy": "Sleet", "hail": "Hail"}


def _hour12(hour: int, minute: int = 0) -> str:
    h = hour % 12 or 12
    return f"{h}:{minute:02d}" if minute else str(h)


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
    return {
        "date": f"{_WEEKDAYS[local.weekday()]} {local.day} {_MONTHS[local.month - 1]}",
        "allDay": [e["title"] for e in entries if e.get("allDay")],
        "events": events,
        "forecast": rest_of_day(hourly, tz, now),
        "openTodos": sum(1 for t in contract["tasks"] if not t["done"]),
        "house": [r["text"] for r in (status["rows"] if status else []) if r.get("strong")],
        "_next": upcoming,
    }


def public_facts(f: dict) -> dict:
    return {k: v for k, v in f.items() if not k.startswith("_")}


def _condition_runs(forecast: list[dict]) -> list[list[str]]:
    runs: list[list[str]] = []
    for h in forecast:
        if not runs or runs[-1][0] != h["condition"]:
            runs.append([h["condition"], h["hour"]])
    return runs


def digest(f: dict) -> str:
    material = {
        "allDay": f["allDay"],
        "events": f["events"],
        "conditions": _condition_runs(f["forecast"]),
        "house": f["house"],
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
        if first and parts:
            text = f"{first}. {'; '.join(parts)}."
        elif first:
            text = f"{first}."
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
_QUOTES = "\"'\u201c\u201d\u2018\u2019"


def _clean(text: str) -> str:
    return " ".join(text.split()).strip(_QUOTES).strip()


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
        public = public_facts(facts)
        base = INSTRUCTIONS + "\n\nFacts:\n" + json.dumps(public, ensure_ascii=False)
        attempts: list[dict] = []
        text, source = None, ""
        for model in self._opts.models:
            instructions = base
            for attempt in range(2):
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
                    text, source = output, model
                    break
                instructions = base + f"\n\nYour previous answer was rejected: {reason}. Try again."
            if text is not None:
                break
        if text is None:
            if self._opts.fallback == "rules":
                text, source = rules_summary(facts, self._fit), "rules"
            else:
                text, source = "", "none"
        now = self._clock()
        day = self._local(now).date()
        self._writes[day] = self._writes.get(day, 0) + 1
        self._last_at, self._last_digest = now, digest(facts)
        try:
            self._append_log(now, source, public, attempts, text)
        except OSError:
            log.exception("could not write the summary log")
        return text, source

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

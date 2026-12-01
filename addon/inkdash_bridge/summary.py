"""Building blocks for the daily summary: facts, change digest, rules, instructions."""
import hashlib
import json
import logging
import re
from collections.abc import Callable
from typing import TYPE_CHECKING
from datetime import UTC, date, datetime, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from inkdash_bridge.ha import HAClient
from inkdash_bridge.options import SummaryOpt

from inkdash_bridge.fmt import NNBSP, hhmm
from inkdash_bridge.sources.calendar import event_details, events_on
from inkdash_bridge.model import num
from inkdash_bridge.sources.home import LITTER_BUSY, pet_name, printer_end, printing
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.textfit import TextFit

if TYPE_CHECKING:
    from inkdash_bridge.build import Inputs
    from inkdash_bridge.options import Options

INSTRUCTIONS = (
    "Write the short summary shown under the clock on a home dashboard: one to three sentences. "
    "Mention only what is unusual or worth planning around today, from the facts below. "
    "In house, warnings need someone's attention: mention them before anything else; "
    "active items are routine, worth a word only when they matter today. "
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
    """"7\u202fpm", "4:30\u202fpm": the fallback summary's times (shown on screen)."""
    h = hour % 12 or 12
    return (f"{h}:{minute:02d}" if minute else str(h)) + NNBSP + ("pm" if hour >= 12 else "am")


_AMPM = re.compile(r"(\d)\s*([ap])(?:\.m\.?|m\b)", re.IGNORECASE)


def screen_ampm(text: str) -> str:
    """Every "3pm", "3 PM", "3 p.m." in on-screen text as "3\u202fpm" (digit, NNBSP, lowercase).
    A "p.m." that ends a sentence keeps its dot as the full stop ("until 5 pm.")."""
    def one(m: re.Match) -> str:
        rest = text[m.end():]
        ends = m[0].endswith(".m.") and (not rest.strip() or (rest[:1].isspace() and rest.lstrip()[:1].isupper()))
        return f"{m[1]}{NNBSP}{m[2].lower()}m" + ("." if ends else "")
    return _AMPM.sub(one, text)


def _time(t: time) -> str:
    """"2 pm", "2:25 pm": the one way the facts write a time of day."""
    return f"{t.hour % 12 or 12}{f':{t.minute:02d}' if t.minute else ''} {'pm' if t.hour >= 12 else 'am'}"


def _day(d: date) -> str:
    return f"{_WEEKDAYS[d.weekday()]} {d.day} {_MONTHS[d.month - 1]}"


def facts(contract: dict, inputs: "Inputs", opts: "Options", now: datetime) -> dict:
    """Today's data for the model, as data: every time local, today's as "2:25 pm" and
    another day's with its date ("Friday 27 November, 2:25 pm"), so it can compare
    anything with "now" itself."""
    tz = inputs.tz
    local = now.astimezone(tz)
    today = local.date()

    def moment(dt: datetime) -> str:
        dt = dt.astimezone(tz)
        return _time(dt.time()) if dt.date() == today else f"{_day(dt.date())}, {_time(dt.time())}"

    def clock_text(hm: str) -> str:
        return _time(time.fromisoformat(hm)) if hm != "23:59" else "midnight"

    entries = contract["calendar"]["today"]
    details = event_details(events_on(inputs.calendar, tz, today),
                            {cid: inputs.states[cid].attributes.get("friendly_name")
                             for cid in inputs.calendar if cid in inputs.states})
    now_hm = hhmm(local)
    events, upcoming = [], None
    for e in entries:
        if e.get("allDay"):
            continue
        events.append({"start": clock_text(e["start"]), "end": clock_text(e["end"]), "title": e["title"],
                       **details.get(e["title"], {})})
        if upcoming is None and e["start"] > now_hm:
            start = time.fromisoformat(e["start"])
            upcoming = {"hour": _hour12(start.hour, start.minute), "title": e["title"]}

    f: dict = {"now": {"date": _day(today), "time": _time(local.time())}}
    sun = inputs.states.get("sun.sun")
    times = {}
    for key, attr in (("sunset", "next_setting"), ("sunrise", "next_rising")):
        try:
            times[key] = moment(datetime.fromisoformat(sun.attributes[attr]))
        except (AttributeError, KeyError, TypeError, ValueError):
            pass
    if times:
        f["sun"] = times
    forecast = rest_of_day(inputs.hourly, tz, now)
    status = next((c for c in contract["cards"] if c["type"] == "status"), None)
    # Rows with "hideWith" are the app's to show or hide; they are not house facts.
    rows = [r for r in status["rows"] if not r.get("hideWith")] if status else []
    end = printer_end(inputs.states, opts.printer, now, tz) if opts.printer and printing(inputs.states, opts.printer) else None

    def row_text(r: dict) -> str:
        if r.get("icon") == "printer" and end is not None:
            return f"{r['text']} until {moment(end)}"
        return _row_text(r)

    details_by_id = {t.id: t for t in inputs.tasks}

    def todo(t: dict) -> dict:
        """An open to-do with what Todoist says about it, the empty parts left out."""
        task = details_by_id.get(t["id"])
        out: dict = {"title": t["title"]}
        if task and task.project:
            out["project"] = task.project
        if task and task.due_at:
            at = task.due_at if task.due_at.tzinfo else task.due_at.replace(tzinfo=tz)
            out["due"] = moment(at)
        elif t.get("due"):
            out["due"] = _day(date.fromisoformat(t["due"][:10]))
        if task:
            extra = {"repeats": task.repeats,
                     "deadline": task.deadline and _day(task.deadline),
                     "priority": {4: "p1", 3: "p2", 2: "p3"}.get(task.priority),
                     "labels": list(task.labels),
                     "description": task.description[:300]}
            out.update({k: v for k, v in extra.items() if v})
        return out

    def source(r: dict) -> str | None:
        """The entity a Home row reports on (none for a notification)."""
        icon = r.get("icon")
        if icon == "plant":
            return next((p.moisture for p in opts.plants if r["text"].startswith(p.name)), None)
        option = {"printer": (opts.printer, "state"), "bolt": (opts.power, "entity"),
                  "garage": (opts.garage, "door"), "vacuum": (opts.vacuum, "entity"),
                  "litter": (opts.litter_box, "status"), "paw": (opts.litter_box, "status")}.get(icon)
        return getattr(option[0], option[1]) if option and option[0] else None

    def house_row(r: dict) -> dict:
        """The row's text with what it is about: its device's name, else the entity's own."""
        entity = source(r)
        state = inputs.states.get(entity) if entity else None
        device = entity and (inputs.device_names.get(entity) or (state and state.attributes.get("friendly_name")))
        return {**({"device": device} if device else {}), "status": row_text(r)}

    f.update({
        "allDayEvents": [{"title": e["title"], **details.get(e["title"], {})} for e in entries if e.get("allDay")],
        "events": events,
        "todos": [todo(t) for t in contract["tasks"] if not t["done"]],
        "forecast": [{"time": _time(time.fromisoformat(h["hour"])), "condition": h["condition"],
                      "temperature": h["temperature"], "precipitationChance": h["precip"]} for h in forecast],
        # The Home card's tiers: bold rows need attention, the rest are in progress.
        "house": {"warnings": [house_row(r) for r in rows if r.get("strong")],
                  "active": [house_row(r) for r in rows if not r.get("strong")]},
        **({"pets": [pet]} if (pet := _pet(inputs, opts)) else {}),
        "_next": upcoming,
        # For the digest and the rules fallback.
        "_allDay": [e["title"] for e in entries if e.get("allDay")],
        "_forecast": forecast,
        # What the digest hashes: today's timed events whole (not only those still to come)
        # and the kinds of the house exceptions, not their text.
        "_timed": [[e["title"], e["start"]] for e in entries if not e.get("allDay")],
        "_house_kinds": [r.get("icon") or "" for r in rows if r["text"] != LITTER_BUSY],
    })
    return f


def _pet(inputs: "Inputs", opts: "Options") -> dict | None:
    """The litter box's pet: name, last weight and visits today, as far as known."""
    lb = opts.litter_box
    if lb is None:
        return None
    pet: dict = {}
    weight = num(inputs.states, lb.pet_weight)
    if weight is not None and weight > 0:
        unit = inputs.states[lb.pet_weight].attributes.get("unit_of_measurement")
        pet["weight"] = f"{weight:.1f}" + (f" {unit}" if unit else "")
    visits = num(inputs.states, lb.pet_visits)
    if visits is not None:
        pet["visitsToday"] = int(visits)
    return {"name": pet_name(lb, inputs.device_names), **pet} if pet else None


def _row_text(row: dict) -> str:
    """A Home row as one phrase. The right-hand detail is an end time ("Printing 3:50 pm"
    on the card), so the model reads "Printing until 3:50 pm", with an ordinary space."""
    return f"{row['text']} until {row['detail'].replace(NNBSP, ' ')}" if row.get("detail") else row["text"]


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
        "allDay": f["_allDay"],
        "timed": f.get("_timed", []),
        "conditions": _conditions(f["_forecast"]),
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
    first = f["_allDay"][0] if f["_allDay"] else None
    weather = _weather_part(f["_forecast"])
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
            return f"A quiet {f['now']['date'].split()[0]}."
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
                    output = screen_ampm(_clean(data))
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

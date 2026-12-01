import asyncio
import json
from datetime import UTC, datetime, timedelta
from zoneinfo import ZoneInfo

import pytest

from inkdash_bridge.ha import HAError
from inkdash_bridge.options import SummaryOpt
from inkdash_bridge.summary import INSTRUCTIONS, SummaryRunner, digest, public_facts, screen_ampm
from inkdash_bridge.textfit import TextFit

TZ = ZoneInfo("America/Los_Angeles")
FACTS = {"now": {"date": "Thursday 26 November", "time": "12 pm"}, "allDayEvents": [{"title": "Thanksgiving"}], "events": [],
         "todos": [{"title": "Chill the cider"}],
         "forecast": [{"time": "12 pm", "condition": "sunny", "temperature": 50, "precipitationChance": 0}],
         "house": {"warnings": [], "active": []}, "_timed": [], "_house_kinds": [], "_next": {"hour": "4pm", "title": "Dinner"},
         "_allDay": ["Thanksgiving"], "_forecast": [{"hour": "12:00", "condition": "sunny", "temperature": 50, "precip": 0}]}


class StubHA:
    """call_service replies from a script: a dict, an Exception, or "hang" (honours the timeout)."""

    def __init__(self, *script):
        self.script = list(script)
        self.calls: list[tuple] = []

    async def call_service(self, domain, service, data=None, *, target=None, return_response=False, timeout=30):
        self.calls.append((domain, service, data, return_response, timeout))
        item = self.script.pop(0)
        if item == "hang":
            try:
                async with asyncio.timeout(timeout):
                    await asyncio.sleep(30)
            except TimeoutError:
                raise HAError("timeout") from None
        if isinstance(item, Exception):
            raise item
        return item


def reply(text):
    return {"data": text, "conversation_id": "c"}


def runner(tmp_path, ha, *, models=("ai_task.a", "ai_task.b"), clock=None, **opt):
    opts = SummaryOpt(models=models, timeout_s=opt.pop("timeout_s", 1), **opt)
    return SummaryRunner(ha, opts, TextFit(), tmp_path / "data" / "summary-log.jsonl", tz=TZ,
                         **({"clock": clock} if clock else {}))


def log_lines(r):
    return [json.loads(line) for line in r.log_path.read_text().splitlines()]


async def test_first_model_used(tmp_path):
    ha = StubHA(reply('  "A calm Thursday.\nEnjoy."  '))
    r = runner(tmp_path, ha)
    assert await r.write(FACTS) == ("A calm Thursday. Enjoy.", "ai_task.a")
    domain, service, data, ret, timeout = ha.calls[0]
    assert (domain, service, ret, timeout) == ("ai_task", "generate_data", True, 1)
    assert data == {"task_name": "inkdash summary", "entity_id": "ai_task.a",
                    "instructions": INSTRUCTIONS + "\n\nFacts:\n"
                    + json.dumps(public_facts(FACTS), ensure_ascii=False)}
    assert "_next" not in data["instructions"]
    entry = log_lines(r)[0]
    assert entry["source"] == "ai_task.a" and entry["facts"] == public_facts(FACTS)
    assert entry["attempts"] == [{"model": "ai_task.a", "output": "A calm Thursday. Enjoy.", "reason": None}]


NN = "\u202f"


@pytest.mark.parametrize("raw, want", [
    ("Rain until 3pm", f"Rain until 3{NN}pm"),
    ("Dinner at 4:30 PM.", f"Dinner at 4:30{NN}pm."),
    ("From 9 a.m. to 5 p.m.", f"From 9{NN}am to 5{NN}pm."),
    ("Rain until 5 p.m. Then clear.", f"Rain until 5{NN}pm. Then clear."),
    ("Rain at 9 a.m. and again", f"Rain at 9{NN}am and again"),
    ("Out at 7\u00a0Pm", f"Out at 7{NN}pm"),
    ("Done at 3 pm", f"Done at 3{NN}pm"),
    ("2 amazing days, 3 pmx", "2 amazing days, 3 pmx"),
    ("noon or 12:05AM", f"noon or 12:05{NN}am"),
])
def test_screen_ampm(raw, want):
    assert screen_ampm(raw) == want


async def test_model_summary_ampm_normalised(tmp_path):
    ha = StubHA(reply("Rain until 3pm; dinner at 4:30 PM."))
    assert await runner(tmp_path, ha).write(FACTS) == (f"Rain until 3{NN}pm; dinner at 4:30{NN}pm.", "ai_task.a")


async def test_falls_through_on_timeout(tmp_path):
    ha = StubHA("hang", reply("Fine."))
    r = runner(tmp_path, ha, timeout_s=0.1)
    assert await r.write(FACTS) == ("Fine.", "ai_task.b")
    assert len(ha.calls) == 2  # no retry after an exception
    assert log_lines(r)[0]["attempts"][0]["model"] == "ai_task.a"
    assert log_lines(r)[0]["attempts"][0]["output"] is None


async def test_retry_with_reason(tmp_path):
    ha = StubHA(reply("x" * 170), reply("Short."))
    r = runner(tmp_path, ha)
    assert await r.write(FACTS) == ("Short.", "ai_task.a")
    assert ha.calls[1][2]["instructions"].endswith(
        "\n\nYour previous answer was rejected: longer than 160 characters. Try again.")
    assert [a["reason"] for a in log_lines(r)[0]["attempts"]] == ["longer than 160 characters", None]


async def test_rejected_twice_moves_on(tmp_path):
    ha = StubHA(reply("x" * 170), reply("y" * 170), reply("Ok."))
    assert await runner(tmp_path, ha).write(FACTS) == ("Ok.", "ai_task.b")


async def test_non_text_is_a_failure(tmp_path):
    ha = StubHA(reply(None), reply("Fine."))
    r = runner(tmp_path, ha)
    assert await r.write(FACTS) == ("Fine.", "ai_task.a")
    assert log_lines(r)[0]["attempts"][0]["reason"] == "not text"


async def test_rules_when_all_fail(tmp_path):
    ha = StubHA(HAError("boom"), "hang")
    r = runner(tmp_path, ha, timeout_s=0.05)
    text, source = await r.write(FACTS)
    assert source == "rules" and text.startswith("Thanksgiving")


async def test_none_fallback_blank(tmp_path):
    ha = StubHA(HAError("boom"), HAError("boom"))
    assert await runner(tmp_path, ha, fallback="none").write(FACTS) == ("", "none")


def at(h, m=0, day=26):
    return datetime(2026, 11, day, h, m, tzinfo=TZ).astimezone(UTC)


async def test_due_schedule(tmp_path):
    now = [at(5, 0)]
    ha = StubHA(*[reply("Fine.")] * 20)
    r = runner(tmp_path, ha, models=("ai_task.a",), clock=lambda: now[0], at=("05:30", "17:00"))
    d0 = digest(FACTS)
    assert not r.due(at(5, 0), d0)
    assert r.due(at(5, 30), d0)
    now[0] = at(5, 30)
    await r.write(FACTS)
    assert not r.due(at(5, 31), d0)
    changed = {**FACTS, "_house_kinds": ["garage"]}
    d1 = digest(changed)
    assert d1 != d0
    assert not r.due(at(5, 59), d1)   # under 30 minutes
    assert r.due(at(6, 0), d1)
    assert r.due(at(17, 0), d0)       # the next scheduled time, digest unchanged
    now[0] = at(17, 0)
    await r.write(FACTS)
    assert not r.due(at(17, 1), d0)
    # the cap: 10 writes today, then even a changed digest is not due
    for i in range(8):
        now[0] = at(18, 0) + timedelta(minutes=30 * i)
        await r.write(FACTS)
    assert not r.due(at(23, 0), d1)
    assert r.due(at(5, 30, day=27), d1)  # a new day starts over


def test_due_straight_away_when_started_late(tmp_path):
    r = runner(tmp_path, StubHA(), at=("05:30",))
    assert r.due(at(14, 0), "d")


async def test_log_pruned_after_30_days(tmp_path):
    now = [at(6)]
    r = runner(tmp_path, StubHA(reply("A."), reply("B.")), models=("ai_task.a",), clock=lambda: now[0])
    await r.write(FACTS)
    now[0] = at(6) + timedelta(days=29)
    await r.write(FACTS)
    assert len(log_lines(r)) == 2
    now[0] = at(6) + timedelta(days=31)
    r._ha.script.append(reply("C."))
    await r.write(FACTS)
    assert [e["text"] for e in log_lines(r)] == ["B.", "C."]


async def test_failing_write_still_advances_state(tmp_path, monkeypatch, caplog):
    import inkdash_bridge.summary as summary
    monkeypatch.setattr(summary, "rules_summary", lambda *a: 1 / 0)
    now = [at(6)]
    r = runner(tmp_path, StubHA(HAError("boom"), HAError("boom")), clock=lambda: now[0])
    d = digest(FACTS)
    assert r.due(at(6), d)
    assert await r.write(FACTS) == ("", "error")
    assert "writing the summary failed" in caplog.text
    assert not r.due(at(6, 1), d)


async def test_write_spanning_midnight_counts_against_start_day(tmp_path):
    now = [at(23, 59)]

    class Slow(StubHA):
        async def call_service(self, *a, **k):
            now[0] = at(0, 1, day=27)  # the write finishes after midnight
            return reply("Fine.")

    r = runner(tmp_path, Slow(), models=("ai_task.a",), clock=lambda: now[0])
    await r.write(FACTS)
    assert r._writes == {at(12).astimezone(TZ).date(): 1}
    assert r.due(at(5, 30, day=27), "d")  # the new day has had no write


async def test_quote_stripping_keeps_apostrophes(tmp_path):
    for given, want in [("Dinner at the Joneses'", "Dinner at the Joneses'"),
                        ("'Tis the season", "'Tis the season"),
                        ("\u201cA quiet day.\u201d", "A quiet day."),
                        ("'A quiet day.'", "A quiet day."),
                        ('"Mismatched\u201d', '"Mismatched\u201d')]:
        r = runner(tmp_path, StubHA(reply(given)), models=("ai_task.a",))
        assert (await r.write(FACTS))[0] == want


async def test_payload_failure_skips_models_and_uses_rules(tmp_path, monkeypatch):
    import inkdash_bridge.summary as summary
    monkeypatch.setattr(summary, "public_facts", lambda f: 1 / 0)
    ha = StubHA()
    text, source = await runner(tmp_path, ha).write(FACTS)
    assert source == "rules" and text.startswith("Thanksgiving") and ha.calls == []


async def test_configured_instructions_replace_the_built_in_prompt(tmp_path):
    ha = StubHA(reply("Fine."))
    r = runner(tmp_path, ha, instructions="Be brief.")
    assert await r.write(FACTS) == ("Fine.", "ai_task.a")
    assert ha.calls[0][2]["instructions"].startswith("Be brief.\n\nFacts:\n")
    assert INSTRUCTIONS not in ha.calls[0][2]["instructions"]

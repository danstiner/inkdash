import json
import os
from datetime import timedelta
from pathlib import Path

from inkdash_bridge.build import Memo, build_contract, load_fixture, visible

TESTS = Path(__file__).parent
FIXTURE = TESTS / "fixtures" / "thanksgiving"
GOLDEN = TESTS / "golden" / "thanksgiving.json"


def test_golden_thanksgiving():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    text = json.dumps(contract, indent=2, ensure_ascii=False) + "\n"
    if os.environ.get("UPDATE_GOLDEN"):
        GOLDEN.write_text(text)
    assert contract == json.loads(GOLDEN.read_text())


def test_visible_drops_snapshot():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    assert "snapshot" not in visible(contract)
    assert contract["snapshot"] == {"date": "2026-11-26", "time": "14:47"}
    assert list(contract) == ["schema", "snapshot", "timeZone", "summary", "weather", "calendar", "tasks", "cards"]
    assert [c["type"] for c in contract["cards"]] == ["climate", "actions", "car", "status"]


def test_climate_humidity_sensor_feeds_the_card():
    from dataclasses import replace
    from inkdash_bridge.model import EntityState

    inputs, opts, now = load_fixture(FIXTURE)
    sensor = EntityState("sensor.nest_humidity", "48.37", {}, now, now)
    inputs.states = {**inputs.states, sensor.entity_id: sensor}
    opts = replace(opts, climate_humidity="sensor.nest_humidity")
    contract = build_contract(inputs, opts, now, Memo())
    assert contract["cards"][0]["humidity"] == 48


def test_contract_carries_home_assistants_time_zone():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    assert contract["timeZone"] == "America/Los_Angeles"


def _timer_lists(now):
    return {"timer_list.k": {"a": {
        "timer_id": "a", "name": "Pasta", "status": "active", "created_duration": 600,
        "total_duration": 600, "created_at": now.isoformat(),
        "finishes_at": (now + timedelta(minutes=12)).isoformat(),
        "paused_remaining": None, "ended_at": None, "remaining": None}}}


def test_activity_in_the_contract_only_when_active():
    inputs, opts, now = load_fixture(FIXTURE)
    assert "activity" not in build_contract(inputs, opts, now, Memo())
    inputs.timer_lists = _timer_lists(now)
    contract = build_contract(inputs, opts, now, Memo())
    assert contract["activity"]["timers"][0]["name"] == "Pasta"
    assert list(contract)[-2:] == ["cards", "activity"]


def test_cooking_in_the_contract_only_when_open():
    inputs, opts, now = load_fixture(FIXTURE)
    assert "cooking" not in build_contract(inputs, opts, now, Memo())
    inputs.cooking = {"view": "picker", "planned": [], "recent": [], "categories": []}
    contract = build_contract(inputs, opts, now, Memo())
    assert contract["cooking"] == inputs.cooking


def test_memo_keeps_the_next_activity_change():
    inputs, opts, now = load_fixture(FIXTURE)
    memo = Memo()
    assert memo.activity_next is None
    lists = _timer_lists(now)
    lists["timer_list.k"]["a"].update(status="finished", ended_at=now.isoformat())
    inputs.timer_lists = lists
    build_contract(inputs, opts, now, memo)
    assert memo.activity_next == now + timedelta(hours=12)


def test_a_failing_activity_piece_leaves_the_dashboard_alone(monkeypatch, caplog):
    from inkdash_bridge import build

    def boom(*a, **k):
        raise RuntimeError("bad timer")

    monkeypatch.setattr(build, "activity_piece", boom)
    inputs, opts, now = load_fixture(FIXTURE)
    inputs.timer_lists = _timer_lists(now)
    memo = Memo()
    with caplog.at_level("ERROR"):
        contract = build_contract(inputs, opts, now, memo)
        build_contract(inputs, opts, now, memo)
    assert "activity" not in contract and "cards" in contract
    assert memo.activity_next is None
    assert len([r for r in caplog.records if r.levelno >= 40]) == 1


def test_contract_days_three_entries_today_first():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    days = contract["calendar"]["days"]
    assert [d["date"] for d in days] == ["2026-11-26", "2026-11-27", "2026-11-28"]
    strip = lambda events: [{k: v for k, v in e.items() if k not in ("from", "until")} for e in events]
    assert strip(days[0]["events"]) == contract["calendar"]["today"]


def test_today_unchanged_by_wider_window():
    inputs, opts, now = load_fixture(FIXTURE)
    before = build_contract(inputs, opts, now, Memo())["calendar"]["today"]
    inputs.calendar["calendar.family"]["events"].append(
        {"start": "2026-11-27T09:00:00-08:00", "end": "2026-11-27T10:00:00-08:00", "summary": "Tomorrow"})
    contract = build_contract(inputs, opts, now, Memo())
    assert contract["calendar"]["today"] == before
    assert contract["calendar"]["days"][1]["events"] == [
        {"start": "09:00", "end": "10:00", "title": "Tomorrow"}]

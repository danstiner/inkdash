import json
import os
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
    assert [c["type"] for c in contract["cards"]] == ["climate", "lights", "car", "status"]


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

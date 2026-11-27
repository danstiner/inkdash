import copy
from datetime import timedelta

from inkdash_bridge.build import Memo, build_contract, load_fixture
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.summary import INSTRUCTIONS, digest, facts, public_facts, rules_summary
from inkdash_bridge.textfit import TextFit
from pathlib import Path

FIXTURE = Path(__file__).parent / "fixtures" / "thanksgiving"


def _facts():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    return facts(contract, inputs.hourly, inputs.tz, now), (inputs, now)


def test_facts_shape():
    f, (inputs, now) = _facts()
    assert public_facts(f) == {
        "date": "Thursday 26 November",
        "allDay": ["Thanksgiving"],
        "events": [{"time": "4:00 pm", "title": "Thanksgiving dinner"}],
        "forecast": rest_of_day(inputs.hourly, inputs.tz, now),
        "openTodos": 2,
        "house": ["Print done 3:50", "Using 1.8 kW"],
    }
    assert f["_next"] == {"hour": "4", "title": "Thanksgiving dinner"}


def test_digest_ignores_temperature_and_todo_count():
    f, _ = _facts()
    g = copy.deepcopy(f)
    g["openTodos"] = 9
    for h in g["forecast"]:
        h["temperature"] += 7
        h["precip"] = 1
    g["_next"] = None
    assert digest(g) == digest(f)


def test_digest_changes_with_event():
    f, _ = _facts()
    for mutate in (
        lambda g: g["events"].append({"time": "6:00 pm", "title": "Pie"}),
        lambda g: g["allDay"].append("Parade"),
        lambda g: g["house"].append("Door open"),
        lambda g: g["forecast"][-1].update(condition="sunny"),
    ):
        g = copy.deepcopy(f)
        mutate(g)
        assert digest(g) != digest(f)


def test_rules_thanksgiving():
    f, _ = _facts()
    assert rules_summary(f, TextFit()) == "Thanksgiving. Rain until 3; Thanksgiving dinner at 4."


def test_rules_drops_parts_to_fit():
    f, _ = _facts()
    f["allDay"] = ["An extraordinarily long all-day title that fills"]
    f["_next"] = {"hour": "4", "title": "Thanksgiving dinner with everybody"}
    out = rules_summary(f, TextFit())
    assert out == "An extraordinarily long all-day title that fills. Rain until 3."
    f["allDay"] = ["An extraordinarily long all-day title that fills the whole line and then some more and more and more"[:92]]
    assert rules_summary(f, TextFit()) == f["allDay"][0] + "."


def test_rules_quiet_day():
    f, _ = _facts()
    f.update(allDay=[], events=[], _next=None,
             forecast=[{"hour": "15:00", "condition": "cloudy", "temperature": 50, "precip": 0}])
    assert rules_summary(f, TextFit()) == "A quiet Thursday."


def test_instructions_one_line():
    assert "\n" not in INSTRUCTIONS and INSTRUCTIONS.endswith("Reply with the summary only.")

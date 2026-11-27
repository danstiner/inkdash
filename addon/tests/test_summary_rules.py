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
        "house": {"warnings": [], "inProgress": ["Using 1.8 kW", "Printing until 3:50"]},
    }
    assert f["_next"] == {"hour": "4pm", "title": "Thanksgiving dinner"}


def test_digest_ignores_temperature_and_todo_count():
    f, _ = _facts()
    g = copy.deepcopy(f)
    g["openTodos"] = 9
    for h in g["forecast"]:
        h["temperature"] += 7
        h["precip"] = 1
    g["_next"] = None
    assert digest(g) == digest(f)


def test_digest_changes_with_material_facts():
    f, _ = _facts()
    for mutate in (
        lambda g: g["_timed"].append(["Pie", "18:00"]),
        lambda g: g["allDay"].append("Parade"),
        lambda g: g["_house_kinds"].append("garage"),
        lambda g: g["forecast"][-1].update(condition="sunny"),
    ):
        g = copy.deepcopy(f)
        mutate(g)
        assert digest(g) != digest(f)


def _digest_at(delta=timedelta(), mutate_contract=None):
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    if mutate_contract:
        mutate_contract(contract)
    return digest(facts(contract, inputs.hourly, inputs.tz, now + delta)), contract


def test_digest_unchanged_across_hour_boundary_and_event_end():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    early = facts(contract, inputs.hourly, inputs.tz, now + timedelta(hours=2))
    late = facts(contract, inputs.hourly, inputs.tz, now + timedelta(hours=7))
    assert early["forecast"][0]["hour"] != late["forecast"][0]["hour"]   # the window moved
    assert early["events"] != late["events"]                              # an event ended
    assert digest(early) == digest(late)


def test_digest_unchanged_by_power_and_print_text():
    def tweak(contract):
        status = next(c for c in contract["cards"] if c["type"] == "status")
        for r in status["rows"]:
            if r["text"].startswith("Using"):
                r["text"] = "Using 1.9 kW"
            if r["text"].startswith("Printing"):
                r["detail"] = "3:55"
    base, _ = _digest_at()
    changed, _ = _digest_at(mutate_contract=tweak)
    assert changed == base


def test_digest_changes_when_event_added():
    base, _ = _digest_at()

    def add(contract):
        contract["calendar"]["today"].append({"start": "18:00", "end": "19:00", "title": "Pie"})
    changed, _ = _digest_at(mutate_contract=add)
    assert changed != base


def test_digest_unchanged_when_a_condition_run_continues():
    f, _ = _facts()
    g = copy.deepcopy(f)
    g["forecast"] = [{**h, "hour": f"{(i + 1) % 24:02d}:00"} for i, h in enumerate(g["forecast"])]
    assert digest(g) == digest(f)


def test_rules_thanksgiving():
    f, _ = _facts()
    assert rules_summary(f, TextFit()) == "Thanksgiving. Rain until 3pm; Thanksgiving dinner at 4pm."


def test_rules_drops_parts_to_fit():
    f, _ = _facts()
    title = "An extraordinarily long all-day title that runs across the first line and most of the way along the second"
    f["allDay"] = [title]
    f["_next"] = {"hour": "4pm", "title": "Thanksgiving dinner with everybody"}
    assert rules_summary(f, TextFit()) == f"{title}. Rain until 3pm."
    f["allDay"] = [(title + " and then on and on into the third line of the summary")[:142]]
    assert rules_summary(f, TextFit()) == f["allDay"][0] + "."


def test_rules_quiet_day():
    f, _ = _facts()
    f.update(allDay=[], events=[], _next=None,
             forecast=[{"hour": "15:00", "condition": "cloudy", "temperature": 50, "precip": 0}])
    assert rules_summary(f, TextFit()) == "A quiet Thursday."


def test_instructions_one_line():
    assert "\n" not in INSTRUCTIONS and INSTRUCTIONS.endswith("Reply with the summary only: no notes, no counting, no drafts.")


def test_instructions_explain_house_priorities():
    assert "warnings" in INSTRUCTIONS and "inProgress" in INSTRUCTIONS


def test_house_facts_by_priority():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    status = next(c for c in contract["cards"] if c["type"] == "status")
    status["rows"] = [{"icon": "alert", "text": "Lock battery low", "strong": True},
                      {"icon": "printer", "text": "Printing", "detail": "3:50", "strong": False}]
    f = facts(contract, inputs.hourly, inputs.tz, now)
    assert f["house"] == {"warnings": ["Lock battery low"], "inProgress": ["Printing until 3:50"]}
    assert f["_house_kinds"] == ["alert", "printer"]


def _house_digest(*rows):
    def put(contract):
        status = next(c for c in contract["cards"] if c["type"] == "status")
        status["rows"] = list(rows)
    return _digest_at(mutate_contract=put)[0]


def _row(icon, text, strong=False):
    return {"icon": icon, "text": text, "strong": strong}


def test_digest_ignores_grey_order_and_litter_cycles():
    a, b = _row("printer", "Printing"), _row("bolt", "Using 2.0 kW")
    assert _house_digest(a, b) == _house_digest(b, a)
    assert _house_digest(a) == _house_digest(a, _row("litter", "Litter box busy"))


def test_digest_changes_for_a_bold_litter_row():
    a = _row("printer", "Printing")
    assert _house_digest(a) != _house_digest(a, _row("litter", "Empty litter box", True))


def test_digest_survives_a_row_without_an_icon():
    def add_bare_row(contract):
        status = next(c for c in contract["cards"] if c["type"] == "status")
        status["rows"].append({"text": "Something new", "strong": True})
    base, _ = _digest_at()
    changed, _ = _digest_at(mutate_contract=add_bare_row)
    assert changed != base


def test_rules_times_say_am_or_pm():
    f, _ = _facts()
    f["allDay"] = []
    f["forecast"] = [{**h, "condition": "rainy" if h["hour"] < "19:00" else "cloudy"} for h in f["forecast"]]
    f["_next"] = None
    assert rules_summary(f, TextFit()).startswith("Rain until 7pm")


def test_rules_title_ending_in_punctuation_gets_no_extra_period():
    f, _ = _facts()
    f["allDay"] = ["Binksy!"]
    f["_next"] = None
    assert rules_summary(f, TextFit()).startswith("Binksy! Rain")

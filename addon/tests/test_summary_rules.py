import copy
from datetime import date, datetime, timedelta

from inkdash_bridge.build import Memo, build_contract, load_fixture
from inkdash_bridge.sources.weather import rest_of_day
from inkdash_bridge.summary import INSTRUCTIONS, digest, facts, public_facts, rules_summary
from inkdash_bridge.textfit import TextFit
from pathlib import Path

FIXTURE = Path(__file__).parent / "fixtures" / "thanksgiving"


DEVICES = {"sensor.emporia_vue_power_minute_average": "Emporia Vue",
           "sensor.printer_print_status": "Bambu Lab P1S"}


def _facts():
    inputs, opts, now = load_fixture(FIXTURE)
    inputs.device_names = dict(DEVICES)
    contract = build_contract(inputs, opts, now, Memo())
    return facts(contract, inputs, opts, now), (inputs, now)


def test_facts_shape():
    """Data, not a digest of it: every time in one format ("2:47\u202fpm" today, dated on
    other days), so the model can compare anything with "now"."""
    f, (inputs, now) = _facts()
    pub = public_facts(f)
    assert list(pub) == ["now", "sun", "allDayEvents", "events", "todos", "forecast", "house"]
    assert pub["now"] == {"date": "Thursday 26 November", "time": "2:47\u202fpm"}
    assert pub["sun"] == {"sunset": "4:42\u202fpm", "sunrise": "Friday 27 November, 7:24\u202fam"}
    assert pub["allDayEvents"] == [{"title": "Thanksgiving", "calendar": "Family"}]
    assert pub["events"] == [
        {"start": "10\u202fam", "end": "2\u202fpm", "title": "Turkey in the oven", "calendar": "Family", "location": "Kitchen"},
        {"start": "1:30\u202fpm", "end": "2:30\u202fpm", "title": "Pick up Grandma", "calendar": "Personal"},
        {"start": "4\u202fpm", "end": "7\u202fpm", "title": "Thanksgiving dinner", "calendar": "Family, Personal",
         "description": "Bring the pie. Grandma's recipe, the one in the blue folder."},
    ]
    assert pub["todos"] == [{"title": "Chill the cider", "due": "Thursday 26 November"},
                            {"title": "Set the table for eight", "due": "Thursday 26 November"}]
    raw = rest_of_day(inputs.hourly, inputs.tz, now)
    assert len(pub["forecast"]) == len(raw)
    assert pub["forecast"][0] == {"time": "2\u202fpm", "condition": raw[0]["condition"],
                                  "temperature": raw[0]["temperature"], "precipitationChance": raw[0]["precip"]}
    assert [h["time"] for h in pub["forecast"]][-1] == "11\u202fpm"
    assert pub["house"] == {"warnings": [], "active": [{"device": "Emporia Vue", "status": "Last hour 1.8 kW"},
                                                       {"device": "Bambu Lab P1S", "status": "Printing until 3:50\u202fpm"}]}
    assert f["_next"] == {"hour": "4\u202fpm", "title": "Thanksgiving dinner"}


def test_a_time_on_another_day_carries_its_date():
    inputs, opts, now = load_fixture(FIXTURE)
    end = inputs.states["sensor.printer_end_time"]
    inputs.states["sensor.printer_end_time"] = end.__class__(**{**end.__dict__, "state": "2026-11-27T22:25:00+00:00"})
    contract = build_contract(inputs, opts, now, Memo())
    f = facts(contract, inputs, opts, now)
    assert {"status": "Printing until Friday 27 November, 2:25\u202fpm"} in f["house"]["active"]


def test_a_device_falls_back_to_the_entity_name_then_to_none():
    inputs, opts, now = load_fixture(FIXTURE)
    inputs.states["sensor.printer_print_status"].attributes["friendly_name"] = "Printer status"
    contract = build_contract(inputs, opts, now, Memo())
    active = facts(contract, inputs, opts, now)["house"]["active"]
    assert active == [{"status": "Last hour 1.8 kW"}, {"device": "Printer status", "status": "Printing until 3:50\u202fpm"}]


def test_pets_weight_and_visits_today():
    from dataclasses import replace
    from inkdash_bridge.model import EntityState
    from inkdash_bridge.options import LitterBoxOpt
    inputs, opts, now = load_fixture(FIXTURE)
    opts = replace(opts, litter_box=LitterBoxOpt("sensor.lr_status", pet_weight="sensor.barry_weight",
                                                 pet_visits="sensor.barry_visits_today"))
    for eid, value, attrs in (("sensor.lr_status", "rdy", {}), ("sensor.barry_weight", "10.46", {"unit_of_measurement": "lb"}),
                              ("sensor.barry_visits_today", "4", {})):
        inputs.states[eid] = EntityState(eid, value, attrs, now, now)
    inputs.device_names = {"sensor.barry_weight": "Barry"}
    f = facts(build_contract(inputs, opts, now, Memo()), inputs, opts, now)
    assert f["pets"] == [{"name": "Barry", "weight": "10.5 lb", "visitsToday": 4}]
    inputs.states["sensor.barry_visits_today"] = EntityState("sensor.barry_visits_today", "unavailable", {}, now, now)
    f = facts(build_contract(inputs, opts, now, Memo()), inputs, opts, now)
    assert f["pets"] == [{"name": "Barry", "weight": "10.5 lb"}]


def test_todos_carry_their_context():
    from dataclasses import replace
    inputs, opts, now = load_fixture(FIXTURE)
    cider, table = inputs.tasks
    inputs.tasks = [replace(cider, project="Home", labels=("party",), priority=4, description="The cold one",
                            due_at=datetime(2026, 11, 26, 15, 30), deadline=date(2026, 11, 27)),
                    replace(table, project="Home", repeats="every Thursday")]
    f = facts(build_contract(inputs, opts, now, Memo()), inputs, opts, now)
    assert f["todos"] == [
        {"title": "Chill the cider", "project": "Home", "due": "3:30\u202fpm", "deadline": "Friday 27 November",
         "priority": "p1", "labels": ["party"], "description": "The cold one"},
        {"title": "Set the table for eight", "project": "Home", "due": "Thursday 26 November",
         "repeats": "every Thursday"},
    ]


def test_no_sun_entity_no_sun_fact():
    inputs, opts, now = load_fixture(FIXTURE)
    del inputs.states["sun.sun"]
    contract = build_contract(inputs, opts, now, Memo())
    assert "sun" not in facts(contract, inputs, opts, now)

def test_digest_ignores_temperature_and_todo_count():
    f, _ = _facts()
    g = copy.deepcopy(f)
    g["todos"] = g["todos"] + [{"title": "One more"}]
    for h in g["_forecast"]:
        h["temperature"] += 7
        h["precip"] = 1
    g["_next"] = None
    assert digest(g) == digest(f)


def test_digest_changes_with_material_facts():
    f, _ = _facts()
    for mutate in (
        lambda g: g["_timed"].append(["Pie", "18:00"]),
        lambda g: g["_allDay"].append("Parade"),
        lambda g: g["_house_kinds"].append("garage"),
        lambda g: g["_forecast"][-1].update(condition="sunny"),
    ):
        g = copy.deepcopy(f)
        mutate(g)
        assert digest(g) != digest(f)


def _digest_at(delta=timedelta(), mutate_contract=None):
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    if mutate_contract:
        mutate_contract(contract)
    return digest(facts(contract, inputs, opts, now + delta)), contract


def test_digest_unchanged_across_hour_boundary_and_event_end():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    early = facts(contract, inputs, opts, now + timedelta(hours=2))
    late = facts(contract, inputs, opts, now + timedelta(hours=7))
    assert early["forecast"][0]["time"] != late["forecast"][0]["time"]   # the window moved
    assert early["now"] != late["now"]                                    # and an event ended by "now"
    assert digest(early) == digest(late)


def test_digest_unchanged_by_power_and_print_text():
    def tweak(contract):
        status = next(c for c in contract["cards"] if c["type"] == "status")
        for r in status["rows"]:
            if r["text"].startswith("Using"):
                r["text"] = "Last hour 1.9 kW"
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
    g["_forecast"] = [{**h, "hour": f"{(i + 1) % 24:02d}:00"} for i, h in enumerate(g["_forecast"])]
    assert digest(g) == digest(f)


def test_rules_thanksgiving():
    f, _ = _facts()
    assert rules_summary(f, TextFit()) == "Thanksgiving. Rain until 3\u202fpm; Thanksgiving dinner at 4\u202fpm."


def test_rules_drops_parts_to_fit():
    f, _ = _facts()
    title = "An extraordinarily long all-day title that runs across the first line and most of the way along the second"
    f["_allDay"] = [title]
    f["_next"] = {"hour": "4pm", "title": "Thanksgiving dinner with everybody"}
    assert rules_summary(f, TextFit()) == f"{title}. Rain until 3\u202fpm."
    f["_allDay"] = [(title + " and then on and on into the third line of the summary")[:150]]
    assert rules_summary(f, TextFit()) == f["_allDay"][0] + "."


def test_rules_quiet_day():
    f, _ = _facts()
    f.update(_allDay=[], events=[], _next=None,
             _forecast=[{"hour": "15:00", "condition": "cloudy", "temperature": 50, "precip": 0}])
    assert rules_summary(f, TextFit()) == "A quiet Thursday."


def test_instructions_one_line():
    assert "\n" not in INSTRUCTIONS and INSTRUCTIONS.endswith("Reply with the summary only: no notes, no counting, no drafts.")


def test_instructions_explain_house_priorities():
    assert "warnings" in INSTRUCTIONS and "active" in INSTRUCTIONS and "inProgress" not in INSTRUCTIONS


def test_house_facts_by_priority():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    status = next(c for c in contract["cards"] if c["type"] == "status")
    status["rows"] = [{"icon": "alert", "text": "Lock battery low", "strong": True},
                      {"icon": "printer", "text": "Printing", "detail": "3:50", "strong": False}]
    f = facts(contract, inputs, opts, now)
    assert f["house"] == {"warnings": [{"status": "Lock battery low"}],
                          "active": [{"status": "Printing until 3:50\u202fpm"}]}
    assert f["_house_kinds"] == ["alert", "printer"]


def test_hidewith_rows_not_in_house_facts():
    inputs, opts, now = load_fixture(FIXTURE)
    contract = build_contract(inputs, opts, now, Memo())
    status = next(c for c in contract["cards"] if c["type"] == "status")
    status["rows"] = [{"icon": "car", "text": "EV 72%", "strong": False, "hideWith": "car"},
                      {"icon": "printer", "text": "Printing", "strong": False}]
    f = facts(contract, inputs, opts, now)
    assert f["house"] == {"warnings": [], "active": [{"status": "Printing until 3:50\u202fpm"}]}
    assert f["_house_kinds"] == ["printer"]


def _house_digest(*rows):
    def put(contract):
        status = next(c for c in contract["cards"] if c["type"] == "status")
        status["rows"] = list(rows)
    return _digest_at(mutate_contract=put)[0]


def _row(icon, text, strong=False):
    return {"icon": icon, "text": text, "strong": strong}


def test_digest_ignores_grey_order_and_litter_cycles():
    a, b = _row("printer", "Printing"), _row("bolt", "Last hour 2.0 kW")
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
    f["_allDay"] = []
    f["_forecast"] = [{**h, "condition": "rainy" if h["hour"] < "19:00" else "cloudy"} for h in f["_forecast"]]
    f["_next"] = None
    assert rules_summary(f, TextFit()).startswith("Rain until 7\u202fpm")


def test_rules_title_ending_in_punctuation_gets_no_extra_period():
    f, _ = _facts()
    f["_allDay"] = ["Binksy!"]
    f["_next"] = None
    assert rules_summary(f, TextFit()).startswith("Binksy! Rain")


def test_summary_details_ignore_other_days():
    inputs, opts, now = load_fixture(FIXTURE)
    inputs.calendar["calendar.family"]["events"].append(
        {"start": "2026-11-27T10:00:00-08:00", "end": "2026-11-27T11:00:00-08:00",
         "summary": "Turkey in the oven", "description": "Tomorrow's leftovers", "location": "Elsewhere"})
    contract = build_contract(inputs, opts, now, Memo())
    f = facts(contract, inputs, opts, now)
    turkey = next(e for e in f["events"] if e["title"] == "Turkey in the oven")
    assert turkey["location"] == "Kitchen"
    assert "Tomorrow" not in str(turkey)

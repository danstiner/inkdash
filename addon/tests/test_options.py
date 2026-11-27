import json

import pytest

from inkdash_bridge.options import (
    CarOpt, Options, OptionsError, PlantOpt, SummaryOpt, configured_entities, load_options,
    parse_options,
)


def base():
    return {"dashboard_token": "t", "weather": "weather.x"}


def test_example_options_load(example_options_path):
    opts = load_options(example_options_path)
    assert isinstance(opts, Options)
    assert opts.port == 8765
    assert opts.lights[0].name == "Living"
    assert isinstance(opts.car, CarOpt)
    assert opts.power.exclude == ("sensor.emporia_charger_power_minute_average",)
    assert opts.summary.models == ("ai_task.ollama_desktop", "ai_task.claude")


def test_all_problems_reported():
    raw = {"weather": "weather.x", "lights": [{"entity": "light.a"}],
           "power": {"entity": "sensor.p", "notify_above_kw": "lots"}}
    with pytest.raises(OptionsError) as e:
        parse_options(raw)
    p = e.value.problems
    assert len(p) == 3
    assert any(x.startswith("dashboard_token") for x in p)
    assert any(x.startswith("lights[0].name") for x in p)
    assert any(x.startswith("power.notify_above_kw") for x in p)
    assert str(e.value) == "\n".join(p)


def test_load_bad_file(tmp_path):
    f = tmp_path / "o.json"
    f.write_text(json.dumps({}))
    with pytest.raises(OptionsError):
        load_options(f)


def test_empty_section_is_none():
    for v in ({}, None):
        opts = parse_options({**base(), "car": v, "garage": v})
        assert opts.car is None and opts.garage is None
    opts = parse_options(base())
    assert opts.car is opts.power is opts.garage is opts.printer is None
    assert opts.summary == SummaryOpt()


def test_nonempty_section_needs_key():
    with pytest.raises(OptionsError) as e:
        parse_options({**base(), "car": {"limit": "number.x"}})
    assert e.value.problems == ["car.battery: required"]


def test_configured_entities(example_options_path):
    ents = configured_entities(load_options(example_options_path))
    assert "sensor.emporia_charger_power_minute_average" in ents
    assert ents.count("sensor.emporia_charger_power_minute_average") == 1
    assert "weather.nws_home" in ents and "light.porch" in ents
    assert ents == sorted(ents)
    assert "ai_task.claude" not in ents


def problems_of(raw):
    with pytest.raises(OptionsError) as e:
        parse_options({**base(), **raw})
    return e.value.problems


def test_plants_parse_with_default_below():
    opts = parse_options({**base(), "plants": [{"name": "Fern", "moisture": "sensor.fern"}]})
    assert opts.plants == (PlantOpt("Fern", "sensor.fern", 20),)


def test_plants_parse_explicit_below():
    opts = parse_options({**base(), "plants": [{"name": "Fern", "moisture": "sensor.f", "below": 12.5}]})
    assert opts.plants == (PlantOpt("Fern", "sensor.f", 12.5),)


def test_plants_absent_or_null_is_empty():
    assert parse_options(base()).plants == ()
    assert parse_options({**base(), "plants": None}).plants == ()


def test_plant_missing_name_and_moisture():
    assert problems_of({"plants": [{"moisture": "sensor.f"}]}) == ["plants[0].name: required"]
    assert problems_of({"plants": [{"name": "Fern"}]}) == ["plants[0].moisture: required"]


def test_plant_bad_below():
    assert problems_of({"plants": [{"name": "F", "moisture": "s.f", "below": "low"}]}) == [
        "plants[0].below: must be a number",
    ]
    assert problems_of({"plants": [{"name": "F", "moisture": "s.f", "below": True}]}) == [
        "plants[0].below: must be a number",
    ]


def test_plants_not_a_list():
    assert problems_of({"plants": {"name": "F"}}) == ["plants: must be a list"]
    assert problems_of({"plants": "Fern"}) == ["plants: must be a list"]


@pytest.mark.parametrize("value", [False, 0, ""])
def test_plants_falsy_non_list_is_a_problem(value):
    assert problems_of({"plants": value}) == ["plants: must be a list"]


def test_plant_item_not_an_object():
    assert problems_of({"plants": ["Fern"]}) == ["plants[0]: must be an object"]


def test_configured_entities_includes_plant_moisture():
    opts = parse_options({**base(), "plants": [{"name": "Fern", "moisture": "sensor.fern"},
                                               {"name": "Basil", "moisture": "sensor.basil"}]})
    ents = configured_entities(opts)
    assert "sensor.fern" in ents and "sensor.basil" in ents


def test_climate_humidity_option():
    opts = parse_options({**base(), "climate": "climate.nest",
                          "climate_humidity": "sensor.nest_humidity"})
    assert opts.climate_humidity == "sensor.nest_humidity"
    assert "sensor.nest_humidity" in configured_entities(opts)
    assert parse_options(base()).climate_humidity is None

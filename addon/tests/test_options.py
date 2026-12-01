import json

import pytest

from inkdash_bridge.options import (
    ActionOpt, CarOpt, LitterBoxOpt, Options, OptionsError, PlantOpt, SummaryOpt, VacuumOpt, configured_entities,
    load_options, parse_options,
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


def test_vacuum_and_litter_box_parse():
    o = parse_options({**base(), "vacuum": {"entity": "vacuum.ron"},
                       "litter_box": {"status": "sensor.lr_status", "waste_drawer": "sensor.lr_drawer"}})
    assert o.vacuum == VacuumOpt("vacuum.ron")
    assert o.litter_box == LitterBoxOpt("sensor.lr_status", waste_drawer="sensor.lr_drawer")
    assert (o.litter_box.full_above, o.litter_box.litter_below, o.litter_box.pet_name) == (90, 70, None)


def test_litter_box_pet_sensors():
    o = parse_options({**base(), "litter_box": {"status": "sensor.lr_status", "pet_weight": "sensor.barry_weight",
                                                "pet_visits": "sensor.barry_visits_today"}})
    assert o.litter_box.pet_visits == "sensor.barry_visits_today"
    assert "sensor.barry_visits_today" in configured_entities(o)


def test_vacuum_battery_option():
    o = parse_options({**base(), "vacuum": {"entity": "vacuum.ron", "battery": "sensor.ron_battery"}})
    assert o.vacuum == VacuumOpt("vacuum.ron", "sensor.ron_battery")
    assert "sensor.ron_battery" in configured_entities(o)


def test_vacuum_and_litter_box_empty_are_none():
    o = parse_options({**base(), "vacuum": {}, "litter_box": {}})
    assert o.vacuum is None and o.litter_box is None


def test_litter_box_needs_status():
    with pytest.raises(OptionsError, match="litter_box"):
        parse_options({**base(), "litter_box": {"waste_drawer": "sensor.x"}})


def test_configured_entities_include_vacuum_and_litter_box():
    o = parse_options({**base(), "vacuum": {"entity": "vacuum.ron"},
                       "litter_box": {"status": "sensor.lr_status", "pet_weight": "sensor.lr_weight"}})
    assert {"vacuum.ron", "sensor.lr_status", "sensor.lr_weight"} <= set(configured_entities(o))


def test_summary_instructions_override_the_built_in_prompt():
    o = parse_options({**base(), "summary": {"models": ["ai_task.a"], "instructions": "Be brief."}})
    assert o.summary.instructions == "Be brief."
    assert parse_options({**base(), "summary": {"models": ["ai_task.a"], "instructions": ""}}).summary.instructions is None
    assert parse_options({**base(), "summary": {"models": ["ai_task.a"]}}).summary.instructions is None


def test_media_exclude_parses():
    assert parse_options({**base(), "media_exclude": ["media_player.tv"]}).media_exclude == ("media_player.tv",)
    assert parse_options(base()).media_exclude == ()


def test_cooking_options_parse():
    opts = parse_options({**base(), "mealie_url": "http://m:9001", "timer_speaker": "media_player.kitchen",
                          "shopping_list": "todo.shopping",
                          "actions": [{"button": "switch.eve_plug_1", "name": "Backyard"}, {"button": "cook"},
                                      {"button": "light.den"}]})
    assert opts.actions == (ActionOpt("switch.eve_plug_1", "Backyard"), ActionOpt("cook", None),
                            ActionOpt("light.den", None))
    assert (opts.mealie_url, opts.timer_speaker, opts.shopping_list) == (
        "http://m:9001", "media_player.kitchen", "todo.shopping")


def test_cooking_options_default_empty():
    opts = parse_options(base())
    assert opts.actions == ()
    assert (opts.mealie_url, opts.timer_speaker, opts.shopping_list) == (None, None, None)


def test_action_button_must_be_cook_light_or_switch():
    with pytest.raises(OptionsError) as e:
        parse_options({**base(), "actions": [{"button": "cook"}, {"button": "sensor.x"}, {"name": "n"}]})
    assert len(e.value.problems) == 2
    assert e.value.problems[0].startswith("actions[1].button:")
    assert e.value.problems[1].startswith("actions[2].button:")


def test_configured_entities_include_cooking_entities():
    ents = configured_entities(parse_options({
        **base(), "timer_speaker": "media_player.kitchen", "shopping_list": "todo.shopping",
        "actions": [{"button": "cook"}, {"button": "switch.eve_plug_1"}]}))
    assert {"media_player.kitchen", "todo.shopping", "switch.eve_plug_1"} <= set(ents)
    assert "cook" not in ents


def test_car_lock_is_optional_and_parsed():
    car = {"battery": "sensor.b"}
    assert parse_options({**base(), "car": car}).car.lock is None
    opts = parse_options({**base(), "car": {**car, "lock": "lock.ioniq_5_door_lock"}})
    assert opts.car.lock == "lock.ioniq_5_door_lock"

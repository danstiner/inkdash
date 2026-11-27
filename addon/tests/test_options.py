import json

import pytest

from inkdash_bridge.options import (
    CarOpt, Options, OptionsError, SummaryOpt, configured_entities, load_options, parse_options,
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

from inkdash_bridge.hints import entity_hints
from inkdash_bridge.options import parse_options


def _opts(**extra):
    return parse_options({"dashboard_token": "x", "weather": "weather.home", **extra})


def _states(*ids):
    return [{"entity_id": i, "state": "on", "attributes": {}} for i in ids]


def test_hint_for_missing_entity():
    opts = _opts(car={"battery": "sensor.x"})
    states = _states("weather.home", "sensor.b", "sensor.a", "light.l")
    assert entity_hints(opts, states) == [
        "car.battery: sensor.x not found. sensor entities: sensor.a, sensor.b"]


def test_hint_truncates_candidates():
    opts = _opts(car={"battery": "sensor.x"})
    states = _states("weather.home", *[f"sensor.s{i:02d}" for i in range(27)])
    [line] = entity_hints(opts, states)
    assert line.endswith("sensor.s14, … (12 more)")
    assert "sensor.s15" not in line


def test_no_hint_when_present():
    opts = _opts(car={"battery": "sensor.x"}, lights=[{"entity": "light.l", "name": "L"}])
    assert entity_hints(opts, _states("weather.home", "sensor.x", "light.l")) == []


def test_hint_labels_weather_and_lights():
    opts = _opts(lights=[{"entity": "light.l", "name": "L"}])
    lines = entity_hints(opts, _states("weather.other"))
    assert lines[0].startswith("weather: weather.home not found. weather entities: weather.other")
    assert lines[1].startswith("lights[0]: light.l not found. light entities: none")


def test_hints_cover_actions_timer_speaker_and_shopping_list():
    opts = _opts(actions=[{"button": "cook"}, {"button": "switch.typo"}],
                 timer_speaker="media_player.kitchen", shopping_list="todo.shop")
    lines = entity_hints(opts, _states("weather.home", "switch.plug"))
    assert [l.split(":")[0] for l in lines] == ["actions[1]", "timer_speaker", "shopping_list"]
    assert "switch entities: switch.plug" in lines[0]


def test_hints_cover_vacuum_and_litter_box():
    opts = _opts(vacuum={"entity": "vacuum.rno", "battery": "sensor.rb"},
                 litter_box={"status": "sensor.lr_stat", "pet_name": "Mr. Whiskers", "litter_below": 70})
    lines = entity_hints(opts, _states("weather.home", "vacuum.ron", "sensor.rb"))
    assert [l.split(":")[0] for l in lines] == ["vacuum.entity", "litter_box.status"]


def test_hints_ignore_non_entity_values():
    opts = _opts(litter_box={"status": "sensor.s", "pet_name": "Mr. Whiskers"})
    assert entity_hints(opts, _states("weather.home", "sensor.s")) == []

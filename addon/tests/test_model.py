from inkdash_bridge.model import EntityState, is_on, num, power_kw


def st(eid, state, **attrs):
    return EntityState.from_ha({
        "entity_id": eid, "state": state, "attributes": attrs,
        "last_changed": "2026-11-26T10:00:00.123456+00:00",
        "last_updated": "2026-11-26T10:01:00-08:00",
    })


def test_from_ha():
    s = st("sensor.a", "5", unit_of_measurement="W")
    assert s.entity_id == "sensor.a" and s.attributes["unit_of_measurement"] == "W"
    assert s.last_changed.utcoffset().total_seconds() == 0
    assert s.last_updated.utcoffset().total_seconds() == -8 * 3600


def test_num_unavailable():
    states = {e: st(e, v) for e, v in [
        ("a", "unavailable"), ("b", "unknown"), ("c", "abc"), ("d", ""), ("e", "42.5")]}
    assert [num(states, k) for k in "abcd"] == [None] * 4
    assert num(states, "e") == 42.5
    assert num(states, "missing") is None
    assert num(states, None) is None


def test_is_on():
    states = {"a": st("a", "on"), "b": st("b", "off"), "c": st("c", "unavailable")}
    assert is_on(states, "a") is True
    assert is_on(states, "b") is False
    assert is_on(states, "c") is None
    assert is_on(states, None) is None
    assert is_on(states, "zz") is None


def test_power_kw_units():
    states = {
        "w": st("w", "1800", unit_of_measurement="W"),
        "kw": st("kw", "1.8", unit_of_measurement="kW"),
        "u": st("u", "unknown", unit_of_measurement="W"),
        "x": st("x", "3", unit_of_measurement="V"),
        "n": st("n", "3"),
    }
    assert power_kw(states, "w") == 1.8
    assert power_kw(states, "kw") == 1.8
    assert power_kw(states, "u") is None
    assert power_kw(states, "x") is None
    assert power_kw(states, "n") is None
    assert power_kw(states, None) is None


def test_num_non_finite_is_none():
    states = {e: st(e, v) for e, v in [("a", "nan"), ("b", "inf"), ("c", "-inf"), ("d", "NaN")]}
    assert [num(states, e) for e in "abcd"] == [None, None, None, None]


def test_power_kw_nan_is_none():
    assert power_kw({"a": st("a", "nan", unit_of_measurement="W")}, "a") is None

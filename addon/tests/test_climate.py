from datetime import datetime, timezone

import pytest

from inkdash_bridge.model import EntityState
from inkdash_bridge.sources.climate import climate_card, set_temperature_data

T = datetime(2026, 11, 26, tzinfo=timezone.utc)


def ent(state: str, **attrs) -> EntityState:
    return EntityState("climate.hallway", state, attrs, T, T)


def test_climate_heat():
    s = ent("heat", hvac_action="heating", current_temperature=66.2,
            current_humidity=38, temperature=68)
    assert climate_card(s, "climate.hallway") == {
        "type": "climate", "entity": "climate.hallway", "mode": "heat",
        "action": "heating", "current": 66, "humidity": 38,
        "heatTo": 68, "coolTo": None,
    }


def test_climate_heat_cool():
    s = ent("heat_cool", hvac_action="idle", current_temperature=70,
            current_humidity=40, target_temp_low=68, target_temp_high=76)
    card = climate_card(s, "climate.hallway")
    assert card["mode"] == "heat_cool"
    assert card["action"] == "idle"
    assert card["heatTo"] == 68
    assert card["coolTo"] == 76


def test_climate_cool_uses_temperature_for_cool_to():
    s = ent("cool", hvac_action="cooling", current_temperature=74.5,
            current_humidity=45, temperature=72)
    card = climate_card(s, "climate.hallway")
    assert card["heatTo"] is None
    assert card["coolTo"] == 72
    assert card["current"] == 75


def test_climate_real_off_keeps_current_and_humidity():
    s = ent("off", hvac_action="off", current_temperature=70.4,
            current_humidity=41, temperature=68)
    assert climate_card(s, "climate.hallway") == {
        "type": "climate", "entity": "climate.hallway", "mode": "off",
        "action": "off", "current": 70, "humidity": 41,
        "heatTo": None, "coolTo": None,
    }


def test_climate_unavailable():
    s = ent("unavailable", hvac_action="heating", current_temperature=66,
            current_humidity=38, temperature=68)
    assert climate_card(s, "climate.hallway") == {
        "type": "climate", "entity": "climate.hallway", "mode": "off",
        "action": "off", "current": None, "humidity": None,
        "heatTo": None, "coolTo": None,
    }


def test_climate_missing_entity():
    assert climate_card(None, "climate.hallway") == {
        "type": "climate", "entity": "climate.hallway", "mode": "off",
        "action": "off", "current": None, "humidity": None,
        "heatTo": None, "coolTo": None,
    }


def test_climate_auto_mode_maps_to_off():
    s = ent("auto", hvac_action="idle", current_temperature=70, temperature=68)
    assert climate_card(s, "climate.hallway")["mode"] == "off"


def test_set_heat_mode():
    assert set_temperature_data(ent("heat", temperature=68), "heat", 69) == {"temperature": 69}


def test_set_heat_mode_clamps_to_80():
    assert set_temperature_data(ent("heat", temperature=68), "heat", 90) == {"temperature": 80}


def test_set_cool_mode_clamps_to_60():
    assert set_temperature_data(ent("cool", temperature=72), "cool", 40) == {"temperature": 60}


def test_set_heat_cool_heat():
    s = ent("heat_cool", target_temp_low=68, target_temp_high=76)
    assert set_temperature_data(s, "heat", 69) == {"target_temp_low": 69, "target_temp_high": 76}


def test_set_heat_cool_cool_clamped():
    s = ent("heat_cool", target_temp_low=68, target_temp_high=76)
    assert set_temperature_data(s, "cool", 69) == {"target_temp_low": 68, "target_temp_high": 70}


def test_set_heat_cool_heat_clamped_below_high():
    s = ent("heat_cool", target_temp_low=68, target_temp_high=76)
    assert set_temperature_data(s, "heat", 79) == {"target_temp_low": 74, "target_temp_high": 76}


def test_set_heat_cool_heat_missing_high_raises():
    s = ent("heat_cool", target_temp_low=68)
    with pytest.raises(ValueError, match="no cool set point"):
        set_temperature_data(s, "heat", 69)


def test_set_heat_cool_cool_missing_low_raises():
    s = ent("heat_cool", target_temp_high=76)
    with pytest.raises(ValueError, match="no heat set point"):
        set_temperature_data(s, "cool", 69)


def test_set_heat_cool_nonnumeric_other_set_point_raises():
    s = ent("heat_cool", target_temp_low="n/a", target_temp_high=76)
    with pytest.raises(ValueError, match="no heat set point"):
        set_temperature_data(s, "cool", 69)


def test_set_nan_value_raises():
    with pytest.raises(ValueError, match="finite number"):
        set_temperature_data(ent("heat", temperature=68), "heat", float("nan"))


def test_climate_tolerates_odd_attributes():
    s = ent("heat", hvac_action="heating", current_temperature="n/a",
            current_humidity=float("nan"), temperature=None)
    assert climate_card(s, "climate.hallway") == {
        "type": "climate", "entity": "climate.hallway", "mode": "heat",
        "action": "heating", "current": None, "humidity": None,
        "heatTo": None, "coolTo": None,
    }


def test_set_rounds_half_up():
    assert set_temperature_data(ent("heat", temperature=68), "heat", 69.5) == {"temperature": 70}


@pytest.mark.parametrize("state", ["off", "unavailable", "auto"])
def test_set_when_thermostat_off_raises(state):
    with pytest.raises(ValueError, match="thermostat is off"):
        set_temperature_data(ent(state, temperature=68), "heat", 69)


def test_climate_humidity_from_sensor_overrides_attribute():
    state = ent("heat_cool", hvac_action="idle", current_temperature=72,
                current_humidity=30, target_temp_low=67, target_temp_high=73)
    card = climate_card(state, "climate.hallway", humidity=48.37)
    assert card["humidity"] == 48
    assert (card["heatTo"], card["coolTo"]) == (67, 73)


def test_climate_humidity_sensor_unknown_keeps_attribute():
    state = ent("heat", hvac_action="heating", current_temperature=66,
                current_humidity=38, temperature=68)
    assert climate_card(state, "climate.hallway", humidity=None)["humidity"] == 38

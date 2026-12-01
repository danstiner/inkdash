from datetime import datetime
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import CarOpt
from inkdash_bridge.sources.car import car_card

TZ = ZoneInfo("America/Los_Angeles")
CHANGED = datetime(2026, 11, 26, 14, 21, tzinfo=TZ)
UPDATED = "2026-11-26T22:21:00+00:00"  # 14:21 in Los Angeles

IDS = {
    "battery": "sensor.ioniq_battery",
    "limit": "number.ioniq_charge_limit",
    "charging": "binary_sensor.ioniq_charging",
    "plugged": "binary_sensor.ioniq_plugged_in",
    "time_to_full": "sensor.ioniq_time_to_full",
    "updated": "sensor.ioniq_updated",
    "charger_power": "sensor.emporia_power",
    "dc_limit": "number.ioniq_dc_limit",
    "charging_power": "sensor.ioniq_charging_power",
}
UNITS = {"charger_power": {"unit_of_measurement": "W"},
         "charging_power": {"unit_of_measurement": "kW"}}


def make(**vals):
    base = dict(battery="72", limit="80", charging="off", plugged="on",
                time_to_full="559", updated=UPDATED, charger_power="7300",
                dc_limit="90", charging_power="7.2")
    base.update(vals)
    states, kw = {}, {}
    for key, eid in IDS.items():
        value = base[key]
        if value is None:
            continue
        kw[key] = eid
        states[eid] = EntityState(eid, value, UNITS.get(key, {}), CHANGED, CHANGED)
    return states, CarOpt(**kw)


def card(**vals):
    states, opt = make(**vals)
    return car_card(states, opt, TZ)


def test_charging_from_charger():
    assert card() == {"type": "car", "battery": 72, "limit": 80,
                      "line": "To 80% · 11:40\u202fpm"}


def test_ready_time_rounds():
    # 23:37 local is 07:37 UTC the next day; zero minutes to full.
    later = "2026-11-27T07:37:00+00:00"
    assert card(updated=later, time_to_full="0")["line"] == "To 80% · 11:35\u202fpm"
    later = "2026-11-27T07:38:00+00:00"
    assert card(updated=later, time_to_full="0")["line"] == "To 80% · 11:40\u202fpm"


def test_charged_plugged_in():
    assert card(battery="80", charger_power="0")["line"] == "Charged · plugged in"


def test_plugged_in():
    assert card(charger_power="0", plugged="on")["line"] == "Plugged in"


def test_not_plugged_in():
    assert card(charger_power="0", plugged="off") == {
        "type": "car", "battery": 72, "limit": None, "line": "Not plugged in"}


def test_limit_only_while_charging():
    assert card(charger_power="0", plugged="on")["limit"] is None
    assert card(battery="80", charger_power="0")["limit"] is None


def test_dc_fast_charging_shows_the_dc_limit():
    # Away from home: the home charger is idle, the car reports 150 kW.
    assert card(charger_power="0", charging="on", charging_power="150") == {
        "type": "car", "battery": 72, "limit": 90, "line": "To 90% · 11:40\u202fpm"}


def test_dc_fast_charging_without_a_dc_limit():
    assert card(charger_power="0", charging="on", charging_power="150", dc_limit=None) == {
        "type": "car", "battery": 72, "limit": None, "line": "Charging"}


def test_ac_charging_at_home_shows_the_ac_limit():
    assert card(charging="on", charging_power="7.2")["limit"] == 80


def test_stale_car_flag_with_idle_home_charger_is_not_charging():
    # Home charging just stopped; the car's last report still says 7 kW.
    c = card(charger_power="0", charging="on", charging_power="7.2")
    assert (c["limit"], c["line"]) == (None, "Plugged in")


def test_car_unavailable():
    assert card(battery="unavailable") == {
        "type": "car", "battery": None, "limit": 80, "line": "No data from the car"}


def test_no_charger_uses_car_flag():
    assert card(charger_power=None, charging="on")["line"] == "To 80% · 11:40\u202fpm"
    assert card(charger_power=None, charging="off")["line"] == "Plugged in"


def test_charger_unavailable_uses_car_flag():
    assert card(charger_power="unavailable", charging="on")["line"] == \
        "To 80% · 11:40\u202fpm"


def test_charging_without_time_to_full():
    assert card(time_to_full=None)["line"] == "To 80%"
    assert card(time_to_full="unavailable")["line"] == "To 80%"


def test_charging_without_limit():
    assert card(limit=None)["line"] == "Charging"


def test_ready_time_falls_back_to_last_changed():
    # Without updated, the time_to_full sensor's last_changed (14:21) is the data time.
    assert card(updated=None)["line"] == "To 80% · 11:40\u202fpm"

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
}
UNITS = {"charger_power": {"unit_of_measurement": "W"}}


def make(**vals):
    base = dict(battery="72", limit="80", charging="off", plugged="on",
                time_to_full="559", updated=UPDATED, charger_power="7300")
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
                      "line": "To 80% · 11:40 pm"}


def test_ready_time_rounds():
    # 23:37 local is 07:37 UTC the next day; zero minutes to full.
    later = "2026-11-27T07:37:00+00:00"
    assert card(updated=later, time_to_full="0")["line"] == "To 80% · 11:35 pm"
    later = "2026-11-27T07:38:00+00:00"
    assert card(updated=later, time_to_full="0")["line"] == "To 80% · 11:40 pm"


def test_charged_plugged_in():
    assert card(battery="80", charger_power="0")["line"] == "Charged · plugged in"


def test_plugged_in():
    assert card(charger_power="0", plugged="on")["line"] == "Plugged in"


def test_not_plugged_in():
    assert card(charger_power="0", plugged="off") == {
        "type": "car", "battery": 72, "limit": 80, "line": "Not plugged in"}


def test_car_unavailable():
    assert card(battery="unavailable") == {
        "type": "car", "battery": None, "limit": 80, "line": "No data from the car"}


def test_no_charger_uses_car_flag():
    assert card(charger_power=None, charging="on")["line"] == "To 80% · 11:40 pm"
    assert card(charger_power=None, charging="off")["line"] == "Plugged in"


def test_charger_unavailable_uses_car_flag():
    assert card(charger_power="unavailable", charging="on")["line"] == \
        "To 80% · 11:40 pm"


def test_charging_without_time_to_full():
    assert card(time_to_full=None)["line"] == "To 80%"
    assert card(time_to_full="unavailable")["line"] == "To 80%"


def test_charging_without_limit():
    assert card(limit=None)["line"] == "Charging"


def test_ready_time_falls_back_to_last_changed():
    # Without updated, the time_to_full sensor's last_changed (14:21) is the data time.
    assert card(updated=None)["line"] == "To 80% · 11:40 pm"

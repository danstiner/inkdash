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
    "lock": "lock.ioniq_door_lock",
}
UNITS = {"charger_power": {"unit_of_measurement": "W"},
         "charging_power": {"unit_of_measurement": "kW"}}


def make(**vals):
    base = dict(battery="72", limit="80", charging="off", plugged="on",
                time_to_full="559", updated=UPDATED, charger_power="7300",
                dc_limit="90", charging_power="7.2", lock=None)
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


def status(**vals):
    return [(p["text"], p["strong"]) for p in card(**vals)["status"]]


IDLE = dict(charger_power="0")  # plugged in (default), not charging, 72% of 80%
CHARGED = dict(charger_power="0", battery="80")
UNPLUGGED = dict(charger_power="0", plugged="off")


def test_card_shape():
    assert card(lock="locked") == {
        "type": "car", "battery": 72, "limit": 80,
        "status": [{"text": "Locked", "strong": False}, {"text": "charging", "strong": False}]}


def test_every_line():
    cases = [
        (dict(lock="locked", **UNPLUGGED), [("Locked", False)]),
        (dict(lock="locked", **IDLE), [("Locked", False), ("plugged in", False)]),
        (dict(lock="locked"), [("Locked", False), ("charging", False)]),
        (dict(lock="locked", **CHARGED), [("Locked", False), ("charged", False)]),
        (dict(lock="unlocked", **UNPLUGGED), [("Unlocked", True)]),
        (dict(lock="unlocked", **IDLE), [("Unlocked", True), ("plugged in", False)]),
        (dict(lock="unlocked"), [("Unlocked", True), ("charging", False)]),
        (dict(lock="unlocked", **CHARGED), [("Unlocked", True), ("charged", False)]),
    ]
    for vals, expected in cases:
        assert status(**vals) == expected, vals


def test_open_counts_as_unlocked():
    assert status(lock="open", **UNPLUGGED) == [("Unlocked", True)]


def test_unknown_lock_leaves_the_plug_state_alone():
    for lock in ("unavailable", "unknown", "locking", "unlocking", "jammed", "nonsense"):
        assert status(lock=lock) == [("Charging", False)], lock
        assert status(lock=lock, **IDLE) == [("Plugged in", False)], lock
        assert status(lock=lock, **CHARGED) == [("Charged", False)], lock
        assert status(lock=lock, **UNPLUGGED) == [], lock


def test_no_lock_entity_or_missing_state():
    assert status() == [("Charging", False)]
    states, opt = make(lock="locked")
    del states[opt.lock]
    assert car_card(states, opt, TZ)["status"] == [{"text": "Charging", "strong": False}]


def test_charging_wins_over_charged():
    assert status(lock="locked", battery="80", charger_power="7300") == [
        ("Locked", False), ("charging", False)]


def test_charged_needs_plugged_and_at_or_above_the_limit():
    assert status(lock="locked", charger_power="0", battery="79") == [
        ("Locked", False), ("plugged in", False)]
    assert status(lock="locked", charger_power="0", battery="100") == [
        ("Locked", False), ("charged", False)]
    assert status(lock="locked", charger_power="0", battery="80", plugged="off") == [("Locked", False)]
    assert status(lock="locked", charger_power="0", battery="80", limit=None) == [
        ("Locked", False), ("plugged in", False)]


def test_no_data_from_car():
    assert card(battery="unavailable", lock="unlocked") == {
        "type": "car", "battery": None, "limit": 80,
        "status": [{"text": "No data from car", "strong": False}]}


def test_limit_only_while_charging():
    assert card(charger_power="0", plugged="on")["limit"] is None
    assert card(battery="80", charger_power="0")["limit"] is None


def test_dc_fast_charging_shows_the_dc_limit():
    # Away from home: the home charger is idle, the car reports 150 kW.
    c = card(charger_power="0", charging="on", charging_power="150")
    assert (c["limit"], c["status"]) == (90, [{"text": "Charging", "strong": False}])


def test_dc_fast_charging_without_a_dc_limit():
    c = card(charger_power="0", charging="on", charging_power="150", dc_limit=None)
    assert (c["limit"], c["status"]) == (None, [{"text": "Charging", "strong": False}])


def test_ac_charging_at_home_shows_the_ac_limit():
    assert card(charging="on", charging_power="7.2")["limit"] == 80


def test_stale_car_flag_with_idle_home_charger_is_not_charging():
    # Home charging just stopped; the car's last report still says 7 kW.
    c = card(charger_power="0", charging="on", charging_power="7.2")
    assert (c["limit"], c["status"]) == (None, [{"text": "Plugged in", "strong": False}])


def test_no_charger_uses_car_flag():
    assert status(charger_power=None, charging="on") == [("Charging", False)]
    assert status(charger_power=None, charging="off") == [("Plugged in", False)]


def test_charger_unavailable_uses_car_flag():
    assert status(charger_power="unavailable", charging="on") == [("Charging", False)]


def test_label_is_the_cars_name_when_known():
    states, opt = make(battery="72")
    assert "label" not in car_card(states, opt, TZ)
    assert "label" not in car_card(states, opt, TZ, "  ")
    assert car_card(states, opt, TZ, "Ioniq 5")["label"] == "Ioniq 5"

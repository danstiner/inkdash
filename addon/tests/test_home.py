from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import GarageOpt, Options, PowerOpt, PrinterOpt, parse_options
from inkdash_bridge.sources.home import HomeMemo, home_card

TZ = ZoneInfo("America/Los_Angeles")
NOW = datetime(2026, 11, 26, 15, 20, tzinfo=TZ)
DOOR = "cover.garage_door"
STATE = "sensor.printer_state"
FINISH = "sensor.printer_finishes_at"
REMAIN = "sensor.printer_remaining"
HOUSE = "sensor.house_power"
CHARGER = "sensor.charger_power"
PUMP = "sensor.pool_power"


def st(entity, state, since=NOW, unit=None):
    attrs = {"unit_of_measurement": unit} if unit else {}
    return EntityState(entity, state, attrs, since, since)


def opts(garage=None, printer=None, power=None):
    return Options(
        dashboard_token="t", weather="weather.home", climate=None, lights=(),
        car=None, power=power, garage=garage, printer=printer,
        summary=parse_options({"dashboard_token": "t", "weather": "w"}).summary,
        todoist_token=None,
    )


def card(states, o=None, memo=None):
    return home_card(states, o or opts(), NOW, TZ, memo or HomeMemo())


GARAGE = GarageOpt(DOOR, 5)


def at(minutes_ago):
    return NOW - timedelta(minutes=minutes_ago)


def test_garage_open_row():
    states = {DOOR: st(DOOR, "open", since=at(10))}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "garage", "text": "Garage open since 3:10", "strong": True},
    ]


def test_garage_grace_period_shows_neither():
    states = {DOOR: st(DOOR, "open", since=at(3))}
    assert card(states, opts(garage=GARAGE))["rows"] == []


def test_garage_closed_calm():
    states = {DOOR: st(DOOR, "closed", since=at(60))}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "check", "text": "Garage closed", "strong": False},
    ]


def test_garage_unavailable():
    states = {DOOR: st(DOOR, "unavailable", since=at(10))}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "garage", "text": "Garage status unknown", "strong": True},
    ]


def test_garage_unavailable_in_grace_shows_neither():
    states = {DOOR: st(DOOR, "unknown", since=at(2))}
    assert card(states, opts(garage=GARAGE))["rows"] == []


def test_garage_missing_entity_is_unknown_without_grace():
    states = {}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "garage", "text": "Garage status unknown", "strong": True},
    ]


def test_garage_row_then_grey_line_absent_when_open():
    states = {DOOR: st(DOOR, "closing", since=at(9))}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "garage", "text": "Garage open since 3:11", "strong": True},
    ]


def test_printer_finishes_at():
    states = {
        STATE: st(STATE, "printing"),
        FINISH: st(FINISH, "2026-11-26T23:48:30+00:00"),
    }
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Print done 3:50", "strong": True},
    ]


def test_printer_remaining():
    states = {STATE: st(STATE, "printing"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Print done 3:50", "strong": True},
    ]


def test_printer_printing_without_end_time():
    states = {STATE: st(STATE, "printing")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing", "strong": True},
    ]


def test_printer_naive_finishes_at_is_missing():
    states = {STATE: st(STATE, "printing"), FINISH: st(FINISH, "2026-11-26T23:48:30")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing", "strong": True},
    ]


def test_printer_idle_no_row():
    states = {STATE: st(STATE, "idle"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == []


POWER = PowerOpt(HOUSE, exclude=(CHARGER,), notify_above_kw=1.5)



def test_power_excludes_charger():
    states = {HOUSE: st(HOUSE, "9.1", unit="kW"), CHARGER: st(CHARGER, "7300", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Using 1.8 kW", "strong": True},
    ]


def test_power_hysteresis():
    memo = HomeMemo()
    shown = []
    for kw, expected_row in [("1.6", True), ("1.4", True), ("1.2", False), ("1.4", False)]:
        states = {HOUSE: st(HOUSE, kw, unit="kW")}
        rows = card(states, opts(power=PowerOpt(HOUSE, (), 1.5)), memo)["rows"]
        shown.append(bool(rows))
        assert shown[-1] is expected_row, kw
    assert shown == [True, True, False, False]


def test_power_watts():
    states = {HOUSE: st(HOUSE, "1800", unit="W")}
    assert card(states, opts(power=PowerOpt(HOUSE, (), 1.5)))["rows"] == [
        {"icon": "bolt", "text": "Using 1.8 kW", "strong": True},
    ]


def test_power_unknown_hides_row():
    memo = HomeMemo(power_shown=True)
    states = {HOUSE: st(HOUSE, "unavailable", unit="kW")}
    assert card(states, opts(power=POWER), memo)["rows"] == []
    assert memo.power_shown is False


def test_power_unavailable_exclude_counts_as_zero():
    states = {HOUSE: st(HOUSE, "2.0", unit="kW"), CHARGER: st(CHARGER, "unavailable", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Using 2.0 kW", "strong": True},
    ]


def test_power_total_clamped_at_zero():
    states = {HOUSE: st(HOUSE, "1.0", unit="kW"), CHARGER: st(CHARGER, "5000", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == []


def test_row_order():
    states = {
        DOOR: st(DOOR, "closed", since=at(60)),
        STATE: st(STATE, "printing"),
        REMAIN: st(REMAIN, "32"),
        HOUSE: st(HOUSE, "2.0", unit="kW"),
    }
    o = opts(garage=GARAGE,
             printer=PrinterOpt(STATE, remaining_minutes=REMAIN),
             power=PowerOpt(HOUSE, (), 1.5))
    assert card(states, o) == {"type": "status", "label": "Home", "rows": [
        {"icon": "printer", "text": "Print done 3:50", "strong": True},
        {"icon": "bolt", "text": "Using 2.0 kW", "strong": True},
        {"icon": "check", "text": "Garage closed", "strong": False},
    ]}


def test_no_garage_option_no_garage_rows():
    states = {DOOR: st(DOOR, "closed", since=at(60))}
    assert card(states, opts())["rows"] == []

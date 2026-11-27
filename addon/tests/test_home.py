from datetime import datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import GarageOpt, Options, PlantOpt, PowerOpt, PrinterOpt, parse_options
from inkdash_bridge.sources.home import HomeMemo, home_card, notification_rows, notification_text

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


def opts(garage=None, printer=None, power=None, plants=()):
    return Options(
        dashboard_token="t", weather="weather.home", climate=None, lights=(),
        car=None, power=power, garage=garage, printer=printer,
        summary=parse_options({"dashboard_token": "t", "weather": "w"}).summary,
        todoist_token=None, plants=plants,
    )


def card(states, o=None, memo=None, notifications=()):
    return home_card(states, o or opts(), NOW, TZ, memo or HomeMemo(), notifications)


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


def test_garage_closed_shows_nothing():
    states = {DOOR: st(DOOR, "closed", since=at(60))}
    assert card(states, opts(garage=GARAGE))["rows"] == []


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
        {"icon": "printer", "text": "Print done", "detail": "3:50", "strong": False},
    ]


def test_printer_remaining():
    states = {STATE: st(STATE, "printing"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Print done", "detail": "3:50", "strong": False},
    ]


def test_printing_without_end_time_is_a_regular_row():
    states = {STATE: st(STATE, "printing")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [{"icon": "printer", "text": "Printing", "strong": False}]


def test_printer_naive_finishes_at_is_plain_printing():
    states = {STATE: st(STATE, "printing"), FINISH: st(FINISH, "2026-11-26T23:48:30")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH))
    assert card(states, o)["rows"] == [{"icon": "printer", "text": "Printing", "strong": False}]


def test_printer_idle_no_row():
    states = {STATE: st(STATE, "idle"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == []


POWER = PowerOpt(HOUSE, exclude=(CHARGER,), notify_above_kw=1.5)



def test_power_excludes_charger():
    states = {HOUSE: st(HOUSE, "9.1", unit="kW"), CHARGER: st(CHARGER, "7300", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Using 1.8 kW", "strong": False},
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
        {"icon": "bolt", "text": "Using 1.8 kW", "strong": False},
    ]


def test_power_unknown_hides_row():
    memo = HomeMemo(power_shown=True)
    states = {HOUSE: st(HOUSE, "unavailable", unit="kW")}
    assert card(states, opts(power=POWER), memo)["rows"] == []
    assert memo.power_shown is False


def test_power_unavailable_exclude_counts_as_zero():
    states = {HOUSE: st(HOUSE, "2.0", unit="kW"), CHARGER: st(CHARGER, "unavailable", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Using 2.0 kW", "strong": False},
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
        {"icon": "printer", "text": "Print done", "detail": "3:50", "strong": False},
        {"icon": "bolt", "text": "Using 2.0 kW", "strong": False},
    ]}


def test_no_garage_option_no_garage_rows():
    states = {DOOR: st(DOOR, "closed", since=at(60))}
    assert card(states, opts())["rows"] == []


def test_printer_nan_remaining_is_plain_printing():
    states = {STATE: st(STATE, "printing"), REMAIN: st(REMAIN, "nan")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [{"icon": "printer", "text": "Printing", "strong": False}]


def test_power_nan_house_hides_row():
    memo = HomeMemo(power_shown=True)
    states = {HOUSE: st(HOUSE, "nan", unit="kW")}
    assert card(states, opts(power=POWER), memo)["rows"] == []
    assert memo.power_shown is False


def test_power_inf_exclude_counts_as_zero():
    states = {HOUSE: st(HOUSE, "2.0", unit="kW"), CHARGER: st(CHARGER, "inf", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Using 2.0 kW", "strong": False},
    ]


def test_hysteresis_threshold_1_1():
    # Exactly threshold, then threshold - 0.2 (still shown), then 0.1 lower (hidden).
    memo = HomeMemo()
    p = PowerOpt(HOUSE, (), 1.1)
    results = []
    for kw in ["1.1", "0.9", "0.8"]:
        rows = card({HOUSE: st(HOUSE, kw, unit="kW")}, opts(power=p), memo)["rows"]
        results.append(bool(rows))
    assert results == [True, True, False]


def test_hysteresis_threshold_2_3():
    memo = HomeMemo()
    p = PowerOpt(HOUSE, (), 2.3)
    results = []
    for kw in ["2.3", "2.1", "2.0"]:
        rows = card({HOUSE: st(HOUSE, kw, unit="kW")}, opts(power=p), memo)["rows"]
        results.append(bool(rows))
    assert results == [True, True, False]


FERN = "sensor.fern_moisture"
BASIL = "sensor.basil_moisture"
MINT = "sensor.mint_moisture"
SAGE = "sensor.sage_moisture"


def moisture(entity, value):
    return st(entity, str(value), unit="%")


def test_one_plant():
    states = {FERN: moisture(FERN, 15)}
    assert card(states, opts(plants=(PlantOpt("Fern", FERN),)))["rows"] == [
        {"icon": "plant", "text": "Fern needs water", "strong": True},
    ]


def test_two_plants():
    states = {FERN: moisture(FERN, 10), BASIL: moisture(BASIL, 12)}
    plants = (PlantOpt("Fern", FERN), PlantOpt("Basil", BASIL))
    assert card(states, opts(plants=plants))["rows"] == [
        {"icon": "plant", "text": "Fern and Basil need water", "strong": True},
    ]


def test_three_plants():
    states = {FERN: moisture(FERN, 10), BASIL: moisture(BASIL, 12), MINT: moisture(MINT, 5)}
    plants = (PlantOpt("Fern", FERN), PlantOpt("Basil", BASIL), PlantOpt("Mint", MINT))
    assert card(states, opts(plants=plants))["rows"] == [
        {"icon": "plant", "text": "3 plants need water", "strong": True},
    ]


def test_plant_hysteresis():
    # Thirsty below 20, stays thirsty until 25 (below + 5), then clears.
    memo = HomeMemo()
    plants = (PlantOpt("Fern", FERN, 20),)
    results = []
    for value in [15, 24, 25, 22]:
        rows = card({FERN: moisture(FERN, value)}, opts(plants=plants), memo)["rows"]
        results.append(bool(rows))
    assert results == [True, True, False, False]
    assert memo.thirsty == set()


def test_plant_unavailable_ignored():
    memo = HomeMemo(thirsty={"Fern"})
    plants = (PlantOpt("Fern", FERN, 20),)
    states = {FERN: moisture(FERN, "unavailable")}
    assert card(states, opts(plants=plants), memo)["rows"] == []
    assert memo.thirsty == set()


def test_notification_text():
    assert notification_text({"title": "  Garage left open ", "message": "x"}) == "Garage left open"
    assert notification_text({"title": None, "message": "\n**Login attempt failed**\nfrom 10.0.0.5"}) == "Login attempt failed"
    assert notification_text({"title": "", "message": "See [the logs](/config/logs) now"}) == "See the logs now"
    assert notification_text({"title": "`sensor.x` is __unavailable__", "message": ""}) == "sensor.x is unavailable"


def test_notifications_newest_first():
    ns = [{"notification_id": str(i), "title": f"N{i}", "message": "",
           "created_at": f"2026-11-27T1{i}:00:00+00:00"} for i in range(5)]
    rows = notification_rows(ns)
    assert [r["text"] for r in rows] == ["N4", "N3", "N2", "N1", "N0"]
    assert all(r["icon"] == "alert" and r["strong"] for r in rows)


def test_tiers_order_and_weight():
    states = {
        DOOR: st(DOOR, "open", since=at(60)),
        "sensor.fern": st("sensor.fern", "10"),
        STATE: st(STATE, "printing"),
        REMAIN: st(REMAIN, "32"),
        HOUSE: st(HOUSE, "2.0", unit="kW"),
    }
    o = opts(garage=GARAGE, plants=(PlantOpt("Fern", "sensor.fern", 20),),
             printer=PrinterOpt(STATE, remaining_minutes=REMAIN),
             power=PowerOpt(HOUSE, (), 1.5))
    n = [{"notification_id": "a", "title": "Heads up", "message": "", "created_at": "2026-11-27T10:00:00+00:00"}]
    rows = card(states, o, notifications=n)["rows"]
    assert [r["text"] for r in rows] == [
        "Heads up", "Garage open since 2:20", "Fern needs water", "Print done", "Using 2.0 kW"]
    assert [r["strong"] for r in rows] == [True, True, True, False, False]


def test_every_row_has_an_icon_the_app_can_draw():
    # The app draws a strong row's icon in black and any other row's in grey
    # ("<icon>-grey"); both must exist in assets/icons.
    icons = Path(__file__).resolve().parents[2] / "assets" / "icons"
    states = {
        DOOR: st(DOOR, "open", since=at(60)),
        "sensor.fern": st("sensor.fern", "10"),
        STATE: st(STATE, "printing"),
        REMAIN: st(REMAIN, "32"),
        HOUSE: st(HOUSE, "2.0", unit="kW"),
    }
    o = opts(garage=GARAGE, plants=(PlantOpt("Fern", "sensor.fern", 20),),
             printer=PrinterOpt(STATE, remaining_minutes=REMAIN),
             power=PowerOpt(HOUSE, (), 1.5))
    n = [{"notification_id": "a", "title": "Heads up", "message": "", "created_at": "2026-11-27T10:00:00+00:00"}]
    for row in card(states, o, notifications=n)["rows"] + card({STATE: st(STATE, "printing")}, o)["rows"]:
        assert row["icon"], row
        name = row["icon"] + ("" if row["strong"] else "-grey")
        assert (icons / f"{name}.svg").exists(), name


def test_notification_text_strips_line_markers_from_message_lines():
    def msg(m):
        return notification_text({"title": None, "message": m})
    assert msg("## Backup failed") == "Backup failed"
    assert msg("- Front door battery low") == "Front door battery low"
    assert msg("![camera](/img/a.png) Motion") == "camera Motion"
    assert msg("Issue #5") == "Issue #5"
    assert msg("sensor.x is -1") == "sensor.x is -1"


def test_notification_text_keeps_plain_punctuation():
    for t in ("sensor.living_room_temp is unavailable", "Battery > 80%", "Issue #5"):
        assert notification_text({"title": t, "message": ""}) == t
    assert notification_text({"title": "**bold** and __this__ and `code`", "message": ""}) == "bold and this and code"

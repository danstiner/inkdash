from dataclasses import replace
from datetime import datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import (
    GarageOpt, LitterBoxOpt, Options, PlantOpt, PowerOpt, PrinterOpt, VacuumOpt, parse_options,
)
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


def st(entity, state, since=NOW, unit=None, attrs=None):
    attrs = {**({"unit_of_measurement": unit} if unit else {}), **(attrs or {})}
    return EntityState(entity, state, attrs, since, since)


def opts(garage=None, printer=None, power=None, plants=(), vacuum=None, litter_box=None):
    return Options(
        dashboard_token="t", weather="weather.home", climate=None, lights=(),
        car=None, power=power, garage=garage, printer=printer,
        summary=parse_options({"dashboard_token": "t", "weather": "w"}).summary,
        todoist_token=None, plants=plants,
        vacuum=vacuum, litter_box=litter_box,
    )


def card(states, o=None, memo=None, notifications=(), devices=None):
    return home_card(states, o or opts(), NOW, TZ, memo or HomeMemo(), notifications, devices or {})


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
        {"icon": "printer", "text": "Printing", "detail": "3:50", "strong": False},
    ]


def test_printer_finishing_another_day_shows_the_day():
    # NOW is Thursday 26 November, 3:20 pm; 22:25 UTC tomorrow is Friday 2:25 pm
    states = {STATE: st(STATE, "printing"), FINISH: st(FINISH, "2026-11-27T22:25:00+00:00")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing", "detail": "Fri", "strong": False},
    ]


def test_printer_remaining():
    states = {STATE: st(STATE, "printing"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing", "detail": "3:50", "strong": False},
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
        {"icon": "printer", "text": "Printing", "detail": "3:50", "strong": False},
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
        "Heads up", "Garage open since 2:20", "Fern needs water", "Printing", "Using 2.0 kW"]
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
    o = replace(o, vacuum=VacuumOpt("vacuum.ron"), litter_box=LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", pet_weight="sensor.lr_weight"))
    states.update({
        "vacuum.ron": st("vacuum.ron", "error", attrs={"friendly_name": "Ron"}),
        "sensor.lr_status": st("sensor.lr_status", "ccp"),
        "sensor.lr_drawer": st("sensor.lr_drawer", "95"),
        "sensor.lr_weight": st("sensor.lr_weight", "10.5", unit="lb"),
    })
    grey_ron = {"vacuum.ron": st("vacuum.ron", "cleaning")}
    for row in (card(states, o, notifications=n)["rows"] + card({STATE: st(STATE, "printing")}, o)["rows"]
                + card({**states, **grey_ron}, o)["rows"]):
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


def test_ron_rows():
    def row(state, **attrs):
        s = {"vacuum.ron": st("vacuum.ron", state, attrs={"friendly_name": "Ron", **attrs})}
        return card(s, opts(vacuum=VacuumOpt("vacuum.ron")))["rows"]
    assert row("cleaning", status="Running") == [{"icon": "vacuum", "text": "Ron vacuuming", "strong": False}]
    assert row("returning") == [{"icon": "vacuum", "text": "Ron returning", "strong": False}]
    assert row("docked", status="Docked") == []
    # no battery known: no charging row (it could be a full battery on the dock)
    assert row("docked", status="Charging") == []
    assert row("idle") == row("paused") == row("unavailable") == []
    assert row("error", status="Stuck") == [{"icon": "vacuum", "text": "Ron stuck", "strong": True}]
    assert row("error", error="Left wheel off floor") == [{"icon": "vacuum", "text": "Ron: Left wheel off floor", "strong": True}]
    assert row("error") == [{"icon": "vacuum", "text": "Ron stuck", "strong": True}]
    # the Roomba's real shape: state error, an error attribute, and status Stuck
    assert row("error", status="Stuck", error="Stuck: Left wheel") == [
        {"icon": "vacuum", "text": "Ron stuck", "strong": True}]
    assert row("idle", status="Stuck") == [{"icon": "vacuum", "text": "Ron stuck", "strong": True}]
    # the name falls back to the object id
    s = {"vacuum.ron": st("vacuum.ron", "cleaning")}
    assert card(s, opts(vacuum=VacuumOpt("vacuum.ron")))["rows"][0]["text"] == "ron vacuuming"
    # a missing entity gives no row
    assert card({}, opts(vacuum=VacuumOpt("vacuum.ron")))["rows"] == []


def test_litter_box_rows():
    LB = LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", "sensor.lr_litter", "sensor.lr_weight")

    def rows(status, drawer="7", litter="90", weight=None):
        s = {"sensor.lr_status": st("sensor.lr_status", status), "sensor.lr_drawer": st("sensor.lr_drawer", drawer),
             "sensor.lr_litter": st("sensor.lr_litter", litter)}
        if weight is not None:
            s["sensor.lr_weight"] = st("sensor.lr_weight", weight, unit="lb")
        return [(r["text"], r["strong"]) for r in card(s, opts(litter_box=LB))["rows"]]
    assert rows("rdy") == []
    assert rows("ccp") == [("Litter box busy", False)]
    assert rows("ec") == [("Litter box busy", False)]
    assert rows("df1") == [("Empty litter box", True)]
    assert rows("df2") == [("Empty litter box", True)]
    assert rows("rdy", drawer="90") == [("Empty litter box", True)]
    assert rows("df1", drawer="95") == [("Empty litter box", True)]
    assert rows("dfs", drawer="100") == [("Litter box full", True)]
    assert rows("sdf") == [("Litter box full", True)]
    for code in ("otf", "dpf", "hpf", "dhf"):
        assert rows(code) == [("Litter box stuck", True)]
    for code in ("pd", "spf"):
        assert rows(code) == [("Litter box pinch", True)]
    for code in ("csf", "scf", "br"):
        assert rows(code) == [("Litter box fault", True)]
    for code in ("off", "offline", "OFF"):
        assert rows(code) == [("Litter box off", True)]
    for code in ("ccc", "cd", "csi", "cst", "p", "pwrd", "pwru"):
        assert rows(code) == []
    assert rows("rdy", litter="69") == [("Add litter", True)]
    assert rows("rdy", litter="70") == []
    assert rows("df2", litter="50") == [("Empty litter box", True), ("Add litter", True)]
    assert rows("rdy", weight="10.5") == [("Cat 10.5 lb", False)]
    assert rows("unknown", drawer="unknown", litter="unknown", weight="unknown") == []
    assert [r["icon"] for r in card(
        {"sensor.lr_status": st("sensor.lr_status", "rdy"), "sensor.lr_weight": st("sensor.lr_weight", "9", unit="lb")},
        opts(litter_box=LB))["rows"]] == ["paw"]
    assert card({"sensor.lr_status": st("sensor.lr_status", "ccp")}, opts(litter_box=LB))["rows"][0]["icon"] == "litter"


def test_pet_weight_formatting():
    LB = LitterBoxOpt("sensor.lr_status", pet_weight="sensor.lr_weight", pet_name="Mochi")

    def text(value, unit):
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), "sensor.lr_weight": st("sensor.lr_weight", value, unit=unit)}
        return [r["text"] for r in card(s, opts(litter_box=LB))["rows"]]
    assert text("10", "lb") == ["Mochi 10.0 lb"]
    assert text("10.46", "lb") == ["Mochi 10.5 lb"]
    assert text("10.5", None) == ["Mochi 10.5"]
    assert text("n/a", "lb") == []


def _grey_states(printer, ron, weight, litter=None):
    s = {
        STATE: st(STATE, "printing", since=at(printer)),
        "vacuum.ron": st("vacuum.ron", "cleaning", since=at(ron), attrs={"friendly_name": "Ron"}),
        "sensor.lr_weight": st("sensor.lr_weight", "10.5", unit="lb", since=at(weight)),
        "sensor.lr_status": st("sensor.lr_status", "ccp" if litter is not None else "rdy", since=at(litter or 0)),
    }
    o = opts(printer=PrinterOpt(STATE), vacuum=VacuumOpt("vacuum.ron"),
             litter_box=LitterBoxOpt("sensor.lr_status", pet_weight="sensor.lr_weight"))
    return s, o


def test_grey_rows_newest_first():
    s, o = _grey_states(printer=60, ron=5, weight=30, litter=1)
    rows = card(s, o)["rows"]
    assert [r["text"] for r in rows] == ["Litter box busy", "Ron vacuuming", "Cat 10.5 lb", "Printing"]
    # nothing new reaches the contract
    assert all(set(r) <= {"icon", "text", "strong", "detail"} for r in rows)


def test_grey_ties_keep_the_fixed_order():
    s, o = _grey_states(printer=10, ron=10, weight=10)
    assert [r["text"] for r in card(s, o)["rows"]] == ["Printing", "Ron vacuuming", "Cat 10.5 lb"]


def test_power_since_is_the_threshold_crossing():
    memo = HomeMemo()
    s = {HOUSE: st(HOUSE, "2.0", unit="kW", since=at(0))}
    o = opts(power=PowerOpt(HOUSE, (), 1.5))
    card(s, o, memo)
    assert memo.power_since == NOW
    # already showing since 50 minutes ago: Ron (10 minutes) is newer
    memo = HomeMemo(power_shown=True, power_since=at(50))
    s["vacuum.ron"] = st("vacuum.ron", "cleaning", since=at(10), attrs={"friendly_name": "Ron"})
    o = opts(power=PowerOpt(HOUSE, (), 1.5), vacuum=VacuumOpt("vacuum.ron"))
    rows = card(s, o, memo)["rows"]
    assert [r["text"] for r in rows] == ["Ron vacuuming", "Using 2.0 kW"]
    assert memo.power_since == at(50)
    assert all(set(r) <= {"icon", "text", "strong", "detail"} for r in rows)
    # drops below the hysteresis floor
    s[HOUSE] = st(HOUSE, "0.5", unit="kW")
    assert [r["text"] for r in card(s, o, memo)["rows"]] == ["Ron vacuuming"]
    assert memo.power_since is None


def test_ron_charging_needs_a_level_below_full():
    def rows(level=None, battery=None, attr=None):
        s = {"vacuum.ron": st("vacuum.ron", "docked", attrs={
            "friendly_name": "Ron", "status": "Charging", **({"battery_level": attr} if attr is not None else {})})}
        if level is not None:
            s["sensor.ron_battery"] = st("sensor.ron_battery", level)
        return [r["text"] for r in card(s, opts(vacuum=VacuumOpt("vacuum.ron", battery)))["rows"]]
    assert rows("92", "sensor.ron_battery") == ["Ron charging"]
    assert rows("100", "sensor.ron_battery") == []
    assert rows(None, "sensor.ron_battery") == []
    assert rows("unknown", "sensor.ron_battery") == []
    assert rows() == []
    assert rows(attr=92) == ["Ron charging"]
    assert rows(attr=100) == []
    # the sensor wins over the attribute
    assert rows("100", "sensor.ron_battery", attr=50) == []


def test_zero_weight_shows_no_row():
    LB = LitterBoxOpt("sensor.lr_status", pet_weight="sensor.lr_weight")
    s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), "sensor.lr_weight": st("sensor.lr_weight", "0", unit="lb")}
    assert card(s, opts(litter_box=LB))["rows"] == []


def test_weight_since_follows_the_displayed_text():
    LB = LitterBoxOpt("sensor.lr_status", pet_weight="sensor.lr_weight")
    memo = HomeMemo()

    def rows(weight, changed):
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy"),
             "sensor.lr_weight": st("sensor.lr_weight", weight, unit="lb", since=changed),
             "vacuum.ron": st("vacuum.ron", "cleaning", since=at(20), attrs={"friendly_name": "Ron"})}
        return [r["text"] for r in card(s, opts(vacuum=VacuumOpt("vacuum.ron"), litter_box=LB), memo)["rows"]]
    assert rows("10.46", at(60)) == ["Ron vacuuming", "Cat 10.5 lb"]
    assert memo.weight_since == at(60)
    # a re-weigh with the same text keeps its place
    assert rows("10.52", at(5)) == ["Ron vacuuming", "Cat 10.5 lb"]
    assert memo.weight_since == at(60)
    # a different text is new
    assert rows("10.8", at(2)) == ["Cat 10.8 lb", "Ron vacuuming"]
    assert memo.weight_since == at(2)


def test_add_litter_has_hysteresis():
    LB = LitterBoxOpt("sensor.lr_status", litter_level="sensor.lr_litter")
    memo = HomeMemo()

    def rows(level):
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), "sensor.lr_litter": st("sensor.lr_litter", level)}
        return [r["text"] for r in card(s, opts(litter_box=LB), memo)["rows"]]
    assert rows("69") == ["Add litter"]
    assert rows("72") == ["Add litter"]
    assert rows("75") == []
    assert rows("72") == []


def test_bold_rows_keep_their_order_across_sources():
    LB = LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", "sensor.lr_litter")
    s = {
        DOOR: st(DOOR, "open", since=at(10)),
        "sensor.moist": st("sensor.moist", "10"),
        "vacuum.ron": st("vacuum.ron", "error", attrs={"friendly_name": "Ron", "status": "Stuck"}),
        "sensor.lr_status": st("sensor.lr_status", "otf"),
        "sensor.lr_drawer": st("sensor.lr_drawer", "95"),
        "sensor.lr_litter": st("sensor.lr_litter", "20"),
    }
    o = opts(garage=GARAGE, plants=(PlantOpt("Fern", "sensor.moist", 30),),
             vacuum=VacuumOpt("vacuum.ron"), litter_box=LB)
    notes = [{"title": "Leak", "message": "", "created_at": "2026-11-26T10:00:00+00:00"}]
    assert [r["text"] for r in card(s, o, notifications=notes)["rows"]] == [
        "Leak", "Garage open since 3:10", "Fern needs water", "Ron stuck",
        "Empty litter box", "Litter box stuck", "Add litter"]
    assert all(set(r) <= {"icon", "text", "strong", "detail"} for r in card(s, o)["rows"])


def test_pet_name_from_its_device_unless_set():
    W = "sensor.barry_weight"
    s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), W: st(W, "10.5", unit="lb")}
    def text(lb, devices):
        return [r["text"] for r in card(s, opts(litter_box=lb), devices=devices)["rows"]]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W), {W: "Barry"}) == ["Barry 10.5 lb"]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W), {}) == ["Cat 10.5 lb"]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W, pet_name="Mr B"), {W: "Barry"}) == ["Mr B 10.5 lb"]

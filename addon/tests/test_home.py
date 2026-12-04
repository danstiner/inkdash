from dataclasses import replace
from datetime import datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import (
    CarOpt, GarageOpt, LitterBoxOpt, Options, PlantOpt, PowerOpt, PrinterOpt, VacuumOpt, parse_options,
)
from inkdash_bridge.sources.home import HomeMemo, _hour_mean, home_card, notification_rows, notification_text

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


def opts(garage=None, printer=None, power=None, plants=(), vacuum=None, litter_box=None, car=None):
    return Options(
        dashboard_token="t", weather="weather.home", climate=None, lights=(),
        car=car, power=power, garage=garage, printer=printer,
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


def test_garage_names_the_day_after_midnight():
    states = {DOOR: st(DOOR, "open", since=datetime(2026, 11, 25, 15, 10, tzinfo=TZ))}
    assert card(states, opts(garage=GARAGE))["rows"] == [
        {"icon": "garage", "text": "Garage open since Wed 3:10", "strong": True},
    ]
    states = {DOOR: st(DOOR, "open", since=datetime(2026, 11, 26, 15, 10, tzinfo=TZ))}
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
        {"icon": "printer", "text": "Printing 3:50\u202fpm", "strong": False},
    ]


def test_printer_finishing_another_day_shows_the_day():
    # NOW is Thursday 26 November, 3:20 pm; 22:25 UTC tomorrow is Friday 2:25 pm
    states = {STATE: st(STATE, "printing"), FINISH: st(FINISH, "2026-11-27T22:25:00+00:00")}
    o = opts(printer=PrinterOpt(STATE, finishes_at=FINISH))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing Fri", "strong": False},
    ]


def test_printer_remaining():
    states = {STATE: st(STATE, "printing"), REMAIN: st(REMAIN, "32")}
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN))
    assert card(states, o)["rows"] == [
        {"icon": "printer", "text": "Printing 3:50\u202fpm", "strong": False},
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
        {"icon": "bolt", "text": "Last hour 2 kW", "strong": False},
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
        {"icon": "bolt", "text": "Last hour 2 kW", "strong": False},
    ]


def test_power_unknown_hides_row():
    memo = HomeMemo(power_shown=True)
    states = {HOUSE: st(HOUSE, "unavailable", unit="kW")}
    assert card(states, opts(power=POWER), memo)["rows"] == []
    assert memo.power_shown is False


def test_power_unavailable_exclude_counts_as_zero():
    states = {HOUSE: st(HOUSE, "2.0", unit="kW"), CHARGER: st(CHARGER, "unavailable", unit="W")}
    assert card(states, opts(power=POWER))["rows"] == [
        {"icon": "bolt", "text": "Last hour 2 kW", "strong": False},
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
        {"icon": "printer", "text": "Printing 3:50\u202fpm", "strong": False},
        {"icon": "bolt", "text": "Last hour 2 kW", "strong": False},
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
        {"icon": "bolt", "text": "Last hour 2 kW", "strong": False},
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
    assert memo.thirsty == {"Fern"}  # unknown is not "watered": the persisted state stays


def test_plant_crossing_survives_an_unavailable_reading():
    memo = HomeMemo()
    plants = (PlantOpt("Fern", FERN, 20),)

    def rows(hours, value):
        when = NOW + timedelta(hours=hours)
        return home_card({FERN: moisture(FERN, value)}, opts(plants=plants), when, TZ, memo, (), {})["rows"]
    assert len(rows(0, 10)) == 1
    assert rows(1, "unavailable") == []
    assert memo.plant_since == {"Fern": NOW}
    assert len(rows(2, 10)) == 1
    assert memo.plant_since == {"Fern": NOW}


def test_litter_and_drawer_crossings_survive_unavailable_readings():
    LB = LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", "sensor.lr_litter", full_above=80)
    memo = HomeMemo()

    def rows(hours, drawer, litter):
        when = NOW + timedelta(hours=hours)
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), "sensor.lr_drawer": st("sensor.lr_drawer", drawer),
             "sensor.lr_litter": st("sensor.lr_litter", litter)}
        return [r["text"] for r in home_card(s, opts(litter_box=LB), when, TZ, memo, (), {})["rows"]]
    assert rows(0, "90", "50") == ["Empty litter box", "Add litter"]
    assert rows(1, "unavailable", "unavailable") == []
    assert (memo.drawer_since, memo.litter_low_since, memo.litter_low) == (NOW, NOW, True)
    assert rows(2, "90", "50") == ["Empty litter box", "Add litter"]
    assert (memo.drawer_since, memo.litter_low_since) == (NOW, NOW)


def test_drawer_since_ignores_the_status_code():
    LB = LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", full_above=80)
    memo = HomeMemo()
    for hours, code in enumerate(["rdy", "ccp", "df1", "ccp"]):
        when = NOW + timedelta(hours=hours)
        s = {"sensor.lr_status": st("sensor.lr_status", code, since=when), "sensor.lr_drawer": st("sensor.lr_drawer", "95")}
        home_card(s, opts(litter_box=LB), when, TZ, memo, (), {})
    assert memo.drawer_since == NOW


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
    assert all(set(r) <= {"icon", "text", "strong"} for r in rows)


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
        "Garage open since 2:20", "Heads up", "Fern needs water", "Printing 3:50\u202fpm", "Last hour 2 kW"]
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
    assert [r["text"] for r in rows] == ["Ron vacuuming", "Last hour 2 kW"]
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
    assert rows("92", "sensor.ron_battery") == ["Ron charging 90%"]         # in steps of 5, rounded down
    assert rows("99", "sensor.ron_battery") == ["Ron charging 95%"]
    assert rows("4", "sensor.ron_battery") == ["Ron charging 0%"]
    assert rows("100", "sensor.ron_battery") == []
    assert rows(None, "sensor.ron_battery") == []
    assert rows("unknown", "sensor.ron_battery") == []
    assert rows() == []
    assert rows(attr=92) == ["Ron charging 90%"]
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


def test_drawer_row_dates_from_the_crossing():
    LB = LitterBoxOpt("sensor.lr_status", "sensor.lr_drawer", full_above=80)
    memo = HomeMemo()

    def at_time(hours, level):
        when = NOW + timedelta(hours=hours)
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy", since=when),
             "sensor.lr_drawer": st("sensor.lr_drawer", level, since=when)}
        return card(s, opts(litter_box=LB), memo)["rows"]
    assert at_time(0, "80") == [{"icon": "litter", "text": "Empty litter box", "strong": True}]
    assert memo.drawer_since == NOW
    assert at_time(1, "81") == [{"icon": "litter", "text": "Empty litter box", "strong": True}]
    assert memo.drawer_since == NOW
    assert at_time(2, "82") == [{"icon": "litter", "text": "Empty litter box", "strong": True}]
    assert memo.drawer_since == NOW
    assert at_time(3, "10") == []
    assert memo.drawer_since is None


def test_add_litter_dates_from_the_crossing():
    LB = LitterBoxOpt("sensor.lr_status", litter_level="sensor.lr_litter")
    memo = HomeMemo()

    def at_time(hours, level):
        when = NOW + timedelta(hours=hours)
        s = {"sensor.lr_status": st("sensor.lr_status", "rdy", since=when),
             "sensor.lr_litter": st("sensor.lr_litter", level, since=when)}
        return card(s, opts(litter_box=LB), memo)["rows"]
    assert at_time(0, "69") == [{"icon": "litter", "text": "Add litter", "strong": True}]
    assert memo.litter_low_since == NOW
    assert at_time(1, "68") == [{"icon": "litter", "text": "Add litter", "strong": True}]
    assert memo.litter_low_since == NOW
    assert at_time(2, "67") == [{"icon": "litter", "text": "Add litter", "strong": True}]
    assert memo.litter_low_since == NOW
    assert at_time(3, "75") == []
    assert memo.litter_low_since is None


def test_bold_rows_tie_in_source_order_then_older_ones():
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
        "Ron stuck", "Litter box stuck", "Garage open since 3:10",
        "Fern needs water", "Empty litter box", "Add litter", "Leak"]
    assert all(set(r) <= {"icon", "text", "strong", "detail"} for r in card(s, o)["rows"])


def test_pet_name_from_its_device_unless_set():
    W = "sensor.barry_weight"
    s = {"sensor.lr_status": st("sensor.lr_status", "rdy"), W: st(W, "10.5", unit="lb")}
    def text(lb, devices):
        return [r["text"] for r in card(s, opts(litter_box=lb), devices=devices)["rows"]]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W), {W: "Barry"}) == ["Barry 10.5 lb"]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W), {}) == ["Cat 10.5 lb"]
    assert text(LitterBoxOpt("sensor.lr_status", pet_weight=W, pet_name="Mr B"), {W: "Barry"}) == ["Mr B 10.5 lb"]


def test_bold_rows_newest_change_first():
    old, fresh = note("Old news", at(30)), note("Fresh", at(5))
    assert [r["text"] for r in card({}, opts(), notifications=[old, fresh])["rows"]] == ["Fresh", "Old news"]
    assert [r["text"] for r in card({}, opts(), notifications=[fresh, old])["rows"]] == ["Fresh", "Old news"]


def test_plant_since_set_on_thirst():
    memo = HomeMemo()
    o = opts(plants=(PlantOpt("Fern", "sensor.fern", 20),))
    home_card({"sensor.fern": st("sensor.fern", "10")}, o, NOW, TZ, memo)
    assert memo.plant_since == {"Fern": NOW}
    home_card({"sensor.fern": st("sensor.fern", "12")}, o, at(-5), TZ, memo)
    assert memo.plant_since == {"Fern": NOW}  # still thirsty: unchanged
    home_card({"sensor.fern": st("sensor.fern", "60")}, o, at(-10), TZ, memo)
    assert memo.plant_since == {}


def test_plants_row_sorts_by_latest_thirsty_plant():
    memo = HomeMemo(thirsty={"Fern"}, plant_since={"Fern": at(60)})
    states = {"sensor.fern": st("sensor.fern", "10"), "sensor.basil": st("sensor.basil", "10")}
    o = opts(plants=(PlantOpt("Fern", "sensor.fern", 20), PlantOpt("Basil", "sensor.basil", 20)))
    rows = card(states, o, memo=memo, notifications=[note("Heads up", at(30))])["rows"]
    assert [r["text"] for r in rows] == ["Fern and Basil need water", "Heads up"]


CAR = CarOpt("sensor.ev_battery", limit="sensor.ev_limit", charging="binary_sensor.ev_charging",
             plugged="binary_sensor.ev_plugged", charger_power="sensor.ev_charger")


def ev_states(battery="72", plugged="off", kw="0", limit="80"):
    return {
        "sensor.ev_battery": st("sensor.ev_battery", battery),
        "sensor.ev_limit": st("sensor.ev_limit", limit),
        "binary_sensor.ev_charging": st("binary_sensor.ev_charging", "on" if float(kw) > 0.5 else "off"),
        "binary_sensor.ev_plugged": st("binary_sensor.ev_plugged", plugged),
        "sensor.ev_charger": st("sensor.ev_charger", kw, unit="kW"),
    }


def test_ev_row_unplugged_grey_last_change():
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN), car=CAR)
    states = {STATE: st(STATE, "printing", since=at(60)), REMAIN: st(REMAIN, "32"), **ev_states()}
    rows = card(states, o)["rows"]
    assert [r["text"] for r in rows] == ["EV 72%", "Printing 3:50\u202fpm"]  # first sight is now, newer than the print
    assert rows[0] == {"icon": "car", "text": "EV 72%", "strong": False, "hideWith": "car"}


def test_ev_row_is_led_by_the_cars_name():
    from inkdash_bridge.sources.home import HomeMemo, home_card
    o = opts(car=CAR)
    def text(names):
        return home_card(ev_states(), o, NOW, TZ, HomeMemo(), device_names=names)["rows"][0]["text"]
    assert text({"sensor.ev_battery": "Ioniq 5"}) == "Ioniq 5 72%"
    assert text({"sensor.ev_battery": "  "}) == "EV 72%"
    assert text({}) == "EV 72%"


def test_ev_row_charging_text_and_rises():
    memo = HomeMemo()
    o = opts(printer=PrinterOpt(STATE, remaining_minutes=REMAIN), car=CAR)
    quiet = {STATE: st(STATE, "printing", since=at(60)), REMAIN: st(REMAIN, "32")}
    home_card({**quiet, **ev_states()}, o, at(30), TZ, memo)
    rows = home_card({**quiet, **ev_states(plugged="on", kw="7.2")}, o, NOW, TZ, memo)["rows"]
    assert rows[0] == {"icon": "car-charging", "text": "EV 72% \u2192 80%", "strong": False, "hideWith": "car"}
    plugged = home_card({**quiet, **ev_states(plugged="on")}, o, at(-5), TZ, memo)["rows"]
    assert plugged[0]["icon"] == "car" and plugged[0]["text"] == "EV 72%"


def test_ev_row_low_is_bold():
    memo = HomeMemo()
    home_card(ev_states(battery="25"), opts(car=CAR), at(30), TZ, memo)
    rows = card(ev_states(battery="15"), opts(car=CAR), memo=memo, notifications=[note("Heads up", at(10))])["rows"]
    assert [(r["text"], r["strong"]) for r in rows] == [("EV 15%", True), ("Heads up", True)]


def test_ev_row_since_unchanged_by_percentage():
    memo = HomeMemo()
    home_card(ev_states(battery="50"), opts(car=CAR), at(30), TZ, memo)
    home_card(ev_states(battery="55"), opts(car=CAR), NOW, TZ, memo)
    assert memo.ev_since == at(30)


def test_no_ev_row_without_battery():
    states = ev_states()
    del states["sensor.ev_battery"]
    assert card(states, opts(car=CAR))["rows"] == []
    assert card(ev_states(battery="unavailable"), opts(car=CAR))["rows"] == []


# ---- the last-hour average

def _power_at(memo, minutes, house, exclude=None, o=None):
    """The power row's text at NOW + minutes, with the house (and charger) reading then."""
    states = {HOUSE: st(HOUSE, house, unit="kW")}
    if exclude is not None:
        states[CHARGER] = st(CHARGER, exclude, unit="kW")
    when = NOW + timedelta(minutes=minutes)
    rows = home_card(states, o or opts(power=POWER), when, TZ, memo)["rows"]
    return rows[0]["text"] if rows else None


def test_power_is_the_time_weighted_hour_mean():
    memo = HomeMemo()
    mean = lambda minutes: _hour_mean(memo.power_samples, NOW + timedelta(minutes=minutes))
    assert _power_at(memo, 0, "3.0") == "Last hour 3 kW"     # just started: the reading itself
    assert mean(0) == 3.0
    assert _power_at(memo, 30, "0.0") == "Last hour 3 kW"    # 3.0 held for 30 min
    assert _power_at(memo, 45, "0.0") == "Last hour 2 kW"    # 3.0 for 30 of 45 min
    assert mean(45) == 2.0
    assert _power_at(memo, 60, "0.0") == "Last hour 2 kW"    # 30 of 60: 1.5, rounds up
    assert mean(60) == 1.5
    assert _power_at(memo, 75, "0.0") is None                # 15 of the last 60: 0.75, under the floor
    assert mean(75) == 0.75


def test_power_mean_ignores_wobble():
    memo = HomeMemo()
    _power_at(memo, 0, "2.0")       # an hour at 2.0, then the meter wobbles each minute
    texts = {_power_at(memo, 60 + m, kw) for m, kw in [(0, "2.4"), (1, "1.7"), (2, "2.3"), (3, "1.6"), (4, "2.0")]}
    assert texts == {"Last hour 2 kW"}


def test_power_mean_subtracts_excluded_loads():
    memo = HomeMemo()
    assert _power_at(memo, 0, "9.0", exclude="7.0") == "Last hour 2 kW"
    assert _power_at(memo, 60, "2.0", exclude="0.0") == "Last hour 2 kW"


def test_power_mean_skips_gaps_and_hides_while_unavailable():
    memo = HomeMemo()
    _power_at(memo, 0, "2.0")
    assert _power_at(memo, 10, "unavailable") is None
    # The 20 minutes without a reading don't count: 2.0 for 10 min, then 3.0 for 10 min.
    _power_at(memo, 30, "3.0")
    assert _power_at(memo, 40, "3.0") == "Last hour 3 kW"
    assert _hour_mean(memo.power_samples, NOW + timedelta(minutes=40)) == 2.5


def test_power_samples_stay_within_the_hour():
    memo = HomeMemo()
    for m in range(0, 600, 5):
        _power_at(memo, m, "2.0" if m % 10 else "2.2")
    assert len(memo.power_samples) <= 14
    assert memo.power_samples[0][0] <= NOW + timedelta(minutes=595) - timedelta(hours=1)


def test_power_shows_whole_kw_with_the_threshold_in_tenths():
    shown = lambda kw, memo=None: _power_at(memo or HomeMemo(), 0, kw)
    assert shown("1.4") is None                       # under 1.5
    assert shown("1.5") == "Last hour 2 kW"
    assert shown("2.4") == "Last hour 2 kW"
    assert shown("2.5") == "Last hour 3 kW"
    assert shown("10.4") == "Last hour 10 kW"
    memo = HomeMemo()
    shown("1.6", memo)
    assert shown("1.3", memo) == "Last hour 1 kW"     # held by the hysteresis


def note(title, created):
    return {"title": title, "message": "", "created_at": created.isoformat()}


def test_safety_then_bold_then_grey_newest_first():
    o = opts(garage=GARAGE, plants=(PlantOpt("Fern", FERN),), printer=PrinterOpt(STATE, remaining_minutes=REMAIN),
             power=PowerOpt(HOUSE, (), 1.5))
    states = {DOOR: st(DOOR, "open", since=at(120)), FERN: moisture(FERN, 15),
              STATE: st(STATE, "printing", since=at(5)), REMAIN: st(REMAIN, "32"),
              HOUSE: st(HOUSE, "3", unit="kW")}
    memo = HomeMemo(thirsty={"Fern"}, plant_since={"Fern": at(60)})
    rows = card(states, o, memo, notifications=[note("Leak", at(10))])["rows"]
    assert [r["text"] for r in rows] == [
        "Garage open since 1:20", "Leak", "Fern needs water", "Last hour 3 kW", "Printing 3:50 pm"]


def test_vacuum_stuck_and_litter_fault_rank_with_the_garage():
    s = {"vacuum.ron": st("vacuum.ron", "error", since=at(180), attrs={"friendly_name": "Ron", "status": "Stuck"})}
    rows = card(s, opts(vacuum=VacuumOpt("vacuum.ron")), notifications=[note("Fresh", at(1))])["rows"]
    assert [r["text"] for r in rows] == ["Ron stuck", "Fresh"]
    LB = LitterBoxOpt("sensor.lr_status")
    s = {"sensor.lr_status": st("sensor.lr_status", "otf", since=at(180))}
    rows = card(s, opts(litter_box=LB), notifications=[note("Fresh", at(1))])["rows"]
    assert [r["text"] for r in rows] == ["Litter box stuck", "Fresh"]


YESTERDAY = datetime(2026, 11, 25, 12, 0, tzinfo=TZ)


def test_rows_from_before_noon_yesterday_are_swept():
    early = datetime(2026, 11, 25, 11, 0, tzinfo=TZ)
    LB = LitterBoxOpt("sensor.lr_status", pet_weight="sensor.lr_weight")
    o = opts(plants=(PlantOpt("Fern", FERN),), litter_box=LB)
    states = {FERN: moisture(FERN, 15), "sensor.lr_status": st("sensor.lr_status", "df1", since=early),
              "sensor.lr_weight": st("sensor.lr_weight", "10.5", since=early, unit="lb")}
    memo = HomeMemo(thirsty={"Fern"}, plant_since={"Fern": early})
    notes = [note("At cutoff", YESTERDAY), note("Before cutoff", YESTERDAY - timedelta(minutes=1))]
    rows = card(states, o, memo, notifications=notes)["rows"]
    assert [r["text"] for r in rows] == ["At cutoff"]


def test_safety_print_and_ev_survive_the_sweep():
    memo = HomeMemo(ev_key=("idle", False), ev_since=datetime(2026, 11, 23, 9, 0, tzinfo=TZ))
    o = opts(garage=GARAGE, printer=PrinterOpt(STATE, remaining_minutes=REMAIN), car=CAR)
    states = {DOOR: st(DOOR, "open", since=datetime(2026, 11, 20, 9, 0, tzinfo=TZ)),
              STATE: st(STATE, "printing", since=datetime(2026, 11, 24, 9, 0, tzinfo=TZ)),
              REMAIN: st(REMAIN, "32"), **ev_states()}
    rows = card(states, o, memo)["rows"]
    assert {r["text"] for r in rows} == {"Garage open since Fri 9:00", "EV 72%", "Printing 3:50\u202fpm"}


def test_cutoff_on_dst_change():
    now = datetime(2026, 11, 2, 8, 0, tzinfo=TZ)
    keep = datetime(2026, 11, 1, 12, 0, tzinfo=TZ)
    notes = [note("Kept", keep), note("Gone", keep - timedelta(minutes=1))]
    rows = home_card({}, opts(), now, TZ, HomeMemo(), notes)["rows"]
    assert [r["text"] for r in rows] == ["Kept"]


def test_unparseable_notification_is_not_swept():
    notes = [{"title": "Odd", "message": "", "created_at": "garbage"}]
    rows = card({FERN: moisture(FERN, 15)}, opts(plants=(PlantOpt("Fern", FERN),)), notifications=notes)["rows"]
    assert [r["text"] for r in rows] == ["Odd", "Fern needs water"]
    assert all(set(r) <= {"icon", "text", "strong", "hideWith"} for r in rows)

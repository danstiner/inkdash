import json
from datetime import UTC, datetime
from pathlib import Path

from fakeha import TOKEN, FakeHA
from faketodoist import FakeTodoist

from inkdash_bridge.__main__ import _once_live, main
from inkdash_bridge.options import load_options

FIXTURE = Path(__file__).parent / "fixtures" / "thanksgiving"
GOLDEN = Path(__file__).parent / "golden" / "thanksgiving.json"


def test_once_fixture_prints_golden(capsys):
    assert main(["once", "--fixture", str(FIXTURE)]) == 0
    assert json.loads(capsys.readouterr().out) == json.loads(GOLDEN.read_text())


def test_once_facts_prints_what_the_summary_model_gets(capsys):
    assert main(["once", "--fixture", str(FIXTURE), "--facts"]) == 0
    f = json.loads(capsys.readouterr().out)
    assert f["now"] == {"date": "Thursday 26 November", "time": "2:47\u202fpm"}
    assert f["house"]["active"][-1]["status"] == "Printing until 3:50\u202fpm"
    assert not any(k.startswith("_") for k in f)


def test_once_options_override(tmp_path, capsys):
    raw = json.loads((FIXTURE / "options.json").read_text())
    raw["lights"] = []
    path = tmp_path / "o.json"
    path.write_text(json.dumps(raw))
    assert main(["once", "--fixture", str(FIXTURE), "--options", str(path)]) == 0
    cards = json.loads(capsys.readouterr().out)["cards"]
    assert [c["type"] for c in cards] == ["climate", "car", "status"]


async def test_once_live_waits_for_first_publish():
    async with FakeHA() as ha, FakeTodoist() as todo:
        for s in json.loads((FIXTURE / "states.json").read_text()):
            ha.states[s["entity_id"]] = {"state": s["state"], "attributes": s["attributes"],
                                         "last_changed": 1_700_000_000.0}
        ha.responses[("calendar", "get_events")] = json.loads((FIXTURE / "calendar.json").read_text())
        ha.responses[("weather", "get_forecasts")] = {
            "weather.nws_home": {"forecast": json.loads((FIXTURE / "twice_daily.json").read_text())}}
        todo.pages = {None: {"results": [{"id": "1", "content": "Chill the cider", "due": None}],
                             "next_cursor": None}}
        opts = load_options(FIXTURE / "options.json")
        import inkdash_bridge.__main__ as m
        orig, orig_bridge = m.Todoist, m.Bridge
        m.Todoist = lambda token, query: orig(token, query, base=todo.base)
        # Pin the clock to the fixture's day, or the calendar misses "today".
        fixture_now = datetime(2026, 11, 26, 22, 47, tzinfo=UTC)
        m.Bridge = lambda *a, **kw: orig_bridge(*a, **{**kw, "clock": lambda: fixture_now})
        try:
            contract = await _once_live(opts, ha.url, TOKEN)
        finally:
            m.Todoist, m.Bridge = orig, orig_bridge
        assert contract["tasks"][0]["title"] == "Chill the cider"
        assert contract["calendar"]["today"][0]["title"] == "Thanksgiving"


async def test_once_live_facts():
    async with FakeHA() as ha:
        for s in json.loads((FIXTURE / "states.json").read_text()):
            ha.states[s["entity_id"]] = {"state": s["state"], "attributes": s["attributes"],
                                         "last_changed": 1_700_000_000.0}
        ha.responses[("calendar", "get_events")] = json.loads((FIXTURE / "calendar.json").read_text())
        ha.responses[("weather", "get_forecasts")] = {
            "weather.nws_home": {"forecast": json.loads((FIXTURE / "twice_daily.json").read_text())}}
        ha.entity_registry = [{"entity_id": "sensor.printer_print_status", "device_id": "d1"}]
        ha.device_registry = [{"id": "d1", "name": "Bambu Lab P1S", "name_by_user": None}]
        raw = json.loads((FIXTURE / "options.json").read_text())
        raw.pop("todoist_token", None)
        from inkdash_bridge.options import parse_options
        opts = parse_options(raw)
        import inkdash_bridge.__main__ as m
        orig_bridge = m.Bridge
        fixture_now = datetime(2026, 11, 26, 22, 47, tzinfo=UTC)
        m.Bridge = lambda *a, **kw: orig_bridge(*a, **{**kw, "clock": lambda: fixture_now})
        try:
            f = await _once_live(opts, ha.url, TOKEN, facts=True)
        finally:
            m.Bridge = orig_bridge
        assert f["now"] == {"date": "Thursday 26 November", "time": "2:47\u202fpm"}
        assert f["sun"]["sunset"] == "4:42\u202fpm"
        assert f["allDayEvents"] == [{"title": "Thanksgiving", "calendar": "Family"}]
        assert f["house"]["active"][-1] == {"device": "Bambu Lab P1S", "status": "Printing until 3:50\u202fpm"}

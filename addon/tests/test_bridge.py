"""Bridge runtime tests against FakeHA and a fake Todoist."""

import asyncio
import dataclasses
import json
import logging
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

import pytest
from faketodoist import FakeTodoist, _task
from fakeha import TOKEN, FakeHA
from test_cooking import recipe

from inkdash_bridge.bridge import Bridge, Intervals
from inkdash_bridge.cooking import Cooking
from inkdash_bridge.ha import HAClient
from inkdash_bridge.kitchen_timers import KITCHEN, KitchenTimers
from inkdash_bridge.options import ActionOpt, PlantOpt, load_options
from inkdash_bridge.photos import RecipePhotos
from inkdash_bridge.todoist import Todoist

FIXTURE = Path(__file__).parent / "fixtures" / "thanksgiving"
FAST = Intervals(calendar_s=3600, forecast_s=3600, todoist_s=3600, rebuild_s=3600,
                  home_hold_s=0)
CAL_IDS = ["calendar.family", "calendar.personal"]


def _seed(ha: FakeHA) -> None:
    for s in json.loads((FIXTURE / "states.json").read_text()):
        ha.states[s["entity_id"]] = {"state": s["state"], "attributes": s["attributes"],
                                     "last_changed": 1_700_000_000.0}
    ha.responses[("weather", "get_forecasts")] = None  # replaced per call below
    ha.responses[("calendar", "get_events")] = json.loads((FIXTURE / "calendar.json").read_text())


# The fixture's "now" (14:47 in Los Angeles on the 26th). The default clock is
# pinned to it so the fixture's calendar is "today" whatever the real date.
FIXTURE_NOW = datetime(2026, 11, 26, 22, 47, tzinfo=UTC)


class Harness:
    """A running Bridge plus an inbox of everything it published."""

    def __init__(self, ha, fake_todoist, intervals=FAST, clock=None, summary=None,
                 timer_lists=(), media_players=(), media_exclude=(), covers=None,
                 opts=None, cooking_dir=None, photos=None, tts_entity=None, memo_path=None):
        self.opts = dataclasses.replace(opts or load_options(FIXTURE / "options.json"),
                                        media_exclude=tuple(media_exclude))
        self.client = HAClient(ha.url, TOKEN, backoff=(30, 60))
        self.todoist = Todoist("tok", base=fake_todoist.base) if fake_todoist else None
        clock = clock or (lambda: FIXTURE_NOW)
        cooking = kitchen = None
        if cooking_dir is not None:
            cooking = Cooking(cooking_dir / "cooking.json", clock)
            kitchen = KitchenTimers(cooking_dir / "kitchen-timers.json", clock,
                                    lambda text: self.bridge.announce(text), lambda: self.bridge.rebuild())
        self.bridge = Bridge(self.opts, self.client, self.todoist,
                             calendar_ids=CAL_IDS, intervals=intervals,
                             timer_lists=timer_lists, media_players=media_players,
                             summary=summary(self.client) if summary else None,
                             covers=covers, clock=clock, cooking=cooking, kitchen=kitchen,
                             photos=photos, tts_entity=tts_entity, memo_path=memo_path)
        self.published: list[dict] = []
        self.bridge.subscribe(self.published.append)
        self.task: asyncio.Task | None = None

    async def __aenter__(self):
        self.task = asyncio.create_task(self.bridge.run())
        await self.wait(lambda: self.published)
        return self

    async def __aexit__(self, *exc):
        self.task.cancel()
        await asyncio.gather(self.task, return_exceptions=True)
        if self.todoist:
            await self.todoist.aclose()

    async def wait(self, predicate, timeout=5):
        async with asyncio.timeout(timeout):
            while not predicate():
                await asyncio.sleep(0.01)

    async def settle(self):
        """Let queued events and rebuilds run."""
        await asyncio.sleep(0.15)


@pytest.fixture
async def ha():
    async with FakeHA() as fake:
        _seed(fake)
        # forecasts come back per type via the real response shape
        fake.responses[("weather", "get_forecasts")] = {
            "weather.nws_home": {"forecast": json.loads((FIXTURE / "twice_daily.json").read_text())}}
        yield fake


@pytest.fixture
async def todo():
    async with FakeTodoist() as fake:
        fake.pages = {None: {"results": [_task("a", "Chill the cider"), _task("b", "Set the table")],
                             "next_cursor": None}}
        yield fake


async def test_first_publish_is_complete(ha, todo):
    async with Harness(ha, todo) as h:
        c = h.published[0]
        assert [t["title"] for t in c["tasks"]] == ["Chill the cider", "Set the table"]
        assert c["calendar"]["today"][0] == {"title": "Thanksgiving", "allDay": True}
        assert c["weather"]["condition"] == "rainy"
        assert len(h.published) == 1


def _home_rows(c):
    return next(x for x in c["cards"] if x["type"] == "status")["rows"]


async def test_bridge_shows_and_clears_notifications(ha, todo):
    await ha.add_notification("n1", "Lock battery low", "", "2026-11-26T20:00:00+00:00")
    async with Harness(ha, todo) as h:
        await h.wait(lambda: _home_rows(h.published[-1])[:1] == [
            {"icon": "alert", "text": "Lock battery low", "strong": True}])
        await ha.dismiss_notification("n1")
        await h.wait(lambda: all(r["icon"] != "alert" for r in _home_rows(h.published[-1])))


def _held(**kw):
    return dataclasses.replace(FAST, home_hold_s=300, activity_poll_s=0.05, **kw)


def _has_alert(c):
    return any(r["icon"] == "alert" for r in _home_rows(c))


async def test_home_change_waits_for_the_mark(ha, todo):
    from datetime import timedelta
    now = [FIXTURE_NOW]
    async with Harness(ha, todo, _held(), clock=lambda: now[0]) as h:
        await ha.add_notification("n1", "Lock battery low", "", "2026-11-26T22:46:00+00:00")
        await h.settle()
        assert len(h.published) == 1
        assert _has_alert(h.bridge.contract)
        now[0] = FIXTURE_NOW + timedelta(minutes=3)
        await h.wait(lambda: _has_alert(h.published[-1]))
        assert len(h.published) == 2


async def test_other_change_carries_the_home_change(ha, todo):
    now = [FIXTURE_NOW]
    async with Harness(ha, todo, _held(), clock=lambda: now[0]) as h:
        await ha.add_notification("n1", "Lock battery low", "", "2026-11-26T22:46:00+00:00")
        await h.settle()
        assert len(h.published) == 1
        await ha.set_state("light.porch", "on")
        await h.wait(lambda: len(h.published) == 2)
        lights = next(c for c in h.published[1]["cards"] if c["type"] == "actions")
        assert lights["buttons"][2]["on"] is True
        assert _has_alert(h.published[1])
        assert h.bridge._home_mark is None and h.bridge._home_task is None


async def test_home_change_undone_before_the_mark_publishes_nothing(ha, todo):
    from datetime import timedelta
    now = [FIXTURE_NOW]
    async with Harness(ha, todo, _held(), clock=lambda: now[0]) as h:
        await ha.add_notification("n1", "Lock battery low", "", "2026-11-26T22:46:00+00:00")
        await h.settle()
        await ha.dismiss_notification("n1")
        await h.settle()
        now[0] = FIXTURE_NOW + timedelta(minutes=3)
        await h.settle()
        assert len(h.published) == 1
        assert h.bridge._home_task is None


async def test_first_publish_is_not_held(ha, todo):
    async with Harness(ha, todo, _held()) as h:
        assert len(h.published) == 1


async def test_subscribes_and_reads_config(ha, todo):
    async with Harness(ha, todo) as h:
        assert ha.subscribe_count == 1
        kinds = [(c["domain"], c["service"]) for c in ha.calls]
        assert ("calendar", "get_events") in kinds
        types = sorted(c["service_data"]["type"] for c in ha.calls if c["domain"] == "weather")
        assert types == ["hourly", "twice_daily"]
        cal = next(c for c in ha.calls if c["domain"] == "calendar")
        assert cal["target"] == {"entity_id": CAL_IDS}


async def test_bridge_publishes_on_light_change(ha, todo):
    async with Harness(ha, todo) as h:
        await ha.set_state("light.porch", "on")
        await h.wait(lambda: len(h.published) == 2)
        await h.settle()
        assert len(h.published) == 2
        lights = next(c for c in h.published[1]["cards"] if c["type"] == "actions")
        assert lights["buttons"][2]["on"] is True


async def test_bridge_ignores_invisible_change(ha, todo):
    ha.states["sensor.emporia_vue_power_minute_average"]["state"] = "7710"  # 0.41 kW net
    async with Harness(ha, todo) as h:
        before = h.bridge.contract
        await ha.set_state("sensor.emporia_vue_power_minute_average", "7730")  # 0.43 kW
        # rebuild_s is an hour, so a new contract object means the change was received and rebuilt
        await h.wait(lambda: h.bridge.contract is not before)
        assert h.client.states["sensor.emporia_vue_power_minute_average"].state == "7730"
        assert len(h.published) == 1


async def test_no_rebuild_while_disconnected(ha, todo):
    async with Harness(ha, todo) as h:
        await ha.drop()
        await h.wait(lambda: not h.client.connected.is_set())
        before = h.bridge.contract
        h.bridge.rebuild()
        assert h.bridge.contract is before
        assert len(h.published) == 1


async def test_todoist_failure_keeps_last_tasks(ha, todo, caplog):
    caplog.set_level(logging.INFO)
    async with Harness(ha, todo) as h:
        todo.status = 500
        await h.bridge.refresh_todoist()
        await h.bridge.refresh_todoist()
        assert [t["title"] for t in h.bridge.contract["tasks"]] == ["Chill the cider", "Set the table"]
        failures = [r for r in caplog.records if r.levelno >= logging.WARNING and "odoist" in r.getMessage()]
        assert len(failures) == 1
        todo.status = 200
        todo.pages = {None: {"results": [_task("c", "New")], "next_cursor": None}}
        await h.bridge.refresh_todoist()
        assert [t["title"] for t in h.bridge.contract["tasks"]] == ["New"]
        assert any("recovered" in r.getMessage() for r in caplog.records)
        assert len(h.published) == 2
        assert "tok" not in caplog.text.replace("Todoist", "")


async def test_calendar_refetch_on_entity_change(ha, todo):
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 3600, calendar_min_gap_s=0)) as h:
        count = lambda: sum(1 for c in ha.calls if c["domain"] == "calendar")  # noqa: E731
        assert count() == 1
        ha.responses[("calendar", "get_events")] = {
            "calendar.family": {"events": [{"start": "2026-11-26", "end": "2026-11-27", "summary": "Parade"}]},
            "calendar.personal": {"events": []}}
        await ha.set_state("calendar.family", "on")
        await h.wait(lambda: count() == 2)
        await h.wait(lambda: len(h.published) == 2)
        assert h.published[1]["calendar"]["today"] == [{"title": "Parade", "allDay": True}]


async def test_forecast_refetch_on_weather_change(ha, todo):
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 3600, forecast_min_gap_s=0)) as h:
        count = lambda: sum(1 for c in ha.calls if c["domain"] == "weather")  # noqa: E731
        assert count() == 2
        await ha.set_state("weather.nws_home", "cloudy", {"temperature": 50})
        await h.wait(lambda: count() == 4)
        await h.wait(lambda: len(h.published) == 2)
        assert h.published[1]["weather"]["condition"] == "cloudy"


async def test_calendar_failure_keeps_last_value(ha, todo, caplog):
    caplog.set_level(logging.INFO)
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 3600, calendar_min_gap_s=0)) as h:
        ha.errors[("calendar", "get_events")] = {"code": "home_assistant_error", "message": "boom"}
        await ha.set_state("calendar.family", "on")
        await h.wait(lambda: any("calendar fetch failed" in r.getMessage() for r in caplog.records))
        assert sum(1 for c in ha.calls if c["domain"] == "calendar") == 2
        assert h.bridge.contract["calendar"]["today"][0]["title"] == "Thanksgiving"
        assert len(h.published) == 1


async def test_calendar_left_out_of_the_response_keeps_its_events(ha, todo, caplog):
    # A calendar whose integration is down (say Google's sign-in has lapsed) is unavailable:
    # Home Assistant leaves it out of the response and reports no error.
    caplog.set_level(logging.INFO)
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 3600, calendar_min_gap_s=0)) as h:
        before = h.bridge.contract["calendar"]["today"]
        assert before
        count = lambda: sum(1 for c in ha.calls if c["domain"] == "calendar")  # noqa: E731
        ha.responses[("calendar", "get_events")] = {}
        await ha.set_state("calendar.family", "unavailable")
        await h.wait(lambda: any("calendar fetch failed" in r.getMessage() for r in caplog.records))
        assert "calendar.family" in caplog.text
        assert h.bridge.contract["calendar"]["today"] == before
        assert h.bridge.contract["calendar"]["stale"] is True
        assert "stale" not in h.published[0]["calendar"]

        # One calendar back: its new events show, the other's stay.
        ha.responses[("calendar", "get_events")] = {
            "calendar.family": {"events": [{"start": "2026-11-26", "end": "2026-11-27", "summary": "Parade"}]}}
        await ha.set_state("calendar.family", "on")
        await h.wait(lambda: count() == 3)
        assert h.bridge._calendar["calendar.family"]["events"][0]["summary"] == "Parade"
        assert "calendar.personal" in h.bridge._calendar
        assert not any("calendar recovered" in r.getMessage() for r in caplog.records)

        # Both back: the mark goes.
        ha.responses[("calendar", "get_events")] = {"calendar.family": {"events": []}, "calendar.personal": {"events": []}}
        await ha.set_state("calendar.family", "off")
        await h.wait(lambda: count() == 4)
        await h.wait(lambda: "stale" not in h.bridge.contract["calendar"])
        assert h.bridge.contract["calendar"]["today"] == []


async def test_weather_refetch_is_throttled(ha, todo):
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 3600, forecast_min_gap_s=0.3)) as h:
        count = lambda: sum(1 for c in ha.calls if c["domain"] == "weather")  # noqa: E731
        assert count() == 2
        for t in range(50, 55):
            await ha.set_state("weather.nws_home", "rainy", {"temperature": t})
        await h.wait(lambda: count() == 4)
        await asyncio.sleep(0.6)
        assert count() == 4


async def test_refetch_at_local_midnight(ha, todo):
    from datetime import UTC, date, datetime, timedelta
    now = [datetime(2026, 11, 27, 7, 59, 50, tzinfo=UTC)]  # 23:59:50 on the 26th, Los Angeles
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 0.05), clock=lambda: now[0]) as h:
        weather = lambda: sum(1 for c in ha.calls if c["domain"] == "weather")  # noqa: E731
        starts = lambda: [c["service_data"]["start_date_time"] for c in ha.calls  # noqa: E731
                          if c["domain"] == "calendar"]
        assert starts() == ["2026-11-26T00:00:00-08:00"] and weather() == 2
        now[0] = datetime(2026, 11, 27, 8, 0, 10, tzinfo=UTC)
        await h.wait(lambda: len(starts()) == 2)
        assert starts()[1] == "2026-11-27T00:00:00-08:00"
        await h.wait(lambda: weather() == 4)
        await h.wait(lambda: h.bridge.contract["snapshot"]["date"] == "2026-11-27")


async def test_set_summary_publishes(ha, todo):
    async with Harness(ha, todo) as h:
        h.bridge.set_summary("A wet day.")
        await h.wait(lambda: len(h.published) == 2)
        assert h.published[1]["summary"] == "A wet day."


async def test_periodic_rebuild_without_visible_change(ha, todo):
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 0.05)) as h:
        first = h.bridge.contract
        await h.wait(lambda: h.bridge.contract is not first)
        assert len(h.published) == 1


async def test_build_failure_keeps_last_contract(ha, todo, monkeypatch, caplog):
    import inkdash_bridge.bridge as mod
    async with Harness(ha, todo) as h:
        before = h.bridge.contract

        def boom(*a, **k):
            raise RuntimeError("bad build")

        monkeypatch.setattr(mod, "build_contract", boom)
        h.bridge.rebuild()
        h.bridge.rebuild()
        assert h.bridge.contract is before
        assert sum("bad build" in r.getMessage() or r.exc_info is not None for r in caplog.records) == 1


async def test_summary_written_after_rebuild_then_blank_after_midnight(ha, todo, tmp_path):
    from datetime import UTC, date, datetime, timedelta
    from inkdash_bridge.options import SummaryOpt
    from inkdash_bridge.summary import SummaryRunner
    from inkdash_bridge.textfit import TextFit
    ha.responses[("ai_task", "generate_data")] = {"data": "A calm Thursday.", "conversation_id": "c"}
    now = [datetime(2026, 11, 26, 18, 0, tzinfo=UTC)]  # 10:00 in Los Angeles, after 05:30
    def runner(client):
        return SummaryRunner(client, SummaryOpt(models=("ai_task.x",), timeout_s=2), TextFit(),
                             tmp_path / "log.jsonl", clock=lambda: now[0])
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 0.05), clock=lambda: now[0],
                       summary=runner) as h:
        await h.wait(lambda: h.bridge.contract["summary"] == "A calm Thursday.")
        assert len([c for c in ha.calls if c["domain"] == "ai_task"]) == 1
        now[0] = datetime(2026, 11, 27, 8, 0, 10, tzinfo=UTC)  # just past midnight, before 05:30
        await h.wait(lambda: h.bridge.contract["snapshot"]["date"] == "2026-11-27")
        await h.wait(lambda: h.bridge.contract["summary"] == "")
        assert len([c for c in ha.calls if c["domain"] == "ai_task"]) == 1
        now[0] = datetime(2026, 11, 27, 13, 31, tzinfo=UTC)  # 05:31
        await h.wait(lambda: h.bridge.contract["summary"] == "A calm Thursday.")
        assert len([c for c in ha.calls if c["domain"] == "ai_task"]) == 2


async def test_failed_write_keeps_summary_on_screen(ha, todo, tmp_path, monkeypatch):
    from datetime import UTC, date, datetime, timedelta
    from inkdash_bridge import summary as summary_mod
    from inkdash_bridge.options import SummaryOpt
    from inkdash_bridge.summary import SummaryRunner
    from inkdash_bridge.textfit import TextFit
    ha.responses[("ai_task", "generate_data")] = {"data": "A calm Thursday.", "conversation_id": "c"}
    now = [datetime(2026, 11, 26, 18, 0, tzinfo=UTC)]

    def runner(client):
        return SummaryRunner(client, SummaryOpt(models=("ai_task.x",), timeout_s=2, at=("05:30", "11:00")),
                             TextFit(), tmp_path / "log.jsonl", clock=lambda: now[0])
    async with Harness(ha, todo, Intervals(3600, 3600, 3600, 0.05), clock=lambda: now[0],
                       summary=runner) as h:
        await h.wait(lambda: h.bridge.contract["summary"] == "A calm Thursday.")
        monkeypatch.setattr(summary_mod, "rules_summary", lambda *a: 1 / 0)
        ha.errors[("ai_task", "generate_data")] = {"code": "x", "message": "down"}
        now[0] = datetime(2026, 11, 26, 19, 5, tzinfo=UTC)  # 11:05, past the 11:00 time
        await h.wait(lambda: sum(1 for c in ha.calls if c["domain"] == "ai_task") == 2)
        await h.settle()
        assert h.bridge.contract["summary"] == "A calm Thursday."


def _timer(tid, finishes, status="active"):
    return {"timer_id": tid, "name": "Pasta", "status": status, "created_duration": 600,
            "total_duration": 600, "created_at": FIXTURE_NOW.isoformat(), "finishes_at": finishes,
            "paused_remaining": None, "ended_at": None, "remaining": None}


async def test_bridge_shows_a_voice_timer_then_its_removal(ha, todo):
    from datetime import timedelta
    t = _timer("t1", (FIXTURE_NOW + timedelta(minutes=10)).isoformat())
    ha.timer_lists["timer_list.kitchen"] = [t]
    async with Harness(ha, todo, timer_lists=["timer_list.kitchen"]) as h:
        await h.wait(lambda: "activity" in h.bridge.contract)
        assert h.bridge.contract["activity"]["timers"][0]["id"] == "t1"
        assert h.bridge.timer_list_ids == ("timer_list.kitchen",)
        await ha.timer_change("timer_list.kitchen", "removed", t)
        await h.wait(lambda: "activity" not in h.bridge.contract)


async def test_bridge_shows_a_playing_player(ha, todo):
    await ha.set_state("media_player.living_room", "playing", {"media_title": "Song"})
    await ha.set_state("media_player.office", "playing", {"media_title": "Other"})
    async with Harness(ha, todo, media_players=["media_player.living_room"],
                       media_exclude=["media_player.office"]) as h:
        await h.wait(lambda: "activity" in h.bridge.contract)
        assert [m["entity"] for m in h.bridge.contract["activity"]["media"]] == ["media_player.living_room"]
        assert h.bridge.media_player_ids == ("media_player.living_room",)


async def test_paused_player_drops_off_after_15_minutes_without_other_events(ha, todo):
    from datetime import timedelta
    now = [FIXTURE_NOW]
    await ha.set_state("media_player.living_room", "paused", {"media_title": "Song"})
    ha.states["media_player.living_room"]["last_changed"] = FIXTURE_NOW.timestamp()
    iv = dataclasses.replace(FAST, activity_poll_s=0.05)
    async with Harness(ha, todo, iv, clock=lambda: now[0], media_players=["media_player.living_room"]) as h:
        await h.wait(lambda: "activity" in h.bridge.contract)
        now[0] = FIXTURE_NOW + timedelta(minutes=16)
        await h.wait(lambda: "activity" not in h.bridge.contract)


async def test_bridge_hands_the_cover_store_the_pictures_of_the_players(ha, todo):
    class Spy:
        def __init__(self):
            self.calls = []

        def set_current(self, pictures):
            self.calls.append(dict(pictures))

    spy = Spy()
    await ha.set_state("media_player.living_room", "playing",
                       {"media_title": "Song", "entity_picture": "/api/x?token=t"})
    await ha.set_state("media_player.kitchen", "playing", {"media_title": "No picture"})
    async with Harness(ha, todo, media_players=["media_player.living_room", "media_player.kitchen"],
                       covers=spy) as h:
        await h.wait(lambda: "activity" in h.bridge.contract)
        assert spy.calls[-1] == {"living_room": "/api/x?token=t"}


async def test_a_failing_cover_store_does_not_stop_publishing(ha, todo, caplog):
    class Broken:
        def set_current(self, pictures):
            raise OSError("disk gone")

    await ha.set_state("media_player.living_room", "playing",
                       {"media_title": "Song", "entity_picture": "/api/x?token=t"})
    with caplog.at_level(logging.ERROR):
        async with Harness(ha, todo, media_players=["media_player.living_room"], covers=Broken()) as h:
            await h.wait(lambda: "activity" in h.bridge.contract)
            await h.wait(lambda: any("activity" in c for c in h.published))
    assert len([r for r in caplog.records if r.levelno >= 40]) == 1
    assert "token=t" not in caplog.text


def _get_events_calls(ha):
    return [c for c in ha.calls if (c["domain"], c["service"]) == ("calendar", "get_events")]


async def test_todoist_calendar_is_not_fetched(ha, todo):
    ha.entity_registry = [
        {"entity_id": "calendar.family", "device_id": None, "platform": "google"},
        {"entity_id": "calendar.personal", "device_id": None, "platform": "todoist"},
    ]
    async with Harness(ha, todo) as h:
        calls = _get_events_calls(ha)
        assert [c["target"]["entity_id"] for c in calls] == [["calendar.family"]]
        assert h.bridge.contract["calendar"]["today"][0]["title"] == "Thanksgiving"


async def test_registry_failure_fetches_all_calendars(ha, todo):
    ha.registries_supported = False
    async with Harness(ha, todo) as h:
        assert [c["target"]["entity_id"] for c in _get_events_calls(ha)] == [CAL_IDS]


async def test_all_todoist_calendars_means_no_fetch(ha, todo):
    ha.entity_registry = [{"entity_id": c, "device_id": None, "platform": "todoist"} for c in CAL_IDS]
    async with Harness(ha, todo) as h:
        await h.bridge.refresh_calendar()
        assert _get_events_calls(ha) == []
        assert h.bridge.contract["calendar"]["today"] == []


# --- cooking -----------------------------------------------------------------

def _speaking(opts=None, speaker="media_player.kitchen_display"):
    return dataclasses.replace(opts or load_options(FIXTURE / "options.json"), timer_speaker=speaker)


async def test_kitchen_timers_in_activity(ha, todo, tmp_path):
    async with Harness(ha, todo, cooking_dir=tmp_path) as h:
        tid = h.bridge.kitchen.start("Step 2", 600, "r1:1")
        await h.wait(lambda: "activity" in h.bridge.contract)
        assert h.bridge.contract["activity"]["timers"] == [{
            "entity": KITCHEN, "id": tid, "name": "Step 2", "status": "active",
            "finishesAt": (FIXTURE_NOW + timedelta(minutes=10)).astimezone(ZoneInfo("America/Los_Angeles")).isoformat(),
            "remaining": None}]
        assert h.published[-1] is h.bridge.contract          # on_change published it


async def test_kitchen_timers_merge_with_home_assistant_timers(ha, todo, tmp_path):
    t = _timer("t1", (FIXTURE_NOW + timedelta(minutes=5)).isoformat())
    ha.timer_lists["timer_list.kitchen"] = [t]
    async with Harness(ha, todo, timer_lists=["timer_list.kitchen"], cooking_dir=tmp_path) as h:
        h.bridge.kitchen.start("Step 1", 600, "r1:0")
        await h.wait(lambda: len((h.bridge.contract.get("activity") or {}).get("timers", [])) == 2)
        assert [(x["entity"], x["name"]) for x in h.bridge.contract["activity"]["timers"]] == [
            ("timer_list.kitchen", "Pasta"), (KITCHEN, "Step 1")]


async def test_a_finished_kitchen_timer_is_announced_and_shown(ha, todo, tmp_path):
    async with Harness(ha, todo, cooking_dir=tmp_path, opts=_speaking(), tts_entity="tts.piper") as h:
        h.bridge.kitchen.start("Step 3", 0, "r1:2")
        await h.wait(lambda: any(c["domain"] == "tts" for c in ha.calls))
        await h.wait(lambda: h.bridge.contract["activity"]["timers"][0]["status"] == "finished")


async def test_announce_calls_tts_speak(ha, todo):
    async with Harness(ha, todo, opts=_speaking(), tts_entity="tts.piper") as h:
        await h.bridge.announce("Step 1 timer is done")
        call = ha.calls[-1]
        assert (call["domain"], call["service"]) == ("tts", "speak")
        assert call["service_data"] == {"media_player_entity_id": "media_player.kitchen_display",
                                        "message": "Step 1 timer is done"}
        assert call["target"] == {"entity_id": "tts.piper"}


@pytest.mark.parametrize("speaker,tts", [(None, "tts.piper"), ("media_player.kitchen_display", None)])
async def test_announce_without_speaker_is_silent(ha, todo, speaker, tts):
    async with Harness(ha, todo, opts=_speaking(speaker=speaker), tts_entity=tts) as h:
        await h.bridge.announce("Step 1 timer is done")
        assert not any(c["domain"] == "tts" for c in ha.calls)


async def test_announce_failure_is_logged_not_raised(ha, todo, caplog):
    ha.errors[("tts", "speak")] = {"code": "service_not_found", "message": "no tts"}
    async with Harness(ha, todo, opts=_speaking(), tts_entity="tts.piper") as h:
        with caplog.at_level(logging.WARNING):
            await h.bridge.announce("Step 1 timer is done")
        assert "announcing" in caplog.text


async def test_cooking_in_contract_and_expires(ha, todo, tmp_path):
    photos = RecipePhotos(tmp_path / "photos", "http://mealie:9001")
    async with Harness(ha, todo, cooking_dir=tmp_path, photos=photos) as h:
        assert "cooking" not in h.bridge.contract
        h.bridge.cooking.open(recipe("r1", image_rev="v1"))
        h.bridge.rebuild()
        piece = h.published[-1]["cooking"]
        assert piece["view"] == "recipe" and piece["canShop"] is False
        assert piece["recipe"]["photo"] == {"key": "r1", "rev": "v1"}
        assert piece == h.bridge.cooking.piece({"key": "r1", "rev": "v1"}, False)

        # A running timer from this recipe holds it open past the 12 hours...
        tid = h.bridge.kitchen.start("Step 1", 13 * 3600, "r1:0")
        h.bridge.cooking.last_touch = FIXTURE_NOW - timedelta(hours=12, minutes=1)
        h.bridge.rebuild()
        assert "cooking" in h.published[-1]
        # ...a timer from another recipe doesn't.
        h.bridge.kitchen.cancel(tid)
        h.bridge.kitchen.start("Step 1", 13 * 3600, "r2:0")
        h.bridge.rebuild()
        assert "cooking" not in h.published[-1]
        assert h.bridge.cooking.view is None


async def test_can_shop_follows_the_option(ha, todo, tmp_path):
    opts = dataclasses.replace(load_options(FIXTURE / "options.json"), shopping_list="todo.shopping")
    async with Harness(ha, todo, cooking_dir=tmp_path, opts=opts) as h:
        h.bridge.cooking.open(recipe(image_rev="v1"))
        h.bridge.rebuild()
        assert h.published[-1]["cooking"]["canShop"] is True
        assert h.published[-1]["cooking"]["recipe"]["photo"] is None        # no photo store


async def test_bridge_tells_the_photo_store_the_open_recipe(ha, todo, tmp_path):
    photos = RecipePhotos(tmp_path / "photos", "http://mealie:9001")
    async with Harness(ha, todo, cooking_dir=tmp_path, photos=photos) as h:
        h.bridge.cooking.open(recipe("r1"))
        h.bridge.rebuild()
        assert photos.current == ("r1", "r1", "v1")
        h.bridge.cooking.close()
        h.bridge.rebuild()
        assert photos.current is None


async def test_mealie_entry_discovered_at_startup_with_a_cook_button(ha, todo, tmp_path):
    ha.config_entries = [{"domain": "mealie", "entry_id": "e1", "state": "loaded"}]
    opts = dataclasses.replace(load_options(FIXTURE / "options.json"), actions=(ActionOpt("cook"),))
    async with Harness(ha, todo, opts=opts, cooking_dir=tmp_path) as h:
        assert h.bridge.mealie is not None and h.bridge.mealie.entry_id == "e1"


async def test_no_mealie_without_an_entry_or_a_cook_button(ha, todo, tmp_path):
    opts = dataclasses.replace(load_options(FIXTURE / "options.json"), actions=(ActionOpt("cook"),))
    async with Harness(ha, todo, opts=opts, cooking_dir=tmp_path) as h:
        assert h.bridge.mealie is None
    ha.config_entries = [{"domain": "mealie", "entry_id": "e1", "state": "loaded"}]
    async with Harness(ha, todo, cooking_dir=tmp_path) as h:      # the fixture has no Cook button
        assert h.bridge.mealie is None


async def test_today_is_the_house_date(ha, todo):
    # 05:00 UTC on the 27th is still the 26th in Los Angeles.
    async with Harness(ha, todo, clock=lambda: datetime(2026, 11, 27, 5, 0, tzinfo=UTC)) as h:
        assert h.bridge.today() == date(2026, 11, 26)


def _cook_opts():
    return dataclasses.replace(load_options(FIXTURE / "options.json"), actions=(ActionOpt("cook"),))


async def test_mealie_loaded_after_startup_is_found_on_a_cook_tap(ha, todo, tmp_path):
    ha.config_entries = [{"domain": "mealie", "entry_id": "e1", "state": "setup_retry"}]
    async with Harness(ha, todo, opts=_cook_opts(), cooking_dir=tmp_path,
                       intervals=dataclasses.replace(FAST, mealie_retry_s=0)) as h:
        assert h.bridge.mealie is None
        ha.config_entries[0]["state"] = "loaded"
        mealie = await h.bridge.ensure_mealie()
        assert mealie is h.bridge.mealie and mealie.entry_id == "e1"


async def test_looking_for_mealie_again_is_throttled(ha, todo, tmp_path):
    async with Harness(ha, todo, opts=_cook_opts(), cooking_dir=tmp_path,
                       intervals=dataclasses.replace(FAST, mealie_retry_s=0.3)) as h:
        assert h.bridge.mealie is None                        # looked at startup: none
        ha.config_entries = [{"domain": "mealie", "entry_id": "e1", "state": "loaded"}]
        assert await h.bridge.ensure_mealie() is None         # too soon to look again
        await asyncio.sleep(0.35)
        assert (await h.bridge.ensure_mealie()).entry_id == "e1"


async def test_no_look_for_mealie_without_a_cook_button(ha, todo, tmp_path, monkeypatch):
    from inkdash_bridge import bridge as bridge_mod
    looked = []

    async def spy(client):
        looked.append(client)
        return "e1"

    monkeypatch.setattr(bridge_mod, "find_entry", spy)
    async with Harness(ha, todo, cooking_dir=tmp_path) as h:
        assert await h.bridge.ensure_mealie() is None
    assert looked == []


async def test_a_failing_mealie_lookup_at_startup_does_not_stop_the_bridge(ha, todo, tmp_path,
                                                                           monkeypatch, caplog):
    from inkdash_bridge import bridge as bridge_mod

    async def broken(client):
        raise ConnectionResetError("gone")

    monkeypatch.setattr(bridge_mod, "find_entry", broken)
    with caplog.at_level(logging.WARNING):
        async with Harness(ha, todo, opts=_cook_opts(), cooking_dir=tmp_path) as h:
            await h.settle()
            assert not h.task.done() and h.bridge.mealie is None
    assert "looking up the Mealie integration failed: gone" in caplog.text


async def test_plant_since_survives_a_restart(ha, todo, tmp_path):
    _seed(ha)
    ha.states["sensor.fern_moisture"] = {"state": "10", "attributes": {"unit_of_measurement": "%"},
                                         "last_changed": 1_700_000_000.0}
    opts = dataclasses.replace(load_options(FIXTURE / "options.json"),
                               plants=(PlantOpt("Fern", "sensor.fern_moisture", 20),))
    path = tmp_path / "home-memo.json"
    async with Harness(ha, todo, opts=opts, memo_path=path) as first:
        assert "Fern" in first.bridge._memo.home.plant_since
        since = dict(first.bridge._memo.home.plant_since)
    second = Harness(ha, todo, opts=opts, memo_path=path)
    assert second.bridge._memo.home.plant_since == since

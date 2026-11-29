import asyncio
import json
from datetime import datetime, timedelta, timezone
from zoneinfo import ZoneInfo

from inkdash_bridge.kitchen_timers import KITCHEN, KitchenTimers
from inkdash_bridge.sources.activity import activity_piece

T0 = datetime(2026, 11, 28, 18, 0, tzinfo=timezone.utc)


class Env:
    def __init__(self, path):
        self.path = path
        self.now = T0
        self.said: list[str] = []
        self.changes = 0
        self.timers = None
        self.make()

    async def _announce(self, text):
        self.said.append(text)

    def _changed(self):
        self.changes += 1

    def make(self):
        self.timers = KitchenTimers(self.path, lambda: self.now, self._announce, self._changed, poll_s=0.005)
        return self.timers

    async def advance(self, **delta):
        self.now += timedelta(**delta)
        await asyncio.sleep(0.05)       # let the wake-up loop see the new time


async def running(env):
    task = asyncio.create_task(env.timers.run())
    await asyncio.sleep(0.02)
    return task


def test_start_and_view_shape(tmp_path):
    env = Env(tmp_path / "k.json")
    assert env.timers.start("Step 5", 300, "r:5") == "k1"
    assert env.timers.start("Step 6", 60, "r:6") == "k2"
    assert env.timers.view()["k1"] == {
        "timer_id": "k1", "name": "Step 5", "status": "active",
        "finishes_at": (T0 + timedelta(seconds=300)).isoformat(),
        "paused_remaining": None, "ended_at": None}


def test_same_key_twice_starts_nothing(tmp_path):
    env = Env(tmp_path / "k.json")
    assert env.timers.start("Step 5", 300, "r:5") == "k1"
    assert env.timers.start("Step 5", 300, "r:5") is None
    env.timers.pause("k1")
    assert env.timers.start("Step 5", 300, "r:5") is None
    assert list(env.timers.view()) == ["k1"]
    assert env.timers.running_keys() == {"r:5"}
    env.timers.cancel("k1")
    assert env.timers.running_keys() == set()
    assert env.timers.start("Step 5", 300, "r:5") == "k2"


def test_pause_resume_keeps_remaining(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("Step 5", 300, "r:5")
    env.now += timedelta(seconds=100)
    assert env.timers.pause("k1")
    view = env.timers.view()["k1"]
    assert view["status"] == "paused" and view["paused_remaining"] == 200
    assert view["finishes_at"] is None
    env.now += timedelta(seconds=1000)
    assert env.timers.resume("k1")
    view = env.timers.view()["k1"]
    assert view["status"] == "active" and view["paused_remaining"] is None
    assert view["finishes_at"] == (env.now + timedelta(seconds=200)).isoformat()
    assert not env.timers.resume("k1")
    assert not env.timers.pause("nope") and not env.timers.resume("nope")


async def test_finish_announces_once_and_changes(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("Step 5", 300, "r:5")
    task = await running(env)
    try:
        await env.advance(seconds=299)
        assert env.said == [] and env.changes == 1      # the start
        await env.advance(seconds=2)
        await env.advance(seconds=60)
        assert env.said == ["Step 5 timer is done"]
        assert env.changes == 2
        view = env.timers.view()["k1"]
        assert view["status"] == "finished"
        assert view["ended_at"] == (T0 + timedelta(seconds=300)).isoformat()
        assert env.timers.running_keys() == set()
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)


async def test_timer_started_while_waiting_is_noticed(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("Long", 3600, "r:1")
    task = await running(env)
    try:
        env.timers.start("Short", 10, "r:2")
        await env.advance(seconds=11)
        assert env.said == ["Short timer is done"]
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)


def test_dismiss_and_cancel(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("A", 10, "r:1")
    env.timers.start("B", 10, "r:2")
    assert env.timers.cancel("k1")
    assert list(env.timers.view()) == ["k2"]
    assert not env.timers.cancel("k1")
    env.now += timedelta(seconds=20)
    env.make()                                      # reload: B finished while down
    assert env.timers.view()["k2"]["status"] == "finished"
    assert env.timers.dismiss("k2")
    assert env.timers.view() == {}
    assert not env.timers.dismiss("k2") and not env.timers.dismiss("zzz")
    assert env.timers.start("C", 10, "r:3") == "k3"      # ids are not reused


async def test_finished_dropped_after_12h(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("A", 60, "r:1")
    task = await running(env)
    try:
        await env.advance(seconds=61)
        assert env.timers.view()["k1"]["status"] == "finished"
        await env.advance(hours=11, minutes=58)
        assert "k1" in env.timers.view()
        await env.advance(minutes=3)
        assert env.timers.view() == {}
        assert env.changes == 3                 # start, finish, drop
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)


def test_restart_restores_running(tmp_path):
    env = Env(tmp_path / "k.json")
    env.timers.start("A", 300, "r:1")
    env.timers.start("B", 300, "r:2")
    env.timers.pause("k2")
    before = env.timers.view()
    env.make()
    assert env.timers.view() == before
    assert env.timers.running_keys() == {"r:1", "r:2"}
    assert env.timers.start("C", 5, "r:3") == "k3"
    assert json.loads(env.path.read_text())["timers"]["k1"]["key"] == "r:1"
    assert not list(tmp_path.glob("*.tmp"))


def test_unreadable_file_starts_empty(tmp_path):
    path = tmp_path / "k.json"
    path.write_text("{nope")
    assert Env(path).timers.view() == {}


async def _restart_after(tmp_path, ago_s):
    env = Env(tmp_path / f"k{ago_s}.json")
    env.timers.start("Late", 60, "r:1")
    env.now += timedelta(seconds=60 + ago_s)
    env.make()
    task = await running(env)
    await asyncio.sleep(0.05)
    await env.timers.aclose()
    await asyncio.gather(task, return_exceptions=True)
    return env


async def test_restart_late_finish_announced_only_within_2_min(tmp_path):
    recent = await _restart_after(tmp_path, 60)
    assert recent.said == ["Late timer is done"]
    stale = await _restart_after(tmp_path, 300)
    assert stale.said == []
    for env in (recent, stale):
        view = env.timers.view()["k1"]
        assert view["status"] == "finished"
        assert view["ended_at"] == (T0 + timedelta(seconds=60)).isoformat()


def test_activity_reads_view(tmp_path):
    tz = ZoneInfo("America/Los_Angeles")
    env = Env(tmp_path / "k.json")
    env.timers.start("Step 5", 300, "r:5")
    env.timers.start("Step 6", 600, "r:6")
    env.timers.pause("k2")
    piece, _ = activity_piece({}, {KITCHEN: env.timers.view()}, [], T0, tz, {})
    assert KITCHEN == "inkdash.kitchen"
    rows = piece["timers"]
    assert [(r["entity"], r["id"], r["name"], r["status"]) for r in rows] == [
        ("inkdash.kitchen", "k1", "Step 5", "active"), ("inkdash.kitchen", "k2", "Step 6", "paused")]
    assert rows[1]["remaining"] == 600


def test_missing_directory_is_created(tmp_path):
    env = Env(tmp_path / "data" / "deeper" / "k.json")
    assert env.timers.start("A", 60, "r:1") == "k1"
    assert Env(env.path).timers.view()["k1"]["name"] == "A"


async def test_failing_save_does_not_stop_timers(tmp_path, monkeypatch, caplog):
    env = Env(tmp_path / "k.json")

    def full_disk(*args):
        raise OSError("disk full")

    monkeypatch.setattr("inkdash_bridge.kitchen_timers.os.replace", full_disk)
    assert env.timers.start("A", 60, "r:1") == "k1"
    assert env.changes == 1
    task = await running(env)
    try:
        await env.advance(seconds=61)
        assert env.said == ["A timer is done"]
        assert env.timers.view()["k1"]["status"] == "finished"
        assert "could not save" in caplog.text
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)


async def test_loop_survives_a_failing_iteration(tmp_path, monkeypatch):
    env = Env(tmp_path / "k.json")
    real = env.timers._soonest
    failures = []

    def flaky():
        if not failures:
            failures.append(1)
            raise RuntimeError("boom")
        return real()

    monkeypatch.setattr(env.timers, "_soonest", flaky)
    env.timers.start("A", 10, "r:1")
    task = await running(env)
    try:
        await env.advance(seconds=11)
        assert failures and env.said == ["A timer is done"]
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)


async def test_persistent_failure_does_not_starve_the_loop(tmp_path, monkeypatch):
    env = Env(tmp_path / "k.json")
    env.timers.start("A", 10, "r:1")        # leaves the wake event set

    def broken(*args, **kwargs):
        raise TypeError("state bug")

    monkeypatch.setattr(env.timers, "_settle", broken)
    ticks = 0

    async def counter():
        nonlocal ticks
        for _ in range(20):
            await asyncio.sleep(0)
            ticks += 1

    task = await running(env)
    try:
        await asyncio.wait_for(counter(), 1)
        assert ticks == 20
    finally:
        await env.timers.aclose()
        await asyncio.gather(task, return_exceptions=True)

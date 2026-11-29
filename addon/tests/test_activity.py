import pytest
from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

from inkdash_bridge.covers import picture_rev
from inkdash_bridge.model import EntityState
from inkdash_bridge.sources.activity import activity_piece

TZ = ZoneInfo("America/Los_Angeles")
NOW = datetime(2026, 11, 27, 18, 30, tzinfo=TZ)


def at(minutes: float) -> str:
    return (NOW + timedelta(minutes=minutes)).isoformat()


def timer(tid, status, name=None, finishes=None, ended=None, created=600, remaining=None):
    return {"timer_id": tid, "name": name, "status": status, "created_duration": created,
            "total_duration": created, "created_at": at(-1), "finishes_at": finishes,
            "paused_remaining": remaining, "ended_at": ended, "remaining": None}


def player(eid, state, since=NOW, **attrs):
    return EntityState(eid, state, attrs, since, since)


def states_of(*players):
    return {p.entity_id: p for p in players}


def test_nothing_active_is_none():
    assert activity_piece({}, {}, [], NOW, TZ, {}) == (None, None)


def test_running_and_paused_timers_soonest_first():
    lists = {"timer_list.k": {"a": timer("a", "active", "Pasta", finishes=at(+12)),
                              "b": timer("b", "paused", remaining=300),
                              "c": timer("c", "cancelled")}}
    piece, nxt = activity_piece({}, lists, [], NOW, TZ, {})
    assert [t["id"] for t in piece["timers"]] == ["b", "a"]
    assert piece["timers"][1] == {"entity": "timer_list.k", "id": "a", "name": "Pasta", "status": "active",
                                  "finishesAt": "2026-11-27T18:42:00-08:00", "remaining": None}
    assert piece["timers"][0]["remaining"] == 300 and piece["timers"][0]["name"] == "10 min"
    assert piece["timers"][0]["finishesAt"] is None
    assert piece["media"] == [] and nxt is None


def test_finished_oldest_first_and_dropped_after_12_hours():
    lists = {"timer_list.k": {
        "new": timer("new", "finished", "New", finishes=at(-120), ended=at(-120)),
        "newer": timer("newer", "finished", "Newer", finishes=at(-5), ended=at(-5)),
        "old": timer("old", "finished", finishes=at(-13 * 60), ended=at(-13 * 60)),
        "run": timer("run", "active", finishes=at(+1)),
    }}
    piece, nxt = activity_piece({}, lists, [], NOW, TZ, {})
    assert [t["id"] for t in piece["timers"]] == ["new", "newer", "run"]
    assert piece["timers"][1]["status"] == "finished"
    assert piece["timers"][1]["finishesAt"] == "2026-11-27T18:25:00-08:00"
    assert nxt == NOW + timedelta(hours=12, minutes=-120)


def test_finished_exactly_12_hours_ago_is_dropped():
    lists = {"timer_list.k": {"x": timer("x", "finished", ended=at(-12 * 60))}}
    assert activity_piece({}, lists, [], NOW, TZ, {}) == (None, None)


def test_finished_without_ended_at_uses_its_finish_time():
    lists = {"timer_list.k": {"x": timer("x", "finished", finishes=at(-3))}}
    piece, nxt = activity_piece({}, lists, [], NOW, TZ, {})
    assert piece["timers"][0]["finishesAt"] == "2026-11-27T18:27:00-08:00"
    assert nxt == NOW + timedelta(minutes=-3, hours=12)


def test_finished_without_ended_at_drops_after_12_hours_from_its_finish_time():
    lists = {"timer_list.k": {"x": timer("x", "finished", finishes=at(-12 * 60 - 1))}}
    assert activity_piece({}, lists, [], NOW, TZ, {}) == (None, None)


def test_finished_with_neither_time_is_kept():
    lists = {"timer_list.k": {"x": timer("x", "finished")}}
    piece, nxt = activity_piece({}, lists, [], NOW, TZ, {})
    assert piece["timers"][0]["finishesAt"] is None and nxt is None


def test_unnamed_short_timer_is_named_in_seconds():
    lists = {"timer_list.k": {"a": timer("a", "active", finishes=at(1), created=45),
                              "b": timer("b", "active", finishes=at(2), created="0:05:00"),
                              "c": timer("c", "active", finishes=at(3), created=90)}}
    piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
    assert [t["name"] for t in piece["timers"]] == ["45 sec", "5 min", "2 min"]


def test_paused_remaining_as_clock_string():
    lists = {"timer_list.k": {"a": timer("a", "paused", remaining="0:01:30")}}
    piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
    assert piece["timers"][0]["remaining"] == 90


def test_utc_timestamps_come_out_in_house_time():
    utc = "2026-11-28T02:42:00Z"
    lists = {"timer_list.k": {"a": timer("a", "active", "P", finishes=utc)}}
    piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
    assert piece["timers"][0]["finishesAt"] == "2026-11-27T18:42:00-08:00"


def test_media_playing_and_recently_paused():
    states = states_of(
        player("media_player.a", "playing", NOW - timedelta(minutes=2)),
        player("media_player.b", "paused", NOW - timedelta(minutes=10)),
        player("media_player.c", "paused", NOW - timedelta(minutes=20)),
        player("media_player.d", "idle", NOW - timedelta(minutes=1)),
        player("media_player.e", "playing", NOW - timedelta(minutes=30)),
    )
    ids = ["media_player." + c for c in "abcde"] + ["media_player.gone"]
    piece, nxt = activity_piece(states, {}, ids, NOW, TZ, {})
    assert [m["entity"] for m in piece["media"]] == ["media_player.a", "media_player.b", "media_player.e"]
    assert nxt == NOW + timedelta(minutes=5)


def test_unwatched_players_are_ignored():
    states = states_of(player("media_player.a", "playing"))
    assert activity_piece(states, {}, [], NOW, TZ, {}) == (None, None)


def test_media_fields():
    pic = "/api/media_player_proxy/media_player.living_room?token=abc"
    states = states_of(
        player("media_player.living_room", "playing", friendly_name="Living Room", media_title="So What",
               media_artist="Miles Davis", entity_picture=pic, supported_features=32),
        player("media_player.kitchen", "playing", NOW - timedelta(minutes=1), supported_features=16 | 32),
        player("media_player.den", "playing", NOW - timedelta(minutes=2), friendly_name="Den"),
    )
    ids = ["media_player.living_room", "media_player.kitchen", "media_player.den"]
    piece, _ = activity_piece(states, {}, ids, NOW, TZ, {"media_player.living_room": "Living Room Sonos"})
    living, kitchen, den = piece["media"]
    assert living == {"entity": "media_player.living_room", "player": "Living Room Sonos",
                      "title": "So What", "artist": "Miles Davis", "state": "playing",
                      "cover": {"key": "living_room", "rev": picture_rev(pic)},
                      "canPrevious": False, "canNext": True, "canVolume": False}
    assert kitchen["player"] == "kitchen" and kitchen["cover"] is None
    assert kitchen["canPrevious"] and kitchen["canNext"] and kitchen["title"] is None
    assert den["player"] == "Den" and not den["canNext"]


def _named(entity, platforms, **attrs):
    states = states_of(player(entity, "playing", **attrs))
    piece, _ = activity_piece(states, {}, [entity], NOW, TZ, {entity: "Kitchen Echo"}, platforms)
    return piece["media"][0]["player"]


def test_spotify_player_is_named_by_its_device():
    eid = "media_player.spotify"
    assert _named(eid, {eid: "spotify"}, source="Kitchen speaker") == "Spotify \u00b7 Kitchen speaker"


def test_spotify_without_a_source_keeps_the_device_name():
    eid = "media_player.spotify"
    assert _named(eid, {eid: "spotify"}) == "Kitchen Echo"
    assert _named(eid, {eid: "spotify"}, source="") == "Kitchen Echo"
    assert _named(eid, {eid: "spotify"}, source=3) == "Kitchen Echo"


def test_other_platform_with_a_source_keeps_the_device_name():
    eid = "media_player.tv"
    assert _named(eid, {eid: "cast"}, source="HDMI 1") == "Kitchen Echo"
    assert _named(eid, {}, source="HDMI 1") == "Kitchen Echo"


def test_next_change_is_the_soonest_of_both():
    states = states_of(player("media_player.b", "paused", NOW - timedelta(minutes=10)))
    lists = {"timer_list.k": {"x": timer("x", "finished", ended=at(-12 * 60 + 2))}}
    _, nxt = activity_piece(states, lists, ["media_player.b"], NOW, TZ, {})
    assert nxt == NOW + timedelta(minutes=2)


@pytest.mark.parametrize("seconds,words", [(30, "30 sec"), (600, "10 min"), (5400, "90 min"),
                                           (5460, "1 hr 31 min"), (7200, "2 hr"), (150, "3 min"),
                                           (59.6, "1 min"), (44.2, "45 sec")])
def test_unnamed_timer_is_named_by_its_length(seconds, words):
    lists = {"timer_list.k": {"a": timer("a", "active", finishes=at(5), created=seconds)}}
    piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
    assert piece["timers"][0]["name"] == words


def test_timers_ordered_by_completion_time():
    lists = {"timer_list.k": {
        "c": timer("c", "active", "C", finishes=at(30)),
        "d": timer("d", "paused", "D", remaining=300),
        "b": timer("b", "finished", "B", finishes=at(-2), ended=at(-2)),
        "a": timer("a", "finished", "A", finishes=at(-10), ended=at(-10)),
    }}
    piece, _ = activity_piece({}, lists, [], NOW, TZ, {})
    assert [t["name"] for t in piece["timers"]] == ["A", "B", "D", "C"]


@pytest.mark.parametrize("features,expected", [
    (4, True), (1024, True), (4 | 1024, True), (16 | 32, False), (None, False),
])
def test_can_volume_from_supported_features(features, expected):
    extra = {} if features is None else {"supported_features": features}
    states = states_of(player("media_player.a", "playing", **extra))
    piece, _ = activity_piece(states, {}, ["media_player.a"], NOW, TZ, {})
    assert piece["media"][0]["canVolume"] is expected

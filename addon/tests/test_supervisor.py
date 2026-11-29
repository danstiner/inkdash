import json
import logging

import inkdash_bridge.__main__ as m
from inkdash_bridge.__main__ import _live_bridge, main
from fakeha import TOKEN, FakeHA

OPTIONS = {"dashboard_token": "t", "weather": "weather.nope", "port": 8765}


def _capture(monkeypatch):
    seen = {}

    async def fake_serve_live(opts, ha_url, token, port, data_dir=None):
        seen.update(opts=opts, ha_url=ha_url, token=token, port=port, data_dir=data_dir)

    monkeypatch.setattr(m, "_serve_live", fake_serve_live)
    return seen


def test_supervisor_mode_missing_options(monkeypatch):
    monkeypatch.setenv("SUPERVISOR_TOKEN", "sup")
    monkeypatch.delenv("HA_TOKEN", raising=False)
    monkeypatch.setattr(m, "SUPERVISOR_OPTIONS", m.Path("/nonexistent"))
    assert main(["serve"]) == 2  # options file missing: clear error, not a crash


def test_supervisor_mode_uses_data(monkeypatch, tmp_path):
    seen = _capture(monkeypatch)
    opts = tmp_path / "options.json"
    opts.write_text(json.dumps(OPTIONS))
    monkeypatch.setenv("SUPERVISOR_TOKEN", "sup")
    monkeypatch.setattr(m, "SUPERVISOR_OPTIONS", opts)
    assert main(["serve"]) == 0
    assert seen["ha_url"] == "ws://supervisor/core/websocket"
    assert seen["token"] == "sup"
    assert str(seen["data_dir"]) == "/data"
    assert seen["port"] == 8765


def test_no_supervisor_no_source_is_an_error(monkeypatch, capsys):
    monkeypatch.delenv("SUPERVISOR_TOKEN", raising=False)
    assert main(["serve"]) == 2
    assert "--ha-url" in capsys.readouterr().err


def test_data_dir_option(monkeypatch, tmp_path):
    seen = _capture(monkeypatch)
    monkeypatch.setenv("HA_TOKEN", "t")
    opts = tmp_path / "options.json"
    opts.write_text(json.dumps(OPTIONS))
    assert main(["serve", "--ha-url", "http://h", "--options", str(opts), "--data-dir", "/x"]) == 0
    assert str(seen["data_dir"]) == "/x"


async def test_live_bridge_logs_hints(caplog):
    async with FakeHA() as ha:
        ha.states["weather.other"] = {"state": "sunny", "attributes": {}, "last_changed": 1.0}
        from inkdash_bridge.options import parse_options
        with caplog.at_level(logging.WARNING):
            await _live_bridge(parse_options(OPTIONS), ha.url, TOKEN)
    assert any("weather: weather.nope not found" in r.message and r.levelno == logging.WARNING
               for r in caplog.records)


def test_configure_logging_shows_info_and_quiets_aiohttp():
    import logging

    root = logging.getLogger()
    saved = (root.handlers[:], root.level)
    root.handlers.clear()   # basicConfig does nothing when a handler (pytest's) exists
    try:
        m.configure_logging()
        assert root.level == logging.INFO
        assert root.handlers and "%(levelname)s" in root.handlers[0].formatter._fmt
        for name in ("aiohttp.access", "aiohttp.server"):
            assert logging.getLogger(name).level == logging.WARNING
    finally:
        root.handlers[:] = saved[0]
        root.setLevel(saved[1])


async def test_live_bridge_retries_startup_fetch(monkeypatch, caplog):
    import pytest
    from inkdash_bridge.ha import HAError
    from inkdash_bridge.options import parse_options

    calls = []

    async def flaky(url, token, **kw):
        calls.append(1)
        if len(calls) < 3:
            raise OSError("not up yet")
        return []

    monkeypatch.setattr(m, "fetch_states", flaky)
    monkeypatch.setattr(m, "STARTUP_BACKOFF", (0.01, 0.02))
    with caplog.at_level(logging.WARNING):
        await _live_bridge(parse_options(OPTIONS | {"weather": "weather.x"}), "http://h", "t")
    assert len(calls) == 3
    assert len([r for r in caplog.records if "not up yet" in r.getMessage()]) == 2

    async def bad_token(url, token, **kw):
        raise HAError("auth_invalid")

    monkeypatch.setattr(m, "fetch_states", bad_token)
    with pytest.raises(HAError):
        await _live_bridge(parse_options(OPTIONS | {"weather": "weather.x"}), "http://h", "t")


def test_tts_entity_prefers_piper_else_the_first():
    def states(*ids):
        return [{"entity_id": i} for i in ids]

    assert m.tts_entity(states("tts.zed", "tts.piper", "media_player.x")) == "tts.piper"
    assert m.tts_entity(states("tts.zed", "tts.google_en", "light.a")) == "tts.google_en"
    assert m.tts_entity(states("light.a")) is None


async def test_live_bridge_keeps_cooking_and_kitchen_timers_in_the_data_dir(tmp_path):
    from inkdash_bridge.options import parse_options

    async with FakeHA() as ha:
        ha.states["tts.piper"] = {"state": "unknown", "attributes": {}, "last_changed": 1.0}
        bridge, _, _ = await _live_bridge(parse_options(OPTIONS | {"timer_speaker": "media_player.k"}),
                                          ha.url, TOKEN, cooking_dir=tmp_path)
    bridge.kitchen.start("Step 1", 60, "r:0")
    bridge.cooking.touch()
    assert (tmp_path / "kitchen-timers.json").exists() and (tmp_path / "cooking.json").exists()
    assert bridge._tts_entity == "tts.piper"
    assert bridge.mealie is None                          # found once Home Assistant is connected


async def test_live_bridge_without_a_data_dir_has_no_cooking():
    from inkdash_bridge.options import parse_options

    async with FakeHA() as ha:
        bridge, _, _ = await _live_bridge(parse_options(OPTIONS), ha.url, TOKEN)
    assert bridge.cooking is None and bridge.kitchen is None


async def test_live_bridge_warns_once_when_the_speaker_has_no_tts(caplog):
    from inkdash_bridge.options import parse_options

    def tts_warnings():
        return [r for r in caplog.records if r.levelno == logging.WARNING and "tts" in r.getMessage()]

    async with FakeHA() as ha:
        with caplog.at_level(logging.WARNING):
            await _live_bridge(parse_options(OPTIONS | {"timer_speaker": "media_player.k"}), ha.url, TOKEN)
        assert len(tts_warnings()) == 1
        caplog.clear()
        with caplog.at_level(logging.WARNING):
            await _live_bridge(parse_options(OPTIONS), ha.url, TOKEN)          # no speaker: nothing to say
        ha.states["tts.piper"] = {"state": "unknown", "attributes": {}, "last_changed": 1.0}
        with caplog.at_level(logging.WARNING):
            await _live_bridge(parse_options(OPTIONS | {"timer_speaker": "media_player.k"}), ha.url, TOKEN)
        assert tts_warnings() == []

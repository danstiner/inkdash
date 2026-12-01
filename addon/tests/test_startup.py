import logging

import pytest

import inkdash_bridge.__main__ as main_mod
from inkdash_bridge.ha import HAError


async def test_retry_log_names_an_error_without_text(monkeypatch, caplog):
    """A bare TimeoutError() used to log "not ready ()"."""
    failures = [TimeoutError(), HAError("not_ready")]

    async def fetch(url, token):
        if failures:
            raise failures.pop(0)
        return [{"entity_id": "sun.sun"}]

    async def no_sleep(_):
        pass

    monkeypatch.setattr(main_mod, "fetch_states", fetch)
    monkeypatch.setattr(main_mod.asyncio, "sleep", no_sleep)
    with caplog.at_level(logging.WARNING):
        assert await main_mod._fetch_states_retrying("http://ha", "t") == [{"entity_id": "sun.sun"}]
    lines = [r.getMessage() for r in caplog.records if "not ready" in r.getMessage()]
    assert lines[0].startswith("Home Assistant is not ready (TimeoutError); retrying")
    assert lines[1].startswith("Home Assistant is not ready (not_ready); retrying")


async def test_retry_stops_on_a_bad_token(monkeypatch):
    async def fetch(url, token):
        raise HAError("auth_invalid")

    monkeypatch.setattr(main_mod, "fetch_states", fetch)
    with pytest.raises(HAError):
        await main_mod._fetch_states_retrying("http://ha", "t")

"""Keeping the Home card's crossing times across restarts."""

import logging
from datetime import UTC, datetime

from inkdash_bridge.home_store import load_home_memo, save_home_memo
from inkdash_bridge.sources.home import HomeMemo

T1 = datetime(2026, 11, 26, 20, 0, tzinfo=UTC)
T2 = datetime(2026, 11, 26, 21, 30, tzinfo=UTC)


def test_round_trip(tmp_path):
    path = tmp_path / "home-memo.json"
    memo = HomeMemo(thirsty={"Fern"}, plant_since={"Fern": T1}, drawer_since=T2, litter_low_since=T1)
    save_home_memo(path, memo)
    loaded = HomeMemo()
    load_home_memo(path, loaded)
    assert loaded.thirsty == {"Fern"}
    assert loaded.plant_since == {"Fern": T1}
    assert loaded.drawer_since == T2
    assert loaded.litter_low_since == T1
    assert loaded.litter_low is True


def test_missing_file_starts_empty(tmp_path):
    memo = HomeMemo()
    load_home_memo(tmp_path / "home-memo.json", memo)
    assert memo == HomeMemo()


def test_corrupt_memo_file_starts_empty(tmp_path, caplog):
    path = tmp_path / "home-memo.json"
    path.write_text("{not json")
    memo = HomeMemo()
    with caplog.at_level(logging.WARNING):
        load_home_memo(path, memo)
    assert memo == HomeMemo()
    assert [r.levelno for r in caplog.records] == [logging.WARNING]

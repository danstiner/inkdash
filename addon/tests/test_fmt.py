from datetime import datetime, timezone

from inkdash_bridge.fmt import clock, clock_ampm, error_text, hhmm, round5, whole


def t(h, m, s=0):
    return datetime(2026, 11, 26, h, m, s, tzinfo=timezone.utc)


def test_hhmm():
    assert hhmm(t(15, 10)) == "15:10"


def test_clock():
    assert clock(t(15, 10)) == "3:10"
    assert clock(t(0, 5)) == "12:05"


def test_clock_ampm():
    assert clock_ampm(t(23, 40)) == "11:40\u202fpm"
    assert clock_ampm(t(9, 5)) == "9:05\u202fam"
    assert clock_ampm(t(12, 0)) == "12:00\u202fpm"


def test_round5():
    assert round5(t(23, 37, 29)) == t(23, 35)
    assert round5(t(23, 37, 30)) == t(23, 40)
    assert round5(t(23, 58)).tzinfo is timezone.utc
    r = round5(t(23, 58))
    assert (r.day, r.hour, r.minute) == (27, 0, 0)


def test_whole_rounds_half_up():
    assert whole(52.5) == 53
    assert whole(52.4) == 52
    assert whole(51.5) == 52
    assert whole(None) is None


def test_error_text_falls_back_to_the_type():
    assert error_text(TimeoutError()) == "TimeoutError"
    assert error_text(OSError("connection refused")) == "connection refused"

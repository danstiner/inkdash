from inkdash_bridge.textfit import TextFit

SAMPLE = "A slow, wet Thanksgiving. Showers ease by mid-afternoon; dinner at four."


def test_sample_wraps_to_two_lines():
    assert TextFit().lines(SAMPLE) == [
        "A slow, wet Thanksgiving. Showers ease by", "mid-afternoon; dinner at four."]


def test_check_ok():
    assert TextFit().check(SAMPLE) is None


def test_check_too_long():
    assert TextFit().check("x " * 60) == "longer than 100 characters"


def test_check_too_many_lines():
    assert TextFit(width=200).check(SAMPLE).startswith("wraps to")

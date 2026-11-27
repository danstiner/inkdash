from inkdash_bridge.textfit import TextFit

SAMPLE = "A slow, wet Thanksgiving. Showers ease by mid-afternoon; dinner at four."


def test_sample_wraps_to_two_lines():
    assert TextFit().lines(SAMPLE) == [
        "A slow, wet Thanksgiving. Showers ease by", "mid-afternoon; dinner at four."]


def test_check_ok():
    assert TextFit().check(SAMPLE) is None


def test_check_too_long():
    assert TextFit().check("x " * 80) == "longer than 150 characters"


def test_check_too_many_lines():
    assert TextFit(width=200).check(SAMPLE).startswith("wraps to")


def test_three_lines_fit_four_do_not():
    three = "Showers ease by mid-afternoon, then a clear, cold evening. Dinner at four; the garage is still open, so close it first."
    assert len(TextFit().lines(three)) == 3 and TextFit().check(three) is None
    assert TextFit(width=300).check(three).startswith("wraps to")

import pytest

from inkdash_bridge.durations import find_durations


@pytest.mark.parametrize(
    "text, expected",
    [
        ("about 8 minutes a batch", [("8 minutes", 480)]),
        ("cook for 1 minute.", [("1 minute", 60)]),
        ("until tender, 2½ to 3 hours.", [("2½ to 3 hours", 9000)]),
        ("simmer 8–10 minutes", [("8–10 minutes", 480)]),
        ("bake 1 1/2 hours", [("1 1/2 hours", 5400)]),
        ("cook 1-1/2 hours", [("1-1/2 hours", 5400)]),
        ("about 3/4 hour", [("3/4 hour", 2700)]),
        ("13/2 hours", [("13/2 hours", 23400)]),
        ("bake 1 ½ hours", [("1 ½ hours", 5400)]),
        ("bake 1½ hours", [("1½ hours", 5400)]),
        ("2 to 3 hours", [("2 to 3 hours", 7200)]),
        ("2-3 hours", [("2-3 hours", 7200)]),
        ("1 hour and 30 minutes", [("1 hour and 30 minutes", 5400)]),
        ("1 hr, 30 min", [("1 hr, 30 min", 5400)]),
        ("5 min and 10 min", [("5 min", 300), ("10 min", 600)]),
        ("8 minutes, 2 hours", [("8 minutes", 480), ("2 hours", 7200)]),
        ("1 hour and\n30 minutes", [("1 hour", 3600), ("30 minutes", 1800)]),
        (
            "rest 1 hr 30 min, then 45 seconds more",
            [("1 hr 30 min", 5400), ("45 seconds", 45)],
        ),
        ("1.5 hrs", [("1.5 hrs", 5400)]),
        ("steep 10 or 12 MIN", [("10 or 12 MIN", 600)]),
        ("whisk 30 secs", [("30 secs", 30)]),
        ("1 hour 30 minutes", [("1 hour 30 minutes", 5400)]),
        ("5 min 10 min", [("5 min", 300), ("10 min", 600)]),
        ("3 hours 5 minutes", [("3 hours 5 minutes", 11100)]),
        ("8 minutes\n10 minutes", [("8 minutes", 480), ("10 minutes", 600)]),
        ("about 1/2 hour", [("1/2 hour", 1800)]),
        ("1 hr30 min", [("1 hr30 min", 5400)]),
        (
            "Heat the oven to 325°F. Add 2 tbsp oil, 4 lb ribs (serves 4), see step 3.",
            [],
        ),
    ],
)
def test_find_durations(text, expected):
    assert [(text[d.start : d.end], d.seconds) for d in find_durations(text)] == expected

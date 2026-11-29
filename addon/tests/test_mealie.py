import logging
from datetime import date

import pytest

from inkdash_bridge import mealie
from inkdash_bridge.ha import HAError
from inkdash_bridge.mealie import (
    Mealie,
    RecipeSummary,
    categories_for,
    find_entry,
    format_meta,
)


def s(id, name, *cats):
    return RecipeSummary(id, name, tuple(cats))


def test_categories_none_gives_only_all_recipes():
    a, b = s("1", "banana bread"), s("2", "Apple pie")
    assert categories_for([a, b]) == [("All recipes", [b, a])]


def test_categories_empty_input():
    assert categories_for([]) == []


def test_categories_two_or_more_sorted_with_all_last():
    soup = s("1", "Soup", "Dinner")
    cake = s("2", "cake", "Dessert")
    bare = s("3", "Bare")
    both = s("4", "Apple", "Dinner", "Dessert")
    assert categories_for([soup, cake, bare, both]) == [
        ("Dessert", [both, cake]),
        ("Dinner", [both, soup]),
        ("All recipes", [both, bare, cake, soup]),
    ]


def test_categories_exactly_one_all_recipes_only_when_some_lack_one():
    a, b = s("1", "B", "Dinner"), s("2", "A", "Dinner")
    assert categories_for([a, b]) == [("Dinner", [b, a])]
    c = s("3", "C")
    assert categories_for([a, b, c]) == [("Dinner", [b, a]), ("All recipes", [b, a, c])]


@pytest.mark.parametrize(
    "servings,minutes,expected",
    [
        ("4", 210, "Serves 4 · 3 hr 30 min"),
        (None, 45, "45 min"),
        ("4", None, "Serves 4"),
        (None, 120, "2 hr"),
        (None, None, ""),
        ("", 0, ""),
        (None, 60, "1 hr"),
    ],
)
def test_format_meta(servings, minutes, expected):
    assert format_meta(servings, minutes) == expected


class StubHA:
    def __init__(self, response=None, error=None):
        self.calls = []
        self.response = response
        self.error = error

    async def call_service(self, domain, service, data=None, **kw):
        self.calls.append((domain, service, data, kw))
        if self.error:
            raise self.error
        return self.response


async def test_client_sends_service_calls(monkeypatch):
    ha = StubHA({"raw": 1})
    seen = []
    monkeypatch.setattr(mealie, "parse_recipes", lambda r: seen.append(("recipes", r)) or ["R"])
    monkeypatch.setattr(mealie, "parse_recipe", lambda r: seen.append(("recipe", r)) or "one")
    monkeypatch.setattr(mealie, "parse_mealplan", lambda r, d: seen.append(("plan", r, d)) or ["P"])
    m = Mealie(ha, "e1")
    assert await m.recipes() == ["R"]
    assert await m.recipe("abc") == "one"
    assert await m.planned(date(2026, 11, 28)) == ["P"]
    assert ha.calls == [
        ("mealie", "get_recipes", {"config_entry_id": "e1", "result_limit": 1000}, {"return_response": True}),
        ("mealie", "get_recipe", {"config_entry_id": "e1", "recipe_id": "abc"}, {"return_response": True}),
        (
            "mealie",
            "get_mealplan",
            {"config_entry_id": "e1", "start_date": "2026-11-28", "end_date": "2026-11-28"},
            {"return_response": True},
        ),
    ]
    assert seen == [
        ("recipes", {"raw": 1}),
        ("recipe", {"raw": 1}),
        ("plan", {"raw": 1}, date(2026, 11, 28)),
    ]


def test_parsers_are_stubs():
    for call in (
        lambda: mealie.parse_recipes({}),
        lambda: mealie.parse_recipe({}),
        lambda: mealie.parse_mealplan({}, date(2026, 11, 28)),
    ):
        with pytest.raises(NotImplementedError):
            call()


class EntriesHA:
    def __init__(self, entries=None, error=None):
        self.entries, self.error, self.domains = entries, error, []

    async def config_entries(self, domain):
        self.domains.append(domain)
        if self.error:
            raise self.error
        return self.entries


async def test_find_entry_first_loaded():
    ha = EntriesHA([
        {"entry_id": "a", "state": "setup_error"},
        {"entry_id": "b", "state": "loaded"},
        {"entry_id": "c", "state": "loaded"},
    ])
    assert await find_entry(ha) == "b"
    assert ha.domains == ["mealie"]


async def test_find_entry_none_loaded(caplog):
    with caplog.at_level(logging.WARNING):
        assert await find_entry(EntriesHA([{"entry_id": "a", "state": "not_loaded"}])) is None
        assert await find_entry(EntriesHA([])) is None
    assert len([r for r in caplog.records if r.levelno == logging.WARNING]) == 2


async def test_find_entry_command_error(caplog):
    with caplog.at_level(logging.WARNING):
        assert await find_entry(EntriesHA(error=HAError("boom"))) is None
    assert len(caplog.records) == 1

import json
import logging
from datetime import date
from pathlib import Path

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
        ("Serves 4", 210, "Serves 4 · 3 hr 30 min"),
        (None, 45, "45 min"),
        ("Serves 4", None, "Serves 4"),
        ("12 pretzels", 40, "12 pretzels · 40 min"),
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


FIXTURES = Path(__file__).parent / "fixtures" / "mealie"


def fixture(name):
    return json.loads((FIXTURES / name).read_text())["service_response"]


def recipe_with(**fields):
    base = {"recipe_id": "r1", "name": "R", "ingredients": [], "instructions": []}
    return {"recipe": {**base, **fields}}


def test_parse_recipes_fixture():
    raw = fixture("get_recipes.json")
    out = mealie.parse_recipes(raw)
    first = raw["recipes"]["items"][0]
    assert len(out) == 28
    assert (out[0].id, out[0].name) == (first["recipe_id"], first["name"])
    assert all(r.categories == () for r in out)
    groups = categories_for(out)
    assert [(n, len(rs)) for n, rs in groups] == [("All recipes", 28)]


def test_categories_fall_back_to_tags():
    raw = {"recipes": {"items": [
        {"recipe_id": "1", "name": "A", "categories": [{"name": "Dinner"}], "tags": [{"name": "x"}]},
        {"recipe_id": "2", "name": "B", "categories": [], "tags": [{"name": "Quick"}, "Easy"]},
        {"recipe_id": "3", "name": "C", "categories": ["Soup"], "tags": []},
        {"recipe_id": "", "name": "no id"},
        {"recipe_id": "5", "name": ""},
    ]}}
    out = mealie.parse_recipes(raw)
    assert [(r.id, r.categories) for r in out] == [
        ("1", ("Dinner",)),
        ("2", ("Quick", "Easy")),
        ("3", ("Soup",)),
    ]


def test_parse_recipe_fixture():
    r = mealie.parse_recipe(fixture("get_recipe.json"))
    assert r.name == "Tini's Famous Mac and Cheese"
    assert r.meta == ""
    assert r.image_rev is None
    assert len(r.ingredients) == 13
    assert (r.ingredients[0].quantity, r.ingredients[0].text) == ("1 lb.", "cavatappi pasta, cooked")
    assert (r.ingredients[1].quantity, r.ingredients[1].text) == ("16 ounces", "mozzarella cheese, grated")
    assert len(r.steps) == 9
    assert r.steps[1].text == "Cook cavatappi according to package instructions. Drain and set aside."


def test_parsed_ingredient_uses_quantity_unit_food():
    raw = recipe_with(ingredients=[
        {"title": "Sauce", "note": "", "display": ""},
        {"quantity": 1.5, "unit": {"name": "cup", "abbreviation": "c"}, "food": {"name": "flour"}, "note": "sifted"},
        {"quantity": 0.5, "unit": {"name": "teaspoon"}, "food": {"name": "salt"}, "note": ""},
        {"quantity": 2.0, "unit": None, "food": {"name": "eggs"}, "note": ""},
        {"quantity": 0.0, "unit": None, "food": {"name": "pepper"}, "note": None},
        {"quantity": 0.333, "unit": None, "food": {"name": "onion"}},
    ])
    got = [(i.id, i.quantity, i.text) for i in mealie.parse_recipe(raw).ingredients]
    assert got == [
        ("0", "1½ c", "flour, sifted"),
        ("1", "½ teaspoon", "salt"),
        ("2", "2", "eggs"),
        ("3", "", "pepper"),
        ("4", "⅓", "onion"),
    ]


@pytest.mark.parametrize(
    "display,quantity,text",
    [
        ("Salt and pepper to taste", "", "Salt and pepper to taste"),
        ("1 1/2 cups sugar", "1 1/2 cups", "sugar"),
        ("2-3 cloves garlic", "2-3 cloves", "garlic"),
        ("½ tsp. vanilla", "½ tsp.", "vanilla"),
        ("1.5 Tablespoons of butter", "1.5 Tablespoons", "butter"),
        ("3 large eggs", "3 large", "eggs"),
        ("2 carrots", "2", "carrots"),
        ("1 can of beans", "1 can", "beans"),
        ("1 ½ cups flour", "1 ½ cups", "flour"),
        ("1½ cups flour", "1½ cups", "flour"),
        ("1-1/2 cups flour", "1-1/2 cups", "flour"),
        ("2 - 3 cups stock", "2 - 3 cups", "stock"),
    ],
)
def test_ingredient_without_amount(display, quantity, text):
    raw = recipe_with(ingredients=[{"quantity": 0.0, "food": None, "unit": None, "note": display, "display": display}])
    (i,) = mealie.parse_recipe(raw).ingredients
    assert (i.quantity, i.text) == (quantity, text)


def test_unparsed_ingredient_text_fallbacks():
    raw = recipe_with(ingredients=[
        {"food": None, "note": "a pinch", "display": ""},
        {"food": None, "note": "", "display": "", "original_text": "zest"},
    ])
    got = [(i.quantity, i.text) for i in mealie.parse_recipe(raw).ingredients]
    assert got == [("", "a pinch"), ("", "zest")]


def test_meta_from_servings_and_seconds():
    raw = recipe_with(recipe_servings=4.0, total_time_seconds=5400, recipe_yield="ignored")
    assert mealie.parse_recipe(raw).meta == "Serves 4 · 1 hr 30 min"
    raw = recipe_with(recipe_servings=0.0, recipe_yield="loaves", recipe_yield_quantity=2.0, total_time_seconds=61)
    assert mealie.parse_recipe(raw).meta == "2 loaves · 2 min"
    raw = recipe_with(recipe_servings=0.0, recipe_yield="", recipe_yield_quantity=1.5)
    assert mealie.parse_recipe(raw).meta == "1.5"
    raw = recipe_with(recipe_servings=2.5, image="abcd")
    r = mealie.parse_recipe(raw)
    assert r.meta == "Serves 2.5" and r.image_rev == "abcd"


@pytest.mark.parametrize(
    "name,meta",
    [
        # Mealie v3 splits the yield: recipe_yield_quantity 12.0, recipe_yield "pretzels".
        ("Easy Homemade Soft Pretzels", "12 pretzels · 40 min"),
        ("Easy Banana Bread", "12 slices · 20 min"),
        ("Cornbread", "16 slices · 45 min"),
        # recipe_yield "servings" with no quantity says nothing.
        ("Banana Banana Bread Recipe (with Video)", "1 hr 15 min"),
        # Servings win over a yield ("about 1.25 cups each").
        ("Homemade Mac And Cheese Recipe", "Serves 4 · 25 min"),
        ("Pizza Sauce", "Serves 24 · 5 min"),
    ],
)
def test_meta_from_the_fixture_recipes(name, meta):
    (item,) = [i for i in fixture("get_recipes.json")["recipes"]["items"] if i["name"] == name]
    assert mealie.parse_recipe({"recipe": {**item, "ingredients": [], "instructions": []}}).meta == meta


def test_step_durations_found():
    raw = recipe_with(instructions=[
        {"title": "Prep", "text": ""},
        {"text": "Bake 25 minutes", "title": None},
    ])
    (step,) = mealie.parse_recipe(raw).steps
    assert step.text == "Bake 25 minutes"
    assert [d.seconds for d in step.durations] == [1500]


def test_mealplan_empty_fixture():
    assert mealie.parse_mealplan(fixture("get_mealplan.json"), date(2026, 11, 28)) == []


def test_mealplan_order_and_text_only_skipped():
    day = date(2026, 11, 28)

    def e(meal, rid, name, d="2026-11-28"):
        recipe = {"recipe_id": rid, "name": name} if rid else None
        return {"entry_type": meal, "mealplan_date": d, "title": "", "recipe": recipe}

    raw = {"mealplan": [
        e("dinner", "d", "Dinner dish"),
        e("snack", "n", "Snack"),
        e("side", "s", "Side"),
        e("lunch", None, "text only"),
        e("breakfast", "b", "Eggs"),
        e("lunch", "l", "Wrap", d="2026-11-29"),
        e("lunch", "l2", "Soup"),
    ]}
    got = [(p.id, p.name, p.meal) for p in mealie.parse_mealplan(raw, day)]
    assert got == [
        ("b", "Eggs", "breakfast"),
        ("l2", "Soup", "lunch"),
        ("d", "Dinner dish", "dinner"),
        ("s", "Side", "side"),
        ("n", "Snack", "snack"),
    ]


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

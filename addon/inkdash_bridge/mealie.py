"""Mealie recipes and meal plan, read through Home Assistant's Mealie integration actions."""

import logging
import re
from dataclasses import dataclass
from datetime import date
from typing import Any

from .durations import NUMBER, Duration, find_durations
from .ha import HAClient, HAError

log = logging.getLogger(__name__)

ALL_RECIPES = "All recipes"
RESULT_LIMIT = 1000


@dataclass(frozen=True)
class RecipeSummary:
    id: str
    name: str
    categories: tuple[str, ...]


@dataclass(frozen=True)
class Ingredient:
    id: str
    quantity: str
    text: str


@dataclass(frozen=True)
class Step:
    text: str
    durations: tuple[Duration, ...]


@dataclass(frozen=True)
class Recipe:
    id: str
    name: str
    meta: str
    image_rev: str | None
    ingredients: tuple[Ingredient, ...]
    steps: tuple[Step, ...]


@dataclass(frozen=True)
class PlanEntry:
    id: str
    name: str
    meal: str


def _by_name(recipes: list[RecipeSummary]) -> list[RecipeSummary]:
    return sorted(recipes, key=lambda r: r.name.casefold())


def categories_for(summaries: list[RecipeSummary]) -> list[tuple[str, list[RecipeSummary]]]:
    """Recipes grouped by category (names sorted, recipes A-Z).

    "All recipes" comes last when there are two or more categories, and stands alone when there
    are none. With exactly one category it is added only if some recipe has no category, since
    otherwise it would repeat that category."""
    groups: dict[str, list[RecipeSummary]] = {}
    for r in summaries:
        for c in r.categories:
            groups.setdefault(c, []).append(r)
    out = [(name, _by_name(groups[name])) for name in sorted(groups, key=str.casefold)]
    uncategorised = any(not r.categories for r in summaries)
    if summaries and (len(out) >= 2 or uncategorised):
        out.append((ALL_RECIPES, _by_name(summaries)))
    return out


def format_meta(servings: str | None, total_minutes: int | None) -> str:
    """`servings` is the whole phrase ("Serves 4", "12 pretzels"); the time follows it."""
    parts = []
    if servings:
        parts.append(servings)
    if total_minutes and total_minutes > 0:
        hours, mins = divmod(total_minutes, 60)
        parts.append(" ".join(p for p in (f"{hours} hr" if hours else "", f"{mins} min" if mins else "") if p))
    return " · ".join(parts)


_FRACTIONS = {0.5: "½", 0.25: "¼", 0.75: "¾", 1 / 3: "⅓", 2 / 3: "⅔"}
_MEAL_ORDER = ("breakfast", "lunch", "dinner", "side")

_NUM = NUMBER
_UNITS = (
    "cups?|tbsp|tablespoons?|tsp|teaspoons?|oz|ounces?|lbs?|pounds?|g|grams?|kg|ml|l|liters?"
    "|cloves?|cans?|sprigs?|pinch|dash|sticks?|slices?|packages?|large|medium|small"
)
_LEADING_AMOUNT = re.compile(
    rf"^(?P<amount>{_NUM}(?:\s*[-–]\s*{_NUM})?(?:\s*(?:{_UNITS})\b\.?)?)\s*(?:of\s+)?(?P<rest>.*)$",
    re.IGNORECASE | re.DOTALL,
)


def _names(entries: Any) -> tuple[str, ...]:
    out = []
    for e in entries or []:
        name = e.get("name") if isinstance(e, dict) else e
        if isinstance(name, str) and name.strip():
            out.append(name.strip())
    return tuple(out)


def parse_recipes(response: Any) -> list[RecipeSummary]:
    out = []
    for item in response["recipes"]["items"]:
        id, name = item.get("recipe_id"), item.get("name")
        if not id or not name:
            continue
        out.append(RecipeSummary(id, name, _names(item.get("categories")) or _names(item.get("tags"))))
    return out


def _count(n: float) -> str:
    return str(int(n)) if float(n).is_integer() else f"{n:g}"


def _servings_text(r: dict) -> str | None:
    """The meta's first part: "Serves 4" from the servings, else "12 pretzels" from Mealie's
    yield quantity and unit. A yield unit without a quantity ("servings") says nothing, so it
    is left out."""
    servings = r.get("recipe_servings") or 0
    if servings > 0:
        return f"Serves {_count(servings)}"
    quantity = r.get("recipe_yield_quantity") or 0
    if quantity > 0:
        return " ".join(p for p in (_count(quantity), (r.get("recipe_yield") or "").strip()) if p)
    return None


def _quantity(q: float) -> str:
    if not q or q <= 0:
        return ""
    whole = int(q)
    frac = q - whole
    if frac < 0.01:
        return str(whole)
    for value, glyph in _FRACTIONS.items():
        if abs(frac - value) < 0.01:
            return f"{whole or ''}{glyph}"
    return f"{q:g}"


def _ingredient(id: str, raw: dict) -> Ingredient | None:
    note = (raw.get("note") or "").strip()
    food = raw.get("food")
    if food and food.get("name"):
        unit = raw.get("unit") or {}
        unit_text = unit.get("abbreviation") or unit.get("name") or ""
        quantity = f"{_quantity(raw.get('quantity') or 0)} {unit_text}".strip()
        return Ingredient(id, quantity, food["name"] + (f", {note}" if note else ""))
    display = (raw.get("display") or "").strip() or note or (raw.get("original_text") or "").strip()
    if not display:
        return None
    m = _LEADING_AMOUNT.match(display)
    if m and m.group("rest").strip():
        return Ingredient(id, m.group("amount").strip(), m.group("rest").strip())
    return Ingredient(id, "", display)


def parse_recipe(response: Any) -> Recipe:
    r = response["recipe"]
    seconds = r.get("total_time_seconds") or 0
    minutes = -(-seconds // 60) if seconds > 0 else None
    ingredients: list[Ingredient] = []
    for raw in r.get("ingredients") or []:
        ing = _ingredient(str(len(ingredients)), raw)
        if ing:
            ingredients.append(ing)
    steps = tuple(
        Step(text, tuple(find_durations(text)))
        for text in ((i.get("text") or "").strip() for i in r.get("instructions") or [])
        if text
    )
    return Recipe(
        id=r["recipe_id"],
        name=r["name"],
        meta=format_meta(_servings_text(r), minutes),
        image_rev=r.get("image") or None,
        ingredients=tuple(ingredients),
        steps=steps,
    )


def _meal_rank(meal: str) -> int:
    return _MEAL_ORDER.index(meal) if meal in _MEAL_ORDER else len(_MEAL_ORDER)


def parse_mealplan(response: Any, day: date) -> list[PlanEntry]:
    iso = day.isoformat()
    out = []
    for e in response["mealplan"]:
        recipe = e.get("recipe")
        if e.get("mealplan_date") != iso or not recipe:
            continue
        if not recipe.get("recipe_id") or not recipe.get("name"):
            continue
        out.append(PlanEntry(recipe["recipe_id"], recipe["name"], e.get("entry_type") or ""))
    return sorted(out, key=lambda p: _meal_rank(p.meal))  # stable: keeps response order within a meal


class Mealie:
    def __init__(self, ha: HAClient, entry_id: str) -> None:
        self.ha = ha
        self.entry_id = entry_id

    async def _call(self, service: str, **fields: Any) -> Any:
        data = {"config_entry_id": self.entry_id, **fields}
        return await self.ha.call_service("mealie", service, data, return_response=True)

    async def recipes(self) -> list[RecipeSummary]:
        return parse_recipes(await self._call("get_recipes", result_limit=RESULT_LIMIT))

    async def recipe(self, id: str) -> Recipe:
        return parse_recipe(await self._call("get_recipe", recipe_id=id))

    async def planned(self, day: date) -> list[PlanEntry]:
        iso = day.isoformat()
        return parse_mealplan(await self._call("get_mealplan", start_date=iso, end_date=iso), day)


async def find_entry(ha: HAClient) -> str | None:
    """The first loaded Mealie config entry's id, or None (one warning) when there is none."""
    try:
        entries = await ha.config_entries("mealie")
    except HAError as e:
        log.warning("could not look up the Mealie integration: %s", e)
        return None
    for entry in entries:
        if entry.get("state") == "loaded":
            return entry["entry_id"]
    log.warning("no loaded Mealie integration in Home Assistant")
    return None

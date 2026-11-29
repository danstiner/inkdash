"""Mealie recipes and meal plan, read through Home Assistant's Mealie integration actions."""

import logging
from dataclasses import dataclass
from datetime import date
from typing import Any

from .durations import Duration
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
    parts = []
    if servings:
        parts.append(f"Serves {servings}")
    if total_minutes and total_minutes > 0:
        hours, mins = divmod(total_minutes, 60)
        parts.append(" ".join(p for p in (f"{hours} hr" if hours else "", f"{mins} min" if mins else "") if p))
    return " · ".join(parts)


def parse_recipes(response: Any) -> list[RecipeSummary]:
    raise NotImplementedError("needs Mealie fixtures")


def parse_recipe(response: Any) -> Recipe:
    raise NotImplementedError("needs Mealie fixtures")


def parse_mealplan(response: Any, day: date) -> list[PlanEntry]:
    raise NotImplementedError("needs Mealie fixtures")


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

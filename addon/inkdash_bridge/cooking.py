"""What the cooking view shows: the picker or an open recipe, what is crossed off, recent recipes."""
import json
import logging
import os
from collections.abc import Callable
from datetime import datetime, timedelta
from pathlib import Path

from .durations import Duration
from .mealie import Ingredient, PlanEntry, Recipe, RecipeSummary, Step, categories_for

log = logging.getLogger(__name__)

IDLE_LIMIT = timedelta(hours=12)
RESTORE_WINDOW = timedelta(hours=12)
RECENT_MAX = 10


class Cooking:
    """Cooking state kept in a JSON file at `path`, which the constructor loads."""

    def __init__(self, path: Path, clock: Callable[[], datetime]):
        self._path = path
        self._clock = clock
        self.view: str | None = None
        self.planned: list[PlanEntry] = []
        self.summaries: list[RecipeSummary] = []
        self.recipe: Recipe | None = None
        self.crossed: set[str] = set()
        self.recent: list[tuple[str, str]] = []
        self.last_closed: dict | None = None      # {"recipe_id", "crossed", "at"}
        self.last_touch: datetime = clock()
        self.load()

    # --- actions

    def _stash_closed(self) -> None:
        """Remember the open recipe's cross-offs, for open() to restore."""
        if self.view == "recipe" and self.recipe is not None:
            self.last_closed = {"recipe_id": self.recipe.id, "crossed": set(self.crossed),
                                "at": self._clock()}

    def show_picker(self, planned: list[PlanEntry], summaries: list[RecipeSummary]) -> None:
        self._stash_closed()
        self.view = "picker"
        self.planned = list(planned)
        self.summaries = list(summaries)
        self.recipe = None
        self.crossed = set()
        self.last_touch = self._clock()
        self.save()

    def open(self, recipe: Recipe) -> None:
        now = self._clock()
        last = self.last_closed
        if last and last["recipe_id"] == recipe.id and now - last["at"] < RESTORE_WINDOW:
            valid = {i.id for i in recipe.ingredients}
            self.crossed = set(last["crossed"]) & valid
        else:
            self.crossed = set()
        self.view = "recipe"
        self.recipe = recipe
        self.recent = [(recipe.id, recipe.name)] + [r for r in self.recent if r[0] != recipe.id]
        del self.recent[RECENT_MAX:]
        self.last_touch = now
        self.save()

    def close(self) -> None:
        self._stash_closed()
        self.view = None
        self.recipe = None
        self.crossed = set()
        self.planned = []
        self.summaries = []
        self.save()

    def cross(self, ingredient_id: str, crossed: bool) -> bool:
        if self.view != "recipe" or self.recipe is None \
                or ingredient_id not in {i.id for i in self.recipe.ingredients}:
            return False
        if crossed:
            self.crossed.add(ingredient_id)
        else:
            self.crossed.discard(ingredient_id)
        self.last_touch = self._clock()
        self.save()
        return True

    def touch(self) -> None:
        self.last_touch = self._clock()
        self.save()

    def expire(self, has_running_timers: bool) -> bool:
        if self.view is None or has_running_timers or self._clock() - self.last_touch < IDLE_LIMIT:
            return False
        self.close()
        return True

    # --- rendering

    def piece(self, photo: dict | None, can_shop: bool) -> dict | None:
        if self.view == "picker":
            return {
                "view": "picker",
                "planned": [{"id": p.id, "name": p.name, "meal": p.meal} for p in self.planned],
                "recent": [{"id": i, "name": n} for i, n in self.recent],
                "categories": [{"name": name, "recipes": [{"id": r.id, "name": r.name} for r in recipes]}
                               for name, recipes in categories_for(self.summaries)],
            }
        if self.view == "recipe" and self.recipe is not None:
            r = self.recipe
            return {
                "view": "recipe",
                "canShop": can_shop,
                "recipe": {
                    "id": r.id, "name": r.name, "meta": r.meta, "photo": photo,
                    "ingredients": [{"id": i.id, "quantity": i.quantity, "text": i.text,
                                     "crossed": i.id in self.crossed} for i in r.ingredients],
                    # Offsets in UTF-16 code units, as the app's strings count them.
                    "steps": [{"text": s.text,
                               "durations": [{"start": _utf16(s.text, d.start), "end": _utf16(s.text, d.end),
                                              "seconds": d.seconds} for d in s.durations]} for s in r.steps],
                },
            }
        return None

    # --- persistence

    def save(self) -> None:
        last = self.last_closed
        data = {
            "view": self.view,
            "planned": [vars(p) for p in self.planned],
            "summaries": [{"id": s.id, "name": s.name, "categories": list(s.categories)}
                          for s in self.summaries],
            "recipe": _recipe_to_json(self.recipe),
            "crossed": sorted(self.crossed),
            "recent": [list(r) for r in self.recent],
            "last_closed": None if last is None else {
                "recipe_id": last["recipe_id"], "crossed": sorted(last["crossed"]),
                "at": last["at"].isoformat()},
            "last_touch": self.last_touch.isoformat(),
        }
        temp = self._path.with_name(self._path.name + ".tmp")
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            temp.write_text(json.dumps(data))
            os.replace(temp, self._path)
        except OSError:
            # Best effort: the state stays in memory, it just won't survive a restart.
            log.warning("could not save cooking state to %s", self._path, exc_info=True)

    def load(self) -> None:
        try:
            d = json.loads(self._path.read_text())
            view = d["view"]
            if view not in (None, "picker", "recipe"):
                raise ValueError(view)
            planned = [PlanEntry(p["id"], p["name"], p["meal"]) for p in d["planned"]]
            summaries = [RecipeSummary(s["id"], s["name"], tuple(s["categories"])) for s in d["summaries"]]
            recipe = _recipe_from_json(d["recipe"])
            if view == "recipe" and recipe is None:
                raise ValueError("recipe view without a recipe")
            crossed = {str(c) for c in d["crossed"]}
            recent = [(str(i), str(n)) for i, n in d["recent"]][:RECENT_MAX]
            lc = d["last_closed"]
            last_closed = None if lc is None else {
                "recipe_id": str(lc["recipe_id"]), "crossed": {str(c) for c in lc["crossed"]},
                "at": _aware(lc["at"])}
            last_touch = _aware(d["last_touch"])
        except FileNotFoundError:
            return
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            log.warning("ignoring unreadable cooking file %s", self._path)
            return
        self.view, self.planned, self.summaries, self.recipe = view, planned, summaries, recipe
        self.crossed, self.recent, self.last_closed, self.last_touch = crossed, recent, last_closed, last_touch


def _utf16(text: str, index: int) -> int:
    """The code-point `index` into `text` as a UTF-16 offset."""
    return len(text[:index].encode("utf-16-le")) // 2


def _aware(text: str) -> datetime:
    """A saved time; one without a zone (a hand-edited file) can't be compared, so it is corrupt."""
    moment = datetime.fromisoformat(text)
    if moment.tzinfo is None:
        raise ValueError(f"no time zone: {text}")
    return moment


def _recipe_to_json(r: Recipe | None) -> dict | None:
    if r is None:
        return None
    return {
        "id": r.id, "name": r.name, "meta": r.meta, "image_rev": r.image_rev,
        "ingredients": [{"id": i.id, "quantity": i.quantity, "text": i.text} for i in r.ingredients],
        "steps": [{"text": s.text, "durations": [[d.start, d.end, d.seconds] for d in s.durations]}
                  for s in r.steps],
    }


def _recipe_from_json(d: dict | None) -> Recipe | None:
    if d is None:
        return None
    return Recipe(
        id=d["id"], name=d["name"], meta=d["meta"], image_rev=d["image_rev"],
        ingredients=tuple(Ingredient(i["id"], i["quantity"], i["text"]) for i in d["ingredients"]),
        steps=tuple(Step(s["text"], tuple(Duration(*x) for x in s["durations"])) for s in d["steps"]),
    )

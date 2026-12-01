import json
from datetime import datetime, timedelta, timezone

from inkdash_bridge.cooking import Cooking
from inkdash_bridge.durations import Duration
from inkdash_bridge.mealie import Ingredient, PlanEntry, Recipe, RecipeSummary, Step

T0 = datetime(2026, 11, 28, 18, 0, tzinfo=timezone.utc)
H = timedelta(hours=1)


class Env:
    def __init__(self, path):
        self.path = path
        self.now = T0
        self.cooking = Cooking(path, lambda: self.now)

    def reload(self):
        self.cooking = Cooking(self.path, lambda: self.now)
        return self.cooking


def recipe(rid="r1", name="Soup", meta="Serves 4", image_rev="v1", steps=None):
    return Recipe(rid, name, meta, image_rev,
                  (Ingredient("i1", "2", "onions"), Ingredient("i2", "", "salt")),
                  steps if steps is not None else (Step("Simmer 10 min.", (Duration(7, 13, 600),)),))


def test_closed_piece_is_none(tmp_path):
    assert Env(tmp_path / "c.json").cooking.piece(None, False) is None


def test_picker_piece_shape(tmp_path):
    c = Env(tmp_path / "c.json").cooking
    c.open(recipe("r9", "Old"))
    c.close()
    c.show_picker([PlanEntry("p1", "Pasta", "dinner")],
                  [RecipeSummary("a", "Apple", ("Dessert",)), RecipeSummary("b", "Bread", ("Baking",))])
    assert c.piece(None, True) == {
        "view": "picker",
        "planned": [{"id": "p1", "name": "Pasta", "meal": "dinner"}],
        "recent": [{"id": "r9", "name": "Old"}],
        "categories": [
            {"name": "Baking", "recipes": [{"id": "b", "name": "Bread"}]},
            {"name": "Dessert", "recipes": [{"id": "a", "name": "Apple"}]},
            {"name": "All recipes", "recipes": [{"id": "a", "name": "Apple"}, {"id": "b", "name": "Bread"}]},
        ],
    }


def test_recipe_piece_shape(tmp_path):
    c = Env(tmp_path / "c.json").cooking
    c.open(recipe())
    c.cross("i2", True)
    photo = {"key": "k", "rev": "v1"}
    assert c.piece(photo, True) == {
        "view": "recipe", "canShop": True,
        "recipe": {
            "id": "r1", "name": "Soup", "meta": "Serves 4", "photo": photo,
            "ingredients": [{"id": "i1", "quantity": "2", "text": "onions", "crossed": False},
                            {"id": "i2", "quantity": "", "text": "salt", "crossed": True}],
            "steps": [{"text": "Simmer 10 min.", "durations": [{"start": 7, "end": 13, "seconds": 600}]}],
        },
    }


def test_duration_offsets_are_utf16(tmp_path):
    from inkdash_bridge.durations import find_durations

    text = "🔥 Sear 8 minutes, then rest ½ hour."
    steps = (Step(text, tuple(find_durations(text))),)
    c = Env(tmp_path / "c.json").cooking
    c.open(recipe(steps=steps))
    (step,) = c.piece(None, False)["recipe"]["steps"]
    units = text.encode("utf-16-le")

    def utf16_slice(d):
        return units[2 * d["start"]: 2 * d["end"]].decode("utf-16-le")

    assert [utf16_slice(d) for d in step["durations"]] == ["8 minutes", "½ hour"]
    assert step["durations"][0]["start"] == text.index("8") + 1      # the emoji is two code units


def test_bare_recipe_piece(tmp_path):
    c = Env(tmp_path / "c.json").cooking
    c.open(recipe(meta="", image_rev=None, steps=(Step("Stir.", ()),)))
    p = c.piece(None, False)
    assert p["canShop"] is False
    assert p["recipe"]["meta"] == "" and p["recipe"]["photo"] is None
    assert p["recipe"]["steps"] == [{"text": "Stir.", "durations": []}]


def test_cross_unknown_id_refused(tmp_path):
    c = Env(tmp_path / "c.json").cooking
    assert c.cross("i1", True) is False          # nothing open
    c.open(recipe())
    assert c.cross("nope", True) is False
    assert c.crossed == set()
    assert c.cross("i1", True) is True
    assert c.cross("i1", False) is True
    assert c.crossed == set()


def test_recent_ten_newest_first_no_dupes(tmp_path):
    c = Env(tmp_path / "c.json").cooking
    for n in range(12):
        c.open(recipe(f"r{n}", f"R{n}"))
    c.open(recipe("r5", "R5"))
    ids = [i for i, _ in c.recent]
    assert len(ids) == 10 and ids[0] == "r5" and ids.count("r5") == 1
    assert ids[1:] == ["r11", "r10", "r9", "r8", "r7", "r6", "r4", "r3", "r2"]


def test_reopen_within_12h_restores_crossed(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.close()
    e.now += 11 * H
    e.cooking.open(recipe())
    assert e.cooking.crossed == {"i1"}


def test_reopen_after_12h_starts_fresh(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.close()
    e.now += 12 * H
    e.cooking.open(recipe())
    assert e.cooking.crossed == set()


def test_other_recipe_starts_fresh(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.close()
    e.cooking.open(recipe("r2", "Stew"))
    assert e.cooking.crossed == set()


def test_picker_from_recipe_keeps_crossed_for_reopen(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.show_picker([], [])
    assert e.cooking.view == "picker" and e.cooking.crossed == set()
    e.now += 11 * H
    e.cooking.open(recipe())
    assert e.cooking.crossed == {"i1"}


def test_picker_from_recipe_persists_last_closed(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.show_picker([], [])
    c = e.reload()
    c.open(recipe())
    assert c.crossed == {"i1"}


def test_picker_from_picker_leaves_last_closed(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.close()
    e.cooking.show_picker([], [])
    e.cooking.show_picker([], [])
    e.cooking.open(recipe())
    assert e.cooking.crossed == {"i1"}


def test_closing_picker_keeps_last_closed(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i1", True)
    e.cooking.close()
    e.cooking.show_picker([], [])
    e.cooking.close()
    e.cooking.open(recipe())
    assert e.cooking.crossed == {"i1"}


def test_expire_after_12h_idle_unless_timers(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    e.now += 12 * H - timedelta(seconds=1)
    assert e.cooking.expire(False) is False
    e.now += timedelta(seconds=1)
    assert e.cooking.expire(True) is False and e.cooking.view == "recipe"
    assert e.cooking.expire(False) is True and e.cooking.view is None
    assert e.cooking.expire(False) is False
    e.cooking.open(recipe())
    e.now += 11 * H
    e.cooking.touch()
    e.now += 11 * H
    assert e.cooking.expire(False) is False


def test_persist_and_load(tmp_path):
    e = Env(tmp_path / "sub" / "c.json")
    e.cooking.open(recipe())
    e.cooking.cross("i2", True)
    e.cooking.close()
    e.cooking.show_picker([PlanEntry("p1", "Pasta", "dinner")], [RecipeSummary("a", "Apple", ())])
    picker = e.cooking.piece(None, False)
    c = e.reload()
    assert c.piece(None, False) == picker and c.recent == [("r1", "Soup")]
    c.open(recipe())
    assert c.crossed == {"i2"}                   # last_closed survived
    c.cross("i1", True)
    c2 = e.reload()
    assert c2.view == "recipe" and c2.crossed == {"i1", "i2"} and c2.recipe == recipe()
    assert c2.last_touch == T0


def test_corrupt_or_missing_starts_closed(tmp_path):
    p = tmp_path / "c.json"
    assert Env(p).cooking.view is None
    p.write_text("{nope")
    c = Env(p).cooking
    assert c.view is None and c.recent == []
    p.write_text(json.dumps({"view": "recipe"}))
    assert Env(p).cooking.view is None


def test_naive_times_are_corrupt(tmp_path):
    e = Env(tmp_path / "c.json")
    e.cooking.open(recipe())
    data = json.loads(e.path.read_text())
    data["last_touch"] = "2026-11-28T18:00:00"              # hand-edited: no zone
    e.path.write_text(json.dumps(data))
    c = e.reload()
    assert c.view is None
    assert c.expire(False) is False                          # comparing times doesn't raise
    c.open(recipe())
    c.close()
    data = json.loads(e.path.read_text())
    data["last_closed"]["at"] = "2026-11-28T18:00:00"
    e.path.write_text(json.dumps(data))
    c = e.reload()
    assert c.last_closed is None
    c.open(recipe())                                         # nor does a reopen
    assert c.view == "recipe"


def test_save_failure_keeps_running(tmp_path):
    blocker = tmp_path / "file"
    blocker.write_text("x")
    c = Env(blocker / "c.json").cooking
    c.open(recipe())
    assert c.view == "recipe"

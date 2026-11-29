"""Recipe photos: fetched from Mealie, rendered grey for the side column, cached."""

import asyncio
import io

import pytest
from PIL import Image

from inkdash_bridge.art import FetchError
from inkdash_bridge.photos import RecipePhotos

from test_cooking import recipe

MEALIE = "http://mealie:9001"


def webp(w=400, h=300) -> bytes:
    img = Image.new("RGB", (w, h), (200, 30, 30))
    img.paste((0, 0, 255), (0, 0, w // 4, h))
    out = io.BytesIO()
    img.save(out, format="WEBP")
    return out.getvalue()


class Fetcher:
    def __init__(self, data=None, error=None):
        self.data, self.error, self.calls = data or webp(), error, []

    async def __call__(self, url):
        self.calls.append(url)
        await asyncio.sleep(0)
        if self.error:
            raise self.error
        return self.data


def test_photo_ref_none_without_url(tmp_path):
    assert RecipePhotos(tmp_path, None).photo_ref(recipe()) is None


def test_photo_ref_none_without_an_image(tmp_path):
    assert RecipePhotos(tmp_path, MEALIE).photo_ref(recipe(image_rev=None)) is None


def test_photo_ref_sanitises_the_key(tmp_path):
    p = RecipePhotos(tmp_path, MEALIE)
    assert p.photo_ref(recipe("6f1C-9a.b/x", image_rev="Xk3d")) == {"key": "6f1c-9a_b_x", "rev": "Xk3d"}


async def test_get_writes_grey_549_by_789(tmp_path):
    fetch = Fetcher(webp(400, 300))
    p = RecipePhotos(tmp_path / "photos", MEALIE + "/", fetch)
    r = recipe("6f1c-9a", image_rev="v1")
    p.set_current(r)
    path = await p.get("6f1c-9a")
    assert path == tmp_path / "photos" / "6f1c-9a-v1-side.png"
    with Image.open(path) as img:
        assert img.mode == "L" and img.size == (549, 789)
    assert fetch.calls == [f"{MEALIE}/api/media/recipes/6f1c-9a/images/original.webp"]
    assert await p.get("6f1c-9a") == path          # cached: downloaded once
    assert len(fetch.calls) == 1


@pytest.mark.parametrize("w,h", [(300, 900), (1600, 900), (100, 50), (549, 789)])
async def test_any_photo_covers_the_largest_box(tmp_path, w, h):
    p = RecipePhotos(tmp_path, MEALIE, Fetcher(webp(w, h)))
    p.set_current(recipe())
    with Image.open(await p.get("r1")) as img:
        assert img.size == (549, 789)


async def test_wide_photo_is_cropped_at_the_sides_centred(tmp_path):
    # 1600 x 900: blue left half, red right half. Scaled to 789 tall it is ~1403 wide, and the
    # centred 549 crop straddles the middle: blue on the left, red on the right.
    img = Image.new("RGB", (1600, 900), (200, 30, 30))
    img.paste((0, 0, 255), (0, 0, 800, 900))
    out = io.BytesIO()
    img.save(out, format="PNG")
    p = RecipePhotos(tmp_path, MEALIE, Fetcher(out.getvalue()))
    p.set_current(recipe())
    with Image.open(await p.get("r1")) as got:
        left, right = got.getpixel((10, 394)), got.getpixel((538, 394))
        mid_blue = got.getpixel((264, 394)), got.getpixel((284, 394))
    assert left < right                          # blue is the darker grey
    assert mid_blue[0] < mid_blue[1]             # the split falls at the middle


async def test_get_unknown_key_is_none(tmp_path):
    fetch = Fetcher()
    p = RecipePhotos(tmp_path, MEALIE, fetch)
    assert await p.get("r1") is None               # nothing open
    p.set_current(recipe())
    assert await p.get("other") is None
    assert fetch.calls == []


async def test_get_without_url_is_none(tmp_path):
    p = RecipePhotos(tmp_path, None, Fetcher())
    p.set_current(recipe())
    assert await p.get("r1") is None


async def test_fetch_failure_raises_and_writes_nothing(tmp_path):
    p = RecipePhotos(tmp_path, MEALIE, Fetcher(error=FetchError(500, "HTTP 500")))
    p.set_current(recipe())
    with pytest.raises(FetchError):
        await p.get("r1")
    assert list(tmp_path.glob("*.png")) == []


async def test_not_an_image_is_a_fetch_error(tmp_path):
    p = RecipePhotos(tmp_path, MEALIE, Fetcher(data=b"<html>"))
    p.set_current(recipe())
    with pytest.raises(FetchError):
        await p.get("r1")


async def test_other_photos_deleted_when_the_open_recipe_changes(tmp_path):
    p = RecipePhotos(tmp_path, MEALIE, Fetcher())
    p.set_current(recipe("r1"))
    first = await p.get("r1")
    p.set_current(recipe("r1"))                    # same recipe: kept
    assert first.exists()
    p.set_current(recipe("r2"))
    assert not first.exists()
    second = await p.get("r2")
    p.set_current(recipe("r2", image_rev="v2"))    # a new image for the same recipe
    assert not second.exists()
    p.set_current(None)
    assert list(tmp_path.glob("*.png")) == []

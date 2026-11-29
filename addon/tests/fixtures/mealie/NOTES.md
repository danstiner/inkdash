# Mealie fixtures

Real responses from the user's Home Assistant (2026.12.0b2, Mealie v3.29),
captured 2026-11-28 with `POST /api/services/mealie/<service>?return_response`.
Each file is that REST reply: `{"changed_states": [], "service_response": {...}}`.
Over the add-on's websocket (`call_service` with `return_response`) the result
is the inner `service_response` object only.

## get_recipes.json — `mealie.get_recipes` (result_limit 50)

`service_response.recipes.items[]` (28 recipes). Fields used:

- `recipe_id` (UUID string) — the id; `slug`; `name`.
- `categories`, `tags`: lists (all empty here; entries are objects with a
  `name` when present — unverified). No recipe is categorised or tagged, so
  Browse is one "All recipes" list.
- `image`: a short cache key ("sF8m") or null — use it as `image_rev`; 10 of 28
  have one.
- `total_time` text ("1 hour 30 minutes") and `total_time_seconds` (int or
  null) — use the seconds.
- `recipe_servings` float, 0.0 when unset; `recipe_yield` text, "" when unset;
  `recipe_yield_quantity` float.

## get_recipe.json — `mealie.get_recipe`

`service_response.recipe` with the summary fields plus:

- `ingredients[]`: `quantity` (float, 0.0 when unparsed), `unit` (object or
  null), `food` (object or null), `note`, `display`, `original_text`, `title`
  (section heading or null), `reference_id`. All 13 here are UNPARSED: `food`
  and `unit` null, `quantity` 0, the whole line in `note` and `display`
  ("1 lb. cavatappi pasta, cooked", "16 ounces of mozzarella cheese, grated").
  Parsed ingredients (after Mealie's parser) have `food.name`, `unit.name` /
  `unit.abbreviation` — shape unverified here.
- `instructions[]`: `text`, `title` (section heading or null),
  `duration_seconds` (null), `instruction_id`.
- `notes`, `nutrition`, `extras`, `description`, `original_url` (unused).

## get_mealplan.json — `mealie.get_mealplan` (today)

`service_response.mealplan` = `[]` (nothing planned). Entry shape is NOT
captured; from aiomealie's `Mealplan` model (snake_case): `mealplan_id`,
`entry_type` ("breakfast" | "lunch" | "dinner" | "side"), `mealplan_date`
(YYYY-MM-DD), `title`, `description`, `recipe` (a recipe summary object or
null for text-only entries). Treat as unverified.

## Images

`GET {mealie_url}/api/media/recipes/{recipe_id}/images/original.webp` needs no
login (an unknown id returns 404 unauthenticated, while `/api/recipes` returns
401).

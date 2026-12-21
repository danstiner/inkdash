//! Opening a recipe's layout and reading its pages back allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;

use protocol::cooking::{Durations, Ingredient, List, Recipe, RecipeId, Step};
use ui::recipe::{Layout, Ticks};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

fn count() {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: AllocLayout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn opening_a_recipe_and_reading_its_pages_allocates_nothing() {
    let ingredients = [Ingredient {
        heading: false,
        quantity: "2½ cups",
        text: "plain flour, sifted",
    }; 40];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Bring a large pot of salted water to the boil.",
        durations: Durations::new(&[480, 900]).unwrap(),
    }; 48];
    let recipe = Recipe {
        id: RecipeId([3; 16]),
        rev: 9,
        name: "Pasta",
        meta: "Serves 4",
        photo: None,
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
    };
    let mut layout = Layout::new();
    let before = calls();
    for _ in 0..2 {
        layout.open(&recipe, |_| 2, |_| 5, |_| 150);
        let mut seen = 0;
        for page in 0..layout.ingredients.pages() {
            seen += layout
                .ingredients_on(&recipe, page, Ticks::NONE.toggled(1))
                .filter(|r| r.ticked || !r.text.is_empty())
                .count();
        }
        for page in 0..layout.steps.pages() {
            seen += layout
                .steps_on(&recipe, page)
                .map(|s| s.chips.as_slice().len())
                .sum::<usize>();
        }
        assert!(seen > 0);
    }
    assert_eq!(calls(), before);
}

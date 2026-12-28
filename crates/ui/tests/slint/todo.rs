use std::cell::{Cell, RefCell};

use protocol::overview::MIDDLE_2;
use protocol::{DashState, Date, Due, RequestKind, Slot, Todo, TodoList, Widget};
use slint::{ComponentHandle, Model};
use ui::{TodoRow, TodoRowKind, TodoText, View};

use super::*;

const fn item(title: &'static str, done: bool, due: Option<i32>) -> Todo<'static> {
    Todo {
        // Told apart by their length.
        id: title.len() as u32,
        title,
        done,
        due: match due {
            Some(date) => Some(Due {
                date: Date(date),
                label: "31 Dec",
            }),
            None => None,
        },
    }
}

/// The sample home with `items` in Middle 2 and `more` left out.
fn listed(items: &'static [Todo<'static>], more: u16) -> DashState<'static> {
    let mut state = ui::dashboard::sample_state();
    let list = TodoList {
        items: items.into(),
        more,
    };
    state.slots = vec![Slot {
        id: MIDDLE_2,
        widget: Widget::Todo(list),
    }]
    .into();
    state
}

/// A row is as tall as its lines, an item is crossed off once done and shows its due date only
/// while overdue, and a look at the same list measures and changes nothing. A list longer
/// than the slot has a pager, which turns it, and turns back to its last page when it gets
/// shorter.
pub fn the_list_wraps_dates_what_is_overdue_and_pages_what_does_not_fit() -> Result<(), String> {
    const FEW: [Todo; 4] = [
        item("Renew the car insurance", false, Some(-1)),
        item("Call the plumber about the kitchen tap", false, None),
        item("Water the ferns", true, Some(-1)),
        item("Buy bread", false, Some(0)),
    ];
    const MANY: [Todo; 11] = [item("Buy bread", false, None); 11];
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let mut todos = ui::todo_widget::Shown::new(&app, None);
    let measured = Cell::new(0);
    let mut look = |state: &DashState<'_>| {
        let seen = crate::clock::seen(state, 0);
        crate::say(&app, &seen, &mut kept);
        let measure = |title: &str, due: &str| {
            measured.set(measured.get() + 1);
            app.todo_lines(title, due)
        };
        todos.asked();
        let changed = todos.update(&seen, &measure, &mut |_| false);
        todos.apply(&app);
        changed
    };
    let say = app.global::<TodoText>();
    let rows = || -> Vec<TodoRow> {
        let rows = say.get_rows();
        rows.iter()
            .filter(|row| row.kind != TodoRowKind::None)
            .collect()
    };

    eq(look(&listed(&FEW, 0)), true)?;
    eq(app.get_widgets().row_data(3), Some(ui::WidgetKind::Todo))?;
    let few = rows();
    let of = |row: &TodoRow| (row.y, row.height, row.done, row.due.to_string());
    eq(
        few.iter().map(of).collect::<Vec<_>>(),
        vec![
            (0.0, 72.0, false, "31 Dec".to_string()),
            (72.0, 124.0, false, String::new()),
            (196.0, 72.0, true, String::new()),
            (268.0, 72.0, false, String::new()),
        ],
    )?;
    // The date takes its width from the first row's words.
    eq(few[0].words_width < few[1].words_width, true)?;
    // The controls are the four rows.
    eq((say.get_pages(), ui::controls(&app).len()), (1, 4))?;
    eq((look(&listed(&FEW, 0)), measured.get()), (false, 4))?;

    // Nine one-line rows fit over the pager, whose one way on is a control too.
    eq(look(&listed(&MANY, 3)), true)?;
    eq((rows().len(), say.get_page(), say.get_pages()), (9, 1, 2))?;
    eq(ui::controls(&app).len(), 10)?;
    say.invoke_next();
    eq(look(&listed(&MANY, 3)), true)?;
    let last = rows();
    eq((last.len(), say.get_page()), (3, 2))?;
    eq(
        (last[2].kind, last[2].text.as_str()),
        (TodoRowKind::More, "+3 more"),
    )?;
    eq(look(&listed(&FEW, 0)), true)?;
    eq((rows().len(), say.get_page(), say.get_pages()), (4, 1, 1))
}

/// A tap on a row requests its item the other way, and the row shows pressed, with no row
/// taking a press, until the request has ended.
pub fn a_tap_requests_the_item_and_its_row_waits_for_the_request_to_end() -> Result<(), String> {
    const LIST: [Todo; 2] = [
        item("Buy bread", false, None),
        item("Water the ferns", true, None),
    ];
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let mut todos = ui::todo_widget::Shown::new(&app, None);
    let state = listed(&LIST, 0);
    let requested = RefCell::new(Vec::new());
    let mut look = |todos: &mut ui::todo_widget::Shown| {
        let seen = crate::clock::seen(&state, 0);
        crate::say(&app, &seen, &mut kept);
        let measure = |title: &str, due: &str| app.todo_lines(title, due);
        let asked = todos.asked();
        todos.update(&seen, &measure, &mut |kind| {
            requested.borrow_mut().push(kind);
            true
        });
        todos.apply(&app);
        asked
    };
    let say = app.global::<TodoText>();
    // Which rows wait, whether any takes a press, and the controls there are.
    let waits = || {
        let rows = say.get_rows();
        let waits: Vec<bool> = rows.iter().take(2).map(|row| row.waits).collect();
        (waits, say.get_pending(), ui::controls(&app).len())
    };

    look(&mut todos);
    eq(waits(), (vec![false, false], false, 2))?;
    say.invoke_toggled(1);
    eq(look(&mut todos), true)?;
    let reopen = RequestKind::SetTodo {
        id: LIST[1].id,
        done: false,
    };
    eq(requested.borrow().clone(), vec![reopen])?;
    eq(waits(), (vec![false, true], true, 0))?;

    eq(todos.ended(reopen), true)?;
    look(&mut todos);
    eq(requested.borrow().len(), 1)?;
    eq(waits(), (vec![false, false], false, 2))?;

    // A tap whose poll made no look, with a page open say, is not served by a later one.
    say.invoke_toggled(0);
    eq((todos.asked(), look(&mut todos)), (true, false))?;
    eq(requested.borrow().len(), 1)
}

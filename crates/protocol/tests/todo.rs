use protocol::{Date, Due, TODO_TITLE_MAX, Todo, TodoList, Widget};

const OPEN: Todo = Todo {
    id: 0x0102_0304,
    title: "Tea",
    done: false,
    due: Some(Due {
        date: Date(20_000),
        label: "4 Oct",
    }),
};

const DONE: Todo = Todo {
    id: 7,
    title: "Tea",
    done: true,
    due: None,
};

/// `[3, [[OPEN, DONE], 2]]`.
const WIDGET: [u8; 33] = [
    0x82, 0x03, 0x82, 0x82, 0x85, 0x1a, 0x01, 0x02, 0x03, 0x04, 0x63, b'T', b'e', b'a', 0xf4, 0x19,
    0x4e, 0x20, 0x65, b'4', b' ', b'O', b'c', b't', 0x84, 0x07, 0x63, b'T', b'e', b'a', 0xf5, 0xf6,
    0x02,
];

#[test]
fn a_to_do_widget_reads_back_with_these_bytes() {
    let items = [OPEN, DONE];
    let widget = Widget::Todo(TodoList {
        items: items.as_slice().into(),
        more: 2,
    });
    assert_eq!(minicbor::to_vec(widget).unwrap(), WIDGET);
    assert_eq!(minicbor::decode::<Widget>(&WIDGET).unwrap(), widget);
}

#[test]
fn an_item_reads_past_what_a_later_minor_adds_and_needs_its_due_date() {
    // OPEN with a text after its label, and DONE with a null where a label would be and a text.
    let open = [&[0x86][..], &WIDGET[5..24], &[0x61, b'x']].concat();
    assert_eq!(minicbor::decode::<Todo>(&open).unwrap(), OPEN);
    let done = [&[0x86][..], &WIDGET[25..32], &[0xf6, 0x61, b'x']].concat();
    assert_eq!(minicbor::decode::<Todo>(&done).unwrap(), DONE);
    // OPEN without its label, and DONE without the null.
    let no_label = [&[0x84][..], &WIDGET[5..18]].concat();
    let no_date = [&[0x83][..], &WIDGET[25..31]].concat();
    for short in [no_label, no_date] {
        assert!(minicbor::decode::<Todo>(&short).is_err(), "{short:?}");
    }
}

#[test]
fn a_title_longer_than_its_bound_is_refused_both_ways() {
    let title = "x".repeat(TODO_TITLE_MAX + 1);
    let long = Todo {
        title: &title,
        ..DONE
    };
    assert!(minicbor::to_vec(long).is_err());
    // A text of 97 bytes where the title is.
    let bytes = [
        &[0x84, 0x07, 0x78, 0x61][..],
        title.as_bytes(),
        &[0xf5, 0xf6],
    ]
    .concat();
    assert!(minicbor::decode::<Todo>(&bytes).is_err());
    let fits = Todo {
        title: &title[1..],
        ..DONE
    };
    let bytes = minicbor::to_vec(fits).unwrap();
    assert_eq!(minicbor::decode::<Todo>(&bytes).unwrap(), fits);
}

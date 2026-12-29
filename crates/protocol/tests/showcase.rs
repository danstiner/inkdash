use protocol::{PictureId, SHOWCASE_CAPTION_MAX, Showcase, Widget};

const BOOK: Showcase = Showcase {
    picture: PictureId(0x0102_0304),
    width: 504,
    height: 756,
    title: "",
    caption: "\u{2605}\u{2bea}",
    note: "Read 2026",
};

/// `[6, [BOOK]]`.
const WIDGET: [u8; 32] = [
    0x82, 0x06, 0x86, 0x1a, 0x01, 0x02, 0x03, 0x04, 0x19, 0x01, 0xf8, 0x19, 0x02, 0xf4, 0x60, 0x66,
    0xe2, 0x98, 0x85, 0xe2, 0xaf, 0xaa, 0x69, b'R', b'e', b'a', b'd', b' ', b'2', b'0', b'2', b'6',
];

#[test]
fn a_showcase_reads_back_with_these_bytes_and_a_long_note_is_refused() {
    let widget = Widget::Showcase(BOOK);
    assert_eq!(minicbor::to_vec(widget).unwrap(), WIDGET);
    assert_eq!(minicbor::decode::<Widget>(&WIDGET).unwrap(), widget);
    let long = "n".repeat(SHOWCASE_CAPTION_MAX + 1);
    let long = Widget::Showcase(Showcase {
        note: &long,
        ..BOOK
    });
    assert!(minicbor::to_vec(long).is_err());
}

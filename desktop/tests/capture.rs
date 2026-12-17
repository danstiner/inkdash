//! The gallery's pages, as a capture codes them row by row: each decodes back to the page's
//! levels, and the coded sizes stay within limits so a change that grows them shows. A limit is
//! raised as its own reviewed change.

use capture::{Decoder, Encoder, screen_row};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;

/// The size of a piece, at most.
const PIECE: usize = 4000;

/// The most coded bytes and pieces each page may take: today's sizes with about 1% to spare,
/// because a page's pixels differ slightly between platforms (the stroker's last bit), which
/// moves its coded size by some tens of bytes.
const LIMITS: &[(&str, usize, usize)] = &[
    ("controls", 64_200, 17),
    ("type", 173_700, 44),
    ("dashboard", 73_100, 19),
];

fn draw(view: ui::View) -> render::Frame {
    let (surface, app) = Surface::new(E1003, ui::app);
    ui::dashboard::show_sample(&app);
    app.set_view(view);
    app.show().expect("the window shows");
    let cut = ui::cuts(&app);
    surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    })
}

#[test]
fn every_page_round_trips_within_its_coded_size_limits() {
    ui::fonts::install().expect("fonts install");
    let mut seen = Vec::new();
    for (name, view) in ui::gallery::views() {
        let frame = draw(*view);
        let want: Vec<u8> = frame
            .panel
            .unpack(frame.panel.width, &frame.levels)
            .chunks(2)
            .map(|p| p[0] << 4 | p[1])
            .collect();
        let (mut d, mut got) = (Decoder::new(want.len()), vec![0; want.len()]);
        let (mut piece, mut row) = ([0; PIECE], vec![0; usize::from(frame.panel.width) / 2]);
        let mut coded = 0;
        let mut feed = |p: &[u8]| {
            coded += p.len();
            d.feed(p, &mut got)
        };
        let mut e = Encoder::new(&mut piece);
        for words in frame.levels.chunks(usize::from(frame.panel.width) / 4) {
            screen_row(words, frame.panel.mirror_x, &mut row);
            e.push(&row, &mut feed).unwrap();
        }
        let totals = e.finish(&mut feed).unwrap();
        assert!(got == want, "{name} decodes to its levels");
        assert_eq!(d.finish(), Ok(totals.hash), "{name}");
        seen.push((name.to_string(), coded, totals.pieces));
    }
    assert_eq!(seen.len(), LIMITS.len());
    for ((name, coded, pieces), (limit, max_coded, max_pieces)) in seen.iter().zip(LIMITS) {
        assert_eq!(name, limit);
        assert!(
            coded <= max_coded,
            "{name} codes to {coded} bytes, over {max_coded}"
        );
        assert!(
            pieces <= max_pieces,
            "{name} takes {pieces} pieces, over {max_pieces}"
        );
    }
}

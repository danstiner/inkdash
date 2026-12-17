//! The gallery's pages, as a capture codes them: each decodes back to the page's levels, and
//! the coded sizes are pinned so a change that grows them shows.

use capture::{Decoder, Encoder, Screen};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;

/// The size of a piece on the wire, at most.
const PIECE: usize = 4000;

/// Each page's coded bytes and pieces, as the encoder makes them.
const SIZES: &[(&str, usize, usize)] = &[
    ("controls", 63_557, 16),
    ("type", 171_936, 43),
    ("dashboard", 72_395, 19),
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
fn every_page_round_trips_and_its_coded_size_is_pinned() {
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
        let screen = Screen::new(&frame.levels, frame.panel.width, frame.panel.mirror_x).unwrap();
        let mut e = Encoder::new(&screen);
        let (mut d, mut got, mut piece) =
            (Decoder::new(want.len()), vec![0; want.len()], [0; PIECE]);
        let mut coded = 0;
        loop {
            let n = e.next_piece(&mut piece);
            if n == 0 {
                break;
            }
            coded += n;
            d.feed(&piece[..n], &mut got).unwrap();
        }
        assert!(got == want, "{name} decodes to its levels");
        assert_eq!(d.finish(), Ok(e.hash()), "{name}");
        seen.push((name.to_string(), coded, e.pieces()));
    }
    let seen: Vec<_> = seen.iter().map(|(n, c, p)| (n.as_str(), *c, *p)).collect();
    assert_eq!(seen, SIZES, "coded bytes and pieces of each page");
}

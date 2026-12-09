use golden::{Image, Mismatch, Mode, check, compare, read_png, unused, write_png};
use render::{E1003, Frame, Panel, Rect};
use std::path::PathBuf;

/// An empty folder of its own under the target directory.
fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn img(grey: &[u8]) -> Image {
    Image {
        width: 3,
        height: 2,
        grey: grey.to_vec(),
    }
}
const A: [u8; 6] = [0, 17, 34, 51, 68, 255];

#[test]
fn a_png_round_trips() {
    let p = dir("round").join("a.png");
    write_png(&p, &img(&A)).unwrap();
    assert_eq!(read_png(&p).unwrap(), img(&A));
}
#[test]
fn equal_images_match() {
    assert_eq!(compare(&img(&A), &img(&A)), Ok(()));
}
#[test]
fn a_changed_pixel_is_counted_and_located() {
    let mut b = A;
    b[5] = 0;
    assert_eq!(
        compare(&img(&b), &img(&A)),
        Err(Mismatch::Pixels {
            differing: 1,
            first: (2, 1)
        })
    );
}
#[test]
fn a_different_size_is_a_mismatch() {
    let wide = Image {
        width: 6,
        height: 1,
        grey: A.to_vec(),
    };
    assert_eq!(
        compare(&wide, &img(&A)),
        Err(Mismatch::Size {
            actual: (6, 1),
            golden: (3, 2)
        })
    );
}
#[test]
fn a_missing_golden_fails_in_check_mode() {
    let d = dir("missing");
    let err = check(&img(&A), &d.join("g.png"), &d.join("out"), Mode::Check).unwrap_err();
    assert!(
        err.contains("no golden") && err.contains("UPDATE_GOLDENS=1"),
        "{err}"
    );
    assert!(!d.join("g.png").exists());
}
#[test]
fn update_writes_the_golden_and_passes() {
    let d = dir("update");
    check(&img(&A), &d.join("g.png"), &d.join("out"), Mode::Update).unwrap();
    assert_eq!(read_png(&d.join("g.png")).unwrap(), img(&A));
}
#[test]
fn a_mismatch_writes_the_actual_and_the_diff() {
    let d = dir("mismatch");
    write_png(&d.join("g.png"), &img(&A)).unwrap();
    let mut b = A;
    b[0] = 255;
    let err = check(&img(&b), &d.join("g.png"), &d.join("out"), Mode::Check).unwrap_err();
    assert!(err.contains("1 pixel") && err.contains("(0, 0)"), "{err}");
    assert_eq!(read_png(&d.join("out/g.actual.png")).unwrap(), img(&b));
    assert_eq!(
        read_png(&d.join("out/g.diff.png")).unwrap().grey,
        [0, 255, 255, 255, 255, 255]
    );
}
#[test]
fn an_unused_golden_is_reported() {
    let d = dir("orphans");
    for n in ["a.png", "b.png"] {
        write_png(&d.join(n), &img(&A)).unwrap();
    }
    assert_eq!(unused(&d, &[d.join("a.png")]), [d.join("b.png")]);
}
#[test]
fn update_must_be_asked_for_and_is_refused_in_ci() {
    assert_eq!(Mode::new(None, None), Ok(Mode::Check));
    assert_eq!(Mode::new(Some("1"), None), Ok(Mode::Update));
    assert_eq!(Mode::new(None, Some("true")), Ok(Mode::Check));
    assert!(
        Mode::new(Some("1"), Some("true"))
            .unwrap_err()
            .contains("UPDATE_GOLDENS")
    );
}
/// 8 x 4, white, with a black pixel at (3, 2) and a grey one at (5, 3).
fn marked() -> Image {
    let mut i = Image::white(8, 4);
    i.grey[2 * 8 + 3] = 0;
    i.grey[3 * 8 + 5] = 119;
    i
}
#[test]
fn an_image_crops_and_finds_its_ink() {
    assert_eq!(marked().ink(), Some(Rect::new(3, 2, 3, 2)));
    assert_eq!(
        marked().crop(Rect::new(3, 2, 3, 2)).grey,
        [0, 255, 255, 255, 255, 119]
    );
    assert_eq!(
        marked().drawing(Rect::new(1, 1, 7, 3)),
        Some(marked().crop(Rect::new(3, 2, 3, 2)))
    );
    assert_eq!(
        (
            Image::white(2, 2).ink(),
            Image::white(2, 2).drawing(Rect::new(0, 0, 2, 2))
        ),
        (None, None)
    );
}
#[test]
fn what_changed_is_bounded() {
    assert_eq!(
        marked().changed_from(&Image::white(8, 4)),
        Some(Rect::new(3, 2, 3, 2))
    );
    assert_eq!(marked().changed_from(&marked()), None);
}
#[test]
fn black_and_white_or_grey() {
    assert!(img(&[0, 255, 0, 255, 255, 255]).is_black_and_white());
    assert!(!marked().is_black_and_white());
    assert_eq!((marked().greys(), marked().darkness()), (1, 255 + 136));
}
#[test]
fn an_image_of_a_frame() {
    let mut f = Frame::new(Panel {
        width: 8,
        height: 4,
        levels: 16,
        ..E1003
    });
    f.fill(Rect::new(3, 2, 1, 1), 0);
    f.fill(Rect::new(5, 3, 1, 1), 7);
    assert_eq!(Image::of(&f), marked());
}

#[test]
fn an_empty_ci_counts_as_unset() {
    assert_eq!(Mode::new(Some("1"), Some("")), Ok(Mode::Update));
}
#[test]
fn update_repairs_a_golden_that_cannot_be_read() {
    let d = dir("repair");
    std::fs::write(d.join("g.png"), b"not a png").unwrap();
    check(&img(&A), &d.join("g.png"), &d.join("out"), Mode::Update).unwrap();
    assert_eq!(read_png(&d.join("g.png")).unwrap(), img(&A));
}
#[test]
fn update_rewrites_a_golden_that_differs_and_spares_one_that_matches() {
    let d = dir("rewrite");
    let g = d.join("g.png");
    write_png(&g, &img(&[9; 6])).unwrap();
    check(&img(&A), &g, &d.join("out"), Mode::Update).unwrap();
    assert_eq!(read_png(&g).unwrap(), img(&A));

    let past = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options()
        .write(true)
        .open(&g)
        .unwrap()
        .set_modified(past)
        .unwrap();
    check(&img(&A), &g, &d.join("out"), Mode::Update).unwrap();
    assert_eq!(std::fs::metadata(&g).unwrap().modified().unwrap(), past);
}
#[test]
fn a_missing_golden_leaves_the_actual_to_inspect() {
    let d = dir("missing_actual");
    let err = check(&img(&A), &d.join("g.png"), &d.join("out"), Mode::Check).unwrap_err();
    assert!(err.contains("g.actual.png"), "{err}");
    assert_eq!(read_png(&d.join("out/g.actual.png")).unwrap(), img(&A));
}
#[test]
fn stale_actual_and_diff_are_removed() {
    let d = dir("stale");
    write_png(&d.join("g.png"), &img(&A)).unwrap();
    for n in ["g.actual.png", "g.diff.png"] {
        write_png(&d.join("out").join(n), &img(&[1; 6])).unwrap();
    }
    check(&img(&A), &d.join("g.png"), &d.join("out"), Mode::Check).unwrap();
    assert!(!d.join("out/g.actual.png").exists() && !d.join("out/g.diff.png").exists());
}
#[test]
fn a_large_count_has_thousands_separators() {
    let d = dir("thousands");
    write_png(&d.join("g.png"), &Image::white(1204, 1)).unwrap();
    let black = Image {
        width: 1204,
        height: 1,
        grey: vec![0; 1204],
    };
    let err = check(&black, &d.join("g.png"), &d.join("out"), Mode::Check).unwrap_err();
    assert!(
        err.contains("1,204 pixels differ from") && err.contains("(first at (0, 0))"),
        "{err}"
    );
}
#[test]
fn a_size_mismatch_is_reported_with_both_sizes() {
    let d = dir("size");
    write_png(&d.join("g.png"), &img(&A)).unwrap();
    let wide = Image {
        width: 6,
        height: 1,
        grey: A.to_vec(),
    };
    let err = check(&wide, &d.join("g.png"), &d.join("out"), Mode::Check).unwrap_err();
    assert!(err.contains("is 6 x 1, the golden 3 x 2"), "{err}");
    assert_eq!(read_png(&d.join("out/g.actual.png")).unwrap(), wide);
    assert!(!d.join("out/g.diff.png").exists());
}

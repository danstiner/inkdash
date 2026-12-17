//! Writes gallery pages as PNGs, drawn as the panel will show them, or the dashboard live from
//! the add-on (`desktop live`).

mod live;

use std::path::Path;
use std::process::ExitCode;

use golden::{Image, write_png};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;

fn usage(problem: &str) -> ExitCode {
    eprintln!("desktop: {problem}");
    eprintln!("usage: desktop <view>|all <folder>");
    eprintln!("       desktop hashes");
    eprintln!(
        "       desktop live --host <host> --options <file> [--port <port>] [--name <name>] [--out <file>]"
    );
    let names: Vec<&str> = ui::gallery::views().iter().map(|(name, _)| *name).collect();
    eprintln!("views: {}", names.join(", "));
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["hashes"] {
        return hashes();
    }
    if let Some((live, rest)) = args.split_first()
        && live == "live"
    {
        return live::run(rest);
    }
    let [which, folder] = args.as_slice() else {
        return usage("expected a view and a folder");
    };
    let views = ui::gallery::views();
    let chosen: Vec<_> = if which == "all" {
        views.iter().collect()
    } else {
        match views.iter().find(|(name, _)| name == which) {
            Some(view) => vec![view],
            None => return usage(&format!("no view called {which}")),
        }
    };

    if !install_fonts() {
        return ExitCode::FAILURE;
    }
    for (name, view) in chosen {
        let image = Image::of(&draw(*view, true));
        let path = Path::new(folder).join(format!("{name}.png"));
        if let Err(e) = write_png(&path, &image) {
            eprintln!("desktop: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Before Slint starts on this thread.
pub(crate) fn install_fonts() -> bool {
    let result = ui::fonts::install();
    if let Err(e) = &result {
        eprintln!("desktop: fonts: {e}");
    }
    result.is_ok()
}

/// The page as the panel will show it, drawn through the app's cuts. `sample_state` shows the
/// sample home, as the PNGs do; the firmware shows none, and a new app says only that it is
/// not set up.
fn draw(view: ui::View, sample: bool) -> render::Frame {
    let (surface, app) = Surface::new(E1003, ui::app);
    if sample {
        ui::dashboard::show_sample(&app);
    }
    app.set_view(view);
    app.show().expect("the window shows");
    let cut = ui::cuts(&app);
    surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    })
}

/// Prints each view's name and the FNV-1a hash of its levels, as the firmware draws it: the
/// bench compares them with the device's.
fn hashes() -> ExitCode {
    if !install_fonts() {
        return ExitCode::FAILURE;
    }
    for (name, view) in ui::gallery::views() {
        println!("{name} {:08x}", draw(*view, false).hash());
    }
    ExitCode::SUCCESS
}

//! Writes gallery pages as PNGs, drawn as the panel will show them.

use std::path::Path;
use std::process::ExitCode;

use golden::{Image, write_png};
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;

fn usage(problem: &str) -> ExitCode {
    eprintln!("desktop: {problem}");
    eprintln!("usage: desktop <view>|all <folder>");
    let names: Vec<&str> = ui::views().iter().map(|(name, _)| *name).collect();
    eprintln!("views: {}", names.join(", "));
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [which, folder] = args.as_slice() else {
        return usage("expected a view and a folder");
    };
    let views = ui::views();
    let chosen: Vec<_> = if which == "all" {
        views.iter().collect()
    } else {
        match views.iter().find(|(name, _)| name == which) {
            Some(view) => vec![view],
            None => return usage(&format!("no view called {which}")),
        }
    };

    // Before Slint starts on this thread.
    if let Err(e) = ui::fonts::install() {
        eprintln!("desktop: fonts: {e}");
        return ExitCode::FAILURE;
    }
    for (name, view) in chosen {
        let (surface, app) = Surface::new(E1003, ui::app);
        app.set_view(*view);
        app.show().expect("the window shows");
        let image = Image::of(&surface.render(&Zones::default()));
        let path = Path::new(folder).join(format!("{name}.png"));
        if let Err(e) = write_png(&path, &image) {
            eprintln!("desktop: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

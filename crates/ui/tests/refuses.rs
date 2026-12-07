//! The app refuses to start when `ui::fonts::install()` has not run. This binary never
//! calls it, and starts Slint on the main thread only.

use render::{E1003, Surface};

fn main() {
    let made = std::panic::catch_unwind(|| {
        Surface::new(E1003, ui::app);
    });
    let Err(panic) = made else {
        eprintln!("FAILED: the app started without our fonts");
        std::process::exit(1);
    };
    let said = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("");
    if !said.contains("fonts::install") {
        eprintln!("FAILED: panicked with: {said}");
        std::process::exit(1);
    }
    println!("test the_app_refuses_to_start_without_our_fonts ... ok");
}

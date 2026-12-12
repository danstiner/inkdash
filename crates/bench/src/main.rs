#![forbid(unsafe_code)]

const RUNS: u32 = 20;
/// The stack of a cold draw's thread.
const STACK: usize = 8 << 20;

fn main() {
    bench::pure(RUNS, &mut |sample| println!("{sample}"));
    ui::fonts::install().expect("fonts install before Slint starts");
    bench::draws_of_pages(
        RUNS,
        STACK,
        ui::fonts::install,
        || {},
        &mut |sample| println!("{sample}"),
        &mut |line| println!("{line}"),
    )
    .expect("the cold draws' threads spawn");
    bench::slint(RUNS, &mut |sample| println!("{sample}"), &mut |line| {
        println!("{line}")
    });
}

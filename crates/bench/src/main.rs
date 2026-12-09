#![forbid(unsafe_code)]

const RUNS: u32 = 20;

fn main() {
    bench::pure(RUNS, &mut |sample| println!("{sample}"));
    ui::fonts::install().expect("fonts install before Slint starts");
    bench::slint(RUNS, &mut |sample| println!("{sample}"), &mut |line| {
        println!("{line}")
    });
}

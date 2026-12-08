#![forbid(unsafe_code)]

const RUNS: u32 = 20;

fn main() {
    bench::pure(RUNS, &mut |sample| println!("{sample}"));
}

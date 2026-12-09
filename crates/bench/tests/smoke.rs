use bench::{Sample, pure};

#[test]
fn every_pure_case_runs_and_reports() {
    let mut seen = Vec::new();
    pure(1, &mut |s: Sample| {
        assert!(s.units > 0, "{} works on nothing", s.name);
        seen.push(s.name.clone());
    });
    assert_eq!(
        seen,
        [
            "printable/calendar",
            "printable/ascii",
            "covers",
            "is_emoji",
            "reduce/plain",
            "reduce/cut",
            "reduce/picture",
            "reduce/zone",
            "reduce/zone_flash",
            "reduce/zone_ram",
            "reduce/zone_lanes",
            "diff/same",
            "diff/changed",
            "pack/whole",
            "pack/band",
            "hash/frame",
        ]
    );
}

#[test]
fn a_sample_prints_the_shared_line() {
    let s = Sample {
        name: "x/y".into(),
        best_us: 1500,
        median_us: 1700,
        runs: 20,
        units: 3000,
        unit: "px",
    };
    assert_eq!(
        s.to_string(),
        "bench [x/y]: 1500 us best, 1700 us median of 20 (500.0 ns/px)"
    );
}

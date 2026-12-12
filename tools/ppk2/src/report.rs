//! Per-phase and whole-run numbers from a capture.

use crate::record::Capture;
use anyhow::{Context, Result, bail, ensure};
use std::fmt::Write;

/// A named span of device time, in milliseconds on the device's own clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Phase {
    pub start_ms: f64,
    pub end_ms: f64,
    pub name: String,
}

/// Parses lines of `start_ms end_ms name`. Blank lines and `#` lines are skipped.
pub fn parse_phases(text: &str) -> Result<Vec<Phase>> {
    let mut phases = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, char::is_whitespace);
        let (Some(a), Some(b), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
            bail!("phase line {}: want `start_ms end_ms name`", n + 1);
        };
        let start_ms: f64 = a
            .parse()
            .with_context(|| format!("phase line {}: start", n + 1))?;
        let end_ms: f64 = b
            .parse()
            .with_context(|| format!("phase line {}: end", n + 1))?;
        ensure!(
            end_ms > start_ms,
            "phase line {}: end is not after start",
            n + 1
        );
        phases.push(Phase {
            start_ms,
            end_ms,
            name: name.trim().to_string(),
        });
    }
    Ok(phases)
}

/// Milliseconds to add to device time to get capture time, from the first
/// rising edge through `threshold_ua` that the device logged at `marker_ms`.
pub fn offset_from_rise(cap: &Capture, threshold_ua: f32, marker_ms: f64) -> Result<f64> {
    let mut below = true;
    for (i, &ua) in cap.microamps.iter().enumerate() {
        if ua >= threshold_ua && below {
            return Ok(i as f64 * 1000.0 / f64::from(cap.header.rate_hz) - marker_ms);
        }
        below = ua < threshold_ua;
    }
    bail!("the capture never rises through {threshold_ua} uA")
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhaseStats {
    pub name: String,
    pub seconds: f64,
    pub mean_ua: f64,
    pub peak_ua: f64,
    /// Charge in milliamp-seconds (millicoulombs).
    pub mas: f64,
    pub uah: f64,
    pub mj: f64,
    /// Part of the phase lies outside the capture.
    pub clipped: bool,
}

/// Charge and energy of the records in `[start, end)` seconds of capture time.
fn stats(cap: &Capture, name: &str, start_s: f64, end_s: f64) -> PhaseStats {
    let rate = f64::from(cap.header.rate_hz);
    let len = cap.microamps.len();
    let (raw_a, raw_b) = ((start_s * rate).round(), (end_s * rate).round());
    let a = (raw_a.max(0.0) as usize).min(len);
    let b = (raw_b.max(0.0) as usize).min(len);
    let window = &cap.microamps[a..b.max(a)];
    let seconds = window.len() as f64 / rate;
    let sum: f64 = window.iter().map(|&x| f64::from(x)).sum();
    let ua_s = sum / rate;
    let mas = ua_s / 1000.0;
    PhaseStats {
        name: name.to_string(),
        seconds,
        mean_ua: if window.is_empty() {
            0.0
        } else {
            sum / window.len() as f64
        },
        peak_ua: window.iter().fold(0.0_f64, |m, &x| m.max(f64::from(x))),
        mas,
        uah: ua_s / 3600.0,
        mj: mas * f64::from(cap.header.voltage_mv) / 1000.0,
        clipped: raw_a < 0.0 || raw_b > len as f64,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub phases: Vec<PhaseStats>,
    pub total: PhaseStats,
    pub capacity_mah: f64,
    /// Hours the capacity lasts at the run's mean current; `None` at zero.
    pub battery_hours: Option<f64>,
}

/// `offset_ms` is added to each phase's device time to place it in the capture.
pub fn report(cap: &Capture, phases: &[Phase], offset_ms: f64, capacity_mah: f64) -> Report {
    let rate = f64::from(cap.header.rate_hz);
    let total = stats(cap, "whole run", 0.0, cap.microamps.len() as f64 / rate);
    let phases = phases
        .iter()
        .map(|p| {
            stats(
                cap,
                &p.name,
                (p.start_ms + offset_ms) / 1000.0,
                (p.end_ms + offset_ms) / 1000.0,
            )
        })
        .collect();
    let battery_hours = (total.mean_ua > 0.0).then(|| capacity_mah * 1000.0 / total.mean_ua);
    Report {
        phases,
        total,
        capacity_mah,
        battery_hours,
    }
}

impl Report {
    pub fn render(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{:<24} {:>9} {:>11} {:>11} {:>11} {:>10} {:>10}",
            "phase", "seconds", "mean uA", "peak uA", "charge mAs", "uAh", "energy mJ"
        );
        for p in self.phases.iter().chain(std::iter::once(&self.total)) {
            let _ = writeln!(
                s,
                "{:<24} {:>9.3} {:>11.2} {:>11.2} {:>11.4} {:>10.3} {:>10.4}{}",
                p.name,
                p.seconds,
                p.mean_ua,
                p.peak_ua,
                p.mas,
                p.uah,
                p.mj,
                if p.clipped {
                    "  (outside the capture)"
                } else {
                    ""
                }
            );
        }
        match self.battery_hours {
            Some(h) => {
                let _ = writeln!(
                    s,
                    "mean {:.2} uA over the run: {:.1} h ({:.1} days) on {} mAh",
                    self.total.mean_ua,
                    h,
                    h / 24.0,
                    self.capacity_mah
                );
            }
            None => {
                let _ = writeln!(s, "mean current is zero; no battery estimate");
            }
        }
        s
    }
}

//! The PPK2's serial protocol: commands, calibration text and sample words.
//!
//! The facts come from Nordic's published tools and the open `ppk2-api-python`,
//! read as references (see the README). Items marked UNVERIFIED have not been
//! checked against a real device.

use anyhow::{Context, Result, bail};

/// USB IDs of the PPK2 (Nordic Semiconductor, "PPK2").
pub const USB_VID: u16 = 0x1915;
pub const USB_PID: u16 = 0xC00A;

/// Samples per second in the stream.
pub const SAMPLE_RATE: u32 = 100_000;

/// Range of the source voltage the regulator accepts, in millivolts.
pub const MIN_MV: u16 = 800;
pub const MAX_MV: u16 = 5000;

/// Command bytes. A command is its byte followed by its arguments.
pub mod cmd {
    pub const AVERAGE_START: u8 = 0x06;
    pub const AVERAGE_STOP: u8 = 0x07;
    pub const DEVICE_RUNNING_SET: u8 = 0x0C;
    pub const REGULATOR_SET: u8 = 0x0D;
    pub const SET_POWER_MODE: u8 = 0x11;
    pub const GET_META_DATA: u8 = 0x19;
    /// Argument of `SET_POWER_MODE`: the PPK2 supplies the voltage.
    pub const MODE_SOURCE: u8 = 2;
    /// Argument of `SET_POWER_MODE`: the PPK2 is an ammeter in series.
    pub const MODE_AMPERE: u8 = 1;
}

/// The `REGULATOR_SET` command for `mv` millivolts.
///
/// The argument is `mv - 800 + 32` as a 16-bit value, with 3 added to the
/// high byte (observed by other implementations; UNVERIFIED on hardware).
pub fn regulator_command(mv: u16) -> Result<[u8; 3]> {
    if !(MIN_MV..=MAX_MV).contains(&mv) {
        bail!("{mv} mV is outside the PPK2's {MIN_MV}..{MAX_MV} mV");
    }
    let diff = mv - MIN_MV + 32;
    Ok([
        cmd::REGULATOR_SET,
        3 + (diff >> 8) as u8,
        (diff & 0xFF) as u8,
    ])
}

const RANGES: usize = 5;

/// Per-range calibration read from the device's metadata text.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    r: [f64; RANGES],
    o: [f64; RANGES],
    s: [f64; RANGES],
    i: [f64; RANGES],
    ug: [f64; RANGES],
    gs: [f64; RANGES],
    gi: [f64; RANGES],
}

impl Calibration {
    /// Parses `KEY<range>: value` lines such as `R0: 1031.64`. `R` and `O` are
    /// required for every range; the others default to the neutral value
    /// (`UG` and `GI` 1, the rest 0). Other keys are ignored.
    pub fn parse(text: &str) -> Result<Self> {
        let mut c = Calibration {
            r: [f64::NAN; RANGES],
            o: [f64::NAN; RANGES],
            s: [0.0; RANGES],
            i: [0.0; RANGES],
            ug: [1.0; RANGES],
            gs: [0.0; RANGES],
            gi: [1.0; RANGES],
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let Some(split) = key.len().checked_sub(1) else {
                continue;
            };
            let (name, index) = key.split_at(split);
            let Ok(index) = index.parse::<usize>() else {
                continue;
            };
            let Ok(value) = value.trim().parse::<f64>() else {
                continue;
            };
            if index >= RANGES {
                continue;
            }
            let slot = match name {
                "R" => &mut c.r,
                "O" => &mut c.o,
                "S" => &mut c.s,
                "I" => &mut c.i,
                "UG" => &mut c.ug,
                "GS" => &mut c.gs,
                "GI" => &mut c.gi,
                _ => continue,
            };
            slot[index] = value;
        }
        for (name, values) in [("R", &c.r), ("O", &c.o)] {
            for (range, v) in values.iter().enumerate() {
                if v.is_nan() || (name == "R" && *v == 0.0) {
                    bail!("calibration lacks {name}{range}");
                }
            }
        }
        Ok(c)
    }

    /// Current in microamps for an ADC reading in `range` at `vdd_mv`.
    ///
    /// `adc` is the 14-bit field times 4, then scaled by 1.8 V / 163840 and the
    /// range's resistor and gain terms. UNVERIFIED on hardware; the device's
    /// spike filter after a range switch is not applied.
    pub fn microamps(&self, range: usize, adc: u16, vdd_mv: u16) -> f64 {
        let range = range.min(RANGES - 1);
        let x = (f64::from(adc) * 4.0 - self.o[range]) * (ADC_MULT / self.r[range]);
        let amps = self.ug[range]
            * (x * (self.gs[range] * x + self.gi[range])
                + (self.s[range] * (f64::from(vdd_mv) / 1000.0) + self.i[range]));
        amps * 1e6
    }
}

const ADC_MULT: f64 = 1.8 / 163_840.0;

/// One decoded sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub microamps: f64,
    /// The eight digital inputs, bit 0 = D0.
    pub logic: u8,
}

/// Splits the sample word: 14 bits ADC, 3 bits range (above 4 is clamped to 4),
/// bits 17..24 unused here, top 8 bits the digital inputs.
pub fn unpack(word: u32) -> (u16, usize, u8) {
    let adc = (word & 0x3FFF) as u16;
    let range = (((word >> 14) & 0x7) as usize).min(RANGES - 1);
    (adc, range, (word >> 24) as u8)
}

/// Turns the byte stream into samples. Keeps a partial word between feeds.
pub struct Decoder {
    cal: Calibration,
    vdd_mv: u16,
    pending: Vec<u8>,
}

impl Decoder {
    pub fn new(cal: Calibration, vdd_mv: u16) -> Self {
        Decoder {
            cal,
            vdd_mv,
            pending: Vec::with_capacity(4),
        }
    }

    pub fn feed(&mut self, bytes: &[u8], mut out: impl FnMut(Sample)) {
        let mut bytes = bytes;
        while !self.pending.is_empty() && self.pending.len() < 4 && !bytes.is_empty() {
            self.pending.push(bytes[0]);
            bytes = &bytes[1..];
        }
        if self.pending.len() == 4 {
            self.emit(
                [
                    self.pending[0],
                    self.pending[1],
                    self.pending[2],
                    self.pending[3],
                ],
                &mut out,
            );
            self.pending.clear();
        }
        let (words, rest) = bytes.as_chunks::<4>();
        for w in words {
            self.emit(*w, &mut out);
        }
        self.pending.extend_from_slice(rest);
    }

    fn emit(&self, w: [u8; 4], out: &mut impl FnMut(Sample)) {
        let (adc, range, logic) = unpack(u32::from_le_bytes(w));
        out(Sample {
            microamps: self.cal.microamps(range, adc, self.vdd_mv),
            logic,
        });
    }
}

/// Extracts the metadata text from the bytes read so far: complete once it
/// contains `END`. Returns `None` while incomplete.
pub fn metadata_text(buf: &[u8]) -> Result<Option<String>> {
    if !buf.windows(3).any(|w| w == b"END") {
        return Ok(None);
    }
    String::from_utf8(buf.to_vec())
        .map(Some)
        .context("metadata is not UTF-8")
}

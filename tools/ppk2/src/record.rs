//! The capture file and the loop that fills it.
//!
//! Layout: 8 bytes `PPK2REC1`, `u32` records per second, `u32` source
//! millivolts (all little-endian), then 5-byte records: `f32` mean microamps
//! over the record's window and a `u8` of the digital inputs that were high at
//! any time in it. Averaging keeps the charge exact; peaks are of the means. A
//! file cut short at any point is still readable.

use crate::protocol::{SAMPLE_RATE, Sample};
use crate::session::Ppk2;
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

const MAGIC: &[u8; 8] = b"PPK2REC1";
const RECORD: usize = 5;
/// Consecutive empty reads (each one port timeout) before giving up.
const MAX_IDLE_READS: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Header {
    pub rate_hz: u32,
    pub voltage_mv: u32,
}

/// Averages `decimate` samples into each record.
pub struct Writer<W: Write> {
    out: W,
    decimate: u32,
    sum: f64,
    count: u32,
    logic: u8,
    records: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(mut out: W, decimate: u32, voltage_mv: u32) -> Result<Self> {
        ensure!(
            decimate > 0 && SAMPLE_RATE.is_multiple_of(decimate),
            "decimate must divide {SAMPLE_RATE}"
        );
        out.write_all(MAGIC)?;
        out.write_all(&(SAMPLE_RATE / decimate).to_le_bytes())?;
        out.write_all(&voltage_mv.to_le_bytes())?;
        Ok(Writer {
            out,
            decimate,
            sum: 0.0,
            count: 0,
            logic: 0,
            records: 0,
        })
    }

    pub fn push(&mut self, s: Sample) -> Result<()> {
        self.sum += s.microamps;
        self.logic |= s.logic;
        self.count += 1;
        if self.count == self.decimate {
            let mean = (self.sum / f64::from(self.count)) as f32;
            let mut rec = [0u8; RECORD];
            rec[..4].copy_from_slice(&mean.to_le_bytes());
            rec[4] = self.logic;
            self.out.write_all(&rec)?;
            self.records += 1;
            self.sum = 0.0;
            self.count = 0;
            self.logic = 0;
        }
        Ok(())
    }

    pub fn records(&self) -> u64 {
        self.records
    }

    pub fn finish(mut self) -> Result<W> {
        self.out.flush()?;
        Ok(self.out)
    }
}

/// A capture held in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Capture {
    pub header: Header,
    pub microamps: Vec<f32>,
    pub logic: Vec<u8>,
}

impl Capture {
    pub fn read(mut r: impl Read) -> Result<Self> {
        let mut head = [0u8; 16];
        r.read_exact(&mut head)
            .context("capture file is too short")?;
        if &head[..8] != MAGIC {
            bail!("not a PPK2 capture file");
        }
        let rate_hz = u32::from_le_bytes(head[8..12].try_into()?);
        let voltage_mv = u32::from_le_bytes(head[12..16].try_into()?);
        ensure!(rate_hz > 0, "capture header has a zero rate");
        let mut body = Vec::new();
        r.read_to_end(&mut body)?;
        let mut microamps = Vec::with_capacity(body.len() / RECORD);
        let mut logic = Vec::with_capacity(body.len() / RECORD);
        for rec in body.as_chunks::<RECORD>().0 {
            microamps.push(f32::from_le_bytes(rec[..4].try_into()?));
            logic.push(rec[4]);
        }
        Ok(Capture {
            header: Header {
                rate_hz,
                voltage_mv,
            },
            microamps,
            logic,
        })
    }
}

/// Records until `seconds` of samples have arrived (or forever if `None`) or
/// `stop` is set. Returns the number of records written.
pub fn capture<P: Read + Write, W: Write>(
    ppk2: &mut Ppk2<P>,
    writer: &mut Writer<W>,
    seconds: Option<f64>,
    stop: &AtomicBool,
) -> Result<u64> {
    let want = seconds.map(|s| (s * f64::from(SAMPLE_RATE)).round() as u64);
    let mut dec = ppk2.decoder();
    let mut buf = [0u8; 8192];
    let mut got = 0u64;
    let mut failed = None;
    let mut idle = 0;
    while !stop.load(Ordering::Relaxed) && want.is_none_or(|w| got < w) {
        let n = ppk2.read(&mut buf)?;
        idle = if n == 0 { idle + 1 } else { 0 };
        ensure!(idle < MAX_IDLE_READS, "the device stopped sending samples");
        dec.feed(&buf[..n], |s| {
            if got < want.unwrap_or(u64::MAX) && failed.is_none() {
                got += 1;
                if let Err(e) = writer.push(s) {
                    failed = Some(e);
                }
            }
        });
        if let Some(e) = failed.take() {
            return Err(e);
        }
    }
    Ok(writer.records())
}

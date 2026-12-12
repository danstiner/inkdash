//! Whether the flash above 16 MB can be written without landing 16 MB lower.
//!
//! `log`, `cache` and `storage` sit above 16 MB. If the chip were not in 4-byte addressing, a
//! write there would wrap into `ota_1`, `fonts` or `coredump`. Nothing writes those partitions
//! until [`require`] says yes.
//!
//! The probe is the last sector of `storage`, whose address 16 MB lower is the last sector of
//! `coredump`, a crash dump that is rewritten whole. A sector holding the probe pattern, with
//! something else at that low address, proves the addressing without a write, so a boot after
//! the first only reads. Otherwise the probe erases and writes its sector, and the check is
//! refused if it does not read back or if the low sector changed or came to hold the pattern.

use std::sync::OnceLock;
use std::time::Instant;

use esp_idf_svc::partition::EspPartition;

const HIGH: &str = "storage";
const LOW: &str = "coredump";
/// `HIGH`'s last sector, and `LOW`'s: 16 MB lower.
const HIGH_AT: usize = 0x1FF000;
const LOW_AT: usize = 0x5F000;
const SECTOR: usize = 4096;
const LEN: usize = 256;

static RESULT: OnceLock<Result<(), String>> = OnceLock::new();

/// Runs the check once; later calls return the first result. Logs at error level when it
/// fails.
pub fn run() {
    RESULT.get_or_init(|| {
        let t = Instant::now();
        let result = probe();
        match &result {
            Ok(how) => log::info!(
                target: "app",
                "4-byte flash addressing reaches log, cache and storage ({how}, {} ms)",
                t.elapsed().as_millis()
            ),
            Err(why) => log::error!(
                target: "app",
                "flash ABOVE 16 MB NOT CHECKED OK ({why}); log, cache and storage are not written"
            ),
        }
        result.map(|_| ())
    });
}

/// Whether the partitions above 16 MB may be written: `Err` says why not, and also before
/// [`run`].
#[expect(dead_code, reason = "the first writer above 16 MB gates on it")]
pub fn require() -> Result<(), &'static str> {
    match RESULT.get() {
        Some(Ok(())) => Ok(()),
        Some(Err(why)) => Err(why),
        None => Err("the flash check has not run"),
    }
}

fn pattern() -> [u8; LEN] {
    let mut p = [0u8; LEN];
    p[..16].copy_from_slice(b"inkdash flash ok");
    for (i, b) in p.iter_mut().enumerate().skip(16) {
        *b = (i as u8).wrapping_mul(31) ^ 0xA5;
    }
    p
}

fn open(label: &str) -> Result<EspPartition, String> {
    // SAFETY: only this function opens these two partitions, and only while `probe` runs; the
    // crash dump code reads `coredump` through its own handle and never while this runs.
    unsafe { EspPartition::new(label) }
        .map_err(|e| format!("{label}: {e:?}"))?
        .ok_or_else(|| format!("no partition named {label}"))
}

fn read(p: &mut EspPartition, at: usize) -> Result<[u8; LEN], String> {
    let mut buf = [0u8; LEN];
    p.read(at, &mut buf)
        .map_err(|e| format!("read {} at {at:#x}: {e:?}", p.label()))?;
    Ok(buf)
}

fn probe() -> Result<&'static str, String> {
    let mut high = open(HIGH)?;
    let mut low = open(LOW)?;
    if high.readonly() || high.erase_size() != SECTOR || high.size() < HIGH_AT + SECTOR {
        return Err(format!("{HIGH} is not as the layout says"));
    }
    if low.size() < LOW_AT + SECTOR {
        return Err(format!("{LOW} is not as the layout says"));
    }
    let want = pattern();
    let low_before = read(&mut low, LOW_AT)?;
    if low_before == want {
        return Err("the low sector already holds the pattern".into());
    }
    if read(&mut high, HIGH_AT)? == want {
        return Ok("read only");
    }
    high.erase(HIGH_AT, SECTOR)
        .map_err(|e| format!("erase: {e:?}"))?;
    high.write(HIGH_AT, &want)
        .map_err(|e| format!("write: {e:?}"))?;
    if read(&mut high, HIGH_AT)? != want {
        return Err("the sector does not read back what was written".into());
    }
    if read(&mut low, LOW_AT)? != low_before {
        return Err("the write changed the sector 16 MB lower: the address wrapped".into());
    }
    Ok("probe written")
}

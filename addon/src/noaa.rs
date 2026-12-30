//! Rain and snow amounts from the text files of NOAA's National Blend of Models, which hold a
//! block for each weather station.
//!
//! The station says where the house is: it is never logged, and neither is where its block is
//! in a file, which says as much. A request carries only that place, as a range of bytes.
//! Both are kept in the add-on's data folder, beside the options that name the station.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use tokio::sync::watch;

use crate::https::{self, Failure};

/// NOAA's open bucket of the model's files.
const BUCKET: &str = "https://noaa-nbm-grib2-pds.s3.amazonaws.com";
/// The files of a run, the finest first: hourly, six-hourly, twelve-hourly.
const FILES: [&str; 3] = ["nbh", "nbs", "nbe"];
/// The runs read, 00 and 12 UTC: their six-hour steps start on the run.
const RUN_EVERY_S: i64 = 12 * 3600;
/// From a run to the fetch of its files, which appeared 36 to 94 minutes after it (eight runs).
const AFTER_RUN_S: i64 = 100 * 60;
/// Fetches are spread over this long, so the add-ons do not all ask at once.
const SPREAD_S: usize = 30 * 60;
const RETRY: Duration = Duration::from_secs(15 * 60);
/// What is asked for around where the block was a run before. Between a 12 and a 00 UTC run
/// every block stayed within it (9,589 stations, three files).
const SLICE: u64 = 64 * 1024;
/// A file is read in parts of this size until the block is found: the first time, and when the
/// block has left its slice. A file is 20 to 30 MB.
const PART: u64 = 1024 * 1024;
/// How much two parts share, so that a block, about 3 KB, is whole in one of them.
const SHARED: u64 = 16 * 1024;
const WITHIN: Duration = Duration::from_secs(60);

/// What falls in one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amount {
    /// UTC seconds.
    pub start: i64,
    /// How long the step lasts: 1, 6 or 12.
    pub hours: u8,
    /// Rain, and snow as the water in it, in hundredths of an inch.
    pub liquid: u16,
    /// The depth of the snow, in tenths of an inch.
    pub snow: u16,
    /// The chance of any, in percent.
    pub chance: u8,
}

impl Amount {
    pub fn end(&self) -> i64 {
        self.start + i64::from(self.hours) * 3600
    }
}

/// Where the block of `station` is in `text`, a part of a file, if the whole block is in it. Only
/// the next block's first line shows that it is whole, so a file's last block is never found.
pub fn find(text: &[u8], station: &str) -> Option<Range<usize>> {
    let mut at = 0;
    let mut heads = text.split_inclusive(|b| *b == b'\n').filter_map(|line| {
        let start = at;
        at += line.len();
        Some((start, head(str::from_utf8(line).ok()?)?.0))
    });
    let (start, _) = heads.find(|(_, name)| *name == station)?;
    Some(start..heads.next()?.0)
}

/// The station, the product and the run's time in a block's first line, which begins with a
/// space. None for any other line.
fn head(line: &str) -> Option<(&str, &str, i64)> {
    let mut words = line.strip_prefix(' ')?.split(' ').filter(|w| !w.is_empty());
    let (station, "NBM", product, "GUIDANCE") =
        (words.next()?, words.next()?, words.next()?, words.next()?)
    else {
        return None;
    };
    let run = format!("{} {}", words.next()?, words.next()?);
    let run = DateTime::strptime("%m/%d/%Y %H%M", run).ok()?;
    let run = TimeZone::UTC.to_timestamp(run).ok()?;
    Some((station, product, run.as_second()))
}

/// The amounts of a block, up to the first that is missing. None when it does not read as one.
///
/// A row's values are in columns of a set width, and a wide one leaves no space before it. A
/// value is for the hours that end at its column's time.
pub fn amounts(block: &str) -> Option<Vec<Amount>> {
    let (_, product, run) = head(block.split_inclusive('\n').next()?)?;
    let (hours, first, width) = match product {
        "NBH" => (1, 5, 3),
        "NBS" => (6, 5, 3),
        "NBE" => (12, 6, 4),
        _ => return None,
    };
    // Each column's number, with none for an empty one.
    let row = |name: &str| {
        let name = format!(" {name} ");
        let row = block.lines().find(|line| line.starts_with(&name))?;
        let columns = row.as_bytes().get(first..)?.chunks(width);
        Some(columns.map(|column| {
            let number = str::from_utf8(column).ok()?;
            let number = number.trim_matches([' ', '|']);
            number.parse::<i64>().ok()
        }))
    };
    let ends: Vec<Option<i64>> = match hours {
        // It has no such row: its columns are the hours after the run.
        1 => (1..=25).map(Some).collect(),
        _ => row("FHR")?.collect(),
    };
    let columns = row(&format!("Q{hours:02}"))?
        .zip(row(&format!("S{hours:02}"))?)
        .zip(row(&format!("P{hours:02}"))?);
    let steps = ends.into_iter().zip(columns);
    Some(
        steps
            .filter_map(|(end, ((liquid, snow), chance))| Some((end?, liquid?, snow, chance)))
            .map_while(|(end, liquid, snow, chance)| {
                Some(Amount {
                    start: run + (end - i64::from(hours)) * 3600,
                    hours,
                    liquid: liquid.try_into().ok()?,
                    snow: snow?.try_into().ok()?,
                    chance: chance?.try_into().ok()?,
                })
            })
            .collect(),
    )
}

/// The amounts of the three files as one run of steps without a gap: each file's as far as it
/// reaches, the finest first.
pub fn join(files: [Vec<Amount>; 3]) -> Vec<Amount> {
    let mut joined: Vec<Amount> = Vec::new();
    for coarser in files {
        // From its last step that starts within what is there, or at its end.
        let from = joined.last().map_or(Some(0), |last| {
            coarser.iter().rposition(|step| step.start <= last.end())
        });
        let Some(rest @ [first, ..]) = from.and_then(|from| coarser.get(from..)) else {
            continue;
        };
        joined.retain(|step| step.start < first.start);
        joined.extend_from_slice(rest);
    }
    let whole = joined.windows(2).take_while(|w| w[0].end() == w[1].start);
    joined.truncate(whole.count() + 1);
    joined
}

/// The block of `station` in the file `part` reads, with where it starts. Looks around `near`
/// first, then through the file from its start. None when the file does not have it.
fn locate(
    part: impl Fn(Range<u64>) -> Result<Vec<u8>, Failure>,
    station: &str,
    near: Option<u64>,
) -> Result<Option<(u64, String)>, Failure> {
    let found = |from: u64, bytes: &[u8]| {
        let block = find(bytes, station)?;
        let text = str::from_utf8(&bytes[block.clone()]).ok()?;
        Some((from + block.start as u64, text.to_owned()))
    };
    if let Some(near) = near {
        let from = near.saturating_sub(SLICE / 2);
        if let Some(block) = found(from, &part(from..from + SLICE)?) {
            return Ok(Some(block));
        }
    }
    let mut from = 0;
    loop {
        let bytes = part(from..from + PART)?;
        if let Some(block) = found(from, &bytes) {
            return Ok(Some(block));
        }
        // A short part is the file's end.
        if (bytes.len() as u64) < PART {
            return Ok(None);
        }
        from += PART - SHARED;
    }
}

/// The run whose files a fetch at `now` reads, in UTC seconds: the latest that is old enough
/// to have them.
fn run_at(now: Timestamp) -> i64 {
    (now.as_second() - AFTER_RUN_S).div_euclid(RUN_EVERY_S) * RUN_EVERY_S
}

/// Why a run was not read.
#[derive(Debug, PartialEq)]
enum Unread {
    /// A request failed: asked again soon.
    Failed(Failure),
    /// A file has no block for the station, or one that does not read. Looking again reads the
    /// file whole, so it waits for the next run.
    NoBlock,
}

/// The amounts of the three files' blocks. None when one does not read.
fn steps(blocks: &[String; 3]) -> Option<Vec<Amount>> {
    let [hourly, short, extended] = blocks;
    Some(join([
        amounts(hourly)?,
        amounts(short)?,
        amounts(extended)?,
    ]))
}

/// The amounts of the station in `run`'s three files with the blocks they are from, read with
/// `fetch`. `places` is where its block was in each file, and is kept as far as the reading got.
fn read_run(
    fetch: &impl Fn(&str, Range<u64>) -> Result<Vec<u8>, Failure>,
    station: &str,
    run: i64,
    places: &mut [Option<u64>; 3],
) -> Result<(Vec<Amount>, [String; 3]), Unread> {
    let at = Timestamp::from_second(run).map_err(|_| Unread::NoBlock)?;
    let at = TimeZone::UTC.to_datetime(at);
    let mut blocks: [String; 3] = Default::default();
    for (i, file) in FILES.iter().enumerate() {
        let url = format!(
            "{BUCKET}/blend.{}/{:02}/text/blend_{file}tx.t{:02}z",
            at.strftime("%Y%m%d"),
            at.hour(),
            at.hour()
        );
        let block = locate(|range| fetch(&url, range), station, places[i]);
        let (place, block) = block.map_err(Unread::Failed)?.ok_or(Unread::NoBlock)?;
        places[i] = Some(place);
        blocks[i] = block;
    }
    Ok((steps(&blocks).ok_or(Unread::NoBlock)?, blocks))
}

/// Keeps a run's blocks and their places for the next start: a file is 20 to 30 MB, and
/// without its block's place it is read from its start.
fn save(
    file: &Path,
    station: &str,
    run: i64,
    places: &[Option<u64>; 3],
    blocks: &[String; 3],
) -> std::io::Result<()> {
    let kept = serde_json::json!({
        "station": station,
        "run": run,
        "places": places,
        "blocks": blocks,
    });
    std::fs::write(file, kept.to_string())
}

/// The run, the places and the blocks kept for `station`. None when nothing that reads is
/// kept, or it is another station's.
fn saved(file: &Path, station: &str) -> Option<(i64, [Option<u64>; 3], [String; 3])> {
    let kept = std::fs::read_to_string(file).ok()?;
    let kept: serde_json::Value = serde_json::from_str(&kept).ok()?;
    if kept["station"] != station {
        return None;
    }
    Some((
        kept["run"].as_i64()?,
        serde_json::from_value(kept["places"].clone()).ok()?,
        serde_json::from_value(kept["blocks"].clone()).ok()?,
    ))
}

/// How long after a fetch at `now` the next one is, when `read` is how this one went. `spread`
/// is this fetch's share of `SPREAD_S`.
fn wait(read: Result<(), &Unread>, now: Timestamp, spread: usize) -> Duration {
    match read {
        Err(Unread::Failed(_)) => RETRY,
        Ok(()) | Err(Unread::NoBlock) => {
            let next = run_at(now) + RUN_EVERY_S + AFTER_RUN_S + spread as i64;
            Duration::from_secs((next - now.as_second()).max(0) as u64)
        }
    }
}

/// Gives out the amounts of `station`: at start what `file` keeps, then each 00 and 12 UTC run
/// that it does not. A fetch that fails leaves the amounts before it, which the page shows
/// while they reach the hour in progress.
pub async fn follow(
    station: String,
    file: PathBuf,
    now: impl Fn() -> Timestamp,
    out: watch::Sender<Vec<Amount>>,
) -> ! {
    let fetch = |url: &str, range: Range<u64>| {
        https::fetch(&https::Request {
            url,
            bearer: None,
            json: None,
            limit: range.end - range.start,
            range: Some(range),
            timeout: WITHIN,
        })
    };
    let (station, file) = (Arc::new(station), Arc::new(file));
    let mut places = [None; 3];
    if let Some((run, kept, blocks)) = saved(&file, &station) {
        places = kept;
        if let Some(amounts) = steps(&blocks) {
            log::info!("noaa: {} steps are kept from before", amounts.len());
            out.send_replace(amounts);
            if run == run_at(now()) {
                let spread = crate::hardcover::any(SPREAD_S);
                tokio::time::sleep(wait(Ok(()), now(), spread)).await;
            }
        }
    }
    let mut failures = 0;
    loop {
        let (station, file, run) = (Arc::clone(&station), Arc::clone(&file), run_at(now()));
        let reading = tokio::task::spawn_blocking(move || {
            let read = read_run(&fetch, &station, run, &mut places).map(|(amounts, blocks)| {
                if let Err(e) = save(&file, &station, run, &places, &blocks) {
                    log::warn!("noaa: the run is not kept for the next start: {e}");
                }
                amounts
            });
            (read, places)
        });
        let read = match reading.await {
            Ok((read, found)) => {
                places = found;
                read
            }
            Err(_) => Err(Unread::NoBlock),
        };
        let hour = run.div_euclid(3600).rem_euclid(24);
        match &read {
            Ok(amounts) => {
                log::info!("noaa: the {hour:02} UTC run has {} steps", amounts.len());
                failures = 0;
            }
            Err(Unread::NoBlock) => {
                log::error!(
                    "noaa: the {hour:02} UTC run has no block that reads for the station of \
                    the option weather_noaa_station; looking again at the next run"
                );
            }
            Err(Unread::Failed(why)) => {
                failures += 1;
                // The files of a run may be late: only a third failure in a row is worth a line.
                if failures == 3 {
                    log::warn!("noaa: the {hour:02} UTC run is not read: {why}");
                }
            }
        }
        let wait = wait(
            read.as_ref().map(|_| ()),
            now(),
            crate::hardcover::any(SPREAD_S),
        );
        if let Ok(amounts) = read {
            out.send_replace(amounts);
        }
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOURLY: &str = include_str!("../tests/fixtures/noaa/hourly.txt");
    const SHORT: &str = include_str!("../tests/fixtures/noaa/short.txt");
    const EXTENDED: &str = include_str!("../tests/fixtures/noaa/extended.txt");
    /// The run of the fixtures, 2026-12-28 00:00 UTC.
    const RUN: i64 = 1_798_416_000;

    fn read(file: &str) -> Vec<Amount> {
        amounts(&file[find(file.as_bytes(), "KZZZ").unwrap()]).unwrap()
    }

    /// The step from `hour` after the run.
    fn step(hour: i64, hours: u8, liquid: u16, snow: u16, chance: u8) -> Amount {
        Amount {
            start: RUN + hour * 3600,
            hours,
            liquid,
            snow,
            chance,
        }
    }

    #[test]
    fn a_block_of_each_file_is_read() {
        let hourly = read(HOURLY);
        assert_eq!(hourly.len(), 25);
        assert_eq!(hourly[0], step(0, 1, 0, 0, 3));
        // Its chance has no space before it.
        assert_eq!(hourly[20], step(20, 1, 11, 2, 100));
        assert_eq!(hourly[24], step(24, 1, 0, 0, 20));
        let short = read(SHORT);
        assert_eq!(short.len(), 12);
        assert_eq!(short[0], step(0, 6, 0, 0, 8));
        assert_eq!(short[7], step(42, 6, 30, 35, 28));
        assert_eq!(short[11], step(66, 6, 0, 0, 1));
        let extended = read(EXTENDED);
        assert_eq!(extended.len(), 15);
        assert_eq!(extended[0], step(12, 12, 28, 0, 100));
        assert_eq!(extended[3], step(48, 12, 30, 35, 30));
        assert_eq!(extended[14], step(180, 12, 1, 0, 14));
    }

    #[test]
    fn a_block_is_found_only_whole_and_by_its_whole_station() {
        let block = find(HOURLY.as_bytes(), "KZZZ").unwrap();
        let cut = |range: Range<usize>| find(&HOURLY.as_bytes()[range], "KZZZ");
        assert!(cut(block.start + 1..HOURLY.len()).is_none());
        // The next block's first line is cut.
        assert!(cut(0..block.end + 5).is_none());
        assert!(cut(0..block.start).is_none());
        assert!(find(HOURLY.as_bytes(), "KZZY").is_none());
    }

    #[test]
    fn a_missing_amount_ends_the_block_and_other_text_is_none() {
        let block = &HOURLY[find(HOURLY.as_bytes(), "KZZZ").unwrap()];
        let missing = block.replace(" Q01   0  0  0", " Q01   0  0-99");
        assert_eq!(amounts(&missing).unwrap().len(), 2);
        assert!(amounts(&block.replace("Q01", "Q99")).is_none());
        assert!(amounts("<Error>").is_none());
    }

    #[test]
    fn the_files_join_where_the_finer_one_ends() {
        let joined = join([read(HOURLY), read(SHORT), read(EXTENDED)]);
        let hours: Vec<u8> = joined.iter().map(|step| step.hours).collect();
        assert_eq!(hours, [vec![1; 24], vec![6; 8], vec![12; 10]].concat());
        assert!(joined.windows(2).all(|w| w[0].end() == w[1].start));
        // Without the middle file the last is not joined on over the gap.
        let mut late = read(SHORT);
        late.drain(..6);
        assert_eq!(join([read(HOURLY), late, Vec::new()]).len(), 25);
    }

    /// A file of over a part's size, with the block of KZZZ starting at `place`.
    fn file(place: usize) -> Vec<u8> {
        let block = find(HOURLY.as_bytes(), "KZZZ").unwrap();
        let filler = " KAAA   NBM  NBH GUIDANCE    12/28/2026  0000 UTC\n";
        let mut file = filler.repeat(place / filler.len() + 1).into_bytes();
        file.truncate(place - 1);
        file.push(b'\n');
        file.extend_from_slice(&HOURLY.as_bytes()[block.start..]);
        file.extend(filler.repeat(PART as usize / filler.len()).bytes());
        file
    }

    #[test]
    fn a_block_is_looked_for_near_its_last_place_and_then_through_the_file() {
        // Across the end of the first part.
        let place = PART as usize - 100;
        let file = file(place);
        let asked = std::cell::RefCell::new(Vec::new());
        let part = |range: Range<u64>| {
            asked.borrow_mut().push(range.clone());
            let end = file.len().min(range.end as usize);
            Ok(file[range.start as usize..end].to_vec())
        };
        let found = |station: &str, near| {
            asked.borrow_mut().clear();
            let block = locate(part, station, near).unwrap();
            (
                block.map(|(place, block)| (place, amounts(&block).unwrap().len())),
                asked.borrow().len(),
            )
        };
        let here = Some((place as u64, 25));
        // One slice when it has not moved far.
        assert_eq!(found("KZZZ", Some(place as u64 + 20_000)), (here, 1));
        // The slice, then two parts.
        assert_eq!(found("KZZZ", Some(200_000)), (here, 3));
        assert_eq!(found("KZZZ", None), (here, 2));
        // To the file's end, and no further.
        assert_eq!(found("KZZY", None), (None, 3));
    }

    #[test]
    fn a_kept_run_is_read_back_for_its_station_alone() {
        let file = std::env::temp_dir().join(format!("addon-noaa-{}", std::process::id()));
        let block = |text: &str| text[find(text.as_bytes(), "KZZZ").unwrap()].to_owned();
        let blocks = [block(HOURLY), block(SHORT), block(EXTENDED)];
        let places = [Some(7), Some(1 << 24), Some(0)];
        save(&file, "KZZZ", RUN, &places, &blocks).unwrap();
        let (run, kept, read) = saved(&file, "KZZZ").unwrap();
        assert_eq!((run, kept), (RUN, places));
        assert_eq!(steps(&read).unwrap().len(), 42);
        assert!(saved(&file, "KZZY").is_none());
        // A write that was cut short.
        std::fs::write(&file, r#"{"station":"KZZZ","run":1,"places":[1,2"#).unwrap();
        assert!(saved(&file, "KZZZ").is_none());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_fetch_reads_the_latest_run_that_is_old_enough_and_a_failure_alone_is_asked_again_soon() {
        let at = |time: &str| time.parse::<Timestamp>().unwrap();
        let run = |time: &str| Timestamp::from_second(run_at(at(time))).unwrap();
        assert_eq!(run("2026-12-28T13:39:00Z"), at("2026-12-28T00:00:00Z"));
        assert_eq!(run("2026-12-28T13:40:00Z"), at("2026-12-28T12:00:00Z"));

        let now = at("2026-12-28T14:00:00Z");
        // The 00 UTC run, 100 minutes after it, and this fetch's share of the spread.
        let next = Duration::from_secs((10 * 60 + 100 + 5) * 60);
        assert_eq!(wait(Ok(()), now, 300), next);
        // Looking again for a block that is not there reads the files whole.
        assert_eq!(wait(Err(&Unread::NoBlock), now, 300), next);
        assert_eq!(
            wait(Err(&Unread::Failed(Failure::TimedOut)), now, 300),
            RETRY
        );
    }
}

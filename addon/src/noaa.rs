//! Rain and snow amounts from the text files of NOAA's National Blend of Models, which hold a
//! block for each weather station. Reading them only: nothing here makes a request.

use std::ops::Range;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;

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
}

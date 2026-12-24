//! Host-only test harness: compare renders with golden PNGs.

use libtest_mimic::{Arguments, Failed, Trial};
use render::{Frame, Rect};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Mutex;

/// One byte per pixel, 0 black ..= 255 white. PNGs are 8-bit greyscale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub grey: Vec<u8>,
}

fn small(v: u32) -> u16 {
    u16::try_from(v).expect("image too large for a Rect")
}

impl Image {
    pub fn white(width: u32, height: u32) -> Image {
        Image {
            width,
            height,
            grey: vec![255; (width * height) as usize],
        }
    }

    pub fn of(frame: &Frame) -> Image {
        Image {
            width: frame.panel.width.into(),
            height: frame.panel.height.into(),
            grey: frame.grey8(),
        }
    }

    pub fn at(&self, x: u32, y: u32) -> u8 {
        self.grey[(y * self.width + x) as usize]
    }

    /// The part of `r` inside the image.
    pub fn crop(&self, r: Rect) -> Image {
        let x0 = u32::from(r.x).min(self.width);
        let y0 = u32::from(r.y).min(self.height);
        let x1 = u32::from(r.right()).min(self.width);
        let y1 = u32::from(r.bottom()).min(self.height);
        let mut grey = Vec::new();
        for y in y0..y1 {
            let row = (y * self.width) as usize;
            grey.extend_from_slice(&self.grey[row + x0 as usize..row + x1 as usize]);
        }
        Image {
            width: x1 - x0,
            height: y1 - y0,
            grey,
        }
    }

    /// Bounds of the pixels where `hit` is true.
    fn bounds(&self, hit: impl Fn(u32, u32) -> bool) -> Option<Rect> {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..self.height {
            for x in 0..self.width {
                if hit(x, y) {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        (x1 > 0).then(|| Rect::new(small(x0), small(y0), small(x1 - x0), small(y1 - y0)))
    }

    /// Bounds of every pixel below white.
    pub fn ink(&self) -> Option<Rect> {
        self.bounds(|x, y| self.at(x, y) < 255)
    }

    /// Bounds of every pixel darker than `below`.
    pub fn darker(&self, below: u8) -> Option<Rect> {
        self.bounds(|x, y| self.at(x, y) < below)
    }

    /// `r` cropped to its ink: what is drawn there, wherever it sits.
    pub fn drawing(&self, r: Rect) -> Option<Image> {
        let area = self.crop(r);
        let ink = area.ink()?;
        Some(area.crop(ink))
    }

    /// Bounds of the pixels that differ from `before`, which must be the same size.
    pub fn changed_from(&self, before: &Image) -> Option<Rect> {
        assert_eq!(
            (self.width, self.height),
            (before.width, before.height),
            "images differ in size"
        );
        self.bounds(|x, y| self.at(x, y) != before.at(x, y))
    }

    /// Every pixel is 0 or 255.
    pub fn is_black_and_white(&self) -> bool {
        self.greys() == 0
    }

    /// Pixels that are neither black nor white.
    pub fn greys(&self) -> usize {
        self.grey.iter().filter(|&&g| g != 0 && g != 255).count()
    }

    /// Sum of 255 - grey.
    pub fn darkness(&self) -> u64 {
        self.grey.iter().map(|&g| u64::from(255 - g)).sum()
    }
}

/// Creates parent folders.
pub fn write_png(path: &Path, image: &Image) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut enc = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        image.width,
        image.height,
    );
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(io::Error::other)?;
    writer
        .write_image_data(&image.grey)
        .map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

pub fn read_png(path: &Path) -> io::Result<Image> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?))
        .read_info()
        .map_err(io::Error::other)?;
    let (color, depth) = reader.output_color_type();
    if (color, depth) != (png::ColorType::Grayscale, png::BitDepth::Eight) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: not an 8-bit greyscale PNG", path.display()),
        ));
    }
    let mut grey = vec![0; reader.output_buffer_size().expect("size fits in memory")];
    let info = reader.next_frame(&mut grey).map_err(io::Error::other)?;
    grey.truncate(info.buffer_size());
    Ok(Image {
        width: info.width,
        height: info.height,
        grey,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Mismatch {
    Size {
        actual: (u32, u32),
        golden: (u32, u32),
    },
    Pixels {
        differing: usize,
        first: (u32, u32),
    },
}

pub fn compare(actual: &Image, golden: &Image) -> Result<(), Mismatch> {
    let (a, g) = ((actual.width, actual.height), (golden.width, golden.height));
    if a != g {
        return Err(Mismatch::Size {
            actual: a,
            golden: g,
        });
    }
    let mut differing = 0;
    let mut first = None;
    for (i, (p, q)) in actual.grey.iter().zip(&golden.grey).enumerate() {
        if p != q {
            differing += 1;
            first.get_or_insert((i as u32 % a.0, i as u32 / a.0));
        }
    }
    match first {
        Some(first) => Err(Mismatch::Pixels { differing, first }),
        None => Ok(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Check,
    Update,
}

impl Mode {
    /// From the values of `UPDATE_GOLDENS` and `CI`.
    pub fn new(update_goldens: Option<&str>, ci: Option<&str>) -> Result<Mode, String> {
        if update_goldens != Some("1") {
            return Ok(Mode::Check);
        }
        if ci.is_some_and(|v| !v.is_empty()) {
            return Err("UPDATE_GOLDENS=1 is refused when CI is set".into());
        }
        Ok(Mode::Update)
    }

    pub fn from_env() -> Result<Mode, String> {
        let var = |name| std::env::var(name).ok();
        Mode::new(var("UPDATE_GOLDENS").as_deref(), var("CI").as_deref())
    }
}

/// Every golden `check` has been asked about, for `unused`.
pub static USED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Records `golden` as used. Update: rewrites it if it differs or can't be read. Check: on a
/// mismatch or a missing golden writes <stem>.actual.png (and, for differing pixels,
/// <stem>.diff.png: white, differing pixels black) to `out_dir`. Stale copies are deleted first.
pub fn check(actual: &Image, golden: &Path, out_dir: &Path, mode: Mode) -> Result<(), String> {
    USED.lock().unwrap().push(golden.to_path_buf());
    let name = golden
        .file_stem()
        .map_or_else(|| "golden".into(), |s| s.to_string_lossy().into_owned());
    let io_err = |e: io::Error| format!("{name}: {e}");
    let actual_path = out_dir.join(format!("{name}.actual.png"));
    let diff_path = out_dir.join(format!("{name}.diff.png"));
    for stale in [&actual_path, &diff_path] {
        let _ = fs::remove_file(stale);
    }

    let existing = read_png(golden);
    if mode == Mode::Update {
        if existing.as_ref().ok() != Some(actual) {
            write_png(golden, actual).map_err(io_err)?;
        }
        return Ok(());
    }

    let existing = match existing {
        Ok(image) => image,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            write_png(&actual_path, actual).map_err(io_err)?;
            return Err(format!(
                "{name}: no golden at {}. Wrote {}. To create it: UPDATE_GOLDENS=1 cargo test",
                golden.display(),
                actual_path.display()
            ));
        }
        Err(e) => return Err(io_err(e)),
    };
    let Err(mismatch) = compare(actual, &existing) else {
        return Ok(());
    };

    write_png(&actual_path, actual).map_err(io_err)?;
    let (what, wrote) = match mismatch {
        Mismatch::Size {
            actual: a,
            golden: g,
        } => (
            format!("is {} x {}, the golden {} x {}", a.0, a.1, g.0, g.1),
            format!("Wrote {}", actual_path.display()),
        ),
        Mismatch::Pixels { differing, first } => {
            let diff = Image {
                width: actual.width,
                height: actual.height,
                grey: (actual.grey.iter().zip(&existing.grey))
                    .map(|(a, g)| if a == g { 255 } else { 0 })
                    .collect(),
            };
            write_png(&diff_path, &diff).map_err(io_err)?;
            (
                format!(
                    "{} from {} (first at ({}, {}))",
                    if differing == 1 {
                        "1 pixel differs".to_string()
                    } else {
                        format!("{} pixels differ", thousands(differing))
                    },
                    golden.display(),
                    first.0,
                    first.1
                ),
                format!(
                    "Wrote {} and {}",
                    actual_path.display(),
                    diff_path.display()
                ),
            )
        }
    };
    Err(format!(
        "{name}: {what}. {wrote}. If the change is intended: UPDATE_GOLDENS=1 cargo test"
    ))
}

/// PNGs under `goldens_dir` that are not in `used`, sorted.
pub fn unused(goldens_dir: &Path, used: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "png") {
                out.push(path);
            }
        }
    }
    let mut all = Vec::new();
    walk(goldens_dir, &mut all);
    all.retain(|p| !used.contains(p));
    all.sort();
    all
}

pub struct Case {
    name: &'static str,
    body: fn() -> Result<(), String>,
}

impl Case {
    pub fn new(name: &'static str, body: fn() -> Result<(), String>) -> Case {
        Case { name, body }
    }
}

/// Runs the cases through libtest-mimic with `test_threads = Some(1)`, which runs them on
/// the calling thread, then exits. Without a filter it also fails on a golden no case checked.
pub fn run(goldens_dir: &Path, cases: Vec<Case>) -> ! {
    let mut args = Arguments::from_args();
    args.test_threads = Some(1);
    let unfiltered = args.filter.is_none() && args.skip.is_empty() && !args.list;
    let trials = cases
        .into_iter()
        .map(|c| Trial::test(c.name, move || (c.body)().map_err(Failed::from)))
        .collect();
    let conclusion = libtest_mimic::run(&args, trials);
    if unfiltered && !conclusion.has_failed() {
        let orphans = unused(goldens_dir, &USED.lock().unwrap());
        if !orphans.is_empty() {
            eprintln!("goldens that no case checked:");
            for p in &orphans {
                eprintln!("  {}", p.display());
            }
            process::exit(101);
        }
    }
    conclusion.exit()
}

/// golden!(image, name) checks tests/goldens/<name>.png of the calling crate, with Mode::from_env().
/// `name` is any string expression. Gives Result<(), String>.
#[macro_export]
macro_rules! golden {
    ($image:expr, $name:expr) => {{
        let name = ::std::string::ToString::to_string(&$name);
        let golden = ::std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/goldens")
            .join(format!("{name}.png"));
        let out = ::std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("mismatches");
        match $crate::Mode::from_env() {
            Ok(mode) => $crate::check(&$image, &golden, &out, mode),
            Err(e) => Err(e),
        }
    }};
}

/// Ok when equal; else an error showing both.
pub fn eq<T: PartialEq + std::fmt::Debug>(actual: T, expected: T) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("actual:   {actual:?}\nexpected: {expected:?}"))
    }
}

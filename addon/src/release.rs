//! The release: the app image and the locale packs one build made, read from a directory.
//!
//! The directory holds `app.bin` and a `locale-<tag>.pack` for each language. Every file is
//! checked at start and kept whole in memory. A file that fails its check stops the add-on: a
//! release is one build's output, so a bad file is a broken build, and offering the rest would
//! hide that until a house lacks a language. No signature is checked here, or required: signing
//! comes later, and the device checks what it is given.

use std::fmt;
use std::path::Path;

use protocol::{Id, Kind, Offer, Tag};

use crate::offer::locale_key;

/// The app slot's size, and the most an app image may be.
pub const APP_MAX: usize = 6_291_456;
/// The `locale` partition's size, and the most a pack may be.
pub const PACK_MAX: usize = 3_670_016;

const APP_FILE: &str = "app.bin";
const PACK_PREFIX: &str = "locale-";
const PACK_SUFFIX: &str = ".pack";

/// A checked file, with what the device is told of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub offer: Offer,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Image").field(&self.offer).finish()
    }
}

#[derive(Debug)]
pub struct Release {
    pub app: Image,
    /// The app's version, for the log.
    pub version: String,
    /// One pack for each tag, in file name order.
    pub packs: Vec<(Tag, Image)>,
}

impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "app {} {} ({} bytes); packs:",
            self.app.offer.id, self.version, self.app.offer.size
        )?;
        if self.packs.is_empty() {
            return write!(f, " none");
        }
        self.packs
            .iter()
            .try_for_each(|(tag, pack)| write!(f, " {tag} {}", pack.offer.id))
    }
}

fn image(kind: Kind, id: Id, bytes: Vec<u8>, max: usize) -> Result<Image, String> {
    if bytes.len() > max {
        return Err(format!(
            "{} bytes, more than the {max} it may be",
            bytes.len()
        ));
    }
    let size = u32::try_from(bytes.len()).map_err(|_| "too large".to_string())?;
    Ok(Image {
        offer: Offer { kind, id, size },
        bytes,
    })
}

/// An app image with its version. Its structure, its appended SHA-256 and its id are checked;
/// a signature sector after it is not required.
pub fn check_app(bytes: Vec<u8>) -> Result<(Image, String), String> {
    // Signing comes later: `Unsigned` is found only after the digest and the padding pass.
    let info = match appimage::verify(&bytes) {
        Err(appimage::Error::Unsigned) => appimage::peek(&bytes),
        other => other,
    }
    .map_err(|e| e.to_string())?;
    let version = info.version.to_string();
    let id = Id::new(info.id);
    Ok((image(Kind::App, id, bytes, APP_MAX)?, version))
}

/// A pack named for `tag` by its file. Its header, its hash and its entries are checked, and its
/// own tag must be the file's.
pub fn check_pack(tag: &str, bytes: Vec<u8>) -> Result<(Tag, Image), String> {
    if tag.is_empty() {
        return Err("the tag in the file name is empty".into());
    }
    let named = Tag::new(tag).ok_or(if tag.len() > protocol::TAG_MAX {
        "the tag in the file name is too long"
    } else {
        "the tag in the file name has characters that are not letters, digits and '-'"
    })?;
    if locale_key(tag).is_none() {
        return Err(format!("the tag {tag:?} in the file name is not a locale"));
    }
    let header = localepack::peek(&bytes).map_err(|e| e.to_string())?;
    localepack::parse(&bytes).map_err(|e| e.to_string())?;
    if header.tag.as_str() != tag {
        return Err(format!(
            "the pack's own tag is {:?}, not the file name's",
            header.tag.as_str()
        ));
    }
    let id = Id::new(header.id());
    Ok((named, image(Kind::Locale, id, bytes, PACK_MAX)?))
}

/// A problem for each pack whose tag is the same locale as an earlier one's, since two files
/// for one locale would leave the device's pack to the file order.
fn same_locale(packs: &[(Tag, Image)]) -> Vec<String> {
    let keys: Vec<Option<String>> = packs.iter().map(|(t, _)| locale_key(t.as_str())).collect();
    let mut problems = Vec::new();
    for (i, (tag, _)) in packs.iter().enumerate() {
        if let Some(first) = (0..i).find(|&j| keys[j] == keys[i]) {
            problems.push(format!(
                "{PACK_PREFIX}{tag}{PACK_SUFFIX}: the same locale as {PACK_PREFIX}{}{PACK_SUFFIX}",
                packs[first].0
            ));
        }
    }
    problems
}

/// Reads and checks every file of the release. All the bad files are reported, one line each.
pub fn read(dir: &Path) -> Result<Release, Vec<String>> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| vec![format!("cannot read the release directory: {e}")])?;
    let mut problems = Vec::new();
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(e) => names.push(e.file_name().to_string_lossy().into_owned()),
            Err(e) => problems.push(format!("cannot list the release directory: {e}")),
        }
    }
    names.sort();
    let mut app = None;
    let mut packs: Vec<(Tag, Image)> = Vec::new();
    for name in names {
        let tag = name
            .strip_prefix(PACK_PREFIX)
            .and_then(|rest| rest.strip_suffix(PACK_SUFFIX));
        if name != APP_FILE && tag.is_none() {
            problems.push(format!("{name}: not part of a release"));
            continue;
        }
        let checked = std::fs::read(dir.join(&name))
            .map_err(|e| format!("cannot read it: {e}"))
            .and_then(|bytes| match tag {
                Some(tag) => check_pack(tag, bytes).map(|pack| (None, Some(pack))),
                None => check_app(bytes).map(|app| (Some(app), None)),
            });
        match checked {
            Ok((a, p)) => {
                app = a.or(app);
                packs.extend(p);
            }
            Err(why) => problems.push(format!("{name}: {why}")),
        }
    }
    problems.extend(same_locale(&packs));
    if app.is_none() {
        problems.push(format!("{APP_FILE}: missing"));
    }
    match app {
        Some((app, version)) if problems.is_empty() => Ok(Release {
            app,
            version,
            packs,
        }),
        _ => Err(problems),
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    const ELF: [u8; 16] = [7; 16];

    /// An unsigned image as espflash writes one: header, one segment starting with the
    /// descriptor, the checksum row and the appended digest.
    fn app_with(project: &str) -> Vec<u8> {
        app_of(project, 356)
    }

    /// The same, with a first segment of `segment` bytes (at least 356).
    fn app_of(project: &str, segment: usize) -> Vec<u8> {
        let mut out = vec![0u8; 24];
        out[0] = 0xE9;
        out[1] = 1;
        out[12] = 9;
        out[23] = 1;
        out.extend(0x3c02_0020_u32.to_le_bytes());
        out.extend((segment as u32).to_le_bytes());
        let mut first = vec![0u8; segment];
        first[..4].copy_from_slice(&0xABCD_5432_u32.to_le_bytes());
        first[16..26].copy_from_slice(b"0.1.0-test");
        first[48..48 + project.len()].copy_from_slice(project.as_bytes());
        first[144..144 + 16].copy_from_slice(&ELF);
        out.extend(first);
        out.resize((out.len() + 1).next_multiple_of(16), 0);
        let digest = Sha256::digest(&out);
        out.extend_from_slice(&digest);
        out
    }

    fn app() -> Vec<u8> {
        app_with("inkdash")
    }

    fn pack(tag: &str) -> Vec<u8> {
        let font = localepack::Font {
            name: "sans-400",
            bytes: b"font",
        };
        localepack::pack(tag, "test", &[font], &[]).unwrap()
    }

    #[test]
    fn a_good_app_has_its_id_and_version() {
        let (image, version) = check_app(app()).unwrap();
        assert_eq!(version, "0.1.0-test");
        assert_eq!(image.offer.kind, Kind::App);
        assert_eq!(image.offer.id, Id::new(ELF));
        assert_eq!(image.offer.size as usize, image.bytes.len());
    }

    #[test]
    fn bad_apps_are_refused_for_their_reason() {
        let mut flipped = app();
        flipped[40] ^= 1;
        let cut = app()[..app().len() - 10].to_vec();
        for (name, bytes, said) in [
            ("flipped", flipped, "SHA-256"),
            ("cut", cut, "short"),
            ("project", app_with("other"), "inkdash"),
            ("empty", Vec::new(), "short"),
        ] {
            let err = check_app(bytes).unwrap_err();
            assert!(err.contains(said), "{name}: {err}");
        }
    }

    #[test]
    fn an_app_over_its_slot_is_refused_for_its_size() {
        // Well formed and digested, so only its size is wrong.
        let big = app_of("inkdash", APP_MAX + 1);
        assert!(matches!(
            appimage::verify(&big),
            Err(appimage::Error::Unsigned)
        ));
        let err = check_app(big).unwrap_err();
        assert!(err.contains("more than the 6291456 it may be"), "{err}");
    }

    #[test]
    fn a_good_pack_has_its_tag_and_id() {
        let bytes = pack("pt-BR");
        let (tag, image) = check_pack("pt-BR", bytes.clone()).unwrap();
        assert_eq!(tag.as_str(), "pt-BR");
        assert_eq!(image.offer.kind, Kind::Locale);
        assert_eq!(image.offer.id.as_bytes()[..], bytes[4..20]);
    }

    #[test]
    fn bad_packs_are_refused_for_their_reason() {
        let mut flipped = pack("de");
        *flipped.last_mut().unwrap() ^= 1;
        let mut other_format = pack("de");
        other_format[40] = 2;
        let hash = Sha256::digest(&other_format[36..]);
        other_format[4..36].copy_from_slice(&hash);
        for (name, tag, bytes, said) in [
            ("flipped", "de", flipped, "hash"),
            ("tag", "fr", pack("de"), "own tag"),
            ("no name", "", pack("de"), "empty"),
            ("not a locale", "x", pack("de"), "not a locale"),
            (
                "underscore",
                "pt_BR",
                pack("de"),
                "not letters, digits and '-'",
            ),
            (
                "too long",
                "abcdefghijklmnopqrstuvwxyz0123456789",
                pack("de"),
                "too long",
            ),
            ("not a pack", "de", app(), "no locale pack"),
            ("format", "de", other_format, "format 2"),
        ] {
            let err = check_pack(tag, bytes).unwrap_err();
            assert!(err.contains(said), "{name}: {err}");
        }
    }

    /// A temporary directory, removed when dropped.
    struct TempDir(std::path::PathBuf);

    impl std::ops::Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str, files: &[(&str, Vec<u8>)]) -> TempDir {
        let dir =
            std::env::temp_dir().join(format!("inkdash-release-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, bytes) in files {
            std::fs::write(dir.join(file), bytes).unwrap();
        }
        TempDir(dir)
    }

    #[test]
    fn a_release_reads_its_app_and_packs() {
        let path = dir(
            "good",
            &[
                ("locale-en.pack", pack("en")),
                ("app.bin", app()),
                ("locale-de.pack", pack("de")),
            ],
        );
        let release = read(&path).unwrap();
        let tags: Vec<_> = release.packs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(tags, ["de", "en"]);
        assert!(
            release
                .to_string()
                .starts_with("app 0707070707070707 0.1.0-test")
        );
    }

    #[test]
    fn every_bad_file_is_reported_and_none_is_skipped() {
        let path = dir(
            "bad",
            &[
                ("app.bin", app()),
                ("locale-de.pack", pack("fr")),
                ("locale-en.pack", vec![0; 10]),
                ("notes.txt", Vec::new()),
            ],
        );
        let problems = read(&path).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].starts_with("locale-de.pack: "));
        assert!(problems[1].starts_with("locale-en.pack: "));
        assert_eq!(problems[2], "notes.txt: not part of a release");
    }

    #[test]
    fn a_missing_app_is_listed_with_the_file_problems() {
        let path = dir("no-app-bad", &[("locale-en.pack", vec![0; 10])]);
        let problems = read(&path).unwrap_err();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].starts_with("locale-en.pack: "));
        assert_eq!(problems[1], "app.bin: missing");
    }

    #[test]
    fn two_packs_for_one_locale_are_an_error() {
        // A case-insensitive file system cannot hold both files, so this checks the tags.
        let img = Image {
            offer: Offer {
                kind: Kind::Locale,
                id: Id::new([1; 16]),
                size: 1,
            },
            bytes: vec![0],
        };
        let tag = |t| Tag::new(t).unwrap();
        let packs = [
            (tag("pt-BR"), img.clone()),
            (tag("de"), img.clone()),
            (tag("pt-br"), img),
        ];
        assert_eq!(
            same_locale(&packs),
            ["locale-pt-br.pack: the same locale as locale-pt-BR.pack"]
        );
    }

    #[test]
    fn a_tag_that_is_not_a_locale_is_listed_with_the_rest() {
        let path = dir(
            "not-locale",
            &[
                ("app.bin", app()),
                ("locale-x.pack", pack("x")),
                ("locale-de.pack", pack("fr")),
            ],
        );
        let problems = read(&path).unwrap_err();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[1].contains("not a locale"), "{problems:?}");
    }

    #[test]
    fn a_release_needs_its_app_and_a_directory() {
        let only_packs = dir("no-app", &[("locale-en.pack", pack("en"))]);
        assert_eq!(read(&only_packs).unwrap_err(), ["app.bin: missing"]);
        assert!(read(&only_packs.join("absent")).is_err());
    }

    #[test]
    fn a_release_without_packs_is_allowed() {
        let release = read(&dir("app-only", &[("app.bin", app())])).unwrap();
        assert!(release.packs.is_empty());
        assert!(release.to_string().ends_with("packs: none"));
    }
}

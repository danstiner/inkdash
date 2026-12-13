//! The device's own strings, by key: the pack's, or else the built-in English.

use slint::ComponentHandle;

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

/// The text of `key`: the pack's, or the built-in English if there is no pack or it lacks the
/// key. Allocates nothing.
pub fn text<'a>(pack: Option<localepack::Strings<'a>>, key: Key) -> &'a str {
    pack.and_then(|p| p.get(key as usize))
        .unwrap_or(ENGLISH[key as usize])
}

/// Gives every string to the app's `Strings` global, from `pack` if it has any.
pub fn set(app: &crate::App, pack: Option<localepack::Strings<'_>>) {
    publish(app, |key| text(pack, key));
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &[(&str, &str)] = include!("../strings.in");

    fn pack_of(strings: &[Option<&str>]) -> Vec<u8> {
        localepack::pack("xx", "test", &[], strings).unwrap()
    }

    #[test]
    fn the_enum_and_the_array_follow_strings_in() {
        assert_eq!(KEYS.len(), LIST.len());
        for (i, &(name, english)) in LIST.iter().enumerate() {
            assert_eq!(KEYS[i] as usize, i);
            assert_eq!(NAMES[i], name);
            assert_eq!(ENGLISH[i], english);
        }
        assert_eq!(text(None, Key::Offline), "Offline");
    }

    #[test]
    fn a_pack_with_the_key_gives_its_text() {
        let bytes = pack_of(&[Some("Fora de linha")]);
        let pack = localepack::parse(&bytes).unwrap();
        assert_eq!(text(pack.strings(), Key::Offline), "Fora de linha");
    }

    #[test]
    fn a_pack_without_the_key_gives_english() {
        for strings in [&[None][..], &[]] {
            let bytes = pack_of(strings);
            let pack = localepack::parse(&bytes).unwrap();
            assert_eq!(text(pack.strings(), Key::Offline), "Offline");
        }
    }

    #[test]
    fn no_pack_gives_english() {
        assert_eq!(text(None, Key::Offline), "Offline");
    }

    #[test]
    fn this_builds_pack_carries_the_english() {
        let pack = localepack::parse(crate::fonts::PACK).unwrap();
        for key in KEYS {
            assert_eq!(
                pack.strings().unwrap().get(key as usize),
                Some(ENGLISH[key as usize])
            );
        }
    }
}

use std::fmt;

/// The most bytes of a build's version a device keeps.
pub const BUILD_MAX: usize = 24;

/// Which build of the software on the other end of the link this is, as `version+commit`:
/// a fixed-size text, so the device keeps it without allocating.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Build {
    bytes: [u8; BUILD_MAX],
    len: u8,
}

impl Build {
    /// The text itself, cut at a character boundary when it is longer than [`BUILD_MAX`]; the
    /// flag says it was cut, for the caller to log.
    pub fn new(text: &str) -> (Build, bool) {
        let mut end = text.len().min(BUILD_MAX);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0; BUILD_MAX];
        bytes[..end].copy_from_slice(&text.as_bytes()[..end]);
        let build = Build {
            bytes,
            len: end as u8,
        };
        (build, end < text.len())
    }

    pub fn as_str(&self) -> &str {
        // The bytes are a prefix of a `&str` cut at a character boundary.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl fmt::Display for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Build({:?})", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_that_fits() {
        let (build, cut) = Build::new("0.1.0+abc1234");
        assert_eq!((build.as_str(), cut), ("0.1.0+abc1234", false));
        assert_eq!(build.to_string(), "0.1.0+abc1234");
        let exact = "a".repeat(BUILD_MAX);
        let (build, cut) = Build::new(&exact);
        assert_eq!((build.as_str(), cut), (exact.as_str(), false));
    }

    #[test]
    fn says_when_it_cut() {
        let (build, cut) = Build::new("0.1.0+abc1234-dirty-and-then-some");
        assert!(cut);
        assert_eq!(build.as_str(), "0.1.0+abc1234-dirty-and-");
        assert_eq!(build.as_str().len(), BUILD_MAX);
    }

    #[test]
    fn cuts_between_characters() {
        let text = format!("{}é", "a".repeat(BUILD_MAX - 1));
        let (build, cut) = Build::new(&text);
        assert!(cut);
        assert_eq!(build.as_str(), "a".repeat(BUILD_MAX - 1));
    }

    #[test]
    fn empty_is_empty() {
        let (build, cut) = Build::new("");
        assert!(build.is_empty() && !cut);
        assert_eq!(build.as_str(), "");
    }
}

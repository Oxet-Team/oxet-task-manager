//! Versions such as `0.3.10` or `0.3.11-beta.1`, compared by number.

use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    numbers: [u32; 3],
    /// `None` for a finished release, `Some(n)` for `-beta.n` (`n >= 1`).
    beta: Option<u32>,
}

fn plain_u32(part: &str) -> Option<u32> {
    let plain = !part.is_empty()
        && part.bytes().all(|byte| byte.is_ascii_digit())
        && (part == "0" || !part.starts_with('0'));
    plain.then(|| part.parse().ok()).flatten()
}

impl Version {
    /// The version of this program.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self {
            numbers: [0; 3],
            beta: None,
        })
    }

    pub fn is_beta(self) -> bool {
        self.beta.is_some()
    }

    /// Three plain numbers, optionally followed by `-beta.<n>` (`n >= 1`).
    /// Strict because the text also becomes part of an address and a folder name.
    pub fn parse(text: &str) -> Option<Self> {
        let (core, suffix) = match text.split_once('-') {
            Some((core, suffix)) => (core, Some(suffix)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let mut numbers = [0; 3];
        for number in &mut numbers {
            *number = plain_u32(parts.next()?)?;
        }
        if parts.next().is_some() {
            return None;
        }
        let beta = match suffix {
            None => None,
            Some(suffix) => {
                let n = plain_u32(suffix.strip_prefix("beta.")?)?;
                Some((n >= 1).then_some(n)?)
            }
        };
        Some(Self { numbers, beta })
    }

    pub(crate) fn from_tag(tag: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix('v')?)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers
            .cmp(&other.numbers)
            .then_with(|| match (self.beta, other.beta) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        match self.beta {
            Some(n) => write!(f, "{major}.{minor}.{patch}-beta.{n}"),
            None => write!(f, "{major}.{minor}.{patch}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("0.3.10") > version("0.3.9"));
        assert!(version("0.4.0") > version("0.3.99"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert!(version("0.3.11-beta.1") > version("0.3.10"));
        assert!(version("0.3.11-beta.2") > version("0.3.11-beta.1"));
        assert!(version("0.3.11-beta.10") > version("0.3.11-beta.2"));
        assert!(version("0.3.11") > version("0.3.11-beta.10"));
        assert!(version("0.3.12-beta.1") > version("0.3.11"));
        assert_eq!(version("0.3.10").to_string(), "0.3.10");
        assert_eq!(version("0.3.11-beta.2").to_string(), "0.3.11-beta.2");
        assert!(!version("0.3.10").is_beta());
        assert!(version("0.3.11-beta.1").is_beta());
    }

    #[test]
    fn only_plain_and_beta_versions_are_read() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1..3",
            "v1.2.3",
            "1.2.3-beta",
            "1.2.3-beta.0",
            "1.2.3-beta.01",
            "1.2.3-beta.1.2",
            "1.2.3-beta.1-extra",
            "1.2.3-alpha.1",
            "+1.2.3",
            "1.02.3",
            "1.2.99999999999",
            "../1.2.3",
            "1.2.3/",
            " 1.2.3",
        ] {
            assert_eq!(Version::parse(text), None, "{text:?}");
        }
        assert_eq!(Version::from_tag("v0.3.10"), Version::parse("0.3.10"));
        assert_eq!(
            Version::from_tag("v0.3.11-beta.1"),
            Version::parse("0.3.11-beta.1")
        );
        assert_eq!(Version::from_tag("0.3.10"), None);
    }

    #[test]
    fn this_program_has_a_version() {
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }
}

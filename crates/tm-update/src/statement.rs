//! `update.json`, which is part of each release: what the installer of a
//! version must look like. Signing this and not only the installer keeps an
//! old installer from being passed off as a new version.

use serde::Deserialize;

use crate::crypto::{PublicKey, Sha256, from_hex, is_signed};
use crate::{Problem, Version};

/// Larger than any real installer.
const MAX_SIZE: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub version: Version,
    pub(crate) size: u64,
    pub(crate) sha256: Sha256,
}

#[derive(Deserialize)]
struct Text {
    version: String,
    size: u64,
    sha256: String,
}

impl Statement {
    /// Without a signature, for the tests of the interface.
    #[doc(hidden)]
    pub fn for_tests(version: &str) -> Self {
        Self {
            version: Version::parse(version).expect("a version"),
            size: 1,
            sha256: Sha256::default(),
        }
    }

    /// Nothing in the text is used before the signature is checked.
    pub(crate) fn read(text: &[u8], signature: &[u8], key: &PublicKey) -> Result<Self, Problem> {
        if !is_signed(text, signature, key) {
            return Err(Problem::Signature);
        }
        let text: Text = serde_json::from_slice(text).map_err(|_| Problem::Answer)?;
        Ok(Self {
            version: Version::parse(&text.version).ok_or(Problem::Answer)?,
            size: Some(text.size)
                .filter(|size| (1..=MAX_SIZE).contains(size))
                .ok_or(Problem::Answer)?,
            sha256: from_hex(&text.sha256).ok_or(Problem::Answer)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::tests::TestKey;

    #[test]
    fn only_a_signed_statement_that_makes_sense_is_read() {
        let key = TestKey::new();
        let read = |text: &str| {
            Statement::read(text.as_bytes(), &key.sign(text.as_bytes()), &key.public())
        };
        let hash = "ab".repeat(32);
        let text = format!(r#"{{"version":"1.2.3","size":5,"sha256":"{hash}"}}"#);
        let statement = read(&text).unwrap();
        assert_eq!(statement.version.to_string(), "1.2.3");
        assert_eq!((statement.size, statement.sha256), (5, [0xab; 32]));

        let other = TestKey::new().sign(text.as_bytes());
        let refused = Statement::read(text.as_bytes(), &other, &key.public());
        assert_eq!(refused, Err(Problem::Signature));
        for wrong in [
            text.replace("1.2.3", "../../x"),
            text.replace(":5", ":0"),
            text.replace(":5", ":999999999999"),
            text.replace("abab", "ab"),
            "[]".into(),
        ] {
            assert_eq!(read(&wrong), Err(Problem::Answer), "{wrong}");
        }
    }

    /// Made with PowerShell the way the release does it, to notice if the two
    /// ever disagree about the format.
    #[test]
    fn a_statement_signed_by_the_release_script_is_read() {
        let key = from_hex(include_str!("../tests/key.txt").trim()).unwrap();
        let text = include_bytes!("../tests/update.json");
        let signature = include_bytes!("../tests/update.json.sig");
        let statement = Statement::read(text, signature, &key).unwrap();
        assert_eq!(statement.version.to_string(), "9.8.7");
        assert_eq!(statement.size, 5);
    }
}

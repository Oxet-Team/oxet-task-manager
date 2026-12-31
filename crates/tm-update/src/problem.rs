//! What can go wrong, in words for the person who uses Oxet.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No connection, with the Windows error.
    Offline(u32),
    /// GitHub answered with something else than the file.
    Status(u32),
    /// The answer makes no sense, or is much too large.
    Answer,
    /// Not signed with Oxet's update key.
    Signature,
    /// Signed, but the installer is not the one that was signed.
    Damaged,
    /// Reading or writing on this PC failed.
    Disk(String),
}

impl From<std::io::Error> for Problem {
    fn from(error: std::io::Error) -> Self {
        Self::Disk(error.to_string())
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline(code) => write!(
                f,
                "Could not reach GitHub. Check your internet connection. (Error {code})"
            ),
            Self::Status(403 | 429) => {
                write!(f, "GitHub is limiting requests right now. Try again later.")
            }
            Self::Status(code) => write!(f, "GitHub answered with error {code}. Try again later."),
            Self::Answer => write!(
                f,
                "GitHub sent an answer Oxet cannot read. Try again later."
            ),
            Self::Signature => write!(
                f,
                "The new version does not have Oxet's signature, so it was refused. Nothing was installed."
            ),
            Self::Damaged => write!(
                f,
                "The downloaded installer is damaged or was changed, so it was deleted. Nothing was installed."
            ),
            Self::Disk(error) => write!(f, "Could not save or open the update: {error}"),
        }
    }
}

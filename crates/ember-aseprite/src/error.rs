//! What can be wrong with an Aseprite file.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AseError {
    /// The bytes are not an Aseprite file (wrong magic number).
    NotAseprite,
    /// The file ends before a part that must be there: what was read.
    Truncated(&'static str),
    /// Something the file says makes no sense (a bad size, a bad
    /// pixel count).
    Corrupt(String),
    /// A valid file this reader does not take (a colour depth it does not
    /// know).
    Unsupported(String),
    /// The canvas, or all its frames together, is bigger than the reader
    /// allows.
    TooBig(String),
}

impl fmt::Display for AseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAseprite => write!(f, "not an Aseprite file"),
            Self::Truncated(what) => write!(f, "Aseprite file ends early, reading {what}"),
            Self::Corrupt(m) => write!(f, "Aseprite file is damaged: {m}"),
            Self::Unsupported(m) => write!(f, "Aseprite file not supported: {m}"),
            Self::TooBig(m) => write!(f, "Aseprite file is too big: {m}"),
        }
    }
}

impl std::error::Error for AseError {}

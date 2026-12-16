// SPDX-License-Identifier: GPL-3.0-only
use std::{fmt, io};

/// Failure while reading, decoding or assembling a DEX.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The caller requested cooperative cancellation.
    Cancelled,
    /// Invalid APK archive or DEX entry.
    Apk(String),
    /// Compiled resource table reading or editing failed.
    Resources(String),
    /// Compiled manifest parsing, validation or editing failed.
    Manifest(String),
    /// Key loading, APK signing or signature verification failed.
    Signing(String),
    /// Filesystem error, including an existing output.
    Io(io::Error),
    /// DEX parsing, assembly or verification failed.
    Dex(String),
    /// A Smali source could not be parsed.
    Smali(String),
    /// Invalid source directory, class descriptor or version file.
    InvalidInput(&'static str),
    /// The requested index is outside the class table.
    ClassIndex(usize),
    /// No class has this exact DEX descriptor.
    ClassNotFound(String),
    /// Two sources define the same class.
    DuplicateClass(String),
    /// This numeric version cannot be assembled.
    UnsupportedVersion(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Operation cancelled"),
            Self::Signing(s) => write!(f, "Signing error: {s}"),
            Self::Manifest(s) => write!(f, "Manifest error: {s}"),
            Self::Resources(s) => write!(f, "Resource error: {s}"),
            Self::Apk(s) => write!(f, "APK error: {s}"),
            Self::Io(e) => e.fmt(f),
            Self::Dex(s) => write!(f, "DEX error: {s}"),
            Self::Smali(s) => write!(f, "Smali error: {s}"),
            Self::InvalidInput(s) => f.write_str(s),
            Self::ClassIndex(i) => write!(f, "Unknown class index {i}"),
            Self::ClassNotFound(s) => write!(f, "Unknown class {s}"),
            Self::DuplicateClass(s) => write!(f, "Duplicate class {s}"),
            Self::UnsupportedVersion(n) => write!(f, "Cannot assemble DEX version {n:03}"),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<crate::engine::dex::error::DexError> for Error {
    fn from(e: crate::engine::dex::error::DexError) -> Self {
        Self::Dex(e.to_string())
    }
}

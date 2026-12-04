//! Fingerprint template extraction and matching, reproducing SourceAFIS for Java 3.18.1 exactly.

// Internal modules: `pub` under `stages` for the parity tests, private otherwise. Spelled out per module (no macro) so
// rustfmt sees the files; the `expect` flags its own removal once the public API uses the whole module.
#[cfg(feature = "stages")]
pub mod geometry;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod geometry;
#[cfg(feature = "stages")]
pub mod grid;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod grid;
#[cfg(feature = "stages")]
pub mod java_heap;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod java_heap;
#[cfg(feature = "stages")]
pub mod numeric;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod numeric;
#[cfg(feature = "stages")]
pub mod template;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod template;

#[cfg(feature = "python")]
mod python;

use std::fmt;

/// Why an input was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Template bytes that are not a valid SourceAFIS template.
    Template(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(reason) => write!(f, "not a valid SourceAFIS template: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

//! Fingerprint template extraction and matching, reproducing SourceAFIS for Java 3.18.1 exactly.

// Internal modules: `pub` under `stages` for the parity tests, private otherwise. Spelled out per module (no macro) so
// rustfmt sees the files; the `expect` flags its own removal once the public API uses the whole module.
#[cfg(feature = "stages")]
pub mod extract;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod extract;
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
mod java_heap;
#[cfg(feature = "stages")]
pub mod matcher;
#[cfg(not(feature = "stages"))]
mod matcher;
#[cfg(feature = "stages")]
pub mod numeric;
#[cfg(not(feature = "stages"))]
#[expect(dead_code, reason = "wired into the public API by a later task")]
mod numeric;
#[cfg(feature = "stages")]
pub mod template;
#[cfg(not(feature = "stages"))]
mod template;

#[cfg(feature = "python")]
mod python;

use std::fmt;

use template::Searchable;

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

/// A fingerprint template, ready to match. Immutable, and safe to share across threads.
#[derive(Clone, Debug)]
pub struct Template {
    /// Its features are exactly what `to_bytes` writes, as Java writes its search template's.
    searchable: Searchable,
}

impl Template {
    /// Reads template bytes, Java's or this crate's, as Java does: minutiae re-sorted, edge table built.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        Ok(Self {
            searchable: Searchable::new(template::persist::decode(bytes)?),
        })
    }

    /// The template in Java's CBOR layout.
    pub fn to_bytes(&self) -> Vec<u8> {
        template::persist::encode(&self.searchable.features)
    }
}

/// A probe template prepared to score candidates against.
#[derive(Clone, Debug)]
pub struct Matcher {
    probe: matcher::Probe,
}

impl Matcher {
    pub fn new(probe: &Template) -> Self {
        Self {
            probe: matcher::Probe::new(&probe.searchable),
        }
    }

    /// Similarity of `candidate` to the probe, bit-identical to Java's; 0 for templates that don't match at all.
    pub fn score(&self, candidate: &Template) -> f64 {
        matcher::best(&self.probe, &candidate.searchable).0
    }
}

// The Python layer shares both across threads with the GIL released.
const _: fn() = || {
    fn shareable<T: Send + Sync>() {}
    shareable::<Template>();
    shareable::<Matcher>();
};

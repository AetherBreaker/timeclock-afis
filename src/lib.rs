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

#[cfg(feature = "python")]
mod python;

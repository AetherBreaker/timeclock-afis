//! Fingerprint template extraction and matching, reproducing SourceAFIS for Java 3.18.1 exactly.

/// Declares internal modules: `pub` under the `stages` feature, so the parity tests can drive each stage, and
/// crate-private otherwise, so published builds expose only the public API.
macro_rules! internal_modules {
    ($($name:ident),* $(,)?) => {$(
        #[cfg(feature = "stages")]
        pub mod $name;
        #[cfg(not(feature = "stages"))]
        mod $name;
    )*};
}

internal_modules!(geometry, grid, java_heap, numeric);

#[cfg(feature = "python")]
mod python;

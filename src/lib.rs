//! Fingerprint template extraction and matching, reproducing SourceAFIS for Java 3.18.1's templates and scores. libm's
//! sin, cos and pow (`numeric`) and a plain contrast average (`extract::segmentation`) replace Java's exact forms
//! without changing any template or score in the parity checks; 0.1.0 is Java-exact by construction.

// Internal modules: `pub` under `stages` for the parity tests, private otherwise. Spelled out per module (no macro) so
// rustfmt sees the files.
#[cfg(feature = "stages")]
pub mod extract;
#[cfg(not(feature = "stages"))]
mod extract;
#[cfg(feature = "stages")]
pub mod geometry;
#[cfg(not(feature = "stages"))]
mod geometry;
#[cfg(feature = "stages")]
pub mod grid;
#[cfg(not(feature = "stages"))]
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
mod numeric;
#[cfg(feature = "stages")]
pub mod template;
#[cfg(not(feature = "stages"))]
mod template;

mod cancel;
#[cfg(feature = "python")]
mod python;

#[cfg(panic = "abort")]
compile_error!(
    "timeclock-afis needs panic = \"unwind\": a cancel unwinds out of the work, which would end an aborting process"
);

use std::fmt;

pub use cancel::{Cancel, Cancelled, with_cancel};
use template::Searchable;

/// Why an input was rejected.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Template bytes that are not a valid SourceAFIS template.
    Template(String),
    /// Pixels that do not form an image Java extracts from: an empty side, a pixel count other than width × height, a
    /// side that rescales to 0, or a size whose arrays Java cannot allocate or index, before or after rescaling.
    ImageSize(String),
    /// A dpi outside Java's accepted 20 to 20,000.
    Dpi(f64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(reason) => write!(f, "not a valid SourceAFIS template: {reason}"),
            Self::ImageSize(reason) => write!(f, "unusable image size: {reason}"),
            Self::Dpi(dpi) => write!(f, "dpi {dpi} outside the accepted 20 to 20000"),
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
    /// Extracts a template from raw 8-bit grey pixels (row-major, one byte each) scanned at `dpi`, as Java's
    /// `FingerprintTemplate(FingerprintImage)` does.
    ///
    /// Fails, before any work, where Java throws: a dpi outside 20..=20000 (NaN included, which Java's range check
    /// passes but its rescaling turns into an empty image), an empty side or a pixel count other than
    /// `width * height`, a side beyond Java's `int`, a side that rescales to 0, and a size, before or after rescaling,
    /// whose arrays Java cannot allocate or index (see `extract::image::scaled_size`).
    pub fn from_image(pixels: &[u8], width: u32, height: u32, dpi: f64) -> Result<Self, Error> {
        if !(20.0..=20_000.0).contains(&dpi) {
            return Err(Error::Dpi(dpi));
        }
        let (width, height) = (width as usize, height as usize);
        let int = |side: usize| i32::try_from(side).is_ok_and(|side| side > 0);
        // Java checks the length against a wrapped `int` product, which a shorter array can match; decoding then reads
        // past that array and throws, so checking the true product rejects the same inputs. Lengths past HotSpot's
        // array limit, which no Java caller can hold, are `scaled_size`'s.
        if !int(width) || !int(height) || width.checked_mul(height) != Some(pixels.len()) {
            return Err(Error::ImageSize(format!(
                "{} pixels for {width}x{height}",
                pixels.len()
            )));
        }
        if extract::image::scaled_size(width, height, dpi).is_none() {
            return Err(Error::ImageSize(format!(
                "{width}x{height} at {dpi} dpi is a size Java cannot extract from"
            )));
        }
        Ok(Self {
            searchable: Searchable::new(extract::features(pixels, width, height, dpi)),
        })
    }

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

    /// The stored width, in the template's own 500-dpi pixels.
    pub fn width(&self) -> i32 {
        self.searchable.features.width
    }

    /// The stored height, in the template's own 500-dpi pixels.
    pub fn height(&self) -> i32 {
        self.searchable.features.height
    }

    /// Each minutia's position and direction (radians in `[0, 2π)`), in stored order.
    pub fn minutiae(&self) -> impl ExactSizeIterator<Item = (i32, i32, f32)> + '_ {
        self.searchable
            .features
            .minutiae
            .iter()
            .map(|minutia| (minutia.position.x, minutia.position.y, minutia.direction))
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

    /// Similarity of `candidate` to the probe, as Java scores it; 0 for templates that don't match at all.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Odd sizes and dpi extremes: what Java rejects is an `Err`, never a panic; the extremes it accepts extract.
    #[test]
    fn from_image_rejects_bad_dpi_and_size() {
        let pixels = vec![128; 64];
        for dpi in [19.9, 20_000.1, -500.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(Template::from_image(&pixels, 8, 8, dpi), Err(Error::Dpi(_))),
                "dpi {dpi}"
            );
        }
        for (width, height, count) in [(0, 8, 0), (8, 0, 0), (0, 0, 0), (8, 8, 63), (8, 8, 65)] {
            assert!(
                matches!(
                    Template::from_image(&vec![128; count], width, height, 500.0),
                    Err(Error::ImageSize(_))
                ),
                "{count} pixels for {width}x{height}"
            );
        }
        // At 20,000 dpi a side under 20 pixels rounds to 0, where Java fails inside its pipeline.
        for (width, height) in [(1, 1), (19, 40), (40, 19)] {
            assert!(
                matches!(
                    Template::from_image(
                        &vec![128; width * height],
                        width as u32,
                        height as u32,
                        20_000.0
                    ),
                    Err(Error::ImageSize(_))
                ),
                "{width}x{height}"
            );
        }
        for (width, height, dpi) in [
            (40, 40, 20_000.0),
            (1, 1, 20.0),
            (1, 1, 500.0),
            (8, 8, 500.0),
        ] {
            let template =
                Template::from_image(&vec![128; width * height], width as u32, height as u32, dpi)
                    .unwrap_or_else(|e| panic!("{width}x{height} at {dpi} dpi: {e}"));
            assert!(
                template.searchable.features.minutiae.is_empty(),
                "{width}x{height} at {dpi} dpi"
            );
        }
    }

    /// Sizes Java cannot extract from are rejected before any work: an input or rescaled array past HotSpot's limit, or
    /// a side where a block-map bound before the last wraps `int`. Both sides of each limit are checked on the size
    /// alone, without extracting; then the widest accepted strip is extracted.
    #[test]
    fn from_image_rejects_sizes_java_cannot_extract() {
        use extract::image::scaled_size;
        for (width, height, dpi) in [
            (1311, 1311, 20.0),
            (179_481, 1, 500.0),
            (1, 179_481, 500.0),
            (179_490, 20, 500.0),
        ] {
            assert!(
                matches!(
                    Template::from_image(
                        &vec![128; width * height],
                        width as u32,
                        height as u32,
                        dpi
                    ),
                    Err(Error::ImageSize(_))
                ),
                "{width}x{height} at {dpi} dpi"
            );
        }
        // The orientation field's 2 * width * height doubles within HotSpot's limit: a scaled area of at most 2^30 - 2,
        // whose factorisations all need a side past the block-map limit, so the closest accepted area is 2^30 - 4.
        assert_eq!(scaled_size(32_766, 32_770, 500.0), Some((32_766, 32_770)));
        assert_eq!(scaled_size(32_767, 32_769, 500.0), None);
        assert_eq!(scaled_size(1310, 1310, 20.0), Some((32_750, 32_750)));
        assert_eq!(scaled_size(1311, 1311, 20.0), None);
        // The input's width * height within HotSpot's limit, where the rescaled size alone would pass: 2^31 - 2 pixels
        // (an exact factorisation) is rejected, 2^31 - 4 accepted (2^31 - 3 needs a side past the block-map limit).
        assert_eq!(scaled_size(42_966, 49_981, 1000.0), None);
        assert_eq!(scaled_size(46_341, 46_341, 1000.0), None);
        assert_eq!(scaled_size(8356, 256_999, 1000.0), Some((4178, 128_500)));
        assert_eq!(scaled_size(46_340, 46_340, 1000.0), Some((23_170, 23_170)));
        // Block-map bounds before the last within `int`: a side of at most 179,480.
        assert_eq!(scaled_size(179_480, 1, 500.0), Some((179_480, 1)));
        assert_eq!(scaled_size(1, 179_480, 500.0), Some((1, 179_480)));
        assert_eq!(scaled_size(179_481, 1, 500.0), None);
        assert_eq!(scaled_size(1, 179_481, 500.0), None);
        // The widest accepted strip, its last block bound wrapped, extracts without panicking.
        let strip = Template::from_image(&vec![128; 179_480], 179_480, 1, 500.0).unwrap();
        assert!(strip.searchable.features.minutiae.is_empty());
    }

    /// Blank scans give templates with no minutiae, which match nothing.
    #[test]
    fn blank_images_extract_no_minutiae() {
        for fill in [0, 255] {
            let template = Template::from_image(&vec![fill; 300 * 400], 300, 400, 512.0).unwrap();
            assert!(
                template.searchable.features.minutiae.is_empty(),
                "fill {fill}"
            );
            assert_eq!(Matcher::new(&template).score(&template), 0.0, "fill {fill}");
        }
    }
}

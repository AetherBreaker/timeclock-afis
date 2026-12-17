//! Scoring a candidate template against a probe: find root pairs of minutiae through the probe's edge hash, grow a
//! pairing from each root, score every pairing and keep the best.

mod hash;
mod pairing;
mod roots;
mod scoring;

pub use hash::Probe;
pub use pairing::Pairing;
pub use roots::roots;
pub use scoring::score;
// Stage-level access for the parity tests.
#[cfg(feature = "stages")]
pub use hash::IndexedEdge;
#[cfg(feature = "stages")]
pub use pairing::crawl;
#[cfg(feature = "stages")]
pub use scoring::ScoreDetail;

use crate::cancel::check;
use crate::numeric::f32_angle;
use crate::template::Searchable;

/// Largest difference in edge length two matching edges may have.
const LENGTH_TOLERANCE: i32 = 13;
/// Largest difference in either edge angle two matching edges may have: 10°, in Java's `float` arithmetic.
const ANGLE_TOLERANCE: f32 = f32_angle::PI / 180.0 * 10.0;
const ANGLE_TOLERANCE_COMPLEMENT: f32 = f32_angle::complementary(ANGLE_TOLERANCE);

/// Whether two angles are within [`ANGLE_TOLERANCE`] of each other, measured as Java does: the wrapped difference is
/// near 0 or near 2π.
fn angles_match(probe: f32, candidate: f32) -> bool {
    let difference = f32_angle::difference(probe, candidate);
    difference <= ANGLE_TOLERANCE || difference >= ANGLE_TOLERANCE_COMPLEMENT
}

/// A probe minutia paired with a candidate minutia, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub probe: usize,
    pub candidate: usize,
}

/// A probe edge matched to a candidate edge. The `from` minutiae are a pair already; the `to` minutiae become a pair
/// through it (a tree edge) or are confirmed as one (a supporting edge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub probe_from: usize,
    pub probe_to: usize,
    pub candidate_from: usize,
    pub candidate_to: usize,
}

/// The best shaped score over all roots and the index of the root that gave it, the first on ties; `(0.0, None)`
/// when there is no root. Supporting edges are counted but not collected.
pub fn best(probe: &Probe, candidate: &Searchable) -> (f64, Option<usize>) {
    let mut pairing = Pairing::new(probe, candidate, false);
    let mut high = 0.0;
    let mut best = None;
    for (index, &root) in roots(probe, candidate).iter().enumerate() {
        check();
        pairing.grow(probe, candidate, root);
        let shaped = score(probe, candidate, &pairing).shaped_score;
        if best.is_none() || shaped > high {
            high = shaped;
            best = Some(index);
        }
    }
    (high, best)
}

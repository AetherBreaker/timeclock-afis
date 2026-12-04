//! A template's features and their searchable form: minutiae in Java's search order plus the neighbour-edge table.

pub mod edges;
pub mod persist;

use std::cmp::Ordering;

use crate::geometry::Point;
use edges::NeighborEdge;

/// Declaration order is Java's enum order, which the search order compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Ending,
    Bifurcation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minutia {
    pub position: Point,
    /// Radians in `[0, 2π)`.
    pub direction: f32,
    pub kind: Kind,
}

/// What a template stores: the image size and its minutiae.
#[derive(Clone, Debug, PartialEq)]
pub struct Features {
    pub width: i32,
    pub height: i32,
    pub minutiae: Vec<Minutia>,
}

/// Java's search order: a scrambling hash of the position first, so neighbouring minutiae are spread through the
/// list, then position, direction and kind as tie-breaks. Sorts by it must be stable, as Java's stream sort is.
fn search_order(a: &Minutia, b: &Minutia) -> Ordering {
    const PRIME: i32 = 1_610_612_741;
    // 32-bit wrap-around is part of the key, as in Java.
    let key = |m: &Minutia| {
        m.position
            .x
            .wrapping_mul(PRIME)
            .wrapping_add(m.position.y)
            .wrapping_mul(PRIME)
    };
    key(a)
        .cmp(&key(b))
        .then(a.position.x.cmp(&b.position.x))
        .then(a.position.y.cmp(&b.position.y))
        // `Double.compare` on the widened floats; `total_cmp` agrees with it on every non-NaN value, and directions
        // are never NaN (extraction can't make one, decoding rejects one).
        .then(f64::from(a.direction).total_cmp(&f64::from(b.direction)))
        .then(a.kind.cmp(&b.kind))
}

/// A template ready to match: Java's `SearchTemplate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Searchable {
    /// Sizes and positions narrowed to 16 bits as Java stores them; minutiae in search order.
    pub features: Features,
    /// Per minutia, its nearest neighbours' edges.
    pub edges: Vec<Vec<NeighborEdge>>,
}

impl Searchable {
    pub fn new(mut features: Features) -> Self {
        let narrow = |value: i32| i32::from(value as i16);
        features.width = narrow(features.width);
        features.height = narrow(features.height);
        for minutia in &mut features.minutiae {
            minutia.position = Point::new(narrow(minutia.position.x), narrow(minutia.position.y));
        }
        features.minutiae.sort_by(search_order);
        let edges = edges::build_table(&features.minutiae);
        Self { features, edges }
    }
}

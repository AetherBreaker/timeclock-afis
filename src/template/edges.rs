//! Edge shapes between minutiae and the per-minutia table of nearest-neighbour edges.

use std::sync::LazyLock;

use super::Minutia;
use crate::geometry::Vec2;
use crate::numeric::{f32_angle, round_half_up, vector_angle};

/// How many nearest neighbours each minutia keeps in the edge table.
const NEIGHBORS: usize = 9;

/// Polar lookup tables over `0..RADIUS` × `0..RADIUS` offsets; larger offsets are scaled down by a power of two first.
const RADIUS_BITS: u32 = 8;
const RADIUS: usize = 1 << RADIUS_BITS;

struct PolarTables {
    /// Rounded length of each offset.
    distance: Vec<i32>,
    /// Angle of each offset, computed in f64 and rounded to f32; 0 for the zero offset.
    angle: Vec<f32>,
}

static POLAR: LazyLock<PolarTables> = LazyLock::new(|| {
    let mut distance = vec![0; RADIUS * RADIUS];
    let mut angle = vec![0.0; RADIUS * RADIUS];
    for y in 0..RADIUS {
        for x in 0..RADIUS {
            let (fx, fy) = (x as f64, y as f64);
            distance[y * RADIUS + x] = round_half_up(((x * x + y * y) as f64).sqrt()) as i32;
            if x > 0 || y > 0 {
                angle[y * RADIUS + x] = vector_angle(Vec2 { x: fx, y: fy }) as f32;
            }
        }
    }
    PolarTables { distance, angle }
});

/// Length and relative angles of the edge from a reference minutia to a neighbour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeShape {
    /// Java keeps this in a `short`, so it wraps as one.
    pub length: i32,
    /// Edge angle relative to the reference minutia's direction.
    pub reference_angle: f32,
    /// Reverse edge angle relative to the neighbour's direction.
    pub neighbor_angle: f32,
}

impl EdgeShape {
    pub fn new(reference: &Minutia, neighbor: &Minutia) -> Self {
        let mut x = neighbor.position.x - reference.position.x;
        let mut y = neighbor.position.y - reference.position.y;
        // Rotate the offset into the first quadrant (x, y >= 0) by quarter turns, remembering how far.
        let mut quadrant = 0.0_f32;
        if y < 0 {
            (x, y) = (-x, -y);
            quadrant = f32_angle::PI;
        }
        if x < 0 {
            (x, y) = (y, -x);
            quadrant += f32_angle::HALF_PI;
        }
        // Scale the offset down until it fits the tables, then scale the table's length back up.
        let shift = 32 - ((x | y) as u32 >> RADIUS_BITS).leading_zeros();
        let offset = (y >> shift) as usize * RADIUS + (x >> shift) as usize;
        let length = i32::from((POLAR.distance[offset] << shift) as i16);
        let angle = POLAR.angle[offset] + quadrant;
        Self {
            length,
            reference_angle: f32_angle::difference(reference.direction, angle),
            neighbor_angle: f32_angle::difference(neighbor.direction, f32_angle::opposite(angle)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NeighborEdge {
    pub shape: EdgeShape,
    /// Index of the neighbour in the template's minutiae.
    pub neighbor: usize,
}

/// Per minutia, edges to its [`NEIGHBORS`] nearest others, shortest first, ties by neighbour index.
///
/// The cut-off is the squared distance of the `NEIGHBORS`-th nearest (the reference itself counts as nearest at 0), so
/// every neighbour at that distance is a candidate before the sort by rounded edge length picks the final ones.
pub fn build_table(minutiae: &[Minutia]) -> Vec<Vec<NeighborEdge>> {
    // Squared distances in 32 bits, wrapping as Java's `int` would.
    let square_distance = |a: &Minutia, b: &Minutia| {
        let dx = a.position.x.wrapping_sub(b.position.x);
        let dy = a.position.y.wrapping_sub(b.position.y);
        dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
    };
    let mut distances = vec![0; minutiae.len()];
    minutiae
        .iter()
        .enumerate()
        .map(|(index, reference)| {
            let mut limit = i32::MAX;
            if minutiae.len() - 1 > NEIGHBORS {
                for (distance, neighbor) in distances.iter_mut().zip(minutiae) {
                    *distance = square_distance(reference, neighbor);
                }
                distances.sort_unstable();
                limit = distances[NEIGHBORS];
            }
            let mut star: Vec<NeighborEdge> = minutiae
                .iter()
                .enumerate()
                .filter(|&(other, neighbor)| {
                    other != index && square_distance(reference, neighbor) <= limit
                })
                .map(|(other, neighbor)| NeighborEdge {
                    shape: EdgeShape::new(reference, neighbor),
                    neighbor: other,
                })
                .collect();
            // Neighbour indices are distinct, so this order is total and stability doesn't matter.
            star.sort_unstable_by_key(|edge| (edge.shape.length, edge.neighbor));
            star.truncate(NEIGHBORS);
            star
        })
        .collect()
}

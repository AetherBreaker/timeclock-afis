//! The probe's edge hash. Every probe edge is filed under each bucket (of length and both angles) that a matching
//! candidate edge can fall in, so root search finds a candidate edge's matches with one lookup of its own bucket.

use std::collections::HashMap;
use std::f64::consts::PI;

use super::{MAX_ANGLE_ERROR, MAX_DISTANCE_ERROR, angles_match};
use crate::numeric::f32_angle;
use crate::template::Searchable;
use crate::template::edges::EdgeShape;

/// An edge between any two probe minutiae.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndexedEdge {
    pub shape: EdgeShape,
    /// Java keeps both minutia indices in a byte, so they wrap past 255.
    pub reference: u8,
    pub neighbor: u8,
}

/// A probe template prepared for matching.
#[derive(Clone, Debug)]
pub struct Probe {
    pub template: Searchable,
    /// Edges by bucket key; within a bucket, in order of reference then neighbour index.
    pub hash: HashMap<i32, Vec<IndexedEdge>>,
}

/// The key of a bucket.
fn key(reference_bin: i32, neighbor_bin: i32, length_bin: i32) -> i32 {
    (reference_bin << 24) + (neighbor_bin << 16) + length_bin
}

/// The bucket an edge falls in.
pub(super) fn bucket(edge: &EdgeShape) -> i32 {
    key(
        (edge.reference_angle / MAX_ANGLE_ERROR) as i32,
        (edge.neighbor_angle / MAX_ANGLE_ERROR) as i32,
        edge.length / MAX_DISTANCE_ERROR,
    )
}

/// Whether two edges match within the length and angle error limits.
pub(super) fn matching(probe: &EdgeShape, candidate: &EdgeShape) -> bool {
    (probe.length - candidate.length).abs() <= MAX_DISTANCE_ERROR
        && angles_match(probe.reference_angle, candidate.reference_angle)
        && angles_match(probe.neighbor_angle, candidate.neighbor_angle)
}

impl Probe {
    pub fn new(template: &Searchable) -> Self {
        let minutiae = &template.features.minutiae;
        let angle_bins = (2.0 * PI / f64::from(MAX_ANGLE_ERROR)).ceil() as i32;
        // First and one-past-last bin an angle within the error limit can fall in, stepping round the circle.
        let angle_range = |angle: f32| {
            let first = (f32_angle::difference(angle, MAX_ANGLE_ERROR) / MAX_ANGLE_ERROR) as i32;
            let last = (f32_angle::add(angle, MAX_ANGLE_ERROR) / MAX_ANGLE_ERROR) as i32;
            (first, (last + 1) % angle_bins)
        };
        let mut hash: HashMap<i32, Vec<IndexedEdge>> = HashMap::new();
        for (reference, from) in minutiae.iter().enumerate() {
            for (neighbor, to) in minutiae.iter().enumerate() {
                if reference == neighbor {
                    continue;
                }
                let edge = IndexedEdge {
                    shape: EdgeShape::new(from, to),
                    reference: reference as u8,
                    neighbor: neighbor as u8,
                };
                let shape = &edge.shape;
                let first_length = (shape.length - MAX_DISTANCE_ERROR) / MAX_DISTANCE_ERROR;
                let last_length = (shape.length + MAX_DISTANCE_ERROR) / MAX_DISTANCE_ERROR;
                let (first_reference, end_reference) = angle_range(shape.reference_angle);
                let (first_neighbor, end_neighbor) = angle_range(shape.neighbor_angle);
                for length_bin in first_length..=last_length {
                    let mut reference_bin = first_reference;
                    while reference_bin != end_reference {
                        let mut neighbor_bin = first_neighbor;
                        while neighbor_bin != end_neighbor {
                            hash.entry(key(reference_bin, neighbor_bin, length_bin))
                                .or_default()
                                .push(edge);
                            neighbor_bin = (neighbor_bin + 1) % angle_bins;
                        }
                        reference_bin = (reference_bin + 1) % angle_bins;
                    }
                }
            }
        }
        Self {
            template: template.clone(),
            hash,
        }
    }
}

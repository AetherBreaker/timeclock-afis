//! Root pairs: probe and candidate minutiae that start an edge matching between the two templates.

use super::hash::bucket;
use super::{LENGTH_TOLERANCE, Pair, Probe, angles_match};
use crate::cancel::check;
use crate::template::Searchable;
use crate::template::edges::EdgeShape;

/// Matching edges examined (duplicates included) before the search stops.
const MATCHED_EDGE_LIMIT: usize = 70;
/// Candidate edges at least this long are tried first: a long edge pins down a pairing better.
const LONG_EDGE_LENGTH: i32 = 58;
/// Candidate edges looked up in the hash before the search stops.
const LOOKUP_LIMIT: usize = 1633;

/// Distinct root pairs in discovery order.
///
/// Candidate edges are visited long ones first, then short ones; within each, from every minutia to the one `period`
/// places on (wrapping), for growing periods, minutiae taken `period + 1` apart from each starting phase.
pub fn roots(probe: &Probe, candidate: &Searchable) -> Vec<Pair> {
    let minutiae = &candidate.features.minutiae;
    let count = minutiae.len();
    // Java dedupes on the indices packed into one int, probe index (below 256) in the high half.
    let packed = |pair: &Pair| ((pair.probe as i32) << 16) | pair.candidate as i32;
    let mut roots: Vec<Pair> = Vec::new();
    let mut tried = 0;
    let mut lookups = 0;
    for short_edges in [false, true] {
        for period in 1..count {
            check();
            for phase in 0..=period {
                for reference in (phase..count).step_by(period + 1) {
                    let neighbor = (reference + period) % count;
                    let edge = EdgeShape::new(&minutiae[reference], &minutiae[neighbor]);
                    if (edge.length >= LONG_EDGE_LENGTH) == short_edges {
                        continue;
                    }
                    for found in probe.hash.get(&bucket(&edge)).into_iter().flatten() {
                        // The bucket holds every probe edge that can match, and some that don't.
                        let probe_edge = &found.shape;
                        let matches = (probe_edge.length - edge.length).abs() <= LENGTH_TOLERANCE
                            && angles_match(probe_edge.reference_angle, edge.reference_angle)
                            && angles_match(probe_edge.neighbor_angle, edge.neighbor_angle);
                        if !matches {
                            continue;
                        }
                        let pair = Pair {
                            probe: usize::from(found.reference),
                            candidate: reference,
                        };
                        if !roots.iter().any(|root| packed(root) == packed(&pair)) {
                            roots.push(pair);
                        }
                        tried += 1;
                        if tried >= MATCHED_EDGE_LIMIT {
                            return roots;
                        }
                    }
                    lookups += 1;
                    if lookups >= LOOKUP_LIMIT {
                        return roots;
                    }
                }
            }
        }
    }
    roots
}

//! Root pairs: probe and candidate minutiae that start an edge matching between the two templates.

use super::hash::{bucket, matching};
use super::{Pair, Probe};
use crate::template::Searchable;
use crate::template::edges::EdgeShape;

/// Matching edges examined (duplicates included) before the search stops.
const MAX_TRIED_ROOTS: usize = 70;
/// Candidate edges at least this long are tried first: a long edge pins down a pairing better.
const MIN_ROOT_EDGE_LENGTH: i32 = 58;
/// Candidate edges looked up in the hash before the search stops.
const MAX_ROOT_EDGE_LOOKUPS: usize = 1633;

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
            for phase in 0..=period {
                for reference in (phase..count).step_by(period + 1) {
                    let neighbor = (reference + period) % count;
                    let edge = EdgeShape::new(&minutiae[reference], &minutiae[neighbor]);
                    if (edge.length >= MIN_ROOT_EDGE_LENGTH) == short_edges {
                        continue;
                    }
                    for found in probe.hash.get(&bucket(&edge)).into_iter().flatten() {
                        if !matching(&found.shape, &edge) {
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
                        if tried >= MAX_TRIED_ROOTS {
                            return roots;
                        }
                    }
                    lookups += 1;
                    if lookups >= MAX_ROOT_EDGE_LOOKUPS {
                        return roots;
                    }
                }
            }
        }
    }
    roots
}

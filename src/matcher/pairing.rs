//! The pairing crawl: from a root pair, pair further minutiae along matching edges, shortest candidate edge first.

use std::cmp::Ordering;

use super::{Edge, MAX_DISTANCE_ERROR, Pair, Probe, angles_match};
use crate::java_heap::JavaHeap;
use crate::template::Searchable;

/// An edge waiting to pair its `to` minutiae, keyed by its candidate edge's length.
#[derive(Clone, Copy)]
struct Queued {
    edge: Edge,
    length: i32,
}

/// Length alone, so equal lengths leave the queue in `java.util.PriorityQueue`'s order, which decides the pairing.
fn by_length(a: &Queued, b: &Queued) -> Ordering {
    a.length.cmp(&b.length)
}

/// The pairs grown from one root, with the scratch space to grow another.
pub struct Pairing {
    pub root: Pair,
    /// The edge each further pair joined by, in joining order.
    pub tree: Vec<Edge>,
    /// Edges confirming a pair already made, in discovery order; collected only when the pairing asks for them.
    pub support: Vec<Edge>,
    collect_support: bool,
    /// Per probe minutia, its paired candidate minutia.
    partner: Vec<Option<usize>>,
    /// Per candidate minutia, whether it is paired.
    taken: Vec<bool>,
    /// Per probe minutia, the supporting edges its pair counts. Java counts them whether or not it collects them.
    supporting: Vec<i32>,
    queue: JavaHeap<Queued>,
}

/// The pairing grown from `root`, supporting edges collected.
#[cfg(feature = "stages")]
pub fn crawl(probe: &Probe, candidate: &Searchable, root: Pair) -> Pairing {
    let mut pairing = Pairing::new(probe, candidate, true);
    pairing.grow(probe, candidate, root);
    pairing
}

impl Pairing {
    pub(super) fn new(probe: &Probe, candidate: &Searchable, collect_support: bool) -> Self {
        let probe_count = probe.template.features.minutiae.len();
        Self {
            root: Pair {
                probe: 0,
                candidate: 0,
            },
            tree: Vec::new(),
            support: Vec::new(),
            collect_support,
            partner: vec![None; probe_count],
            taken: vec![false; candidate.features.minutiae.len()],
            supporting: vec![0; probe_count],
            queue: JavaHeap::new(by_length),
        }
    }

    /// Supporting edges counted at the pair of probe minutia `probe`.
    pub(super) fn supporting_edges(&self, probe: usize) -> i32 {
        self.supporting[probe]
    }

    /// Replaces the pairing with the one grown from `root`.
    pub(super) fn grow(&mut self, probe: &Probe, candidate: &Searchable, root: Pair) {
        self.tree.clear();
        self.support.clear();
        self.partner.fill(None);
        self.taken.fill(false);
        self.supporting.fill(0);
        self.root = root;
        self.partner[root.probe] = Some(root.candidate);
        self.taken[root.candidate] = true;
        self.extend_from(probe, candidate, root);
        while let Some(next) = self.queue.pop() {
            let edge = next.edge;
            self.partner[edge.probe_to] = Some(edge.candidate_to);
            self.taken[edge.candidate_to] = true;
            self.tree.push(edge);
            self.extend_from(
                probe,
                candidate,
                Pair {
                    probe: edge.probe_to,
                    candidate: edge.candidate_to,
                },
            );
        }
    }

    /// Queues the matching edges leaving a new pair towards unpaired minutiae and counts the rest as support, then
    /// drains the queue's head of edges whose `to` minutiae got paired meanwhile.
    fn extend_from(&mut self, probe: &Probe, candidate: &Searchable, from: Pair) {
        let probe_star = &probe.template.edges[from.probe];
        let candidate_star = &candidate.edges[from.candidate];
        // Both stars are sorted by length, so the probe edges within the length error of each candidate edge form a
        // window that only moves forward.
        let (mut start, mut end) = (0, 0);
        for candidate_edge in candidate_star {
            let length = candidate_edge.shape.length;
            while start < probe_star.len()
                && probe_star[start].shape.length < length - MAX_DISTANCE_ERROR
            {
                start += 1;
            }
            end = end.max(start);
            while end < probe_star.len()
                && probe_star[end].shape.length <= length + MAX_DISTANCE_ERROR
            {
                end += 1;
            }
            for probe_edge in &probe_star[start..end] {
                if !angles_match(
                    probe_edge.shape.reference_angle,
                    candidate_edge.shape.reference_angle,
                ) || !angles_match(
                    probe_edge.shape.neighbor_angle,
                    candidate_edge.shape.neighbor_angle,
                ) {
                    continue;
                }
                let edge = Edge {
                    probe_from: from.probe,
                    probe_to: probe_edge.neighbor,
                    candidate_from: from.candidate,
                    candidate_to: candidate_edge.neighbor,
                };
                if self.partner[edge.probe_to].is_none() && !self.taken[edge.candidate_to] {
                    self.queue.push(Queued { edge, length });
                } else {
                    self.support(edge);
                }
            }
        }
        while let Some(head) = self.queue.peek()
            && (self.partner[head.edge.probe_to].is_some() || self.taken[head.edge.candidate_to])
        {
            let edge = head.edge;
            self.queue.pop();
            self.support(edge);
        }
    }

    /// Counts an edge whose `to` minutiae are paired with each other, at both its pairs; other edges are dropped.
    fn support(&mut self, edge: Edge) {
        if self.partner[edge.probe_to] == Some(edge.candidate_to) {
            self.supporting[edge.probe_to] += 1;
            self.supporting[edge.probe_from] += 1;
            if self.collect_support {
                self.support.push(edge);
            }
        }
    }
}

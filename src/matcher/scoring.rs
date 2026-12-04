//! Scoring a pairing: weighted counts of pairs and edges, plus how closely the paired edges agree, shaped onto a scale
//! where the false match rate drops tenfold every 10 points (from 10 up).

use super::{ANGLE_TOLERANCE, LENGTH_TOLERANCE, Pairing, Probe};
use crate::numeric::{f32_angle, round_half_up};
use crate::template::Searchable;
use crate::template::edges::EdgeShape;

/// Supporting edges a pair needs to count as supported.
const SUPPORT_THRESHOLD: i32 = 1;
/// Fraction of the tolerance below which an error counts as that floor, so near-exact edges score alike.
const LENGTH_ERROR_FLOOR: f64 = 0.69;
const ANGLE_ERROR_FLOOR: f64 = 0.27;
/// Each term's weight in the total score.
const PAIR_WEIGHT: f64 = 0.032;
const PAIRED_FRACTION_WEIGHT: f64 = 8.98;
const KIND_MATCH_WEIGHT: f64 = 0.629;
const SUPPORTED_PAIR_WEIGHT: f64 = 0.193;
const EDGE_WEIGHT: f64 = 0.265;
const LENGTH_ACCURACY_WEIGHT: f64 = 9.9;
const ANGLE_ACCURACY_WEIGHT: f64 = 2.79;
/// Raw-score thresholds and the shaped score each maps to, for false match rates from the highest tolerable, then
/// 1/2, 1/10, 1/100 up to 1/100,000.
const SHAPE: [(f64, f64); 7] = [
    (8.48, 0.0),
    (11.12, 3.0),
    (14.15, 10.0),
    (18.22, 20.0),
    (22.39, 30.0),
    (27.24, 40.0),
    (32.01, 50.0),
];

/// Every term of a pairing's score, as Java's debug feed reports it; `shaped_score` is the result.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreDetail {
    pub minutia_count: i32,
    pub minutia_score: f64,
    pub minutia_fraction_in_probe: f64,
    pub minutia_fraction_in_candidate: f64,
    pub minutia_fraction: f64,
    pub minutia_fraction_score: f64,
    pub supporting_edge_sum: i32,
    pub edge_count: i32,
    pub edge_score: f64,
    pub supported_minutia_count: i32,
    pub supported_minutia_score: f64,
    pub minutia_type_hits: i32,
    pub minutia_type_score: f64,
    pub distance_error_sum: i32,
    pub distance_accuracy_sum: i32,
    pub distance_accuracy_score: f64,
    pub angle_error_sum: f32,
    pub angle_accuracy_sum: f32,
    pub angle_accuracy_score: f64,
    pub total_score: f64,
    pub shaped_score: f64,
}

pub fn score(probe: &Probe, candidate: &Searchable, pairing: &Pairing) -> ScoreDetail {
    let probe_minutiae = &probe.template.features.minutiae;
    let candidate_minutiae = &candidate.features.minutiae;
    let count = pairing.tree.len() as i32 + 1;
    let minutia_score = PAIR_WEIGHT * f64::from(count);
    let minutia_fraction_in_probe = f64::from(count) / probe_minutiae.len() as f64;
    let minutia_fraction_in_candidate = f64::from(count) / candidate_minutiae.len() as f64;
    let minutia_fraction = 0.5 * (minutia_fraction_in_probe + minutia_fraction_in_candidate);
    let minutia_fraction_score = PAIRED_FRACTION_WEIGHT * minutia_fraction;

    let mut supporting_edge_sum = 0;
    let mut supported_minutia_count = 0;
    let mut minutia_type_hits = 0;
    let paired = std::iter::once((pairing.root.probe, pairing.root.candidate)).chain(
        pairing
            .tree
            .iter()
            .map(|edge| (edge.probe_to, edge.candidate_to)),
    );
    for (probe_index, candidate_index) in paired {
        let supporting = pairing.supporting[probe_index];
        supporting_edge_sum += supporting;
        if supporting >= SUPPORT_THRESHOLD {
            supported_minutia_count += 1;
        }
        if probe_minutiae[probe_index].kind == candidate_minutiae[candidate_index].kind {
            minutia_type_hits += 1;
        }
    }
    let edge_count = count + supporting_edge_sum;
    let edge_score = EDGE_WEIGHT * f64::from(edge_count);
    let supported_minutia_score = SUPPORTED_PAIR_WEIGHT * f64::from(supported_minutia_count);
    let minutia_type_score = KIND_MATCH_WEIGHT * f64::from(minutia_type_hits);

    let inner_distance_radius =
        round_half_up(LENGTH_ERROR_FLOOR * f64::from(LENGTH_TOLERANCE)) as i32;
    let inner_angle_radius = (ANGLE_ERROR_FLOOR * f64::from(ANGLE_TOLERANCE)) as f32;
    let mut distance_error_sum = 0;
    let mut angle_error_sum = 0.0_f32;
    for edge in &pairing.tree {
        let probe_edge = EdgeShape::new(
            &probe_minutiae[edge.probe_from],
            &probe_minutiae[edge.probe_to],
        );
        let candidate_edge = EdgeShape::new(
            &candidate_minutiae[edge.candidate_from],
            &candidate_minutiae[edge.candidate_to],
        );
        distance_error_sum +=
            inner_distance_radius.max((probe_edge.length - candidate_edge.length).abs());
        angle_error_sum += inner_angle_radius.max(f32_angle::distance(
            probe_edge.reference_angle,
            candidate_edge.reference_angle,
        ));
        angle_error_sum += inner_angle_radius.max(f32_angle::distance(
            probe_edge.neighbor_angle,
            candidate_edge.neighbor_angle,
        ));
    }
    let distance_error_potential = LENGTH_TOLERANCE * (count - 1).max(0);
    let distance_accuracy_sum = distance_error_potential - distance_error_sum;
    let distance_accuracy_score = LENGTH_ACCURACY_WEIGHT
        * if distance_error_potential > 0 {
            f64::from(distance_accuracy_sum) / f64::from(distance_error_potential)
        } else {
            0.0
        };
    let angle_error_potential = ANGLE_TOLERANCE * (count - 1).max(0) as f32 * 2.0;
    let angle_accuracy_sum = angle_error_potential - angle_error_sum;
    // The ratio is a `float` in Java, widened only for the product.
    let angle_accuracy_score = ANGLE_ACCURACY_WEIGHT
        * f64::from(if angle_error_potential > 0.0 {
            angle_accuracy_sum / angle_error_potential
        } else {
            0.0
        });

    let total_score = minutia_score
        + minutia_fraction_score
        + supported_minutia_score
        + edge_score
        + minutia_type_score
        + distance_accuracy_score
        + angle_accuracy_score;
    ScoreDetail {
        minutia_count: count,
        minutia_score,
        minutia_fraction_in_probe,
        minutia_fraction_in_candidate,
        minutia_fraction,
        minutia_fraction_score,
        supporting_edge_sum,
        edge_count,
        edge_score,
        supported_minutia_count,
        supported_minutia_score,
        minutia_type_hits,
        minutia_type_score,
        distance_error_sum,
        distance_accuracy_sum,
        distance_accuracy_score,
        angle_error_sum,
        angle_accuracy_sum,
        angle_accuracy_score,
        total_score,
        shaped_score: shape(total_score),
    }
}

/// Maps a raw score linearly between consecutive thresholds, and past the last one at the slope of 30 points across
/// the span from the 1/100 threshold.
fn shape(raw: f64) -> f64 {
    if raw < SHAPE[0].0 {
        return 0.0;
    }
    for window in SHAPE.windows(2) {
        let [(low, start), (high, end)] = [window[0], window[1]];
        if raw < high {
            return (raw - low) / (high - low) * (end - start) + start;
        }
    }
    let (last, end) = SHAPE[SHAPE.len() - 1];
    (raw - last) / (last - SHAPE[3].0) * 30.0 + end
}

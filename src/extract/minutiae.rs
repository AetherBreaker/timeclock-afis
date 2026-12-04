//! The template's minutiae: the line ends of both filtered skeletons, then three filters that drop the doubtful ones.

use std::cmp::Reverse;

use crate::extract::SkeletonKind;
use crate::extract::skeleton::Skeleton;
use crate::grid::Grid;
use crate::numeric::{unit_vector, vector_angle};
use crate::template::{Features, Kind, Minutia};

/// A ridge's direction runs between its points at these indices from the minutia (index 0). On a shorter ridge both
/// are pulled back from the far end by the same amount, the first no further than index 0.
const DIRECTION_FIRST: usize = 1;
const DIRECTION_LAST: usize = 21;
/// How far behind a minutia, against its direction, the inner mask must still be set.
const BEHIND_DISTANCE: f64 = 10.06;
const CLOUD_RADIUS: i32 = 20;
/// Most other minutiae within `CLOUD_RADIUS` that a kept minutia may have.
const MAX_CLOUD_NEIGHBORS: usize = 4;
const MINUTIA_LIMIT: usize = 100;
/// Which nearest minutia's distance ranks a minutia for the top cut; the minutia itself is the 0th.
const RANKING_NEIGHBOR: usize = 5;

/// Every skeleton minutia with exactly one ridge: the ridge skeleton's as endings, then the valley skeleton's as
/// bifurcations (a valley ends where a ridge forks), each in skeleton order. The size is the skeletons' image size.
pub fn collect(ridges: &Skeleton, valleys: &Skeleton) -> Features {
    let mut minutiae = Vec::new();
    for skeleton in [ridges, valleys] {
        let kind = match skeleton.kind {
            SkeletonKind::Ridges => Kind::Ending,
            SkeletonKind::Valleys => Kind::Bifurcation,
        };
        for minutia in skeleton.minutiae() {
            let &[directed] = minutia.ridges() else {
                continue;
            };
            let points = &skeleton.ridge(directed.ridge).points;
            // The `i`th point walking away from the minutia.
            let along = |i: usize| {
                points[if directed.reversed {
                    points.len() - 1 - i
                } else {
                    i
                }]
            };
            let last = DIRECTION_LAST.min(points.len() - 1);
            let first = last.saturating_sub(DIRECTION_LAST - DIRECTION_FIRST);
            minutiae.push(Minutia {
                position: minutia.position,
                direction: vector_angle((along(last) - along(first)).to_vec2()) as f32,
                kind,
            });
        }
    }
    let side = |pixels: usize| i32::try_from(pixels).expect("an image side fits an int");
    Features {
        width: side(ridges.width),
        height: side(ridges.height),
        minutiae,
    }
}

/// Drops minutiae whose point `BEHIND_DISTANCE` behind them lies outside the inner mask (or the image).
pub fn inner(features: &mut Features, mask: &Grid<bool>) {
    features.minutiae.retain(|minutia| {
        let behind = unit_vector(f64::from(minutia.direction))
            .scale(-BEHIND_DISTANCE)
            .round();
        let at = minutia.position + behind;
        at.x >= 0
            && at.y >= 0
            && (at.x as usize) < mask.width
            && (at.y as usize) < mask.height
            && mask[at]
    });
}

/// Drops every minutia with more than `MAX_CLOUD_NEIGHBORS` others within `CLOUD_RADIUS`, all judged on the minutiae as
/// they were before any is dropped.
pub fn clouds(features: &mut Features) {
    let crowded: Vec<bool> = features
        .minutiae
        .iter()
        .map(|minutia| {
            let near = features
                .minutiae
                .iter()
                .filter(|other| {
                    (other.position - minutia.position).length_sq() <= CLOUD_RADIUS * CLOUD_RADIUS
                })
                .count();
            // `near` counts the minutia itself.
            near - 1 > MAX_CLOUD_NEIGHBORS
        })
        .collect();
    let mut crowded = crowded.into_iter();
    features.minutiae.retain(|_| !crowded.next().unwrap());
}

/// Keeps at most `MINUTIA_LIMIT`, the ones farthest from their `RANKING_NEIGHBOR`th nearest minutia. A cut list is
/// ordered by that distance, farthest first, ties in collection order (Java's stable sort); a list within the limit is
/// returned as it is.
pub fn top(mut features: Features) -> Features {
    if features.minutiae.len() <= MINUTIA_LIMIT {
        return features;
    }
    let mut distances = Vec::with_capacity(features.minutiae.len());
    let mut ranked: Vec<(i32, Minutia)> = features
        .minutiae
        .iter()
        .map(|&minutia| {
            distances.clear();
            distances.extend(
                features
                    .minutiae
                    .iter()
                    .map(|other| (minutia.position - other.position).length_sq()),
            );
            (*distances.select_nth_unstable(RANKING_NEIGHBOR).1, minutia)
        })
        .collect();
    ranked.sort_by_key(|&(distance, _)| Reverse(distance));
    features.minutiae = ranked
        .into_iter()
        .take(MINUTIA_LIMIT)
        .map(|(_, minutia)| minutia)
        .collect();
    features
}

//! The filters that clean a traced skeleton, run in this order: dots, pores, gaps, tails, fragments. Each walks the
//! minutiae in skeleton order and changes the graph as it goes, so a later minutia sees the earlier changes.

use crate::cancel::check;
use crate::extract::skeleton::Skeleton;
use crate::geometry::Point;
use crate::grid::Grid;
use crate::java_heap::JavaHeap;
use crate::numeric::{angle_distance, opposite_angle, vector_angle};

/// Longest arm, in points, of a pore: two short ridges between the same pair of three-way branchings.
const LONGEST_PORE_ARM: usize = 41;
/// Shortest ending ridge, in points, that may be joined across a gap.
const MIN_JOINABLE_RIDGE: usize = 7;
/// Gaps up to this long are joined whatever their angles.
const ANY_ANGLE_GAP_LENGTH: i32 = 5;
/// Longer gaps up to this long are joined only if both endings point along them.
const ALIGNED_GAP_LENGTH: i32 = 20;
/// How far along an ending's ridge the point giving its direction lies.
const ENDING_DIRECTION_POINT: usize = 22;
/// A gap line may cross the skeleton within this many points of either end.
const GAP_END_SLACK: usize = 2;
/// How far each ending's direction may stray from the gap: 45° as Java's `Math.toRadians` computes it, with its
/// `π / 180` constant.
const GAP_ALIGNMENT_TOLERANCE: f64 = 45.0 * 0.017_453_292_519_943_295;
/// Tails and fragments shorter than these, in points, are removed.
const TAIL_CUTOFF: usize = 21;
const FRAGMENT_CUTOFF: usize = 22;

/// Removes minutiae left with no ridge.
pub fn remove_dots(skeleton: &mut Skeleton) {
    skeleton.remove_bare_minutiae();
}

/// Replaces each pore, two short arms between two three-way branchings, with a straight ridge between them, then
/// removes knots.
pub fn remove_pores(skeleton: &mut Skeleton) {
    for minutia in 0..skeleton.minutiae().len() {
        let listed = skeleton.minutiae()[minutia].ridges();
        if listed.len() != 3 {
            continue;
        }
        let listed = [listed[0], listed[1], listed[2]];
        // An exit whose other two ridges, the arms, lead to one other minutia that the exit does not lead to. At most
        // one exit qualifies: any other has the first exit as an arm, which leads elsewhere than the arm beside it. An
        // exit looping back to `minutia` needs no check of its own: its other direction is then an arm, so `end` is
        // `minutia`.
        let pore = (0..3).find_map(|exit| {
            let (arm1, arm2) = (listed[(exit + 1) % 3], listed[(exit + 2) % 3]);
            let end = skeleton.far_end(arm1);
            (end == skeleton.far_end(arm2)
                && end != minutia
                && skeleton.far_end(listed[exit]) != end)
                .then_some((arm1, arm2, end))
        });
        let Some((arm1, arm2, end)) = pore else {
            continue;
        };
        if skeleton.minutiae()[end].ridges().len() == 3
            && skeleton.ridge(arm1.ridge).points.len() <= LONGEST_PORE_ARM
            && skeleton.ridge(arm2.ridge).points.len() <= LONGEST_PORE_ARM
        {
            skeleton.detach(arm1.ridge);
            skeleton.detach(arm2.ridge);
            let line = skeleton.minutiae()[minutia]
                .position
                .line_to(skeleton.minutiae()[end].position);
            skeleton.add_ridge(line, minutia, end);
        }
    }
    remove_knots(skeleton);
}

/// A candidate join between two ridge endings.
struct Gap {
    /// Squared length.
    distance: i32,
    end1: usize,
    end2: usize,
    position1: Point,
    position2: Point,
}

/// Joins pairs of ridge endings across short gaps with straight ridges, shortest gap first, skipping a join whose line
/// would cross the skeleton or an ending already joined; then removes knots.
pub fn remove_gaps(skeleton: &mut Skeleton) {
    let joinable = |minutia: usize| {
        let listed = skeleton.minutiae()[minutia].ridges();
        listed.len() == 1 && skeleton.ridge(listed[0].ridge).points.len() >= MIN_JOINABLE_RIDGE
    };
    // The direction an ending's ridge leaves it, towards the point ENDING_DIRECTION_POINT along it, or its far end if
    // shorter.
    let direction = |minutia: usize| {
        let ending = skeleton.minutiae()[minutia].ridges()[0];
        let points = &skeleton.ridge(ending.ridge).points;
        let sample = if ENDING_DIRECTION_POINT < points.len() {
            points[if ending.reversed {
                points.len() - 1 - ENDING_DIRECTION_POINT
            } else {
                ENDING_DIRECTION_POINT
            }]
        } else {
            skeleton.minutiae()[skeleton.far_end(ending)].position
        };
        vector_angle((sample - skeleton.minutiae()[minutia].position).to_vec2())
    };
    // Shortest first, then by the ends' positions. Gaps between ends at equal positions still tie; `JavaHeap` pops
    // those in Java's order.
    let mut queue = JavaHeap::new(|a: &Gap, b: &Gap| {
        a.distance
            .cmp(&b.distance)
            .then(a.position1.cmp(&b.position1))
            .then(a.position2.cmp(&b.position2))
    });
    for end1 in 0..skeleton.minutiae().len() {
        if !joinable(end1) {
            continue;
        }
        // The other end of `end1`'s ridge, already joined to it.
        let joined_to = skeleton.far_end(skeleton.minutiae()[end1].ridges()[0]);
        for end2 in 0..skeleton.minutiae().len() {
            if end2 == end1 || end2 == joined_to || !joinable(end2) {
                continue;
            }
            let (position1, position2) = (
                skeleton.minutiae()[end1].position,
                skeleton.minutiae()[end2].position,
            );
            let offset = position2 - position1;
            let distance = offset.length_sq();
            // Very short gaps always qualify; longer ones only if both endings point along the gap, away from it.
            let qualifies = distance <= ANY_ANGLE_GAP_LENGTH * ANY_ANGLE_GAP_LENGTH
                || distance <= ALIGNED_GAP_LENGTH * ALIGNED_GAP_LENGTH && {
                    let gap_direction = vector_angle(offset.to_vec2());
                    angle_distance(direction(end1), opposite_angle(gap_direction))
                        <= GAP_ALIGNMENT_TOLERANCE
                        && angle_distance(direction(end2), gap_direction) <= GAP_ALIGNMENT_TOLERANCE
                };
            if qualifies {
                queue.push(Gap {
                    distance,
                    end1,
                    end2,
                    position1,
                    position2,
                });
            }
        }
    }

    // Every pixel the skeleton covers: its minutiae and every ridge's points.
    let mut shadow = Grid::new(skeleton.width, skeleton.height, false);
    for minutia in skeleton.minutiae() {
        shadow[minutia.position] = true;
        for directed in minutia
            .ridges()
            .iter()
            .filter(|directed| !directed.reversed)
        {
            for &point in &skeleton.ridge(directed.ridge).points {
                shadow[point] = true;
            }
        }
    }
    while let Some(gap) = queue.pop() {
        check();
        // Either ending may have been joined by an earlier gap.
        if skeleton.minutiae()[gap.end1].ridges().len() != 1
            || skeleton.minutiae()[gap.end2].ridges().len() != 1
        {
            continue;
        }
        let line = gap.position1.line_to(gap.position2);
        if (GAP_END_SLACK..line.len().saturating_sub(GAP_END_SLACK)).any(|i| shadow[line[i]]) {
            continue;
        }
        for &point in &line {
            shadow[point] = true;
        }
        skeleton.add_ridge(line, gap.end1, gap.end2);
    }
    remove_knots(skeleton);
}

/// Removes tails, short ridges from an ending to a branching of three or more, then dots and knots.
pub fn remove_tails(skeleton: &mut Skeleton) {
    for minutia in 0..skeleton.minutiae().len() {
        let listed = skeleton.minutiae()[minutia].ridges();
        if listed.len() != 1 {
            continue;
        }
        let ridge = listed[0];
        if skeleton.minutiae()[skeleton.far_end(ridge)].ridges().len() >= 3
            && skeleton.ridge(ridge.ridge).points.len() < TAIL_CUTOFF
        {
            skeleton.detach(ridge.ridge);
        }
    }
    remove_dots(skeleton);
    remove_knots(skeleton);
}

/// Removes fragments, short ridges joining two endings, then dots.
pub fn remove_fragments(skeleton: &mut Skeleton) {
    for minutia in 0..skeleton.minutiae().len() {
        let listed = skeleton.minutiae()[minutia].ridges();
        if listed.len() != 1 {
            continue;
        }
        let ridge = listed[0];
        if skeleton.minutiae()[skeleton.far_end(ridge)].ridges().len() == 1
            && skeleton.ridge(ridge.ridge).points.len() < FRAGMENT_CUTOFF
        {
            skeleton.detach(ridge.ridge);
        }
    }
    remove_dots(skeleton);
}

/// Joins the two ridges at each minutia listing exactly two (a knot) into one, then removes dots.
///
/// The longer ridge absorbs the shorter and keeps its own direction; on a tie, the first listed does. That choice fixes
/// the joined ridge's direction and which minutia lists it forward, so it shows in the order later stages see.
fn remove_knots(skeleton: &mut Skeleton) {
    for minutia in 0..skeleton.minutiae().len() {
        let listed = skeleton.minutiae()[minutia].ridges();
        // One ridge listed twice is a loop's two directions, not a knot.
        if listed.len() != 2 || listed[0].ridge == listed[1].ridge {
            continue;
        }
        // `extended` runs into the knot, `removed` out of it.
        let (mut extended, mut removed) = (listed[0].flipped(), listed[1]);
        if skeleton.ridge(extended.ridge).points.len() < skeleton.ridge(removed.ridge).points.len()
        {
            (extended, removed) = (removed.flipped(), extended.flipped());
        }
        let mut appended = skeleton.ridge(removed.ridge).points.clone();
        if removed.reversed {
            appended.reverse();
        }
        // Both walks hold the knot's point: `extended` last, `appended` first. A reversed walk's end is the stored front.
        let points = skeleton.points_mut(extended.ridge);
        if extended.reversed {
            points.splice(0..1, appended.into_iter().rev());
        } else {
            points.pop();
            points.extend(appended);
        }
        let far = skeleton.far_end(removed);
        skeleton.move_far_end(extended, far);
        skeleton.detach(removed.ridge);
    }
    remove_dots(skeleton);
}

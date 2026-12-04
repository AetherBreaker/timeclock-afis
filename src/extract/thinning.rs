//! Binary thinning: peels boundary pixels off each region, pass by pass, until one-pixel-wide lines remain.

use crate::grid::Grid;

/// Java's pass limit; a region too thick to thin within it keeps only the pixels already found final.
const MAX_PASSES: usize = 26;

/// The eight neighbours clockwise from the top-left, so corners sit at even indices between their two edges.
const RING: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

/// The skeleton of `binary`: the pixels each pass found it could not remove. The one-pixel frame is dropped first, so
/// the neighbours of every examined pixel, and every set neighbour's neighbours, are inside the image.
pub fn thin(binary: &Grid<bool>) -> Grid<bool> {
    let (width, height) = (binary.width, binary.height);
    let mut remaining = Grid::new(width, height, false);
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            remaining[(x, y)] = binary[(x, y)];
        }
    }
    let ring = |grid: &Grid<bool>, x: usize, y: usize| {
        RING.map(|(dx, dy)| grid[(x.wrapping_add_signed(dx), y.wrapping_add_signed(dy))])
    };
    let mut skeleton = Grid::new(width, height, false);
    for _ in 0..MAX_PASSES {
        let mut removed_any = false;
        // Four interleaved lattices (odd/even x within odd/even y), each row-major and updated in place: no two pixels of
        // one lattice are neighbours, but the false-ending test reaches two pixels out, so removals within a lattice are
        // seen by later pixels of the same lattice.
        for (first_x, first_y) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            for y in (first_y..height.saturating_sub(1)).step_by(2) {
                for x in (first_x..width.saturating_sub(1)).step_by(2) {
                    // A pixel once kept is final, even if later removals around it would free it.
                    if !remaining[(x, y)] || skeleton[(x, y)] {
                        continue;
                    }
                    let around = ring(&remaining, x, y);
                    let [
                        top_left,
                        top,
                        top_right,
                        right,
                        bottom_right,
                        bottom,
                        bottom_left,
                        left,
                    ] = around;
                    // Not on the boundary yet: the rule below would remove it, hollowing the region out.
                    if top && bottom && left && right {
                        continue;
                    }
                    let remove = if around.iter().filter(|&&set| set).count() == 1 {
                        // A line end is kept unless its one neighbour has two or more others besides it: then it is a
                        // stub on a thick region or a junction, not the end of a line.
                        let (dx, dy) = RING[around.iter().position(|&set| set).unwrap()];
                        let (nx, ny) = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
                        ring(&remaining, nx, ny).iter().filter(|&&set| set).count() > 2
                    } else {
                        // Kept where removal would cut a link: a corner touching only through this pixel, or set
                        // pixels on both the left and right with top and bottom clear (or the transposed case).
                        let corner_link = (0..8)
                            .step_by(2)
                            .any(|c| around[c] && !around[(c + 7) % 8] && !around[c + 1]);
                        let horizontal_link = !top
                            && !bottom
                            && (top_left || left || bottom_left)
                            && (top_right || right || bottom_right);
                        let vertical_link = !left
                            && !right
                            && (top_left || top || top_right)
                            && (bottom_left || bottom || bottom_right);
                        !(corner_link || horizontal_link || vertical_link)
                    };
                    if remove {
                        remaining[(x, y)] = false;
                        removed_any = true;
                    } else {
                        skeleton[(x, y)] = true;
                    }
                }
            }
        }
        // A pass that removes nothing keeps every boundary pixel, leaving only interior ones, so the next pass would
        // change nothing either.
        if !removed_any {
            break;
        }
    }
    skeleton
}

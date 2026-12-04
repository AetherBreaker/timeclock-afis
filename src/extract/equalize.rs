//! Local histogram equalisation onto -1.0..1.0. Each block corner turns its smoothed histogram into a grey-level map
//! giving every level a share of the range proportional to its pixel count, with each level's slope bounded; a pixel
//! interpolates the maps of its block's four corners.

use crate::extract::blocks::Blocks;
use crate::extract::histogram::Histograms;
use crate::grid::Grid;

/// Bounds on how far one level's share of the output range may stretch or shrink from the even share of a 256-level
/// image.
const MAX_EQUALIZATION_SCALING: f64 = 3.99;
const MIN_EQUALIZATION_SCALING: f64 = 0.25;

/// Equalises `image` with `corners` (the smoothed, per-corner histograms). Pixels of blocks outside `mask` become -1.0.
pub fn equalize(
    blocks: &Blocks,
    image: &Grid<f64>,
    corners: &Histograms,
    mask: &Grid<bool>,
) -> Grid<f64> {
    let bins = corners.bins;
    let top_bin = bins - 1;
    // The even share is fixed at 2.0 / 256, whatever `bins` is.
    let widest = 2.0 / 256.0 * MAX_EQUALIZATION_SCALING;
    let narrowest = 2.0 / 256.0 * MIN_EQUALIZATION_SCALING;
    // Per level, the output interval reachable when every level below it, and every level above it, takes a share
    // between the narrowest and the widest.
    let floor: Vec<f64> = (0..bins)
        .map(|i| (i as f64 * narrowest - 1.0).max(1.0 - (top_bin - i) as f64 * widest))
        .collect();
    let ceiling: Vec<f64> = (0..bins)
        .map(|i| (i as f64 * widest - 1.0).min(1.0 - (top_bin - i) as f64 * narrowest))
        .collect();
    let position: Vec<f64> = (0..bins).map(|i| i as f64 / top_bin as f64).collect();

    // Only corners of a foreground block get a map; the rest stay zero and are never read.
    let foreground = |x: usize, y: usize| x < mask.width && y < mask.height && mask[(x, y)];
    let mut maps = vec![0.0; corners.width * corners.height * bins];
    for (cy, row) in maps.chunks_mut(corners.width * bins).enumerate() {
        for (cx, map) in row.chunks_mut(bins).enumerate() {
            // Below zero wraps to a huge index, which `foreground` rejects.
            let (left, up) = (cx.wrapping_sub(1), cy.wrapping_sub(1));
            if !(foreground(cx, cy)
                || foreground(left, cy)
                || foreground(cx, up)
                || foreground(left, up))
            {
                continue;
            }
            let histogram = corners.block(cx, cy);
            // Never zero here: the corner's sum includes a foreground block's pixels.
            let share = 2.0 / f64::from(histogram.iter().sum::<u32>());
            let mut start = -1.0;
            for i in 0..bins {
                let band = f64::from(histogram[i]) * share;
                // The level's point within its band, then bounded. Comparisons, not `clamp`, so a NaN passes through
                // as in Java and inverted bounds (impossible at 256 bins) cannot panic.
                let mut level = start + position[i] * band;
                start += band;
                if level < floor[i] {
                    level = floor[i];
                }
                if level > ceiling[i] {
                    level = ceiling[i];
                }
                map[i] = level;
            }
        }
    }
    let map = |cx: usize, cy: usize| {
        let at = (cy * corners.width + cx) * bins;
        &maps[at..at + bins]
    };

    let grid = &blocks.primary;
    let mut output = Grid::new(image.width, image.height, -1.0);
    for (by, rows) in grid.y.windows(2).enumerate() {
        for (bx, columns) in grid.x.windows(2).enumerate() {
            if !mask[(bx, by)] {
                continue;
            }
            let (above_left, above_right) = (map(bx, by), map(bx + 1, by));
            let (below_left, below_right) = (map(bx, by + 1), map(bx + 1, by + 1));
            let (height, width) = (rows[1] - rows[0], columns[1] - columns[0]);
            for y in rows[0]..rows[1] {
                // The pixel centre's offset through the block, 0.0..1.0.
                let down = (f64::from(y - rows[0]) + 0.5) / f64::from(height);
                for x in columns[0]..columns[1] {
                    let across = (f64::from(x - columns[0]) + 0.5) / f64::from(width);
                    // Truncating, saturating cast as Java's `(int)`, then clamped into the bins.
                    let bin = (image[(x as usize, y as usize)] * bins as f64) as i32;
                    let bin = bin.clamp(0, top_bin as i32) as usize;
                    // Down both sides first, then across.
                    let left = above_left[bin] + down * (below_left[bin] - above_left[bin]);
                    let right = above_right[bin] + down * (below_right[bin] - above_right[bin]);
                    output[(x as usize, y as usize)] = left + across * (right - left);
                }
            }
        }
    }
    output
}

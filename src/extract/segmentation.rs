//! The block mask: which blocks hold fingerprint, judged by contrast (the contrast masks mark low-contrast blocks) and
//! cleaned up by vote filters; then that mask per pixel, and an inner mask kept clear of its edges.

use crate::extract::blocks::Blocks;
use crate::extract::histogram::Histograms;
use crate::grid::Grid;
use crate::numeric::round_half_up;

/// Fraction of a block's pixels ignored at each end of its histogram when measuring contrast.
const CONTRAST_CLIP_FRACTION: f64 = 0.08;
const ABSOLUTE_CONTRAST_FLOOR: f64 = 17.0 / 255.0;
/// Fraction of the typical high contrast a block needs.
const RELATIVE_CONTRAST_FLOOR: f64 = 0.34;
/// Pixels' worth of the highest-contrast blocks that set the typical contrast.
const TYPICAL_CONTRAST_PIXELS: i32 = 168_568;
/// Fraction of those blocks, highest first, averaged into the typical contrast.
const TYPICAL_CONTRAST_FRACTION: f64 = 0.49;
const STRAY_VOTE_RADIUS: usize = 1;
const STRAY_VOTE_MAJORITY: f64 = 0.7;
const STRAY_VOTE_BORDER_DISTANCE: usize = 4;
const OUTLINE_VOTE_RADIUS: usize = 7;
const OUTLINE_VOTE_MAJORITY: f64 = 0.51;
const OUTLINE_VOTE_BORDER_DISTANCE: usize = 4;

/// Each block's grey-level spread once the darkest and lightest `CONTRAST_CLIP_FRACTION` of its pixels are set aside,
/// as a fraction of the full range.
pub fn contrast(histograms: &Histograms) -> Grid<f64> {
    let bins = histograms.bins;
    let mut contrast = Grid::new(histograms.width, histograms.height, 0.0);
    for y in 0..histograms.height {
        for x in 0..histograms.width {
            let histogram = histograms.block(x, y);
            let volume: u32 = histogram.iter().sum();
            let clip_limit = round_half_up(f64::from(volume) * CONTRAST_CLIP_FRACTION);
            // The first bin, from each end, where the running count passes the clip limit; Java's defaults when none
            // does.
            let mut below = 0;
            let lower = (0..bins)
                .find(|&i| {
                    below += i64::from(histogram[i]);
                    below > clip_limit
                })
                .unwrap_or(bins - 1);
            let mut above = 0;
            let upper = (0..bins)
                .rev()
                .find(|&i| {
                    above += i64::from(histogram[i]);
                    above > clip_limit
                })
                .unwrap_or(0);
            contrast[(x, y)] = (upper as i32 - lower as i32) as f64 * (1.0 / (bins - 1) as f64);
        }
    }
    contrast
}

pub fn absolute_mask(contrast: &Grid<f64>) -> Grid<bool> {
    Grid {
        width: contrast.width,
        height: contrast.height,
        cells: contrast
            .cells
            .iter()
            .map(|&block| block < ABSOLUTE_CONTRAST_FLOOR)
            .collect(),
    }
}

/// Masks blocks below a fraction of the average contrast of the image's highest-contrast blocks.
pub fn relative_mask(contrast: &Grid<f64>, blocks: &Blocks) -> Grid<bool> {
    let mut sorted = contrast.cells.clone();
    // Descending, as Java's reversed `Double` natural order (no NaN arises).
    sorted.sort_by(|a, b| b.total_cmp(a));
    let pixels_per_block = blocks.pixels.x.wrapping_mul(blocks.pixels.y)
        / blocks
            .primary
            .blocks
            .x
            .wrapping_mul(blocks.primary.blocks.y);
    let sample_count = (sorted.len() as i32).min(TYPICAL_CONTRAST_PIXELS / pixels_per_block);
    let considered =
        (round_half_up(f64::from(sample_count) * TYPICAL_CONTRAST_FRACTION) as i32).max(1);
    // Java's `DoubleStream.average()`: Kahan-compensated sum (JDK 21's form, subtracting the compensation at the end)
    // over a count kept as a double.
    let (mut sum, mut compensation, mut count) = (0.0f64, 0.0f64, 0.0f64);
    for &value in sorted.iter().take(considered as usize) {
        count += 1.0;
        let corrected = value - compensation;
        let total = sum + corrected;
        compensation = (total - sum) - corrected;
        sum = total;
    }
    let limit = (sum - compensation) / count * RELATIVE_CONTRAST_FLOOR;
    Grid {
        width: contrast.width,
        height: contrast.height,
        cells: contrast.cells.iter().map(|&block| block < limit).collect(),
    }
}

/// `into |= other`, cell by cell.
fn merge(into: &mut Grid<bool>, other: &Grid<bool>) {
    assert_eq!(
        (into.width, into.height),
        (other.width, other.height),
        "mask sizes differ"
    );
    for (cell, &other) in into.cells.iter_mut().zip(&other.cells) {
        *cell |= other;
    }
}

/// Blocks masked by either contrast test.
pub fn combine(mut absolute: Grid<bool>, relative: &Grid<bool>) -> Grid<bool> {
    merge(&mut absolute, relative);
    absolute
}

/// Vote passes that only ever set cells: one adding to the background, then, inverted so `true` marks fingerprint, two
/// adding to the fingerprint and a wider one smoothing its outline.
pub fn filter(mut mask: Grid<bool>) -> Grid<bool> {
    let strays = |mask: &Grid<bool>| {
        vote(
            mask,
            None,
            STRAY_VOTE_RADIUS,
            STRAY_VOTE_MAJORITY,
            STRAY_VOTE_BORDER_DISTANCE,
        )
    };
    let found = strays(&mask);
    merge(&mut mask, &found);
    for cell in &mut mask.cells {
        *cell = !*cell;
    }
    for _ in 0..2 {
        let found = strays(&mask);
        merge(&mut mask, &found);
    }
    let outline = vote(
        &mask,
        None,
        OUTLINE_VOTE_RADIUS,
        OUTLINE_VOTE_MAJORITY,
        OUTLINE_VOTE_BORDER_DISTANCE,
    );
    merge(&mut mask, &outline);
    mask
}

/// The fingerprint area per primary block (`true` = fingerprint), from the unsmoothed histograms.
pub fn block_mask(blocks: &Blocks, histograms: &Histograms) -> Grid<bool> {
    let contrast = contrast(histograms);
    filter(combine(
        absolute_mask(&contrast),
        &relative_mask(&contrast, blocks),
    ))
}

/// Majority vote: a cell is set when at least `majority` of the cells within `radius` (the square clipped to the grid)
/// are set in `input`. Only cells at least `border_distance` from every edge and set in `mask`, if given, are voted;
/// the rest stay unset.
pub fn vote(
    input: &Grid<bool>,
    mask: Option<&Grid<bool>>,
    radius: usize,
    majority: f64,
    border_distance: usize,
) -> Grid<bool> {
    let (width, height) = (input.width, input.height);
    if let Some(mask) = mask {
        assert_eq!(
            (mask.width, mask.height),
            (width, height),
            "mask sizes differ"
        );
    }
    // Summed-area table: `area_sums[(x, y)]` counts the set cells above and left of `(x, y)`.
    let mut area_sums = Grid::new(width + 1, height + 1, 0u32);
    for y in 0..height {
        let mut row_sum = 0;
        for x in 0..width {
            row_sum += u32::from(input[(x, y)]);
            area_sums[(x + 1, y + 1)] = area_sums[(x + 1, y)] + row_sum;
        }
    }
    let mut output = Grid::new(width, height, false);
    for y in border_distance..height.saturating_sub(border_distance) {
        let (top, bottom) = (y.saturating_sub(radius), (y + radius + 1).min(height));
        for x in border_distance..width.saturating_sub(border_distance) {
            if mask.is_some_and(|mask| !mask[(x, y)]) {
                continue;
            }
            let (left, right) = (x.saturating_sub(radius), (x + radius + 1).min(width));
            let set = area_sums[(right, bottom)] + area_sums[(left, top)]
                - area_sums[(left, bottom)]
                - area_sums[(right, top)];
            let window = (right - left) * (bottom - top);
            output[(x, y)] = set >= (majority * window as f64).ceil() as u32;
        }
    }
    output
}

/// The block mask spread over each primary block's pixels.
pub fn pixel_mask(mask: &Grid<bool>, blocks: &Blocks) -> Grid<bool> {
    let grid = &blocks.primary;
    assert_eq!(
        (mask.width, mask.height),
        (grid.blocks.x as usize, grid.blocks.y as usize),
        "mask size differs from the block count"
    );
    let mut pixels = Grid::new(blocks.pixels.x as usize, blocks.pixels.y as usize, false);
    for (by, rows) in grid.y.windows(2).enumerate() {
        for (bx, columns) in grid.x.windows(2).enumerate() {
            if mask[(bx, by)] {
                for y in rows[0]..rows[1] {
                    for x in columns[0]..columns[1] {
                        pixels[(x as usize, y as usize)] = true;
                    }
                }
            }
        }
    }
    pixels
}

/// Java's shrink schedule for its 14-pixel inner border: 1, then doubling (1, 2, 4) while the total stays within 14,
/// then the remaining 6. Each pass keeps a cell only if the four cells that far away along the axes are set, so these
/// passes are not one 14-pixel pass; the schedule itself sets the result.
const INNER_MASK_SHRINKS: [usize; 5] = [1, 1, 2, 4, 6];

/// The pixel mask kept away from its own edges and from the image's: its one-pixel frame dropped, then shrunk by
/// [`INNER_MASK_SHRINKS`].
pub fn inner_mask(pixels: &Grid<bool>) -> Grid<bool> {
    let (width, height) = (pixels.width, pixels.height);
    let mut inner = Grid::new(width, height, false);
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            inner[(x, y)] = pixels[(x, y)];
        }
    }
    for amount in INNER_MASK_SHRINKS {
        let mut shrunk = Grid::new(width, height, false);
        for y in amount..height.saturating_sub(amount) {
            for x in amount..width.saturating_sub(amount) {
                shrunk[(x, y)] = inner[(x, y - amount)]
                    && inner[(x, y + amount)]
                    && inner[(x - amount, y)]
                    && inner[(x + amount, y)];
            }
        }
        inner = shrunk;
    }
    inner
}

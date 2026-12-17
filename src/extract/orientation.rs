//! Ridge orientation per block. A pixel brighter than both its neighbours at an offset lies on a ridge crossed by that
//! offset, so it votes, by how much brighter, for the ridge direction across it. Votes are doubled-angle vectors
//! (opposite directions agree), summed per block, smoothed over neighbouring blocks, then turned into angles.

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::cancel::check;
use crate::extract::blocks::Blocks;
use crate::geometry::{Point, Vec2};
use crate::grid::Grid;
use crate::numeric;

/// Sample offsets' length range, in pixels.
const MIN_SAMPLE_RADIUS: f64 = 2.0;
const MAX_SAMPLE_RADIUS: f64 = 6.0;
/// Rows take their samples from split `y % SPLITS`, so neighbouring rows test different offsets.
const SPLITS: usize = 50;
const SAMPLES_PER_SPLIT: usize = 20;
/// Block smoothing sums the square of this radius around each block.
const SMOOTHING_RADIUS: usize = 1;

/// One offset a pixel is compared along, and the doubled-angle unit vector of the ridge direction perpendicular to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub offset: Point,
    pub orientation: Vec2,
}

/// Java's fixed pseudo-random plan: per split, distinct offsets at a uniform angle in `(0, π)` and an exponentially
/// distributed length between the two radii, rounded to pixels.
pub fn sampling_plan() -> &'static [Vec<Sample>] {
    static PLAN: OnceLock<Vec<Vec<Sample>>> = OnceLock::new();
    PLAN.get_or_init(|| {
        const PRIME: i32 = 1_610_612_741;
        const BITS: u32 = 30;
        // The seed is cubed in Java's 32-bit int, wrapping, before it widens to the 64-bit state.
        let mut state = i64::from(PRIME.wrapping_mul(PRIME).wrapping_mul(PRIME));
        // In (0, 1): the state's low bits after each step, centred in their interval.
        let mut next = || {
            state = state.wrapping_mul(i64::from(PRIME));
            ((state & ((1 << BITS) - 1)) as f64 + 0.5) * (1.0 / f64::from(1u32 << BITS))
        };
        (0..SPLITS)
            .map(|_| {
                let mut split: Vec<Sample> = Vec::with_capacity(SAMPLES_PER_SPLIT);
                while split.len() < SAMPLES_PER_SPLIT {
                    check();
                    let angle = next() * PI;
                    let length = numeric::pow(MAX_SAMPLE_RADIUS / MIN_SAMPLE_RADIUS, next())
                        * MIN_SAMPLE_RADIUS;
                    let offset = numeric::unit_vector(angle).scale(length).round();
                    // Java also redraws zero and upward (y < 0) offsets, which never occur: the angle lies in
                    // (0, π_f64], where sin > 0, and a length over 2 rounds at least one component away from zero.
                    if split.iter().any(|sample| sample.offset == offset) {
                        continue;
                    }
                    let across = numeric::vector_angle(offset.to_vec2());
                    let orientation = numeric::unit_vector(numeric::add_angles(
                        numeric::to_orientation(across),
                        PI,
                    ));
                    split.push(Sample {
                        offset,
                        orientation,
                    });
                }
                split
            })
            .collect()
    })
}

/// Each pixel's summed votes. Per block row, only pixels from the first masked block's left edge to the last one's
/// right edge vote; that bounds Java's recorded output, and covers every masked block, the only ones read later.
pub fn pixelwise(image: &Grid<f64>, mask: &Grid<bool>, blocks: &Blocks) -> Grid<Vec2> {
    let plan = sampling_plan();
    let grid = &blocks.primary;
    let (width, height) = (image.width as i32, image.height as i32);
    let pixel = |x: i32, y: i32| image[(x as usize, y as usize)];
    let mut votes = Grid::new(image.width, image.height, Vec2::default());
    for (by, rows) in grid.y.windows(2).enumerate() {
        let row = &mask.cells[by * mask.width..(by + 1) * mask.width];
        let (Some(first), Some(last)) = (row.iter().position(|&m| m), row.iter().rposition(|&m| m))
        else {
            continue;
        };
        let (left, right) = (grid.x[first], grid.x[last + 1]);
        for y in rows[0]..rows[1] {
            for sample in &plan[y as usize % SPLITS] {
                let Point { x: dx, y: dy } = sample.offset;
                // Java keeps the offset's whole bounding square inside the image, not just the two neighbours.
                let radius = dx.abs().max(dy.abs());
                if y - radius < 0 || y + radius >= height {
                    continue;
                }
                for x in radius.max(left)..(width - radius).min(right) {
                    // The equalised image is finite, so Java's NaN-propagating max needs no emulation; signed zeros
                    // cannot make the strength positive either way.
                    let strength = pixel(x, y) - pixel(x - dx, y - dy).max(pixel(x + dx, y + dy));
                    if strength > 0.0 {
                        votes[(x as usize, y as usize)] += sample.orientation.scale(strength);
                    }
                }
            }
        }
    }
    votes
}

/// Each masked block's votes summed row by row; other blocks stay zero as Java records them (smoothing reads only
/// masked blocks).
pub fn blocks(pixelwise: &Grid<Vec2>, mask: &Grid<bool>, blocks: &Blocks) -> Grid<Vec2> {
    let grid = &blocks.primary;
    let mut sums = Grid::new(mask.width, mask.height, Vec2::default());
    for (by, rows) in grid.y.windows(2).enumerate() {
        for (bx, columns) in grid.x.windows(2).enumerate() {
            if !mask[(bx, by)] {
                continue;
            }
            let sum = &mut sums[(bx, by)];
            for y in rows[0]..rows[1] {
                for x in columns[0]..columns[1] {
                    *sum += pixelwise[(x as usize, y as usize)];
                }
            }
        }
    }
    sums
}

/// Each masked block's sum over the masked blocks within `SMOOTHING_RADIUS`, itself included, row by row; other blocks
/// stay zero.
pub fn smooth(sums: &Grid<Vec2>, mask: &Grid<bool>) -> Grid<Vec2> {
    let (width, height) = (mask.width, mask.height);
    let mut smoothed = Grid::new(width, height, Vec2::default());
    for y in 0..height {
        for x in 0..width {
            if !mask[(x, y)] {
                continue;
            }
            let total = &mut smoothed[(x, y)];
            for ny in y.saturating_sub(SMOOTHING_RADIUS)..(y + SMOOTHING_RADIUS + 1).min(height) {
                for nx in x.saturating_sub(SMOOTHING_RADIUS)..(x + SMOOTHING_RADIUS + 1).min(width)
                {
                    if mask[(nx, ny)] {
                        *total += sums[(nx, ny)];
                    }
                }
            }
        }
    }
    smoothed
}

/// Each block's orientation as a doubled angle in `[0, 2π]` (exactly 2π where [`numeric::vector_angle`] rounds up).
/// Unmasked blocks smooth to (+0, +0), whose angle is the 0 Java gives them.
pub fn compute(image: &Grid<f64>, mask: &Grid<bool>, blocks: &Blocks) -> Grid<f64> {
    let smoothed = smooth(
        &self::blocks(&pixelwise(image, mask, blocks), mask, blocks),
        mask,
    );
    Grid {
        width: smoothed.width,
        height: smoothed.height,
        cells: smoothed
            .cells
            .iter()
            .map(|&vector| numeric::vector_angle(vector))
            .collect(),
    }
}

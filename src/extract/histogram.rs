//! Per-block grey-level histograms of the scaled image.

use crate::extract::blocks::Blocks;
use crate::grid::Grid;

/// Bins per histogram, spanning grey levels 0.0..1.0.
pub const HISTOGRAM_DEPTH: usize = 256;

/// One histogram per block, `width` × `height` blocks of `bins` counts each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histograms {
    pub width: usize,
    pub height: usize,
    pub bins: usize,
    /// Block-major: block `(x, y)`'s bins start at `(y * width + x) * bins`.
    pub counts: Vec<u32>,
}

impl Histograms {
    pub fn new(width: usize, height: usize, bins: usize) -> Self {
        Self {
            width,
            height,
            bins,
            counts: vec![0; width * height * bins],
        }
    }

    /// Block `(x, y)`'s bins.
    pub fn block(&self, x: usize, y: usize) -> &[u32] {
        assert!(
            x < self.width && y < self.height,
            "block ({x}, {y}) outside"
        );
        let start = (y * self.width + x) * self.bins;
        &self.counts[start..start + self.bins]
    }

    fn block_mut(&mut self, x: usize, y: usize) -> &mut [u32] {
        assert!(
            x < self.width && y < self.height,
            "block ({x}, {y}) outside"
        );
        let start = (y * self.width + x) * self.bins;
        &mut self.counts[start..start + self.bins]
    }
}

/// Each primary block's histogram.
pub fn local(blocks: &Blocks, image: &Grid<f64>) -> Histograms {
    let grid = &blocks.primary;
    let mut histograms = Histograms::new(
        grid.blocks.x as usize,
        grid.blocks.y as usize,
        HISTOGRAM_DEPTH,
    );
    let top_bin = HISTOGRAM_DEPTH as i32 - 1;
    for (by, rows) in grid.y.windows(2).enumerate() {
        for (bx, columns) in grid.x.windows(2).enumerate() {
            let histogram = histograms.block_mut(bx, by);
            for y in rows[0]..rows[1] {
                for x in columns[0]..columns[1] {
                    // Truncating, saturating cast as Java's `(int)`, then clamped into the bins.
                    let bin = (image[(x as usize, y as usize)] * HISTOGRAM_DEPTH as f64) as i32;
                    histogram[bin.clamp(0, top_bin) as usize] += 1;
                }
            }
        }
    }
    histograms
}

/// Each secondary block (block corner) gets the sum of the up to four primary blocks touching it.
pub fn smooth(blocks: &Blocks, input: &Histograms) -> Histograms {
    let corners = blocks.secondary.blocks;
    let mut output = Histograms::new(corners.x as usize, corners.y as usize, input.bins);
    for y in 0..output.height {
        for x in 0..output.width {
            // Below zero wraps to a huge index, so one bound check drops blocks off either edge.
            let (left, up) = (x.wrapping_sub(1), y.wrapping_sub(1));
            for (bx, by) in [(x, y), (left, y), (x, up), (left, up)] {
                if bx >= input.width || by >= input.height {
                    continue;
                }
                for (sum, count) in output.block_mut(x, y).iter_mut().zip(input.block(bx, by)) {
                    *sum += count;
                }
            }
        }
    }
    output
}

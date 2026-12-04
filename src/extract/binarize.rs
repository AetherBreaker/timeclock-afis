//! Binarisation: ridges are the pixels the along-ridge smoothing leaves brighter than the across-ridge smoothing,
//! within the mask; then vote-filter cleanup, and the inverted image the valley skeleton is traced from.

use crate::extract::blocks::Blocks;
use crate::extract::segmentation::{self, vote};
use crate::grid::Grid;

const VOTE_RADIUS: usize = 2;
const VOTE_MAJORITY: f64 = 0.61;
const VOTE_BORDER_DISTANCE: usize = 17;

/// Ridge pixels (`true`) of the masked blocks: `parallel` above `orthogonal`; unmasked blocks stay unset.
pub fn binarize(
    parallel: &Grid<f64>,
    orthogonal: &Grid<f64>,
    mask: &Grid<bool>,
    blocks: &Blocks,
) -> Grid<bool> {
    let pixels = segmentation::pixel_mask(mask, blocks);
    assert_eq!(
        (
            parallel.width,
            parallel.height,
            orthogonal.width,
            orthogonal.height
        ),
        (pixels.width, pixels.height, pixels.width, pixels.height),
        "image sizes differ"
    );
    Grid {
        width: pixels.width,
        height: pixels.height,
        cells: (pixels
            .cells
            .iter()
            .zip(&parallel.cells)
            .zip(&orthogonal.cells))
        .map(|((&masked, &parallel), &orthogonal)| masked && parallel - orthogonal > 0.0)
        .collect(),
    }
}

/// Within the pixel `mask`, clears pixels outvoted by unset neighbours and sets pixels outvoted by set ones (both votes
/// read the image as binarised), then clears every diagonal-only 2x2 crossing.
pub fn cleanup(binary: &mut Grid<bool>, mask: &Grid<bool>) {
    let inverted = Grid {
        width: binary.width,
        height: binary.height,
        cells: binary.cells.iter().map(|&pixel| !pixel).collect(),
    };
    let islands = vote(
        &inverted,
        Some(mask),
        VOTE_RADIUS,
        VOTE_MAJORITY,
        VOTE_BORDER_DISTANCE,
    );
    let holes = vote(
        binary,
        Some(mask),
        VOTE_RADIUS,
        VOTE_MAJORITY,
        VOTE_BORDER_DISTANCE,
    );
    for ((pixel, &island), &hole) in binary
        .cells
        .iter_mut()
        .zip(&islands.cells)
        .zip(&holes.cells)
    {
        *pixel = *pixel && !island || hole;
    }
    // In place, row-major, so a clearing is seen by later windows of the same sweep; clearing can expose new
    // crossings, hence the repeat until a sweep changes nothing.
    let (width, height) = (binary.width, binary.height);
    let mut changed = true;
    while changed {
        changed = false;
        for y in 0..height.saturating_sub(1) {
            for x in 0..width.saturating_sub(1) {
                let corners = [(x, y), (x + 1, y + 1), (x + 1, y), (x, y + 1)];
                let [a, d, b, c] = corners.map(|corner| binary[corner]);
                if a == d && b == c && a != b {
                    for corner in corners {
                        binary[corner] = false;
                    }
                    changed = true;
                }
            }
        }
    }
}

/// Valleys: unset pixels within the pixel `mask`.
pub fn invert(binary: &Grid<bool>, mask: &Grid<bool>) -> Grid<bool> {
    assert_eq!(
        (binary.width, binary.height),
        (mask.width, mask.height),
        "mask size differs"
    );
    Grid {
        width: binary.width,
        height: binary.height,
        cells: (binary.cells.iter().zip(&mask.cells))
            .map(|(&pixel, &masked)| !pixel && masked)
            .collect(),
    }
}

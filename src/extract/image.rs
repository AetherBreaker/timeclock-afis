//! The input image as the extractor sees it: darkness in 0..=1, resampled to 500 dpi.

use crate::extract::blocks::BLOCK_SIZE;
use crate::grid::Grid;
use crate::numeric::round_half_up;

/// Raw 8-bit grey pixels, row-major, as darkness: 0 for white, 1 for black.
pub fn decode(pixels: &[u8], width: usize, height: usize) -> Grid<f64> {
    assert_eq!(
        pixels.len(),
        width * height,
        "pixel count for {width}x{height}"
    );
    Grid {
        width,
        height,
        cells: pixels
            .iter()
            .map(|&pixel| 1.0 - f64::from(pixel) / 255.0)
            .collect(),
    }
}

/// The size of a `width` x `height` image scanned at `dpi` once rescaled to 500 dpi, each side as Java's
/// `(int)Math.round(..)`: the long narrows to int with wrap-around.
///
/// `None` for a size Java's pipeline throws on, in 32-bit `int` arithmetic:
/// - a side not positive: a zero side divides by zero in the block map, a negative one is a negative array size;
/// - a side whose block-map bounds wrap (`side * ceil(side / 15)` beyond `int`, from 179,476 pixels): the first
///   wrapped bound is negative, so the block starting there reads pixels left of (or above) the image. Where only the
///   last bound wraps (a few sizes just past the limit) Java instead runs on with an empty last block column, which
///   this port does not reproduce and rejects too;
/// - `2 * width * height` beyond `int`: the pixelwise orientation field's `new double[2 * width * height]`, the largest
///   image-sized array, wraps negative, or at a doubled area of 2^32 and more the rescaled image's own array is too
///   short for the pixels written into it. Every other image-sized array (pixel grids, block histograms) is smaller
///   whenever no block bound wraps.
pub fn scaled_size(width: usize, height: usize, dpi: f64) -> Option<(usize, usize)> {
    let side = |pixels: usize| {
        let scaled = round_half_up(500.0 / dpi * pixels as f64) as i32;
        let blocks = (i64::from(scaled) + i64::from(BLOCK_SIZE) - 1) / i64::from(BLOCK_SIZE);
        (scaled > 0 && i64::from(scaled) * blocks <= i64::from(i32::MAX)).then_some(scaled as usize)
    };
    let (width, height) = (side(width)?, side(height)?);
    (2 * width as u64 * height as u64 <= i32::MAX as u64).then_some((width, height))
}

/// Resamples an image scanned at `dpi` to 500 dpi. Each output pixel covers a rectangle of input pixels; its value is
/// their overlap-weighted sum times the area ratio. A size that rounds to the input's returns the input unchanged.
/// Panics on a size [`scaled_size`] rejects.
pub fn rescale(image: &Grid<f64>, dpi: f64) -> Grid<f64> {
    let (width, height) = scaled_size(image.width, image.height, dpi).unwrap_or_else(|| {
        panic!(
            "{}x{} at {dpi} dpi rescales to a size Java cannot extract from",
            image.width, image.height
        )
    });
    if width == image.width && height == image.height {
        return image.clone();
    }
    let scale_x = width as f64 / image.width as f64;
    let scale_y = height as f64 / image.height as f64;
    let descale_x = 1.0 / scale_x;
    let descale_y = 1.0 / scale_y;
    let mut output = Grid::new(width, height, 0.0);
    for y in 0..height {
        let y1 = y as f64 * descale_y;
        let y2 = y1 + descale_y;
        for x in 0..width {
            let x1 = x as f64 * descale_x;
            let x2 = x1 + descale_x;
            let mut sum = 0.0;
            for oy in y1 as usize..(y2.ceil() as usize).min(image.height) {
                let ry = ((oy + 1) as f64).min(y2) - (oy as f64).max(y1);
                for ox in x1 as usize..(x2.ceil() as usize).min(image.width) {
                    let rx = ((ox + 1) as f64).min(x2) - (ox as f64).max(x1);
                    sum += rx * ry * image[(ox, oy)];
                }
            }
            output[(x, y)] = sum * (scale_x * scale_y);
        }
    }
    output
}

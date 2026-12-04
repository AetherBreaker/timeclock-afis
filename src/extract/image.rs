//! The input image as the extractor sees it: darkness in 0..=1, resampled to 500 dpi.

use crate::extract::blocks::MAX_BLOCK_SIDE;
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
/// `None` for a size Java's pipeline throws on whatever its heap:
/// - a scaled side not positive: a zero side divides by zero in the block map, a negative one is a negative array size;
/// - a scaled side where a block-map bound before the last wraps (`side * (ceil(side / 15) - 1)` beyond `int`, from
///   179,481 pixels): that bound is negative, so the block starting there reads pixels left of (or above) the image.
///   From 179,476 to 179,480 pixels only the last bound wraps: Java runs on with an empty last block, leaving the
///   pixels past the one before it in no block, and so does `Blocks::new`;
/// - an image-sized array longer than [`MAX_ARRAY`]. The longest are the input's `byte[]` and decoded `double[]`
///   (`width * height`) and the pixelwise orientation field (`2 * scaled width * scaled height` doubles), which also
///   covers every rescaled grid. The block histograms stay below the limit.
pub fn scaled_size(width: usize, height: usize, dpi: f64) -> Option<(usize, usize)> {
    let side = |pixels: usize| {
        let scaled = round_half_up(500.0 / dpi * pixels as f64) as i32;
        let blocks =
            (i64::from(scaled) + i64::from(MAX_BLOCK_SIDE) - 1) / i64::from(MAX_BLOCK_SIDE);
        (scaled > 0 && i64::from(scaled) * (blocks - 1) <= i64::from(i32::MAX))
            .then_some(scaled as usize)
    };
    let (scaled_width, scaled_height) = (side(width)?, side(height)?);
    let fits = |length: u64| length <= MAX_ARRAY as u64;
    (fits(width as u64 * height as u64) && fits(2 * scaled_width as u64 * scaled_height as u64))
        .then_some((scaled_width, scaled_height))
}

/// The longest array HotSpot allocates: two below `int`'s maximum. Longer ones throw "Requested array size exceeds VM
/// limit" whatever the heap. A length whose `int` product wrapped throws too: NegativeArraySizeException when
/// negative, ArrayIndexOutOfBoundsException when too short for its indices.
pub const MAX_ARRAY: usize = i32::MAX as usize - 2;

/// Resamples an image scanned at `dpi` to 500 dpi. Each output pixel covers a rectangle of input pixels; its value is
/// their overlap-weighted sum times the area ratio. A size that rounds to the input's returns the input unchanged.
/// Panics on a size [`scaled_size`] rejects.
pub fn rescale(image: &Grid<f64>, dpi: f64) -> Grid<f64> {
    let (width, height) = scaled_size(image.width, image.height, dpi).unwrap_or_else(|| {
        panic!(
            "{}x{} at {dpi} dpi is a size Java cannot extract from",
            image.width, image.height
        )
    });
    if width == image.width && height == image.height {
        return image.clone();
    }
    // Output pixels per input pixel along each axis, and its inverse: an output pixel's side in input pixels.
    let ratio_x = width as f64 / image.width as f64;
    let ratio_y = height as f64 / image.height as f64;
    let side_x = 1.0 / ratio_x;
    let side_y = 1.0 / ratio_y;
    let mut output = Grid::new(width, height, 0.0);
    for y in 0..height {
        // The output pixel's input rectangle spans `left..right` by `top..bottom`.
        let top = y as f64 * side_y;
        let bottom = top + side_y;
        for x in 0..width {
            let left = x as f64 * side_x;
            let right = left + side_x;
            let mut sum = 0.0;
            for row in top as usize..(bottom.ceil() as usize).min(image.height) {
                // Each input pixel is weighted by the part of it inside the rectangle.
                let height_inside = ((row + 1) as f64).min(bottom) - (row as f64).max(top);
                for column in left as usize..(right.ceil() as usize).min(image.width) {
                    let width_inside = ((column + 1) as f64).min(right) - (column as f64).max(left);
                    sum += width_inside * height_inside * image[(column, row)];
                }
            }
            output[(x, y)] = sum * (ratio_x * ratio_y);
        }
    }
    output
}

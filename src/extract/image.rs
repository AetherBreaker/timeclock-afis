//! The input image as the extractor sees it: darkness in 0..=1, resampled to 500 dpi.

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

/// A side of `pixels` scanned at `dpi`, rescaled to 500 dpi as Java's `(int)Math.round(..)` does: the long narrows to
/// int with wrap-around. `None` where that is not positive: Java then fails inside its pipeline (a zero side divides
/// by zero, a negative one is a negative array size).
pub fn scaled_size(pixels: usize, dpi: f64) -> Option<usize> {
    let scaled = round_half_up(500.0 / dpi * pixels as f64) as i32;
    usize::try_from(scaled).ok().filter(|&size| size > 0)
}

/// Resamples an image scanned at `dpi` to 500 dpi. Each output pixel covers a rectangle of input pixels; its value is
/// their overlap-weighted sum times the area ratio. A size that rounds to the input's returns the input unchanged.
/// Panics on a side [`scaled_size`] rejects.
pub fn rescale(image: &Grid<f64>, dpi: f64) -> Grid<f64> {
    let size = |pixels: usize| {
        scaled_size(pixels, dpi)
            .unwrap_or_else(|| panic!("{pixels} pixels at {dpi} dpi rescale to nothing"))
    };
    let (width, height) = (size(image.width), size(image.height));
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

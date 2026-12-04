//! Oriented smoothing: each masked block's pixels become the mean of the image along a short line through them, at an
//! angle set by the block's ridge orientation. The parallel pass runs along the ridges, the orthogonal pass across them.

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::extract::blocks::Blocks;
use crate::geometry::Point;
use crate::grid::Grid;
use crate::numeric;

/// One smoothing pass: its line table, and the rotation from a block's orientation to the line's.
pub struct Pass {
    /// Orientation buckets, one line each.
    resolution: i32,
    /// The longest offset's length, in pixels.
    radius: i32,
    /// Ratio between successive offset lengths.
    step: f64,
    /// Added to the block's doubled-angle orientation; π turns the line a quarter turn.
    rotation: f64,
    lines: OnceLock<Vec<Vec<Point>>>,
}

pub static PARALLEL: Pass = Pass {
    resolution: 32,
    radius: 7,
    step: 1.59,
    rotation: 0.0,
    lines: OnceLock::new(),
};

pub static ORTHOGONAL: Pass = Pass {
    resolution: 11,
    radius: 4,
    step: 1.11,
    rotation: PI,
    lines: OnceLock::new(),
};

impl Pass {
    /// Per orientation bucket, the offsets of its line through the bucket's centre direction: the origin, then each
    /// distinct offset at lengths `radius`, `radius / step`, ... down to 0.5, followed by its mirror image.
    pub fn lines(&self) -> &[Vec<Point>] {
        self.lines.get_or_init(|| {
            (0..self.resolution)
                .map(|bucket| {
                    let direction = numeric::unit_vector(numeric::from_orientation(
                        numeric::bucket_center(bucket, self.resolution),
                    ));
                    let mut line = vec![Point::default()];
                    let mut length = f64::from(self.radius);
                    while length >= 0.5 {
                        let offset = direction.scale(length).round();
                        if !line.contains(&offset) {
                            line.push(offset);
                            line.push(-offset);
                        }
                        length /= self.step;
                    }
                    line
                })
                .collect()
        })
    }

    /// Unmasked blocks stay 0. Offsets falling outside the image are left out of the sum, but the mean still divides
    /// by the whole line's length, as Java's does.
    fn smooth(
        &self,
        input: &Grid<f64>,
        angles: &Grid<f64>,
        mask: &Grid<bool>,
        blocks: &Blocks,
    ) -> Grid<f64> {
        let lines = self.lines();
        let grid = &blocks.primary;
        let (width, height) = (input.width as i32, input.height as i32);
        let mut output = Grid::new(input.width, input.height, 0.0);
        for (by, rows) in grid.y.windows(2).enumerate() {
            for (bx, columns) in grid.x.windows(2).enumerate() {
                if !mask[(bx, by)] {
                    continue;
                }
                // Adding the rotation even when it is 0 matters: an angle that rounded up to exactly 2π wraps to
                // bucket 0, where quantising it unwrapped would clamp it into the last bucket.
                let angle = numeric::add_angles(angles[(bx, by)], self.rotation);
                let line = &lines[numeric::quantize_angle(angle, self.resolution) as usize];
                let scale = 1.0 / line.len() as f64;
                for y in rows[0]..rows[1] {
                    for x in columns[0]..columns[1] {
                        let mut sum = 0.0;
                        for offset in line {
                            let (sx, sy) = (x + offset.x, y + offset.y);
                            if (0..width).contains(&sx) && (0..height).contains(&sy) {
                                sum += input[(sx as usize, sy as usize)];
                            }
                        }
                        output[(x as usize, y as usize)] = sum * scale;
                    }
                }
            }
        }
        output
    }
}

/// Smooths the equalised image along each masked block's ridges (`angles`: block orientations, doubled angles).
pub fn parallel(
    image: &Grid<f64>,
    angles: &Grid<f64>,
    mask: &Grid<bool>,
    blocks: &Blocks,
) -> Grid<f64> {
    PARALLEL.smooth(image, angles, mask, blocks)
}

/// Smooths the parallel pass's output across each masked block's ridges.
pub fn orthogonal(
    parallel: &Grid<f64>,
    angles: &Grid<f64>,
    mask: &Grid<bool>,
    blocks: &Blocks,
) -> Grid<f64> {
    ORTHOGONAL.smooth(parallel, angles, mask, blocks)
}

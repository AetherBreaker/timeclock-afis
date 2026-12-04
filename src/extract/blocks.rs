//! The block map: the image cut into near-equal blocks (primary), and a grid whose inner corners are the primary
//! blocks' centres (secondary), for interpolating between block centres.

use crate::geometry::Point;

/// Largest block side, in pixels.
pub const MAX_BLOCK_SIDE: i32 = 15;

/// Block boundaries per axis: block `(i, j)` spans `x[i]..x[i + 1]` by `y[j]..y[j + 1]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockGrid {
    /// Block counts; each boundary list has one entry more.
    pub blocks: Point,
    pub x: Vec<i32>,
    pub y: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks {
    /// Image size.
    pub pixels: Point,
    pub primary: BlockGrid,
    pub secondary: BlockGrid,
}

impl Blocks {
    /// Panics on a zero dimension, where Java divides by zero. Arithmetic is Java's 32-bit `int`, wrapping as it does.
    pub fn new(width: usize, height: usize, block_size: i32) -> Self {
        let pixels = Point::new(
            i32::try_from(width).expect("width fits an int"),
            i32::try_from(height).expect("height fits an int"),
        );
        // The fewest blocks of at most `block_size`, sizes differing by at most one.
        let count = |pixels: i32| pixels.wrapping_add(block_size - 1) / block_size;
        let blocks = Point::new(count(pixels.x), count(pixels.y));
        let primary_bounds = |count: i32, pixels: i32| -> Vec<i32> {
            (0..=count)
                .map(|i| i.wrapping_mul(pixels) / count)
                .collect()
        };
        // The image edges, with every primary block's centre between them.
        let secondary_bounds = |primary: &[i32], pixels: i32| -> Vec<i32> {
            let mut bounds = vec![0];
            bounds.extend(
                primary
                    .windows(2)
                    .map(|pair| pair[0].wrapping_add(pair[1]) / 2),
            );
            bounds.push(pixels);
            bounds
        };
        let primary = BlockGrid {
            blocks,
            x: primary_bounds(blocks.x, pixels.x),
            y: primary_bounds(blocks.y, pixels.y),
        };
        let secondary = BlockGrid {
            blocks: blocks + Point::new(1, 1),
            x: secondary_bounds(&primary.x, pixels.x),
            y: secondary_bounds(&primary.y, pixels.y),
        };
        Self {
            pixels,
            primary,
            secondary,
        }
    }
}

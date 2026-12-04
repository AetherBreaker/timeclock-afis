//! The skeleton graph: minutiae (line ends and branchings) joined by ridges, traced from a thinned image.

use crate::extract::SkeletonKind;
use crate::geometry::{NEIGHBORS, Point};
use crate::grid::Grid;

/// Minutiae joined by ridges, by index. Java's observable orders are kept as list orders: `minutiae` is the skeleton's
/// minutia order, and each minutia's `ridges` lists the ridges leaving it in the order they were attached.
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub kind: SkeletonKind,
    pub width: usize,
    pub height: usize,
    pub minutiae: Vec<SkeletonMinutia>,
    /// Every ridge ever added. A ridge belongs to the skeleton while its `start` lists it forward and its `end` lists it
    /// reversed; one dropped from both lists is left here unreferenced, so no index shifts.
    pub ridges: Vec<Ridge>,
}

#[derive(Clone, Debug)]
pub struct SkeletonMinutia {
    pub position: Point,
    /// The ridges leaving this minutia, each walked away from it.
    pub ridges: Vec<DirectedRidge>,
}

#[derive(Clone, Debug)]
pub struct Ridge {
    /// From `start` to `end`: the direction the ridge was created in, which is the one Java's debug feed writes.
    pub points: Vec<Point>,
    /// Indices into [`Skeleton::minutiae`]; equal for a ridge that loops back to its minutia.
    pub start: usize,
    pub end: usize,
}

/// A ridge walked from its start (`reversed` false) or from its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectedRidge {
    pub ridge: usize,
    pub reversed: bool,
}

impl Skeleton {
    /// Adds a ridge, listing it at `start` and then, reversed, at `end` (both at one minutia for a loop), as Java
    /// attaches a new ridge's two ends.
    pub fn add_ridge(&mut self, points: Vec<Point>, start: usize, end: usize) -> usize {
        let ridge = self.ridges.len();
        self.ridges.push(Ridge { points, start, end });
        self.minutiae[start].ridges.push(DirectedRidge {
            ridge,
            reversed: false,
        });
        self.minutiae[end].ridges.push(DirectedRidge {
            ridge,
            reversed: true,
        });
        ridge
    }
}

/// The skeleton graph of a thinned image.
///
/// Set pixels with one set neighbour (ends) or more than two (branchings) are minutia pixels. Each 8-connected group of
/// them is one minutia at the group's mean, truncated, ordered by the group's first pixel in row-major order. Every
/// other set pixel has two set neighbours, so it lies on a chain between minutia pixels; each chain becomes one ridge,
/// extended at both ends by a line to its minutia's centre. Chains are traced from the minutia pixels in row-major
/// order, trying neighbours in [`NEIGHBORS`] order, which fixes each minutia's ridge order and every ridge's direction.
pub fn trace(thinned: &Grid<bool>, kind: SkeletonKind) -> Skeleton {
    let (width, height) = (thinned.width, thinned.height);
    // Out-of-bounds pixels read as clear.
    let lit = |grid: &Grid<bool>, at: Point| {
        at.x >= 0 && at.y >= 0 && (at.x as usize) < width && (at.y as usize) < height && grid[at]
    };

    let mut is_minutia = Grid::new(width, height, false);
    let mut minutia_pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let at = Point::new(x as i32, y as i32);
            if thinned[at] {
                let neighbors = NEIGHBORS
                    .iter()
                    .filter(|&&offset| lit(thinned, at + offset))
                    .count();
                if neighbors == 1 || neighbors > 2 {
                    is_minutia[at] = true;
                    minutia_pixels.push(at);
                }
            }
        }
    }

    let mut skeleton = Skeleton {
        kind,
        width,
        height,
        minutiae: Vec::new(),
        ridges: Vec::new(),
    };
    // The minutia each minutia pixel belongs to.
    let mut owner: Grid<Option<usize>> = Grid::new(width, height, None);
    for &seed in &minutia_pixels {
        if owner[seed].is_some() {
            continue;
        }
        let minutia = skeleton.minutiae.len();
        owner[seed] = Some(minutia);
        let mut pending = vec![seed];
        // Java sums in 32 bits, wrapping (reachable only on huge filled images, never on thinned ones).
        let (mut sum_x, mut sum_y, mut count) = (0i32, 0i32, 0i32);
        while let Some(at) = pending.pop() {
            sum_x = sum_x.wrapping_add(at.x);
            sum_y = sum_y.wrapping_add(at.y);
            count += 1;
            for offset in NEIGHBORS {
                let next = at + offset;
                if lit(&is_minutia, next) && owner[next].is_none() {
                    owner[next] = Some(minutia);
                    pending.push(next);
                }
            }
        }
        skeleton.minutiae.push(SkeletonMinutia {
            position: Point::new(sum_x / count, sum_y / count),
            ridges: Vec::new(),
        });
    }

    // The chain pixels next to minutia pixels at both ends of each traced ridge, so no chain is traced twice.
    let mut traced_from = Grid::new(width, height, false);
    for &origin in &minutia_pixels {
        for offset in NEIGHBORS {
            let first = origin + offset;
            if !lit(thinned, first) || is_minutia[first] || traced_from[first] {
                continue;
            }
            let start = owner[origin].unwrap();
            // Joined to the centre by the line from the minutia pixel, reversed: Java draws it from the pixel's side.
            let mut points = origin.line_to(skeleton.minutiae[start].position);
            points.reverse();
            points.push(first);
            let (mut previous, mut current) = (origin, first);
            while !is_minutia[current] {
                // A chain pixel's two set neighbours are the one it was reached from and the next.
                let next = NEIGHBORS
                    .iter()
                    .map(|&offset| current + offset)
                    .find(|&next| next != previous && lit(thinned, next))
                    .expect("a chain pixel has two set neighbours");
                (previous, current) = (current, next);
                points.push(current);
            }
            traced_from[first] = true;
            traced_from[previous] = true;
            let end = owner[current].unwrap();
            points.extend(&current.line_to(skeleton.minutiae[end].position)[1..]);
            skeleton.add_ridge(points, start, end);
        }
    }
    skeleton
}

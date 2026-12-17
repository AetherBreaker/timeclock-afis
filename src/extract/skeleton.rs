//! The skeleton graph: minutiae (line ends and branchings) joined by ridges, traced from a thinned image.

use crate::cancel::check;
use crate::extract::SkeletonKind;
use crate::geometry::{NEIGHBORS, Point};
use crate::grid::Grid;

/// Minutiae joined by ridges, by index. Java's observable orders are kept as list orders: `minutiae` is the skeleton's
/// minutia order, and each minutia's `ridges` lists the ridges leaving it in the order they were attached.
///
/// A ridge belongs to the skeleton while its `start` lists it forward and its `end` lists it reversed (a loop is listed
/// twice at one minutia). Ridge lists change only through the methods here, which keep that invariant.
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub kind: SkeletonKind,
    pub width: usize,
    pub height: usize,
    minutiae: Vec<SkeletonMinutia>,
    /// Every ridge ever added, so no index shifts; `None` once detached, so a detached ridge's minutia indices, which go
    /// stale as minutiae are removed, cannot be read.
    ridges: Vec<Option<Ridge>>,
}

#[derive(Clone, Debug)]
pub struct SkeletonMinutia {
    pub position: Point,
    /// The ridges leaving this minutia, each walked away from it.
    ridges: Vec<DirectedRidge>,
}

impl SkeletonMinutia {
    pub fn ridges(&self) -> &[DirectedRidge] {
        &self.ridges
    }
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

impl DirectedRidge {
    /// The same ridge walked the other way.
    pub fn flipped(self) -> Self {
        Self {
            ridge: self.ridge,
            reversed: !self.reversed,
        }
    }
}

impl Skeleton {
    pub fn new(kind: SkeletonKind, width: usize, height: usize) -> Self {
        Self {
            kind,
            width,
            height,
            minutiae: Vec::new(),
            ridges: Vec::new(),
        }
    }

    pub fn minutiae(&self) -> &[SkeletonMinutia] {
        &self.minutiae
    }

    /// Appends a minutia listing no ridges and returns its index.
    pub fn add_minutia(&mut self, position: Point) -> usize {
        self.minutiae.push(SkeletonMinutia {
            position,
            ridges: Vec::new(),
        });
        self.minutiae.len() - 1
    }

    /// Adds a ridge, listing it at `start` and then, reversed, at `end` (both at one minutia for a loop), as Java
    /// attaches a new ridge's two ends.
    pub fn add_ridge(&mut self, points: Vec<Point>, start: usize, end: usize) -> usize {
        let ridge = self.ridges.len();
        self.ridges.push(Some(Ridge { points, start, end }));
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

    /// A ridge still in the skeleton; panics on a detached one.
    pub fn ridge(&self, index: usize) -> &Ridge {
        self.ridges[index]
            .as_ref()
            .unwrap_or_else(|| panic!("ridge {index} was detached"))
    }

    pub(crate) fn points_mut(&mut self, index: usize) -> &mut Vec<Point> {
        &mut self.ridges[index]
            .as_mut()
            .unwrap_or_else(|| panic!("ridge {index} was detached"))
            .points
    }

    /// The minutia `directed` leads to.
    pub fn far_end(&self, directed: DirectedRidge) -> usize {
        let ridge = self.ridge(directed.ridge);
        if directed.reversed {
            ridge.start
        } else {
            ridge.end
        }
    }

    /// Removes a ridge from the skeleton: its forward listing at its start, then its reversed one at its end, each the
    /// first match, so every other listing keeps its order (Java's `List.remove(Object)`).
    pub fn detach(&mut self, index: usize) {
        let ridge = self.ridges[index]
            .take()
            .unwrap_or_else(|| panic!("ridge {index} was detached"));
        for (at, reversed) in [(ridge.start, false), (ridge.end, true)] {
            let listed = &mut self.minutiae[at].ridges;
            let position = listed
                .iter()
                .position(|&d| {
                    d == DirectedRidge {
                        ridge: index,
                        reversed,
                    }
                })
                .expect("a ridge in the skeleton is listed at both ends");
            listed.remove(position);
        }
    }

    /// Re-ends `directed` at minutia `to`: the ridge's listing walked back from its old far end is removed there and
    /// appended at `to`, as Java detaches from the old minutia before attaching to the new one.
    pub(crate) fn move_far_end(&mut self, directed: DirectedRidge, to: usize) {
        let ridge = self.ridges[directed.ridge]
            .as_mut()
            .unwrap_or_else(|| panic!("ridge {} was detached", directed.ridge));
        let far = if directed.reversed {
            &mut ridge.start
        } else {
            &mut ridge.end
        };
        let from = std::mem::replace(far, to);
        // Java leaves the lists alone when the end does not change; the knot filter, the only caller, always moves it.
        debug_assert_ne!(
            from, to,
            "re-ending a ridge at the minutia it already ends at"
        );
        let back = directed.flipped();
        let listed = &mut self.minutiae[from].ridges;
        let position = listed
            .iter()
            .position(|&d| d == back)
            .expect("a ridge in the skeleton is listed at both ends");
        listed.remove(position);
        self.minutiae[to].ridges.push(back);
    }

    /// Removes every minutia that lists no ridge, keeping the others' order, and renumbers the ridges' ends to match.
    pub fn remove_bare_minutiae(&mut self) {
        let mut renumbered = Vec::with_capacity(self.minutiae.len());
        let mut kept = 0;
        for minutia in &self.minutiae {
            renumbered.push(kept);
            kept += usize::from(!minutia.ridges.is_empty());
        }
        self.minutiae.retain(|minutia| !minutia.ridges.is_empty());
        // A ridge in the skeleton is listed at both its ends, so neither was removed.
        for ridge in self.ridges.iter_mut().flatten() {
            ridge.start = renumbered[ridge.start];
            ridge.end = renumbered[ridge.end];
        }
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

    let mut skeleton = Skeleton::new(kind, width, height);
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
            check();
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
        skeleton.add_minutia(Point::new(sum_x / count, sum_y / count));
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
                check();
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

//! A dense row-major 2-D array.

use std::ops::{Index, IndexMut};

use crate::geometry::Point;

#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
    pub width: usize,
    pub height: usize,
    /// Row-major: cell `(x, y)` is at `y * width + x`.
    pub cells: Vec<T>,
}

impl<T: Clone> Grid<T> {
    /// A `width` × `height` grid with every cell set to `fill`.
    pub fn new(width: usize, height: usize, fill: T) -> Self {
        Self {
            width,
            height,
            cells: vec![fill; width * height],
        }
    }
}

impl<T> Grid<T> {
    fn offset(&self, x: usize, y: usize) -> usize {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) outside a {}x{} grid",
            self.width,
            self.height
        );
        y * self.width + x
    }
}

impl<T> Index<(usize, usize)> for Grid<T> {
    type Output = T;
    fn index(&self, (x, y): (usize, usize)) -> &T {
        &self.cells[self.offset(x, y)]
    }
}

impl<T> IndexMut<(usize, usize)> for Grid<T> {
    fn index_mut(&mut self, (x, y): (usize, usize)) -> &mut T {
        let offset = self.offset(x, y);
        &mut self.cells[offset]
    }
}

impl<T> Index<Point> for Grid<T> {
    type Output = T;
    fn index(&self, at: Point) -> &T {
        &self[(at.x as usize, at.y as usize)]
    }
}

impl<T> IndexMut<Point> for Grid<T> {
    fn index_mut(&mut self, at: Point) -> &mut T {
        &mut self[(at.x as usize, at.y as usize)]
    }
}

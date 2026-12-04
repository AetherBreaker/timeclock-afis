//! Integer and floating-point plane geometry.

use std::cmp::Ordering;
use std::ops::{Add, AddAssign, Neg, Sub};

use crate::numeric::round_half_up;

/// An integer point or offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn to_vec2(self) -> Vec2 {
        Vec2 {
            x: f64::from(self.x),
            y: f64::from(self.y),
        }
    }

    /// The pixels from `self` to `to`, both included, as Java's `IntPoint.lineTo`: one per step along the longer axis,
    /// the other axis at `i * (short / long)` rounded half up and negated when stepping backwards. Rounding is
    /// relative to the start, so a line and its reverse can differ where a step lands on a half.
    pub fn line_to(self, to: Point) -> Vec<Point> {
        let delta = to - self;
        let x_major = delta.x.abs() >= delta.y.abs();
        let (long, short) = if x_major {
            (delta.x, delta.y)
        } else {
            (delta.y, delta.x)
        };
        // A zero-length line has a NaN slope, which rounds to 0 at its only step.
        let slope = f64::from(short) / f64::from(long);
        let step = long.signum();
        (0..=long.abs())
            .map(|i| {
                let along = step * i;
                let across = step * round_half_up(f64::from(i) * slope) as i32;
                self + if x_major {
                    Point::new(along, across)
                } else {
                    Point::new(across, along)
                }
            })
            .collect()
    }
}

/// The eight neighbour offsets in row-major (ascending [`Point`]) order, the order Java's skeleton tracing tries them in.
pub const NEIGHBORS: [Point; 8] = [
    Point::new(-1, -1),
    Point::new(0, -1),
    Point::new(1, -1),
    Point::new(-1, 0),
    Point::new(1, 0),
    Point::new(-1, 1),
    Point::new(0, 1),
    Point::new(1, 1),
];

/// Row-major order, `y` first, as Java's `IntPoint.compareTo`.
impl Ord for Point {
    fn cmp(&self, other: &Self) -> Ordering {
        self.y.cmp(&other.y).then(self.x.cmp(&other.x))
    }
}

impl PartialOrd for Point {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Add for Point {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl Sub for Point {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }
}

impl Neg for Point {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            x: -self.x,
            y: -self.y,
        }
    }
}

/// A floating-point point or vector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    /// `factor * self`, multiplying in Java's operand order.
    pub fn scale(self, factor: f64) -> Self {
        Self {
            x: factor * self.x,
            y: factor * self.y,
        }
    }

    /// Nearest integer point, rounding as Java's `Math.round` and narrowing to `i32` with wrap-around as `(int)` does.
    pub fn round(self) -> Point {
        Point {
            x: round_half_up(self.x) as i32,
            y: round_half_up(self.y) as i32,
        }
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, other: Self) {
        self.x += other.x;
        self.y += other.y;
    }
}

/// An axis-aligned integer rectangle:`x..x + width` by `y..y + height`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// The rectangle from `start` (inclusive) to `end` (exclusive).
    pub fn between(start: Point, end: Point) -> Self {
        Self {
            x: start.x,
            y: start.y,
            width: end.x - start.x,
            height: end.y - start.y,
        }
    }

    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }
}

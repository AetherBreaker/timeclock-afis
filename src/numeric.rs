//! SourceAFIS's scalar maths: Java's `Math.round`, the trigonometry it calls, and its angle arithmetic.
//!
//! sin, cos, pow and atan2 come from `libm`: pure Rust, the same on every platform. Never use the `f64` methods, which
//! follow the platform libm. libm's atan2 is fdlibm, as Java's is. Its sin, cos and pow can differ from HotSpot's
//! intrinsics in the last bit, which changed no template or score in the parity checks; 0.1.0, the Java-exact build,
//! computed them correctly rounded instead.

use std::f64::consts::{PI, TAU};

use crate::geometry::Vec2;

/// Java `Math.round(double)`: ties toward +∞, NaN to 0, saturating at the `i64` range.
pub fn round_half_up(x: f64) -> i64 {
    // floor(x + 0.5) in f64 would itself round (0.49999999999999994 + 0.5 == 1.0). x - floor(x) can round too (for
    // x = -0.1), but only above 0.5, and rounding is monotone, so the comparison is still exact.
    let floor = x.floor();
    (if x - floor >= 0.5 { floor + 1.0 } else { floor }) as i64
}

/// For Java's `Math.sin`.
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// For Java's `Math.cos`.
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// For Java's `Math.pow`.
pub fn pow(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// Java's `Math.atan2` (fdlibm).
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// `2π` as Java's `DoubleAngle.PI2`.
pub const PI2: f64 = TAU;
/// `1 / 2π`, rounded once as Java computes it.
pub const INV_PI2: f64 = 1.0 / TAU;
/// `π / 2`.
pub const HALF_PI: f64 = PI / 2.0;

/// Unit vector `(cos, sin)` of an angle.
pub fn unit_vector(angle: f64) -> Vec2 {
    Vec2 {
        x: cos(angle),
        y: sin(angle),
    }
}

/// Angle of a vector in `[0, 2π]`: a tiny negative angle rounds up to exactly 2π, as in Java.
pub fn vector_angle(vector: Vec2) -> f64 {
    let angle = atan2(vector.y, vector.x);
    if angle >= 0.0 { angle } else { angle + PI2 }
}

/// Maps a direction in `[0, 2π]` to its doubled orientation angle, folding opposite directions together.
pub fn to_orientation(angle: f64) -> f64 {
    if angle < PI {
        2.0 * angle
    } else {
        2.0 * (angle - PI)
    }
}

/// Inverse of [`to_orientation`]: the direction in `[0, π)`.
pub fn from_orientation(angle: f64) -> f64 {
    0.5 * angle
}

/// `start + delta`, wrapped once into `[0, 2π)`.
pub fn add_angles(start: f64, delta: f64) -> f64 {
    let angle = start + delta;
    if angle < PI2 { angle } else { angle - PI2 }
}

/// Shortest distance between two angles, in `[0, π]`.
pub fn angle_distance(first: f64, second: f64) -> f64 {
    let delta = (first - second).abs();
    if delta <= PI { delta } else { PI2 - delta }
}

/// The angle pointing the other way.
pub fn opposite_angle(angle: f64) -> f64 {
    if angle < PI { angle + PI } else { angle - PI }
}

/// Centre angle of bucket `bucket` when `[0, 2π)` is cut into `resolution` buckets.
pub fn bucket_center(bucket: i32, resolution: i32) -> f64 {
    PI2 * f64::from(2 * bucket + 1) / f64::from(2 * resolution)
}

/// Bucket index of an angle among `resolution` buckets, clamped into range.
pub fn quantize_angle(angle: f64, resolution: i32) -> i32 {
    ((angle * INV_PI2 * f64::from(resolution)) as i32).clamp(0, resolution - 1)
}

/// The f32 angle arithmetic Java does in `float` (template and matcher directions).
pub mod f32_angle {
    /// `2π` rounded to f32 from the f64 value, as Java's `(float)` cast does.
    pub const PI2: f32 = super::PI2 as f32;
    /// `π` rounded to f32 from the f64 value.
    pub const PI: f32 = std::f64::consts::PI as f32;
    /// `π / 2` rounded to f32 from the f64 value.
    pub const HALF_PI: f32 = super::HALF_PI as f32;

    /// `start + delta`, wrapped once into `[0, 2π)`.
    pub fn add(start: f32, delta: f32) -> f32 {
        let angle = start + delta;
        if angle < PI2 { angle } else { angle - PI2 }
    }

    /// `first - second`, wrapped once into `[0, 2π]`: a tiny negative difference rounds up to exactly 2π, as in Java.
    pub fn difference(first: f32, second: f32) -> f32 {
        let angle = first - second;
        if angle >= 0.0 { angle } else { angle + PI2 }
    }

    /// Shortest distance between two angles, in `[0, π]`.
    pub fn distance(first: f32, second: f32) -> f32 {
        let delta = (first - second).abs();
        if delta <= PI { delta } else { PI2 - delta }
    }

    /// The angle pointing the other way.
    pub fn opposite(angle: f32) -> f32 {
        if angle < PI { angle + PI } else { angle - PI }
    }

    /// `2π - angle`, with 0 mapping to 0.
    pub const fn complementary(angle: f32) -> f32 {
        let complement = PI2 - angle;
        if complement < PI2 {
            complement
        } else {
            complement - PI2
        }
    }

    /// Whether the angle lies in `[0, 2π)`.
    pub fn is_normalized(angle: f32) -> bool {
        (0.0..PI2).contains(&angle)
    }
}

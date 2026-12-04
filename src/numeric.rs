//! Java-exact scalar maths: `Math.round`, the trigonometry SourceAFIS calls, and its angle arithmetic.
//!
//! HotSpot's `Math.sin`, `cos` and `pow` are intrinsics, correctly rounded on all but a few of SourceAFIS's inputs
//! (listed in the regression tests; none changes a result it keeps), so they are computed here at 256 bits and rounded
//! once to f64.
//! `Math.atan2` is fdlibm, which `libm` reproduces. Never use the `f64` methods for these: they follow the platform
//! libm. Arguments must be normal or zero: astro-float's `from_f64` mis-scales subnormals.

use std::cell::RefCell;
use std::f64::consts::{PI, TAU};

use astro_float::{BigFloat, Consts, RoundingMode, Sign, WORD_BIT_SIZE};

use crate::geometry::Vec2;

/// Working precision for sin, cos and pow.
const PRECISION: usize = 256;

/// No rounding at 256 bits: astro-float's correctly rounded modes retry at ever higher precision until the result is
/// provably roundable, which never happens for a result exact at 256 bits (`pow(4.0, 0.5)` hangs). The unrounded
/// value is within a few 256-bit ulps, so the single rounding to f64 is correct unless the true value is an exact f64
/// midpoint, which pow can produce: those ulps can then tip it either way.
const WORKING_ROUNDING: RoundingMode = RoundingMode::None;

const _: () = assert!(WORD_BIT_SIZE == 64, "to_f64 reads 64-bit mantissa words");

/// Java `Math.round(double)`: ties toward +∞, NaN to 0, saturating at the `i64` range.
pub fn round_half_up(x: f64) -> i64 {
    // floor(x + 0.5) in f64 would itself round (0.49999999999999994 + 0.5 == 1.0). x - floor(x) can round too (for
    // x = -0.1), but only above 0.5, and rounding is monotone, so the comparison is still exact.
    let floor = x.floor();
    (if x - floor >= 0.5 { floor + 1.0 } else { floor }) as i64
}

/// The correctly rounded sine, for Java's `Math.sin`.
pub fn sin(x: f64) -> f64 {
    if x == 0.0 {
        return x; // keeps the sign of zero
    }
    let x = BigFloat::from_f64(x, PRECISION);
    CONSTS.with_borrow_mut(|consts| to_f64(&x.sin(PRECISION, WORKING_ROUNDING, consts)))
}

/// The correctly rounded cosine, for Java's `Math.cos`.
pub fn cos(x: f64) -> f64 {
    let x = BigFloat::from_f64(x, PRECISION);
    CONSTS.with_borrow_mut(|consts| to_f64(&x.cos(PRECISION, WORKING_ROUNDING, consts)))
}

/// The power, correctly rounded except at exact f64 midpoints (see `WORKING_ROUNDING`), for Java's `Math.pow`; for a
/// positive finite base and a finite exponent (all SourceAFIS uses).
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    let (x, y) = (
        BigFloat::from_f64(x, PRECISION),
        BigFloat::from_f64(y, PRECISION),
    );
    CONSTS.with_borrow_mut(|consts| to_f64(&x.pow(&y, PRECISION, WORKING_ROUNDING, consts)))
}

/// Java `Math.atan2` (fdlibm).
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

thread_local! {
    /// astro-float's cache of π and friends, kept so each call doesn't recompute them.
    static CONSTS: RefCell<Consts> = RefCell::new(Consts::new().expect("astro-float constants cache"));
}

/// Rounds a 256-bit result to the nearest f64, ties to even, from its mantissa bits. astro-float has no f64
/// conversion, and going through a decimal string would round twice.
fn to_f64(value: &BigFloat) -> f64 {
    if value.is_nan() {
        return f64::NAN;
    }
    let sign = if value.sign() == Some(Sign::Neg) {
        1u64 << 63
    } else {
        0
    };
    let infinity = f64::from_bits(sign | f64::INFINITY.to_bits());
    if value.is_inf() {
        return infinity;
    }
    if value.is_zero() {
        return f64::from_bits(sign);
    }
    let (words, _, _, exponent, _) = value.as_raw_parts().expect("a finite value");
    // The value is 0.1xxx (binary) × 2^exponent, most significant word last.
    let mut top = 0u128;
    let mut rest_nonzero = false;
    for (index, &word) in words.iter().rev().enumerate() {
        match index {
            0 => top = u128::from(word) << 64,
            1 => top |= u128::from(word),
            _ => rest_nonzero |= word != 0,
        }
    }
    let exponent = i64::from(exponent);
    if exponent > 1024 {
        return infinity;
    }
    // Bits kept: 53 for a normal result; fewer below 2^-1022, where every subnormal is a multiple of 2^-1074.
    let kept = if exponent >= -1021 {
        53
    } else {
        53 - (-1021 - exponent)
    };
    if kept < 0 {
        return f64::from_bits(sign); // below 2^-1075: rounds to zero
    }
    let shift = (128 - kept) as u32;
    let mut significand = top.checked_shr(shift).unwrap_or(0) as u64;
    let half = (top >> (shift - 1)) & 1 == 1;
    let sticky = top & ((1u128 << (shift - 1)) - 1) != 0 || rest_nonzero;
    if half && (sticky || significand & 1 == 1) {
        significand += 1;
    }
    let bits = if kept == 53 {
        // significand is in [2^52, 2^53]. Adding (not or-ing) the fraction lets a carry to 2^53 bump the exponent,
        // up to the infinity encoding when it overflows.
        (((exponent + 1022) as u64) << 52) + (significand - (1 << 52))
    } else {
        // significand × 2^-1074 is the subnormal encoding itself; a carry to 2^52 is the smallest normal.
        significand
    };
    f64::from_bits(sign | bits)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// IEEE multiplication and sqrt are correctly rounded, so they pin `to_f64` across normal, subnormal and
    /// overflowing results.
    #[test]
    fn rounding_to_f64_matches_ieee_operations() {
        let mut x = 1.234_567_890_123e-170;
        while x < 1e160 {
            assert_eq!(pow(x, 2.0).to_bits(), (x * x).to_bits(), "{x:e}^2");
            assert_eq!(pow(x, 0.5).to_bits(), x.sqrt().to_bits(), "{x:e}^0.5");
            x *= 1.618_033_988_749_895;
        }
        // Exact results, which would never finish under a correctly rounded working mode.
        assert_eq!(pow(4.0, 0.5), 2.0);
        assert_eq!(pow(2.0, -1074.0), f64::from_bits(1));
        assert_eq!(pow(2.0, 1024.0), f64::INFINITY);
    }

    #[test]
    fn sin_keeps_tiny_and_signed_arguments() {
        for x in [1e-300, -1e-300, -0.0, 0.0] {
            assert_eq!(sin(x).to_bits(), x.to_bits(), "{x:e}");
        }
        assert_eq!(cos(0.0), 1.0);
    }
}

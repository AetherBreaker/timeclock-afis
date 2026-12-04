//! Templates as bytes: the CBOR map Java SourceAFIS writes, byte for byte apart from the version text.
//!
//! The map holds `version`, `width`, `height`, `positionsX`, `positionsY`, `directions` and `types` (one `E` or `B`
//! per minutia), in that order. Jackson writes it as an indefinite-length map with definite-length arrays, integers in
//! their shortest form and every direction as a float32. The encoder is written by hand to reproduce exactly that; a
//! generic serializer may shrink floats to float16.

use ciborium::Value;

use super::{Features, Kind, Minutia, search_order};
use crate::Error;
use crate::geometry::Point;
use crate::numeric::f32_angle;

/// Written into every template; Java writes `3.18.1-java` and reads the field without checking it.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "-timeclock-afis");

/// Largest coordinate magnitude a valid template may hold.
const MAX_POSITION: i32 = 10_000;

/// Template bytes for `features`, minutiae in the order given. Sizes and positions are narrowed to 16 bits with
/// wrap-around, as Java's `(short)` casts do.
pub fn encode(features: &Features) -> Vec<u8> {
    let count = features.minutiae.len();
    let mut out = Vec::with_capacity(64 + count * 12);
    let text = |out: &mut Vec<u8>, text: &str| {
        head(out, 3, text.len() as u64);
        out.extend_from_slice(text.as_bytes());
    };
    let short = |out: &mut Vec<u8>, value: i32| {
        let value = value as i16;
        if value >= 0 {
            head(out, 0, value as u64);
        } else {
            head(out, 1, (-1 - i64::from(value)) as u64);
        }
    };

    out.push(0xbf);
    text(&mut out, "version");
    text(&mut out, VERSION);
    text(&mut out, "width");
    short(&mut out, features.width);
    text(&mut out, "height");
    short(&mut out, features.height);
    text(&mut out, "positionsX");
    head(&mut out, 4, count as u64);
    for minutia in &features.minutiae {
        short(&mut out, minutia.position.x);
    }
    text(&mut out, "positionsY");
    head(&mut out, 4, count as u64);
    for minutia in &features.minutiae {
        short(&mut out, minutia.position.y);
    }
    text(&mut out, "directions");
    head(&mut out, 4, count as u64);
    for minutia in &features.minutiae {
        out.push(0xfa);
        out.extend_from_slice(&minutia.direction.to_bits().to_be_bytes());
    }
    let types: String = features
        .minutiae
        .iter()
        .map(|minutia| match minutia.kind {
            Kind::Ending => 'E',
            Kind::Bifurcation => 'B',
        })
        .collect();
    text(&mut out, "types");
    text(&mut out, &types);
    out.push(0xff);
    out
}

/// A CBOR item head in its shortest form.
fn head(out: &mut Vec<u8>, major: u8, value: u64) {
    let major = major << 5;
    match value {
        0..24 => out.push(major | value as u8),
        24..0x100 => out.extend_from_slice(&[major | 24, value as u8]),
        0x100..0x1_0000 => {
            out.push(major | 25);
            out.extend_from_slice(&(value as u16).to_be_bytes());
        }
        0x1_0000..0x1_0000_0000 => {
            out.push(major | 26);
            out.extend_from_slice(&(value as u32).to_be_bytes());
        }
        _ => {
            out.push(major | 27);
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
}

/// Reads and validates template bytes as Java does on load, returning the minutiae in search order.
///
/// Field order and definite or indefinite lengths are free, unknown fields are rejected, a repeated field keeps its
/// last value, null numbers read as 0 and bytes after the map are ignored, all as Jackson reads Java's template class.
/// Jackson's looser coercions (numbers from strings, integers from floats) are not reproduced: no template writer
/// produces them.
pub fn decode(bytes: &[u8]) -> Result<Features, Error> {
    let invalid = |reason: &str| Error::Template(reason.to_owned());
    let mut reader = bytes;
    let value: Value = ciborium::from_reader(&mut reader)
        .map_err(|e| Error::Template(format!("unreadable CBOR: {e}")))?;
    let Value::Map(fields) = value else {
        return Err(invalid("not a CBOR map"));
    };

    let short = |value: &Value| -> Result<i32, Error> {
        match value {
            Value::Null => Ok(0),
            Value::Integer(integer) => i16::try_from(i128::from(*integer))
                .map(i32::from)
                .map_err(|_| invalid("number out of range of a 16-bit integer")),
            _ => Err(invalid("expected an integer")),
        }
    };
    let shorts = |value: &Value| -> Result<Vec<i32>, Error> {
        match value {
            Value::Array(items) => items.iter().map(short).collect(),
            _ => Err(invalid("expected an array of integers")),
        }
    };
    let float = |value: &Value| -> Result<f32, Error> {
        match value {
            Value::Null => Ok(0.0),
            Value::Float(float) => Ok(*float as f32),
            Value::Integer(integer) => Ok(i128::from(*integer) as f32),
            _ => Err(invalid("expected a number")),
        }
    };

    let (mut width, mut height) = (0, 0);
    let (mut xs, mut ys, mut directions, mut types) = (None, None, None, None);
    for (key, value) in &fields {
        let null = matches!(value, Value::Null);
        match key.as_text() {
            // Read but never checked, as in Java; only a structure can't be read as its string.
            Some("version") => {
                if matches!(value, Value::Array(_) | Value::Map(_)) {
                    return Err(invalid("version is not a string"));
                }
            }
            Some("width") => width = short(value)?,
            Some("height") => height = short(value)?,
            Some("positionsX") => xs = if null { None } else { Some(shorts(value)?) },
            Some("positionsY") => ys = if null { None } else { Some(shorts(value)?) },
            Some("directions") => {
                directions = match value {
                    Value::Null => None,
                    Value::Array(items) => {
                        Some(items.iter().map(float).collect::<Result<Vec<_>, _>>()?)
                    }
                    _ => return Err(invalid("expected an array of directions")),
                };
            }
            Some("types") => {
                types = match value {
                    Value::Null => None,
                    Value::Text(text) => Some(text.encode_utf16().collect::<Vec<u16>>()),
                    _ => return Err(invalid("expected a string of minutia types")),
                };
            }
            _ => return Err(Error::Template(format!("unexpected field {key:?}"))),
        }
    }

    let xs = xs.ok_or_else(|| invalid("no X positions"))?;
    let ys = ys.ok_or_else(|| invalid("no Y positions"))?;
    let directions = directions.ok_or_else(|| invalid("no minutia directions"))?;
    let types = types.ok_or_else(|| invalid("no minutia types"))?;
    let count = types.len();
    if xs.len() != count || ys.len() != count || directions.len() != count {
        return Err(invalid("minutia property arrays differ in length"));
    }
    let mut minutiae = Vec::with_capacity(count);
    for i in 0..count {
        if xs[i].abs() > MAX_POSITION || ys[i].abs() > MAX_POSITION {
            return Err(invalid("minutia position out of range"));
        }
        if !f32_angle::is_normalized(directions[i]) {
            return Err(invalid("minutia direction outside [0, 2π)"));
        }
        let kind = match char::from_u32(u32::from(types[i])) {
            Some('E') => Kind::Ending,
            Some('B') => Kind::Bifurcation,
            _ => return Err(invalid("unknown minutia type")),
        };
        minutiae.push(Minutia {
            position: Point::new(xs[i], ys[i]),
            direction: directions[i],
            kind,
        });
    }
    // Java re-sorts on load, so a template's minutiae are in search order whoever wrote it.
    minutiae.sort_by(search_order);
    Ok(Features {
        width,
        height,
        minutiae,
    })
}

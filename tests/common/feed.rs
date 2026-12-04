//! Java's debug feed as the recorder saves it: a zip with one entry per logged key, named `NNNN-key.ext` and in the
//! order Java logged them. Matcher feeds repeat `pairing` and `score` once per root.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use ciborium::Value;
use timeclock_afis::geometry::Point;
use timeclock_afis::template::edges::{EdgeShape, NeighborEdge};
use timeclock_afis::template::{Features, Kind, Minutia};

pub struct Feed {
    entries: Vec<(String, Vec<u8>)>,
}

impl Feed {
    pub fn open(path: impl AsRef<Path>) -> Feed {
        let path = path.as_ref();
        let file = File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut zip =
            zip::ZipArchive::new(file).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut entries = Vec::with_capacity(zip.len());
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).unwrap();
            let name = entry.name().unwrap().into_owned();
            let key = name
                .split_once('-')
                .and_then(|(_, rest)| rest.rsplit_once('.'))
                .map(|(key, _)| key.to_owned())
                .unwrap_or_else(|| panic!("{}: unexpected entry {name}", path.display()));
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            entries.push((key, bytes));
        }
        Feed { entries }
    }

    /// Distinct keys, in first-logged order.
    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for (key, _) in &self.entries {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    /// A key logged exactly once, decoded from CBOR.
    pub fn value(&self, key: &str) -> Value {
        let mut values = self.values(key);
        assert_eq!(values.len(), 1, "key {key} logged {} times", values.len());
        values.pop().unwrap()
    }

    /// Every logging of a key, in order, decoded from CBOR. Each entry must be exactly one CBOR item.
    pub fn values(&self, key: &str) -> Vec<Value> {
        self.raw(key)
            .map(|bytes| {
                let mut rest = bytes;
                let value =
                    ciborium::from_reader(&mut rest).unwrap_or_else(|e| panic!("key {key}: {e}"));
                assert!(
                    rest.is_empty(),
                    "key {key}: {} bytes after the CBOR item",
                    rest.len()
                );
                value
            })
            .collect()
    }

    /// A text key logged exactly once (`version`, `best-match`).
    pub fn text(&self, key: &str) -> String {
        let texts: Vec<&[u8]> = self.raw(key).collect();
        assert_eq!(texts.len(), 1, "key {key} logged {} times", texts.len());
        String::from_utf8(texts[0].to_vec()).unwrap()
    }

    fn raw<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a [u8]> {
        self.entries
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, bytes)| bytes.as_slice())
    }
}

// Converters from decoded feed values to the crate's types, and bit-exact comparison forms of them.

/// A map's field by name.
fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value
        .as_map()
        .unwrap_or_else(|| panic!("expected a map, found {value:?}"))
        .iter()
        .find(|(key, _)| key.as_text() == Some(name))
        .map(|(_, field)| field)
        .unwrap_or_else(|| panic!("no field {name}"))
}

fn int(value: &Value) -> i32 {
    i32::try_from(i128::from(value.as_integer().expect("an integer"))).unwrap()
}

/// A float the feed wrote from Java `float` (CBOR float32, widened losslessly by the decoder).
fn float(value: &Value) -> f32 {
    let wide = value.as_float().expect("a float");
    let narrow = wide as f32;
    assert_eq!(
        f64::from(narrow).to_bits(),
        wide.to_bits(),
        "not a float32 value"
    );
    narrow
}

fn array(value: &Value) -> &[Value] {
    value.as_array().expect("an array")
}

/// A `FeatureTemplate` key (`top-minutiae`, `shuffled-minutiae`).
pub fn features(value: &Value) -> Features {
    let size = field(value, "size");
    Features {
        width: int(field(size, "x")),
        height: int(field(size, "y")),
        minutiae: array(field(value, "minutiae"))
            .iter()
            .map(|minutia| {
                let position = field(minutia, "position");
                Minutia {
                    position: Point::new(int(field(position, "x")), int(field(position, "y"))),
                    direction: float(field(minutia, "direction")),
                    kind: match field(minutia, "type").as_text() {
                        Some("ENDING") => Kind::Ending,
                        Some("BIFURCATION") => Kind::Bifurcation,
                        other => panic!("unknown minutia type {other:?}"),
                    },
                }
            })
            .collect(),
    }
}

/// The `edge-table` key: per minutia, its neighbour edges.
pub fn edge_table(value: &Value) -> Vec<Vec<NeighborEdge>> {
    array(value)
        .iter()
        .map(|star| {
            array(star)
                .iter()
                .map(|edge| NeighborEdge {
                    shape: EdgeShape {
                        length: int(field(edge, "length")),
                        reference_angle: float(field(edge, "referenceAngle")),
                        neighbor_angle: float(field(edge, "neighborAngle")),
                    },
                    neighbor: usize::try_from(int(field(edge, "neighbor"))).unwrap(),
                })
                .collect()
        })
        .collect()
}

/// A minutia as `(x, y, direction bits, kind)`.
type MinutiaBits = (i32, i32, u32, Kind);

/// Features with floats as bits, for exact comparison.
pub fn features_bits(features: &Features) -> (i32, i32, Vec<MinutiaBits>) {
    (
        features.width,
        features.height,
        features
            .minutiae
            .iter()
            .map(|m| (m.position.x, m.position.y, m.direction.to_bits(), m.kind))
            .collect(),
    )
}

/// An edge table with floats as bits, for exact comparison.
pub fn edge_table_bits(edges: &[Vec<NeighborEdge>]) -> Vec<Vec<(i32, u32, u32, usize)>> {
    edges
        .iter()
        .map(|star| {
            star.iter()
                .map(|edge| {
                    (
                        edge.shape.length,
                        edge.shape.reference_angle.to_bits(),
                        edge.shape.neighbor_angle.to_bits(),
                        edge.neighbor,
                    )
                })
                .collect()
        })
        .collect()
}

//! Java's debug feed as the recorder saves it: a zip with one entry per logged key, named `NNNN-key.ext` and in the
//! order Java logged them. Matcher feeds repeat `pairing` and `score` once per root.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use ciborium::Value;
use timeclock_afis::extract::blocks::{BlockGrid, Blocks};
use timeclock_afis::extract::histogram::Histograms;
use timeclock_afis::extract::skeleton::Skeleton;
use timeclock_afis::geometry::{Point, Vec2};
use timeclock_afis::grid::Grid;
use timeclock_afis::matcher::{Edge, Pair, Probe, ScoreDetail};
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

/// Asserts two feature sets are equal, directions bit for bit, naming the first differing minutia by index and which of
/// its fields differ, never their values.
pub fn assert_features_eq(actual: &Features, expected: &Features, context: &str) {
    assert!(
        (actual.width, actual.height) == (expected.width, expected.height),
        "{context}: size"
    );
    assert!(
        actual.minutiae.len() == expected.minutiae.len(),
        "{context}: minutia count differs by {}",
        actual.minutiae.len().abs_diff(expected.minutiae.len())
    );
    for (i, (a, e)) in actual.minutiae.iter().zip(&expected.minutiae).enumerate() {
        let fields: Vec<&str> = [
            ("position", a.position != e.position),
            ("direction", a.direction.to_bits() != e.direction.to_bits()),
            ("kind", a.kind != e.kind),
        ]
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect();
        assert!(
            fields.is_empty(),
            "{context}: minutia {i} differs in {fields:?}"
        );
    }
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

// Matcher keys.

fn index(value: &Value) -> usize {
    usize::try_from(int(value)).unwrap()
}

/// A double the feed wrote from Java `double` (CBOR float64).
fn double(value: &Value) -> f64 {
    value.as_float().expect("a float")
}

/// An edge-hash entry: the key, then its edges as `(length, reference angle bits, neighbour angle bits, reference,
/// neighbour)`.
pub type HashEntryBits = (i32, Vec<(i32, u32, u32, usize, usize)>);

/// The `edge-hash` key, keys ascending as Java logs them.
pub fn edge_hash_bits(value: &Value) -> Vec<HashEntryBits> {
    array(value)
        .iter()
        .map(|entry| {
            let edges = array(field(entry, "edges"))
                .iter()
                .map(|edge| {
                    (
                        int(field(edge, "length")),
                        float(field(edge, "referenceAngle")).to_bits(),
                        float(field(edge, "neighborAngle")).to_bits(),
                        index(field(edge, "reference")),
                        index(field(edge, "neighbor")),
                    )
                })
                .collect();
            (int(field(entry, "key")), edges)
        })
        .collect()
}

/// A probe's edge hash in the form of [`edge_hash_bits`].
pub fn probe_hash_bits(probe: &Probe) -> Vec<HashEntryBits> {
    let mut entries: Vec<HashEntryBits> = probe
        .hash
        .iter()
        .map(|(&key, edges)| {
            let edges = edges
                .iter()
                .map(|edge| {
                    (
                        edge.shape.length,
                        edge.shape.reference_angle.to_bits(),
                        edge.shape.neighbor_angle.to_bits(),
                        usize::from(edge.reference),
                        usize::from(edge.neighbor),
                    )
                })
                .collect();
            (key, edges)
        })
        .collect();
    entries.sort_by_key(|(key, _)| *key);
    entries
}

fn pair(value: &Value) -> Pair {
    Pair {
        probe: index(field(value, "probe")),
        candidate: index(field(value, "candidate")),
    }
}

/// The `roots` key.
pub fn roots(value: &Value) -> Vec<Pair> {
    array(value).iter().map(pair).collect()
}

/// A `pairing` or `best-pairing` key as `(root, tree, support)`.
pub fn pairing(value: &Value) -> (Pair, Vec<Edge>, Vec<Edge>) {
    let edges = |name| -> Vec<Edge> {
        array(field(value, name))
            .iter()
            .map(|edge| Edge {
                probe_from: index(field(edge, "probeFrom")),
                probe_to: index(field(edge, "probeTo")),
                candidate_from: index(field(edge, "candidateFrom")),
                candidate_to: index(field(edge, "candidateTo")),
            })
            .collect()
    };
    (pair(field(value, "root")), edges("tree"), edges("support"))
}

/// A `score` or `best-score` key.
pub fn score(value: &Value) -> ScoreDetail {
    ScoreDetail {
        minutia_count: int(field(value, "minutiaCount")),
        minutia_score: double(field(value, "minutiaScore")),
        minutia_fraction_in_probe: double(field(value, "minutiaFractionInProbe")),
        minutia_fraction_in_candidate: double(field(value, "minutiaFractionInCandidate")),
        minutia_fraction: double(field(value, "minutiaFraction")),
        minutia_fraction_score: double(field(value, "minutiaFractionScore")),
        supporting_edge_sum: int(field(value, "supportingEdgeSum")),
        edge_count: int(field(value, "edgeCount")),
        edge_score: double(field(value, "edgeScore")),
        supported_minutia_count: int(field(value, "supportedMinutiaCount")),
        supported_minutia_score: double(field(value, "supportedMinutiaScore")),
        minutia_type_hits: int(field(value, "minutiaTypeHits")),
        minutia_type_score: double(field(value, "minutiaTypeScore")),
        distance_error_sum: int(field(value, "distanceErrorSum")),
        distance_accuracy_sum: int(field(value, "distanceAccuracySum")),
        distance_accuracy_score: double(field(value, "distanceAccuracyScore")),
        angle_error_sum: float(field(value, "angleErrorSum")),
        angle_accuracy_sum: float(field(value, "angleAccuracySum")),
        angle_accuracy_score: double(field(value, "angleAccuracyScore")),
        total_score: double(field(value, "totalScore")),
        shaped_score: double(field(value, "shapedScore")),
    }
}

/// Every score field as `(name, bits)`, so a mismatch names the field and compares floats bit for bit.
pub fn score_bits(score: &ScoreDetail) -> Vec<(&'static str, u64)> {
    let int = |value: i32| u64::from(value as u32);
    let float = |value: f32| u64::from(value.to_bits());
    vec![
        ("minutiaCount", int(score.minutia_count)),
        ("minutiaScore", score.minutia_score.to_bits()),
        (
            "minutiaFractionInProbe",
            score.minutia_fraction_in_probe.to_bits(),
        ),
        (
            "minutiaFractionInCandidate",
            score.minutia_fraction_in_candidate.to_bits(),
        ),
        ("minutiaFraction", score.minutia_fraction.to_bits()),
        (
            "minutiaFractionScore",
            score.minutia_fraction_score.to_bits(),
        ),
        ("supportingEdgeSum", int(score.supporting_edge_sum)),
        ("edgeCount", int(score.edge_count)),
        ("edgeScore", score.edge_score.to_bits()),
        ("supportedMinutiaCount", int(score.supported_minutia_count)),
        (
            "supportedMinutiaScore",
            score.supported_minutia_score.to_bits(),
        ),
        ("minutiaTypeHits", int(score.minutia_type_hits)),
        ("minutiaTypeScore", score.minutia_type_score.to_bits()),
        ("distanceErrorSum", int(score.distance_error_sum)),
        ("distanceAccuracySum", int(score.distance_accuracy_sum)),
        (
            "distanceAccuracyScore",
            score.distance_accuracy_score.to_bits(),
        ),
        ("angleErrorSum", float(score.angle_error_sum)),
        ("angleAccuracySum", float(score.angle_accuracy_sum)),
        ("angleAccuracyScore", score.angle_accuracy_score.to_bits()),
        ("totalScore", score.total_score.to_bits()),
        ("shapedScore", score.shaped_score.to_bits()),
    ]
}

// Extractor keys.

/// A `DoubleMatrix` key (`decoded-image`, `scaled-image`, ...).
pub fn double_grid(value: &Value) -> Grid<f64> {
    Grid {
        width: index(field(value, "width")),
        height: index(field(value, "height")),
        cells: array(field(value, "cells")).iter().map(double).collect(),
    }
}

/// A `DoublePointMatrix` key (`pixelwise-orientation`, ...): each cell's x and y, interleaved.
pub fn vector_grid(value: &Value) -> Grid<Vec2> {
    let (pairs, rest) = array(field(value, "vectors")).as_chunks::<2>();
    assert!(rest.is_empty(), "odd vector component count");
    Grid {
        width: index(field(value, "width")),
        height: index(field(value, "height")),
        cells: pairs
            .iter()
            .map(|[x, y]| Vec2 {
                x: double(x),
                y: double(y),
            })
            .collect(),
    }
}

/// A `BooleanMatrix` key (`absolute-contrast-mask`, `filtered-mask`, ...).
pub fn bool_grid(value: &Value) -> Grid<bool> {
    Grid {
        width: index(field(value, "width")),
        height: index(field(value, "height")),
        cells: array(field(value, "cells"))
            .iter()
            .map(|cell| cell.as_bool().expect("a bool"))
            .collect(),
    }
}

/// A `HistogramCube` key (`histogram`, `smoothed-histogram`).
pub fn histograms(value: &Value) -> Histograms {
    Histograms {
        width: index(field(value, "width")),
        height: index(field(value, "height")),
        bins: index(field(value, "bins")),
        counts: array(field(value, "counts"))
            .iter()
            .map(|count| u32::try_from(int(count)).unwrap())
            .collect(),
    }
}

// Comparisons report where and how many cells differ, never the cell values: those are production data.

/// Checks both grids' sizes, then returns the indices of the cells where `differs` holds.
fn differing_cells<T>(
    actual: &Grid<T>,
    expected: &Grid<T>,
    context: &str,
    differs: impl Fn(&T, &T) -> bool,
) -> Vec<usize> {
    assert_eq!(
        (actual.width, actual.height),
        (expected.width, expected.height),
        "{context}: size"
    );
    assert_eq!(
        actual.cells.len(),
        actual.width * actual.height,
        "{context}: cell count"
    );
    assert_eq!(
        expected.cells.len(),
        expected.width * expected.height,
        "{context}: expected cell count"
    );
    (0..actual.cells.len())
        .filter(|&i| differs(&actual.cells[i], &expected.cells[i]))
        .collect()
}

/// Distance in representable doubles: the bits mapped to integers that order as the doubles do, -0.0 one below +0.0,
/// so 0 means identical bits.
pub fn ulps(actual: f64, expected: f64) -> u128 {
    let ordered = |value: f64| {
        let bits = value.to_bits() as i64;
        i128::from(if bits < 0 { i64::MIN - bits - 1 } else { bits })
    };
    (ordered(actual) - ordered(expected)).unsigned_abs()
}

/// The largest distance between `actual` and `expected` components, in ulps of `scale` (the gap above it): 0 only for
/// identical bits, at least 1 otherwise, and the most for any non-finite component. For values whose error is absolute
/// rather than relative to themselves, such as an angle or a vector component that cancels to near zero.
pub fn scaled_ulps(actual: &[f64], expected: &[f64], scale: f64) -> u128 {
    if actual
        .iter()
        .zip(expected)
        .all(|(a, e)| a.to_bits() == e.to_bits())
    {
        return 0;
    }
    if !actual.iter().chain(expected).all(|value| value.is_finite()) {
        return u128::MAX;
    }
    let ulp = f64::from_bits(scale.to_bits() + 1) - scale;
    let worst = actual
        .iter()
        .zip(expected)
        .map(|(a, e)| (a - e).abs())
        .fold(0.0, f64::max);
    (worst / ulp).ceil().max(1.0) as u128
}

/// Asserts two grids have the same size and every pair of cells at most `max_ulps` apart by `distance`.
pub fn assert_grid_within<T>(
    actual: &Grid<T>,
    expected: &Grid<T>,
    max_ulps: u128,
    context: &str,
    distance: impl Fn(&T, &T) -> u128,
) {
    let differing = differing_cells(actual, expected, context, |a, e| distance(a, e) > max_ulps);
    if let Some(&first) = differing.first() {
        let ulps = |i: usize| distance(&actual.cells[i], &expected.cells[i]);
        panic!(
            "{context}: {} cells differ by over {max_ulps} ulps, first at ({}, {}) by {} ulps, at most {} ulps",
            differing.len(),
            first % actual.width,
            first / actual.width,
            ulps(first),
            differing.iter().map(|&i| ulps(i)).max().unwrap()
        );
    }
}

/// Asserts two grids have the same size and cells at most `max_ulps` apart (0: identical bits).
pub fn assert_grid_ulps(actual: &Grid<f64>, expected: &Grid<f64>, max_ulps: u128, context: &str) {
    assert_grid_within(actual, expected, max_ulps, context, |&a, &e| ulps(a, e));
}

/// Asserts two vector grids have the same size and cells at most `max_ulps` apart (0: identical bits), counted in ulps
/// of each expected vector's larger component: a component that cancels to near zero is judged at its vector's scale.
pub fn assert_vector_grid_ulps(
    actual: &Grid<Vec2>,
    expected: &Grid<Vec2>,
    max_ulps: u128,
    context: &str,
) {
    assert_grid_within(actual, expected, max_ulps, context, |a, e| {
        scaled_ulps(&[a.x, a.y], &[e.x, e.y], e.x.abs().max(e.y.abs()))
    });
}

/// Asserts two grids have the same size and equal cells.
pub fn assert_grid_eq<T: PartialEq>(actual: &Grid<T>, expected: &Grid<T>, context: &str) {
    let differing = differing_cells(actual, expected, context, |a, e| a != e);
    if let Some(&first) = differing.first() {
        panic!(
            "{context}: {} cells differ, first at ({}, {})",
            differing.len(),
            first % actual.width,
            first / actual.width
        );
    }
}

/// Asserts two histogram sets have the same block counts, bins and counts.
pub fn assert_histograms(actual: &Histograms, expected: &Histograms, context: &str) {
    assert_eq!(
        (actual.width, actual.height, actual.bins),
        (expected.width, expected.height, expected.bins),
        "{context}: size"
    );
    let cells = actual.width * actual.height * actual.bins;
    assert_eq!(actual.counts.len(), cells, "{context}: count length");
    assert_eq!(
        expected.counts.len(),
        cells,
        "{context}: expected count length"
    );
    let differing: Vec<usize> = (0..cells)
        .filter(|&i| actual.counts[i] != expected.counts[i])
        .collect();
    if let Some(&first) = differing.first() {
        let block = first / actual.bins;
        panic!(
            "{context}: {} counts differ, first in block ({}, {}) bin {}",
            differing.len(),
            block % actual.width,
            block / actual.width,
            first % actual.bins
        );
    }
}

fn point(value: &Value) -> Point {
    Point::new(int(field(value, "x")), int(field(value, "y")))
}

fn block_grid(value: &Value) -> BlockGrid {
    let grid = BlockGrid {
        blocks: point(field(value, "blocks")),
        x: array(field(value, "x")).iter().map(int).collect(),
        y: array(field(value, "y")).iter().map(int).collect(),
    };
    // Java logs the corner count too; it is always one more block per axis.
    assert_eq!(
        point(field(value, "corners")),
        grid.blocks + Point::new(1, 1)
    );
    grid
}

/// The `blocks` key.
pub fn blocks(value: &Value) -> Blocks {
    Blocks {
        pixels: point(field(value, "pixels")),
        primary: block_grid(field(value, "primary")),
        secondary: block_grid(field(value, "secondary")),
    }
}

/// A skeleton key (`traced-skeleton`, `removed-dots`, ...) in the feed's form: minutiae in the skeleton's order, then
/// for each minutia the ridges that start there, in its ridge order, each in its own direction with its points from
/// start to end.
#[derive(Debug, PartialEq, Eq)]
pub struct SkeletonKey {
    pub width: usize,
    pub height: usize,
    pub minutiae: Vec<Point>,
    pub ridges: Vec<KeyRidge>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct KeyRidge {
    pub start: usize,
    pub end: usize,
    pub points: Vec<Point>,
}

pub fn skeleton_key(value: &Value) -> SkeletonKey {
    SkeletonKey {
        width: index(field(value, "width")),
        height: index(field(value, "height")),
        minutiae: array(field(value, "minutiae")).iter().map(point).collect(),
        ridges: array(field(value, "ridges"))
            .iter()
            .map(|ridge| KeyRidge {
                start: index(field(ridge, "start")),
                end: index(field(ridge, "end")),
                points: array(field(ridge, "points")).iter().map(point).collect(),
            })
            .collect(),
    }
}

/// The key Java would write for `skeleton`: every ridge once, from the minutia listing its forward direction.
impl From<&Skeleton> for SkeletonKey {
    fn from(skeleton: &Skeleton) -> Self {
        SkeletonKey {
            width: skeleton.width,
            height: skeleton.height,
            minutiae: skeleton.minutiae().iter().map(|m| m.position).collect(),
            ridges: skeleton
                .minutiae()
                .iter()
                .flat_map(|m| m.ridges())
                .filter(|directed| !directed.reversed)
                .map(|directed| {
                    let ridge = skeleton.ridge(directed.ridge);
                    KeyRidge {
                        start: ridge.start,
                        end: ridge.end,
                        points: ridge.points.clone(),
                    }
                })
                .collect(),
        }
    }
}

/// Asserts two skeleton keys are equal, naming the first differing minutia or ridge by index, never its points.
pub fn assert_skeleton_eq(actual: &SkeletonKey, expected: &SkeletonKey, context: &str) {
    assert_eq!(
        (actual.width, actual.height),
        (expected.width, expected.height),
        "{context}: size"
    );
    assert_eq!(
        actual.minutiae.len(),
        expected.minutiae.len(),
        "{context}: minutia count"
    );
    if let Some(i) =
        (0..actual.minutiae.len()).find(|&i| actual.minutiae[i] != expected.minutiae[i])
    {
        panic!("{context}: minutia {i} at a different position");
    }
    assert_eq!(
        actual.ridges.len(),
        expected.ridges.len(),
        "{context}: ridge count"
    );
    for (i, (actual, expected)) in actual.ridges.iter().zip(&expected.ridges).enumerate() {
        assert_eq!(
            (actual.start, actual.end),
            (expected.start, expected.end),
            "{context}: ridge {i} minutiae"
        );
        assert_eq!(
            actual.points.len(),
            expected.points.len(),
            "{context}: ridge {i} point count"
        );
        if let Some(j) = (0..actual.points.len()).find(|&j| actual.points[j] != expected.points[j])
        {
            panic!("{context}: ridge {i} point {j} differs");
        }
    }
}

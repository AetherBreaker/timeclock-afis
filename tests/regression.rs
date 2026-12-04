//! Checks against committed, non-production fixtures recorded from Java (`tests/fixtures`), and hand-derived cases.

use std::cmp::Ordering;
use std::path::Path;

use serde_json::Value;
use timeclock_afis::extract::{orientation, smoothing};
use timeclock_afis::geometry::Point;
use timeclock_afis::java_heap::JavaHeap;
use timeclock_afis::numeric;

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn double(hex: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(hex.as_str().expect("hex string"), 16).expect("hex bits"))
}

#[test]
fn round_matches_java() {
    assert_eq!(numeric::round_half_up(-2.5), -2);
    assert_eq!(numeric::round_half_up(2.5), 3);
    assert_eq!(numeric::round_half_up(0.499_999_999_999_999_94), 0);
    assert_eq!(numeric::round_half_up(-0.5), 0);
    assert_eq!(numeric::round_half_up(-0.500_000_000_000_000_1), -1);
    assert_eq!(
        numeric::round_half_up(4_503_599_627_370_497.0),
        4_503_599_627_370_497
    );
    assert_eq!(numeric::round_half_up(f64::NAN), 0);
    assert_eq!(numeric::round_half_up(1e300), i64::MAX);
    assert_eq!(numeric::round_half_up(-1e300), i64::MIN);
}

#[test]
fn java_heap_matches_priority_queue() {
    fn by_key(a: &(i64, usize), b: &(i64, usize)) -> Ordering {
        a.0.cmp(&b.0)
    }
    let heap = fixture("heap.json");
    let sequences = heap["sequences"].as_array().expect("sequences");
    assert!(!sequences.is_empty());
    for (index, sequence) in sequences.iter().enumerate() {
        let mut queue = JavaHeap::new(by_key);
        let mut pushed = 0;
        let mut popped = Vec::new();
        for op in sequence["ops"].as_array().expect("ops") {
            let key = op.as_i64().expect("op");
            if key >= 0 {
                queue.push((key, pushed));
                pushed += 1;
            } else {
                let peeked = queue.peek().copied();
                let item = queue.pop().expect("pop from a non-empty queue");
                assert_eq!(peeked, Some(item));
                popped.push(item.1);
            }
            assert_eq!(queue.len(), pushed - popped.len());
        }
        assert!(queue.is_empty() && queue.pop().is_none());
        let expected: Vec<usize> = sequence["pops"]
            .as_array()
            .expect("pops")
            .iter()
            .map(|id| id.as_u64().expect("id") as usize)
            .collect();
        assert_eq!(popped, expected, "sequence {index}");
    }
}

/// Offset-drawing calls where Java's intrinsic is one ulp off: (function, last argument, correctly rounded result),
/// checked with mpmath at 400 bits. None of them changes a rounded offset (Task 9's whole-table test).
const JAVA_NOT_CORRECTLY_ROUNDED: [(&str, &str, &str); 11] = [
    ("cos", "3fe6d6164c83783c", "3fe8310e6a8397bc"),
    ("cos", "3fd711d7e69ba655", "3fedf186d719dc67"),
    ("pow", "3fe17a343ac00000", "3ffd27984f548c75"),
    ("sin", "4003f3c9800efad6", "3fe34dbbc79c645e"),
    ("sin", "3fcf86225dca235c", "3fcf34ccc63188bd"),
    ("pow", "3fe0134cbac00000", "3ffbc8ddbc45066a"),
    ("cos", "3ffe2ed75f46bcff", "bfd3ddfea052c370"),
    ("cos", "3ff0ceb5f48b2d98", "3fdfd192ca7b480a"),
    ("cos", "3ff2100f93e7e425", "3fdb5e608d063e40"),
    ("cos", "3fff3a954a70f486", "bfd7cc77b032dcb1"),
    ("sin", "3ffff8c86b075fd2", "3fed1ef5afe335ac"),
];

/// Every sin/cos/pow call behind the sampling plan and smoothing lines gives Java's bits, except the offset calls
/// above, which must give the correctly rounded value instead.
#[test]
fn cr_math_matches_java_tables() {
    let tables = fixture("tables.json");
    let mut checked = 0;
    let mut mismatches = Vec::new();
    for call in tables["calls"].as_array().expect("calls") {
        let role = call["role"].as_str().expect("role");
        let function = call["fn"].as_str().expect("fn");
        let args = call["args"].as_array().expect("args");
        let last = args.last().and_then(Value::as_str).expect("arg");
        let exception = JAVA_NOT_CORRECTLY_ROUNDED
            .iter()
            .find(|(name, arg, _)| *name == function && *arg == last);
        assert!(
            exception.is_none() || role == "offset",
            "{function}({last}): only offset rows may be exceptions"
        );
        let expected = exception.map_or(call["result"].clone(), |(_, _, result)| {
            Value::from(*result)
        });
        let actual = match function {
            "sin" => numeric::sin(double(&args[0])),
            "cos" => numeric::cos(double(&args[0])),
            "pow" => numeric::pow(double(&args[0]), double(&args[1])),
            other => panic!("unexpected function {other}"),
        };
        checked += 1;
        if actual.to_bits() != double(&expected).to_bits() {
            mismatches.push(format!(
                "{role} {function}{args:?}: {:016x} != {expected}",
                actual.to_bits()
            ));
        }
    }
    assert_eq!(checked, 7_501);
    assert!(
        mismatches.is_empty(),
        "{} of {checked} differ: {:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(10)]
    );
}

#[test]
fn atan2_matches_java() {
    let tables = fixture("tables.json");
    let rows = tables["atan2"].as_array().expect("atan2");
    assert_eq!(rows.len(), 20_000);
    for row in rows {
        let (y, x, expected) = (double(&row[0]), double(&row[1]), double(&row[2]));
        assert_eq!(
            numeric::atan2(y, x).to_bits(),
            expected.to_bits(),
            "atan2({y:e}, {x:e})"
        );
    }
}

/// The pixelwise-orientation sampling plan, offsets and orientation vectors bit for bit, as SourceAFIS builds it.
#[test]
fn sampling_plan_matches_java() {
    let tables = fixture("tables.json");
    let expected = tables["sampling_plan"].as_array().expect("sampling_plan");
    let plan = orientation::sampling_plan();
    assert_eq!(plan.len(), expected.len(), "splits");
    for (index, (split, expected)) in plan.iter().zip(expected).enumerate() {
        let expected = expected.as_array().expect("split");
        assert_eq!(split.len(), expected.len(), "split {index} length");
        for (j, (sample, expected)) in split.iter().zip(expected).enumerate() {
            let offset = &expected["offset"];
            let orientation = &expected["orientation"];
            assert_eq!(
                (i64::from(sample.offset.x), i64::from(sample.offset.y)),
                (
                    offset[0].as_i64().expect("x"),
                    offset[1].as_i64().expect("y")
                ),
                "split {index} sample {j} offset"
            );
            assert_eq!(
                (
                    sample.orientation.x.to_bits(),
                    sample.orientation.y.to_bits()
                ),
                (
                    double(&orientation[0]).to_bits(),
                    double(&orientation[1]).to_bits()
                ),
                "split {index} sample {j} orientation"
            );
        }
    }
}

/// Both oriented-smoothing line tables, every bucket's points in order, as SourceAFIS builds them.
#[test]
fn smoothing_lines_match_java() {
    let tables = fixture("tables.json");
    for (name, pass) in [
        ("parallel", &smoothing::PARALLEL),
        ("orthogonal", &smoothing::ORTHOGONAL),
    ] {
        let expected: Vec<Vec<(i64, i64)>> = tables["smoothing_lines"][name]
            .as_array()
            .expect("buckets")
            .iter()
            .map(|line| {
                line.as_array()
                    .expect("line")
                    .iter()
                    .map(|point| (point[0].as_i64().expect("x"), point[1].as_i64().expect("y")))
                    .collect()
            })
            .collect();
        let actual: Vec<Vec<(i64, i64)>> = pass
            .lines()
            .iter()
            .map(|line| {
                line.iter()
                    .map(|point| (i64::from(point.x), i64::from(point.y)))
                    .collect()
            })
            .collect();
        assert!(!expected.is_empty(), "{name}: no buckets");
        assert_eq!(actual, expected, "{name}");
    }
}

/// Hand-derived lines. One step per pixel along the longer axis; the other axis is `i * (short / long)`
/// rounded half up, negated when stepping backwards, so a line and its reverse can differ at exact halves.
#[test]
fn line_to_matches_java() {
    let line = |from: (i32, i32), to: (i32, i32)| -> Vec<(i32, i32)> {
        Point::new(from.0, from.1)
            .line_to(Point::new(to.0, to.1))
            .iter()
            .map(|p| (p.x, p.y))
            .collect()
    };
    // Zero length: the point itself.
    assert_eq!(line((3, 4), (3, 4)), [(3, 4)]);
    // Shallow: 0.25, 0.5 (half up to 1), 0.75, 1.
    assert_eq!(
        line((0, 0), (4, 1)),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 1)]
    );
    // Its reverse steps x backwards and subtracts round(i * 0.25), so the half lands at y = 0, not 1.
    assert_eq!(
        line((4, 1), (0, 0)),
        [(4, 1), (3, 1), (2, 0), (1, 0), (0, 0)]
    );
    // Negative slope: -0.25, -0.5 (half up to 0), -0.75, -1.
    assert_eq!(
        line((0, 0), (4, -1)),
        [(0, 0), (1, 0), (2, 0), (3, -1), (4, -1)]
    );
    // Steep: x is i / 3 rounded.
    assert_eq!(line((0, 0), (1, 3)), [(0, 0), (0, 1), (1, 2), (1, 3)]);
    // Steep, both negative: x = 0 - round(i * 0.5), so the half moves x at the first step.
    assert_eq!(line((0, 0), (-1, -2)), [(0, 0), (-1, -1), (-1, -2)]);
    // Steep, x negative: x = 0 + round(i * -0.5), so the half keeps x at the first step.
    assert_eq!(line((0, 0), (-1, 2)), [(0, 0), (0, 1), (-1, 2)]);
    // Diagonals.
    assert_eq!(line((2, 2), (5, 5)), [(2, 2), (3, 3), (4, 4), (5, 5)]);
    assert_eq!(line((0, 0), (-2, 2)), [(0, 0), (-1, 1), (-2, 2)]);
    // Axis-aligned, backwards.
    assert_eq!(line((0, 0), (0, -3)), [(0, 0), (0, -1), (0, -2), (0, -3)]);
    assert_eq!(line((5, 7), (2, 7)), [(5, 7), (4, 7), (3, 7), (2, 7)]);
}

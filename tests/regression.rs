//! Checks against committed, non-production fixtures recorded from Java (`tests/fixtures`), and hand-derived cases.

mod common;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::feed::{self, Feed};
use serde_json::Value;
use timeclock_afis::extract::blocks::{Blocks, MAX_BLOCK_SIDE};
use timeclock_afis::extract::{
    SkeletonKind, binarize, equalize, histogram, image, minutiae, orientation, segmentation,
    skeleton, skeleton_filters, smoothing, thinning,
};
use timeclock_afis::geometry::Point;
use timeclock_afis::grid::Grid;
use timeclock_afis::java_heap::JavaHeap;
use timeclock_afis::template::Features;
use timeclock_afis::{Error, Matcher, Template, numeric};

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

// ---- Synthetic images (harness/synth.py), with Java's outputs recorded by `record.py synthetic` ----

fn synthetic_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic")
}

struct Synthetic {
    /// Output stem: the manifest's `name`, else the file's.
    name: String,
    width: u32,
    height: u32,
    dpi: f64,
    pixels: Vec<u8>,
}

impl Synthetic {
    /// Java's exception class where it threw, else `None` (a template was recorded).
    fn java_error(&self) -> Option<String> {
        let path = synthetic_dir().join(format!("templates/{}.error", self.name));
        path.exists().then(|| {
            std::fs::read_to_string(&path)
                .unwrap()
                .trim_end()
                .to_owned()
        })
    }

    fn java_template(&self) -> Vec<u8> {
        let path = synthetic_dir().join(format!("templates/{}.cbor", self.name));
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }
}

/// Every manifest entry with its pixels, in manifest order.
fn synthetic_images() -> &'static [Synthetic] {
    static IMAGES: OnceLock<Vec<Synthetic>> = OnceLock::new();
    IMAGES.get_or_init(|| {
        let manifest = fixture("synthetic/manifest.json");
        manifest["images"]
            .as_array()
            .expect("images")
            .iter()
            .map(|image| {
                let file = image["file"].as_str().expect("file");
                let mut pixels = Vec::new();
                let path = synthetic_dir().join(file);
                flate2::read::GzDecoder::new(
                    std::fs::File::open(&path)
                        .unwrap_or_else(|e| panic!("{}: {e}", path.display())),
                )
                .read_to_end(&mut pixels)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let size = |key: &str| u32::try_from(image[key].as_u64().expect(key)).unwrap();
                Synthetic {
                    name: image["name"].as_str().map_or_else(
                        || file.strip_suffix(".raw.gz").expect(".raw.gz").to_owned(),
                        str::to_owned,
                    ),
                    width: size("width"),
                    height: size("height"),
                    dpi: image["dpi"].as_f64().expect("dpi"),
                    pixels,
                }
            })
            .collect()
    })
}

/// Each synthetic image through the public API, extracted once for every test that needs it.
fn synthetic_templates() -> &'static [Result<Template, Error>] {
    static TEMPLATES: OnceLock<Vec<Result<Template, Error>>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        synthetic_images()
            .iter()
            .map(|image| Template::from_image(&image.pixels, image.width, image.height, image.dpi))
            .collect()
    })
}

/// The CBOR text item for a version string (always under 24 bytes).
fn cbor_text(text: &str) -> Vec<u8> {
    assert!(text.len() < 24);
    let mut out = vec![0x60 | text.len() as u8];
    out.extend_from_slice(text.as_bytes());
    out
}

/// Java's bytes where it made a template; where it threw, an `Err` of the variant its exception class means.
#[test]
fn synthetic_templates_match_java() {
    // The version is the map's first value, right after the 0xbf head and the "version" key.
    let prefix = 1 + cbor_text("version").len();
    let ours = cbor_text(concat!(env!("CARGO_PKG_VERSION"), "-timeclock-afis"));
    let java = cbor_text("3.18.1-java");
    let (mut made, mut failed) = (0, 0);
    for (image, result) in synthetic_images().iter().zip(synthetic_templates()) {
        let name = &image.name;
        match (image.java_error(), result) {
            (None, Ok(template)) => {
                let bytes = template.to_bytes();
                assert_eq!(bytes[prefix..prefix + ours.len()], ours, "{name}: version");
                let mut masked = bytes[..prefix].to_vec();
                masked.extend_from_slice(&java);
                masked.extend_from_slice(&bytes[prefix + ours.len()..]);
                assert!(
                    masked == image.java_template(),
                    "{name}: template differs from Java's"
                );
                made += 1;
            }
            (Some(class), Err(error)) => {
                let dpi_rejected = !(20.0..=20_000.0).contains(&image.dpi);
                let expected = match class.as_str() {
                    // Java's dpi and image validation both throw this.
                    "java.lang.IllegalArgumentException" if dpi_rejected => {
                        matches!(error, Error::Dpi(_))
                    }
                    // A rescaled side of 0 divides by zero in the block map; an earlier block bound wrapped reads
                    // before the image's first pixel.
                    "java.lang.IllegalArgumentException"
                    | "java.lang.ArithmeticException"
                    | "java.lang.ArrayIndexOutOfBoundsException" => {
                        matches!(error, Error::ImageSize(_))
                    }
                    _ => panic!("{name}: no Rust error mapped for Java's {class}"),
                };
                assert!(expected, "{name}: Java threw {class}, Rust gave {error:?}");
                failed += 1;
            }
            (Some(class), Ok(_)) => panic!("{name}: Java threw {class}, Rust extracted a template"),
            (None, Err(error)) => panic!("{name}: Java extracted a template, Rust failed: {error}"),
        }
    }
    assert!(made > 0 && failed > 0);
    println!("{made} templates equal Java's, {failed} failures where Java's");
}

/// Every pair of Java's synthetic templates, self pairs included, scored bit for bit as Java did.
#[test]
fn synthetic_scores_match_java() {
    let templates: HashMap<&str, &Template> = synthetic_images()
        .iter()
        .zip(synthetic_templates())
        .filter_map(|(image, result)| result.as_ref().ok().map(|t| (image.name.as_str(), t)))
        .collect();
    let mut matchers: HashMap<&str, Matcher> = HashMap::new();
    let scores = fixture("synthetic/scores.json");
    let rows = scores["scores"].as_array().expect("scores");
    assert_eq!(rows.len(), templates.len() * templates.len());
    for row in rows {
        let (probe, candidate) = (
            row["probe"].as_str().expect("probe"),
            row["candidate"].as_str().expect("candidate"),
        );
        let matcher = matchers
            .entry(probe)
            .or_insert_with(|| Matcher::new(templates[probe]));
        let score = matcher.score(templates[candidate]);
        assert_eq!(
            score.to_bits(),
            double(&row["score"]).to_bits(),
            "{probe} vs {candidate}"
        );
    }
    println!("{} synthetic pairs scored as Java", rows.len());
}

/// The stages' minutiae before filtering, and after, for every image Java extracted.
#[test]
fn synthetic_minutiae_match_java() {
    let mut checked = 0;
    for image in synthetic_images() {
        if image.java_error().is_some() {
            continue;
        }
        let name = &image.name;
        let java = Feed::open(synthetic_dir().join(format!("minutiae/{name}.zip")));
        let (width, height) = (image.width as usize, image.height as usize);
        let scaled = image::rescale(&image::decode(&image.pixels, width, height), image.dpi);
        let blocks = Blocks::new(scaled.width, scaled.height, MAX_BLOCK_SIDE);
        let histograms = histogram::local(&blocks, &scaled);
        let mask = segmentation::block_mask(&blocks, &histograms);
        let equalized = equalize::equalize(
            &blocks,
            &scaled,
            &histogram::smooth(&blocks, &histograms),
            &mask,
        );
        let orientation = orientation::compute(&equalized, &mask, &blocks);
        let parallel = smoothing::parallel(&equalized, &orientation, &mask, &blocks);
        let orthogonal = smoothing::orthogonal(&parallel, &orientation, &mask, &blocks);
        let pixel_mask = segmentation::pixel_mask(&mask, &blocks);
        let mut binary = binarize::binarize(&parallel, &orthogonal, &pixel_mask);
        binarize::cleanup(&mut binary, &pixel_mask);
        let inverted = binarize::invert(&binary, &pixel_mask);
        let skeleton = |binary: &Grid<bool>, kind| {
            let mut skeleton = skeleton::trace(&thinning::thin(binary), kind);
            skeleton_filters::remove_dots(&mut skeleton);
            skeleton_filters::remove_pores(&mut skeleton);
            skeleton_filters::remove_gaps(&mut skeleton);
            skeleton_filters::remove_tails(&mut skeleton);
            skeleton_filters::remove_fragments(&mut skeleton);
            skeleton
        };
        let mut features: Features = minutiae::collect(
            &skeleton(&binary, SkeletonKind::Ridges),
            &skeleton(&inverted, SkeletonKind::Valleys),
        );
        feed::assert_features_eq(
            &features,
            &feed::features(&java.value("skeleton-minutiae")),
            &format!("{name} skeleton-minutiae"),
        );
        minutiae::inner(&mut features, &segmentation::inner_mask(&pixel_mask));
        minutiae::clouds(&mut features);
        feed::assert_features_eq(
            &minutiae::top(features),
            &feed::features(&java.value("top-minutiae")),
            &format!("{name} top-minutiae"),
        );
        checked += 1;
    }
    println!("{checked} synthetic images' minutiae equal Java's");
}

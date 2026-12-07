//! Extractor stages against Java's dev-scan feeds: each test feeds a stage Java's recorded inputs and compares its
//! output with the stage's recorded key.

mod common;

use std::f64::consts::PI;
use std::path::Path;

use common::ScanRef;
use common::feed::{self, Feed, KeyRidge, SkeletonKey};
use timeclock_afis::extract::blocks::{Blocks, MAX_BLOCK_SIDE};
use timeclock_afis::extract::skeleton::Skeleton;
use timeclock_afis::extract::{
    SkeletonKind, binarize, equalize, histogram, image, minutiae, orientation, segmentation,
    skeleton, skeleton_filters, smoothing, thinning,
};
use timeclock_afis::geometry::Point;
use timeclock_afis::grid::Grid;
use timeclock_afis::numeric;
use timeclock_afis::template::{Features, Kind, Minutia};

/// The dpi the recorder gives every production scan.
const SCAN_DPI: f64 = 512.0;

/// Each dev scan's id and Java feed, in `dev.txt` order.
fn dev_feeds(data: &Path) -> impl Iterator<Item = (String, Feed)> {
    let ids = common::ids("dev.txt");
    assert!(!ids.is_empty(), "dev.txt is empty");
    let feeds = data.join("java/feeds");
    ids.into_iter().map(move |id| {
        let feed = Feed::open(feeds.join(format!("{id}.zip")));
        (id, feed)
    })
}

#[test]
fn decode() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let scans: Vec<ScanRef> = common::scans();
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let scan = scans
            .iter()
            .find(|scan| scan.id == id)
            .unwrap_or_else(|| panic!("dev scan {id} not in index.tsv"));
        let decoded = image::decode(&scan.pixels(), scan.width, scan.height);
        feed::assert_grid_ulps(
            &decoded,
            &feed::double_grid(&feed.value("decoded-image")),
            0,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans decoded");
}

#[test]
fn rescale() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let decoded = feed::double_grid(&feed.value("decoded-image"));
        let expected = feed::double_grid(&feed.value("scaled-image"));
        // Rescaling from 512 dpi changes the size, so this exercises the resampling, not the identity path.
        assert_ne!(
            (decoded.width, decoded.height),
            (expected.width, expected.height),
            "{id}: not rescaled"
        );
        feed::assert_grid_ulps(&image::rescale(&decoded, SCAN_DPI), &expected, 0, &id);
        checked += 1;
    }
    println!("{checked} dev scans rescaled");
}

/// Hand-derived cases: 500 dpi is the identity, and 250 dpi doubles each side, every output pixel covering a quarter of
/// one input pixel, so the area average returns that pixel's value (exactly, the weights being powers of two).
#[test]
fn rescale_synthetic() {
    let image = Grid {
        width: 2,
        height: 1,
        cells: vec![0.3, 0.7],
    };
    assert_eq!(image::rescale(&image, 500.0), image);
    let doubled = image::rescale(&image, 250.0);
    assert_eq!((doubled.width, doubled.height), (4, 2));
    let bits: Vec<u64> = doubled.cells.iter().map(|cell| cell.to_bits()).collect();
    let expected: Vec<u64> = [0.3, 0.3, 0.7, 0.7, 0.3, 0.3, 0.7, 0.7]
        .iter()
        .map(|cell: &f64| cell.to_bits())
        .collect();
    assert_eq!(bits, expected);
    // Halving averages each 2x1 run: (0.3 + 0.7) * 0.5, with the input's single row widened to round(0.5) = 1.
    let halved = image::rescale(&image, 1000.0);
    assert_eq!((halved.width, halved.height), (1, 1));
    assert_eq!(halved.cells[0].to_bits(), ((0.3 + 0.7) * 0.5f64).to_bits());
}

#[test]
fn blocks() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let scaled = feed::double_grid(&feed.value("scaled-image"));
        let blocks = Blocks::new(scaled.width, scaled.height, MAX_BLOCK_SIDE);
        assert_eq!(blocks, feed::blocks(&feed.value("blocks")), "{id}");
        checked += 1;
    }
    println!("{checked} dev scans' block maps");
}

#[test]
fn histogram() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let scaled = feed::double_grid(&feed.value("scaled-image"));
        feed::assert_histograms(
            &histogram::local(&blocks, &scaled),
            &feed::histograms(&feed.value("histogram")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' histograms");
}

#[test]
fn smoothed_histogram() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let local = feed::histograms(&feed.value("histogram"));
        feed::assert_histograms(
            &histogram::smooth(&blocks, &local),
            &feed::histograms(&feed.value("smoothed-histogram")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' smoothed histograms");
}

/// Each step from Java's recorded inputs for it, so a failure names the step; then the whole chain from the
/// (unsmoothed) histogram, as the extractor runs it.
#[test]
fn segmentation_steps() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let local = feed::histograms(&feed.value("histogram"));
        let contrast = feed::double_grid(&feed.value("contrast"));
        let absolute = feed::bool_grid(&feed.value("absolute-contrast-mask"));
        let relative = feed::bool_grid(&feed.value("relative-contrast-mask"));
        let combined = feed::bool_grid(&feed.value("combined-mask"));
        let filtered = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_grid_ulps(
            &segmentation::contrast(&local),
            &contrast,
            0,
            &format!("{id} contrast"),
        );
        feed::assert_grid_eq(
            &segmentation::absolute_mask(&contrast),
            &absolute,
            &format!("{id} absolute-contrast-mask"),
        );
        feed::assert_grid_eq(
            &segmentation::relative_mask(&contrast, &blocks),
            &relative,
            &format!("{id} relative-contrast-mask"),
        );
        feed::assert_grid_eq(
            &segmentation::combine(absolute, &relative),
            &combined,
            &format!("{id} combined-mask"),
        );
        feed::assert_grid_eq(
            &segmentation::filter(combined),
            &filtered,
            &format!("{id} filtered-mask"),
        );
        feed::assert_grid_eq(
            &segmentation::block_mask(&blocks, &local),
            &filtered,
            &format!("{id} block_mask"),
        );
        checked += 1;
    }
    println!("{checked} dev scans segmented");
}

/// The relative mask's limit: 0.34 × the mean of the highest 49% of the blocks (10x10 blocks of 225 pixels, all
/// considered). Those are the 49 levels, so the limit is 0.34 × 6439 / 49 / 255 ≈ 0.175211: Java masks the probe at
/// 0.1752 and keeps the one at 0.1753, and averaging one block more or fewer moves the limit past one of them. Java's
/// compensated average differs from the plain sum only in the last bits, far inside that margin.
#[test]
fn relative_mask_limit() {
    let levels = [
        60, 60, 61, 62, 67, 75, 84, 84, 95, 97, 97, 98, 100, 101, 103, 105, 105, 111, 114, 116,
        117, 127, 130, 131, 132, 132, 135, 142, 143, 143, 144, 155, 155, 160, 162, 165, 167, 168,
        169, 174, 175, 178, 182, 188, 192, 193, 193, 193, 199,
    ];
    let mut cells: Vec<f64> = levels
        .iter()
        .map(|&level| f64::from(level) * (1.0 / 255.0))
        .collect();
    cells.extend([0.1752, 0.1753]);
    cells.resize(100, 0.0);
    let contrast = Grid {
        width: 10,
        height: 10,
        cells,
    };
    let mask = segmentation::relative_mask(&contrast, &Blocks::new(150, 150, MAX_BLOCK_SIDE));
    let mut expected = vec![false; 49];
    expected.extend([true, false]);
    expected.resize(100, true);
    assert_eq!(mask.cells, expected);
}

/// Java's extractor equalises with the smoothed (block-corner) histograms and the final block mask.
#[test]
fn equalize() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let scaled = feed::double_grid(&feed.value("scaled-image"));
        let corners = feed::histograms(&feed.value("smoothed-histogram"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_grid_ulps(
            &equalize::equalize(&blocks, &scaled, &corners, &mask),
            &feed::double_grid(&feed.value("equalized-image")),
            0,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans equalised");
}

/// Blank scans (all black, mid grey, all white, and a single pixel): the chain from the image masks every block, so
/// every pixel is -1.0; forcing every block into the mask still gives finite values in range, every corner histogram
/// being non-empty.
#[test]
fn equalize_blank() {
    for (width, height) in [(1, 1), (40, 31)] {
        for level in [0.0, 0.5, 1.0] {
            let image = Grid::new(width, height, level);
            let blocks = Blocks::new(width, height, MAX_BLOCK_SIDE);
            let local = histogram::local(&blocks, &image);
            let corners = histogram::smooth(&blocks, &local);
            let mask = segmentation::block_mask(&blocks, &local);
            let context = format!("{width}x{height} at {level}");
            assert!(mask.cells.iter().all(|&block| !block), "{context}: masked");
            let equalized = equalize::equalize(&blocks, &image, &corners, &mask);
            assert!(
                equalized.cells.iter().all(|&cell| cell == -1.0),
                "{context}"
            );
            let everything = Grid::new(mask.width, mask.height, true);
            let forced = equalize::equalize(&blocks, &image, &corners, &everything);
            assert!(
                forced.cells.iter().all(|cell| (-1.0..=1.0).contains(cell)),
                "{context}: forced"
            );
        }
    }
}

/// Room for libm's last-bit differences in the sampling-plan orientations, which votes that cancel magnify; in ulps of
/// each vote vector's larger component.
const PIXELWISE_ULPS: u128 = 512;

#[test]
fn pixelwise_orientation() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let equalized = feed::double_grid(&feed.value("equalized-image"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_vector_grid_ulps(
            &orientation::pixelwise(&equalized, &mask, &blocks),
            &feed::vector_grid(&feed.value("pixelwise-orientation")),
            PIXELWISE_ULPS,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' pixelwise orientations");
}

#[test]
fn block_orientation() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let pixelwise = feed::vector_grid(&feed.value("pixelwise-orientation"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_vector_grid_ulps(
            &orientation::blocks(&pixelwise, &mask, &blocks),
            &feed::vector_grid(&feed.value("block-orientation")),
            0,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' block orientations");
}

#[test]
fn smoothed_orientation() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let sums = feed::vector_grid(&feed.value("block-orientation"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_vector_grid_ulps(
            &orientation::smooth(&sums, &mask),
            &feed::vector_grid(&feed.value("smoothed-orientation")),
            0,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' smoothed orientations");
}

/// Java's block angles. It logs no angle key, so these are its last orientation step applied here to its
/// `smoothed-orientation`: the vector's angle in masked blocks, 0 elsewhere.
fn java_angles(feed: &Feed, mask: &Grid<bool>) -> Grid<f64> {
    let smoothed = feed::vector_grid(&feed.value("smoothed-orientation"));
    Grid {
        width: smoothed.width,
        height: smoothed.height,
        cells: smoothed
            .cells
            .iter()
            .zip(&mask.cells)
            .map(|(&vector, &masked)| {
                if masked {
                    numeric::vector_angle(vector)
                } else {
                    0.0
                }
            })
            .collect(),
    }
}

/// Room for the pixelwise differences carried through block sums and smoothing into each block's angle; in ulps of π,
/// as the error is absolute.
const ANGLE_ULPS: u128 = 64;

/// The whole chain from the equalised image, against [`java_angles`], within [`ANGLE_ULPS`].
#[test]
fn orientation_angles() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let equalized = feed::double_grid(&feed.value("equalized-image"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_grid_within(
            &orientation::compute(&equalized, &mask, &blocks),
            &java_angles(&feed, &mask),
            ANGLE_ULPS,
            &id,
            |&a, &e| feed::scaled_ulps(&[a], &[e], PI),
        );
        checked += 1;
    }
    println!("{checked} dev scans' block angles");
}

/// Blank images (uniform black, grey, white; a single pixel) give zero angles without panicking, with the chain's own
/// all-background mask and with every block forced into the mask: no pixel is brighter than its neighbours.
#[test]
fn orientation_blank() {
    for (width, height) in [(1, 1), (40, 31)] {
        for level in [-1.0, 0.0, 1.0] {
            let image = Grid::new(width, height, level);
            let blocks = Blocks::new(width, height, MAX_BLOCK_SIDE);
            let (bw, bh) = (
                blocks.primary.blocks.x as usize,
                blocks.primary.blocks.y as usize,
            );
            for masked in [false, true] {
                let mask = Grid::new(bw, bh, masked);
                let angles = orientation::compute(&image, &mask, &blocks);
                let context = format!("{width}x{height} at {level}, masked {masked}");
                assert_eq!((angles.width, angles.height), (bw, bh), "{context}");
                assert!(
                    angles.cells.iter().all(|&angle| angle.to_bits() == 0),
                    "{context}"
                );
            }
        }
    }
}

#[test]
fn parallel_smoothing() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let equalized = feed::double_grid(&feed.value("equalized-image"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_grid_ulps(
            &smoothing::parallel(&equalized, &java_angles(&feed, &mask), &mask, &blocks),
            &feed::double_grid(&feed.value("parallel-smoothing")),
            0,
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans smoothed along ridges");
}

/// From Java's `parallel-smoothing`, then the whole chain from the equalised image through the port's own block
/// angles, which pins those angles (and their bucket at the `+ 2π` wrap) end to end.
#[test]
fn orthogonal_smoothing() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let equalized = feed::double_grid(&feed.value("equalized-image"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        let parallel = feed::double_grid(&feed.value("parallel-smoothing"));
        let expected = feed::double_grid(&feed.value("orthogonal-smoothing"));
        feed::assert_grid_ulps(
            &smoothing::orthogonal(&parallel, &java_angles(&feed, &mask), &mask, &blocks),
            &expected,
            0,
            &format!("{id} from Java's inputs"),
        );
        let angles = orientation::compute(&equalized, &mask, &blocks);
        let chained = smoothing::parallel(&equalized, &angles, &mask, &blocks);
        feed::assert_grid_ulps(&chained, &parallel, 0, &format!("{id} chained parallel"));
        feed::assert_grid_ulps(
            &smoothing::orthogonal(&chained, &angles, &mask, &blocks),
            &expected,
            0,
            &format!("{id} chained"),
        );
        checked += 1;
    }
    println!("{checked} dev scans smoothed across ridges");
}

/// Uniform images (black, grey, white; a single pixel) smooth without panicking: an all-background mask leaves every
/// pixel 0, and with every block forced into the mask each pixel is a mean of at most a line's worth of the level
/// (fewer near the edges, where Java still divides by the whole line's length).
#[test]
fn smoothing_blank() {
    for (width, height) in [(1, 1), (40, 31)] {
        for level in [-1.0, 0.0, 1.0] {
            let image = Grid::new(width, height, level);
            let blocks = Blocks::new(width, height, MAX_BLOCK_SIDE);
            let (bw, bh) = (
                blocks.primary.blocks.x as usize,
                blocks.primary.blocks.y as usize,
            );
            let angles = Grid::new(bw, bh, 0.0);
            for masked in [false, true] {
                let mask = Grid::new(bw, bh, masked);
                let parallel = smoothing::parallel(&image, &angles, &mask, &blocks);
                let orthogonal = smoothing::orthogonal(&parallel, &angles, &mask, &blocks);
                let context = format!("{width}x{height} at {level}, masked {masked}");
                for smoothed in [&parallel, &orthogonal] {
                    assert_eq!(
                        (smoothed.width, smoothed.height),
                        (width, height),
                        "{context}"
                    );
                    assert!(
                        smoothed.cells.iter().all(|&cell| if masked {
                            cell.abs() <= level.abs() * (1.0 + 1e-15)
                        } else {
                            cell.to_bits() == 0
                        }),
                        "{context}"
                    );
                }
            }
        }
    }
}

/// Java binarises the parallel pass against the orthogonal one, within the block mask; the pipeline passes it spread
/// per pixel, as Java logs it under `pixel-mask`.
#[test]
fn binarize() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let parallel = feed::double_grid(&feed.value("parallel-smoothing"));
        let orthogonal = feed::double_grid(&feed.value("orthogonal-smoothing"));
        let pixels = feed::bool_grid(&feed.value("pixel-mask"));
        feed::assert_grid_eq(
            &binarize::binarize(&parallel, &orthogonal, &pixels),
            &feed::bool_grid(&feed.value("binarized-image")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans binarised");
}

#[test]
fn pixel_mask() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let blocks = feed::blocks(&feed.value("blocks"));
        let mask = feed::bool_grid(&feed.value("filtered-mask"));
        feed::assert_grid_eq(
            &segmentation::pixel_mask(&mask, &blocks),
            &feed::bool_grid(&feed.value("pixel-mask")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' pixel masks");
}

/// Java cleans the binarised image within the pixel mask: the vote filter's first masked use.
#[test]
fn cleanup() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let mut binary = feed::bool_grid(&feed.value("binarized-image"));
        let mask = feed::bool_grid(&feed.value("pixel-mask"));
        binarize::cleanup(&mut binary, &mask);
        feed::assert_grid_eq(
            &binary,
            &feed::bool_grid(&feed.value("filtered-binary-image")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' binary images cleaned");
}

/// Java logs no key of its own for the inverted image: it is what the valley skeleton logs as its input.
#[test]
fn invert() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let binary = feed::bool_grid(&feed.value("filtered-binary-image"));
        let mask = feed::bool_grid(&feed.value("pixel-mask"));
        feed::assert_grid_eq(
            &binarize::invert(&binary, &mask),
            &feed::bool_grid(&feed.value("valleys-binarized-skeleton")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans inverted");
}

#[test]
fn inner_mask() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        feed::assert_grid_eq(
            &segmentation::inner_mask(&feed::bool_grid(&feed.value("pixel-mask"))),
            &feed::bool_grid(&feed.value("inner-mask")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' inner masks");
}

/// Uniform images (a single pixel, and one smaller than the cleanup's vote border) pass binarisation, the masks,
/// cleanup and inversion without panicking, with an all-background and an all-fingerprint block mask. Equal smoothing
/// passes binarise to nothing, which cleanup keeps. A full pixel mask's inner mask is the cells at least 15 pixels
/// from every edge (the dropped frame plus 14 of shrinking): none at 1x1, one row at 40x31.
#[test]
fn binarize_blank() {
    for (width, height) in [(1, 1), (40, 31)] {
        let blocks = Blocks::new(width, height, MAX_BLOCK_SIDE);
        let (bw, bh) = (
            blocks.primary.blocks.x as usize,
            blocks.primary.blocks.y as usize,
        );
        let smoothed = Grid::new(width, height, 0.5);
        for masked in [false, true] {
            let context = format!("{width}x{height}, masked {masked}");
            let mask = Grid::new(bw, bh, masked);
            let pixels = segmentation::pixel_mask(&mask, &blocks);
            assert_eq!(pixels, Grid::new(width, height, masked), "{context}");
            let mut binary = binarize::binarize(&smoothed, &smoothed, &pixels);
            assert_eq!(binary, Grid::new(width, height, false), "{context}");
            binarize::cleanup(&mut binary, &pixels);
            assert_eq!(binary, Grid::new(width, height, false), "{context}");
            assert_eq!(binarize::invert(&binary, &pixels), pixels, "{context}");
            let inner = segmentation::inner_mask(&pixels);
            assert_eq!((inner.width, inner.height), (width, height), "{context}");
            for y in 0..height {
                for x in 0..width {
                    let edge_distance = x.min(y).min(width - 1 - x).min(height - 1 - y);
                    assert_eq!(
                        inner[(x, y)],
                        masked && edge_distance >= 15,
                        "{context} at ({x}, {y})"
                    );
                }
            }
        }
    }
}

/// Both skeletons: Java logs each kind's binary input and thinned output under the kind's key prefix.
#[test]
fn thinning() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        for prefix in ["ridges-", "valleys-"] {
            feed::assert_grid_eq(
                &thinning::thin(&feed::bool_grid(
                    &feed.value(&format!("{prefix}binarized-skeleton")),
                )),
                &feed::bool_grid(&feed.value(&format!("{prefix}thinned-skeleton"))),
                &format!("{id} {prefix}"),
            );
            checked += 1;
        }
    }
    println!("{checked} skeletons thinned");
}

/// Blank and tiny images thin without panicking. Nothing thins from nothing, the one-pixel frame never survives (so
/// images under 3x3 thin to nothing), and thinning only ever clears pixels.
#[test]
fn thinning_blank() {
    for (width, height) in [(0, 0), (1, 1), (2, 2), (3, 3), (1, 40), (40, 31)] {
        for fill in [false, true] {
            let context = format!("{width}x{height}, fill {fill}");
            let thinned = thinning::thin(&Grid::new(width, height, fill));
            assert_eq!(
                (thinned.width, thinned.height),
                (width, height),
                "{context}"
            );
            for y in 0..height {
                for x in 0..width {
                    let frame = x == 0 || y == 0 || x == width - 1 || y == height - 1;
                    if !fill || frame {
                        assert!(!thinned[(x, y)], "{context} at ({x}, {y})");
                    }
                }
            }
        }
    }
}

/// Both skeletons, `{p}thinned-skeleton` → `{p}traced-skeleton`, compared whole in the key's order.
#[test]
fn trace() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        for (prefix, kind) in [
            ("ridges-", SkeletonKind::Ridges),
            ("valleys-", SkeletonKind::Valleys),
        ] {
            let context = format!("{id} {prefix}");
            let thinned = feed::bool_grid(&feed.value(&format!("{prefix}thinned-skeleton")));
            let expected = feed::skeleton_key(&feed.value(&format!("{prefix}traced-skeleton")));
            let traced = skeleton::trace(&thinned, kind);
            assert_eq!(traced.kind, kind, "{context}");
            feed::assert_skeleton_eq(&SkeletonKey::from(&traced), &expected, &context);
            checked += 1;
        }
    }
    println!("{checked} skeletons traced");
}

/// Parses rows of `#` (set) and `.` into a grid.
fn pixels(rows: &[&str]) -> Grid<bool> {
    Grid {
        width: rows[0].len(),
        height: rows.len(),
        cells: rows
            .iter()
            .flat_map(|row| row.bytes().map(|b| b == b'#'))
            .collect(),
    }
}

/// A hand-traced T. The junction pixels (row 2, x 3..=5) and the stem (x 4, rows 3 and 4) are all ends or branchings,
/// and touch, so they form one minutia at their truncated mean (20 / 5, 13 / 5) = (4, 2), which sorts between the two
/// arm ends. Each arm is traced from its end pixel or the junction pixel next to it, then joined to the centre.
#[test]
fn trace_synthetic() {
    let thinned = pixels(&[
        ".........",
        ".........",
        ".#######.",
        "....#....",
        "....#....",
        ".........",
    ]);
    let traced = skeleton::trace(&thinned, SkeletonKind::Valleys);
    assert_eq!(traced.kind, SkeletonKind::Valleys);
    let p = Point::new;
    let expected = SkeletonKey {
        width: 9,
        height: 6,
        minutiae: vec![p(1, 2), p(4, 2), p(7, 2)],
        ridges: vec![
            KeyRidge {
                start: 0,
                end: 1,
                points: vec![p(1, 2), p(2, 2), p(3, 2), p(4, 2)],
            },
            KeyRidge {
                start: 1,
                end: 2,
                points: vec![p(4, 2), p(5, 2), p(6, 2), p(7, 2)],
            },
        ],
    };
    assert_eq!(SkeletonKey::from(&traced), expected);
    // Each ridge is listed at its start and, reversed, at its end, in tracing order.
    let lists: Vec<Vec<(usize, bool)>> = traced
        .minutiae()
        .iter()
        .map(|m| m.ridges().iter().map(|d| (d.ridge, d.reversed)).collect())
        .collect();
    assert_eq!(
        lists,
        [
            vec![(0, false)],
            vec![(0, true), (1, false)],
            vec![(1, true)]
        ]
    );
}

/// A hand-traced ring on a tail. The ring's pixel (4, 2) is a branching; its first neighbour, (3, 1), leads round the
/// ring and back to it, so the ring is one ridge from and to minutia 0, listed there forward, then reversed, then the
/// tail is.
#[test]
fn trace_loop() {
    let thinned = pixels(&["........", "..##....", ".#..###.", "..##....", "........"]);
    let traced = skeleton::trace(&thinned, SkeletonKind::Ridges);
    let p = Point::new;
    let expected = SkeletonKey {
        width: 8,
        height: 5,
        minutiae: vec![p(4, 2), p(6, 2)],
        ridges: vec![
            KeyRidge {
                start: 0,
                end: 0,
                points: vec![
                    p(4, 2),
                    p(3, 1),
                    p(2, 1),
                    p(1, 2),
                    p(2, 3),
                    p(3, 3),
                    p(4, 2),
                ],
            },
            KeyRidge {
                start: 0,
                end: 1,
                points: vec![p(4, 2), p(5, 2), p(6, 2)],
            },
        ],
    };
    assert_eq!(SkeletonKey::from(&traced), expected);
    let lists: Vec<Vec<(usize, bool)>> = traced
        .minutiae()
        .iter()
        .map(|m| m.ridges().iter().map(|d| (d.ridge, d.reversed)).collect())
        .collect();
    assert_eq!(
        lists,
        [vec![(0, false), (0, true), (1, false)], vec![(1, true)]]
    );
}

/// Blank, tiny and featureless images trace without panicking. A lone pixel has no neighbour, so it is neither an end
/// nor a branching. A 1-wide strip is a line: its end pixels are ends, joined by one ridge. Any wider filled image is
/// all branchings (a corner pixel still has three neighbours), all touching: one minutia at the truncated mean, no
/// ridges.
#[test]
fn trace_blank() {
    let p = |x: usize, y: usize| Point::new(x as i32, y as i32);
    for (width, height) in [(0, 0), (1, 1), (2, 2), (3, 3), (1, 40), (40, 31)] {
        for fill in [false, true] {
            let context = format!("{width}x{height}, fill {fill}");
            let traced = skeleton::trace(&Grid::new(width, height, fill), SkeletonKind::Ridges);
            let empty = SkeletonKey {
                width,
                height,
                minutiae: vec![],
                ridges: vec![],
            };
            let expected = match (fill, width) {
                (true, 1) if height > 1 => SkeletonKey {
                    minutiae: vec![p(0, 0), p(0, height - 1)],
                    ridges: vec![KeyRidge {
                        start: 0,
                        end: 1,
                        points: (0..height).map(|y| p(0, y)).collect(),
                    }],
                    ..empty
                },
                (true, 2..) => SkeletonKey {
                    minutiae: vec![p((width - 1) / 2, (height - 1) / 2)],
                    ..empty
                },
                _ => empty,
            };
            assert_eq!(SkeletonKey::from(&traced), expected, "{context}");
        }
    }
    let mut lone = Grid::new(5, 5, false);
    lone[(2, 2)] = true;
    let traced = skeleton::trace(&lone, SkeletonKind::Ridges);
    let key = SkeletonKey::from(&traced);
    assert!(key.minutiae.is_empty() && key.ridges.is_empty());
}

type Filter = fn(&mut Skeleton);

/// The skeleton filters in Java's order, each with the key Java logs after it.
const FILTERS: [(&str, Filter); 5] = [
    ("removed-dots", skeleton_filters::remove_dots),
    ("removed-pores", skeleton_filters::remove_pores),
    ("removed-gaps", skeleton_filters::remove_gaps),
    ("removed-tails", skeleton_filters::remove_tails),
    ("removed-fragments", skeleton_filters::remove_fragments),
];

/// Applies the first `count` filters to Rust's own trace of each dev skeleton's `{p}thinned-skeleton`, comparing the
/// result with every filter's key in turn. It does not start from the previous key: a key cannot rebuild Java's
/// in-memory ridge order, which the knot filter reads when two ridges tie on length.
fn check_filters(count: usize) {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        for (prefix, kind) in [
            ("ridges-", SkeletonKind::Ridges),
            ("valleys-", SkeletonKind::Valleys),
        ] {
            let thinned = feed::bool_grid(&feed.value(&format!("{prefix}thinned-skeleton")));
            let mut skeleton = skeleton::trace(&thinned, kind);
            for (key, filter) in &FILTERS[..count] {
                filter(&mut skeleton);
                let expected = feed::skeleton_key(&feed.value(&format!("{prefix}{key}")));
                feed::assert_skeleton_eq(
                    &SkeletonKey::from(&skeleton),
                    &expected,
                    &format!("{id} {prefix}{key}"),
                );
            }
            checked += 1;
        }
    }
    println!(
        "{checked} skeletons checked through {}",
        FILTERS[count - 1].0
    );
}

#[test]
fn remove_dots() {
    check_filters(1);
}

#[test]
fn remove_pores() {
    check_filters(2);
}

#[test]
fn remove_gaps() {
    check_filters(3);
}

#[test]
fn remove_tails() {
    check_filters(4);
}

#[test]
fn remove_fragments() {
    check_filters(5);
}

/// The points from `start` to `end`, both included, along a row.
fn row(y: i32, start: i32, end: i32) -> Vec<Point> {
    let step = if end >= start { 1 } else { -1 };
    (0..=(end - start).abs())
        .map(|i| Point::new(start + step * i, y))
        .collect()
}

/// Degenerate skeletons go through every filter alone and through the whole chain without panicking: nothing; a lone
/// minutia (a dot); one short ridge (a fragment); a lone loop, whose minutia lists one ridge twice, so the knot filter
/// must not take it for two ridges and the fragment filter does not see an end.
#[test]
fn filters_degenerate() {
    let p = Point::new;
    let blank = Skeleton::new(SkeletonKind::Ridges, 12, 6);
    let mut dot = blank.clone();
    dot.add_minutia(p(2, 2));
    let mut short = blank.clone();
    let (a, b) = (short.add_minutia(p(1, 1)), short.add_minutia(p(3, 1)));
    short.add_ridge(row(1, 1, 3), a, b);
    let mut ring = blank.clone();
    let m = ring.add_minutia(p(2, 2));
    let loop_points = vec![
        p(2, 2),
        p(3, 2),
        p(4, 3),
        p(3, 4),
        p(2, 4),
        p(1, 3),
        p(2, 2),
    ];
    ring.add_ridge(loop_points.clone(), m, m);
    let empty = SkeletonKey {
        width: 12,
        height: 6,
        minutiae: vec![],
        ridges: vec![],
    };
    let ring_key = SkeletonKey {
        minutiae: vec![p(2, 2)],
        ridges: vec![KeyRidge {
            start: 0,
            end: 0,
            points: loop_points,
        }],
        ..empty
    };
    for (name, input, expected) in [
        ("blank", &blank, &empty),
        ("dot", &dot, &empty),
        ("short ridge", &short, &empty),
        ("ring", &ring, &ring_key),
    ] {
        for (_, filter) in FILTERS {
            filter(&mut input.clone());
        }
        let mut chained = input.clone();
        for (_, filter) in FILTERS {
            filter(&mut chained);
        }
        assert_eq!(&SkeletonKey::from(&chained), expected, "{name}");
    }
}

/// The knot filter (run here by the pore filter, which finds no pore) joins a minutia's two ridges into the longer one,
/// kept in its own direction; on a tie, into the first one listed. Minutia 1 lists ridge 0 (to minutia 0) then ridge 1
/// (to minutia 2), both leaving it.
#[test]
fn knot_joins_into_longer_ridge() {
    let p = Point::new;
    // (ridge 0's far end, expected key ridge): ridge 1 runs to x 9, so a far end at x 1 ties, one at x 3 is shorter.
    for (far, expected) in [
        (
            1,
            KeyRidge {
                start: 1,
                end: 0,
                points: row(1, 9, 1),
            },
        ),
        (
            3,
            KeyRidge {
                start: 0,
                end: 1,
                points: row(1, 3, 9),
            },
        ),
    ] {
        let mut knot = Skeleton::new(SkeletonKind::Valleys, 12, 3);
        let m0 = knot.add_minutia(p(far, 1));
        let m1 = knot.add_minutia(p(5, 1));
        let m2 = knot.add_minutia(p(9, 1));
        knot.add_ridge(row(1, 5, far), m1, m0);
        knot.add_ridge(row(1, 5, 9), m1, m2);
        skeleton_filters::remove_pores(&mut knot);
        assert_eq!(
            SkeletonKey::from(&knot),
            SkeletonKey {
                width: 12,
                height: 3,
                minutiae: vec![p(far, 1), p(9, 1)],
                ridges: vec![expected],
            },
            "far end x {far}"
        );
    }
}

/// A filtered skeleton rebuilt from its key: minutiae, then ridges, in key order. That loses each minutia's ridge
/// order, which `collect` never reads: it reads only minutiae listing a single ridge, whose ridge and direction the key
/// keeps.
fn skeleton_from_key(key: &SkeletonKey, kind: SkeletonKind) -> Skeleton {
    let mut skeleton = Skeleton::new(kind, key.width, key.height);
    for &position in &key.minutiae {
        skeleton.add_minutia(position);
    }
    for ridge in &key.ridges {
        skeleton.add_ridge(ridge.points.clone(), ridge.start, ridge.end);
    }
    skeleton
}

/// Both `{p}removed-fragments` skeletons → `skeleton-minutiae`.
#[test]
fn collect() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let skeleton = |prefix: &str, kind| {
            let key = feed.value(&format!("{prefix}removed-fragments"));
            skeleton_from_key(&feed::skeleton_key(&key), kind)
        };
        let ridges = skeleton("ridges-", SkeletonKind::Ridges);
        let valleys = skeleton("valleys-", SkeletonKind::Valleys);
        feed::assert_features_eq(
            &minutiae::collect(&ridges, &valleys),
            &feed::features(&feed.value("skeleton-minutiae")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' minutiae collected");
}

/// `skeleton-minutiae` and `inner-mask` → `inner-minutiae`.
#[test]
fn inner() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut checked = 0;
    for (id, feed) in dev_feeds(&data) {
        let mut features = feed::features(&feed.value("skeleton-minutiae"));
        minutiae::inner(&mut features, &feed::bool_grid(&feed.value("inner-mask")));
        feed::assert_features_eq(
            &features,
            &feed::features(&feed.value("inner-minutiae")),
            &id,
        );
        checked += 1;
    }
    println!("{checked} dev scans' minutiae kept inside the mask");
}

/// `inner-minutiae` → `removed-minutia-clouds`.
#[test]
fn clouds() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let (mut checked, mut thinned) = (0, 0);
    for (id, feed) in dev_feeds(&data) {
        let mut features = feed::features(&feed.value("inner-minutiae"));
        let before = features.minutiae.len();
        minutiae::clouds(&mut features);
        feed::assert_features_eq(
            &features,
            &feed::features(&feed.value("removed-minutia-clouds")),
            &id,
        );
        checked += 1;
        thinned += usize::from(features.minutiae.len() < before);
    }
    println!("{checked} dev scans' minutia clouds removed, {thinned} of them losing some");
}

/// `removed-minutia-clouds` → `top-minutiae`.
#[test]
fn top() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let (mut checked, mut cut) = (0, 0);
    for (id, feed) in dev_feeds(&data) {
        let features = feed::features(&feed.value("removed-minutia-clouds"));
        let before = features.minutiae.len();
        let top = minutiae::top(features);
        feed::assert_features_eq(&top, &feed::features(&feed.value("top-minutiae")), &id);
        checked += 1;
        cut += usize::from(top.minutiae.len() < before);
    }
    println!("{checked} dev scans' top minutiae, {cut} of them cut");
}

/// The dev feeds need not reach the cut, so this pins it by hand. On a row of points 10 apart, a point's 5th nearest
/// other is 5 steps away at either end, 4 next to an end and 3 everywhere else. Of 102 points the two ends rank first,
/// then their neighbours, then the rest tied, in row order (Java's stable sort); the last two tied are cut. A list of
/// 100 is kept as it is.
#[test]
fn top_synthetic() {
    let row = |count: i32| Features {
        width: 1100,
        height: 1,
        minutiae: (0..count)
            .map(|i| Minutia {
                position: Point::new(10 * i, 0),
                direction: 0.0,
                kind: Kind::Ending,
            })
            .collect(),
    };
    let xs = |features: &Features| -> Vec<i32> {
        features
            .minutiae
            .iter()
            .map(|m| m.position.x / 10)
            .collect()
    };
    let mut expected = vec![0, 101, 1, 100];
    expected.extend(2..98);
    assert_eq!(xs(&minutiae::top(row(102))), expected);
    assert_eq!(xs(&minutiae::top(row(100))), (0..100).collect::<Vec<_>>());
}

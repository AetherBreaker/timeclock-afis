//! Template extraction from a grey image, stage by stage as Java's `FeatureExtractor`.

pub mod binarize;
pub mod blocks;
pub mod equalize;
pub mod histogram;
pub mod image;
pub mod minutiae;
pub mod orientation;
pub mod segmentation;
pub mod skeleton;
pub mod skeleton_filters;
pub mod smoothing;
pub mod thinning;

use crate::grid::Grid;
use crate::template::Features;
use blocks::{BLOCK_SIZE, Blocks};

/// Which skeleton a stage works on: ridges are traced from the binarised image, valleys from its inverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkeletonKind {
    Ridges,
    Valleys,
}

/// The features of raw 8-bit grey pixels (row-major) scanned at `dpi`. Panics where Java throws: a pixel count other
/// than `width * height`, or a side that [`image::scaled_size`] rescales to nothing; `Template::from_image` rejects
/// those first.
pub fn features(pixels: &[u8], width: usize, height: usize, dpi: f64) -> Features {
    let image = image::rescale(&image::decode(pixels, width, height), dpi);
    let blocks = Blocks::new(image.width, image.height, BLOCK_SIZE);
    let histograms = histogram::local(&blocks, &image);
    let mask = segmentation::block_mask(&blocks, &histograms);
    let equalized = equalize::equalize(
        &blocks,
        &image,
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
    let mut features = minutiae::collect(
        &skeleton(&binary, SkeletonKind::Ridges),
        &skeleton(&inverted, SkeletonKind::Valleys),
    );
    minutiae::inner(&mut features, &segmentation::inner_mask(&pixel_mask));
    minutiae::clouds(&mut features);
    minutiae::top(features)
}

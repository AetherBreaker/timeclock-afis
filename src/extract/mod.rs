//! Template extraction from a grey image, stage by stage as Java's `FeatureExtractor`.

pub mod binarize;
pub mod blocks;
pub mod equalize;
pub mod histogram;
pub mod image;
pub mod orientation;
pub mod segmentation;
pub mod skeleton;
pub mod skeleton_filters;
pub mod smoothing;
pub mod thinning;

/// Which skeleton a stage works on: ridges are traced from the binarised image, valleys from its inverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkeletonKind {
    Ridges,
    Valleys,
}

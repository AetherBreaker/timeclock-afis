mod common;

use common::feed::Feed;

const NON_SKELETON_KEYS: [&str; 26] = [
    "decoded-image",
    "scaled-image",
    "blocks",
    "histogram",
    "smoothed-histogram",
    "contrast",
    "absolute-contrast-mask",
    "relative-contrast-mask",
    "combined-mask",
    "filtered-mask",
    "equalized-image",
    "pixelwise-orientation",
    "block-orientation",
    "smoothed-orientation",
    "parallel-smoothing",
    "orthogonal-smoothing",
    "binarized-image",
    "filtered-binary-image",
    "pixel-mask",
    "inner-mask",
    "skeleton-minutiae",
    "inner-minutiae",
    "removed-minutia-clouds",
    "top-minutiae",
    "shuffled-minutiae",
    "edge-table",
];

const SKELETON_KEYS: [&str; 8] = [
    "binarized-skeleton",
    "thinned-skeleton",
    "traced-skeleton",
    "removed-dots",
    "removed-pores",
    "removed-gaps",
    "removed-tails",
    "removed-fragments",
];

#[test]
fn every_dev_feed_decodes() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut expected: Vec<String> = NON_SKELETON_KEYS
        .iter()
        .map(|key| key.to_string())
        .collect();
    for prefix in ["ridges-", "valleys-"] {
        expected.extend(SKELETON_KEYS.iter().map(|key| format!("{prefix}{key}")));
    }
    expected.push("version".to_owned());
    expected.sort();

    let ids = common::ids("dev.txt");
    assert!(!ids.is_empty(), "dev.txt is empty");
    for id in ids {
        let feed = Feed::open(data.join("java/feeds").join(format!("{id}.zip")));
        let mut keys = feed.keys();
        keys.sort();
        assert_eq!(keys, expected, "scan {id}");
        assert_eq!(feed.text("version"), "3.18.1", "scan {id}");
        for key in keys.iter().filter(|key| *key != "version") {
            feed.value(key);
        }
    }
}

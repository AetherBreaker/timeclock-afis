//! Shared parity-test plumbing: where the recorded data lives, the exported scans, and the feed reader.
//!
//! The data folder is `$TIMECLOCK_AFIS_DATA`, else `<repo>/parity-data`; its scans are read from
//! `$TIMECLOCK_AFIS_SCANS` when set (`full_check.py`'s batches share one export), else `<data>/scans`.

// Each test binary compiles this module and uses its own subset.
#![allow(dead_code)]

pub mod feed;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var_os("TIMECLOCK_AFIS_DATA").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("parity-data"),
        PathBuf::from,
    )
}

/// The data folder, or `None` after printing the skip notice, so a parity test without recordings passes vacuously.
pub fn data_dir() -> Option<PathBuf> {
    let dir = root();
    if dir.is_dir() {
        Some(dir)
    } else {
        println!("parity data absent, skipped");
        None
    }
}

/// Scan ids from a list in the data folder, one per line (`dev.txt`, `pool.txt`).
pub fn ids(name: &str) -> Vec<String> {
    let path = root().join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub struct ScanRef {
    pub id: String,
    pub width: usize,
    pub height: usize,
    dir: PathBuf,
}

impl ScanRef {
    /// The raw 8-bit grayscale pixels, row-major.
    pub fn pixels(&self) -> Vec<u8> {
        let path = self.dir.join(format!("{}.raw", self.id));
        let pixels = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(pixels.len(), self.width * self.height, "{}", path.display());
        pixels
    }
}

/// Every exported scan, in `index.tsv` order (`id \t width \t height` per line).
pub fn scans() -> Vec<ScanRef> {
    let dir = std::env::var_os("TIMECLOCK_AFIS_SCANS")
        .map_or_else(|| root().join("scans"), PathBuf::from);
    let path = dir.join("index.tsv");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [id, width, height] = fields[..] else {
                panic!("bad index.tsv line {line:?}")
            };
            ScanRef {
                id: id.to_owned(),
                width: width.parse().unwrap(),
                height: height.parse().unwrap(),
                dir: dir.clone(),
            }
        })
        .collect()
}

//! The whole extractor through the public API: every exported scan's template, byte for byte against Java's.

mod common;

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use timeclock_afis::Template;

/// The dpi the recorder gives every production scan.
const SCAN_DPI: f64 = 512.0;

/// The CBOR text item for a version string (always under 24 bytes).
fn cbor_text(text: &str) -> Vec<u8> {
    assert!(text.len() < 24);
    let mut out = vec![0x60 | text.len() as u8];
    out.extend_from_slice(text.as_bytes());
    out
}

/// Every exported scan through `Template::from_image`, compared with Java's template with the version text masked.
#[test]
fn templates_match_java() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let scans = common::scans();
    assert!(!scans.is_empty(), "no exported scans");
    let templates = data.join("java/templates");
    // The version is the map's first value, right after the 0xbf head and the "version" key.
    let prefix = 1 + cbor_text("version").len();
    let ours = cbor_text(concat!(env!("CARGO_PKG_VERSION"), "-timeclock-afis"));
    let java = cbor_text("3.18.1-java");

    let next = AtomicUsize::new(0);
    let differing = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(4, |n| n.get());
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(scan) = scans.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let size = |side: usize| u32::try_from(side).unwrap();
                    let bytes = Template::from_image(
                        &scan.pixels(),
                        size(scan.width),
                        size(scan.height),
                        SCAN_DPI,
                    )
                    .unwrap_or_else(|e| panic!("scan {}: {e}", scan.id))
                    .to_bytes();
                    assert_eq!(
                        bytes[prefix..prefix + ours.len()],
                        ours,
                        "scan {}: version",
                        scan.id
                    );
                    let mut masked = bytes[..prefix].to_vec();
                    masked.extend_from_slice(&java);
                    masked.extend_from_slice(&bytes[prefix + ours.len()..]);
                    let path = templates.join(format!("{}.cbor", scan.id));
                    let expected =
                        fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                    if masked != expected {
                        differing.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let differing = differing.into_inner();
    println!(
        "{} scans compared, {differing} templates differ",
        scans.len()
    );
    assert_eq!(differing, 0, "{differing} templates differ from Java's");
}

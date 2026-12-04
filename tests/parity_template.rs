mod common;

use std::fs;

use common::feed::{self, Feed};
use timeclock_afis::geometry::Point;
use timeclock_afis::template::persist::{self, VERSION};
use timeclock_afis::template::{Features, Kind, Minutia, Searchable};

/// Java's template files, in name order.
fn java_templates(data: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let dir = data.join("java/templates");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".cbor"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no templates in {}", dir.display());
    names
        .into_iter()
        .map(|name| {
            let bytes = fs::read(dir.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

/// The CBOR text item for `text` (always under 24 bytes here).
fn cbor_text(text: &str) -> Vec<u8> {
    assert!(text.len() < 24);
    let mut out = vec![0x60 | text.len() as u8];
    out.extend_from_slice(text.as_bytes());
    out
}

#[test]
fn decode_reads_java_templates() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let templates = java_templates(&data);
    let failed: Vec<&str> = templates
        .iter()
        .filter(|(_, bytes)| persist::decode(bytes).is_err())
        .map(|(name, _)| name.as_str())
        .collect();
    println!(
        "{}/{} templates decoded",
        templates.len() - failed.len(),
        templates.len()
    );
    assert!(
        failed.is_empty(),
        "{} templates failed to decode",
        failed.len()
    );
}

#[test]
fn encode_matches_java_bytes() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let ours = cbor_text(VERSION);
    let java = cbor_text("3.18.1-java");
    let templates = java_templates(&data);
    let mut mismatched = 0;
    for (_, bytes) in &templates {
        let encoded = persist::encode(&persist::decode(bytes).unwrap());
        // The version is the map's first value, right after the 0xbf head and the "version" key.
        let prefix = 1 + cbor_text("version").len();
        assert_eq!(&encoded[prefix..prefix + ours.len()], ours.as_slice());
        let mut masked = encoded[..prefix].to_vec();
        masked.extend_from_slice(&java);
        masked.extend_from_slice(&encoded[prefix + ours.len()..]);
        if masked != *bytes {
            mismatched += 1;
        }
    }
    println!(
        "{}/{} templates byte-identical",
        templates.len() - mismatched,
        templates.len()
    );
    assert_eq!(
        mismatched, 0,
        "{mismatched} templates differ from Java's bytes"
    );
}

#[test]
fn ordering_and_edges_match() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let ids = common::ids("dev.txt");
    assert!(!ids.is_empty(), "dev.txt is empty");
    for id in &ids {
        let recorded = Feed::open(data.join("java/feeds").join(format!("{id}.zip")));
        let searchable = Searchable::new(feed::features(&recorded.value("top-minutiae")));
        assert_eq!(
            feed::features_bits(&searchable.features),
            feed::features_bits(&feed::features(&recorded.value("shuffled-minutiae"))),
            "shuffled-minutiae differ, scan {id}"
        );
        assert_eq!(
            feed::edge_table_bits(&searchable.edges),
            feed::edge_table_bits(&feed::edge_table(&recorded.value("edge-table"))),
            "edge-table differs, scan {id}"
        );
    }
    println!("{} dev scans: ordering and edge table match", ids.len());
}

fn synthetic() -> Features {
    let minutia = |x, y, direction, kind| Minutia {
        position: Point::new(x, y),
        direction,
        kind,
    };
    Features {
        width: 300,
        height: 400,
        minutiae: vec![
            minutia(10, 20, 1.5, Kind::Ending),
            minutia(-30, 250, 0.0, Kind::Bifurcation),
        ],
    }
}

#[test]
fn persist_rejects_invalid() {
    let valid = persist::encode(&synthetic());
    let decoded = persist::decode(&valid).expect("the synthetic template is valid");
    assert_eq!(decoded.minutiae.len(), 2);
    assert_eq!((decoded.width, decoded.height), (300, 400));
    // The encoder writes the types string last: `62 'E' 'B'` (in search order) then the map's 0xff break.
    let types_at = valid.len() - 4;
    assert_eq!(valid[types_at], 0x62);

    let truncated = &valid[..valid.len() - 5];
    assert!(persist::decode(truncated).is_err(), "truncated");
    assert!(
        persist::decode(b"FP3\x00\x01\x02\x03\x04\x05").is_err(),
        "FP3 print"
    );
    assert!(persist::decode(b"").is_err(), "empty");

    let mut far = synthetic();
    far.minutiae[0].position.x = 10_001;
    assert!(
        persist::decode(&persist::encode(&far)).is_err(),
        "x of 10,001"
    );
    let mut far = synthetic();
    far.minutiae[1].position.y = -10_001;
    assert!(
        persist::decode(&persist::encode(&far)).is_err(),
        "y of -10,001"
    );

    let mut turned = synthetic();
    turned.minutiae[0].direction = 7.0;
    assert!(
        persist::decode(&persist::encode(&turned)).is_err(),
        "direction 7.0"
    );
    turned.minutiae[0].direction = -0.5;
    assert!(
        persist::decode(&persist::encode(&turned)).is_err(),
        "direction -0.5"
    );
    turned.minutiae[0].direction = f32::NAN;
    assert!(
        persist::decode(&persist::encode(&turned)).is_err(),
        "direction NaN"
    );

    let mut unknown = valid.clone();
    unknown[types_at + 1] = b'X';
    assert!(persist::decode(&unknown).is_err(), "type 'X'");

    let mut short = valid[..types_at].to_vec();
    short.extend_from_slice(&[0x61, b'E', 0xff]);
    assert!(
        persist::decode(&short).is_err(),
        "types shorter than the arrays"
    );
}

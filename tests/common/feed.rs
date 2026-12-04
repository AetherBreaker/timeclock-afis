//! Java's debug feed as the recorder saves it: a zip with one entry per logged key, named `NNNN-key.ext` and in the
//! order Java logged them. Matcher feeds repeat `pairing` and `score` once per root.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use ciborium::Value;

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

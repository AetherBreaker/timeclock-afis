mod common;

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::feed::{self, Feed};
use timeclock_afis::geometry::Point;
use timeclock_afis::matcher::{self, Probe};
use timeclock_afis::template::{Features, Kind, Minutia, Searchable, persist};
use timeclock_afis::{Matcher, Template};

fn template_bytes(data: &Path, id: &str) -> Vec<u8> {
    let path = data.join("java/templates").join(format!("{id}.cbor"));
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn java_searchable(data: &Path, id: &str) -> Searchable {
    Searchable::new(persist::decode(&template_bytes(data, id)).unwrap())
}

/// The pairs with a recorded matcher feed, as `(probe, candidate)`.
fn sample(data: &Path) -> Vec<(String, String)> {
    let path = data.join("java/match-sample.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let pairs: Vec<(String, String)> = text
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (probe, candidate) = line.split_once('\t').expect("probe \\t candidate");
            (probe.to_owned(), candidate.to_owned())
        })
        .collect();
    assert!(!pairs.is_empty(), "match-sample.txt is empty");
    pairs
}

fn match_feed(data: &Path, probe: &str, candidate: &str) -> Feed {
    Feed::open(
        data.join("java/match-feeds")
            .join(format!("{probe}__{candidate}.zip")),
    )
}

/// Runs `check` on every item across all cores, returning the failure messages it gave, in no particular order.
fn parallel<T: Sync>(items: &[T], check: impl Fn(&T) -> Result<(), String> + Sync) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(at) else { break };
                    if let Err(failure) = check(item) {
                        failures.lock().unwrap().push(failure);
                    }
                }
            });
        }
    });
    failures.into_inner().unwrap()
}

/// Fails with the first few messages, after saying how many there were.
fn assert_none(failures: &[String], what: &str) {
    for failure in failures.iter().take(5) {
        eprintln!("{failure}");
    }
    assert!(failures.is_empty(), "{} {what} differ", failures.len());
}

#[test]
fn edge_hash_matches() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let mut probes: Vec<(String, String)> = Vec::new();
    for (probe, candidate) in sample(&data) {
        if !probes.iter().any(|(seen, _)| *seen == probe) {
            probes.push((probe, candidate));
        }
    }
    let failures = parallel(&probes, |(probe, candidate)| {
        let recorded = match_feed(&data, probe, candidate);
        let ours = feed::probe_hash_bits(&Probe::new(&java_searchable(&data, probe)));
        if ours == feed::edge_hash_bits(&recorded.value("edge-hash")) {
            Ok(())
        } else {
            Err(format!("edge-hash differs, probe {probe}"))
        }
    });
    println!("{} probes checked", probes.len());
    assert_none(&failures, "edge hashes");
}

#[test]
fn roots_pairings_scores_match() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let pairs = sample(&data);
    let roots_seen = AtomicUsize::new(0);
    let failures = parallel(&pairs, |(probe_id, candidate_id)| {
        let at = format!("pair {probe_id} / {candidate_id}");
        let recorded = match_feed(&data, probe_id, candidate_id);
        let probe = Probe::new(&java_searchable(&data, probe_id));
        let candidate = java_searchable(&data, candidate_id);

        let roots = matcher::roots(&probe, &candidate);
        if roots != feed::roots(&recorded.value("roots")) {
            return Err(format!("roots differ, {at}"));
        }
        roots_seen.fetch_add(roots.len(), Ordering::Relaxed);
        let pairings = recorded.values("pairing");
        let scores = recorded.values("score");
        if pairings.len() != roots.len() || scores.len() != roots.len() {
            return Err(format!(
                "{at}: feed has {} pairings, {} scores for {} roots",
                pairings.len(),
                scores.len(),
                roots.len()
            ));
        }
        for (index, &root) in roots.iter().enumerate() {
            let pairing = matcher::crawl(&probe, &candidate, root);
            if (pairing.root, pairing.tree.clone(), pairing.support.clone())
                != feed::pairing(&pairings[index])
            {
                return Err(format!("pairing differs, {at}, root {index}"));
            }
            let ours = feed::score_bits(&matcher::score(&probe, &candidate, &pairing));
            let java = feed::score_bits(&feed::score(&scores[index]));
            if let Some((field, _)) = ours.iter().zip(&java).find(|(a, b)| a != b) {
                return Err(format!(
                    "score field {} differs, {at}, root {index}",
                    field.0
                ));
            }
        }

        let (high, best) = matcher::best(&probe, &candidate);
        let best_match = best.map_or_else(|| "-1".to_owned(), |best| best.to_string());
        if best_match != recorded.text("best-match") {
            return Err(format!("best-match differs, {at}"));
        }
        let best_pairings = recorded.values("best-pairing");
        let best_scores = recorded.values("best-score");
        let Some(best) = best else {
            return if high.to_bits() == 0.0_f64.to_bits()
                && best_pairings.is_empty()
                && best_scores.is_empty()
            {
                Ok(())
            } else {
                Err(format!("no root, yet a score or best pairing, {at}"))
            };
        };
        let [best_pairing] = &best_pairings[..] else {
            return Err(format!("{at}: {} best pairings", best_pairings.len()));
        };
        let [best_score] = &best_scores[..] else {
            return Err(format!("{at}: {} best scores", best_scores.len()));
        };
        let pairing = matcher::crawl(&probe, &candidate, roots[best]);
        if (pairing.root, pairing.tree.clone(), pairing.support.clone())
            != feed::pairing(best_pairing)
        {
            return Err(format!("best-pairing differs, {at}"));
        }
        let detail = matcher::score(&probe, &candidate, &pairing);
        if feed::score_bits(&detail) != feed::score_bits(&feed::score(best_score)) {
            return Err(format!("best-score differs, {at}"));
        }
        if high.to_bits() != detail.shaped_score.to_bits() {
            return Err(format!("best() score is not the best pairing's, {at}"));
        }
        Ok(())
    });
    println!(
        "{} pairs, {} roots checked",
        pairs.len(),
        roots_seen.load(Ordering::Relaxed)
    );
    assert_none(&failures, "pairs");
}

#[test]
fn all_scores_bit_identical() {
    let Some(data) = common::data_dir() else {
        return;
    };
    let path = data.join("java/scores.tsv");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut names: Vec<&str> = Vec::new();
    let mut intern = |id| {
        *ids.entry(id).or_insert_with(|| {
            names.push(id);
            names.len() - 1
        })
    };
    // Per probe, its candidates and Java's score bits, in file order.
    let mut by_probe: Vec<(usize, Vec<(usize, u64)>)> = Vec::new();
    let mut rows = 0;
    for line in text.lines().filter(|line| !line.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [probe, candidate, bits] = fields[..] else {
            panic!("bad scores.tsv line")
        };
        let (probe, candidate) = (intern(probe), intern(candidate));
        let bits = u64::from_str_radix(bits, 16).expect("hex score bits");
        match by_probe.last_mut() {
            Some((last, row)) if *last == probe => row.push((candidate, bits)),
            _ => by_probe.push((probe, vec![(candidate, bits)])),
        }
        rows += 1;
    }

    let templates: Vec<Template> = names
        .iter()
        .map(|id| Template::from_bytes(&template_bytes(&data, id)).unwrap())
        .collect();
    let differing = AtomicUsize::new(0);
    let failures = parallel(&by_probe, |(probe, row)| {
        let matcher = Matcher::new(&templates[*probe]);
        let wrong = row
            .iter()
            .filter(|&&(candidate, bits)| matcher.score(&templates[candidate]).to_bits() != bits)
            .count();
        differing.fetch_add(wrong, Ordering::Relaxed);
        if wrong == 0 {
            Ok(())
        } else {
            Err(format!("probe {}: {wrong} scores differ", names[*probe]))
        }
    });
    let differing = differing.into_inner();
    println!("{rows} scores compared, {differing} differ");
    assert_eq!(
        differing,
        0,
        "{} probes with differing scores",
        failures.len()
    );
}

fn template(width: i32, height: i32, minutiae: Vec<Minutia>) -> Template {
    Template::from_bytes(&persist::encode(&Features {
        width,
        height,
        minutiae,
    }))
    .expect("a valid template")
}

#[test]
fn empty_templates_score_zero() {
    // Java's empty template: 1 × 1, no minutiae.
    let empty = template(1, 1, Vec::new());
    let lone = template(
        300,
        400,
        vec![Minutia {
            position: Point::new(50, 60),
            direction: 1.0,
            kind: Kind::Ending,
        }],
    );
    let scattered = template(
        300,
        400,
        (0..20)
            .map(|i| Minutia {
                position: Point::new(20 + i * 37 % 260, 20 + i * 53 % 360),
                direction: (i as f32 * 0.7) % 6.0,
                kind: if i % 3 == 0 {
                    Kind::Bifurcation
                } else {
                    Kind::Ending
                },
            })
            .collect(),
    );
    // A template that does match, so the zeros below are about emptiness.
    assert!(Matcher::new(&scattered).score(&scattered) > 0.0);
    for (name, a, b) in [
        ("empty / empty", &empty, &empty),
        ("empty / scattered", &empty, &scattered),
        ("scattered / empty", &scattered, &empty),
        ("lone / lone", &lone, &lone),
        ("lone / scattered", &lone, &scattered),
        ("scattered / lone", &scattered, &lone),
    ] {
        assert_eq!(
            Matcher::new(a).score(b).to_bits(),
            0.0_f64.to_bits(),
            "{name}"
        );
    }
    assert_eq!(
        Template::from_bytes(&empty.to_bytes()).unwrap().to_bytes(),
        empty.to_bytes()
    );
}

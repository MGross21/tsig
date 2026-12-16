//! Accuracy on real recordings. Needs audio in `songs/`; run with
//! `cargo test --release --test songs -- --ignored --nocapture`.

use std::path::Path;

use tsig::{
    analysis::{self, Key, TimeSignature},
    audio::Track,
};

const MIN_FELT_ACCURACY: f32 = 0.65;

struct Reference {
    signature: TimeSignature,
    key: Option<Key>,
    file: String,
}

fn corpus() -> Vec<Reference> {
    include_str!("songs.txt")
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut next = || fields.next().expect("<signature> <key> <file>");
            let signature = next().parse().expect("valid signature");
            let key = Some(next()).filter(|k| *k != "-").map(|k| k.parse().expect("valid key"));
            Reference { signature, key, file: next().trim().to_owned() }
        })
        .collect()
}

#[test]
#[ignore = "needs the local songs/ corpus"]
fn real_songs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("songs");
    let (mut total, mut exact, mut felt) = (0, 0, 0);
    let (mut keyed, mut key_score) = (0, 0.0);
    for Reference { signature: expected, key, file: name } in corpus() {
        let path = dir.join(&name);
        if !path.exists() {
            println!("{name:<32} missing");
            continue;
        }
        let track = Track::load(&path).expect("decodable");
        let verdict = analysis::verdict(&analysis::analyze(&track.mono, track.sample_rate));
        let got = verdict.as_ref().map(|v| v.signature);
        let hit = got == Some(expected);
        let felt_hit = got.is_some_and(|g| g.felt_eq(expected));
        total += 1;
        exact += usize::from(hit);
        felt += usize::from(felt_hit);
        let key_mark = match (key, verdict.as_ref().and_then(|v| v.key)) {
            (Some(want), Some(got)) => {
                keyed += 1;
                key_score += got.mirex_score(want);
                format!("  key {got} (want {want})")
            }
            (None, Some(got)) => format!("  key {got}"),
            _ => String::new(),
        };
        let mark = if hit {
            "✓"
        } else if felt_hit {
            "≈"
        } else {
            "✗"
        };
        let shown = verdict.map_or("?".into(), |v| {
            format!(
                "{:>5} {:>3.0}% {:>4.0} bpm",
                v.signature.to_string(),
                v.confidence * 100.0,
                v.bpm
            )
        });
        println!("{mark} {name:<32} want {:>5}  got {shown}{key_mark}", expected.to_string());
    }
    assert!(total > 0, "no songs found in {}", dir.display());
    let felt_accuracy = felt as f32 / total as f32;
    println!(
        "exact {exact}/{total}  felt {felt}/{total}  key (MIREX) {:.2}",
        key_score / keyed.max(1) as f32
    );
    assert!(felt_accuracy >= MIN_FELT_ACCURACY, "felt-meter accuracy {felt_accuracy:.2}");
}

use std::{path::PathBuf, time::Instant};

use color_eyre::Result;
use tsig::{analysis, audio::Track};

pub fn run(files: &[PathBuf], timeline: bool) -> Result<()> {
    for path in files {
        let track = Track::load(path)?;
        let started = Instant::now();
        let snapshots = analysis::analyze(&track.mono, track.sample_rate);
        let elapsed = started.elapsed().as_secs_f32();

        if timeline {
            for s in &snapshots {
                let runner_up = s
                    .ranking
                    .get(1)
                    .map(|(sig, p)| format!("{sig} {:>3.0}%", p * 100.0))
                    .unwrap_or_default();
                println!(
                    "{:>7.1}s  {:>5} {:>3.0}%  {:>6.1} bpm  span {}  | {runner_up}",
                    s.time,
                    s.signature.to_string(),
                    s.confidence * 100.0,
                    s.bpm,
                    s.span
                );
            }
        }

        match analysis::verdict(&snapshots) {
            Some(v) => println!(
                "{:<40} {:>5}  {:>3.0}%  {:>5.1} bpm  {:<10}  ({:.0}x real time)",
                track.name(),
                v.signature.to_string(),
                v.confidence * 100.0,
                v.bpm,
                v.key.map(|k| k.to_string()).unwrap_or_default(),
                track.duration() / elapsed.max(1e-6)
            ),
            None => println!("{:<40}     ?  no steady pulse found", track.name()),
        }
    }
    Ok(())
}

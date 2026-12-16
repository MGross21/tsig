//! End-to-end estimates on synthesised grooves with known meter, tempo and key.

use std::f32::consts::TAU;

use tsig::analysis::{self, Key, TimeSignature, Verdict, key::Mode};

const SAMPLE_RATE: u32 = 22_050;
const SECONDS: f32 = 40.0;

#[derive(Clone, Copy)]
enum Drum {
    Kick,
    Snare,
}

struct Groove {
    /// Notated beats per minute (dotted quarters for compound meters).
    bpm: f32,
    /// Notated beats per bar.
    beats: f32,
    hits: &'static [(f32, Drum)],
    /// Hi-hat spacing in notated beats.
    hat: f32,
}

/// I–vi–IV–V in C major, one chord per bar: (root, third, fifth) as MIDI notes.
const PROGRESSION: [[f32; 3]; 4] =
    [[60.0, 64.0, 67.0], [57.0, 60.0, 64.0], [53.0, 57.0, 60.0], [55.0, 59.0, 62.0]];

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

fn add(out: &mut [f32], at: f32, seconds: f32, mut voice: impl FnMut(f32) -> f32) {
    let start = (at * SAMPLE_RATE as f32) as usize;
    let len = (seconds * SAMPLE_RATE as f32) as usize;
    for (i, sample) in out.iter_mut().skip(start).take(len).enumerate() {
        *sample += voice(i as f32 / SAMPLE_RATE as f32);
    }
}

fn render(groove: &Groove) -> Vec<f32> {
    let mut out = vec![0.0f32; (SECONDS * SAMPLE_RATE as f32) as usize];
    let mut noise = Noise(0x9E37_79B9);
    let beat = 60.0 / groove.bpm;
    let bar = beat * groove.beats;

    for index in 0..(SECONDS / bar) as usize {
        let start = index as f32 * bar;
        let chord = PROGRESSION[index % PROGRESSION.len()];
        add(&mut out, start, bar, |t| {
            let env = (-t / 1.5).exp();
            let tones: f32 = chord.iter().map(|&m| (TAU * hz(m) * t).sin()).sum();
            env * (0.08 * tones + 0.2 * (TAU * hz(chord[0] - 24.0) * t).sin())
        });

        for &(at, drum) in groove.hits {
            let accent = if at == 0.0 { 1.0 } else { 0.7 };
            let mut phase = 0.0;
            match drum {
                Drum::Kick => add(&mut out, start + at * beat, 0.4, |t| {
                    phase += TAU * (50.0 + 90.0 * (-t / 0.03).exp()) / SAMPLE_RATE as f32;
                    accent * phase.sin() * (-t / 0.2).exp()
                }),
                Drum::Snare => add(&mut out, start + at * beat, 0.25, |t| {
                    accent
                        * (0.4 * noise.next() + 0.3 * (TAU * 190.0 * t).sin())
                        * (-t / 0.07).exp()
                }),
            }
        }

        let mut prev = 0.0;
        let per_beat = (1.0 / groove.hat).round() as usize;
        for step in 0..(groove.beats / groove.hat).round() as usize {
            let level = if step % per_beat == 0 { 0.045 } else { 0.025 };
            add(&mut out, start + step as f32 * groove.hat * beat, 0.06, |t| {
                let n = noise.next();
                let high = n - prev;
                prev = n;
                level * high * (-t / 0.015).exp()
            });
        }
    }
    out
}

fn estimate(groove: &Groove) -> Verdict {
    let audio = render(groove);
    analysis::verdict(&analysis::analyze(&audio, SAMPLE_RATE))
        .expect("a steady groove has a verdict")
}

fn check(groove: Groove, expected: TimeSignature) {
    let verdict = estimate(&groove);
    assert_eq!(verdict.signature, expected, "{verdict:?}");
    let error = (verdict.bpm / groove.bpm).log2().abs();
    assert!(error < 0.05, "tempo {} vs {}", verdict.bpm, groove.bpm);
}

use Drum::{Kick, Snare};

#[test]
fn common_time() {
    let hits = &[(0.0, Kick), (1.0, Snare), (2.0, Kick), (2.5, Kick), (3.0, Snare)];
    check(Groove { bpm: 112.0, beats: 4.0, hits, hat: 0.5 }, TimeSignature::COMMON);
}

#[test]
fn waltz() {
    check(
        Groove {
            bpm: 132.0,
            beats: 3.0,
            hits: &[(0.0, Kick), (1.0, Snare), (2.0, Snare)],
            hat: 0.5,
        },
        TimeSignature::WALTZ,
    );
}

#[test]
fn six_eight() {
    check(
        Groove { bpm: 66.0, beats: 2.0, hits: &[(0.0, Kick), (1.0, Snare)], hat: 1.0 / 3.0 },
        TimeSignature::SIX_EIGHT,
    );
}

#[test]
fn five_four() {
    check(
        Groove {
            bpm: 150.0,
            beats: 5.0,
            hits: &[(0.0, Kick), (1.0, Snare), (3.0, Kick), (4.0, Snare)],
            hat: 0.5,
        },
        TimeSignature::FIVE_FOUR,
    );
}

#[test]
fn seven_four() {
    check(
        Groove {
            bpm: 120.0,
            beats: 7.0,
            hits: &[(0.0, Kick), (2.0, Snare), (4.0, Kick), (6.0, Snare)],
            hat: 0.5,
        },
        TimeSignature::SEVEN_FOUR,
    );
}

#[test]
fn key_of_progression() {
    let verdict = estimate(&Groove {
        bpm: 100.0,
        beats: 4.0,
        hits: &[(0.0, Kick), (1.0, Snare), (2.0, Kick), (3.0, Snare)],
        hat: 0.5,
    });
    assert_eq!(verdict.key, Some(Key::new(0, Mode::Major)));
}

#[test]
fn snapshots_are_causal_and_ordered() {
    let audio =
        render(&Groove { bpm: 120.0, beats: 4.0, hits: &[(0.0, Kick), (1.0, Snare)], hat: 0.5 });
    let snapshots = analysis::analyze(&audio, SAMPLE_RATE);
    assert!(!snapshots.is_empty());
    assert!(snapshots.windows(2).all(|w| w[0].time < w[1].time));
    assert!(snapshots.iter().all(|s| s.beats.iter().all(|&b| b <= s.time + 1e-3)));
}

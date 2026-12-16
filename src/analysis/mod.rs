//! Causal time signature estimation.
//!
//! Audio → spectral flux / chroma ([`frontend`]) → pulse period ([`tempo`]) → beat grid ([`beats`])
//! → metrical template evidence ([`meter`]) → leaky Bayesian integration across windows.

mod beats;
mod frontend;
pub mod key;
pub mod meter;
mod stats;
mod tempo;

use frontend::{Frame, Frontend};
pub use key::Key;
pub use meter::TimeSignature;
use meter::{BeatGrid, Hypothesis};

const WINDOW_SECONDS: f32 = 20.0;
const HOP_SECONDS: f32 = 0.5;
const WARMUP_SECONDS: f32 = 5.0;
const MEMORY_SECONDS: f32 = 20.0;
const KEY_MEMORY_SECONDS: f32 = 45.0;
const NOVELTY_RADIUS_SECONDS: f32 = 0.15;
const MIN_BEATS: usize = 8;
/// Softens the posterior for display; the ranking is unaffected.
const CONFIDENCE_TEMPERATURE: f32 = 3.0;

/// What the estimator believes after hearing audio up to `time`.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub time: f32,
    pub signature: TimeSignature,
    pub confidence: f32,
    /// Posterior over every candidate meter, most likely first.
    pub ranking: Vec<(TimeSignature, f32)>,
    /// Tempo of the notated beat.
    pub bpm: f32,
    /// Tracked beat times in seconds within the window, ascending.
    pub beats: Vec<f32>,
    /// Seconds between tracked beats.
    pub beat_period: f32,
    /// Tracked beats per bar.
    pub span: usize,
    /// Most recent downbeat time in seconds.
    pub downbeat: f32,
    pub key: Option<Key>,
}

impl Snapshot {
    /// Position within the bar at `time`, extrapolated from the last downbeat, as `(beat, fraction)`.
    pub fn bar_position(&self, time: f32) -> (usize, f32) {
        let bar = self.beat_period * self.span as f32;
        let phase = (time - self.downbeat).rem_euclid(bar) / bar;
        let pulses = self.signature.beats as f32;
        let beat = (phase * pulses).floor();
        (beat as usize % self.signature.beats as usize, phase * pulses - beat)
    }

    /// Projected beat times covering `from..to`, flagged when they start a bar.
    pub fn grid(&self, from: f32, to: f32) -> impl Iterator<Item = (f32, bool)> + '_ {
        let period = self.beat_period;
        let first = ((from - self.downbeat) / period).floor() as i64;
        let last = ((to - self.downbeat) / period).ceil() as i64;
        (first..=last)
            .map(move |k| (self.downbeat + k as f32 * period, k.rem_euclid(self.span as i64) == 0))
    }
}

/// Streaming estimator: feed mono samples, collect snapshots.
pub struct Analyzer {
    frontend: Frontend,
    frames: Vec<Frame>,
    offset: usize,
    next_step: usize,
    hypotheses: Vec<Hypothesis>,
    evidence: Option<Vec<f32>>,
    period: Option<f32>,
    tonality: Option<[f32; 12]>,
}

impl Analyzer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            frontend: Frontend::new(sample_rate),
            frames: Vec::new(),
            offset: 0,
            next_step: 0,
            hypotheses: meter::hypotheses(),
            evidence: None,
            period: None,
            tonality: None,
        }
    }

    fn seconds(&self, frames: f32) -> f32 {
        frames / self.frontend.frame_rate()
    }

    fn frames(&self, seconds: f32) -> usize {
        (seconds * self.frontend.frame_rate()).round() as usize
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<Snapshot> {
        self.frontend.push(samples, &mut self.frames);
        if self.next_step == 0 {
            self.next_step = self.frames(WARMUP_SECONDS);
        }
        let mut out = Vec::new();
        while self.offset + self.frames.len() >= self.next_step {
            let end = self.next_step - self.offset;
            out.extend(self.step(end));
            self.next_step += self.frames(HOP_SECONDS);
        }
        let window = self.frames(WINDOW_SECONDS);
        if self.frames.len() > window * 2 {
            let excess = self.frames.len() - window;
            self.frames.drain(..excess);
            self.offset += excess;
        }
        out
    }

    fn step(&mut self, end: usize) -> Option<Snapshot> {
        let start = end.saturating_sub(self.frames(WINDOW_SECONDS));
        let window = &self.frames[start..end];
        let rate = self.frontend.frame_rate();
        let radius = self.frames(NOVELTY_RADIUS_SECONDS);

        let flux: Vec<f32> = window.iter().map(|f| f.flux).collect();
        let low: Vec<f32> = window.iter().map(|f| f.low).collect();
        let chroma: Vec<[f32; 12]> = window.iter().map(|f| f.chroma).collect();
        let key = self.update_key(&chroma);
        let onset = stats::novelty(&flux, radius);
        let low = stats::novelty(&low, radius);

        let pulse = tempo::estimate(&onset, rate, self.period)?;
        self.period = Some(pulse.period);
        let beats = beats::track(&onset, pulse.period);
        let grid =
            BeatGrid::new(&beats, &onset, &low, &chroma).filter(|g| g.beats() >= MIN_BEATS)?;
        let tracked_bpm = pulse.bpm(rate);

        let fits: Vec<_> = self.hypotheses.iter().map(|h| (h, meter::fit(h, &grid))).collect();
        let current: Vec<f32> = TimeSignature::ALL
            .iter()
            .map(|&sig| {
                fits.iter()
                    .filter(|(h, _)| h.signature == sig)
                    .map(|&(h, fit)| meter::evidence(h, fit, tracked_bpm))
                    .fold(f32::MIN / 4.0, f32::max)
            })
            .collect();

        let decay = (-HOP_SECONDS / MEMORY_SECONDS).exp();
        let evidence = match self.evidence.take() {
            Some(prev) => {
                prev.iter().zip(&current).map(|(p, c)| decay * p + (1.0 - decay) * c).collect()
            }
            None => current,
        };
        let posterior = softmax(
            &evidence
                .iter()
                .zip(TimeSignature::ALL)
                .map(|(e, sig)| (e + meter::log_prior(sig)) / CONFIDENCE_TEMPERATURE)
                .collect::<Vec<_>>(),
        );
        self.evidence = Some(evidence);

        let mut ranking: Vec<_> = TimeSignature::ALL.into_iter().zip(posterior).collect();
        ranking.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (signature, confidence) = ranking[0];
        let &(hypothesis, fit) =
            fits.iter().filter(|(h, _)| h.signature == signature).max_by(|a, b| {
                meter::level_evidence(a.0, a.1, tracked_bpm).total_cmp(&meter::level_evidence(
                    b.0,
                    b.1,
                    tracked_bpm,
                ))
            })?;

        let origin = self.offset + start;
        let to_seconds = |frame: usize| self.seconds((origin + frame) as f32);
        let bars = (beats.len().checked_sub(1 + fit.phase)?) / hypothesis.span;
        let downbeat_index = fit.phase + bars * hypothesis.span;
        let beat_period = self.seconds(pulse.period);

        Some(Snapshot {
            time: self.seconds((self.offset + end) as f32),
            signature,
            confidence,
            ranking,
            bpm: tracked_bpm * hypothesis.ratio,
            beats: beats.iter().map(|&b| to_seconds(b)).collect(),
            beat_period,
            span: hypothesis.span,
            downbeat: to_seconds(beats[downbeat_index]),
            key,
        })
    }

    fn update_key(&mut self, chroma: &[[f32; 12]]) -> Option<Key> {
        let mut profile = [0.0f32; 12];
        for frame in chroma {
            let total: f32 = frame.iter().sum();
            if total > 1e-9 {
                profile.iter_mut().zip(frame).for_each(|(p, x)| *p += x / total);
            }
        }
        let decay = (-HOP_SECONDS / KEY_MEMORY_SECONDS).exp();
        let tonality = match self.tonality {
            Some(prev) => std::array::from_fn(|i| decay * prev[i] + (1.0 - decay) * profile[i]),
            None => profile,
        };
        self.tonality = Some(tonality);
        key::estimate(&tonality).map(|(key, _)| key)
    }
}

fn signature_index(signature: TimeSignature) -> usize {
    TimeSignature::ALL
        .iter()
        .position(|&s| s == signature)
        .expect("hypotheses use known signatures")
}

fn softmax(xs: &[f32]) -> Vec<f32> {
    let max = xs.iter().copied().fold(f32::MIN, f32::max);
    let exp: Vec<f32> = xs.iter().map(|x| (x - max).exp()).collect();
    let total: f32 = exp.iter().sum();
    exp.iter().map(|e| e / total).collect()
}

/// Whole-track summary: the posterior averaged over every snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub signature: TimeSignature,
    pub confidence: f32,
    pub bpm: f32,
    pub key: Option<Key>,
}

pub fn verdict(snapshots: &[Snapshot]) -> Option<Verdict> {
    let mut totals = vec![0.0f32; TimeSignature::ALL.len()];
    for snapshot in snapshots {
        for &(sig, p) in &snapshot.ranking {
            totals[signature_index(sig)] += p / snapshots.len() as f32;
        }
    }
    let (index, &confidence) = totals.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let signature = TimeSignature::ALL[index];
    let mut tempos: Vec<f32> =
        snapshots.iter().filter(|s| s.signature == signature).map(|s| s.bpm).collect();
    tempos.sort_by(f32::total_cmp);
    let bpm = *tempos.get(tempos.len() / 2)?;
    let key = Key::all()
        .max_by_key(|&k| snapshots.iter().filter(|s| s.key == Some(k)).count())
        .filter(|&k| snapshots.iter().any(|s| s.key == Some(k)));
    Some(Verdict { signature, confidence, bpm, key })
}

/// Runs the streaming analyzer over a whole buffer.
pub fn analyze(mono: &[f32], sample_rate: u32) -> Vec<Snapshot> {
    let mut analyzer = Analyzer::new(sample_rate);
    mono.chunks(sample_rate as usize / 4).flat_map(|chunk| analyzer.push(chunk)).collect()
}

use std::fmt;

use super::stats::{mean, pearson};

/// Sub-beat resolution: divisible by 2, 3, 4 and 6 so both simple and compound grids land on bins.
pub const TICKS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimeSignature {
    pub beats: u8,
    pub unit: u8,
}

impl TimeSignature {
    pub const COMMON: Self = Self::new(4, 4);
    pub const WALTZ: Self = Self::new(3, 4);
    pub const SIX_EIGHT: Self = Self::new(6, 8);
    pub const TWELVE_EIGHT: Self = Self::new(12, 8);
    pub const FIVE_FOUR: Self = Self::new(5, 4);
    pub const SEVEN_FOUR: Self = Self::new(7, 4);

    pub const ALL: [Self; 6] = [
        Self::COMMON,
        Self::WALTZ,
        Self::SIX_EIGHT,
        Self::TWELVE_EIGHT,
        Self::FIVE_FOUR,
        Self::SEVEN_FOUR,
    ];

    pub const fn new(beats: u8, unit: u8) -> Self {
        Self { beats, unit }
    }

    pub fn is_compound(self) -> bool {
        self.unit == 8 && self.beats.is_multiple_of(3)
    }

    /// Felt beats per bar: dotted-quarter groups for compound meters.
    pub fn pulses(self) -> u8 {
        if self.is_compound() { self.beats / 3 } else { self.beats }
    }

    /// Beats per bar once 6/8 and 12/8 (or 2/4 and 4/4) are treated as the same felt meter.
    pub fn family(self) -> u8 {
        match self.pulses() {
            2 | 4 => 2,
            n => n,
        }
    }

    /// Same felt meter: equal beat grouping and the same simple/compound subdivision.
    pub fn felt_eq(self, other: Self) -> bool {
        self.family() == other.family() && self.is_compound() == other.is_compound()
    }

    fn prior(self) -> f32 {
        match (self.beats, self.unit) {
            (4, 4) => 1.0,
            (3, 4) => 0.4,
            (6, 8) => 0.3,
            (12, 8) => 0.12,
            _ => 0.06,
        }
    }
}

impl fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.beats, self.unit)
    }
}

impl std::str::FromStr for TimeSignature {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (beats, unit) = s.split_once('/').ok_or_else(|| format!("expected N/D, got {s:?}"))?;
        let parse = |x: &str| x.trim().parse::<u8>().map_err(|e| format!("{s:?}: {e}"));
        Ok(Self::new(parse(beats)?, parse(unit)?))
    }
}

/// One way the tracked pulse can sit inside a meter.
#[derive(Debug, Clone)]
pub struct Hypothesis {
    pub signature: TimeSignature,
    /// Tracked beats per bar.
    pub span: usize,
    /// Notated beats (the unit the tempo is quoted in) per tracked beat.
    pub ratio: f32,
    tempo_center: f32,
    /// Metrical weight of every tick in one bar (count of grid levels that coincide there).
    grid: Vec<f32>,
}

impl Hypothesis {
    fn new(
        signature: TimeSignature,
        span: usize,
        ratio: f32,
        tempo_center: f32,
        levels: &[usize],
    ) -> Self {
        let grid = (0..span * TICKS)
            .map(|tick| levels.iter().filter(|&&period| tick % period == 0).count() as f32)
            .collect();
        Self { signature, span, ratio, tempo_center, grid }
    }

    fn beat_template(&self) -> Vec<f32> {
        (0..self.span).map(|beat| self.grid[beat * TICKS]).collect()
    }

    fn tick_template(&self) -> Vec<f32> {
        (0..TICKS)
            .map(|tick| {
                mean(&(0..self.span).map(|beat| self.grid[beat * TICKS + tick]).collect::<Vec<_>>())
            })
            .collect()
    }

    fn tempo_log_prior(&self, tracked_bpm: f32) -> f32 {
        let octaves = (tracked_bpm * self.ratio / self.tempo_center).log2() / TEMPO_SPREAD_OCTAVES;
        -0.5 * octaves * octaves
    }
}

const TEMPO_SPREAD_OCTAVES: f32 = 0.6;

/// Every (meter, tracked level) pair considered. Grid levels are periods in ticks.
pub fn hypotheses() -> Vec<Hypothesis> {
    use TimeSignature as T;
    vec![
        Hypothesis::new(T::COMMON, 4, 1.0, 110.0, &[48, 24, 12, 6, 3]),
        Hypothesis::new(T::COMMON, 2, 2.0, 110.0, &[24, 12, 6, 3]),
        Hypothesis::new(T::COMMON, 8, 0.5, 110.0, &[96, 48, 24, 12, 6]),
        Hypothesis::new(T::WALTZ, 3, 1.0, 120.0, &[36, 12, 6, 3]),
        Hypothesis::new(T::WALTZ, 6, 0.5, 120.0, &[72, 24, 12, 6]),
        Hypothesis::new(T::SIX_EIGHT, 2, 1.0, 70.0, &[24, 12, 4, 2]),
        Hypothesis::new(T::SIX_EIGHT, 6, 1.0 / 3.0, 70.0, &[72, 36, 12, 6]),
        Hypothesis::new(T::TWELVE_EIGHT, 4, 1.0, 55.0, &[48, 24, 12, 4, 2]),
        Hypothesis::new(T::FIVE_FOUR, 5, 1.0, 130.0, &[60, 12, 6, 3]),
        Hypothesis::new(T::SEVEN_FOUR, 7, 1.0, 120.0, &[84, 12, 6, 3]),
    ]
}

/// Beat-synchronous view of one analysis window.
pub struct BeatGrid {
    /// Onset strength resampled to [`TICKS`] bins per beat interval, flattened.
    pub onset: Vec<f32>,
    /// Low-band onset strength at each beat.
    pub low: Vec<f32>,
    /// Harmonic change entering each beat (cosine distance of beat-averaged chroma).
    pub harmony: Vec<f32>,
    /// Mean rhythmic similarity along each diagonal of the beat similarity matrix, by lag.
    pub repetition: Vec<Option<f32>>,
}

const MAX_LAG: usize = 16;
const MIN_PAIRS: usize = 4;

impl BeatGrid {
    pub fn new(beats: &[usize], onset: &[f32], low: &[f32], chroma: &[[f32; 12]]) -> Option<Self> {
        if beats.len() < 2 {
            return None;
        }
        let intervals = beats.windows(2).map(|w| (w[0], w[1]));
        let mut ticks = Vec::with_capacity((beats.len() - 1) * TICKS);
        let mut lows = Vec::with_capacity(beats.len() - 1);
        let mut profiles = Vec::with_capacity(beats.len() - 1);

        for (start, end) in intervals {
            let width = (end - start) as f32 / TICKS as f32;
            for tick in 0..TICKS {
                ticks.push(pool(onset, start as f32 + tick as f32 * width, width));
            }
            lows.push(pool(low, start as f32, width));
            profiles.push(unit_chroma(&chroma[start..end]));
        }

        let harmony = std::iter::once(0.0)
            .chain(
                profiles
                    .windows(2)
                    .map(|w| 1.0 - w[0].iter().zip(&w[1]).map(|(a, b)| a * b).sum::<f32>()),
            )
            .collect();

        let rhythms: Vec<&[f32]> = ticks.chunks(TICKS).collect();
        let count = rhythms.len();
        let repetition = (0..=MAX_LAG)
            .map(|lag| {
                let pairs = count.saturating_sub(lag);
                (lag > 0 && pairs >= MIN_PAIRS).then(|| {
                    (0..pairs).map(|k| cosine(rhythms[k], rhythms[k + lag])).sum::<f32>()
                        / pairs as f32
                })
            })
            .collect();

        Some(Self { onset: ticks, low: lows, harmony, repetition })
    }

    pub fn beats(&self) -> usize {
        self.low.len()
    }

    fn accents(&self) -> impl Iterator<Item = f32> + '_ {
        self.onset.chunks(TICKS).map(|beat| beat[0])
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let norm = (dot(a, a) * dot(b, b)).sqrt();
    if norm > 1e-9 { dot(a, b) / norm } else { 0.0 }
}

impl BeatGrid {
    /// How much more the beat similarity repeats at one and two bars than at an average lag, in deviations.
    fn periodicity(&self, span: usize) -> f32 {
        let valid: Vec<f32> = self.repetition.iter().flatten().copied().collect();
        let at_bars: Vec<f32> = [span, span * 2]
            .iter()
            .filter_map(|&lag| self.repetition.get(lag).copied().flatten())
            .collect();
        if valid.len() < 3 || at_bars.is_empty() {
            return 0.0;
        }
        let spread = super::stats::std_dev(&valid).max(1e-3);
        ((mean(&at_bars) - mean(&valid)) / spread).clamp(-3.0, 3.0)
    }
}

fn pool(signal: &[f32], center: f32, width: f32) -> f32 {
    let lo = (center - width / 2.0).round().max(0.0) as usize;
    let hi = ((center + width / 2.0).round() as usize).clamp(lo + 1, signal.len());
    signal.get(lo..hi).map_or(0.0, |s| s.iter().copied().fold(0.0, f32::max))
}

fn unit_chroma(frames: &[[f32; 12]]) -> [f32; 12] {
    let mut sum = [0.0f32; 12];
    for frame in frames {
        sum.iter_mut().zip(frame).for_each(|(s, x)| *s += x.sqrt());
    }
    let floor = sum.iter().sum::<f32>() / 12.0;
    sum.iter_mut().for_each(|x| *x = (*x - floor).max(0.0));
    let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 {
        sum.iter_mut().for_each(|x| *x /= norm);
    }
    sum
}

const WEIGHT_SUBDIVISION: f32 = 0.6;
const WEIGHT_ACCENT: f32 = 0.25;
const WEIGHT_LOW: f32 = 0.35;
const WEIGHT_HARMONY: f32 = 0.5;
const WEIGHT_REPETITION: f32 = 0.7;

/// Fit of one hypothesis to one window.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub score: f32,
    /// Score without bar repetition, which cannot tell one bar from two.
    pub local: f32,
    /// Tracked-beat index (into the window's beats) of a downbeat.
    pub phase: usize,
}

/// Correlates the window's beat grid against a hypothesis at every bar phase.
pub fn fit(hypothesis: &Hypothesis, grid: &BeatGrid) -> Fit {
    let beats = grid.beats();
    let ticks = hypothesis.tick_template();
    let repetition = WEIGHT_REPETITION * grid.periodicity(hypothesis.span);
    let subdivision =
        pearson(grid.onset.iter().copied(), (0..grid.onset.len()).map(|i| ticks[i % TICKS]));

    let template = hypothesis.beat_template();
    let span = hypothesis.span;

    (0..span)
        .map(|phase| {
            let tiled: Vec<f32> = (0..beats).map(|k| template[(k + span - phase) % span]).collect();
            let bar = WEIGHT_ACCENT * pearson(grid.accents(), tiled.iter().copied())
                + WEIGHT_LOW * pearson(grid.low.iter().copied(), tiled.iter().copied())
                + WEIGHT_HARMONY * pearson(grid.harmony.iter().copied(), tiled.iter().copied());
            let local = WEIGHT_SUBDIVISION * subdivision + bar;
            Fit { score: local + repetition, local, phase }
        })
        .max_by(|a, b| a.score.total_cmp(&b.score))
        .expect("span is non-zero")
}

/// Log-evidence for a hypothesis in one window, including its tempo plausibility.
pub fn evidence(hypothesis: &Hypothesis, fit: Fit, tracked_bpm: f32) -> f32 {
    SHARPNESS * fit.score + hypothesis.tempo_log_prior(tracked_bpm)
}

/// How well a hypothesis explains the metrical level, used to choose among readings of one signature.
pub fn level_evidence(hypothesis: &Hypothesis, fit: Fit, tracked_bpm: f32) -> f32 {
    SHARPNESS * fit.local + hypothesis.tempo_log_prior(tracked_bpm)
}

const SHARPNESS: f32 = 12.0;

pub fn log_prior(signature: TimeSignature) -> f32 {
    signature.prior().ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_follow_metrical_hierarchy() {
        let all = hypotheses();
        let common = &all[0];
        assert_eq!(common.beat_template(), vec![5.0, 3.0, 4.0, 3.0]);
        let compound =
            all.iter().find(|h| h.signature == TimeSignature::SIX_EIGHT && h.span == 2).unwrap();
        assert_eq!(compound.tick_template()[4], 2.0);
        assert_eq!(compound.tick_template()[3], 0.0);
    }

    #[test]
    fn families_merge_duple_meters() {
        assert_eq!(TimeSignature::COMMON.family(), TimeSignature::SIX_EIGHT.family());
        assert_eq!(TimeSignature::TWELVE_EIGHT.family(), 2);
        assert_ne!(TimeSignature::WALTZ.family(), TimeSignature::SIX_EIGHT.family());
        assert_eq!(TimeSignature::SIX_EIGHT.pulses(), 2);
        assert!(TimeSignature::SIX_EIGHT.felt_eq(TimeSignature::TWELVE_EIGHT));
        assert!(!TimeSignature::SIX_EIGHT.felt_eq(TimeSignature::COMMON));
    }

    #[test]
    fn parses_and_displays() {
        let sig: TimeSignature = "6/8".parse().unwrap();
        assert_eq!(sig, TimeSignature::SIX_EIGHT);
        assert_eq!(sig.to_string(), "6/8");
        assert!("x".parse::<TimeSignature>().is_err());
    }

    #[test]
    fn waltz_accents_pick_triple_phase() {
        let beats: Vec<usize> = (0..25).map(|k| k * 50).collect();
        let mut onset = vec![0.0; 1250];
        let mut low = vec![0.0; 1250];
        for (k, &b) in beats.iter().enumerate() {
            onset[b] = if k % 3 == 1 { 1.0 } else { 0.5 };
            low[b] = if k % 3 == 1 { 1.0 } else { 0.0 };
        }
        let chroma = vec![[1.0; 12]; 1250];
        let grid = BeatGrid::new(&beats, &onset, &low, &chroma).unwrap();
        let all = hypotheses();
        let (hypothesis, best) = all
            .iter()
            .map(|h| (h, fit(h, &grid)))
            .max_by(|a, b| evidence(a.0, a.1, 120.0).total_cmp(&evidence(b.0, b.1, 120.0)))
            .unwrap();
        assert_eq!(hypothesis.signature, TimeSignature::WALTZ);
        assert_eq!(best.phase % 3, 1);
    }
}

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};

const FRAME_RATE: f32 = 100.0;
const WINDOW_SECONDS: f32 = 0.046;
const CHROMA_WINDOW_SCALE: usize = 4;
const CHROMA_STRIDE: usize = 4;
const COMPRESSION: f32 = 1000.0;
const FLUX_RANGE_HZ: (f32, f32) = (30.0, 10_000.0);
const LOW_CUTOFF_HZ: f32 = 160.0;
const CHROMA_RANGE_HZ: (f32, f32) = (100.0, 2_000.0);

/// Per-hop spectral features: total and low-band onset strength plus a pitch-class profile.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame {
    pub flux: f32,
    pub low: f32,
    pub chroma: [f32; 12],
}

struct Stft {
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex<f32>>,
}

impl Stft {
    fn new(size: usize, planner: &mut FftPlanner<f32>) -> Self {
        let norm = 4.0 / size as f32;
        let window = (0..size)
            .map(|i| norm * 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / size as f32).cos()))
            .collect();
        Self { window, fft: planner.plan_fft_forward(size), buffer: vec![Complex::default(); size] }
    }

    fn size(&self) -> usize {
        self.window.len()
    }

    /// Magnitude spectrum of the window centred on `center`.
    fn magnitudes(&mut self, samples: &[f32], center: usize) -> impl Iterator<Item = f32> + '_ {
        let start = center - self.size() / 2;
        let input = &samples[start..start + self.size()];
        for ((slot, &x), &w) in self.buffer.iter_mut().zip(input).zip(&self.window) {
            *slot = Complex::new(x * w, 0.0);
        }
        self.fft.process(&mut self.buffer);
        self.buffer[..=self.size() / 2].iter().map(|c| c.norm())
    }
}

/// Streaming frontend producing one [`Frame`] per hop: a short STFT for onsets, a long one for pitch.
pub struct Frontend {
    hop: usize,
    onset: Stft,
    pitch: Stft,
    pending: Vec<f32>,
    cursor: usize,
    frames: usize,
    prev: Vec<f32>,
    current: Vec<f32>,
    flux_bins: (usize, usize),
    low_end: usize,
    pitch_weights: Vec<Option<(u8, f32)>>,
    chroma: [f32; 12],
    frame_rate: f32,
}

impl Frontend {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let hop = (sr / FRAME_RATE).round().max(1.0) as usize;
        let size = ((sr * WINDOW_SECONDS) as usize).next_power_of_two();
        let bin_hz = sr / size as f32;
        let bin = |hz: f32| ((hz / bin_hz).round() as usize).clamp(1, size / 2);

        let mut planner = FftPlanner::new();
        let pitch = Stft::new(size * CHROMA_WINDOW_SCALE, &mut planner);
        let pitch_bin_hz = sr / pitch.size() as f32;
        let pitch_weights = (0..=pitch.size() / 2)
            .map(|k| {
                let hz = k as f32 * pitch_bin_hz;
                (CHROMA_RANGE_HZ.0..=CHROMA_RANGE_HZ.1).contains(&hz).then(|| {
                    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
                    let nearest = midi.round();
                    let weight = (std::f32::consts::PI * (midi - nearest)).cos().powi(2);
                    ((nearest as i32).rem_euclid(12) as u8, weight)
                })
            })
            .collect();

        let pad = pitch.size() / 2;
        Self {
            hop,
            onset: Stft::new(size, &mut planner),
            pitch,
            pending: vec![0.0; pad],
            cursor: pad,
            frames: 0,
            prev: vec![0.0; size / 2 + 1],
            current: vec![0.0; size / 2 + 1],
            flux_bins: (bin(FLUX_RANGE_HZ.0), bin(FLUX_RANGE_HZ.1)),
            low_end: bin(LOW_CUTOFF_HZ),
            pitch_weights,
            chroma: [0.0; 12],
            frame_rate: sr / hop as f32,
        }
    }

    pub fn frame_rate(&self) -> f32 {
        self.frame_rate
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<Frame>) {
        self.pending.extend_from_slice(samples);
        let reach = self.pitch.size() / 2;
        while self.pending.len() >= self.cursor + reach {
            out.push(self.analyze());
            self.cursor += self.hop;
        }
        let keep_from = self.cursor - reach;
        if keep_from > reach * 4 {
            self.pending.drain(..keep_from);
            self.cursor -= keep_from;
        }
    }

    fn analyze(&mut self) -> Frame {
        for (value, magnitude) in
            self.current.iter_mut().zip(self.onset.magnitudes(&self.pending, self.cursor))
        {
            *value = (1.0 + COMPRESSION * magnitude).ln();
        }

        let (lo, hi) = self.flux_bins;
        let mut flux = 0.0;
        let mut low = 0.0;
        for k in lo..hi {
            let reference = self.prev[k - 1].max(self.prev[k]).max(self.prev[k + 1]);
            let rise = (self.current[k] - reference).max(0.0);
            flux += rise;
            if k < self.low_end {
                low += rise;
            }
        }
        std::mem::swap(&mut self.prev, &mut self.current);

        if self.frames.is_multiple_of(CHROMA_STRIDE) {
            let mut chroma = [0.0f32; 12];
            for (magnitude, weight) in
                self.pitch.magnitudes(&self.pending, self.cursor).zip(&self.pitch_weights)
            {
                if let Some((pc, w)) = weight {
                    chroma[usize::from(*pc)] += w * magnitude;
                }
            }
            self.chroma = chroma;
        }
        self.frames += 1;

        Frame { flux, low, chroma: self.chroma }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hop_matches_frame_rate() {
        let frontend = Frontend::new(44_100);
        assert_eq!(frontend.hop, 441);
        assert!((frontend.frame_rate() - 100.0).abs() < 1e-3);
    }

    #[test]
    fn streaming_is_chunk_size_invariant() {
        let signal: Vec<f32> = (0..20_000).map(|i| ((i * 7919) % 97) as f32 / 97.0 - 0.5).collect();
        let run = |chunk: usize| {
            let mut frontend = Frontend::new(22_050);
            let mut frames = Vec::new();
            signal.chunks(chunk).for_each(|c| frontend.push(c, &mut frames));
            frames.iter().map(|f| f.flux).collect::<Vec<_>>()
        };
        assert_eq!(run(64), run(5_000));
    }

    #[test]
    fn onset_produces_flux_spike() {
        let sr = 22_050;
        let mut signal = vec![0.0f32; sr];
        for (i, s) in signal[sr / 2..].iter_mut().enumerate() {
            *s = (i as f32 * 0.3).sin() * 0.5;
        }
        let mut frontend = Frontend::new(sr as u32);
        let mut frames = Vec::new();
        frontend.push(&signal, &mut frames);
        let peak = frames
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.flux.total_cmp(&b.1.flux))
            .map(|(i, _)| i as f32 / frontend.frame_rate())
            .unwrap();
        assert!((peak - 0.5).abs() < 0.04, "peak at {peak}s");
    }
}

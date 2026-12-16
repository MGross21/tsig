use super::stats::parabolic_peak;

const MIN_BPM: f32 = 40.0;
const MAX_BPM: f32 = 240.0;
const PRIOR_BPM: f32 = 120.0;
const PRIOR_OCTAVES: f32 = 1.0;
const CONTINUITY_GAIN: f32 = 1.0;
const CONTINUITY_OCTAVES: f32 = 0.08;

/// Dominant pulse period of an onset novelty curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pulse {
    /// Period in frames, sub-frame precise.
    pub period: f32,
    /// Normalised autocorrelation at the period, in `0..=1`.
    pub strength: f32,
}

impl Pulse {
    pub fn bpm(&self, frame_rate: f32) -> f32 {
        60.0 * frame_rate / self.period
    }
}

/// Autocorrelation tempo estimate weighted by a log-Gaussian perceptual prior,
/// and boosted near `previous` (a period in frames) to keep the metrical level stable.
pub fn estimate(novelty: &[f32], frame_rate: f32, previous: Option<f32>) -> Option<Pulse> {
    let min_lag = (60.0 * frame_rate / MAX_BPM).floor() as usize;
    let max_lag = (60.0 * frame_rate / MIN_BPM).ceil() as usize;
    if novelty.len() < max_lag * 2 {
        return None;
    }

    let energy: f32 = novelty.iter().map(|x| x * x).sum::<f32>() / novelty.len() as f32;
    if energy <= 1e-9 {
        return None;
    }
    let acf: Vec<f32> = (0..=max_lag + 1)
        .map(|lag| {
            let n = novelty.len() - lag;
            let sum: f32 = novelty[..n].iter().zip(&novelty[lag..]).map(|(a, b)| a * b).sum();
            sum / (n as f32 * energy)
        })
        .collect();

    let prior_lag = 60.0 * frame_rate / PRIOR_BPM;
    let weighted: Vec<f32> = acf
        .iter()
        .enumerate()
        .map(|(lag, &r)| {
            if lag < min_lag || lag > max_lag {
                return f32::MIN;
            }
            let octaves = (lag as f32 / prior_lag).log2() / PRIOR_OCTAVES;
            let continuity = previous.map_or(1.0, |prev| {
                let drift = (lag as f32 / prev).log2() / CONTINUITY_OCTAVES;
                1.0 + CONTINUITY_GAIN * (-0.5 * drift * drift).exp()
            });
            r * (-0.5 * octaves * octaves).exp() * continuity
        })
        .collect();

    let best = (min_lag..=max_lag).max_by(|&a, &b| weighted[a].total_cmp(&weighted[b]))?;
    if acf[best] <= 0.0 {
        return None;
    }
    let period =
        if best > min_lag && best < max_lag { parabolic_peak(&acf, best) } else { best as f32 };
    Some(Pulse { period, strength: acf[best].clamp(0.0, 1.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(period: f32, frames: usize) -> Vec<f32> {
        let mut env = vec![0.0; frames];
        let mut t = 0.0;
        while (t as usize) < frames {
            env[t as usize] = 1.0;
            t += period;
        }
        env
    }

    #[test]
    fn recovers_click_tempo() {
        for bpm in [72.0, 100.0, 128.0, 150.0] {
            let pulse = estimate(&clicks(6000.0 / bpm, 1500), 100.0, None).unwrap();
            assert!((pulse.bpm(100.0) - bpm).abs() < 2.0, "{bpm} -> {}", pulse.bpm(100.0));
        }
    }

    #[test]
    fn continuity_resolves_octave_ambiguity() {
        let mut env = clicks(30.0, 1500);
        env.iter_mut().step_by(60).for_each(|x| *x = 1.4);
        let slow = estimate(&env, 100.0, Some(60.0)).unwrap();
        let fast = estimate(&env, 100.0, Some(30.0)).unwrap();
        assert!((slow.period - 60.0).abs() < 1.0, "{slow:?}");
        assert!((fast.period - 30.0).abs() < 1.0, "{fast:?}");
    }

    #[test]
    fn silence_has_no_pulse() {
        assert_eq!(estimate(&[0.0; 1500], 100.0, None), None);
    }

    #[test]
    fn short_input_has_no_pulse() {
        assert_eq!(estimate(&clicks(50.0, 100), 100.0, None), None);
    }
}

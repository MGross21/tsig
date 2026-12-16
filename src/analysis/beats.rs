const TIGHTNESS: f32 = 100.0;

/// Ellis-style dynamic-programming beat tracker over a novelty curve.
///
/// Returns beat positions as frame indices, ascending.
pub fn track(novelty: &[f32], period: f32) -> Vec<usize> {
    let n = novelty.len();
    if n == 0 || period < 2.0 {
        return Vec::new();
    }
    let (near, far) = ((period * 0.5).round() as usize, (period * 2.0).round() as usize);

    let mut score = vec![0.0f32; n];
    let mut back: Vec<Option<usize>> = vec![None; n];
    for t in 0..n {
        let best = (t.saturating_sub(far)..t.saturating_sub(near).min(t))
            .map(|prev| {
                let ratio = (t - prev) as f32 / period;
                (prev, score[prev] - TIGHTNESS * ratio.ln().powi(2))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        score[t] = novelty[t];
        if let Some((prev, value)) = best.filter(|&(_, v)| v > 0.0) {
            score[t] += value;
            back[t] = Some(prev);
        }
    }

    let tail = n.saturating_sub(period.ceil() as usize);
    let Some(mut t) = (tail..n).max_by(|&a, &b| score[a].total_cmp(&score[b])) else {
        return Vec::new();
    };
    let mut beats = vec![t];
    while let Some(prev) = back[t] {
        beats.push(prev);
        t = prev;
    }
    beats.reverse();
    beats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_onto_clicks_with_phase() {
        let mut env = vec![0.0; 1000];
        (13..1000).step_by(50).for_each(|i| env[i] = 1.0);
        let beats = track(&env, 50.0);
        assert!(beats.len() >= 18);
        assert!(beats.iter().all(|b| (b - 13) % 50 == 0), "{beats:?}");
    }

    #[test]
    fn bridges_missing_onsets() {
        let mut env = vec![0.0; 1000];
        (0..1000).step_by(50).filter(|i| i % 200 != 100).for_each(|i| env[i] = 1.0);
        let beats = track(&env, 50.0);
        assert!(beats.windows(2).all(|w| (w[1] - w[0]).abs_diff(50) <= 2), "{beats:?}");
    }

    #[test]
    fn empty_input() {
        assert!(track(&[], 50.0).is_empty());
    }
}

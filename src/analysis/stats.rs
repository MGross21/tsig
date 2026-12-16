pub fn mean(xs: &[f32]) -> f32 {
    if xs.is_empty() { 0.0 } else { xs.iter().sum::<f32>() / xs.len() as f32 }
}

pub fn std_dev(xs: &[f32]) -> f32 {
    let m = mean(xs);
    (xs.iter().map(|x| (x - m).powi(2)).sum::<f32>() / xs.len().max(1) as f32).sqrt()
}

/// Pearson correlation; 0 when either side is constant.
pub fn pearson(a: impl IntoIterator<Item = f32>, b: impl IntoIterator<Item = f32>) -> f32 {
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (x, y) in a.into_iter().zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        n += 1.0;
        sa += x;
        sb += y;
        saa += x * x;
        sbb += y * y;
        sab += x * y;
    }
    let cov = sab - sa * sb / n;
    let var = (saa - sa * sa / n) * (sbb - sb * sb / n);
    if n < 2.0 || var <= 1e-12 { 0.0 } else { (cov / var.sqrt()) as f32 }
}

/// Subtracts a centered moving average and half-wave rectifies, then scales to unit deviation.
pub fn novelty(env: &[f32], radius: usize) -> Vec<f32> {
    let n = env.len();
    let mut prefix = vec![0.0f64; n + 1];
    for (i, &x) in env.iter().enumerate() {
        prefix[i + 1] = prefix[i] + f64::from(x);
    }
    let mut out: Vec<f32> = (0..n)
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(radius), (i + radius + 1).min(n));
            let local = (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
            (env[i] - local as f32).max(0.0)
        })
        .collect();
    let sd = std_dev(&out);
    if sd > 1e-9 {
        out.iter_mut().for_each(|x| *x /= sd);
    }
    out
}

/// Refines a discrete peak at `i` by fitting a parabola through its neighbours.
pub fn parabolic_peak(ys: &[f32], i: usize) -> f32 {
    if i == 0 || i + 1 >= ys.len() {
        return i as f32;
    }
    let (a, b, c) = (ys[i - 1], ys[i], ys[i + 1]);
    let denom = a - 2.0 * b + c;
    if denom.abs() < 1e-12 { i as f32 } else { i as f32 + 0.5 * (a - c) / denom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pearson_bounds() {
        let a = [1.0, 2.0, 3.0, 4.0];
        assert!((pearson(a, a) - 1.0).abs() < 1e-6);
        assert!((pearson(a, a.map(|x| -x)) + 1.0).abs() < 1e-6);
        assert_eq!(pearson(a, [5.0; 4]), 0.0);
    }

    #[test]
    fn parabola_finds_true_vertex() {
        let ys: Vec<f32> = (0..10).map(|i| -(i as f32 - 4.3).powi(2)).collect();
        assert!((parabolic_peak(&ys, 4) - 4.3).abs() < 1e-4);
    }

    #[test]
    fn novelty_removes_offset() {
        let mut env = vec![10.0f32; 100];
        env[50] = 20.0;
        let nov = novelty(&env, 5);
        assert_eq!(nov.iter().position(|&x| x > 1.0), Some(50));
        assert!(nov[10] < 1e-6);
    }
}

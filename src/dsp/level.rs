use std::collections::VecDeque;

/// A processed region is raised by at most this much (12 dB) to match its source.
pub const MAX_GAIN: f64 = 4.0;
const CEILING: f64 = 0.99;

/// K-Means and Spectral Rotator set their own level. For the rest listed here,
/// the change in level is the effect.
pub fn matches_level(id: &str) -> bool {
    ![
        "wavesetKMeans",
        "spectralRotator",
        "fadeIn",
        "fadeOut",
        "tapeStop",
        "mute",
        "gate",
    ]
    .contains(&id)
}
pub fn rms(r: &[f32]) -> f64 {
    if r.is_empty() {
        return 0.0;
    }
    (r.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / r.len() as f64).sqrt()
}
/// Brings `out` to the RMS of `input`, then limits it.
pub fn gain_match(input: &[f32], out: &mut [f32], sr: u32) {
    let scale = (rms(input) / rms(out).max(1e-6)).min(MAX_GAIN);
    for x in out.iter_mut() {
        if scale.is_finite() && (scale - 1.0).abs() > 0.001 && scale > 0.0 {
            *x = (*x as f64 * scale) as f32;
        }
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    limit(out, sr);
}
/// Lookahead limiter: the gain falls and recovers smoothly around each peak.
/// Audio that stays within full scale is left alone.
pub fn limit(out: &mut [f32], sr: u32) {
    if out.iter().all(|x| x.abs() <= 1.0) {
        return;
    }
    let len = out.len();
    let reach = (sr as usize / 200).max(1);
    let need = |i: usize| (CEILING / (out[i] as f64).abs().max(1e-9)).min(1.0);
    let mut lowest = Vec::with_capacity(len);
    let mut window: VecDeque<(usize, f64)> = VecDeque::new();
    let mut next = 0;
    for i in 0..len {
        while next < len.min(i + reach + 1) {
            let g = need(next);
            while window.back().is_some_and(|b| b.1 >= g) {
                window.pop_back();
            }
            window.push_back((next, g));
            next += 1;
        }
        while window.front().is_some_and(|f| f.0 + reach < i) {
            window.pop_front();
        }
        lowest.push(window[0].1);
    }
    // Every value averaged here covers sample i, so the mean never exceeds what i needs.
    let mut sums = Vec::with_capacity(len + 1);
    sums.push(0.0);
    for g in &lowest {
        sums.push(sums[sums.len() - 1] + g);
    }
    for i in 0..len {
        let a = i.saturating_sub(reach);
        let b = len.min(i + reach + 1);
        let gain = (sums[b] - sums[a]) / (b - a) as f64;
        out[i] = (out[i] as f64 * gain) as f32;
    }
}

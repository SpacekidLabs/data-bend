use std::f64::consts::PI;

/// Sample rates the processors work at.
pub const RATES: std::ops::RangeInclusive<u32> = 8000..=384000;
/// Zero crossings of the sinc on each side.
const LOBES: f64 = 48.0;

/// Band-limited conversion between sample rates, with a Blackman-windowed sinc.
pub fn convert(r: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || r.is_empty() || from == 0 {
        return r.to_vec();
    }
    let ratio = from as f64 / to as f64;
    // Below the lower Nyquist by the width of the filter's slope.
    let cutoff = (1.0 / ratio).min(1.0) * 0.94;
    let reach = LOBES / cutoff;
    let len = (r.len() as f64 / ratio).round() as usize;
    (0..len)
        .map(|i| {
            let center = i as f64 * ratio;
            let first = (center - reach).ceil().max(0.0) as usize;
            let last = (center + reach).floor().min((r.len() - 1) as f64) as usize;
            let (mut sum, mut weights) = (0.0, 0.0);
            for (n, &x) in r.iter().enumerate().take(last + 1).skip(first) {
                let t = n as f64 - center;
                let phase = PI * cutoff * t;
                let sinc = if phase.abs() < 1e-9 {
                    1.0
                } else {
                    phase.sin() / phase
                };
                let w = PI * t / reach;
                let weight = sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos());
                sum += x as f64 * weight;
                weights += weight;
            }
            (sum / weights) as f32
        })
        .collect()
}
/// The rate a file is edited at: its own, or the nearest whole multiple or fraction
/// of it that the processors accept.
pub fn editing_rate(file: u32) -> u32 {
    if file < *RATES.start() {
        file * RATES.start().div_ceil(file.max(1))
    } else if file > *RATES.end() {
        file / file.div_ceil(*RATES.end())
    } else {
        file
    }
}

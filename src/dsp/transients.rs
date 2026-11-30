use super::*;
pub fn detect_transients(buffer: &[f32], sr: u32, threshold: f64) -> Vec<usize> {
    if buffer.len() < 2048 || sr == 0 {
        return vec![];
    }
    let sr = sr as f64;
    let frames = (buffer.len() - 512) / 256 + 1;
    let mut emphasized = vec![0.0f32; buffer.len()];
    emphasized[0] = buffer[0];
    for i in 1..buffer.len() {
        emphasized[i] = (buffer[i] as f64 - 0.97 * buffer[i - 1] as f64) as f32;
    }
    let mut bands = vec![];
    for (fc, bw, weight) in [
        (80.0f64, 160.0, 1.5),
        (800., 1600., 1.),
        (4000., 6000., 1.8),
        (12000., 8000., 1.2),
    ] {
        let w = 2.0 * PI * fc.min(sr * 0.45) / sr;
        let alpha = w.sin() * (std::f64::consts::LN_2 / 2.0 * (bw / fc) * (w / w.sin())).sinh();
        let mut b = Biquad::new(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha);
        let filtered: Vec<f32> = emphasized
            .iter()
            .map(|&x| b.tick(x as f64) as f32)
            .collect();
        let energy: Vec<f32> = (0..frames)
            .map(|f| {
                (filtered[f * 256..f * 256 + 512]
                    .iter()
                    .map(|&x| (x as f64).powi(2))
                    .sum::<f64>()
                    / 512.0)
                    .sqrt() as f32
            })
            .collect();
        bands.push((energy, weight));
    }
    let mut odf = vec![0.0f32; frames];
    for f in 1..frames {
        let mut flux = 0.0;
        for (e, w) in &bands {
            let d = e[f] as f64 - e[f - 1] as f64;
            if d > 0.0 {
                flux += d * w;
            }
        }
        odf[f] = flux as f32;
    }
    let half = ((0.3 * sr / 256.0 + 0.5).floor().max(5.0) as usize) / 2;
    let min_dist = (0.03 * sr).floor() as usize;
    let mut result = vec![];
    for f in 2..frames - 2 {
        let val = odf[f] as f64;
        if val < 0.0003
            || val < odf[f - 1] as f64
            || val < odf[f + 1] as f64
            || (f > 2 && val < odf[f - 2] as f64 * 0.95)
        {
            continue;
        }
        let mut window = odf[f.saturating_sub(half)..frames.min(f + half + 1)].to_vec();
        let mean = window.iter().map(|&x| x as f64).sum::<f64>() / window.len() as f64;
        window.sort_by(f32::total_cmp);
        let median = window[window.len() / 2] as f64;
        if val <= median.max(mean) * (1.0 + threshold * 20.0) + 0.0003 {
            continue;
        }
        let center = f * 256;
        let mut onset = center;
        let crossing = |i: usize| {
            (buffer[i] >= 0.0 && buffer[i - 1] < 0.0) || (buffer[i] < 0.0 && buffer[i - 1] >= 0.0)
        };
        for offset in 0..800.min((sr * 0.02).floor() as usize) {
            if center > offset && crossing(center - offset) {
                onset = center - offset;
                break;
            }
            let fw = center + offset;
            if fw < buffer.len() - 1 && crossing(fw) {
                onset = fw;
                break;
            }
        }
        if result.last().is_none_or(|&last| onset > last + min_dist) {
            result.push(onset);
        }
    }
    result
}
/// Turns the audio down between the transients found in the guide.
pub fn gate(sound: &Sound, sr: u32, ratio: f64) -> Sound {
    let mut env = vec![(1.0 - ratio) as f32; sound.len()];
    let decay = 0.05 * sr as f64;
    for t in detect_transients(&sound.guide(), sr, 0.05) {
        for i in 0..(decay.ceil() as usize).min(sound.len() - t) {
            env[t + i] =
                (env[t + i] as f64).max(1.0 - ratio + ratio * (1.0 - i as f64 / decay)) as f32;
        }
    }
    sound.map(|c| {
        c.iter()
            .zip(&env)
            .map(|(&x, &e)| (x as f64 * e as f64) as f32)
            .collect()
    })
}

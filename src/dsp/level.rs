use crate::sound::Sound;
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
    match_channels(&[input], &mut [out], sr);
}
/// The same for a whole sound. Linked channels share one gain, so their balance stays.
pub fn match_sound(input: &Sound, out: Sound, sr: u32, linked: bool) -> Sound {
    let mut channels = out.channels().to_vec();
    if linked {
        let input: Vec<&[f32]> = input.channels().iter().map(Vec::as_slice).collect();
        let mut out: Vec<&mut [f32]> = channels.iter_mut().map(Vec::as_mut_slice).collect();
        match_channels(&input, &mut out, sr);
    } else {
        for (input, out) in input.channels().iter().zip(&mut channels) {
            gain_match(input, out, sr);
        }
    }
    Sound::new(channels)
}
fn match_channels(input: &[&[f32]], out: &mut [&mut [f32]], sr: u32) {
    let power = |x: &[f32]| rms(x).powi(2);
    let source = input.iter().map(|x| power(x)).sum::<f64>().sqrt();
    let result = out.iter().map(|x| power(x)).sum::<f64>().sqrt();
    let scale = (source / result.max(1e-6)).min(MAX_GAIN);
    for x in out.iter_mut().flat_map(|c| c.iter_mut()) {
        if scale.is_finite() && (scale - 1.0).abs() > 0.001 && scale > 0.0 {
            *x = (*x as f64 * scale) as f32;
        }
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    limit_channels(out, sr);
}
/// What to play the dry sound at so it is as loud as the processed one, without clipping.
pub fn ab_gain(processed: &Sound, dry: &Sound) -> f32 {
    let level = |s: &Sound| {
        s.channels()
            .iter()
            .map(|c| rms(c).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    let (wet, source) = (level(processed), level(dry));
    let peak = dry.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    // Against silence there is nothing to match.
    if wet < 1e-4 || source < 1e-6 {
        return 1.0;
    }
    (wet / source).clamp(0.1, (1.0 / peak).max(1.0)) as f32
}
/// Lookahead limiter: the gain falls and recovers smoothly around each peak.
/// Audio that stays within full scale is left alone.
pub fn limit(out: &mut [f32], sr: u32) {
    limit_channels(&mut [out], sr);
}
fn limit_channels(out: &mut [&mut [f32]], sr: u32) {
    if out.iter().flat_map(|c| c.iter()).all(|x| x.abs() <= 1.0) {
        return;
    }
    let len = out.iter().map(|c| c.len()).max().unwrap_or(0);
    let reach = (sr as usize / 200).max(1);
    let need = |i: usize| {
        let peak = out
            .iter()
            .filter_map(|c| c.get(i))
            .fold(1e-9, |m: f64, x| m.max(x.abs() as f64));
        (CEILING / peak).min(1.0)
    };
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
        for x in out.iter_mut().filter_map(|c| c.get_mut(i)) {
            *x = (*x as f64 * gain) as f32;
        }
    }
}

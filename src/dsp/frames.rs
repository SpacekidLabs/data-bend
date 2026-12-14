//! Processors that change the spectrum frame by frame. Picked by ear on 2026-12-14
//! (NAPKIN "DATABEND · new processors").
use super::stft::{Bin, stft};
use super::{n, note_hz, s};
use serde_json::Value;
use std::f64::consts::PI;

fn size(p: &Value, default: usize) -> usize {
    s(p, "size").parse().unwrap_or(default)
}
/// A codec at an absurd bitrate: each frame keeps only its loudest bands, with coarse
/// levels and no top end. The bands are chosen on the guide, so linked channels agree.
pub fn codec_starve(r: &[f32], guide: &[f32], sr: f64, p: &Value) -> Vec<f32> {
    const BANDS: usize = 24;
    let size = size(p, 1024);
    let per = (size / 2) / BANDS;
    let keep = n(p, "keep") as usize;
    let levels = n(p, "levels").max(1.0);
    let top = (n(p, "bandwidth") * 1000.0 / (sr / size as f64)) as usize;
    stft(r, guide, size, |_, bins, g| {
        let mut loud: Vec<(f64, usize)> = (0..BANDS)
            .map(|b| {
                (
                    g[b * per..(b + 1) * per].iter().map(|v| v.norm_sqr()).sum(),
                    b,
                )
            })
            .collect();
        loud.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut kept = [false; BANDS];
        for (_, b) in loud.iter().take(keep) {
            kept[*b] = true;
        }
        let peak = bins.iter().map(|b| b.norm()).fold(0.0, f64::max);
        for (k, bin) in bins.iter_mut().enumerate() {
            let band = k / per;
            if peak <= 0.0 || band >= BANDS || !kept[band] || k > top {
                *bin = Bin::new(0.0, 0.0);
            } else {
                let level = (bin.norm() / peak * levels).round() / levels * peak;
                *bin = Bin::from_polar(level, bin.arg());
            }
        }
    })
}
/// Every partial is moved onto the nearest harmonic of the root.
pub fn harmonic_snap(r: &[f32], guide: &[f32], sr: f64, p: &Value) -> Vec<f32> {
    let size = size(p, 4096);
    let width = sr / size as f64;
    let root = note_hz(s(p, "root"), n(p, "octave"));
    let mix = n(p, "mix");
    stft(r, guide, size, |_, bins, _| {
        let mut level = vec![0.0f64; bins.len()];
        let mut loudest = vec![(0.0f64, 0.0f64); bins.len()];
        for k in 1..bins.len() {
            let harmonic = (k as f64 * width / root).round().max(1.0);
            let to = (harmonic * root / width).round() as usize;
            if to < level.len() {
                let m = bins[k].norm();
                level[to] += m;
                if m > loudest[to].0 {
                    loudest[to] = (m, bins[k].arg());
                }
            }
        }
        for k in 0..bins.len() {
            let snapped = Bin::from_polar(level[k], loudest[k].1);
            bins[k] = bins[k] * (1.0 - mix) + snapped * mix;
        }
    })
}
/// A chord of saw waves, shaped by the sound's spectrum: the sound plays the chord.
pub fn saw_vocoder(r: &[f32], sr: f64, p: &Value) -> Vec<f32> {
    let root = note_hz(s(p, "root"), n(p, "octave"));
    let chord: &[f64] = match s(p, "chord") {
        "major" => &[0.0, 4.0, 7.0],
        "minor" => &[0.0, 3.0, 7.0],
        "octaves" => &[0.0, 12.0, 24.0],
        _ => &[0.0, 7.0, 12.0],
    };
    let carrier: Vec<f32> = (0..r.len())
        .map(|i| {
            let t = i as f64 / sr;
            chord
                .iter()
                .map(|st| ((t * root * 2f64.powf(st / 12.0)).fract() * 2.0 - 1.0) * 0.3)
                .sum::<f64>() as f32
        })
        .collect();
    let reach = n(p, "smooth") as usize;
    let envelope = |bins: &[Bin]| -> Vec<f64> {
        let m: Vec<f64> = bins.iter().map(|b| b.norm()).collect();
        (0..m.len())
            .map(|k| {
                let (lo, hi) = (k.saturating_sub(reach), (k + reach).min(m.len() - 1));
                m[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64
            })
            .collect()
    };
    let wet = stft(&carrier, r, 1024, |_, c, a| {
        let (want, have) = (envelope(a), envelope(c));
        for k in 0..c.len() {
            c[k] *= want[k] / have[k].max(1e-9);
        }
    });
    let mix = n(p, "mix");
    r.iter()
        .zip(wet)
        .map(|(&d, w)| (d as f64 * (1.0 - mix) + w as f64 * mix) as f32)
        .collect()
}
/// The spectrogram as a picture: its log levels JPEG-compressed in 8 × 8 blocks of
/// frames and bins, then played back with the original phases.
pub fn jpeg_spectrogram(r: &[f32], guide: &[f32], p: &Value) -> Vec<f32> {
    const FLOOR: f64 = 1e-6;
    let size = size(p, 1024);
    let half = size / 2;
    let coarse = 50.0 / n(p, "quality").max(1.0);
    let mut image: Vec<Vec<f64>> = vec![];
    stft(r, guide, size, |_, bins, _| {
        image.push(
            bins[..half]
                .iter()
                .map(|b| (b.norm() + FLOOR).ln())
                .collect(),
        );
    });
    compress(&mut image, coarse);
    stft(r, guide, size, |frame, bins, _| {
        let Some(row) = image.get(frame) else { return };
        for k in 0..half {
            // Bins that were silent stay silent, whatever the blocks did to them.
            let m = if bins[k].norm() < FLOOR {
                0.0
            } else {
                (row[k].exp() - FLOOR).max(0.0)
            };
            bins[k] = Bin::from_polar(m, bins[k].arg());
        }
    })
}
fn dct(v: &[f64; 8], inverse: bool) -> [f64; 8] {
    let c = |u: usize| if u == 0 { 0.125f64.sqrt() } else { 0.5 };
    let mut o = [0.0; 8];
    for a in 0..8 {
        o[a] = (0..8)
            .map(|b| {
                let (i, u) = if inverse { (a, b) } else { (b, a) };
                c(u) * v[b] * ((2 * i + 1) as f64 * u as f64 * PI / 16.0).cos()
            })
            .sum();
    }
    o
}
fn compress(image: &mut [Vec<f64>], coarse: f64) {
    let (frames, bins) = (image.len(), image.first().map_or(0, Vec::len));
    for t in (0..frames.saturating_sub(8)).step_by(8) {
        for f in (0..bins.saturating_sub(8)).step_by(8) {
            let mut block = [[0.0; 8]; 8];
            for a in 0..8 {
                let row: [f64; 8] = std::array::from_fn(|b| image[t + a][f + b]);
                block[a] = dct(&row, false);
            }
            for b in 0..8 {
                let col = dct(&std::array::from_fn(|a| block[a][b]), false);
                for a in 0..8 {
                    let q = (1.5 + (a + b) as f64 * 1.2) * coarse;
                    block[a][b] = (col[a] / q).round() * q;
                }
            }
            for b in 0..8 {
                let col = dct(&std::array::from_fn(|a| block[a][b]), true);
                for a in 0..8 {
                    block[a][b] = col[a];
                }
            }
            for a in 0..8 {
                let row = dct(&block[a], true);
                image[t + a][f..f + 8].copy_from_slice(&row);
            }
        }
    }
}

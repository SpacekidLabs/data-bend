use super::{Random, n, s};
use rustfft::{FftPlanner, num_complex::Complex};
use serde_json::Value;
use std::f64::consts::PI;

pub type Bin = Complex<f64>;

/// Runs `change` on the spectrum of every frame, overlapping by three quarters, and puts
/// the sound back together. Changing nothing gives the input back. `change` gets the
/// frame's number, its bins from 0 Hz to Nyquist, and the same bins of the guide.
pub fn stft(
    r: &[f32],
    guide: &[f32],
    size: usize,
    mut change: impl FnMut(usize, &mut [Bin], &[Bin]),
) -> Vec<f32> {
    let hop = size / 4;
    let window: Vec<f64> = (0..size)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / size as f64).cos()).sqrt())
        .collect();
    let mut planner = FftPlanner::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let spectrum = |x: &[f32], start: isize| {
        let mut data: Vec<Bin> = (0..size)
            .map(|i| {
                let at = usize::try_from(start + i as isize).ok();
                let v = at.and_then(|at| x.get(at)).copied().unwrap_or(0.0);
                Bin::new(v as f64 * window[i], 0.0)
            })
            .collect();
        forward.process(&mut data);
        data
    };
    let half = size / 2;
    // Every sample is covered by four frames, at the ends too.
    let lead = (size - hop) as isize;
    let frames = (r.len() + size - hop).div_ceil(hop);
    let mut out = vec![0.0f64; r.len()];
    let mut weight = vec![0.0f64; r.len()];
    for frame in 0..frames {
        let start = (frame * hop) as isize - lead;
        let mut data = spectrum(r, start);
        if std::ptr::eq(r, guide) {
            let own = data[..=half].to_vec();
            change(frame, &mut data[..=half], &own);
        } else {
            change(frame, &mut data[..=half], &spectrum(guide, start)[..=half]);
        }
        // The upper half mirrors the lower one, so the result is real.
        data[0].im = 0.0;
        data[half].im = 0.0;
        for k in 1..half {
            data[size - k] = data[k].conj();
        }
        inverse.process(&mut data);
        for i in 0..size {
            if let Ok(at) = usize::try_from(start + i as isize)
                && at < out.len()
            {
                out[at] += data[i].re / size as f64 * window[i];
                weight[at] += window[i] * window[i];
            }
        }
    }
    out.iter()
        .zip(&weight)
        .map(|(x, w)| (x / w.max(1e-12)) as f32)
        .collect()
}
pub fn process(
    id: &str,
    r: &[f32],
    guide: &[f32],
    sr: f64,
    p: &Value,
    rng: &mut Random,
) -> Vec<f32> {
    let size = s(p, "size").parse().unwrap_or(2048);
    let hop = (size / 4) as f64;
    let wet = match id {
        "spectralSort" => {
            let group = n(p, "group") as usize;
            let up = s(p, "order") == "up";
            stft(r, guide, size, |_, bins, guide| {
                sort(bins, guide, group, up)
            })
        }
        "spectralFreeze" => {
            let hold = (n(p, "hold") / 1000.0 * sr / hop).round().max(1.0) as usize;
            let jitter = n(p, "jitter");
            let mut held = vec![Bin::new(0.0, 0.0); size / 2 + 1];
            let mut turns = vec![0.0; held.len()];
            let mut before = held.clone();
            // The first frame that is inside the sound, and so is the one before it.
            let first = 4;
            stft(r, guide, size, |frame, bins, guide| {
                if frame < first || (frame - first).is_multiple_of(hold) {
                    held.copy_from_slice(bins);
                    // How far each bin turned since the last frame, so a held tone keeps
                    // its pitch.
                    for (turn, (now, before)) in turns.iter_mut().zip(guide.iter().zip(&before)) {
                        *turn = (now * before.conj()).arg();
                    }
                } else {
                    for ((bin, held), turn) in bins.iter_mut().zip(&mut held).zip(&turns) {
                        let off = (rng.next() - 0.5) * 2.0 * PI * jitter;
                        *held *= Bin::from_polar(1.0, turn + off);
                        *bin = *held;
                    }
                }
                before.copy_from_slice(guide);
            })
        }
        "spectralBlur" => {
            let keep = (-2.0 * hop / (n(p, "time") / 1000.0 * sr).max(1e-9)).exp();
            let spread = n(p, "bins") as usize;
            let mut power = vec![0.0; size / 2 + 1];
            stft(r, guide, size, |_, bins, _| {
                let now: Vec<f64> = bins.iter().map(|b| b.norm_sqr()).collect();
                for (k, bin) in bins.iter_mut().enumerate() {
                    let around = &now[k.saturating_sub(spread)..(k + spread + 1).min(now.len())];
                    let wide = around.iter().sum::<f64>() / around.len() as f64;
                    power[k] = power[k] * keep + wide * (1.0 - keep);
                    let phase = rng.next() * 2.0 * PI;
                    if power[k] <= now[k] {
                        *bin *= (power[k] / now[k].max(1e-300)).sqrt();
                    } else {
                        // What the blur adds has no phase of its own.
                        *bin += Bin::from_polar((power[k] - now[k]).sqrt(), phase);
                    }
                }
            })
        }
        "spectralGate" => {
            let threshold = 10f64.powf(n(p, "threshold") / 20.0);
            let loud = s(p, "keep") == "loud";
            // Relative to the loudest bin of the whole region.
            let mut top = 0.0f64;
            stft(guide, guide, size, |_, bins, _| {
                top = bins.iter().fold(top, |m, b| m.max(b.norm()));
            });
            stft(r, guide, size, |_, bins, guide| {
                for (bin, g) in bins.iter_mut().zip(guide) {
                    if (g.norm() >= top * threshold) != loud {
                        *bin = Bin::new(0.0, 0.0);
                    }
                }
            })
        }
        "partialSwap" => {
            let count = n(p, "partials") as usize;
            let change = n(p, "change");
            let mut order: Vec<usize> = (0..count).collect();
            shuffle(&mut order, rng);
            stft(r, guide, size, |_, bins, guide| {
                if rng.next() < change {
                    shuffle(&mut order, rng);
                }
                swap(bins, guide, &order);
            })
        }
        _ => r.to_vec(),
    };
    let mix = n(p, "mix");
    r.iter()
        .zip(wet)
        .map(|(&dry, wet)| (dry as f64 * (1.0 - mix) + wet as f64 * mix) as f32)
        .collect()
}
fn shuffle(order: &mut [usize], rng: &mut Random) {
    for i in (1..order.len()).rev() {
        order.swap(i, rng.index(i + 1));
    }
}
/// Sorts the magnitudes within groups of neighbouring bins, as they rank in the guide.
/// The phases stay.
fn sort(bins: &mut [Bin], guide: &[Bin], group: usize, up: bool) {
    for start in (1..bins.len()).step_by(group.max(2)) {
        let range = start..(start + group.max(2)).min(bins.len());
        let mut rank: Vec<usize> = range.clone().collect();
        rank.sort_by(|a, b| guide[*a].norm_sqr().total_cmp(&guide[*b].norm_sqr()));
        if !up {
            rank.reverse();
        }
        let levels: Vec<f64> = rank.iter().map(|&k| bins[k].norm()).collect();
        for (k, level) in range.zip(levels) {
            let norm = bins[k].norm();
            let phase = if norm > 1e-12 {
                bins[k] / norm
            } else {
                Bin::new(1.0, 0.0)
            };
            bins[k] = phase * level;
        }
    }
}
/// Puts the strongest partials, counted from low to high, in each other's place.
fn swap(bins: &mut [Bin], guide: &[Bin], order: &[usize]) {
    let power = |k: usize| guide[k].norm_sqr();
    let mut peaks: Vec<usize> = (2..guide.len() - 2)
        .filter(|&k| {
            power(k) > power(k - 1)
                && power(k) >= power(k + 1)
                && power(k) > power(k - 2)
                && power(k) >= power(k + 2)
        })
        .collect();
    peaks.sort_by(|a, b| power(*b).total_cmp(&power(*a)));
    peaks.truncate(order.len());
    peaks.sort_unstable();
    let source = bins.to_vec();
    // A partial is its peak and what the window spreads around it, up to the next one.
    let reach = |i: usize| {
        let mut reach = 3;
        if i > 0 {
            reach = reach.min((peaks[i] - peaks[i - 1] - 1) / 2);
        }
        if i + 1 < peaks.len() {
            reach = reach.min((peaks[i + 1] - peaks[i] - 1) / 2);
        }
        reach.min(peaks[i]).min(source.len() - 1 - peaks[i])
    };
    for i in 0..peaks.len() {
        for k in peaks[i] - reach(i)..=peaks[i] + reach(i) {
            bins[k] = Bin::new(0.0, 0.0);
        }
    }
    let places: Vec<usize> = order.iter().copied().filter(|&o| o < peaks.len()).collect();
    for (from, &to) in places.iter().enumerate() {
        let width = reach(from).min(reach(to));
        for d in 0..=2 * width {
            bins[peaks[to] + d - width] += source[peaks[from] + d - width];
        }
    }
}

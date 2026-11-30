//! f64 arithmetic with f32 storage.
mod clustering;
mod destroy;
pub mod level;
pub mod rate;
pub mod stft;
mod transients;
mod wavelet;
mod waves;
use crate::sound::Sound;
pub use level::{gain_match, matches_level};
use serde_json::Value;
use std::f64::consts::PI;
pub use transients::{detect_transients, gate as transient_gate};

#[derive(Clone)]
pub struct Random(u32);
impl Random {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }
    /// For seeds that are close together, which `new` would start close together.
    pub fn scattered(seed: u32) -> Self {
        let mut x = seed;
        x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
        x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
        Self(x ^ (x >> 16))
    }
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / 4294967296.0
    }
    pub fn index(&mut self, n: usize) -> usize {
        (self.next() * n as f64).floor() as usize
    }
}
fn n(p: &Value, k: &str) -> f64 {
    p[k].as_f64().unwrap_or(0.0)
}
fn s<'a>(p: &'a Value, k: &str) -> &'a str {
    p[k].as_str().unwrap_or("")
}
fn sample(r: &[f32], i: usize) -> f64 {
    r.get(i).copied().unwrap_or(0.0) as f64
}
fn add(out: &mut f32, x: f64) {
    *out = (*out as f64 + x) as f32;
}
pub fn resample(r: &[f32], rate: f64) -> Vec<f32> {
    if r.is_empty() || !rate.is_finite() || rate <= 0.0 {
        return vec![];
    }
    (0..(r.len() as f64 / rate).floor() as usize)
        .map(|i| {
            let pos = i as f64 * rate;
            let a = (pos.floor() as usize).min(r.len() - 1);
            let b = (a + 1).min(r.len() - 1);
            let f = pos - a as f64;
            (r[a] as f64 * (1.0 - f) + r[b] as f64 * f) as f32
        })
        .collect()
}
pub fn process(id: &str, r: &[f32], sr: u32, p: &Value, seed: u32) -> Result<Vec<f32>, String> {
    channel(id, r, r, sr, p, seed)
}
/// Runs a processor on each channel. Linked channels share the random seed and the
/// slice points, and Spectral Rotator's level; independent ones share nothing.
pub fn process_sound(
    id: &str,
    sound: &Sound,
    sr: u32,
    p: &Value,
    seed: u32,
    linked: bool,
) -> Result<Sound, String> {
    let guide = sound.guide();
    let mut out = vec![];
    for (i, r) in sound.channels().iter().enumerate() {
        out.push(if linked {
            channel(id, r, &guide, sr, p, seed)?
        } else {
            channel(id, r, r, sr, p, seed ^ (i as u32).wrapping_mul(0x9e3779b9))?
        });
    }
    if id == "spectralRotator" && linked && sound.is_stereo() && !sound.is_empty() {
        let scale = spectral_scale(sound.channels().iter().map(Vec::as_slice));
        return Ok(sound.map(|r| spectral(r, scale)));
    }
    Ok(Sound::new(out))
}
fn channel(
    id: &str,
    r: &[f32],
    guide: &[f32],
    sr: u32,
    p: &Value,
    seed: u32,
) -> Result<Vec<f32>, String> {
    if !rate::RATES.contains(&sr) {
        return Err("Unsupported sample rate".into());
    }
    if r.iter().any(|x| !x.is_finite()) {
        return Err("Audio contains non-finite samples".into());
    }
    if let Some(def) = crate::catalog::all().iter().find(|x| x.id == id) {
        def.validate(p)?;
    }
    if r.is_empty() {
        return Ok(vec![]);
    }
    let mut rng = Random::new(seed);
    let out = raw(id, r, guide, sr as f64, p, &mut rng)?;
    if out.iter().any(|x| !x.is_finite()) {
        return Err("Processor produced non-finite audio".into());
    }
    Ok(out)
}
/// `guide` is where slice points are found; it is as long as `r`.
fn raw(
    id: &str,
    r: &[f32],
    guide: &[f32],
    sr: f64,
    p: &Value,
    rng: &mut Random,
) -> Result<Vec<f32>, String> {
    if id.starts_with("ws") {
        return Ok(waves::process(id, r, guide, p, rng));
    }
    if id.starts_with("wavelet") || ["scaleCorruptor", "entropyGlitch"].contains(&id) {
        return Ok(wavelet::process(id, r, p, rng));
    }
    let stft_based = [
        "spectralSort",
        "spectralFreeze",
        "spectralBlur",
        "spectralGate",
        "partialSwap",
    ];
    if stft_based.contains(&id) {
        return Ok(stft::process(id, r, guide, sr, p, rng));
    }
    if id == "wavesetKMeans" {
        return clustering::process(r, guide, sr, p, rng);
    }
    if id == "destroy" {
        return Ok(destroy::process(r, guide, sr, rng));
    }
    let l = r.len();
    let mut o = vec![0.0f32; l];
    match id {
        "reverse" => {
            o.copy_from_slice(r);
            o.reverse();
        }
        "bitcrush" => {
            let step = 0.5f64.powf(n(p, "bits") - 1.0);
            for i in 0..l {
                o[i] = (step * (r[i] as f64 / step + 0.5).floor()) as f32;
            }
        }
        "fold" => {
            for i in 0..l {
                let mut v = r[i] as f64 * n(p, "gain");
                for _ in 0..n(p, "folds") as usize {
                    v = (v.abs() - 1.0).abs();
                }
                o[i] = ((v * 2.0 - 1.0) / n(p, "gain")) as f32;
            }
        }
        "ring" => {
            for i in 0..l {
                let t = i as f64 / sr;
                let m = (2.0 * PI * n(p, "modRate") * t).sin() * n(p, "modDepth");
                let cf = n(p, "freq") * (1.0 + m * 0.5);
                o[i] = (r[i] as f64 * (2.0 * PI * cf * t).sin()) as f32;
            }
        }
        "warp" => {
            for i in 0..l {
                let x = r[i] as f64;
                let sign = if x == 0.0 { 0.0 } else { x.signum() };
                let v = sign * (1.0 - (-x.abs() * n(p, "warp")).exp());
                let w = (v * (1.0 + n(p, "warp") / 10.0)).tanh();
                o[i] = (x * (1.0 - n(p, "mix")) + w * n(p, "mix")) as f32;
            }
        }
        "cheby" => {
            for i in 0..l {
                let x = r[i] as f64;
                let (mut a, mut b) = (1.0, x);
                for _ in 1..n(p, "order") as usize {
                    let c = 2.0 * x * b - a;
                    a = b;
                    b = c;
                }
                o[i] = (x * (1.0 - n(p, "mix")) + b * n(p, "mix")) as f32;
            }
        }
        "comb" => {
            let d = (sr / n(p, "freq")).floor() as usize;
            for i in 0..l {
                let delayed = if i >= d { o[i - d] as f64 } else { 0.0 };
                let v = r[i] as f64 + n(p, "feedback") * delayed;
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + v * n(p, "mix")) as f32;
            }
        }
        "tapeStop" => {
            let stop = l.min((n(p, "duration") * sr).floor() as usize);
            for i in 0..stop {
                let t = i as f64 / stop as f64;
                let ix = (t.powf(n(p, "curve")) * (stop - 1) as f64).floor() as usize;
                o[i] = (r[ix] as f64 * (1.0 - t)) as f32;
            }
        }
        "melter" => {
            let mut fb = 0.0;
            for i in 0..l {
                if i % n(p, "chunkSize").max(1.0) as usize == 0 {
                    fb = 0.0;
                }
                fb = r[i] as f64 * 0.5 + fb * 0.5;
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + fb * n(p, "mix")) as f32;
            }
        }
        "shredder" => {
            let slice = (sr / n(p, "sliceDiv")).floor().max(1.0) as usize;
            for start in (0..l).step_by(slice) {
                let chance = rng.next() < n(p, "chance");
                let grain = (slice as f64 / n(p, "reps")).floor().max(1.0) as usize;
                let available = grain.min(l - start);
                for j in 0..slice.min(l - start) {
                    o[start + j] = r[start + if chance { j % available } else { j }];
                }
            }
        }
        "filter" => {
            let w0 = 2.0 * PI * n(p, "freq") / sr;
            let alpha = w0.sin() / (2.0 * n(p, "q"));
            let c = w0.cos();
            let (b0, b1, b2) = if n(p, "type") > 0.0 {
                ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0)
            } else {
                ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0)
            };
            let mut b = Biquad::new(b0, b1, b2, 1.0 + alpha, -2.0 * c, 1.0 - alpha);
            for i in 0..l {
                o[i] = b.tick(r[i] as f64) as f32;
            }
        }
        "phaser" => {
            let mut z = [0.0; 4];
            let mut fb = 0.0;
            for i in 0..l {
                let lfo = (2.0 * PI * n(p, "rate") * (i as f64 / sr)).sin();
                let d = 0.5 * (1.0 + lfo) * n(p, "depth");
                let mut y = r[i] as f64 + fb * n(p, "feedback");
                for z in &mut z {
                    *z = y * d + *z * (1.0 - d);
                    y = *z - y * d;
                }
                fb = y;
                o[i] = (r[i] as f64 * 0.5 + y * 0.5) as f32;
            }
        }
        "delay" => {
            let d = (sr * n(p, "time") / 1000.0).floor() as usize;
            let mut wet = r.to_vec();
            for i in 0..l {
                let v = if i >= d { wet[i - d] as f64 } else { 0.0 };
                add(&mut wet[i], v * n(p, "feedback"));
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + wet[i] as f64 * n(p, "mix")) as f32;
            }
        }
        "reverb" => {
            let mut buffers: Vec<_> = [1613.0, 2053.0, 2671.0, 3121.0]
                .iter()
                .map(|d| vec![0.0f32; (d * (sr / 44100.0)).floor().max(1.0) as usize])
                .collect();
            for i in 0..l {
                let mut sum = 0.0;
                for b in &mut buffers {
                    let ix = i % b.len();
                    let d = b[ix] as f64;
                    b[ix] = (r[i] as f64 + d * n(p, "roomSize")) as f32;
                    sum += d;
                }
                o[i] = (sum / 4.0) as f32;
            }
            for i in 0..l {
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + o[i] as f64 * n(p, "mix")) as f32;
            }
        }
        "muLaw" => {
            for i in 0..l {
                let x = r[i] as f64;
                let sg = if x < 0.0 { -1.0 } else { 1.0 };
                let mut y = (sg * ((1.0 + 255.0 * x.abs()).ln() / 256.0f64.ln()) * 127.0 + 128.0)
                    .floor()
                    .clamp(0.0, 255.0) as i32;
                if rng.next() < n(p, "noiseChance") {
                    y ^= n(p, "mask") as i32;
                }
                let d = (y as f64 - 128.0) / 127.0;
                let sg = if d < 0.0 { -1.0 } else { 1.0 };
                o[i] = (sg * ((256.0f64.powf(d.abs()) - 1.0) / 255.0)).clamp(-1.0, 1.0) as f32;
            }
        }
        "bytebeat" => {
            for i in 0..l {
                let x = r[i] as f64;
                let v = (x * 32767.0).floor() as i32;
                let t = i as i32;
                let shift = (n(p, "shift") as u32) % 32;
                let mut res = match s(p, "mode") {
                    "xor" => (v ^ (t >> shift)) & 0xffff,
                    "rhythm" => v.wrapping_mul((t >> shift) | (t >> 12)) & 0xffff,
                    "fractal" => ((v & t) | (v >> (shift % 8))) & 0xffff,
                    "mod" => v.wrapping_mul(t & 0xff) % 32768,
                    _ => v,
                };
                if res > 32767 {
                    res -= 65536;
                }
                if res < -32768 {
                    res += 65536;
                }
                o[i] = (x * (1.0 - n(p, "mix")) + res as f64 / 32767.0 * n(p, "mix")) as f32;
            }
        }
        "phaseScramble" => {
            let delays = [
                41., 73., 113., 173., 239., 311., 401., 503., 613., 727., 853., 997.,
            ];
            let mut bs: Vec<_> = (0..n(p, "stages") as usize)
                .map(|i| {
                    vec![
                        0.0f32;
                        (delays[i % 12] * n(p, "stretch") * sr / 44100.0)
                            .floor()
                            .max(1.0) as usize
                    ]
                })
                .collect();
            let g = n(p, "gain");
            for i in 0..l {
                let mut x = r[i] as f64;
                for b in &mut bs {
                    let ix = i % b.len();
                    let y = g * x + b[ix] as f64;
                    b[ix] = (x - g * y) as f32;
                    x = y;
                }
                o[i] = x as f32;
            }
        }
        "selfFm" => {
            let mut prev = 0.0;
            for i in 0..l {
                let m = if s(p, "derivative") == "yes" {
                    r[i] as f64 - if i > 0 { r[i - 1] as f64 } else { 0.0 }
                } else {
                    r[i] as f64
                };
                let ix = i as f64 + (m + prev * n(p, "feedback")) * n(p, "index") * 50.0;
                let val = if ix >= 0.0 && ix < (l - 1) as f64 {
                    let a = ix.floor() as usize;
                    let f = ix - a as f64;
                    r[a] as f64 * (1.0 - f) + r[a + 1] as f64 * f
                } else {
                    r[(ix.floor().max(0.0) as usize).min(l - 1)] as f64
                };
                o[i] = val as f32;
                prev = val;
            }
        }
        "chaosMap" => {
            for i in 0..l {
                let x = r[i] as f64;
                let mut v = (x + 1.0) * 0.4 + 0.1;
                for _ in 0..n(p, "iterations") as usize {
                    v = n(p, "r") * v * (1.0 - v);
                }
                let w = ((v - 0.5) * 2.5).clamp(-1.0, 1.0);
                o[i] = (x * (1.0 - n(p, "mix")) + w * n(p, "mix")) as f32;
            }
        }
        "karplus" => {
            let mut b = vec![0.0f32; (sr / n(p, "pitch")).floor().max(2.0) as usize];
            let mut prev = 0.0;
            for i in 0..l {
                let ix = i % b.len();
                let f = (b[ix] as f64 + prev) * 0.5;
                prev = f;
                let v = r[i] as f64 + f * n(p, "decay");
                b[ix] = v as f32;
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + v * n(p, "mix")) as f32;
            }
        }
        "shimmerDelay" => {
            let d = (n(p, "time") * sr / 1000.0).floor().max(1.0) as usize;
            let rate = 2.0f64.powf(n(p, "pitchShift") / 12.0);
            let mut b = vec![0.0f32; d * 2];
            let mut sweep = 0.0;
            for i in 0..l {
                let wi = i % b.len();
                let a = (wi as f64 - d as f64 - sweep)
                    .rem_euclid(b.len() as f64)
                    .floor() as usize;
                let off = (sweep + d as f64 / 2.0) % d as f64;
                let bb = (wi as f64 - d as f64 - off)
                    .rem_euclid(b.len() as f64)
                    .floor() as usize;
                let wa = (sweep - d as f64 / 2.0).abs() / (d as f64 / 2.0);
                let sig = b[a] as f64 * wa + b[bb] as f64 * (1.0 - wa);
                b[wi] = (r[i] as f64 + sig * n(p, "feedback")) as f32;
                sweep = (sweep + (1.0 - rate) + d as f64) % d as f64;
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + sig * n(p, "mix")) as f32;
            }
        }
        "formantFilter" => {
            let formants = match s(p, "vowel") {
                "E" => [(270., 1.), (2290., 0.25), (3010., 0.35)],
                "I" => [(270., 1.), (2290., 0.16), (3500., 0.4)],
                "O" => [(570., 1.), (840., 0.32), (2440., 0.25)],
                "U" => [(300., 1.), (870., 0.16), (2240., 0.28)],
                _ => [(730., 1.), (1090., 0.63), (2440., 0.5)],
            };
            let mut bs: Vec<_> = formants
                .iter()
                .map(|&(f, g)| {
                    let w = 2.0 * PI * f / sr;
                    let a = w.sin() / (2.0 * n(p, "resonance"));
                    (Biquad::new(a, 0.0, -a, 1.0 + a, -2.0 * w.cos(), 1.0 - a), g)
                })
                .collect();
            for i in 0..l {
                let sum = bs
                    .iter_mut()
                    .map(|(b, g)| b.tick(r[i] as f64) * *g)
                    .sum::<f64>()
                    * 0.4;
                o[i] = (r[i] as f64 * (1.0 - n(p, "mix")) + sum * n(p, "mix")) as f32;
            }
        }
        "smear" => {
            let w = n(p, "windowSize") as usize;
            let win = hann(w);
            let mut a = vec![0.0f32; l];
            let mut cs = vec![0.0f32; l];
            for pos in (0..l).step_by((w / 2).max(1)) {
                let b: Vec<f32> = (0..w)
                    .map(|i| (r[(pos + i).min(l - 1)] as f64 * win[i] as f64) as f32)
                    .collect();
                let mut bb = vec![0.0f32; w];
                let size = w / 8;
                for j in 0..8 {
                    let shift =
                        ((rng.next() - 0.5) * n(p, "jitter") * size as f64).floor() as isize;
                    for k in j * size..((j + 1) * size).min(w) {
                        let t = k as isize + shift;
                        if t >= 0 && t < w as isize {
                            add(&mut bb[t as usize], b[k] as f64 * 0.9);
                        }
                    }
                }
                for i in 0..w {
                    let ix = (pos + i).min(l - 1);
                    add(&mut a[ix], bb[i] as f64 * win[i] as f64);
                    add(&mut cs[ix], win[i] as f64 * win[i] as f64);
                }
            }
            for i in 0..l {
                o[i] = if cs[i] > 1e-6 {
                    (a[i] as f64 / cs[i] as f64) as f32
                } else {
                    r[i]
                };
                o[i] = (o[i] as f64 * n(p, "mix") + r[i] as f64 * (1.0 - n(p, "mix"))) as f32;
            }
        }
        "granStretch" | "granPitch" | "granFreeze" => return Ok(granular(id, r, sr, p, rng)),
        "spectralRotator" => return Ok(spectral(r, spectral_scale([r]))),
        "fadeIn" | "fadeOut" => {
            for i in 0..l {
                let mut t = i as f64 / l as f64;
                if id == "fadeOut" {
                    t = 1.0 - t;
                }
                o[i] = (r[i] as f64 * t * t) as f32;
            }
        }
        "mute" => {}
        "gate" => {
            for i in 0..l {
                o[i] = if r[i].abs() < 0.05 { 0.0 } else { r[i] };
            }
        }
        "stutter" => {
            let c = 64.max(l / 8);
            for i in 0..l {
                o[i] = r[i % c];
            }
        }
        "halfSpeed" => return Ok(resample(r, 0.5)),
        "doubleSpeed" => return Ok(resample(r, 2.0)),
        _ => return Err(format!("Unknown processor: {id}")),
    }
    Ok(o)
}
fn hann(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| (0.5 * (1.0 - (2.0 * PI * i as f64 / (len - 1).max(1) as f64).cos())) as f32)
        .collect()
}
fn granular(id: &str, r: &[f32], sr: f64, p: &Value, rng: &mut Random) -> Vec<f32> {
    let size = if id == "granFreeze" {
        "freezeSize"
    } else {
        "grainSize"
    };
    let grain = (n(p, size) / 1000.0 * sr).floor().max(2.0) as usize;
    let hop = (grain / 2).max(1);
    let stretch = n(p, "stretchFactor");
    let out_len = if id == "granStretch" {
        (r.len() as f64 * stretch).floor() as usize
    } else {
        r.len()
    };
    let mut out = vec![0.0f32; out_len];
    let win = hann(grain);
    let mut input = 0;
    for pos in (0..out_len).step_by(hop) {
        if id == "granFreeze" {
            if r.len() < grain {
                break;
            }
            let base = (grain as f64).min(r.len() as f64 / 2.0).floor();
            let jit = (grain as f64 * (n(p, "jitter") / 100.0)).floor();
            input = (base + (rng.next() - 0.5) * 2.0 * jit).floor().max(0.0) as usize;
            input = input.min(r.len() - grain);
        }
        for i in 0..grain.min(out_len - pos) {
            let val = if id == "granPitch" {
                let f = pos as f64 + i as f64 * 2.0f64.powf(n(p, "pitchShift") / 12.0);
                let a = f.floor() as usize;
                if a >= r.len() {
                    continue;
                }
                sample(r, a) + (sample(r, a + 1) - sample(r, a)) * (f - a as f64)
            } else {
                if input + i >= r.len() {
                    continue;
                }
                sample(r, input + i)
            };
            add(&mut out[pos + i], val * win[i] as f64);
        }
        if id == "granStretch" {
            input += (hop as f64 / stretch).floor() as usize;
        }
    }
    out
}
/// An inverse FFT of the odd mirror of the region.
fn rotate(r: &[f32]) -> Vec<rustfft::num_complex::Complex<f32>> {
    use rustfft::{FftPlanner, num_complex::Complex};
    let mut data: Vec<_> = r
        .iter()
        .chain(r[1..].iter().rev())
        .map(|&x| Complex::new(x, 0.0))
        .collect();
    let len = data.len() as f32;
    FftPlanner::new()
        .plan_fft_inverse(data.len())
        .process(&mut data);
    data.truncate(r.len());
    for x in &mut data {
        *x /= len;
    }
    data
}
/// Keeps the energy of the source. Linked channels use one scale for all of them.
fn spectral_scale<'a>(sources: impl IntoIterator<Item = &'a [f32]>) -> f32 {
    let (mut input, mut output) = (0.0f32, 0.0f32);
    for r in sources {
        input += r.iter().map(|x| x * x).sum::<f32>();
        output += rotate(r).iter().map(|x| x.norm_sqr()).sum::<f32>();
    }
    if output > 0.0 {
        (input / output).sqrt()
    } else {
        1.0
    }
}
fn spectral(r: &[f32], scale: f32) -> Vec<f32> {
    rotate(r)
        .iter()
        .map(|x| (x.re * scale).clamp(-1.0, 1.0))
        .collect()
}
#[derive(Clone)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}
impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [a1 / a0, a2 / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

//! Processors that place the sound in stereo, so they see both channels at once.
//! A mono sound stays mono: both sides are summed into it.
use super::{n, note, read, s};
use serde_json::Value;

pub const IDS: [&str; 2] = ["pingPong", "doppler"];

pub fn process(id: &str, channels: &[&[f32]], sr: f64, p: &Value) -> Vec<Vec<f32>> {
    let len = channels[0].len();
    let mono: Vec<f64> = (0..len)
        .map(|i| channels.iter().map(|c| c[i] as f64).sum::<f64>() / channels.len() as f64)
        .collect();
    let (left, right) = match id {
        "pingPong" => ping_pong(&mono, sr, p),
        _ => doppler(&mono, sr, p),
    };
    let (dry, wet) = match id {
        "pingPong" => (1.0 - n(p, "mix") * 0.375, n(p, "mix")),
        _ => (0.0, 1.0),
    };
    if channels.len() == 1 {
        return vec![
            (0..len)
                .map(|i| (channels[0][i] as f64 * dry + (left[i] + right[i]) * wet * 0.7) as f32)
                .collect(),
        ];
    }
    [left, right]
        .iter()
        .zip(channels)
        .map(|(side, own)| {
            (0..len)
                .map(|i| (own[i] as f64 * dry + side[i] * wet) as f32)
                .collect()
        })
        .collect()
}
/// Echoes only, the first on the left.
fn ping_pong(x: &[f64], sr: f64, p: &Value) -> (Vec<f64>, Vec<f64>) {
    let d = (note(s(p, "time")) * 60.0 / n(p, "bpm") * sr)
        .round()
        .max(1.0) as usize;
    let fb = n(p, "feedback");
    let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
    for i in 0..x.len() {
        let (from_r, from_l) = if i >= d {
            (r[i - d], l[i - d])
        } else {
            (0.0, 0.0)
        };
        l[i] = x[i] + from_r * fb;
        r[i] = from_l * fb;
    }
    for i in 0..x.len() {
        l[i] -= x[i];
    }
    (l, r)
}
/// The sound passes by at `speed`, closest (`distance`) halfway through.
fn doppler(x: &[f64], sr: f64, p: &Value) -> (Vec<f64>, Vec<f64>) {
    const SOUND: f64 = 343.0;
    let (speed, near) = (n(p, "speed"), n(p, "distance").max(0.1));
    let middle = x.len() as f64 / sr / 2.0;
    let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
    for i in 0..x.len() {
        let along = speed * (i as f64 / sr - middle);
        let far = (near * near + along * along).sqrt();
        let v = read(x, i as f64 - (far - near) / SOUND * sr) / (far / near).sqrt();
        let pan = (along / far + 1.0) / 2.0;
        l[i] = v * (1.0 - pan).sqrt();
        r[i] = v * pan.sqrt();
    }
    (l, r)
}

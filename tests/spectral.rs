use databend::dsp::{self, stft::stft};
use serde_json::{Value, json};

const SR: u32 = 48000;

fn tone(hz: f64, gain: f64, len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| (gain * (i as f64 * std::f64::consts::TAU * hz / SR as f64).sin()) as f32)
        .collect()
}
fn noise(gain: f64, len: usize) -> Vec<f32> {
    let mut rng = dsp::Random::new(11);
    (0..len)
        .map(|_| ((rng.next() * 2.0 - 1.0) * gain) as f32)
        .collect()
}
fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}
/// Level of one frequency.
fn level(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (i as f64 / x.len() as f64 * std::f64::consts::TAU).cos();
        let a = i as f64 * std::f64::consts::TAU * hz / SR as f64;
        re += v as f64 * w * a.cos();
        im += v as f64 * w * a.sin();
    }
    (re * re + im * im).sqrt() / x.len() as f64 * 4.0
}
fn run(id: &str, x: &[f32], params: Value) -> Vec<f32> {
    let p = databend::catalog::processors()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap();
    let mut all = p.defaults();
    for (k, v) in params.as_object().unwrap() {
        all[k] = v.clone();
    }
    let out = dsp::process(id, x, SR, &all, 3).unwrap();
    assert_eq!(out.len(), x.len(), "{id}");
    out
}
#[test]
fn passing_through_gives_the_input_back() {
    let mix = sum(&tone(440.0, 0.4, 20000), &noise(0.5, 20000));
    for size in [512, 1024, 2048, 4096, 8192] {
        for len in [1, 2, 100, size - 1, size, size + 1, 20000] {
            let x = &mix[..len];
            let out = stft(x, x, size, |_, _, _| {});
            for (i, (a, b)) in x.iter().zip(&out).enumerate() {
                assert!(
                    (a - b).abs() < 1e-6,
                    "size {size}, {len} samples, at {i}: {a} {b}"
                );
            }
        }
    }
}
#[test]
fn settings_that_change_nothing_give_the_input_back() {
    let x = sum(&tone(440.0, 0.4, 20000), &noise(0.2, 20000));
    for (id, params) in [
        ("spectralBlur", json!({"time":0,"bins":0})),
        (
            "spectralFreeze",
            json!({"hold":20,"jitter":0,"size":"8192"}),
        ),
        ("spectralSort", json!({"mix":0})),
        ("spectralGate", json!({"mix":0})),
        ("partialSwap", json!({"mix":0})),
    ] {
        let out = run(id, &x, params);
        for (a, b) in x.iter().zip(&out) {
            assert!((a - b).abs() < 1e-5, "{id}: {a} {b}");
        }
    }
}
#[test]
fn the_gate_keeps_the_tone_and_drops_the_noise_or_the_other_way_round() {
    let x = sum(&tone(1000.0, 0.5, 48000), &noise(0.05, 48000));
    let loud = run("spectralGate", &x, json!({"threshold":-25}));
    let quiet = run("spectralGate", &x, json!({"threshold":-25,"keep":"quiet"}));
    let clean: Vec<f32> = sum(&loud, &tone(1000.0, -0.5, 48000));
    assert!(dsp::level::rms(&clean[4000..44000]) < 0.006);
    assert!(level(&quiet[4000..44000], 1000.0) < 0.005);
    // Together they are the input.
    for (a, b) in sum(&loud, &quiet).iter().zip(&x) {
        assert!((a - b).abs() < 1e-5);
    }
}
#[test]
fn freeze_holds_a_sound_that_has_stopped() {
    let mut x = tone(1000.0, 0.5, 48000);
    x[9600..].fill(0.0);
    let out = run("spectralFreeze", &x, json!({"hold":5000,"jitter":0}));
    for from in [12000, 24000, 36000] {
        let held = level(&out[from..from + 9600], 1000.0);
        assert!((held - 0.5).abs() < 0.02, "{held} from {from}");
    }
    // Refreshed at last in the silence, it is silent.
    let out = run("spectralFreeze", &x, json!({"hold":100,"jitter":0}));
    assert!(dsp::level::rms(&out[24000..]) < 1e-6);
}
#[test]
fn blur_lets_a_sound_ring_and_spreads_it_over_frequency() {
    let mut x = tone(1000.0, 0.5, 48000);
    let floor = noise(0.0001, 48000);
    x[24000..].fill(0.0);
    let x = sum(&x, &floor);
    let out = run("spectralBlur", &x, json!({"time":300,"bins":0}));
    let after = |v: &[f32]| dsp::level::rms(&v[26000..32000]);
    assert!(after(&out) > after(&x) * 50.0);
    let wide = run("spectralBlur", &x, json!({"time":0,"bins":20}));
    let beside = |v: &[f32]| {
        (0..75)
            .map(|i| level(&v[8000..20000], 1050.0 + i as f64 * 4.0).powi(2))
            .sum::<f64>()
    };
    assert!(beside(&wide) > beside(&x) * 400.0);
}
#[test]
fn sorting_moves_energy_to_one_end_of_each_group() {
    let x = noise(0.4, 48000);
    // Groups of 64 bins of 23.4 Hz: the first runs from 23 to 1500 Hz.
    let up = run("spectralSort", &x, json!({"group":64}));
    let down = run("spectralSort", &x, json!({"group":64,"order":"down"}));
    let band = |v: &[f32], from: f64| {
        (0..10)
            .map(|i| level(v, from + i as f64 * 20.0).powi(2))
            .sum::<f64>()
    };
    assert!(band(&up, 1250.0) > band(&up, 100.0) * 8.0);
    assert!(band(&down, 100.0) > band(&down, 1250.0) * 8.0);
}
#[test]
fn swapped_partials_take_each_others_place() {
    let hz = |bin: f64| bin * SR as f64 / 2048.0;
    let (low, high) = (hz(40.0), hz(200.0));
    let x = sum(&tone(low, 0.6, 48000), &tone(high, 0.1, 48000));
    let mid = 4000..44000;
    assert!(level(&x[mid.clone()], low) > 5.0 * level(&x[mid.clone()], high));
    // With two partials, a shuffle either swaps them or leaves them; some seed swaps.
    let p = databend::catalog::processors()
        .into_iter()
        .find(|p| p.id == "partialSwap")
        .unwrap();
    let mut params = p.defaults();
    params["partials"] = 2.into();
    let swapped = (0..10).any(|seed| {
        let out = dsp::process("partialSwap", &x, SR, &params, seed).unwrap();
        let (l, h) = (
            level(&out[mid.clone()], low),
            level(&out[mid.clone()], high),
        );
        h > 0.4 && l < 0.15
    });
    assert!(swapped);
}

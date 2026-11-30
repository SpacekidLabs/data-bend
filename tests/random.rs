use databend::{
    audition::EffectSession,
    catalog::{Processor, processors},
    dsp::{Random, level::rms},
    sound::Sound,
};
use std::{collections::BTreeSet, sync::Arc};

const SR: u32 = 44100;
/// Drums, a chord and a voice-like buzz, a second each.
fn sounds() -> Vec<Vec<f32>> {
    let len = SR as usize;
    let mut noise = Random::new(5);
    let drums = (0..len)
        .map(|i| {
            let beat = i % 5512;
            let t = beat as f32 / SR as f32;
            let kick = (900.0 * (1.0 - (-t * 30.0).exp()) + 250.0 * t).sin() * (-t * 14.0).exp();
            let hat = (noise.next() as f32 * 2.0 - 1.0) * (-t * 90.0).exp();
            if (i / 5512) % 2 == 0 {
                0.8 * kick
            } else {
                0.1 * hat + 0.3 * kick
            }
        })
        .collect();
    let chord = (0..len)
        .map(|i| {
            let t = i as f32 / SR as f32 * std::f32::consts::TAU;
            [220.0, 277.2, 329.6]
                .iter()
                .map(|f| (t * f).sin())
                .sum::<f32>()
                * 0.2
        })
        .collect();
    let voice = (0..len)
        .map(|i| {
            let t = i as f32 / SR as f32;
            let phase = (t * 130.0 + 0.3 * (t * 5.0).sin()) * std::f32::consts::TAU;
            let syllable = (t * 3.0 * std::f32::consts::TAU).sin().max(0.0);
            (1..12)
                .map(|h| (phase * h as f32).sin() / h as f32)
                .sum::<f32>()
                * 0.4
                * syllable
        })
        .collect();
    vec![drums, chord, voice]
}
/// How flat the average spectrum is: near 0 for tones, near 1 for white noise.
fn flatness(x: &[f32]) -> f64 {
    use rustfft::{FftPlanner, num_complex::Complex};
    let fft = FftPlanner::new().plan_fft_forward(1024);
    let mut power = vec![1e-12f64; 512];
    for frame in x.chunks_exact(1024) {
        let mut data: Vec<_> = frame
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let w = 0.5 - 0.5 * (i as f32 / 1024.0 * std::f32::consts::TAU).cos();
                Complex::new(v * w, 0.0)
            })
            .collect();
        fft.process(&mut data);
        for (p, d) in power.iter_mut().zip(&data) {
            *p += d.norm_sqr() as f64;
        }
    }
    let bins = &power[2..350];
    let log = bins.iter().map(|p| p.ln()).sum::<f64>() / bins.len() as f64;
    log.exp() / (bins.iter().sum::<f64>() / bins.len() as f64)
}
/// Part of the time the sound is within 20 dB of its loudest moment.
fn density(x: &[f32]) -> f64 {
    let levels: Vec<f64> = x.chunks(882).map(rms).collect();
    let top = levels.iter().copied().fold(0.0, f64::max);
    levels.iter().filter(|l| **l > top * 0.1).count() as f64 / levels.len().max(1) as f64
}
/// (silent, wall of noise) out of `rolls` on each sound.
fn failures(p: &Processor, rolls: u32) -> (u32, u32, u32) {
    let mut rng = Random::new(77);
    let (mut silent, mut wall, mut total) = (0, 0, 0);
    for sound in sounds() {
        let source = Arc::new(Sound::from(sound));
        let mut params = p.defaults();
        for seed in 0..rolls {
            p.randomize(&mut params, &BTreeSet::new(), &mut rng);
            p.validate(&params).unwrap();
            let session = EffectSession::new(
                p.id.clone(),
                params.clone(),
                source.clone(),
                0..source.len(),
                SR,
                seed,
                true,
            );
            let out = session.commit_request().render().unwrap();
            total += 1;
            if out.is_empty() || rms(out.channel(0)) < 0.05 * rms(source.channel(0)) {
                silent += 1;
            } else if flatness(out.channel(0)) > 0.5 && density(out.channel(0)) > 0.9 {
                wall += 1;
            }
        }
    }
    (silent, wall, total)
}
#[test]
fn random_rarely_gives_silence_or_a_wall_of_noise() {
    let mut bad = vec![];
    let (mut silent, mut wall, mut all) = (0, 0, 0);
    for p in processors().iter().filter(|p| !p.controls.is_empty()) {
        let (s, w, total) = failures(p, 4);
        if s + w > 0 {
            println!("{:20} silent {s:2} noise {w:2} of {total}", p.id);
        }
        if (s + w) * 4 > total {
            bad.push(p.id.clone());
        }
        silent += s;
        wall += w;
        all += total;
    }
    println!("all: silent {silent}, noise {wall} of {all}");
    assert!(bad.is_empty(), "more than one in four: {bad:?}");
    assert!(
        (silent + wall) * 33 < all,
        "{silent} silent and {wall} noise of {all}"
    );
}
#[test]
fn random_changes_everything_that_is_not_locked() {
    for p in processors().iter().filter(|p| !p.controls.is_empty()) {
        for locked in p.controls.keys() {
            let mut rng = Random::new(3);
            let locked = BTreeSet::from([locked.clone()]);
            let before = p.defaults();
            let mut changed = BTreeSet::new();
            for _ in 0..10 {
                let mut params = before.clone();
                p.randomize(&mut params, &locked, &mut rng);
                p.validate(&params).unwrap();
                for key in p.controls.keys() {
                    if params[key] != before[key] {
                        changed.insert(key.clone());
                    }
                }
            }
            for key in p.controls.keys() {
                assert_ne!(
                    changed.contains(key),
                    locked.contains(key),
                    "{} {key}",
                    p.id
                );
            }
        }
    }
}

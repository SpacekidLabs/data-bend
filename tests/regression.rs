//! Every processor is compared with what this code rendered when its fixture was
//! last updated on purpose. After an intended change to the sound:
//!
//!     UPDATE_FIXTURES=ring,comb cargo test --test regression
//!
//! rewrites the named fixtures (`all` for every one). Say why in the commit.
use databend::{catalog, dsp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::PathBuf,
};

const SEED: u32 = 123456789;
const TOLERANCE: f32 = 2e-6;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Case {
    sr: u32,
    params: Value,
    input: usize,
    output: usize,
}
fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}.gz"))
}
/// Decaying tones of changing pitch with a click of noise at each start. Integer and
/// basic float arithmetic only, so it is the same on every machine.
fn input(len: usize) -> Vec<f32> {
    let mut noise = 7u32;
    let mut phase = 0.0f64;
    (0..len)
        .map(|i| {
            let part = i / 700;
            let t = (i % 700) as f64 / 700.0;
            phase = (phase + 0.004 + 0.0031 * (part % 5) as f64) % 1.0;
            // A parabola per half cycle is close to a sine.
            let x = 2.0 * phase - 1.0;
            let tone = 4.0 * x * (1.0 - x.abs());
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let click = (noise as f64 / 2147483648.0 - 1.0) * (1.0 - t * 12.0).max(0.0);
            let level = (1.0 - t) * (0.3 + 0.15 * (part % 4) as f64);
            ((tone * 0.8 + click * 0.2) * level) as f32
        })
        .collect()
}
/// The defaults at two rates, then every control at its extremes or other options.
fn cases(id: &str) -> Vec<(u32, Value, usize)> {
    let Some(p) = catalog::processors().into_iter().find(|p| p.id == id) else {
        return vec![(44100, json!({}), 6000), (48000, json!({}), 3000)];
    };
    // Long enough for something to happen: a second segment, an echo, a frozen grain.
    let len = match id {
        "wavesetKMeans" => 9000,
        "granFreeze" => 12000,
        "delay" | "shimmerDelay" => 16000,
        _ => 3000,
    };
    let defaults = p.defaults();
    let mut out = vec![
        (44100, defaults.clone(), len.max(6000)),
        (48000, defaults.clone(), len),
    ];
    let vary = |key: &str, value: &Value| {
        let mut params = defaults.clone();
        params[key] = value.clone();
        params
    };
    for (key, c) in &p.controls {
        let values = match c["options"].as_array() {
            Some(options) => options.iter().map(|o| o["value"].clone()).collect(),
            None => vec![c["min"].clone(), c["max"].clone()],
        };
        for v in values.iter().filter(|v| **v != defaults[key]) {
            out.push((44100, vary(key, v), len));
        }
    }
    if id == "wavesetKMeans" {
        for (s, c) in [
            ("FFT", "FCM"),
            ("FFT", "OPTICS"),
            ("DWT", "BIRCH"),
            ("DWT", "SPECTRAL"),
        ] {
            let mut params = vary("segmentation", &s.into());
            params["clustering"] = c.into();
            out.push((44100, params, len));
        }
    }
    out
}
/// The catalog, and what is only reached from the toolbars.
fn ids() -> Vec<String> {
    let toolbar = [
        "destroy",
        "halfSpeed",
        "doubleSpeed",
        "fadeIn",
        "fadeOut",
        "stutter",
        "gate",
        "mute",
    ];
    let mut ids: Vec<String> = catalog::processors().into_iter().map(|p| p.id).collect();
    ids.extend(toolbar.map(String::from));
    ids
}
fn update(name: &str) -> bool {
    std::env::var("UPDATE_FIXTURES")
        .is_ok_and(|list| list == "all" || list.split(',').any(|x| x == name))
}
fn store(name: &str, cases: &[Case], samples: &[f32]) {
    std::fs::create_dir_all(path(name).parent().unwrap()).unwrap();
    let file = std::fs::File::create(path(name)).unwrap();
    let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    let header = serde_json::to_vec(cases).unwrap();
    gz.write_all(&(header.len() as u32).to_le_bytes()).unwrap();
    gz.write_all(&header).unwrap();
    for x in samples {
        gz.write_all(&x.to_le_bytes()).unwrap();
    }
    gz.finish().unwrap();
}
fn read(name: &str) -> Result<(Vec<Case>, Vec<f32>), String> {
    let file = std::fs::File::open(path(name)).map_err(|e| format!("{name}: {e}"))?;
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name}: {e}"))?;
    let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    let cases = serde_json::from_slice(&bytes[4..4 + len]).map_err(|e| format!("{name}: {e}"))?;
    let samples = bytes[4 + len..]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    Ok((cases, samples))
}
fn check(name: &str, rendered: Vec<(u32, Value, usize, Vec<f32>)>) -> Result<(), String> {
    let mut now = vec![];
    let mut samples = vec![];
    for (sr, params, input, out) in rendered {
        now.push(Case {
            sr,
            params,
            input,
            output: out.len(),
        });
        samples.extend(out);
    }
    if update(name) {
        store(name, &now, &samples);
        return Ok(());
    }
    let (cases, stored) = read(name)?;
    if cases != now {
        let changed = now.iter().find(|c| !cases.contains(c));
        return Err(format!(
            "{name}: cases or lengths differ, first: {changed:?}"
        ));
    }
    let mut at = 0;
    for c in &cases {
        let error = samples[at..at + c.output]
            .iter()
            .zip(&stored[at..at + c.output])
            .map(|(a, b)| (a - b).abs())
            .fold(
                0.0f32,
                |m, e| if e.is_nan() { f32::INFINITY } else { m.max(e) },
            );
        if error > TOLERANCE {
            return Err(format!(
                "{name} at {} Hz, {}: off by {error}",
                c.sr, c.params
            ));
        }
        at += c.output;
    }
    Ok(())
}
#[test]
fn processors_sound_as_they_did() {
    let mut failures = vec![];
    for id in ids() {
        let rendered = cases(&id)
            .into_iter()
            .map(|(sr, params, len)| {
                let out = dsp::process(&id, &input(len), sr, &params, SEED)
                    .unwrap_or_else(|e| panic!("{id}: {e}"));
                (sr, params, len, out)
            })
            .collect();
        failures.extend(check(&id, rendered).err());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn transients_are_found_where_they_were() {
    let mut rendered = vec![];
    for sr in [22050, 44100, 48000, 96000] {
        let audio: Vec<f32> = (0..sr as usize / 2)
            .map(|i| {
                let t = (i % (sr as usize / 8)) as f32 / sr as f32;
                let saw = (i % 21) as f32 / 10.0 - 1.0;
                0.7 * saw / (1.0 + t * t * 20000.0)
            })
            .collect();
        for threshold in [0.01, 0.08, 0.5] {
            let found = dsp::detect_transients(&audio, sr, threshold);
            assert!(threshold > 0.1 || found.len() >= 3, "{sr} {threshold}");
            let markers = found.iter().map(|&m| m as f32).collect();
            rendered.push((sr, json!(threshold), audio.len(), markers));
        }
        let gated = dsp::transient_gate(&audio[..3000], sr, 0.7);
        rendered.push((sr, json!("gate"), 3000, gated));
    }
    check("transients", rendered).unwrap();
}
#[test]
fn a_changed_sample_or_length_fails() {
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        return;
    }
    let render = |change: f32, len: usize| {
        let mut out = dsp::process("reverse", &input(6000), 44100, &json!({}), SEED).unwrap();
        out[100] += change;
        out.truncate(len);
        let second = dsp::process("reverse", &input(3000), 48000, &json!({}), SEED).unwrap();
        check(
            "reverse",
            vec![
                (44100, json!({}), 6000, out),
                (48000, json!({}), 3000, second),
            ],
        )
    };
    assert!(render(0.0, 6000).is_ok());
    assert!(render(1e-4, 6000).is_err());
    assert!(render(0.0, 5999).is_err());
}
#[test]
fn scramble_preserves_samples() {
    let r: Vec<_> = (0..1000).map(|i| (i as f32 * 0.15).sin()).collect();
    let mut out = databend::dsp::process(
        "wsScramble",
        &r,
        44100,
        &serde_json::json!({"chunkSize":8}),
        7,
    )
    .unwrap();
    let mut orig = r;
    orig.sort_by(f32::total_cmp);
    out.sort_by(f32::total_cmp);
    assert_eq!(orig, out);
}

#[test]
fn spectral_rotation_matches_direct_transform() {
    use std::f64::consts::PI;
    let input: Vec<_> = (0..129).map(|i| (i as f32 * 0.15).sin() * 0.3).collect();
    let pcm: Vec<_> = input
        .iter()
        .map(|&x| ((x as f64 * if x < 0.0 { 32768.0 } else { 32767.0 }) as i16) as f64 / 32768.0)
        .collect();
    let mirrored: Vec<_> = pcm.iter().chain(pcm[1..].iter().rev()).copied().collect();
    let len = mirrored.len() as f64;
    let expected: Vec<_> = (0..input.len())
        .map(|k| {
            mirrored
                .iter()
                .enumerate()
                .map(|(n, x)| x * (2.0 * PI * k as f64 * n as f64 / len).cos())
                .sum::<f64>()
                / len
        })
        .collect();
    let scale = (pcm.iter().map(|x| x * x).sum::<f64>()
        / expected.iter().map(|x| x * x).sum::<f64>())
    .sqrt();
    let out = databend::dsp::process("spectralRotator", &input, 44100, &serde_json::json!({}), 0)
        .unwrap();
    for (a, b) in out.iter().zip(expected) {
        assert!((*a as f64 - (b * scale).clamp(-1.0, 1.0)).abs() < 2e-6);
    }
}
#[test]
fn zero_means_zero() {
    let source: Vec<f32> = (0..20000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let params = json!({"pitchShift":0,"grainSize":50});
    let out = dsp::process("granPitch", &source, 44100, &params, SEED).unwrap();
    for (a, b) in out[3000..17000].iter().zip(&source[3000..17000]) {
        assert!((a - b).abs() < 0.001, "{a} {b}");
    }
    // Without jitter every frozen grain is the same, so the result repeats each hop.
    let params = json!({"freezeSize":10,"jitter":0});
    let out = dsp::process("granFreeze", &source, 44100, &params, SEED).unwrap();
    assert_eq!(out[441..880], out[441 + 220..880 + 220]);
}

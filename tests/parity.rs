use serde::Deserialize;
#[derive(Deserialize)]
struct Case {
    id: String,
    sr: u32,
    opts: serde_json::Value,
    input: Vec<f32>,
    output: Vec<f32>,
}
#[test]
fn original_javascript_dsp_parity() {
    let cases: Vec<Case> = serde_json::from_reader(flate2::read::GzDecoder::new(
        include_bytes!("reference.json.gz").as_slice(),
    ))
    .unwrap();
    let mut failures = vec![];
    let mut checked = 0;
    for c in cases {
        // JS Array.sort with a random comparator depends on V8 internals. Test invariants separately.
        if c.id == "wsScramble" {
            continue;
        }
        let out = databend::dsp::process(&c.id, &c.input, c.sr, &c.opts, 123456789).unwrap();
        if out.len() != c.output.len() {
            failures.push(format!(
                "{} {} length {} != {}",
                c.id,
                c.sr,
                out.len(),
                c.output.len()
            ));
            continue;
        }
        let max = out
            .iter()
            .zip(&c.output)
            .map(|(&a, &b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        if max > 2e-6 {
            failures.push(format!("{} {} max error {max}", c.id, c.sr));
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(checked >= 250, "Only {checked} reference cases ran");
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
fn transient_markers_match_original_at_four_sample_rates() {
    #[derive(Deserialize)]
    struct TransientCase {
        sr: u32,
        threshold: f64,
        input: Vec<f32>,
        markers: Vec<usize>,
    }
    let cases: Vec<TransientCase> = serde_json::from_reader(flate2::read::GzDecoder::new(
        include_bytes!("transients.json.gz").as_slice(),
    ))
    .unwrap();
    for c in cases {
        assert_eq!(
            databend::dsp::detect_transients(&c.input, c.sr, c.threshold),
            c.markers,
            "{} Hz threshold {}",
            c.sr,
            c.threshold
        );
    }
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

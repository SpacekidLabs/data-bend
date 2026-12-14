use databend::{audition::EffectSession, dsp, sound::Sound};
use serde_json::{Value, json};
use std::sync::Arc;

fn sine(amp: f32) -> Arc<Sound> {
    let mono: Vec<f32> = (0..5 * 48000)
        .map(|i| amp * (i as f32 * 0.0576).sin())
        .collect();
    Arc::new(mono.into())
}
fn render(id: &str, params: Value, input: &Arc<Sound>) -> Vec<f32> {
    let range = 0..input.len();
    let session = EffectSession::new(id.into(), params, input.clone(), range, 48000, 7, true);
    session
        .commit_request()
        .render()
        .unwrap()
        .channel(0)
        .to_vec()
}
fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn fades_mute_and_gate_never_raise_the_peak() {
    for amp in [0.05, 0.3, 0.95] {
        let input = sine(amp);
        for id in ["fadeIn", "fadeOut", "mute", "gate"] {
            let out = render(id, json!({}), &input);
            assert!(
                peak(&out) <= peak(input.channel(0)),
                "{id} at {amp}: {}",
                peak(&out)
            );
        }
    }
}
#[test]
fn tape_stop_does_not_clip() {
    for amp in [0.3, 1.0] {
        let out = render("tapeStop", json!({"duration":0.5,"curve":2.0}), &sine(amp));
        assert!(peak(&out) <= amp, "{}", peak(&out));
    }
}
#[test]
fn silence_stays_silent_and_gain_is_capped_at_12_db() {
    let mut out = vec![0.0; 1024];
    dsp::gain_match(&[0.4; 1024], &mut out, 48000);
    assert!(out.iter().all(|&x| x == 0.0));
    let mut out = vec![0.0001; 100];
    dsp::gain_match(&[0.5; 100], &mut out, 48000);
    assert!((out[0] - 0.0004).abs() < 1e-8);
    let mut out = vec![2.0, -2.0];
    dsp::gain_match(&[1.0, -1.0], &mut out, 48000);
    assert_eq!(out, [1.0, -1.0]);
}
#[test]
fn the_limiter_leaves_no_clipped_samples_and_no_corners() {
    // A quiet sine with one burst at three times full scale.
    let mut out: Vec<f32> = (0..48000)
        .map(|i| {
            let amp = if (20000..28000).contains(&i) {
                3.0
            } else {
                0.4
            };
            amp * (i as f32 * 0.0576).sin()
        })
        .collect();
    let before = out.clone();
    dsp::level::limit(&mut out, 48000);
    assert!(peak(&out) <= 0.9901, "{}", peak(&out));
    // Hard clipping leaves flat tops; the limiter keeps the sine's shape.
    let flat = out[20500..27500]
        .windows(2)
        .filter(|w| w[0] == w[1])
        .count();
    assert_eq!(flat, 0);
    // Away from the burst nothing changes.
    assert_eq!(out[..19000], before[..19000]);
    assert_eq!(out[29000..], before[29000..]);
    let mut quiet = vec![0.999, -1.0, 0.3];
    dsp::level::limit(&mut quiet, 48000);
    assert_eq!(quiet, [0.999, -1.0, 0.3]);
}
#[test]
fn audition_and_commit_still_match() {
    let input = sine(0.3);
    for id in ["fadeIn", "tapeStop", "fold"] {
        let p = databend::catalog::processors();
        let params = p
            .iter()
            .find(|p| p.id == id)
            .map_or(json!({}), |p| p.defaults());
        let mut s = EffectSession::new(id.into(), params, input.clone(), 0..9000, 48000, 7, true);
        s.start();
        let r = s.next_preview().unwrap();
        let preview = s.finish(r.revision, r.render()).unwrap().unwrap();
        assert_eq!(preview, s.commit_request().render().unwrap());
    }
}
#[test]
fn a_b_plays_the_dry_sound_as_loud_as_the_processed_one() {
    let sound = |amp: f32| -> Sound { sine(amp).as_ref().clone() };
    assert!((dsp::level::ab_gain(&sound(0.2), &sound(0.4)) - 0.5).abs() < 1e-4);
    assert!((dsp::level::ab_gain(&sound(0.4), &sound(0.2)) - 2.0).abs() < 1e-4);
    // Never louder than full scale, and not silent against silence.
    let gain = dsp::level::ab_gain(&sound(1.0), &sound(0.9));
    assert!(gain * 0.9 <= 1.0001, "{gain}");
    assert_eq!(dsp::level::ab_gain(&sound(0.0), &sound(0.5)), 1.0);
}
#[test]
fn every_processor_leaves_silence_silent() {
    // Known to add sound to silence until data-bend#44 (and #42 for μ-Law) is fixed.
    let known = ["muLaw", "fold", "cheby", "chaosMap", "entropyGlitch"];
    let silence = vec![0.0f32; 24000];
    let mut loud = vec![];
    for p in databend::catalog::processors() {
        // An error leaves the sound as it was, which is silent too.
        let Ok(out) = dsp::process(&p.id, &silence, 48000, &p.defaults(), 7) else {
            continue;
        };
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        if peak > 0.0 && !known.contains(&p.id.as_str()) {
            loud.push(format!("{} {peak}", p.id));
        }
    }
    assert!(loud.is_empty(), "{loud:?}");
}

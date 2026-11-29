use databend::{
    dsp,
    editor::{Editor, Track},
    wav,
};
#[test]
fn edits_preserve_unselected_audio_and_history() {
    let mut t = Track::new(0);
    t.load(vec![0., 0.1, 0.2, 0.3, 0.4, 0.5], "clip".into());
    t.state.selection = Some(2..4);
    t.replace(2..4, vec![-0.2, -0.3], false);
    assert_eq!(&*t.state.audio, &[0., 0.1, -0.2, -0.3, 0.4, 0.5]);
    t.undo();
    assert_eq!(&*t.state.audio, &[0., 0.1, 0.2, 0.3, 0.4, 0.5]);
    t.redo();
    assert_eq!(&t.state.audio[2..4], &[-0.2, -0.3]);
    t.undo();
    t.replace(0..1, vec![0.8], false);
    let index = t.history_index;
    t.redo();
    assert_eq!(index, t.history_index);
    assert_eq!(t.state.audio[0], 0.8);
}
#[test]
fn length_changes_keep_markers_in_bounds() {
    let mut t = Track::new(0);
    t.load(vec![0.2; 1000], "clip".into());
    t.state.selection = Some(200..500);
    t.state.markers = vec![0, 200, 350, 500, 800, 1000];
    t.replace(200..500, vec![0.4; 100], true);
    assert_eq!(t.state.audio.len(), 800);
    assert_eq!(t.state.selection, Some(200..300));
    assert_eq!(t.state.markers, vec![0, 200, 300, 600, 800]);
    assert!(t.state.markers.windows(2).all(|w| w[0] < w[1]));
}
#[test]
fn silence_remains_silent_after_gain_matching() {
    let mut r = vec![0.0; 1024];
    dsp::gain_match(&vec![0.4; 1024], &mut r);
    assert!(r.iter().all(|&x| x == 0.0));
}
#[test]
fn gain_match_obeys_original_rms_limit_and_clip() {
    let mut out = vec![0.0001; 100];
    dsp::gain_match(&vec![0.5; 100], &mut out);
    assert!((out[0] - 0.0012).abs() < 1e-8);
    let mut out = vec![2.0, -2.0];
    dsp::gain_match(&[1.0, -1.0], &mut out);
    assert_eq!(out, [1.0, -1.0]);
}
#[test]
fn fades_are_reversible_and_do_not_accumulate() {
    let mut t = Track::new(0);
    t.load(vec![1.0; 100], "clip".into());
    t.state.selection = Some(10..90);
    t.state.fades = [20, 20];
    t.preview_fades();
    let first = t.state.audio.clone();
    t.preview_fades();
    assert_eq!(first, t.state.audio);
    assert_eq!(t.state.audio[0], 1.0);
    assert_eq!(t.state.audio[10], 0.0);
    t.checkpoint();
    t.undo();
    assert!(t.state.audio.iter().all(|&x| x == 1.0));
}
#[test]
fn recovery_round_trip_keeps_float_samples() {
    let mut e = Editor::new(48000);
    e.tracks[0].load(vec![0.12345678, -0.000003, 0.7], "source.wav".into());
    e.tracks[0].state.selection = Some(1..3);
    e.tracks[0].zoom = [0.1, 0.9];
    let json = serde_json::to_vec(&e).unwrap();
    let mut restored: Editor = serde_json::from_slice(&json).unwrap();
    restored.restore();
    assert_eq!(e.track().state.audio, restored.track().state.audio);
    assert_eq!(e.track().state.selection, restored.track().state.selection);
    assert_eq!(restored.sample_rate, 48000);
}
#[test]
fn pcm16_export_matches_dataview_truncation() {
    let out = wav::encode(&[-2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0], 48000).unwrap();
    assert_eq!(&out[..4], b"RIFF");
    assert_eq!(&out[8..16], b"WAVEfmt ");
    assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), 48000);
    assert_eq!(u32::from_le_bytes(out[40..44].try_into().unwrap()), 14);
    let values: Vec<_> = out[44..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes(b.try_into().unwrap()))
        .collect();
    assert_eq!(values, [-32768, -32768, -16384, 0, 16383, 32767, 32767]);
}
#[test]
fn pan_solo_mute_and_mixdown() {
    let mut e = Editor::new(44100);
    e.tracks[0].load(vec![0.5; 10], "a".into());
    e.tracks[1].load(vec![0.2; 10], "b".into());
    e.tracks[0].pan = -1.0;
    e.tracks[1].pan = 1.0;
    let out = e.mixdown(true);
    assert!((out[0] - 0.5).abs() < 1e-6);
    assert!((out[1] - 0.2).abs() < 1e-6);
    e.tracks[1].solo = true;
    e.tracks[1].muted = true;
    let out = e.mixdown(false);
    assert_eq!(out[0], 0.2);
    e.tracks[1].solo = false;
    let out = e.mixdown(false);
    assert_eq!(out[0], 0.5);
}
#[test]
fn validation_rejects_bad_inputs() {
    let invalid = serde_json::json!({"bits":0});
    assert!(dsp::process("bitcrush", &[0.2], 44100, &invalid, 0).is_err());
    assert!(dsp::process("reverse", &[f32::NAN], 44100, &serde_json::json!({}), 0).is_err());
    assert!(dsp::process("reverse", &[0.2], 0, &serde_json::json!({}), 0).is_err());
}
#[test]
fn all_processors_handle_empty_and_tiny_buffers() {
    for p in databend::catalog::processors() {
        let params = p.defaults();
        assert!(
            dsp::process(&p.id, &[], 44100, &params, 1)
                .unwrap()
                .is_empty()
        );
        for len in [1, 2, 63, 64, 511] {
            let input = vec![0.0; len];
            match dsp::process(&p.id, &input, 44100, &params, 1) {
                Ok(out) => assert!(out.iter().all(|x| x.is_finite()), "{}", p.id),
                Err(e) => assert!(
                    p.id == "wavesetKMeans" && e == "No segments found",
                    "{}: {}",
                    p.id,
                    e
                ),
            }
        }
    }
}

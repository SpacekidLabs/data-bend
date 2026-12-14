use databend::{audition::EffectSession, catalog, dsp, editor::Track, recovery, sound::Sound, wav};
use serde_json::json;
use std::sync::Arc;

fn tone(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let decay = 1.0 - (i % 2200) as f32 / 2200.0;
            0.6 * decay * ((i as f32 * 0.043).sin() + 0.3 * (i as f32 * 0.119).sin())
        })
        .collect()
}
/// Everything the app can run on a selection.
fn processors() -> Vec<(String, serde_json::Value)> {
    let mut all: Vec<_> = catalog::processors()
        .into_iter()
        .map(|p| (p.id.clone(), p.defaults()))
        .collect();
    for id in [
        "destroy",
        "halfSpeed",
        "doubleSpeed",
        "fadeIn",
        "fadeOut",
        "stutter",
        "gate",
        "mute",
    ] {
        all.push((id.into(), json!({})));
    }
    all
}
fn render(id: &str, params: &serde_json::Value, sound: &Sound, linked: bool) -> Sound {
    let session = EffectSession::new(
        id.into(),
        params.clone(),
        Arc::new(sound.clone()),
        0..sound.len(),
        48000,
        99,
        linked,
    );
    (*session
        .commit_request()
        .render()
        .unwrap_or_else(|e| panic!("{id}: {e}")))
    .clone()
}
#[test]
fn a_centred_sound_stays_centred_through_every_processor() {
    let mono = tone(16384);
    let stereo = Sound::new(vec![mono.clone(), mono.clone()]);
    for (id, params) in processors() {
        // Ping-Pong and Doppler move the sound between the sides; that is what they do.
        if ["pingPong", "doppler"].contains(&id.as_str()) {
            continue;
        }
        let out = render(&id, &params, &stereo, true);
        assert!(out.is_stereo(), "{id}");
        assert_eq!(out.channel(0), out.channel(1), "{id}");
        // And sounds like the mono file does.
        let alone = render(&id, &params, &mono.clone().into(), true);
        assert!(!alone.is_stereo(), "{id}");
        assert_eq!(alone.len(), out.len(), "{id}");
        for (a, b) in alone.channel(0).iter().zip(out.channel(0)) {
            assert!((a - b).abs() < 1e-5, "{id}: {a} {b}");
        }
    }
}
#[test]
fn an_off_centre_sound_keeps_its_balance_where_the_processor_only_moves_or_scales() {
    let left = tone(16384);
    let right: Vec<f32> = left.iter().map(|x| x * 0.25).collect();
    let stereo = Sound::new(vec![left, right]);
    for (id, params) in processors() {
        // These react to the level of each channel, as they are meant to.
        let by_level = [
            "bitcrush",
            "fold",
            "warp",
            "muLaw",
            "cheby",
            "selfFm",
            "chaosMap",
            "scaleCorruptor",
            "waveletTreeDisruptor",
            "waveletQuant",
            "entropyGlitch",
            "destroy",
            "gate",
            "slewRubber",
            "jpegSpectrogram",
            // These move the sound between the sides.
            "pingPong",
            "doppler",
        ];
        if by_level.contains(&id.as_str()) {
            continue;
        }
        let out = render(&id, &params, &stereo, true);
        for (i, (l, r)) in out.channel(0).iter().zip(out.channel(1)).enumerate() {
            assert!((l * 0.25 - r).abs() < 2e-4, "{id} at {i}: {l} {r}");
        }
    }
}
#[test]
fn independent_channels_have_their_own_slices_and_seed() {
    let mono = tone(16384);
    let stereo = Sound::new(vec![mono.clone(), mono]);
    for id in ["shredder", "granFreeze", "destroy"] {
        let params = processors().into_iter().find(|p| p.0 == id).unwrap().1;
        let out = render(id, &params, &stereo, false);
        assert_ne!(out.channel(0), out.channel(1), "{id}");
    }
    // Wavesets of different lengths: the shorter result is padded.
    let left = tone(16384);
    let right: Vec<f32> = (0..16384).map(|i| (i as f32 * 0.005).sin() * 0.4).collect();
    let out = render(
        "wsRepeat",
        &json!({"repeats":3}),
        &Sound::new(vec![left, right]),
        false,
    );
    assert_eq!(out.channel(0).len(), out.channel(1).len());
}
#[test]
fn slice_points_are_found_even_when_the_channels_cancel_out() {
    let left = tone(16384);
    let right: Vec<f32> = left.iter().map(|x| -x).collect();
    let stereo = Sound::new(vec![left.clone(), right]);
    let out = render("wsReverse", &json!({}), &stereo, true);
    let alone = render("wsReverse", &json!({}), &left.into(), true);
    assert_eq!(out.channel(0), alone.channel(0));
    assert!(
        out.channel(0)
            .iter()
            .zip(out.channel(1))
            .all(|(l, r)| *l == -r)
    );
}
#[test]
fn limiting_and_matching_keep_the_balance() {
    let left: Vec<f32> = (0..9600).map(|i| 2.5 * (i as f32 * 0.05).sin()).collect();
    let right: Vec<f32> = left.iter().map(|x| x * 0.1).collect();
    let loud = Sound::new(vec![left, right]);
    let out = dsp::level::match_sound(&loud, loud.clone(), 48000, true);
    assert!(out.iter().all(|x| x.abs() <= 0.9901));
    for (l, r) in out.channel(0).iter().zip(out.channel(1)) {
        assert!((l * 0.1 - r).abs() < 1e-6);
    }
}
#[test]
fn stereo_survives_editing_export_and_recovery() {
    let left = tone(9000);
    let right: Vec<f32> = (0..9000).map(|i| (i as f32 * 0.021).cos() * 0.3).collect();
    let stereo = Sound::new(vec![left.clone(), right.clone()]);
    let mut t = Track::new(48000);
    t.load(stereo.clone(), 48000, "stereo.wav".into());

    t.state.selection = Some(1000..3000);
    t.duplicate();
    assert_eq!(t.state.audio.len(), 11000);
    assert_eq!(t.state.audio.channel(1)[3000..5000], right[1000..3000]);
    t.undo();
    t.state.selection = Some(1000..3000);
    t.delete();
    assert_eq!(t.state.audio.channel(0)[1000..], left[3000..]);
    assert_eq!(t.state.audio.channel(1)[1000..], right[3000..]);
    t.undo();
    let reversed = render("reverse", &json!({}), &stereo.slice(1000..3000), true);
    t.splice(1000..3000, reversed.clone(), false, 96);
    assert_eq!(t.state.audio.channel(1)[..1000], right[..1000]);
    assert_eq!(
        t.state.audio.channel(1)[1096..2904],
        reversed.channel(1)[96..1904]
    );
    t.state.selection = Some(0..500);
    t.state.fades = [500, 0];
    t.preview_fades();
    assert_eq!(t.state.audio.channel(1)[0], 0.0);

    let file = wav::encode(&stereo, 48000).unwrap();
    assert_eq!(u16::from_le_bytes(file[22..24].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(file[28..32].try_into().unwrap()),
        48000 * 4
    );
    assert_eq!(u16::from_le_bytes(file[32..34].try_into().unwrap()), 4);
    assert_eq!(file.len(), 44 + 9000 * 4);
    let sample = |i: usize| i16::from_le_bytes(file[44 + i * 2..46 + i * 2].try_into().unwrap());
    assert_eq!(sample(2000), (left[1000] * 32768.0).round() as i16);
    assert_eq!(sample(2001), (right[1000] * 32768.0).round() as i16);

    let dir = std::env::temp_dir().join(format!("databend-stereo-{}", std::process::id()));
    let mut l = recovery::load(&dir, 44100);
    l.editor.track = t.clone();
    l.store.save(&l.editor).unwrap();
    let back = recovery::load(&dir, 44100);
    assert_eq!(back.editor.track.state.audio, t.state.audio);
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn steps_that_share_audio_count_once_towards_the_undo_limit() {
    // 48 MB of stereo: ten marker edits stay in the history, and so do five edits of the audio.
    let half = vec![0.1f32; 6_000_000];
    let mut t = Track::new(48000);
    t.load(
        Sound::new(vec![half.clone(), half]),
        48000,
        "long.wav".into(),
    );
    for i in 0..30 {
        t.state.markers = vec![i + 1];
        t.checkpoint();
    }
    assert_eq!(t.history.len(), 32);
    for _ in 0..15 {
        t.replace(0..1, vec![0.2], false);
    }
    let mut seen = vec![];
    for step in &t.history {
        if !seen.iter().any(|a| Arc::ptr_eq(a, &step.audio)) {
            seen.push(step.audio.clone());
        }
    }
    let bytes: usize = seen.iter().map(|a| a.bytes()).sum();
    assert!(bytes <= 512 * 1024 * 1024, "{bytes}");
    assert!(seen.len() >= 11, "{}", seen.len());
}

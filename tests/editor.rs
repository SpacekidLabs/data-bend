use databend::{dsp, editor::Track, recovery, wav};
#[test]
fn edits_preserve_unselected_audio_and_history() {
    let mut t = Track::new(44100);
    t.load(vec![0., 0.1, 0.2, 0.3, 0.4, 0.5], 48000, "clip".into());
    t.state.selection = Some(2..4);
    t.replace(2..4, vec![-0.2, -0.3], false);
    assert_eq!(t.state.audio.channel(0), &[0., 0.1, -0.2, -0.3, 0.4, 0.5]);
    t.undo();
    assert_eq!(t.state.audio.channel(0), &[0., 0.1, 0.2, 0.3, 0.4, 0.5]);
    t.redo();
    assert_eq!(&t.state.audio.channel(0)[2..4], &[-0.2, -0.3]);
    t.undo();
    t.replace(0..1, vec![0.8], false);
    let index = t.history_index;
    t.redo();
    assert_eq!(index, t.history_index);
    assert_eq!(t.state.audio.channel(0)[0], 0.8);
}
#[test]
fn length_changes_keep_markers_in_bounds() {
    let mut t = Track::new(44100);
    t.load(vec![0.2; 1000], 48000, "clip".into());
    t.state.selection = Some(200..500);
    t.state.markers = vec![0, 200, 350, 500, 800, 1000];
    t.replace(200..500, vec![0.4; 100], true);
    assert_eq!(t.state.audio.len(), 800);
    assert_eq!(t.state.selection, Some(200..300));
    assert_eq!(t.state.markers, vec![0, 200, 300, 600, 800]);
    assert!(t.state.markers.windows(2).all(|w| w[0] < w[1]));
}
#[test]
fn short_selections_are_used_as_they_are() {
    let audio: Vec<f32> = (0..48000)
        .map(|i| 0.3 * (i as f32 * 0.05).sin() + 0.1)
        .collect();
    // One sample, 1 ms, 15 ms and exactly 20 ms at 48 kHz.
    for len in [1, 48, 720, 960] {
        let selected = 1000..1000 + len;
        let mut t = Track::new(44100);
        t.load(audio.clone(), 48000, "clip".into());
        t.state.selection = Some(selected.clone());
        assert_eq!(t.range(), selected);

        t.delete();
        assert_eq!(t.state.audio.len(), audio.len() - len);
        assert_eq!(t.state.audio.channel(0)[..1000], audio[..1000]);
        assert_eq!(t.state.audio.channel(0)[1000..], audio[1000 + len..]);
        assert_eq!(t.state.selection, None);
        t.undo();
        assert_eq!(t.state.audio.channel(0), audio);

        t.state.selection = Some(selected.clone());
        t.duplicate();
        assert_eq!(t.state.audio.len(), audio.len() + len);
        assert_eq!(
            t.state.audio.channel(0)[1000 + len..1000 + 2 * len],
            audio[selected]
        );
    }
}
#[test]
fn processed_regions_meet_their_neighbours_without_a_jump() {
    let audio: Vec<f32> = (0..48000)
        .map(|i| 0.8 * (i as f32 * 0.0611).sin())
        .collect();
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[0] - w[1]).abs())
            .fold(0.0, f32::max)
    };
    let range = 10013..30029;
    let region = &audio[range.clone()];
    // Same length, longer, shorter and silent.
    for processed in [
        region.iter().rev().copied().collect::<Vec<_>>(),
        region.repeat(2),
        region[..5000].to_vec(),
        vec![0.0; region.len()],
        region.iter().map(|x| -x).collect(),
    ] {
        let mut t = Track::new(44100);
        t.load(audio.clone(), 48000, "clip".into());
        t.splice(range.clone(), processed.clone(), false, 96);
        let seams = [range.start, range.start + processed.len()];
        for seam in seams {
            let around = &t.state.audio.channel(0)[seam - 150..seam + 150];
            assert!(step(around) < 0.0611 * 1.4, "{}", step(around));
        }
        // Nothing outside the region changes.
        assert_eq!(
            t.state.audio.channel(0)[..range.start],
            audio[..range.start]
        );
        assert_eq!(
            t.state.audio.channel(0)[range.start + processed.len()..],
            audio[range.end..]
        );
    }
    let reversed: Vec<f32> = region.iter().rev().copied().collect();
    let mut hard = Track::new(44100);
    hard.load(audio.clone(), 48000, "clip".into());
    hard.splice(range.clone(), reversed.clone(), false, 0);
    assert_eq!(hard.state.audio.channel(0)[range.clone()], reversed);
    // At the ends of the file there is nothing to blend into.
    let mut whole = Track::new(44100);
    whole.load(audio.clone(), 48000, "clip".into());
    whole.splice(0..48000, vec![0.5; 48000], false, 96);
    assert!(whole.state.audio.iter().all(|&x| x == 0.5));
}
#[test]
fn empty_selections_never_delete_the_track() {
    let mut t = Track::new(44100);
    t.load(vec![0.5; 1000], 48000, "clip".into());
    t.state.selection = Some(300..300);
    t.delete();
    assert_eq!(t.state.audio.len(), 1000);
    // Everything else treats it as no selection.
    assert_eq!(t.range(), 0..1000);
}
#[test]
fn processors_handle_short_audible_selections() {
    let audio: Vec<f32> = (0..960).map(|i| 0.6 * (i as f32 * 0.05).sin()).collect();
    for p in databend::catalog::processors() {
        for len in [1, 2, 48, 720, 960] {
            // An error is fine; a panic or non-finite audio is not.
            if let Ok(out) = dsp::process(&p.id, &audio[..len], 48000, &p.defaults(), 1) {
                assert!(out.iter().all(|x| x.is_finite()), "{}", p.id);
            }
        }
    }
    for len in [1, 2, 48, 720, 960] {
        dsp::detect_transients(&audio[..len], 48000, 0.05);
        dsp::transient_gate(&audio[..len].to_vec().into(), 48000, 0.5);
    }
}
#[test]
fn fades_are_reversible_and_do_not_accumulate() {
    let mut t = Track::new(44100);
    t.load(vec![1.0; 100], 48000, "clip".into());
    t.state.selection = Some(10..90);
    t.state.fades = [20, 20];
    t.preview_fades();
    let first = t.state.audio.clone();
    t.preview_fades();
    assert_eq!(first, t.state.audio);
    assert_eq!(t.state.audio.channel(0)[0], 1.0);
    assert_eq!(t.state.audio.channel(0)[10], 0.0);
    t.checkpoint();
    t.undo();
    assert!(t.state.audio.iter().all(|&x| x == 1.0));
}
#[test]
fn pcm16_export_rounds_and_stays_in_range() {
    let out = wav::encode(&vec![-2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0].into(), 48000).unwrap();
    assert_eq!(&out[..4], b"RIFF");
    assert_eq!(&out[8..16], b"WAVEfmt ");
    assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), 48000);
    assert_eq!(u32::from_le_bytes(out[40..44].try_into().unwrap()), 14);
    let values: Vec<_> = out[44..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes(b.try_into().unwrap()))
        .collect();
    assert_eq!(values, [-32768, -32768, -16384, 0, 16384, 32767, 32767]);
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

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("databend-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
#[test]
fn a_multitrack_session_from_2_0_opens_without_losing_audio() {
    let dir = folder("multitrack");
    let old = include_bytes!("recovery-2.0.0.json");
    std::fs::write(dir.join("recovery.json"), old).unwrap();
    let json: serde_json::Value = serde_json::from_slice(old).unwrap();
    let saved = |track: usize| -> Vec<f32> {
        serde_json::from_value(json["tracks"][track]["state"]["audio"].clone()).unwrap()
    };
    // Opening it again before anything was saved must not make copies.
    for _ in 0..2 {
        let loaded = recovery::load(&dir, 44100);
        let e = loaded.editor;
        assert_eq!(e.sample_rate(), 48000);
        assert_eq!(e.threshold, 0.2);
        assert_eq!(e.track.state.name, "Loop / 120.wav");
        assert_eq!(e.track.state.audio.channel(0), saved(1));
        assert_eq!(e.track.state.selection, Some(100..300));
        assert_eq!(e.track.state.markers, [0, 100, 300, 500]);
        assert!(e.track.slices);
        assert!(loaded.note.unwrap().starts_with("2 other tracks saved"));
        let others = dir.join("recovered-tracks");
        assert_eq!(std::fs::read_dir(&others).unwrap().count(), 2);
        for (name, samples) in [("kick.wav", saved(0)), ("kick 2.wav", saved(3))] {
            let bytes = std::fs::read(others.join(name)).unwrap();
            assert_eq!(
                bytes,
                wav::encode_float(&samples.into(), 48000).unwrap(),
                "{name}"
            );
        }
        assert_eq!(std::fs::read(dir.join("recovery-2.0.json")).unwrap(), old);
    }
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn an_unreadable_recovery_file_is_kept() {
    let dir = folder("unreadable");
    std::fs::write(dir.join("recovery.json"), b"{\"tracks\": [tru").unwrap();
    let loaded = recovery::load(&dir, 44100);
    assert!(loaded.note.unwrap().contains("recovery-unreadable.json"));
    assert_eq!(
        std::fs::read(dir.join("recovery-unreadable.json")).unwrap(),
        b"{\"tracks\": [tru"
    );
    let _ = std::fs::remove_dir_all(dir);
}
fn audio_files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .map(|p| (p.clone(), p.metadata().unwrap().modified().unwrap()))
        .collect()
}
#[test]
fn recovery_stores_audio_once_and_only_when_it_changes() {
    let dir = folder("store");
    let mut l = recovery::load(&dir, 48000);
    let e = &mut l.editor;
    let minute = (0..48000 * 60)
        .map(|i| i as f32 * 0.12345678 % 1.0)
        .collect::<Vec<_>>();
    e.track.load(minute, 48000, "source.wav".into());
    l.store.save(e).unwrap();
    let first = audio_files(&dir);
    assert_eq!(first.len(), 1);
    // One minute of mono at 48 kHz: 11.5 MB as float WAV, 33 MB before.
    assert_eq!(first[0].0.metadata().unwrap().len(), 48000 * 60 * 4 + 44);
    assert!(dir.join("recovery.json").metadata().unwrap().len() < 1000);

    e.track.state.selection = Some(100..300);
    e.track.state.markers = vec![0, 100, 48000];
    e.track.zoom = [0.1, 0.9];
    e.threshold = 0.3;
    l.store.save(e).unwrap();
    assert_eq!(audio_files(&dir), first, "a selection rewrote the audio");

    let again = recovery::load(&dir, 44100);
    assert!(again.note.is_none());
    assert_eq!(again.editor.sample_rate(), 48000);
    assert_eq!(again.editor.threshold, 0.3);
    assert_eq!(again.editor.track.state.name, "source.wav");
    assert_eq!(again.editor.track.zoom, [0.1, 0.9]);
    assert_eq!(again.editor.track.state.selection, Some(100..300));
    assert_eq!(again.editor.track.state.markers, [0, 100, 48000]);
    assert_eq!(again.editor.track.state.audio, e.track.state.audio);
    let mut store = again.store;
    store.save(&again.editor).unwrap();
    assert_eq!(audio_files(&dir), first, "opening it rewrote the audio");

    let mut edited = again.editor;
    edited.track.replace(0..10, vec![0.5; 10], false);
    store.save(&edited).unwrap();
    let second = audio_files(&dir);
    assert_eq!(second.len(), 1, "the old audio is still there");
    assert_ne!(second[0].0, first[0].0);
    edited.track.clear();
    store.save(&edited).unwrap();
    assert!(audio_files(&dir).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn an_old_recovery_file_moves_to_the_new_format() {
    let dir = folder("move");
    let old = include_bytes!("recovery-2.0.0.json");
    std::fs::write(dir.join("recovery.json"), old).unwrap();
    let mut first = recovery::load(&dir, 44100);
    first.store.save(&first.editor).unwrap();
    let second = recovery::load(&dir, 44100);
    assert!(second.note.is_none());
    assert_eq!(
        second.editor.track.state.audio,
        first.editor.track.state.audio
    );
    assert_eq!(second.editor.track.state.markers, [0, 100, 300, 500]);
    assert_eq!(std::fs::read(dir.join("recovery-2.0.json")).unwrap(), old);
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn a_crash_at_any_point_of_a_save_leaves_the_last_state_readable() {
    let dir = folder("crash");
    let mut l = recovery::load(&dir, 48000);
    l.editor.track.load(vec![0.25; 1000], 48000, "a.wav".into());
    l.store.save(&l.editor).unwrap();
    // Audio written, recovery.json not yet: the next start still has the old state.
    wav::write_float(&dir.join("audio-1.wav"), &vec![0.5; 10].into(), 48000).unwrap();
    std::fs::write(dir.join(".recovery.json.1.tmp"), b"half").unwrap();
    let again = recovery::load(&dir, 48000);
    assert_eq!(again.editor.track.state.audio.channel(0), vec![0.25; 1000]);
    // The audio is gone: say so, and keep what is there.
    for (path, _) in audio_files(&dir) {
        std::fs::remove_file(path).unwrap();
    }
    let lost = recovery::load(&dir, 48000);
    assert!(lost.note.unwrap().contains("recovery-unreadable.json"));
    assert_eq!(lost.editor.track.state.name, "a.wav");
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn undo_after_loading_brings_back_audio_name_and_markers() {
    let mut t = Track::new(44100);
    t.load(vec![0.1; 1000], 48000, "first.wav".into());
    t.replace(0..10, vec![0.9; 10], false);
    // Detected markers and the slice view are not undo steps of their own.
    t.state.markers = vec![0, 400, 1000];
    t.slices = true;
    t.load(vec![0.2; 500], 96000, "second.wav".into());
    assert_eq!(t.state.sample_rate, 96000);
    assert_eq!(t.state.name, "second.wav");
    assert!(t.state.markers.is_empty() && !t.slices);
    t.undo();
    assert_eq!(t.state.name, "first.wav");
    assert_eq!(t.state.sample_rate, 48000);
    assert_eq!(t.state.audio.len(), 1000);
    assert_eq!(t.state.audio.channel(0)[0], 0.9);
    assert_eq!(t.state.markers, [0, 400, 1000]);
    assert!(t.slices);
    // Earlier edits can still be undone, without leaving the slice view.
    t.undo();
    assert_eq!(t.state.audio.channel(0)[0], 0.1);
    assert!(t.slices);
    t.redo();
    t.redo();
    assert_eq!(t.state.name, "second.wav");
    assert_eq!(t.state.audio.len(), 500);
    assert!(!t.slices);
    t.undo();
    t.undo();
    t.undo();
    assert!(t.state.audio.is_empty());
}
#[test]
fn rate_conversion_keeps_the_band_and_does_not_alias() {
    let tone = |hz: f64, sr: u32, n: usize| -> Vec<f32> {
        (0..n)
            .map(|i| (i as f64 * std::f64::consts::TAU * hz / sr as f64).sin() as f32)
            .collect()
    };
    let level = |x: &[f32]| 20.0 * dsp::level::rms(&x[1000..x.len() - 1000]).log10();
    for (from, to) in [(96000, 48000), (44100, 48000), (48000, 44100)] {
        let low = dsp::rate::convert(&tone(5000.0, from, 20000), from, to);
        let expected = tone(5000.0, to, low.len());
        for (a, b) in low.iter().zip(&expected).skip(1000).take(low.len() - 2000) {
            assert!((a - b).abs() < 1e-3, "{from} to {to}: {a} {b}");
        }
    }
    // 30 kHz can't exist at 48 kHz: it must go, not fold to 18 kHz.
    let gone = level(&dsp::rate::convert(
        &tone(30000.0, 96000, 20000),
        96000,
        48000,
    ));
    assert!(gone < -70.0, "{gone} dB");
    let folded = level(&dsp::resample(&tone(30000.0, 96000, 20000), 2.0));
    assert!(folded > -10.0, "linear interpolation kept {folded} dB");
    for (file, edited) in [
        (5512, 11024),
        (4000, 8000),
        (48000, 48000),
        (705600, 352800),
    ] {
        assert_eq!(dsp::rate::editing_rate(file), edited);
    }
}

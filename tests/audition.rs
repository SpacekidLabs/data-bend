use databend::{audition::EffectSession, catalog, dsp, editor::Editor, sound::Sound};
use serde_json::json;
use std::sync::Arc;

fn source() -> Arc<Sound> {
    let mono: Vec<f32> = (0..16384)
        .map(|i| ((i as f64 * 0.043).sin() * 0.75 + (i as f64 * 0.119).sin() * 0.12) as f32)
        .collect();
    Arc::new(mono.into())
}

#[test]
fn every_effect_previews_the_selected_region_without_editing_and_commits_identically() {
    let processors = catalog::processors();
    assert_eq!(processors.len(), 49);
    for sr in [44100, 48000] {
        for p in &processors {
            let mut editor = Editor::new(sr);
            editor
                .track
                .load((*source()).clone(), sr, "original.wav".into());
            editor.track.state.selection = Some(211..14501);
            let before = serde_json::to_vec(&editor).unwrap();
            let history = editor.track.history_index;
            let input = editor.track.state.audio.clone();
            let range = editor.track.range();
            assert_eq!(range, 211..14501);
            let params = p.defaults();
            let mut session = EffectSession::new(
                p.id.clone(),
                params.clone(),
                input.clone(),
                range.clone(),
                sr,
                713,
                true,
            );
            session.start();
            let request = session.next_preview().expect(&p.id);
            assert!(session.next_preview().is_none(), "one worker at a time");
            let output = request
                .render()
                .unwrap_or_else(|e| panic!("{} at {sr}: {e}", p.id));
            let preview = session
                .finish(request.revision, Ok(output))
                .unwrap()
                .unwrap();
            assert!(!preview.is_empty(), "{}", p.id);
            assert!(preview.iter().all(|x| x.is_finite()), "{}", p.id);
            let mut expected =
                dsp::process(&p.id, &input.channel(0)[range.clone()], sr, &params, 713).unwrap();
            if dsp::matches_level(&p.id) {
                dsp::gain_match(&input.channel(0)[range.clone()], &mut expected, sr);
            }
            assert_eq!(*preview, expected.into(), "{} audition processing", p.id);
            assert_eq!(
                serde_json::to_vec(&editor).unwrap(),
                before,
                "{} changed the editor",
                p.id
            );
            assert!(Arc::ptr_eq(&editor.track.state.audio, &input));
            assert_eq!(editor.track.history_index, history);
            assert_eq!(
                session.commit_request().render().unwrap(),
                preview,
                "{} randomized commit differs",
                p.id
            );
            assert_eq!(session.cached().unwrap(), preview);
            editor
                .track
                .replace(range.clone(), (*preview).clone(), false);
            assert_eq!(
                &editor.track.state.audio.channel(0)[..range.start],
                &input.channel(0)[..range.start]
            );
            assert_eq!(
                &editor.track.state.audio.channel(0)[range.start..range.start + preview.len()],
                preview.channel(0)
            );
            assert_eq!(
                &editor.track.state.audio.channel(0)[range.start + preview.len()..],
                &input.channel(0)[range.end..]
            );
            editor.track.undo();
            assert_eq!(editor.track.state.audio, input, "{} undo", p.id);
        }
    }
}

#[test]
fn all_numeric_and_select_controls_invalidate_and_refresh_preview() {
    for p in catalog::processors() {
        let mut params = p.defaults();
        let mut s = EffectSession::new(
            p.id.clone(),
            params.clone(),
            source(),
            0..16384,
            44100,
            44,
            true,
        );
        s.start();
        let mut previous = s.next_preview().unwrap();
        for (key, control) in &p.controls {
            params[key] = if control["type"] == "select" {
                control["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|o| o["value"] != params[key])
                    .unwrap()["value"]
                    .clone()
            } else if params[key] != control["min"] {
                control["min"].clone()
            } else {
                control["max"].clone()
            };
            assert!(s.set_params(params.clone()), "{} {key}", p.id);
            assert!(
                s.finish(previous.revision, Err("stale render failed".into()))
                    .is_none()
            );
            assert!(s.enabled(), "a stale error must not stop the new preview");
            previous = s.next_preview().unwrap();
        }
    }
}

#[test]
fn rapid_edits_only_play_the_latest_result() {
    let mut s = EffectSession::new(
        "bitcrush".into(),
        json!({"bits":8}),
        source(),
        0..16384,
        44100,
        3,
        true,
    );
    s.start();
    let old = s.next_preview().unwrap();
    s.set_params(json!({"bits":4}));
    s.set_params(json!({"bits":2}));
    assert!(s.next_preview().is_none());
    assert!(s.finish(old.revision, old.render()).is_none());
    let latest = s.next_preview().unwrap();
    let output = s.finish(latest.revision, latest.render()).unwrap().unwrap();
    assert_eq!(output, s.commit_request().render().unwrap());
    assert!(s.next_preview().is_none());
}

#[test]
fn stop_during_render_prevents_restart_and_allows_a_new_audition() {
    let mut s = EffectSession::new(
        "reverse".into(),
        json!({}),
        source(),
        0..16384,
        44100,
        3,
        true,
    );
    s.start();
    let old = s.next_preview().unwrap();
    s.stop();
    s.start();
    assert!(s.next_preview().is_none());
    assert!(s.finish(old.revision, old.render()).is_none());
    let new = s.next_preview().unwrap();
    assert!(s.finish(new.revision, new.render()).unwrap().is_ok());
    s.stop();
    assert!(s.next_preview().is_none());
    assert!(!s.enabled());
}

#[test]
fn current_error_resets_audition_and_empty_regions_are_reported() {
    let mut s = EffectSession::new(
        "reverse".into(),
        json!({}),
        Arc::new(vec![].into()),
        0..0,
        44100,
        3,
        true,
    );
    s.start();
    let request = s.next_preview().unwrap();
    assert!(
        s.finish(request.revision, request.render())
            .unwrap()
            .is_err()
    );
    assert!(!s.enabled());
    assert!(s.next_preview().is_none());
    assert!(s.cached().is_none());
}

#[test]
fn settings_that_remove_all_audio_report_silence_without_restarting() {
    let mut session = EffectSession::new(
        "wsClip".into(),
        json!({"threshold":0.9}),
        Arc::new(vec![0.1, -0.1, 0.1, -0.1].into()),
        0..4,
        44100,
        3,
        true,
    );
    session.start();
    let request = session.next_preview().unwrap();
    let output = request.render().unwrap();
    assert!(output.is_empty());
    assert!(
        session
            .finish(request.revision, Ok(output))
            .unwrap()
            .is_err()
    );
    assert!(!session.enabled());
    // Commit still preserves the effect's original behavior of deleting this region.
    assert!(session.commit_request().render().unwrap().is_empty());
}

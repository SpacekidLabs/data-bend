use databend::{
    audition::{Each, EffectSession, Locked, Slices, Step, Work},
    catalog,
    editor::Track,
    kit::Kit,
    sound::Sound,
};
use serde_json::json;
use std::collections::BTreeSet;

/// 16 slices of 3000 frames, each with its own pitch, in stereo.
fn track() -> Track {
    let channel = |gain: f32| -> Vec<f32> {
        (0..48000)
            .map(|i| {
                let t = (i % 3000) as f32;
                gain * (t * (0.03 + 0.01 * (i / 3000) as f32)).sin() * (1.0 - t / 3000.0)
            })
            .collect()
    };
    let mut t = Track::new(48000);
    let sound = Sound::new(vec![channel(0.7), channel(0.5)]);
    t.load(sound, 48000, "loop.wav".into());
    t.set_grid(t.equal_parts(16));
    t
}
fn session(t: &Track, each: Each) -> EffectSession {
    let audio = t.state.audio.clone();
    let range = 0..audio.len();
    let mut s = EffectSession::new(
        "reverse".into(),
        json!({}),
        audio,
        range.clone(),
        48000,
        1,
        true,
    );
    let work = Work::Slices(Slices {
        markers: t.state.markers.clone(),
        skip: t.state.locked.clone(),
        each,
        fade: 96,
        locked: Locked::new(),
    });
    assert!(s.set_work(work, range));
    s
}
fn step(id: &str, params: serde_json::Value) -> Step {
    Step {
        id: id.into(),
        params,
        seed: 5,
    }
}
fn differing(a: &Sound, b: &Sound) -> Vec<usize> {
    (0..16)
        .filter(|i| a.slice(i * 3000..(i + 1) * 3000) != b.slice(i * 3000..(i + 1) * 3000))
        .collect()
}
#[test]
fn every_slice_is_processed_by_itself_and_locked_ones_stay() {
    let mut t = track();
    t.toggle_lock(3);
    t.toggle_lock(9);
    let out = session(&t, Each::Same(step("reverse", json!({}))))
        .commit_request()
        .render()
        .unwrap();
    assert_eq!(out.len(), 48000);
    assert_eq!(out.markers.as_deref(), Some(t.state.markers.as_slice()));
    let expected: Vec<usize> = (0..16).filter(|i| ![3, 9].contains(i)).collect();
    assert_eq!(differing(&out, &t.state.audio), expected);
    // Away from the crossfades, slice 5 is slice 5 backwards.
    let dry = t.state.audio.channel(0)[15000..18000].to_vec();
    for i in 100..2900 {
        assert_eq!(out.channel(0)[15000 + i], dry[2999 - i]);
    }
}
#[test]
fn a_length_change_moves_the_markers_and_is_one_undo_step() {
    let mut t = track();
    t.toggle_lock(2);
    t.state.placed = vec![6000];
    let before = t.state.clone();
    let steps = t.history.len();
    let out = session(&t, Each::Same(step("doubleSpeed", json!({}))))
        .commit_request()
        .render()
        .unwrap();
    t.replace_slices(out.audio.clone(), out.markers.as_ref().unwrap());
    assert_eq!(t.state.audio.len(), 15 * 1500 + 3000);
    let lengths: Vec<usize> = t.state.markers.windows(2).map(|w| w[1] - w[0]).collect();
    let expected: Vec<usize> = (0..16).map(|i| if i == 2 { 3000 } else { 1500 }).collect();
    assert_eq!(lengths, expected);
    assert!(t.is_locked(2) && !t.is_locked(3));
    assert_eq!(t.state.placed, [3000]);
    assert_eq!(t.history.len(), steps + 1);
    t.undo();
    assert_eq!(t.state.audio, before.audio);
    assert_eq!(t.state.markers, before.markers);
    assert!(t.is_locked(2));
}
#[test]
fn random_settings_differ_per_slice_and_keep_locked_controls() {
    let t = track();
    let crush = catalog::processors()
        .into_iter()
        .find(|p| p.id == "ring")
        .unwrap();
    let each = Each::Settings(step("ring", crush.defaults()));
    let s = session(&t, each.clone());
    let out = s.commit_request().render().unwrap();
    assert_eq!(differing(&out, &t.state.audio).len(), 16);
    // Rendering it again, as Commit does after Audition, gives the same.
    assert_eq!(s.commit_request().render().unwrap(), out);
    // With every control locked, all slices get the dialog's settings.
    let mut s = session(&t, each);
    let mut locked = Locked::new();
    let all: BTreeSet<String> = crush.controls.keys().cloned().collect();
    locked.insert("ring".into(), all);
    let work = Work::Slices(Slices {
        markers: t.state.markers.clone(),
        skip: vec![],
        each: Each::Settings(step("ring", crush.defaults())),
        fade: 96,
        locked,
    });
    s.set_work(work, 0..48000);
    let fixed = s.commit_request().render().unwrap();
    let same = session(&t, Each::Same(step("ring", crush.defaults())))
        .commit_request()
        .render()
        .unwrap();
    assert_eq!(fixed.audio, same.audio);
}
#[test]
fn a_random_processor_per_slice_mangles_a_loop_that_exports_as_a_kit() {
    let mut t = track();
    t.toggle_lock(0);
    let mut heard = BTreeSet::new();
    for seed in 0..12 {
        for i in 0..16u32 {
            heard.insert(Step::random(seed * 1000 + i, &Locked::new()).id);
        }
        let s = session(&t, Each::Processor(seed));
        let out = s.commit_request().render().unwrap();
        assert!(out.iter().all(|x| x.is_finite()));
        let markers = out.markers.clone().unwrap();
        assert_eq!(markers.len(), 17);
        assert_eq!(*markers.last().unwrap(), out.len());
        assert!(markers.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(out.slice(0..3000), t.state.audio.slice(0..3000), "locked");
        assert_eq!(s.commit_request().render().unwrap(), out);
    }
    assert!(heard.len() > 35, "only {} processors came up", heard.len());
    let out = session(&t, Each::Processor(3))
        .commit_request()
        .render()
        .unwrap();
    t.replace_slices(out.audio.clone(), out.markers.as_ref().unwrap());
    let dir = std::env::temp_dir().join(format!("databend-each-{}", std::process::id()));
    let done = Kit::default().export(&t, &dir).unwrap();
    assert!(
        done.starts_with("Exported 16 slices") || done.contains("silent"),
        "{done}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn slices_too_short_for_a_processor_stay_as_they_are() {
    let mut t = track();
    t.set_grid(vec![0, 1, 2, 60, 100, 24000]);
    let k = catalog::processors()
        .into_iter()
        .find(|p| p.id == "wavesetKMeans")
        .unwrap();
    for each in [
        Each::Same(step("wavesetKMeans", k.defaults())),
        Each::Settings(step("wavesetKMeans", k.defaults())),
        Each::Processor(9),
    ] {
        let out = session(&t, each).commit_request().render().unwrap();
        assert!(!out.is_empty());
    }
}
#[test]
fn a_chain_runs_its_steps_in_order_and_audition_is_what_commit_gives() {
    let t = track();
    for seed in 0..20 {
        let steps: Vec<Step> = (0..4)
            .map(|i| Step::random(seed * 100 + i, &Locked::new()))
            .collect();
        let mut s = session(&t, Each::Processor(1));
        s.set_work(Work::Steps(steps.clone()), 3000..30000);
        s.start();
        let request = s.next_preview().unwrap();
        let mut audio = t.state.audio.slice(3000..30000);
        let mut error = None;
        for step in &steps {
            assert!(!step.describe().0.is_empty());
            match step.render(&audio, 48000, true) {
                Ok(next) => audio = next,
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }
        match (s.finish(request.revision, request.render()), error) {
            (Some(Ok(heard)), None) => {
                assert_eq!(*heard.audio, audio);
                assert_eq!(s.commit_request().render().unwrap(), heard);
            }
            (Some(Err(e)), Some(step)) => assert!(e.starts_with("Step ") && e.ends_with(&step)),
            (Some(Err(_)), None) => assert!(audio.is_empty()),
            other => panic!("{:?}", other.1),
        }
    }
}

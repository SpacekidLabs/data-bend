use databend::editor::Track;

/// Eight hits in two seconds.
fn track() -> Track {
    let audio: Vec<f32> = (0..96000)
        .map(|i| {
            let t = (i % 12000) as f32 / 48000.0;
            0.8 * (i as f32 * 0.31).sin() * (-t * 40.0).exp()
        })
        .collect();
    let mut t = Track::new(48000);
    t.load(audio, 48000, "loop.wav".into());
    t
}
fn detect(t: &mut Track, threshold: f64) {
    let found = databend::dsp::detect_transients(&t.state.audio.guide(), 48000, threshold);
    t.set_detected(found);
}
#[test]
fn hand_edits_survive_a_threshold_change_and_detect_is_undoable() {
    let mut t = track();
    detect(&mut t, 0.08);
    let detected = t.state.markers.clone();
    assert!(detected.len() >= 8, "{detected:?}");
    // One added, one removed, one moved.
    t.add_marker(30000);
    let added = t.state.placed[0];
    assert!(t.state.markers.contains(&added));
    let gone = detected[4];
    let i = t.state.markers.iter().position(|m| *m == gone).unwrap();
    t.remove_marker(i);
    let from = detected[6];
    let i = t.state.markers.iter().position(|m| *m == from).unwrap();
    t.state.markers[i] = from + 2000;
    t.marker_moved(i, from);
    let edited = t.state.markers.clone();
    for threshold in [0.01, 0.3, 0.5, 0.08] {
        detect(&mut t, threshold);
        let m = &t.state.markers;
        assert!(m.contains(&added), "{threshold}: the added one is gone");
        assert!(!m.contains(&gone), "{threshold}: the removed one is back");
        assert!(
            m.contains(&(from + 2000)) && !m.contains(&from),
            "{threshold}"
        );
        assert_eq!((m[0], *m.last().unwrap()), (0, 96000));
        assert!(m.windows(2).all(|w| w[0] < w[1]));
    }
    assert_eq!(t.state.markers, edited);
    // Four detections, then the three edits.
    for _ in 0..4 {
        t.undo();
    }
    assert_eq!(t.state.markers, edited);
    t.undo();
    t.undo();
    t.undo();
    assert_eq!(t.state.markers, detected);
    t.undo();
    assert!(t.state.markers.is_empty());
}
#[test]
fn a_loop_is_sliced_to_a_grid_without_detect() {
    let mut t = track();
    t.set_grid(t.equal_parts(16));
    assert_eq!(t.state.markers.len(), 17);
    assert!(t.state.markers.windows(2).all(|w| w[1] - w[0] == 6000));
    // Two seconds at 120 BPM are four beats.
    t.set_grid(t.at_tempo(120.0, 1.0));
    assert_eq!(t.state.markers, [0, 24000, 48000, 72000, 96000]);
    t.set_grid(t.at_tempo(123.0, 0.25));
    let step = 60.0 / 123.0 * 0.25 * 48000.0;
    for (i, m) in t.state.markers.iter().enumerate().take(16) {
        assert!((*m as f64 - i as f64 * step).abs() <= 0.5);
    }
    t.undo();
    assert_eq!(t.state.markers.len(), 5);
    assert!(t.at_tempo(0.0, 1.0).is_empty() && t.equal_parts(0).is_empty());
    let empty = Track::new(48000);
    assert_eq!(empty.equal_parts(4), [0; 4]);
}
#[test]
fn slices_are_split_and_merged_by_hand() {
    let mut t = track();
    t.set_grid(vec![]);
    assert_eq!(t.state.markers, [0, 96000]);
    t.select_slice(0);
    t.split_slice();
    assert_eq!(t.state.markers.len(), 3);
    let middle = t.state.markers[1];
    assert!(middle.abs_diff(48000) < 480);
    assert_eq!(t.state.selection, Some(0..middle));
    t.split_slice();
    assert_eq!(t.state.markers.len(), 4);
    t.merge_slice();
    t.merge_slice();
    assert_eq!(t.state.markers, [0, 96000]);
    assert_eq!(t.state.selection, Some(0..96000));
    // There is nothing to merge with.
    t.merge_slice();
    assert_eq!(t.state.markers, [0, 96000]);
    t.undo();
    assert_eq!(t.state.markers.len(), 3);
}
#[test]
fn hand_edits_follow_changes_in_length() {
    let mut t = track();
    t.set_grid(vec![]);
    t.add_marker(60000);
    let placed = t.state.placed[0];
    t.replace(0..10000, vec![0.0; 4000], false);
    assert_eq!(t.state.placed, [placed - 6000]);
    assert!(t.state.markers.contains(&(placed - 6000)));
}

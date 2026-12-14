use super::*;
use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};

/// The app without a window, an audio device or the user's data folder.
struct App {
    ctx: egui::Context,
    app: Databend,
    time: f64,
    /// What the last frame drew.
    shapes: Vec<egui::epaint::ClippedShape>,
}
impl App {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("databend-ui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self::open(dir)
    }
    fn open(dir: PathBuf) -> Self {
        let ctx = egui::Context::default();
        let app = Databend::build(&ctx, Err("none".into()), dir, WindowState::default());
        let mut app = Self {
            ctx,
            app,
            time: 0.0,
            shapes: vec![],
        };
        app.frames(3);
        app
    }
    /// Quits, and starts again with the same data folder.
    fn relaunch(mut self) -> Self {
        eframe::App::on_exit(&mut self.app, None);
        Self::open(self.app.data_dir.clone())
    }
    fn with_sound(name: &str) -> Self {
        let mut a = Self::new(name);
        let tone: Vec<f32> = (0..48000)
            .map(|i| 0.5 * (i as f32 * 0.05).sin() * (1.0 - (i % 6000) as f32 / 6000.0))
            .collect();
        a.app.editor.track.load(tone, 48000, "tone.wav".into());
        a.frames(2);
        a
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| self.app.frame(ctx, None));
        self.shapes = output.shapes;
    }
    /// Every text in the last frame, with its position.
    fn texts(&self) -> Vec<(String, Rect)> {
        let mut texts = vec![];
        for clipped in &self.shapes {
            collect(&clipped.shape, &mut texts);
        }
        texts
    }
    fn drop_file(&mut self, path: PathBuf) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            time: Some(self.time),
            dropped_files: vec![egui::DroppedFile {
                path: Some(path),
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = self.ctx.run(input, |ctx| self.app.frame(ctx, None));
        self.settle();
        self.frames(3);
    }
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame(vec![]);
        }
    }
    fn settle(&mut self) {
        for _ in 0..600 {
            self.frame(vec![]);
            if !self.app.busy() {
                self.frames(2);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("still busy: {}", self.app.progress);
    }
    fn find(&self, text: &str) -> Option<Rect> {
        self.texts()
            .into_iter()
            .rev()
            .find(|t| t.0 == text)
            .map(|t| t.1)
    }
    fn click_at(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        // Long enough apart not to count as a double click.
        self.time += 1.0;
        self.frames(2);
    }
    fn click(&mut self, text: &str) {
        let Some(rect) = self.find(text) else {
            let all: Vec<_> = self.texts().into_iter().map(|t| t.0).collect();
            panic!("no {text:?} among {all:?}");
        };
        self.click_at(rect.center());
    }
    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }
    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.frames(2);
    }
    fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.frame(vec![Event::Text(c.to_string())]);
        }
        self.frames(2);
    }
    /// Finds a processor in the P list and opens it.
    fn open_effect(&mut self, label: &str) {
        self.key(Key::P);
        self.write(label);
        self.key(Key::Enter);
        self.app.strip.query.clear();
        self.frames(2);
    }
}
fn collect(shape: &egui::Shape, texts: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => texts.push((
            t.galley.text().to_owned(),
            t.galley.rect.translate(t.pos.to_vec2()),
        )),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, texts)),
        _ => {}
    }
}

#[test]
fn random_changes_every_control_but_the_locked_ones() {
    let mut a = App::with_sound("random");
    a.open_effect("Formant Vowel");
    let modal = a.app.modal.as_ref().unwrap();
    assert_eq!(modal.processor.id, "formantFilter");
    let before = modal.params.clone();
    a.click("Random");
    let after = a.app.modal.as_ref().unwrap().params.clone();
    for key in ["vowel", "resonance", "mix"] {
        assert_ne!(before[key], after[key], "{key}");
    }
    // Clicking a control's name locks it.
    a.click("VOWEL FORMANT");
    assert!(a.find("VOWEL FORMANT ·L").is_some());
    let mut last = after.clone();
    for _ in 0..5 {
        a.click("Random");
        let now = a.app.modal.as_ref().unwrap().params.clone();
        assert_eq!(now["vowel"], after["vowel"]);
        let mix = |p: &Value| p["mix"].as_f64().unwrap();
        assert!((mix(&now) - mix(&last)).abs() > 1e-6);
        last = now;
    }
    // The lock is still there at the next launch.
    let dir = a.app.data_dir.clone();
    let again = a.relaunch();
    assert!(again.app.settings.locked["formantFilter"].contains("vowel"));
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn a_switches_between_dry_and_processed_in_the_dialog_only() {
    let mut a = App::with_sound("ab");
    a.key(Key::A);
    assert!(a.app.modal.is_none());
    a.open_effect("BitCrush");
    a.key(Key::A);
    assert!(a.app.modal.as_ref().unwrap().dry);
    a.click("Bent");
    assert!(!a.app.modal.as_ref().unwrap().dry);
    a.key(Key::Escape);
    a.settle();
    assert!(a.app.modal.is_none());
}
#[test]
fn a_processor_is_found_with_p_and_a_few_letters() {
    let mut a = App::with_sound("search");
    a.key(Key::P);
    a.write("kar");
    assert!(a.find("EFFECTS PROCESSORS").is_some());
    assert!(a.find("Found").is_some());
    a.key(Key::Enter);
    assert_eq!(a.app.modal.as_ref().unwrap().processor.id, "karplus");
    // The waveform stays usable while a processor is open.
    assert!(!a.app.dialog());
    // Letters that are shortcuts elsewhere are just typed.
    a.key(Key::P);
    a.app.strip.query.clear();
    a.write("granular t");
    a.key(Key::Enter);
    assert_eq!(a.app.modal.as_ref().unwrap().processor.id, "granStretch");
    // Escape closes it, and it stays closed.
    a.key(Key::Escape);
    a.frames(3);
    assert!(a.app.modal.is_none());
}
#[test]
fn the_processor_closes_after_bend_and_follows_undo_while_open() {
    let mut a = App::with_sound("stays");
    a.app.editor.track.state.selection = Some(1000..20000);
    a.click("Fold");
    a.click("Bend");
    a.settle();
    a.frames(3);
    assert!(a.app.modal.is_none());
    let bent = a.app.editor.track.state.audio.clone();
    // Opened again, it follows Undo to the sound under it.
    a.click("Fold");
    a.key_with(Key::Z, Modifiers::COMMAND);
    a.frames(2);
    let modal = a.app.modal.as_ref().unwrap();
    assert_eq!(modal.processor.id, "fold");
    assert!(std::sync::Arc::ptr_eq(
        modal.effect.source(),
        &a.app.editor.track.state.audio
    ));
    assert_ne!(a.app.editor.track.state.audio, bent);
}
#[test]
fn favourites_and_recents_come_first_and_are_remembered() {
    let mut a = App::with_sound("favourites");
    a.click("Time");
    let text = a.find("Ring Mod").unwrap();
    // The star is at the right end of the tile.
    a.click_at(Pos2::new(text.right() + 9.0, text.center().y));
    assert_eq!(a.app.settings.favourites, ["ring"]);
    assert!(a.app.modal.is_none());
    a.click("Degrade");
    a.click("Fold");
    a.click("Bend");
    a.settle();
    assert_eq!(a.app.settings.recent, ["fold"]);
    let dir = a.app.data_dir.clone();
    let mut again = a.relaunch();
    again.click("★ Favourites");
    again.click("Ring Mod");
    assert_eq!(again.app.modal.as_ref().unwrap().processor.id, "ring");
    again.click("Recent");
    let all: Vec<_> = again.texts().into_iter().map(|t| t.0).collect();
    assert!(again.find("Fold").is_some(), "{all:?}");
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn the_fonts_have_the_symbols_the_interface_uses() {
    let a = App::new("glyphs");
    let font = FontId::proportional(12.0);
    for c in "★☆✂◀▶⟲½×⤴⤵↑↓↙→▼▲".chars() {
        assert!(a.ctx.fonts(|f| f.has_glyph(&font, c)), "{c}");
    }
}
#[test]
fn slices_are_made_and_edited_with_the_controls() {
    let mut a = App::with_sound("slices");
    a.key(Key::T);
    a.settle();
    assert!(a.app.editor.track.slices);
    a.click("Grid");
    a.click("Slice");
    assert_eq!(a.app.editor.track.state.markers.len(), 17);
    // Slices that are there are not detected over when they are shown again.
    a.key(Key::T);
    a.key(Key::T);
    a.settle();
    assert_eq!(a.app.editor.track.state.markers.len(), 17);
    a.app.editor.track.select_slice(3);
    a.frames(2);
    a.click("Merge");
    assert_eq!(a.app.editor.track.state.markers.len(), 16);
    a.click("Split");
    assert_eq!(a.app.editor.track.state.markers.len(), 17);
    a.app.playhead = 1500;
    a.key(Key::M);
    assert_eq!(a.app.editor.track.state.markers.len(), 18);
    a.click("Grid");
    a.click("Clear");
    assert_eq!(a.app.editor.track.state.markers, [0, 48000]);
    a.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(a.app.editor.track.state.markers.len(), 18);
}
#[test]
fn kit_settings_are_kept_between_launches() {
    let mut a = App::with_sound("kit");
    a.app.open_kit();
    a.frames(4);
    a.click("Normalise each slice");
    let dir = a.app.data_dir.clone();
    let out = dir.join("out");
    a.app.export_kit(out.clone(), &a.ctx.clone());
    a.settle();
    assert!(out.join("tone kit/tone_01.wav").exists());
    let again = a.relaunch();
    assert!(again.app.settings.kit.normalise);
    assert_eq!(again.app.settings.kit.folder, Some(out));
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn every_slice_is_processed_from_the_toolbar() {
    let mut a = App::with_sound("each");
    let track = &mut a.app.editor.track;
    track.set_grid(track.equal_parts(8));
    track.slices = true;
    track.select_slice(2);
    let before = track.state.audio.clone();
    a.frames(2);
    a.key(Key::L);
    assert!(a.app.editor.track.is_locked(2));
    a.click("Each Slice");
    assert!(a.find("8 slices, 1 locked").is_some());
    a.click("Reroll");
    a.click("Bend");
    a.settle();
    let state = &a.app.editor.track.state;
    assert_ne!(state.audio, before);
    assert_eq!(state.markers.len(), 9);
    assert!(a.app.editor.track.is_locked(2));
    a.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(a.app.editor.track.state.audio, before);
}
#[test]
fn a_chain_is_rolled_partly_rerolled_and_committed_as_one_step() {
    let mut a = App::with_sound("chain");
    a.app.editor.track.state.selection = Some(5000..40000);
    let before = a.app.editor.track.state.audio.clone();
    let steps = a.app.editor.track.history.len();
    a.key(Key::C);
    let chain = |a: &App| a.app.modal.as_ref().unwrap().chain.clone();
    let first = chain(&a);
    assert_eq!(first.len(), 3);
    let all: Vec<_> = a.texts().into_iter().map(|t| t.0).collect();
    for step in &first {
        assert!(
            a.texts().iter().any(|t| t.0.ends_with(&step.describe().0)),
            "{all:?}"
        );
    }
    // The first Reroll button belongs to the first step.
    let reroll = a.texts().into_iter().find(|t| t.0 == "Reroll").unwrap().1;
    a.click_at(reroll.center());
    let second = chain(&a);
    assert_ne!(second[0], first[0]);
    assert_eq!(second[1..], first[1..]);
    a.click("Reroll All");
    let third = chain(&a);
    assert!(third.iter().zip(&second).all(|(x, y)| x != y));
    // A chain whose result is known, for the rest.
    let step = |id: &str| crate::audition::Step {
        id: id.into(),
        params: serde_json::json!({"gain":10,"folds":5}),
        seed: 1,
    };
    a.app.modal.as_mut().unwrap().chain = vec![step("reverse"), step("fold"), step("reverse")];
    a.frames(2);
    a.click("Bend");
    a.settle();
    let track = &a.app.editor.track;
    assert_eq!(track.history.len(), steps + 1);
    let region = before.slice(5000..40000);
    let expected = step("fold").render(&region, 48000, true).unwrap();
    for i in 200..34800 {
        let got = track.state.audio.channel(0)[5000 + i];
        assert!((got - expected.channel(0)[i]).abs() < 1e-3, "{i}");
    }
    a.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(a.app.editor.track.state.audio, before);
}
#[test]
fn any_dropped_file_opens_as_sound_and_the_preview_follows_the_format() {
    let mut a = App::with_sound("raw");
    let path = a.app.data_dir.join("picture.png");
    std::fs::create_dir_all(&a.app.data_dir).unwrap();
    std::fs::write(
        &path,
        (0..30000).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    a.drop_file(path);
    let preview = |a: &App| a.app.raw.as_ref().unwrap().preview.clone();
    assert_eq!(preview(&a).len(), 30000);
    let first = preview(&a);
    a.click("Signed");
    assert_ne!(preview(&a), first);
    a.click("16 bit");
    assert_eq!(preview(&a).len(), 15000);
    let little = preview(&a);
    a.click("Big endian");
    assert_ne!(preview(&a), little);
    a.click("Stereo");
    assert_eq!(preview(&a).len(), 7500);
    a.click("Load");
    a.settle();
    let state = &a.app.editor.track.state;
    assert!(state.audio.is_stereo());
    assert_eq!(
        (state.audio.len(), state.name.as_str()),
        (7500, "picture.png")
    );
    assert!(a.app.raw.is_none());
    a.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(a.app.editor.track.state.name, "tone.wav");
    // An audio file still opens as one.
    let wav = a.app.data_dir.join("tone.wav");
    crate::wav::write(&wav, &vec![0.5; 100].into(), 22050).unwrap();
    a.drop_file(wav);
    assert!(a.app.raw.is_none());
    assert_eq!(a.app.editor.sample_rate(), 22050);
    let _ = std::fs::remove_dir_all(a.app.data_dir.clone());
}
#[test]
fn the_edit_and_slices_tabs_switch_mode() {
    let mut a = App::with_sound("tabs");
    a.click("SLICES");
    a.settle();
    assert!(a.app.editor.track.slices);
    // Clicking the tab that is on changes nothing.
    a.click("SLICES");
    a.settle();
    assert!(a.app.editor.track.slices);
    a.click("EDIT");
    a.settle();
    assert!(!a.app.editor.track.slices);
}
#[test]
fn the_strip_folds_and_p_still_opens_the_processor_list() {
    let mut a = App::with_sound("fold");
    assert!(a.find("FAMILY").is_some());
    a.click("▼");
    assert!(a.app.settings.strip_folded);
    assert!(a.find("FAMILY").is_none());
    // Folding is remembered.
    let mut a = a.relaunch();
    a.app
        .editor
        .track
        .load(vec![0.3; 48000], 48000, "x.wav".into());
    a.frames(2);
    assert!(a.app.settings.strip_folded);
    // P opens the list; a pick opens its settings above the folded strip.
    a.key(Key::P);
    assert!(a.find("EFFECTS PROCESSORS").is_some());
    a.click("Rate Crush");
    assert!(!a.app.fx.open);
    assert_eq!(a.app.modal.as_ref().unwrap().processor.id, "rateCrush");
    assert!(a.find("Bend").is_some());
    // Escape closes the list without touching the open processor.
    a.key(Key::P);
    a.key(Key::Escape);
    assert!(!a.app.fx.open);
    assert!(a.app.modal.is_some());
    a.click("▲  PROCESSORS");
    assert!(!a.app.settings.strip_folded);
    assert!(a.find("FAMILY").is_some());
    // P works with the strip open too.
    a.key(Key::P);
    assert!(a.find("EFFECTS PROCESSORS").is_some());
}
#[test]
fn the_floating_settings_close_after_bend() {
    let mut a = App::with_sound("float-bend");
    a.click("▼");
    a.open_effect("BitCrush");
    assert!(a.app.modal.is_some());
    a.click("Bend");
    a.settle();
    a.frames(3);
    assert!(a.app.modal.is_none());
    assert_ne!(a.app.editor.track.state.audio.len(), 0);
    // The open strip closes it too.
    a.click("▲  PROCESSORS");
    a.open_effect("BitCrush");
    a.click("Bend");
    a.settle();
    a.frames(3);
    assert!(a.app.modal.is_none());
}
#[test]
fn enter_bends_from_anywhere() {
    let mut a = App::with_sound("enter");
    let before = a.app.editor.track.state.audio.clone();
    a.open_effect("BitCrush");
    assert!(a.app.modal.is_some());
    // Wherever the pointer last was, even on the waveform.
    a.click_at(Pos2::new(700.0, 300.0));
    a.key(Key::Enter);
    a.settle();
    a.frames(3);
    assert!(a.app.modal.is_none());
    assert_ne!(a.app.editor.track.state.audio, before);
    // With nothing open, Enter does nothing.
    let after = a.app.editor.track.state.audio.clone();
    a.key(Key::Enter);
    a.settle();
    assert_eq!(a.app.editor.track.state.audio, after);
    // In the P list, Enter still picks.
    a.key(Key::P);
    a.write("rate cr");
    a.key(Key::Enter);
    assert_eq!(a.app.modal.as_ref().unwrap().processor.id, "rateCrush");
    assert_eq!(a.app.editor.track.state.audio, after);
}

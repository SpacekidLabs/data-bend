use super::*;
use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};

/// The app without a window, an audio device or the user's data folder.
struct App {
    ctx: egui::Context,
    app: Databend,
    time: f64,
    /// Every text drawn in the last frame, with its position.
    texts: Vec<(String, Rect)>,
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
            texts: vec![],
        };
        app.frames(3);
        app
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
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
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
        self.texts.iter().rev().find(|t| t.0 == text).map(|t| t.1)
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
            let all: Vec<_> = self.texts.iter().map(|t| t.0.as_str()).collect();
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
    fn open_effect(&mut self, label: &str) {
        self.key(Key::P);
        self.click(label);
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
    a.open_effect("Bytebeat Shaper");
    let modal = a.app.modal.as_ref().unwrap();
    assert_eq!(modal.processor.id, "bytebeat");
    let before = modal.params.clone();
    a.click("Random");
    let after = a.app.modal.as_ref().unwrap().params.clone();
    for key in ["mode", "shift", "mix"] {
        assert_ne!(before[key], after[key], "{key}");
    }
    // The first lock belongs to the first control, the menu.
    let lock = a.texts.iter().find(|t| t.0 == "Lock").unwrap().1;
    a.click_at(lock.center());
    for _ in 0..5 {
        a.click("Random");
        let now = &a.app.modal.as_ref().unwrap().params;
        assert_eq!(now["mode"], after["mode"]);
    }
    assert_ne!(a.app.modal.as_ref().unwrap().params["mix"], after["mix"]);
    // The lock is still there at the next launch.
    let dir = a.app.data_dir.clone();
    let again = App::open(dir.clone());
    assert!(again.app.settings.locked["bytebeat"].contains("mode"));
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
    a.click("Dry");
    assert!(!a.app.modal.as_ref().unwrap().dry);
    assert!(a.find("Processed").is_some());
    a.key(Key::Escape);
    a.settle();
    assert!(a.app.modal.is_none());
}

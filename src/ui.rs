use crate::{
    audio::Audio,
    audition::EffectSession,
    catalog::{self, Processor},
    dsp,
    editor::Editor,
    wav,
};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const BG: Color32 = Color32::from_rgb(7, 7, 9);
const SURFACE: Color32 = Color32::from_rgb(18, 18, 22);
const BORDER: Color32 = Color32::from_rgb(36, 36, 44);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const TEXT: Color32 = Color32::from_rgb(241, 242, 246);
const MUTED: Color32 = Color32::from_rgb(140, 142, 154);
fn seed() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u32
}
fn button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(label).size(12.5)).min_size(Vec2::new(0.0, 30.0)))
}
fn accent_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(BG).size(12.5))
            .fill(AMBER)
            .min_size(Vec2::new(0.0, 30.0)),
    )
}
fn recovery_path() -> PathBuf {
    if let Some(path) = std::env::var_os("DATABEND_DATA_DIR") {
        return PathBuf::from(path);
    }
    let base = if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(".local/share")
            })
    };
    base.join("DATABEND")
}
fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "jakarta".into(),
        egui::FontData::from_static(include_bytes!("../assets/PlusJakartaSans.ttf")).into(),
    );
    fonts.font_data.insert(
        "jetbrains".into(),
        egui::FontData::from_static(include_bytes!("../assets/JetBrainsMono.ttf")).into(),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "jakarta".into());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(0, "jetbrains".into());
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.panel_fill = SURFACE;
    style.visuals.window_fill = SURFACE;
    style.visuals.extreme_bg_color = BG;
    style.visuals.faint_bg_color = Color32::from_rgb(25, 25, 33);
    style.visuals.window_stroke = Stroke::new(1.0, BORDER);
    style.visuals.window_corner_radius = 3.into();
    style.visuals.selection.bg_fill = AMBER.gamma_multiply(0.25);
    style.visuals.selection.stroke = Stroke::new(1.0, AMBER);
    for w in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        w.corner_radius = 3.into();
        w.bg_stroke = Stroke::new(1.0, BORDER);
        w.fg_stroke = Stroke::new(1.0, TEXT);
        w.bg_fill = Color32::from_rgb(25, 25, 33);
        w.weak_bg_fill = SURFACE;
    }
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(34, 34, 43);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(34, 34, 43);
    style.visuals.widgets.active.bg_fill = AMBER;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, BG);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.item_spacing = Vec2::new(8.0, 10.0);
    style.spacing.slider_width = 240.0;
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::proportional(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, FontId::monospace(11.0));
    ctx.set_style(style);
}
struct Modal {
    processor: Processor,
    params: Value,
    effect: EffectSession,
    track: usize,
    range: std::ops::Range<usize>,
    preview_due: Instant,
}
enum Job {
    Audition {
        revision: u64,
        result: Result<Arc<Vec<f32>>, String>,
    },
    Processed {
        audio: Vec<f32>,
        range: std::ops::Range<usize>,
        track: usize,
        adjust: bool,
    },
    Loaded {
        audio: Vec<f32>,
        name: String,
        preview: bool,
    },
    Saved(String),
    Markers(Vec<usize>),
}
type JobResult = (u64, Result<Job, String>);
#[derive(Clone, Copy)]
enum Drag {
    Selection(usize),
    Start,
    End,
    FadeIn,
    FadeOut,
    Marker(usize),
    Pan([f64; 2]),
    Gate(f32),
}
#[derive(Default)]
struct Cache {
    audio: Option<Arc<Vec<f32>>>,
    buckets: Vec<(f32, f32, f64)>,
}
impl Cache {
    fn update(&mut self, a: &Arc<Vec<f32>>) {
        if self.audio.as_ref().is_some_and(|old| Arc::ptr_eq(old, a)) {
            return;
        }
        self.audio = Some(a.clone());
        self.buckets = a
            .chunks(128)
            .map(|c| {
                c.iter().fold((1.0f32, -1.0f32, 0.0), |(lo, hi, sum), &v| {
                    (lo.min(v), hi.max(v), sum + (v as f64).powi(2))
                })
            })
            .collect();
    }
    fn peaks(&self, a: &[f32], start: usize, end: usize) -> (f32, f32, f32) {
        let end = end.min(a.len());
        let start = start.min(end);
        let (mut lo, mut hi, mut sum) = (1.0f32, -1.0f32, 0.0f64);
        let mut i = start;
        while i < end {
            if i % 128 == 0 && i + 128 <= end {
                let (l, h, s) = self.buckets[i / 128];
                lo = lo.min(l);
                hi = hi.max(h);
                sum += s;
                i += 128;
            } else {
                let v = a[i];
                lo = lo.min(v);
                hi = hi.max(v);
                sum += (v as f64).powi(2);
                i += 1;
            }
        }
        if end == start {
            (0.0, 0.0, 0.0)
        } else {
            (lo, hi, (sum / (end - start) as f64).sqrt() as f32)
        }
    }
}

pub struct Databend {
    editor: Editor,
    audio: Option<Audio>,
    status: String,
    status_until: Instant,
    processors: Vec<Processor>,
    menu: bool,
    modal: Option<Modal>,
    browser: bool,
    files: Vec<PathBuf>,
    tracks_mode: bool,
    clear_confirm: bool,
    pending: Option<mpsc::Receiver<JobResult>>,
    generation: u64,
    progress: String,
    drag: Option<Drag>,
    drag_origin: Pos2,
    gate_ratio: f64,
    playhead: usize,
    preview: bool,
    caches: Vec<Cache>,
    persistence: PathBuf,
    save_sender: mpsc::Sender<Option<Editor>>,
    save_thread: Option<std::thread::JoinHandle<()>>,
    persist_error: mpsc::Receiver<String>,
    dirty: bool,
    last_save: Instant,
}
impl Databend {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        theme(&cc.egui_ctx);
        let (audio, error) = match Audio::new() {
            Ok(a) => (Some(a), None),
            Err(e) => (None, Some(e)),
        };
        let rate = audio.as_ref().map_or(44100, |a| a.rate);
        let persistence = recovery_path();
        let mut editor = std::fs::read(persistence.join("recovery.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Editor>(&bytes).ok())
            .unwrap_or_else(|| Editor::new(rate));
        editor.restore();
        let (tx, rx) = mpsc::channel::<Option<Editor>>();
        let (errtx, persist_error) = mpsc::channel();
        let dir = persistence.clone();
        let save_thread = std::thread::spawn(move || {
            while let Ok(Some(mut state)) = rx.recv() {
                while let Ok(next) = rx.try_recv() {
                    match next {
                        Some(s) => state = s,
                        None => return,
                    }
                }
                let result = (|| {
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let bytes = serde_json::to_vec(&state).map_err(|e| e.to_string())?;
                    wav::atomic_write(&dir.join("recovery.json"), &bytes).map_err(|e| e.to_string())
                })();
                if let Err(e) = result {
                    let _ = errtx.send(e);
                }
            }
        });
        let mut app = Self {
            editor,
            audio,
            status: error
                .map(|e| format!("Audio unavailable: {e}"))
                .unwrap_or("Ready".into()),
            status_until: Instant::now() + Duration::from_secs(10),
            processors: catalog::processors(),
            menu: false,
            modal: None,
            browser: false,
            files: vec![],
            tracks_mode: false,
            clear_confirm: false,
            pending: None,
            generation: 0,
            progress: String::new(),
            drag: None,
            drag_origin: Pos2::ZERO,
            gate_ratio: 0.0,
            playhead: 0,
            preview: false,
            caches: (0..4).map(|_| Cache::default()).collect(),
            persistence,
            save_sender: tx,
            save_thread: Some(save_thread),
            persist_error,
            dirty: false,
            last_save: Instant::now(),
        };
        app.refresh_folder();
        if let Some(path) = file {
            app.load(path, false, &cc.egui_ctx);
        }
        app
    }
    fn status(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_until = Instant::now() + Duration::from_secs(4);
    }
    fn busy(&self) -> bool {
        self.pending.is_some()
    }
    fn stop(&mut self) {
        if let Some(a) = &self.audio {
            a.stop();
        }
        self.preview = false;
    }
    fn playing(&self) -> bool {
        self.audio.as_ref().is_some_and(Audio::is_playing)
    }
    fn play(&mut self) {
        if self.playing() {
            self.stop();
            self.status("Stopped");
            return;
        }
        let Some(audio) = &self.audio else {
            self.status("No audio output device");
            return;
        };
        let sr = self.editor.sample_rate;
        if self.tracks_mode {
            let mix = self.editor.mixdown(true);
            let len = mix.len() / 2;
            audio.play(Arc::new(mix), sr, 2, self.playhead, len, None);
        } else {
            let t = self.editor.track();
            let r = t.range(sr);
            let has_loop = r.len() != t.state.audio.len() || t.state.selection.is_some();
            let start = if has_loop {
                if self.playhead >= r.start && self.playhead < r.end && !t.slices {
                    self.playhead
                } else {
                    r.start
                }
            } else {
                self.playhead.min(t.state.audio.len().saturating_sub(1))
            };
            audio.play(
                t.state.audio.clone(),
                sr,
                1,
                start,
                r.end,
                if has_loop && !t.slices {
                    Some(r.start)
                } else {
                    None
                },
            );
        }
        self.preview = false;
        self.status("Playing");
    }
    fn task(
        &mut self,
        label: &str,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<Job, String> + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.progress = label.into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .unwrap_or_else(|_| Err("Processing failed; original audio is unchanged".into()));
            let _ = tx.send((generation, result));
            ctx.request_repaint();
        });
    }
    fn process(&mut self, id: &str, params: Value, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        self.stop();
        let track = self.editor.active;
        let range = self.editor.track().range(self.editor.sample_rate);
        let request = EffectSession::new(
            id.into(),
            params,
            self.editor.track().state.audio.clone(),
            range.clone(),
            self.editor.sample_rate,
            seed(),
        )
        .commit_request();
        self.task("Processing...", ctx, move || {
            Ok(Job::Processed {
                audio: (*request.render()?).clone(),
                range,
                track,
                adjust: false,
            })
        });
    }
    fn pitch(&mut self, rate: f64, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        if self.editor.track().state.selection.is_none() {
            self.status("Select a region to pitch/time shift");
            return;
        }
        self.stop();
        let track = self.editor.active;
        let range = self.editor.track().range(self.editor.sample_rate);
        let input = self.editor.track().state.audio.clone();
        self.task("Pitch Shifting...", ctx, move || {
            Ok(Job::Processed {
                audio: dsp::resample(&input[range.clone()], rate),
                range,
                track,
                adjust: true,
            })
        });
    }
    fn load(&mut self, path: PathBuf, preview: bool, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        self.stop();
        let sr = self.editor.sample_rate;
        self.task(
            if preview {
                "Loading sample preview..."
            } else {
                "Loading audio..."
            },
            ctx,
            move || {
                let audio = crate::audio::decode(&path, sr)?;
                Ok(Job::Loaded {
                    audio,
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    preview,
                })
            },
        );
    }
    fn open_file(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Audio Files",
                &["wav", "mp3", "ogg", "flac", "aac", "m4a", "mpeg"],
            )
            .pick_file()
        {
            self.load(path, false, ctx);
        }
    }
    fn export(&mut self, ctx: &egui::Context) {
        if self.editor.track().state.audio.is_empty() {
            self.status("Load a file first");
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Export Audio File")
            .set_file_name(format!("databend_export_{}.wav", seed()))
            .add_filter("WAV Audio", &["wav"])
            .save_file()
        {
            let audio = self.editor.track().state.audio.clone();
            let sr = self.editor.sample_rate;
            self.task("Exporting...", ctx, move || {
                wav::write(&path, &audio, sr)?;
                Ok(Job::Saved(format!("Exported {}", path.display())))
            })
        }
    }
    fn export_kit(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Select Kit Export Folder")
            .pick_folder()
        {
            let t = self.editor.track().clone();
            let sr = self.editor.sample_rate;
            self.task("Exporting Kit...", ctx, move || {
                let markers = if t.state.markers.len() > 1 {
                    t.state.markers
                } else {
                    vec![0, t.state.audio.len()]
                };
                for (i, _) in markers.windows(2).enumerate() {
                    let name = dir.join(format!("databend_slice_{:03}.wav", i + 1));
                    if name.exists() {
                        return Err(format!(
                            "{} already exists; choose an empty folder",
                            name.display()
                        ));
                    }
                }
                for (i, w) in markers.windows(2).enumerate() {
                    wav::write(
                        &dir.join(format!("databend_slice_{:03}.wav", i + 1)),
                        &t.state.audio[w[0]..w[1]],
                        sr,
                    )?;
                }
                Ok(Job::Saved(format!("Exported {} slices", markers.len() - 1)))
            })
        }
    }
    fn poll(&mut self) {
        let result = self.pending.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some((generation, result)) = result {
            self.pending = None;
            if generation != self.generation {
                return;
            }
            match result {
                Err(e) => self.status(e),
                Ok(job) => match job {
                    Job::Audition { revision, result } => {
                        let result = self
                            .modal
                            .as_mut()
                            .and_then(|m| m.effect.finish(revision, result));
                        match result {
                            Some(Ok(audio)) => {
                                if let Some(a) = &self.audio {
                                    let len = audio.len();
                                    a.play(audio, self.editor.sample_rate, 1, 0, len, Some(0));
                                    self.preview = true;
                                    self.status("Auditioning effect");
                                }
                            }
                            Some(Err(error)) => {
                                self.stop();
                                self.status(error);
                            }
                            None => {}
                        }
                    }
                    Job::Processed {
                        audio,
                        range,
                        track,
                        adjust,
                    } => {
                        self.editor.tracks[track].replace(range, audio, adjust);
                        self.dirty = true;
                        self.status("Processed");
                    }
                    Job::Loaded {
                        audio,
                        name,
                        preview,
                    } => {
                        if preview {
                            let len = audio.len();
                            if let Some(a) = &self.audio {
                                a.play(Arc::new(audio), self.editor.sample_rate, 1, 0, len, None);
                                self.preview = true;
                            }
                            self.status(format!("Auditioning {name}"));
                        } else {
                            self.editor.track_mut().load(audio, name.clone());
                            self.playhead = 0;
                            self.browser = false;
                            self.dirty = true;
                            self.status(format!("Loaded: {name}"));
                        }
                    }
                    Job::Saved(message) => self.status(message),
                    Job::Markers(markers) => {
                        self.editor.track_mut().state.markers = markers;
                        self.editor.track_mut().slices = true;
                        self.dirty = true;
                        self.status("Slices detected");
                    }
                },
            }
        }
    }
    fn toggle_slices(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        if self.editor.track().slices {
            self.editor.track_mut().slices = false;
            self.editor.track_mut().state.selection = None;
            return;
        }
        self.detect(ctx);
    }
    fn detect(&mut self, ctx: &egui::Context) {
        let audio = self.editor.track().state.audio.clone();
        if audio.is_empty() {
            self.status("Load a file first");
            return;
        }
        let sr = self.editor.sample_rate;
        let threshold = self.editor.threshold;
        self.task("Detecting transients...", ctx, move || {
            let mut m = dsp::detect_transients(&audio, sr, threshold);
            m.insert(0, 0);
            m.push(audio.len());
            m.sort_unstable();
            m.dedup();
            Ok(Job::Markers(m))
        });
    }
    fn refresh_folder(&mut self) {
        self.files = self
            .editor
            .sample_folder
            .as_ref()
            .and_then(|p| std::fs::read_dir(p).ok())
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.extension().is_some_and(|e| {
                                ["wav", "mp3", "ogg", "flac", "aac", "m4a", "mpeg"]
                                    .contains(&e.to_string_lossy().to_lowercase().as_str())
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.files.sort();
    }
    fn navigate_slice(&mut self, delta: isize) {
        let t = self.editor.track_mut();
        let count = t.state.markers.len().saturating_sub(1);
        if count == 0 {
            return;
        }
        let index =
            (t.selected_slice().unwrap_or(0) as isize + delta).rem_euclid(count as isize) as usize;
        t.select_slice(index);
        self.stop();
        self.play();
    }
    fn cancel_modal(&mut self) {
        self.generation += 1;
        self.modal = None;
        self.stop();
        self.status("Effect cancelled");
    }
    fn header(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("header")
            .exact_height(56.0)
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(20, 12))
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let logo = Rect::from_min_size(rect.min, Vec2::new(155.0, 32.0));
                let p = ui.painter();
                p.text(
                    logo.left_center(),
                    Align2::LEFT_CENTER,
                    "DATA",
                    FontId::proportional(18.0),
                    AMBER,
                );
                p.text(
                    logo.left_center() + Vec2::new(50.0, 0.0),
                    Align2::LEFT_CENTER,
                    "BEND",
                    FontId::proportional(18.0),
                    TEXT,
                );
                let logo_response = ui.interact(logo, ui.id().with("logo"), Sense::click());
                logo_response.context_menu(|ui| {
                    if button(ui, "Multi-track view").clicked() {
                        self.tracks_mode = !self.tracks_mode;
                        ui.close_menu();
                    }
                    if button(ui, "Export Slice Kit").clicked() {
                        self.export_kit(ctx);
                        ui.close_menu();
                    }
                    if button(ui, "Destroy Selection").clicked() {
                        self.process("destroy", serde_json::json!({}), ctx);
                        ui.close_menu();
                    }
                    if button(ui, "Toggle Fullscreen").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                            !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                        ));
                        ui.close_menu();
                    }
                });
                let center_width = if self.editor.track().slices {
                    760.0
                } else {
                    650.0
                };
                let start = rect.center().x - center_width / 2.0;
                let controls = Rect::from_min_size(
                    Pos2::new(start.max(logo.right() + 16.0), rect.top()),
                    Vec2::new(center_width, 32.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(controls), |ui| {
                    if self.busy()
                        || self.modal.is_some()
                        || self.browser
                        || self.menu
                        || self.clear_confirm
                    {
                        ui.disable();
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if icon_button(
                            ui,
                            if self.playing() { "pause" } else { "play" },
                            "Play / Pause (Space)",
                            self.playing(),
                        )
                        .clicked()
                        {
                            self.play();
                        }
                        if icon_button(ui, "stop", "Stop Playback", false).clicked() {
                            self.stop();
                            self.playhead = self
                                .editor
                                .track()
                                .state
                                .selection
                                .as_ref()
                                .map_or(0, |r| r.start);
                            self.status("Stopped");
                        }
                        ui.add_space(12.0);
                        if button(ui, "FX")
                            .on_hover_text("Toggle Processors (P)")
                            .clicked()
                        {
                            self.menu = !self.menu;
                        }
                        if button(ui, "✂ Slices")
                            .on_hover_text("Toggle Transient Slices (T)")
                            .clicked()
                        {
                            self.toggle_slices(ctx);
                        }
                        if self.editor.track().slices {
                            ui.spacing_mut().slider_width = 75.0;
                            let r = ui.add(
                                egui::Slider::new(&mut self.editor.threshold, 0.01..=0.5)
                                    .step_by(0.01)
                                    .show_value(false),
                            );
                            if r.drag_stopped() || r.changed() && !r.dragged() {
                                self.detect(ctx);
                            }
                        }
                        if button(ui, "Export")
                            .on_hover_text("Export as WAV (Cmd+S)")
                            .clicked()
                        {
                            self.export(ctx);
                        }
                        let drag = ui
                            .add(
                                egui::Button::new("Drag")
                                    .sense(Sense::click_and_drag())
                                    .min_size(Vec2::new(0.0, 30.0)),
                            )
                            .on_hover_text("Drag to DAW");
                        if drag.drag_started() {
                            self.start_drag(frame);
                        }
                        ui.add_space(12.0);
                        if icon_button(ui, "folder", "Load Audio File", false).clicked() {
                            self.open_file(ctx);
                        }
                        if icon_button(ui, "clear", "Clear Track", false).clicked()
                            && !self.editor.track().state.audio.is_empty()
                        {
                            self.clear_confirm = true;
                        }
                        if icon_button(ui, "copy", "Duplicate Selection (Cmd+D)", false).clicked() {
                            self.stop();
                            let sr = self.editor.sample_rate;
                            self.editor.track_mut().duplicate(sr);
                            self.dirty = true;
                        }
                        if icon_button(ui, "delete", "Delete Selection (Backspace)", false)
                            .clicked()
                        {
                            self.stop();
                            let sr = self.editor.sample_rate;
                            self.editor.track_mut().delete(sr);
                            self.dirty = true;
                        }
                        ui.add_space(12.0);
                        if icon_button(ui, "undo", "Undo (Cmd+Z)", false).clicked() {
                            self.stop();
                            self.editor.track_mut().undo();
                            self.dirty = true;
                        }
                        if icon_button(ui, "redo", "Redo (Cmd+Y)", false).clicked() {
                            self.stop();
                            self.editor.track_mut().redo();
                            self.dirty = true;
                        }
                    });
                });
                let available = rect.right() - controls.right() - 12.0;
                if available > 85.0 {
                    let status = Rect::from_min_max(
                        Pos2::new(controls.right() + 12.0, rect.top()),
                        rect.right_bottom(),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(status), |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(self.status.to_uppercase())
                                        .monospace()
                                        .size(11.0),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&self.status);
                            ui.label(RichText::new("STATUS:").monospace().size(11.0).color(MUTED));
                        });
                    });
                }
            });
    }
    fn start_drag(&mut self, frame: &eframe::Frame) {
        let t = self.editor.track();
        let range = t.range(self.editor.sample_rate);
        if range.is_empty() {
            return;
        }
        let path = std::env::temp_dir().join(format!("databend_loop_{}.wav", seed()));
        match wav::write(&path, &t.state.audio[range], self.editor.sample_rate)
            .and_then(|_| native_drag(frame, &path))
        {
            Ok(()) => self.status("Dragging WAV to DAW"),
            Err(e) => self.status(e),
        }
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut action = None;
        ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            for (key, tag) in [
                (egui::Key::S, "export"),
                (egui::Key::O, "load"),
                (egui::Key::D, "duplicate"),
                (egui::Key::R, "reverse"),
                (egui::Key::Y, "redo"),
            ] {
                if i.consume_key(cmd, key) {
                    action = Some(tag);
                }
            }
            if i.consume_key(egui::Modifiers { shift: true, ..cmd }, egui::Key::Z) {
                action = Some("redo");
            } else if i.consume_key(cmd, egui::Key::Z) {
                action = Some("undo");
            }
            for (key, tag) in [
                (egui::Key::Space, "play"),
                (egui::Key::P, "fx"),
                (egui::Key::T, "slices"),
                (egui::Key::Escape, "escape"),
                (egui::Key::Backspace, "delete"),
                (egui::Key::Delete, "delete"),
                (egui::Key::ArrowUp, "pitchUp"),
                (egui::Key::ArrowDown, "pitchDown"),
                (egui::Key::ArrowLeft, "previous"),
                (egui::Key::ArrowRight, "next"),
                (egui::Key::R, "reverse"),
                (egui::Key::F11, "fullscreen"),
            ] {
                if i.consume_key(egui::Modifiers::NONE, key) {
                    action = Some(tag);
                }
            }
        });
        if action == Some("escape") {
            if self.modal.is_some() {
                self.cancel_modal();
            } else {
                self.menu = false;
                self.browser = false;
                self.stop();
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            return;
        }
        if self.modal.is_some() && action == Some("play") {
            if let Some(modal) = &mut self.modal {
                modal.effect.stop();
            }
            self.stop();
            self.status("Audition stopped");
            return;
        }
        if self.busy() || self.clear_confirm {
            return;
        }
        if self.modal.is_some() || self.browser {
            if action == Some("play") {
                self.stop();
            }
            return;
        }
        match action {
            Some("play") => self.play(),
            Some("fx") => self.menu = !self.menu,
            Some("load") => self.open_file(ctx),
            Some("export") => self.export(ctx),
            Some("slices") => self.toggle_slices(ctx),
            Some("reverse") => self.process("reverse", serde_json::json!({}), ctx),
            Some("pitchUp") => self.pitch(1.059463094, ctx),
            Some("pitchDown") => self.pitch(1.0 / 1.059463094, ctx),
            Some("previous") => self.navigate_slice(-1),
            Some("next") => self.navigate_slice(1),
            Some("undo") => {
                self.stop();
                self.editor.track_mut().undo();
                self.dirty = true;
            }
            Some("redo") => {
                self.stop();
                self.editor.track_mut().redo();
                self.dirty = true;
            }
            Some("duplicate") => {
                self.stop();
                let sr = self.editor.sample_rate;
                self.editor.track_mut().duplicate(sr);
                self.dirty = true;
            }
            Some("delete") => {
                self.stop();
                let sr = self.editor.sample_rate;
                self.editor.track_mut().delete(sr);
                self.dirty = true;
            }
            Some("fullscreen") => ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
            )),
            _ => {}
        }
    }
    fn processor_menu(&mut self, ctx: &egui::Context) {
        if !self.menu || self.modal.is_some() {
            return;
        }
        shade(ctx, "fxshade");
        let mut open = true;
        let mut selected = None;
        egui::Window::new("Effects Processors")
            .id(egui::Id::new("effects"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(
                672.0,
                600.0f32.min(ctx.screen_rect().height() - 120.0),
            ))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("EFFECTS PROCESSORS")
                            .size(16.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, "Close").clicked() {
                            open = false;
                        }
                    });
                });
                ui.separator();
                ui.add_space(10.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut category = "";
                    for (i, p) in self.processors.iter().enumerate() {
                        if p.category != category {
                            if !category.is_empty() {
                                ui.end_row();
                            }
                            category = &p.category;
                            ui.add_space(12.0);
                            ui.label(RichText::new(&p.category).size(12.0).color(MUTED).strong());
                            ui.add_space(2.0);
                        }
                        // Four equal-width columns preserve the original rack order.
                        let first = self
                            .processors
                            .iter()
                            .position(|x| x.category == p.category)
                            .unwrap();
                        let column = (i - first) % 4;
                        if column == 0 {
                            let end = (i + 4).min(self.processors.len());
                            ui.horizontal(|ui| {
                                for j in i..end {
                                    let proc = &self.processors[j];
                                    if proc.category != p.category {
                                        break;
                                    }
                                    if ui
                                        .add_sized(
                                            [156.0, 34.0],
                                            egui::Button::new(
                                                RichText::new(&proc.label).size(12.0),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        selected = Some(j);
                                    }
                                }
                            });
                        }
                    }
                });
            });
        if !open {
            self.menu = false;
        }
        if let Some(i) = selected {
            let p = self.processors[i].clone();
            let range = self.editor.track().range(self.editor.sample_rate);
            self.modal = Some(Modal {
                effect: EffectSession::new(
                    p.id.clone(),
                    p.defaults(),
                    self.editor.track().state.audio.clone(),
                    range.clone(),
                    self.editor.sample_rate,
                    seed(),
                ),
                params: p.defaults(),
                processor: p,
                track: self.editor.active,
                range,
                preview_due: Instant::now(),
            });
        }
    }
    fn modal(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        shade(ctx, "modalshade");
        let mut close = false;
        let mut commit = false;
        let busy = self.busy();
        egui::Window::new(&modal.processor.title)
            .id(egui::Id::new("processor-modal"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(420.0, 0.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(&modal.processor.title)
                        .size(18.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(10.0);
                ui.scope(|ui| {
                    for (key, c) in &modal.processor.controls {
                        ui.label(
                            RichText::new(c["label"].as_str().unwrap_or(key))
                                .monospace()
                                .size(12.0)
                                .color(MUTED),
                        );
                        if c["type"] == "select" {
                            let mut value = modal.params[key].as_str().unwrap_or("").to_owned();
                            let options = c["options"].as_array().unwrap();
                            let label = options
                                .iter()
                                .find(|x| x["value"] == value)
                                .and_then(|x| x["label"].as_str())
                                .unwrap_or(&value)
                                .to_owned();
                            egui::ComboBox::from_id_salt(key)
                                .selected_text(label)
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for o in options {
                                        ui.selectable_value(
                                            &mut value,
                                            o["value"].as_str().unwrap().into(),
                                            o["label"].as_str().unwrap(),
                                        );
                                    }
                                });
                            modal.params[key] = value.into();
                        } else {
                            let mut value = modal.params[key].as_f64().unwrap_or(0.0);
                            ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                            ui.add(
                                egui::Slider::new(
                                    &mut value,
                                    c["min"].as_f64().unwrap()..=c["max"].as_f64().unwrap(),
                                )
                                .step_by(c["step"].as_f64().unwrap_or(1.0)),
                            );
                            modal.params[key] = value.into();
                            let auto_key = format!("{key}_automation");
                            let mut auto = modal.params[&auto_key]
                                .as_str()
                                .unwrap_or("none")
                                .to_owned();
                            egui::ComboBox::from_id_salt(&auto_key)
                                .selected_text(match auto.as_str() {
                                    "none" => "Manual",
                                    "ramp-up" => "Ramp Up",
                                    "ramp-down" => "Ramp Down",
                                    "lfo-slow" => "LFO Slow",
                                    "lfo-fast" => "LFO Fast",
                                    _ => "Chaos",
                                })
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for (v, label) in [
                                        ("none", "Manual"),
                                        ("ramp-up", "Ramp Up"),
                                        ("ramp-down", "Ramp Down"),
                                        ("lfo-slow", "LFO Slow"),
                                        ("lfo-fast", "LFO Fast"),
                                        ("chaos", "Chaos"),
                                    ] {
                                        ui.selectable_value(&mut auto, v.into(), label);
                                    }
                                });
                            modal.params[auto_key] = auto.into();
                        }
                        ui.add_space(12.0);
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.scope(|ui| {
                        if !modal.processor.controls.is_empty() && button(ui, "Random").clicked() {
                            let mut rng = dsp::Random::new(seed());
                            for (key, c) in &modal.processor.controls {
                                if c["type"] != "select" {
                                    let min = c["min"].as_f64().unwrap();
                                    let max = c["max"].as_f64().unwrap();
                                    let step = c["step"].as_f64().unwrap_or(1.0);
                                    modal.params[key] = (min
                                        + (rng.next() * ((max - min) / step + 1.0)).floor() * step)
                                        .clamp(min, max)
                                        .into();
                                    modal.params[format!("{key}_automation")] =
                                        Value::String("none".into());
                                }
                            }
                        }
                        if button(
                            ui,
                            if modal.effect.enabled() {
                                "Stop Audition"
                            } else {
                                "Audition"
                            },
                        )
                        .clicked()
                        {
                            if modal.effect.enabled() {
                                modal.effect.stop();
                                self.stop();
                                self.status("Audition stopped");
                            } else if self.audio.is_none() {
                                self.status("No audio output device");
                            } else {
                                self.stop();
                                modal.effect.start();
                                modal.preview_due = Instant::now();
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(ui, "Cancel").clicked() {
                        close = true;
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        if accent_button(ui, "Commit").clicked() {
                            commit = true;
                        }
                    });
                    if busy {
                        ui.spinner();
                    }
                });
            });
        if modal.effect.set_params(modal.params.clone()) {
            modal.preview_due = Instant::now() + Duration::from_millis(120);
        }
        if close {
            self.modal = Some(modal);
            self.cancel_modal();
        } else if commit {
            self.stop();
            self.menu = false;
            let request = modal.effect.commit_request();
            let cached = modal.effect.cached();
            let range = modal.range;
            let track = modal.track;
            self.task("Processing...", ctx, move || {
                let audio = match cached {
                    Some(a) => a,
                    None => request.render()?,
                };
                Ok(Job::Processed {
                    audio: (*audio).clone(),
                    range,
                    track,
                    adjust: false,
                })
            });
        } else {
            let request = if !busy && Instant::now() >= modal.preview_due {
                modal.effect.next_preview()
            } else {
                None
            };
            if modal.effect.enabled() && Instant::now() < modal.preview_due {
                ctx.request_repaint_after(
                    modal.preview_due.saturating_duration_since(Instant::now()),
                );
            }
            self.modal = Some(modal);
            if let Some(request) = request {
                self.task("Rendering audition...", ctx, move || {
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| request.render()))
                            .unwrap_or_else(|_| {
                                Err("Audition failed; original audio is unchanged".into())
                            });
                    Ok(Job::Audition {
                        revision: request.revision,
                        result,
                    })
                });
            }
        }
    }

    fn browser(&mut self, ctx: &egui::Context) {
        if !self.browser {
            return;
        }
        shade(ctx, "browsershade");
        let mut close = false;
        let mut choose = false;
        let mut load = None;
        let busy = self.busy();
        egui::Window::new("Sample Browser")
            .id(egui::Id::new("samplebrowser"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(650.0, 480.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SAMPLE BROWSER")
                            .strong()
                            .size(16.0)
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Open Folder"))
                        .clicked()
                    {
                        choose = true;
                    }
                    ui.label(
                        RichText::new(
                            self.editor
                                .sample_folder
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .unwrap_or_default()
                                .to_string_lossy(),
                        )
                        .color(MUTED),
                    );
                });
                ui.add_space(12.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.files.is_empty() {
                        ui.label(
                            RichText::new("Folder is empty or no folder selected").color(MUTED),
                        );
                    }
                    for path in &self.files {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                                ui.label(RichText::new("Local Audio File").size(10.0).color(MUTED));
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(!busy, egui::Button::new("↙ Import"))
                                        .clicked()
                                    {
                                        load = Some((path.clone(), false));
                                    }
                                    if ui.add_enabled(!busy, egui::Button::new("▶")).clicked() {
                                        load = Some((path.clone(), true));
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
            });
        if choose {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                self.editor.sample_folder = Some(dir);
                self.refresh_folder();
                self.dirty = true;
            }
        }
        if let Some((path, preview)) = load {
            if preview && self.preview && self.playing() {
                self.stop();
            } else {
                self.load(path, preview, ctx);
            }
        }
        if close {
            self.browser = false;
            self.generation += 1;
            self.stop();
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, BG);
        draw_grid(&painter, rect);
        let active = self.editor.active;
        let audio = self.editor.track().state.audio.clone();
        self.caches[active].update(&audio);
        let zoom = self.editor.track().zoom;
        if audio.is_empty() {
            splash(&painter, rect);
            if response.double_clicked() {
                self.browser = true;
            }
            return;
        }
        if self.playing() {
            let at = self.audio.as_ref().map_or(0, Audio::position);
            draw_spectrum(&painter, rect, &audio, at);
        }
        draw_wave(&painter, rect, &audio, &self.caches[active], zoom, AMBER);
        let len = audio.len() as f64;
        let to_x = |sample: usize| {
            rect.left()
                + ((sample as f64 / len - zoom[0]) / (zoom[1] - zoom[0])) as f32 * rect.width()
        };
        let to_sample = |x: f32| {
            ((zoom[0]
                + ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * (zoom[1] - zoom[0]))
                * len)
                .floor()
                .clamp(0.0, len) as usize
        };
        let track = self.editor.track();
        let selection = track.state.selection.clone();
        let slices = track.slices;
        if slices {
            for (i, w) in track.state.markers.windows(2).enumerate() {
                let a = to_x(w[0]);
                let b = to_x(w[1]);
                if a >= rect.left() && a <= rect.right() {
                    for y in (0..rect.height() as usize).step_by(7) {
                        painter.line_segment(
                            [
                                Pos2::new(a, rect.top() + y as f32),
                                Pos2::new(a, rect.top() + (y + 3) as f32),
                            ],
                            Stroke::new(1.0, AMBER.gamma_multiply(0.3)),
                        );
                    }
                }
                if b - a > 20.0 {
                    painter.text(
                        Pos2::new((a + b) / 2.0, rect.top() + 10.0),
                        Align2::CENTER_TOP,
                        format!("{}", i + 1),
                        FontId::monospace(9.0),
                        AMBER.gamma_multiply(0.65),
                    );
                }
            }
        }
        if let Some(range) = &selection {
            let a = to_x(range.start);
            let b = to_x(range.end);
            let selected =
                Rect::from_min_max(Pos2::new(a, rect.top()), Pos2::new(b, rect.bottom()))
                    .intersect(rect);
            if slices {
                painter.rect_filled(
                    Rect::from_min_max(
                        rect.min,
                        Pos2::new(a.clamp(rect.left(), rect.right()), rect.bottom()),
                    ),
                    0,
                    Color32::from_black_alpha(140),
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(b.clamp(rect.left(), rect.right()), rect.top()),
                        rect.max,
                    ),
                    0,
                    Color32::from_black_alpha(140),
                );
            }
            painter.rect_filled(
                selected,
                0,
                Color32::from_rgba_unmultiplied(245, 158, 11, if slices { 38 } else { 15 }),
            );
            painter.rect_stroke(
                selected,
                0,
                Stroke::new(1.0, AMBER),
                egui::StrokeKind::Inside,
            );
            for x in [a, b] {
                for y in [rect.top(), rect.bottom() - 16.0] {
                    painter.rect_filled(
                        Rect::from_min_size(Pos2::new(x - 3.0, y), Vec2::new(6.0, 16.0)),
                        0,
                        AMBER,
                    );
                }
            }
            let fi = to_x(range.start + track.state.fades[0]);
            let fo = to_x(range.end.saturating_sub(track.state.fades[1]));
            for (x, left) in [(fi, true), (fo, false)] {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(x, rect.top()),
                        Pos2::new(x + if left { 10.0 } else { -10.0 }, rect.top()),
                        Pos2::new(x, rect.top() + 10.0),
                    ],
                    AMBER,
                    Stroke::NONE,
                ));
            }
            if track.state.fades[0] > 0 {
                draw_fade(&painter, rect, a, fi, true);
            }
            if track.state.fades[1] > 0 {
                draw_fade(&painter, rect, fo, b, false);
            }
            painter.text(
                Pos2::new(a.max(rect.left()) + 10.0, rect.bottom() - 14.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "{:.3}s → {:.3}s  |  {:.3}s",
                    range.start as f64 / self.editor.sample_rate as f64,
                    range.end as f64 / self.editor.sample_rate as f64,
                    range.len() as f64 / self.editor.sample_rate as f64
                ),
                FontId::monospace(11.0),
                AMBER,
            );
        }
        let head = if self.playing() && !self.preview {
            self.audio.as_ref().map_or(self.playhead, Audio::position)
        } else {
            self.playhead
        };
        let hx = to_x(head);
        if hx >= rect.left() && hx <= rect.right() {
            painter.line_segment(
                [Pos2::new(hx, rect.top()), Pos2::new(hx, rect.bottom())],
                Stroke::new(
                    1.0,
                    if self.playing() {
                        TEXT
                    } else {
                        Color32::from_white_alpha(70)
                    },
                ),
            );
        }
        if self.gate_ratio > 0.0 {
            painter.text(
                rect.center_top() + Vec2::new(0.0, 40.0),
                Align2::CENTER_TOP,
                format!("TRANSIENT GATE  {:.0}%", self.gate_ratio * 100.0),
                FontId::monospace(14.0),
                AMBER,
            );
        }
        if self.busy() || self.modal.is_some() || self.menu || self.browser || self.clear_confirm {
            return;
        }
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| ctx.input(|i| i.pointer.hover_pos()));
        let modifiers = ctx.input(|i| i.modifiers);
        if response.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta);
            if scroll.y.abs() > 0.0 {
                if let Some(pos) = pointer {
                    let frac = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64;
                    let old = zoom[1] - zoom[0];
                    let width = (old * if scroll.y > 0.0 { 0.85 } else { 1.15 }).clamp(0.0005, 1.0);
                    let start = (zoom[0] + frac * old - frac * width).clamp(0.0, 1.0 - width);
                    self.editor.track_mut().zoom = [start, start + width];
                }
            }
            if let Some(pos) = pointer {
                if !response.dragged() && !self.playing() {
                    self.playhead = to_sample(pos.x);
                }
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        if response.double_clicked() {
            if let Some(pos) = pointer {
                if slices {
                    let sample_rate = self.editor.sample_rate;
                    let t = self.editor.track_mut();
                    let hit = t
                        .state
                        .markers
                        .iter()
                        .enumerate()
                        .skip(1)
                        .take(t.state.markers.len().saturating_sub(2))
                        .find(|(_, m)| (to_x(**m) - pos.x).abs() < 8.0)
                        .map(|(i, _)| i);
                    if let Some(i) = hit {
                        t.state.markers.remove(i);
                    } else {
                        let sample = t.snap(to_sample(pos.x), sample_rate);
                        let t = self.editor.track_mut();
                        t.state.markers.push(sample);
                        t.state.markers.sort_unstable();
                        t.state.markers.dedup();
                    }
                    self.editor.track_mut().checkpoint();
                    self.dirty = true;
                } else {
                    self.editor.track_mut().state.selection = None;
                    self.editor.track_mut().state.fades = [0, 0];
                    self.editor.track_mut().unfaded = None;
                }
            }
        } else if response.clicked() {
            if let Some(pos) = pointer {
                self.playhead = to_sample(pos.x);
                if slices {
                    if let Some(index) = self
                        .editor
                        .track()
                        .state
                        .markers
                        .windows(2)
                        .position(|w| self.playhead >= w[0] && self.playhead < w[1])
                    {
                        self.editor.track_mut().select_slice(index);
                        self.stop();
                        self.play();
                    }
                }
            }
        }
        if response.drag_started() {
            if let Some(pos) = ctx.input(|i| i.pointer.press_origin()).or(pointer) {
                self.drag_origin = pos;
                let sample = to_sample(pos.x);
                let t = self.editor.track();
                self.drag = Some(
                    if modifiers.alt
                        || response.dragged_by(egui::PointerButton::Secondary)
                        || response.dragged_by(egui::PointerButton::Middle)
                    {
                        Drag::Pan(zoom)
                    } else if modifiers.shift {
                        Drag::Gate(pos.x)
                    } else if let Some(i) = if slices {
                        t.state
                            .markers
                            .iter()
                            .enumerate()
                            .skip(1)
                            .take(t.state.markers.len().saturating_sub(2))
                            .find(|(_, m)| (to_x(**m) - pos.x).abs() < 6.0)
                            .map(|(i, _)| i)
                    } else {
                        None
                    } {
                        Drag::Marker(i)
                    } else if let Some(range) = selection.clone() {
                        let a = to_x(range.start);
                        let b = to_x(range.end);
                        let fi = to_x(range.start + t.state.fades[0]);
                        let fo = to_x(range.end.saturating_sub(t.state.fades[1]));
                        if pos.y < rect.top() + 16.0
                            && ((pos.x - fi).abs() < 12.0 || (pos.x >= a && pos.x <= a + 16.0))
                        {
                            Drag::FadeIn
                        } else if pos.y < rect.top() + 16.0
                            && ((pos.x - fo).abs() < 12.0 || (pos.x <= b && pos.x >= b - 16.0))
                        {
                            Drag::FadeOut
                        } else if (pos.x - a).abs() < 12.0 {
                            Drag::Start
                        } else if (pos.x - b).abs() < 12.0 {
                            Drag::End
                        } else {
                            Drag::Selection(sample)
                        }
                    } else {
                        Drag::Selection(sample)
                    },
                );
            }
        }
        if response.dragged() {
            if let (Some(pos), Some(drag)) = (pointer, self.drag) {
                let sample = to_sample(pos.x);
                let sr = self.editor.sample_rate;
                let t = self.editor.track_mut();
                match drag {
                    Drag::Selection(start) => {
                        t.state.selection = Some(start.min(sample)..start.max(sample));
                        t.state.fades = [0, 0];
                        t.unfaded = None;
                    }
                    Drag::Start => {
                        if let Some(r) = &mut t.state.selection {
                            r.start = sample.min(r.end.saturating_sub(1));
                        }
                    }
                    Drag::End => {
                        if let Some(r) = &mut t.state.selection {
                            r.end = sample.max(r.start + 1).min(audio.len());
                        }
                    }
                    Drag::FadeIn => {
                        if let Some(r) = &t.state.selection {
                            t.state.fades[0] = sample.saturating_sub(r.start).min(r.len());
                            t.preview_fades();
                        }
                    }
                    Drag::FadeOut => {
                        if let Some(r) = &t.state.selection {
                            t.state.fades[1] = r.end.saturating_sub(sample).min(r.len());
                            t.preview_fades();
                        }
                    }
                    Drag::Marker(i) => {
                        let snapped = t.snap(sample, sr);
                        t.state.markers[i] = snapped.clamp(
                            t.state.markers[i - 1] + 1,
                            t.state.markers[i + 1]
                                .saturating_sub(1)
                                .max(t.state.markers[i - 1] + 1),
                        );
                    }
                    Drag::Pan(original) => {
                        let width = original[1] - original[0];
                        let start = (original[0]
                            - (pos.x - self.drag_origin.x) as f64 / rect.width() as f64 * width)
                            .clamp(0.0, 1.0 - width);
                        t.zoom = [start, start + width];
                    }
                    Drag::Gate(start) => {
                        self.gate_ratio =
                            ((pos.x - start).abs() / rect.width()).clamp(0.0, 1.0) as f64
                    }
                }
            }
        }
        if response.drag_stopped() {
            if let Some(drag) = self.drag.take() {
                match drag {
                    Drag::Gate(_) => {
                        let ratio = self.gate_ratio;
                        self.gate_ratio = 0.0;
                        if ratio > 0.01 {
                            self.stop();
                            let range = self.editor.track().range(self.editor.sample_rate);
                            let input = self.editor.track().state.audio.clone();
                            let sr = self.editor.sample_rate;
                            let track = self.editor.active;
                            self.task("Applying Transient Gate...", ctx, move || {
                                if dsp::detect_transients(&input[range.clone()], sr, 0.05)
                                    .is_empty()
                                {
                                    return Err("No transients detected in selection".into());
                                }
                                Ok(Job::Processed {
                                    audio: dsp::transient_gate(&input[range.clone()], sr, ratio),
                                    range,
                                    track,
                                    adjust: false,
                                })
                            });
                        }
                    }
                    Drag::FadeIn | Drag::FadeOut | Drag::Marker(_) => {
                        self.editor.track_mut().checkpoint();
                        self.dirty = true;
                    }
                    _ => {
                        self.dirty = true;
                    }
                }
            }
        }
        response.context_menu(|ui| {
            if button(ui, "Sample Browser").clicked() {
                self.browser = true;
                ui.close_menu();
            }
            if button(ui, "Export Slice Kit").clicked() {
                self.export_kit(ctx);
                ui.close_menu();
            }
            if button(ui, "Reset Zoom").clicked() {
                self.editor.track_mut().zoom = [0.0, 1.0];
                ui.close_menu();
            }
        });
    }
    fn minimap(&mut self, ctx: &egui::Context) {
        if self.editor.track().state.audio.is_empty() || self.tracks_mode {
            return;
        }
        egui::TopBottomPanel::bottom("minimap")
            .exact_height(48.0)
            .frame(egui::Frame::new().fill(Color32::from_rgb(9, 9, 11)))
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                let t = self.editor.track();
                let a = t.state.audio.clone();
                let zoom = t.zoom;
                self.caches[self.editor.active].update(&a);
                draw_wave(
                    ui.painter(),
                    rect,
                    &a,
                    &self.caches[self.editor.active],
                    [0.0, 1.0],
                    AMBER.gamma_multiply(0.45),
                );
                let selected = Rect::from_min_max(
                    Pos2::new(rect.left() + zoom[0] as f32 * rect.width(), rect.top()),
                    Pos2::new(rect.left() + zoom[1] as f32 * rect.width(), rect.bottom()),
                );
                ui.painter().rect_filled(
                    selected,
                    0,
                    Color32::from_rgba_unmultiplied(245, 158, 11, 18),
                );
                ui.painter().rect_stroke(
                    selected,
                    0,
                    Stroke::new(1.0, AMBER.gamma_multiply(0.7)),
                    egui::StrokeKind::Inside,
                );
                if (response.clicked() || response.dragged()) && !self.busy() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let width = zoom[1] - zoom[0];
                        let start = (((pos.x - rect.left()) / rect.width()) as f64 - width / 2.0)
                            .clamp(0.0, 1.0 - width);
                        self.editor.track_mut().zoom = [start, start + width];
                    }
                }
                if response.double_clicked() {
                    self.editor.track_mut().zoom = [0.0, 1.0];
                }
            });
    }
    fn slice_toolbar(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let t = self.editor.track();
        if !t.slices
            || t.selected_slice().is_none()
            || self.menu
            || self.browser
            || self.modal.is_some()
        {
            return;
        }
        let selected = t.selected_slice().unwrap();
        let count = t.state.markers.len() - 1;
        let busy = self.busy();
        egui::Area::new(egui::Id::new("slice-toolbar"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -76.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if button(ui, "◀").clicked() {
                                    self.navigate_slice(-1);
                                }
                                ui.label(
                                    RichText::new(format!("{} / {}", selected + 1, count))
                                        .monospace()
                                        .size(10.0)
                                        .color(AMBER),
                                );
                                if button(ui, "▶").clicked() {
                                    self.navigate_slice(1);
                                }
                                ui.separator();
                                if button(ui, "▶ Play").clicked() {
                                    self.play();
                                }
                                let response = ui.add(
                                    egui::Button::new("⇱ Drag").sense(Sense::click_and_drag()),
                                );
                                if response.drag_started() {
                                    self.start_drag(frame);
                                }
                                ui.separator();
                                for (label, id) in [
                                    ("⟲ Rev", "reverse"),
                                    ("½×", "halfSpeed"),
                                    ("2×", "doubleSpeed"),
                                    ("⤴ In", "fadeIn"),
                                    ("⤵ Out", "fadeOut"),
                                    ("Stutter", "stutter"),
                                    ("Crush", "bitcrush"),
                                    ("Gate", "gate"),
                                    ("× Mute", "mute"),
                                ] {
                                    if button(ui, label).clicked() {
                                        self.process(
                                            id,
                                            if id == "bitcrush" {
                                                serde_json::json!({"bits":8})
                                            } else {
                                                serde_json::json!({})
                                            },
                                            ctx,
                                        );
                                    }
                                }
                                if button(ui, "↑ Pitch").clicked() {
                                    self.pitch(1.059463094, ctx);
                                }
                                if button(ui, "↓ Pitch").clicked() {
                                    self.pitch(1.0 / 1.059463094, ctx);
                                }
                            });
                        });
                    });
            });
    }
    fn track_lanes(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        ui.horizontal(|ui| {
            if button(ui, "Single Track").clicked() {
                self.tracks_mode = false;
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Bounce Mixdown"))
                .clicked()
            {
                self.stop();
                let mix = self.editor.mixdown(false);
                let len = self.editor.track().state.audio.len();
                self.editor.track_mut().replace(0..len, mix, false);
                self.editor.track_mut().name = "Bounced Mix".into();
                self.editor.track_mut().state.selection = None;
                self.tracks_mode = false;
                self.dirty = true;
            }
        });
        let duration = self
            .editor
            .tracks
            .iter()
            .map(|t| t.offset + t.state.audio.len() as f64 / self.editor.sample_rate as f64)
            .fold(10.0, f64::max);
        let h = (ui.available_height() / 4.0 - 8.0).max(100.0);
        for index in 0..4 {
            egui::Frame::new()
                .fill(BG)
                .stroke(Stroke::new(
                    1.0,
                    if index == self.editor.active {
                        AMBER
                    } else {
                        BORDER
                    },
                ))
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(190.0);
                            if ui
                                .selectable_label(
                                    index == self.editor.active,
                                    &self.editor.tracks[index].name,
                                )
                                .clicked()
                            {
                                self.stop();
                                self.editor.active = index;
                            }
                            ui.horizontal(|ui| {
                                let t = &mut self.editor.tracks[index];
                                if ui.toggle_value(&mut t.muted, "M").changed() {
                                    self.dirty = true;
                                }
                                if ui.toggle_value(&mut t.solo, "S").changed() {
                                    self.dirty = true;
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Load")).clicked() {
                                    self.editor.active = index;
                                    self.open_file(ctx);
                                }
                            });
                            let t = &mut self.editor.tracks[index];
                            ui.spacing_mut().slider_width = 110.0;
                            ui.add(egui::Slider::new(&mut t.volume, 0.0..=2.0).text("Vol"));
                            ui.add(egui::Slider::new(&mut t.pan, -1.0..=1.0).text("Pan"));
                            ui.add(
                                egui::DragValue::new(&mut t.offset)
                                    .range(0.0..=3600.0)
                                    .speed(0.01)
                                    .suffix(" s"),
                            );
                        });
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), h),
                            Sense::click_and_drag(),
                        );
                        let t = &self.editor.tracks[index];
                        let audio = t.state.audio.clone();
                        let offset = t.offset;
                        let clip = Rect::from_min_max(
                            Pos2::new(
                                rect.left() + (offset / duration) as f32 * rect.width(),
                                rect.top(),
                            ),
                            Pos2::new(
                                rect.left()
                                    + ((offset
                                        + audio.len() as f64 / self.editor.sample_rate as f64)
                                        / duration) as f32
                                        * rect.width(),
                                rect.bottom(),
                            ),
                        );
                        self.caches[index].update(&audio);
                        draw_grid(ui.painter(), rect);
                        if !audio.is_empty() {
                            draw_wave(
                                ui.painter(),
                                clip,
                                &audio,
                                &self.caches[index],
                                [0.0, 1.0],
                                [
                                    AMBER,
                                    Color32::from_rgb(16, 185, 129),
                                    Color32::from_rgb(59, 130, 246),
                                    Color32::from_rgb(168, 85, 247),
                                ][index],
                            );
                        }
                        if response.double_clicked() {
                            self.editor.active = index;
                            self.browser = true;
                        }
                        if response.dragged() && !busy {
                            self.editor.tracks[index].offset = (offset
                                + response.drag_delta().x as f64 / rect.width() as f64 * duration)
                                .max(0.0);
                            self.dirty = true;
                        }
                        if response.clicked() {
                            self.editor.active = index;
                        }
                    });
                });
        }
    }
}
impl eframe::App for Databend {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll();
        if let Some(e) = self.audio.as_ref().and_then(Audio::error) {
            self.stop();
            if let Some(modal) = &mut self.modal {
                modal.effect.stop();
            }
            self.status(format!("Audio device error: {e}"));
        }
        if let Ok(e) = self.persist_error.try_recv() {
            self.status(format!("Recovery save failed: {e}"));
        }
        self.shortcuts(ctx);
        if self.playing() {
            if !self.preview {
                self.playhead = self.audio.as_ref().map_or(self.playhead, Audio::position);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if !self.busy() && self.modal.is_none() {
            let dropped = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
            if let Some(path) = dropped {
                self.load(path, false, ctx);
            }
        }
        crate::window_chrome::show(ctx, &self.editor.track().name);
        self.header(ctx, frame);
        self.minimap(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ctx, |ui| {
                if self.tracks_mode {
                    self.track_lanes(ui, ctx);
                } else {
                    self.canvas(ui, ctx);
                }
            });
        self.slice_toolbar(ctx, frame);
        self.processor_menu(ctx);
        self.modal(ctx);
        self.browser(ctx);
        if self.clear_confirm {
            shade(ctx, "confirmshade");
            egui::Window::new("Clear Track")
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Clear all audio from {}?",
                        self.editor.track().name
                    ));
                    ui.horizontal(|ui| {
                        if button(ui, "Cancel").clicked() {
                            self.clear_confirm = false;
                        }
                        if button(ui, "Clear").clicked() {
                            self.stop();
                            self.editor.track_mut().clear();
                            self.playhead = 0;
                            self.clear_confirm = false;
                            self.dirty = true;
                        }
                    });
                });
        }
        if self.busy() {
            egui::Area::new(egui::Id::new("progress"))
                .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -110.0))
                .order(egui::Order::Tooltip)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(SURFACE)
                        .inner_margin(12)
                        .stroke(Stroke::new(1.0, BORDER))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(&self.progress).monospace().color(AMBER));
                            });
                        });
                });
        }
        if self.dirty && self.last_save.elapsed() > Duration::from_secs(2) && !self.busy() {
            let _ = self.save_sender.send(Some(self.editor.clone()));
            self.last_save = Instant::now();
            self.dirty = false;
        }
        if self.dirty {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        if Instant::now() > self.status_until && !self.playing() && !self.busy() {
            self.status = "Ready".into();
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop(); // Flush the last edit synchronously, after queued recovery writes finish.
        let _ = self.save_sender.send(None);
        if let Some(thread) = self.save_thread.take() {
            let _ = thread.join();
        }
        if std::fs::create_dir_all(&self.persistence).is_ok() {
            if let Ok(bytes) = serde_json::to_vec(&self.editor) {
                let _ = wav::atomic_write(&self.persistence.join("recovery.json"), &bytes);
            }
        }
    }
}
fn shade(ctx: &egui::Context, id: &str) {
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new(id)));
    let mut rect = ctx.screen_rect();
    rect.min.y += crate::window_chrome::HEIGHT;
    p.rect_filled(rect, 0, Color32::from_black_alpha(205));
}
fn draw_grid(p: &egui::Painter, r: Rect) {
    let stroke = Stroke::new(1.0, Color32::from_rgb(21, 21, 27));
    for i in 1..6 {
        let y = (r.top() + i as f32 * r.height() / 6.0).floor();
        for x in (0..r.width() as usize).step_by(7) {
            p.line_segment(
                [
                    Pos2::new(r.left() + x as f32, y),
                    Pos2::new((r.left() + x as f32 + 2.0).min(r.right()), y),
                ],
                stroke,
            );
        }
    }
    for i in 1..10 {
        let x = (r.left() + i as f32 * r.width() / 10.0).floor();
        for y in (0..r.height() as usize).step_by(7) {
            p.line_segment(
                [
                    Pos2::new(x, r.top() + y as f32),
                    Pos2::new(x, (r.top() + y as f32 + 2.0).min(r.bottom())),
                ],
                stroke,
            );
        }
    }
}
fn blended(color: Color32, alpha: f32) -> Color32 {
    Color32::from_rgb(
        (BG.r() as f32 * (1.0 - alpha) + color.r() as f32 * alpha) as u8,
        (BG.g() as f32 * (1.0 - alpha) + color.g() as f32 * alpha) as u8,
        (BG.b() as f32 * (1.0 - alpha) + color.b() as f32 * alpha) as u8,
    )
}
fn draw_wave(
    p: &egui::Painter,
    rect: Rect,
    a: &[f32],
    cache: &Cache,
    zoom: [f64; 2],
    color: Color32,
) {
    if a.is_empty() || rect.width() < 1.0 {
        return;
    }
    let start = (zoom[0] * a.len() as f64).floor();
    let end = (zoom[1] * a.len() as f64).ceil();
    let len = (end - start).max(1.0);
    let width = rect.width().ceil() as usize;
    let amp = rect.height() / 2.0;
    let center = rect.center().y;
    if len / rect.width() as f64 <= 1.0 {
        let points: Vec<_> = (0..width)
            .filter_map(|x| {
                let i = (start + x as f64 / rect.width() as f64 * len).floor() as usize;
                a.get(i)
                    .map(|&v| Pos2::new(rect.left() + x as f32, center + v * amp))
            })
            .collect();
        p.add(egui::Shape::line(points.clone(), Stroke::new(2.0, color)));
        if len / (rect.width() as f64) < 0.5 {
            for point in points {
                p.rect_filled(Rect::from_center_size(point, Vec2::splat(3.0)), 0, TEXT);
            }
        }
        return;
    }
    let values: Vec<_> = (0..width)
        .map(|x| {
            let i = (start + x as f64 / rect.width() as f64 * len).floor() as usize;
            let e = (start + (x + 1) as f64 / rect.width() as f64 * len).ceil() as usize;
            cache.peaks(a, i, e)
        })
        .collect();
    for layer in 0..3 {
        let mut mesh = egui::Mesh::default();
        let mut top_line = vec![];
        let mut bottom_line = vec![];
        for (x, &(lo, hi, rms)) in values.iter().enumerate() {
            let (top, bottom) = match layer {
                0 => (lo, hi),
                1 => (-rms, rms),
                _ => (-rms * 0.4, rms * 0.4),
            };
            let top = Pos2::new(rect.left() + x as f32, center + top * amp);
            let bottom = Pos2::new(rect.left() + x as f32, center + bottom * amp);
            let col = match layer {
                0 => blended(color, 0.15),
                1 => blended(color, 0.45),
                _ => color,
            };
            mesh.colored_vertex(top, col);
            mesh.colored_vertex(bottom, col);
            if x > 0 {
                let i = (x * 2) as u32;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i - 1, i + 1, i);
            }
            top_line.push(top);
            bottom_line.push(bottom);
        }
        p.add(egui::Shape::mesh(mesh));
        if layer == 0 {
            p.add(egui::Shape::line(
                top_line,
                Stroke::new(1.0, blended(color, 0.3)),
            ));
            p.add(egui::Shape::line(
                bottom_line,
                Stroke::new(1.0, blended(color, 0.3)),
            ));
        }
    }
    p.line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0, Color32::from_rgb(131, 131, 132)),
    );
}

fn draw_fade(p: &egui::Painter, r: Rect, start: f32, end: f32, input: bool) {
    let points = (0..50)
        .map(|i| {
            let t = i as f32 / 49.0;
            let gain = if input {
                0.5 - 0.5 * (std::f32::consts::PI * t).cos()
            } else {
                0.5 + 0.5 * (std::f32::consts::PI * t).cos()
            };
            Pos2::new(start + (end - start) * t, r.bottom() - gain * r.height())
        })
        .collect();
    p.add(egui::Shape::line(
        points,
        Stroke::new(1.0, AMBER.gamma_multiply(0.6)),
    ));
}
fn draw_spectrum(p: &egui::Painter, r: Rect, a: &[f32], at: usize) {
    use rustfft::{FftPlanner, num_complex::Complex};
    let mut data: Vec<_> = (0..512)
        .map(|i| Complex::new(a.get(at + i).copied().unwrap_or(0.0), 0.0))
        .collect();
    FftPlanner::new().plan_fft_forward(512).process(&mut data);
    let width = r.width() / 256.0;
    for (i, v) in data.iter().take(256).enumerate() {
        let db = 20.0 * (v.norm() / 256.0).max(1e-8).log10();
        let height = ((db + 100.0) / 70.0).clamp(0.0, 1.0) * r.height() * 0.7;
        p.rect_filled(
            Rect::from_center_size(
                Pos2::new(r.left() + (i as f32 + 0.5) * width, r.center().y),
                Vec2::new((width - 1.0).max(0.5), height),
            ),
            0,
            Color32::from_rgba_unmultiplied(245, 158, 11, 30),
        );
    }
}
fn splash(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0, BG);
    let c = r.center();
    let card = Rect::from_center_size(c, Vec2::new(520.0, 580.0));
    p.rect_filled(card, 3, SURFACE);
    p.rect_stroke(card, 3, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    let y = card.top() + 36.0;
    let col = AMBER.gamma_multiply(0.7);
    let x = c.x;
    p.line_segment(
        [Pos2::new(x, y + 35.0), Pos2::new(x, y)],
        Stroke::new(2.0, col),
    );
    p.line_segment(
        [Pos2::new(x - 10.0, y + 10.0), Pos2::new(x, y)],
        Stroke::new(2.0, col),
    );
    p.line_segment(
        [Pos2::new(x + 10.0, y + 10.0), Pos2::new(x, y)],
        Stroke::new(2.0, col),
    );
    p.add(egui::Shape::line(
        vec![
            Pos2::new(x - 20.0, y + 27.0),
            Pos2::new(x - 20.0, y + 43.0),
            Pos2::new(x + 20.0, y + 43.0),
            Pos2::new(x + 20.0, y + 27.0),
        ],
        Stroke::new(2.0, col),
    ));
    p.text(
        Pos2::new(x, y + 76.0),
        Align2::CENTER_CENTER,
        "EXPERIMENTAL AUDIO LAB",
        FontId::proportional(20.0),
        TEXT,
    );
    p.text(
        Pos2::new(x, y + 105.0),
        Align2::CENTER_CENTER,
        "Select, warp, and disrupt audio in real-time",
        FontId::proportional(12.8),
        MUTED,
    );
    for (i, (key, desc)) in [
        ("DRAG & DROP", "audio file here to begin"),
        ("CLICK LOAD", "to browse local files"),
        ("DBL-CLICK TRACK", "to open Sample Browser"),
        ("DRAG ON CANVAS", "to define a loop segment"),
        ("DBL-CLICK", "to clear loop selection"),
        ("SPACEBAR", "to Play / Pause audio"),
        ("SHIFT + DRAG", "to apply Transient Gating"),
        ("ARROWS UP / DOWN", "to pitch/time shift selection"),
        ("CMD/CTRL + Z / Y", "to Undo / Redo actions"),
        ("CMD/CTRL + S / D", "to Export / Duplicate loop"),
        ("CMD/CTRL + R", "to Reverse audio selection"),
    ]
    .iter()
    .enumerate()
    {
        let py = y + 160.0 + i as f32 * 31.0;
        let badge = Rect::from_min_size(
            Pos2::new(card.left() + 36.0, py - 11.0),
            Vec2::new(key.len() as f32 * 6.6 + 14.0, 22.0),
        );
        p.rect_filled(badge, 2, Color32::from_rgb(29, 29, 36));
        p.rect_stroke(
            badge,
            2,
            Stroke::new(1.0, Color32::from_rgb(45, 45, 56)),
            egui::StrokeKind::Inside,
        );
        p.text(
            Pos2::new(card.left() + 43.0, py),
            Align2::LEFT_CENTER,
            key,
            FontId::monospace(11.0),
            AMBER,
        );
        p.text(
            Pos2::new(card.right() - 36.0, py),
            Align2::RIGHT_CENTER,
            desc,
            FontId::monospace(10.0),
            MUTED,
        );
    }
}
fn icon_button(ui: &mut egui::Ui, name: &str, tip: &str, active: bool) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(Vec2::new(36.0, 30.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        3,
        if active {
            AMBER
        } else if response.hovered() {
            Color32::from_rgb(34, 34, 43)
        } else {
            SURFACE
        },
    );
    p.rect_stroke(r, 3, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    let c = if active { BG } else { TEXT };
    let center = r.center();
    let point = |x: f32, y: f32| center + Vec2::new(x, y);
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([point(a.0, a.1), point(b.0, b.1)], Stroke::new(1.4, c));
    };
    match name {
        "play" => {
            p.add(egui::Shape::convex_polygon(
                vec![point(-4.0, -6.0), point(6.0, 0.0), point(-4.0, 6.0)],
                c,
                Stroke::NONE,
            ));
        }
        "pause" => {
            for x in [-4.0, 2.0] {
                p.rect_filled(
                    Rect::from_min_size(point(x, -6.0), Vec2::new(3.0, 12.0)),
                    0,
                    c,
                );
            }
        }
        "stop" => {
            p.rect_filled(Rect::from_center_size(center, Vec2::splat(11.0)), 0, c);
        }
        "folder" => {
            p.add(egui::Shape::closed_line(
                vec![
                    point(-7.0, -5.0),
                    point(-2.0, -5.0),
                    point(0.0, -2.0),
                    point(7.0, -2.0),
                    point(7.0, 6.0),
                    point(-7.0, 6.0),
                ],
                Stroke::new(1.4, c),
            ));
        }
        "clear" => {
            p.circle_stroke(center, 7.0, Stroke::new(1.4, c));
            line((-5.0, -5.0), (5.0, 5.0));
        }
        "copy" => {
            p.rect_stroke(
                Rect::from_min_max(point(-2.0, -2.0), point(7.0, 7.0)),
                1,
                Stroke::new(1.4, c),
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::line(
                vec![
                    point(-4.0, 4.0),
                    point(-7.0, 4.0),
                    point(-7.0, -7.0),
                    point(4.0, -7.0),
                    point(4.0, -4.0),
                ],
                Stroke::new(1.4, c),
            ));
        }
        "delete" => {
            line((-7.0, -4.0), (7.0, -4.0));
            line((-3.0, -7.0), (3.0, -7.0));
            p.add(egui::Shape::line(
                vec![
                    point(-5.0, -4.0),
                    point(-4.0, 7.0),
                    point(4.0, 7.0),
                    point(5.0, -4.0),
                ],
                Stroke::new(1.4, c),
            ));
            line((-2.0, -1.0), (-2.0, 4.0));
            line((2.0, -1.0), (2.0, 4.0));
        }
        "undo" | "redo" => {
            let direction = if name == "undo" { 1.0 } else { -1.0 };
            let pts = vec![
                (-6.0, 0.0),
                (-3.0, -4.0),
                (2.0, -5.0),
                (6.0, -2.0),
                (7.0, 3.0),
            ];
            p.add(egui::Shape::line(
                pts.into_iter()
                    .map(|(x, y)| point(x * direction, y))
                    .collect(),
                Stroke::new(1.4, c),
            ));
            p.add(egui::Shape::line(
                vec![
                    point(-6.0 * direction, -5.0),
                    point(-6.0 * direction, 1.0),
                    point(0.0, 1.0),
                ],
                Stroke::new(1.4, c),
            ));
        }
        _ => {}
    }
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tip));
    response.on_hover_text(tip)
}
#[cfg(not(target_os = "macos"))]
fn native_drag(_frame: &eframe::Frame, _path: &Path) -> Result<(), String> {
    Err("Native drag is currently available on macOS; use Export on this platform".into())
}
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn native_drag(frame: &eframe::Frame, path: &Path) -> Result<(), String> {
    use cocoa::{
        base::{id, nil},
        foundation::{NSPoint, NSRect, NSSize, NSString},
    };
    use objc::{
        class,
        declare::ClassDecl,
        msg_send,
        runtime::{Class, Object, Sel},
        sel, sel_impl,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::OnceLock;
    extern "C" fn mask(_: &Object, _: Sel, _: id, _: isize) -> usize {
        1
    }
    static SOURCE: OnceLock<usize> = OnceLock::new();
    let handle = frame.window_handle().map_err(|e| e.to_string())?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return Err("Not an AppKit window".into());
    };
    // AppKit calls are confined to the UI thread; SOURCE lives for the process lifetime.
    unsafe {
        let source = *SOURCE.get_or_init(|| {
            let mut decl = ClassDecl::new("DatabendDragSource", class!(NSObject)).unwrap();
            decl.add_method(
                sel!(draggingSession:sourceOperationMaskForDraggingContext:),
                mask as extern "C" fn(&Object, Sel, id, isize) -> usize,
            );
            let cls: &Class = decl.register();
            let object: id = msg_send![cls, new];
            object as usize
        }) as id;
        let view = handle.ns_view.as_ptr() as id;
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        let event: id = msg_send![app, currentEvent];
        if event == nil {
            return Err("No drag event".into());
        }
        let path_string = NSString::alloc(nil).init_str(&path.to_string_lossy());
        let url: id = msg_send![class!(NSURL),fileURLWithPath:path_string];
        let item: id = msg_send![class!(NSDraggingItem), alloc];
        let item: id = msg_send![item,initWithPasteboardWriter:url];
        let bytes = include_bytes!("../assets/icon.png");
        let data: id = msg_send![class!(NSData),dataWithBytes:bytes.as_ptr() length:bytes.len()];
        let image: id = msg_send![class!(NSImage), alloc];
        let image: id = msg_send![image,initWithData:data];
        let location: NSPoint = msg_send![event, locationInWindow];
        let local: NSPoint = msg_send![view,convertPoint:location fromView:nil];
        let rect = NSRect::new(local, NSSize::new(48.0, 48.0));
        let _: () = msg_send![item,setDraggingFrame:rect contents:image];
        let items: id = msg_send![class!(NSArray),arrayWithObject:item];
        let session: id =
            msg_send![view,beginDraggingSessionWithItems:items event:event source:source];
        let _: () = msg_send![item, release];
        let _: () = msg_send![image, release];
        let _: () = msg_send![path_string, release];
        if session == nil {
            return Err("Could not start native drag".into());
        }
    }
    Ok(())
}

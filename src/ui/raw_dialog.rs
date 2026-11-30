use super::{AMBER, BG, BORDER, Cache, Databend, Job, MUTED, TEXT};
use super::{accent_button, button, draw_wave, shade};
use crate::{
    raw::{self, Bytes, Format},
    sound::Sound,
};
use eframe::egui::{self, Align2, RichText, Sense, Stroke, Vec2};
use std::{path::PathBuf, sync::Arc};

/// The preview is made of the start of the file only, so it follows every change.
const PREVIEW: usize = 2 * 1024 * 1024;

pub struct RawImport {
    bytes: Arc<Bytes>,
    pub format: Format,
    pub preview: Arc<Sound>,
    cache: Cache,
}
impl RawImport {
    pub fn new(bytes: Bytes, format: Format) -> Self {
        let mut import = Self {
            bytes: Arc::new(bytes),
            format,
            preview: Arc::new(vec![].into()),
            cache: Cache::default(),
        };
        import.render();
        import
    }
    fn render(&mut self) {
        let data = &self.bytes.data;
        let part = &data[..data.len().min(PREVIEW)];
        self.preview = Arc::new(self.format.decode(part));
    }
    fn name(&self) -> String {
        let name = self.bytes.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}
impl Databend {
    /// Opens any file as raw sound, starting with the dialog.
    pub(super) fn open_raw(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.stop();
        self.task("Reading file...", ctx, move || {
            raw::read(&path).map(Job::RawRead)
        });
    }
    pub(super) fn pick_raw(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open Any File as Sound")
            .pick_file()
        {
            self.open_raw(path, ctx);
        }
    }
    pub(super) fn raw_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut import) = self.raw.take() else {
            return;
        };
        shade(ctx, "rawshade");
        let mut format = import.format;
        let (mut close, mut load, mut play) = (false, false, false);
        egui::Window::new("Raw")
            .id(egui::Id::new("raw"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(520.0, 0.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                let title = RichText::new("Open as Sound").size(18.0).strong();
                ui.label(title.color(TEXT));
                ui.label(RichText::new(import.name()).color(MUTED));
                ui.separator();
                ui.horizontal(|ui| {
                    for bits in [8, 16, 24] {
                        ui.selectable_value(&mut format.bits, bits, format!("{bits} bit"));
                    }
                    ui.separator();
                    ui.selectable_value(&mut format.signed, false, "Unsigned");
                    ui.selectable_value(&mut format.signed, true, "Signed");
                });
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(format.bits > 8, |ui| {
                        ui.selectable_value(&mut format.big_endian, false, "Little endian");
                        ui.selectable_value(&mut format.big_endian, true, "Big endian");
                    });
                    ui.separator();
                    ui.selectable_value(&mut format.channels, 1, "Mono");
                    ui.selectable_value(&mut format.channels, 2, "Stereo");
                    egui::ComboBox::from_id_salt("rawrate")
                        .selected_text(format!("{} Hz", format.rate))
                        .show_ui(ui, |ui| {
                            for rate in raw::RATES {
                                ui.selectable_value(&mut format.rate, rate, format!("{rate} Hz"));
                            }
                        });
                });
                let size = Vec2::new(ui.available_width(), 140.0);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().rect_filled(rect, 0, BG);
                ui.painter().rect_stroke(
                    rect,
                    0,
                    Stroke::new(1.0, BORDER),
                    egui::StrokeKind::Inside,
                );
                import.cache.update(&import.preview);
                draw_wave(
                    &ui.painter_at(rect),
                    rect,
                    &import.preview,
                    &import.cache,
                    [0.0, 1.0],
                    AMBER,
                );
                ui.label(
                    RichText::new(describe(&import.bytes, &format))
                        .monospace()
                        .size(11.0)
                        .color(MUTED),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if button(ui, "Cancel").clicked() {
                        close = true;
                    }
                    let label = if self.playing() { "Stop" } else { "Preview" };
                    if button(ui, label).clicked() {
                        play = true;
                    }
                    ui.add_enabled_ui(!self.busy(), |ui| {
                        if accent_button(ui, "Load").clicked() {
                            load = true;
                        }
                    });
                });
            });
        let playing = self.playing();
        if format != import.format {
            import.format = format;
            import.render();
            self.change_settings(|s| s.raw = format);
            if playing {
                self.play_raw(&import);
            }
        }
        if play {
            if playing {
                self.stop();
            } else if self.audio.is_none() {
                self.status("No audio output device");
            } else {
                self.play_raw(&import);
            }
        }
        if load {
            self.stop();
            let bytes = import.bytes.clone();
            let name = import.name();
            self.task("Loading file...", ctx, move || {
                let audio = format.decode(&bytes.data);
                if audio.is_empty() {
                    return Err("The file is too short for this format".into());
                }
                Ok(Job::Loaded {
                    audio,
                    rate: format.rate,
                    name,
                    preview: false,
                })
            });
        } else if close {
            self.stop();
        } else {
            self.raw = Some(import);
        }
    }
    fn play_raw(&mut self, import: &RawImport) {
        if let Some(a) = &self.audio {
            let len = import.preview.len();
            a.play(import.preview.clone(), import.format.rate, 0, len, Some(0));
            self.preview = true;
        }
    }
}
fn describe(bytes: &Bytes, format: &Format) -> String {
    let seconds = (bytes.data.len() / format.frame_bytes()) as f64 / format.rate as f64;
    let mb = |n: u64| n as f64 / 1e6;
    let mut text = format!("{seconds:.2} s");
    if bytes.size > bytes.data.len() as u64 {
        text += &format!(
            ", the first {:.0} of {:.0} MB",
            mb(bytes.data.len() as u64),
            mb(bytes.size)
        );
    }
    let heard = bytes.data.len().min(PREVIEW) / format.frame_bytes();
    if bytes.data.len() > PREVIEW {
        let heard = heard as f64 / format.rate as f64;
        text += &format!(". The preview is the first {heard:.1} s");
    }
    text
}

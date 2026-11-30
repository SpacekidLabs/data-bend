use super::{Databend, Job, MUTED, TEXT, accent_button, button, shade};
use eframe::egui::{self, Align2, RichText, Vec2};

impl Databend {
    pub(super) fn kit_dialog(&mut self, ctx: &egui::Context) {
        if !self.kit {
            return;
        }
        shade(ctx, "kitshade");
        let mut kit = self.settings.kit.clone();
        let mut close = false;
        let mut export = false;
        let busy = self.busy();
        egui::Window::new("Export Slice Kit")
            .id(egui::Id::new("kit"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(420.0, 0.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Export Slice Kit")
                        .size(18.0)
                        .strong()
                        .color(TEXT),
                );
                ui.separator();
                egui::Grid::new("kitfields").num_columns(2).show(ui, |ui| {
                    for (label, text, hint) in [
                        ("File names", &mut kit.pattern, "{name}_{n}"),
                        ("Folder", &mut kit.subfolder, "none"),
                        ("Artist", &mut kit.artist, ""),
                        ("Genre", &mut kit.genre, ""),
                        ("Comment", &mut kit.comment, ""),
                    ] {
                        ui.label(RichText::new(label).color(MUTED));
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text(RichText::new(hint).color(MUTED))
                                .desired_width(280.0),
                        );
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut kit.trim, "Trim silence below");
                    ui.add_enabled(
                        kit.trim,
                        egui::DragValue::new(&mut kit.silence_db)
                            .range(-96.0..=-20.0)
                            .suffix(" dB"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Fade in");
                    for (value, after) in [(&mut kit.fade_in_ms, "out"), (&mut kit.fade_out_ms, "")]
                    {
                        ui.add(
                            egui::DragValue::new(value)
                                .range(0.0..=500.0)
                                .speed(0.5)
                                .suffix(" ms"),
                        );
                        ui.label(after);
                    }
                });
                ui.checkbox(&mut kit.normalise, "Normalise each slice");
                let stem = std::path::Path::new(&self.editor.track.state.name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                ui.label(
                    RichText::new(format!("{}.wav", kit.file_name(&stem, 1, 2)))
                        .monospace()
                        .color(MUTED),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if button(ui, "Cancel").clicked() {
                        close = true;
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        if accent_button(ui, "Choose Folder").clicked() {
                            export = true;
                        }
                    });
                });
            });
        self.change_settings(|s| s.kit = kit);
        if export {
            let mut dialog = rfd::FileDialog::new().set_title("Select Kit Export Folder");
            if let Some(last) = &self.settings.kit.folder {
                dialog = dialog.set_directory(last);
            }
            if let Some(dir) = dialog.pick_folder() {
                self.export_kit(dir, ctx);
                close = true;
            }
        }
        if close {
            self.kit = false;
        }
    }
    pub(super) fn export_kit(&mut self, dir: std::path::PathBuf, ctx: &egui::Context) {
        self.change_settings(|s| s.kit.folder = Some(dir.clone()));
        let kit = self.settings.kit.clone();
        let mut track = self.editor.track.clone();
        track.history.clear();
        self.task("Exporting Kit...", ctx, move || {
            kit.export(&track, &dir).map(Job::Saved)
        });
    }
    pub(super) fn open_kit(&mut self) {
        if self.editor.track.state.audio.is_empty() {
            self.status("Load a file first");
        } else {
            self.kit = true;
        }
    }
}

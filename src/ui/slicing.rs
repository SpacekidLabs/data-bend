use super::{Databend, MUTED, TEXT, accent_button, button, shade};
use crate::settings::Grid;
use eframe::egui::{self, Align2, RichText, Vec2};

const NOTES: [(&str, f64); 6] = [
    ("2 bars", 8.0),
    ("1 bar", 4.0),
    ("1/4", 1.0),
    ("1/8", 0.5),
    ("1/16", 0.25),
    ("1/32", 0.125),
];

impl Databend {
    /// Slicing without Detect.
    pub(super) fn slicing(&mut self, ctx: &egui::Context) {
        if !self.slicing {
            return;
        }
        shade(ctx, "slicingshade");
        let mut grid = self.settings.grid.clone();
        let mut close = false;
        let mut markers = None;
        let mut detect = false;
        egui::Window::new("Slice")
            .id(egui::Id::new("slicing"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(360.0, 0.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Slice to a Grid")
                        .size(18.0)
                        .strong()
                        .color(TEXT),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut grid.by_tempo, false, "Equal parts");
                    ui.selectable_value(&mut grid.by_tempo, true, "Tempo");
                });
                if grid.by_tempo {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut grid.bpm)
                                .range(20.0..=400.0)
                                .speed(0.1),
                        );
                        ui.label("BPM");
                        let name = NOTES
                            .iter()
                            .find(|n| n.1 == grid.beats)
                            .unwrap_or(&NOTES[2])
                            .0;
                        egui::ComboBox::from_id_salt("note")
                            .selected_text(name)
                            .show_ui(ui, |ui| {
                                for (name, beats) in NOTES {
                                    ui.selectable_value(&mut grid.beats, beats, name);
                                }
                            });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut grid.parts).range(1..=512));
                        ui.label("parts");
                    });
                }
                let track = &self.editor.track;
                let list = grid.markers(track);
                let seconds = track.state.audio.len() as f64 / track.state.sample_rate as f64;
                ui.label(
                    RichText::new(format!("{} slices, {seconds:.3} s in all", list.len()))
                        .monospace()
                        .color(MUTED),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if button(ui, "Cancel").clicked() {
                        close = true;
                    }
                    let detect_again = button(ui, "Detect")
                        .on_hover_text("Find transients, and forget hand edits");
                    if detect_again.clicked() {
                        detect = true;
                    }
                    let clear = button(ui, "Clear").on_hover_text("One slice, to cut by hand");
                    if clear.clicked() {
                        markers = Some(vec![]);
                    }
                    if accent_button(ui, "Slice").clicked() {
                        markers = Some(list);
                    }
                });
            });
        self.change_settings(|s| s.grid = grid);
        if let Some(markers) = markers {
            self.stop();
            let t = &mut self.editor.track;
            t.set_grid(markers);
            t.slices = true;
            t.state.selection = None;
            self.dirty = true;
            close = true;
            let count = self.editor.track.state.markers.len() - 1;
            self.status(format!("{count} slices"));
        } else if detect {
            let t = &mut self.editor.track;
            t.state.placed.clear();
            t.state.removed.clear();
            self.detect(ctx);
            close = true;
        }
        if close {
            self.slicing = false;
        }
    }
}
impl Grid {
    fn markers(&self, track: &crate::editor::Track) -> Vec<usize> {
        if self.by_tempo {
            track.at_tempo(self.bpm, self.beats)
        } else {
            track.equal_parts(self.parts)
        }
    }
}

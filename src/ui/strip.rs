//! The strip under the waveform: the families on the left, the processors of one family in the
//! middle and the open processor's settings on the right (layout L2, picked 2026-12-14). It
//! replaces the Effects Processors window and the Effect dialog, so the waveform stays in view.
use super::{AMBER, BORDER, Databend, MUTED, SURFACE, TEXT};
use crate::catalog;
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde_json::Value;

pub const HEIGHT: f32 = 214.0;
/// The strip folded down to one line.
pub const FOLDED: f32 = 30.0;
const FAMILY_WIDTH: f32 = 150.0;
const FAVOURITES: &str = "fav";
const RECENT: &str = "recent";

#[derive(Default)]
pub struct Strip {
    /// A category, FAVOURITES or RECENT. Empty means the first category.
    pub family: String,
    pub query: String,
    /// The open processor with its settings, kept while the sound under it changes
    /// (Undo, a new selection) until Bend or Escape.
    pub picked: Option<(String, Value)>,
}
/// The short names of the four families.
pub fn short(category: &str) -> &str {
    match category {
        "Degradation & Distortion" => "Degrade",
        "Time & Modulation" => "Time",
        "Spectral & Spatial" => "Spectral",
        "Wavelet Architecture" => "Wavelet",
        c => c,
    }
}
impl Databend {
    fn family(&self) -> String {
        if self.strip.family.is_empty() {
            self.processors
                .first()
                .map_or(String::new(), |p| p.category.clone())
        } else {
            self.strip.family.clone()
        }
    }
    /// Key, name and processors of every family, the categories first.
    fn families(&self) -> Vec<(String, String, Vec<usize>)> {
        let mut families: Vec<(String, String, Vec<usize>)> = vec![];
        for (i, p) in self.processors.iter().enumerate() {
            match families.last_mut() {
                Some((key, _, list)) if *key == p.category => list.push(i),
                _ => families.push((p.category.clone(), short(&p.category).to_owned(), vec![i])),
            }
        }
        let named = |ids: &[String]| -> Vec<usize> {
            ids.iter()
                .filter_map(|id| self.processors.iter().position(|p| p.id == *id))
                .collect()
        };
        families.push((
            FAVOURITES.into(),
            "★ Favourites".into(),
            named(&self.settings.favourites),
        ));
        families.push((RECENT.into(), "Recent".into(), named(&self.settings.recent)));
        families
    }
    /// The heading over the processors and the processors themselves.
    fn shown(&self) -> (String, Vec<usize>) {
        if !self.strip.query.trim().is_empty() {
            let found = catalog::search(&self.processors, &self.strip.query);
            let title = if found.is_empty() {
                "NOTHING FOUND".to_owned()
            } else {
                format!("FOUND · {}", found.len())
            };
            return (title, found);
        }
        let family = self.family();
        self.families()
            .into_iter()
            .find(|f| f.0 == family)
            .map(|(_, name, list)| (format!("{} · {}", name.to_uppercase(), list.len()), list))
            .unwrap_or_default()
    }
    /// Opens a processor in the settings column, stopping whatever plays.
    pub(super) fn pick(&mut self, id: &str) {
        self.stop();
        self.open_effect(id);
        self.strip.picked = self
            .modal
            .as_ref()
            .map(|m| (m.processor.id.clone(), m.params.clone()));
    }
    pub(super) fn strip_height(&self) -> f32 {
        if self.settings.strip_folded {
            FOLDED
        } else {
            HEIGHT
        }
    }
    fn fold(&mut self, folded: bool) {
        self.change_settings(|s| s.strip_folded = folded);
    }
    pub(super) fn strip(&mut self, ctx: &egui::Context) {
        self.keep_open();
        if self.settings.strip_folded {
            self.folded_strip(ctx);
            return;
        }
        egui::TopBottomPanel::bottom("strip")
            .exact_height(HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let chips_width = (rect.width() * 0.36).clamp(290.0, 470.0);
                let family = Rect::from_min_max(
                    rect.min,
                    Pos2::new(rect.left() + FAMILY_WIDTH, rect.bottom()),
                );
                let chips = Rect::from_min_max(
                    Pos2::new(family.right(), rect.top()),
                    Pos2::new(family.right() + chips_width, rect.bottom()),
                );
                let settings = Rect::from_min_max(Pos2::new(chips.right(), rect.top()), rect.max);
                for x in [family.right(), chips.right()] {
                    ui.painter()
                        .vline(x, rect.y_range(), Stroke::new(1.0, BORDER));
                }
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(family.shrink2(Vec2::new(0.0, 14.0))),
                    |ui| self.family_column(ui),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(chips.shrink2(Vec2::new(16.0, 14.0))),
                    |ui| self.chip_column(ui, ctx),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(settings.shrink2(Vec2::new(18.0, 14.0))),
                    |ui| self.effect_settings(ui, ctx),
                );
            });
    }
    /// One line under the waveform; an open processor's settings float above it.
    fn folded_strip(&mut self, ctx: &egui::Context) {
        let mut unfold = false;
        egui::TopBottomPanel::bottom("strip")
            .exact_height(FOLDED)
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let response = ui
                    .interact(rect, ui.id().with("unfold"), Sense::click())
                    .on_hover_text("Show the processors (P opens the list)");
                let p = ui.painter();
                p.text(
                    rect.left_center() + Vec2::new(16.0, 0.0),
                    Align2::LEFT_CENTER,
                    "▲  PROCESSORS",
                    FontId::monospace(10.5),
                    if response.hovered() { AMBER } else { MUTED },
                );
                p.text(
                    rect.right_center() - Vec2::new(16.0, 0.0),
                    Align2::RIGHT_CENTER,
                    "P  list",
                    FontId::monospace(10.0),
                    MUTED.gamma_multiply(0.7),
                );
                unfold = response.clicked();
            });
        if unfold {
            self.fold(false);
            return;
        }
        if self.modal.is_none() || self.fx.open {
            return;
        }
        let width = (ctx.screen_rect().width() - 40.0).min(760.0);
        egui::Window::new("Processor settings")
            .id(egui::Id::new("floating-settings"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -(FOLDED + 12.0)))
            .fixed_size(Vec2::new(width, HEIGHT - 28.0))
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ctx, |ui| self.effect_settings(ui, ctx));
    }
    fn family_column(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(2.0);
        let mut fold = false;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.label(label("FAMILY"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                fold = ui
                    .add(egui::Button::new(RichText::new("▼").size(9.0).color(MUTED)).frame(false))
                    .on_hover_text("Fold the processors away (P still opens the list)")
                    .clicked();
            });
        });
        if fold {
            self.fold(true);
        }
        ui.add_space(8.0);
        let current = self.family();
        let searching = !self.strip.query.trim().is_empty();
        for (key, name, list) in self.families() {
            let on = key == current && !searching;
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(FAMILY_WIDTH, 26.0), Sense::click());
            let p = ui.painter();
            if on {
                p.rect_filled(rect, 0, AMBER.gamma_multiply(0.08));
                p.rect_filled(
                    Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())),
                    0,
                    AMBER,
                );
            } else if response.hovered() {
                p.rect_filled(rect, 0, Color32::from_rgb(25, 25, 33));
            }
            p.text(
                rect.left_center() + Vec2::new(18.0, 0.0),
                Align2::LEFT_CENTER,
                &name,
                FontId::proportional(13.0),
                if on { AMBER } else { TEXT },
            );
            p.text(
                rect.right_center() - Vec2::new(16.0, 0.0),
                Align2::RIGHT_CENTER,
                list.len().to_string(),
                FontId::monospace(10.0),
                MUTED.gamma_multiply(0.7),
            );
            if response.clicked() {
                self.strip.family = key;
                self.strip.query.clear();
            }
        }
    }
    fn chip_column(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (title, list) = self.shown();
        let mut chosen = None;
        let mut favourite = None;
        let mut chain = false;
        ui.horizontal(|ui| {
            ui.label(label(&title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(RichText::new("Chain").size(11.5)))
                    .on_hover_text("Several random processors in a row (C)")
                    .clicked()
                {
                    chain = true;
                }
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.strip.query)
                        .hint_text(RichText::new("Search").color(MUTED))
                        .desired_width(120.0),
                );
                if search.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
                    chosen = list.first().copied();
                }
            });
        });
        ui.add_space(4.0);
        let picked = self.modal.as_ref().map(|m| m.processor.id.clone());
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    for &i in &list {
                        let p = &self.processors[i];
                        let on = picked.as_deref() == Some(p.id.as_str());
                        let text = RichText::new(&p.label).size(12.0);
                        let width = ui.fonts(|f| {
                            f.layout_no_wrap(p.label.clone(), FontId::proportional(12.0), TEXT)
                                .size()
                                .x
                        });
                        let tile = ui.add(
                            egui::Button::new(if on { text.color(AMBER) } else { text })
                                .min_size(Vec2::new(width + 36.0, 24.0))
                                .fill(if on {
                                    AMBER.gamma_multiply(0.08)
                                } else {
                                    Color32::from_rgb(25, 25, 33)
                                })
                                .stroke(Stroke::new(1.0, if on { AMBER } else { BORDER })),
                        );
                        if tile.clicked() {
                            chosen = Some(i);
                        }
                        let starred = self.settings.favourites.contains(&p.id);
                        if star(ui, tile.rect, p, starred, tile.hovered()) {
                            favourite = Some(p.id.clone());
                        }
                    }
                });
            });
        if chain {
            self.open_chain();
        } else if let Some(id) = favourite {
            self.change_settings(|s| s.toggle_favourite(&id));
        } else if let Some(i) = chosen {
            let id = self.processors[i].id.clone();
            self.pick(&id);
        }
    }
}
fn label(text: &str) -> RichText {
    RichText::new(text).monospace().size(10.0).color(MUTED)
}
/// The corner of a tile that makes it a favourite. True when clicked.
fn star(
    ui: &mut egui::Ui,
    tile: egui::Rect,
    p: &catalog::Processor,
    on: bool,
    hovered: bool,
) -> bool {
    let rect =
        egui::Rect::from_min_max(tile.right_top() - Vec2::new(22.0, 0.0), tile.right_bottom());
    let id = ui.id().with(("star", &p.id));
    let response = ui.interact(rect, id, egui::Sense::click());
    if on || hovered || response.hovered() {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            if on { "★" } else { "☆" },
            egui::FontId::proportional(11.0),
            if on || response.hovered() {
                AMBER
            } else {
                MUTED
            },
        );
    }
    response
        .on_hover_text(if on {
            "Remove from favourites"
        } else {
            "Add to favourites"
        })
        .clicked()
}

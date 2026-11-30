use super::{AMBER, BORDER, Databend, MUTED, Modal, TEXT, button, seed, shade};
use crate::{audition::EffectSession, catalog};
use eframe::egui::{self, Align2, Key, Modifiers, RichText, Stroke, Vec2};
use std::time::Instant;

const COLUMNS: usize = 4;

#[derive(Default)]
pub struct FxList {
    pub open: bool,
    query: String,
    /// Row and column of the entry Enter opens.
    selected: [usize; 2],
}
impl FxList {
    pub fn toggle(&mut self) {
        *self = Self {
            open: !self.open,
            ..Default::default()
        };
    }
}
/// A heading and the processors under it.
type Section = (String, Vec<usize>);

impl Databend {
    fn fx_sections(&self) -> Vec<Section> {
        if !self.fx.query.trim().is_empty() {
            let found = catalog::search(&self.processors, &self.fx.query);
            let title = if found.is_empty() {
                "Nothing found"
            } else {
                "Found"
            };
            return vec![(title.into(), found)];
        }
        let named = |ids: &[String]| -> Vec<usize> {
            ids.iter()
                .filter_map(|id| self.processors.iter().position(|p| p.id == *id))
                .collect()
        };
        let mut sections = vec![
            ("Favourites".to_owned(), named(&self.settings.favourites)),
            ("Recent".to_owned(), named(&self.settings.recent)),
        ];
        sections.retain(|s| !s.1.is_empty());
        for (i, p) in self.processors.iter().enumerate() {
            match sections.last_mut() {
                Some((title, list)) if *title == p.category => list.push(i),
                _ => sections.push((p.category.clone(), vec![i])),
            }
        }
        sections
    }
    pub(super) fn fx_list(&mut self, ctx: &egui::Context) {
        if !self.fx.open || self.modal.is_some() {
            return;
        }
        shade(ctx, "fxshade");
        let sections = self.fx_sections();
        let rows: Vec<&[usize]> = sections.iter().flat_map(|s| s.1.chunks(COLUMNS)).collect();
        let mut open = true;
        let mut chosen = None;
        let mut favourite = None;
        // Before the text field gets them.
        let (mut row, mut column) = (self.fx.selected[0], self.fx.selected[1]);
        let mut moved = false;
        ctx.input_mut(|i| {
            let mut key = |key| i.consume_key(Modifiers::NONE, key);
            if key(Key::Escape) {
                open = false;
            }
            let before = (row, column);
            if key(Key::ArrowDown) {
                row += 1;
            }
            if key(Key::ArrowUp) {
                row = row.saturating_sub(1);
            }
            if key(Key::ArrowRight) {
                column += 1;
            }
            if key(Key::ArrowLeft) {
                column = column.saturating_sub(1);
            }
            moved = before != (row, column);
            row = row.min(rows.len().saturating_sub(1));
            column = column.min(rows.get(row).map_or(0, |r| r.len() - 1));
            if key(Key::Enter) {
                chosen = rows.get(row).map(|r| r[column]);
            }
        });
        self.fx.selected = [row, column];
        let query_before = self.fx.query.clone();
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
                        let search = ui.add(
                            egui::TextEdit::singleline(&mut self.fx.query)
                                .hint_text(RichText::new("Type to find").color(MUTED))
                                .desired_width(200.0),
                        );
                        if ctx.memory(|m| m.focused().is_none()) {
                            search.request_focus();
                        }
                    });
                });
                ui.separator();
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let mut at = 0;
                        for (title, list) in &sections {
                            ui.add_space(12.0);
                            ui.label(RichText::new(title).size(12.0).color(MUTED).strong());
                            ui.add_space(2.0);
                            for line in list.chunks(COLUMNS) {
                                ui.horizontal(|ui| {
                                    for (c, &i) in line.iter().enumerate() {
                                        let p = &self.processors[i];
                                        let on = [at, c] == self.fx.selected;
                                        let tile = ui.add_sized(
                                            [156.0, 34.0],
                                            egui::Button::new(RichText::new(&p.label).size(12.0))
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    if on { AMBER } else { BORDER },
                                                )),
                                        );
                                        if on && moved {
                                            tile.scroll_to_me(None);
                                        }
                                        if tile.clicked() {
                                            chosen = Some(i);
                                        }
                                        let starred = self.settings.favourites.contains(&p.id);
                                        if star(ui, tile.rect, p, starred, tile.hovered()) {
                                            favourite = Some(p.id.clone());
                                        }
                                    }
                                });
                                at += 1;
                            }
                        }
                    });
            });
        if self.fx.query != query_before {
            self.fx.selected = [0, 0];
        }
        if let Some(id) = favourite {
            self.change_settings(|s| s.toggle_favourite(&id));
        } else if let Some(i) = chosen {
            self.open_effect(i);
        } else if !open {
            self.fx.open = false;
        }
    }
    fn open_effect(&mut self, index: usize) {
        let p = self.processors[index].clone();
        let range = self.editor.track.range();
        self.modal = Some(Modal {
            effect: EffectSession::new(
                p.id.clone(),
                p.defaults(),
                self.editor.track.state.audio.clone(),
                range.clone(),
                self.editor.sample_rate(),
                seed(),
                !self.editor.unlinked,
            ),
            params: p.defaults(),
            processor: p,
            range,
            preview_due: Instant::now(),
            dry: false,
        });
    }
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
    let id = ui.id().with(("star", &p.id, tile.min.y as i32));
    let response = ui.interact(rect, id, egui::Sense::click());
    if on || hovered || response.hovered() {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            if on { "★" } else { "☆" },
            egui::FontId::proportional(12.0),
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

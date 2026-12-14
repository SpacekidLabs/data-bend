use super::{AMBER, BG, Databend, Job, MUTED, TEXT, button, controls, seed};
use crate::{
    audition::{Each, EffectSession, Locked, Slices, Step, Work},
    catalog::{self, Processor},
    editor::Editor,
};
use eframe::egui::{self, RichText, Vec2};
use serde_json::Value;
use std::time::{Duration, Instant};

/// What an effect is applied to.
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Region,
    SameOnEach,
    RandomSettings,
    RandomProcessor,
}
pub struct Modal {
    pub processor: Processor,
    pub params: Value,
    pub effect: EffectSession,
    pub scope: Scope,
    /// The steps of a random chain. Empty for a single effect.
    pub chain: Vec<Step>,
    seed: u32,
    pub preview_due: Instant,
    pub dry: bool,
}
impl Modal {
    fn title(&self) -> &str {
        match self.scope {
            _ if !self.chain.is_empty() => "Random Chain",
            Scope::RandomProcessor => "Random on Each Slice",
            _ => &self.processor.title,
        }
    }
    fn work(&self, editor: &Editor, locked: &Locked) -> Work {
        if !self.chain.is_empty() {
            return Work::Steps(self.chain.clone());
        }
        let step = Step {
            id: self.processor.id.clone(),
            params: self.params.clone(),
            seed: self.seed,
        };
        let each = match self.scope {
            Scope::Region => return Work::Steps(vec![step]),
            Scope::SameOnEach => Each::Same(step),
            Scope::RandomSettings => Each::Settings(step),
            Scope::RandomProcessor => Each::Processor(self.seed),
        };
        let state = &editor.track.state;
        Work::Slices(Slices {
            markers: state.markers.clone(),
            skip: state.locked.clone(),
            each,
            fade: editor.edge_fade(),
            locked: locked.clone(),
        })
    }
}
fn new_step(locked: &Locked) -> Step {
    Step::random(seed(), locked)
}
impl Databend {
    pub(super) fn open_effect(&mut self, id: &str) {
        let Some(p) = catalog::all().iter().find(|p| p.id == id) else {
            return;
        };
        let seed = seed();
        self.modal = Some(Modal {
            effect: EffectSession::new(
                p.id.clone(),
                p.defaults(),
                self.editor.track.state.audio.clone(),
                self.editor.track.range(),
                self.editor.sample_rate(),
                seed,
                !self.editor.unlinked,
            ),
            params: p.defaults(),
            processor: p.clone(),
            scope: Scope::Region,
            chain: vec![],
            seed,
            preview_due: Instant::now(),
            dry: false,
        });
    }
    /// The dialog for a random processor on every slice.
    pub(super) fn open_each_slice(&mut self) {
        self.stop();
        let id = self.settings.recent.first().cloned();
        self.open_effect(id.as_deref().unwrap_or("bitcrush"));
        if let Some(modal) = &mut self.modal {
            modal.scope = Scope::RandomProcessor;
        }
    }
    /// The dialog for several random processors in a row on the selection.
    pub(super) fn open_chain(&mut self) {
        if self.editor.track.state.audio.is_empty() {
            self.status("Load a file first");
            return;
        }
        self.stop();
        self.open_effect("bitcrush");
        let length = self.settings.chain.0.clamp(1, 8);
        if let Some(modal) = &mut self.modal {
            modal.chain = (0..length)
                .map(|_| new_step(&self.settings.locked))
                .collect();
        }
    }
    fn chain_rows(&mut self, ui: &mut egui::Ui, modal: &mut Modal) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut length = modal.chain.len();
        ui.horizontal(|ui| {
            ui.label("Steps");
            ui.add(egui::DragValue::new(&mut length).range(1..=8).speed(0.05));
        });
        modal.chain.truncate(length);
        while modal.chain.len() < length {
            modal.chain.push(new_step(&self.settings.locked));
        }
        self.change_settings(|s| s.chain.0 = length);
        ui.add_space(2.0);
        for (i, step) in modal.chain.iter_mut().enumerate() {
            let (name, settings) = step.describe();
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}  {name}", i + 1)).color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Reroll").size(11.5)))
                        .clicked()
                    {
                        *step = new_step(&self.settings.locked);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(&settings).monospace().size(10.0).color(MUTED),
                        )
                        .truncate(),
                    );
                });
            });
        }
    }
    fn scope_row(&self, ui: &mut egui::Ui, modal: &mut Modal) {
        let track = &self.editor.track;
        if !track.slices || track.state.markers.len() < 3 {
            return;
        }
        ui.label(
            RichText::new("Apply to")
                .monospace()
                .size(12.0)
                .color(MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            for (scope, label, tip) in [
                (Scope::Region, "Selection", "The selection as a whole"),
                (
                    Scope::SameOnEach,
                    "Each slice",
                    "These settings on every slice by itself",
                ),
                (
                    Scope::RandomSettings,
                    "Random settings",
                    "New settings on every slice. Locked controls keep theirs.",
                ),
                (
                    Scope::RandomProcessor,
                    "Random processor",
                    "Another processor and settings on every slice",
                ),
            ] {
                ui.selectable_value(&mut modal.scope, scope, label)
                    .on_hover_text(tip);
            }
        });
        if modal.scope != Scope::Region {
            let state = &track.state;
            let count = state.markers.len() - 1;
            let locked = (0..count).filter(|i| track.is_locked(*i)).count();
            ui.label(
                RichText::new(format!("{count} slices, {locked} locked"))
                    .monospace()
                    .size(11.0)
                    .color(MUTED),
            );
        }
        ui.add_space(10.0);
    }
    /// Keeps the open processor on the track as it is now, and opens the picked one again
    /// after Bend, Undo or a new file.
    pub(super) fn keep_open(&mut self) {
        let audio = self.editor.track.state.audio.clone();
        if let Some(modal) = &mut self.modal {
            if !std::sync::Arc::ptr_eq(modal.effect.source(), &audio) {
                modal.effect = EffectSession::new(
                    modal.processor.id.clone(),
                    modal.params.clone(),
                    audio,
                    self.editor.track.range(),
                    self.editor.sample_rate(),
                    modal.seed,
                    !self.editor.unlinked,
                );
                modal.preview_due = Instant::now();
            }
            if modal.chain.is_empty() && modal.scope != Scope::RandomProcessor {
                self.strip.picked = Some((modal.processor.id.clone(), modal.params.clone()));
            }
        } else if !self.busy()
            && !audio.is_empty()
            && let Some((id, params)) = self.strip.picked.clone()
        {
            self.open_effect(&id);
            if let Some(modal) = &mut self.modal {
                modal.params = params.clone();
                modal.effect.set_params(params);
            }
        }
    }
    /// The settings column of the strip.
    pub(super) fn effect_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else {
            let text = if self.editor.track.state.audio.is_empty() {
                "Load a file, then pick a processor"
            } else {
                "Pick a processor to bend the selection"
            };
            ui.label(RichText::new(text).color(MUTED));
            return;
        };
        let mut close = false;
        let mut commit = false;
        let mut switch = false;
        let busy = self.busy();
        let rect = ui.max_rect();
        let body =
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() - 40.0));
        let actions =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 30.0), rect.max);
        let chain = !modal.chain.is_empty();
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(modal.title()).size(15.0).strong().color(TEXT));
                let track = &self.editor.track;
                let sr = self.editor.sample_rate().max(1) as f64;
                let on = match (modal.scope, track.selection()) {
                    _ if chain => "on the selection".to_owned(),
                    (Scope::Region, Some(r)) => {
                        format!("on {:.2} – {:.2} s", r.start as f64 / sr, r.end as f64 / sr)
                    }
                    (Scope::Region, None) => "on the whole file".to_owned(),
                    _ => "on every slice".to_owned(),
                };
                ui.label(RichText::new(on).monospace().size(11.0).color(AMBER));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(14.0).color(MUTED))
                                .frame(false),
                        )
                        .on_hover_text("Close (Esc)")
                        .clicked()
                    {
                        close = true;
                    }
                    if self.editor.track.state.audio.is_stereo() {
                        let mut linked = !self.editor.unlinked;
                        let changed = ui
                            .checkbox(&mut linked, RichText::new("Link L/R").size(11.0))
                            .on_hover_text("Same random seed and slice points left and right")
                            .changed();
                        if changed {
                            self.editor.unlinked = !linked;
                            self.dirty = true;
                            if modal.effect.set_linked(linked) {
                                modal.preview_due = Instant::now();
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);
            let id = modal.processor.id.clone();
            let mut locked = self.settings.locked.get(&id).cloned().unwrap_or_default();
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    if chain {
                        self.chain_rows(ui, &mut modal);
                    } else {
                        self.scope_row(ui, &mut modal);
                        if modal.scope != Scope::RandomProcessor {
                            controls::grid(ui, &modal.processor, &mut modal.params, &mut locked);
                        }
                    }
                });
            self.change_settings(|s| {
                if locked.is_empty() {
                    s.locked.remove(&id);
                } else {
                    s.locked.insert(id, locked.clone());
                }
            });
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(actions), |ui| {
            ui.horizontal(|ui| {
                match modal.scope {
                    _ if chain => {
                        if button(ui, "Reroll All").clicked() {
                            for step in &mut modal.chain {
                                *step = new_step(&self.settings.locked);
                            }
                        }
                    }
                    Scope::RandomSettings | Scope::RandomProcessor => {
                        if button(ui, "Reroll").clicked() {
                            modal.seed = seed();
                        }
                    }
                    _ => {
                        let locked = self
                            .settings
                            .locked
                            .get(&modal.processor.id)
                            .cloned()
                            .unwrap_or_default();
                        controls::random(ui, &modal.processor, &mut modal.params, &locked, seed());
                    }
                }
                self.audition_buttons(ui, &mut modal, &mut switch);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Bend").color(BG).size(12.5).strong(),
                                )
                                .fill(AMBER)
                                .min_size(Vec2::new(96.0, 30.0)),
                            )
                            .on_hover_text("Bend the selection with these settings")
                            .clicked()
                        {
                            commit = true;
                        }
                    });
                    if busy {
                        ui.spinner();
                    }
                });
            });
        });
        let track = &self.editor.track;
        let range = if modal.scope == Scope::Region {
            track.range()
        } else {
            0..track.state.audio.len()
        };
        let work = modal.work(&self.editor, &self.settings.locked);
        if modal.effect.set_work(work, range) {
            modal.preview_due = Instant::now() + Duration::from_millis(120);
        }
        if close {
            self.modal = Some(modal);
            self.cancel_modal();
        } else if commit {
            self.commit(modal, ctx);
        } else {
            self.modal = Some(modal);
            if switch {
                self.switch_dry();
            }
            self.preview(ctx);
        }
    }
    fn audition_buttons(&mut self, ui: &mut egui::Ui, modal: &mut Modal, switch: &mut bool) {
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (dry, side) in [(true, "Dry"), (false, "Bent")] {
                let on = modal.dry == dry;
                let text = RichText::new(side).size(12.5);
                let r = ui.add(
                    egui::Button::new(if on { text.color(BG) } else { text })
                        .fill(if on {
                            AMBER
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .corner_radius(0)
                        .min_size(Vec2::new(0.0, 30.0)),
                );
                if r.on_hover_text("Switch between dry and bent (A)").clicked() && !on {
                    *switch = true;
                }
            }
        });
        ui.add_space(6.0);
        let listening = modal.effect.enabled();
        if button(ui, if listening { "■ Stop" } else { "▶ Listen" })
            .on_hover_text("Hear the selection bent, without changing it")
            .clicked()
        {
            if listening {
                modal.effect.stop();
                self.stop();
                self.status("Stopped listening");
            } else if self.audio.is_none() {
                self.status("No audio output device");
            } else {
                self.stop();
                modal.effect.start();
                modal.preview_due = Instant::now();
            }
        }
    }
    fn commit(&mut self, modal: Modal, ctx: &egui::Context) {
        self.stop();
        // The floating settings of a folded strip close after Bend; the strip keeps
        // its processor open.
        if self.settings.strip_folded {
            self.strip.picked = None;
        }
        if modal.chain.is_empty() && modal.scope != Scope::RandomProcessor {
            self.change_settings(|s| s.used(&modal.processor.id));
        }
        let request = modal.effect.commit_request();
        let cached = modal.effect.cached();
        self.task("Processing...", ctx, move || {
            let rendered = match cached {
                Some(r) => r,
                None => request.render()?,
            };
            Ok(match rendered.markers {
                Some(markers) => Job::Sliced {
                    audio: rendered.audio,
                    markers,
                },
                None => Job::Processed {
                    audio: rendered.audio.as_ref().clone(),
                    range: request.range(),
                    adjust: false,
                },
            })
        });
    }
    /// Starts rendering what Audition should play next.
    fn preview(&mut self, ctx: &egui::Context) {
        let busy = self.busy();
        let Some(modal) = &mut self.modal else {
            return;
        };
        let wait = modal.preview_due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            if modal.effect.enabled() {
                ctx.request_repaint_after(wait);
            }
            return;
        }
        if busy {
            return;
        }
        let Some(request) = modal.effect.next_preview() else {
            return;
        };
        self.task("Rendering audition...", ctx, move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| request.render()))
                    .unwrap_or_else(|_| Err("Audition failed; original audio is unchanged".into()));
            Ok(Job::Audition {
                revision: request.revision,
                result,
            })
        });
    }
}

use super::{Databend, Job, MUTED, TEXT, accent_button, button, controls, seed, shade};
use crate::{
    audition::{Each, EffectSession, Locked, Slices, Step, Work},
    catalog::{self, Processor},
    editor::Editor,
};
use eframe::egui::{self, Align2, RichText, Vec2};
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
    seed: u32,
    pub preview_due: Instant,
    pub dry: bool,
}
impl Modal {
    fn title(&self) -> &str {
        match self.scope {
            Scope::RandomProcessor => "Random on Each Slice",
            _ => &self.processor.title,
        }
    }
    fn work(&self, editor: &Editor, locked: &Locked) -> Work {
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
    pub(super) fn effect_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        shade(ctx, "modalshade");
        let mut close = false;
        let mut commit = false;
        let mut switch = false;
        let busy = self.busy();
        egui::Window::new("Effect")
            .id(egui::Id::new("processor-modal"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .fixed_size(Vec2::new(420.0, 0.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.label(RichText::new(modal.title()).size(18.0).strong().color(TEXT));
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(10.0);
                self.scope_row(ui, &mut modal);
                let id = modal.processor.id.clone();
                let mut locked = self.settings.locked.get(&id).cloned().unwrap_or_default();
                if modal.scope != Scope::RandomProcessor {
                    // The buttons stay in view in a small window.
                    egui::ScrollArea::vertical()
                        .max_height((ctx.screen_rect().height() - 400.0).max(120.0))
                        .show(ui, |ui| {
                            controls::controls(
                                ui,
                                &modal.processor,
                                &mut modal.params,
                                &mut locked,
                            );
                        });
                }
                self.change_settings(|s| {
                    if locked.is_empty() {
                        s.locked.remove(&id);
                    } else {
                        s.locked.insert(id, locked.clone());
                    }
                });
                if self.editor.track.state.audio.is_stereo() {
                    let mut linked = !self.editor.unlinked;
                    let changed = ui
                        .checkbox(&mut linked, "Link Channels")
                        .on_hover_text("Same random seed and slice points left and right")
                        .changed();
                    if changed {
                        self.editor.unlinked = !linked;
                        self.dirty = true;
                        if modal.effect.set_linked(linked) {
                            modal.preview_due = Instant::now();
                        }
                    }
                    ui.add_space(6.0);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    match modal.scope {
                        Scope::RandomSettings | Scope::RandomProcessor => {
                            if button(ui, "Reroll").clicked() {
                                modal.seed = seed();
                            }
                        }
                        _ => controls::random(
                            ui,
                            &modal.processor,
                            &mut modal.params,
                            &locked,
                            seed(),
                        ),
                    }
                    self.audition_buttons(ui, &mut modal, &mut switch);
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
        let label = if modal.effect.enabled() {
            "Stop Audition"
        } else {
            "Audition"
        };
        if button(ui, label).clicked() {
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
        let side = if modal.dry { "Dry" } else { "Processed" };
        *switch = ui
            .selectable_label(modal.dry, side)
            .on_hover_text("Switch between dry and processed (A)")
            .clicked();
    }
    fn commit(&mut self, modal: Modal, ctx: &egui::Context) {
        self.stop();
        self.fx.open = false;
        if modal.scope != Scope::RandomProcessor {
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

use super::{AMBER, MUTED, button};
use crate::{catalog::Processor, dsp};
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeSet;

const WIDTH: f32 = 168.0;
/// The sliders and menus of a processor side by side. Clicking a name locks it for Random.
pub fn grid(
    ui: &mut egui::Ui,
    processor: &Processor,
    params: &mut Value,
    locked: &mut BTreeSet<String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(20.0, 14.0);
        for (key, c) in &processor.controls {
            ui.allocate_ui(egui::vec2(WIDTH, 44.0), |ui| {
                ui.set_width(WIDTH);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let on = locked.contains(key);
                    ui.horizontal(|ui| {
                        let name = c["label"].as_str().unwrap_or(key).to_uppercase();
                        let name = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(if on { format!("{name} ·L") } else { name })
                                        .monospace()
                                        .size(10.0)
                                        .color(if on { AMBER } else { MUTED }),
                                )
                                .truncate()
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text(if on {
                                "Locked: Random leaves it alone. Click to unlock."
                            } else {
                                "Click to lock: Random leaves it alone"
                            });
                        if name.clicked() {
                            if on {
                                locked.remove(key);
                            } else {
                                locked.insert(key.clone());
                            }
                        }
                        if c["type"] != "select" {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(value_text(c, params[key].as_f64()))
                                            .monospace()
                                            .size(11.0),
                                    );
                                },
                            );
                        }
                    });
                    if c["type"] == "select" {
                        menu(ui, key, c, params);
                    } else {
                        slider(ui, key, c, params);
                    }
                });
            });
        }
    });
}
fn value_text(c: &Value, value: Option<f64>) -> String {
    let value = value.unwrap_or(0.0);
    let step = c["step"].as_f64().unwrap_or(1.0);
    let places = if step >= 1.0 {
        0
    } else {
        ((-step.log10()).ceil() as usize).min(3)
    };
    format!("{value:.places$}")
}
fn menu(ui: &mut egui::Ui, key: &str, c: &Value, params: &mut Value) {
    let mut value = params[key].as_str().unwrap_or("").to_owned();
    let options = c["options"].as_array().unwrap();
    let label = options
        .iter()
        .find(|x| x["value"] == value)
        .and_then(|x| x["label"].as_str())
        .unwrap_or(&value)
        .to_owned();
    egui::ComboBox::from_id_salt(key)
        .selected_text(label)
        .width(WIDTH)
        .show_ui(ui, |ui| {
            for o in options {
                ui.selectable_value(
                    &mut value,
                    o["value"].as_str().unwrap().into(),
                    o["label"].as_str().unwrap(),
                );
            }
        });
    params[key] = value.into();
}
fn slider(ui: &mut egui::Ui, key: &str, c: &Value, params: &mut Value) {
    let mut value = params[key].as_f64().unwrap_or(0.0);
    ui.spacing_mut().slider_width = WIDTH;
    ui.add(
        egui::Slider::new(
            &mut value,
            c["min"].as_f64().unwrap()..=c["max"].as_f64().unwrap(),
        )
        .step_by(c["step"].as_f64().unwrap_or(1.0))
        .show_value(false)
        .trailing_fill(true),
    );
    params[key] = value.into();
}
/// The Random button.
pub fn random(
    ui: &mut egui::Ui,
    processor: &Processor,
    params: &mut Value,
    locked: &BTreeSet<String>,
    seed: u32,
) {
    if !processor.controls.is_empty() && button(ui, "Random").clicked() {
        processor.randomize(params, locked, &mut dsp::Random::new(seed));
    }
}

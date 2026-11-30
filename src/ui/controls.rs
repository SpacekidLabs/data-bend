use super::{MUTED, button};
use crate::{catalog::Processor, dsp};
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeSet;

/// The sliders and menus of a processor, each with a lock for Random.
pub fn controls(
    ui: &mut egui::Ui,
    processor: &Processor,
    params: &mut Value,
    locked: &mut BTreeSet<String>,
) {
    for (key, c) in &processor.controls {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(c["label"].as_str().unwrap_or(key))
                    .monospace()
                    .size(12.0)
                    .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = locked.contains(key);
                let text = RichText::new(if on { "Locked" } else { "Lock" }).size(10.0);
                let lock = ui
                    .selectable_label(on, text)
                    .on_hover_text("Random leaves a locked control alone");
                if lock.clicked() {
                    if on {
                        locked.remove(key);
                    } else {
                        locked.insert(key.clone());
                    }
                }
            });
        });
        if c["type"] == "select" {
            menu(ui, key, c, params);
        } else {
            slider(ui, key, c, params);
        }
        ui.add_space(12.0);
    }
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
    params[key] = value.into();
}
fn slider(ui: &mut egui::Ui, key: &str, c: &Value, params: &mut Value) {
    let mut value = params[key].as_f64().unwrap_or(0.0);
    ui.spacing_mut().slider_width = ui.available_width() - 60.0;
    ui.add(
        egui::Slider::new(
            &mut value,
            c["min"].as_f64().unwrap()..=c["max"].as_f64().unwrap(),
        )
        .step_by(c["step"].as_f64().unwrap_or(1.0)),
    );
    params[key] = value.into();
    let auto_key = format!("{key}_automation");
    let mut auto = params[&auto_key].as_str().unwrap_or("none").to_owned();
    let names = [
        ("none", "Manual"),
        ("ramp-up", "Ramp Up"),
        ("ramp-down", "Ramp Down"),
        ("lfo-slow", "LFO Slow"),
        ("lfo-fast", "LFO Fast"),
        ("chaos", "Chaos"),
    ];
    let name = names.iter().find(|n| n.0 == auto).unwrap_or(&names[5]).1;
    egui::ComboBox::from_id_salt(&auto_key)
        .selected_text(name)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (v, label) in names {
                ui.selectable_value(&mut auto, v.into(), label);
            }
        });
    params[auto_key] = auto.into();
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

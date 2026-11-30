use crate::dsp::Random;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Processor {
    pub id: String,
    pub label: String,
    pub category: String,
    pub title: String,
    pub controls: Map<String, Value>,
}
pub fn all() -> &'static [Processor] {
    static ALL: OnceLock<Vec<Processor>> = OnceLock::new();
    ALL.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/processors.json")).expect("embedded catalog")
    })
}
pub fn processors() -> Vec<Processor> {
    all().to_vec()
}
impl Processor {
    pub fn defaults(&self) -> Value {
        Value::Object(
            self.controls
                .iter()
                .map(|(k, c)| {
                    (
                        k.clone(),
                        c.get("defaultValue")
                            .cloned()
                            .unwrap_or_else(|| c["options"][0]["value"].clone()),
                    )
                })
                .collect(),
        )
    }
    pub fn validate(&self, params: &Value) -> Result<(), String> {
        for (key, control) in &self.controls {
            let value = &params[key];
            if control["type"] == "select" {
                if !control["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|o| o["value"] == *value)
                {
                    return Err(format!("Invalid {key}"));
                }
            } else {
                let n = value.as_f64().ok_or_else(|| format!("Missing {key}"))?;
                if !n.is_finite()
                    || n < control["min"].as_f64().unwrap()
                    || n > control["max"].as_f64().unwrap()
                {
                    return Err(format!("{key} outside allowed range"));
                }
            }
        }
        Ok(())
    }
}
impl Processor {
    /// New settings for every control that isn't locked, within the ranges the catalog
    /// marks as useful, or the whole range where it marks none.
    pub fn randomize(&self, params: &mut Value, locked: &BTreeSet<String>, rng: &mut Random) {
        for (key, c) in &self.controls {
            if locked.contains(key) {
                continue;
            }
            // Try to land on something else than before.
            for _ in 0..8 {
                let value = random_value(c, rng);
                // A slider may hold 0.35000000000000003 for 0.35.
                let same = match (value.as_f64(), params[key].as_f64()) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-6,
                    _ => value == params[key],
                };
                if !same {
                    params[key] = value;
                    break;
                }
            }
            if c["type"] != "select" {
                params[format!("{key}_automation")] = "none".into();
            }
        }
    }
}
fn random_value(c: &Value, rng: &mut Random) -> Value {
    if let Some(options) = c["options"].as_array() {
        return options[rng.index(options.len())]["value"].clone();
    }
    let number = |v: &Value, default: f64| v.as_f64().unwrap_or(default);
    let (min, max) = (number(&c["min"], 0.0), number(&c["max"], 1.0));
    let step = number(&c["step"], 1.0);
    let low = number(&c["random"][0], min);
    let high = number(&c["random"][1], max);
    let x = rng.next();
    let value = if c["randomLog"] == true {
        low * (high / low).powf(x)
    } else {
        low + (high - low + step) * x - step * 0.5
    };
    let stepped = min + ((value - min) / step).round() * step;
    // Without this, 0.1 steps show as 0.30000000000000004.
    let rounded = (stepped * 1e6).round() / 1e6;
    rounded.clamp(low.max(min), high.min(max)).into()
}
/// Processors matching every word typed, best first. Their name, the internal id and
/// the category are searched.
pub fn search(processors: &[Processor], query: &str) -> Vec<usize> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut found: Vec<(usize, usize)> = processors
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let names = format!("{} {} {}", p.label, p.title, p.id).to_lowercase();
            let category = p.category.to_lowercase();
            let mut rank = 0;
            for word in &words {
                rank += if names.starts_with(word.as_str()) {
                    0
                } else if names
                    .split([' ', '-'])
                    .any(|n| n.starts_with(word.as_str()))
                {
                    1
                } else if names.contains(word.as_str()) {
                    2
                } else if category.contains(word.as_str()) {
                    4
                } else {
                    return None;
                };
            }
            Some((rank, i))
        })
        .collect();
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

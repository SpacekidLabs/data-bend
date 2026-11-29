use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Processor {
    pub id: String,
    pub label: String,
    pub category: String,
    pub title: String,
    pub controls: Map<String, Value>,
}
pub fn processors() -> Vec<Processor> {
    serde_json::from_str(include_str!("../assets/processors.json")).expect("embedded catalog")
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

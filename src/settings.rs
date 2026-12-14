use crate::{kit::Kit, raw, wav};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Choices remembered between launches, next to the recovery data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Controls Random leaves alone, by processor.
    pub locked: BTreeMap<String, BTreeSet<String>>,
    pub favourites: Vec<String>,
    /// Processors by when they were last committed, the latest first.
    pub recent: Vec<String>,
    pub grid: Grid,
    pub kit: Kit,
    /// Steps in a random chain.
    pub chain: ChainLength,
    pub raw: raw::Format,
    /// The processor strip under the waveform is folded down to one line.
    pub strip_folded: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grid {
    pub by_tempo: bool,
    pub parts: usize,
    pub bpm: f64,
    /// Beats per slice.
    pub beats: f64,
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            by_tempo: false,
            parts: 16,
            bpm: 120.0,
            beats: 1.0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChainLength(pub usize);
impl Default for ChainLength {
    fn default() -> Self {
        Self(3)
    }
}
impl Settings {
    pub fn toggle_favourite(&mut self, id: &str) {
        if self.favourites.iter().any(|f| f == id) {
            self.favourites.retain(|f| f != id);
        } else {
            self.favourites.push(id.into());
        }
    }
    pub fn used(&mut self, id: &str) {
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.into());
        self.recent.truncate(8);
    }
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        wav::atomic_write(&dir.join("settings.json"), &bytes).map_err(|e| e.to_string())
    }
}

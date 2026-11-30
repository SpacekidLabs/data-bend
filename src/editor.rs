use crate::dsp;
use serde::{Deserialize, Serialize};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub audio: Arc<Vec<f32>>,
    pub selection: Option<Range<usize>>,
    pub markers: Vec<usize>,
    pub fades: [usize; 2],
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    pub state: Snapshot,
    pub zoom: [f64; 2],
    pub volume: f32,
    pub pan: f32,
    pub offset: f64,
    pub muted: bool,
    pub solo: bool,
    pub slices: bool,
    #[serde(skip)]
    pub history: Vec<Snapshot>,
    #[serde(skip)]
    pub history_index: usize,
    #[serde(skip)]
    pub unfaded: Option<Arc<Vec<f32>>>,
}
impl Track {
    pub fn new(index: usize) -> Self {
        let state = Snapshot {
            audio: Arc::new(vec![]),
            selection: None,
            markers: vec![],
            fades: [0, 0],
        };
        Self {
            name: format!("Track {}", index + 1),
            state: state.clone(),
            zoom: [0.0, 1.0],
            volume: 1.0,
            pan: 0.0,
            offset: 0.0,
            muted: false,
            solo: false,
            slices: false,
            history: vec![state],
            history_index: 0,
            unfaded: None,
        }
    }
    /// The selection, unless it is empty. However short, it is what edits act on.
    pub fn selection(&self) -> Option<Range<usize>> {
        self.state.selection.clone().filter(|r| !r.is_empty())
    }
    /// The selection, or the whole track when nothing is selected.
    pub fn range(&self) -> Range<usize> {
        self.selection().unwrap_or(0..self.state.audio.len())
    }
    pub fn checkpoint(&mut self) {
        self.history.truncate(self.history_index + 1);
        self.history.push(self.state.clone());
        self.history_index += 1; // Bound audio history memory, sharing unchanged snapshots.
        while self.history.len() > 100
            || (self.history.len() > 2
                && self
                    .history
                    .iter()
                    .map(|s| s.audio.len() * 4)
                    .sum::<usize>()
                    > 512 * 1024 * 1024)
        {
            self.history.remove(0);
            self.history_index -= 1;
        }
    }
    pub fn undo(&mut self) {
        if self.history_index > 0 {
            self.history_index -= 1;
            self.state = self.history[self.history_index].clone();
            self.unfaded = None;
        }
    }
    pub fn redo(&mut self) {
        if self.history_index + 1 < self.history.len() {
            self.history_index += 1;
            self.state = self.history[self.history_index].clone();
            self.unfaded = None;
        }
    }
    pub fn load(&mut self, audio: Vec<f32>, name: String) {
        self.state = Snapshot {
            audio: Arc::new(audio),
            selection: None,
            markers: vec![],
            fades: [0, 0],
        };
        self.name = name;
        self.zoom = [0.0, 1.0];
        self.slices = false;
        self.unfaded = None;
        self.history = vec![self.state.clone()];
        self.history_index = 0;
    }
    pub fn replace(&mut self, range: Range<usize>, processed: Vec<f32>, adjust_selection: bool) {
        let range = range.start.min(self.state.audio.len())..range.end.min(self.state.audio.len());
        let mut next = Vec::with_capacity(self.state.audio.len() - range.len() + processed.len());
        next.extend_from_slice(&self.state.audio[..range.start]);
        next.extend_from_slice(&processed);
        next.extend_from_slice(&self.state.audio[range.end..]);
        let delta = processed.len() as isize - range.len() as isize;
        for marker in &mut self.state.markers {
            if *marker >= range.end {
                *marker = (*marker as isize + delta).max(0) as usize;
            } else if *marker > range.start {
                *marker = range.start + (*marker - range.start).min(processed.len());
            }
        }
        self.state.markers.sort_unstable();
        self.state.markers.dedup();
        if adjust_selection && self.state.selection.is_some() {
            self.state.selection = Some(range.start..range.start + processed.len());
        }
        if let Some(sel) = &mut self.state.selection {
            sel.start = sel.start.min(next.len());
            sel.end = sel.end.min(next.len());
        }
        self.state.audio = Arc::new(next);
        self.state.fades = [0, 0];
        self.unfaded = None;
        self.checkpoint();
    }
    /// Puts a processed region back, blending `fade` samples at each edge into the
    /// source so it meets its neighbours without a jump.
    pub fn splice(
        &mut self,
        range: Range<usize>,
        mut processed: Vec<f32>,
        adjust_selection: bool,
        fade: usize,
    ) {
        let source = &self.state.audio;
        let n = fade.min(range.len() / 2).min(processed.len() / 2);
        let weight = |i: usize| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
        if range.start > 0 {
            for i in 0..n {
                let dry = source[range.start + i];
                processed[i] = dry + (processed[i] - dry) * weight(i);
            }
        }
        if range.end < source.len() {
            let len = processed.len();
            for i in 0..n {
                let dry = source[range.end - 1 - i];
                let wet = processed[len - 1 - i];
                processed[len - 1 - i] = dry + (wet - dry) * weight(i);
            }
        }
        self.replace(range, processed, adjust_selection);
    }
    pub fn duplicate(&mut self) {
        let range = self.range();
        let audio = self.state.audio[range.clone()].to_vec();
        self.replace(range.end..range.end, audio, false);
    }
    pub fn delete(&mut self) {
        let Some(range) = self.selection() else {
            return;
        };
        self.replace(range, vec![], true);
        self.state.selection = None;
        self.history[self.history_index] = self.state.clone();
    }
    pub fn clear(&mut self) {
        self.state.audio = Arc::new(vec![]);
        self.state.selection = None;
        self.state.markers.clear();
        self.state.fades = [0, 0];
        self.unfaded = None;
        self.checkpoint();
    }
    pub fn detect(&mut self, sr: u32, threshold: f64) {
        self.state.markers = dsp::detect_transients(&self.state.audio, sr, threshold);
        self.state.markers.insert(0, 0);
        self.state.markers.push(self.state.audio.len());
        self.state.markers.sort_unstable();
        self.state.markers.dedup();
    }
    pub fn select_slice(&mut self, index: usize) {
        if index + 1 < self.state.markers.len() {
            self.state.selection = Some(self.state.markers[index]..self.state.markers[index + 1]);
        }
    }
    pub fn selected_slice(&self) -> Option<usize> {
        let start = self.state.selection.as_ref()?.start;
        self.state
            .markers
            .windows(2)
            .position(|w| start >= w[0] && start < w[1])
    }
    pub fn snap(&self, position: usize, sr: u32) -> usize {
        let r = &self.state.audio;
        if r.is_empty() {
            return 0;
        }
        let position = position.min(r.len() - 1);
        let crossing = |i: usize| (r[i] >= 0.0) != (r[i - 1] >= 0.0);
        for d in 0..400.min(sr as usize / 100) {
            if position > d && crossing(position - d) {
                return position - d;
            }
            if position + d > 0 && position + d < r.len() - 1 && crossing(position + d) {
                return position + d;
            }
        }
        position
    }
    pub fn preview_fades(&mut self) {
        let Some(range) = self.state.selection.clone() else {
            return;
        };
        let orig = self.unfaded.get_or_insert_with(|| self.state.audio.clone());
        let mut out = orig.as_ref().clone();
        let [fi, fo] = self.state.fades;
        for i in 0..fi.min(range.len()) {
            let t = i as f64 / fi as f64;
            out[range.start + i] = (out[range.start + i] as f64
                * (0.5 - 0.5 * (std::f64::consts::PI * t).cos()))
                as f32;
        }
        for i in (0..fo.min(range.len())).rev() {
            let ix = range.end - fo.min(range.len()) + i;
            let t = i as f64 / fo as f64;
            out[ix] = (out[ix] as f64 * (0.5 + 0.5 * (std::f64::consts::PI * t).cos())) as f32;
        }
        self.state.audio = Arc::new(out);
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Editor {
    pub tracks: Vec<Track>,
    pub active: usize,
    pub sample_rate: u32,
    pub threshold: f64,
    pub sample_folder: Option<std::path::PathBuf>,
    /// Paste processed regions as they are, with no crossfade at their edges.
    #[serde(default)]
    pub hard_cuts: bool,
}
impl Editor {
    pub fn new(sr: u32) -> Self {
        Self {
            tracks: (0..4).map(Track::new).collect(),
            active: 0,
            sample_rate: sr,
            threshold: 0.08,
            sample_folder: None,
            hard_cuts: false,
        }
    }
    pub fn track(&self) -> &Track {
        &self.tracks[self.active]
    }
    pub fn track_mut(&mut self) -> &mut Track {
        &mut self.tracks[self.active]
    }
    /// Length of the crossfade at the edges of a processed region: 2 ms.
    pub fn edge_fade(&self) -> usize {
        if self.hard_cuts {
            0
        } else {
            self.sample_rate as usize / 500
        }
    }
    pub fn mixdown(&self, stereo: bool) -> Vec<f32> {
        let length = self
            .tracks
            .iter()
            .map(|t| t.state.audio.len() + (t.offset * self.sample_rate as f64).floor() as usize)
            .max()
            .unwrap_or(0)
            .max(self.sample_rate as usize * 10);
        let channels = if stereo { 2 } else { 1 };
        let mut out = vec![0.0f32; length * channels];
        let solo = self
            .tracks
            .iter()
            .any(|t| t.solo && !t.state.audio.is_empty());
        for t in &self.tracks {
            if !t.solo && (t.muted || solo) {
                continue;
            }
            let offset = (t.offset * self.sample_rate as f64).floor() as usize;
            let angle = (t.pan as f64 + 1.0) * std::f64::consts::PI / 4.0;
            for (i, &x) in t.state.audio.iter().enumerate() {
                if stereo {
                    out[(offset + i) * 2] += (x as f64 * t.volume as f64 * angle.cos()) as f32;
                    out[(offset + i) * 2 + 1] += (x as f64 * t.volume as f64 * angle.sin()) as f32;
                } else {
                    out[offset + i] = (out[offset + i] as f64 + x as f64 * t.volume as f64) as f32;
                }
            }
        }
        if !stereo {
            let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
            if peak > 1.0 {
                for x in &mut out {
                    *x = (*x as f64 / peak as f64) as f32;
                }
            }
        }
        out
    }
    pub fn restore(&mut self) {
        if self.tracks.len() != 4
            || self.active >= 4
            || !(8000..=384000).contains(&self.sample_rate)
        {
            *self = Self::new(44100);
            return;
        }
        for t in &mut self.tracks {
            let len = t.state.audio.len();
            if t.state.audio.iter().any(|x| !x.is_finite()) {
                t.clear();
            }
            t.state.markers.retain(|&x| x <= len);
            t.state.markers.sort_unstable();
            t.state.markers.dedup();
            t.state.selection = t
                .state
                .selection
                .take()
                .filter(|r| r.start <= r.end && r.end <= len);
            if !(t.zoom[0] >= 0.0 && t.zoom[1] <= 1.0 && t.zoom[0] < t.zoom[1]) {
                t.zoom = [0.0, 1.0];
            }
            t.history = vec![t.state.clone()];
            t.history_index = 0;
        }
    }
}

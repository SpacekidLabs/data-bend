use crate::{dsp, sound::Sound};
use serde::{Deserialize, Serialize};
use std::{ops::Range, sync::Arc};

fn silence() -> Arc<Sound> {
    Arc::new(vec![].into())
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    /// Saved by `recovery`, next to the rest of the state.
    #[serde(skip, default = "silence")]
    pub audio: Arc<Sound>,
    pub selection: Option<Range<usize>>,
    pub markers: Vec<usize>,
    /// Markers placed or moved by hand. Detect keeps them.
    #[serde(default)]
    pub placed: Vec<usize>,
    /// Where a marker was taken away by hand. Detect puts none back there.
    #[serde(default)]
    pub removed: Vec<usize>,
    /// Starts of the slices that Each Slice leaves alone.
    #[serde(default)]
    pub locked: Vec<usize>,
    pub fades: [usize; 2],
    pub name: String,
    pub sample_rate: u32,
    /// The slice view as it was, brought back when undo or redo crosses a load.
    #[serde(default)]
    pub slices: bool,
    /// Which load this state belongs to.
    #[serde(skip)]
    pub loaded: usize,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub state: Snapshot,
    pub zoom: [f64; 2],
    pub slices: bool,
    #[serde(skip)]
    pub history: Vec<Snapshot>,
    #[serde(skip)]
    pub history_index: usize,
    #[serde(skip)]
    pub unfaded: Option<Arc<Sound>>,
}
impl Track {
    pub fn new(sample_rate: u32) -> Self {
        let state = Snapshot {
            audio: silence(),
            selection: None,
            markers: vec![],
            placed: vec![],
            removed: vec![],
            locked: vec![],
            fades: [0, 0],
            name: "Untitled".into(),
            sample_rate,
            slices: false,
            loaded: 0,
        };
        Self {
            state: state.clone(),
            zoom: [0.0, 1.0],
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
            || (self.history.len() > 2 && self.history_bytes() > 512 * 1024 * 1024)
        {
            self.history.remove(0);
            self.history_index -= 1;
        }
    }
    /// Steps that only moved markers or the selection share their audio.
    fn history_bytes(&self) -> usize {
        let mut seen: Vec<*const Sound> = vec![];
        let mut bytes = 0;
        for step in &self.history {
            let audio = Arc::as_ptr(&step.audio);
            if !seen.contains(&audio) {
                seen.push(audio);
                bytes += step.audio.bytes();
            }
        }
        bytes
    }
    pub fn undo(&mut self) {
        if self.history_index > 0 {
            self.go_to(self.history_index - 1);
        }
    }
    pub fn redo(&mut self) {
        if self.history_index + 1 < self.history.len() {
            self.go_to(self.history_index + 1);
        }
    }
    fn go_to(&mut self, index: usize) {
        self.keep_view();
        self.history_index = index;
        let loaded = self.state.loaded;
        self.state = self.history[index].clone();
        self.unfaded = None;
        if self.state.loaded != loaded {
            self.slices = self.state.slices;
            self.zoom = [0.0, 1.0];
        }
    }
    /// Crossing a load brings back markers and the slice view, even those that
    /// were never an undo step of their own.
    fn keep_view(&mut self) {
        let markers = self.state.markers.clone();
        let step = &mut self.history[self.history_index];
        if Arc::ptr_eq(&step.audio, &self.state.audio) {
            step.markers = markers;
        }
        step.slices = self.slices;
    }
    /// Replaces the sound. Undo brings back the previous one.
    pub fn load(&mut self, audio: impl Into<Sound>, sample_rate: u32, name: String) {
        self.keep_view();
        let loaded = self.history.iter().map(|s| s.loaded).max().unwrap_or(0) + 1;
        self.state = Snapshot {
            audio: Arc::new(audio.into()),
            selection: None,
            markers: vec![],
            placed: vec![],
            removed: vec![],
            locked: vec![],
            fades: [0, 0],
            name,
            sample_rate,
            slices: false,
            loaded,
        };
        self.zoom = [0.0, 1.0];
        self.slices = false;
        self.unfaded = None;
        self.checkpoint();
    }
    pub fn replace(
        &mut self,
        range: Range<usize>,
        processed: impl Into<Sound>,
        adjust_selection: bool,
    ) {
        let processed: Sound = processed.into();
        let source = &self.state.audio;
        let range = range.start.min(source.len())..range.end.min(source.len());
        let next = Sound::new(
            source
                .channels()
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let wet = processed.channel(i.min(processed.channels().len() - 1));
                    [&c[..range.start], wet, &c[range.end..]].concat()
                })
                .collect(),
        );
        let delta = processed.len() as isize - range.len() as isize;
        let state = &mut self.state;
        for list in [
            &mut state.markers,
            &mut state.placed,
            &mut state.removed,
            &mut state.locked,
        ] {
            for marker in list.iter_mut() {
                if *marker >= range.end {
                    *marker = (*marker as isize + delta).max(0) as usize;
                } else if *marker > range.start {
                    *marker = range.start + (*marker - range.start).min(processed.len());
                }
            }
            list.sort_unstable();
            list.dedup();
        }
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
        processed: impl Into<Sound>,
        adjust_selection: bool,
        fade: usize,
    ) {
        let processed: Sound = processed.into();
        let len = self.state.audio.len();
        let source = self.state.audio.slice(range.clone());
        let blended = processed.blend_edges(&source, fade, range.start > 0, range.end < len);
        self.replace(range, blended, adjust_selection);
    }
    /// Takes over a sound whose slices were processed one by one, in one undo step.
    /// `markers` says where each of the old markers is now.
    pub fn replace_slices(&mut self, audio: Arc<Sound>, markers: &[usize]) {
        let state = &mut self.state;
        let moved = |list: &[usize]| -> Vec<usize> {
            let old = state.markers.iter().zip(markers);
            old.filter(|(m, _)| list.contains(m))
                .map(|(_, n)| *n)
                .collect()
        };
        let (placed, locked) = (moved(&state.placed), moved(&state.locked));
        state.placed = placed;
        state.locked = locked;
        state.removed.clear();
        state.selection = None;
        state.fades = [0, 0];
        state.audio = audio;
        state.markers = markers.to_vec();
        state.markers.dedup();
        self.unfaded = None;
        self.checkpoint();
    }
    pub fn is_locked(&self, slice: usize) -> bool {
        let start = self.state.markers.get(slice);
        start.is_some_and(|m| self.state.locked.contains(m))
    }
    pub fn toggle_lock(&mut self, slice: usize) {
        let Some(&start) = self.state.markers.get(slice) else {
            return;
        };
        if self.is_locked(slice) {
            self.state.locked.retain(|m| *m != start);
        } else {
            self.state.locked.push(start);
        }
        self.checkpoint();
    }
    pub fn duplicate(&mut self) {
        let range = self.range();
        let audio = self.state.audio.slice(range.clone());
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
        self.state.audio = silence();
        self.state.selection = None;
        self.state.markers.clear();
        self.state.placed.clear();
        self.state.removed.clear();
        self.state.locked.clear();
        self.state.fades = [0, 0];
        self.unfaded = None;
        self.checkpoint();
    }
    /// Replaces the markers with detected ones, around the hand edits.
    pub fn set_detected(&mut self, mut detected: Vec<usize>) {
        let near = self.state.sample_rate as usize / 100;
        detected.retain(|m| {
            let close = |list: &[usize]| list.iter().any(|x| x.abs_diff(*m) < near);
            !close(&self.state.placed) && !close(&self.state.removed)
        });
        detected.extend(&self.state.placed);
        self.set_markers(detected);
    }
    /// Replaces all markers, hand edits included.
    pub fn set_grid(&mut self, markers: Vec<usize>) {
        self.state.locked.clear();
        self.state.placed.clear();
        self.state.removed.clear();
        self.set_markers(markers);
    }
    fn set_markers(&mut self, mut markers: Vec<usize>) {
        let len = self.state.audio.len();
        markers.retain(|&m| m < len);
        markers.extend([0, len]);
        markers.sort_unstable();
        markers.dedup();
        self.state.markers = markers;
        self.checkpoint();
    }
    /// Markers that cut the sound into equal parts.
    pub fn equal_parts(&self, parts: usize) -> Vec<usize> {
        let len = self.state.audio.len();
        (0..parts).map(|i| len * i / parts.max(1)).collect()
    }
    /// Markers every `beats` beats (a fraction for smaller notes) at a tempo.
    pub fn at_tempo(&self, bpm: f64, beats: f64) -> Vec<usize> {
        let step = 60.0 / bpm * beats * self.state.sample_rate as f64;
        if !(step.is_finite() && step >= 1.0) {
            return vec![];
        }
        let count = (self.state.audio.len() as f64 / step).ceil() as usize;
        (0..count)
            .map(|i| (i as f64 * step).round() as usize)
            .collect()
    }
    pub fn add_marker(&mut self, position: usize) {
        let at = self.snap(position, self.state.sample_rate);
        let len = self.state.audio.len();
        if at == 0 || at >= len || self.state.markers.contains(&at) {
            return;
        }
        self.state.removed.retain(|&m| m != at);
        self.state.placed.push(at);
        let mut markers = self.state.markers.clone();
        markers.push(at);
        self.set_markers(markers);
    }
    /// Takes away a marker between two slices, which joins them.
    pub fn remove_marker(&mut self, index: usize) {
        if index == 0 || index + 1 >= self.state.markers.len() {
            return;
        }
        let at = self.state.markers.remove(index);
        self.forget(at);
        self.checkpoint();
    }
    fn forget(&mut self, marker: usize) {
        if self.state.placed.contains(&marker) {
            self.state.placed.retain(|&m| m != marker);
        } else {
            self.state.removed.push(marker);
        }
    }
    /// After a marker was dragged from `from`.
    pub fn marker_moved(&mut self, index: usize, from: usize) {
        let Some(&to) = self.state.markers.get(index) else {
            return;
        };
        if to != from {
            self.forget(from);
            self.state.placed.push(to);
            for m in self.state.locked.iter_mut().filter(|m| **m == from) {
                *m = to;
            }
            self.checkpoint();
        }
    }
    /// Cuts the selected slice in half.
    pub fn split_slice(&mut self) {
        if let Some(i) = self.selected_slice() {
            let (a, b) = (self.state.markers[i], self.state.markers[i + 1]);
            self.add_marker(a + (b - a) / 2);
            self.select_slice(i);
        }
    }
    /// Joins the selected slice with the next one.
    pub fn merge_slice(&mut self) {
        if let Some(i) = self.selected_slice() {
            self.remove_marker(i + 1);
            self.select_slice(i);
        }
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
        let audio = &self.state.audio;
        if audio.is_empty() {
            return 0;
        }
        let position = position.min(audio.len() - 1);
        let near = position.saturating_sub(450)..(position + 450).min(audio.len());
        let guide = audio.slice(near.clone());
        let r = guide.guide();
        let r = |i: usize| r[i - near.start];
        let crossing = |i: usize| (r(i) >= 0.0) != (r(i - 1) >= 0.0);
        for d in 0..400.min(sr as usize / 100) {
            if position > d && crossing(position - d) {
                return position - d;
            }
            if position + d > 0 && position + d < audio.len() - 1 && crossing(position + d) {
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
        let [fi, fo] = self.state.fades;
        let mut channels = orig.channels().to_vec();
        for out in &mut channels {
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
        }
        self.state.audio = Arc::new(Sound::new(channels));
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Editor {
    pub track: Track,
    pub threshold: f64,
    pub sample_folder: Option<std::path::PathBuf>,
    /// Paste processed regions as they are, with no crossfade at their edges.
    #[serde(default)]
    pub hard_cuts: bool,
    /// Process the channels of a stereo file independently.
    #[serde(default)]
    pub unlinked: bool,
}
impl Editor {
    pub fn new(sr: u32) -> Self {
        Self {
            track: Track::new(sr),
            threshold: 0.08,
            sample_folder: None,
            hard_cuts: false,
            unlinked: false,
        }
    }
    /// The track's rate is that of the file in it.
    pub fn sample_rate(&self) -> u32 {
        self.track.state.sample_rate
    }
    /// Length of the crossfade at the edges of a processed region: 2 ms.
    pub fn edge_fade(&self) -> usize {
        if self.hard_cuts {
            0
        } else {
            self.sample_rate() as usize / 500
        }
    }
    /// Makes a state read from disk safe to use, without giving up its audio.
    pub fn restore(&mut self) {
        let t = &mut self.track;
        if !dsp::rate::RATES.contains(&t.state.sample_rate) {
            t.state.sample_rate = 44100;
        }
        if t.state.audio.iter().any(|x| !x.is_finite()) {
            let finite = |x: &f32| if x.is_finite() { *x } else { 0.0 };
            t.state.audio = Arc::new(t.state.audio.map(|c| c.iter().map(finite).collect()));
        }
        let len = t.state.audio.len();
        t.state.markers.retain(|&x| x <= len);
        t.state.markers.sort_unstable();
        t.state.markers.dedup();
        t.state.selection = t
            .state
            .selection
            .take()
            .filter(|r| r.start <= r.end && r.end <= len);
        let longest = t.range().len();
        t.state.fades = t.state.fades.map(|f| f.min(longest));
        if !(t.zoom[0] >= 0.0 && t.zoom[1] <= 1.0 && t.zoom[0] < t.zoom[1]) {
            t.zoom = [0.0, 1.0];
        }
        t.history = vec![t.state.clone()];
        t.history_index = 0;
    }
}

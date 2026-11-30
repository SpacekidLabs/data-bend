use crate::{dsp, sound::Sound};
use serde_json::Value;
use std::{ops::Range, sync::Arc};

/// A modal owns a frozen source region. Previews never edit the track or its history.
pub struct EffectSession {
    request: RenderRequest,
    enabled: bool,
    pending: Option<u64>,
    rendered: Option<Arc<Sound>>,
}

#[derive(Clone)]
pub struct RenderRequest {
    pub revision: u64,
    id: String,
    params: Value,
    source: Arc<Sound>,
    range: Range<usize>,
    sample_rate: u32,
    seed: u32,
    linked: bool,
}

impl RenderRequest {
    pub fn render(&self) -> Result<Arc<Sound>, String> {
        if self.range.end > self.source.len() || self.range.is_empty() {
            return Err("Select a non-empty audio region".into());
        }
        let input = self.source.slice(self.range.clone());
        let mut output = dsp::process_sound(
            &self.id,
            &input,
            self.sample_rate,
            &self.params,
            self.seed,
            self.linked,
        )?;
        if dsp::matches_level(&self.id) {
            output = dsp::level::match_sound(&input, output, self.sample_rate, self.linked);
        }
        Ok(Arc::new(output))
    }
}

impl EffectSession {
    pub fn new(
        id: String,
        params: Value,
        source: Arc<Sound>,
        range: Range<usize>,
        sample_rate: u32,
        seed: u32,
        linked: bool,
    ) -> Self {
        Self {
            request: RenderRequest {
                revision: 0,
                id,
                params,
                source,
                range,
                sample_rate,
                seed,
                linked,
            },
            enabled: false,
            pending: None,
            rendered: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn start(&mut self) {
        self.enabled = true;
    }
    pub fn stop(&mut self) {
        self.enabled = false;
        // A result already in flight must not restart playback after Stop.
        self.request.revision += 1;
        self.rendered = None;
    }
    pub fn set_params(&mut self, params: Value) -> bool {
        if self.request.params == params {
            return false;
        }
        self.request.params = params;
        self.request.revision += 1;
        self.rendered = None;
        true
    }
    pub fn set_linked(&mut self, linked: bool) -> bool {
        if self.request.linked == linked {
            return false;
        }
        self.request.linked = linked;
        self.request.revision += 1;
        self.rendered = None;
        true
    }
    pub fn next_preview(&mut self) -> Option<RenderRequest> {
        if !self.enabled || self.pending.is_some() || self.rendered.is_some() {
            return None;
        }
        self.pending = Some(self.request.revision);
        Some(self.request.clone())
    }
    /// Only the newest settings may reach the audio device. Stale errors are ignored too.
    pub fn finish(
        &mut self,
        revision: u64,
        result: Result<Arc<Sound>, String>,
    ) -> Option<Result<Arc<Sound>, String>> {
        if self.pending != Some(revision) {
            return None;
        }
        self.pending = None;
        if !self.enabled || revision != self.request.revision {
            return None;
        }
        let result = result.and_then(|audio| {
            if audio.is_empty() {
                Err("This setting produces no audio; change the effect settings".into())
            } else {
                Ok(audio)
            }
        });
        match result {
            Ok(audio) => {
                self.rendered = Some(audio.clone());
                Some(Ok(audio))
            }
            Err(error) => {
                self.stop();
                Some(Err(error))
            }
        }
    }
    /// The region as it is now, for A/B.
    pub fn dry(&self) -> Arc<Sound> {
        let r = &self.request;
        let end = r.range.end.min(r.source.len());
        Arc::new(r.source.slice(r.range.start.min(end)..end))
    }
    pub fn commit_request(&self) -> RenderRequest {
        self.request.clone()
    }
    pub fn cached(&self) -> Option<Arc<Sound>> {
        self.rendered.clone()
    }
}

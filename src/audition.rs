use crate::dsp;
use serde_json::Value;
use std::{ops::Range, sync::Arc};

/// A modal owns a frozen source region. Previews never edit the track or its history.
pub struct EffectSession {
    request: RenderRequest,
    enabled: bool,
    pending: Option<u64>,
    rendered: Option<Arc<Vec<f32>>>,
}

#[derive(Clone)]
pub struct RenderRequest {
    pub revision: u64,
    id: String,
    params: Value,
    source: Arc<Vec<f32>>,
    range: Range<usize>,
    sample_rate: u32,
    seed: u32,
}

impl RenderRequest {
    pub fn render(&self) -> Result<Arc<Vec<f32>>, String> {
        let input = self
            .source
            .get(self.range.clone())
            .ok_or("Invalid effect region")?;
        if input.is_empty() {
            return Err("Select a non-empty audio region".into());
        }
        let mut output = dsp::process(&self.id, input, self.sample_rate, &self.params, self.seed)?;
        if !["wavesetKMeans", "spectralRotator"].contains(&self.id.as_str()) {
            dsp::gain_match(input, &mut output);
        }
        Ok(Arc::new(output))
    }
}

impl EffectSession {
    pub fn new(
        id: String,
        params: Value,
        source: Arc<Vec<f32>>,
        range: Range<usize>,
        sample_rate: u32,
        seed: u32,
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
        result: Result<Arc<Vec<f32>>, String>,
    ) -> Option<Result<Arc<Vec<f32>>, String>> {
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
    pub fn commit_request(&self) -> RenderRequest {
        self.request.clone()
    }
    pub fn cached(&self) -> Option<Arc<Vec<f32>>> {
        self.rendered.clone()
    }
}

use crate::{
    catalog::{self, Processor},
    dsp::{self, Random},
    sound::Sound,
};
use serde_json::Value;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

/// One processor with its settings and random seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub id: String,
    pub params: Value,
    pub seed: u32,
}
impl Step {
    /// A processor picked at random, with random settings.
    pub fn random(seed: u32, locked: &Locked) -> Self {
        let mut rng = Random::scattered(seed);
        let all = catalog::all();
        let p = &all[rng.index(all.len())];
        Self::with_random_settings(p, p.defaults(), locked, &mut rng)
    }
    fn with_random_settings(
        p: &Processor,
        mut params: Value,
        locked: &Locked,
        rng: &mut Random,
    ) -> Self {
        let none = BTreeSet::new();
        p.randomize(&mut params, locked.get(&p.id).unwrap_or(&none), rng);
        Self {
            id: p.id.clone(),
            params,
            seed: (rng.next() * u32::MAX as f64) as u32,
        }
    }
    /// The processor's name, and its settings in one line.
    pub fn describe(&self) -> (String, String) {
        let Some(p) = catalog::all().iter().find(|p| p.id == self.id) else {
            return (self.id.clone(), String::new());
        };
        let settings: Vec<String> = p
            .controls
            .iter()
            .map(|(key, c)| {
                let value = &self.params[key];
                let option = c["options"]
                    .as_array()
                    .and_then(|o| o.iter().find(|o| o["value"] == *value))
                    .and_then(|o| o["label"].as_str());
                let label = c["label"].as_str().unwrap_or(key);
                match option {
                    Some(name) => format!("{label} {name}"),
                    None => format!("{label} {}", value.as_f64().unwrap_or(0.0)),
                }
            })
            .collect();
        (p.title.clone(), settings.join(", "))
    }
    /// The step on a region of its own, at the region's loudness.
    pub fn render(&self, input: &Sound, sr: u32, linked: bool) -> Result<Sound, String> {
        let out = dsp::process_sound(&self.id, input, sr, &self.params, self.seed, linked)?;
        Ok(if dsp::matches_level(&self.id) {
            dsp::level::match_sound(input, out, sr, linked)
        } else {
            out
        })
    }
}
/// Controls Random leaves alone, by processor.
pub type Locked = std::collections::BTreeMap<String, BTreeSet<String>>;

/// What is done to the region.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// One processor after the other on the whole region.
    Steps(Vec<Step>),
    /// A processor on every slice by itself.
    Slices(Slices),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Slices {
    pub markers: Vec<usize>,
    /// Starts of the slices to leave alone.
    pub skip: Vec<usize>,
    pub each: Each,
    /// Crossfade at the edges of every slice.
    pub fade: usize,
    /// Controls that keep their value in random settings.
    pub locked: Locked,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Each {
    Same(Step),
    /// The same processor with new settings on every slice.
    Settings(Step),
    /// Another processor and settings on every slice.
    Processor(u32),
}
/// A rendered region, and where its slice markers ended up if it was cut into slices.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub audio: Arc<Sound>,
    pub markers: Option<Vec<usize>>,
}
impl std::ops::Deref for Rendered {
    type Target = Sound;
    fn deref(&self) -> &Sound {
        &self.audio
    }
}
const LONGEST: usize = 2 * 60 * 60;

impl Slices {
    fn render(&self, source: &Sound, sr: u32, linked: bool) -> Result<Rendered, String> {
        let mut parts: Vec<Sound> = vec![];
        let mut markers = vec![];
        let mut at = 0;
        let mut push = |part: Sound, at: &mut usize| {
            *at += part.len();
            parts.push(part);
        };
        let first = self.markers.first().copied().unwrap_or(0);
        let last = self.markers.last().copied().unwrap_or(0).min(source.len());
        push(source.slice(0..first.min(source.len())), &mut at);
        for (i, w) in self.markers.windows(2).enumerate() {
            markers.push(at);
            let (start, end) = (w[0].min(last), w[1].min(last));
            let dry = source.slice(start..end);
            let part = if self.skip.contains(&w[0]) || dry.is_empty() {
                dry
            } else {
                self.each_slice(i, dry, sr, linked)?
                    .unwrap_or_else(|| source.slice(start..end))
            };
            push(part, &mut at);
            if at > LONGEST * sr as usize {
                return Err("Result exceeds two hours".into());
            }
        }
        markers.push(at);
        push(source.slice(last..source.len()), &mut at);
        let channels = (0..source.channels().len())
            .map(|c| {
                parts
                    .iter()
                    .flat_map(|p| p.channel(c.min(p.channels().len() - 1)))
                    .copied()
                    .collect()
            })
            .collect();
        Ok(Rendered {
            audio: Arc::new(Sound::new(channels)),
            markers: Some(markers),
        })
    }
    /// None leaves the slice as it is: random settings that fail on it, or give nothing.
    fn each_slice(
        &self,
        index: usize,
        dry: Sound,
        sr: u32,
        linked: bool,
    ) -> Result<Option<Sound>, String> {
        let mix = |seed: u32, attempt: u32| {
            let n = (index as u32).wrapping_mul(8).wrapping_add(attempt);
            seed.wrapping_add(n.wrapping_mul(0x9e3779b9))
        };
        let finish = |wet: Sound| wet.blend_edges(&dry, self.fade, true, true);
        if let Each::Same(step) = &self.each {
            let step = Step {
                seed: mix(step.seed, 0),
                ..step.clone()
            };
            // A slice too short for the processor stays; other errors concern every slice.
            return match step.render(&dry, sr, linked) {
                Ok(wet) => Ok(Some(finish(wet))),
                Err(e) if e == "No segments found" => Ok(None),
                Err(e) => Err(e),
            };
        }
        for attempt in 0..4 {
            let step = match &self.each {
                Each::Settings(step) => {
                    let Some(p) = catalog::all().iter().find(|p| p.id == step.id) else {
                        return Ok(None);
                    };
                    let mut rng = Random::scattered(mix(step.seed, attempt));
                    Step::with_random_settings(p, step.params.clone(), &self.locked, &mut rng)
                }
                Each::Processor(seed) => Step::random(mix(*seed, attempt), &self.locked),
                Each::Same(_) => unreachable!(),
            };
            if let Ok(wet) = step.render(&dry, sr, linked)
                && !wet.is_empty()
            {
                return Ok(Some(finish(wet)));
            }
        }
        Ok(None)
    }
}
/// A modal owns a frozen source region. Previews never edit the track or its history.
pub struct EffectSession {
    request: RenderRequest,
    enabled: bool,
    pending: Option<u64>,
    rendered: Option<Rendered>,
}

#[derive(Clone)]
pub struct RenderRequest {
    pub revision: u64,
    work: Work,
    source: Arc<Sound>,
    range: Range<usize>,
    sample_rate: u32,
    linked: bool,
}

impl RenderRequest {
    pub fn render(&self) -> Result<Rendered, String> {
        if self.range.end > self.source.len() || self.range.is_empty() {
            return Err("Select a non-empty audio region".into());
        }
        let input = self.source.slice(self.range.clone());
        match &self.work {
            Work::Slices(slices) => slices.render(&input, self.sample_rate, self.linked),
            Work::Steps(steps) => {
                let mut audio = input;
                for (i, step) in steps.iter().enumerate() {
                    audio = step
                        .render(&audio, self.sample_rate, self.linked)
                        .map_err(|e| match steps.len() {
                            1 => e,
                            _ => format!("Step {}: {e}", i + 1),
                        })?;
                }
                Ok(Rendered {
                    audio: Arc::new(audio),
                    markers: None,
                })
            }
        }
    }
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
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
                work: Work::Steps(vec![Step { id, params, seed }]),
                source,
                range,
                sample_rate,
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
    /// Changes the settings of a single effect on the region.
    pub fn set_params(&mut self, params: Value) -> bool {
        let Work::Steps(steps) = &self.request.work else {
            return false;
        };
        let mut steps = steps.clone();
        steps[0].params = params;
        self.set_work(Work::Steps(steps), self.request.range.clone())
    }
    pub fn set_work(&mut self, work: Work, range: Range<usize>) -> bool {
        if self.request.work == work && self.request.range == range {
            return false;
        }
        self.request.work = work;
        self.request.range = range;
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
        result: Result<Rendered, String>,
    ) -> Option<Result<Rendered, String>> {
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
    /// The track audio the session was opened on.
    pub fn source(&self) -> &Arc<Sound> {
        &self.request.source
    }
    pub fn commit_request(&self) -> RenderRequest {
        self.request.clone()
    }
    pub fn cached(&self) -> Option<Rendered> {
        self.rendered.clone()
    }
}

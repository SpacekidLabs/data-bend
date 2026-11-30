use std::{borrow::Cow, ops::Range};

/// Mono or stereo audio. Both channels have the same length.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound(Vec<Vec<f32>>);

impl Sound {
    /// Takes the first two channels, and pads the shorter one with silence.
    pub fn new(mut channels: Vec<Vec<f32>>) -> Self {
        channels.truncate(2);
        if channels.is_empty() {
            channels.push(vec![]);
        }
        let len = channels.iter().map(Vec::len).max().unwrap_or(0);
        for c in &mut channels {
            c.resize(len, 0.0);
        }
        Self(channels)
    }
    /// Length in frames.
    pub fn len(&self) -> usize {
        self.0[0].len()
    }
    pub fn is_empty(&self) -> bool {
        self.0[0].is_empty()
    }
    pub fn channels(&self) -> &[Vec<f32>] {
        &self.0
    }
    pub fn is_stereo(&self) -> bool {
        self.0.len() == 2
    }
    pub fn channel(&self, index: usize) -> &[f32] {
        &self.0[index]
    }
    pub fn bytes(&self) -> usize {
        self.len() * self.0.len() * 4
    }
    /// The same change on each channel.
    pub fn map(&self, f: impl FnMut(&Vec<f32>) -> Vec<f32>) -> Self {
        Self::new(self.0.iter().map(f).collect())
    }
    pub fn slice(&self, range: Range<usize>) -> Self {
        self.map(|c| c[range.clone()].to_vec())
    }
    /// Fades `fade` frames at the ends into the source it was made from, so it meets
    /// what is around it without a jump.
    pub fn blend_edges(&self, source: &Sound, fade: usize, start: bool, end: bool) -> Self {
        let len = self.len();
        let n = fade.min(source.len() / 2).min(len / 2);
        let weight = |i: usize| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
        let mut channels = self.0.clone();
        for (wet, dry) in channels.iter_mut().zip(&source.0) {
            for i in 0..n {
                if start {
                    wet[i] = dry[i] + (wet[i] - dry[i]) * weight(i);
                }
                if end {
                    let d = dry[dry.len() - 1 - i];
                    let w = &mut wet[len - 1 - i];
                    *w = d + (*w - d) * weight(i);
                }
            }
        }
        Self::new(channels)
    }
    pub fn iter(&self) -> impl Iterator<Item = &f32> {
        self.0.iter().flatten()
    }
    /// One channel to find slice points in: the average at the level of the louder
    /// channel, or that channel when the two cancel out.
    pub fn guide(&self) -> Cow<'_, [f32]> {
        let [l, r] = self.0.as_slice() else {
            return Cow::Borrowed(&self.0[0]);
        };
        let rms = crate::dsp::level::rms;
        let loudest = rms(l).max(rms(r));
        let mut mix: Vec<f32> = l.iter().zip(r).map(|(l, r)| (l + r) * 0.5).collect();
        let level = rms(&mix);
        if level < 0.1 * loudest {
            return Cow::Borrowed(if rms(l) >= rms(r) { l } else { r });
        }
        if level > 0.0 {
            let gain = (loudest / level) as f32;
            for x in &mut mix {
                *x *= gain;
            }
        }
        Cow::Owned(mix)
    }
}
impl From<Vec<f32>> for Sound {
    fn from(mono: Vec<f32>) -> Self {
        Self::new(vec![mono])
    }
}

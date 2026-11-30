use crate::{editor::Track, sound::Sound, wav};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// How Export Slice Kit writes its files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kit {
    /// File name; `{name}` is the sound's name and `{n}` the number of the slice.
    pub pattern: String,
    /// Folder made for the kit, also with `{name}`. Empty for none.
    pub subfolder: String,
    pub trim: bool,
    /// Quieter than this counts as silence.
    pub silence_db: f64,
    pub fade_in_ms: f64,
    pub fade_out_ms: f64,
    pub normalise: bool,
    pub artist: String,
    pub genre: String,
    pub comment: String,
    /// Where the last kit went.
    pub folder: Option<PathBuf>,
}
impl Default for Kit {
    fn default() -> Self {
        Self {
            pattern: "{name}_{n}".into(),
            subfolder: "{name} kit".into(),
            trim: true,
            silence_db: -60.0,
            fade_in_ms: 0.0,
            fade_out_ms: 5.0,
            normalise: false,
            artist: String::new(),
            genre: String::new(),
            comment: String::new(),
            folder: None,
        }
    }
}
/// Peak of a normalised slice, -0.3 dB.
const PEAK: f32 = 0.966;

impl Kit {
    /// Writes the slices under `dir` and returns what was done. Nothing is overwritten.
    pub fn export(&self, track: &Track, dir: &Path) -> Result<String, String> {
        let state = &track.state;
        let name = Path::new(&state.name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let markers = if state.markers.len() > 1 {
            state.markers.clone()
        } else {
            vec![0, state.audio.len()]
        };
        let mut slices = vec![];
        let mut silent = 0;
        for w in markers.windows(2) {
            let slice = self.prepare(&state.audio.slice(w[0]..w[1]), state.sample_rate);
            if slice.is_empty() {
                silent += 1;
            } else {
                slices.push(slice);
            }
        }
        if slices.is_empty() {
            return Err("There is nothing to export".into());
        }
        let dir = self.target(dir, &name);
        let digits = slices.len().to_string().len().max(2);
        let files: Vec<PathBuf> = (1..=slices.len())
            .map(|n| dir.join(format!("{}.wav", self.file_name(&name, n, digits))))
            .collect();
        if let Some(taken) = files.iter().find(|f| f.exists()) {
            return Err(format!("{} already exists", taken.display()));
        }
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (file, slice) in files.iter().zip(&slices) {
            let title = file.file_stem().unwrap_or_default().to_string_lossy();
            let tags = [
                (b"INAM", title.as_ref()),
                (b"IART", self.artist.trim()),
                (b"IGNR", self.genre.trim()),
                (b"ICMT", self.comment.trim()),
            ];
            let bytes = wav::encode_tagged(slice, state.sample_rate, &tags)?;
            wav::create(file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        let mut done = format!("Exported {} slices to {}", slices.len(), dir.display());
        if silent > 0 {
            done += &format!(", {silent} silent left out");
        }
        Ok(done)
    }
    /// The kit's folder. One that has files in it already is left alone.
    fn target(&self, dir: &Path, name: &str) -> PathBuf {
        let folder = clean(&self.subfolder.replace("{name}", name));
        if folder.is_empty() {
            return dir.into();
        }
        let free = |p: &Path| fs::read_dir(p).map_or(!p.exists(), |mut d| d.next().is_none());
        (1..)
            .map(|n| match n {
                1 => dir.join(&folder),
                n => dir.join(format!("{folder} {n}")),
            })
            .find(|p| free(p))
            .unwrap()
    }
    pub fn file_name(&self, name: &str, n: usize, digits: usize) -> String {
        let mut pattern = self.pattern.trim().to_owned();
        if !pattern.contains("{n}") {
            pattern += "_{n}";
        }
        clean(
            &pattern
                .replace("{n}", &format!("{n:0digits$}"))
                .replace("{name}", name),
        )
    }
    pub fn prepare(&self, slice: &Sound, sr: u32) -> Sound {
        let mut out = slice.clone();
        if self.trim {
            let limit = 10f64.powf(self.silence_db / 20.0) as f32;
            let loud = |i: &usize| slice.channels().iter().any(|c| c[*i].abs() > limit);
            let Some(first) = (0..slice.len()).find(loud) else {
                return Sound::from(vec![]);
            };
            let last = (0..slice.len()).rev().find(loud).unwrap_or(first);
            out = slice.slice(first..last + 1);
        }
        let len = out.len();
        let frames = |ms: f64| ((ms / 1000.0 * sr as f64) as usize).min(len);
        let (fade_in, fade_out) = (frames(self.fade_in_ms), frames(self.fade_out_ms));
        let gain = |i: usize| {
            let a = if i < fade_in {
                i as f32 / fade_in as f32
            } else {
                1.0
            };
            let left = len - 1 - i;
            let b = if left < fade_out {
                left as f32 / fade_out as f32
            } else {
                1.0
            };
            a * b
        };
        out = out.map(|c| c.iter().enumerate().map(|(i, x)| x * gain(i)).collect());
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        if self.normalise && peak > 1e-6 {
            out = out.map(|c| c.iter().map(|x| x * PEAK / peak).collect());
        }
        out
    }
}
/// A name any file system takes.
fn clean(name: &str) -> String {
    name.chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .into()
}

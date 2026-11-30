use crate::{
    editor::{Editor, Track},
    wav,
};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct Loaded {
    pub editor: Editor,
    /// Something the user should know about what was recovered.
    pub note: Option<String>,
}
/// The state DATABEND 2.0 saved: four tracks, audio as JSON numbers.
#[derive(Deserialize)]
struct Multitrack {
    tracks: Vec<OldTrack>,
    active: usize,
    sample_rate: u32,
    threshold: f64,
    sample_folder: Option<PathBuf>,
}
#[derive(Deserialize)]
struct OldTrack {
    name: String,
    state: OldState,
    zoom: [f64; 2],
    slices: bool,
}
#[derive(Deserialize)]
struct OldState {
    /// JSON has no NaN or infinity; they were written as null.
    audio: Vec<Option<f32>>,
    selection: Option<std::ops::Range<usize>>,
    markers: Vec<usize>,
    fades: [usize; 2],
}

pub fn load(dir: &Path, default_rate: u32) -> Loaded {
    let path = dir.join("recovery.json");
    let mut note = None;
    let editor = match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            note = Some(format!("Recovery data couldn't be read: {e}"));
            None
        }
        Ok(bytes) => {
            if let Ok(old) = serde_json::from_slice::<Multitrack>(&bytes) {
                let (editor, message) = migrate(old, &path, dir);
                note = message;
                Some(editor)
            } else if let Ok(editor) = serde_json::from_slice::<Editor>(&bytes) {
                Some(editor)
            } else {
                note = Some(match keep(&path, dir, "recovery-unreadable") {
                    Ok(kept) => format!("Recovery data couldn't be read; kept as {}", name(&kept)),
                    Err(e) => format!("Recovery data couldn't be read: {e}"),
                });
                None
            }
        }
    };
    let mut editor = editor.unwrap_or_else(|| Editor::new(default_rate));
    editor.restore();
    Loaded { editor, note }
}
fn migrate(old: Multitrack, path: &Path, dir: &Path) -> (Editor, Option<String>) {
    // The old file stays, so nothing depends on this migration going right.
    let mut problem = keep(path, dir, "recovery-2.0").err().map(|e| e.to_string());
    let mut editor = Editor::new(old.sample_rate);
    editor.threshold = old.threshold;
    editor.sample_folder = old.sample_folder;
    let active = if old
        .tracks
        .get(old.active)
        .is_some_and(|t| !t.state.audio.is_empty())
    {
        Some(old.active)
    } else {
        old.tracks.iter().position(|t| !t.state.audio.is_empty())
    };
    let mut written = 0;
    for (i, t) in old.tracks.into_iter().enumerate() {
        let audio: Vec<f32> = t
            .state
            .audio
            .into_iter()
            .map(|x| x.filter(|x| x.is_finite()).unwrap_or(0.0))
            .collect();
        if Some(i) == active {
            editor.track = Track::new();
            let track = &mut editor.track;
            track.name = t.name;
            track.zoom = t.zoom;
            track.slices = t.slices;
            track.state.audio = Arc::new(audio);
            track.state.selection = t.state.selection;
            track.state.markers = t.state.markers;
            track.state.fades = t.state.fades;
        } else if !audio.is_empty() {
            let folder = dir.join("recovered-tracks");
            let saved = wav::encode_float(&audio, old.sample_rate).and_then(|bytes| {
                fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                let stem = t.name.strip_suffix(".wav").unwrap_or(&t.name);
                write_new(&folder, stem, "wav", &bytes).map_err(|e| e.to_string())
            });
            match saved {
                Ok(_) => written += 1,
                Err(e) => problem = Some(e),
            }
        }
    }
    let note = match problem {
        Some(e) => Some(format!("Couldn't save the other tracks: {e}")),
        None if written > 0 => Some(format!(
            "{written} other track{} saved to {}",
            if written == 1 { "" } else { "s" },
            dir.join("recovered-tracks").display()
        )),
        None => None,
    };
    (editor, note)
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn keep(path: &Path, dir: &Path, stem: &str) -> io::Result<PathBuf> {
    write_new(dir, stem, "json", &fs::read(path)?)
}
/// Writes a file that isn't there yet, numbering the name if it's taken by other contents.
fn write_new(dir: &Path, stem: &str, extension: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let stem: String = stem
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    for n in 1.. {
        let path = dir.join(if n == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem} {n}.{extension}")
        });
        if !path.exists() {
            wav::atomic_write(&path, bytes)?;
            return Ok(path);
        }
        if fs::read(&path).is_ok_and(|there| there == bytes) {
            return Ok(path);
        }
    }
    unreachable!()
}

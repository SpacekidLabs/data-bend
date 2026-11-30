use crate::{
    editor::{Editor, Track},
    sound::Sound,
    wav,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// Where recovery data and settings are kept.
pub fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("DATABEND_DATA_DIR") {
        return PathBuf::from(path);
    }
    let base = if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(".local/share")
            })
    };
    base.join("DATABEND")
}
pub struct Loaded {
    pub editor: Editor,
    pub store: Store,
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

/// `recovery.json`: everything except the audio, which is in the float WAV it names.
#[derive(Serialize, Deserialize)]
struct Saved<E> {
    audio: Option<String>,
    editor: E,
}
/// Audio that is on disk, and the file it is in.
type Written = (Arc<Sound>, String);
/// Writes the recovery data, and the audio only when it changed.
pub struct Store {
    dir: PathBuf,
    audio: Option<Written>,
    state: Vec<u8>,
}
impl Store {
    pub fn save(&mut self, editor: &Editor) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let samples = &editor.track.state.audio;
        let current = self.audio.as_ref().filter(|a| Arc::ptr_eq(&a.0, samples));
        let audio = if samples.is_empty() {
            None
        } else if let Some(current) = current {
            Some(current.clone())
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            let file = format!("audio-{}.wav", now.as_nanos());
            wav::write_float(&self.dir.join(&file), samples, editor.sample_rate())
                .map_err(|e| e.to_string())?;
            Some((samples.clone(), file))
        };
        let state = serde_json::to_vec(&Saved {
            audio: audio.as_ref().map(|a| a.1.clone()),
            editor,
        })
        .map_err(|e| e.to_string())?;
        if state == self.state {
            return Ok(());
        }
        wav::atomic_write(&self.dir.join("recovery.json"), &state).map_err(|e| e.to_string())?;
        self.state = state;
        // Only now is nothing pointing at the previous audio any more.
        let old = std::mem::replace(&mut self.audio, audio);
        let kept = self.audio.as_ref().map(|a| &a.1);
        if let Some((_, file)) = old.filter(|old| Some(&old.1) != kept) {
            let _ = fs::remove_file(self.dir.join(file));
        }
        Ok(())
    }
}
fn open(saved: Saved<Editor>, dir: &Path) -> (Editor, Option<Written>, bool) {
    let mut editor = saved.editor;
    let Some(file) = saved.audio else {
        return (editor, None, true);
    };
    // The name comes from a file; it must not lead out of the folder.
    let Some(Ok(samples)) = Path::new(&file)
        .file_name()
        .map(|file| wav::read_float(&dir.join(file)))
    else {
        return (editor, None, false);
    };
    editor.track.state.audio = Arc::new(samples);
    let audio = editor.track.state.audio.clone();
    (editor, Some((audio, file)), true)
}
pub fn load(dir: &Path, default_rate: u32) -> Loaded {
    let path = dir.join("recovery.json");
    let mut note = None;
    let mut audio = None;
    let mut state = vec![];
    let editor = match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            note = Some(format!("Recovery data couldn't be read: {e}"));
            None
        }
        Ok(bytes) => {
            if let Ok(saved) = serde_json::from_slice::<Saved<Editor>>(&bytes) {
                let (editor, found, complete) = open(saved, dir);
                audio = found;
                if complete {
                    state = bytes;
                } else {
                    note = Some(kept(&path, dir, "The recovered audio"));
                }
                Some(editor)
            } else if let Ok(old) = serde_json::from_slice::<Multitrack>(&bytes) {
                let (editor, message) = migrate(old, &path, dir);
                note = message;
                Some(editor)
            } else {
                note = Some(kept(&path, dir, "Recovery data"));
                None
            }
        }
    };
    let mut editor = editor.unwrap_or_else(|| Editor::new(default_rate));
    editor.restore();
    Loaded {
        editor,
        store: Store {
            dir: dir.into(),
            audio,
            state,
        },
        note,
    }
}
fn kept(path: &Path, dir: &Path, what: &str) -> String {
    match keep(path, dir, "recovery-unreadable") {
        Ok(kept) => format!("{what} couldn't be read; kept as {}", name(&kept)),
        Err(e) => format!("{what} couldn't be read: {e}"),
    }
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
            editor.track = Track::new(old.sample_rate);
            let track = &mut editor.track;
            track.state.name = t.name;
            track.zoom = t.zoom;
            track.slices = t.slices;
            track.state.audio = Arc::new(audio.into());
            track.state.selection = t.state.selection;
            track.state.markers = t.state.markers;
            track.state.fades = t.state.fades;
        } else if !audio.is_empty() {
            let folder = dir.join("recovered-tracks");
            let saved = wav::encode_float(&audio.into(), old.sample_rate).and_then(|bytes| {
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

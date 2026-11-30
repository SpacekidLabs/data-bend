use crate::sound::Sound;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// How the bytes of any file are read as sound.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    pub bits: u32,
    pub signed: bool,
    pub big_endian: bool,
    pub rate: u32,
    pub channels: usize,
}
impl Default for Format {
    fn default() -> Self {
        Self {
            bits: 8,
            signed: false,
            big_endian: false,
            rate: 44100,
            channels: 1,
        }
    }
}
/// No more of a file than this is read.
pub const LIMIT: u64 = 64 * 1024 * 1024;
pub const RATES: [u32; 8] = [8000, 11025, 16000, 22050, 32000, 44100, 48000, 96000];

pub struct Bytes {
    pub path: PathBuf,
    pub data: Vec<u8>,
    /// Size of the whole file.
    pub size: u64,
}
/// Reads a file, or the program inside an .app, without changing anything.
pub fn read(path: &Path) -> Result<Bytes, String> {
    let path = if path.is_dir() {
        program(path).ok_or("That is a folder")?
    } else {
        path.to_owned()
    };
    // Before opening it: opening a pipe would wait for a writer.
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("That isn't a file".into());
    }
    let file = File::open(&path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    file.take(LIMIT)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.is_empty() {
        return Err("The file is empty".into());
    }
    Ok(Bytes {
        path,
        data,
        size: meta.len(),
    })
}
fn program(app: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(app.join("Contents/MacOS"))
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    // The program usually has the app's name.
    let named = files.iter().find(|f| f.file_stem() == app.file_stem());
    named.or(files.first()).cloned()
}
impl Format {
    pub fn frame_bytes(&self) -> usize {
        self.bits as usize / 8 * self.channels
    }
    /// What is left over at the end and isn't a whole frame is dropped.
    pub fn decode(&self, data: &[u8]) -> Sound {
        let bytes = self.bits as usize / 8;
        let half = 1i32 << (self.bits - 1);
        let sample = |b: &[u8]| {
            let join = |v: u32, b: &u8| (v << 8) | *b as u32;
            let raw = if self.big_endian {
                b.iter().fold(0, join)
            } else {
                b.iter().rev().fold(0, join)
            } as i32;
            let value = match self.signed {
                true if raw >= half => raw - 2 * half,
                true => raw,
                false => raw - half,
            };
            value as f32 / half as f32
        };
        let mut channels = vec![Vec::with_capacity(data.len() / self.frame_bytes()); self.channels];
        for frame in data.chunks_exact(self.frame_bytes()) {
            for (c, b) in channels.iter_mut().zip(frame.chunks_exact(bytes)) {
                c.push(sample(b));
            }
        }
        Sound::new(channels)
    }
}

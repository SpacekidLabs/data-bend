use crate::sound::Sound;
use std::{
    io::{self, Write},
    path::Path,
};
fn header(
    format: u16,
    bits: u16,
    channels: usize,
    size: usize,
    sr: u32,
) -> Result<Vec<u8>, String> {
    if sr == 0 {
        return Err("Invalid sample rate".into());
    }
    let size = u32::try_from(size)
        .ok()
        .filter(|&n| n <= u32::MAX - 36)
        .ok_or("WAV exceeds RIFF size limit")?;
    let frame = bits / 8 * channels as u16;
    let mut out = Vec::with_capacity(size as usize + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * frame as u32).to_le_bytes());
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    Ok(out)
}
/// The samples in the order a file holds them.
fn frames(sound: &Sound) -> impl Iterator<Item = f32> + '_ {
    (0..sound.len()).flat_map(|i| sound.channels().iter().map(move |c| c[i]))
}
/// 32-bit float WAV, which keeps every sample exactly.
pub fn encode_float(sound: &Sound, sr: u32) -> Result<Vec<u8>, String> {
    let mut out = header(3, 32, sound.channels().len(), sound.bytes(), sr)?;
    for x in frames(sound) {
        out.extend_from_slice(&x.to_le_bytes());
    }
    Ok(out)
}
/// A float WAV of any length. Past the RIFF limit the size fields hold the maximum,
/// which `read_float` accepts.
pub fn write_float(path: &Path, sound: &Sound, sr: u32) -> io::Result<()> {
    let size = sound.bytes().min(u32::MAX as usize - 36);
    let header = header(3, 32, sound.channels().len(), size, sr).map_err(io::Error::other)?;
    write_then_rename(path, |f| {
        let mut f = io::BufWriter::with_capacity(1 << 20, f);
        f.write_all(&header)?;
        for x in frames(sound) {
            f.write_all(&x.to_le_bytes())?;
        }
        f.flush()
    })
}
/// Reads what `write_float` wrote. A file cut short gives the samples it has.
pub fn read_float(path: &Path) -> io::Result<Sound> {
    let bytes = std::fs::read(path)?;
    let float = bytes.len() >= 44
        && bytes[..4] == *b"RIFF"
        && bytes[8..22] == *b"WAVEfmt \x10\0\0\0\x03\0"
        && bytes[36..40] == *b"data";
    if !float {
        return Err(io::Error::other("Not a DATABEND float WAV"));
    }
    let count = bytes[22].clamp(1, 2) as usize;
    let mut channels = vec![Vec::with_capacity(bytes.len() / 4 / count); count];
    for frame in bytes[44..].chunks_exact(4 * count) {
        for (c, b) in channels.iter_mut().zip(frame.chunks_exact(4)) {
            c.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        }
    }
    Ok(Sound::new(channels))
}
/// 16-bit WAV. A 16-bit file that is loaded and exported unedited comes out the same.
pub fn encode(sound: &Sound, sr: u32) -> Result<Vec<u8>, String> {
    let mut out = header(1, 16, sound.channels().len(), sound.bytes() / 2, sr)?;
    for sample in frames(sound) {
        let x = if sample.is_finite() {
            sample.clamp(-1.0, 1.0) as f64
        } else {
            0.0
        };
        let value = (x * 32768.0).round().min(32767.0) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    Ok(out)
}
/// 16-bit WAV with INFO tags; empty ones are left out.
pub fn encode_tagged(sound: &Sound, sr: u32, tags: &[(&[u8; 4], &str)]) -> Result<Vec<u8>, String> {
    let mut out = encode(sound, sr)?;
    let mut info = b"INFO".to_vec();
    for (id, text) in tags.iter().filter(|t| !t.1.is_empty()) {
        let mut text = text.as_bytes().to_vec();
        text.push(0);
        info.extend_from_slice(*id);
        info.extend_from_slice(&(text.len() as u32).to_le_bytes());
        if !text.len().is_multiple_of(2) {
            text.push(0);
        }
        info.extend(text);
    }
    if info.len() > 4 {
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&(info.len() as u32).to_le_bytes());
        out.extend(info);
        let size = u32::try_from(out.len() - 8).map_err(|_| "WAV exceeds RIFF size limit")?;
        out[4..8].copy_from_slice(&size.to_le_bytes());
    }
    Ok(out)
}
/// Writes a file that must not exist yet.
pub fn create(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = std::fs::File::create_new(path)?;
    f.write_all(data)
}
pub fn write(path: &Path, sound: &Sound, sr: u32) -> Result<(), String> {
    let data = encode(sound, sr)?;
    atomic_write(path, &data).map_err(|e| e.to_string())
}
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    write_then_rename(path, |f| f.write_all(data))
}
fn write_then_rename(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        write(&mut f)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

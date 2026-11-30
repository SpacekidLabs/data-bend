use std::{
    io::{self, Write},
    path::Path,
};
fn header(format: u16, bits: u16, size: usize, sr: u32) -> Result<Vec<u8>, String> {
    if sr == 0 {
        return Err("Invalid sample rate".into());
    }
    let size = u32::try_from(size)
        .ok()
        .filter(|&n| n <= u32::MAX - 36)
        .ok_or("WAV exceeds RIFF size limit")?;
    let frame = bits / 8;
    let mut out = Vec::with_capacity(size as usize + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * frame as u32).to_le_bytes());
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    Ok(out)
}
/// 32-bit float WAV, which keeps every sample exactly.
pub fn encode_float(samples: &[f32], sr: u32) -> Result<Vec<u8>, String> {
    let mut out = header(3, 32, samples.len() * 4, sr)?;
    for x in samples {
        out.extend_from_slice(&x.to_le_bytes());
    }
    Ok(out)
}
/// A float WAV of any length. Past the RIFF limit the size fields hold the maximum,
/// which `read_float` accepts.
pub fn write_float(path: &Path, samples: &[f32], sr: u32) -> io::Result<()> {
    let size = (samples.len() * 4).min(u32::MAX as usize - 36);
    let header = header(3, 32, size, sr).map_err(io::Error::other)?;
    write_then_rename(path, |f| {
        let mut f = io::BufWriter::with_capacity(1 << 20, f);
        f.write_all(&header)?;
        for x in samples {
            f.write_all(&x.to_le_bytes())?;
        }
        f.flush()
    })
}
/// Reads what `write_float` wrote. A file cut short gives the samples it has.
pub fn read_float(path: &Path) -> io::Result<Vec<f32>> {
    let bytes = std::fs::read(path)?;
    let float = bytes.len() >= 44
        && bytes[..4] == *b"RIFF"
        && bytes[8..22] == *b"WAVEfmt \x10\0\0\0\x03\0"
        && bytes[36..40] == *b"data";
    if !float {
        return Err(io::Error::other("Not a DATABEND float WAV"));
    }
    Ok(bytes[44..]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}
/// Matches DataView.setInt16: truncation toward zero and asymmetric full-scale.
pub fn encode(samples: &[f32], sr: u32) -> Result<Vec<u8>, String> {
    let mut out = header(1, 16, samples.len() * 2, sr)?;
    for &sample in samples {
        let x = if sample.is_finite() {
            sample.clamp(-1.0, 1.0) as f64
        } else {
            0.0
        };
        let value = (x * if x < 0.0 { 32768.0 } else { 32767.0 }) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    Ok(out)
}
pub fn write(path: &Path, samples: &[f32], sr: u32) -> Result<(), String> {
    let data = encode(samples, sr)?;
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

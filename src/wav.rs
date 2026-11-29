use std::{
    io::{self, Write},
    path::Path,
};
/// Matches DataView.setInt16: truncation toward zero and asymmetric full-scale.
pub fn encode(samples: &[f32], sr: u32) -> Result<Vec<u8>, String> {
    if sr == 0 {
        return Err("Invalid sample rate".into());
    }
    let size = samples
        .len()
        .checked_mul(2)
        .filter(|&n| n <= u32::MAX as usize - 36)
        .ok_or("WAV exceeds RIFF size limit")?;
    let mut out = Vec::with_capacity(size + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(size as u32).to_le_bytes());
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
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

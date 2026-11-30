use crate::{dsp::rate, sound::Sound};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

/// Extensions shown in the file picker and the Sample Browser.
pub const EXTENSIONS: &[&str] = &[
    "wav", "aif", "aiff", "mp3", "ogg", "flac", "aac", "m4a", "mpeg",
];
pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Decodes a file at its own sample rate. Only rates the processors can't work at are converted.
pub fn decode(path: &Path) -> Result<(Sound, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|x| x.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            MediaSourceStream::new(Box::new(file), Default::default()),
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|e| e.to_string())?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("No audio track")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let mut source_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut out: Vec<Vec<f32>> = vec![];
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = decoder.decode(&packet).map_err(|e| e.to_string())?;
        source_rate = decoded.spec().rate;
        let channels = decoded.spec().channels.count();
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
        samples.copy_interleaved_ref(decoded);
        if out.is_empty() {
            out = vec![vec![]; channels.clamp(1, 2)];
        }
        for frame in samples.samples().chunks(channels) {
            for (c, &v) in out.iter_mut().zip(frame) {
                if !v.is_finite() {
                    return Err("Audio contains non-finite samples".into());
                }
                c.push(v);
            }
        }
        if out[0].len() > source_rate as usize * 60 * 60 * 2 {
            return Err("Audio exceeds two hours".into());
        }
    }
    let sound = Sound::new(out);
    if sound.is_empty() {
        return Err("File contains no audio samples".into());
    }
    if source_rate == 0 {
        return Err("File has no sample rate".into());
    }
    let rate = rate::editing_rate(source_rate);
    Ok((sound.map(|c| rate::convert(c, source_rate, rate)), rate))
}
struct Playback {
    samples: Arc<Sound>,
    position: usize,
    end: usize,
    loop_start: Option<usize>,
    source_rate: u32,
    phase: f64,
}
impl Playback {
    /// The sample at `frame`. Just before the loop seam it fades into what leads up to
    /// the loop start, so the jump back is continuous and the loop start keeps its attack.
    fn at(&self, frame: usize, ch: usize) -> f64 {
        let sample = |f: usize| self.samples.channel(ch)[f] as f64;
        let x = sample(frame);
        let Some(start) = self.loop_start else {
            return x;
        };
        let fade = (self.source_rate as usize / 500).min((self.end - start) / 4);
        let left = self.end - frame;
        if left > fade {
            return x;
        }
        let w = 0.5 + 0.5 * (std::f64::consts::PI * left as f64 / (fade + 1) as f64).cos();
        let lead = sample(start.saturating_sub(left));
        x + (lead - x) * w
    }
    fn render(
        &mut self,
        write: &mut dyn FnMut(usize, f32),
        len: usize,
        channels: usize,
        rate: u32,
        on: &AtomicBool,
    ) {
        for frame in 0..len / channels {
            if self.position >= self.end {
                if let Some(start) = self.loop_start {
                    self.position = start + (self.position - self.end) % (self.end - start);
                } else {
                    on.store(false, Ordering::Relaxed);
                }
            }
            let active = on.load(Ordering::Relaxed) && self.position < self.end;
            for ch in 0..channels {
                let val = if active {
                    let source_ch = ch.min(self.samples.channels().len() - 1);
                    let a = self.at(self.position, source_ch);
                    let next = if self.position + 1 < self.end {
                        self.position + 1
                    } else {
                        self.loop_start.unwrap_or(self.position)
                    };
                    let b = self.at(next, source_ch);
                    (a + (b - a) * self.phase) as f32
                } else {
                    0.0
                };
                write(frame * channels + ch, val.clamp(-1.0, 1.0));
            }
            if active {
                self.phase += self.source_rate as f64 / rate as f64;
                let advance = self.phase.floor() as usize;
                self.phase -= advance as f64;
                self.position += advance;
            }
        }
    }
}
pub struct Audio {
    _stream: cpal::Stream,
    playback: Arc<Mutex<Playback>>,
    pub playing: Arc<AtomicBool>,
    pub cursor: Arc<AtomicUsize>,
    pub rate: u32,
    errors: std::sync::mpsc::Receiver<String>,
}
impl Audio {
    pub fn new() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("No audio output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate().0;
        let config: cpal::StreamConfig = supported.clone().into();
        let channels = config.channels as usize;
        let playback = Arc::new(Mutex::new(Playback {
            samples: Arc::new(vec![].into()),
            position: 0,
            end: 0,
            loop_start: None,
            source_rate: rate,
            phase: 0.0,
        }));
        let playing = Arc::new(AtomicBool::new(false));
        let cursor = Arc::new(AtomicUsize::new(0));
        let (tx, errors) = std::sync::mpsc::channel();
        let p = playback.clone();
        let on = playing.clone();
        let cur = cursor.clone();
        let render = move |write: &mut dyn FnMut(usize, f32), len: usize| {
            // Never wait on the UI from the device callback. Play commands hold this lock briefly.
            if !on.load(Ordering::Relaxed) {
                for i in 0..len {
                    write(i, 0.0);
                }
                return;
            }
            let Ok(mut state) = p.try_lock() else {
                for i in 0..len {
                    write(i, 0.0);
                }
                return;
            };
            state.render(write, len, channels, rate, &on);
            cur.store(state.position, Ordering::Relaxed);
        };
        let err = move |e: cpal::StreamError| {
            let _ = tx.send(e.to_string());
        };
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let len = data.len();
                    render(&mut |i, x| data[i] = x, len);
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    let len = data.len();
                    render(&mut |i, x| data[i] = (x * 32767.0) as i16, len);
                },
                err,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    let len = data.len();
                    render(&mut |i, x| data[i] = ((x + 1.0) * 32767.5) as u16, len);
                },
                err,
                None,
            ),
            f => return Err(format!("Unsupported output format: {f}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: stream,
            playback,
            playing,
            cursor,
            rate,
            errors,
        })
    }
    pub fn play(
        &self,
        samples: Arc<Sound>,
        sr: u32,
        start: usize,
        end: usize,
        loop_start: Option<usize>,
    ) {
        self.stop();
        let end = end.min(samples.len());
        let start = start.min(end);
        let next = Playback {
            samples,
            position: start,
            end,
            loop_start: loop_start.filter(|&x| x < end),
            source_rate: sr,
            phase: 0.0,
        };
        let old = {
            let mut state = self.playback.lock().unwrap();
            std::mem::replace(&mut *state, next)
        };
        drop(old);
        self.cursor.store(start, Ordering::Relaxed);
        self.playing.store(start < end, Ordering::Relaxed);
    }
    pub fn stop(&self) {
        self.playing.store(false, Ordering::Relaxed);
    }
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
    pub fn position(&self) -> usize {
        self.cursor.load(Ordering::Relaxed)
    }
    pub fn error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aiff(bits: u16, values: &[i32]) -> Vec<u8> {
        let bytes = bits as usize / 8;
        let mut data = vec![];
        for v in values {
            data.extend_from_slice(&v.to_be_bytes()[4 - bytes..]);
        }
        let mut out = b"FORM".to_vec();
        out.extend((46 + data.len() as u32).to_be_bytes());
        out.extend(b"AIFFCOMM\0\0\0\x12\0\x01");
        out.extend((values.len() as u32).to_be_bytes());
        out.extend(bits.to_be_bytes());
        out.extend([0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]); // 48000 as an 80-bit float
        out.extend(b"SSND");
        out.extend((8 + data.len() as u32).to_be_bytes());
        out.extend([0; 8]);
        out.extend(data);
        out
    }
    #[test]
    fn aiff_files_are_listed_and_load() {
        let dir = std::env::temp_dir().join(format!("databend-aiff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (file, bits, full) in [("a.aif", 16, 1 << 15), ("b.AIFF", 24, 1 << 23)] {
            let path = dir.join(file);
            assert!(is_audio(&path));
            let values: Vec<i32> = (0..2000).map(|i| (i - 1000) * (full / 1000)).collect();
            std::fs::write(&path, aiff(bits, &values)).unwrap();
            let (audio, rate) = decode(&path).unwrap();
            assert_eq!(rate, 48000);
            assert_eq!(audio.len(), 2000, "{file}");
            for (x, v) in audio.channel(0).iter().zip(&values) {
                assert!((x - *v as f32 / full as f32).abs() < 1e-6, "{file}");
            }
        }
        assert!(!is_audio(Path::new("notes.txt")));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn files_keep_their_own_rate() {
        let dir = std::env::temp_dir().join(format!("databend-rate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 30 kHz at 96 kHz, which folded to 18 kHz when it was converted to 48 kHz.
        let tone: Vec<f32> = (0..9600)
            .map(|i| 0.5 * (i as f32 * std::f32::consts::TAU * 30.0 / 96.0).sin())
            .collect();
        for rate in [8000, 11025, 44100, 48000, 96000, 192000] {
            let path = dir.join(format!("{rate}.wav"));
            crate::wav::write(&path, &tone.clone().into(), rate).unwrap();
            let (audio, found) = decode(&path).unwrap();
            assert_eq!(found, rate);
            let again = crate::wav::encode(&audio, rate).unwrap();
            let file = std::fs::read(&path).unwrap();
            assert!(again == file, "{rate} Hz changed on the way through");
        }
        let path = dir.join("slow.wav");
        crate::wav::write(&path, &tone.clone().into(), 5512).unwrap();
        assert_eq!(decode(&path).unwrap().1, 11024);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn stereo_files_load_and_export_in_stereo() {
        let dir = std::env::temp_dir().join(format!("databend-stereo-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let channel = |f: f32| (0..5000).map(|i| 0.5 * (i as f32 * f).sin()).collect();
        let path = dir.join("stereo.wav");
        let sound = Sound::new(vec![channel(0.01), channel(0.033)]);
        crate::wav::write(&path, &sound, 44100).unwrap();
        let (loaded, _) = decode(&path).unwrap();
        assert!(loaded.is_stereo());
        for (a, b) in loaded.iter().zip(sound.iter()) {
            assert!((a - b).abs() < 1.0 / 32768.0);
        }
        let again = crate::wav::encode(&loaded, 44100).unwrap();
        assert!(again == std::fs::read(&path).unwrap());
        crate::wav::write(&path, &Sound::from(sound.channel(0).to_vec()), 44100).unwrap();
        assert!(!decode(&path).unwrap().0.is_stereo());
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn stereo_plays_left_and_right() {
        let mut p = playback(vec![], 48000);
        p.samples = Arc::new(Sound::new(vec![vec![0.1, 0.2], vec![-0.1, -0.2]]));
        p.end = 2;
        p.loop_start = None;
        let out = render(&mut p, 2, 48000, &AtomicBool::new(true));
        assert_eq!(out, [0.1, -0.1, 0.2, -0.2]);
    }
    fn playback(samples: Vec<f32>, source_rate: u32) -> Playback {
        let end = samples.len();
        Playback {
            samples: Arc::new(samples.into()),
            position: 0,
            end,
            loop_start: Some(0),
            source_rate,
            phase: 0.0,
        }
    }
    fn render(p: &mut Playback, frames: usize, rate: u32, on: &AtomicBool) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        p.render(&mut |i, v| out[i] = v, frames * 2, 2, rate, on);
        out
    }
    #[test]
    fn audition_loops_entire_processed_buffer_and_stop_silences_output() {
        for samples in [vec![0.3], vec![0.2, -0.7, 0.4], vec![0.0; 123]] {
            let mut p = playback(samples.clone(), 48000);
            let on = AtomicBool::new(true);
            let out = render(&mut p, samples.len() * 3 + 1, 48000, &on);
            for (i, frame) in out.chunks_exact(2).enumerate() {
                assert_eq!(frame, [samples[i % samples.len()]; 2]);
            }
            on.store(false, Ordering::Relaxed);
            assert!(render(&mut p, 17, 48000, &on).iter().all(|&x| x == 0.0));
        }
    }
    #[test]
    fn resampled_audition_interpolates_across_loop_boundary() {
        let mut p = playback(vec![0.0, 1.0], 24000);
        let out = render(&mut p, 8, 48000, &AtomicBool::new(true));
        let mono: Vec<_> = out.chunks_exact(2).map(|f| f[0]).collect();
        assert_eq!(mono, [0.0, 0.5, 1.0, 0.5, 0.0, 0.5, 1.0, 0.5]);
    }
    #[test]
    fn loops_have_no_jump_at_the_seam() {
        let tone = |i: usize| 0.8 * (i as f32 * 0.0611 + 1.0).sin();
        let step = 0.8 * 0.0611;
        for (start, rate) in [(0, 48000), (0, 44100), (3000, 48000), (3000, 44100)] {
            let mut p = playback((0..9777).map(tone).collect(), 48000);
            p.loop_start = Some(start);
            p.position = start;
            let out = render(&mut p, 40000, rate, &AtomicBool::new(true));
            let jump = out
                .chunks_exact(2)
                .map(|f| f[0])
                .collect::<Vec<_>>()
                .windows(2)
                .map(|w| (w[0] - w[1]).abs())
                .fold(0.0, f32::max);
            assert!(jump < step * 1.6, "loop from {start} at {rate}: {jump}");
        }
    }
    #[test]
    fn empty_audio_does_not_start_and_one_shot_ends_in_silence() {
        let mut p = playback(vec![], 48000);
        p.loop_start = None;
        let on = AtomicBool::new(false);
        assert_eq!(render(&mut p, 2, 48000, &on), [0.0; 4]);
        let mut p = playback(vec![0.2, 0.4], 48000);
        p.loop_start = None;
        let on = AtomicBool::new(true);
        assert_eq!(
            render(&mut p, 4, 48000, &on),
            [0.2, 0.2, 0.4, 0.4, 0.0, 0.0, 0.0, 0.0]
        );
        assert!(!on.load(Ordering::Relaxed));
    }
}

use databend::{editor::Track, kit::Kit, sound::Sound};
use std::{fs, path::PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("databend-kit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
/// Four slices of 1000 frames: quiet edges around a tone in stereo, and one silent.
fn track() -> Track {
    let channel = |gain: f32| -> Vec<f32> {
        (0..4000)
            .map(|i| {
                let at = i % 1000;
                let on = (200..800).contains(&at) && i / 1000 != 2;
                if on {
                    gain * (at as f32 * 0.2).cos()
                } else {
                    0.0
                }
            })
            .collect()
    };
    let mut t = Track::new(48000);
    let sound = Sound::new(vec![channel(0.4), channel(0.2)]);
    t.load(sound, 48000, "My Loop.aiff".into());
    t.set_grid(t.equal_parts(4));
    t
}
fn names(dir: &PathBuf) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
fn samples(file: &[u8]) -> Vec<i16> {
    let size = u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize;
    file[44..44 + size]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}
#[test]
fn a_kit_comes_out_named_trimmed_faded_normalised_and_tagged() {
    let dir = folder("full");
    let kit = Kit {
        pattern: "{name}: {n}".into(),
        fade_in_ms: 1.0,
        fade_out_ms: 2.0,
        normalise: true,
        artist: "SPACEKID".into(),
        comment: "odd".into(),
        ..Default::default()
    };
    let done = kit.export(&track(), &dir).unwrap();
    assert!(
        done.contains("3 slices") && done.contains("1 silent"),
        "{done}"
    );
    assert_eq!(names(&dir), ["My Loop kit"]);
    let sub = dir.join("My Loop kit");
    assert_eq!(
        names(&sub),
        ["My Loop_ 01.wav", "My Loop_ 02.wav", "My Loop_ 03.wav"]
    );
    let file = fs::read(sub.join("My Loop_ 01.wav")).unwrap();
    assert_eq!(
        u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize,
        file.len() - 8
    );
    let s = samples(&file);
    // 600 stereo frames are left, less what is below the threshold at the edges.
    assert!((1196..=1200).contains(&s.len()), "{}", s.len());
    assert_eq!((s[0], s[1]), (0, 0));
    assert_eq!((s[s.len() - 2], s[s.len() - 1]), (0, 0));
    let peak = s.iter().map(|x| x.unsigned_abs()).max().unwrap();
    assert!((31500..=31700).contains(&peak), "{peak}");
    // The right channel stays at half the left one.
    assert!(s.chunks(2).all(|f| (f[0] / 2 - f[1]).abs() <= 1));
    let text = String::from_utf8_lossy(&file);
    for part in [
        "LIST",
        "INFO",
        "INAM",
        "My Loop_ 01",
        "IART",
        "SPACEKID",
        "ICMT",
        "odd",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("IGNR"));
    let _ = fs::remove_dir_all(dir);
}
#[test]
fn nothing_is_ever_overwritten() {
    let dir = folder("again");
    let kit = Kit::default();
    kit.export(&track(), &dir).unwrap();
    kit.export(&track(), &dir).unwrap();
    assert_eq!(names(&dir), ["My Loop kit", "My Loop kit 2"]);
    let flat = Kit {
        subfolder: String::new(),
        ..Default::default()
    };
    fs::write(dir.join("My Loop_02.wav"), b"mine").unwrap();
    let error = flat.export(&track(), &dir).unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(fs::read(dir.join("My Loop_02.wav")).unwrap(), b"mine");
    assert!(!dir.join("My Loop_01.wav").exists());
    let _ = fs::remove_dir_all(dir);
}
#[test]
fn plain_settings_export_the_slices_as_they_are() {
    let dir = folder("plain");
    let kit = Kit {
        pattern: "slice".into(),
        subfolder: "../{name}".into(),
        trim: false,
        fade_out_ms: 0.0,
        ..Default::default()
    };
    let t = track();
    kit.export(&t, &dir).unwrap();
    // The folder can't lead elsewhere, and the pattern always gets a number.
    let sub = dir.join("_My Loop");
    assert_eq!(names(&sub).len(), 4);
    for (i, name) in names(&sub).iter().enumerate() {
        assert_eq!(*name, format!("slice_{:02}.wav", i + 1));
        let expected = databend::wav::encode(&t.state.audio.slice(i * 1000..(i + 1) * 1000), 48000);
        let file = fs::read(sub.join(name)).unwrap();
        assert_eq!(samples(&file), samples(&expected.unwrap()));
    }
    let _ = fs::remove_dir_all(dir);
}
#[test]
fn silence_gives_an_error_and_odd_slices_do_not_panic() {
    let dir = folder("odd");
    let mut t = Track::new(48000);
    t.load(vec![0.0; 100], 48000, "x".into());
    assert!(Kit::default().export(&t, &dir).is_err());
    assert!(names(&dir).is_empty());
    for len in [1, 2, 5] {
        let kit = Kit {
            fade_in_ms: 500.0,
            fade_out_ms: 500.0,
            normalise: true,
            ..Default::default()
        };
        let out = kit.prepare(&vec![0.5; len].into(), 48000);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }
    let _ = fs::remove_dir_all(dir);
}

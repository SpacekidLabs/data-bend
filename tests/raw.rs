use databend::raw::{self, Format};
use std::{fs, path::PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("databend-raw-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
fn decode(bits: u32, signed: bool, big_endian: bool, data: &[u8]) -> Vec<f32> {
    let format = Format {
        bits,
        signed,
        big_endian,
        ..Default::default()
    };
    format.decode(data).channel(0).to_vec()
}
#[test]
fn every_format_reads_its_extremes_and_its_middle() {
    assert_eq!(
        decode(8, false, false, &[0, 128, 255]),
        [-1.0, 0.0, 127.0 / 128.0]
    );
    assert_eq!(
        decode(8, true, false, &[128, 0, 127]),
        [-1.0, 0.0, 127.0 / 128.0]
    );
    let top = 32767.0 / 32768.0;
    assert_eq!(
        decode(16, true, false, &[0, 128, 0, 0, 255, 127]),
        [-1.0, 0.0, top]
    );
    assert_eq!(
        decode(16, true, true, &[128, 0, 0, 0, 127, 255]),
        [-1.0, 0.0, top]
    );
    assert_eq!(
        decode(16, false, false, &[0, 0, 0, 128, 255, 255]),
        [-1.0, 0.0, top]
    );
    let top = 8388607.0 / 8388608.0;
    let bytes = [0, 0, 128, 0, 0, 0, 255, 255, 127];
    assert_eq!(decode(24, true, false, &bytes), [-1.0, 0.0, top]);
    let bytes = [0, 0, 0, 128, 0, 0, 255, 255, 255];
    assert_eq!(decode(24, false, true, &bytes), [-1.0, 0.0, top]);
    // What is left over is dropped.
    assert_eq!(decode(24, true, true, &[0, 0, 0, 1, 2]).len(), 1);
    assert!(decode(16, true, true, &[1]).is_empty());
}
#[test]
fn stereo_is_interleaved() {
    let format = Format {
        channels: 2,
        ..Default::default()
    };
    let sound = format.decode(&[0, 128, 64, 192, 9]);
    assert_eq!(sound.channel(0), [-1.0, -0.5]);
    assert_eq!(sound.channel(1), [0.0, 0.5]);
}
#[test]
fn a_wav_read_as_raw_is_its_own_samples_after_the_header() {
    let tone: Vec<f32> = (0..500).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
    let file = databend::wav::encode(&tone.clone().into(), 44100).unwrap();
    let out = decode(16, true, false, &file);
    assert_eq!(out.len(), 522);
    for (a, b) in out[22..].iter().zip(&tone) {
        assert!((a - b).abs() < 1.0 / 32768.0);
    }
}
#[test]
fn only_files_are_read_up_to_the_limit_and_never_changed() {
    let dir = folder("read");
    let big = dir.join("big.bin");
    let file = fs::File::create(&big).unwrap();
    file.set_len(raw::LIMIT + 1000).unwrap();
    let bytes = raw::read(&big).unwrap();
    assert_eq!(bytes.data.len() as u64, raw::LIMIT);
    assert_eq!(bytes.size, raw::LIMIT + 1000);

    let image = dir.join("photo.jpg");
    fs::write(&image, [1, 2, 3]).unwrap();
    let mut read_only = fs::metadata(&image).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&image, read_only).unwrap();
    assert_eq!(raw::read(&image).unwrap().data, [1, 2, 3]);

    fs::write(dir.join("empty"), []).unwrap();
    assert!(raw::read(&dir.join("empty")).is_err());
    assert!(raw::read(&dir).is_err());
    assert!(raw::read(&dir.join("missing")).is_err());
    assert!(raw::read(&PathBuf::from("/dev/zero")).is_err());

    // An app is a folder; its program is what is read.
    let program = dir.join("Thing.app/Contents/MacOS");
    fs::create_dir_all(&program).unwrap();
    fs::write(program.join("Helper"), [7]).unwrap();
    fs::write(program.join("Thing"), [8, 9]).unwrap();
    let bytes = raw::read(&dir.join("Thing.app")).unwrap();
    assert_eq!(bytes.data, [8, 9]);
    assert!(bytes.path.ends_with("Thing"));
    let _ = fs::remove_dir_all(dir);
}

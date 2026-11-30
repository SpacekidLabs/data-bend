use super::*;
pub fn process(r: &[f32], guide: &[f32], sr: f64, rng: &mut Random) -> Vec<f32> {
    let mut slices = detect_transients(guide, sr as u32, 0.08);
    if slices.len() < 4 {
        slices = (0..16).map(|i| i * (r.len() / 16)).collect();
    }
    if slices.last() != Some(&r.len()) {
        slices.push(r.len());
    }
    let chunks: Vec<_> = slices.windows(2).map(|w| &r[w[0]..w[1]]).collect();
    let mut out = vec![];
    for target in &chunks {
        let mut m = chunks[rng.index(chunks.len())].to_vec();
        let l = m.len();
        let engine = rng.index(21);
        if l > 0 {
            match engine {
                0 => m.reverse(),
                1 => m = (0..l / 2).map(|i| m[i * 2]).collect(),
                2 => m = (0..l * 2).map(|i| m[i / 2]).collect(),
                3 => {
                    let c = 64.max(l / (rng.index(8) + 4));
                    for j in 0..l {
                        m[j] = m[j % c];
                    }
                }
                4 => m.fill(0.0),
                5 => {
                    let step = 0.5f64.powi((rng.index(4) + 2) as i32);
                    for x in &mut m {
                        *x = (step * (*x as f64 / step + 0.5).floor()) as f32;
                    }
                }
                6 => {
                    let gain = 5.0 + rng.next() * 15.0;
                    let folds = 2 + rng.index(4);
                    for x in &mut m {
                        let mut v = *x as f64 * gain;
                        for _ in 0..folds {
                            v = (v.abs() - 1.0).abs();
                        }
                        *x = ((v * 2.0 - 1.0) / gain) as f32;
                    }
                }
                7 => {
                    let size = 128.max((l as f64 / (8.0 + rng.next() * 24.0)).floor() as usize);
                    let count = l / size;
                    let mut tmp = vec![0.0; l];
                    for j in 0..l {
                        let g = rng.index(count) * size;
                        tmp[j] = m[(g + j % size).min(l - 1)];
                    }
                    m = tmp;
                }
                8 => {
                    for x in &mut m {
                        let v = (*x as f64 * 32767.0).clamp(-32768.0, 32767.0) as i16;
                        *x = (!v) as f32 / 32768.0;
                    }
                }
                9 => {
                    let d = 10.max((l as f64 / (10.0 + rng.next() * 20.0)).floor() as usize);
                    let fb = 0.5 + rng.next() * 0.4;
                    for j in d..l {
                        let v = m[j - d] as f64 * fb;
                        add(&mut m[j], v);
                    }
                    let peak = m.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
                    if peak > 1.0 {
                        for x in &mut m {
                            *x = (*x as f64 / peak as f64) as f32;
                        }
                    }
                }
                10 => {
                    let shift = (1.0 + rng.next() * 8.0).floor() as u32;
                    for x in &mut m {
                        let v = (*x as f64 * 32767.0) as i32;
                        *x = v.wrapping_shl(shift).clamp(-32768, 32767) as f32 / 32768.0;
                    }
                }
                11 | 12 => {
                    let shift = if engine == 11 {
                        4 + rng.index(8)
                    } else {
                        rng.index(8)
                    };
                    for (i, x) in m.iter_mut().enumerate() {
                        let v = (*x as f64 * 32767.0).floor() as i32;
                        let mut res = if engine == 11 {
                            (v ^ ((i as i32) >> shift)) & 0xffff
                        } else {
                            ((v & i as i32) | (v >> shift)) & 0xffff
                        };
                        if res > 32767 {
                            res -= 65536;
                        }
                        *x = (res as f64 / 32767.0) as f32;
                    }
                }
                13 => {
                    let order = 2 + rng.index(6);
                    for x in &mut m {
                        let x0 = *x as f64;
                        let (mut a, mut b) = (1.0, x0);
                        for _ in 1..order {
                            let c = 2.0 * x0 * b - a;
                            a = b;
                            b = c;
                        }
                        *x = b as f32;
                    }
                }
                14 => {
                    let freq = 100.0 + rng.next() * 2000.0;
                    for (i, x) in m.iter_mut().enumerate() {
                        *x = (*x as f64 * (2.0 * PI * freq * (i as f64 / 44100.0)).sin()) as f32;
                    }
                }
                15 => {
                    let warp = 5.0 + rng.next() * 15.0;
                    for x in &mut m {
                        let x0 = *x as f64;
                        let sign = if x0 == 0.0 { 0.0 } else { x0.signum() };
                        let s = sign * (1.0 - (-x0.abs() * warp).exp());
                        *x = (s * (1.0 + warp / 10.0)).tanh() as f32;
                    }
                }
                16 => {
                    let curve = 1.0 + rng.next() * 3.0;
                    let mut tmp = vec![0.0; l];
                    for i in 0..l {
                        let t = i as f64 / l as f64;
                        let ix = (t.powf(curve) * (l - 1) as f64).floor() as usize;
                        tmp[i] = (m[ix] as f64 * (1.0 - t)) as f32;
                    }
                    m = tmp;
                }
                17 => {
                    let size = 4.max(l / 32);
                    let mut fb = 0.0;
                    for (i, x) in m.iter_mut().enumerate() {
                        if i % size == 0 {
                            fb = 0.0;
                        }
                        fb = *x as f64 * 0.5 + fb * 0.5;
                        *x = (*x as f64 * 0.5 + fb * 0.5) as f32;
                    }
                }
                18 => {
                    for _ in 0..(l as f64 * 0.1).floor() as usize {
                        let ix = rng.index(l);
                        m[ix] = (rng.next() * 2.0 - 1.0) as f32;
                    }
                }
                19 => {
                    let mask = rng.index(256) as i32;
                    for x in &mut m {
                        let v = *x as f64;
                        let sign = if v < 0.0 { -1.0 } else { 1.0 };
                        let y = (sign * ((1.0 + 255.0 * v.abs()).ln() / 256.0f64.ln()) * 127.0
                            + 128.0)
                            .floor()
                            .clamp(0.0, 255.0) as i32
                            ^ mask;
                        let d = (y as f64 - 128.0) / 127.0;
                        *x = ((if d < 0.0 { -1.0 } else { 1.0 })
                            * ((256.0f64.powf(d.abs()) - 1.0) / 255.0))
                            as f32;
                    }
                }
                _ => {}
            }
        }
        m.resize(target.len(), 0.0);
        let fade = 88.min(target.len() / 4);
        for j in 0..fade {
            m[j] = (m[j] as f64 * j as f64 / fade as f64) as f32;
            let last = m.len() - 1 - j;
            m[last] = (m[last] as f64 * j as f64 / fade as f64) as f32;
        }
        out.extend(m);
    }
    for x in &mut out {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    out
}

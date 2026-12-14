use super::*;
fn filters(name: &str) -> (Vec<f64>, Vec<f64>) {
    match name {
        "db4" => (
            vec![
                0.4829629131445341,
                0.8365163037378079,
                0.2241438680420134,
                -0.12940952255126034,
            ],
            vec![
                -0.12940952255126034,
                -0.2241438680420134,
                0.8365163037378079,
                -0.4829629131445341,
            ],
        ),
        "db8" => (
            vec![
                0.230377813308895,
                0.714846570552915,
                0.630880767929859,
                -0.027983769416859,
                -0.187034811719093,
                0.030841381835561,
                0.032883011666885,
                -0.010597401785069,
            ],
            vec![
                -0.010597401785069,
                -0.032883011666885,
                0.030841381835561,
                0.187034811719093,
                -0.027983769416859,
                -0.630880767929859,
                0.714846570552915,
                -0.230377813308895,
            ],
        ),
        "sine" => (vec![0.5; 4], vec![0.5; 4]),
        _ => {
            let v = 1.0 / 2.0f64.sqrt();
            (vec![v, v], vec![v, v])
        }
    }
}
fn convolve(r: &[f32], f: &[f64]) -> Vec<f32> {
    (0..r.len())
        .map(|i| {
            f.iter()
                .enumerate()
                .map(|(j, v)| r[(i + j) % r.len()] as f64 * v)
                .sum::<f64>() as f32
        })
        .collect()
}
fn down(r: &[f32]) -> Vec<f32> {
    r.iter().step_by(2).copied().collect()
}
fn up(r: &[f32], len: usize) -> Vec<f32> {
    let mut o = vec![0.0; len];
    for (i, &x) in r.iter().enumerate() {
        if i * 2 < len {
            o[i * 2] = x;
        }
    }
    o
}
pub fn process(id: &str, r: &[f32], p: &Value, rng: &mut Random) -> Vec<f32> {
    let (h, hr) = filters(s(p, "basis"));
    let g: Vec<_> = h
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &v)| if i % 2 == 0 { -v } else { v })
        .collect();
    let gr: Vec<_> = hr
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &v)| if i % 2 == 1 { -v } else { v })
        .collect();
    let mut a = r.to_vec();
    a.resize(r.len().next_power_of_two(), 0.0);
    let mut c = vec![];
    while a.len() >= h.len() {
        c.insert(0, down(&convolve(&a, &g)));
        a = down(&convolve(&a, &h));
    }
    c.insert(0, a);
    match id {
        "waveletChrono" => {
            let lvl = (c.len() as isize - n(p, "level") as isize).max(1) as usize;
            if let Some(b) = c.get_mut(lvl) {
                let rev: Vec<_> = b.iter().rev().copied().collect();
                for i in 0..b.len() {
                    b[i] = (rev[i] as f64 * n(p, "mix") + b[i] as f64 * (1.0 - n(p, "mix"))) as f32;
                }
            }
        }
        "waveletQuant" => {
            let split = c.len().saturating_sub(3).max(1);
            let step = 2.0f64.powf(n(p, "bits"));
            for (i, b) in c.iter_mut().enumerate() {
                if (n(p, "target") == 1.0 && i >= split) || (n(p, "target") != 1.0 && i < split) {
                    for x in b {
                        *x = ((*x as f64 * step + 0.5).floor() / step) as f32;
                    }
                }
            }
        }
        "waveletChaos" => {
            if rng.next() < n(p, "shuffle") && c.len() > 2 {
                for i in (1..c.len() - 1).rev() {
                    let j = 1 + rng.index(c.len() - 2);
                    c.swap(i, j);
                }
            }
            for b in c.iter_mut().skip(1) {
                for x in b {
                    if rng.next() < n(p, "dropout") {
                        *x = 0.0;
                    }
                    if rng.next() < n(p, "phase") {
                        *x *= -1.0;
                    }
                }
            }
        }
        "scaleCorruptor" => {
            for b in c.iter_mut().skip(1) {
                if rng.next() < n(p, "dropout") {
                    b.fill(0.0);
                } else {
                    let step = 0.5f64.powf(n(p, "quantize") - 1.0);
                    for x in b {
                        *x = (step * (*x as f64 / step + 0.5).floor()) as f32;
                    }
                }
            }
            for b in c.iter_mut().skip(1) {
                if rng.next() < n(p, "jitter") {
                    let shift = ((rng.next() - 0.5) * b.len() as f64 * 0.2).floor() as isize;
                    let old = b.clone();
                    for j in 0..b.len() {
                        b[j] = old[(j as isize + shift).rem_euclid(b.len() as isize) as usize];
                    }
                }
            }
        }
        "waveletTreeDisruptor" => {
            for b in c.iter_mut().skip(1) {
                for x in b {
                    if (*x as f64).abs() < n(p, "prune") {
                        *x = 0.0;
                    }
                }
            }
            for b in c.iter_mut().skip(1) {
                if rng.next() < n(p, "smear") {
                    for j in 1..b.len() {
                        b[j] = ((b[j] as f64 + b[j - 1] as f64) * 0.5) as f32;
                    }
                }
            }
        }
        "waveletHold" => {
            // From the finest level down: each block repeats its first value, sign
            // alternating, and the blocks halve on every coarser level.
            let hold = n(p, "hold").max(2.0) as usize;
            for (depth, b) in c
                .iter_mut()
                .skip(1)
                .rev()
                .take(n(p, "levels") as usize)
                .enumerate()
            {
                let block = (hold >> depth).max(2);
                for start in (0..b.len()).step_by(block) {
                    let v = b[start];
                    for i in start..(start + block).min(b.len()) {
                        b[i] = if (i - start) % 2 == 0 { v } else { -v };
                    }
                }
            }
        }
        "waveletSign" => {
            // Detail becomes its sign at the local level; what is quiet goes.
            let window = n(p, "window").max(2.0) as usize;
            for b in c.iter_mut().skip(1).rev().take(n(p, "levels") as usize) {
                let src = b.clone();
                for start in (0..src.len()).step_by(window) {
                    let end = (start + window).min(src.len());
                    let level = (src[start..end]
                        .iter()
                        .map(|&v| (v as f64).powi(2))
                        .sum::<f64>()
                        / (end - start) as f64)
                        .sqrt();
                    for i in start..end {
                        let v = src[i] as f64;
                        b[i] = if v.abs() < level * n(p, "floor") {
                            0.0
                        } else {
                            (v.signum() * level) as f32
                        };
                    }
                }
            }
        }
        "entropyGlitch" => {
            for b in c.iter_mut().skip(1) {
                for x in b {
                    if rng.next() < n(p, "flip") {
                        *x *= -1.0;
                    }
                    if rng.next() < n(p, "entropy") {
                        add(x, (rng.next() - 0.5) * n(p, "entropy"));
                    }
                }
            }
        }
        _ => {}
    }
    let mut a = c[0].clone();
    for b in c.iter().skip(1) {
        let len = a.len() + b.len();
        let ac = convolve(&up(&a, len), &hr);
        let dc = convolve(&up(b, len), &gr);
        a = ac
            .iter()
            .zip(dc)
            .map(|(&x, y)| (x as f64 + y as f64) as f32)
            .collect();
    }
    a.truncate(r.len());
    a
}

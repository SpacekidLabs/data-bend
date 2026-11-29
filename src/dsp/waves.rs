use super::*;
pub fn ranges(r: &[f32]) -> Vec<std::ops::Range<usize>> {
    let mut result = vec![];
    let mut i = 0;
    while i < r.len() {
        let start = i;
        if r[i] >= 0.0 {
            while i < r.len() && r[i] >= 0.0 {
                i += 1;
            }
            while i < r.len() && r[i] <= 0.0 {
                i += 1;
            }
        } else {
            while i < r.len() && r[i] <= 0.0 {
                i += 1;
            }
            while i < r.len() && r[i] >= 0.0 {
                i += 1;
            }
        }
        if i > start {
            result.push(start..i);
        } else {
            i += 1;
        }
    }
    result
}
fn interp(ws: &[f32], i: usize, len: usize) -> f64 {
    let pos = i as f64 / len as f64 * ws.len() as f64;
    let a = pos.floor() as usize;
    let f = pos - a as f64;
    sample(ws, a) + (sample(ws, a + 1) - sample(ws, a)) * f
}
pub fn process(id: &str, r: &[f32], p: &Value, rng: &mut Random) -> Vec<f32> {
    let ranges = ranges(r);
    let ws: Vec<_> = ranges.iter().map(|range| &r[range.clone()]).collect();
    let mut out = vec![];
    match id {
        "wsRepeat" => {
            for w in ws {
                for _ in 0..default_num(p, "repeats", 3.0) as usize {
                    out.extend_from_slice(w);
                }
            }
        }
        "wsOmit" => {
            for (i, w) in ws.iter().enumerate() {
                if i % default_num(p, "step", 2.0) as usize != 0 {
                    out.extend_from_slice(w);
                }
            }
        }
        "wsReverse" => {
            for chunk in ws.chunks(15) {
                let mut group: Vec<f32> = chunk.iter().flat_map(|x| x.iter().copied()).collect();
                group.reverse();
                out.extend(group);
            }
        }
        "wsScramble" => {
            for chunk in ws.chunks(default_num(p, "chunkSize", 8.0) as usize * 50) {
                let mut b = chunk.to_vec(); // Native shuffle: same distribution intent, JS random sort is engine-dependent.
                for i in (1..b.len()).rev() {
                    let j = rng.index(i + 1);
                    b.swap(i, j);
                }
                for w in b {
                    out.extend_from_slice(w);
                }
            }
        }
        "wsMultiply" => {
            let f = default_num(p, "factor", 2.0) as usize;
            for w in ws {
                let len = w.len() / f;
                if len < 1 {
                    out.extend_from_slice(w);
                    continue;
                }
                for _ in 0..f {
                    out.extend_from_slice(&w[..len]);
                }
                out.resize(out.len() + w.len() % f, 0.0);
            }
        }
        "wsDivide" => {
            for chunk in ws.chunks(default_num(p, "factor", 2.0) as usize) {
                let len = chunk.iter().map(|w| w.len()).sum();
                for i in 0..len {
                    out.push(interp(chunk[0], i, len) as f32);
                }
            }
        }
        "wsAverage" => {
            for chunk in ws.chunks(default_num(p, "groupSize", 2.0) as usize) {
                let len = chunk.iter().map(|w| w.len()).sum::<usize>() / chunk.len();
                let avg: Vec<f32> = (0..len)
                    .map(|i| {
                        (chunk.iter().map(|w| interp(w, i, len)).sum::<f64>() / chunk.len() as f64)
                            as f32
                    })
                    .collect();
                for _ in chunk {
                    out.extend_from_slice(&avg);
                }
            }
        }
        "wsFilter" => {
            for w in ws {
                if w.len() >= default_num(p, "minLength", 10.0) as usize
                    && w.len() <= default_num(p, "maxLength", 2000.0) as usize
                {
                    out.extend_from_slice(w);
                }
            }
        }
        "wsClip" => {
            for w in ws {
                if w.iter().map(|x| x.abs()).fold(0.0f32, f32::max) as f64
                    >= default_num(p, "threshold", 0.5)
                {
                    out.extend_from_slice(w);
                }
            }
        }
        _ => {}
    }
    out
}

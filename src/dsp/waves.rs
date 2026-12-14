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
pub fn process(id: &str, r: &[f32], guide: &[f32], p: &Value) -> Vec<f32> {
    let ranges = ranges(guide);
    let ws: Vec<_> = ranges.iter().map(|range| &r[range.clone()]).collect();
    let mut out = vec![];
    match id {
        "wsRepeat" => {
            for w in ws {
                for _ in 0..n(p, "repeats") as usize {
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
        "wsMultiply" => {
            let f = n(p, "factor") as usize;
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
            for chunk in ws.chunks(n(p, "factor") as usize) {
                let len = chunk.iter().map(|w| w.len()).sum();
                for i in 0..len {
                    out.push(interp(chunk[0], i, len) as f32);
                }
            }
        }
        "wsAverage" => {
            for chunk in ws.chunks(n(p, "groupSize") as usize) {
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
        _ => {}
    }
    out
}

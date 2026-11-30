use super::*;
fn dist(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}
fn nearest(x: &[f64], centers: &[Vec<f64>]) -> usize {
    let mut best = 0;
    let mut min = f64::INFINITY;
    for (j, c) in centers.iter().enumerate() {
        let d = dist(x, c);
        if d < min {
            min = d;
            best = j;
        }
    }
    best
}
pub fn process(
    r: &[f32],
    guide: &[f32],
    sr: f64,
    p: &Value,
    rng: &mut Random,
) -> Result<Vec<f32>, String> {
    let mut segments = vec![];
    let mut features = vec![];
    if s(p, "segmentation") == "WAVESET" {
        let mut last = 0;
        for i in 0..guide.len().saturating_sub(1) {
            if guide[i] <= 0.0 && guide[i + 1] > 0.0 {
                let end = i + 1;
                let rms = (guide[last..end]
                    .iter()
                    .map(|&x| (x as f64).powi(2))
                    .sum::<f64>()
                    / (end - last) as f64)
                    .sqrt();
                segments.push(last..end);
                features.push(vec![(end - last) as f64, rms]);
                last = end;
            }
        }
    } else {
        for start in (0..guide.len().saturating_sub(1024)).step_by(1024) {
            let slice = &guide[start..start + 1024];
            segments.push(start..start + 1024);
            if s(p, "segmentation") == "FFT" {
                let bins = (0..8)
                    .map(|k| {
                        let (mut re, mut im) = (0.0, 0.0);
                        for n in 0..64 {
                            let v = slice[n * slice.len() / 64] as f64;
                            let angle = 2.0 * PI * k as f64 * n as f64 / 64.0;
                            re += v * angle.cos();
                            im -= v * angle.sin();
                        }
                        ((re * re + im * im).sqrt() as f32) as f64
                    })
                    .collect();
                features.push(bins);
            } else {
                let mut data = slice.to_vec();
                let mut f = vec![];
                for _ in 0..3 {
                    let mut next = vec![];
                    let mut high = 0.0;
                    for pair in data.chunks_exact(2) {
                        let sum = (pair[0] as f64 + pair[1] as f64) / 2.0f64.sqrt();
                        let diff = (pair[0] as f64 - pair[1] as f64) / 2.0f64.sqrt();
                        next.push(sum as f32);
                        high += diff * diff;
                    }
                    f.push((high / next.len() as f64).sqrt());
                    data = next;
                }
                f.push(
                    (data.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / data.len() as f64)
                        .sqrt(),
                );
                features.push(f);
            }
        }
    }
    if features.is_empty() {
        return Err("No segments found".into());
    }
    let count = features.len();
    let dim = features[0].len();
    let mut mean = vec![0.0f32; dim];
    let mut std = vec![0.0f32; dim];
    for f in &features {
        for d in 0..dim {
            add(&mut mean[d], f[d]);
        }
    }
    for m in &mut mean {
        *m = (*m as f64 / count as f64) as f32;
    }
    for f in &features {
        for d in 0..dim {
            add(&mut std[d], (f[d] - mean[d] as f64).powi(2));
        }
    }
    for v in &mut std {
        *v = (*v as f64 / count as f64).sqrt() as f32;
        if *v == 0.0 {
            *v = 1.0;
        }
    }
    let normalized: Vec<Vec<f64>> = features
        .iter()
        .map(|f| {
            f.iter()
                .enumerate()
                .map(|(d, v)| {
                    (v - mean[d] as f64) / std[d] as f64
                        * if d == 0 { n(p, "featureWeight") } else { 1.0 }
                })
                .collect()
        })
        .collect();
    let k = 2.max(count.min((n(p, "clustersPerSecond") * (r.len() as f64 / sr)).floor() as usize));
    let mut clusters = vec![0usize; count];
    let mut centers: Vec<Vec<f64>> = vec![];
    match s(p, "clustering") {
        "KMEANS" | "SPECTRAL" => {
            let data: Vec<Vec<f64>> = normalized
                .iter()
                .map(|f| {
                    if s(p, "clustering") == "SPECTRAL" {
                        f.iter().copied().chain(f.iter().map(|x| x * x)).collect()
                    } else {
                        f.clone()
                    }
                })
                .collect();
            centers.push(data[rng.index(count)].clone());
            for _ in 1..k {
                let distances: Vec<_> = data
                    .iter()
                    .map(|x| {
                        centers
                            .iter()
                            .map(|c| dist(x, c))
                            .fold(f64::INFINITY, f64::min)
                    })
                    .collect();
                let mut draw = rng.next() * distances.iter().sum::<f64>();
                let mut idx = 0;
                for (i, d) in distances.iter().enumerate() {
                    draw -= d;
                    if draw <= 0.0 {
                        idx = i;
                        break;
                    }
                }
                centers.push(data[idx].clone());
            }
            for _ in 0..15 {
                let mut changed = false;
                for i in 0..count {
                    let best = nearest(&data[i], &centers);
                    if clusters[i] != best {
                        clusters[i] = best;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
                let mut sums = vec![vec![0.0; data[0].len()]; k];
                let mut counts = vec![0usize; k];
                for (i, x) in data.iter().enumerate() {
                    let c = clusters[i];
                    counts[c] += 1;
                    for (d, &v) in x.iter().enumerate() {
                        sums[c][d] += v;
                    }
                }
                for j in 0..k {
                    centers[j] = if counts[j] > 0 {
                        sums[j].iter().map(|x| x / counts[j] as f64).collect()
                    } else {
                        data[rng.index(count)].clone()
                    };
                }
            }
        }
        "FCM" => {
            for _ in 0..k {
                centers.push(normalized[rng.index(count)].clone());
            }
            for _ in 0..10 {
                let mut next = vec![vec![0.0; dim]; k];
                let mut denom = vec![0.0; k];
                for x in &normalized {
                    let ds: Vec<_> = centers
                        .iter()
                        .map(|c| dist(x, c).sqrt() + 0.000001)
                        .collect();
                    for j in 0..k {
                        let u = 1.0 / ds.iter().map(|d| (ds[j] / d).powf(2.0)).sum::<f64>();
                        let um = u.powf(2.0);
                        denom[j] += um;
                        for d in 0..dim {
                            next[j][d] += um * x[d];
                        }
                    }
                }
                for j in 0..k {
                    if denom[j] > 0.0 {
                        for d in 0..dim {
                            next[j][d] /= denom[j];
                        }
                    }
                }
                centers = next;
            }
            for i in 0..count {
                clusters[i] = nearest(&normalized[i], &centers);
            }
        }
        "BIRCH" => {
            for (i, x) in normalized.iter().enumerate() {
                let best = nearest(x, &centers);
                if !centers.is_empty() && dist(x, &centers[best]).sqrt() < 1.5 {
                    clusters[i] = best;
                    for d in 0..dim {
                        centers[best][d] = centers[best][d] * 0.95 + x[d] * 0.05;
                    }
                } else if centers.len() < k {
                    clusters[i] = centers.len();
                    centers.push(x.clone());
                } else {
                    clusters[i] = best;
                }
            }
        }
        "OPTICS" => {
            let mut visited = vec![false; count];
            let mut cluster = 0;
            for i in 0..count {
                if visited[i] {
                    continue;
                }
                visited[i] = true;
                let neighbors: Vec<_> = (i.saturating_sub(200)..count.min(i + 200))
                    .filter(|&j| dist(&normalized[i], &normalized[j]).sqrt() < 0.5)
                    .collect();
                if neighbors.len() < 5 {
                    clusters[i] = 0;
                } else {
                    cluster += 1;
                    if cluster >= k {
                        cluster = 0;
                    }
                    clusters[i] = cluster;
                    for j in neighbors {
                        if !visited[j] {
                            visited[j] = true;
                            clusters[j] = cluster;
                        }
                    }
                }
            }
            let mut counts = vec![0usize; k];
            centers = vec![vec![0.0; dim]; k];
            for i in 0..count {
                let c = clusters[i];
                counts[c] += 1;
                for d in 0..dim {
                    centers[c][d] += normalized[i][d];
                }
            }
            for j in 0..k {
                if counts[j] > 0 {
                    for d in 0..dim {
                        centers[j][d] /= counts[j] as f64;
                    }
                }
            }
        }
        _ => return Err("Unknown clustering algorithm".into()),
    }
    let mut reps = vec![None; k];
    let mut min = vec![f64::INFINITY; k];
    for i in 0..count {
        let c = clusters[i];
        if c >= centers.len() {
            continue;
        }
        let d = dist(&normalized[i], &centers[c]);
        if d < min[c] {
            min[c] = d;
            reps[c] = Some(i);
        }
    }
    for rep in &mut reps {
        if rep.is_none() {
            *rep = Some(rng.index(count));
        }
    }
    let total: usize = clusters
        .iter()
        .map(|&c| segments[reps[c].unwrap()].len())
        .sum();
    if total > sr as usize * 60 * 60 * 2 {
        return Err("Result exceeds two hours".into());
    }
    let mut out = Vec::with_capacity(total);
    for c in clusters {
        out.extend_from_slice(&r[segments[reps[c].unwrap()].clone()]);
    }
    Ok(out)
}

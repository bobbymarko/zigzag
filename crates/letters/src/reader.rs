//! StitchLetter offline geometry, CTC decoding and conservative line proposals.
use serde_json::{json, Value};

use std::f32::consts::PI;
type P = (i32, i32, u8);
type XY = (f32, f32);
const C: usize = 167;
const SYMBOLS: &str = r##"~ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,!?&'’-:;()/+@#$%_*="ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõöøùúûüýþÿŒœŠšŽžŁłČčŘřĞğİıŞşŸ "##;
fn sig(x: f32) -> f32 {
    1. / (1. + (-x).exp())
}
fn bounds(v: &[XY]) -> [f32; 4] {
    let mut b = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for &(x, y) in v {
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x);
        b[3] = b[3].max(y)
    }
    b
}
fn local(p: P, a: f32) -> XY {
    let (s, c) = a.sin_cos();
    (
        p.0 as f32 * c + p.1 as f32 * s,
        p.1 as f32 * c - p.0 as f32 * s,
    )
}
fn orient(v: &[P], ids: &[usize]) -> f32 {
    let sample = ids
        .iter()
        .step_by((ids.len() / 1100).max(1))
        .map(|&i| (v[i].0 as f32, v[i].1 as f32))
        .collect::<Vec<_>>();
    let mut best = (f32::INFINITY, 0.);
    for k in 0..90 {
        let a = (k as f32 * 2. - 90.).to_radians();
        let (s, c) = a.sin_cos();
        let mut b = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for &p in &sample {
            let (x, y) = (p.0 * c + p.1 * s, p.1 * c - p.0 * s);
            if x < b[0] {
                b[0] = x;
            };
            if y < b[1] {
                b[1] = y;
            };
            if x > b[2] {
                b[2] = x;
            };
            if y > b[3] {
                b[3] = y;
            }
        }
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if w >= h && h * w < best.0 {
            best = (w * h, a)
        }
    }
    best.1
}
fn regions(p: &[P]) -> Vec<(Vec<usize>, Option<f32>)> {
    let mut groups = vec![];
    let mut a = 0;
    for i in 1..=p.len() {
        if i == p.len() || p[i].2 & 4 != 0 {
            if i - a >= 8 {
                groups.push((a..i).collect::<Vec<_>>())
            }
            a = i;
        }
    }
    if groups.len() > 12 {
        groups = vec![(0..p.len()).collect()]
    }
    let mut answer = vec![];
    for ids in groups {
        let initial = orient(p, &ids);
        let mut a = initial;
        // Test both axes for a real gap between two lines in near-square layouts.
        let b = bounds(&ids.iter().map(|&i| local(p[i], a)).collect::<Vec<_>>());
        if b[2] - b[0] < 1.62 * (b[3] - b[1]) {
            let mut best = 0.155;
            for theta in [a, 0., a - PI / 2., a + PI / 2.] {
                if theta.abs() > PI / 2. + 0.01 {
                    continue;
                }
                let mut y = ids
                    .iter()
                    .map(|&i| local(p[i], theta).1)
                    .collect::<Vec<_>>();
                y.sort_unstable_by(f32::total_cmp);
                let full = (y[y.len() - 1] - y[0]).max(1.);
                for k in (y.len() / 8).max(1)..y.len() * 7 / 8 {
                    let gap = (y[k] - y[k - 1]) / full;
                    if gap > best && (y[k - 1] - y[0]).min(y[y.len() - 1] - y[k]) > full * 0.18 {
                        best = gap;
                        a = theta
                    }
                }
            }
        }
        let mut ys: Vec<_> = ids.iter().map(|&i| (local(p[i], a).1, i)).collect();
        ys.sort_unstable_by(|u, v| u.0.total_cmp(&v.0));
        let full = ys[ys.len() - 1].0 - ys[0].0;
        let mut start = 0;
        for i in 1..=ys.len() {
            let big = i == ys.len()
                || (ys[i].0 - ys[i - 1].0 > full * 0.105
                    && ys[i - 1].0 - ys[start].0 > full * 0.18
                    && ys[ys.len() - 1].0 - ys[i].0 > full * 0.18);
            if big && i - start > 7 {
                // If the region was not split, its ids are already in sewing
                // order and the first orientation remains valid.
                if i - start == ids.len() {
                    answer.push((ids, Some(initial)));
                    break;
                }
                let mut z: Vec<_> = ys[start..i].iter().map(|x| x.1).collect();
                z.sort_unstable();

                answer.push((z, None));
                start = i;
            }
        }
    }
    answer
}
// Warp normal to a fitted quadratic centerline. Keep a reversible map for baseline coordinates.
#[derive(Clone, Copy)]
struct View {
    a: f32,
    cx: f32,
    cy: f32,
    k: f32,
    circle: Option<[f32; 3]>,
    scale: f32,
    sx: f32,
    lean: f32,
    ox: f32,
    oy: f32,
}
impl View {
    fn project(&self, u: f32, v: f32) -> XY {
        if let Some([xc, yc, r]) = self.circle {
            let (s, c) = ((u - xc) / r, (yc - v) / r);
            return (r * s.atan2(c), r * (1. - s.hypot(c)));
        }
        let (x, y) = (u - self.cx, v - self.cy);
        let mut t = x;
        for _ in 0..4 {
            let d = 2. * self.k * t;
            t -= ((t - x) + d * (self.k * t * t - y)) / (1. + d * d);
        }
        let slope = 2. * self.k * t;
        (
            t,
            (y - self.k * t * t - (x - t) * slope) / (1. + slope * slope).sqrt(),
        )
    }
    fn back(&self, x: f32, y: f32) -> [f32; 2] {
        let h = (y - self.oy) / self.scale;
        let t = (x - self.ox) / self.sx - self.lean * h;
        if let Some([xc, yc, r]) = self.circle {
            let (sn, cs) = (t / r).sin_cos();
            let (xx, yy) = (xc + (r - h) * sn, yc - (r - h) * cs);
            let (s, c) = self.a.sin_cos();
            return [(c * xx - s * yy) * 0.1, (s * xx + c * yy) * 0.1];
        }
        let d = 2. * self.k * t;
        let hy = h / (1. + d * d).sqrt();
        let xx = self.cx + t - hy * d;
        let yy = self.cy + self.k * t * t + hy;
        let (s, c) = self.a.sin_cos();
        [(c * xx - s * yy) * 0.1, (s * xx + c * yy) * 0.1]
    }
}
fn curvature(v: &[XY], b: [f32; 4]) -> f32 {
    let w = b[2] - b[0];
    let h = b[3] - b[1];
    if w < 1.28 * h || w < 40. {
        return 0.;
    }
    let mut hi = [f32::NEG_INFINITY; 16];
    let mut lo = [f32::INFINITY; 16];
    for &(x, y) in v {
        let j = (((x - b[0]) / w * 16.) as usize).min(15);
        hi[j] = hi[j].max(y);
        lo[j] = lo[j].min(y)
    }
    let (mut n, mut xx, mut yy, mut xy, mut sq) = (0f32, 0f32, 0f32, 0f32, 0f32);
    for j in 0..16 {
        if hi[j] - lo[j] < h * 0.08 {
            continue;
        }
        let t = ((j as f32 - 7.5) / 8.).powi(2);
        let m = (hi[j] + lo[j]) * 0.5;
        n += 1.;
        xx += t;
        yy += m;
        xy += t * m;
        sq += t * t;
    }
    if n < 7. {
        return 0.;
    }
    let sag = (n * xy - xx * yy) / (n * sq - xx * xx).max(0.01);
    if sag.abs() < 0.085 * h {
        return 0.;
    }
    4. * sag.clamp(-w * 0.41, w * 0.41) / (w * w)
}
fn draw(pix: &mut [f32], p: XY, q: XY, r: f32) {
    let width = pix.len() / 48;
    let dx = q.0 - p.0;
    let dy = q.1 - p.1;
    let inv = 1. / (dx * dx + dy * dy).max(0.0001);
    let x0 = (p.0.min(q.0) - r - 1.).max(0.) as usize;
    let x1 = ((p.0.max(q.0) + r + 1.5) as usize).min(width);
    if x0 >= x1 {
        return;
    }
    for y in
        ((p.1.min(q.1) - r - 1.).max(0.) as usize)..(((p.1.max(q.1) + r + 1.5) as usize).min(48))
    {
        let v = y as f32 + 0.5 - p.1;
        let row = &mut pix[y * width + x0..y * width + x1];
        for (i, value) in row.iter_mut().enumerate() {
            let u = (x0 + i) as f32 + 0.5 - p.0;
            let s = ((u * dx + v * dy) * inv).clamp(0., 1.);
            let d = ((u - dx * s).powi(2) + (v - dy * s).powi(2)).sqrt();
            *value = value.max((r + 0.5 - d).clamp(0., 1.));
        }
    }
}
// For a possible omitted letter, close pinholes along alternating
// stitches. Consecutive needle pairs on opposite edges share an apex.
// Keep jumps and trim boundaries open, even for tightly joined scripts.
fn woven(p: &[P], ids: &[usize], q: &Prediction, fine: bool) -> Vec<f32> {
    let width = q.log.len() * 4;
    let mut pix = vec![0.; 48 * width];
    let span = |a: XY, b: XY| (a.0 - b.0).hypot(a.1 - b.1);
    let radius = if fine { 0.33 } else { 0.52 };
    let mut prev = false;
    for (j, &i) in ids.iter().enumerate() {
        let a = q.pts[j];
        let live = j > 0 && ids[j - 1] + 1 == i && p[i].2 == 0;
        let b = if live { q.pts[j - 1] } else { a };
        draw(&mut pix, a, b, radius);
        if live && prev {
            let c = q.pts[j - 2];
            let gap = span(a, c);
            let reach = span(a, b).min(span(b, c));
            if gap <= (q.view.scale * 12.).clamp(1.6, 4.2) && gap > 0.6 && gap < 0.95 * reach {
                let steps = (gap / (radius * 1.6)).ceil() as usize;
                for k in 1..steps {
                    let t = k as f32 / steps as f32;
                    draw(
                        &mut pix,
                        (a.0 + (c.0 - a.0) * t, a.1 + (c.1 - a.1) * t),
                        b,
                        radius,
                    );
                }
            }
        }
        prev = live;
    }
    let src = pix.clone();
    for y in 1..47 {
        for x in 1..width - 1 {
            let i = y * width + x;
            pix[i] = if fine {
                let mut sum = 0.;
                for d in [1, width, width + 1, width - 1] {
                    sum += src[i - d] + src[i + d];
                }
                ((src[i] + sum / 8.) * 1.5 - 0.45).clamp(0., 1.)
            } else {
                (src[i] * 1.65).min(1.)
            };
        }
    }
    pix
}

// Look for a thin circular band with a consistent direction of travel.
// Use the full needle sequence for the final check and the inverse map.
fn arc_band(p: &[P], ids: &[usize], a: f32) -> Option<(f32, [f32; 3])> {
    if ids.len() < 150 {
        return None;
    }
    let pts: Vec<_> = ids
        .iter()
        .step_by((ids.len() / 320).max(1))
        .map(|&i| local(p[i], a))
        .collect();
    let [l, t, r, b] = bounds(&pts);
    let (w, h) = (r - l, b - t);
    if w < 130. || w < 1.18 * h || w > 5.6 * h {
        return None;
    }
    let (mx, my) = ((l + r) * 0.5, (b + t) * 0.5);
    let mut best = (h * 0.79, 0., 0., 0.);
    let mut test = |x: f32, y: f32| {
        let mut low = f32::INFINITY;
        let mut high = 0f32;
        for &(u, v) in &pts {
            let d = (u - x) * (u - x) + (v - y) * (v - y);
            low = low.min(d);
            high = high.max(d);
        }
        let (lo, hi) = (low.sqrt(), high.sqrt());
        if hi - lo < best.0 && lo > 0.56 * (hi - lo) {
            best = (hi - lo, x, y, (lo + hi) * 0.5 * (y - my).signum());
        }
        best
    };
    let mut found = (0., 0., 0., 0.);
    for side in [-1., 1.] {
        for ratio in [0.29, 0.36, 0.44, 0.55, 0.69, 0.86, 1.08, 1.37] {
            for i in -3..=3 {
                found = test(mx + w * (i as f32) * 0.08, my + side * w * ratio);
            }
        }
    }
    if found.3 == 0. {
        return None;
    }
    for step in [0.04, 0.018, 0.008] {
        let (_, x, y, _) = found;
        for i in -1..=1 {
            for j in -2..=2 {
                found = test(x + step * w * i as f32, y + step * w * j as f32);
            }
        }
    }
    let (_, x, y, r) = found;
    let v: Vec<_> = ids
        .iter()
        .map(|&i| {
            let (u, v) = local(p[i], a);
            (r * ((u - x) / r).atan2((y - v) / r), (u - x).hypot(v - y))
        })
        .collect();
    let [left, inner, right, outer] = bounds(&v);
    let span = right - left;
    if span < 3.1 * (outer - inner) || outer - inner > h * 0.82 || span > 3.2 * r.abs() {
        return None;
    }
    let n = v.len() / 8;
    let means: Vec<_> = (0..8)
        .map(|i| v[i * n..(i + 1) * n].iter().map(|z| z.0).sum::<f32>() / n as f32)
        .collect();
    let progress = means[7] - means[0];
    if progress.abs() < span * 0.55
        || means
            .windows(2)
            .any(|z| (z[1] - z[0]) * progress.signum() < -0.10 * span)
    {
        return None;
    }
    if progress > 0. {
        Some((a, [x, y, r]))
    } else {
        Some((a + PI, [-x, -y, -r]))
    }
}
fn prepare(
    p: &[P],
    ids: &[usize],
    angle: f32,
    curved: bool,
    circle: Option<[f32; 3]>,
    thin: bool,
    opt: [f32; 4],
) -> Option<(View, Vec<XY>, Vec<f32>)> {
    let mut points: Vec<_> = ids.iter().map(|&i| local(p[i], angle)).collect();
    let b = bounds(&points);
    let k = if curved { curvature(&points, b) } else { 0. };
    if curved && k == 0. {
        return None;
    }
    let mut v = View {
        a: angle,
        cx: (b[2] + b[0]) * 0.5,
        cy: (b[3] + b[1]) * 0.5,
        k,
        circle,
        scale: 1.,
        sx: 1.,
        lean: opt[0],
        ox: 0.,
        oy: 0.,
    };
    for q in &mut points {
        *q = v.project(q.0, q.1);
        q.0 += opt[0] * q.1;
    }
    let b = bounds(&points);
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if h < 17. || w < 20. || w < h * 0.76 || w > h * 20. || h > 1000. {
        return None;
    }
    v.scale = opt[2] / h;
    let width = [96usize, 128, 192, 256, 384, 512, 768]
        .into_iter()
        .find(|&size| (size as f32) >= v.scale * opt[1] * w + 24.)
        .unwrap_or(768);
    v.sx = v.scale * opt[1];
    if v.sx * w > width as f32 - 6. {
        return None;
    }
    v.ox = width as f32 * 0.5 - 0.5 * (b[2] + b[0]) * v.sx;
    v.oy = 24. - 0.5 * (b[3] + b[1]) * v.scale;
    for q in &mut points {
        *q = (q.0 * v.sx + v.ox, q.1 * v.scale + v.oy)
    }
    let mut pix = vec![0.; 48 * width];
    let radius = if thin {
        (v.scale * 1.46).clamp(0.41, 0.97)
    } else {
        (v.scale * 2.7).clamp(0.65, 1.72)
    };
    for (j, &i) in ids.iter().enumerate() {
        let a = points[j];
        let b = if j > 0 && ids[j - 1] + 1 == i && p[i].2 == 0 {
            points[j - 1]
        } else {
            a
        };
        draw(&mut pix, a, b, radius * opt[3])
    }
    Some((v, points, pix))
}
fn addlog(a: f32, b: f32) -> f32 {
    let m = a.max(b);
    if m < -1e8 {
        m
    } else {
        m + (a.min(b) - m).exp().ln_1p()
    }
}
// A prefix can be reached only by staying on it or extending its
// immediate parent by one character. Merge those two paths in place.
// Materialize only the nine surviving sequences at each time step.
fn beam(log: &[[f32; C]]) -> Vec<(Vec<usize>, f32)> {
    const LOW: f32 = -1e10;
    // The low sentinel contributes exactly zero mass in f32. Clamping
    // also preserves the original floor on unreachable repeated paths.
    let from_low = |x: f32| LOW.max(x) + 0.;
    let mut active = vec![(Vec::<usize>::new(), 0., LOW, 0.)];
    let mut next = (0..9)
        .map(|_| (Vec::with_capacity(log.len()), LOW, LOW, LOW))
        .collect::<Vec<_>>();
    let mut tmp: Vec<(usize, Option<usize>, f32, f32, f32)> = Vec::with_capacity(63);
    for row in log {
        let mut options: [usize; C - 1] = std::array::from_fn(|i| i + 1);
        options.select_nth_unstable_by(6, |&i, &j| row[j].total_cmp(&row[i]));
        let keys = &options[..6];
        tmp.clear();
        let mut merged = [[false; 6]; 9];
        for (i, (seq, _, last, full)) in active.iter().enumerate() {
            let pb = from_low(*full + row[0]);
            let mut pc = LOW;
            if let Some((&k, pre)) = seq.split_last() {
                let stay = *last + row[k];
                pc = from_low(stay);
                if let Some(col) = keys.iter().position(|&j| k == j) {
                    if let Some(j) = active.iter().position(|t| t.0 == pre) {
                        merged[j][col] = true;
                        let parent = &active[j];
                        let score = if pre.last() == Some(&k) {
                            parent.1
                        } else {
                            parent.3
                        };
                        let more = score + row[k];
                        pc = if j < i {
                            addlog(from_low(more), stay)
                        } else {
                            addlog(pc, more)
                        };
                    }
                }
            }
            tmp.push((i, None, pb, pc, addlog(pb, pc)));
        }
        for (i, (seq, blank, _, full)) in active.iter().enumerate() {
            for (idx, &k) in keys.iter().enumerate() {
                if merged[i][idx] {
                    continue;
                }
                let score = if seq.last() == Some(&k) {
                    *blank
                } else {
                    *full
                };
                let pc = from_low(score + row[k]);
                tmp.push((i, Some(k), LOW, pc, pc));
            }
        }
        let order = |a: &(usize, Option<usize>, f32, f32, f32),
                     b: &(usize, Option<usize>, f32, f32, f32)| {
            b.4.total_cmp(&a.4).then_with(|| {
                active[a.0]
                    .0
                    .iter()
                    .chain(a.1.iter())
                    .cmp(active[b.0].0.iter().chain(b.1.iter()))
            })
        };
        if tmp.len() > 9 {
            tmp.select_nth_unstable_by(9, order);
            tmp.truncate(9);
        }
        tmp.sort_unstable_by(order);
        next.resize_with(tmp.len(), || (Vec::with_capacity(log.len()), LOW, LOW, LOW));
        for ((out, blank, nonblank, total), &(i, k, b, u, s)) in next.iter_mut().zip(&tmp) {
            out.clear();
            out.extend_from_slice(&active[i].0);
            if let Some(k) = k {
                out.push(k);
            }
            (*blank, *nonblank, *total) = (b, u, s);
        }
        std::mem::swap(&mut active, &mut next);
    }
    active
        .into_iter()
        .map(|(p, _, _, score)| (p, score))
        .collect()
}

fn align(log: &[[f32; C]], seq: &[usize]) -> Vec<usize> {
    let steps = log.len();
    let n = 2 * seq.len() + 1;
    let mut z = vec![0; n];
    for (i, &k) in seq.iter().enumerate() {
        z[2 * i + 1] = k;
    }
    let mut dp = vec![-1e10f32; n];
    dp[0] = 0.;
    let mut prev = vec![0u8; steps * n];
    for (t, row) in log.iter().enumerate() {
        for j in (0..n).rev() {
            let mut k = j;
            if j > 0 && dp[j - 1] > dp[k] {
                k = j - 1
            }
            if j >= 2 && z[j] > 0 && z[j] != z[j - 2] && dp[j - 2] > dp[k] {
                k = j - 2
            }
            dp[j] = dp[k] + row[z[j]];
            prev[t * n + j] = (j - k) as u8;
        }
    }
    let mut j = if dp[n - 1] > dp[n - 2] { n - 1 } else { n - 2 };
    let mut at = vec![None; seq.len()];
    for t in (0..steps).rev() {
        if j % 2 == 1 {
            let k = j / 2;
            let token = z[j];
            if at[k].map_or(true, |s: usize| log[t][token] > log[s][token]) {
                at[k] = Some(t)
            }
        }
        j -= prev[t * n + j] as usize
    }
    at.into_iter().map(|x| x.unwrap_or(0)).collect()
}

fn avg(xs: &[f32]) -> f32 {
    xs.iter().sum::<f32>() / (xs.len().max(1) as f32)
}
fn median(mut q: Vec<f32>) -> f32 {
    q.sort_by(f32::total_cmp);
    q[q.len() / 2]
}
struct Prediction {
    lettering: f32,
    support: f32,
    quality: f32,
    unsupported: f32,
    word: String,
    view: View,
    pts: Vec<XY>,
    probes: Vec<(Vec<usize>, f32)>,
    at: Vec<usize>,
    raw: Vec<f32>,
    log: Vec<[f32; C]>,
    trust: f32,
    cover: f32,
    confidence: f32,
}
// Use the same height estimate and artwork pooling as the line
// decoder. Keep the original optical result outside the working
// height range, and where either artwork classifier wins most frames.
fn suitable_script(p: &Prediction) -> bool {
    let n = p.log.len();
    if n == 0 || p.at.is_empty() || p.view.scale <= 0. {
        return false;
    }
    let cap = median(
        p.at.iter()
            .map(|&t| p.raw[(C + 3) * n + t].clamp(0.16, 1.25) * 48.)
            .collect(),
    );
    let h = cap / p.view.scale * 0.1;
    if !(5.0..=50.0).contains(&h) {
        return false;
    }
    let b = bounds(&p.pts);
    let (mut total, mut art, mut prior) = (0, 0, 0);
    for i in 0..n {
        let x = (4 * i + 2) as f32;
        if x >= b[0] + 2. && x <= b[2] - 2. {
            total += 1;
            art += i32::from(p.raw[174 * n + i] > 0.);
            prior += i32::from(p.raw[176 * n + i] > 0.);
        }
    }
    total > 0 && art * 2 < total && prior * 2 < total
}
fn score(view: View, pts: Vec<XY>, raw: Vec<f32>, symbols: &[char]) -> Option<Prediction> {
    let mut out = optical(view, pts, raw, symbols)?;
    // Give the existing short-code and capital readers priority. Require
    // lowercase context and a plausible primary crop before comparing
    // the independent script correction with the original prediction.
    if !(4..=15).contains(&out.word.len())
        || out.word.bytes().filter(u8::is_ascii_lowercase).count() < 2
        || !out.word.bytes().all(|c| c.is_ascii_alphabetic())
        || !script_support(&out)
        || !suitable_script(&out)
        || out.quality < 0.68
        || out.quality > 0.992
        || out.trust < 0.7
        || out.unsupported > 0.25
    {
        return Some(out);
    }
    let n = out.log.len();
    let mut adjusted = out.raw.clone();
    for k in 0..54 {
        let i = if k == 53 { C - 1 } else { k };
        for t in 0..n {
            adjusted[i * n + t] += 0.5 * out.raw[(205 + k) * n + t];
        }
    }
    if let Some(p) = optical(out.view, out.pts.clone(), adjusted, symbols) {
        if p.word != out.word
            && suitable_script(&p)
            && p.quality >= out.quality
            && p.trust + 0.015 >= out.trust
            && p.word.bytes().filter(u8::is_ascii_lowercase).count() >= 2
            && p.word.len() >= 4
            && p.word.len().abs_diff(out.word.len()) <= 1
            && p.word.bytes().all(|b| b.is_ascii_alphabetic())
        {
            out = p;
        }
    }
    Some(out)
}
fn optical(view: View, pts: Vec<XY>, raw: Vec<f32>, symbols: &[char]) -> Option<Prediction> {
    let steps = raw.len().checked_sub(719)? / 259;
    if raw.len() != 259 * steps + 719 {
        return None;
    }
    let mut log = vec![[0f32; C]; steps];
    for t in 0..steps {
        let mut mx = -f32::INFINITY;
        for k in 0..C {
            let x = raw[k * steps + t];
            log[t][k] = x;
            mx = mx.max(x)
        }
        let z = log[t].iter().map(|v| (*v - mx).exp()).sum::<f32>().ln() + mx;
        for x in &mut log[t] {
            *x -= z;
        }
    }
    let get = |channel: usize, t: usize| raw[channel * steps + t];
    let mut probes = beam(&log);
    // Prefer consistent case, leaving names, acronyms and mixed-case text possible.
    for (s, value) in &mut probes {
        let mut lower = false;
        let mut upper = false;
        for (j, &i) in s.iter().enumerate() {
            let ch = symbols[i];
            if ch == ' ' {
                lower = false;
                upper = false;
                if j == 0 || j + 1 == s.len() {
                    *value -= 3.
                }
                continue;
            }
            // Use a finite log-prior within an alphabetic token. Acronyms with
            // numbers, prices, punctuation at the edges and strong evidence survive.
            if !ch.is_ascii_alphabetic() {
                let mut lo = j;
                let mut hi = j + 1;
                while lo > 0 && symbols[s[lo - 1]] != ' ' {
                    lo -= 1;
                }
                while hi < s.len() && symbols[s[hi]] != ' ' {
                    hi += 1;
                }
                let letters = s[lo..hi]
                    .iter()
                    .filter(|&&k| symbols[k].is_ascii_alphabetic())
                    .count();
                if letters >= 2 && 2 * letters >= hi - lo {
                    let interior = j > lo && j + 1 < hi;
                    if ch.is_ascii_digit()
                        && (interior || (j == lo && symbols[s[j + 1]].is_lowercase()))
                    {
                        *value -= 2.65;
                    } else if !ch.is_ascii() && ch.is_alphabetic() {
                        *value -= 1.35;
                    } else if interior && !ch.is_alphanumeric() && !"'’-&".contains(ch) {
                        *value -= 2.1;
                    }
                }
            }
            if ch.is_uppercase() {
                if lower {
                    // A capital inside a long mixed-case name may begin the second part.
                    let inner = j >= 3
                        && j + 2 < s.len()
                        && symbols[s[0]].is_uppercase()
                        && symbols[s[j - 1]].is_lowercase()
                        && symbols[s[j + 1]].is_lowercase();
                    *value -= if inner { 0.12 } else { 1.0 }
                }
                upper = true;
            }
            if ch.is_lowercase() {
                if upper && !lower && j > 1 && symbols[s[j - 2]].is_uppercase() {
                    *value -= 1.4
                }
                lower = true;
            }
        }
    }
    // A short hash-prefixed quantity favors a coherent number.
    for (s, value) in &mut probes {
        if s.len() >= 3
            && symbols[s[0]] == '#'
            && s[1..].iter().any(|&k| symbols[k].is_ascii_digit())
            && s[1..].iter().any(|&k| symbols[k].is_ascii_alphabetic())
        {
            *value -= 1.7;
        }
    }

    // Only favor the space before a numeric suffix when there is a real
    // band of whitespace. Neither XY coordinates nor stitches are modified.
    for (s, value) in &mut probes {
        let suffix = s
            .iter()
            .rev()
            .take_while(|&&i| symbols[i].is_ascii_digit())
            .count();
        if !(1..=4).contains(&suffix) || s.len() < suffix + 3 {
            continue;
        }
        let i = s.len() - suffix - 1;
        if symbols[s[i]] != ' ' || !symbols[s[i - 1]].is_alphanumeric() {
            continue;
        }
        let at = align(&log, s);
        if at.len() != s.len() || at[i + 1] <= at[i - 1] {
            continue;
        }
        let (left, right) = (4. * at[i - 1] as f32 + 2., 4. * at[i + 1] as f32 + 2.);
        let mut positions: Vec<f32> = pts
            .iter()
            .map(|v| v.0)
            .filter(|&x| x > left && x < right)
            .collect();
        positions.extend([left, right]);
        positions.sort_unstable_by(f32::total_cmp);
        let gap = positions
            .windows(2)
            .map(|w| w[1] - w[0])
            .fold(0f32, f32::max);
        // A narrow gap inside a number is weak evidence of a new word.
        let numeric = symbols[s[i - 1]].is_ascii_digit();
        let phrase = s[..i].iter().any(|&u| symbols[u] == ' ');
        if numeric {
            *value -= 3.6 * ((10. - gap) / 6.).clamp(0., 1.);
        } else if phrase {
            *value += 2.7 * ((gap - 3.) / 6.).clamp(0., 1.);
        } else if gap < 6.0 {
            *value -= 4.2 * ((6. - gap) / 3.).clamp(0., 1.);
        } else {
            *value += 1.9 * ((gap - 5.) / 5.).clamp(0., 1.);
        }
    }
    probes.sort_by(|a, b| b.1.total_cmp(&a.1));
    let seq = &probes[0].0;
    let word = seq.iter().map(|&i| symbols[i]).collect::<String>();
    let at = if seq.is_empty() {
        vec![]
    } else {
        align(&log, seq)
    };
    let den = bounds(&pts);
    let times: Vec<_> = (0..steps)
        .filter(|&t| (t as f32 * 4. + 2.) >= den[0] + 2. && (t as f32 * 4. + 2.) <= den[2] - 2.)
        .collect();
    let mean = |k| avg(&times.iter().map(|&t| sig(get(k, t))).collect::<Vec<_>>());
    let trust = mean(C);
    let unsupported = mean(C + 1);
    let confidence = avg(&at
        .iter()
        .zip(seq)
        .map(|(&t, &i)| (log[t][i] - addlog(0., log[t][0].min(-0.001))).exp())
        .collect::<Vec<_>>());
    let cover = if at.len() > 0 {
        ((at[at.len() - 1] - at[0]) as f32 * 4. + 24.) / (den[2] - den[0]).max(1.)
    } else {
        0.
    };
    let quality = if seq.len() < 1 {
        0.
    } else {
        0.44 * trust
            + 0.34 * confidence
            + 0.12 * (1. - (cover - 1.).abs()).max(0.)
            + 0.10 * (probes[0].1 / (seq.len() as f32)).exp()
    };
    Some(Prediction {
        lettering: avg(&times.iter().map(|&t| get(175, t)).collect::<Vec<_>>()),
        support: avg(&times.iter().map(|&t| get(C + 4, t)).collect::<Vec<_>>()),
        quality,
        unsupported,
        word,
        view,
        pts,
        probes,
        at,
        raw,
        log,
        trust,
        cover,
        confidence,
    })
}
// Measure clear strips between two glyphs after compensating for slant.
// Some cursive strokes cross the entire upright gap above the baseline.
fn strip(pts: &[XY], left: f32, right: f32, pivot: f32, tilt: f32) -> f32 {
    let mut xs = vec![left, right];
    for &(x, y) in pts {
        let u = x + tilt * (y - pivot);
        if u > left && u < right {
            xs.push(u);
        }
    }
    xs.sort_unstable_by(f32::total_cmp);
    xs.windows(2).map(|w| w[1] - w[0]).fold(0., f32::max)
}

fn suffix_space(
    q: &Prediction,
    sym: &[char],
    cx: &[f32],
    cap: f32,
    base: f32,
) -> Option<(usize, usize)> {
    let seq = &q.probes[0].0;
    let digits = seq
        .iter()
        .rev()
        .take_while(|&&k| sym[k].is_ascii_digit())
        .count();
    if !(2..=4).contains(&digits) || seq.len() < digits + 5 {
        return None;
    }
    let i = seq.len() - digits;
    let space = sym.iter().position(|&v| v == ' ')?;
    let j = seq[..i].iter().rposition(|&k| k == space)?;
    if j < 2
        || j + 3 > i
        || !sym[seq[i - 1]].is_lowercase()
        || !seq[j + 1..i].iter().all(|&k| sym[k].is_alphabetic())
        || !sym[seq[j - 1]].is_alphabetic()
        || q.at[i] <= q.at[i - 1] + 1
    {
        return None;
    }
    let between = |l: usize, r: usize| {
        let at = |a| strip(&q.pts, cx[l], cx[r], base - cap * 0.36, a);
        let best = [0.25, 0.35, 0.45, 0.55, 0.65]
            .into_iter()
            .map(at)
            .fold(0., f32::max);
        (at(0.), best)
    };
    let (straight, slanted) = between(i - 1, i);
    if slanted < (cap * 0.12).max(3.) || slanted < straight + 0.05 * cap {
        return None;
    }
    let (a, b) = between(j - 1, j + 1);
    if slanted < 0.55 * a.max(b) {
        return None;
    }
    let t =
        (q.at[i - 1] + 1..q.at[i]).max_by(|&x, &y| q.log[x][space].total_cmp(&q.log[y][space]))?;
    // Keep adjacent codes together if neither the beam nor the local
    // scores contain any evidence of a separator.
    let close = q.probes.iter().any(|(s, score)| {
        s.len() == seq.len() + 1
            && s[i] == space
            && s[..i] == seq[..i]
            && s[i + 1..] == seq[i..]
            && q.probes[0].1 - score <= 3.0
    });
    if !close && (q.log[t][space] < -7.0 || slanted < 0.18 * cap) {
        return None;
    }
    Some((i, t))
}

#[cfg(test)]
mod gap_tests {
    use super::*;
    #[test]
    fn slanted_channels() {
        let mut dots = Vec::new();
        for y in 0..20 {
            for x in [12., 22.] {
                dots.push((x - 0.5 * y as f32, y as f32));
            }
        }
        assert!(strip(&dots, 5., 21., 10., 0.) <= 1.);
        assert_eq!(strip(&dots, 5., 21., 10., 0.5), 10.);
    }
}

fn line(q: &Prediction, ids: &[usize], points: &[P], symbols: &[char]) -> Value {
    let steps = q.log.len();
    let ref seq = q.probes[0].0;
    let v = q.view;
    let n = seq.len();
    let get = |channel: usize, t: usize| q.raw[channel * steps + t];
    let cap = median(
        q.at.iter()
            .map(|&t| get(C + 3, t).clamp(0.16, 1.25) * 48.)
            .collect(),
    );
    let base = median(
        q.at.iter()
            .map(|&t| get(C + 2, t).clamp(0.18, 1.22) * 48.)
            .collect(),
    );
    let cx: Vec<f32> =
        q.at.iter()
            .map(|&t| 4. * t as f32 + 2. + (48. * get(C + 5, t)).clamp(-2., 2.))
            .collect();
    let widths: Vec<f32> =
        q.at.iter()
            .map(|&t| (48. * get(C + 6, t)).clamp(1., 75.))
            .collect();
    // Estimate residual tilt and curvature using the per-letter baseline offsets.
    // A small ridge stabilizes short words. The raster warp is retained for the inverse map.
    let bb = self_bounds(&q.pts);
    let span = (bb[2] - bb[0]).max(1.);
    let norm = |x: f32| 2. * (x - bb[0]) / span - 1.;
    let zz: Vec<_> = cx.iter().map(|&x| norm(x)).collect();
    let ys: Vec<_> =
        q.at.iter()
            .map(|&t| (48. * get(C + 2, t)).clamp(base - cap * 0.55, base + cap * 0.55))
            .collect();
    let m1 = avg(&zz);
    let m2 = avg(&zz.iter().map(|x| x * x).collect::<Vec<_>>());
    let my = avg(&ys);
    let (mut aa, mut ab, mut bc, mut ay, mut by) = (0.045, 0f32, 0.067, 0f32, 0f32);
    for (&x, &y) in zz.iter().zip(&ys) {
        let (a, b) = (x - m1, x * x - m2);
        aa += a * a;
        ab += a * b;
        bc += b * b;
        ay += a * (y - my);
        by += b * (y - my);
    }
    let bend = if n >= 3 {
        ((aa * by - ab * ay) / (aa * bc - ab * ab)).clamp(-cap * 0.8, cap * 0.8)
    } else {
        0.
    };
    let tilt = ((ay - ab * bend) / aa).clamp(-cap * 0.55, cap * 0.55);
    let anchor = |x: f32| {
        let z = norm(x);
        v.back(x, my + tilt * (z - m1) + bend * (z * z - m2))
    };
    let left = anchor(bb[0]);
    let right = anchor(bb[2]);
    let mid = anchor((bb[0] + bb[2]) * 0.5);
    let sag = ((mid[0] - left[0]) * (right[1] - left[1])
        - (mid[1] - left[1]) * (right[0] - left[0]))
        .abs()
        / (right[0] - left[0]).hypot(right[1] - left[1]).max(0.01);
    let curved = sag > 0.115 * cap / v.scale * 0.1;
    let flat = |x: f32| {
        if curved {
            anchor(x)
        } else {
            let z = norm(x);
            v.back(x, my + tilt * (z - m1) - m2 * bend * 0.33)
        }
    };
    let (l0, r0) = (flat(bb[0]), flat(bb[2]));
    let baseline = |x: f32| {
        if curved {
            anchor(x)
        } else {
            let w = (x - bb[0]) / span;
            [l0[0] + (r0[0] - l0[0]) * w, l0[1] + (r0[1] - l0[1]) * w]
        }
    };
    let mut bounds = vec![];
    for i in 1..n {
        bounds.push((cx[i - 1] + cx[i]) * 0.5 + (widths[i - 1] - widths[i]) * 0.21)
    }
    let mut ranges: Vec<Vec<[usize; 2]>> = vec![vec![]; n];
    let choose = |x: f32| -> usize {
        let j = bounds.partition_point(|&b| b < x);
        if symbols[seq[j]] != ' ' {
            return j;
        }
        (0..n)
            .filter(|&k| symbols[seq[k]] != ' ')
            .min_by(|&a, &b| (x - cx[a]).abs().total_cmp(&(x - cx[b]).abs()))
            .unwrap_or(j)
    };
    let mut lo = 0;
    for end in 1..=ids.len() {
        if end != ids.len() && ids[end] == ids[end - 1] + 1 && points[ids[end]].2 == 0 {
            continue;
        }
        let bx = self_bounds(&q.pts[lo..end]);
        let j = choose((bx[0] + bx[2]) * 0.5);
        let together = bx[2] - bx[0] < (widths[j] * 1.42 + 3.).max(6.);
        for i in lo..end {
            let r = if together { j } else { choose(q.pts[i].0) };
            let dst = &mut ranges[r];
            let k = ids[i];
            if let Some(last) = dst.last_mut() {
                if last[1] == k {
                    last[1] += 1;
                    continue;
                }
            }
            dst.push([k, k + 1]);
        }
        lo = end;
    }
    // A connected sewn run may span both a narrow character and a wider
    // neighbor. When a non-space was left empty, use the landed points of
    // that run, partitioned at their geometric midlines, to recover support.
    if seq
        .iter()
        .enumerate()
        .any(|(i, &k)| symbols[k] != ' ' && ranges[i].is_empty())
    {
        let visible: Vec<_> = (0..n).filter(|&i| symbols[seq[i]] != ' ').collect();
        let mut mid = vec![];
        for pair in visible.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let span = (cx[b] - cx[a]).max(0.0);
            mid.push(
                (cx[a] + cx[b]) * 0.5
                    + ((widths[a] - widths[b]) * 0.18).clamp(-span * 0.25, span * 0.25),
            )
        }
        // Repair only runs which intersect an otherwise unowned character.
        let empty: Vec<_> = ranges.iter().map(Vec::is_empty).collect();
        let mut assigned = vec![0; ids.len()];
        for (j, spans) in ranges.iter().enumerate() {
            for &[a, b] in spans {
                let ix = ids.partition_point(|&v| v < a);
                assigned[ix..ix + b - a].fill(j)
            }
        }
        let nearest = |i: usize| visible[mid.partition_point(|&b| b < q.pts[i].0)];
        let mut start = 0;
        for end in 1..=ids.len() {
            if end != ids.len() && ids[end] == ids[end - 1] + 1 && points[ids[end]].2 == 0 {
                continue;
            }
            if (start..end).any(|i| empty[nearest(i)]) {
                for i in start..end {
                    assigned[i] = nearest(i)
                }
            }
            start = end;
        }
        let mut alt: Vec<Vec<[usize; 2]>> = vec![vec![]; n];
        for (i, &j) in assigned.iter().enumerate() {
            let k = ids[i];
            let dst = &mut alt[j];
            if let Some(last) = dst.last_mut() {
                if last[1] == k {
                    last[1] += 1;
                    continue;
                }
            }
            dst.push([k, k + 1]);
        }
        if alt.iter().filter(|x| x.is_empty()).count()
            < ranges.iter().filter(|x| x.is_empty()).count()
        {
            ranges = alt
        }
    }
    // A long descending stroke is evidence for J only if J is already
    // a plausible CTC alternative. Check nearly horizontal text
    // before curvature compensation can absorb the descending stroke.
    let mut display = seq.clone();
    let mut revised = false;
    if n >= 3 && v.a.cos() > 0.96 && symbols[seq[0]] == 'I' && symbols[seq[1]].is_lowercase() {
        let j = symbols.iter().position(|&c| c == 'J').unwrap();
        let local = &q.log[q.at[0]];
        if local[j] - local[seq[0]] > -2.9 {
            let mut ys = vec![Vec::new(); n];
            for (idx, parts) in ranges.iter().enumerate() {
                for &[a, b] in parts {
                    let lo = ids.partition_point(|&id| id < a);
                    let hi = ids.partition_point(|&id| id < b);
                    ys[idx].extend(ids[lo..hi].iter().map(|&id| points[id].1 as f32));
                }
            }
            if ys[0].len() >= 12 {
                let ymax = ys
                    .iter()
                    .flatten()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max);
                let ymin = ys.iter().flatten().copied().fold(f32::INFINITY, f32::min);
                let mut bottoms = Vec::new();
                for y in &mut ys {
                    if y.len() < 7 {
                        continue;
                    }
                    y.sort_unstable_by(f32::total_cmp);
                    bottoms.push(y[(y.len() - 1) * 98 / 100]);
                }
                if bottoms.len() >= 3
                    && bottoms[0] - median(bottoms[1..].to_vec()) > 0.18 * (ymax - ymin)
                {
                    display[0] = j;
                    revised = true;
                }
            }
        }
    }
    let mut reason = "descending_initial";
    // In a number of sans-serif alphabets, an ascender extends above
    // the capital line. Compare actual landings within the same word.
    // Require both an ascender and a body-height letter as references.
    if !revised
        && n >= 3
        && symbols[seq[0]] == 'l'
        && seq[1..].iter().all(|&i| symbols[i].is_ascii_lowercase())
        && !curved
        && v.a.cos() > 0.98
    {
        let cap_i = symbols.iter().position(|&c| c == 'I').unwrap();
        let low_l = symbols.iter().position(|&c| c == 'l').unwrap();
        let logits = &q.log[q.at[0]];
        let odds = (logits[cap_i] - logits[low_l]) / 1.55;
        let weaker = logits[cap_i].min(logits[low_l]);
        if odds >= -1.25 && logits[1..].iter().filter(|&&u| u > weaker).count() < 3 {
            let mut tall = Vec::new();
            let mut body = Vec::new();
            let (mut h, mut w) = (0., 0.);
            for (j, runs) in ranges.iter().enumerate() {
                let mut strokes = Vec::new();
                for &[a, b] in runs {
                    let left = ids.partition_point(|&id| id < a);
                    let right = ids.partition_point(|&id| id < b);
                    strokes.extend(
                        ids[left..right]
                            .iter()
                            .map(|&i| (points[i].0 as f32, points[i].1 as f32)),
                    );
                }
                if strokes.len() < 10 {
                    continue;
                }
                let bb = self_bounds(&strokes);
                let height = bb[3] - bb[1];
                if j == 0 {
                    h = height;
                    w = bb[2] - bb[0];
                } else if "bdhkl".contains(symbols[seq[j]]) {
                    tall.push(height);
                } else if "acemnorsuvwxz".contains(symbols[seq[j]]) {
                    body.push(height);
                }
            }
            if h >= 35.
                && !tall.is_empty()
                && !body.is_empty()
                && (0.50..0.89).contains(&(median(body) / h))
            {
                let ratio = median(tall) / h;
                if w < 0.44 * h && (1.025..1.18).contains(&ratio) {
                    display[0] = cap_i;
                }
                revised = display[0] != seq[0];
                reason = "ascender_height";
            }
        }
    }
    // A second lowercase l can serve as a reference. Compare its ink to
    // the first letter only on upright lines with a close optical alternative.
    // A plain vertical stroke by itself cannot settle this ambiguity.
    if !revised
        && n >= 4
        && !curved
        && v.a.cos() > 0.98
        && matches!(symbols[seq[0]], 'l' | 'I')
        && seq[1..].iter().all(|&k| symbols[k].is_ascii_lowercase())
        && seq[1..].iter().any(|&k| symbols[k] == 'l')
    {
        let other = if symbols[seq[0]] == 'I' { 'l' } else { 'I' };
        let alt = symbols.iter().position(|&c| c == other).unwrap();
        let logits = &q.log[q.at[0]];
        if logits[alt] >= logits[seq[0]] - 2.8
            && logits[1..].iter().filter(|&&v| v > logits[alt]).count() <= 2
        {
            let ink = |i: usize| {
                let mut pts = Vec::new();
                for &[a, b] in &ranges[i] {
                    pts.extend(points[a..b].iter().map(|p| (p.0 as f32, p.1 as f32)));
                }
                pts
            };
            let first = ink(0);
            if first.len() >= 14 {
                let a = self_bounds(&first);
                let w = a[2] - a[0];
                let h = a[3] - a[1];
                for j in 1..n {
                    if symbols[seq[j]] != 'l' {
                        continue;
                    }
                    let tail = ink(j);
                    if tail.len() < 14 {
                        continue;
                    }
                    let b = self_bounds(&tail);
                    let width = b[2] - b[0];
                    let height = b[3] - b[1];
                    if h < 35. || height < 35. || width <= 0. || w <= 0. {
                        continue;
                    }
                    let scale = height / h;
                    let different = height > h
                        && scale <= 1.14
                        && w < 0.22 * h
                        && width > 1.32 * w
                        && width < 0.43 * height;
                    let same = (scale - 1.).abs() < 0.02
                        && (w / width - 1.).abs() < 0.06
                        && w > 0.20 * h
                        && w < 0.65 * h
                        && {
                            let profile = |pts: &[XY], bb: [f32; 4]| {
                                let mut bins = [0u64; 8];
                                for &(x, y) in pts {
                                    let col = (7. * (x - bb[0]) / (bb[2] - bb[0])).round() as u32;
                                    let row = (7. * (y - bb[1]) / (bb[3] - bb[1])).round() as usize;
                                    bins[row.min(7)] |= 1 << col.min(7);
                                }
                                bins
                            };
                            let a = profile(&first, a);
                            let b = profile(&tail, b);
                            let shared: u32 =
                                a.iter().zip(&b).map(|(x, y)| (x & y).count_ones()).sum();
                            let all: u32 =
                                a.iter().zip(&b).map(|(x, y)| (x | y).count_ones()).sum();
                            shared * 10 >= all * 8
                        };
                    if (other == 'I' && different) || (other == 'l' && same) {
                        display[0] = alt;
                        revised = true;
                        reason = "same_line_stem";
                        break;
                    }
                }
            }
        }
    }

    // An internal capital in a joined name may differ from its lowercase
    // counterpart primarily in height. Use the projected row, so a bend or
    // rotation of the whole line is not treated as a change of case.
    if !revised
        && n >= 6
        && symbols[seq[0]].is_ascii_uppercase()
        && seq[1..].iter().all(|&k| symbols[k].is_ascii_lowercase())
    {
        let mut best = 0.;
        for j in 2..n - 1 {
            let ch = symbols[seq[j]];
            if !"acemnorsuvwxz".contains(ch) {
                continue;
            }
            let capital = symbols
                .iter()
                .position(|u| *u == ch.to_ascii_uppercase())
                .unwrap();
            let logits = &q.log[q.at[j]];
            let log_odds = logits[capital] - logits[seq[j]];
            if log_odds < -3.2 || logits[1..].iter().filter(|&&z| z > logits[capital]).count() >= 3
            {
                continue;
            }
            let mut body = Vec::new();
            let mut nearby = Vec::new();
            let mut candidate = 0.;
            let mut reference = 0.;
            for (idx, runs) in ranges.iter().enumerate() {
                if idx != 0 && !"acemnorsuvwxz".contains(symbols[seq[idx]]) {
                    continue;
                }
                let mut heights = Vec::new();
                for &[a, b] in runs {
                    let lo = ids.partition_point(|&id| id < a);
                    let hi = ids.partition_point(|&id| id < b);
                    heights.extend(q.pts[lo..hi].iter().map(|p| p.1));
                }
                if heights.len() < 12 {
                    continue;
                }
                heights.sort_by(f32::total_cmp);
                let cut = heights.len() / 80;
                let h = heights[heights.len() - 1 - cut] - heights[cut];
                if idx == 0 {
                    reference = h;
                } else if idx == j {
                    candidate = h;
                } else {
                    body.push(h);
                    if idx.abs_diff(j) <= 3 {
                        nearby.push(h);
                    }
                }
            }
            if body.len() < 2 || candidate < 12. || reference < 18. {
                continue;
            }
            let x_height = median(body);
            if x_height < 8. || candidate < 0.46 * reference || candidate > 1.18 * reference {
                continue;
            }
            let mut evidence = if candidate >= 0.82 * reference && candidate >= 15. {
                candidate / x_height - 1.18 + log_odds * 0.04
            } else {
                -1.
            };
            // Local scale can change along a tapered line. Require two
            // nearby body letters of nearly equal height before using them.
            if nearby.len() >= 2 {
                nearby.sort_by(f32::total_cmp);
                let small = nearby[0];
                let big = *nearby.last().unwrap();
                if small > 7. && big / small < 1.32 && candidate / big < 1.75 {
                    evidence =
                        evidence.max(candidate / ((big + small) * 0.5) - 1.20 + log_odds * 0.032);
                }
            }
            if evidence > best {
                best = evidence;
                display.clone_from(seq);
                display[j] = capital;
                revised = true;
                reason = "internal_capital";
            }
        }
    }
    // One weak lowercase reading inside a run of capitals can be an optical
    // case error. Preserve ordinary names, mixed prefixes and terminal suffixes.
    if !revised
        && n >= 4
        && symbols[seq[n - 1]].is_ascii_uppercase()
        && seq[..2].iter().all(|&i| symbols[i].is_ascii_uppercase())
        && seq
            .iter()
            .filter(|&&i| symbols[i].is_ascii_uppercase())
            .count()
            == n - 1
    {
        if let Some(j) = seq.iter().position(|&i| symbols[i].is_ascii_lowercase()) {
            let upper = symbols[seq[j]].to_ascii_uppercase();
            let k = symbols.iter().position(|&ch| ch == upper).unwrap();
            let row = &q.log[q.at[j]];
            if row[k] + 2.5 >= row[seq[j]] && row[1..].iter().filter(|&&v| v > row[k]).count() <= 1
            {
                let height = |idx: usize| {
                    let mut lo = f32::INFINITY;
                    let mut hi = f32::NEG_INFINITY;
                    let mut count = 0;
                    for &[a, b] in &ranges[idx] {
                        let start = ids.partition_point(|&id| id < a);
                        let end = ids.partition_point(|&id| id < b);
                        for p in &q.pts[start..end] {
                            lo = lo.min(p.1);
                            hi = hi.max(p.1);
                            count += 1;
                        }
                    }
                    if count >= 10 {
                        hi - lo
                    } else {
                        0.
                    }
                };
                let refs: Vec<_> = (0..n)
                    .filter(|&i| i != j && i.abs_diff(j) <= 3)
                    .map(height)
                    .filter(|&h| h >= 12.)
                    .collect();
                if refs.len() >= 2 && (0.87..1.13).contains(&(height(j) / median(refs))) {
                    display[j] = k;
                    revised = true;
                    reason = "capital_height";
                }
            }
        }
    }

    // A flat-topped capital and a taller ascender on the same line
    // provide two distinct height references for a later word's I/l.
    if !revised
        && !curved
        && v.a.cos() > 0.98
        && n >= 6
        && "ABDEFHIKLMNPRTZ".contains(symbols[seq[0]])
    {
        if let Some(j) = (3..n - 2).find(|&i| {
            symbols[seq[i - 1]] == ' '
                && matches!(symbols[seq[i]], 'I' | 'l')
                && seq[1..i - 1]
                    .iter()
                    .all(|&k| symbols[k].is_ascii_lowercase())
                && seq[i + 1..]
                    .iter()
                    .all(|&k| symbols[k].is_ascii_lowercase())
        }) {
            let other = if symbols[seq[j]] == 'l' { 'I' } else { 'l' };
            let k = symbols.iter().position(|&c| c == other).unwrap();
            let row = &q.log[q.at[j]];
            if row[k] + 5.0 >= row[seq[j]] && row[1..].iter().filter(|&&v| v > row[k]).count() < 3 {
                let extent = |i: usize| {
                    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
                    let mut count = 0;
                    for &[a, b] in &ranges[i] {
                        for &(x, y, _) in &points[a..b] {
                            x0 = x0.min(x);
                            y0 = y0.min(y);
                            x1 = x1.max(x);
                            y1 = y1.max(y);
                            count += 1;
                        }
                    }
                    if count >= 10 {
                        ((x1 - x0) as f32, (y1 - y0) as f32)
                    } else {
                        (0., 0.)
                    }
                };
                let (w, h) = extent(j);
                let cap = extent(0).1;
                if h >= 35. && w > 0. && w <= 0.44 * h && cap >= 35. {
                    let mut tall = Vec::new();
                    let mut body = Vec::new();
                    for i in 1..n {
                        if i == j {
                            continue;
                        }
                        let height = extent(i).1;
                        if height <= 0. {
                            continue;
                        }
                        if "bdhkl".contains(symbols[seq[i]]) {
                            tall.push(height);
                        }
                        if "acemnorsuvwxz".contains(symbols[seq[i]]) {
                            body.push(height);
                        }
                    }
                    if !tall.is_empty()
                        && !body.is_empty()
                        && (0.50..0.89).contains(&(median(body) / cap))
                    {
                        let asc = median(tall);
                        let target = if other == 'I' { cap } else { asc };
                        if (1.04..1.18).contains(&(asc / cap)) && (h / target - 1.).abs() <= 0.015 {
                            display[j] = k;
                            revised = true;
                            reason = "preceding_cap_height";
                        }
                    }
                }
            }
        }
    }

    // Compare the exposed upper section of lowercase ascenders with a
    // straight initial stroke. Use original landings in tenths of a millimeter.
    if !revised
        && !curved
        && v.a.cos() > 0.98
        && n >= 4
        && matches!(symbols[seq[0]], 'I' | 'l')
        && symbols[seq[1]].is_ascii_lowercase()
        && seq
            .iter()
            .all(|&k| symbols[k] == ' ' || symbols[k].is_ascii_alphabetic())
    {
        let other = if symbols[seq[0]] == 'I' { 'l' } else { 'I' };
        let k = symbols.iter().position(|&c| c == other).unwrap();
        let row = &q.log[q.at[0]];
        if row[k] + 4.0 >= row[seq[0]] && row[1..].iter().filter(|&&v| v > row[k]).count() < 3 {
            let measure = |i: usize| {
                let mut pts = Vec::new();
                for &[a, b] in &ranges[i] {
                    pts.extend(points[a..b].iter().map(|p| (p.0 as f32, p.1 as f32)));
                }
                let bb = self_bounds(&pts);
                let h = bb[3] - bb[1];
                let w = bb[2] - bb[0];
                let band = |lo: f32, hi: f32| {
                    let (mut a, mut b, mut count) = (f32::INFINITY, f32::NEG_INFINITY, 0);
                    for &(x, y) in &pts {
                        let z = (y - bb[1]) / h;
                        if z >= lo && z <= hi {
                            a = a.min(x);
                            b = b.max(x);
                            count += 1;
                        }
                    }
                    if count >= 4 {
                        b - a
                    } else {
                        0.
                    }
                };
                let top = band(0., 0.2);
                let straight = i == 0 && top == w && band(0.30, 0.68) == w && band(0.78, 1.) == w;
                (w, h, bb[1], bb[3], top, straight, pts.len())
            };
            let (w, h, start, end, _, straight, cnt) = measure(0);
            if straight && cnt >= 14 && h >= 55. && w >= 5. && w <= 0.26 * h {
                let center = |mut a: Vec<f32>| {
                    a.sort_unstable_by(f32::total_cmp);
                    (a[(a.len() - 1) / 2] + a[a.len() / 2]) * 0.5
                };
                let mut caps = Vec::new();
                let mut body = Vec::new();
                let mut tall = Vec::new();
                let mut widths = Vec::new();
                let mut rises = Vec::new();
                let mut drops = Vec::new();
                for i in 1..n {
                    let ch = symbols[seq[i]];
                    if ch == ' ' {
                        continue;
                    }
                    let (width, height, y0, y1, top, _, count) = measure(i);
                    if count < 10 || height < 20. || width < 2. {
                        continue;
                    }
                    if symbols[seq[i - 1]] == ' ' && "ABDEFHKLMNPRTZ".contains(ch) {
                        caps.push(height);
                    }
                    if "acemnorsuvwxz".contains(ch) {
                        body.push(height);
                    }
                    if "bdhkl".contains(ch) {
                        tall.push(height);
                        if top > 0.55 * w && top < 1.25 * w {
                            widths.push(top);
                            rises.push(start - y0);
                            drops.push(y1 - end);
                        }
                    }
                }
                if !body.is_empty()
                    && !tall.is_empty()
                    && (0.49..0.90).contains(&(center(body) / h))
                {
                    if !caps.is_empty() {
                        let upper = center(caps);
                        let asc = center(tall);
                        let matches = if other == 'I' {
                            (h / upper - 1.).abs() <= 0.018
                        } else {
                            (h / asc - 1.).abs() <= 0.012
                        };
                        if upper > 35. && (1.035..1.18).contains(&(asc / upper)) && matches {
                            display[0] = k;
                            revised = true;
                            reason = "following_cap_height";
                        }
                    } else if other == 'I'
                        && seq[1..].iter().all(|&u| symbols[u].is_ascii_lowercase())
                        && !widths.is_empty()
                    {
                        let rise = center(rises);
                        let extra = w - center(widths);
                        // Symmetric overshoot above and below the stem is
                        // consistent with rounded ends rather than a taller letter.
                        let drift = center(drops).abs();
                        if drift <= 0.035 * h
                            && (0.0..=0.18 * h).contains(&rise)
                            && (rise >= drift + 2.0f32.max(0.01 * h)
                                || extra >= 2.0f32.max(0.06 * w))
                        {
                            display[0] = k;
                            revised = true;
                            reason = "stem_section";
                        }
                    }
                }
            }
        }
    }

    // Use the three neighboring slices of the earlier feature map.
    // The first three rows discriminate J/I, I/l and H/F-or-K. The last
    // row compares a separator before digits with an attached numeric code.
    let support14 = |k: usize, t: usize| {
        let a = 177 + k;
        (get(a, t.saturating_sub(1)) + 2. * get(a, t) + get(a, (t + 1).min(steps - 1))) * 0.25
    };
    let mut secondary = None;
    if !revised
        && n >= 3
        && v.a.cos() > 0.94
        && seq[1..].iter().all(|&i| symbols[i].is_ascii_lowercase())
    {
        let c = symbols[seq[0]];
        let pairs: &[(char, usize, f32)] = match c {
            'J' => &[('I', 0, -1.)],
            'I' => &[('J', 0, 1.), ('l', 1, -1.)],
            'l' => &[('I', 1, 1.)],
            'H' => &[('F', 2, -1.), ('K', 2, -1.)],
            'F' | 'K' => &[('H', 2, 1.)],
            _ => &[],
        };
        for &(alt, axis, sign) in pairs {
            let evidence = support14(axis, q.at[0]) * sign;
            if evidence < 0.55 {
                continue;
            }
            let idx = symbols.iter().position(|&u| u == alt).unwrap();
            let diff = q.log[q.at[0]][seq[0]] - q.log[q.at[0]][idx];
            if diff > 4. {
                continue;
            }
            let present = q
                .probes
                .iter()
                .take(3)
                .any(|(s, _)| s.len() == n && s[0] == idx && s[1..] == seq[1..]);
            let supported = if axis == 1 {
                // Compare the leading stroke with the remaining letters
                // using the independent, context-trained projection.
                let tail = q.at[1..].iter().map(|&t| support14(4, t)).sum::<f32>();
                let contrast = sign * (support14(4, q.at[0]) - 0.98 * tail / (n - 1) as f32);
                contrast > 1.75 && contrast > 0.5 * diff && !curved && v.a.cos() > 0.98
            } else {
                evidence > 1.2 && diff <= 2.4
            };
            // Context alone cannot distinguish two identical vertical
            // stems. Preserve the original initial and offer an alternative.
            if axis == 1 && supported && !present && n >= 4 {
                secondary = Some(alt);
            }
            if axis != 1 && present && supported && n >= 4 {
                display[0] = idx;
                reason = "initial_evidence";
                revised = true;
                break;
            }
            if !present
                && diff <= 3.
                && q.log[q.at[0]][1..]
                    .iter()
                    .filter(|&&u| u > q.log[q.at[0]][idx])
                    .count()
                    <= 2
            {
                secondary = Some(alt);
            }
        }
    }

    let mut frames = q.at.clone();
    let mut segments = ranges;
    let mut centers = cx;
    if !revised {
        if let Some((i, t)) = suffix_space(q, symbols, &centers, cap, base) {
            display.insert(i, symbols.iter().position(|&v| v == ' ').unwrap());
            frames.insert(i, t);
            segments.insert(i, Vec::new());
            centers.insert(i, 4. * t as f32 + 2.);
            revised = true;
            reason = "slanted_space";
        }
    }
    // Recheck a word boundary in an alphabetic run followed by a number.
    // A second space, if present, provides a local scale for word breaks.
    if !revised && sag <= 0.30 * cap / v.scale * 0.1 && n >= 7 && v.a.cos() > 0.94 {
        let digits = seq
            .iter()
            .rev()
            .take_while(|&&k| symbols[k].is_ascii_digit())
            .count();
        let end = n - digits;
        let space = symbols.iter().position(|&u| u == ' ').unwrap();
        let spaced = end > 0 && seq[end - 1] == space;
        let count = end - usize::from(spaced);
        if (2..=4).contains(&digits)
            && count >= 5
            && seq[..count]
                .iter()
                .all(|&k| symbols[k].is_ascii_alphabetic())
            && seq[1..count]
                .iter()
                .all(|&k| symbols[k].is_ascii_lowercase())
        {
            let measure = |a: usize, b: usize| {
                let best = [-0.12, 0.0, 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75]
                    .into_iter()
                    .map(|angle| strip(&q.pts, centers[a], centers[b], base - cap * 0.36, angle))
                    .fold(0., f32::max);
                let t = (q.at[a] + 1..q.at[b])
                    .max_by(|&x, &y| q.log[x][space].total_cmp(&q.log[y][space]));
                (best / cap, t, t.map_or(-100., |i| q.log[i][space]))
            };
            let (last, tail, lp) = measure(count - 1, end);
            let mut choices = Vec::new();
            for j in 2..=count - 2 {
                let (gap, t, p) = measure(j - 1, j);
                let Some(t) = t else {
                    continue;
                };
                if gap < 0.075 || p < -7.0 {
                    continue;
                }
                // Tight handwriting may have a word break much smaller than a
                // printed space. Compare it with actual letter gaps on this line.
                let narrow = p >= -4.5
                    && q.probes.iter().take(3).any(|(a, score)| {
                        a.len() == n + 1
                            && a[j] == space
                            && a[..j] == seq[..j]
                            && a[j + 1..] == seq[j..]
                            && q.probes[0].1 - *score <= 2.5
                    })
                    && {
                        let mut widths = (1..count)
                            .filter(|&k| k != j)
                            .map(|k| measure(k - 1, k).0)
                            .collect::<Vec<_>>();
                        widths.sort_unstable_by(f32::total_cmp);
                        gap >= 1.7 * widths[widths.len() / 2]
                    };
                if gap < 0.18 && !narrow {
                    continue;
                }
                let close = q.probes.iter().any(|(a, score)| {
                    a.len() == n + 1
                        && a[j] == space
                        && a[..j] == seq[..j]
                        && a[j + 1..] == seq[j..]
                        && q.probes[0].1 - *score <= 4.2
                });
                let comparable = (0.77..1.31).contains(&(last / gap));
                let paired = comparable
                    && last >= 0.21
                    && gap >= 0.21
                    && (spaced || (lp >= -3.25 && tail.is_some()));
                if narrow || paired || (close && p >= -5.0 && (last < 0.10 || comparable)) {
                    choices.push((j, t, paired && !spaced));
                }
            }
            if choices.len() == 1 {
                let (j, t, pair) = choices[0];
                let mut add = |i: usize, time: usize| {
                    display.insert(i, space);
                    frames.insert(i, time);
                    segments.insert(i, Vec::new());
                    centers.insert(i, 4. * time as f32 + 2.);
                };
                if pair {
                    if let Some(slot) = tail {
                        add(end, slot);
                    }
                }
                add(j, t);
                revised = true;
                reason = "word_gap";
            }
        }
    }

    // Only alter the separation of a numeric suffix when the two full
    // readings are close and geometry or learned evidence supports a change.
    if !revised && n >= 7 && v.a.cos() > 0.94 {
        let count = seq
            .iter()
            .rev()
            .take_while(|&&i| symbols[i].is_ascii_digit())
            .count();
        let j = n - count;
        if (2..=4).contains(&count) && j >= 5 {
            let space = symbols.iter().position(|&c| c == ' ').unwrap();
            let spaced = seq[j - 1] == space;
            let a = j - 1 - usize::from(spaced);
            if symbols[seq[a]].is_ascii_lowercase()
                && symbols[seq[a - 1]].is_ascii_lowercase()
                && seq[..a - 1].contains(&space)
                && q.at[j] > q.at[a] + 1
            {
                let evidence = support14(3, (q.at[a] + q.at[j]) / 2);
                let mut alt = display.clone();
                if spaced {
                    alt.remove(j - 1);
                } else {
                    alt.insert(j, space);
                }
                let close = q
                    .probes
                    .iter()
                    .take(3)
                    .any(|(s, score)| *s == alt && q.probes[0].1 - score < 1.5);
                // A short break inside a code can look like another word gap.
                // Compare both intervals in the same line, allowing for slant.
                let short_code_gap = spaced
                    && segments[j - 1].is_empty()
                    && count == 2
                    && q.probes
                        .iter()
                        .take(3)
                        .any(|(s, score)| *s == alt && q.probes[0].1 - score <= 4.2)
                    && seq[..a - 1]
                        .iter()
                        .rposition(|&k| k == space)
                        .is_some_and(|i| {
                            if i < 2
                                || !symbols[seq[i - 1]].is_alphabetic()
                                || !seq[i + 1..=a].iter().all(|&k| symbols[k].is_alphabetic())
                            {
                                return false;
                            }
                            let width = |l: usize, r: usize| {
                                [-0.12, 0., 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75]
                                    .into_iter()
                                    .map(|tilt| {
                                        strip(
                                            &q.pts,
                                            centers[l],
                                            centers[r],
                                            base - cap * 0.36,
                                            tilt,
                                        )
                                    })
                                    .fold(0., f32::max)
                                    / cap
                            };
                            let reference = width(i - 1, i + 1);
                            let gap = width(a, j);
                            reference >= 0.21 && gap <= 0.20 && 2. * gap <= reference
                        });
                if short_code_gap
                    || (close
                        && ((spaced && evidence < -0.6 && segments[j - 1].is_empty())
                            || (!spaced && evidence > 0.6)))
                {
                    if spaced {
                        frames.remove(j - 1);
                        segments.remove(j - 1);
                        centers.remove(j - 1);
                    } else {
                        let t = (q.at[a] + 1..q.at[j])
                            .max_by(|&x, &y| q.log[x][space].total_cmp(&q.log[y][space]))
                            .unwrap();
                        frames.insert(j, t);
                        segments.insert(j, Vec::new());
                        centers.insert(j, 4. * t as f32 + 2.);
                    }
                    display = alt;
                    revised = true;
                    reason = if short_code_gap {
                        "relative_spacing"
                    } else {
                        "suffix_evidence"
                    };
                }
            }
        }
    }

    let display_text = display.iter().map(|&i| symbols[i]).collect::<String>();
    let letters:Vec<_>=display.iter().enumerate().map(|(i,&k)|{
        let t=frames[i];let l=&q.log[t];let mut order:Vec<usize>=(1..C).collect();
        order.sort_unstable_by(|&a,&b|l[b].total_cmp(&l[a]));
        let temp=1.55;let denom: f32=order.iter().map(|&u|(l[u]/temp).exp()).sum();
        let prob=|u:usize|(l[u]/temp).exp()/denom.max(1e-25);
        let alternatives:Vec<_>=order.iter().take(3).map(|&u|json!({"char":symbols[u],"confidence":prob(u)})).collect();
        json!({"char":symbols[k],"confidence":prob(k),"top3":alternatives,"stitches":segments[i],"baseline_mm":baseline(centers[i])})
    }).collect();
    let mut guesses = Vec::new();
    if revised {
        // Preserve the old spelling and its original CTC score as an alternative.
        guesses.push(json!({"text":display_text,"log_score":null,"reason":reason}));
    }
    for (s, score) in &q.probes {
        if s.is_empty() || (revised && s == &display) {
            continue;
        }
        guesses.push(
            json!({"text":s.iter().map(|&k|symbols[k]).collect::<String>(),"log_score":score}),
        );
        if guesses.len() == 3 {
            break;
        }
    }
    // Keep an optically plausible I/l spelling for a narrow word-initial stem.
    // Preserve the winner and runner-up and avoid duplicate suggestions.
    if !revised && !curved && v.a.cos() > 0.98 {
        let j = seq
            .iter()
            .rposition(|&k| symbols[k] == ' ')
            .map_or(0, |i| i + 1);
        if n >= j + 3
            && matches!(symbols[seq[j]], 'I' | 'l')
            && seq[j + 1..]
                .iter()
                .all(|&i| symbols[i].is_ascii_lowercase())
        {
            let other = if symbols[seq[j]] == 'l' { 'I' } else { 'l' };
            let k = symbols.iter().position(|&c| c == other).unwrap();
            let row = &q.log[q.at[j]];
            if row[k] + 6.0 >= row[seq[j]] && row[1..].iter().filter(|&&u| u > row[k]).count() < 3 {
                let mut pts = Vec::new();
                for &[a, b] in &segments[j] {
                    pts.extend(points[a..b].iter().map(|p| (p.0 as f32, p.1 as f32)));
                }
                if pts.len() >= 10 {
                    let bb = self_bounds(&pts);
                    let h = bb[3] - bb[1];
                    if h >= 35. && bb[2] - bb[0] <= 0.30 * h {
                        let mut alt = display.clone();
                        alt[j] = k;
                        let text = alt.iter().map(|&i| symbols[i]).collect::<String>();
                        if !guesses.iter().any(|u| u["text"] == text) {
                            guesses.truncate(2);
                            guesses.push(
                                json!({"text":text,"log_score":null,"reason":"ambiguous_stem"}),
                            );
                        }
                    }
                }
            }
        }
    }

    if !revised {
        if let Some(ch) = secondary {
            let text = std::iter::once(ch)
                .chain(display.iter().skip(1).map(|&i| symbols[i]))
                .collect::<String>();
            if !guesses.iter().any(|g| g["text"] == text) {
                guesses.truncate(2);
                guesses.push(json!({"text":text,"log_score":null,"reason":"alternative_initial"}));
            }
        }
    }
    let count = if curved { 16 } else { 1 };
    let curve: Vec<_> = (0..=count)
        .map(|i| baseline(bb[0] + span * i as f32 / count as f32))
        .collect();
    // Pool only over the ink extent. The extra output is independent of
    // character, orientation, alignment and baseline scoring.
    let mut prior = 0.;
    let mut prior_positive = 0usize;
    let mut art = 0.;
    let mut ink_frames = 0usize;
    let mut positive = 0usize;
    for t in 0..steps {
        let x = 4. * t as f32 + 2.;
        if x >= bb[0] + 2. && x <= bb[2] - 2. {
            let score = get(174, t);
            art += score;
            prior += get(176, t);
            prior_positive += usize::from(get(176, t) > 0.);
            positive += usize::from(score > 0.);
            ink_frames += 1;
        }
    }
    let denom = ink_frames.max(1) as f32;
    let case_signal = if !curved && !revised && display.len() >= 4 && v.a.cos() > 0.98 {
        q.at[1..].iter().map(|&t| support14(5, t)).sum::<f32>() / (n - 1) as f32
    } else {
        0.
    };
    let mut mean = 0.;
    let mut low = f32::INFINITY;
    for i in 183..188 {
        let score = (0..steps)
            .filter(|&t| {
                let x = 4. * t as f32 + 2.;
                x >= bb[0] + 2. && x <= bb[2] - 2.
            })
            .map(|t| get(i, t))
            .sum::<f32>()
            / denom;
        low = low.min(score);
        mean += 0.2 * score;
    }
    let mut result = json!({"text":display_text,"row_evidence":[mean,low],"top3":guesses,"height_mm":cap/v.scale*0.1,"baseline":{"kind":if curved{"curved"}else{"straight"},"points_mm":curve},"letters":letters,"quality":q.quality.min(1.0),"diagnostic":[q.trust,q.cover,q.confidence,q.unsupported],"legibility":q.support,"lettering":q.lettering,"prior_art_score":prior/denom,"prior_art_fraction":prior_positive as f32/denom,"art_score":art/denom,"art_fraction":positive as f32/denom,"case_signal":case_signal});
    if display.len() >= 7 {
        let digits = display
            .iter()
            .rev()
            .take_while(|&&i| symbols[i].is_ascii_digit())
            .count();
        let j = display.len() - digits;
        if (2..=4).contains(&digits) && symbols[display[j - 1]].is_ascii_lowercase() {
            let space = symbols.iter().position(|&v| v == ' ').unwrap();
            let score = (frames[j - 1] + 1..frames[j])
                .map(|i| q.log[i][space].exp())
                .fold(0., f32::max);
            result["gap_score"] = json!(score.min(1.));
        }
    }
    result
}
// Rescore alternate spellings using the optical views that already ran.
// The first choice owns the needle ranges. Keep its spelling and any
// explicit ambiguity about a narrow initial or a numeric gap.
// Two wide capitals can have a short interval between their CTC peaks.
// Require optical agreement and independent support from both feature layers.
// This is only a fallback for a full design without an accepted line.
fn confirmed_pair(q: &Prediction, views: &[Prediction]) -> bool {
    if q.word.len() != 2
        || !q.word.bytes().all(|b| b.is_ascii_uppercase())
        || q.word.as_bytes()[0] == q.word.as_bytes()[1]
        || q.at.len() != 2
        || q.quality < 0.80
        || q.trust < 0.65
        || q.unsupported >= 0.10
        || !(0.60..=1.22).contains(&q.cover)
    {
        return false;
    }
    let votes = views
        .iter()
        .filter(|p| p.word == q.word && p.quality >= 0.72 && p.cover >= 0.55 && p.trust >= 0.62)
        .count();
    if votes < 2
        || views
            .iter()
            .any(|p| p.word != q.word && p.quality + 0.03 >= q.quality)
        || (q.cover < 0.71 && (votes < 3 || q.confidence <= 0.90))
    {
        return false;
    }
    let steps = q.log.len();
    let bb = bounds(&q.pts);
    let mut sum = 0.;
    for i in 188..192 {
        let mut total = 0.;
        let mut count = 0usize;
        for t in 0..steps {
            let x = 4. * t as f32 + 2.;
            if x >= bb[0] + 2. && x <= bb[2] - 2. {
                total += q.raw[i * steps + t];
                count += 1;
            }
        }
        let value = total / count.max(1) as f32;
        if value < 0.05 {
            return false;
        }
        sum += value;
    }
    sum >= 1.0
}
fn numbered_phrase(word: &str) -> bool {
    let Some((first, rest)) = word.split_once(' ') else {
        return false;
    };
    let body = rest.trim_end_matches(|c: char| c.is_ascii_digit());
    let mid = body.strip_suffix(' ').unwrap_or(body);
    first.len() >= 2
        && first.bytes().all(|c| c.is_ascii_alphabetic())
        && (1..=5).contains(&mid.len())
        && mid.bytes().all(|c| c.is_ascii_alphabetic())
        && (2..=4).contains(&(rest.len() - body.len()))
}
fn collect_readings(
    primary: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    result: &mut Value,
    chars: &[char],
) {
    if primary.at.len() < 4 || primary.quality > 0.985 {
        return;
    }
    let Some(choices) = result["top3"].as_array_mut() else {
        return;
    };
    if choices.is_empty() || choices[0]["reason"].is_string() {
        return;
    }
    // The optical winner can be longer than the intended initials. Leave
    // the entire original list intact if any spelling is a short code.
    if choices.iter().any(|v| {
        v["text"]
            .as_str()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            <= 3
    }) {
        return;
    }
    let main = choices[0]["text"].as_str().unwrap_or("");
    if !main.chars().all(|u| u.is_alphabetic()) {
        return;
    }
    let mut weights: Vec<(String, f32)> = Vec::new();
    for view in views.iter().chain(trials) {
        if (view.view.a - primary.view.a).cos() < 0.90
            || view.at.len().abs_diff(primary.at.len()) > 1
            || view.quality < 0.87
            || view.quality + 0.055 < primary.quality
            || view.trust < 0.84
            || view.cover < 0.71
            || view.unsupported >= 0.2
        {
            continue;
        }
        let factor = ((view.quality - primary.quality) * 22.)
            .clamp(-2., 1.)
            .exp();
        for (seq, score) in view.probes.iter().take(6) {
            if seq.len().abs_diff(primary.at.len()) > 1
                || !seq.iter().all(|&i| chars[i].is_alphabetic())
            {
                continue;
            }
            let w: String = seq.iter().map(|&i| chars[i]).collect();
            if w == main {
                continue;
            }
            let amount = factor * ((score - view.probes[0].1) * 0.65).exp();
            if let Some(v) = weights.iter_mut().find(|v| v.0 == w) {
                v.1 += amount;
            } else {
                weights.push((w, amount));
            }
        }
    }
    if weights.is_empty() {
        return;
    }
    for (i, v) in choices.iter().enumerate().skip(1) {
        if v["reason"].is_string() {
            continue;
        }
        let name = v["text"].as_str().unwrap_or("");
        let bonus = if i == 1 { 0.85 } else { 0.38 };
        if let Some(x) = weights.iter_mut().find(|q| q.0 == name) {
            x.1 += bonus;
        } else {
            weights.push((name.to_string(), bonus));
        }
    }
    weights.sort_by(|x, y| y.1.total_cmp(&x.1));
    let mut next = vec![choices[0].clone()];
    for i in 1..3 {
        if let Some(v) = choices.get(i).filter(|v| v["reason"].is_string()) {
            next.push(v.clone());
            continue;
        }
        if let Some((word, _)) = weights.iter().find(|(w, _)| {
            !next.iter().any(|v| v["text"] == *w)
                && !choices
                    .iter()
                    .any(|v| v["reason"].is_string() && v["text"] == *w)
        }) {
            if let Some(old) = choices.iter().find(|v| v["text"] == *word) {
                next.push(old.clone());
            } else {
                next.push(json!({"text":word,"log_score":null,"reason":"other_view"}));
            }
        }
    }
    if next.len() >= choices.len() {
        *choices = next;
    }
}
fn self_bounds(v: &[XY]) -> [f32; 4] {
    bounds(v)
}
/// Read ordered (x, y, preceding gap) tuples in 0.1 mm, y down.
/// Gap bits are jump=1, trim=2 and color=4. The first point starts a new path.
pub fn read_needles(
    points: &[(i32, i32, u8)],
    infer: &mut dyn FnMut(&[f32]) -> Result<Vec<f32>, String>,
) -> Result<Value, String> {
    if points.len() > 2_000_000
        || points
            .iter()
            .any(|&(x, y, f)| x.unsigned_abs() > 1_000_000 || y.unsigned_abs() > 1_000_000 || f > 7)
    {
        return Err("Invalid point, gap flag or point count".into());
    }
    let chars: Vec<char> = SYMBOLS.chars().collect();
    if chars.len() != C {
        return Err(format!("wrong alphabet {}", chars.len()));
    }
    let mut lines = vec![];
    let mut unknown = 0f32;
    let mut possible: Option<Value> = None;
    let mut calls = 0;
    for (ids, initial) in regions(&points) {
        if calls >= 14 {
            break;
        }
        let a = initial.unwrap_or_else(|| orient(&points, &ids));
        let mut views = vec![];
        let mut angles = vec![a];
        if a.abs() > 0.039 && (a.abs() < 0.75 || ids.len() <= 2000) {
            angles.push(0.)
        }
        let mut certain_wide = false;
        'scan: for a in angles {
            for turn in [0., PI] {
                for curved in [false, true] {
                    if calls >= 14 {
                        continue;
                    }
                    if let Some((v, pts, pix)) = prepare(
                        &points,
                        &ids,
                        a + turn,
                        curved,
                        None,
                        false,
                        [0., 1., 37., 1.],
                    ) {
                        let raw = infer(&pix)?;
                        calls += 1;
                        if let Some(q) = score(v, pts, raw, &chars) {
                            unknown = unknown.max(q.unsupported);
                            // Budget the extra-wide crops. A near-certain full-width
                            // read needs no alternate orientation or stroke width.
                            certain_wide = pix.len() > 48 * 256
                                && q.quality >= 0.98
                                && q.trust >= 0.98
                                && q.confidence >= 0.97
                                && q.unsupported < 0.05;
                            views.push(q);
                            if certain_wide {
                                break 'scan;
                            }
                        }
                    }
                }
            }
        }
        if calls < 14
            && !certain_wide
            && !views.iter().any(|q| q.quality >= 0.94 && q.trust >= 0.84)
        {
            if let Some((angle, band)) = arc_band(&points, &ids, a) {
                for thin in [false, true] {
                    if calls >= 14 {
                        break;
                    }
                    if let Some((v, pts, pix)) = prepare(
                        &points,
                        &ids,
                        angle,
                        false,
                        Some(band),
                        thin,
                        [0., 1., 37., 1.],
                    ) {
                        calls += 1;
                        if let Some(q) = score(v, pts, infer(&pix)?, &chars) {
                            if q.at.len() >= 4
                                && q.quality >= 0.88
                                && q.trust >= 0.87
                                && q.cover >= 0.73
                                && q.unsupported < 0.15
                            {
                                views.push(q)
                            }
                        }
                    }
                }
            }
        }
        views.sort_by(|x, y| y.quality.total_cmp(&x.quality));
        let retry: Vec<_> = views
            .iter()
            .filter(|q| q.quality > 0.24 && q.view.circle.is_none())
            .take(2)
            .map(|q| q.view)
            .collect();
        if !certain_wide && views.first().map_or(false, |q| q.quality < 0.992) {
            for v in retry {
                if calls >= 14 {
                    break;
                }
                if let Some((v, pts, pix)) =
                    prepare(&points, &ids, v.a, v.k != 0., None, true, [0., 1., 37., 1.])
                {
                    let raw = infer(&pix)?;
                    calls += 1;
                    if let Some(q) = score(v, pts, raw, &chars) {
                        unknown = unknown.max(q.unsupported);
                        views.push(q)
                    }
                }
            }
        }
        let rank = |q: &Prediction| {
            let count = views.iter().filter(|p| p.word == q.word).count().min(4);
            // A short design may also spell a plausible reversed word
            // when turned upside down. Use the order of the needle runs
            // only to break this ambiguity between two good readings.
            let mut order = 0.;
            if (2..=3).contains(&q.at.len())
                && q.quality >= 0.88
                && q.trust >= 0.84
                && q.cover >= 0.71
                && q.unsupported < 0.25
                && q.word.chars().all(|c| c.is_ascii_alphabetic())
            {
                let flip: String = q.word.chars().rev().collect();
                if !q.word.eq_ignore_ascii_case(&flip)
                    && views.iter().any(|p| {
                        p.quality >= 0.88
                            && p.word.eq_ignore_ascii_case(&flip)
                            && (p.view.a - q.view.a).cos() < -0.9
                    })
                {
                    let n = (q.pts.len() / 4).max(1);
                    let left = q.pts[..n].iter().map(|p| p.0).sum::<f32>();
                    let right = q.pts[q.pts.len() - n..].iter().map(|p| p.0).sum::<f32>();
                    let bb = self_bounds(&q.pts);
                    if right - left > 0.32 * (bb[2] - bb[0]) * n as f32 {
                        order = 0.031;
                    }
                }
            }
            q.quality
                + order
                + 0.011 * (count as f32)
                + 0.09 * (q.cover.min(1.) - 1.)
                + 0.003 * q.at.len().min(11) as f32
        };
        if let Some(q) = views.iter().max_by(|x, y| rank(x).total_cmp(&rank(y))) {
            let letters = q.word.chars().filter(|x| x.is_alphanumeric()).count();
            let trimmed = q.word.trim() == q.word;
            let needed = 0.88;
            // A single alphanumeric can be a whole tag when paired with a hash.
            let tag = q.at.len() == 2 && letters == 1 && q.word.contains('#');
            if (letters >= 2 || tag)
                && trimmed
                && q.quality >= needed
                && q.cover >= 0.71
                && q.trust >= 0.84
                && q.unsupported < 0.25
                && letters * 2 >= q.at.len()
            {
                // Look for a better optical reading only after the original passes the
                // normal checks. Preserve number boundaries, the spelling of short codes,
                // and any corrections already supported by measured letter geometry.
                let mut result = line(q, &ids, &points, &chars);
                let alphabetic = |w: &str| w.chars().all(|c| c.is_alphabetic() || c == ' ');
                let distinct = q.word.chars().any(|c| Some(c) != q.word.chars().next());
                let mut trials = Vec::new();
                if q.at.len() >= 4
                    && q.quality < 0.975
                    && distinct
                    && (result["top3"][0]["reason"].is_null()
                        || result["top3"][0]["reason"] == "initial_evidence")
                    && result["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                    && result["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                {
                    for opt in [[0., 1., 32., 1.], [0., 0.82, 37., 1.], [0.38, 1., 37., 1.]] {
                        if calls >= 14 {
                            break;
                        }
                        if let Some((v, pts, pix)) = prepare(
                            &points,
                            &ids,
                            q.view.a,
                            q.view.k != 0.,
                            q.view.circle,
                            true,
                            opt,
                        ) {
                            calls += 1;
                            if let Some(p) = score(v, pts, infer(&pix)?, &chars) {
                                let n = p.at.len();
                                if n >= 4
                                    && n.abs_diff(q.at.len()) <= 1
                                    && p.quality >= needed
                                    && p.word.chars().filter(|c| c.is_alphanumeric()).count() * 2
                                        >= n
                                    && p.word.trim() == p.word
                                    && p.trust >= 0.84
                                    && p.cover >= 0.71
                                    && p.unsupported < 0.25
                                {
                                    trials.push(p)
                                }
                            }
                        }
                    }
                    // A close runner-up in multiple views can support the same reading
                    // as a top prediction elsewhere. Compare within each beam first.
                    let vote = |p: &Prediction| {
                        let mut weight = 0.;
                        for view in std::iter::once(q).chain(trials.iter()) {
                            if let Some((_, value)) = view
                                .probes
                                .iter()
                                .take(5)
                                .find(|(s, _)| *s == p.probes[0].0)
                            {
                                weight += ((value - view.probes[0].1) * 0.65).exp();
                            }
                        }
                        p.quality + 0.011 * weight
                    };
                    if let Some(p) = trials.iter().max_by(|x, y| vote(x).total_cmp(&vote(y))) {
                        let old = &q.word;
                        let new = &p.word;
                        let exchanged = (old.starts_with('I') && new.starts_with('l'))
                            || (old.starts_with('l') && new.starts_with('I'));
                        // Avoid turning a regular token into unexpected mixed case. Do
                        // not drop a visible character without support from two views.
                        let regular = |w: &str| {
                            w.split_whitespace().all(|part| {
                                let mut letters = part.chars().filter(|c| c.is_alphabetic());
                                let _ = letters.next();
                                letters.clone().all(char::is_lowercase)
                                    || letters.all(char::is_uppercase)
                            })
                        };
                        let retained = p.at.len() >= q.at.len()
                            || trials.iter().filter(|t| t.word == *new).count() >= 2;
                        let upper_clean = !old.chars().all(char::is_uppercase)
                            || new.chars().all(char::is_uppercase);
                        let stable = retained && upper_clean && (!regular(old) || regular(new));
                        // Initial evidence applies to one letter. A stronger view
                        // with the same initial can still correct the rest of the word.
                        let agrees = result["top3"][0]["reason"] != "initial_evidence"
                            || result["text"].as_str().and_then(|s| s.chars().next())
                                == new.chars().next();
                        if stable
                            && agrees
                            && new != old
                            && !exchanged
                            && vote(p) > vote(q) + 0.008
                            && (!alphabetic(old) || alphabetic(new))
                            && old.split_whitespace().count() == new.split_whitespace().count()
                            && old
                                .chars()
                                .filter(char::is_ascii_digit)
                                .eq(new.chars().filter(char::is_ascii_digit))
                        {
                            let mut alt = line(p, &ids, &points, &chars);
                            if alt["text"] != result["text"]
                                && alt["top3"][0]["reason"].is_null()
                                && alt["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                                && alt["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                            {
                                if let Some(items) = alt["top3"].as_array_mut() {
                                    if !items.iter().any(|it| it["text"] == result["text"]) {
                                        items.truncate(2);
                                        items.push(json!({"text":result["text"],"log_score":null,"reason":"original_view"}));
                                    }
                                }
                                alt["method"] = json!("stroke_view");
                                result = alt;
                            }
                        }
                    }
                }
                // A small connected word between two gaps can be read as a single
                // letter attached to the numeric suffix. Look for independent views
                // that preserve the first word and the entire number.
                if result["text"] == q.word
                    && q.word.ends_with(|c: char| c.is_ascii_digit())
                    && q.view.a.cos() > 0.94
                    && q.at.len() >= 6
                {
                    let n = q.at.len();
                    let seq = &q.probes[0].0;
                    let digits = q
                        .word
                        .chars()
                        .rev()
                        .take_while(|v| v.is_ascii_digit())
                        .count();
                    let h = n.saturating_sub(digits);
                    if (2..=4).contains(&digits)
                        && h >= 4
                        && chars[seq[h - 2]] == ' '
                        && chars[seq[h - 1]].is_ascii_alphabetic()
                        && seq[..h - 2].iter().all(|&i| chars[i].is_ascii_alphabetic())
                    {
                        let first: String = seq[..h - 2].iter().map(|&k| chars[k]).collect();
                        let tail: String = seq[h..].iter().map(|&k| chars[k]).collect();
                        let cap = median(
                            q.at.iter()
                                .map(|&j| q.raw[(C + 3) * q.log.len() + j].clamp(0.16, 1.25) * 48.)
                                .collect(),
                        );
                        let gap = |left: usize, right: usize| {
                            let a = q.at[left] as f32 * 4. + 2.;
                            let b = q.at[right] as f32 * 4. + 2.;
                            [0., 0.15, 0.30, 0.45, 0.60, 0.75]
                                .into_iter()
                                .map(|angle| strip(&q.pts, a, b, 24., angle))
                                .fold(0., f32::max)
                                / cap
                        };
                        let a = gap(h - 3, h - 1);
                        let b = gap(h - 1, h);
                        if b >= 0.22 && a >= 0.18 && (0.63..1.50).contains(&(b / a)) {
                            let mut options: Vec<_> = views
                                .iter()
                                .filter(|p| {
                                    if p.quality < 0.90
                                        || p.trust < 0.86
                                        || p.unsupported >= 0.15
                                        || p.cover < 0.75
                                    {
                                        return false;
                                    }
                                    let mut tokens = p.word.split(' ');
                                    tokens.next() == Some(first.as_str())
                                        && tokens.next().is_some_and(|x| {
                                            x.len() == 2
                                                && x.chars().all(|c| c.is_ascii_lowercase())
                                        })
                                        && tokens.next() == Some(tail.as_str())
                                        && tokens.next().is_none()
                                })
                                .collect();
                            if options.len() >= 2 {
                                options.sort_by(|a, b| b.quality.total_cmp(&a.quality));
                                let mut selected = line(options[0], &ids, &points, &chars);
                                if selected["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                                    && selected["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                                {
                                    let mut choices = vec![
                                        selected["top3"][0].clone(),
                                        result["top3"][0].clone(),
                                    ];
                                    for item in &options[1..] {
                                        if choices.len() < 3
                                            && !choices.iter().any(|v| v["text"] == item.word)
                                        {
                                            choices.push(json!({"text":item.word,"log_score":null,"reason":"gap_view"}));
                                        }
                                    }
                                    if choices.len() < 3
                                        && selected["top3"][1]["text"].is_string()
                                        && !choices
                                            .iter()
                                            .any(|v| v["text"] == selected["top3"][1]["text"])
                                    {
                                        choices.push(selected["top3"][1].clone());
                                    }
                                    selected["top3"] = json!(choices);
                                    selected["method"] = json!("numeric_gap_view");
                                    selected["review"] = json!(true);
                                    result = selected;
                                }
                            }
                        }
                    }
                }

                // A connected letter may be missing from the preferred reading.
                // Two stroke thicknesses must independently recover the same interior
                // letter, already present in a high-ranking spelling of the same word.
                if calls + 2 <= 14 && result["top3"][0]["reason"].is_null() {
                    let old = result["text"].as_str().unwrap_or("");
                    let base = result["quality"].as_f64().unwrap_or(1.) as f32;
                    if old.len() >= 4
                        && old.bytes().all(|u| u.is_ascii_alphabetic())
                        && base < 0.985
                        && result["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                        && result["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                    {
                        let insertion = |w: &str| {
                            w.len() == old.len() + 1
                                && w.bytes().all(|u| u.is_ascii_alphabetic())
                                && (1..old.len())
                                    .any(|i| w[..i] == old[..i] && w[i + 1..] == old[i..])
                                && (w[1..].bytes().all(|u| u.is_ascii_lowercase())
                                    || w.bytes().all(|u| u.is_ascii_uppercase()))
                        };
                        let choices: Vec<_> = result["top3"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .skip(1)
                            .filter(|o| {
                                o["log_score"]
                                    .as_f64()
                                    .zip(result["top3"][0]["log_score"].as_f64())
                                    .is_some_and(|(alt, top)| alt + 2.5 >= top)
                            })
                            .filter_map(|o| o["text"].as_str())
                            .filter(|w| insertion(w))
                            .collect();
                        if !choices.is_empty() {
                            let mut verified = Vec::new();
                            for fine in [false, true] {
                                let pix = woven(&points, &ids, q, fine);
                                calls += 1;
                                let Some(p) = score(q.view, q.pts.clone(), infer(&pix)?, &chars)
                                else {
                                    break;
                                };
                                if !choices.contains(&p.word.as_str())
                                    || p.quality < 0.88
                                    || p.trust < 0.84
                                    || p.cover < 0.71
                                    || p.unsupported >= 0.25
                                {
                                    break;
                                }
                                let candidate = line(&p, &ids, &points, &chars);
                                if candidate["text"] != p.word
                                    || candidate["art_fraction"].as_f64().unwrap_or(1.) >= 0.80
                                    || candidate["prior_art_fraction"].as_f64().unwrap_or(1.)
                                        >= 0.80
                                {
                                    break;
                                }
                                verified.push((p.quality, candidate));
                            }
                            if verified.len() == 2 && verified[0].1["text"] == verified[1].1["text"]
                            {
                                let (quality, mut candidate) = verified
                                    .into_iter()
                                    .max_by(|a, b| a.0.total_cmp(&b.0))
                                    .unwrap();
                                if quality >= base {
                                    if let Some(xs) = candidate["top3"].as_array_mut() {
                                        if !xs.iter().any(|x| x["text"] == result["text"]) {
                                            xs.truncate(2);
                                            xs.push(json!({"text":result["text"],"log_score":null,"reason":"original_view"}));
                                        }
                                    }
                                    candidate["method"] = json!("interior_letter");
                                    result = candidate;
                                }
                            }
                        }
                    }
                }

                collect_readings(q, &views, &trials, &mut result, &chars);
                // For an uncertain phrase ending in numbers, check the ink again at
                // two scales, a slightly wider sampling and a modest slant. Require
                // two independent views to read the same full line. Take geometry and
                // stitch spans from the winning view rather than patching characters.
                if calls + 2 <= 14
                    && ids.len() == points.len()
                    && q.view.a.abs() < 0.35
                    && q.view.circle.is_none()
                    && q.quality < 0.99
                    && q.at.len() >= 6
                    && q.word.contains(' ')
                    && q.word.chars().rev().take(4).any(|c| c.is_ascii_digit())
                    && result["text"] == q.word
                    && result["top3"][0]["reason"].is_null()
                {
                    let mut checked = Vec::new();
                    for (thin, opt) in [
                        (false, [0., 1.16, 37., 1.]),
                        (true, [0., 1., 41., 1.]),
                        (false, [0., 1., 32., 1.]),
                        (true, [0.2, 1.1, 37., 1.]),
                    ] {
                        if calls >= 14 {
                            break;
                        }
                        if let Some((v, pts, pix)) =
                            prepare(&points, &ids, q.view.a, q.view.k != 0., None, thin, opt)
                        {
                            calls += 1;
                            if let Some(p) = score(v, pts, infer(&pix)?, &chars) {
                                if p.quality >= 0.88
                                    && p.cover >= 0.71
                                    && p.trust >= 0.84
                                    && p.unsupported < 0.25
                                    && (p.word == q.word || numbered_phrase(&p.word))
                                    && p.at.len().abs_diff(q.at.len()) <= 2
                                {
                                    let candidate = line(&p, &ids, &points, &chars);
                                    if candidate["text"] == p.word
                                        && candidate["art_fraction"].as_f64().unwrap_or(1.) < 0.8
                                        && candidate["prior_art_fraction"].as_f64().unwrap_or(1.)
                                            < 0.8
                                    {
                                        checked.push((p.word, p.quality, candidate));
                                    }
                                }
                            }
                        }
                    }
                    let votes = |word: &str| checked.iter().filter(|(w, _, _)| w == word).count();
                    let support = votes(&q.word);
                    let rank = |word: &str, quality: f32| quality + 0.006 * votes(word) as f32;
                    if let Some((_, _, alt)) = checked
                        .iter()
                        .filter(|(w, val, _)| {
                            let n = votes(w);
                            w != &q.word
                                && n >= 2
                                && n > support
                                && rank(w, *val) > q.quality + 0.022 + 0.006 * support as f32
                                && (n >= 3
                                    || w.split_whitespace().next()
                                        == q.word.split_whitespace().next()
                                    || support == 0)
                        })
                        .max_by(|a, b| rank(&a.0, a.1).total_cmp(&rank(&b.0, b.1)))
                    {
                        let mut chosen = alt.clone();
                        if let Some(items) = chosen["top3"].as_array_mut() {
                            items.retain(|v| v["text"] != result["text"]);
                            items.insert(1,json!({"text":result["text"],"log_score":null,"reason":"original_view"}));
                            items.truncate(3);
                        }
                        chosen["method"] = json!("numbered_phrase");
                        chosen["review"] = json!(true);
                        result = chosen;
                    }
                }
                // Compare the initial with the rest of the word in matching
                // projections. Different spellings supply no case evidence.
                if q.at.len() >= 4
                    && q.word.starts_with(['I', 'l'])
                    && result["text"] == q.word
                    && q.word.is_ascii()
                    && q.word.bytes().skip(1).all(|c| c.is_ascii_lowercase())
                    && q.view.a.abs() < 0.20
                {
                    let first = q.at[0];
                    let id = |ch| chars.iter().position(|&u| u == ch).unwrap();
                    let margin = q.log[first][id('I')] - q.log[first][id('l')];
                    let mut context = 0.;
                    let mut count = 0;
                    for v in std::iter::once(q).chain(views.iter()).chain(trials.iter()) {
                        if v.view.a.abs() >= 0.20
                            || !v.word.starts_with(['I', 'l'])
                            || v.word[1..] != q.word[1..]
                            || v.at.len() < 2
                        {
                            continue;
                        }
                        let n = v.log.len();
                        let r = &v.raw[181 * n..];
                        let signal = |i: usize| {
                            0.25 * (r[i.saturating_sub(1)] + 2. * r[i] + r[(i + 1).min(n - 1)])
                        };
                        let tail = v.at[1..].iter().map(|&j| signal(j)).sum::<f32>()
                            / (v.at.len() - 1) as f32;
                        context += signal(v.at[0]) - 0.98 * tail;
                        count += 1;
                    }
                    if count > 0 {
                        result["stem_evidence"] = json!([margin, context / count as f32]);
                    }
                }

                // Use corroborating case evidence only from views that agree on every letter.
                if q.at.len() >= 4
                    && q.view.a.cos() > 0.98
                    && result["case_signal"].as_f64() != Some(0.)
                {
                    let mut high = result["case_signal"].as_f64().unwrap_or(0.) as f32;
                    for view in views.iter().chain(trials.iter()) {
                        if view.view.a.cos() < 0.98
                            || view.at.len() != q.at.len()
                            || !view.word.eq_ignore_ascii_case(&q.word)
                        {
                            continue;
                        }
                        let steps = view.log.len();
                        let v = &view.raw[182 * steps..];
                        let score = view.at[1..]
                            .iter()
                            .map(|&t| {
                                (v[t.saturating_sub(1)] + 2. * v[t] + v[(t + 1).min(steps - 1)])
                                    * 0.25
                            })
                            .sum::<f32>()
                            / (view.at.len() - 1) as f32;
                        high = high.max(score);
                    }
                    result["case_signal"] = json!(high);
                }

                if ids.len() == points.len() {
                    let _ = contextual_choice(&mut result, q, &views, &trials, &chars);
                }

                if ids.len() == points.len() && script_support(q) {
                    if ids.len() == points.len()
                        && result["text"] == q.word
                        && result["top3"][0]["reason"].is_null()
                    {
                        if let Some(vote) = initial_vote(q, &views, &trials, &chars) {
                            result["initial_vote"] = json!(vote);
                        }
                    }

                    if ids.len() == points.len() {
                        compare_word(
                            q,
                            &views,
                            &trials,
                            &mut result,
                            &ids,
                            &points,
                            &chars,
                            &mut calls,
                            infer,
                        )?;
                        refine_strokes(q, &mut result, &ids, &points, &chars, &mut calls, infer)?;
                    }
                }
                if ids.len() == points.len() {
                    if let Some(pair) = stem_proposal(q, &views, &trials, &result, points, &chars) {
                        result["stem_proposal"] = pair;
                    }
                }
                lines.push(result)
            } else if ids.len() == points.len()
                && unknown <= 0.50
                && (0.78..0.88).contains(&q.quality)
                && q.trust >= 0.80
                && q.unsupported < 0.17
                && q.support >= 0.
                && q.at.len() >= 3
                && q.word.chars().filter(|c| c.is_alphabetic()).count() >= 3
            {
                // An additional view may rescue a weak full-line word. Store the
                // alternative until the ordinary layout checks have finished.
                let mut attempts = Vec::new();
                for opt in [
                    [0., 1., 32., 1.],
                    [0., 0.82, 37., 1.],
                    [0.38, 1., 37., 1.],
                    [0., 1., 41., 1.],
                ] {
                    if calls >= 14 {
                        break;
                    }
                    if let Some((view, pts, pix)) = prepare(
                        &points,
                        &ids,
                        q.view.a,
                        q.view.k != 0.,
                        q.view.circle,
                        true,
                        opt,
                    ) {
                        calls += 1;
                        if let Some(p) = score(view, pts, infer(&pix)?, &chars) {
                            if p.quality >= 0.87
                                && p.trust >= 0.86
                                && p.cover >= 0.74
                                && p.unsupported < 0.15
                                && p.support >= -0.25
                                && p.at.len() >= 3
                                && p.at.len().abs_diff(q.at.len()) <= 1
                                && p.word.chars().all(|c| c.is_alphabetic())
                            {
                                let mut letters: Vec<_> = p.word.to_lowercase().chars().collect();
                                letters.sort_unstable();
                                letters.dedup();
                                if letters.len() >= 3 {
                                    attempts.push(p);
                                }
                            }
                        }
                    }
                }
                let allowed = |p: &&Prediction| {
                    let confirmations = attempts.iter().filter(|t| t.word == p.word).count()
                        + usize::from(q.word == p.word);
                    p.trust >= 0.90
                        && p.quality >= 0.90
                        && (confirmations >= 2
                            || (p.quality >= 0.965 && p.support > 0.50 && p.at.len() >= 4))
                };
                if let Some(p) = attempts
                    .iter()
                    .filter(allowed)
                    .max_by(|x, y| x.quality.total_cmp(&y.quality))
                {
                    let mut candidate = line(p, &ids, &points, &chars);
                    if candidate["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                        && candidate["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                    {
                        candidate["review"] = json!(true);
                        candidate["method"] = json!("confirmed_view");
                        possible = Some(candidate);
                    }
                }
            }
            // High agreement on a short monogram can compensate for a
            // narrowly missed quality or coverage check on the main view.
            if possible.is_none()
                && lines.is_empty()
                && ids.len() == points.len()
                && (2..=4).contains(&q.at.len())
                && q.quality >= 0.82
                && q.support > 0.4
                && q.lettering >= 3.9
                && q.trust >= 0.93
                && q.cover >= 0.62
                && q.unsupported < 0.12
                && q.word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                && q.word.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 2
                && q.word.chars().any(|c| Some(c) != q.word.chars().next())
                && views
                    .iter()
                    .filter(|p| p.word == q.word && p.quality >= 0.75 && p.lettering > 1.)
                    .count()
                    >= 3
            {
                let mut candidate = line(q, &ids, &points, &chars);
                if candidate["art_fraction"].as_f64().unwrap_or(1.) < 0.70
                    && candidate["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.70
                {
                    candidate["review"] = json!(true);
                    candidate["method"] = json!("initials_agreement");
                    possible = Some(candidate);
                }
            } else if possible.is_none()
                && lines.is_empty()
                && ids.len() == points.len()
                && confirmed_pair(q, &views)
            {
                let mut candidate = line(q, &ids, points, &chars);
                if candidate["text"] == q.word
                    && candidate["row_evidence"][0].as_f64().unwrap_or(1.) < 0.20
                    && candidate["art_fraction"].as_f64().unwrap_or(1.) < 0.80
                    && candidate["prior_art_fraction"].as_f64().unwrap_or(1.) < 0.80
                {
                    candidate["review"] = json!(true);
                    candidate["method"] = json!("confirmed_pair");
                    possible = Some(candidate);
                }
            }
        }
    }
    let status = if !lines.is_empty() {
        "text"
    } else if unknown > 0.50 {
        "unsupported"
    } else {
        "not text"
    };
    Ok(
        json!({"status":status,"lines":lines,"unsupported_score":unknown,"needles":points.len(),"crops":calls,"pending_line":possible}),
    )
}

#[cfg(test)]
mod beam_tests {
    use super::*;
    use std::collections::BTreeMap;
    fn reference(log: &[[f32; C]]) -> Vec<(Vec<usize>, f32)> {
        const LOW: f32 = -1e10;
        let mut active = vec![(vec![], 0., LOW, 0.)];
        for row in log {
            let mut options: Vec<usize> = (1..C).collect();
            options.select_nth_unstable_by(6, |&i, &j| row[j].total_cmp(&row[i]));
            let mut next = BTreeMap::<Vec<usize>, (f32, f32)>::new();
            for (pre, blank, last, full) in active {
                let slot = next.entry(pre.clone()).or_insert((LOW, LOW));
                slot.0 = addlog(slot.0, full + row[0]);
                if let Some(&k) = pre.last() {
                    slot.1 = addlog(slot.1, last + row[k]);
                }
                for &k in &options[..6] {
                    let mut q = Vec::with_capacity(pre.len() + 1);
                    q.extend_from_slice(&pre);
                    q.push(k);
                    let prob = if pre.last() == Some(&k) { blank } else { full };
                    let acc = next.entry(q).or_insert((LOW, LOW));
                    acc.1 = addlog(acc.1, prob + row[k]);
                }
            }
            active = next
                .into_iter()
                .map(|(p, (a, b))| (p, a, b, addlog(a, b)))
                .collect();
            active.sort_by(|a, b| b.3.total_cmp(&a.3));
            active.truncate(9);
        }
        active
            .into_iter()
            .map(|(p, _, _, score)| (p, score))
            .collect()
    }

    #[test]
    fn preserves_prefix_scores() {
        let mut rng = 384932u32;
        for i in 0..20 {
            let scores: Vec<_> = (0..(1 + 7 * i))
                .map(|_| {
                    std::array::from_fn(|j| {
                        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                        if i % 5 == 0 {
                            -((rng % 6) as f32)
                        } else if j > 7 {
                            -25.
                        } else {
                            -((rng >> 8) as f32) / 2300400.
                        }
                    })
                })
                .collect();
            assert_eq!(beam(&scores), reference(&scores));
        }
    }
}
// Reconsider only a complete alphabetic line. Every alternative must have
// occurred in a CTC beam and every changed letter must be optically plausible.
// The transition prior and the nineteen coefficients live in the ONNX file.
fn contextual_choice(
    line: &mut Value,
    primary: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    chars: &[char],
) -> Option<()> {
    let old = line["text"].as_str()?;
    if !(4..=14).contains(&old.len())
        || !old.bytes().all(|c| c.is_ascii_alphabetic())
        || line["quality"].as_f64()? > 0.993
        || line["top3"][0]["reason"].is_string()
    {
        return None;
    }
    let letters = line["letters"].as_array()?;
    if letters.len() != old.len()
        || letters
            .iter()
            .all(|v| v["confidence"].as_f64().unwrap_or(1.) >= 0.96)
    {
        return None;
    }
    let raw = &primary.raw[259 * primary.log.len()..];
    let mut candidates = vec![old.to_string()];
    let mut ballots = Vec::new();
    let mut best = 0f32;
    for view in views.iter().chain(trials) {
        if (view.view.a - primary.view.a).cos() <= 0.9
            || view.quality < 0.72
            || view.trust < 0.70
            || view.unsupported >= 0.30
        {
            continue;
        }
        best = best.max(view.quality);
        let mut scores = Vec::new();
        for (seq, score) in &view.probes {
            if seq.len() != old.len() {
                continue;
            }
            let delta = score - view.probes[0].1;
            let name: String = seq.iter().map(|&k| chars[k]).collect();
            if delta >= -6.
                && name.bytes().all(|v| v.is_ascii_alphabetic())
                && !candidates.contains(&name)
                && !matches!(
                    (old.as_bytes()[0], name.as_bytes()[0]),
                    (b'I', b'l') | (b'l', b'I')
                )
                && name
                    .bytes()
                    .zip(old.bytes())
                    .filter(|(a, b)| a != b)
                    .count()
                    <= 2
            {
                candidates.push(name.clone());
            }
            scores.push((name, delta));
        }
        ballots.push((view, scores));
    }
    if candidates.len() < 2 {
        return None;
    }
    let evaluate = |w: &str| -> Option<f32> {
        let mut x = [0f32; 19];
        x[0] = if w == old { 1. } else { 0. };
        x[2] = 4.;
        let mut prev = 26;
        for next in w
            .bytes()
            .map(|b| (b.to_ascii_lowercase() - b'a') as usize)
            .chain(std::iter::once(26))
        {
            let k = prev * 27 + next;
            let code = ((raw[k / 2] as u8 >> (4 * (k % 2))) & 15) as f32;
            let log = (code - 8.) / 2.4;
            x[1] += log;
            x[2] = x[2].min(log);
            prev = next;
        }
        if !w.bytes().skip(1).all(|c| c.is_ascii_lowercase())
            && !w.bytes().all(|c| c.is_ascii_uppercase())
        {
            x[3] = 1.
        }
        if w.bytes().all(|c| c.is_ascii_uppercase()) {
            x[4] = 1.
        }
        if w.as_bytes()[0].is_ascii_uppercase() {
            x[5] = 1.
        }
        for (i, (a, b)) in old.bytes().zip(w.bytes()).enumerate() {
            if a == b {
                continue;
            }
            let token = &letters[i];
            let alt = token["top3"]
                .as_array()?
                .iter()
                .find(|t| t["char"].as_str() == Some(&w[i..i + 1]))?;
            let conf = alt["confidence"].as_f64()? + 0.0001;
            x[6] += (conf / (token["confidence"].as_f64()? + 0.0001))
                .ln()
                .clamp(-7., 3.) as f32;
            x[15] += 1.;
            if i == 0 {
                x[16] += 1.
            }
            if a.eq_ignore_ascii_case(&b) {
                x[17] += 1.
            }
            if matches!((a, b), (b'I', b'J') | (b'F', b'H') | (b'K', b'H')) {
                x[18] += 1.
            }
        }
        x[7..11].fill(-7.);
        for (v, scores) in &ballots {
            let entry = scores.iter().find(|(word, _)| word == w);
            let d = entry.map_or(-8., |(_, value)| *value);
            let delta = (v.quality - best) * 20.;
            x[7] = x[7].max(d);
            x[8] = x[8].max(d + delta);
            if v.word == w {
                x[9] = x[9].max(delta);
                x[13] += 1.;
            }
            x[10] = x[10].max(d + 10. * (v.trust - 1.));
            x[11] += d.max(-6.) / (ballots.len() as f32);
            x[12] += (delta + 0.65 * d).exp();
            if entry.is_some() {
                x[14] += 1.;
            }
        }
        Some(
            x.iter()
                .zip(&raw[365..384])
                .map(|(a, b)| a * (*b as u8 as i8) as f32 / 32.)
                .sum(),
        )
    };
    let mut high = evaluate(old)? + 0.75;
    let mut winner = None;
    for w in candidates.iter().skip(1) {
        if let Some(value) = evaluate(w) {
            if value > high {
                high = value;
                winner = Some(w.clone());
            }
        }
    }
    let chosen = winner?;
    // Preserve the optical winner, even when the alternative differs
    // only in case. A spelling prior can favor familiar names.
    let opts = line["top3"].as_array_mut()?;
    if let Some(k) = opts.iter().position(|v| v["text"] == chosen) {
        if k > 1 {
            opts.swap(1, k);
        }
    } else if opts.len() >= 2 && opts.last().is_some_and(|z| z["reason"].is_null()) {
        opts.insert(
            1,
            json!({"text":chosen,"reason":"context_alternative","log_score":null}),
        );
        opts.truncate(3);
    }
    Some(())
}

// Compare the initial with a smoothed estimate of the other letters on
// the same line. The optical views must agree on the entire suffix.
fn initial_vote(
    q: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    chars: &[char],
) -> Option<(String, String)> {
    let word = &q.word;
    if !(4..=15).contains(&word.len())
        || !word.is_ascii()
        || !word.bytes().skip(1).all(|c| c.is_ascii_lowercase())
    {
        return None;
    }
    let from = word.chars().next()?;
    let to = match from {
        'l' => 'I',
        'I' => 'J',
        'F' | 'K' => 'H',
        _ => return None,
    };
    let idx = |ch| chars.iter().position(|&x| x == ch);
    let old = idx(from)?;
    let new = idx(to)?;
    let head = "IlJHFK";
    let a = head.find(from)?;
    let b = head.find(to)?;
    let compatible = |p: &&Prediction| {
        p.at.len() == q.at.len()
            && p.quality > 0.70
            && p.trust > 0.68
            && p.unsupported < 0.18
            && (p.view.a - q.view.a).cos() > 0.90
            && p.word.is_ascii()
            && p.word.len() >= 4
            && p.word[1..] == word[1..]
    };
    let pool = || views.iter().chain(trials.iter()).filter(compatible);
    let best = pool().map(|p| p.quality).reduce(f32::max)?;
    let mut count = 0;
    let mut votes = 0;
    let mut sum = 0.;
    let mut original = 0.;
    for p in pool().filter(|p| p.quality >= best - 0.065) {
        let steps = p.log.len();
        let val = |i: usize, j: usize| {
            let t = p.at[j];
            let x = &p.raw[(192 + i) * steps..];
            (x[t.saturating_sub(1)] + 2. * x[t] + x[(t + 1).min(steps - 1)]) * 0.25
        };
        let score = |k: usize| {
            val(k, 0)
                + (1..p.at.len()).map(|j| val(k + 6, j)).sum::<f32>() / (p.at.len() - 1) as f32
        };
        sum += score(b) - score(a);
        original += p.log[p.at[0]][new] - p.log[p.at[0]][old];
        if p.word.starts_with(to) {
            votes += 1;
        }
        count += 1;
    }
    let needed = if from == 'l' { 0.05 } else { 0.8 };
    if count < 2 || votes == 0 || original <= -0.95 * count as f32 || sum <= needed * count as f32 {
        return None;
    }
    Some((word.clone(), format!("{to}{}", &word[1..])))
}

// Score all paths collapsing to the specified character sequence.
fn sequence_evidence(log: &[[f32; C]], seq: &[usize]) -> f32 {
    const LOW: f32 = -1e10;
    let mut state = [LOW; 33];
    state[0] = 0.;
    for row in log {
        for j in (1..=seq.len() * 2).rev() {
            let mut a = addlog(state[j], state[j - 1]);
            let symbol = if j % 2 == 0 {
                0
            } else {
                let ch = seq[j / 2];
                if j > 1 && ch != seq[j / 2 - 1] {
                    a = addlog(a, state[j - 2]);
                }
                ch
            };
            state[j] = a + row[symbol];
        }
        state[0] += row[0];
    }
    let n = 2 * seq.len();
    addlog(state[n], state[n - 1])
}
fn simple_word(w: &str) -> bool {
    (4..=15).contains(&w.len())
        && w.is_ascii()
        && w.as_bytes()[0].is_ascii_alphabetic()
        && w[1..].bytes().all(|b| b.is_ascii_lowercase())
}
fn near_spelling(old: &str, new: &str) -> bool {
    if !simple_word(new) || new.len().abs_diff(old.len()) > 1 {
        return false;
    }
    if new.len() == old.len() {
        return old.bytes().zip(new.bytes()).filter(|(a, b)| a != b).count() <= 2;
    }
    let (a, b) = if old.len() < new.len() {
        (old, new)
    } else {
        (new, old)
    };
    let i = a.bytes().zip(b.bytes()).take_while(|(p, q)| p == q).count();
    a[i..] == b[i + 1..]
}

// Reconsider a word only when a second rendering already supports one
// of the listed alternatives. The tall crop casts a deciding vote.
fn compare_word(
    primary: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    line0: &mut Value,
    ids: &[usize],
    points: &[P],
    chars: &[char],
    calls: &mut usize,
    infer: &mut dyn FnMut(&[f32]) -> Result<Vec<f32>, String>,
) -> Result<(), String> {
    let main = line0["text"].as_str().unwrap_or("");
    if *calls >= 14
        || !simple_word(main)
        || line0["top3"][0]["reason"].is_string()
        || primary.view.circle.is_some()
        || primary.quality >= 0.975
        || line0["quality"].as_f64().unwrap_or(1.) >= 0.975
        || line0["art_fraction"].as_f64().unwrap_or(1.) >= 0.80
        || line0["prior_art_fraction"].as_f64().unwrap_or(1.) >= 0.80
        || line0["initial_vote"].is_array()
    {
        return Ok(());
    }
    let Some(options) = line0["top3"].as_array() else {
        return Ok(());
    };
    let listed = |word: &str| options.iter().any(|v| v["text"] == word);
    let eligible = |p: &Prediction| {
        (p.view.a - primary.view.a).cos() >= 0.92
            && p.quality >= 0.78
            && p.trust >= 0.72
            && p.cover >= 0.60
            && p.unsupported < 0.23
    };
    let solid = |p: &Prediction| p.quality >= 0.88 && p.trust >= 0.84 && p.cover >= 0.71;
    let mut pool: Vec<_> = views
        .iter()
        .chain(trials)
        .filter(|p| eligible(p))
        .map(|p| (true, p))
        .collect();
    if !pool
        .iter()
        .any(|(_, p)| p.word != main && solid(p) && listed(&p.word) && near_spelling(main, &p.word))
    {
        return Ok(());
    }
    let Some((v, pts, pixels)) = prepare(
        points,
        ids,
        primary.view.a,
        primary.view.k != 0.,
        None,
        true,
        [0., 1., 41., 1.],
    ) else {
        return Ok(());
    };
    *calls += 1;
    let extra = score(v, pts, infer(&pixels)?, chars);
    if let Some(p) = extra.as_ref().filter(|p| eligible(p)) {
        pool.push((false, p));
    }
    let mut words = vec![main];
    let mut clean = Vec::new();
    for &(native, p) in &pool {
        if !words.contains(&p.word.as_str()) && near_spelling(main, &p.word) {
            words.push(&p.word);
        }
        if !solid(p) {
            continue;
        }
        let mut output = Value::Null;
        if !native || p.word != main && near_spelling(main, &p.word) {
            output = line(p, ids, points, chars);
            if output["text"] != p.word
                || output["top3"][0]["reason"].is_string()
                || output["art_fraction"].as_f64().unwrap_or(1.) >= 0.8
                || output["prior_art_fraction"].as_f64().unwrap_or(1.) >= 0.8
            {
                continue;
            }
        }
        clean.push((native, p, output));
    }
    let Some(best) = clean.iter().map(|x| x.1.quality).reduce(f32::max) else {
        return Ok(());
    };
    let Some(seq) = words
        .iter()
        .map(|word| {
            word.chars()
                .map(|ch| chars.iter().position(|&u| u == ch))
                .collect::<Option<Vec<_>>>()
        })
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(());
    };
    let mut rows = Vec::new();
    let mut denom = 0.;
    for &(_, p) in &pool {
        if p.quality < best - 0.105 {
            continue;
        }
        let mut scores = seq
            .iter()
            .map(|z| sequence_evidence(&p.log, z))
            .collect::<Vec<_>>();
        let top = scores.iter().copied().reduce(f32::max).unwrap();
        for d in &mut scores {
            *d = (*d - top).max(-8.);
        }
        let factor = (24. * (p.quality - best)).exp();
        denom += factor;
        rows.push((p, factor, scores))
    }
    if rows.is_empty() {
        return Ok(());
    }
    let n = rows.len() as f32;
    let parameters = &primary.raw[259 * primary.log.len() + 384..259 * primary.log.len() + 408];
    let mut winner = None;
    let mut high = f32::NEG_INFINITY;
    let mut base = 0.;
    for (j, &word) in words.iter().enumerate() {
        if j > 0
            && word[1..] == main[1..]
            && matches!(
                (main.as_bytes()[0], word.as_bytes()[0]),
                (b'l', b'I') | (b'I', b'l')
            )
        {
            continue;
        }
        let mut selected = None;
        let mut count = 0.;
        let mut native = 0.;
        for (k, (old, p, _)) in clean.iter().enumerate() {
            if p.word != word {
                continue;
            }
            if selected.map_or(true, |i: usize| p.quality > clean[i].1.quality) {
                selected = Some(k);
            }
            count += 1.;
            if *old {
                native += 1.;
            }
        }
        if j > 0 && selected.is_none() {
            continue;
        }
        let is_native = selected.is_none_or(|k| clean[k].0);
        let v = selected.map_or(primary, |k| clean[k].1);
        let mut f = [0f32; 24];
        let yes = |v: bool| if v { 1. } else { 0. };
        f[0] = yes(j == 0);
        f[1] = word.len() as f32 - main.len() as f32;
        f[2] = yes(word.as_bytes()[0].is_ascii_uppercase());
        f[3] = yes(j > 0 && word[1..] == main[1..]);
        f[4] = yes(main.as_bytes()[0] != word.as_bytes()[0]);
        f[5] = yes(listed(word));
        f[6] = count;
        f[7] = native;
        f[8] = yes(count >= 2.);
        f[10] = yes(is_native);
        f[11] = 100. * (v.quality - best);
        f[12] = 20. * (v.trust - 1.);
        f[13] = 20. * (v.cover - 1.);
        f[14] = 12. * (v.confidence - 1.);
        f[15] = v.support.clamp(-3., 4.);
        f[17] = -8.;
        for (p, weight, scores) in &rows {
            let d = scores[j];
            let vote = yes(p.word == word);
            f[9] = (f[9] + vote).min(3.);
            f[16] += d / n;
            f[17] = f[17].max(d);
            f[18] = f[18].min(d);
            f[19] += weight * d / denom;
            f[20] += weight * (d * 0.7).exp() / denom;
            f[21] += weight * vote / denom;
            f[22] += yes(d >= -1.) / n;
            f[23] += yes(d >= -2.5) / n;
        }
        let score = f
            .iter()
            .zip(parameters)
            .map(|(x, w)| x * (*w as u8 as i8 as f32 / 32.))
            .sum::<f32>();
        if j == 0 {
            base = score;
        }
        if score > high {
            high = score;
            winner = selected;
        }
    }
    if let Some(k) = winner.filter(|_| high > base + 0.65) {
        let (_, p, mut newer) = clean.swap_remove(k);
        if p.word == main || !listed(&p.word) || p.word.as_bytes()[0] != main.as_bytes()[0] {
            return Ok(());
        }
        let mut choices = options.clone();
        let pos = choices.iter().position(|v| v["text"] == p.word).unwrap();
        let mut chosen = choices.remove(pos);
        chosen["reason"] = json!("sequence_evidence");
        choices.insert(0, chosen);
        newer["top3"] = Value::Array(choices);
        newer["method"] = json!("sequence_evidence");
        newer["review"] = json!(true);
        *line0 = newer;
    }
    Ok(())
}

#[cfg(test)]
mod sequence_checks {
    use super::*;
    #[test]
    fn repeated_character_requires_blank() {
        let mut r = [-1e10; C];
        r[0] = 0.5f32.ln();
        r[1] = 0.5f32.ln();
        assert!(sequence_evidence(&[r, r], &[1, 1]) < -100.);
        assert!((sequence_evidence(&[r, r, r], &[1, 1]).exp() - 0.125).abs() < 1e-5);
        assert!((sequence_evidence(&[r, r], &[1]).exp() - 0.75).abs() < 1e-5);
    }
    #[test]
    fn keeps_short_codes_and_non_latin_out() {
        for x in ["", "A", "TT", "CJ", "JEN", "ABCD", "Ana2", "Iñes", "Дима"] {
            assert!(!simple_word(x));
        }
        assert!(near_spelling("Carey", "Carley"));
        assert!(near_spelling("Kellen", "Kelen"));
        assert!(!near_spelling("Maria", "Cindy"));
    }
}

// Protect ordinary print. Estimate stroke style from the current crop
// alone, across occupied columns, without a font name or a second pass.
fn script_support(p: &Prediction) -> bool {
    if p.pts.is_empty() {
        return false;
    }
    let x = bounds(&p.pts);
    let width = p.log.len();
    let flow = &p.raw[204 * width..205 * width];
    let (mut total, mut count) = (0., 0.);
    for (t, &score) in flow.iter().enumerate() {
        let center = (4 * t + 2) as f32;
        if center >= x[0] + 2. && center <= x[2] - 2. {
            total += score;
            count += 1.;
        }
    }
    count > 0. && total >= count * 1.5
}

// Estimate stroke interiors in the normalized crop. The local minimum
// suppresses a thick outline while the original coverage keeps thin joins.
fn reduce_weight(mut image: Vec<f32>, amount: f32, horizontal: bool) -> Vec<f32> {
    let w = image.len() / 48;
    let mut smooth = image.clone();
    for y in 1..47 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let mut sum = 0.;
            for j in [i - w, i, i + w] {
                sum += image[j - 1] + image[j] + image[j + 1];
            }
            smooth[i] = image[i] * 0.5 + sum / 18.;
        }
    }
    for y in 1..47 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let mut lo = smooth[i].min(smooth[i - 1]).min(smooth[i + 1]);
            if !horizontal {
                for j in [i - w, i + w] {
                    lo = lo.min(smooth[j - 1]).min(smooth[j]).min(smooth[j + 1]);
                }
            }
            image[i] = smooth[i] + amount * (lo - smooth[i]);
        }
    }
    image
}

// A broad brush can close counters and cover a thin connecting stroke.
// Try a lighter stroke only for an existing uncertain script word.
// The second view is conditional on disagreement with the original.
fn refine_strokes(
    primary: &Prediction,
    original: &mut Value,
    ids: &[usize],
    points: &[P],
    chars: &[char],
    calls: &mut usize,
    infer: &mut dyn FnMut(&[f32]) -> Result<Vec<f32>, String>,
) -> Result<(), String> {
    let old = original["text"].as_str().unwrap_or("");
    let quality = original["quality"].as_f64().unwrap_or(1.) as f32;
    if *calls >= 14
        || !simple_word(old)
        || quality >= 0.975
        || primary.view.circle.is_some()
        || primary.word != old
        || primary.unsupported >= 0.35
        || original["top3"][0]["reason"].is_string()
        || original["initial_vote"].is_array()
        || original["art_fraction"].as_f64().unwrap_or(1.) >= 0.80
        || original["prior_art_fraction"].as_f64().unwrap_or(1.) >= 0.80
    {
        return Ok(());
    }
    let Some(options) = original["top3"].as_array() else {
        return Ok(());
    };
    for heavy in [true, false] {
        if *calls >= 14 || (!heavy && *calls > 12) {
            break;
        }
        let mut lighter = |pass: usize| -> Result<Option<(Prediction, Value)>, String> {
            if *calls >= 14 {
                return Ok(None);
            }
            let thin = !heavy || pass == 1;
            let height = if !heavy && pass == 0 { 41. } else { 37. };
            let Some((v, a, x)) = prepare(
                points,
                ids,
                primary.view.a,
                primary.view.k != 0.,
                None,
                thin,
                [0., 1., height, 1.],
            ) else {
                return Ok(None);
            };
            *calls += 1;
            let Some(p) = score(
                v,
                a,
                infer(&reduce_weight(x, if heavy { 0.8 } else { 0.5 }, false))?,
                chars,
            ) else {
                return Ok(None);
            };
            if p.at.is_empty()
                || p.word == old
                || !near_spelling(old, &p.word)
                || p.word.as_bytes()[0] != old.as_bytes()[0]
                || p.quality < 0.90
                || p.trust < 0.87
                || p.cover < 0.72
                || p.unsupported > 0.18
                || p.support <= -0.30
                || (heavy && p.word.len() < old.len())
                || (!heavy && pass == 0 && p.quality <= quality)
            {
                return Ok(None);
            }
            let line1 = line(&p, ids, points, chars);
            if line1["text"] != p.word
                || line1["art_fraction"].as_f64().unwrap_or(1.) >= 0.8
                || line1["prior_art_fraction"].as_f64().unwrap_or(1.) >= 0.8
            {
                return Ok(None);
            }
            Ok(Some((p, line1)))
        };
        let Some((p, mut next)) = lighter(0)? else {
            continue;
        };
        let known = options.iter().any(|u| u["text"] == p.word);
        if !(heavy && known && p.quality > quality + 0.010) {
            let Some((q, other)) = lighter(1)? else {
                continue;
            };
            if p.word != q.word {
                continue;
            }
            if heavy {
                if p.quality.max(q.quality) <= quality + 0.007 {
                    continue;
                }
            } else if (p.quality + q.quality) <= 2. * quality
                || (p.confidence + q.confidence) <= 2. * primary.confidence
            {
                continue;
            }
            if q.quality > p.quality {
                next = other;
            }
        }
        let mut choices = vec![json!({"text":p.word,"reason":"stroke_agreement","log_score":null})];
        for u in options
            .iter()
            .chain(next["top3"].as_array().into_iter().flatten())
        {
            if choices.len() >= 3 {
                break;
            }
            if !choices.iter().any(|c| c["text"] == u["text"]) {
                choices.push(u.clone());
            }
        }
        next["top3"] = Value::Array(choices);
        next["method"] = json!("stroke_agreement");
        next["review"] = json!(true);
        *original = next;
        break;
    }
    Ok(())
}

#[cfg(test)]
mod stroke_checks {
    use super::*;
    #[test]
    fn constant_coverage_is_preserved() {
        for k in [0., 0.5, 1.] {
            let pix = vec![k; 48 * 128];
            assert_eq!(reduce_weight(pix.clone(), 0.8, false), pix);
        }
    }
    #[test]
    fn lighter_strokes_reduce_coverage() {
        let mut pix = vec![0.; 48 * 128];
        pix[20 * 128 + 20] = 1.;
        let y = reduce_weight(pix, 0.8, false);
        assert!(
            y[20 * 128 + 20] > 0.
                && y[20 * 128 + 20] < 0.5
                && y.iter().all(|n| (0.0..=1.0).contains(n))
        );
    }
}

// Compare two readings of the same stem and suffix. Vote evidence is
// taken from crops that agree on the suffix. Geometry uses needle units.
fn stem_features(
    q: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    line: &Value,
    points: &[P],
    chars: &[char],
    pair: usize,
) -> Option<Vec<f32>> {
    let word = line["text"].as_str()?;
    if !simple_word(word)
        || q.word != word
        || q.at.len() != word.len()
        || q.view.a.cos() < 0.98
        || q.view.circle.is_some()
    {
        return None;
    }
    let first = word.as_bytes()[0];
    let head = "IlJHFK";
    let (pos, neg) = match pair {
        0 => (0usize, 1usize),
        1 => (2, 0),
        2 => (3, 4),
        3 => (3, 5),
        _ => return None,
    };
    if first != head.as_bytes()[pos] && first != head.as_bytes()[neg] {
        return None;
    }
    let find = |i: usize| {
        chars
            .iter()
            .position(|&x| x as u32 == head.as_bytes()[i] as u32)
    };
    let (a, b) = (find(pos)?, find(neg)?);
    let mut f = vec![1.0];
    let mut push = |v: f32| f.push(v.clamp(-3., 3.));
    let mut means = [0.; 7];
    let mut ct = 0.0;
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for p in std::iter::once(q).chain(views.iter()).chain(trials.iter()) {
        if p.at.len() != q.at.len()
            || !p.word.is_ascii()
            || p.word.len() != word.len()
            || p.word[1..] != word[1..]
            || p.quality < q.quality - 0.09
            || p.view.a.cos() < 0.95
        {
            continue;
        }
        let n = p.log.len();
        let t = p.at[0];
        let sm = |k: usize, j: usize| {
            let t = p.at[j];
            let x = &p.raw[k * n..];
            (x[t.saturating_sub(1)] + 2. * x[t] + x[(t + 1).min(n - 1)]) * 0.25
        };
        let rest =
            |k: usize| (1..p.at.len()).map(|j| sm(k, j)).sum::<f32>() / (p.at.len() - 1) as f32;
        let local = sm(192 + pos, 0) - sm(192 + neg, 0);
        let tail = rest(198 + pos) - rest(198 + neg);
        let opt = p.log[t][a] - p.log[t][b];
        let v = [
            opt,
            local,
            tail,
            sm(181, 0),
            rest(181),
            sm(182, 0) - rest(182),
            if p.word.as_bytes()[0] == head.as_bytes()[pos] {
                1.
            } else if p.word.as_bytes()[0] == head.as_bytes()[neg] {
                -1.
            } else {
                0.
            },
        ];
        if ct == 0. {
            for x in &v[..6] {
                push(*x / 2.);
            }
        }
        for k in 0..7 {
            means[k] += v[k].clamp(-8., 8.);
        }
        lo = lo.min(opt);
        hi = hi.max(opt);
        ct += 1.;
    }
    if ct == 0. {
        return None;
    }
    for x in &means[..6] {
        push(*x / (2. * ct));
    }
    push(means[6] / ct);
    push(lo / 2.);
    push(hi / 2.);
    push((q.quality - 0.94) * 20.);
    push(q.support);
    push(if script_support(q) { 1. } else { -1. });
    let assigned = |letter: &Value| -> Option<Vec<XY>> {
        let mut pts = Vec::new();
        for span in letter["stitches"].as_array()? {
            let a = span[0].as_u64()? as usize;
            let b = span[1].as_u64()? as usize;
            pts.extend(
                points
                    .get(a..b)?
                    .iter()
                    .map(|&(x, y, _)| (x as f32, y as f32)),
            );
        }
        (pts.len() >= 6).then_some(pts)
    };
    let letters = line["letters"].as_array()?;
    let pts = assigned(letters.first()?)?;
    let [x, y, r, s] = bounds(&pts);
    let h = s - y;
    let w = r - x;
    if h < 28. || w < 1. {
        return None;
    }
    let band = |a: f32, b: f32| -> (f32, f32) {
        let mut lo = r;
        let mut hi = x;
        for &(u, v) in &pts {
            if v - y >= a * h && v - y <= b * h {
                lo = lo.min(u);
                hi = hi.max(u);
            }
        }
        (((hi - lo) / h).max(0.), (lo + hi - x - r) / (2. * h))
    };
    let (up, uc) = band(0., 0.16);
    let (body, bc) = band(0.34, 0.66);
    let (foot, fc) = band(0.84, 1.);
    push(w / h * 4.);
    push(up * 5.);
    push(body * 6.);
    push(foot * 5.);
    push((up - body) * 10.);
    push((foot - body) * 10.);
    push((uc - bc) * 12.);
    push((fc - bc) * 12.);
    let mut low = vec![];
    let mut tall = vec![];
    let mut stems = vec![];
    let mut widths = vec![];
    let mut bases = vec![];
    for l in letters.iter().skip(1) {
        let Some(v) = assigned(l) else {
            continue;
        };
        let [l0, t0, r0, b0] = bounds(&v);
        let d = (b0 - t0) / h;
        let ch = l["char"].as_str()?.chars().next()?;
        if d < 0.35 {
            continue;
        }
        if "aeconmuvxrzsw".contains(ch) {
            low.push(d);
            bases.push((b0 - s) / h);
        }
        if "bdhkl".contains(ch) {
            tall.push((y - t0) / h);
            bases.push((b0 - s) / h);
            let mut a = r0;
            let mut b = l0;
            for &(u, p) in &v {
                if p - t0 < 0.20 * (b0 - t0) {
                    a = a.min(u);
                    b = b.max(u);
                }
            }
            widths.push((b - a) / h - body);
            if ch == 'l' {
                stems.push(((t0 - y).abs() + (b0 - s).abs() + (r0 - l0 - w).abs()) / h);
            }
        }
    }
    let mid = |v: Vec<f32>, default: f32| if v.is_empty() { default } else { median(v) };
    push((mid(low, 0.73) - 0.73) * 12.);
    push((mid(bases, 0.)) * 30.);
    push(if tall.is_empty() { 0. } else { 1. });
    let delta = mid(tall, 0.);
    push(delta * 18.);
    push(delta.abs() * 30.);
    push(mid(widths, 0.) * 24.);
    push(if stems.is_empty() { 0. } else { 1. });
    push(mid(stems, 0.) * 25.);
    for k in 1..4 {
        push(if k == pair { 1. } else { 0. });
    }
    Some(f)
}

// The linear term and seven hidden units are stored after the
// sequence parameters. The first feature is the constant one.
fn stem_rank(features: &[f32], encoded: &[f32]) -> Option<f32> {
    if features.len() != 38 || encoded.len() != 311 {
        return None;
    }
    let weight = |v: f32| (v as u8 as i8) as f32 / 48.;
    let dot = |index: usize| {
        features
            .iter()
            .zip(&encoded[index * 38..(index + 1) * 38])
            .map(|(x, &y)| x * weight(y))
            .sum::<f32>()
    };
    let mut value = dot(0);
    for j in 0..7 {
        value += dot(j + 1).max(0.) * weight(encoded[304 + j]);
    }
    value.is_finite().then_some(value)
}

fn stem_proposal(
    q: &Prediction,
    views: &[Prediction],
    trials: &[Prediction],
    line: &Value,
    points: &[P],
    chars: &[char],
) -> Option<Value> {
    let old = line["text"].as_str()?;
    if !simple_word(old) || line["top3"][0]["reason"].is_string() {
        return None;
    }
    let options = line["top3"].as_array()?;
    let letters = line["letters"][0]["top3"].as_array()?;
    let encoded = &q.raw[259 * q.log.len() + 408..];
    let mut picked = None;
    let mut high = 0.;
    for (kind, pair) in [b"Il", b"JI", b"HF", b"HK"].iter().enumerate() {
        let Some(from) = pair.iter().position(|&b| b == old.as_bytes()[0]) else {
            continue;
        };
        let other = pair[1 - from] as char;
        let new = format!("{other}{}", &old[1..]);
        if !options.iter().any(|v| v["text"] == new)
            || !letters.iter().any(|v| v["char"] == &new[..1])
        {
            continue;
        }
        let Some(x) = stem_features(q, views, trials, line, points, chars, kind) else {
            continue;
        };
        let margin = stem_rank(&x, encoded)? * if from == 0 { -1. } else { 1. };
        if margin > high
            && margin >= (if kind == 0 { 0.50 } else { 1.25 })
            && ((kind == 0 && other == 'I')
                || (kind > 0 && script_support(q) && (kind == 1 || other == 'H')))
        {
            picked = Some(json!([old, new]));
            high = margin;
        }
    }
    picked
}

#[cfg(test)]
mod stem_tests {
    use super::*;
    #[test]
    fn rank_layout() {
        let mut p = [0.; 311];
        let mut x = [0.; 38];
        x[0] = 1.;
        x[1] = 2.;
        p[1] = 232.;
        p[38] = 48.;
        p[304] = 96.;
        assert_eq!(stem_rank(&x, &p), Some(1.));
        p[38] = 208.;
        assert_eq!(stem_rank(&x, &p), Some(-1.));
        assert_eq!(stem_rank(&x, &p[..310]), None);
    }
}

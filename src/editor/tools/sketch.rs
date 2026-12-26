//! Reading the standard shape in a freehand stroke, for the Brush's hold
//! gesture: a straight line, rectangle or diamond, triangle, regular
//! polygon, star or ellipse. Anything else is left to the usual smoothing
//! (`bezier::fit_stroke`).
//!
//! The stroke is resampled round its outline and its corners are found
//! (Ramer–Douglas–Peucker on the closed loop), then moved to where the
//! straight stretches of the raw stroke meet so the perfect shape keeps
//! the drawing's place, size and turn. Corners that turn consistently are
//! a convex polygon (four right-ish corners a rectangle, equal sides a
//! diamond, three a triangle, five to eight a regular polygon); corners
//! that alternate are a star. A smooth loop is fitted with an ellipse by
//! a least-squares conic.

use crate::bezier::{self, Anchor, BezPath, SubPath};
use crate::geom::{cross, P};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// What a stroke was read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchKind {
    Line,
    Rect,
    Triangle,
    Diamond,
    Polygon(usize),
    Star(usize),
    Ellipse,
}

/// A recognized stroke, its shape in design units.
#[derive(Clone, Debug)]
pub struct Sketch {
    pub kind: SketchKind,
    pub path: BezPath,
}

/// How many samples the closed outline is resampled to.
const SAMPLES: usize = 256;
/// A corner turns at least this much (radians) for a convex polygon.
const MIN_CONVEX_TURN: f64 = 0.55; // ~32°
/// A star's corners turn at least this much, alternating sides.
const MIN_STAR_TURN: f64 = 0.31; // ~18°
/// Below this, a corner is noise in the outline and is dropped.
const COLLINEAR_TURN: f64 = 0.35; // ~20°

/// Recognize `samples` (design units, `px` screen points per design unit).
/// None when the stroke isn't a standard shape.
pub fn recognize(samples: &[P], px: f64) -> Option<Sketch> {
    let mut pts = Vec::with_capacity(samples.len());
    for &p in samples {
        if pts.last().is_none_or(|&q: &P| q.dist(p) > 1e-6) {
            pts.push(p);
        }
    }
    if pts.len() < 2 || !px.is_finite() || px <= 0.0 {
        return None;
    }
    let first = pts[0];
    let last = *pts.last().unwrap();
    let gap = first.dist(last);
    let length: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
    if length * px < 12.0 {
        return None;
    }
    let mut min = pts[0];
    let mut max = pts[0];
    for &p in &pts {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    let diag = (max.x - min.x).hypot(max.y - min.y);
    if diag * px < 12.0 {
        return None;
    }

    // A stroke that comes back round to where it began (within reason) is
    // a closed shape. Otherwise a straight enough stroke is a line.
    let closes = gap <= (24.0 / px).max(0.18 * diag) && length > gap * 1.5;
    if !closes {
        return line_of(&pts, px);
    }

    let contour = resample_closed(&pts, SAMPLES);
    if contour.len() < 8 {
        return None;
    }
    let area = signed_area(&contour).abs();
    if area < 1e-4 * diag * diag {
        return None;
    }
    let smooth = smooth_closed(&contour, 8);
    let eps = (2.5 / px).max(0.028 * diag);
    let min_edge = (2.0 / px).max(0.01 * diag);
    let mut verts = clean_vertices(closed_vertices(&smooth, eps, min_edge), min_edge);
    verts = refine_vertices(&verts, &smooth);
    let mut poly = polygon_or_star(&verts, &contour);
    // A small dent from a hand's wobble on a side can spoil an otherwise
    // convex shape; take out up to two of them and try again.
    for _ in 0..2 {
        if poly.is_some() {
            break;
        }
        let Some(next) = without_dent(&verts) else {
            break;
        };
        verts = clean_vertices(next, min_edge);
        verts = refine_vertices(&verts, &smooth);
        poly = polygon_or_star(&verts, &contour);
    }
    let ellipse = ellipse_of(&contour, diag)
        .filter(|(_, err)| err.rms <= diag * 0.025 && err.max <= diag * 0.05);
    let poly = poly.and_then(|sk| {
        // A smooth loop read as a polygon bows away from its chords; the
        // simple corner shapes can take a little more hand wobble.
        let limit = match sk.kind {
            SketchKind::Rect | SketchKind::Triangle | SketchKind::Diamond => 0.045,
            _ => 0.025,
        };
        let side = side_straightness(&sk.path, &smooth) / diag;
        if side > limit {
            return None;
        }
        let err = path_fit_error(&sk.path, &contour);
        (err.rms <= diag * 0.045 && err.max <= diag * 0.12).then_some((sk, err, side))
    });
    match (poly, ellipse) {
        (Some((poly, poly_err, side)), Some((ellipse, ellipse_err))) => {
            // Both fit: prefer the simpler ellipse unless the corners fit
            // clearly better, or a rectangle, triangle or diamond has
            // clearly straight sides and otherwise fits just as well.
            let simple = matches!(poly.kind, SketchKind::Rect | SketchKind::Triangle | SketchKind::Diamond);
            if poly_err.rms < ellipse_err.rms * 0.90
                || (simple && side <= 0.02 && poly_err.rms < ellipse_err.rms * 1.7)
            {
                Some(poly)
            } else {
                Some(ellipse)
            }
        }
        (Some((poly, _, _)), None) => Some(poly),
        (None, Some((ellipse, _))) => Some(ellipse),
        (None, None) => None,
    }
}

/// How many points to sample each segment of a candidate path into when
/// measuring its distance from the stroke.
fn path_polyline(path: &BezPath) -> Vec<P> {
    let mut pts = Vec::new();
    for sp in path {
        for (a, b) in sp.segments() {
            let c = sp.cubic(a, b);
            let straight = c[1] == c[0] && c[2] == c[3];
            let reach = c[0].dist(c[1]) + c[1].dist(c[2]) + c[2].dist(c[3]);
            let n = if straight { 1 } else { ((reach / 2.0).ceil() as usize).clamp(2, 24) };
            let skip = usize::from(!pts.is_empty());
            pts.extend(bezier::sample(&c, n).into_iter().skip(skip));
        }
    }
    pts
}

/// How far the stroke lies from the middles of a sharp polygon's straight
/// sides (design units). A smooth loop read as a polygon between arbitrary
/// vertices bows away from its chords here; a real polygon (even with
/// rounded corners) has straight sides.
fn side_straightness(sharp: &BezPath, contour: &[P]) -> f64 {
    let Some(sp) = sharp.first() else {
        return f64::INFINITY;
    };
    let m = sp.anchors.len();
    if m < 2 || contour.is_empty() {
        return f64::INFINITY;
    }
    let v: Vec<P> = sp.anchors.iter().map(|a| a.p).collect();
    let mut sum = 0.0;
    let mut count = 0usize;
    for &q in contour {
        let mut best = (f64::INFINITY, 0usize, 0.0_f64);
        for i in 0..m {
            let a = v[i];
            let b = v[(i + 1) % m];
            let d = b - a;
            let l2 = d.dot(d);
            if l2 <= 1e-18 {
                continue;
            }
            let t = ((q - a).dot(d) / l2).clamp(0.0, 1.0);
            let dist = q.dist(a + d * t);
            if dist < best.0 {
                best = (dist, i, (q - a).dot(d) / l2);
            }
        }
        let (dist, _, t) = best;
        if (0.3..=0.7).contains(&t) {
            sum += dist * dist;
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    (sum / count as f64).sqrt()
}

/// How far a shape's outline and the stroke lie from each other (design units).
fn path_fit_error(path: &BezPath, contour: &[P]) -> FitError {
    let outline = path_polyline(path);
    let (m, n) = (outline.len(), contour.len());
    if m < 2 || n < 2 {
        return FitError {
            rms: f64::INFINITY,
            max: f64::INFINITY,
        };
    }
    let mut sum = 0.0;
    let mut max = 0.0_f64;
    let mut count = 0usize;
    for &q in contour {
        let d = (0..m)
            .map(|i| dist_segment(q, outline[i], outline[(i + 1) % m]))
            .fold(f64::INFINITY, f64::min);
        sum += d * d;
        max = max.max(d);
        count += 1;
    }
    // The other way too: a guessed shape larger than the stroke (a triangle
    // round a D) has sides near it, but corners far from it.
    for &p in &outline {
        let d = (0..n)
            .map(|i| dist_segment(p, contour[i], contour[(i + 1) % n]))
            .fold(f64::INFINITY, f64::min);
        sum += d * d;
        max = max.max(d);
        count += 1;
    }
    FitError {
        rms: (sum / count as f64).sqrt(),
        max,
    }
}

fn line_of(pts: &[P], px: f64) -> Option<Sketch> {
    let a = pts[0];
    let b = *pts.last()?;
    let chord = a.dist(b);
    if chord * px < 8.0 {
        return None;
    }
    let length: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
    if length > chord * 1.25 + 4.0 / px {
        return None;
    }
    let off = (5.0 / px).max(0.055 * chord);
    if pts.iter().any(|&p| dist_segment(p, a, b) > off) {
        return None;
    }
    Some(Sketch {
        kind: SketchKind::Line,
        path: bezier::line(a, b),
    })
}

fn resample_closed(samples: &[P], n: usize) -> Vec<P> {
    let mut pts = samples.to_vec();
    if pts.len() > 1 && pts[0].dist(*pts.last().unwrap()) < 1e-9 {
        pts.pop();
    }
    let m = pts.len();
    if m < 2 {
        return pts;
    }
    let mut seg = Vec::with_capacity(m);
    let mut total = 0.0;
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        let d = a.dist(b);
        seg.push(d);
        total += d;
    }
    if total <= 1e-9 {
        return pts;
    }
    let mut out = Vec::with_capacity(n);
    let mut k = 0usize;
    let mut done = 0.0;
    for i in 0..n {
        let target = total * i as f64 / n as f64;
        while k + 1 < m && done + seg[k] < target {
            done += seg[k];
            k += 1;
        }
        let a = pts[k];
        let b = pts[(k + 1) % m];
        let t = if seg[k] > 1e-12 { ((target - done) / seg[k]).clamp(0.0, 1.0) } else { 0.0 };
        out.push(a.lerp(b, t));
    }
    out
}

fn smooth_closed(pts: &[P], passes: usize) -> Vec<P> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut cur = pts.to_vec();
    for _ in 0..passes {
        let mut next = Vec::with_capacity(n);
        for i in 0..n {
            let a = cur[(i + n - 1) % n];
            let b = cur[i];
            let c = cur[(i + 1) % n];
            next.push((a + b * 2.0 + c) * 0.25);
        }
        cur = next;
    }
    cur
}

fn signed_area(pts: &[P]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        a += p.x * q.y - q.x * p.y;
    }
    a / 2.0
}

fn centroid(pts: &[P]) -> P {
    let n = pts.len();
    if n == 0 {
        return P::default();
    }
    let mut a = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        let cr = p.x * q.y - q.x * p.y;
        a += cr;
        cx += (p.x + q.x) * cr;
        cy += (p.y + q.y) * cr;
    }
    a *= 0.5;
    if a.abs() < 1e-12 {
        let s = pts.iter().fold(P::default(), |s, &p| s + p);
        return s * (1.0 / n as f64);
    }
    P::new(cx / (6.0 * a), cy / (6.0 * a))
}

fn dist_segment(p: P, a: P, b: P) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    if l2 < 1e-18 {
        return p.dist(a);
    }
    let t = ((p - a).dot(d) / l2).clamp(0.0, 1.0);
    p.dist(a + d * t)
}

fn rdp_keep(pts: &[P], eps: f64) -> Vec<usize> {
    let n = pts.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    fn rec(pts: &[P], a: usize, b: usize, eps: f64, keep: &mut [bool]) {
        if b <= a + 1 {
            return;
        }
        let (pa, pb) = (pts[a], pts[b]);
        let mut best = 0.0;
        let mut at = None;
        for (i, &pt) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = dist_segment(pt, pa, pb);
            if d > best {
                best = d;
                at = Some(i);
            }
        }
        if best > eps
            && let Some(i) = at
        {
            keep[i] = true;
            rec(pts, a, i, eps, keep);
            rec(pts, i, b, eps, keep);
        }
    }
    rec(pts, 0, n - 1, eps, &mut keep);
    (0..n).filter(|&i| keep[i]).collect()
}

fn closed_vertices(pts: &[P], eps: f64, min_edge: f64) -> Vec<P> {
    let n = pts.len();
    if n < 4 {
        return Vec::new();
    }
    let p0 = pts[0];
    let far = (1..n).max_by(|&a, &b| pts[a].dist(p0).total_cmp(&pts[b].dist(p0))).unwrap_or(1);
    let chain_a: Vec<P> = pts[..=far].to_vec();
    let mut chain_b: Vec<P> = pts[far..].to_vec();
    chain_b.push(p0);
    let ka = rdp_keep(&chain_a, eps);
    let kb = rdp_keep(&chain_b, eps);
    let mut verts: Vec<P> = ka.iter().map(|&i| chain_a[i]).collect();
    for &i in kb.iter().skip(1) {
        if i + 1 == chain_b.len() {
            continue; // the same point as the start
        }
        verts.push(chain_b[i]);
    }
    // Drop tiny edges and near-straight points (a start in the middle of a
    // side, or two points at a rounded corner).
    loop {
        let m = verts.len();
        if m <= 3 {
            break;
        }
        let short = (0..m).find(|&i| verts[i].dist(verts[(i + 1) % m]) < min_edge);
        if let Some(i) = short {
            verts.remove((i + 1) % m);
            continue;
        }
        let flat = (0..m).find(|&i| turn(verts[(i + m - 1) % m], verts[i], verts[(i + 1) % m]).abs() < COLLINEAR_TURN);
        if let Some(i) = flat {
            verts.remove(i);
            continue;
        }
        break;
    }
    verts
}

/// The signed turn from `a` through `b` to `c` (radians, positive one way).
fn turn(a: P, b: P, c: P) -> f64 {
    let u = b - a;
    let v = c - b;
    cross(u, v).atan2(u.dot(v))
}

fn corner_polygon(pts: &[P]) -> BezPath {
    vec![SubPath {
        anchors: pts.iter().map(|&p| Anchor::corner(p)).collect(),
        closed: true,
    }]
}

/// Tidy the simplified corners: drop a small spur from a stroke that
/// overshot where it closed, fold the two sides of a rounded corner back
/// into one sharp corner, and drop any tiny or straight leftovers.
fn clean_vertices(mut verts: Vec<P>, min_edge: f64) -> Vec<P> {
    loop {
        let m = verts.len();
        if m <= 3 {
            return verts;
        }
        // A short spur that doubles back (an overshoot at the close).
        let mut changed = false;
        for i in 0..m {
            let prev = (i + m - 1) % m;
            let next = (i + 1) % m;
            let (e1, e2) = (verts[i].dist(verts[prev]), verts[i].dist(verts[next]));
            let t = turn(verts[prev], verts[i], verts[next]);
            if t.abs() > 2.0 && e1.min(e2) < e1.max(e2) * 0.3 {
                verts.remove(i);
                changed = true;
                break;
            }
        }
        if changed {
            continue;
        }
        // A rounded corner found as a run of near vertices along its arc:
        // fold them into the corner where their outer edges meet.
        let max_edge = (0..m)
            .map(|i| verts[i].dist(verts[(i + 1) % m]))
            .fold(0.0_f64, f64::max);
        let mut merged = None;
        for i in 0..m {
            let j = (i + 1) % m;
            let prev = (i + m - 1) % m;
            let next = (j + 1) % m;
            let before = (prev + m - 1) % m;
            let after = (next + 1) % m;
            let ti = turn(verts[prev], verts[i], verts[j]);
            let tj = turn(verts[i], verts[j], verts[next]);
            let outer = verts[prev].dist(verts[i]).min(verts[j].dist(verts[next]));
            let edge = verts[i].dist(verts[j]);
            let combined = ti.abs() + tj.abs();
            // A star's point is bounded by notches that turn the other way,
            // so its two halves can be folded without fear of joining
            // two neighbouring points.
            let between_notches = turn(verts[before], verts[prev], verts[i]).signum()
                == -ti.signum()
                && turn(verts[j], verts[next], verts[after]).signum() == -ti.signum();
            let split = ti.abs().max(tj.abs()) < MIN_CONVEX_TURN;
            let short = edge < max_edge * 0.55
                || edge < outer * 0.65
                || (edge < outer * 0.8
                    && (ti.abs().min(tj.abs()) < MIN_CONVEX_TURN || between_notches))
                || (split && edge < outer);
            let cap = if edge < max_edge * 0.45 { 2.75 } else { 2.4 };
            if short
                && ti.signum() == tj.signum()
                && combined >= MIN_CONVEX_TURN * 0.75
                && (combined < cap || between_notches)
            {
                let at = line_meeting(verts[prev], verts[i], verts[j], verts[next]).unwrap_or(
                    if ti.abs() >= tj.abs() { verts[i] } else { verts[j] },
                );
                let out: Vec<P> = verts
                    .iter()
                    .enumerate()
                    .filter(|&(k, _)| k != j)
                    .map(|(k, &v)| if k == i { at } else { v })
                    .collect();
                merged = Some(out);
                break;
            }
        }
        if let Some(out) = merged {
            verts = out;
            continue;
        }
        // A tiny edge or a near-straight point (a start in the middle of a
        // side, or a leftover from smoothing).
        if let Some(i) = (0..m).find(|&i| verts[i].dist(verts[(i + 1) % m]) < min_edge) {
            verts.remove((i + 1) % m);
            continue;
        }
        if let Some(i) = (0..m).find(|&i| turn(verts[(i + m - 1) % m], verts[i], verts[(i + 1) % m]).abs() < COLLINEAR_TURN) {
            verts.remove(i);
            continue;
        }
        return verts;
    }
}

/// Move each corner of `verts` to where the straight stretches of the
/// raw stroke meet: the sides give accurate lines even when the corners
/// between them are rounded.
fn refine_vertices(verts: &[P], contour: &[P]) -> Vec<P> {
    let m = verts.len();
    if m < 3 || contour.is_empty() {
        return verts.to_vec();
    }
    let mut grouped: Vec<Vec<P>> = vec![Vec::new(); m];
    for &q in contour {
        let mut best = (f64::INFINITY, 0usize, 0.0_f64);
        for i in 0..m {
            let a = verts[i];
            let b = verts[(i + 1) % m];
            let d = b - a;
            let l2 = d.dot(d);
            if l2 <= 1e-18 {
                continue;
            }
            let t = ((q - a).dot(d) / l2).clamp(0.0, 1.0);
            let dist = q.dist(a + d * t);
            if dist < best.0 {
                let raw_t = (q - a).dot(d) / l2;
                best = (dist, i, raw_t);
            }
        }
        let (_, i, t) = best;
        if (0.12..=0.88).contains(&t) {
            grouped[i].push(q);
        }
    }
    let lines: Vec<Option<(P, P)>> = (0..m).map(|i| fit_line(&grouped[i])).collect();
    let mut out = verts.to_vec();
    for i in 0..m {
        let prev = (i + m - 1) % m;
        let (Some((p1, d1)), Some((p2, d2))) = (lines[prev], lines[i]) else {
            continue;
        };
        let den = cross(d1, d2);
        if den.abs() < 1e-9 {
            continue;
        }
        let t = cross(p2 - p1, d2) / den;
        let at = p1 + d1 * t;
        let reach = verts[prev].dist(verts[i]).max(verts[i].dist(verts[(i + 1) % m]));
        if at.x.is_finite() && at.y.is_finite() && at.dist(verts[i]) <= reach.max(1.0) {
            out[i] = at;
        }
    }
    out
}

/// A straight line through `pts`: its centroid and unit direction.
fn fit_line(pts: &[P]) -> Option<(P, P)> {
    if pts.len() < 2 {
        return None;
    }
    let mut sel = pts.to_vec();
    for _ in 0..3 {
        let (mean, dir) = pca_line(&sel)?;
        let normal = P::new(-dir.y, dir.x);
        let mut residuals: Vec<f64> = sel.iter().map(|p| ((*p - mean).dot(normal)).abs()).collect();
        residuals.sort_by(|a, b| a.total_cmp(b));
        let median = residuals[residuals.len() / 2];
        let cut = (median * 2.5).max(1e-9);
        let kept: Vec<P> = sel
            .iter()
            .copied()
            .filter(|p| ((*p - mean).dot(normal)).abs() <= cut)
            .collect();
        if kept.len() < 3 || kept.len() * 2 < sel.len() || kept.len() == sel.len() {
            break;
        }
        sel = kept;
    }
    pca_line(&sel)
}

fn pca_line(pts: &[P]) -> Option<(P, P)> {
    if pts.len() < 2 {
        return None;
    }
    let mean = pts.iter().fold(P::default(), |s, &p| s + p) * (1.0 / pts.len() as f64);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &p in pts {
        let d = p - mean;
        sxx += d.x * d.x;
        syy += d.y * d.y;
        sxy += d.x * d.y;
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    Some((mean, P::new(theta.cos(), theta.sin())))
}

/// `verts` without its shallowest inward dent (a vertex turning against
/// the outline), if it has one.
fn without_dent(verts: &[P]) -> Option<Vec<P>> {
    let m = verts.len();
    if m <= 3 {
        return None;
    }
    let turns: Vec<f64> = (0..m)
        .map(|i| turn(verts[(i + m - 1) % m], verts[i], verts[(i + 1) % m]))
        .collect();
    let orient = turns.iter().sum::<f64>().signum();
    let (i, _) = turns
        .iter()
        .enumerate()
        .filter(|(_, t)| t.signum() != orient && t.abs() < 1.25)
        .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))?;
    let mut out = verts.to_vec();
    out.remove(i);
    Some(out)
}

/// Where the infinite lines through `a1`-`a2` and `b1`-`b2` meet, when
/// they do near the vertices they came from.
fn line_meeting(a1: P, a2: P, b1: P, b2: P) -> Option<P> {
    let d1 = a2 - a1;
    let d2 = b2 - b1;
    let den = cross(d1, d2);
    if den.abs() < 1e-12 {
        return None;
    }
    let q = b1 - a1;
    let t = cross(q, d2) / den;
    let u = cross(q, d1) / den;
    ((-0.75..=1.75).contains(&t) && (-0.75..=1.75).contains(&u)).then(|| a1 + d1 * t)
}

fn polygon_or_star(verts: &[P], contour: &[P]) -> Option<Sketch> {
    let m = verts.len();
    if !(3..=24).contains(&m) {
        return None;
    }
    let turns: Vec<f64> = (0..m)
        .map(|i| turn(verts[(i + m - 1) % m], verts[i], verts[(i + 1) % m]))
        .collect();
    if turns.iter().any(|t| t.abs() < MIN_STAR_TURN) {
        return None;
    }
    let orient = turns.iter().sum::<f64>().signum();
    let all_convex = turns
        .iter()
        .all(|&t| t.abs() >= MIN_CONVEX_TURN && t.signum() == orient);
    if all_convex {
        if m > 8 {
            return None;
        }
        return convex_polygon(verts, &turns, contour);
    }
    // A star: corners alternate between the points (turning with the
    // outline) and the notches between them (turning back).
    if m < 6 || !m.is_multiple_of(2) || m > 24 {
        return None;
    }
    let first = turns.first()?.signum();
    let alternating = turns.iter().enumerate().all(|(i, &t)| {
        let want = if i % 2 == 0 { first } else { -first };
        t.signum() == want && t.abs() >= MIN_STAR_TURN
    });
    if !alternating {
        return None;
    }
    star_of(verts, &turns, orient, contour)
}

fn convex_polygon(verts: &[P], turns: &[f64], contour: &[P]) -> Option<Sketch> {
    let m = verts.len();
    if m == 4 {
        let sides: Vec<f64> = (0..4).map(|i| verts[i].dist(verts[(i + 1) % 4])).collect();
        let mean = sides.iter().sum::<f64>() / 4.0;
        let similar = mean > 1e-9 && sides.iter().all(|s| (*s - mean).abs() <= mean * 0.22);
        let right = turns.iter().all(|t| (t.abs() - FRAC_PI_2).abs() < 0.48);
        if right {
            let mut cs = 0.0;
            let mut sn = 0.0;
            for i in 0..4 {
                let e = verts[(i + 1) % 4] - verts[i];
                let a = e.y.atan2(e.x);
                cs += (4.0 * a).cos();
                sn += (4.0 * a).sin();
            }
            let theta = sn.atan2(cs) / 4.0;
            // A square stood on its corner is a diamond; a rectangle at an
            // angle is still a rectangle, turned.
            if similar && (theta.abs() - FRAC_PI_4).abs() < 0.24 {
                return Some(Sketch {
                    kind: SketchKind::Diamond,
                    path: diamond_path(verts),
                });
            }
            return Some(Sketch {
                kind: SketchKind::Rect,
                path: oriented_rect(verts, theta),
            });
        }
        // A rhombus: four equal sides (and so perpendicular diagonals).
        let c = verts.iter().fold(P::default(), |s, &p| s + p) * 0.25;
        let d1 = (verts[0] - verts[2]) * 0.5;
        let d2 = (verts[1] - verts[3]) * 0.5;
        let (l1, l2) = (d1.len(), d2.len());
        let perp = l1 > 1e-9 && l2 > 1e-9 && d1.dot(d2).abs() / (l1 * l2) < 0.4;
        let ratio = if l1.max(l2) > 1e-9 { l1.min(l2) / l1.max(l2) } else { 0.0 };
        if similar && perp && ratio > 0.1 {
            return Some(Sketch {
                kind: SketchKind::Diamond,
                path: corner_polygon(&[c + d1, c + d2, c - d1, c - d2]),
            });
        }
        return None;
    }
    if m == 3 {
        return Some(Sketch {
            kind: SketchKind::Triangle,
            path: corner_polygon(verts),
        });
    }
    if !(5..=8).contains(&m) {
        return None;
    }
    let c = centroid(contour);
    let mut cs = 0.0;
    let mut sn = 0.0;
    let mut r = 0.0;
    let k = m as f64;
    for &v in verts {
        let d = v - c;
        r += d.len();
        let a = d.y.atan2(d.x);
        cs += (k * a).cos();
        sn += (k * a).sin();
    }
    r /= k;
    if r <= 1e-9 || cs.hypot(sn) <= 1e-9 {
        return None;
    }
    let phase = sn.atan2(cs) / k;
    Some(Sketch {
        kind: SketchKind::Polygon(m),
        path: bezier::polygon(c, r, m, phase),
    })
}

fn oriented_rect(verts: &[P], mut theta: f64) -> BezPath {
    if theta.abs() < 0.035 || (theta.abs() - FRAC_PI_2).abs() < 0.035 {
        theta = 0.0;
    }
    let (si, co) = theta.sin_cos();
    let u = P::new(co, si);
    let v = P::new(-si, co);
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &p in verts {
        let a = p.dot(u);
        let b = p.dot(v);
        min_u = min_u.min(a);
        max_u = max_u.max(a);
        min_v = min_v.min(b);
        max_v = max_v.max(b);
    }
    let local = bezier::rect(P::new(min_u, min_v), P::new(max_u, max_v), 0.0);
    bezier::transform(&local, [co, si, -si, co, 0.0, 0.0])
}

fn diamond_path(verts: &[P]) -> BezPath {
    let c = verts.iter().fold(P::default(), |s, &p| s + p) * 0.25;
    let d1 = (verts[0] - verts[2]) * 0.5;
    let d2 = (verts[1] - verts[3]) * 0.5;
    corner_polygon(&[c + d1, c + d2, c - d1, c - d2])
}

fn star_of(verts: &[P], turns: &[f64], orient: f64, contour: &[P]) -> Option<Sketch> {
    let m = verts.len();
    let n = m / 2;
    if !(3..=12).contains(&n) {
        return None;
    }
    let c = centroid(contour);
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for (i, &v) in verts.iter().enumerate() {
        let r = v.dist(c);
        if turns[i].signum() == orient {
            outer.push((v - c, r));
        } else {
            inner.push(r);
        }
    }
    if outer.len() != n || inner.len() != n {
        return None;
    }
    let r_out = outer.iter().map(|x| x.1).sum::<f64>() / n as f64;
    let r_in = inner.iter().sum::<f64>() / n as f64;
    if r_out <= 1e-9 || r_in / r_out < 0.12 || r_in / r_out > 0.88 {
        return None;
    }
    let k = n as f64;
    let (mut cs, mut sn) = (0.0, 0.0);
    for (d, _) in &outer {
        let a = d.y.atan2(d.x);
        cs += (k * a).cos();
        sn += (k * a).sin();
    }
    if cs.hypot(sn) <= 1e-9 {
        return None;
    }
    let phase = sn.atan2(cs) / k;
    Some(Sketch {
        kind: SketchKind::Star(n),
        path: bezier::star(c, r_out, r_in, n, phase),
    })
}

/// How far a fitted shape's outline lies from the stroke (design units).
#[derive(Clone, Copy, Debug)]
struct FitError {
    rms: f64,
    max: f64,
}

fn ellipse_of(contour: &[P], diag: f64) -> Option<(Sketch, FitError)> {
    let n = contour.len();
    if n < 8 || diag <= 1e-9 {
        return None;
    }
    // Work around the stroke's middle at a size near 1 for a well
    // conditioned fit of the conic.
    let mean = contour.iter().fold(P::default(), |s, &p| s + p) * (1.0 / n as f64);
    let scale = diag * 0.5;
    let mut lhs = [[0.0_f64; 5]; 5];
    let mut rhs = [0.0_f64; 5];
    for &p in contour {
        let x = (p.x - mean.x) / scale;
        let y = (p.y - mean.y) / scale;
        let row = [x * x, x * y, y * y, x, y];
        for i in 0..5 {
            rhs[i] += row[i];
            for j in 0..5 {
                lhs[i][j] += row[i] * row[j];
            }
        }
    }
    let c = solve5(lhs, rhs)?;
    let [a, b, cc, d, e] = c;
    let disc = 4.0 * a * cc - b * b;
    if !disc.is_finite() || disc <= 1e-12 {
        return None;
    }
    let x0 = (b * e - 2.0 * cc * d) / disc;
    let y0 = (b * d - 2.0 * a * e) / disc;
    let k = 1.0 - 0.5 * (d * x0 + e * y0);
    if !k.is_finite() || k <= 1e-12 {
        return None;
    }
    let theta = 0.5 * b.atan2(a - cc);
    let (si, co) = theta.sin_cos();
    let lam_u = a * co * co + b * co * si + cc * si * si;
    let lam_v = a * si * si - b * co * si + cc * co * co;
    if !(lam_u > 1e-12 && lam_v > 1e-12) {
        return None;
    }
    let rx = (k / lam_u).sqrt() * scale;
    let ry = (k / lam_v).sqrt() * scale;
    if !(rx.is_finite() && ry.is_finite() && rx > 1e-9 && ry > 1e-9) {
        return None;
    }
    let center = mean + P::new(x0, y0) * scale;
    let u = P::new(co, si);
    let v = P::new(-si, co);
    // Distance of each stroke point from the ellipse, from the implicit
    // equation's gradient.
    let mut sum = 0.0;
    let mut max = 0.0_f64;
    for &p in contour {
        let q = p - center;
        let x = q.dot(u);
        let y = q.dot(v);
        let f = (x / rx).powi(2) + (y / ry).powi(2) - 1.0;
        let gx = 2.0 * x / (rx * rx);
        let gy = 2.0 * y / (ry * ry);
        let g = gx.hypot(gy);
        let dist = if g > 1e-12 { f.abs() / g } else { 0.0 };
        sum += dist * dist;
        max = max.max(dist);
    }
    let rms = (sum / n as f64).sqrt();
    let local = bezier::ellipse(P::new(-rx, -ry), P::new(rx, ry));
    let path = bezier::transform(&local, [co, si, -si, co, center.x, center.y]);
    Some((
        Sketch {
            kind: SketchKind::Ellipse,
            path,
        },
        FitError { rms, max },
    ))
}

/// Solve a 5 by 5 linear system with partial pivoting.
fn solve5(mut a: [[f64; 5]; 5], mut b: [f64; 5]) -> Option<[f64; 5]> {
    for col in 0..5 {
        let pivot = (col..5).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let d = a[col][col];
        for v in &mut a[col][col..] {
            *v /= d;
        }
        b[col] /= d;
        let pivot_row = a[col];
        for i in 0..5 {
            if i == col {
                continue;
            }
            let f = a[i][col];
            if f == 0.0 {
                continue;
            }
            for (v, p) in a[i][col..].iter_mut().zip(&pivot_row[col..]) {
                *v -= f * *p;
            }
            b[i] -= f * b[col];
        }
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn sample(points: &[P], per: usize) -> Vec<P> {
        let mut out = Vec::new();
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            for k in 0..per {
                out.push(a.lerp(b, k as f64 / per as f64));
            }
        }
        out.push(points[0]);
        out
    }

    fn rect_pts(w: f64, h: f64) -> Vec<P> {
        sample(
            &[P::new(0.0, 0.0), P::new(w, 0.0), P::new(w, h), P::new(0.0, h)],
            20,
        )
    }

    #[test]
    fn reads_a_rectangle_and_a_diamond() {
        let r = recognize(&rect_pts(240.0, 140.0), 1.0).expect("rectangle");
        assert_eq!(r.kind, SketchKind::Rect);
        assert_eq!(r.path[0].anchors.len(), 4);
        assert!(r.path[0].closed);
        let d = recognize(
            &sample(
                &[P::new(100.0, 0.0), P::new(200.0, 100.0), P::new(100.0, 200.0), P::new(0.0, 100.0)],
                20,
            ),
            1.0,
        )
        .expect("diamond");
        assert_eq!(d.kind, SketchKind::Diamond);
        assert_eq!(d.path[0].anchors.len(), 4);
    }

    #[test]
    fn reads_a_triangle_and_a_star() {
        let t = recognize(
            &sample(&[P::new(100.0, 0.0), P::new(200.0, 180.0), P::new(0.0, 180.0)], 20),
            1.0,
        )
        .expect("triangle");
        assert_eq!(t.kind, SketchKind::Triangle);
        assert_eq!(t.path[0].anchors.len(), 3);
        let mut star = Vec::new();
        for k in 0..10 {
            let a = -FRAC_PI_2 + k as f64 * TAU / 10.0;
            let r = if k % 2 == 0 { 120.0 } else { 55.0 };
            star.push(P::new(a.cos() * r, a.sin() * r));
        }
        let s = recognize(&sample(&star, 10), 1.0).expect("star");
        assert_eq!(s.kind, SketchKind::Star(5));
        assert_eq!(s.path[0].anchors.len(), 10);
    }

    #[test]
    fn reads_a_polygon_an_ellipse_and_a_line() {
        let hex = bezier::polygon(P::new(50.0, 60.0), 100.0, 6, 0.2);
        let mut pts: Vec<P> = Vec::new();
        for sp in &hex {
            for (a, b) in sp.segments() {
                pts.extend(bezier::sample(&sp.cubic(a, b), 12));
            }
        }
        let h = recognize(&pts, 1.0).expect("hexagon");
        assert_eq!(h.kind, SketchKind::Polygon(6));
        let circle: Vec<P> = (0..=64)
            .map(|k| {
                let a = k as f64 * TAU / 64.0;
                P::new(80.0 + a.cos() * 60.0, 70.0 + a.sin() * 40.0)
            })
            .collect();
        let c = recognize(&circle, 1.0).expect("ellipse");
        assert_eq!(c.kind, SketchKind::Ellipse);
        assert_eq!(c.path[0].anchors.len(), 4);
        let line = recognize(&[P::new(0.0, 0.0), P::new(50.0, 2.0), P::new(100.0, 0.0)], 1.0)
            .expect("line");
        assert_eq!(line.kind, SketchKind::Line);
    }

    #[test]
    fn reads_hand_drawn_shapes_with_wobble() {
        fn poly(points: &[P], step: f64, overshoot: f64) -> Vec<P> {
            let mut pts = Vec::new();
            for i in 0..points.len() {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                let n = ((a.dist(b) / step).ceil() as usize).max(2);
                for k in 0..n {
                    pts.push(a.lerp(b, k as f64 / n as f64));
                }
            }
            if overshoot > 0.0 {
                let dir = points[1] - points[0];
                let len = dir.len().max(1e-9);
                for k in 1..=(overshoot / step).ceil() as usize {
                    pts.push(points[0] + dir * ((k as f64 * step).min(overshoot) / len));
                }
            } else {
                pts.push(points[0]);
            }
            pts
        }
        fn wobble(pts: &[P], amp: f64) -> Vec<P> {
            pts.iter()
                .enumerate()
                .map(|(i, p)| {
                    let t = i as f64;
                    let dx = ((t * 0.37 + 1.3).sin() * 0.6 + (t * 1.13 + 2.1).cos() * 0.4) * amp;
                    let dy = ((t * 0.41 + 0.7).cos() * 0.6 + (t * 0.97 + 1.9).sin() * 0.4) * amp;
                    P::new(p.x + dx, p.y + dy)
                })
                .collect()
        }
        fn rotate(pts: &[P], deg: f64) -> Vec<P> {
            let (s, c) = deg.to_radians().sin_cos();
            pts.iter().map(|p| P::new(p.x * c - p.y * s, p.x * s + p.y * c)).collect()
        }
        let rect = [P::new(0., 0.), P::new(240., 0.), P::new(240., 140.), P::new(0., 140.)];
        let mut r = wobble(&poly(&rect, 4.0, 10.0), 4.0);
        assert_eq!(recognize(&r, 1.0).expect("rectangle").kind, SketchKind::Rect);
        r = rotate(&poly(&rect, 4.0, 0.0), 45.0);
        assert_eq!(recognize(&r, 1.0).expect("turned rectangle").kind, SketchKind::Rect);
        let square = [P::new(0., 0.), P::new(200., 0.), P::new(200., 200.), P::new(0., 200.)];
        let diamond = rotate(&poly(&square, 4.0, 0.0), 45.0);
        assert_eq!(recognize(&diamond, 1.0).expect("diamond").kind, SketchKind::Diamond);
        let tri = [P::new(100., 0.), P::new(200., 180.), P::new(0., 180.)];
        let t = wobble(&poly(&tri, 4.0, 0.0), 4.0);
        assert_eq!(recognize(&t, 1.0).expect("triangle").kind, SketchKind::Triangle);
        let rhombus = [P::new(100., 0.), P::new(200., 150.), P::new(100., 300.), P::new(0., 150.)];
        let d = wobble(&poly(&rhombus, 4.0, 0.0), 4.0);
        assert_eq!(recognize(&d, 1.0).expect("rhombus").kind, SketchKind::Diamond);
        let hex: Vec<P> = (0..6)
            .map(|k| {
                let a = k as f64 * TAU / 6.0 + 0.2;
                P::new(a.cos() * 100.0, a.sin() * 100.0)
            })
            .collect();
        let h = wobble(&poly(&hex, 3.0, 0.0), 4.0);
        assert_eq!(recognize(&h, 1.0).expect("hexagon").kind, SketchKind::Polygon(6));
        let mut star = Vec::new();
        for k in 0..10 {
            let a = -FRAC_PI_2 + k as f64 * TAU / 10.0;
            let rad = if k % 2 == 0 { 120.0 } else { 55.0 };
            star.push(P::new(a.cos() * rad, a.sin() * rad));
        }
        let s = wobble(&poly(&star, 3.0, 0.0), 4.0);
        assert_eq!(recognize(&s, 1.0).expect("star").kind, SketchKind::Star(5));
        let circle: Vec<P> = (0..=120)
            .map(|k| {
                let a = k as f64 * TAU / 120.0;
                let rad = 100.0 * (1.0 + 0.04 * (a * 3.0).sin());
                P::new(a.cos() * rad, a.sin() * rad)
            })
            .collect();
        let c = wobble(&circle, 4.0);
        assert_eq!(recognize(&c, 1.0).expect("circle").kind, SketchKind::Ellipse);
    }

    #[test]
    fn a_wiggle_is_not_a_shape() {
        let wiggle: Vec<P> = (0..80)
            .map(|k| {
                let t = k as f64 / 79.0;
                P::new(t * 240.0, (t * TAU * 3.0).sin() * 35.0)
            })
            .collect();
        assert!(recognize(&wiggle, 1.0).is_none());
    }
    /// A closed outline through `points`, sampled densely enough to read
    /// as a hand stroke.
    fn sample_poly(points: &[P]) -> Vec<P> {
        let mut out = Vec::new();
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let n = ((a.dist(b) / 3.0).ceil() as usize).max(2);
            for k in 0..n {
                out.push(a.lerp(b, k as f64 / n as f64));
            }
        }
        out.push(points[0]);
        out
    }

    /// A hand's wobble: gentle low-frequency drift plus small jitter,
    /// closing back on itself so the stroke's ends still meet.
    fn hand_wobble(pts: &[P], amp: f64, seed: f64) -> Vec<P> {
        let n = pts.len().max(2) as f64;
        pts.iter()
            .enumerate()
            .map(|(i, p)| {
                let a = i as f64 / (n - 1.0) * TAU;
                let dx = ((a * 3.0 + seed * 1.3).sin() * 0.6 + (a * 9.0 + seed * 2.1).cos() * 0.4) * amp;
                let dy = ((a * 4.0 + seed * 0.7).cos() * 0.6 + (a * 8.0 + seed * 1.9).sin() * 0.4) * amp;
                P::new(p.x + dx, p.y + dy)
            })
            .collect()
    }

    /// A closed ellipse outline with a gentle hand deformation, keeping
    /// its first and last points together.
    fn hand_ellipse(c: P, rx: f64, ry: f64, deg: f64, seed: f64) -> Vec<P> {
        let (s, co) = deg.to_radians().sin_cos();
        (0..=120)
            .map(|k| {
                let a = k as f64 * TAU / 120.0;
                let wob = 1.0
                    + 0.045 * (2.0 * a + seed).sin()
                    + 0.025 * (3.0 * a - seed * 1.7).cos()
                    + 0.015 * (5.0 * a + seed * 0.3).sin();
                let x = rx * wob * a.cos();
                let y = ry * wob * a.sin();
                c + P::new(x * co - y * s, x * s + y * co)
            })
            .collect()
    }

    #[test]
    fn reads_circles_and_ellipses_as_ellipses_not_polygons() {
        for &(rx, ry, deg) in &[
            (100.0, 100.0, 0.0),
            (35.0, 35.0, 0.0),
            (120.0, 65.0, 0.0),
            (110.0, 45.0, 25.0),
            (80.0, 60.0, 70.0),
        ] {
            for seed in 0..12 {
                let pts = hand_wobble(
                    &hand_ellipse(P::new(40.0, -25.0), rx, ry, deg, seed as f64 * 0.9),
                    2.5,
                    seed as f64 * 1.7 + 0.3,
                );
                let sketch = recognize(&pts, 1.0)
                    .unwrap_or_else(|| panic!("no shape for ellipse {rx}x{ry} at {deg}°, seed {seed}"));
                assert_eq!(sketch.kind, SketchKind::Ellipse, "ellipse {rx}x{ry} at {deg}°, seed {seed}");
                let b = bezier::bounds(&sketch.path);
                let c = b.center();
                assert!(c.dist(P::new(40.0, -25.0)) < 6.0, "kept its place: {c:?}");
                let (s, co) = deg.to_radians().sin_cos();
                let half_w = (rx * rx * co * co + ry * ry * s * s).sqrt();
                let half_h = (rx * rx * s * s + ry * ry * co * co).sqrt();
                assert!((b.width() / 2.0 - half_w).abs() / half_w < 0.12, "width {rx}x{ry} at {deg}°: {}", b.width());
                assert!((b.height() / 2.0 - half_h).abs() / half_h < 0.12, "height {rx}x{ry} at {deg}°: {}", b.height());
            }
        }
    }

    #[test]
    fn keeps_a_rotated_rectangle_turned_and_its_size() {
        let rect = [P::new(-120., -70.), P::new(120., -70.), P::new(120., 70.), P::new(-120., 70.)];
        let (s, c) = 30.0_f64.to_radians().sin_cos();
        let spin = |p: P| P::new(p.x * c - p.y * s, p.x * s + p.y * c) + P::new(15.0, -10.0);
        let shape: Vec<P> = rect.iter().map(|&p| spin(p)).collect();
        let pts = hand_wobble(&sample_poly(&shape), 2.5, 4.2);
        let sketch = recognize(&pts, 1.0).expect("rectangle");
        assert_eq!(sketch.kind, SketchKind::Rect);
        assert_eq!(sketch.path[0].anchors.len(), 4);
        let b = bezier::bounds(&sketch.path);
        assert!(b.center().dist(P::new(15.0, -10.0)) < 5.0, "center {:?}", b.center());
        assert!((b.width() - 275.0).abs() < 20.0, "turned bounds width {}", b.width());
        assert!((b.height() - 241.0).abs() < 20.0, "turned bounds height {}", b.height());
        let a = &sketch.path[0].anchors;
        let e = a[1].p - a[0].p;
        let deg = e.y.atan2(e.x).to_degrees().rem_euclid(90.0);
        assert!((deg - 30.0).abs() < 4.0, "still turned 30°: {deg}");
    }

    #[test]
    fn keeps_shapes_that_are_not_close_out_of_the_fits() {
        let d: Vec<P> = (0..=100)
            .map(|k| {
                let t = k as f64 / 100.0;
                if t < 0.5 {
                    P::new(0.0, -100.0 + 200.0 * (t / 0.5))
                } else {
                    let a = FRAC_PI_2 - std::f64::consts::PI * ((t - 0.5) / 0.5);
                    P::new(100.0 * a.cos(), 100.0 * a.sin())
                }
            })
            .collect();
        let bean: Vec<P> = (0..=120)
            .map(|k| {
                let t = k as f64 / 120.0 * TAU;
                let x0 = 100.0 * t.cos();
                let y = 65.0 * t.sin();
                let x = if x0 < 0.0 {
                    x0 + 50.0 * (-(y / (65.0 * 0.6)).powi(2)).exp()
                } else {
                    x0
                };
                P::new(x, y)
            })
            .collect();
        let trapezoid = sample_poly(&[
            P::new(-110.0, 70.0),
            P::new(110.0, 70.0),
            P::new(50.0, -70.0),
            P::new(-50.0, -70.0),
        ]);
        let kite = sample_poly(&[
            P::new(0.0, -80.0),
            P::new(70.0, 0.0),
            P::new(0.0, 180.0),
            P::new(-70.0, 0.0),
        ]);
        for (name, pts) in [("a D", d), ("a bean", bean), ("a trapezoid", trapezoid), ("a kite", kite)] {
            if let Some(sk) = recognize(&pts, 1.0) {
                panic!("{name} should stay smoothed, not become {:?}", sk.kind);
            }
        }
    }

    #[test]
    fn reads_irregular_rectangles_as_rectangles() {
        let base = [P::new(-120., -70.), P::new(120., -70.), P::new(120., 70.), P::new(-120., 70.)];
        for deg in [0.0_f64, 20.0, 65.0] {
            let (sn, cs) = deg.to_radians().sin_cos();
            let rot: Vec<P> = base.iter().map(|&p| P::new(p.x * cs - p.y * sn, p.x * sn + p.y * cs)).collect();
            for amp in [4.0, 8.0] {
                let pts = hand_wobble(&sample_poly(&rot), amp, deg + amp);
                assert_eq!(
                    recognize(&pts, 1.0).expect("a rectangle").kind,
                    SketchKind::Rect,
                    "rotated {deg}°, wobble {amp}"
                );
            }
            // A perspective-skewed or pinched side is still a rectangle.
            for skew in [10.0, 25.0] {
                let shape = [
                    P::new(rot[0].x + skew, rot[0].y + skew * 0.4),
                    P::new(rot[1].x - skew, rot[1].y + skew * 0.2),
                    P::new(rot[2].x - skew * 0.4, rot[2].y - skew * 0.3),
                    P::new(rot[3].x + skew * 0.3, rot[3].y - skew * 0.1),
                ];
                let pts = hand_wobble(&sample_poly(&shape), 3.0, skew + deg);
                assert_eq!(recognize(&pts, 1.0).expect("skewed rectangle").kind, SketchKind::Rect, "skew {skew} at {deg}°");
            }
        }
        for bump in [20.0, 35.0] {
            let dented = [base[0], base[1], P::new(120.0 - bump, 0.0), base[2], base[3]];
            let pts = hand_wobble(&sample_poly(&dented), 3.0, bump);
            assert_eq!(recognize(&pts, 1.0).expect("dented rectangle").kind, SketchKind::Rect, "dent {bump}");
        }
        let mut wire = sample_poly(&base);
        wire.truncate(wire.len() - 15);
        let pts = hand_wobble(&wire, 3.0, 7.2);
        assert_eq!(recognize(&pts, 1.0).expect("open-corner rectangle").kind, SketchKind::Rect);
    }

}

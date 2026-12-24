//! Editable Bézier paths: anchors with in/out handles, as the pen and
//! direct-selection tools see them. Coordinates are whatever the caller uses
//! (design units in the studio); transforms map them exactly.

use crate::geom::{Affine, P, affine_apply};

/// One point of a path, with its two handles (each equal to `p` when the
/// anchor has no handle on that side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub p: P,
    pub h_in: P,
    pub h_out: P,
}

impl Anchor {
    pub fn corner(p: P) -> Anchor {
        Anchor {
            p,
            h_in: p,
            h_out: p,
        }
    }

    pub fn has_handles(&self) -> bool {
        self.h_in != self.p || self.h_out != self.p
    }

    /// Both handles on one line through the anchor (a smooth point).
    pub fn is_smooth(&self) -> bool {
        let (a, b) = (self.h_in - self.p, self.h_out - self.p);
        if a.len() < 1e-9 || b.len() < 1e-9 {
            return false;
        }
        let cross = a.x * b.y - a.y * b.x;
        (cross / (a.len() * b.len())).abs() < 1e-3 && a.dot(b) < 0.0
    }

    fn map(&self, m: Affine) -> Anchor {
        Anchor {
            p: affine_apply(m, self.p),
            h_in: affine_apply(m, self.h_in),
            h_out: affine_apply(m, self.h_out),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubPath {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}

impl SubPath {
    pub fn min_anchors(&self) -> usize {
        if self.closed { 3 } else { 2 }
    }

    /// Segments as (from, to) anchor indices; a closed path has one more,
    /// back to the start.
    pub fn segments(&self) -> Vec<(usize, usize)> {
        let n = self.anchors.len();
        let mut v: Vec<(usize, usize)> = (1..n).map(|k| (k - 1, k)).collect();
        if self.closed && n > 1 {
            v.push((n - 1, 0));
        }
        v
    }

    /// The cubic for segment `a → b`.
    pub fn cubic(&self, a: usize, b: usize) -> [P; 4] {
        let (s, e) = (self.anchors[a], self.anchors[b]);
        [s.p, s.h_out, e.h_in, e.p]
    }
}

/// A path: one or more subpaths (a compound shape, like a ring).
pub type BezPath = Vec<SubPath>;

/// Which anchor: (subpath, anchor).
pub type AnchorRef = (usize, usize);

pub fn cubic_at(c: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    c[0] * (u * u * u) + c[1] * (3.0 * u * u * t) + c[2] * (3.0 * u * t * t) + c[3] * (t * t * t)
}

/// Points along a cubic, for drawing (`n` steps; straight segments use 1).
pub fn sample(c: &[P; 4], n: usize) -> Vec<P> {
    let straight = c[1] == c[0] && c[2] == c[3];
    let n = if straight { 1 } else { n.max(1) };
    (0..=n).map(|k| cubic_at(c, k as f64 / n as f64)).collect()
}

/// Read SVG path data (`d`) into anchors, as drawn (no transform).
pub fn from_svg_d(d: &str) -> BezPath {
    let mut pb = usvg::tiny_skia_path::PathBuilder::new();
    for seg in svgtypes::SimplifyingPathParser::from(d).flatten() {
        use svgtypes::SimplePathSegment as S;
        match seg {
            S::MoveTo { x, y } => pb.move_to(x as f32, y as f32),
            S::LineTo { x, y } => pb.line_to(x as f32, y as f32),
            S::Quadratic { x1, y1, x, y } => pb.quad_to(x1 as f32, y1 as f32, x as f32, y as f32),
            S::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => pb.cubic_to(
                x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32,
            ),
            S::ClosePath => pb.close(),
        }
    }
    match pb.finish() {
        Some(path) => from_usvg(&path, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        None => Vec::new(),
    }
}

/// Read a usvg path (with transform `m` applied) into anchors.
pub fn from_usvg(data: &usvg::tiny_skia_path::Path, m: Affine) -> BezPath {
    use usvg::tiny_skia_path::PathSegment as S;
    let pt = |p: usvg::tiny_skia_path::Point| affine_apply(m, P::new(p.x as f64, p.y as f64));
    let mut out: BezPath = Vec::new();
    let mut cur: Option<SubPath> = None;
    let finish = |cur: &mut Option<SubPath>, out: &mut BezPath, closed: bool| {
        if let Some(mut sp) = cur.take() {
            if closed {
                // A closing segment that ends on the start point: merge them.
                if sp.anchors.len() > 1 {
                    let (first, last) = (sp.anchors[0], *sp.anchors.last().unwrap());
                    if (first.p - last.p).len() < 1e-6 {
                        sp.anchors[0].h_in = last.h_in;
                        sp.anchors.pop();
                    }
                }
                sp.closed = true;
            }
            if !sp.anchors.is_empty() {
                out.push(sp);
            }
        }
    };
    for seg in data.segments() {
        match seg {
            S::MoveTo(p) => {
                finish(&mut cur, &mut out, false);
                cur = Some(SubPath {
                    anchors: vec![Anchor::corner(pt(p))],
                    closed: false,
                });
            }
            S::LineTo(p) => {
                if let Some(sp) = &mut cur {
                    sp.anchors.push(Anchor::corner(pt(p)));
                }
            }
            S::QuadTo(c, p) => {
                if let Some(sp) = &mut cur {
                    let last = sp.anchors.last_mut().unwrap();
                    let (s, c, e) = (last.p, pt(c), pt(p));
                    last.h_out = s + (c - s) * (2.0 / 3.0);
                    sp.anchors.push(Anchor {
                        p: e,
                        h_in: e + (c - e) * (2.0 / 3.0),
                        h_out: e,
                    });
                }
            }
            S::CubicTo(c1, c2, p) => {
                if let Some(sp) = &mut cur {
                    sp.anchors.last_mut().unwrap().h_out = pt(c1);
                    let e = pt(p);
                    sp.anchors.push(Anchor {
                        p: e,
                        h_in: pt(c2),
                        h_out: e,
                    });
                }
            }
            S::Close => finish(&mut cur, &mut out, true),
        }
    }
    finish(&mut cur, &mut out, false);
    out
}

pub fn transform(path: &BezPath, m: Affine) -> BezPath {
    path.iter()
        .map(|sp| SubPath {
            anchors: sp.anchors.iter().map(|a| a.map(m)).collect(),
            closed: sp.closed,
        })
        .collect()
}

/// Write `v` to 3 decimal places, without trailing zeros (and no "-0").
pub fn write_num(out: &mut String, v: f64) {
    write_num_to(out, v, 3);
}

/// [`write_num`], with up to `places` decimals.
fn write_num_to(out: &mut String, v: f64, places: usize) {
    use std::fmt::Write;
    let start = out.len();
    let _ = write!(out, "{v:.places$}");
    if out[start..].contains('.') {
        let keep = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(keep);
    }
    if &out[start..] == "-0" {
        out.truncate(start);
        out.push('0');
    }
}

/// SVG path data. Straight segments are written as lines.
pub fn to_svg_d(path: &BezPath) -> String {
    to_svg_d_to(path, 3)
}

/// [`to_svg_d`], its numbers with up to `places` decimals.
pub fn to_svg_d_to(path: &BezPath, places: usize) -> String {
    let mut d = String::new();
    let xy = |d: &mut String, p: P| {
        write_num_to(d, p.x, places);
        d.push(' ');
        write_num_to(d, p.y, places);
    };
    for sp in path {
        let Some(first) = sp.anchors.first() else {
            continue;
        };
        d.push('M');
        xy(&mut d, first.p);
        d.push(' ');
        for (a, b) in sp.segments() {
            let c = sp.cubic(a, b);
            if c[1] == c[0] && c[2] == c[3] {
                if b == 0 {
                    break; // closing line: Z draws it
                }
                d.push('L');
                xy(&mut d, c[3]);
                d.push(' ');
            } else {
                d.push('C');
                xy(&mut d, c[1]);
                d.push(' ');
                xy(&mut d, c[2]);
                d.push(' ');
                xy(&mut d, c[3]);
                d.push(' ');
            }
        }
        if sp.closed {
            d.push_str("Z ");
        }
    }
    d.truncate(d.trim_end().len());
    d
}

/// The anchor nearest `q` within `tol`.
pub fn hit_anchor(path: &[SubPath], q: P, tol: f64) -> Option<AnchorRef> {
    let mut best: Option<(f64, AnchorRef)> = None;
    for (s, sp) in path.iter().enumerate() {
        for (k, a) in sp.anchors.iter().enumerate() {
            let d = (a.p - q).len();
            if d <= tol && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, (s, k)));
            }
        }
    }
    best.map(|(_, r)| r)
}

const CHORDS: usize = 48;

// Keep the same chords and tie order as a full scan. For a monotone
// coordinate only chords straddling the pick interval can qualify.
// Search the actual sample endpoints, increasing or decreasing.
fn candidate_chords(c: &[P; 4], q: P, radius: f64) -> (usize, usize) {
    let (mut first, mut end) = (0, CHORDS);
    let mut trim = |v: [f64; 4], target: f64| {
        let [a, b, c, d] = v;
        let sign = if a <= b && b <= c && c <= d {
            1.
        } else if a >= b && b >= c && c >= d {
            -1.
        } else {
            return false;
        };
        if (a - d).abs() <= 2. * radius {
            return false;
        }
        // Leave a rounding margin when the query is on an endpoint.
        let pad = radius + 1e-12 * (1. + a.abs() + d.abs());
        let (low, high) = (sign * target - pad, sign * target + pad);
        let sample = |k: usize| {
            let t = k as f64 / CHORDS as f64;
            let u = 1. - t;
            sign * (a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t))
        };
        // Both searches usually share all but their last step.
        while first + 1 < end {
            let mid = (first + end) / 2;
            let value = sample(mid);
            if value < low {
                first = mid;
            } else if value > high {
                end = mid;
            } else {
                let mut right = mid;
                while first + 1 < right {
                    let k = (first + right) / 2;
                    if sample(k) < low {
                        first = k
                    } else {
                        right = k
                    }
                }
                let mut left = mid;
                while left + 1 < end {
                    let k = (left + end) / 2;
                    if sample(k) > high { end = k } else { left = k }
                }
                break;
            }
        }
        true
    };
    if !trim(c.map(|p| p.x), q.x) {
        trim(c.map(|p| p.y), q.y);
    }
    (first, end)
}

/// The nearest point on the outline within `tol`: (subpath, segment start
/// anchor, t along the segment).
pub fn hit_segment(path: &[SubPath], q: P, tol: f64) -> Option<(usize, usize, f64)> {
    let mut best: Option<(f64, (usize, usize, f64))> = None;
    for (s, sp) in path.iter().enumerate() {
        let n = sp.anchors.len();
        if n < 2 {
            continue;
        }
        for a in 0..if sp.closed { n } else { n - 1 } {
            let b = if a + 1 == n { 0 } else { a + 1 };
            let c = sp.cubic(a, b);
            // (A curve lies within the box round its four control points:
            // one further off than `tol` has nothing to find, and with an
            // object's needle points to look through, that's nearly all.)
            let (lo, hi) = c.iter().fold((c[0], c[0]), |(lo, hi), p| {
                (P::new(lo.x.min(p.x), lo.y.min(p.y)), P::new(hi.x.max(p.x), hi.y.max(p.y)))
            });
            if q.x < lo.x - tol || q.x > hi.x + tol || q.y < lo.y - tol || q.y > hi.y + tol {
                continue;
            }
            // A straight segment (both handles on their anchors): `q`
            // dropped onto the line, rather than the curve walked. That
            // says how far along the line it is, `u`; what's asked for is
            // the curve's own parameter (`split` and `bend_segment` take
            // it), and the curve is 3t² − 2t³ of the way along at `t`:
            // this is that, solved for `t`.
            if c[1] == c[0] && c[2] == c[3] {
                let d = c[3] - c[0];
                let u = if d.dot(d) > 1e-12 {
                    ((q - c[0]).dot(d) / d.dot(d)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = (c[0] + d * u - q).len();
                if dist <= tol && best.is_none_or(|(bd, _)| dist < bd) {
                    let t = 0.5 - ((1.0 - 2.0 * u).asin() / 3.0).sin();
                    best = Some((dist, (s, a, t.clamp(0.0, 1.0))));
                }
                continue;
            }
            let radius = best.map_or(tol, |(d, _)| d);
            let (first, end) = candidate_chords(&c, q, radius);
            let mut next = cubic_at(&c, first as f64 / CHORDS as f64);
            for k in first..end {
                let (t0, t1) = (k as f64 / CHORDS as f64, (k + 1) as f64 / CHORDS as f64);
                let p0 = next;
                let p1 = cubic_at(&c, t1);
                next = p1;
                let d = p1 - p0;
                let u = if d.dot(d) > 1e-12 {
                    ((q - p0).dot(d) / d.dot(d)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = (p0 + d * u - q).len();
                if dist <= tol && best.is_none_or(|(bd, _)| dist < bd) {
                    best = Some((dist, (s, a, t0 + (t1 - t0) * u)));
                }
            }
        }
    }
    best.map(|(_, r)| r)
}

/// Add an anchor on segment `a → a+1` at `t` without changing the shape.
/// Returns the new anchor.
/// Bend the segment from anchor `a` of `sp` to the next so that its point
/// at `t` moves by `delta` (Illustrator's segment drag): both inner handles
/// move. With `keep_smooth`, smooth anchors stay smooth (the handle on the
/// other side turns with the one moved, keeping its length).
pub fn bend_segment(sp: &mut SubPath, a: usize, t: f64, delta: P, keep_smooth: bool) {
    let n = sp.anchors.len();
    if n < 2 {
        return;
    }
    let b = (a + 1) % n;
    let t = t.clamp(0.08, 0.92);
    // B(t) moves 3t(1-t) times as far as the inner control points.
    let v = delta * (1.0 / (3.0 * t * (1.0 - t)));
    let bend = |anchor: &mut Anchor, out: bool| {
        let smooth = anchor.is_smooth();
        if out {
            anchor.h_out = anchor.h_out + v;
        } else {
            anchor.h_in = anchor.h_in + v;
        }
        if smooth && keep_smooth {
            let (moved, other) = if out {
                (anchor.h_out, anchor.h_in)
            } else {
                (anchor.h_in, anchor.h_out)
            };
            let u = moved - anchor.p;
            if u.len() > 1e-9 {
                let turned = anchor.p - u * ((other - anchor.p).len() / u.len());
                if out {
                    anchor.h_in = turned;
                } else {
                    anchor.h_out = turned;
                }
            }
        }
    };
    bend(&mut sp.anchors[a], true);
    bend(&mut sp.anchors[b], false);
}

pub fn split(path: &mut BezPath, s: usize, a: usize, t: f64) -> AnchorRef {
    let sp = &mut path[s];
    let n = sp.anchors.len();
    let b = (a + 1) % n;
    let [p0, p1, p2, p3] = sp.cubic(a, b);
    let lerp = |x: P, y: P| x + (y - x) * t;
    let (q0, q1, q2) = (lerp(p0, p1), lerp(p1, p2), lerp(p2, p3));
    let (r0, r1) = (lerp(q0, q1), lerp(q1, q2));
    let m = lerp(r0, r1);
    sp.anchors[a].h_out = q0;
    sp.anchors[b].h_in = q2;
    let at = a + 1;
    sp.anchors.insert(
        at,
        Anchor {
            p: m,
            h_in: r0,
            h_out: r1,
        },
    );
    (s, at)
}

/// Remove anchors. Subpaths left with too few points go too (an open path
/// needs 2, a closed one 3).
pub fn delete(path: &mut BezPath, which: &[AnchorRef]) {
    let drop: std::collections::HashSet<AnchorRef> = which.iter().copied().collect();
    // An untouched contour may be a valid closed lens made of two cubics.
    // Only apply the point minimum where an anchor was actually removed.
    let mut index = 0;
    path.retain_mut(|sp| {
        let s = index;
        index += 1;
        let mut k = 0;
        sp.anchors.retain(|_| {
            let keep = !drop.contains(&(s, k));
            k += 1;
            keep
        });
        k == sp.anchors.len() || sp.anchors.len() >= sp.min_anchors()
    });
}

/// Smooth handles for anchor `k`, pointing along its neighbours (for
/// converting a corner to a smooth point).
pub fn auto_smooth(sp: &mut SubPath, k: usize) {
    let n = sp.anchors.len();
    if n < 2 {
        return;
    }
    let prev = if k > 0 {
        Some(sp.anchors[k - 1].p)
    } else if sp.closed {
        Some(sp.anchors[n - 1].p)
    } else {
        None
    };
    let next = if k + 1 < n {
        Some(sp.anchors[k + 1].p)
    } else if sp.closed {
        Some(sp.anchors[0].p)
    } else {
        None
    };
    let p = sp.anchors[k].p;
    let dir = match (prev, next) {
        (Some(a), Some(b)) => b - a,
        (Some(a), None) => p - a,
        (None, Some(b)) => b - p,
        _ => return,
    };
    if dir.len() < 1e-9 {
        return;
    }
    let u = dir * (1.0 / dir.len());
    let lin = prev.map_or(0.0, |a| (p - a).len() / 3.0);
    let lout = next.map_or(0.0, |b| (b - p).len() / 3.0);
    sp.anchors[k].h_in = p - u * lin;
    sp.anchors[k].h_out = p + u * lout;
}

/// Join a path being drawn onto an open subpath's end: `drawn`'s last anchor
/// lands on `target`'s start (`at_start`) or end, and the two become one
/// open subpath running through `drawn` into `target`. The joint keeps the
/// handle it arrives with and `target`'s handle leaving it.
pub fn join(drawn: &[Anchor], target: &SubPath, at_start: bool) -> SubPath {
    let t = if at_start {
        target.clone()
    } else {
        reversed(target)
    };
    let mut anchors: Vec<Anchor> = drawn[..drawn.len().saturating_sub(1)].to_vec();
    let mut joint = t.anchors[0];
    if let Some(last) = drawn.last() {
        joint.h_in = last.h_in + (joint.p - last.p);
    }
    anchors.push(joint);
    anchors.extend_from_slice(&t.anchors[1..]);
    SubPath {
        anchors,
        closed: false,
    }
}

/// Polygons (closed rings), such as Pathfinder and Offset results, as smooth
/// paths: turns sharper than 40° stay corners, straight runs stay lines, and
/// the rest is fitted with as few cubics as keep within `tol` of the ring.
/// With `tol` 0 the rings are kept exactly, as corner points.
pub fn from_rings(rings: &[Vec<P>], tol: f64) -> BezPath {
    fitted(rings, tol, fit_ring)
}

/// The same, a side that runs on into a curve drawn as part of the curve.
/// For a stroke's edges, where points thin out along one that hardly bends:
/// kept straight there, it's a stroke that swells and narrows.
pub fn from_flowing_rings(rings: &[Vec<P>], tol: f64) -> BezPath {
    fitted(rings, tol, |r, tol| fit_outline(r, true, tol, 40.0))
}

fn fitted(rings: &[Vec<P>], tol: f64, fit: impl Fn(&[P], f64) -> Option<SubPath>) -> BezPath {
    rings
        .iter()
        .filter(|r| r.len() >= 3)
        .filter_map(|r| {
            if tol <= 0.0 {
                return Some(SubPath {
                    anchors: r.iter().map(|&p| Anchor::corner(p)).collect(),
                    closed: true,
                });
            }
            fit(r, tol)
        })
        .filter(|sp| sp.anchors.len() >= 2)
        .collect()
}

/// How far (design units) a side between two turns may stand off the curve
/// through them, for the two to be points along a curve. More, and it's a
/// straight side: flattening leaves far less.
const SIDE_STANDS_OFF: f64 = 1.0;

/// `ring` as a smooth path, its straight sides kept straight (see
/// [`fit_outline`] for the rest).
///
/// A curve is only held to the points it's fitted to. A hexagon turns as
/// evenly from point to point as a flattened circle, with six points to say
/// it isn't one: its sides came out bulging, by nearly as much again as an
/// appliqué's distance.
fn fit_ring(ring: &[P], tol: f64) -> Option<SubPath> {
    let mut ring = ring.to_vec();
    ring.dedup_by(|a, b| a.dist(*b) <= 1e-9);
    while ring.len() > 1 && ring[0].dist(ring[ring.len() - 1]) <= 1e-9 {
        ring.pop();
    }
    let n = ring.len();
    if n < 3 {
        return None;
    }
    let turn = |i: usize| -> f64 {
        let (a, p, b) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        match (unit(p - a), unit(b - p)) {
            (Some(u), Some(w)) => u.dot(w).clamp(-1.0, 1.0).acos(),
            _ => 0.0,
        }
    };
    let turns: Vec<f64> = (0..n).map(turn).collect();
    // (An arc that turns this much from one end of a side to the other
    // rises from it by an eighth of that times its length.)
    let long = |i: usize| ring[i % n].dist(ring[(i + 1) % n]);
    let straight = |i: usize| {
        // Ends at a corner, or where an arc's steps begin: a large arc's
        // own are all as long, and none turns as far as a corner.
        let ends = |turn: f64, next: usize| turn > STEP_TURNS || long(i) > 3.0 * long(next);
        let (from, to) = (turns[i], turns[(i + 1) % n]);
        ends(from, i + n - 1) && ends(to, i + 1) && long(i) * from.max(to) / 8.0 > SIDE_STANDS_OFF
    };
    let sides: Vec<usize> = (0..n).filter(|&i| straight(i)).collect();
    let Some(&first) = sides.first() else {
        return fit_outline(&ring, true, tol, 40.0);
    };
    let along = |i: usize| (ring[(i + 1) % n] - ring[i % n]).norm();
    let mut cubics: Vec<[P; 4]> = Vec::new();
    for (k, &side) in sides.iter().enumerate() {
        let (a, b) = (ring[side], ring[(side + 1) % n]);
        cubics.push([a, a, b, b]);
        // What's between this side and the next, leaving the one and coming
        // to the other the way they go where that's all but how it lies.
        let next = sides.get(k + 1).copied().unwrap_or(first + n);
        let run: Vec<P> = (side + 1..=next).map(|i| ring[i % n]).collect();
        let goes_on = |way: P, i: usize| Some(way).filter(|w| w.dot(along(i)) > SIDE_GOES_ON);
        let ends = [goes_on(along(side), side + 1), goes_on(along(next), next + n - 1)];
        if let Some(curve) = fit_outline_from(&run, false, tol, 40.0, ends) {
            cubics.extend(curve.segments().into_iter().map(|(a, b)| curve.cubic(a, b)));
        }
    }
    let sp = anchors_from_cubics(&cubics, true);
    (sp.anchors.len() >= 2).then_some(sp)
}

/// The most (radians, 26 degrees) one step of a large arc turns from the
/// last: see [`crate::boolean::offset_round`].
const STEP_TURNS: f64 = 0.45;

/// How near a curve's direction where it meets a straight side is the side's
/// own (a cosine: 16 degrees, more than half a step of an arc), for the one
/// to run smoothly into the other.
const SIDE_GOES_ON: f64 = 0.96;

/// Fewer points, smooth curves (Illustrator's Simplify): each subpath is
/// refitted within `tol`, keeping the corners sharper than 30°, and never
/// gets more points than it had.
pub fn simplify(path: &BezPath, tol: f64) -> BezPath {
    let tol = tol.max(1e-6);
    let mut out = Vec::new();
    for sp in path {
        let segs: Vec<[P; 4]> = sp
            .segments()
            .into_iter()
            .map(|(a, b)| sp.cubic(a, b))
            .collect();
        let n = segs.len();
        if n == 0 {
            out.push(sp.clone());
            continue;
        }
        let turn = |a: &[P; 4], b: &[P; 4]| {
            end_tangent(a)
                .dot(start_tangent(b))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees()
        };
        // Corners split the fit: segment indices where a run starts.
        let mut starts: Vec<usize> = (1..n)
            .filter(|&k| turn(&segs[k - 1], &segs[k]) > 30.0)
            .collect();
        let closed = sp.closed;
        let mut order: Vec<usize> = (0..n).collect();
        let mut has_corner = !starts.is_empty();
        if closed {
            // Start the loop at a corner, so no fit runs across one.
            let k = (0..n).find(|&k| turn(&segs[(k + n - 1) % n], &segs[k]) > 30.0);
            if let Some(k) = k {
                has_corner = true;
                order.rotate_left(k);
                starts = (1..n)
                    .filter(|&i| turn(&segs[order[i - 1]], &segs[order[i]]) > 30.0)
                    .collect();
            }
        }
        starts.insert(0, 0);
        starts.push(n);
        let mut cubics: Vec<[P; 4]> = Vec::new();
        for w in starts.windows(2) {
            let piece: Vec<[P; 4]> = order[w[0]..w[1]].iter().map(|&k| segs[k]).collect();
            if piece.is_empty() {
                continue;
            }
            let mut pts: Vec<P> = Vec::new();
            for (k, c) in piece.iter().enumerate() {
                let len = cubic_len(c);
                let m = ((len / (tol * 0.5)).ceil() as usize).clamp(4, 256);
                let s = sample_n(c, m);
                pts.extend(if k == 0 { &s[..] } else { &s[1..] });
            }
            let (mut t0, mut t1) = (
                start_tangent(&piece[0]),
                end_tangent(&piece[piece.len() - 1]),
            );
            if closed && !has_corner {
                // A loop without corners: one tangent where it closes.
                let t = unit(t0 + t1).unwrap_or(t0);
                (t0, t1) = (t, t);
            }
            for c in fit_cubics(&pts, t0, t1, tol) {
                cubics.push(if is_straight(&c, tol * 0.02) {
                    [c[0], c[0], c[3], c[3]]
                } else {
                    c
                });
            }
        }
        let fitted = anchors_from_cubics(&cubics, closed);
        // Simplify never adds points.
        if fitted.anchors.len() <= sp.anchors.len() && fitted.anchors.len() >= 2 {
            out.push(fitted);
        } else {
            out.push(sp.clone());
        }
    }
    out
}

// ------------------------------------------------------------ corners
//
// Rounded, inverted-round and chamfered corners on any path (Illustrator's
// Live Corners, cut into the path), after VectorCraft's
// `geom/src/corners.rs` (MIT OR Apache-2.0). A corner is an anchor that
// isn't smooth, where two sides (straight or curved) meet at an angle. Its
// cut meets each side `setback` from the corner; radii are fitted so the cuts
// of neighbouring corners never pass each other, and curved sides are
// trimmed to what the cuts leave of them.

const CEPS: f64 = 1e-9;

/// How a corner is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum CornerKind {
    /// An arc tangent to both sides.
    #[default]
    Round,
    /// An arc centred on the corner (a scoop).
    Inverted,
    /// A straight cut.
    Chamfer,
}

fn is_straight_side(c: &[P; 4]) -> bool {
    c[1].dist(c[0]) <= CEPS && c[2].dist(c[3]) <= CEPS
}

/// Arc length along a cubic, from a table of `n` chords.
fn arclen_table(c: &[P; 4], n: usize) -> Vec<f64> {
    let pts = sample_n(c, n);
    let mut acc = vec![0.0];
    for w in pts.windows(2) {
        acc.push(acc[acc.len() - 1] + w[0].dist(w[1]));
    }
    acc
}

/// A cubic split at `t`: (before, after).
pub fn split_cubic(c: &[P; 4], t: f64) -> ([P; 4], [P; 4]) {
    let l = |a: P, b: P| a.lerp(b, t);
    let (p01, p12, p23) = (l(c[0], c[1]), l(c[1], c[2]), l(c[2], c[3]));
    let (p012, p123) = (l(p01, p12), l(p12, p23));
    let m = l(p012, p123);
    ([c[0], p01, p012, m], [m, p123, p23, c[3]])
}

/// The part of a cubic between `t0` and `t1`.
pub(crate) fn subsegment(c: &[P; 4], t0: f64, t1: f64) -> [P; 4] {
    if t1 <= CEPS {
        return [c[0]; 4];
    }
    let (left, _) = split_cubic(c, t1.min(1.0));
    let u = (t0 / t1).clamp(0.0, 1.0);
    split_cubic(&left, u).1
}

fn deriv_at(c: &[P; 4], t: f64) -> P {
    let s = 1.0 - t;
    (c[1] - c[0]) * (3.0 * s * s) + (c[2] - c[1]) * (6.0 * s * t) + (c[3] - c[2]) * (3.0 * t * t)
}

/// A side of a corner: the segment from the corner to its neighbour, as a
/// cubic leaving the corner.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    c: [P; 4],
}

impl Side {
    fn direction(&self) -> Option<P> {
        let c = self.c;
        [c[1], c[2], c[3]]
            .into_iter()
            .map(|q| q - c[0])
            .find(|d| d.len() > CEPS)
            .map(|d| d * (1.0 / d.len()))
    }
    fn length(&self) -> f64 {
        if is_straight_side(&self.c) {
            self.c[0].dist(self.c[3])
        } else {
            *arclen_table(&self.c, 128).last().unwrap_or(&0.0)
        }
    }
    /// The parameter `s` along the side from the corner, the point there,
    /// and the direction the side runs on in.
    fn at_length(&self, s: f64, u: P) -> (f64, P, P) {
        let c = self.c;
        if is_straight_side(&c) {
            let len = c[0].dist(c[3]);
            let t = if len > CEPS {
                (s / len).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return (t, c[0] + u * s, u);
        }
        let n = 128;
        let table = arclen_table(&c, n);
        let k = table.partition_point(|&l| l < s).clamp(1, n);
        let (l0, l1) = (table[k - 1], table[k]);
        let f = if l1 > l0 { (s - l0) / (l1 - l0) } else { 0.0 };
        let t = ((k - 1) as f64 + f.clamp(0.0, 1.0)) / n as f64;
        let d = deriv_at(&c, t);
        let dir = if d.len() > CEPS {
            d * (1.0 / d.len())
        } else {
            u
        };
        (t, cubic_at(&c, t), dir)
    }
}

/// A corner a cut can round: (subpath, anchor), where the sides meet, the
/// unit directions they leave in (towards the previous anchor, then the
/// next), and their lengths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at_ref: AnchorRef,
    pub at: P,
    pub u: P,
    pub v: P,
    pub lu: f64,
    pub lv: f64,
    side_u: Side,
    side_v: Side,
    before: AnchorRef,
    after: AnchorRef,
}

impl Corner {
    fn of(sp: &SubPath, s: usize, i: usize) -> Option<Corner> {
        let n = sp.anchors.len();
        let (prev_i, next_i) = if sp.closed {
            ((i + n - 1) % n, (i + 1) % n)
        } else {
            (i.checked_sub(1)?, i + 1)
        };
        let (a, prev, next) = (
            sp.anchors.get(i)?,
            sp.anchors.get(prev_i)?,
            sp.anchors.get(next_i)?,
        );
        if a.is_smooth() {
            return None;
        }
        let side_u = Side {
            c: [a.p, a.h_in, prev.h_out, prev.p],
        };
        let side_v = Side {
            c: [a.p, a.h_out, next.h_in, next.p],
        };
        let (u, v) = (side_u.direction()?, side_v.direction()?);
        let (lu, lv) = (side_u.length(), side_v.length());
        if !(lu > CEPS && lv > CEPS && lu.is_finite() && lv.is_finite()) {
            return None;
        }
        let c = Corner {
            at_ref: (s, i),
            at: a.p,
            u,
            v,
            lu,
            lv,
            side_u,
            side_v,
            before: (s, prev_i),
            after: (s, next_i),
        };
        (c.sin() > 1e-6).then_some(c)
    }
    pub fn cos(&self) -> f64 {
        self.u.dot(self.v)
    }
    pub fn sin(&self) -> f64 {
        cross(self.u, self.v).abs()
    }
    /// How far along each side a round cut of radius `r` meets it.
    pub fn setback(&self, r: f64) -> f64 {
        r * (1.0 + self.cos()) / self.sin()
    }
    pub fn radius_at_setback(&self, s: f64) -> f64 {
        s * self.sin() / (1.0 + self.cos())
    }
    /// The largest radius, its cut reaching halfway along the shorter side.
    pub fn max_radius(&self) -> f64 {
        self.radius_at_setback(self.lu.min(self.lv) / 2.0)
    }
    /// The largest radius when the neighbours' cuts reach `before` and
    /// `after` along the sides: halfway, or on up to where they begin.
    fn max_radius_beside(&self, before: f64, after: f64) -> f64 {
        let room = |len: f64, other: f64| (len - other.max(0.0)).max(len / 2.0);
        self.radius_at_setback(room(self.lu, before).min(room(self.lv, after)))
    }
    /// The point `k` along the bisector (in u + v): a round cut of radius `r`
    /// is centred at `k = r / sin`.
    pub fn on_bisector(&self, k: f64) -> P {
        self.at + (self.u + self.v) * k
    }
    /// How much the radius grows when a widget on the bisector moves by `d`.
    pub fn radius_change(&self, d: P) -> f64 {
        d.dot(self.u + self.v) * self.sin() / (2.0 + 2.0 * self.cos())
    }

    fn cut(&self, radius: f64, kind: CornerKind) -> Cut {
        let s = self.setback(radius);
        let (tu, start, du) = self.side_u.at_length(s, self.u);
        let (tv, end, dv) = self.side_v.at_length(s, self.v);
        let cos = du.dot(dv);
        let (h_out, h_in) = match kind {
            CornerKind::Round => {
                let (hu, hv) = self.round_handles(radius, (start, du), (end, dv));
                (start - du * hu, end - dv * hv)
            }
            CornerKind::Inverted => {
                let h = s * arc_handle(cos);
                (start + square_to(du, dv) * h, end + square_to(dv, du) * h)
            }
            CornerKind::Chamfer => (start, end),
        };
        Cut {
            tu,
            tv,
            start,
            h_out,
            h_in,
            end,
        }
    }

    /// Handle lengths of a round cut. Between straight sides, the arc's; a
    /// curved side has turned by the time the cut meets it, so each handle is
    /// the share an arc takes of its tangent up to where the tangents cross.
    fn round_handles(&self, radius: f64, (start, du): (P, P), (end, dv): (P, P)) -> (f64, f64) {
        let cos = du.dot(dv);
        let arc = arc_handle(-cos);
        if is_straight_side(&self.side_u.c) && is_straight_side(&self.side_v.c) {
            return (radius * arc, radius * arc);
        }
        let (cr, w) = (cross(du, dv), start - end);
        let (a, b) = (cross(w, dv) / cr, cross(w, du) / cr);
        if cr.abs() > 1e-6 && a > CEPS && b > CEPS && a.is_finite() && b.is_finite() {
            let share = arc * (1.0 - cos) / cr.abs();
            (a * share, b * share)
        } else {
            let third = start.dist(end) / 3.0;
            (third, third)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Cut {
    tu: f64,
    tv: f64,
    start: P,
    h_out: P,
    h_in: P,
    end: P,
}

/// The unit direction square to unit `a`, on `b`'s side.
fn square_to(a: P, b: P) -> P {
    let w = b - a * a.dot(b);
    let l = w.len();
    if l > CEPS {
        w * (1.0 / l)
    } else {
        P::default()
    }
}

/// Handle length per unit radius of a cubic arc spanning an angle with
/// cosine `cos`: 4/3 · tan(angle / 4).
fn arc_handle(cos: f64) -> f64 {
    if cos.abs() < 1e-12 {
        return KAPPA;
    }
    let cos = cos.clamp(-1.0, 1.0);
    let (sin_half, cos_half) = (
        ((1.0 - cos) / 2.0).max(0.0).sqrt(),
        ((1.0 + cos) / 2.0).max(0.0).sqrt(),
    );
    4.0 / 3.0 * sin_half / (1.0 + cos_half)
}

/// The corners of `path` that can be cut, in anchor order.
pub fn path_corners(path: &BezPath) -> Vec<Corner> {
    path.iter()
        .enumerate()
        .flat_map(|(s, sp)| (0..sp.anchors.len()).filter_map(move |i| Corner::of(sp, s, i)))
        .collect()
}

/// The radius each corner gets when `radius(corner)` is asked of it: no
/// more than its sides have room for beside its neighbours' cuts.
fn fit_radii(corners: &[Corner], radius: &impl Fn(AnchorRef) -> f64) -> Vec<(AnchorRef, f64)> {
    let find = |r: AnchorRef| corners.iter().find(|c| c.at_ref == r);
    let asked = |r: AnchorRef| find(r).map_or(0.0, |c| c.setback(radius(r).max(0.0)));
    corners
        .iter()
        .map(|c| {
            let own = radius(c.at_ref).max(0.0);
            (
                c.at_ref,
                own.min(c.max_radius_beside(asked(c.before), asked(c.after))),
            )
        })
        .collect()
}

/// The radius [`cut_corners`] really gives each corner of `path`.
pub fn fitted_radii(path: &BezPath, radius: impl Fn(AnchorRef) -> f64) -> Vec<(AnchorRef, f64)> {
    fit_radii(&path_corners(path), &radius)
}

/// The radius [`cut_corners`] really gives the corner at `at` (what a
/// readout should say: asking for more than fits changes nothing).
pub fn fitted_radius(path: &BezPath, radius: impl Fn(AnchorRef) -> f64, at: AnchorRef) -> f64 {
    fit_radii(&path_corners(path), &radius)
        .into_iter()
        .find(|(r, _)| *r == at)
        .map_or(0.0, |(_, r)| r)
}

/// `path` with its corners cut: `radius(corner)` gives each one's radius
/// (0: leave it), fitted so that neighbouring cuts never pass each other.
pub fn cut_corners(path: &BezPath, radius: impl Fn(AnchorRef) -> f64, kind: CornerKind) -> BezPath {
    cut_corners_from(path, radius, kind).0
}

/// [`cut_corners`], and for each anchor of the result (per subpath) the
/// anchor of `path` it comes from: a cut corner's two points both come from
/// that corner.
pub fn cut_corners_from(
    path: &BezPath,
    radius: impl Fn(AnchorRef) -> f64,
    kind: CornerKind,
) -> (BezPath, Vec<Vec<usize>>) {
    let corners = path_corners(path);
    let find = |r: AnchorRef| corners.iter().find(|c| c.at_ref == r);
    let fitted = fit_radii(&corners, &radius);
    let mut out = Vec::with_capacity(path.len());
    let mut sources = Vec::with_capacity(path.len());
    for (s, sp) in path.iter().enumerate() {
        let n = sp.anchors.len();
        let cuts: Vec<Option<Cut>> = (0..n)
            .map(|i| {
                let (_, r) = fitted.iter().find(|(at, _)| *at == (s, i))?;
                let c = find((s, i))?;
                (*r > CEPS).then(|| c.cut(*r, kind))
            })
            .collect();
        // Each segment from anchor j, trimmed to what the cuts at its ends
        // leave: its handles (out of j, into j+1); None when untouched.
        let trimmed: Vec<Option<(P, P)>> = (0..n)
            .map(|j| {
                let k = (j + 1) % n;
                if k == 0 && !sp.closed {
                    return None;
                }
                let (a, b) = (sp.anchors[j], sp.anchors[k]);
                let (from, to) = (cuts[j], cuts[k]);
                if from.is_none() && to.is_none() {
                    return None;
                }
                if a.h_out == a.p && b.h_in == b.p {
                    return Some((from.map_or(a.p, |c| c.end), to.map_or(b.p, |c| c.start)));
                }
                let (s0, s1) = (from.map_or(0.0, |c| c.tv), to.map_or(1.0, |c| 1.0 - c.tu));
                let sub = subsegment(&[a.p, a.h_out, b.h_in, b.p], s0, s1.max(s0));
                Some((sub[1], sub[2]))
            })
            .collect();
        let mut anchors = Vec::with_capacity(n + 4);
        let mut from = Vec::with_capacity(n + 4);
        let mut closing = None;
        for (i, a) in sp.anchors.iter().enumerate() {
            let h_in = if i > 0 || sp.closed {
                trimmed[(i + n - 1) % n].map_or(a.h_in, |(_, h)| h)
            } else {
                a.h_in
            };
            let h_out = trimmed[i].map_or(a.h_out, |(h, _)| h);
            match cuts[i] {
                Some(c) => {
                    let start = Anchor {
                        p: c.start,
                        h_in,
                        h_out: c.h_out,
                    };
                    let end = Anchor {
                        p: c.end,
                        h_in: c.h_in,
                        h_out,
                    };
                    if i == 0 && sp.closed {
                        closing = Some(start);
                    } else {
                        anchors.push(start);
                        from.push(i);
                    }
                    anchors.push(end);
                    from.push(i);
                }
                None => {
                    anchors.push(Anchor {
                        p: a.p,
                        h_in,
                        h_out,
                    });
                    from.push(i);
                }
            }
        }
        if let Some(a) = closing {
            anchors.push(a);
            from.push(0);
        }
        out.push(SubPath {
            anchors,
            closed: sp.closed,
        });
        sources.push(from);
    }
    (out, sources)
}

/// A path whose corners stay live, after VectorCraft's Live Corners
/// (`doc/src/corners.rs`, MIT OR Apache-2.0): the outline as it was before
/// any corner was rounded, and the radius each of its anchors' corners is
/// rounded with (0: left sharp). The path as drawn is cut from the two
/// ([`LiveCorners::path`]), so a rounded corner can be rounded more, or
/// less, or made sharp again.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveCorners {
    pub base: BezPath,
    /// A radius for every anchor of `base`, subpath by subpath.
    pub radii: Vec<Vec<f64>>,
}

impl LiveCorners {
    /// `path` with no corner rounded.
    pub fn plain(path: BezPath) -> LiveCorners {
        let radii = path.iter().map(|sp| vec![0.0; sp.anchors.len()]).collect();
        LiveCorners { base: path, radii }
    }

    /// The radius asked of the corner at `at` (it may be drawn with less:
    /// [`LiveCorners::drawn`]).
    pub fn radius(&self, (s, k): AnchorRef) -> f64 {
        self.radii
            .get(s)
            .and_then(|r| r.get(k))
            .copied()
            .unwrap_or(0.0)
    }

    pub fn set_radius(&mut self, (s, k): AnchorRef, radius: f64) {
        if let Some(r) = self.radii.get_mut(s).and_then(|r| r.get_mut(k)) {
            *r = radius.max(0.0);
        }
    }

    /// The radius the corner at `at` is drawn with: its own, no larger
    /// than its sides have room for.
    pub fn drawn(&self, at: AnchorRef) -> f64 {
        fitted_radius(&self.base, |r| self.radius(r), at)
    }

    /// No corner is rounded: the path is its outline.
    pub fn is_plain(&self) -> bool {
        self.radii.iter().flatten().all(|r| *r <= 0.0)
    }

    /// The path as drawn.
    pub fn path(&self) -> BezPath {
        cut_corners(&self.base, |r| self.radius(r), CornerKind::Round)
    }

    /// The path as drawn, and the anchor of `base` each of its anchors
    /// comes from ([`cut_corners_from`]).
    pub fn path_from(&self) -> (BezPath, Vec<Vec<usize>>) {
        cut_corners_from(&self.base, |r| self.radius(r), CornerKind::Round)
    }

    /// These corners after the path as drawn, `was`, was edited into `is`
    /// (the same points, some moved or with other handles), still live: the
    /// uncut outline edited as the drawn one was, to be cut again. `from`:
    /// the anchor of `base` each drawn point comes from. Moving either
    /// point of a rounded corner moves the corner. None where the edit
    /// can't be told of the uncut outline: one that bends a round, or a
    /// side that runs into one.
    pub fn carried(&self, from: &[Vec<usize>], was: &[SubPath], is: &[SubPath]) -> Option<LiveCorners> {
        let n = self.base.len();
        if self.is_plain() || from.len() != n || was.len() != n || is.len() != n {
            return None;
        }
        let same = |a: P, b: P| a.dist(b) <= 1e-6;
        let rounded: std::collections::HashSet<AnchorRef> = fitted_radii(&self.base, |r| self.radius(r))
            .into_iter()
            .filter(|(_, r)| *r > CEPS)
            .map(|(at, _)| at)
            .collect();
        let mut now = self.clone();
        for (s, sp) in now.base.iter_mut().enumerate() {
            let (was, is, m) = (&was[s], &is[s], sp.anchors.len());
            if was.closed != is.closed || was.anchors.len() != is.anchors.len() || from[s].len() != was.anchors.len() {
                return None;
            }
            let mut moved: Vec<Option<P>> = vec![None; m];
            for ((a, b), &i) in was.anchors.iter().zip(&is.anchors).zip(&from[s]) {
                if a == b {
                    continue;
                }
                let c = sp.anchors.get_mut(i)?;
                let by = b.p - a.p;
                let h_in = same(b.h_in - b.p, a.h_in - a.p);
                let h_out = same(b.h_out - b.p, a.h_out - a.p);
                if rounded.contains(&(s, i)) {
                    if !(h_in && h_out) || moved[i].is_some_and(|d| !same(d, by)) {
                        return None;
                    }
                    moved[i] = Some(by);
                    continue;
                }
                // (A side that runs into a round is drawn short of its
                // corner: its handles aren't those of the uncut side.)
                let before = (i > 0 || sp.closed).then(|| (s, (i + m - 1) % m));
                let after = (i + 1 < m || sp.closed).then(|| (s, (i + 1) % m));
                let free = |side: Option<AnchorRef>| side.is_none_or(|r| !rounded.contains(&r));
                if !(h_in || free(before)) || !(h_out || free(after)) {
                    return None;
                }
                *c = Anchor {
                    p: c.p + by,
                    h_in: if h_in { c.h_in + by } else { b.h_in },
                    h_out: if h_out { c.h_out + by } else { b.h_out },
                };
            }
            for (c, by) in sp.anchors.iter_mut().zip(moved) {
                if let Some(by) = by {
                    *c = Anchor { p: c.p + by, h_in: c.h_in + by, h_out: c.h_out + by };
                }
            }
        }
        Some(now)
    }

    /// These corners with a point added at `p`, on the side of the uncut
    /// outline that begins at anchor `i` of subpath `s`, and which anchor
    /// it is. None where `p` isn't on that side (it's on a round).
    pub fn with_point(&self, (s, i): AnchorRef, p: P) -> Option<(LiveCorners, AnchorRef)> {
        let sp = self.base.get(s)?;
        let j = match i + 1 {
            j if j < sp.anchors.len() => j,
            _ if sp.closed => 0,
            _ => return None,
        };
        let side = [SubPath {
            anchors: vec![*sp.anchors.get(i)?, sp.anchors[j]],
            closed: false,
        }];
        let (_, _, t) = hit_segment(&side, p, 0.05)?;
        let mut now = self.clone();
        // (Rounds held back for want of room keep the radius they're drawn
        // with: a point between two of them would give each the room the
        // other had, and the outline would move as the point went in.)
        for (k, r) in now.radii.get_mut(s)?.iter_mut().enumerate() {
            let drawn = self.drawn((s, k));
            if drawn < *r {
                *r = drawn;
            }
        }
        let at = split(&mut now.base, s, i, t);
        now.radii.get_mut(s)?.insert(at.1, 0.0);
        Some((now, at))
    }

    /// These corners without the anchors `which` of the uncut outline
    /// (None when too few are left of a subpath some stay of).
    pub fn without(&self, which: &[AnchorRef]) -> Option<LiveCorners> {
        let mut now = LiveCorners { base: Vec::new(), radii: Vec::new() };
        for (s, (sp, radii)) in self.base.iter().zip(&self.radii).enumerate() {
            let left: Vec<usize> = (0..sp.anchors.len()).filter(|&k| !which.contains(&(s, k))).collect();
            if left.len() == sp.anchors.len() || left.len() >= sp.min_anchors() {
                now.base.push(SubPath {
                    anchors: left.iter().map(|&k| sp.anchors[k]).collect(),
                    closed: sp.closed,
                });
                now.radii.push(left.iter().map(|&k| radii.get(k).copied().unwrap_or(0.0)).collect());
            } else if !left.is_empty() {
                return None;
            }
        }
        (!now.base.is_empty()).then_some(now)
    }
}

// ------------------------------------------------------------ freehand

/// A freehand stroke (pointer samples) as a smooth open path, after
/// VectorCraft's Paintbrush (`fit_freehand`, MIT OR Apache-2.0): samples
/// closer than a third of `tol` are dropped, `smooth` relaxation passes take
/// out the hand's jitter (ends fixed), turns sharper than ~100° stay corners,
/// and the rest is fitted with as few curves as keep within `tol`. With
/// `closed`, the end joins the start.
pub fn fit_stroke(samples: &[P], tol: f64, smooth: usize, closed: bool) -> Option<SubPath> {
    let tol = tol.max(1e-3);
    let min = tol / 3.0;
    let mut pts: Vec<P> = Vec::with_capacity(samples.len());
    for &p in samples {
        if pts.last().is_none_or(|q: &P| q.dist(p) >= min) {
            pts.push(p);
        }
    }
    // The last sample always ends the stroke.
    if let (Some(&end), true) = (samples.last(), pts.len() > 1) {
        let n = pts.len();
        pts[n - 1] = end;
    } else if samples.len() > 1 {
        pts.push(samples[samples.len() - 1]);
    }
    if closed && pts.len() > 2 && pts[0].dist(pts[pts.len() - 1]) < tol * 4.0 {
        pts.pop();
    }
    let n = pts.len();
    if n < 2 {
        return None;
    }
    // Corners: where the stroke doubles back (turn over ~100°), measured
    // across two samples so jitter doesn't count.
    let turn_at = |pts: &[P], i: usize| -> f64 {
        let m = pts.len();
        let (a, b) = if closed {
            (pts[(i + m - 2) % m], pts[(i + 2) % m])
        } else {
            if i < 2 || i + 2 >= m {
                return 0.0;
            }
            (pts[i - 2], pts[i + 2])
        };
        match (unit(pts[i] - a), unit(b - pts[i])) {
            (Some(u), Some(w)) => u.dot(w).clamp(-1.0, 1.0).acos().to_degrees(),
            _ => 0.0,
        }
    };
    let corner: Vec<bool> = (0..n)
        .map(|i| {
            let t = turn_at(&pts, i);
            t > 100.0
                && (1..=2)
                    .all(|d| t >= turn_at(&pts, (i + d) % n) && t >= turn_at(&pts, (i + n - d) % n))
        })
        .collect();
    // Relax: each point toward the middle of its neighbours (not the ends or
    // corners), a few times.
    for _ in 0..smooth {
        let prev = pts.clone();
        for i in 0..n {
            if corner[i] || (!closed && (i == 0 || i + 1 == n)) {
                continue;
            }
            let (a, b) = (prev[(i + n - 1) % n], prev[(i + 1) % n]);
            pts[i] = prev[i] * 0.5 + (a + b) * 0.25;
        }
    }
    let mut cuts: Vec<usize> = (0..n).filter(|&i| corner[i]).collect();
    let mut cubics: Vec<[P; 4]> = Vec::new();
    let fit = |run: &[P], cubics: &mut Vec<[P; 4]>, t: Option<P>| {
        if run.len() < 2 {
            return;
        }
        let m = run.len();
        let t0 = t
            .or_else(|| unit(run[1.min(m - 1)] - run[0]))
            .unwrap_or(P::new(1.0, 0.0));
        let t1 = t.or_else(|| unit(run[m - 1] - run[m - 2])).unwrap_or(t0);
        for c in fit_cubics(run, t0, t1, tol) {
            cubics.push(if is_straight(&c, tol * 0.05) {
                [c[0], c[0], c[3], c[3]]
            } else {
                c
            });
        }
    };
    if closed {
        if cuts.is_empty() {
            let t = unit(pts[1] - pts[n - 1]);
            let mut run = pts.clone();
            run.push(pts[0]);
            fit(&run, &mut cubics, t);
        } else {
            cuts.push(cuts[0] + n);
            for w in cuts.windows(2) {
                let run: Vec<P> = (w[0]..=w[1]).map(|k| pts[k % n]).collect();
                fit(&run, &mut cubics, None);
            }
        }
    } else {
        cuts.insert(0, 0);
        cuts.push(n - 1);
        cuts.dedup();
        for w in cuts.windows(2) {
            fit(&pts[w[0]..=w[1]], &mut cubics, None);
        }
    }
    let sp = anchors_from_cubics(&cubics, closed);
    (sp.anchors.len() >= 2).then_some(sp)
}

/// A freehand stroke with the hand's wobble taken out of its two ends,
/// after VectorCraft's Pencil (`draw2/gesture/settle.rs`, MIT OR
/// Apache-2.0). As the pointer slows to let go, or has just pressed, it
/// slips a few pixels sideways or back, and the stroke's end would point
/// that way: a satin's flat end turned with it. An end that wobbles is
/// drawn as one straight stretch instead, so it points the way the stroke
/// was going. `tol`: how closely the stroke is followed, `px`: pixels on
/// screen to a unit. The first and the last sample stay where they are, and
/// so does all of a stroke whose ends don't wobble. (Upstream also settles
/// a pause in the middle of a stroke, which turns no end.)
pub fn settle_ends(samples: &[P], tol: f64, px: f64) -> Vec<P> {
    let mut pts = samples.to_vec();
    // How long a stretch is drawn straight: five times the tolerance, 8 to
    // 16 pixels, but no more than a quarter of a short stroke's size (a
    // tick or a small loop keeps its shape).
    let mut size = crate::geom::Bounds::empty();
    samples.iter().for_each(|&p| size.add(p));
    let across = P::new(size.width(), size.height()).len();
    let stretch = ((tol * px * 5.0).clamp(8.0, 16.0) / px).min(across * 0.25);
    let off = (tol * px).clamp(1.0, 3.0) / px;
    if pts.len() < 3 || !(stretch.is_finite() && stretch > 0.0) {
        return pts;
    }
    for _ in 0..2 {
        settle_last(&mut pts, stretch, off);
        pts.reverse();
    }
    pts
}

/// The end of `pts` as one straight stretch, if it wobbles there: from the
/// last point further than `stretch` from the end, or from up to three
/// times as far where those before it lie within `off` of the line.
fn settle_last(pts: &mut Vec<P>, stretch: f64, off: f64) {
    let Some(&end) = pts.last() else { return };
    let Some(near) = pts.iter().rposition(|p| p.dist(end) > stretch) else {
        return;
    };
    // A wobble: a step more than 60° off the way the stretch goes.
    let line = end - pts[near];
    let wobbles = pts[near..].windows(2).any(|w| {
        let step = w[1] - w[0];
        step.dot(line) < 0.5 * step.len() * line.len()
    });
    if !wobbles {
        return;
    }
    let mut from = near;
    for i in (near.saturating_sub(128)..near).rev() {
        let p = pts[i];
        let d = p.dist(end);
        // (A point no further from the end than the one after it turns
        // back: the stretch stops there.)
        if d <= pts[from].dist(end)
            || d > stretch * 3.0
            || pts[from..=near].iter().any(|&q| cross(end - p, q - p).abs() > off * d)
        {
            break;
        }
        from = i;
    }
    // The points past there, dropped onto the line: those that would turn
    // back along it go, and so does any step so short beside its neighbour
    // that a curve fitted through them would run past the end and back.
    let start = pts[from];
    let line = end - start;
    let len = line.len();
    let gap = stretch * 0.125;
    let mut along = 0.0;
    for p in pts.split_off(from + 1) {
        let d = (p - start).dot(line) / len;
        if d >= along + gap && d <= len - gap {
            if (len - d) * 4.0 < d - along {
                break;
            }
            along = d;
            pts.push(start + line * (d / len));
        }
    }
    pts.push(end);
}

// ------------------------------------------------------------ curve fitting
//
// Least-squares cubic fitting: fit one cubic with fixed end tangents,
// reparameterise with Newton steps, split at the worst point (Schneider,
// "An Algorithm for Automatically Fitting Digitized Curves", Graphics Gems).
// Ported from VectorCraft's `pathops/src/fit.rs` (MIT OR Apache-2.0).

const MAX_REPARAM: usize = 6;

fn unit(v: P) -> Option<P> {
    let l = v.len();
    (l > 1e-12 && l.is_finite()).then(|| v * (1.0 / l))
}

fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}

/// The direction a cubic leaves its start (robust to retracted handles).
fn start_tangent(c: &[P; 4]) -> P {
    unit(c[1] - c[0])
        .or_else(|| unit(c[2] - c[0]))
        .or_else(|| unit(c[3] - c[0]))
        .unwrap_or(P::new(1.0, 0.0))
}

/// The direction a cubic arrives at its end (pointing forward).
fn end_tangent(c: &[P; 4]) -> P {
    unit(c[3] - c[2])
        .or_else(|| unit(c[3] - c[1]))
        .or_else(|| unit(c[3] - c[0]))
        .unwrap_or(P::new(1.0, 0.0))
}

fn sample_n(c: &[P; 4], n: usize) -> Vec<P> {
    (0..=n).map(|k| cubic_at(c, k as f64 / n as f64)).collect()
}

fn cubic_len(c: &[P; 4]) -> f64 {
    sample_n(c, 16).windows(2).map(|w| w[0].dist(w[1])).sum()
}

/// A chain of G1-continuous cubics through `pts`, each within `tol` of
/// them. `t0` is the unit tangent leaving the first point, `t1` the one
/// arriving at the last (forward).
pub fn fit_cubics(pts: &[P], t0: P, t1: P, tol: f64) -> Vec<[P; 4]> {
    let mut v: Vec<P> = Vec::with_capacity(pts.len());
    for &p in pts {
        if v.last().is_none_or(|q: &P| q.dist(p) > 1e-12) {
            v.push(p);
        }
    }
    let tol = tol.max(1e-9);
    let mut pieces: Vec<(usize, usize, [P; 4])> = Vec::new();
    if v.len() >= 2 {
        fit_rec(&v, 0, t0, t1, tol, &mut pieces, 0);
    }
    // Splitting where the error is worst can leave two pieces one curve
    // could have drawn: merge neighbours while one fits within `tol`.
    loop {
        let mut merged = false;
        let mut k = 0;
        while k + 1 < pieces.len() {
            let (a, _, ca) = pieces[k];
            let (_, b, cb) = pieces[k + 1];
            let (c, err, _) = fit_single(&v[a..=b], start_tangent(&ca), end_tangent(&cb));
            if err <= tol {
                pieces[k] = (a, b, c);
                pieces.remove(k + 1);
                merged = true;
            } else {
                k += 1;
            }
        }
        if !merged {
            break;
        }
    }
    pieces.into_iter().map(|p| p.2).collect()
}

/// Fit `pts` (starting at index `at` of the whole run), pushing (first
/// index, last index, cubic) pieces.
fn fit_rec(
    pts: &[P],
    at: usize,
    t0: P,
    t1: P,
    tol: f64,
    out: &mut Vec<(usize, usize, [P; 4])>,
    depth: usize,
) {
    let n = pts.len();
    if n == 2 {
        let d = pts[0].dist(pts[1]) / 3.0;
        let c = [pts[0], pts[0] + t0 * d, pts[1] - t1 * d, pts[1]];
        // Two points are a straight stretch, or an arc turning as the
        // tangents do (off it by `sag`): along the tangents only while
        // that keeps within `tol` of so much (a long edge with tangents
        // off it bulges far out), and straight otherwise.
        let sag = sag(3.0 * d, t0.dot(t1).clamp(-1.0, 1.0).acos());
        let strays = (1..8).any(|k| {
            segment_dist(cubic_at(&c, k as f64 / 8.0), pts[0], pts[1]) > tol + sag
        });
        out.push((
            at,
            at + 1,
            if strays {
                [pts[0], pts[0], pts[1], pts[1]]
            } else {
                c
            },
        ));
        return;
    }
    let (c, err, split) = fit_single(pts, t0, t1);
    if err <= tol || depth > 40 {
        out.push((at, at + n - 1, c));
        return;
    }
    // Split at the worst point (its tangent from its neighbours), but within
    // the middle third, so that no sliver of a curve is left at either end.
    let split = split.clamp(n / 3, n - 1 - n / 3).clamp(1, n - 2);
    let tc = unit(pts[split + 1] - pts[split - 1]).unwrap_or(t0);
    fit_rec(&pts[..=split], at, t0, tc, tol, out, depth + 1);
    fit_rec(&pts[split..], at + split, tc, t1, tol, out, depth + 1);
}

fn fit_single(pts: &[P], t0: P, t1: P) -> ([P; 4], f64, usize) {
    let mut u = chord_params(pts);
    let mut best = generate(pts, &u, t0, t1);
    let (mut best_err, mut best_split) = max_error(pts, &best, &u);
    for _ in 0..MAX_REPARAM {
        for (i, ui) in u.iter_mut().enumerate() {
            *ui = newton(&best, pts[i], *ui);
        }
        let c = generate(pts, &u, t0, t1);
        let (e, s) = max_error(pts, &c, &u);
        if e < best_err {
            best = c;
            best_err = e;
            best_split = s;
        } else {
            break;
        }
    }
    (best, best_err, best_split)
}

fn chord_params(pts: &[P]) -> Vec<f64> {
    let mut u = Vec::with_capacity(pts.len());
    let mut acc = 0.0;
    u.push(0.0);
    for w in pts.windows(2) {
        acc += w[0].dist(w[1]);
        u.push(acc);
    }
    if acc > 0.0 {
        for x in &mut u {
            *x /= acc;
        }
    }
    u
}

fn bern(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t]
}

/// The handle lengths along the fixed tangents (2 × 2 normal equations).
fn generate(pts: &[P], u: &[f64], t0: P, t1: P) -> [P; 4] {
    let (p0, p3) = (pts[0], pts[pts.len() - 1]);
    let dir_in = -t1;
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, &t) in pts.iter().zip(u) {
        let b = bern(t);
        let (a0, a1) = (t0 * b[1], dir_in * b[2]);
        c00 += a0.dot(a0);
        c01 += a0.dot(a1);
        c11 += a1.dot(a1);
        let tmp = *p - (p0 * (b[0] + b[1]) + p3 * (b[2] + b[3]));
        x0 += a0.dot(tmp);
        x1 += a1.dot(tmp);
    }
    let det = c00 * c11 - c01 * c01;
    let seg = p0.dist(p3);
    let eps = 1e-6 * seg;
    let (mut al, mut ar) = if det.abs() > 1e-12 {
        ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det)
    } else {
        (seg / 3.0, seg / 3.0)
    };
    if !al.is_finite() || !ar.is_finite() || al < eps || ar < eps {
        al = seg / 3.0;
        ar = seg / 3.0;
    }
    // No wild handles on nearly degenerate data.
    let cap = seg * 4.0 + 1e-9;
    [p0, p0 + t0 * al.min(cap), p3 + dir_in * ar.min(cap), p3]
}

/// How far an arc turning by `turn` (radians) over a chord `len` long is
/// off the chord at its middle: as far as the points of a flattened curve
/// leave its chords between them.
fn sag(len: f64, turn: f64) -> f64 {
    len * turn / 8.0
}

/// How far the cubic strays from `pts`: at each point, and between each
/// two (the curve halfway between their parameters, from the straight
/// stretch joining them, beyond the sag of an arc turning there as the
/// points do). Schneider's measure is the points alone, which leaves a
/// long gap between two (a straight edge of an outline) free to bulge
/// any way at all. Returns the error and the point to split at.
fn max_error(pts: &[P], c: &[P; 4], u: &[f64]) -> (f64, usize) {
    let (mut e, mut idx) = (0.0, pts.len() / 2);
    for (i, (p, &t)) in pts.iter().zip(u).enumerate() {
        let d = cubic_at(c, t).dist(*p);
        if d > e {
            e = d;
            idx = i;
        }
    }
    let n = pts.len();
    let turn = |i: usize| -> f64 {
        if i == 0 || i + 1 >= n {
            return 0.0;
        }
        match (unit(pts[i] - pts[i - 1]), unit(pts[i + 1] - pts[i])) {
            (Some(a), Some(b)) => a.dot(b).clamp(-1.0, 1.0).acos(),
            _ => 0.0,
        }
    };
    for (i, w) in pts.windows(2).enumerate() {
        let off = segment_dist(cubic_at(c, (u[i] + u[i + 1]) / 2.0), w[0], w[1]);
        let d = off - sag(w[0].dist(w[1]), turn(i).max(turn(i + 1)));
        if d > e {
            e = d;
            // (Split at the end of the gap that isn't the run's end.)
            idx = if i == 0 { 1 } else { i };
        }
    }
    (e, idx)
}

/// Distance from `p` to the segment from `a` to `b`.
fn segment_dist(p: P, a: P, b: P) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.dist(a + ab * t)
}

fn newton(c: &[P; 4], p: P, t: f64) -> f64 {
    // First and second derivatives of the cubic.
    let d1 = [
        (c[1] - c[0]) * 3.0,
        (c[2] - c[1]) * 3.0,
        (c[3] - c[2]) * 3.0,
    ];
    let d2 = [(d1[1] - d1[0]) * 2.0, (d1[2] - d1[1]) * 2.0];
    let s = 1.0 - t;
    let q1 = d1[0] * (s * s) + d1[1] * (2.0 * s * t) + d1[2] * (t * t);
    let q2 = d2[0] * s + d2[1] * t;
    let q = cubic_at(c, t) - p;
    let den = q1.dot(q1) + q.dot(q2);
    if den.abs() < 1e-12 {
        return t;
    }
    let nt = t - q.dot(q1) / den;
    if nt.is_finite() {
        nt.clamp(0.0, 1.0)
    } else {
        t
    }
}

/// Whether a cubic is (within `tol`) the straight line between its ends,
/// handles inside the chord.
fn is_straight(c: &[P; 4], tol: f64) -> bool {
    let chord = c[3] - c[0];
    let len = chord.len();
    if len < 1e-12 {
        return c[1].dist(c[0]) <= tol && c[2].dist(c[0]) <= tol;
    }
    let dir = chord * (1.0 / len);
    [c[1], c[2]].iter().all(|&h| {
        let v = h - c[0];
        let along = v.dot(dir);
        cross(v, dir).abs() <= tol && along >= -tol && along <= len + tol
    })
}

/// Consecutive cubics as anchors (a closed loop's last end is its start).
fn anchors_from_cubics(cubics: &[[P; 4]], closed: bool) -> SubPath {
    let mut anchors: Vec<Anchor> = Vec::new();
    for c in cubics {
        match anchors.last_mut() {
            Some(last) => last.h_out = c[1],
            None => anchors.push(Anchor {
                p: c[0],
                h_in: c[0],
                h_out: c[1],
            }),
        }
        anchors.push(Anchor {
            p: c[3],
            h_in: c[2],
            h_out: c[3],
        });
    }
    if closed && anchors.len() > 1 {
        let last = anchors.pop().unwrap();
        anchors[0].h_in = last.h_in;
    }
    SubPath { anchors, closed }
}

/// Smooth curves through a traced outline (points, as booleans and offsets
/// make them). Corners stay corners (a turn of at least half `corner_deg`
/// that stands out from its neighbours', or any over 75°); between them, as
/// few cubics as keep within `tol`; straight runs become lines.
pub fn fit_outline(pts: &[P], closed: bool, tol: f64, corner_deg: f64) -> Option<SubPath> {
    fit_outline_from(pts, closed, tol, corner_deg, [None; 2])
}

/// The same, where an open one is known to set off and arrive the ways
/// `ends` go.
fn fit_outline_from(pts: &[P], closed: bool, tol: f64, corner_deg: f64, ends: [Option<P>; 2]) -> Option<SubPath> {
    let mut v: Vec<P> = Vec::with_capacity(pts.len());
    for &p in pts {
        if v.last().is_none_or(|q: &P| q.dist(p) > 1e-9) {
            v.push(p);
        }
    }
    if closed && v.len() > 1 && v[0].dist(v[v.len() - 1]) <= 1e-9 {
        v.pop();
    }
    let n = v.len();
    if n < if closed { 3 } else { 2 } {
        return None;
    }
    let at = |i: isize| -> P {
        if closed {
            v[i.rem_euclid(n as isize) as usize]
        } else {
            v[i.clamp(0, n as isize - 1) as usize]
        }
    };
    // How sharply the outline turns at each point.
    let turn: Vec<f64> = (0..n as isize)
        .map(|i| {
            if !closed && (i == 0 || i == n as isize - 1) {
                return 0.0;
            }
            let p = at(i);
            match (unit(p - at(i - 1)), unit(at(i + 1) - p)) {
                (Some(u), Some(w)) => u.dot(w).clamp(-1.0, 1.0).acos().to_degrees(),
                _ => 0.0,
            }
        })
        .collect();
    // A corner is a spike: a sharp turn whose neighbours hardly turn (a
    // flattened curve turns evenly, a little at every point, and small ones
    // turn up to 40° each), or one too sharp for any curve (over 75°).
    let mut corners: Vec<usize> = (0..n)
        .filter(|&i| {
            let (prev, next) = if closed {
                (turn[(i + n - 1) % n], turn[(i + 1) % n])
            } else {
                (
                    if i > 0 { turn[i - 1] } else { 0.0 },
                    if i + 1 < n { turn[i + 1] } else { 0.0 },
                )
            };
            turn[i] > 75.0
                || (turn[i] > corner_deg.min(75.0) * 0.5 && turn[i] >= 1.5 * prev.max(next))
        })
        .collect();
    let mut cubics: Vec<[P; 4]> = Vec::new();
    // A run's end direction: the chord to the next point is off a curve's
    // tangent by half the turn there, so take the slope at `a` of the
    // parabola through the next two points (spaced by arc length, as
    // flattening and intersections leave them uneven).
    let end_dir = |a: P, b: P, c: Option<P>| -> Option<P> {
        let d1 = unit(b - a)?;
        let Some(c) = c else { return Some(d1) };
        let (h1, h2) = (a.dist(b), b.dist(c));
        let d2 = unit(c - a)?;
        if d1.dot(d2) < 0.95 || h1 < 1e-9 || h2 < 1e-9 {
            return Some(d1);
        }
        let s2 = h1 + h2;
        let slope = a * -(1.0 / h1 + 1.0 / s2) + b * (s2 / (h1 * h2)) - c * (h1 / (s2 * h2));
        unit(slope).filter(|t| t.dot(d1) > 0.9).or(Some(d1))
    };
    let fit_run = |run: &[P], t0: Option<P>, t1: Option<P>, cubics: &mut Vec<[P; 4]>| {
        if run.len() < 2 {
            return;
        }
        let m = run.len();
        let t0 = t0
            .or_else(|| end_dir(run[0], run[1], run.get(2).copied()))
            .unwrap_or(P::new(1.0, 0.0));
        let t1 = t1
            .or_else(|| end_dir(run[m - 1], run[m - 2], (m >= 3).then(|| run[m - 3])).map(|d| -d))
            .unwrap_or(t0);
        for c in fit_cubics(run, t0, t1, tol) {
            cubics.push(if is_straight(&c, tol * 0.05) {
                [c[0], c[0], c[3], c[3]]
            } else {
                c
            });
        }
    };
    if closed {
        if corners.is_empty() {
            // A smooth loop: start anywhere, leave and arrive the same way.
            let t = unit(v[1] - v[n - 1]);
            let mut run = v.clone();
            run.push(v[0]);
            fit_run(&run, t, t, &mut cubics);
        } else {
            corners.push(corners[0] + n);
            for w in corners.windows(2) {
                let run: Vec<P> = (w[0]..=w[1]).map(|k| v[k % n]).collect();
                fit_run(&run, None, None, &mut cubics);
            }
        }
    } else {
        let mut cuts = vec![0];
        cuts.extend(corners);
        cuts.push(n - 1);
        cuts.dedup();
        for w in cuts.windows(2) {
            let ways = [ends[0].filter(|_| w[0] == 0), ends[1].filter(|_| w[1] == n - 1)];
            fit_run(&v[w[0]..=w[1]], ways[0], ways[1], &mut cubics);
        }
    }
    let sp = anchors_from_cubics(&cubics, closed);
    (sp.anchors.len() >= 2).then_some(sp)
}

// ------------------------------------------------------------ shapes

/// Handle length for a quarter circle of radius 1 drawn with one cubic.
const KAPPA: f64 = 0.552_284_749_8;

fn closed(anchors: Vec<Anchor>) -> BezPath {
    vec![SubPath {
        anchors,
        closed: true,
    }]
}

/// A rectangle from `a` to `b` (any two corners), corners rounded by `r`.
pub fn rect(a: P, b: P, r: f64) -> BezPath {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    let r = r.max(0.0).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    if r < 1e-9 {
        return closed(
            [
                P::new(x0, y0),
                P::new(x1, y0),
                P::new(x1, y1),
                P::new(x0, y1),
            ]
            .into_iter()
            .map(Anchor::corner)
            .collect(),
        );
    }
    let k = r * KAPPA;
    // Clockwise from the top edge; each corner is two anchors joined by a curve.
    let pt = |x: f64, y: f64, hin: (f64, f64), hout: (f64, f64)| Anchor {
        p: P::new(x, y),
        h_in: P::new(x + hin.0, y + hin.1),
        h_out: P::new(x + hout.0, y + hout.1),
    };
    closed(vec![
        pt(x0 + r, y0, (-k, 0.0), (0.0, 0.0)),
        pt(x1 - r, y0, (0.0, 0.0), (k, 0.0)),
        pt(x1, y0 + r, (0.0, -k), (0.0, 0.0)),
        pt(x1, y1 - r, (0.0, 0.0), (0.0, k)),
        pt(x1 - r, y1, (k, 0.0), (0.0, 0.0)),
        pt(x0 + r, y1, (0.0, 0.0), (-k, 0.0)),
        pt(x0, y1 - r, (0.0, k), (0.0, 0.0)),
        pt(x0, y0 + r, (0.0, 0.0), (0.0, -k)),
    ])
}

/// An ellipse filling the box from `a` to `b`.
pub fn ellipse(a: P, b: P) -> BezPath {
    let c = (a + b) * 0.5;
    let (rx, ry) = ((b.x - a.x).abs() / 2.0, (b.y - a.y).abs() / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    let pt = |x: f64, y: f64, d: (f64, f64)| Anchor {
        p: P::new(x, y),
        h_in: P::new(x - d.0, y - d.1),
        h_out: P::new(x + d.0, y + d.1),
    };
    closed(vec![
        pt(c.x, c.y - ry, (kx, 0.0)),
        pt(c.x + rx, c.y, (0.0, ky)),
        pt(c.x, c.y + ry, (-kx, 0.0)),
        pt(c.x - rx, c.y, (0.0, -ky)),
    ])
}

/// A regular polygon: `n` corners on a circle of radius `r`, the first at
/// angle `rot` (radians, 0 = right, clockwise on screen).
pub fn polygon(c: P, r: f64, n: usize, rot: f64) -> BezPath {
    let n = n.max(3);
    closed(
        (0..n)
            .map(|k| {
                let a = rot + k as f64 * std::f64::consts::TAU / n as f64;
                Anchor::corner(c + P::new(a.cos(), a.sin()) * r)
            })
            .collect(),
    )
}

/// A star: `n` points at radius `r`, the notches between them at `inner`.
pub fn star(c: P, r: f64, inner: f64, n: usize, rot: f64) -> BezPath {
    let n = n.max(3);
    closed(
        (0..2 * n)
            .map(|k| {
                let a = rot + k as f64 * std::f64::consts::PI / n as f64;
                let rr = if k % 2 == 0 { r } else { inner };
                Anchor::corner(c + P::new(a.cos(), a.sin()) * rr)
            })
            .collect(),
    )
}

/// A straight line.
pub fn line(a: P, b: P) -> BezPath {
    vec![SubPath {
        anchors: vec![Anchor::corner(a), Anchor::corner(b)],
        closed: false,
    }]
}

/// The anchors of a subpath in the other direction (handles swap sides).
pub fn reversed(sp: &SubPath) -> SubPath {
    SubPath {
        anchors: sp
            .anchors
            .iter()
            .rev()
            .map(|a| Anchor {
                p: a.p,
                h_in: a.h_out,
                h_out: a.h_in,
            })
            .collect(),
        closed: sp.closed,
    }
}

/// A subpath by how far along it things are, as fractions of its length.
#[derive(Clone, Debug)]
pub struct Measured {
    pub closed: bool,
    cubics: Vec<[P; 4]>,
    /// For each cubic, how far along the path it is at each of `STEPS`
    /// even steps of `t`, its ends included.
    along: Vec<[f64; Measured::STEPS + 1]>,
    len: f64,
    /// Fraction along the path where the final segment (closing segment on a
    /// closed path) begins, even if that segment has zero length.
    last_anchor: f64,
}

impl Measured {
    const STEPS: usize = 32;

    /// None for one with no length.
    pub fn new(sp: &SubPath) -> Option<Measured> {
        let mut len = 0.0;
        let mut last_anchor_len = 0.0;
        let (mut cubics, mut along) = (Vec::new(), Vec::new());
        for (a, b) in sp.segments() {
            last_anchor_len = len;
            let c = sp.cubic(a, b);
            let (mut at, mut was) = ([len; Self::STEPS + 1], c[0]);
            for (k, at) in at.iter_mut().enumerate().skip(1) {
                let p = cubic_at(&c, k as f64 / Self::STEPS as f64);
                len += was.dist(p);
                (*at, was) = (len, p);
            }
            if len > at[0] {
                cubics.push(c);
                along.push(at);
            }
        }
        (len.is_finite() && len > 1e-9).then_some(Measured {
            closed: sp.closed,
            cubics,
            along,
            len,
            last_anchor: last_anchor_len / len,
        })
    }

    /// The cubic `f` of the way along, and where in it.
    fn find(&self, f: f64) -> (usize, f64) {
        let d = f.clamp(0.0, 1.0) * self.len;
        let k = self
            .along
            .partition_point(|at| at[Self::STEPS] < d)
            .min(self.cubics.len() - 1);
        let at = &self.along[k];
        let j = at.partition_point(|&x| x <= d).clamp(1, Self::STEPS);
        let (from, to) = (at[j - 1], at[j]);
        let part = if to > from { (d - from) / (to - from) } else { 0.0 };
        (k, ((j - 1) as f64 + part.clamp(0.0, 1.0)) / Self::STEPS as f64)
    }

    /// The point `f` of the way along (round a closed path, past 1 too),
    /// and the way the path goes there.
    pub fn at(&self, f: f64) -> (P, P) {
        let f = if self.closed && f > 1.0 { f.fract() } else { f };
        let (k, t) = self.find(f);
        let c = &self.cubics[k];
        // (Where a handle's on its point the path has no direction: a
        // little to either side it does.)
        let d = cubic_at(c, (t + 1e-3).min(1.0)) - cubic_at(c, (t - 1e-3).max(0.0));
        let n = d.len();
        let dir = if n > 1e-12 { d * (1.0 / n) } else { P::new(1.0, 0.0) };
        (cubic_at(c, t), dir)
    }

    /// How far along the nearest place to `q` is.
    pub fn nearest(&self, q: P) -> f64 {
        let mut best = (f64::INFINITY, 0.0);
        for (c, at) in self.cubics.iter().zip(&self.along) {
            let mut a = c[0];
            for k in 1..=Self::STEPS {
                let b = cubic_at(c, k as f64 / Self::STEPS as f64);
                let ab = b - a;
                let l2 = ab.dot(ab);
                let u = if l2 > 0.0 { ((q - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let d = q.dist(a + ab * u);
                if d < best.0 {
                    best = (d, at[k - 1] + (at[k] - at[k - 1]) * u);
                }
                a = b;
            }
        }
        (best.1 / self.len).clamp(0.0, 1.0)
    }

    /// Points along it, to draw it with.
    pub fn points(&self) -> Vec<P> {
        let first = self.cubics.first().map(|c| c[0]);
        let rest = self.cubics.iter().flat_map(|c| sample(c, 24).into_iter().skip(1));
        first.into_iter().chain(rest).collect()
    }

    /// How far along the start of the last segment is: where the path
    /// starts, [`reversed`], when it's closed.
    fn last_anchor(&self) -> f64 {
        self.last_anchor
    }

    /// Where the place `f` of the way along is, along the path [`reversed`].
    pub fn from_other_end(&self, f: f64) -> f64 {
        if self.closed {
            (self.last_anchor() - f).rem_euclid(1.0)
        } else {
            1.0 - f
        }
    }

    /// The part of the path from `s` to `e`, as a path of its own; round a
    /// closed one, on past its start where `e` is past 1. None when there's
    /// nothing between them.
    pub fn part(&self, s: f64, e: f64) -> Option<SubPath> {
        if !(s.is_finite() && e.is_finite()) {
            return None;
        }
        let mut pieces: Vec<[P; 4]> = Vec::new();
        let mut add = |s: f64, e: f64| {
            if e - s <= 1e-9 {
                return;
            }
            let ((k0, t0), (k1, t1)) = (self.find(s), self.find(e));
            for k in k0..=k1 {
                let from = if k == k0 { t0 } else { 0.0 };
                let to = if k == k1 { t1 } else { 1.0 };
                if to - from > 1e-9 {
                    pieces.push(subsegment(&self.cubics[k], from, to));
                }
            }
        };
        add(s, e.min(1.0));
        if self.closed && e > 1.0 {
            add(0.0, e - 1.0);
        }
        let first = pieces.first()?;
        let mut anchors = vec![Anchor { p: first[0], h_in: first[0], h_out: first[1] }];
        for (k, c) in pieces.iter().enumerate() {
            let h_out = pieces.get(k + 1).map_or(c[3], |n| n[1]);
            anchors.push(Anchor { p: c[3], h_in: c[2], h_out });
        }
        Some(SubPath { anchors, closed: false })
    }
}

/// `q` moved onto the nearest 45° line through `from` (Shift).
pub fn constrain_45(from: P, q: P) -> P {
    let d = q - from;
    if d.len() < 1e-12 {
        return q;
    }
    let a = (d.y.atan2(d.x) / std::f64::consts::FRAC_PI_4).round() * std::f64::consts::FRAC_PI_4;
    let u = P::new(a.cos(), a.sin());
    from + u * d.dot(u)
}

pub fn bounds(path: &BezPath) -> crate::geom::Bounds {
    let mut b = crate::geom::Bounds::empty();
    for sp in path {
        for (a, z) in sp.segments() {
            for q in sample(&sp.cubic(a, z), 16) {
                b.add(q);
            }
        }
        if let Some(a) = sp.anchors.first() {
            b.add(a.p);
        }
    }
    b
}

// The Curvature tool's curve, ported from VectorCraft's
// `tools/src/draw2.rs` (MIT OR Apache-2.0).

/// A handle's length as a fraction of its segment's chord, where the handle
/// runs along the chord. It grows as the handle turns away from the chord
/// ([`arc_handle_len`]).
const HANDLE_K: f64 = 1.0 / 3.0;

/// The sine of half the angle between a smooth point's chords (sin 15°)
/// below which its handles shorten: a turn tighter than 30° is cut back
/// toward a corner instead of swinging round the circle through the three
/// points, which for a narrow V is nearly a whole circle.
const TIGHT_TURN: f64 = 0.258_819_045_102_520_8;

/// How long a handle leaving along `dir` should be for its segment,
/// `chord`, to follow a circular arc: `|chord| / (3 cos²(α/2))`, α the
/// angle between the handle and the chord. A third of the chord along it,
/// up to two thirds at 90° (a handle turned further counts as at 90°).
fn arc_handle_len(chord: P, dir: P) -> f64 {
    let (l, ld) = (chord.len(), dir.len());
    if !(l > 1e-9 && ld > 1e-12) {
        return 0.0;
    }
    // cos²(α/2) = (1 + cos α) / 2.
    let cos = (dir.dot(chord) / (ld * l)).clamp(0.0, 1.0);
    2.0 * HANDLE_K * l / (1.0 + cos)
}

/// cos 75°: the circle's tangent at a smooth point is kept while each of
/// its two segments is at most 150° of the circle ([`bisect_past_semicircle`]).
const PAST_ARC: f64 = 0.258_819_045_102_520_8;

/// The direction a smooth point's curve leaves along: `u`, the tangent of
/// the circle through it and its neighbours, while that's ahead along both
/// chords (`into`, the way the incoming chord arrives, and `out`, the way
/// the outgoing one leaves; unit vectors). The tangent leaves each chord at
/// half that segment's share of the circle, so where a segment is more
/// than a semicircle of it (a short chord beside a long one that turns
/// back) the tangent points away from that neighbour, and the curve hooks
/// out and loops round to it. From 150° the direction turns toward the
/// bisector of the two chords, which leads along both, and is the bisector
/// from 180°, so it changes smoothly as a point is dragged through.
fn bisect_past_semicircle(u: P, into: P, out: P) -> P {
    let worst = u.dot(into).min(u.dot(out));
    let bisector = into + out;
    let lb = bisector.len();
    if worst >= PAST_ARC || lb <= 1e-9 {
        return u;
    }
    let w = (1.0 - worst / PAST_ARC).min(1.0);
    let d = u * (1.0 - w) + bisector * (w / lb);
    // (Both lie within the turn, which is under a half turn: never opposed.)
    d * (1.0 / d.len().max(1e-12))
}

/// The handles (in, out) of a smooth point `p` between `prev` and `next`,
/// so that the curve through the three follows the circle through them:
/// both along that circle's tangent at `p` (unless a segment would go more
/// than 150° round it: [`bisect_past_semicircle`]), each as long as
/// [`arc_handle_len`] says for its own segment; in a turn tighter than 30°
/// shorter, by the square of how far it is under, so a narrow V comes to a
/// point. None when there's no direction (a chord of no length, or a fold
/// straight back on itself): the point is then a corner.
pub fn smooth_handles(prev: P, p: P, next: P) -> Option<(P, P)> {
    let (a, b) = (prev - p, next - p);
    let (la2, lb2) = (a.dot(a), b.dot(b));
    if !(la2.is_finite() && lb2.is_finite()) || la2 <= 1e-18 || lb2 <= 1e-18 {
        return None;
    }
    // In a line with `p` not between its neighbours, the path folds back.
    if cross(a, b).abs() <= 1e-9 * la2.sqrt() * lb2.sqrt() && a.dot(b) > 0.0 {
        return None;
    }
    let t = b * (1.0 / lb2) - a * (1.0 / la2);
    let lt = t.len();
    if !lt.is_finite() || lt * la2.sqrt().min(lb2.sqrt()) <= 1e-9 {
        return None;
    }
    let u = bisect_past_semicircle(t * (1.0 / lt), -a * (1.0 / la2.sqrt()), b * (1.0 / lb2.sqrt()));
    // sin(φ/2) = √((1 − cos φ) / 2), φ the angle at `p` between the chords.
    let cos = (a.dot(b) / (la2.sqrt() * lb2.sqrt())).clamp(-1.0, 1.0);
    let k = (((1.0 - cos) / 2.0).sqrt() / TIGHT_TURN).min(1.0).powi(2);
    let (h_in, h_out) = (
        p - u * (k * arc_handle_len(a, -u)),
        p + u * (k * arc_handle_len(b, u)),
    );
    [h_in.x, h_in.y, h_out.x, h_out.y]
        .iter()
        .all(|v| v.is_finite())
        .then_some((h_in, h_out))
}

/// The one handle an end `p` of an open path gets so that its segment, to
/// the neighbour `q`, follows the same circle as the curve at `q`: `q`'s
/// tangent mirrored in the chord, as long as [`arc_handle_len`] says. Where
/// `q`'s own handle on their segment falls short of the circle's (a tight
/// turn at `q`), the end's handle turns toward the chord and shortens in
/// that share, so the end segment straightens too. `forward` when `p`
/// comes before `q` on the path (its first anchor). None when `q` has no
/// handle to take a tangent from (a corner): the segment stays straight.
pub fn end_handle(p: P, q: &Anchor, forward: bool) -> Option<P> {
    let t = if q.h_out != q.p {
        q.h_out - q.p
    } else if q.h_in != q.p {
        q.p - q.h_in
    } else {
        return None;
    };
    let (t, chord) = (if forward { t } else { -t }, q.p - p);
    let (lt, lc) = (t.len(), chord.len());
    if !(lt > 1e-12 && lc > 1e-9) {
        return None;
    }
    let (t, c) = (t * (1.0 / lt), chord * (1.0 / lc));
    let d = c * (2.0 * t.dot(c)) - t;
    let back = (if forward { q.h_in } else { q.h_out }) - q.p;
    let full = arc_handle_len(p - q.p, back);
    let share = if back.len() > 1e-9 && full > 1e-9 {
        (back.len() / full).min(1.0)
    } else {
        1.0
    };
    // Short of the circle, the end also turns toward its chord in that share.
    let d = c * (1.0 - share) + d * share;
    let d = d * (1.0 / d.len().max(1e-12));
    let h = p + d * (share * arc_handle_len(chord, d));
    (h.x.is_finite() && h.y.is_finite()).then_some(h)
}

/// The Curvature tool's curve through `points` (each with whether it's a
/// corner): every stretch of three points follows the circle through them.
/// Each smooth point takes [`smooth_handles`] from its neighbours (a
/// corner, or one with no direction, gets none); with three or more
/// points, the ends of an open path get [`end_handle`] into the curve
/// unless they're corners. Two points are a straight line.
pub fn curvature_spline(points: &[(P, bool)], closed: bool) -> SubPath {
    let n = points.len();
    let closed = closed && n > 2;
    let mut anchors: Vec<Anchor> = Vec::with_capacity(n);
    for (i, &(p, corner)) in points.iter().enumerate() {
        let open_end = !closed && (i == 0 || i + 1 == n);
        let handles = (n >= 3 && !corner && !open_end)
            .then(|| smooth_handles(points[(i + n - 1) % n].0, p, points[(i + 1) % n].0))
            .flatten();
        anchors.push(match handles {
            Some((h_in, h_out)) => Anchor { p, h_in, h_out },
            None => Anchor::corner(p),
        });
    }
    if n >= 3 && !closed {
        // The ends mirror their neighbours' tangents, which are in place.
        if !points[0].1
            && let Some(h) = end_handle(anchors[0].p, &anchors[1], true)
        {
            anchors[0].h_out = h;
        }
        if !points[n - 1].1
            && let Some(h) = end_handle(anchors[n - 1].p, &anchors[n - 2], false)
        {
            anchors[n - 1].h_in = h;
        }
    }
    SubPath { anchors, closed }
}

// ---- The Curvature tool on a path that's already drawn. After
// VectorCraft's (`crates/tools/src/draw2/curvature.rs`): each edit keeps
// the path's shape except at the point edited, whatever tool drew it.

/// How the end a path goes on from bends into the new segment
/// ([`curvature_extend`], [`curvature_close`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndCurve {
    /// The segment it ends keeps its shape: the new handle goes on along
    /// its handle, or along the curve where it has none.
    Keep,
    /// Smooth through its neighbours, as [`curvature_spline`] curves a
    /// point (one the Curvature tool placed: its segment re-curves).
    Smooth,
    /// A corner, without handles.
    Corner,
}

/// The anchors before and after anchor `i` of `sp` (round the start of a
/// closed one).
fn neighbours(sp: &SubPath, i: usize) -> [Option<usize>; 2] {
    let n = sp.anchors.len();
    let wrap = sp.closed && n > 1;
    let prev = if i > 0 { Some(i - 1) } else { wrap.then(|| n - 1) };
    let next = if i + 1 < n { Some(i + 1) } else { wrap.then_some(0) };
    [prev, next]
}

/// Whether anchor `i` is an end of the open subpath `sp`.
pub fn open_end(sp: &SubPath, i: usize) -> bool {
    !sp.closed && (i == 0 || i + 1 == sp.anchors.len())
}

/// Whether the Curvature tool takes anchor `i` of `sp` for a smooth point:
/// its handles in one line, or for an end of an open path (which has one
/// segment) a handle at all.
pub fn curvature_is_smooth(sp: &SubPath, i: usize) -> bool {
    sp.anchors.get(i).is_some_and(|a| {
        if open_end(sp, i) {
            a.has_handles()
        } else {
            a.is_smooth()
        }
    })
}

/// Move anchor `i` of `sp` to `q` as the Curvature tool drags a point: only
/// the two segments at it change. A smooth anchor takes the tool's own
/// handles ([`smooth_handles`], each no longer than [`fit_to_tangent`]
/// allows against the neighbour's handle on its segment, so a point dragged
/// far out narrows toward it instead of swinging wide). The neighbours'
/// handles on those segments, and a corner's own, keep their directions,
/// their lengths scaling with their segment's chord: the segments beyond
/// don't move, and a corner without handles keeps none. False when there
/// is no anchor `i`.
pub fn curvature_move(sp: &mut SubPath, i: usize, q: P) -> bool {
    let Some(&a) = sp.anchors.get(i) else {
        return false;
    };
    let smooth = !open_end(sp, i) && a.is_smooth();
    let mut own = [a.h_in - a.p, a.h_out - a.p];
    // Each neighbour, its handle on the segment to `a` scaled.
    let mut ends: [Option<Anchor>; 2] = [None; 2];
    for (side, j) in neighbours(sp, i).into_iter().enumerate() {
        let Some(b) = j.filter(|&j| j != i).and_then(|j| sp.anchors.get_mut(j)) else {
            continue;
        };
        let old = a.p.dist(b.p);
        let s = if old > 1e-9 { q.dist(b.p) / old } else { 1.0 };
        let h = if side == 0 { &mut b.h_out } else { &mut b.h_in };
        *h = b.p + (*h - b.p) * s;
        own[side] = own[side] * s;
        ends[side] = Some(*b);
    }
    let mut m = Anchor {
        p: q,
        h_in: q + own[0],
        h_out: q + own[1],
    };
    if smooth
        && let [Some(prev), Some(next)] = ends
        && let Some((h_in, h_out)) = smooth_handles(prev.p, q, next.p)
    {
        m.h_in = fit_to_tangent(q, h_in, prev.p, prev.h_out);
        m.h_out = fit_to_tangent(q, h_out, next.p, next.h_in);
    }
    sp.anchors[i] = m;
    true
}

/// cos 75°: [`fit_to_tangent`] shortens a handle in full up to a turn of
/// 150°, and less toward a half turn.
const FADE_HALF_TURN: f64 = 0.258_819_045_102_520_8;

/// Handle `h` of the point `q` on its segment to `b`, whose handle there is
/// `hb`, shortened toward the handle of the circular arc tangent to both
/// handle lines: `2/3 · (1 − tan²(θ/4))` of `q`'s distance to where the
/// lines meet, `θ` the turn between them. (A longer handle swings the
/// segment out past `b`'s tangent line.) In full while the lines meet at
/// least half the chord ahead of `b` and the turn is at most 150°, fading
/// to none as the meeting point comes back to `b` or the turn nears a half
/// turn, so the handle changes smoothly as `q` moves.
fn fit_to_tangent(q: P, h: P, b: P, hb: P) -> P {
    let (d, t) = (h - q, hb - b);
    let (ld, lt) = (d.len(), t.len());
    let w = b - q;
    let chord = w.len();
    if !(ld > 1e-9 && lt > 1e-9 && chord > 1e-9) {
        return h;
    }
    let (d, t) = (d * (1.0 / ld), t * (1.0 / lt));
    let den = cross(d, t);
    if den.abs() <= 1e-12 {
        return h;
    }
    // q + r·d = b + s·t.
    let (r, s) = (cross(w, t) / den, cross(w, d) / den);
    // The curve leaves `b` along `t` and comes into `q` along −d.
    let cos_half = ((1.0 - t.dot(d)) / 2.0).clamp(0.0, 1.0).sqrt();
    let weight = (2.0 * s / chord).clamp(0.0, 1.0) * (cos_half / FADE_HALF_TURN).min(1.0);
    let tan2 = (1.0 - cos_half) / (1.0 + cos_half);
    let cap = 2.0 / 3.0 * (1.0 - tan2) * r.abs();
    if !(weight > 0.0 && cap.is_finite() && ld > cap) {
        return h;
    }
    q + d * (ld + (cap - ld) * weight)
}

/// Add a smooth anchor at `t` on the segment after anchor `seg` of `sp`
/// without changing its shape: the new anchor's index. On a straight
/// segment its handles lie along it ([`curvature_smooth`]: a line is a
/// circle's limit), so a drag bends the line evenly. None when there is no
/// such segment.
pub fn curvature_insert(sp: &mut SubPath, seg: usize, t: f64) -> Option<usize> {
    let &(a, b) = sp.segments().get(seg)?;
    let c = sp.cubic(a, b);
    let line = c[1] == c[0] && c[2] == c[3];
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 };
    let mut path = vec![std::mem::replace(sp, SubPath { anchors: Vec::new(), closed: false })];
    let (_, i) = split(&mut path, 0, a, t);
    *sp = path.remove(0);
    if line {
        curvature_smooth(sp, i);
    }
    Some(i)
}

/// Make anchor `i` of `sp` smooth as the Curvature tool curves a point:
/// [`smooth_handles`] from its neighbours, or at an end of an open path the
/// one [`end_handle`] into the curve. False, and `sp` unchanged, when
/// there is no anchor `i` or no direction to take: the neighbours are on
/// it or fold back on it, or an end's neighbour has no handle.
pub fn curvature_smooth(sp: &mut SubPath, i: usize) -> bool {
    let at = |j: Option<usize>| j.filter(|&j| j != i).and_then(|j| sp.anchors.get(j)).copied();
    let [prev, next] = neighbours(sp, i).map(at);
    let Some(a) = sp.anchors.get(i).copied() else {
        return false;
    };
    let m = match (prev, next) {
        (Some(b), Some(c)) => {
            smooth_handles(b.p, a.p, c.p).map(|(h_in, h_out)| Anchor { p: a.p, h_in, h_out })
        }
        (None, Some(c)) => end_handle(a.p, &c, true).map(|h_out| Anchor { h_out, ..Anchor::corner(a.p) }),
        (Some(b), None) => end_handle(a.p, &b, false).map(|h_in| Anchor { h_in, ..Anchor::corner(a.p) }),
        (None, None) => None,
    };
    match m {
        Some(m) => {
            sp.anchors[i] = m;
            true
        }
        None => false,
    }
}

/// Remove anchor `i` of `sp` as the Curvature tool deletes a point: the
/// curve where it was follows the remaining points. Each neighbour that
/// curves by the tool's rule ([`curvature_is_smooth`]) takes new handles
/// from its new neighbours, and so does an end beyond one of them, whose
/// handle mirrors its tangent. A corner neighbour keeps its handles'
/// directions, the one on the new segment scaled with its chord. With two
/// anchors left the subpath is open, and those that curved are a straight
/// line's ends. False, and `sp` unchanged, when there is no anchor `i`.
pub fn curvature_remove(sp: &mut SubPath, i: usize) -> bool {
    let n = sp.anchors.len();
    let Some(a) = sp.anchors.get(i).copied() else {
        return false;
    };
    let closed = sp.closed;
    let is_end = |j: usize| !closed && (j == 0 || j + 1 == n);
    // (An end without a handle beside a corner without handles is stored
    // the same whether it was made a corner or not: it curves, as an end
    // the tool places does. Beside a tangent, no handle means a corner.)
    let flags: Vec<bool> = sp
        .anchors
        .iter()
        .enumerate()
        .map(|(j, b)| {
            if !is_end(j) {
                return b.is_smooth();
            }
            let near = sp.anchors.get(if j == 0 { 1 } else { n.saturating_sub(2) });
            b.has_handles() || near.is_none_or(|q| end_handle(b.p, q, j == 0).is_none())
        })
        .collect();
    let curved = |j: usize| flags.get(j).copied().unwrap_or(false);
    let [prev, next] = neighbours(sp, i);
    // A corner beside the removed point: its handle on the new segment
    // scales with it.
    if let (Some(pi), Some(ni)) = (prev, next)
        && pi != ni
    {
        for (j, other, out) in [(pi, ni, true), (ni, pi, false)] {
            if curved(j) {
                continue;
            }
            let Some(to) = sp.anchors.get(other).map(|o| o.p) else {
                continue;
            };
            let Some(b) = sp.anchors.get_mut(j) else {
                continue;
            };
            let old = b.p.dist(a.p);
            let s = if old > 1e-9 { b.p.dist(to) / old } else { 1.0 };
            let h = if out { &mut b.h_out } else { &mut b.h_in };
            *h = b.p + (*h - b.p) * s;
        }
    }
    let mut again: Vec<usize> = [prev, next]
        .into_iter()
        .flatten()
        .filter(|&j| j != i && curved(j))
        .collect();
    // An end beside a smooth neighbour mirrors that neighbour's tangent,
    // which changes.
    for j in again.clone() {
        if !is_end(j) {
            again.extend(
                neighbours(sp, j)
                    .into_iter()
                    .flatten()
                    .filter(|&k| k != i && is_end(k) && curved(k)),
            );
        }
    }
    sp.anchors.remove(i);
    let mut again: Vec<usize> = again.into_iter().map(|j| if j > i { j - 1 } else { j }).collect();
    again.sort_unstable();
    again.dedup();
    let m = sp.anchors.len();
    if m < 3 {
        sp.closed = false;
    }
    if !sp.closed {
        // A new end has nothing beyond it.
        if let Some(e) = sp.anchors.first_mut() {
            e.h_in = e.p;
        }
        if let Some(e) = sp.anchors.last_mut() {
            e.h_out = e.p;
        }
    }
    let end = |j: usize| !sp.closed && (j == 0 || j + 1 == m);
    let (ends, inner): (Vec<usize>, Vec<usize>) = again.into_iter().partition(|&j| end(j));
    // The inner anchors first: an end's handle mirrors its neighbour's.
    for j in inner {
        let [b, c] = neighbours(sp, j).map(|k| k.and_then(|k| sp.anchors.get(k)).map(|x| x.p));
        let Some(x) = sp.anchors.get(j).map(|x| x.p) else {
            continue;
        };
        let fresh = match (b, c) {
            (Some(b), Some(c)) => smooth_handles(b, x, c).map(|(h_in, h_out)| Anchor { p: x, h_in, h_out }),
            _ => None,
        };
        sp.anchors[j] = fresh.unwrap_or_else(|| Anchor::corner(x));
    }
    for j in ends {
        let first = j == 0;
        let near = if first {
            sp.anchors.get(1)
        } else {
            j.checked_sub(1).and_then(|k| sp.anchors.get(k))
        }
        .copied();
        let Some(x) = sp.anchors.get(j).map(|x| x.p) else {
            continue;
        };
        // Two points are a line.
        let h = near
            .filter(|_| m >= 3)
            .and_then(|q| end_handle(x, &q, first))
            .unwrap_or(x);
        sp.anchors[j] = if first {
            Anchor { h_out: h, ..Anchor::corner(x) }
        } else {
            Anchor { h_in: h, ..Anchor::corner(x) }
        };
    }
    true
}

/// Go on from an end of the open subpath `sp` (its start with `start`) to a
/// new end at `p`; the old end bends into the new segment as `how` says.
/// The new end has no handle on the outer side and, unless it's a `corner`,
/// the one [`end_handle`] into the curve, so its segment curves as the last
/// one of a path drawn from scratch does.
pub fn curvature_extend(sp: &mut SubPath, start: bool, p: P, how: EndCurve, corner: bool) {
    if start {
        *sp = reversed(sp);
    }
    bend_last(sp, p, how);
    let mut end = Anchor::corner(p);
    if !corner && let Some(old) = sp.anchors.last() {
        end.h_in = end_handle(p, old, false).unwrap_or(p);
    }
    sp.anchors.push(end);
    if start {
        *sp = reversed(sp);
    }
}

/// Close the open subpath `sp` from its end (its start with `start`): that
/// end bends into the closing segment as `how` says, and the other keeps
/// its curve.
pub fn curvature_close(sp: &mut SubPath, start: bool, how: EndCurve) {
    if start {
        *sp = reversed(sp);
    }
    if let (Some(first), Some(last)) = (
        sp.anchors.first().map(|a| a.p),
        sp.anchors.last().map(|a| a.p),
    ) {
        bend_last(sp, first, how);
        *sp = reversed(sp);
        bend_last(sp, last, EndCurve::Keep);
        *sp = reversed(sp);
        sp.closed = true;
    }
    if start {
        *sp = reversed(sp);
    }
}

/// Bend the last anchor of `sp` into a new segment on to `to`, as `how`
/// says.
fn bend_last(sp: &mut SubPath, to: P, how: EndCurve) {
    let prev = sp
        .anchors
        .len()
        .checked_sub(2)
        .and_then(|j| sp.anchors.get(j))
        .copied();
    let Some(e) = sp.anchors.last_mut() else {
        return;
    };
    match how {
        EndCurve::Corner => *e = Anchor::corner(e.p),
        EndCurve::Smooth => {
            *e = match prev.and_then(|b| smooth_handles(b.p, e.p, to)) {
                Some((h_in, h_out)) => Anchor { p: e.p, h_in, h_out },
                // Nothing before it, or no direction: two points are a line.
                None => Anchor::corner(e.p),
            }
        }
        EndCurve::Keep => {
            // The way the curve comes in: from its handle, or else the
            // segment's tangent there.
            let back = if e.h_in != e.p {
                Some(e.h_in)
            } else {
                prev.map(|b| if b.h_out.dist(e.p) > 1e-9 { b.h_out } else { b.p })
            };
            let d = back.map_or(P::default(), |b| e.p - b);
            let l = d.len();
            e.h_out = if l > 1e-9 {
                e.p + d * (e.p.dist(to) / 3.0 / l)
            } else {
                e.p
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::IDENTITY;

    /// A circle flattened the way imports flatten curves (0.3 units).
    fn flat_circle(c: P, r: f64) -> Vec<P> {
        let step = 2.0 * (1.0 - 0.3 / r).acos();
        let n = ((std::f64::consts::TAU / step).ceil() as usize).max(8);
        (0..n)
            .map(|k| {
                let a = k as f64 / n as f64 * std::f64::consts::TAU;
                c + P::new(a.cos(), a.sin()) * r
            })
            .collect()
    }

    fn max_dev(path: &BezPath, truth: impl Fn(P) -> f64) -> f64 {
        path.iter()
            .flat_map(|sp| sp.segments().into_iter().map(move |(a, b)| sp.cubic(a, b)))
            .flat_map(|c| sample_n(&c, 20))
            .map(truth)
            .fold(0.0, f64::max)
    }

    fn poly(pts: &[(f64, f64)], closed: bool) -> BezPath {
        vec![SubPath {
            anchors: pts
                .iter()
                .map(|&(x, y)| Anchor::corner(P::new(x, y)))
                .collect(),
            closed,
        }]
    }

    #[test]
    fn a_path_is_measured_and_cut_along_its_length() {
        let m = Measured::new(&line(P::new(0.0, 0.0), P::new(100.0, 0.0))[0]).unwrap();
        for f in [0.0, 0.25, 0.7, 1.0] {
            let (p, dir) = m.at(f);
            assert!(p.dist(P::new(100.0 * f, 0.0)) < 0.05 && (dir.x - 1.0).abs() < 1e-6, "{p:?}");
            assert!((m.nearest(P::new(100.0 * f, 8.0)) - f).abs() < 1e-6);
        }
        let part = m.part(0.2, 0.6).unwrap();
        assert!(part.anchors[0].p.dist(P::new(20.0, 0.0)) < 0.05 && !part.closed);
        assert!(part.anchors.last().unwrap().p.dist(P::new(60.0, 0.0)) < 0.05);
        assert!(m.part(0.5, 0.5).is_none());
        // A circle: each part as long as it's said to be, over its start
        // too, and on the circle.
        let circle = ellipse(P::new(-50.0, -50.0), P::new(50.0, 50.0));
        let m = Measured::new(&circle[0]).unwrap();
        let round = std::f64::consts::TAU * 50.0;
        for (s, e) in [(0.0, 1.0), (0.1, 0.35), (0.3, 1.3), (0.8, 1.1)] {
            let part = m.part(s, e).unwrap();
            let cut = Measured::new(&part).unwrap();
            assert!((cut.len - (e - s) * round).abs() < 0.2, "{s} to {e}: {}", cut.len);
            for f in [0.0, 0.3, 0.8, 1.0] {
                let want = m.at(s + (e - s) * f).0;
                assert!(cut.at(f).0.dist(want) < 0.2, "{s} to {e}, {f}");
            }
        }
        // And the other way round.
        for sp in [circle[0].clone(), from_svg_d("M 0 0 C 10 30 60 30 90 0")[0].clone()] {
            let (there, back) = (Measured::new(&sp).unwrap(), Measured::new(&reversed(&sp)).unwrap());
            for f in [0.1, 0.45, 0.9] {
                let p = back.at(there.from_other_end(f)).0;
                assert!(p.dist(there.at(f).0) < 0.1, "{f}: {p:?}");
            }
        }
        let dot = SubPath { anchors: vec![Anchor::corner(P::default()); 2], closed: false };
        assert!(Measured::new(&dot).is_none());
    }

    #[test]
    fn a_fitted_radius_is_what_the_corner_has_room_for() {
        let sq = poly(
            &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)],
            true,
        );
        // All four together: each can take half a side.
        assert_eq!(fitted_radius(&sq, |_| 10.0, (0, 0)), 10.0);
        assert!((fitted_radius(&sq, |_| 200.0, (0, 0)) - 50.0).abs() < 1e-9);
        // One alone: the whole side.
        let one = |r: AnchorRef| if r == (0, 0) { 200.0 } else { 0.0 };
        assert!((fitted_radius(&sq, one, (0, 0)) - 100.0).abs() < 1e-9);
        assert_eq!(fitted_radius(&sq, one, (0, 1)), 0.0);
    }

    #[test]
    fn a_square_gets_round_corners_tangent_to_its_sides() {
        let sq = poly(
            &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)],
            true,
        );
        assert_eq!(path_corners(&sq).len(), 4);
        let cut = cut_corners(&sq, |_| 10.0, CornerKind::Round);
        let sp = &cut[0];
        assert_eq!(sp.anchors.len(), 8);
        // Each cut runs from 10 along one side to 10 along the next, and
        // stays 10 from the centre of its round.
        for p in [
            P::new(10.0, 0.0),
            P::new(90.0, 0.0),
            P::new(100.0, 10.0),
            P::new(0.0, 90.0),
        ] {
            assert!(sp.anchors.iter().any(|a| a.p.dist(p) < 1e-9), "{p:?}");
        }
        let arc = sp
            .segments()
            .into_iter()
            .map(|(a, b)| sp.cubic(a, b))
            .find(|c| c[0].dist(P::new(90.0, 0.0)) < 1e-9)
            .unwrap();
        let mid = cubic_at(&arc, 0.5);
        assert!(
            (mid.dist(P::new(90.0, 10.0)) - 10.0).abs() < 0.05,
            "{mid:?}"
        );
        // The new anchors are smooth joins of arc and side.
        let rounded = cut_corners(&sq, |_| 200.0, CornerKind::Round);
        // Radii stop at half the side: a circle-ish shape, 8 anchors.
        assert_eq!(rounded[0].anchors.len(), 8);
    }

    #[test]
    fn chamfers_and_inverted_rounds_and_only_some_corners() {
        let tri = poly(&[(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)], true);
        let ch = cut_corners(
            &tri,
            |r| if r == (0, 0) { 10.0 } else { 0.0 },
            CornerKind::Chamfer,
        );
        assert_eq!(ch[0].anchors.len(), 4);
        assert!(ch[0].anchors.iter().all(|a| !a.has_handles()));
        let inv = cut_corners(&tri, |_| 5.0, CornerKind::Inverted);
        assert_eq!(inv[0].anchors.len(), 6);
        // An inverted cut scoops in: its middle is nearer the corner.
        let sp = &inv[0];
        let c = sp
            .segments()
            .into_iter()
            .map(|(a, b)| sp.cubic(a, b))
            .find(|c| c[0].y.abs() < 1e-9 && c[0].x > 0.0 && c[0].x < 10.0 && c[3].x.abs() < 1e-9)
            .or_else(|| {
                sp.segments()
                    .into_iter()
                    .map(|(a, b)| sp.cubic(a, b))
                    .find(|c| c[3].y.abs() < 1e-9 && c[0].x.abs() < 1e-9)
            })
            .unwrap();
        let mid = cubic_at(&c, 0.5);
        assert!(mid.len() < c[0].len().max(c[3].len()), "{mid:?} in {c:?}");
    }

    #[test]
    fn corners_next_to_a_curve_trim_it_along_itself() {
        let mut sq = poly(
            &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)],
            true,
        );
        sq[0].anchors[1].h_out = P::new(140.0, 30.0);
        sq[0].anchors[2].h_in = P::new(140.0, 70.0);
        let side = [
            P::new(100.0, 0.0),
            P::new(140.0, 30.0),
            P::new(140.0, 70.0),
            P::new(100.0, 100.0),
        ];
        let on_side = |p: P| {
            (0..=1000)
                .map(|i| cubic_at(&side, i as f64 / 1000.0).dist(p))
                .fold(f64::MAX, f64::min)
        };
        let cut = cut_corners(&sq, |_| 10.0, CornerKind::Round);
        let sp = &cut[0];
        assert_eq!(sp.anchors.len(), 8);
        let (a, b) = (sp.anchors[2], sp.anchors[3]);
        assert!(on_side(a.p) < 0.1 && on_side(b.p) < 0.1, "{a:?} {b:?}");
        let trimmed = [a.p, a.h_out, b.h_in, b.p];
        for t in [0.25, 0.5, 0.75] {
            assert!(on_side(cubic_at(&trimmed, t)) < 0.1);
        }
        // Smooth curves and open ends aren't corners.
        let open = poly(
            &[(0.0, 0.0), (50.0, 0.0), (100.0, 0.0), (100.0, 50.0)],
            false,
        );
        assert_eq!(
            path_corners(&open)
                .iter()
                .map(|c| c.at_ref)
                .collect::<Vec<_>>(),
            [(0, 2)]
        );
        assert!(path_corners(&ellipse(P::new(0.0, 0.0), P::new(10.0, 10.0))).is_empty());
    }

    #[test]
    fn simplify_keeps_a_teardrops_one_corner() {
        // A circle-ish body with one sharp tip at the top, as corner points.
        let mut anchors = vec![Anchor::corner(P::new(0.0, -100.0))];
        let n = 60;
        for k in 1..n {
            let a = -std::f64::consts::FRAC_PI_2
                + 0.5
                + (std::f64::consts::TAU - 1.0) * k as f64 / n as f64;
            anchors.push(Anchor::corner(P::new(
                a.cos() * 50.0,
                a.sin() * 50.0 + 10.0,
            )));
        }
        let path = vec![SubPath {
            anchors,
            closed: true,
        }];
        let out = simplify(&path, 1.0);
        let tip = out[0]
            .anchors
            .iter()
            .find(|a| a.p.dist(P::new(0.0, -100.0)) < 1e-6)
            .expect("the tip stays");
        assert!(!tip.is_smooth(), "{tip:?}");
    }

    /// A wobbly hand-drawn S curve, then a sharp V.
    fn wobbly(n: usize) -> Vec<P> {
        (0..=n)
            .map(|k| {
                let t = k as f64 / n as f64;
                let x = t * 400.0;
                let y = (t * std::f64::consts::TAU).sin() * 80.0;
                // Hand jitter: a fast wobble of ±1.5 units.
                let j = ((k * 7919) % 13) as f64 / 13.0 * 3.0 - 1.5;
                P::new(x, y + j)
            })
            .collect()
    }

    fn square() -> BezPath {
        let at = |x: f64, y: f64| Anchor::corner(P::new(x, y));
        vec![SubPath { anchors: vec![at(0.0, 0.0), at(100.0, 0.0), at(100.0, 100.0), at(0.0, 100.0)], closed: true }]
    }

    #[test]
    fn rounded_corners_are_carried_through_an_edit_of_the_drawn_points() {
        let mut live = LiveCorners::plain(square());
        live.radii[0] = vec![20.0, 10.0, 0.0, 0.0];
        let (was, from) = live.path_from();
        assert_eq!(from, [vec![0, 1, 1, 2, 3, 0]]);
        let by = P::new(7.0, -4.0);
        let shift = |path: &mut BezPath, k: usize| {
            let a = &mut path[0].anchors[k];
            (a.p, a.h_in, a.h_out) = (a.p + by, a.h_in + by, a.h_out + by);
        };
        // Either point of a round, or both: its corner goes along.
        for points in [&[1][..], &[2], &[1, 2]] {
            let mut is = was.clone();
            points.iter().for_each(|&k| shift(&mut is, k));
            let now = live.carried(&from, &was, &is).unwrap();
            let mut want = live.clone();
            want.base[0].anchors[1] = Anchor::corner(P::new(107.0, -4.0));
            assert_eq!(now, want, "{points:?}");
        }
        // A sharp point beside a round: itself alone.
        let mut is = was.clone();
        shift(&mut is, 4);
        let now = live.carried(&from, &was, &is).unwrap();
        assert_eq!(now.base[0].anchors[3].p, P::new(7.0, 96.0));
        assert_eq!((&now.base[0].anchors[..3], &now.radii), (&live.base[0].anchors[..3], &live.radii));
        // The side between the two sharp ones bent: the rest is as it was.
        let mut is = was.clone();
        bend_segment(&mut is[0], 3, 0.5, P::new(0.0, 30.0), false);
        let now = live.carried(&from, &was, &is).unwrap();
        assert_eq!(now.path(), is);
        // A side that runs into a round, or a round itself: not told of
        // the uncut outline.
        for side in [0, 1, 2] {
            let mut is = was.clone();
            bend_segment(&mut is[0], side, 0.5, P::new(5.0, 30.0), false);
            assert_eq!(live.carried(&from, &was, &is), None, "{side}");
        }
        assert_eq!(LiveCorners::plain(square()).carried(&from, &was, &was), None);
    }

    #[test]
    fn rounded_corners_take_points_added_and_deleted() {
        let mut live = LiveCorners::plain(square());
        live.radii[0] = vec![20.0, 10.0, 15.0, 0.0];
        let drawn = live.path();
        // On a side: the outline looks the same, with a point more.
        let p = P::new(100.0, 40.0);
        let (now, at) = live.with_point((0, 1), p).unwrap();
        assert_eq!((at, &now.radii[0]), ((0, 2), &vec![20.0, 10.0, 0.0, 15.0, 0.0]));
        assert!(now.base[0].anchors[2].p.dist(p) < 1e-3);
        let path = now.path();
        assert_eq!(path[0].anchors.len(), drawn[0].anchors.len() + 1);
        for a in &drawn[0].anchors {
            assert!(path[0].anchors.iter().any(|b| b.p.dist(a.p) < 1e-3), "{a:?} in {path:?}");
        }
        // Rounds asked for more than there's room for (as when one is
        // pulled far in) stay as they're drawn when a point goes in
        // between two of them: an L, its bottom side from (0, 0) to (600, 0).
        let at = |x: f64, y: f64| Anchor::corner(P::new(x, y));
        let held = LiveCorners {
            base: vec![SubPath {
                anchors: vec![at(0.0, 0.0), at(600.0, 0.0), at(600.0, 200.0), at(1400.0, 200.0), at(1400.0, 1200.0), at(0.0, 1200.0)],
                closed: true,
            }],
            radii: vec![vec![500.0; 6]],
        };
        let were: Vec<f64> = (0..6).map(|k| held.drawn((0, k))).collect();
        assert!(were[0] < 500.0, "held back: {were:?}");
        let (was, from) = held.path_from();
        let n = was[0].anchors.len();
        let k = (0..n)
            .find(|&k| {
                let (p, q) = (was[0].anchors[k].p, was[0].anchors[(k + 1) % n].p);
                p.y.abs() < 1e-6 && q.y.abs() < 1e-6 && q.x - p.x > 1.0
            })
            .expect("a straight stretch along the bottom");
        let mid = was[0].anchors[k].p.lerp(was[0].anchors[(k + 1) % n].p, 0.5);
        let (now, at) = held.with_point((0, from[0][k]), mid).expect("on the side");
        assert_eq!(at, (0, 1));
        for (k, r) in were.iter().enumerate() {
            let k = if k >= 1 { k + 1 } else { k };
            assert!((now.drawn((0, k)) - r).abs() < 1e-6, "corner {k}: {} was {r}", now.drawn((0, k)));
        }
        let path = now.path();
        for a in &was[0].anchors {
            assert!(path[0].anchors.iter().any(|b| b.p.dist(a.p) < 0.05), "{a:?} in {path:?}");
        }
        // On a round, where the uncut outline doesn't go: no.
        let on_round = P::new(100.0 - 10.0 * (1.0 - 0.5f64.sqrt()), 10.0 * (1.0 - 0.5f64.sqrt()));
        assert_eq!(live.with_point((0, 1), on_round), None);
        // Without one of them, the others are as round as they were.
        let now = live.without(&[(0, 1)]).unwrap();
        assert_eq!(now.radii, [vec![20.0, 15.0, 0.0]]);
        assert_eq!(now.base[0].anchors.len(), 3);
        assert_eq!(live.without(&[(0, 0), (0, 1)]), None, "too few left");
    }

    /// A level stroke, a point every 3 px.
    fn level() -> Vec<P> {
        (0..=30).map(|k| P::new(k as f64 * 3.0, 0.0)).collect()
    }

    fn way_out(sp: &SubPath) -> f64 {
        let n = sp.anchors.len();
        let t = end_tangent(&sp.cubic(n - 2, n - 1));
        t.y.atan2(t.x).to_degrees()
    }

    #[test]
    fn a_hook_as_the_pointer_lets_go_doesnt_turn_the_end() {
        // At any zoom, the stroke's end points the way the stroke went,
        // and both its ends are where the pointer was.
        for px in [0.25, 1.0, 8.0] {
            for hook in [P::new(0.5, 3.0), P::new(-2.0, 3.0), P::new(-4.0, -2.0)] {
                let mut pts = level();
                pts.push(P::new(90.0, 0.0) + hook * 0.5);
                pts.push(P::new(90.0, 0.0) + hook);
                let pts: Vec<P> = pts.iter().map(|&p| p * (1.0 / px)).collect();
                let tol = 4.3 / px;
                let hooked = way_out(&fit_stroke(&pts, tol, 2, false).unwrap());
                let settled = settle_ends(&pts, tol, px);
                let sp = fit_stroke(&settled, tol, 2, false).unwrap();
                assert!(way_out(&sp).abs() < 12.0, "{hook:?} at {px}: {} (was {hooked})", way_out(&sp));
                assert!(way_out(&sp).abs() < hooked.abs() * 0.5, "{hook:?} at {px}: was {hooked}");
                assert_eq!((settled[0], settled[settled.len() - 1]), (pts[0], pts[pts.len() - 1]));
                // Begun with the same slip, the same.
                let back: Vec<P> = pts.iter().rev().copied().collect();
                let mut again = settle_ends(&back, tol, px);
                again.reverse();
                assert!(way_out(&fit_stroke(&again, tol, 2, false).unwrap()).abs() < 12.0, "{hook:?} at {px}");
            }
        }
    }

    #[test]
    fn a_wobble_at_an_end_never_turns_back() {
        let mut pts = level();
        pts.extend([(92.0, 1.0), (89.0, -1.0), (91.0, 1.5), (87.5, -1.0), (88.0, 0.5)].map(|(x, y)| P::new(x, y)));
        let out = settle_ends(&pts, 1.5, 1.0);
        assert!(out.windows(2).all(|w| w[1].x > w[0].x), "{out:?}");
    }

    #[test]
    fn a_stroke_whose_ends_dont_wobble_is_left_as_drawn() {
        let arc = |r: f64, step: f64, n: usize| -> Vec<P> {
            (0..=n).map(|k| P::new((k as f64 * step).to_radians().cos() * r, (k as f64 * step).to_radians().sin() * r)).collect()
        };
        // Straight, a curve right up to its end, a small loop, a corner
        // well before the end, and strokes with no length.
        let mut corner = level();
        corner.extend((1..=10).map(|k| P::new(90.0, k as f64 * 3.0)));
        for pts in [level(), arc(15.0, 7.6, 20), arc(4.1, 22.5, 16), corner, vec![], vec![P::new(3.0, 3.0); 4]] {
            assert_eq!(settle_ends(&pts, 1.5, 1.0), pts);
        }
        // A corner stays where it is while the end past it wobbles.
        let mut pts = level();
        pts.extend([(87.0, 5.0), (84.0, 10.0), (81.0, 15.0), (78.0, 20.0), (81.0, 19.0), (77.0, 21.0)].map(|(x, y)| P::new(x, y)));
        let out = settle_ends(&pts, 1.5, 1.0);
        assert!(out.len() < pts.len());
        assert_eq!(out[..level().len()], level());
    }

    #[test]
    fn a_freehand_stroke_becomes_a_few_smooth_curves() {
        let pts = wobbly(300);
        let sp = fit_stroke(&pts, 4.0, 2, false).unwrap();
        assert!(!sp.closed);
        assert!(sp.anchors.len() <= 8, "{} anchors", sp.anchors.len());
        assert!(
            sp.anchors[1..sp.anchors.len() - 1]
                .iter()
                .all(|a| a.is_smooth()),
            "{:?}",
            sp.anchors
        );
        // Ends where the stroke did; stays near the drawn line.
        assert!(sp.anchors[0].p.dist(pts[0]) < 1e-9);
        assert!(sp.anchors[sp.anchors.len() - 1].p.dist(pts[300]) < 1e-9);
        let truth = |p: P| (p.y - (p.x / 400.0 * std::f64::consts::TAU).sin() * 80.0).abs();
        let dev = max_dev(&vec![sp], truth);
        assert!(dev < 7.0, "{dev}");
    }

    #[test]
    fn a_freehand_v_keeps_its_point_and_a_loop_closes() {
        let mut pts: Vec<P> = (0..=100)
            .map(|k| P::new(k as f64 * 2.0, k as f64 * 3.0))
            .collect();
        pts.extend((1..=100).map(|k| P::new(200.0 + k as f64 * 2.0, 300.0 - k as f64 * 3.0)));
        let sp = fit_stroke(&pts, 3.0, 2, false).unwrap();
        let tip = sp
            .anchors
            .iter()
            .find(|a| a.p.dist(P::new(200.0, 300.0)) < 1.0)
            .expect("the tip stays");
        assert!(!tip.is_smooth());
        let ring: Vec<P> = (0..200)
            .map(|k| {
                let a = k as f64 / 200.0 * std::f64::consts::TAU;
                P::new(a.cos(), a.sin()) * 100.0
            })
            .collect();
        let sp = fit_stroke(&ring, 2.0, 1, true).unwrap();
        assert!(sp.closed);
        assert!(
            sp.anchors.len() <= 8 && sp.anchors.iter().all(|a| a.is_smooth()),
            "{:?}",
            sp.anchors
        );
    }

    #[test]
    fn fit_cubics_recovers_a_cubic() {
        let c = [
            P::new(0.0, 0.0),
            P::new(30.0, 60.0),
            P::new(70.0, 60.0),
            P::new(100.0, 0.0),
        ];
        let pts = sample_n(&c, 40);
        let out = fit_cubics(&pts, start_tangent(&c), end_tangent(&c), 0.05);
        assert_eq!(out.len(), 1);
        assert!(out[0][1].dist(c[1]) < 1.0, "{:?}", out[0]);
    }

    #[test]
    fn a_flattened_circle_comes_back_as_a_few_smooth_curves() {
        let ring = flat_circle(P::new(0.0, 0.0), 100.0);
        let path = from_rings(&[ring], 0.2);
        let sp = &path[0];
        assert!(sp.anchors.len() <= 8, "{} anchors", sp.anchors.len());
        assert!(
            sp.anchors.iter().all(|a| a.is_smooth()),
            "no corners on a circle"
        );
        let dev = max_dev(&path, |p| (p.len() - 100.0).abs());
        assert!(dev < 0.6, "{dev}");
    }

    #[test]
    fn small_curves_are_not_mistaken_for_corners() {
        // 0.6 mm radius: each flattened step turns about 35°.
        let path = from_rings(&[flat_circle(P::new(0.0, 0.0), 6.0)], 0.2);
        assert!(
            path[0].anchors.iter().all(|a| a.is_smooth()),
            "{:?}",
            path[0].anchors
        );
    }

    #[test]
    fn two_united_circles_keep_their_two_corners() {
        use crate::boolean::{PathOp, pathfinder};
        use crate::geom::FillRule;
        let a = flat_circle(P::new(-60.0, 0.0), 100.0);
        let b = flat_circle(P::new(60.0, 0.0), 100.0);
        let rings = pathfinder(
            &[(vec![a], FillRule::NonZero), (vec![b], FillRule::NonZero)],
            PathOp::Unite,
        );
        let path = from_rings(&rings, 0.2);
        assert_eq!(path.len(), 1);
        let sp = &path[0];
        let corners = sp.anchors.iter().filter(|a| !a.is_smooth()).count();
        assert_eq!(corners, 2, "{:?}", sp.anchors);
        assert!(sp.anchors.len() <= 8, "{} anchors", sp.anchors.len());
        let dev = max_dev(&path, |p| {
            ((p - P::new(-60.0, 0.0)).len() - 100.0)
                .abs()
                .min(((p - P::new(60.0, 0.0)).len() - 100.0).abs())
        });
        assert!(dev < 0.6, "{dev}");
    }

    /// However evenly a shape's corners turn, its sides stay straight: moved
    /// out with rounded corners too.
    #[test]
    fn even_corners_are_not_taken_for_a_curve() {
        for n in 3..=16 {
            for r in [30.0, 100.0, 400.0] {
                let ring: Vec<P> = (0..n)
                    .map(|k| std::f64::consts::TAU * k as f64 / n as f64)
                    .map(|a| P::new(a.cos(), a.sin()) * r)
                    .collect();
                let off = |by: f64| {
                    let ring = &ring;
                    move |p: P| {
                        let to = (0..n).map(|k| segment_dist(p, ring[k], ring[(k + 1) % n])).fold(f64::INFINITY, f64::min);
                        (to - by).abs()
                    }
                };
                // (Fifteen sides and more turn no further than an arc's steps.)
                if n < 14 {
                    let path = from_rings(std::slice::from_ref(&ring), 0.5);
                    let dev = max_dev(&path, off(0.0));
                    assert!(dev < 1.1, "{n} sides, {r} across: {dev} off");
                    if r > 50.0 && n <= 9 {
                        assert_eq!(path[0].anchors.len(), n, "{r} across");
                    }
                }
                for by in [10.0, 30.0, 100.0, 200.0] {
                    let out = crate::boolean::offset_round(std::slice::from_ref(&ring), crate::geom::FillRule::NonZero, by);
                    // (Rounded in steps, a little inside the true arc.)
                    let steps = out[0].iter().zip(out[0].iter().cycle().skip(1)).map(|(a, b)| off(by)(a.lerp(*b, 0.5)));
                    let steps = steps.fold(0.0, f64::max);
                    let path = from_rings(&out, 0.5);
                    let dev = max_dev(&path, off(by));
                    assert!(dev < steps + 1.5, "{n} sides, {r} across, {by} out: {dev} off, {steps} before");
                    // A side and an arc, a side and an arc.
                    if r > 50.0 && n <= 6 {
                        assert_eq!(path[0].anchors.len(), 2 * n, "{n} sides, {r} across, {by} out: {:?}", path[0]);
                    }
                }
            }
        }
    }

    /// Nor are the sides of a star, which run from the arc round each point
    /// into a corner.
    #[test]
    fn a_star_moved_out_keeps_its_sides() {
        for (points, inner) in [(5, 80.0), (5, 120.0), (8, 150.0), (12, 170.0)] {
            let ring: Vec<P> = (0..2 * points)
                .map(|k| (std::f64::consts::PI * k as f64 / points as f64, if k % 2 == 0 { 200.0 } else { inner }))
                .map(|(a, r)| P::new(a.cos(), a.sin()) * r)
                .collect();
            for by in [10.0, 30.0, 60.0] {
                let off = |p: P| {
                    let n = ring.len();
                    ((0..n).map(|k| segment_dist(p, ring[k], ring[(k + 1) % n])).fold(f64::INFINITY, f64::min) - by).abs()
                };
                let out = crate::boolean::offset_round(std::slice::from_ref(&ring), crate::geom::FillRule::NonZero, by);
                let dev = max_dev(&from_rings(&out, 0.5), off);
                // (An arc's steps are up to 0.3 inside it.)
                assert!(dev < 0.7, "{points} points in to {inner}, {by} out: {dev} off");
            }
        }
    }

    #[test]
    fn a_square_stays_four_straight_corners() {
        let sq = vec![
            P::new(0.0, 0.0),
            P::new(50.0, 0.0),
            P::new(100.0, 0.0),
            P::new(100.0, 100.0),
            P::new(0.0, 100.0),
        ];
        let path = from_rings(&[sq], 0.2);
        let sp = &path[0];
        assert_eq!(sp.anchors.len(), 4, "{:?}", sp.anchors);
        assert!(sp.anchors.iter().all(|a| !a.has_handles()));
    }

    #[test]
    fn simplify_fits_curves_not_corner_points() {
        // A circle drawn as 40 corner points simplifies to a few smooth ones.
        let ring = vec![SubPath {
            anchors: (0..40)
                .map(|k| {
                    let a = k as f64 / 40.0 * std::f64::consts::TAU;
                    Anchor::corner(P::new(a.cos(), a.sin()) * 100.0)
                })
                .collect(),
            closed: true,
        }];
        let out = simplify(&ring, 1.5);
        assert!(out[0].anchors.len() <= 8, "{}", out[0].anchors.len());
        assert!(out[0].anchors.iter().all(|a| a.is_smooth()));
        let dev = max_dev(&out, |p| (p.len() - 100.0).abs());
        assert!(dev < 2.5, "{dev}");
        // A square keeps its corners and gets no more points.
        let sq = vec![SubPath {
            anchors: [
                P::new(0.0, 0.0),
                P::new(10.0, 0.0),
                P::new(10.0, 10.0),
                P::new(0.0, 10.0),
            ]
            .into_iter()
            .map(Anchor::corner)
            .collect(),
            closed: true,
        }];
        let out = simplify(&sq, 1.0);
        assert_eq!(out[0].anchors.len(), 4);
        assert!(out[0].anchors.iter().all(|a| !a.has_handles()));
    }

    fn parse(d: &str) -> BezPath {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path id="p" d="{d}" fill="black"/></svg>"#
        );
        let tree = crate::svg::parse_tree(svg.as_bytes()).unwrap();
        let Some(usvg::Node::Path(p)) = tree.node_by_id("p") else {
            panic!()
        };
        from_usvg(p.data(), IDENTITY)
    }

    #[test]
    fn reads_lines_curves_and_closes_cleanly() {
        let p = parse("M10 10 L50 10 C60 10 60 40 50 40 Z");
        assert_eq!(p.len(), 1);
        assert!(p[0].closed);
        assert_eq!(p[0].anchors.len(), 3);
        assert_eq!(p[0].anchors[1].h_out, P::new(60.0, 10.0));
        assert_eq!(p[0].anchors[2].h_in, P::new(60.0, 40.0));
        assert_eq!(to_svg_d(&p), "M10 10 L50 10 C60 10 60 40 50 40 Z");
        // A circle comes in as four smooth anchors and writes back as curves.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle id="c" cx="50" cy="50" r="20"/></svg>"#;
        let tree = crate::svg::parse_tree(svg.as_bytes()).unwrap();
        let Some(usvg::Node::Path(c)) = tree.node_by_id("c") else {
            panic!()
        };
        let c = from_usvg(c.data(), IDENTITY);
        assert_eq!(c[0].anchors.len(), 4);
        assert!(c[0].closed && c[0].anchors.iter().all(|a| a.is_smooth()));
    }

    #[test]
    fn split_keeps_the_shape_and_delete_removes_points() {
        let mut p = parse("M0 0 C0 50 100 50 100 0");
        let before: Vec<P> = sample(&p[0].cubic(0, 1), 10);
        let (s, k) = split(&mut p, 0, 0, 0.5);
        assert_eq!((s, k), (0, 1));
        assert_eq!(p[0].anchors.len(), 3);
        let mid = cubic_at(&p[0].cubic(0, 1), 1.0);
        assert!(
            (mid - before[5]).len() < 1e-9,
            "the new point is on the old curve"
        );
        let q = cubic_at(&p[0].cubic(1, 2), 0.5);
        assert!(
            (q - cubic_at(
                &[
                    before[0],
                    P::new(0.0, 50.0),
                    P::new(100.0, 50.0),
                    before[10]
                ],
                0.75
            ))
            .len()
                < 1e-9
        );
        delete(&mut p, &[(0, 1)]);
        assert_eq!(p[0].anchors.len(), 2);
        delete(&mut p, &[(0, 0)]);
        assert!(p.is_empty(), "one point isn't a path");
    }

    #[test]
    fn simplify_keeps_the_shape_with_fewer_points() {
        // A circle drawn with 64 corner points.
        let ring: Vec<P> = (0..64)
            .map(|k| {
                let a = k as f64 / 64.0 * std::f64::consts::TAU;
                P::new(100.0 * a.cos(), 100.0 * a.sin())
            })
            .collect();
        let p = vec![SubPath {
            anchors: ring.iter().map(|&q| Anchor::corner(q)).collect(),
            closed: true,
        }];
        let s = simplify(&p, 3.0);
        let n = s[0].anchors.len();
        assert!(n < 20, "{n} points");
        for (a, b) in s[0].segments() {
            for q in sample(&s[0].cubic(a, b), 8) {
                assert!((q.len() - 100.0).abs() < 6.0, "{}", q.len());
            }
        }
        // A square keeps its corners.
        let sq = from_rings(
            &[vec![
                P::new(0.0, 0.0),
                P::new(50.0, 0.0),
                P::new(100.0, 0.0),
                P::new(100.0, 100.0),
                P::new(0.0, 100.0),
            ]],
            0.5,
        );
        assert_eq!(sq[0].anchors.len(), 4);
        assert_eq!(simplify(&sq, 0.5)[0].anchors.len(), 4);
        assert!(
            simplify(&sq, 0.5)[0]
                .anchors
                .iter()
                .all(|a| !a.has_handles())
        );
    }

    #[test]
    fn shapes_have_the_right_size() {
        let r = rect(P::new(10.0, 10.0), P::new(-10.0, -20.0), 0.0);
        assert_eq!(r[0].anchors.len(), 4);
        let b = bounds(&r);
        assert_eq!((b.width(), b.height()), (20.0, 30.0));
        let rr = rect(P::new(0.0, 0.0), P::new(100.0, 50.0), 10.0);
        assert_eq!(rr[0].anchors.len(), 8);
        let b = bounds(&rr);
        assert!((b.width() - 100.0).abs() < 1e-6 && (b.height() - 50.0).abs() < 1e-6);
        let e = ellipse(P::new(0.0, 0.0), P::new(100.0, 60.0));
        let b = bounds(&e);
        assert!((b.width() - 100.0).abs() < 0.5 && (b.height() - 60.0).abs() < 0.5);
        // A circle drawn this way is within 0.03% of round.
        for (a, z) in e[0].segments() {
            for q in sample(&e[0].cubic(a, z), 8) {
                let d = ((q.x - 50.0) / 50.0).powi(2) + ((q.y - 30.0) / 30.0).powi(2);
                assert!((d - 1.0).abs() < 0.003, "{d}");
            }
        }
        let h = polygon(P::new(0.0, 0.0), 10.0, 6, 0.0);
        assert_eq!(h[0].anchors.len(), 6);
        let st = star(P::new(0.0, 0.0), 10.0, 4.0, 5, 0.0);
        assert_eq!(st[0].anchors.len(), 10);
        assert!((st[0].anchors[1].p.len() - 4.0).abs() < 1e-9);
        assert_eq!(
            constrain_45(P::new(0.0, 0.0), P::new(10.0, 1.0)),
            P::new(10.0, 0.0)
        );
        let rev = reversed(&rr[0]);
        assert_eq!(rev.anchors[0].p, rr[0].anchors[7].p);
        assert_eq!(rev.anchors[0].h_out, rr[0].anchors[7].h_in);
    }

    #[test]
    fn trimmed_curve_search_matches_a_full_scan() {
        // Increasing, decreasing, vertical, looping and near-flat cubics.
        for svg in [
            "M0 0 C 2 150 90 -170 100 0",
            "M100 0 C 90 -170 2 150 0 0",
            "M5 100 C 50 100 -70 20 5 0",
            "M0 0 C 100 200 -120 -90 20 40",
            "M0 1 C 0 1 0 1 100 1",
        ] {
            let path = parse(svg);
            let c = path[0].cubic(0, 1);
            let pts = sample(&c, 48);
            for &p in &pts {
                for (q, tol) in [
                    (p, 0.),
                    (p, 1e-12),
                    (p + P::new(0.25, -0.25), 0.5),
                    (p + P::new(3., 2.), 1.),
                ] {
                    // The old search also rejects points outside the control box.
                    // At zero tolerance a sampled flat coordinate can round just outside it.
                    if c.iter().all(|p| q.x < p.x - tol)
                        || c.iter().all(|p| q.x > p.x + tol)
                        || c.iter().all(|p| q.y < p.y - tol)
                        || c.iter().all(|p| q.y > p.y + tol)
                    {
                        assert_eq!(hit_segment(&path, q, tol), None);
                        continue;
                    }
                    let mut best = None;
                    for (k, w) in pts.windows(2).enumerate() {
                        let d = w[1] - w[0];
                        let u = if d.dot(d) > 1e-12 {
                            ((q - w[0]).dot(d) / d.dot(d)).clamp(0., 1.)
                        } else {
                            0.
                        };
                        let dist = (w[0] + d * u - q).len();
                        if dist <= tol && best.is_none_or(|(b, _)| dist < b) {
                            let (a, b) = (k as f64 / 48., (k + 1) as f64 / 48.);
                            best = Some((dist, a + (b - a) * u));
                        }
                    }
                    assert_eq!(
                        hit_segment(&path, q, tol),
                        best.map(|(_, t)| (0, 0, t)),
                        "{svg} {q:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hit_tests_find_points_and_segments() {
        let p = parse("M0 0 L100 0 L100 100 Z");
        assert_eq!(hit_anchor(&p, P::new(99.0, 1.0), 3.0), Some((0, 1)));
        let (s, a, t) = hit_segment(&p, P::new(50.0, 1.0), 3.0).unwrap();
        assert_eq!((s, a), (0, 0));
        assert!((t - 0.5).abs() < 0.03);
        let (_, a, _) = hit_segment(&p, P::new(49.0, 51.0), 3.0).unwrap();
        assert_eq!(a, 2, "the closing segment");
    }

    #[test]
    fn curvature_runs_through_three_points_on_their_circle() {
        // Three points on a circle of radius 100, unevenly spaced: the
        // curve through them stays on it, ends included.
        for (a0, a1, a2) in [(200.0f64, 270.0, 340.0), (190.0, 230.0, 330.0)] {
            let on = |deg: f64| {
                let r = deg.to_radians();
                P::new(100.0 * r.cos(), 100.0 * r.sin())
            };
            let pts = [(on(a0), false), (on(a1), false), (on(a2), false)];
            let sp = curvature_spline(&pts, false);
            assert!(!sp.closed && sp.anchors.len() == 3);
            // The middle point is smooth; each end has its one handle,
            // into the curve.
            assert!(sp.anchors[1].is_smooth());
            assert!(
                sp.anchors[0].h_in == sp.anchors[0].p && sp.anchors[0].h_out != sp.anchors[0].p
            );
            assert!(
                sp.anchors[2].h_out == sp.anchors[2].p && sp.anchors[2].h_in != sp.anchors[2].p
            );
            for (a, b) in sp.segments() {
                for q in sample(&sp.cubic(a, b), 16) {
                    assert!((q.len() - 100.0).abs() < 1.0, "off the circle: {}", q.len());
                }
            }
        }
    }

    #[test]
    fn curvature_corners_lines_loops_and_points_with_no_direction() {
        let (a, b, c) = (P::new(0.0, 0.0), P::new(100.0, 80.0), P::new(200.0, 0.0));
        // Two points: a line.
        let line = curvature_spline(&[(a, false), (c, false)], false);
        assert!(line.anchors.iter().all(|x| !x.has_handles()));
        // A corner in the middle: two lines (the ends have no tangent to
        // take up).
        let v = curvature_spline(&[(a, false), (b, true), (c, false)], false);
        assert!(v.anchors.iter().all(|x| !x.has_handles()));
        // A corner at one end: no handle there, and the other end curves.
        let e = curvature_spline(&[(a, true), (b, false), (c, false)], false);
        assert!(!e.anchors[0].has_handles());
        assert!(e.anchors[1].is_smooth() && e.anchors[2].h_in != e.anchors[2].p);
        // Closed: smooth all round, and only with three points or more.
        let ring = curvature_spline(&[(a, false), (b, false), (c, false)], true);
        assert!(ring.closed && ring.anchors.iter().all(|x| x.is_smooth()));
        assert!(!curvature_spline(&[(a, false), (c, false)], true).closed);
        // Handles between a third and two thirds of their chord.
        let h = (ring.anchors[1].h_out - b).len() / (c - b).len();
        assert!((1.0 / 3.0 - 1e-9..=2.0 / 3.0 + 1e-9).contains(&h), "{h}");
        // A narrow V comes to a point: no swinging round a huge circle.
        let narrow = curvature_spline(
            &[
                (a, false),
                (P::new(5.0, 300.0), false),
                (P::new(10.0, 0.0), false),
            ],
            false,
        );
        let tip = narrow.anchors[1];
        assert!((tip.h_out - tip.p).len() < 30.0, "{:?}", tip);
        // The same point twice, or a fold straight back: corners, no NaN.
        for pts in [
            vec![(a, false), (a, false), (c, false)],
            vec![(a, false), (c, false), (P::new(100.0, 0.0), false)],
            vec![(a, false), (a, false), (a, false)],
        ] {
            for closed in [false, true] {
                let sp = curvature_spline(&pts, closed);
                for x in &sp.anchors {
                    for v in [x.p, x.h_in, x.h_out] {
                        assert!(v.x.is_finite() && v.y.is_finite());
                    }
                }
            }
        }
        assert!(smooth_handles(a, a, c).is_none());
    }

    /// Every segment's handles lead along its chord: none points back,
    /// which would hook the curve before it reaches the next point.
    fn no_hooks(sp: &SubPath) {
        for (a, b) in sp.segments() {
            let c = sp.cubic(a, b);
            let chord = c[3] - c[0];
            assert!((c[1] - c[0]).dot(chord) >= -1e-9, "hook leaving {a}: {c:?}");
            assert!((c[3] - c[2]).dot(chord) >= -1e-9, "hook arriving at {b}: {c:?}");
        }
    }

    #[test]
    fn curvature_short_then_long_chord_has_no_hook() {
        // A short step, then a long one back past where it began: the
        // circle through the three would leave the middle point going the
        // wrong way and loop round its far side to the next.
        let (a, b) = (P::new(0.0, 0.0), P::new(10.0, 0.0));
        for next in [P::new(-100.0, 100.0), P::new(-20.0, 30.0), P::new(-300.0, 60.0)] {
            for (first, last) in [(false, false), (true, true), (false, true)] {
                let pts = [(a, first), (b, false), (next, last)];
                let sp = curvature_spline(&pts, false);
                assert!(sp.anchors[1].is_smooth());
                no_hooks(&sp);
            }
            no_hooks(&curvature_spline(&[(a, false), (b, false), (next, false)], true));
        }
        // A short first step, a long climb, a corner.
        let pts = [
            (P::new(0.0, 0.0), true),
            (P::new(1.0, 0.0), false),
            (P::new(0.5, 100.0), false),
            (P::new(80.0, 100.0), true),
        ];
        no_hooks(&curvature_spline(&pts, false));
        // Unevenly spaced points all round: never a hook.
        for i in 0..24 {
            for j in 0..24 {
                let ang = |k: i32| (k as f64 * 15.0).to_radians();
                let prev = P::new(5.0 * ang(i).cos(), 5.0 * ang(i).sin());
                let next = P::new(120.0 * ang(j).cos() + 30.0, 120.0 * ang(j).sin());
                let pts = [(prev, false), (P::new(0.0, 0.0), false), (next, false)];
                no_hooks(&curvature_spline(&pts, false));
            }
        }
    }

    #[test]
    fn curvature_handles_turn_gradually_past_a_semicircle() {
        // Moving the next point a little moves the middle point's handles a
        // little, through the turn where the circle's tangent gives way.
        let (prev, p) = (P::new(0.0, 0.0), P::new(10.0, 0.0));
        let mut last: Option<(P, P)> = None;
        for k in 0..=400 {
            let t = k as f64 / 400.0 * std::f64::consts::PI * 0.95;
            let next = p + P::new(100.0 * t.cos(), 100.0 * t.sin());
            let (h_in, h_out) = smooth_handles(prev, p, next).unwrap();
            if let Some((i0, o0)) = last {
                assert!(
                    h_in.dist(i0) < 0.5 && h_out.dist(o0) < 2.0,
                    "jump at {k}: {:?} → {:?}",
                    (i0, o0),
                    (h_in, h_out)
                );
            }
            last = Some((h_in, h_out));
        }
    }

    #[test]
    fn measured_handles_zero_length_closing_segment_and_nan_part() {
        let sp = SubPath {
            anchors: vec![
                Anchor::corner(P::new(0.0, 0.0)),
                Anchor::corner(P::new(100.0, 0.0)),
                Anchor::corner(P::new(100.0, 100.0)),
                Anchor::corner(P::new(0.0, 0.0)),
            ],
            closed: true,
        };
        let m = Measured::new(&sp).unwrap();
        let rev = Measured::new(&reversed(&sp)).unwrap();
        for f in [0.1, 0.4, 0.8] {
            let (p1, _) = m.at(f);
            let (p2, _) = rev.at(m.from_other_end(f));
            assert!(p1.dist(p2) < 1e-6, "f={f}: {p1:?} vs {p2:?}");
        }
        assert!(m.part(f64::NAN, 0.5).is_none());
        assert!(m.part(0.2, f64::NAN).is_none());
    }
}

#[cfg(test)]
mod curvature_edit_tests {
    use super::*;

    fn drawn(closed: bool) -> (Vec<(P, bool)>, SubPath) {
        let pts: Vec<(P, bool)> = [(0.0, 0.0), (100.0, -80.0), (220.0, -20.0), (300.0, 90.0), (180.0, 160.0)]
            .iter()
            .map(|&(x, y)| (P::new(x, y), false))
            .collect();
        let sp = curvature_spline(&pts, closed);
        (pts, sp)
    }

    fn same(a: &SubPath, b: &SubPath) {
        assert_eq!(a.closed, b.closed);
        assert_eq!(a.anchors.len(), b.anchors.len());
        for (k, (x, y)) in a.anchors.iter().zip(&b.anchors).enumerate() {
            assert!(
                x.p.dist(y.p) < 1e-6 && x.h_in.dist(y.h_in) < 1e-6 && x.h_out.dist(y.h_out) < 1e-6,
                "anchor {k}: {x:?} vs {y:?}"
            );
        }
    }

    #[test]
    fn a_removed_point_leaves_the_curve_through_the_rest() {
        for closed in [false, true] {
            for i in 0..5 {
                let (mut pts, mut sp) = drawn(closed);
                assert!(curvature_remove(&mut sp, i));
                pts.remove(i);
                same(&sp, &curvature_spline(&pts, closed));
            }
        }
        // Down to two points: a line, open.
        let (_, mut sp) = drawn(true);
        for _ in 0..3 {
            curvature_remove(&mut sp, 0);
        }
        assert!(!sp.closed && sp.anchors.iter().all(|a| !a.has_handles()));
        assert!(!curvature_remove(&mut sp, 9));
    }

    #[test]
    fn going_on_from_a_placed_end_is_the_curve_drawn_in_one_go() {
        let (pts, _) = drawn(false);
        let mut sp = curvature_spline(&pts[..3], false);
        curvature_extend(&mut sp, false, pts[3].0, EndCurve::Smooth, false);
        same(&sp, &curvature_spline(&pts[..4], false));
        curvature_extend(&mut sp, false, pts[4].0, EndCurve::Smooth, false);
        same(&sp, &curvature_spline(&pts, false));
        // From the start: the same path, the other way round.
        let back: Vec<(P, bool)> = pts.iter().rev().copied().collect();
        let mut sp = curvature_spline(&back[..4], false);
        let mut fwd = reversed(&sp);
        curvature_extend(&mut fwd, true, back[4].0, EndCurve::Smooth, false);
        curvature_extend(&mut sp, false, back[4].0, EndCurve::Smooth, false);
        same(&reversed(&fwd), &sp);
        // An end that keeps its curve: the stretches already there don't move.
        let mut kept = curvature_spline(&pts[..4], false);
        let was = kept.clone();
        curvature_extend(&mut kept, false, pts[4].0, EndCurve::Keep, true);
        assert_eq!(kept.anchors.len(), 5);
        for (a, b) in was.segments() {
            assert_eq!(was.cubic(a, b), kept.cubic(a, b));
        }
        assert!(!kept.anchors[4].has_handles(), "a corner");
        // Closed: every stretch that was there is as it was.
        let mut ring = was.clone();
        curvature_close(&mut ring, false, EndCurve::Keep);
        assert!(ring.closed && ring.anchors.len() == 4);
        for (a, b) in was.segments() {
            assert_eq!(was.cubic(a, b), ring.cubic(a, b));
        }
    }

    #[test]
    fn a_moved_point_recurves_only_the_two_stretches_at_it() {
        let (_, was) = drawn(false);
        let mut sp = was.clone();
        let q = P::new(240.0, -90.0);
        assert!(curvature_move(&mut sp, 2, q));
        assert_eq!(sp.anchors[2].p, q);
        assert!(sp.anchors[2].is_smooth());
        // The stretches beyond its neighbours are untouched.
        assert_eq!(sp.cubic(0, 1), was.cubic(0, 1));
        assert_eq!(sp.cubic(3, 4), was.cubic(3, 4));
        // Its neighbours keep the way they point, on its side too.
        for (j, out) in [(1, true), (3, false)] {
            let h = |s: &SubPath| {
                let a = s.anchors[j];
                (if out { a.h_out } else { a.h_in }) - a.p
            };
            assert!(cross(h(&sp), h(&was)).abs() < 1e-6 && h(&sp).dot(h(&was)) > 0.0);
        }
        // A corner stays one, and a point that isn't there is no move.
        let mut v = curvature_spline(&[(P::new(0.0, 0.0), false), (P::new(50.0, 50.0), true), (P::new(100.0, 0.0), false)], false);
        curvature_move(&mut v, 1, P::new(50.0, 90.0));
        assert!(!v.anchors[1].has_handles());
        assert!(!curvature_move(&mut v, 7, q));
    }

    #[test]
    fn a_point_added_on_a_stretch_keeps_its_shape() {
        let (_, was) = drawn(true);
        for seg in 0..5 {
            let mut sp = was.clone();
            let (a, b) = was.segments()[seg];
            let at = cubic_at(&was.cubic(a, b), 0.4);
            let i = curvature_insert(&mut sp, seg, 0.4).unwrap();
            assert_eq!(sp.anchors.len(), 6);
            assert!(sp.anchors[i].p.dist(at) < 1e-9);
            assert!(sp.anchors[i].is_smooth());
            for t in [0.1, 0.4, 0.9] {
                let p = cubic_at(&was.cubic(a, b), t);
                assert!(hit_segment(&vec![sp.clone()], p, 1e-3).is_some(), "stretch {seg} at {t}");
            }
        }
        assert!(curvature_insert(&mut was.clone(), 5, 0.5).is_none());
        // On a straight stretch: handles along it, so a drag bends it evenly.
        let mut l = curvature_spline(&[(P::new(0.0, 0.0), false), (P::new(90.0, 0.0), false)], false);
        let i = curvature_insert(&mut l, 0, 0.5).unwrap();
        let a = l.anchors[i];
        assert!(a.is_smooth() && a.h_in.y.abs() < 1e-9 && a.h_out.y.abs() < 1e-9);
        // Smooth, then a corner's ends: a point with no direction stays.
        assert!(curvature_is_smooth(&l, i) && !curvature_is_smooth(&l, 0));
        let mut dot = SubPath { anchors: vec![Anchor::corner(P::new(1.0, 1.0))], closed: false };
        assert!(!curvature_smooth(&mut dot, 0));
        // A point added on a straight segment is where it was clicked, and
        // a click out of reach of the segment finds nothing.
        for x in [10.0, 25.0, 50.0, 90.0] {
            let mut line = vec![SubPath {
                anchors: vec![Anchor::corner(P::new(0.0, 0.0)), Anchor::corner(P::new(100.0, 0.0))],
                closed: false,
            }];
            let (s, a, t) = hit_segment(&line, P::new(x, 1.0), 5.0).unwrap();
            let at = split(&mut line, s, a, t);
            assert!((line[at.0].anchors[at.1].p.x - x).abs() < 0.05, "{x}: {:?}", line[at.0].anchors[at.1].p);
            assert!(hit_segment(&line, P::new(x, 10.0), 5.0).is_none());
            assert!(hit_segment(&line, P::new(106.0, 0.0), 5.0).is_none());
        }
    }

    #[test]
    fn a_straight_segment_is_hit_where_the_pointer_is() {
        // A straight segment isn't walked: the pointer is dropped onto the
        // line. What comes back is still the curve's parameter, which
        // isn't how far along the line that is.
        let (a, b) = (P::new(10.0, 20.0), P::new(130.0, 70.0));
        let line = vec![SubPath { anchors: vec![Anchor::corner(a), Anchor::corner(b)], closed: false }];
        let c = line[0].cubic(0, 1);
        let off = P::new(-5.0, 12.0) * (1.0 / 13.0);
        for k in 0..=40 {
            let u = k as f64 / 40.0;
            let on = a.lerp(b, u);
            let (s, i, t) = hit_segment(&line, on + off * 2.0, 3.0).unwrap();
            assert_eq!((s, i), (0, 0));
            assert!(cubic_at(&c, t).dist(on) < 1e-9, "{u}: {t} is {:?}", cubic_at(&c, t));
            let mut cut = line.clone();
            let at = split(&mut cut, s, i, t);
            assert!(cut[at.0].anchors[at.1].p.dist(on) < 1e-9, "{u}");
            assert!(hit_segment(&line, on + off * 4.0, 3.0).is_none(), "{u}");
        }
        // Past an end, the end; of two segments, the nearer.
        let (_, _, t) = hit_segment(&line, b + P::new(1.0, 0.0), 3.0).unwrap();
        assert_eq!(t, 1.0);
        let two = vec![line[0].clone(), SubPath {
            anchors: vec![Anchor::corner(a + off * 3.0), Anchor::corner(b + off * 3.0)],
            closed: false,
        }];
        assert_eq!(hit_segment(&two, a.lerp(b, 0.5) + off * 2.0, 3.0).unwrap().0, 1);
        assert_eq!(hit_segment(&two, a.lerp(b, 0.5) + off, 3.0).unwrap().0, 0);
        // A point alone, or two on one spot: within reach of it.
        let dot = vec![SubPath { anchors: vec![Anchor::corner(a), Anchor::corner(a)], closed: false }];
        assert!(hit_segment(&dot, a + P::new(2.0, 0.0), 3.0).is_some());
        assert!(hit_segment(&dot, a + P::new(4.0, 0.0), 3.0).is_none());
    }
}

//! Contour fill's rows: round the outline, inward, or in circles; as
//! separate rings, or wound into spirals. (Which of them it is, and how its
//! rings are joined, are settings: see [`crate::params::Params`].)
//!
//! Rings that lie one inside the next make a part. Where a ring divides (at
//! the bar of an H, or round a hole) each piece begins a part of its own,
//! and a part is what one spiral can wind through without leaving its rows.

use crate::boolean::{self, ring_area};
use crate::geom::{Bounds, FillRule, P, Polyline, point_inside};

/// What a contour's rows go round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Follow {
    /// The shape's own outline.
    Shape,
    /// Circles, cut off where they meet the outline.
    Circle,
}

impl Follow {
    pub fn name(self) -> &'static str {
        match self {
            Follow::Shape => "shape",
            Follow::Circle => "circle",
        }
    }
    pub fn parse(s: &str) -> Option<Follow> {
        match s {
            "shape" => Some(Follow::Shape),
            "circle" => Some(Follow::Circle),
            _ => None,
        }
    }
}

/// How the rows that follow a shape are spaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rows {
    /// As far apart everywhere: the outline moved inward.
    Even,
    /// Each a smaller copy of the outline, closer where it's narrow.
    Flexible,
}

impl Rows {
    pub fn name(self) -> &'static str {
        match self {
            Rows::Even => "even",
            Rows::Flexible => "flexible",
        }
    }
    pub fn parse(s: &str) -> Option<Rows> {
        match s {
            "even" => Some(Rows::Even),
            "flexible" => Some(Rows::Flexible),
            _ => None,
        }
    }
}

/// How even rows go past a corner into the shape, as a heart has at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bends {
    /// Round it, as far from it as everywhere.
    Round,
    /// With a corner of their own, which reaches further in with each.
    Sharp,
}

impl Bends {
    pub fn name(self) -> &'static str {
        match self {
            Bends::Round => "round",
            Bends::Sharp => "sharp",
        }
    }
    pub fn parse(s: &str) -> Option<Bends> {
        match s {
            "round" => Some(Bends::Round),
            "sharp" => Some(Bends::Sharp),
            _ => None,
        }
    }
}

/// What the thread does from one ring to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RingJoin {
    /// A stitch or two across to it.
    Sewn,
    /// It's tied off and cut.
    Cut,
}

impl RingJoin {
    pub fn name(self) -> &'static str {
        match self {
            RingJoin::Sewn => "sewn",
            RingJoin::Cut => "cut",
        }
    }
    pub fn parse(s: &str) -> Option<RingJoin> {
        match s {
            "sewn" => Some(RingJoin::Sewn),
            "cut" => Some(RingJoin::Cut),
            _ => None,
        }
    }
}

/// The rings of one part, the outermost first (round a hole, the one
/// nearest the hole). None repeats its first point.
pub type Part = Vec<Polyline>;

/// A shape's rows `spacing` apart, by part. `flexible` rows are smaller
/// copies of the outline, for each piece of the shape that has a middle to
/// shrink to (see [`middle_seeing_all`]) and isn't too long for its width
/// (see [`copies`]); the others' are even. `wound`:
/// for spirals. Unless `bends` says, rows turn gently at a notch sharper than
/// square: kept, it would soon divide them (a heart's into its two lobes).
pub fn parts(rings: &[Polyline], rule: FillRule, spacing: f64, flexible: bool, wound: bool, bends: Option<Bends>) -> Vec<Part> {
    if !flexible {
        return even_parts(rings, rule, spacing, wound, bends);
    }
    let mut out = Vec::new();
    for piece in boolean::parts(rings, rule) {
        match &piece[..] {
            [ring] if let Some(rows) = middle_seeing_all(ring).and_then(|c| copies(ring, c, spacing)) => out.push(rows),
            _ => out.extend(even_parts(&piece, FillRule::EvenOdd, spacing, wound, bends)),
        }
    }
    out.retain(|part| !part.is_empty());
    out
}

/// How `rings`' even rows turn unless it's said.
pub fn usual_bends(rings: &[Polyline], rule: FillRule) -> Bends {
    if boolean::Outline::new(rings, rule).offset(0.0).iter().any(|r| notched(r)) { Bends::Round } else { Bends::Sharp }
}

fn even_parts(rings: &[Polyline], rule: FillRule, spacing: f64, wound: bool, bends: Option<Bends>) -> Vec<Part> {
    let round = bends.unwrap_or_else(|| usual_bends(rings, rule)) == Bends::Round;
    let outline = boolean::Outline::new(rings, rule);
    let levels = crate::design::levels(1000, |i| {
        let d = -spacing * (i as f64 + 0.5);
        let level: Vec<Ring> = if round { outline.offset_round(d) } else { outline.offset(d) }
            .into_iter()
            .filter(|r| r.len() >= 3 && ring_area(r) > spacing * spacing)
            .map(Ring::new)
            .collect();
        (!level.is_empty()).then_some(level)
    });
    // Nothing fits half a (wide) spacing in: one ring, as far in as it goes.
    if levels.is_empty() && spacing > 10.0 * crate::params::defaults::CONTOUR_COVERS {
        let least = 5.0 * crate::params::defaults::CONTOUR_COVERS;
        let mut d = spacing * 0.5;
        while d > least {
            d = (d * 0.7).max(least);
            let ring = |r: &Polyline| r.len() >= 3 && ring_area(r) > d * d;
            let found: Vec<Part> = outline.offset(-d).into_iter().filter(ring).map(|r| vec![r]).collect();
            if !found.is_empty() {
                return found;
            }
        }
    }
    // Each ring goes on the part of the one before it, unless that divides
    // here, or two meet, or (for a spiral, which can't wind from the whole of
    // one to a corner of it) the next is of only a piece of it: the others
    // had no room for one.
    let mut out: Vec<Part> = Vec::new();
    let mut before: Vec<(Ring, usize)> = Vec::new();
    for level in levels {
        let from: Vec<Vec<usize>> = level
            .iter()
            .map(|r| {
                // (A hole that was inside the ring before and isn't inside
                // this one has met it: that's a parting too.)
                let met = |k: usize| {
                    !r.hole
                        && before.iter().any(|(h, _)| h.hole && before[k].0.holds(h) && !r.holds(h))
                };
                let next = |k: usize| {
                    r.is_next_of(&before[k].0) && !met(k) && !(wound && leaves(&before[k].0, r, spacing))
                };
                (0..before.len()).filter(|&k| next(k)).collect()
            })
            .collect();
        let mut nexts = vec![0; before.len()];
        from.iter().flatten().for_each(|&k| nexts[k] += 1);
        before = level
            .into_iter()
            .zip(from)
            .map(|(ring, from)| {
                let part = match from[..] {
                    [k] if nexts[k] == 1 => before[k].1,
                    _ => {
                        out.push(Vec::new());
                        out.len() - 1
                    }
                };
                out[part].push(ring.pts.clone());
                (ring, part)
            })
            .collect();
    }
    out
}

/// Whether a turn from `before` can't wind in to `ring`, the next one in:
/// it's of only a piece of it, the rest having no room for another. One leg
/// of an H has: the turn would cross to it over the gap between them. (The
/// horns of a heart's middle rows are left too, but only drawn in: a turn
/// comes in from them inside the shape, and a heart is one spiral.)
fn leaves(before: &Ring, ring: &Ring, spacing: f64) -> bool {
    if ring.hole {
        return false;
    }
    let grown = boolean::Outline::new(std::slice::from_ref(&ring.pts), FillRule::NonZero).offset_sharp(spacing * 1.2);
    let round = crate::geom::polyline_length(&before.pts);
    let step = (spacing * 0.5).max(round / 400.0);
    let mut line = before.pts.clone();
    line.push(line[0]);
    let alone: Vec<bool> =
        walk(&line, step).iter().map(|&p| !point_inside(&grown, FillRule::NonZero, p)).collect();
    let most = (spacing * 4.0 / step).ceil().max(3.0) as usize;
    // (Twice round, for a stretch across where it begins.)
    let (mut run, mut longest) = (0, 0);
    for &a in alone.iter().chain(&alone) {
        run = if a { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    if longest <= most || longest as f64 * step > spacing * 40.0 {
        return longest > most;
    }
    let from = walk(&begun_near(&before.pts, centroid(&ring.pts)), step);
    let to = walk(&begun_near(&ring.pts, from[0]), step);
    blend(&from, &to, spacing, step).iter().any(|&p| {
        !point_inside(std::slice::from_ref(&before.pts), FillRule::NonZero, p)
            && begun_near(&before.pts, p)[0].dist(p) > spacing * 0.3
    })
}

struct Ring {
    pts: Polyline,
    /// Round a hole, rather than round the outside.
    hole: bool,
    bounds: Bounds,
}

impl Ring {
    fn new(pts: Polyline) -> Ring {
        let mut bounds = Bounds::empty();
        pts.iter().for_each(|&p| bounds.add(p));
        Ring { hole: signed_area(&pts) < 0.0, pts, bounds }
    }

    /// Whether this ring, one level further in, is `before` moved inward.
    fn is_next_of(&self, before: &Ring) -> bool {
        if self.hole != before.hole {
            return false;
        }
        // (Round a hole, inward from it is outward.)
        if self.hole { self.holds(before) } else { before.holds(self) }
    }

    fn holds(&self, small: &Ring) -> bool {
        let (b, s) = (&self.bounds, &small.bounds);
        b.min.x <= s.min.x
            && b.min.y <= s.min.y
            && b.max.x >= s.max.x
            && b.max.y >= s.max.y
            && point_inside(std::slice::from_ref(&self.pts), FillRule::EvenOdd, small.pts[0])
    }
}

/// Whether `ring` has a corner into the shape sharper than a square one's,
/// as a heart has at the top.
fn notched(ring: &[P]) -> bool {
    let n = ring.len();
    (0..n).any(|i| {
        let (a, b) = ((ring[i] - ring[(i + n - 1) % n]).norm(), (ring[(i + 1) % n] - ring[i]).norm());
        crate::geom::cross(a, b) < 0.0 && a.dot(b) < -0.02
    })
}

fn signed_area(r: &[P]) -> f64 {
    (0..r.len()).map(|i| crate::geom::cross(r[i], r[(i + 1) % r.len()])).sum::<f64>() * 0.5
}

/// How near each other, of the spacing, copies of an outline may lie along
/// half of it: nearer, down the sides of a long bar, the thread piles up. (A
/// five-pointed star's lie at 0.44 of it, a bar's three times as long as it's
/// wide at 0.39.)
const NEAREST_COPIES: f64 = 0.35;

/// Copies of `ring` shrinking toward `c`, `spacing` apart over most of it
/// (where it's nearer `c` than that, closer). `None` where that would be too
/// close (see [`NEAREST_COPIES`]).
fn copies(ring: &[P], c: P, spacing: f64) -> Option<Part> {
    let mut far: Vec<f64> = walk(ring, spacing.max(5.0)).iter().map(|p| p.dist(c)).collect();
    far.sort_by(f64::total_cmp);
    let usual = far[far.len() * 3 / 5];
    let n = (usual / spacing).round().max(1.0);
    // (How far `c` is from each side, square to it: what the copies of that
    // side share out between them.)
    let mut sides: Vec<(f64, f64)> = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| (crate::geom::cross((b - a).norm(), c - a).abs(), a.dist(b)))
        .collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = sides.iter().map(|s| s.1).sum::<f64>() * 0.5;
    let mut gone = 0.0;
    let near = sides.iter().find(|s| {
        gone += s.1;
        gone >= half
    })?;
    if n > 1.0 && near.0 / n < spacing * NEAREST_COPIES {
        return None;
    }
    let rows = (0..n as usize)
        .map(|k| {
            let size = 1.0 - (k as f64 + 0.5) / n;
            ring.iter().map(|&p| c + (p - c) * size).collect::<Polyline>()
        })
        .filter(|r| ring_area(r) > spacing * spacing * 0.25 || n < 2.0)
        .collect();
    Some(rows)
}

/// A point every point of the outline can be seen from, straight across the
/// shape, near its center of mass: smaller copies of the outline round it
/// stay inside the shape and never cross. None where there's no such point
/// (an H, a crescent).
pub fn middle_seeing_all(ring: &[P]) -> Option<P> {
    // The part of the plane inside every edge.
    let way = signed_area(ring).signum();
    let mut b = Bounds::empty();
    ring.iter().for_each(|&p| b.add(p));
    let mut seen: Polyline = vec![b.min, P::new(b.max.x, b.min.y), b.max, P::new(b.min.x, b.max.y)];
    for i in 0..ring.len() {
        let (a, d) = (ring[i], ring[(i + 1) % ring.len()] - ring[i]);
        if d.len() < 1e-6 {
            continue;
        }
        // (A tenth of a millimetre of give: a drawn curve is never quite
        // smooth.)
        let inside = |p: P| crate::geom::cross(d.norm(), p - a) * way + 1.0;
        let mut kept = Vec::with_capacity(seen.len() + 1);
        for k in 0..seen.len() {
            let (p, q) = (seen[k], seen[(k + 1) % seen.len()]);
            let (u, v) = (inside(p), inside(q));
            if u >= 0.0 {
                kept.push(p);
            }
            if (u > 0.0 && v < 0.0) || (u < 0.0 && v > 0.0) {
                kept.push(p.lerp(q, u / (u - v)));
            }
        }
        seen = kept;
        if seen.len() < 3 {
            return None;
        }
    }
    // (A sliver of one is only the give.)
    if ring_area(&seen) < 25.0 {
        return None;
    }
    let (mass, mid) = (centroid(ring), centroid(&seen));
    // The center of mass, or as near it as sees everything.
    (0..=20).map(|k| mass.lerp(mid, k as f64 / 20.0)).find(|&p| point_inside(std::slice::from_ref(&seen), FillRule::NonZero, p))
}

pub fn centroid(r: &[P]) -> P {
    let o = r[0];
    let (mut sum, mut area) = (P::default(), 0.0);
    for w in r[1..].windows(2) {
        let (a, b) = (w[0] - o, w[1] - o);
        let twice = crate::geom::cross(a, b);
        sum = sum + (a + b) * (twice / 3.0);
        area += twice;
    }
    if area.abs() < 1e-9 { o } else { o + sum * (1.0 / area) }
}

/// The rings of `part` wound into one line from the outermost in, beginning
/// as near `near` as it can (or where it's nearest its own middle). Each
/// turn moves gradually from one ring to the next.
pub fn spiral(part: &[Polyline], spacing: f64, near: Option<P>) -> Polyline {
    let Some(first) = part.first() else {
        return Vec::new();
    };
    // (Close enough to follow a corner, and no closer than makes a
    // difference to the thread.)
    let round = first.iter().zip(first.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum::<f64>();
    let step = (spacing * 0.5).clamp(2.0, 8.0).max(round / 6000.0);
    let mut at = near.unwrap_or_else(|| centroid(first));
    let mut turns: Vec<Polyline> = Vec::with_capacity(part.len());
    for ring in part {
        let turn = walk(&begun_near(ring, at), step);
        at = turn[0];
        turns.push(turn);
    }
    let pairs: Vec<(&Polyline, &Polyline)> = turns.iter().zip(turns.iter().skip(1)).collect();
    let mut out: Polyline = crate::design::in_parallel(pairs, |(a, b)| blend(a, b, spacing, step))
        .into_iter()
        .flatten()
        .collect();
    // The last ring, and not all the way round it: the turn before has
    // come in to it.
    let last = turns.last().unwrap();
    if turns.len() == 1 {
        out.extend(last);
        return out;
    }
    let whole = crate::geom::polyline_length(last);
    let mut gone = 0.0;
    out.push(last[0]);
    for w in last.windows(2) {
        gone += w[0].dist(w[1]);
        if gone > whole * 0.55 {
            break;
        }
        out.push(w[1]);
    }
    out
}

/// The rings of `part`, each beginning (and so ending) where the way to the
/// next is short: the outermost as near `at` as it goes, and from there
/// straight in. (Not the nearest point ring by ring, which from one leg of an
/// H can be across the gap in the other.)
pub fn lined_up(part: &[Polyline], spacing: f64, at: P) -> Part {
    if part.len() < 2 {
        return part.iter().map(|r| begun(r, at)).collect();
    }
    let longest = |r: &Polyline| crate::geom::polyline_length(r) + r[0].dist(*r.last().unwrap());
    let step = (spacing * 0.5).max(longest(&part[0]) / 300.0);
    let spots: Vec<Polyline> = part
        .iter()
        .map(|r| {
            let mut line = r.clone();
            line.push(r[0]);
            let mut line = walk(&line, step);
            line.pop();
            line
        })
        .collect();
    // From each spot, in spacings: what a join costs is its length squared,
    // so that they share out what they have to lean; much longer than the
    // spacing, a lot more; and where it begins, more than any lean.
    let (reach, long) = ((spacing * 4.0).max(step * 3.0), (spacing * 1.8).max(step * 1.5));
    let mut costs: Vec<f64> = spots[0].iter().map(|p| 30.0 * (p.dist(at) / spacing).powi(2)).collect();
    let mut came: Vec<Vec<usize>> = Vec::with_capacity(spots.len());
    for (k, pair) in spots.windows(2).enumerate() {
        let (outer, inner) = (&pair[0], &pair[1]);
        let whole = std::slice::from_ref(&part[k]);
        let next: Vec<(f64, usize)> = inner
            .iter()
            .map(|&q| {
                let mut best = (f64::INFINITY, 0);
                for (i, &p) in outer.iter().enumerate() {
                    let d = p.dist(q);
                    if d > reach {
                        continue;
                    }
                    let over = (d - long).max(0.0) / spacing;
                    let cost = costs[i] + (d / spacing).powi(2) + 1e6 * over * over;
                    // (Much longer than the way between them, it might cut
                    // across a corner of the outline.)
                    if cost < best.0
                        && (d < spacing * 1.1
                            || [0.25, 0.5, 0.75].iter().all(|&t| {
                                let m = p.lerp(q, t);
                                point_inside(whole, FillRule::NonZero, m) != is_hole(&part[k])
                            }))
                    {
                        best = (cost, i);
                    }
                }
                best
            })
            .collect();
        costs = next.iter().map(|n| n.0).collect();
        came.push(next.into_iter().map(|n| n.1).collect());
    }
    let (mut i, least) = costs.iter().copied().enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    // (No way in at all: rings that don't lie one inside the next.)
    if !least.is_finite() {
        return part.iter().map(|r| begun(r, at)).collect();
    }
    let mut on = vec![P::default(); part.len()];
    for k in (0..part.len()).rev() {
        on[k] = spots[k][i];
        if k > 0 {
            i = came[k - 1][i];
        }
    }
    // The spots are a step apart: the line through them drawn straight.
    let near = |k: usize, p: P| begun_near(&part[k], p)[0];
    let first = near(0, at);
    if first.dist(on[0]) < step * 1.5 {
        on[0] = first;
    }
    for _ in 0..12 {
        for k in 1..on.len() {
            let to = match on.get(k + 1) {
                Some(&next) => on[k - 1].lerp(next, 0.5),
                None => on[k - 1],
            };
            let to = near(k, to);
            if to.dist(on[k]) < step {
                on[k] = to;
            }
        }
    }
    part.iter().zip(on).map(|(r, p)| begun(r, p)).collect()
}

fn is_hole(ring: &[P]) -> bool {
    signed_area(ring) < 0.0
}

/// `ring` beginning at its point nearest `p`.
fn begun(ring: &[P], p: P) -> Polyline {
    let mut ring = begun_near(ring, p);
    if ring.len() > 2 {
        ring.pop();
    }
    ring
}

/// `ring` beginning at its point nearest `p`, and closed.
fn begun_near(ring: &[P], p: P) -> Polyline {
    let n = ring.len();
    let on = |i: usize| {
        let (a, d) = (ring[i], ring[(i + 1) % n] - ring[i]);
        let t = if d.dot(d) < 1e-12 { 0.0 } else { ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0) };
        a + d * t
    };
    let (i, q) = (0..n).map(|i| (i, on(i))).min_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p))).unwrap();
    let mut out = vec![q];
    out.extend((1..=n).map(|k| ring[(i + k) % n]));
    out.push(q);
    out.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if out.len() < 2 { vec![q, q] } else { out }
}

/// `line` with points no more than `step` apart, its own kept.
fn walk(line: &[P], step: f64) -> Polyline {
    crate::geom::resample_keep_corners(line, step)
}

/// One turn, from the start of ring `a` to the start of `b`, the next one
/// in: at each point as far from the one to the other as it is round.
/// Points are matched by where they are, so a corner goes to its own corner
/// however the two rings' points are spread.
fn blend(a: &[P], b: &[P], spacing: f64, step: f64) -> Polyline {
    let pairs = matched(a, b, (spacing * 5.0 / step).ceil() as usize + 24);
    let mid = |&(i, j): &(usize, usize)| (a[i] + b[j]) * 0.5;
    let mut gone = Vec::with_capacity(pairs.len());
    let mut sum = 0.0;
    for (k, pair) in pairs.iter().enumerate() {
        if k > 0 {
            sum += mid(&pairs[k - 1]).dist(mid(pair));
        }
        gone.push(sum);
    }
    let whole = sum.max(1e-9);
    pairs.iter().zip(gone).map(|(&(i, j), g)| a[i].lerp(b[j], g / whole)).collect()
}

/// Which point of `b` goes with each of `a` (dynamic time warping: in
/// order along both, the least far apart in all), looking `reach` points
/// either side of where the last one's was.
fn matched(a: &[P], b: &[P], reach: usize) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    // Each row's first column, and its costs.
    let mut rows: Vec<(usize, Vec<f64>)> = Vec::with_capacity(n);
    let mut mid: usize = 0;
    for (i, &p) in a.iter().enumerate() {
        // (The two end together, however they've drifted: the window is
        // held to where that can still be reached.)
        let along = i * (m - 1) / (n - 1).max(1);
        let lo = mid.saturating_sub(reach).min(rows.last().map_or(0, |r| r.0 + r.1.len() - 1));
        let hi = if i + 1 == n { m - 1 } else { (mid.max(along.min(mid + reach)) + reach).min(m - 1) };
        let lo = lo.max(rows.last().map_or(0, |r| r.0));
        let mut row = vec![f64::INFINITY; hi - lo + 1];
        for j in lo..=hi {
            let up = |j: usize| match rows.last() {
                Some((from, r)) if j >= *from => r.get(j - from).copied().unwrap_or(f64::INFINITY),
                _ => f64::INFINITY,
            };
            let before = if i == 0 && j == 0 {
                0.0
            } else {
                let left = if j > lo { row[j - lo - 1] } else { f64::INFINITY };
                let diagonal = if j > 0 { up(j - 1) } else { f64::INFINITY };
                left.min(up(j)).min(diagonal)
            };
            row[j - lo] = before + p.dist(b[j]);
        }
        mid = lo + row.iter().enumerate().min_by(|x, y| x.1.total_cmp(y.1)).unwrap().0;
        rows.push((lo, row));
    }
    let cost = |i: usize, j: usize| {
        let (from, r) = &rows[i];
        if j < *from { f64::INFINITY } else { r.get(j - from).copied().unwrap_or(f64::INFINITY) }
    };
    let (mut i, mut j) = (n - 1, m - 1);
    let mut out = vec![(i, j)];
    while i > 0 || j > 0 {
        let both = if i > 0 && j > 0 { cost(i - 1, j - 1) } else { f64::INFINITY };
        let up = if i > 0 { cost(i - 1, j) } else { f64::INFINITY };
        let left = if j > 0 { cost(i, j - 1) } else { f64::INFINITY };
        if both <= up && both <= left && both.is_finite() {
            (i, j) = (i - 1, j - 1);
        } else if up <= left && i > 0 {
            i -= 1;
        } else if j > 0 {
            j -= 1;
        } else {
            i -= 1;
        }
        out.push((i, j));
    }
    out.reverse();
    out
}

/// Circles round `center`, `spacing` apart, out to `reach`: the lines of
/// each that are inside the shape, and whether that's the whole circle (its
/// first point then isn't repeated).
pub fn circles(rings: &[Polyline], rule: FillRule, center: P, spacing: f64, reach: f64) -> Vec<(Polyline, bool)> {
    let n = (reach / spacing).ceil().max(1.0) as usize;
    let mut out = Vec::new();
    for k in 0..n {
        let r = spacing * (k as f64 + 0.5);
        // (0.05 mm off a true circle, at most.)
        let turn = std::f64::consts::TAU;
        let sides = (turn / (8.0 * 0.5 / r).sqrt().min(std::f64::consts::FRAC_PI_6)).ceil() as usize;
        let mut circle: Polyline = (0..sides)
            .map(|i| turn * i as f64 / sides as f64)
            .map(|t| center + P::new(r * t.cos(), r * t.sin()))
            .collect();
        circle.push(circle[0]);
        let mut cut = super::patterns::cut_at_outline(&circle, rings, rule);
        let seam = circle[0];
        let met = |p: Option<&P>| p.is_some_and(|p| p.dist(seam) < 1e-6);
        if let [whole] = &mut cut[..]
            && met(whole.first())
            && met(whole.last())
        {
            whole.pop();
            out.push((std::mem::take(whole), true));
            continue;
        }
        // (Where the circle was begun is no place to cut it.)
        if cut.len() > 1 && met(cut[0].first()) && met(cut.last().unwrap().last()) {
            let mut joined = cut.pop().unwrap();
            joined.extend(cut[0].iter().skip(1));
            cut[0] = joined;
        }
        out.extend(cut.into_iter().map(|line| (line, false)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A heart about 70 mm across, a little blunt at the notch.
    fn blunt_heart() -> Polyline {
        let half = |t: f64| P::new(160.0 * t.sin().powi(3) * 2.0, -(130.0 * t.cos() - 50.0 * (2.0 * t).cos() - 20.0 * (3.0 * t).cos() - 10.0 * (4.0 * t).cos()) * 2.0);
        let mut out: Polyline = (0..=120)
            .map(|k| half(std::f64::consts::TAU * k as f64 / 120.0))
            .filter(|p| !(p.x.abs() < 15.0 && p.y < 0.0))
            .collect();
        let (a, b) = (*out.last().unwrap(), out[0]);
        out.extend([0.3, 0.7].map(|t| a.lerp(b, t) + P::new(0.0, 6.0)));
        out
    }

    #[test]
    fn joins_begin_where_asked_and_stay_short() {
        let heart = blunt_heart();
        for bends in [Bends::Sharp, Bends::Round] {
            let rows = parts(std::slice::from_ref(&heart), FillRule::NonZero, 22.0, false, false, Some(bends));
            for k in 0..24 {
                let at = heart[k * heart.len() / 24];
                let line = lined_up(&rows[0], 22.0, at);
                let nearest = begun_near(&rows[0][0], at)[0].dist(at);
                assert!(line[0][0].dist(at) < nearest + 22.0, "{bends:?} {at:?}: {:?}", line[0][0]);
                for w in line.windows(2) {
                    assert!(w[0][0].dist(w[1][0]) < 22.0 * 2.5, "{bends:?} {at:?}: {:?} to {:?}", w[0][0], w[1][0]);
                }
            }
        }
    }

    fn star() -> Vec<Polyline> {
        let ring = (0..10)
            .map(|i| {
                let (r, t) = (if i % 2 == 0 { 300.0 } else { 150.0 }, i as f64 * std::f64::consts::PI / 5.0);
                P::new(400.0 + r * t.sin(), 400.0 - r * t.cos())
            })
            .collect();
        vec![ring]
    }

    fn letter_h() -> Vec<Polyline> {
        let at = |v: &[(f64, f64)]| v.iter().map(|&(x, y)| P::new(x, y)).collect();
        vec![at(&[
            (0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (300.0, 200.0), (300.0, 0.0), (500.0, 0.0),
            (500.0, 500.0), (300.0, 500.0), (300.0, 310.0), (200.0, 310.0), (200.0, 500.0), (0.0, 500.0),
        ])]
    }

    /// How near two stretches of `line` come to each other, not counting
    /// the ones just before and after along it.
    fn least_gap(line: &[P], apart: f64) -> f64 {
        let pts = walk(line, 4.0);
        let mut along = vec![0.0];
        for w in pts.windows(2) {
            along.push(along.last().unwrap() + w[0].dist(w[1]));
        }
        let mut least = f64::INFINITY;
        for i in 0..pts.len() {
            for j in i + 1..pts.len() {
                if along[j] - along[i] > apart {
                    least = least.min(pts[i].dist(pts[j]));
                }
            }
        }
        least
    }

    #[test]
    fn a_stars_spiral_keeps_its_turns_apart_and_its_tips() {
        for spacing in [15.0, 23.0, 25.0, 40.0] {
            let parts = parts(&star(), FillRule::NonZero, spacing, false, true, None);
            assert_eq!(parts.len(), 1, "one part at {spacing}");
            let line = spiral(&parts[0], spacing, None);
            // Leaving out the last two turns, where all is close together.
            let inner = parts[0].len().saturating_sub(2);
            let c = P::new(400.0, 400.0);
            let within = parts[0][inner].iter().map(|p| p.dist(c)).fold(0.0, f64::max);
            let upto = line.iter().rposition(|p| p.dist(c) > within).unwrap();
            let gap = least_gap(&line[..upto], spacing * 6.0);
            assert!(gap > spacing * 0.6, "{gap} apart at {spacing}");
            // A turn goes out to all five tips.
            let tip = parts[0][1].iter().map(|p| p.dist(c)).fold(0.0, f64::max);
            let once = |r: &Polyline| crate::geom::polyline_length(r) * 1.2;
            let mut gone = 0.0;
            let n = line.windows(2).take_while(|w| { gone += w[0].dist(w[1]); gone < once(&parts[0][0]) }).count();
            let first_turn = &line[..n];
            for k in 0..5 {
                let t = k as f64 * std::f64::consts::TAU / 5.0;
                let way = P::new(t.sin(), -t.cos());
                let out = first_turn.iter().map(|p| (*p - c).dot(way)).fold(0.0, f64::max);
                assert!(out > tip * 0.98, "tip {k}: {out} of {tip} at {spacing}");
            }
        }
    }

    #[test]
    fn an_h_is_a_part_round_it_all_and_one_down_each_leg() {
        let parts = parts(&letter_h(), FillRule::NonZero, 30.0, false, true, None);
        assert_eq!(parts.len(), 3);
        // Its spirals never go from one leg to the other but by the bar.
        for part in &parts {
            let line = spiral(part, 30.0, None);
            for w in walk(&line, 5.0).windows(2) {
                assert!(point_inside(&letter_h(), FillRule::NonZero, w[0].lerp(w[1], 0.5)));
            }
        }
    }

    #[test]
    fn a_hole_parts_the_rows_round_it_from_those_round_the_outside() {
        let sq = |a: f64, b: f64| vec![P::new(a, a), P::new(b, a), P::new(b, b), P::new(a, b)];
        let parts = parts(&[sq(0.0, 600.0), sq(200.0, 400.0)], FillRule::EvenOdd, 20.0, false, true, None);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.len() == 5), "{:?}", parts.iter().map(Vec::len).collect::<Vec<_>>());
    }

    #[test]
    fn flexible_rows_are_copies_where_theres_a_middle_and_even_where_not() {
        assert!(middle_seeing_all(&letter_h()[0]).is_none());
        let c = middle_seeing_all(&star()[0]).unwrap();
        assert!(c.dist(P::new(400.0, 400.0)) < 1.0, "{c:?}");
        let rows = parts(&star(), FillRule::NonZero, 20.0, true, true, None);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].iter().all(|r| r.len() == 10));
        let (h, even) = (
            parts(&letter_h(), FillRule::NonZero, 30.0, true, true, None),
            parts(&letter_h(), FillRule::NonZero, 30.0, false, true, None),
        );
        assert_eq!(h.len(), even.len());
    }

    /// Copies of a long bar are nearly on top of each other down its sides:
    /// four times the thread of its even rows.
    #[test]
    fn flexible_rows_never_pile_up_down_a_long_shape() {
        let bar = |w: f64, h: f64| vec![vec![P::new(0.0, 0.0), P::new(w, 0.0), P::new(w, h), P::new(0.0, h)]];
        let thread = |parts: &[Part]| -> f64 {
            parts.iter().flatten().map(|r| crate::geom::polyline_length(r) + r[0].dist(*r.last().unwrap())).sum()
        };
        for (w, h, copied) in [(300.0, 300.0, true), (400.0, 200.0, true), (600.0, 60.0, false), (60.0, 600.0, false), (3000.0, 15.0, false)] {
            let [flexible, even] = [true, false].map(|f| parts(&bar(w, h), FillRule::NonZero, 4.0, f, false, None));
            let over = thread(&flexible) / thread(&even);
            assert!(over < 2.2, "{w} by {h}: {over} times the thread");
            assert_eq!(thread(&flexible) != thread(&even), copied, "{w} by {h}");
        }
        assert!(copies(&star()[0], P::new(400.0, 400.0), 4.0).is_some());
    }

    #[test]
    fn circles_are_whole_or_cut_at_the_outline() {
        let sq = vec![vec![P::new(0.0, 0.0), P::new(200.0, 0.0), P::new(200.0, 200.0), P::new(0.0, 200.0)]];
        let c = P::new(100.0, 100.0);
        let rows = circles(&sq, FillRule::NonZero, c, 20.0, 150.0);
        let whole = rows.iter().filter(|r| r.1).count();
        assert_eq!(whole, 5, "90 mm across the largest");
        // One more ring reaches past the sides, into the four corners.
        assert_eq!(rows.iter().filter(|r| !r.1).count(), 8);
        for (line, _) in &rows {
            assert!(line.iter().all(|p| p.x > -0.1 && p.x < 200.1 && p.y > -0.1 && p.y < 200.1));
        }
    }
}

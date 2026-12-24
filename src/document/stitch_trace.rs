//! Reading a stitch file back as artwork to edit (Make Editable).
//!
//! Geometry is in ZigZag units (0.1 mm). Each sewn run is read by itself
//! first; the ones that make one shape are then put together, always in the
//! order they're sewn, even when a later block reuses an earlier color.
use super::{Document, xml_escape};
use crate::bezier::{self, Anchor, BezPath, SubPath};
use crate::boolean::{self, ring_area};
use crate::geom::{Bounds, FillRule::EvenOdd, P, Polyline, polyline_length};
use crate::params::{Kind, Params};
use crate::svg::{self, Geometry};
use crate::design::Design;
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
mod columns;
mod primitive;
mod sections;
mod text;
use columns::Column;
use primitive::Primitive;
pub use text::{Needle, Picture, SeenText, SewnText, StitchReader, TextReader, TextReaders, TracedText};

#[derive(Clone)]
enum Drawing {
    Primitive(Primitive),
    Path(BezPath),
}

#[derive(Clone)]
struct Object {
    drawing: Drawing,
    stroke: Option<f64>,
    params: Params,
    /// Lines a satin's stitches lie along, where satin wouldn't sew the
    /// shape so by itself.
    lay: Vec<[P; 2]>,
}

// Use a band a little wider than normal row spacing. Eroding it back by
// slightly more than its radius removes isolated walks and travel stitches.
fn outlines(pts: &[P]) -> Vec<Polyline> {
    let swept = boolean::brush_area(pts, 9.0);
    let rings = boolean::offset(&swept, EvenOdd, -4.65);
    rings
        .into_iter()
        .filter(|r| ring_area(r) >= 60.0)
        .map(|mut ring| {
            // Average at equal distances along the boundary. Corners of needle
            // holes are densely sampled and would bias an average of vertices.
            ring.push(ring[0]);
            let mut samples = crate::geom::sample_by_arclength(&ring, 2.0);
            samples.pop();
            let n = samples.len();
            (0..n)
                .map(|i| {
                    let mut p = samples[i].0 * 5.0;
                    for d in 1..5 {
                        p = p
                            + (samples[(i + d) % n].0 + samples[(i + n - d) % n].0)
                                * (5 - d) as f64;
                    }
                    p * (1.0 / 25.0)
                })
                .collect()
        })
        .collect()
}

// Cost grows with the number of crossings, especially for decorative
// patterns. Keep unusually large or pathological runs as manual stitching.
// (The move from one run to the next can be any length.)
fn traceable(runs: &[&[P]]) -> bool {
    (6..=50_000).contains(&runs.iter().map(|r| r.len()).sum::<usize>())
        && runs.iter().all(|r| r.windows(2).all(|w| w[0].dist(w[1]) <= 250.))
}

fn infer(runs: &[&[P]]) -> Option<Vec<Object>> {
    if !traceable(runs) {
        return None;
    }
    let pts = &runs.concat()[..];
    if let Some(line) = running(pts) {
        return Some(vec![line]);
    }
    if pts.len() < 20 {
        return None;
    }
    let length = polyline_length(pts);
    let satin = swings(pts);
    let rings = outlines(pts);
    // Don't discard a lightly stitched portion of a mixed run just because
    // another portion was dense enough to form a region.
    let margin = boolean::offset(&rings, EvenOdd, 6.);
    // Bound the point-in-polygon work for dense runs.
    let samples = pts.iter().step_by(pts.len().div_ceil(2048));
    let allowance = (samples.len() / 50).max(2);
    if samples
        .filter(|&&q| !crate::geom::point_inside(&margin, EvenOdd, q))
        .nth(allowance)
        .is_some()
    {
        return None;
    }
    let parts = pieces(&rings, pts);
    let area = parts.iter().map(|p| piece_area(p)).sum::<f64>();
    if !(0.55..=5.8).contains(&(area / length)) {
        return None;
    }
    let params = if satin {
        Params {
            kind: Some(Kind::Satin),
            pull: Some(0.),
            spacing: spacing(&satin_columns(runs), Column::spacing),
            ..Default::default()
        }
    } else {
        fill_settings(pts, length, area)?
    };
    if parts.is_empty() || parts.len() > 64 {
        return None;
    }
    parts
        .iter()
        .map(|piece| region(piece, params.clone()))
        .collect()
}

/// The shapes in `rings`, in the order the run `pts` gets to them. Several
/// objects can share a run via a walking stitch: islands are separate ones,
/// but negative space is kept with the object around it.
fn pieces(rings: &[Polyline], pts: &[P]) -> Vec<Vec<Polyline>> {
    // (The biggest first: a shape's own outline comes before its holes'.)
    let mut rings = rings.to_vec();
    rings.sort_by(|a, b| ring_area(b).total_cmp(&ring_area(a)));
    let mut parts = boolean::parts(&rings, EvenOdd);
    // (Told apart there, but as they were: a curve fits points spaced evenly
    // better than ones that thin out where it's straight.)
    for ring in parts.iter_mut().flatten() {
        let (first, area) = (ring[0], ring_area(ring));
        let same = |r: &&Polyline| {
            (ring_area(r) - area).abs() <= 0.01 * area && r.iter().any(|q| q.dist(first) < 0.05)
        };
        if let Some(whole) = rings.iter().find(same) {
            *ring = whole.clone();
        }
    }
    if parts.len() > 1 {
        // (By the first penetration inside each, not by where it is on the
        // page.)
        parts.sort_by_cached_key(|part| {
            pts.iter()
                .step_by(pts.len().div_ceil(4096))
                .position(|&p| crate::geom::point_inside(part, EvenOdd, p))
                .unwrap_or(pts.len())
        });
    }
    parts
}

fn piece_area(part: &[Polyline]) -> f64 {
    ring_area(&part[0]) - part.iter().skip(1).map(|r| ring_area(r)).sum::<f64>()
}

/// Narrower than this on the whole (0.1 mm), it's a line sewn over more
/// than once, not a shape with an inside to sew.
const NARROW: f64 = 5.0;

fn region(rings: &[Polyline], params: Params) -> Option<Object> {
    let outer = rings.first()?;
    let round: f64 = rings.iter().map(|r| polyline_length(r) + r[0].dist(r[r.len() - 1])).sum();
    let area = ring_area(outer) - rings.iter().skip(1).map(|r| ring_area(r)).sum::<f64>();
    if 2.0 * area < NARROW * round {
        return None;
    }
    let drawing = if rings.len() == 1
        && let Some(shape) = primitive::fit(outer)
    {
        Drawing::Primitive(shape)
    } else if params.kind == Some(Kind::Satin)
        && rings.len() == 2
        && let Some((c, r)) = primitive::circle(outer)
        && let Some((center, inner)) = primitive::circle(&rings[1])
        && c.dist(center) < 3.5
        && r - inner > 3.0
    {
        // A single stroked circle lets the user adjust the rim width directly.
        return Some(Object {
            drawing: Drawing::Primitive(Primitive::Circle(c.lerp(center, 0.5), (r + inner) * 0.5)),
            stroke: Some(r - inner),
            params,
            lay: Vec::new(),
        });
    } else {
        let path: BezPath = rings
            .iter()
            .map(|r| fit_boundary(r))
            .collect::<Option<_>>()?;
        Drawing::Path(path)
    };
    Some(Object {
        drawing,
        params,
        stroke: None,
        lay: Vec::new(),
    })
}

// Compare different fits against the same smoothed samples. Check deviations
// both ways so a cubic overshooting a corner cannot win just by using fewer nodes.
//
// (Where a ring starts is by chance, and a fit can miss from one place and
// not from another.)
fn fit_boundary(ring: &[P]) -> Option<SubPath> {
    (0..4).find_map(|k| {
        let mut from = ring.to_vec();
        from.rotate_left(ring.len() * k / 4);
        fit_from_first(&from)
    })
}

fn fit_from_first(ring: &[P]) -> Option<SubPath> {
    let mut best: Option<SubPath> = None;
    for tol in [2.4, 1.8, 1.1, 0.6] {
        let Some(candidate) = bezier::fit_outline(ring, true, tol, 70.) else {
            continue;
        };
        if best
            .as_ref()
            .is_some_and(|b| b.anchors.len() <= candidate.anchors.len())
        {
            continue;
        }
        let (flat, _) = svg::flatten_bez(&vec![candidate.clone()]).pop()?;
        if close_to(ring, &flat) && close_to(&flat, ring) {
            best = Some(candidate);
        }
    }
    best
}

fn close_to(points: &[P], ring: &[P]) -> bool {
    if ring.is_empty() || points.len().saturating_mul(ring.len()) > 4_000_000 {
        return false;
    }
    let mut error = 0.;
    for &q in points {
        let mut min = f64::INFINITY;
        let mut a = ring[ring.len() - 1];
        for &b in ring {
            let v = b - a;
            let t = ((q - a).dot(v) / v.dot(v).max(1e-9)).clamp(0., 1.);
            let off = q - (a + v * t);
            min = min.min(off.dot(off));
            a = b;
        }
        if min > 2.5 * 2.5 {
            return false;
        }
        error += min;
    }
    error <= points.len() as f64
}

/// Whether a run is sewn as satin is: again and again back to the same side
/// one small step further along. (A fill steps along the edge between one
/// row and the next, even where its rows are a stitch long.) On real files
/// a satin does on a quarter of its needle points or more, underlay and
/// all, and a fill on one in twenty-five at most.
fn swings(pts: &[P]) -> bool {
    let back = pts
        .windows(3)
        .filter(|w| {
            let step = w[0].dist(w[2]);
            step > 0.5 && step < 9.0 && step < 0.7 * w[0].dist(w[1]).min(w[1].dist(w[2]))
        })
        .count();
    let rows = pts
        .windows(4)
        .filter(|w| {
            let (a, along, b) = (w[1] - w[0], w[2] - w[1], w[3] - w[2]);
            along.len() < 9.0 && along.len() < 0.5 * a.len().min(b.len()) && a.norm().dot(b.norm()) < -0.8
        })
        .count();
    back * 5 > pts.len() && back > 2 * rows
}

/// The way most of the stitching lies (degrees, 0 to 180), modulo 180°
/// (adjacent rows reverse), and how much of it does.
fn axis(pts: &[P]) -> Option<(f64, f64)> {
    let mut hist = [0.0; 180];
    for w in pts.windows(2) {
        let v = w[1] - w[0];
        let bin = v.y.atan2(v.x).to_degrees().round().rem_euclid(180.0) as usize;
        hist[bin % 180] += v.len();
    }
    (0..180)
        .map(|i| {
            let mut total = 0.0;
            let mut moment = 0.0;
            for d in -7..=7 {
                let weight = hist[((180 + i + d) % 180) as usize];
                total += weight;
                moment += weight * d as f64;
            }
            (i as f64 + moment / total.max(1.0), total)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn fill_settings(pts: &[P], length: f64, area: f64) -> Option<Params> {
    let (axis, aligned) = axis(pts)?;
    if aligned < length * 0.5 {
        // Curved or decorative fill: the boundary can still be clear, but
        // the rows supply no single reliable angle. Use the fabric defaults.
        return (area / length >= 1.5 && area > 2500.).then_some(Params {
            kind: Some(Kind::Fill),
            pull: Some(0.),
            ..Default::default()
        });
    }
    let mut lengths: Vec<_> = pts.windows(2).map(|w| w[0].dist(w[1])).collect();
    lengths.sort_by(f64::total_cmp);
    let stitch = (lengths[lengths.len() * 9 / 10] / 10.).clamp(1.5, 4.0);
    let spacing = (area / aligned / 10.0).clamp(0.2, 0.55);
    let angle = (axis + 90.0).rem_euclid(180.0) - 90.0;
    Some(Params {
        kind: Some(Kind::Fill),
        pull: Some(0.),
        angle: Some((angle * 10.).round() / 10.),
        spacing: Some((spacing * 100.).round() / 100.),
        len: Some((stitch * 10.).round() / 10.),
        ..Default::default()
    })
}

fn running(pts: &[P]) -> Option<Object> {
    // The needle can go down twice in one place, where thread starts or
    // ends most of all.
    let mut once = pts.to_vec();
    once.dedup_by(|a, b| a.dist(*b) < 0.05);
    let mut pts = once.as_slice();
    // Short back-and-forth ties at either end aren't part of the line: one
    // stitch and back, or two and back.
    let same = |a: P, b: P| a.dist(b) < 0.05;
    let tie = |p: &[P]| {
        [(4, 12.0), (2, 7.0)].into_iter().find_map(|(k, most)| {
            let there = p.len() > k + 3
                && (0..k / 2).all(|i| same(p[i], p[k - i]) && p[i].dist(p[i + 1]) < most);
            there.then_some(k)
        })
    };
    while let Some(k) = tie(pts) {
        pts = &pts[k..];
    }
    let mut back: Vec<P> = pts.iter().rev().copied().collect();
    while let Some(k) = tie(&back) {
        back.drain(..k);
    }
    pts = &pts[..back.len()];
    if pts.len() < 6 {
        return None;
    }
    let n = pts.len() - 1;
    let mut repeats = 1;
    let each: Vec<P>;
    if n.is_multiple_of(3)
        && n >= 12
        && (0..=n / 3).all(|i| same(pts[i], pts[2 * n / 3 - i]) && same(pts[i], pts[2 * n / 3 + i]))
    {
        repeats = 3;
        pts = &pts[..=n / 3];
    } else if n.is_multiple_of(3)
        && n >= 12
        && pts.windows(4).step_by(3).all(|w| same(w[0], w[2]) && same(w[1], w[3]))
    {
        // Each stitch three times before the next: triple stitch.
        repeats = 3;
        each = pts.iter().step_by(3).copied().collect();
        pts = &each;
    } else if n.is_multiple_of(2) && n >= 10 && (0..n / 2).all(|i| same(pts[i], pts[n - i])) {
        repeats = 2;
        pts = &pts[..=n / 2];
    }
    if pts
        .windows(3)
        .any(|w| (w[1] - w[0]).norm().dot((w[2] - w[1]).norm()) < -0.2)
        || pts
            .windows(2)
            .any(|w| !(6.0..=50.0).contains(&w[0].dist(w[1])))
    {
        return None;
    }
    let mut steps: Vec<f64> = pts.windows(2).map(|w| w[0].dist(w[1])).collect();
    steps.sort_by(f64::total_cmp);
    let len = (steps[steps.len() / 2] / 10.0).clamp(1.0, 5.0);
    let closed = pts[0].dist(*pts.last()?) < 1.0;
    let drawing = if closed && let Some(shape) = primitive::fit(pts) {
        Drawing::Primitive(shape)
    } else {
        Drawing::Path(vec![bezier::fit_outline(pts, closed, 1.0, 60.)?])
    };
    Some(Object {
        drawing,
        stroke: Some(3.0),
        params: Params {
            kind: Some(Kind::Run),
            repeats: Some(repeats),
            len: Some((len * 10.).round() / 10.),
            ..Default::default()
        },
        lay: Vec::new(),
    })
}

fn manual(pts: &[P], width: f64) -> Object {
    let mut anchors: Vec<_> = pts.iter().copied().map(Anchor::corner).collect();
    if anchors.len() == 1 {
        anchors.push(anchors[0]);
    }
    Object {
        drawing: Drawing::Path(vec![SubPath {
            anchors,
            closed: pts.len() == 1,
        }]),
        stroke: Some(width),
        params: Params {
            kind: Some(Kind::Manual),
            ..Default::default()
        },
        lay: Vec::new(),
    }
}

/// Why someone should look a traced run over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// No clear shape: its stitches are kept as they were sewn.
    Kept,
    /// Read as satin, but it can't all be sewn as one.
    Satin,
    /// What it became sews differently from the file.
    Differs,
}

/// Another way to read a run than the tracer's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Fill,
    Satin,
    /// The file's stitches, exactly as sewn.
    Original,
}

/// What one uninterrupted run of a stitch file became.
#[derive(Clone, Debug)]
pub struct TracedRun {
    /// The object it was in the stitch file's document.
    pub run: usize,
    /// The objects it is in the traced one (none: it was read along
    /// with the next).
    pub objects: std::ops::Range<usize>,
    pub doubt: Option<Doubt>,
    /// The ways it can be read, each as a document of its own to put in
    /// its place (worked out for runs in doubt).
    pub readings: Vec<(Reading, Document)>,
}

impl StitchTrace {
    /// The stitch file's runs that became part `k`'s objects: its own, and
    /// the ones before it that were read along with it.
    pub fn runs_in(&self, k: usize) -> std::ops::Range<usize> {
        let first = self.runs[..k].iter().rposition(|r| !r.objects.is_empty()).map_or(0, |i| i + 1);
        self.runs[first].run..self.runs[k].run + 1
    }
}

/// A stitch file's document read as artwork.
#[derive(Clone, Debug)]
pub struct StitchTrace {
    pub doc: Document,
    pub runs: Vec<TracedRun>,
}

/// How far from the file's stitches (see [`difference`]) a reading can sew
/// and be taken without trying the others. On real files the right reading
/// is nearly always under this, and a wrong one over 0.7.
const CLOSE: f64 = 0.2;
/// And how much of them it can leave out: the way from one part to the
/// next, not a part.
const LEFT_OUT: f64 = 0.1;
/// A piece of the file's stitching this big (mm²) can't be missing without
/// anyone seeing it.
const LOST: f64 = 1.0;
/// How much of a satin can lie another way than the file's, by [`LEANS`]:
/// less than an end that fans out.
const ASTRAY: f64 = 0.05;
/// Further than this, the best reading there is is one to look over.
const DIFFERS: f64 = 0.35;
/// And so is one with more than this of it lying another way.
const ANOTHER_WAY: f64 = 0.4;
/// And so is one where the thread is cut this many times more than the
/// file's was: each is a stop, and an end to snip.
const CUTS: usize = 3;
/// Or with this much (mm) of bare strips in it.
const STRIPS: f64 = 4.0;
/// Or this many times the file's stitches.
const GROWN: f64 = 2.0;
/// Stitches kept as sewn are worth a look from this size on (0.1 mm):
/// less is a tie or a speck.
const KEPT_SIZE: f64 = 30.0;

/// How far apart a file's stitches and what stands for them are.
#[derive(Clone, Copy, Debug)]
pub struct Apart {
    /// How much of what either sews the other doesn't, or sews in another
    /// direction, 0 to 1.
    pub difference: f64,
    /// How much of the file's stitching is left out.
    pub bare: f64,
    /// How much of that is whole pieces of it, not the way from one part to
    /// the next (mm²).
    pub lost: f64,
    /// And how much of all of it, 0 to 1.
    pub lost_share: f64,
    /// How much of what both sew lies another way.
    pub turned: f64,
    /// How many places one breaks into satin columns and the other doesn't.
    pub breaks: usize,
    /// How many times the thread is cut where the file goes on sewing.
    pub cuts: usize,
    /// How long the strips are that it leaves bare in among the file's
    /// stitches (mm): gaps between one satin column and the next.
    pub strips: f64,
    /// How many times the file's stitches it takes.
    pub grown: f64,
}

impl Apart {
    /// Whether it's worth a look: far off on the whole, a piece of it left
    /// out, or much of it lying another way.
    fn shows(&self) -> bool {
        self.difference > DIFFERS || self.lost >= LOST || self.turned > ANOTHER_WAY || !self.sews_on()
    }

    /// Whether it's sewn as the file's stitches are, whatever it looks like:
    /// the thread not cut again and again, no strips left bare, and nowhere
    /// near twice the stitches.
    fn sews_on(&self) -> bool {
        self.cuts < CUTS && self.strips < STRIPS && self.grown < GROWN
    }

    /// With what else `plan`, sewn for `was`, says.
    fn planned(mut self, was: &[&[P]], plan: &Design) -> Self {
        // (Between the file's own runs the thread was cut already.)
        self.cuts = plan.trim_count().saturating_sub(was.len().saturating_sub(1));
        let sewn = was.iter().map(|r| r.len()).sum::<usize>();
        // (A few more tie-ins hardly count.)
        self.grown = plan.stitch_count() as f64 / (sewn + 50) as f64;
        self
    }

    fn of(was: &[&[P]], now: &[&[P]]) -> Self {
        Self::over(was, now, &HashMap::new())
    }

    /// The same, where `after` is what the file goes on to sew in the same
    /// thread: stitches under that aren't left out if there are none.
    fn over(was: &[&[P]], now: &[&[P]], after: &HashMap<(i32, i32), f64>) -> Self {
        let (mut a, b) = (cells(was.iter().copied()), cells(now.iter().copied()));
        let solid = a.clone();
        if !after.is_empty() {
            a.retain(|&k, _| near(&b, k) || !within(after, k));
        }
        let left: HashSet<(i32, i32)> = a.keys().filter(|k| !near(&b, **k)).copied().collect();
        let both = a.len() - left.len();
        let lost = in_pieces(&left) as f64;
        let astray = a.iter().filter(|(k, angle)| near(&b, **k) && !lies_near(&b, **k, **angle, LEANS)).count();
        let difference = difference(&a, &b, TURNED);
        Self {
            difference,
            bare: left.len() as f64 / a.len().max(1) as f64,
            lost: lost * (CELL / 10.0).powi(2),
            lost_share: lost / a.len().max(1) as f64,
            turned: astray as f64 / both.max(1) as f64,
            breaks: columns::breaks_apart(&satin_columns(was), &satin_columns(now)),
            cuts: 0,
            // (Slow to find, and one this far off is another shape.)
            strips: if difference > DIFFERS { 0.0 } else { strips(was, &solid, now) },
            grown: 1.0,
        }
    }
}

/// How a part is sewn, as its needle points say.
#[derive(Clone, Debug)]
pub struct SewnAs {
    pub stitches: usize,
    /// Satin, a fill or a run.
    pub kind: Kind,
    /// The way most of the stitches lie, degrees (none: no one way).
    pub angle: Option<f64>,
    /// The median length of a stitch, mm.
    pub length: f64,
    pub columns: Vec<SewnColumn>,
}

/// One satin column as it's sewn.
#[derive(Clone, Debug)]
pub struct SewnColumn {
    /// The first and the last stitch across it: where it breaks off.
    pub ends: [[P; 2]; 2],
    /// Stitches across it, near both ends and wherever they turn between.
    pub directions: Vec<[P; 2]>,
    /// How far apart its stitches are, mm.
    pub spacing: f64,
}

impl SewnAs {
    fn of(runs: &[&[P]]) -> Self {
        let pts = runs.concat();
        let mut lengths: Vec<f64> = runs.iter().flat_map(|r| r.windows(2)).map(|w| w[0].dist(w[1])).collect();
        let sewn = lengths.iter().sum::<f64>();
        lengths.sort_by(f64::total_cmp);
        let satin = swings(&pts);
        let kind = if satin {
            Kind::Satin
        } else if running(&pts).is_some() || outlines(&pts).is_empty() {
            Kind::Run
        } else {
            Kind::Fill
        };
        let found = if satin { satin_columns(runs) } else { Vec::new() };
        Self {
            // Include the first needle point in every run, but don't
            // count repeated coordinates from the file's positioning moves.
            stitches: runs.iter().filter(|r| !r.is_empty()).count()
                + lengths.iter().filter(|&&length| length > 1e-6).count(),
            kind,
            angle: axis(&pts).filter(|(_, along)| *along > sewn * 0.5).map(|(a, _)| a),
            length: lengths.get(lengths.len() / 2).copied().unwrap_or(0.0) / 10.0,
            columns: found
                .iter()
                .map(|c| SewnColumn { ends: c.ends(), directions: c.directions(), spacing: c.spacing() / 10.0 })
                .collect(),
        }
    }
}

/// What `f` reads, if anything (a shape that can't be worked out is none).
fn read(f: impl FnOnce() -> Option<Vec<Object>>) -> Option<Vec<Object>> {
    crate::design::caught(f).ok().flatten().filter(|o| !o.is_empty())
}

fn runs_of(d: &Design) -> Vec<&[P]> {
    d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.as_slice()).collect()
}

/// What a run was read as, whether to look that over, and if so the other
/// ways to read it.
type Read = (Vec<Object>, Option<Doubt>, Vec<(Reading, Document)>);

/// A reading of a run, sewn to see how close it comes.
struct Try {
    objects: Vec<Object>,
    /// It as a document of its own.
    doc: Document,
    apart: Apart,
    /// The objects the planner couldn't sew as they are.
    noted: Vec<usize>,
    /// The file's stitches are satin (see [`swings`]).
    satin: bool,
}

impl Try {
    fn kind(&self) -> Option<Kind> {
        self.objects.first()?.params.kind
    }

    fn close(&self) -> bool {
        self.noted.is_empty() && self.apart.difference <= CLOSE && self.apart.bare <= LEFT_OUT
    }

    /// A satin's stitches lie and break off as the file's do.
    fn lies(&self) -> bool {
        self.apart.breaks == 0 && self.apart.turned <= ASTRAY
    }

    /// Lower is better: one that can't all be sewn comes after any that can.
    /// Pieces of it missing count for more than stitches laid another way:
    /// one that shows, as much as any number of breaks.
    fn rank(&self) -> f64 {
        let a = &self.apart;
        // (A fill's rows can look like satin columns here and there.)
        let breaks = if self.satin { a.breaks.min(10) } else { 0 };
        let hole = if a.lost < LOST { 0. } else { 0.2 + 2.0 * a.lost_share };
        // (One that sews most like it, but in pieces, is still closer than
        // one that looks like something else.)
        let cuts = a.cuts.min(10) as f64 * 0.02;
        let strips = if a.strips < STRIPS { 0. } else { 0.1 };
        let grown = if a.grown < GROWN { 0. } else { 1. };
        a.difference + 0.5 * a.turned + hole + breaks as f64 * 0.02 + cuts + strips + grown + if self.noted.is_empty() { 0. } else { 1. }
    }
}

/// The outline of a run's stitches, to be sewn as `reading` whether or not
/// they look like it.
fn read_as(runs: &[&[P]], reading: Reading) -> Option<Vec<Object>> {
    if !traceable(runs) {
        return None;
    }
    let pts = &runs.concat()[..];
    let parts = pieces(&outlines(pts), pts);
    if parts.is_empty() || parts.len() > 64 {
        return None;
    }
    let params = match reading {
        Reading::Original => return None,
        Reading::Satin => Params {
            kind: Some(Kind::Satin),
            pull: Some(0.),
            spacing: spacing(&satin_columns(runs), Column::spacing),
            ..Default::default()
        },
        Reading::Fill => {
            let area = parts.iter().map(|p| piece_area(p)).sum();
            fill_settings(pts, polyline_length(pts), area).unwrap_or(Params {
                kind: Some(Kind::Fill),
                pull: Some(0.),
                ..Default::default()
            })
        }
    };
    parts.iter().map(|piece| region(piece, params.clone())).collect()
}

/// The outline of a run's stitches as satin, but for the pieces in `fills`:
/// those as fills, each the way its own stitches lie.
fn some_filled(runs: &[&[P]], fills: &[usize]) -> Option<Vec<Object>> {
    let pts = runs.concat();
    let parts = pieces(&outlines(&pts), &pts);
    let mut objects = read_as(runs, Reading::Satin)?;
    // (All one piece, it's a fill like any other.)
    if fills.is_empty() || objects.len() < 2 {
        return None;
    }
    for &k in fills {
        let part = parts.get(k)?;
        // (By the middles of its stitches: their ends are on its edge.)
        let within = |w: &[P]| crate::geom::point_inside(part, EvenOdd, w[0].lerp(w[1], 0.5));
        let inside: Vec<P> = (0..pts.len())
            .filter(|&i| (i > 0 && within(&pts[i - 1..=i])) || (i + 1 < pts.len() && within(&pts[i..i + 2])))
            .map(|i| pts[i])
            .collect();
        objects[k] = region(part, fill_settings(&inside, polyline_length(&inside), piece_area(part))?)?;
    }
    Some(objects)
}

/// The outline of a run's stitches as satin, its stitches laid along the
/// ones in `columns`, which are how the run was sewn.
fn laid(runs: &[&[P]], columns: &[Column]) -> Option<Vec<Object>> {
    let mut objects = read_as(runs, Reading::Satin)?;
    let pts = runs.concat();
    let parts = pieces(&outlines(&pts), &pts);
    for (object, part) in objects.iter_mut().zip(parts).filter(|(o, _)| o.stroke.is_none()) {
        object.lay = columns
            .iter()
            .flat_map(Column::directions)
            .filter(|l| crate::geom::point_inside(&part, EvenOdd, l[0].lerp(l[1], 0.5)))
            .collect();
    }
    objects.iter().any(|o| !o.lay.is_empty()).then_some(objects)
}

fn satin_columns(runs: &[&[P]]) -> Vec<Column> {
    runs.iter().flat_map(|r| columns::columns(r)).collect()
}

/// Whether `columns` are satins to edit, and not a scribble's every turn.
fn drawn_as_satin(columns: &[Column]) -> bool {
    columns.iter().map(|c| c.across.len()).sum::<usize>() >= columns.len() * SATIN
}

/// How far apart the stitches of `columns` are (mm), the most of them, as
/// `of` one is measured.
fn spacing(columns: &[Column], of: fn(&Column) -> f64) -> Option<f64> {
    let mut each: Vec<(f64, usize)> = columns.iter().map(|c| (of(c), c.across.len())).collect();
    each.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = each.iter().map(|c| c.1).sum::<usize>() / 2;
    let mut sewn = 0;
    let (s, _) = each.into_iter().find(|c| {
        sewn += c.1;
        sewn > half
    })?;
    Some(((s * 10.0).round() / 100.0).clamp(0.2, 1.0))
}

/// `columns` as satins of their own, each drawn as its two edges and the
/// way its stitches turn between them (see [`Column::path`]).
fn columns_drawn(columns: &[Column], by: f64) -> Option<Vec<Object>> {
    columns
        .iter()
        .map(|c| {
            Some(Object {
                drawing: Drawing::Path(c.path(by)?),
                stroke: Some(2.0),
                params: Params {
                    kind: Some(Kind::Satin),
                    pull: Some(0.),
                    rails: Some((1, 2)),
                    spacing: spacing(columns, Column::spacing_along),
                    ..Default::default()
                },
                lay: Vec::new(),
            })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|o| !o.is_empty())
}

/// The shortest stitch (mm) of a design whose file has more than [`FEW`] of
/// its stitches shorter than the usual one.
const FINE: f64 = 0.2;
const FEW: f64 = 0.01;

/// Stitches across a satin column, on average, for it to be one drawn to be
/// a satin.
const SATIN: usize = 16;

/// A cell with this many left out of the nine around and in it is inside a
/// piece, not on a line.
const WIDE: usize = 6;

/// A square of this side (0.1 mm) at a time, when stitches are compared.
pub const CELL: f64 = 5.0;

/// The way the last stitch over each cell lies (radians, 0 to π). Long
/// moves are left out.
fn cells<'a>(runs: impl IntoIterator<Item = &'a [P]>) -> HashMap<(i32, i32), f64> {
    let mut out = HashMap::new();
    for pts in runs {
        for w in pts.windows(2) {
            each_cell(w[0], w[1], |k, angle| {
                out.insert(k, angle);
            });
        }
    }
    out
}

fn each_cell(a: P, b: P, mut f: impl FnMut((i32, i32), f64)) {
    let v = b - a;
    let len = v.len();
    if !(0.5..=130.0).contains(&len) {
        return;
    }
    let angle = v.y.atan2(v.x).rem_euclid(std::f64::consts::PI);
    let steps = (len / 2.0).ceil() as usize;
    for i in 0..=steps {
        let q = a + v * (i as f64 / steps as f64);
        f(((q.x / CELL).floor() as i32, (q.y / CELL).floor() as i32), angle);
    }
}

/// Whether a stitch over cell `(x, y)` or beside it lies within `by` of
/// `angle`.
fn lies_near(cells: &HashMap<(i32, i32), f64>, (x, y): (i32, i32), angle: f64, by: f64) -> bool {
    (-1..=1).any(|dx| {
        (-1..=1).any(|dy| cells.get(&(x + dx, y + dy)).is_some_and(|&o| !turned(angle, o, by)))
    })
}

/// Whether anything is sewn over cell `(x, y)` or beside it.
fn near(cells: &HashMap<(i32, i32), f64>, (x, y): (i32, i32)) -> bool {
    (-1..=1).any(|dx| (-1..=1).any(|dy| cells.contains_key(&(x + dx, y + dy))))
}

/// Whether cell `(x, y)` is in among what's sewn, and not by a line of it.
fn within(cells: &HashMap<(i32, i32), f64>, (x, y): (i32, i32)) -> bool {
    let around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
    around.filter(|k| cells.contains_key(k)).count() >= WIDE
}

/// How many of the cells `left` out are in pieces with some width to them:
/// a line of thread has none, however long.
fn in_pieces(left: &HashSet<(i32, i32)>) -> usize {
    let around = |(x, y): (i32, i32)| (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
    let wide: HashSet<(i32, i32)> =
        left.iter().copied().filter(|&k| around(k).filter(|n| left.contains(n)).count() >= WIDE).collect();
    left.iter().filter(|&&k| around(k).any(|n| wide.contains(&n))).count()
}

/// How long (mm) the strips are that `now` leaves bare in the middle of what
/// `was` covers (the cells in `solid`): nowhere near as wide as a piece of
/// it, and as plain to see.
fn strips(was: &[&[P]], solid: &HashMap<(i32, i32), f64>, now: &[&[P]]) -> f64 {
    let cell = |q: P, side: f64| ((q.x / side).floor() as i32, (q.y / side).floor() as i32);
    // (One point of a stitch to a tenth of a millimetre or so.)
    let sewn = |runs: &[&[P]]| -> Vec<P> {
        let steps = runs.iter().flat_map(|r| r.windows(2)).filter(|w| (0.5..=130.0).contains(&w[0].dist(w[1])));
        let mut had = HashSet::new();
        steps
            .flat_map(|w| {
                let n = (w[0].dist(w[1]) / STRAND).ceil() as usize;
                (0..=n).map(move |i| w[0].lerp(w[1], i as f64 / n as f64))
            })
            .filter(|&q| had.insert(cell(q, STRAND / 2.0)))
            .collect()
    };
    let mut by_cell: HashMap<(i32, i32), Vec<P>> = HashMap::new();
    for q in sewn(now) {
        by_cell.entry(cell(q, BARE)).or_default().push(q);
    }
    let bare = |q: P| {
        !among(cell(q, BARE)).filter_map(|k| by_cell.get(&k)).flatten().any(|p| p.dist(q) <= BARE)
    };
    // (At an edge, one's stitches can stop a little short of the other's.)
    let left: HashSet<(i32, i32)> = sewn(was)
        .into_iter()
        .filter(|&q| among(cell(q, CELL)).all(|k| solid.contains_key(&k)) && bare(q))
        .map(|q| cell(q, STRAND))
        .collect();
    let mut seen: HashSet<(i32, i32)> = HashSet::new();
    let mut long = 0.0;
    for &k in &left {
        if !seen.insert(k) {
            continue;
        }
        let (mut todo, mut strip) = (vec![k], Bounds::empty());
        while let Some(k) = todo.pop() {
            strip.add(P::new(k.0 as f64, k.1 as f64) * (STRAND / 10.0));
            todo.extend(among(k).filter(|n| left.contains(n) && seen.insert(*n)));
        }
        let across = strip.width().hypot(strip.height());
        if across >= STRIP {
            long += across;
        }
    }
    long
}

/// Cloth further than this (0.1 mm) from any stitch is bare: rows as far
/// apart as a satin's are ever set to leave none.
const BARE: f64 = 5.5;
/// Bare for less than this (mm) is a stitch that landed elsewhere.
const STRIP: f64 = 2.0;
/// Stitches are followed this far at a time (0.1 mm), to see a strip.
const STRAND: f64 = CELL / 2.0;

/// Cell `(x, y)` and the eight around it.
fn among((x, y): (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
}

/// Whether two stitches lie more than `by` (radians) apart.
fn turned(a: f64, b: f64, by: f64) -> bool {
    let d = (a - b).abs();
    d.min(std::f64::consts::PI - d) > by
}

/// Stitches further apart than this (radians, 20°) were sewn another way.
const TURNED: f64 = 0.35;
/// A closer drawing has to rank this much better than a simpler one.
const WORTH: f64 = 0.02;
/// A satin's this far (13°) don't look laid the same way.
const LEANS: f64 = 0.23;
/// And this far (34°), anyone would see it.
const SEEN_TURNED: f64 = 0.6;

/// How much of the cells either sews that the other doesn't, or sews more
/// than `by` (radians) another way, 0 to 1. A cell's neighbours will do:
/// the two are never on the same needle points.
fn difference(a: &HashMap<(i32, i32), f64>, b: &HashMap<(i32, i32), f64>, by: f64) -> f64 {
    let odd = |a: &HashMap<(i32, i32), f64>, b: &HashMap<(i32, i32), f64>| {
        a.iter()
            .filter(|&(&(x, y), &angle)| {
                !lies_near(b, (x, y), angle, by)
            })
            .count()
    };
    (odd(a, b) + odd(b, a)) as f64 / (a.len() + b.len()).max(1) as f64
}

/// The cells where two designs look different: another thread on top, or
/// stitches lying another way. And how many cells the two cover.
pub fn differing_cells(a: &Design, b: &Design) -> (Vec<(i32, i32)>, usize) {
    let top = |d: &Design| {
        let mut out: HashMap<(i32, i32), ([u8; 3], f64)> = HashMap::new();
        for block in &d.blocks {
            for w in block.runs.iter().flat_map(|r| r.pts.windows(2)) {
                each_cell(w[0], w[1], |k, angle| {
                    out.insert(k, (block.color, angle));
                });
            }
        }
        out
    };
    let (a, b) = (top(a), top(b));
    let covered = a.len() + b.keys().filter(|k| !a.contains_key(k)).count();
    let odd: HashSet<(i32, i32)> = a
        .keys()
        .chain(b.keys())
        .copied()
        .filter(|k| match (a.get(k), b.get(k)) {
            (Some(x), Some(y)) => {
                let colors: i32 = (0..3).map(|i| (x.0[i] as i32 - y.0[i] as i32).abs()).sum();
                colors > 90 || turned(x.1, y.1, SEEN_TURNED)
            }
            _ => true,
        })
        .collect();
    // (A few on their own are the two drifting apart at an edge, not a
    // difference anyone would see.)
    let mut cells: Vec<_> = odd
        .iter()
        .copied()
        .filter(|(x, y)| {
            (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
                .filter(|k| odd.contains(k))
                .count()
                >= 5
        })
        .collect();
    cells.sort_unstable();
    (cells, covered)
}

impl Document {
    /// A machine file as it opens: stitches only, one manual stroke per
    /// uninterrupted run, all of them the file's. (Stitches placed by hand
    /// in a design of one's own aren't.)
    pub fn can_trace_stitches(&self) -> bool {
        !self.shapes.is_empty()
            && (0..self.shapes.len())
                .all(|i| self.run_points(i).is_some() && self.original_thread(i).is_some())
    }

    /// The needle points of object `i`, if it's one run of manual stitches.
    fn run_points(&self, i: usize) -> Option<&[P]> {
        let s = self.shapes.get(i)?;
        match &s.geometry {
            Geometry::Stroke { lines, .. }
                if s.params.kind == Some(Kind::Manual)
                    && lines.len() == 1
                    && !lines[0].0.is_empty() =>
            {
                Some(&lines[0].0)
            }
            _ => None,
        }
    }

    /// Read a stitch file as artwork: a separate, unsaved document drawn
    /// from its needle positions, with what to look over in it. Runs
    /// without a convincing fit stay manual stitches, in sequence. Slow for
    /// a big file: not for the thread that draws the window.
    pub fn trace_stitches(&self) -> Result<StitchTrace> {
        ensure!(
            self.can_trace_stitches(),
            "Open a stitch file to trace its shapes"
        );
        let drawn = |objects: &[Object]| objects.iter().any(|o| o.params.kind != Some(Kind::Manual));
        let mut read: Vec<_> = (0..self.shapes.len()).map(|i| self.read_runs(i..i + 1)).collect();
        // A shape can be sewn as several runs: its underlay first, or one
        // side of a hole and then the other. What makes no sense alone is
        // read along with what comes after it in the same thread.
        let area = |o: &Object| matches!(o.params.kind, Some(Kind::Fill | Kind::Satin));
        let mut over = None;
        for i in (0..read.len()).rev() {
            let (objects, doubt, _) = &read[i];
            if (doubt.is_some() || !objects.iter().any(area))
                && let Some(over) = over
                && self.goes_on(i, over)
            {
                let joined = self.read_runs(i..over + 1);
                if joined.1.is_none()
                    && joined.0.iter().any(area)
                    && self.covers(&joined.0, i..over + 1)
                {
                    read[over] = joined;
                    read[i] = (Vec::new(), None, Vec::new());
                    continue;
                }
            }
            over = objects.iter().any(area).then_some(i);
        }
        self.join_sections(&mut read);
        let mut runs = Vec::with_capacity(read.len());
        let mut found = false;
        let mut next = 0;
        let mut drawing = Vec::with_capacity(read.len());
        for (run, (objects, doubt, readings)) in read.into_iter().enumerate() {
            found |= drawn(&objects);
            let from = next;
            next += objects.len();
            runs.push(TracedRun { run, objects: from..next, doubt, readings });
            drawing.push((run, objects));
        }
        ensure!(found, "No clear shapes found. Original stitching kept");
        let kept = drawing.iter().flat_map(|d| &d.1).any(|o| o.params.kind == Some(Kind::Manual));
        let mut doc = self.drawn(drawing)?;
        // (The file's own stitches sew as they came.)
        if !kept {
            doc.settings.min_stitch_mm = self.shortest_stitch();
        }
        Ok(StitchTrace { doc, runs })
    }

    /// The shortest stitch a design made from this file's takes (mm): the
    /// usual one, or [`FINE`] where the file was sewn finer. Rows close
    /// together turn with stitches as short as the way from one to the next:
    /// kept to longer ones, some rows start further in, and a fill's edges
    /// come out ragged where the file's are smooth.
    fn shortest_stitch(&self) -> f64 {
        let lengths = (0..self.shapes.len())
            .filter_map(|i| self.run_points(i))
            .flat_map(|pts| pts.windows(2))
            .map(|w| w[0].dist(w[1]));
        // (Files hold needle points to a tenth of a millimetre.)
        let (mut all, mut short) = (0, 0);
        for l in lengths.filter(|l| *l >= FINE * 5.0) {
            all += 1;
            short += usize::from(l < (super::DEFAULT_MIN_STITCH_MM - 0.05) * 10.0);
        }
        if short as f64 > all as f64 * FEW { FINE } else { super::DEFAULT_MIN_STITCH_MM }
    }

    /// The thread goes on from run `i` to run `over` without a stop, or
    /// another thread between them.
    fn goes_on(&self, i: usize, over: usize) -> bool {
        self.shapes[i].params.stop.is_none()
            && self.shapes[i].color == self.shapes[over].color
            && self.original_thread(i) == self.original_thread(over)
    }

    /// Whether `objects`, sewn, come close to `runs` together and go
    /// everywhere each of them does. (A thin line beside a big shape hardly
    /// counts in how close they come, and can't be left out for that.)
    fn covers(&self, objects: &[Object], runs: std::ops::Range<usize>) -> bool {
        let sewn: Vec<&[P]> = runs.clone().filter_map(|i| self.run_points(i)).collect();
        let Some(t) = self.try_out(runs.end - 1, objects.to_vec(), &sewn).filter(Try::close) else {
            return false;
        };
        let now = cells(t.doc.plan().blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.as_slice()));
        sewn.iter().all(|pts| {
            let was = cells([*pts]);
            let bare = was.keys().filter(|k| !near(&now, **k)).count();
            bare * 50 <= was.len()
        })
    }

    /// Runs in a row (nearly always one), read as whatever sews most like
    /// them, whether to look that over, and if so the other ways to read it.
    fn read_runs(&self, runs: std::ops::Range<usize>) -> Read {
        let sewn: Vec<&[P]> = runs.clone().filter_map(|i| self.run_points(i)).collect();
        self.read_sewn(runs.end - 1, &sewn)
    }

    /// The same for the stitches `sewn`, in run `i`'s thread.
    fn read_sewn(&self, i: usize, sewn: &[&[P]]) -> Read {
        let pts = &sewn.concat()[..];
        let mut tries: Vec<Try> = Vec::new();
        let guess = read(|| infer(sewn));
        let guessed = guess.is_some();
        tries.extend(guess.and_then(|o| self.try_out(i, o, sewn)));
        // The shape is right more often than the way it's sewn: lay a satin
        // the way the file has it, draw its columns, or read it as the
        // other.
        let satin = swings(pts);
        // (Cut again and again, a satin can still be sewn another way. A
        // fill's cuts come of its shape, and stay.)
        let right = |t: &Try| {
            let lies = t.kind() != Some(Kind::Satin) || t.lies();
            t.close() && t.apart.lost < LOST && (!satin || t.apart.sews_on() && lies)
        };
        if !tries.iter().any(|t| right(t) && (!satin || t.kind() == Some(Kind::Satin))) {
            let across = satin_columns(sewn);
            let shaped = tries.first().is_some_and(|t| t.kind() == Some(Kind::Satin));
            let sew = |o: Option<Vec<Object>>| self.try_out(i, o?, sewn);
            let not_satin = tries.first().filter(|_| shaped).map(|t| t.noted.clone()).unwrap_or_default();
            let others: [&dyn Fn() -> Option<Try>; 6] = [
                &|| sew(read(|| read_as(sewn, Reading::Satin)).filter(|_| !shaped)),
                &|| sew(read(|| laid(sewn, &across))),
                &|| self.try_columns(i, &across, sewn),
                &|| {
                    let on: Vec<Column> = sewn.iter().flat_map(|r| columns::followed(r)).collect();
                    if guessed {
                        return self.try_columns(i, &on, sewn);
                    }
                    // (Better the file's own stitches than those with holes.)
                    let drawn = drawn_as_satin(&on).then(|| self.try_columns(i, &on, sewn)).flatten();
                    drawn.filter(|t| t.apart.lost < LOST)
                },
                &|| sew(read(|| some_filled(sewn, &not_satin))),
                &|| sew(read(|| read_as(sewn, Reading::Fill))),
            ];
            for other in others {
                let t = other();
                let done = satin && t.as_ref().is_some_and(&right);
                tries.extend(t);
                if done {
                    break;
                }
            }
        }
        // A small satin's fill can come as close as its satin does. The way
        // the needle swings tells them apart. (Of the satins that are
        // right, the first: the simplest to edit.)
        let class = |t: &Try| match t.kind() {
            Some(Kind::Satin) if satin && right(t) => 0,
            Some(Kind::Satin) if satin && t.close() && t.apart.grown < GROWN => 1,
            _ => 2,
        };
        tries.sort_by(|a, b| {
            let by_rank = || a.rank().total_cmp(&b.rank());
            class(a).cmp(&class(b)).then_with(|| if class(a) == 0 { std::cmp::Ordering::Equal } else { by_rank() })
        });
        // (Read by nothing but its outline, it has to come close.)
        let best = tries.first().filter(|t| guessed || t.close());
        let doubt = match best {
            Some(t) if !t.noted.is_empty() && t.kind() == Some(Kind::Satin) => Some(Doubt::Satin),
            Some(t) => t.apart.shows().then_some(Doubt::Differs),
            None => {
                let b = svg::shapes_bounds(&self.shapes[i..=i]);
                (b.width().max(b.height()) >= KEPT_SIZE).then_some(Doubt::Kept)
            }
        };
        let objects = best.map_or_else(|| vec![self.kept(i)], |t| t.objects.clone());
        let mut readings = Vec::new();
        if doubt.is_some() {
            for (reading, kind) in [(Reading::Fill, Kind::Fill), (Reading::Satin, Kind::Satin)] {
                if let Some(t) = tries.iter().position(|t| t.kind() == Some(kind)) {
                    readings.push((reading, tries.swap_remove(t).doc));
                    tries.sort_by(|a, b| a.rank().total_cmp(&b.rank()));
                }
            }
            if let Ok(d) = self.drawn(vec![(i, vec![self.kept(i)])]) {
                readings.push((Reading::Original, d));
            }
        }
        (objects, doubt, readings)
    }

    /// Run `i`'s satin `columns`, drawn simply if they lie right that way
    /// and more closely if it takes that.
    fn try_columns(&self, i: usize, columns: &[Column], was: &[&[P]]) -> Option<Try> {
        let sew = |by: f64| self.try_out(i, read(|| columns_drawn(columns, by))?, was);
        let simple = sew(columns::LOOSELY);
        if simple.as_ref().is_some_and(|t| t.close() && t.lies()) {
            return simple;
        }
        let close = sew(columns::CLOSELY);
        match (simple, close) {
            (Some(s), Some(c)) if !(c.close() && c.lies()) && c.rank() + WORTH > s.rank() => Some(s),
            (s, c) => c.or(s),
        }
    }

    /// `objects`, in run `i`'s thread, sewn to see how close they come to
    /// the file's stitches.
    fn try_out(&self, i: usize, objects: Vec<Object>, was: &[&[P]]) -> Option<Try> {
        self.try_over(i, objects, was, &HashMap::new())
    }

    /// The same, with what's sewn `after` it in the same thread (see
    /// [`Apart::over`]).
    fn try_over(&self, i: usize, objects: Vec<Object>, was: &[&[P]], after: &HashMap<(i32, i32), f64>) -> Option<Try> {
        let doc = self.drawn(vec![(i, objects.clone())]).ok()?;
        let plan = crate::design::caught(|| doc.plan()).ok()?;
        let noted = plan.notes.iter().map(|n| n.0).collect();
        let apart = Apart::over(was, &runs_of(&plan), after).planned(was, &plan);
        Some(Try { objects, doc, apart, noted, satin: swings(&was.concat()) })
    }

    /// How this file's `runs` and `now`, a design of what stands for them,
    /// are sewn, and how far apart that is.
    pub fn compare_runs(&self, runs: impl IntoIterator<Item = usize>, now: &Design) -> (Apart, SewnAs, SewnAs) {
        let was: Vec<&[P]> = runs.into_iter().filter_map(|i| self.run_points(i)).collect();
        let runs = runs_of(now);
        // Compare the part on its own. Later runs in the source may
        // have moved or disappeared since reconstruction. Scanning
        // those runs for every part also makes a full review quadratic.
        (Apart::of(&was, &runs).planned(&was, now), SewnAs::of(&was), SewnAs::of(&runs))
    }

    /// This file's `runs` read as `reading`, right or not. `columns`: a
    /// satin drawn as the columns it was sewn in, each by its two edges,
    /// and not as an outline.
    pub fn read_runs_as(&self, runs: std::ops::Range<usize>, reading: Reading, columns: bool) -> Option<Document> {
        if runs.is_empty() || runs.end > self.shapes.len() {
            return None;
        }
        if matches!(reading, Reading::Original) {
            // Underlay and separate regions can have been read as one shape.
            // Each run carries its own thread, trim and stop.
            return self.drawn(runs.map(|i| (i, vec![self.kept(i)])).collect()).ok();
        }
        let i = runs.end.checked_sub(1)?;
        let sewn: Vec<&[P]> = runs.filter_map(|i| self.run_points(i)).collect();
        let across = satin_columns(&sewn);
        let sew = |o: Option<Vec<Object>>| self.try_out(i, o?, &sewn);
        let tries = match reading {
            Reading::Original => unreachable!(),
            Reading::Fill => [sew(read(|| read_as(&sewn, Reading::Fill))), None],
            Reading::Satin if columns => [self.try_columns(i, &across, &sewn), None],
            Reading::Satin => [sew(read(|| read_as(&sewn, Reading::Satin))), sew(read(|| laid(&sewn, &across)))],
        };
        tries.into_iter().flatten().min_by(|a, b| a.rank().total_cmp(&b.rank())).map(|t| t.doc)
    }

    /// Put copied objects where `old` are in the sewing order, and take
    /// those out. Returns the new ones' places.
    pub fn replace_objects(&mut self, old: &[usize], with: &[super::Fragment]) -> Result<std::ops::Range<usize>> {
        let at = old.iter().copied().min().unwrap_or(self.shapes.len());
        let gone: HashSet<usize> =
            old.iter().filter_map(|&i| self.shapes.get(i)).map(|s| s.uid).collect();
        let added = self.paste(with, P::default())?;
        let new: HashSet<usize> = added.iter().map(|&i| self.shapes[i].uid).collect();
        let (new, mut rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.shapes).into_iter().partition(|s| new.contains(&s.uid));
        let (at, n) = (at.min(rest.len()), new.len());
        rest.splice(at..at, new);
        self.shapes = rest;
        let old: Vec<usize> =
            (0..self.shapes.len()).filter(|&i| gone.contains(&self.shapes[i].uid)).collect();
        self.delete_many(&old)?;
        Ok(at..at + n)
    }

    /// Run `i`'s own stitches, as an object.
    fn kept(&self, i: usize) -> Object {
        let width = match &self.shapes[i].geometry {
            Geometry::Stroke { width, .. } => *width,
            Geometry::Fill { .. } => 4.0,
        };
        manual(self.run_points(i).unwrap_or_default(), width)
    }

    /// The thread the file gave run `i`, as its element says it: so its
    /// colors can still be put back, and it's named and exported as it was.
    fn thread_attrs(&self, i: usize) -> String {
        use crate::formats::read::{APPLIQUE_ATTR, THREAD_ATTR, VP3_ATTR};
        let Some(o) = self.original_thread(i) else {
            return String::new();
        };
        let mut out = format!(r#" {THREAD_ATTR}="{}""#, xml_escape(&o.format()));
        if let Some(t) = &o.vp3 {
            use base64::Engine;
            let data = base64::engine::general_purpose::STANDARD.encode(t.bytes());
            out += &format!(r#" {VP3_ATTR}="{data}""#);
        }
        if let Some(step) = o.step {
            out += &format!(r#" {APPLIQUE_ATTR}="{}""#, step.name());
        }
        out
    }

    /// What this stitch file's runs were read as, drawn where they were.
    fn drawn(&self, runs: Vec<(usize, Vec<Object>)>) -> Result<Document> {
        let b = svg::shapes_bounds(&self.shapes);
        // (On whole units, so nothing shifts when it's read back in.)
        let min = P::new(b.min.x.floor() - 10., b.min.y.floor() - 10.);
        let (w, h) = (b.max.x.ceil() + 10. - min.x, b.max.y.ceil() + 10. - min.y);
        let mut settings = self.settings.clone();
        settings.remove_overlaps = false;
        settings.chats = None;
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}mm" height="{}mm" viewBox="{} {} {w} {h}" data-zigzag="{}" {}="0 0">"#,
            w / 10.,
            h / 10.,
            min.x,
            min.y,
            xml_escape(&settings.format()),
            super::HOOP_ORIGIN,
        );
        svg.push('\n');
        let mut order = 0;
        let mut lays = Vec::new();
        for (run, objects) in runs {
            let s = &self.shapes[run];
            let thread = self.thread_attrs(run);
            let last = objects.len().saturating_sub(1);
            // (A satin's columns are sewn as one satin in a group.)
            let group = last > 0 && objects.iter().all(|o| o.params.rails.is_some());
            if group {
                writeln!(svg, r#"  <g id="Satin-{}">"#, order + 1)?;
            }
            for (i, mut obj) in objects.into_iter().enumerate() {
                if !obj.lay.is_empty() {
                    lays.push((order, std::mem::take(&mut obj.lay)));
                }
                order += 1;
                let p = &mut obj.params;
                p.keep = Some(true);
                p.hide = s.params.hide;
                p.lock = s.params.lock;
                if i == last {
                    p.trim = s.params.trim;
                    p.stop = s.params.stop;
                }
                let [r, g, b] = s.color;
                let color = format!("#{r:02x}{g:02x}{b:02x}");
                let paint = match obj.stroke {
                    Some(width) => {
                        format!(r#"fill="none" stroke="{color}" stroke-width="{width:.2}""#)
                    }
                    None => format!(r#"fill="{color}" fill-rule="evenodd""#),
                };
                let (name, element) = match obj.drawing {
                    Drawing::Primitive(shape) => shape.svg(),
                    Drawing::Path(path) => {
                        ("Path", format!(r#"path d="{}""#, bezier::to_svg_d(&path)))
                    }
                };
                writeln!(
                    svg,
                    r#"  <{element} id="{name}-{order}_{}" {paint}{thread}/>"#,
                    p.tokens().join("_")
                )?;
            }
            if group {
                svg.push_str("  </g>\n");
            }
        }
        svg.push_str("</svg>\n");
        let mut doc = Document::from_svg(&svg, &self.name, None)?;
        ensure!(
            doc.shapes.len() == order,
            "Trace lost a path. Original stitching kept"
        );
        for (i, directions) in lays {
            doc.lay_satin(i, Some(&directions), None)?;
        }
        Ok(doc)
    }
}

#[cfg(test)]
mod tests;

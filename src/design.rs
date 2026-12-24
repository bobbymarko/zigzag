//! Turns imported shapes into an ordered, machine-independent stitch plan:
//! color blocks made of continuous runs, with trims between runs.
//!
//! Steps: (1) optionally knock out fill hidden under objects sewn later,
//! (2) choose the sewing order (document order, or cap order: center-out and
//! bottom-up), (3) generate each object's stitches, (4) chain them together,
//! sewing short gaps straight across and trimming long ones.

use crate::issue_text::say;
use crate::boolean;
use crate::geom::{Banded, Bounds, FillRule, P, Polyline, dedupe};
use crate::params::{Fabric, Kind, Params, defaults, fill_underlay, underlay};
use crate::route::Zone;
use crate::stitch::contour::{self, Follow, RingJoin};
use crate::stitch::fill::{FeatherPosition, FillParams, Texture, tatami};
use crate::stitch::near::{self, Boxes, Edges};
use crate::stitch::satin::{self, Rails, SatinParams};
use crate::stitch::satin_guides::GuideError;
use crate::stitch::stroke::running;
use crate::svg::{Geometry, Part, Shape};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub mod measure;
mod region;

/// A continuous sequence of stitches.
#[derive(Clone, Debug)]
pub struct Run {
    pub pts: Polyline,
    /// Cut the thread before moving to this run's first point.
    pub trim_before: bool,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub color: [u8; 3],
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Default)]
pub struct Design {
    pub name: String,
    pub blocks: Vec<Block>,
    /// Imported VP3 thread records by output block.
    pub vp3_threads: HashMap<usize, crate::formats::read::Vp3Thread>,
    /// The blocks that sew an appliqué's placement line, tack-down or cover
    /// and nothing else, for the formats that tell the machine so (PES).
    pub applique_steps: HashMap<usize, crate::params::AppliqueStep>,
    /// Stitches each input shape contributed (same order as the input).
    pub per_shape: Vec<usize>,
    /// Input shape indices in the order they're sewn.
    pub sew_order: Vec<usize>,
    /// Problems found while planning: (shape index, message).
    pub notes: Vec<(usize, String)>,
    /// Input shapes sewn in each color block (same order as `blocks`).
    pub block_shapes: Vec<Vec<usize>>,
    /// Input shapes left with nothing to fill: covered by what's sewn on
    /// top (so the checks needn't work the overlaps out again).
    pub covered: Vec<bool>,
    /// Gaps sewn straight across in the open because the document connects
    /// gaps that short (from, to): each would be a cut without it. (Travel
    /// that's out of sight, under a fill or what's sewn on top, isn't here.)
    pub bridges: Vec<(P, P)>,
    /// Gaps sewn across where the thread blends into what it lies on (the
    /// document's Blend), each a cut without it: the way taken, straight
    /// or round by what it's like in color, from where the thread was to
    /// where the next piece begins.
    pub blends: Vec<Vec<P>>,
    /// The ways sewn as drawn by hand (an object's `via`): the input
    /// shape each leads to, and the way, from where the thread was to
    /// where that object begins.
    pub routes: Vec<(usize, Vec<P>)>,
    /// Which input shape each stitch is for: per block and run (as
    /// `blocks`), the places in the run where another shape's stitches
    /// begin, as (index of the first such point, shape index), in order.
    /// Travel to a shape counts as its. Empty for a design that wasn't
    /// planned from shapes (a machine file read back).
    pub stitch_shapes: Vec<Vec<Vec<(usize, usize)>>>,
    /// Export samples keep only source jumps needing a tie-off, in (block, run)
    /// order. Their additional short jumps between clipped rows stay untied.
    pub sample_jump_locks: Vec<(usize, usize)>,
    /// The stitches that only take the thread somewhere (from one piece
    /// of stitching to the start of the next, without a cut), longer than
    /// a hop: where each is, for checking that none lies over finished
    /// stitching in plain sight ([`crate::checks::exposed_travel`]).
    pub travels: Vec<Travel>,
    /// A satin's columns in the order they're sewn: (input shape, column
    /// by its place among the shape's columns that are columns, as
    /// [`satin_rails`] gives them, whether sewn from its end).
    pub satin_columns: Vec<(usize, usize, bool)>,
    /// Where the thread comes to a shape from another's stitches without
    /// a cut, as (block, run, from, to): `blocks[block].runs[run].pts`
    /// from point `from` up to point `to` are the way there, and the
    /// shape's own stitches begin at `to`. (They count as the shape's in
    /// [`Design::stitch_shapes`]; [`Design::shape_stitches`] leaves them
    /// out.)
    pub arrivals: Vec<(usize, usize, usize, usize)>,
    /// The stitches that aren't the top stitching of the shape they're
    /// of: its underlay, and the thread carried under it from one of its
    /// parts to the next. (For telling them apart where an object's
    /// stitches are edited by hand: see [`Design::shape_stitches_marked`].)
    pub marks: Vec<Mark>,
}

/// A stretch of a run that's underlay or travel (see [`Design::marks`]):
/// `blocks[block].runs[run].pts[from..to]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub block: usize,
    pub run: usize,
    pub from: usize,
    pub to: usize,
    pub layer: crate::edited::Layer,
}

/// How a stretch of travel gets where it's going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TravelHow {
    /// Straight across the inside of a fill.
    Across,
    /// Round the inside of a fill's outline.
    Edge,
    /// Wherever it's out of sight: under the object's own stitches still
    /// to come, and under what's sewn later.
    Under,
    /// Straight across open cloth (the document's Connect).
    Open,
    /// Straight across what the thread is close enough in color to that
    /// it doesn't show as a line (the document's Blend): another object's
    /// stitches in a like thread, or cloth of its own color.
    Blend,
    /// The way drawn for it by hand (the object's `via`).
    Routed,
}

/// How much a thread of color `a` stands out lying on color `b`, from 0
/// (can't be told apart) to 1 (as plain as it gets): from how different
/// they look (CIEDE2000), a shade apart counting for a little, a lighter
/// or darker thread of the same color for something under half, and
/// another color altogether in full.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    /// Nearer than this, a difference isn't seen in thread.
    const SAME: f64 = 3.0;
    /// This far apart it's as plain as it gets (white on black is 100;
    /// a light red on red, or navy on royal blue, 20 to 30).
    const OTHER: f64 = 60.0;
    ((crate::formats::perceptual_distance(a, b) - SAME) / (OTHER - SAME)).clamp(0.0, 1.0)
}

/// What a thread sewn across the open lies on: the objects sewn before
/// (the last first: what each covers and its thread), the cloth, and the
/// shape it's being sewn to (whose own stitches are the document's Sew
/// Over's to say, not Blend's). What's covered is kept as [`Banded`]: a
/// way round is found by asking what's under some thousands of points.
pub struct Backdrop<'a> {
    pub under: &'a [(Arc<Banded>, [u8; 3])],
    pub own: Option<&'a Banded>,
    pub cloth: [u8; 3],
    pub thread: [u8; 3],
}

impl Backdrop<'_> {
    /// The color under point `q`: the last-sewn object there, or the cloth.
    pub fn color_at(&self, q: P) -> [u8; 3] {
        self.under
            .iter()
            .find(|(covers, _)| covers.inside(q))
            .map_or(self.cloth, |u| u.1)
    }

    /// How much the thread stands out at `q` (see [`contrast`]), on the
    /// way to `start` (the last few points of it are the shape's own
    /// edge, where it's about to sew).
    pub fn shows_at(&self, q: P, start: P) -> f64 {
        let own = q.dist(start) > 6.0 && self.own.is_some_and(|own| own.inside(q));
        if own {
            1.0
        } else {
            contrast(self.thread, self.color_at(q))
        }
    }

    /// How much of `pieces`, sewn one after another, stands out (units:
    /// each stretch's length by how plain it is where it lies).
    /// (Not where `hidden` says something sewn later covers it.)
    pub fn shows_along(&self, pieces: &[Polyline], hidden: &dyn Fn(P) -> bool) -> f64 {
        let mut shows = 0.0;
        for w in pieces.iter().flat_map(|l| l.windows(2)) {
            let len = w[0].dist(w[1]);
            let n = (len / 5.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let q = w[0].lerp(w[1], (k as f64 + 0.5) / n as f64);
                if hidden(q) {
                    continue;
                }
                shows += len / n as f64 * contrast(self.thread, self.color_at(q));
            }
        }
        shows
    }

    /// What sewing along `line` (to its last point) spends of a budget of
    /// 1: each stretch as a share of how far it could go there (`reach`,
    /// units, by how much it shows). `None`: it crosses somewhere it
    /// can't go at all.
    pub fn spends(&self, line: &[P], reach: &dyn Fn(f64) -> f64) -> Option<f64> {
        let start = *line.last()?;
        let mut spent = 0.0;
        for w in line.windows(2) {
            let len = w[0].dist(w[1]);
            let n = (len / 5.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let q = w[0].lerp(w[1], (k as f64 + 0.5) / n as f64);
                let r = reach(self.shows_at(q, start));
                if r <= 0.0 {
                    return None;
                }
                spent += len / n as f64 / r;
            }
        }
        Some(spent)
    }

    /// The way from `prev` to `start` that shows least: round by what the
    /// thread is like in color where straight across isn't, no longer
    /// than `most` (units) and spending no more than `budget` (see
    /// [`Backdrop::spends`]). With what it spends.
    pub fn least_seen(
        &self,
        prev: P,
        start: P,
        reach: &dyn Fn(f64) -> f64,
        most: f64,
        budget: f64,
    ) -> Option<(Vec<P>, f64)> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let gap = prev.dist(start);
        if gap > most {
            return None;
        }
        if let Some(c) = self.spends(&[prev, start], reach)
            && c <= budget
        {
            return Some((vec![prev, start], c));
        }
        // A grid of places to go through, from `prev`; fine enough to
        // follow an edge, and no more of it than the length allows.
        let step = (gap / 50.0).clamp(5.0, 12.0);
        let best_reach = reach(0.0).max(1e-9);
        let cloth_reach = reach(contrast(self.thread, self.cloth));
        let own_reach = reach(1.0);
        let under_reach: Vec<f64> = self
            .under
            .iter()
            .map(|u| reach(contrast(self.thread, u.1)))
            .collect();
        let reach_at = |q: P| -> f64 {
            if let Some(own) = self.own
                && q.dist(start) > 6.0
                && own.inside(q)
            {
                return own_reach;
            }
            for ((covers, _), &r) in self.under.iter().zip(&under_reach) {
                if covers.inside(q) {
                    return r;
                }
            }
            cloth_reach
        };
        let at = |c: (i32, i32)| prev + P::new(c.0 as f64 * step, c.1 as f64 * step);
        let fixed = |x: f64| (x * 1e7) as u64;
        // (Nodes: grid places, and the end itself.)
        const END: (i32, i32) = (i32::MAX, i32::MAX);
        let place = |c: (i32, i32)| if c == END { start } else { at(c) };
        let mut cost: HashMap<(i32, i32), f64> = HashMap::new();
        let mut from: HashMap<(i32, i32), (i32, i32)> = HashMap::new();
        let mut heap = BinaryHeap::new();
        cost.insert((0, 0), 0.0);
        heap.push(Reverse((fixed(gap / best_reach), 0u64, (0, 0))));
        let mut found = None;
        let mut looked = 0;
        while let Some(Reverse((_, g, c))) = heap.pop() {
            let g = g as f64 / 1e7;
            if cost.get(&c).is_some_and(|&best| g > best + 1e-6) {
                continue;
            }
            if c == END {
                found = Some(g);
                break;
            }
            looked += 1;
            if looked > 20_000 {
                break;
            }
            let p = at(c);
            let mut next = [(0i32, 0i32); 9];
            let mut next_len = 0usize;
            if p.dist(start) <= step * 1.5 {
                next[next_len] = END;
                next_len += 1;
            }
            for (dx, dy) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                next[next_len] = (c.0 + dx, c.1 + dy);
                next_len += 1;
            }
            for &n in &next[..next_len] {
                let q = place(n);
                if n != END && prev.dist(q) + q.dist(start) > most {
                    continue;
                }
                // (Each half of the step by how much it shows there: one
                // look at its middle misses a corner it cuts.)
                let len = p.dist(q);
                let (r0, r1) = (reach_at(p.lerp(q, 0.25)), reach_at(p.lerp(q, 0.75)));
                if r0 <= 0.0 || r1 <= 0.0 {
                    continue;
                }
                let ng = g + len * 0.5 / r0 + len * 0.5 / r1;
                if ng > budget + 1e-9 || cost.get(&n).is_some_and(|&best| ng >= best - 1e-9) {
                    continue;
                }
                cost.insert(n, ng);
                from.insert(n, c);
                heap.push(Reverse((
                    fixed(ng + q.dist(start) / best_reach),
                    fixed(ng),
                    n,
                )));
            }
        }
        found?;
        let mut line = vec![start];
        let mut c = END;
        while let Some(&p) = from.get(&c) {
            line.push(at(p));
            c = p;
        }
        line.reverse();
        // In as few points as go the same way, if that's still within it.
        let tidy = simplify_line(&line, step * 0.75);
        for l in [tidy, line] {
            if let Some(c) = self.spends(&l, reach)
                && c <= budget + 1e-6
            {
                return Some((l, c));
            }
        }
        None
    }
}

/// A line with the points that don't change where it goes (within `tol`)
/// left out (Douglas–Peucker).
pub fn simplify_line(pts: &[P], tol: f64) -> Vec<P> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let len = a.dist(b);
    let off = |q: P| {
        if len < 1e-9 {
            a.dist(q)
        } else {
            ((b.x - a.x) * (a.y - q.y) - (a.x - q.x) * (b.y - a.y)).abs() / len
        }
    };
    let (k, far) = pts[1..pts.len() - 1]
        .iter()
        .enumerate()
        .map(|(k, &q)| (k + 1, off(q)))
        .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    if far <= tol {
        return vec![a, b];
    }
    let mut out = simplify_line(&pts[..=k], tol);
    out.pop();
    out.extend(simplify_line(&pts[k..], tol));
    out
}

/// Running stitches along a way given as its stretches (each a line from
/// where the one before ended, a stitch at every join), from its first
/// point (not given) to just short of its last (the first of what's sewn
/// next).
fn sewn_along(pieces: &[Polyline]) -> Vec<P> {
    const MAX_POINTS: usize = 50_000;
    let mut way = Vec::new();
    for piece in pieces {
        let d: f64 = piece.windows(2).map(|w| w[0].dist(w[1])).sum();
        if !d.is_finite() || piece.len() < 2 {
            return Vec::new();
        }
        let n = (d / 30.0).ceil().clamp(1.0, MAX_POINTS as f64) as usize;
        let room = MAX_POINTS.saturating_sub(way.len());
        if n > room {
            return Vec::new();
        }
        // Evenly along it: a curved stretch by how far round it each
        // stitch has come.
        if let [a, b] = piece[..] {
            way.extend((1..=n).map(|k| a.lerp(b, k as f64 / n as f64)));
            continue;
        }
        let (mut k, mut gone) = (1, 0.0);
        for w in piece.windows(2) {
            let step = w[0].dist(w[1]);
            while k < n && d * k as f64 / n as f64 <= gone + step {
                let t = if step > 0.0 { (d * k as f64 / n as f64 - gone) / step } else { 0.0 };
                way.push(w[0].lerp(w[1], t));
                k += 1;
            }
            gone += step;
        }
        way.push(piece[piece.len() - 1]);
    }
    way.pop();
    way
}

/// The way drawn by hand to an object, as a path: from where the thread
/// was (`from`), through the points kept with the object (`via`, mm), to
/// where the object begins (`to`). Its two ends are corners: they're
/// where the planner has them, not the path's to move.
pub fn route_path(from: P, via: &[crate::params::LinePoint], to: P) -> crate::bezier::SubPath {
    use crate::bezier::Anchor;
    let mut anchors = vec![Anchor::corner(from)];
    anchors.extend(via.iter().map(|q| {
        let p = P::new(q.x * 10.0, q.y * 10.0);
        Anchor {
            p,
            h_in: p + P::new(q.h_in.0 * 10.0, q.h_in.1 * 10.0),
            h_out: p + P::new(q.h_out.0 * 10.0, q.h_out.1 * 10.0),
        }
    }));
    anchors.push(Anchor::corner(to));
    crate::bezier::SubPath { anchors, closed: false }
}

/// What an object keeps of a way edited as a path (see [`route_path`]):
/// the points between its two ends, to a tenth of a millimetre.
pub fn route_from(path: &crate::bezier::SubPath) -> Vec<crate::params::LinePoint> {
    let n = path.anchors.len();
    if n < 3 {
        return Vec::new();
    }
    let r = |v: f64| v.round() / 10.0;
    let mut via: Vec<crate::params::LinePoint> = path.anchors[1..n - 1]
        .iter()
        .map(|a| crate::params::LinePoint {
            x: r(a.p.x),
            y: r(a.p.y),
            h_in: (r(a.h_in.x - a.p.x), r(a.h_in.y - a.p.y)),
            h_out: (r(a.h_out.x - a.p.x), r(a.h_out.y - a.p.y)),
        })
        .collect();
    // (The handle towards an end that has none of its own still bends the
    // stretch; nothing to tidy. More points than a way is read with: the
    // first of them.)
    via.truncate(crate::params::MAX_VIA);
    via
}

/// Each stretch of a way (from one of its points to the next) as a line:
/// two points where it's straight, as many as its curve takes otherwise.
/// A way drawn by hand as sewn (`pieces`: from `from` to its first point,
/// each stretch between its points, and from its last point to `to`),
/// joined to its drawn part where that comes nearest `from`, and left
/// where it comes nearest `to` after that: its ends are wherever the
/// planner has them now, not where they were when it was drawn, and a
/// leg straight across to the drawn part is what's most likely to show.
fn shortest_legs(pieces: Vec<Polyline>, from: P, to: P) -> Vec<Polyline> {
    if pieces.len() < 3 {
        return pieces;
    }
    let mut mid: Polyline = Vec::new();
    for piece in &pieces[1..pieces.len() - 1] {
        for &q in piece {
            if mid.last().is_none_or(|l: &P| l.dist(q) > 1e-9) {
                mid.push(q);
            }
        }
    }
    if mid.len() < 2 {
        return pieces;
    }
    // The point of segment k nearest p, and how far along it (0-1).
    let near = |k: usize, p: P| -> (f64, P) {
        let (a, b) = (mid[k], mid[k + 1]);
        let u = b - a;
        let l = u.x * u.x + u.y * u.y;
        let t = if l > 0.0 {
            (((p - a).x * u.x + (p - a).y * u.y) / l).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (t, a + u * t)
    };
    let mut entry = (f64::MAX, 0, 0.0, mid[0]);
    for k in 0..mid.len() - 1 {
        let (t, q) = near(k, from);
        let d = q.dist(from);
        if d < entry.0 - 1e-6 {
            entry = (d, k, t, q);
        }
    }
    let (_, ek, et, e) = entry;
    let mut exit = (f64::MAX, ek, et, e);
    for k in ek..mid.len() - 1 {
        let (mut t, mut q) = near(k, to);
        if k == ek && t < et {
            (t, q) = (et, e);
        }
        let d = q.dist(to);
        if d < exit.0 - 1e-6 {
            exit = (d, k, t, q);
        }
    }
    let (_, xk, _, x) = exit;
    let mut drawn = vec![e];
    drawn.extend(mid[ek + 1..=xk].iter().copied());
    drawn.push(x);
    drawn.dedup_by(|a, b| a.dist(*b) < 1e-9);
    let mut out = vec![vec![from, e]];
    if drawn.len() >= 2 {
        out.push(drawn);
    }
    out.push(vec![x, to]);
    out.retain(|l| l.len() >= 2 && l.windows(2).any(|w| w[0].dist(w[1]) > 1e-9));
    if out.is_empty() {
        return pieces;
    }
    out
}

fn route_pieces(path: &crate::bezier::SubPath) -> Vec<Polyline> {
    path.anchors
        .windows(2)
        .filter_map(|w| {
            let piece = vec![crate::bezier::SubPath { anchors: w.to_vec(), closed: false }];
            crate::svg::flatten_bez(&piece).into_iter().next().map(|(l, _)| l)
        })
        .collect()
}

/// How far (units) a gap may be sewn across where the thread stands out
/// `w` (see [`contrast`]) from what it lies on: the document's Connect
/// where it shows in full, its Blend where it can't be seen, and
/// evenly in between.
pub fn blend_reach(opt: &PlanOptions, w: f64) -> f64 {
    opt.connect + (opt.blend - opt.connect).max(0.0) * (1.0 - w)
}

/// One stretch of travel in a [`Design`]: `blocks[block].runs[run].pts`
/// from point `from` (where the last piece ended) to point `to` (where
/// the next begins), for input shape `shape`.
#[derive(Clone, Debug, PartialEq)]
pub struct Travel {
    /// Which of the planner's ways this is.
    pub how: TravelHow,
    pub shape: usize,
    pub block: usize,
    pub run: usize,
    pub from: usize,
    pub to: usize,
}

/// One glyph of a text: the four corners of the space it's set in (its
/// left side top and bottom, its right side bottom and top: design
/// units), and what the thread does on leaving it for another letter,
/// where that's said.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterMark {
    /// Logical line in the source text, independent of the text's transform.
    pub line: usize,
    pub corners: [P; 4],
    pub after: Option<crate::params::Link>,
    /// Its text's Link Letters, where `after` says nothing: a jump or a
    /// run on to another letter no further than this (design units), the
    /// letter's last column split to finish beside the next where its end
    /// is further (see [`link_pieces`]).
    pub link: Option<(crate::params::Link, f64)>,
}

impl LetterMark {
    /// How far the thread may go on from this letter to the next without
    /// a cut, by its text's Link Letters (`None` where it's set by hand, or
    /// the text isn't linked).
    pub fn link_reach(&self) -> Option<f64> {
        self.link.filter(|_| self.after.is_none()).map(|l| l.1)
    }
}

/// The glyph of `marks` that point `p` is in: the one whose space holds
/// it, else the nearest (a stroke that overhangs its own space, as an
/// italic's does).
pub fn letter_at(marks: &[LetterMark], p: P) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (k, m) in marks.iter().enumerate() {
        let ring: Vec<P> = m.corners.to_vec();
        if crate::geom::point_inside(std::slice::from_ref(&ring), FillRule::EvenOdd, p) {
            return Some(k);
        }
        let d = dist_to_ring(&ring, p);
        if best.is_none_or(|(b, _)| d < b) {
            best = Some((d, k));
        }
    }
    best.map(|b| b.1)
}

#[derive(Clone, Debug)]
pub struct PlanOptions {
    /// Gaps up to this length (units) are sewn straight across instead of trimmed,
    /// when the straight line stays inside the shape being filled.
    pub travel_inside: f64,
    /// Gaps up to this length (units) between runs are always sewn across.
    pub max_jump_no_trim: f64,
    /// Shortest stitch kept, units: shorter ones are merged into their
    /// neighbours, in each piece and where pieces join. (Fill rows closer
    /// together than this are sewn in passes, so their turns aren't short:
    /// see [`FillParams::min_stitch`].)
    pub min_stitch: f64,
    pub fabric: Fabric,
    /// Don't fill areas that later objects will cover.
    pub remove_overlaps: bool,
    /// How far fills still extend under the covering object, units.
    pub overlap: f64,
    /// Cap order: center-out, bottom-up, fewest color changes.
    pub hat_order: bool,
    /// Gaps up to this long (units), between objects or the separate parts
    /// of one, are sewn across with running stitches rather than cut
    /// (Ink/Stitch's "jump to stroke"), where there's no way round out of
    /// sight. These show: [`Design::bridges`] lists them.
    pub connect: f64,
    /// Gaps up to this long (units) are sewn across where the thread is
    /// close in color to what it would lie on (stitches sewn before, or
    /// the cloth), and less far the more it would stand out, down to
    /// `connect` where it shows in full (see [`blend_reach`]). 0: off.
    pub blend: f64,
    /// The cloth's color, for what a thread in the open lies on.
    pub cloth: [u8; 3],
    /// Where the way from one part of an object to the next can't be out
    /// of sight, sew it over the stitches already there (round the inside
    /// of the fill's edge, or across it) instead of cutting the thread:
    /// fewer cuts, and a line of running stitch on top of the fill.
    pub over_sewn: bool,
    /// Travel stitches that stay out of sight (round the inside of a fill's
    /// outline, through it, or under what's sewn later on top) go up to
    /// this far (units); further than that, the thread is cut.
    pub travel_route: f64,
    /// Where the checks draw the line: the person's (Settings › Checks),
    /// with the machine's longest stitch. Stitches don't depend on them.
    pub limits: crate::limits::Limits,
    /// Texts whose letters say what the thread does after them: the text
    /// (its place among the shapes) and where each of its glyphs is, in
    /// text order, with what it says. See [`LetterMark`].
    pub letters: Vec<(usize, Vec<LetterMark>)>,
    /// Original VP3 threads by SVG element id.
    pub vp3_threads: HashMap<String, crate::formats::read::Vp3Thread>,
    /// What a PES said an object is of an appliqué, by SVG element id.
    pub applique_marks: HashMap<String, crate::params::AppliqueStep>,
    /// The VP3 thread of each color in use: the first object's in it. For
    /// what has no thread of its own from the file (drawn, typed or
    /// recolored, an outline, a satin's second color), or it would be
    /// planned as another thread, with a stop between two that are alike.
    pub vp3_by_color: HashMap<[u8; 3], crate::formats::read::Vp3Thread>,
    /// Sew each stretch of objects that follow one another in the same
    /// thread in a short travelling order rather than strictly as listed
    /// (see [`shorten_travel`]). What's sewn on top of what never changes.
    pub short_travel: bool,
    /// Sew each thread in as few blocks as what's on top of what allows,
    /// rather than strictly as listed (see [`fewest_changes`]).
    pub group_colors: bool,
}

/// An imported thread can have several shades. The original identity applies
/// only while the shape still has its original display colour.
type ThreadKey<'a> = ([u8; 3], Option<&'a crate::formats::read::Vp3Thread>);

impl PlanOptions {
    fn thread(&self, shape: &Shape) -> ThreadKey<'_> {
        self.thread_in(shape, shape.color)
    }

    /// The thread `shape` is sewn with where it's in `color` (a multicolor
    /// satin has more than its own).
    fn thread_in(&self, shape: &Shape, color: [u8; 3]) -> ThreadKey<'_> {
        let own = self.vp3_threads.get(&shape.id).filter(|t| t.color() == color);
        (color, own.or_else(|| self.vp3_by_color.get(&color)))
    }
}

impl Default for PlanOptions {
    fn default() -> Self {
        PlanOptions {
            travel_inside: 60.0,
            max_jump_no_trim: 10.0,
            min_stitch: crate::document::DEFAULT_MIN_STITCH_MM * 10.0,
            fabric: *Fabric::standard(),
            remove_overlaps: true,
            overlap: 5.0,
            hat_order: false,
            over_sewn: false,
            connect: 0.0,
            blend: 0.0,
            cloth: [244, 241, 234],
            travel_route: 500.0,
            limits: crate::limits::Limits::default(),
            letters: Vec::new(),
            vp3_threads: HashMap::new(),
            applique_marks: HashMap::new(),
            vp3_by_color: HashMap::new(),
            short_travel: true,
            group_colors: true,
        }
    }
}

/// A run plus an equivalent alternative that starts at the other end.
#[derive(Clone)]
struct Piece {
    pts: Polyline,
    alt: Option<Polyline>,
    /// Closed outline (single pass): may start at any vertex.
    ring: bool,
    /// What's sewn for `pts` and for `alt`, where that's more than they
    /// are: a satin's column with its stitches run on under the column it
    /// ends against (see [`laps`]). The same from its first stitch to its
    /// last, which is all that's planned with.
    sewn: Option<Polyline>,
    alt_sewn: Option<Polyline>,
    /// A satin's column this sews (its place among the shape's columns
    /// that are columns, as [`satin_rails`] gives them), and whether
    /// `pts` sews it from its end.
    column: Option<(usize, bool)>,
    /// How many of the points `pts` and `alt` begin with are underlay,
    /// where a piece is its underlay and then its top stitching (a
    /// satin's column). Other underlay is a group of its own.
    under: (usize, usize),
    /// Which glyph of `letter_marks` this piece belongs to, pinned before
    /// [`link_pieces`] splits a column so split halves stay with their letter.
    glyph: Option<usize>,
    /// Which part of a contour's rows it's of (see [`contour::Part`]).
    part: usize,
}

impl Piece {
    fn reversible(pts: Polyline) -> Piece {
        let mut alt = pts.clone();
        alt.reverse();
        Piece {
            pts,
            alt: Some(alt),
            ring: false,
            sewn: None,
            alt_sewn: None,
            column: None,
            under: (0, 0),
            glyph: None,
            part: 0,
        }
    }
    fn fixed(pts: Polyline) -> Piece {
        Piece {
            pts,
            alt: None,
            ring: false,
            sewn: None,
            alt_sewn: None,
            column: None,
            under: (0, 0),
            glyph: None,
            part: 0,
        }
    }
    /// A closed loop (first point repeated at the end).
    fn ring(pts: Polyline) -> Piece {
        let closed = pts.len() > 3 && pts[0].dist(*pts.last().unwrap()) < 1e-6;
        if !closed {
            return Piece::reversible(pts);
        }
        Piece {
            pts,
            alt: None,
            ring: true,
            sewn: None,
            alt_sewn: None,
            column: None,
            under: (0, 0),
            glyph: None,
            part: 0,
        }
    }
    /// Distance from `here` to where this piece would start, and that start.
    fn nearest_start(&self, here: P) -> (f64, usize) {
        if self.ring {
            let (i, d) = self.pts[..self.pts.len() - 1]
                .iter()
                .enumerate()
                .map(|(i, p)| (i, here.dist(*p)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            return (d, i);
        }
        (here.dist(self.pts[0]), 0)
    }
}

/// The box of every point `pieces` can begin at (see
/// [`Piece::nearest_start`]).
fn begins_within(pieces: &[Piece]) -> Bounds {
    let mut b = Bounds::empty();
    for piece in pieces {
        let starts = piece.pts.iter().take(if piece.ring { usize::MAX } else { 1 });
        starts.chain(piece.alt.iter().filter_map(|alt| alt.first())).for_each(|&p| b.add(p));
    }
    b
}

/// The `most` nearest to `here` of the places `reach` gives for the parts
/// within `boxes`, the nearest first (and of two as near, the first): how
/// far each is, which part's it is and where. It's asked only of the parts
/// whose box comes nearer than the ones found so far.
fn nearest_few<R: IntoIterator<Item = (f64, P)>>(
    most: usize,
    boxes: &[Bounds],
    here: P,
    reach: impl Fn(usize) -> R,
) -> Vec<(f64, usize, P)> {
    let mut near: Vec<(f64, usize, P)> = Vec::with_capacity(most + 1);
    for (i, b) in boxes.iter().enumerate() {
        // (A hair less: the two are rounded their own ways.)
        if near.len() == most && near::off(b, here) * (1.0 - 1e-9) >= near[most - 1].0 {
            continue;
        }
        for (d, at) in reach(i) {
            let place = near.partition_point(|n| n.0.total_cmp(&d).is_le());
            near.insert(place, (d, i, at));
            near.truncate(most);
        }
    }
    near
}

/// Rotate a closed loop to start (and end) at vertex `i`.
fn rotate_ring(pts: &[P], i: usize) -> Polyline {
    let n = pts.len() - 1;
    let mut out: Polyline = (0..=n).map(|k| pts[(i + k) % n]).collect();
    out[n] = pts[i];
    out
}

/// Runs produced by one shape, in groups whose order must be preserved
/// (e.g. underlay before top stitching). Within a group, pieces may be reordered.
#[derive(Clone)]
struct ShapeRuns {
    groups: Vec<Vec<Piece>>,
    /// For fills: where travel can run, excluding the feathered fringe.
    area: Option<(Vec<Polyline>, FillRule)>,
    /// Group indices that start after a machine stop (appliqué steps).
    stops: Vec<usize>,
    /// Groups sewn in a thread other than the object's (tartan stripes,
    /// multicolor satin): (group index, color). Each starts a color block.
    colors: Vec<(usize, [u8; 3])>,
    /// For a fill in several separate parts: which part each piece of each
    /// group is in, so a part's underlay and top are sewn together (rather
    /// than every part's underlay, then back round them all for the top).
    islands: Vec<Vec<usize>>,
    /// Groups besides the last whose stitches are top stitching too, not
    /// underlay: the rows of each part of a satin that couldn't be
    /// columns and is filled instead (its columns are the last group).
    /// Travel across them shows as it would across the last group's.
    tops: Vec<usize>,
    /// How the thread goes from one of a contour's rows to the next, where
    /// that isn't left to the planner.
    links: Option<RowLinks>,
}

/// See [`ShapeRuns::links`].
#[derive(Clone, Copy)]
struct RowLinks {
    /// From one ring to the next in the same part (when cut, from an arc of
    /// one too).
    rings: RingJoin,
    /// From one part to another: cut, whatever's near.
    apart: bool,
    /// The pieces are to be sewn part by part, each part's in order;
    /// otherwise the nearest next.
    in_order: bool,
    /// The rings begin where they're to be joined already.
    lined_up: bool,
    /// Where to begin, whatever's nearer to where the thread is.
    begin: Option<P>,
    /// Rows that end at the outline are joined along the outline itself,
    /// not just inside it: that'd be a small hook at both ends.
    on_edge: bool,
    /// A spiral set to go from the edge in: it finishes in the middle, and
    /// not at an end point, which is on the outline.
    ends_inside: bool,
    /// The way from the start point to `begin` goes under the rows.
    starts_under: bool,
    /// The last circle is begun where the thread comes to it, if that's
    /// within this much of it, and goes on round to the end point: not
    /// reached straight across the others.
    round_within: f64,
}

impl RowLinks {
    /// What to do from one piece to the next, each given as its part and
    /// whether it's a ring: None is what the planner makes of it.
    fn between(&self, (from, a): (usize, bool), (to, b): (usize, bool)) -> Option<RingJoin> {
        if from != to {
            self.apart.then_some(RingJoin::Cut)
        } else {
            (a && b || self.rings == RingJoin::Cut).then_some(self.rings)
        }
    }
}

impl ShapeRuns {
    fn new(groups: Vec<Vec<Piece>>, area: Option<(Vec<Polyline>, FillRule)>) -> Self {
        ShapeRuns {
            groups,
            area,
            stops: Vec::new(),
            colors: Vec::new(),
            islands: Vec::new(),
            tops: Vec::new(),
            links: None,
        }
    }

    /// How many of the groups are before the first in another thread.
    fn first_thread(&self) -> usize {
        self.colors.iter().map(|c| c.0).min().unwrap_or(self.groups.len())
    }

    /// Work out [`ShapeRuns::islands`] (left empty when the fill is all
    /// one part, or its groups aren't simply underlay and top). A blend's
    /// are, up to its next thread's rows.
    fn find_islands(&mut self, geometry: &Geometry) {
        self.islands.clear();
        // A feathered neck can divide the solid core of a single island.
        let Geometry::Fill { rings, rule } = geometry else {
            return;
        };
        if rings.len() < 2
            || !self.stops.is_empty()
            || self.groups[..self.first_thread()].iter().filter(|g| !g.is_empty()).count() < 2
        {
            return;
        }
        let mut parts = boolean::parts(rings, *rule);
        if parts.len() < 2 {
            return;
        }
        // Each piece asks about the same outlines. Close them once for
        // nearest_along; the extra zero-length edge leaves winding unchanged.
        let bounds: Vec<_> = parts.iter().map(|part| outline_bounds(part)).collect();
        for ring in parts.iter_mut().flatten().filter(|r| r.len() >= 2) {
            ring.push(ring[0]);
        }
        let part_of = |p: P| {
            // Keep the original order for overlaps and equidistant parts.
            let close = |b: &Bounds, reach: f64| {
                p.x >= b.min.x - reach && p.x <= b.max.x + reach
                    && p.y >= b.min.y - reach && p.y <= b.max.y + reach
            };
            if let Some(i) = parts.iter().zip(&bounds).position(|(part, b)| {
                close(b, 0.0) && crate::geom::point_inside(part, FillRule::EvenOdd, p)
            }) {
                return i;
            }
            // A widened row may reach past its outline. Once a candidate
            // is known, only measure parts whose boxes can beat it.
            let (mut nearest, mut distance) = (0, f64::INFINITY);
            for (i, (part, b)) in parts.iter().zip(&bounds).enumerate() {
                if close(b, distance + 1e-8) {
                    for ring in part {
                        let d = nearest_along(ring, p).0;
                        if d < distance {
                            nearest = i;
                            distance = d;
                        }
                    }
                }
            }
            nearest
        };
        self.islands = self
            .groups
            .iter()
            .map(|g| {
                g.iter()
                    .map(|piece| part_of(piece.pts[piece.pts.len() / 2]))
                    .collect()
            })
            .collect();
    }
}

/// The point of `ring` nearest `p`: (distance, distance along the ring).
pub(crate) fn nearest_along(ring: &[P], p: P) -> (f64, f64) {
    let (mut best_d, mut best_along, mut along) = (f64::INFINITY, 0.0, 0.0);
    for w in ring.windows(2) {
        let d = w[0].dist(w[1]);
        let (dist, t) = project_edge(w, d, p);
        if dist < best_d {
            best_d = dist;
            best_along = along + t * d;
        }
        along += d;
    }
    (best_d, best_along)
}

fn project_edge(w: &[P], d: f64, p: P) -> (f64, f64) {
    let t = if d > 0.0 {
        ((p - w[0]).dot(w[1] - w[0]) / (d * d)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dist = w[0].lerp(w[1], t).dist(p);
    (dist, t)
}

/// Many gaps between fill sections ask about the same inset. Keep edge
/// lengths and the distance to the start of each small group of edges so
/// skipping a distant group doesn't change the sum (or the winning tie).
struct TravelRing {
    points: Polyline,
    lengths: Vec<f64>,
    blocks: Vec<(Bounds, f64)>,
    total: f64,
}

impl TravelRing {
    const BLOCK: usize = 16;

    fn new(points: Polyline) -> Self {
        let mut lengths = Vec::with_capacity(points.len().saturating_sub(1));
        let mut blocks = Vec::new();
        let mut total = 0.0;
        for (i, w) in points.windows(2).enumerate() {
            if i % Self::BLOCK == 0 {
                let mut bounds = Bounds::empty();
                bounds.add(w[0]);
                blocks.push((bounds, total));
            }
            blocks.last_mut().unwrap().0.add(w[1]);
            let d = w[0].dist(w[1]);
            lengths.push(d);
            total += d;
        }
        Self {
            points,
            lengths,
            blocks,
            total,
        }
    }

    /// The nearest place to `p` on the edges of block `k`: how far off it
    /// is, and how far along the ring.
    fn nearest_of_block(&self, k: usize, p: P) -> Option<(f64, f64)> {
        let mut along = self.blocks[k].1;
        let mut best: Option<(f64, f64)> = None;
        let start = k * Self::BLOCK;
        for j in start..(start + Self::BLOCK).min(self.lengths.len()) {
            let d = self.lengths[j];
            let (dist, t) = project_edge(&self.points[j..=j + 1], d, p);
            if best.is_none_or(|b| dist < b.0) {
                best = Some((dist, along + t * d));
            }
            along += d;
        }
        best
    }
}

/// A shape's [`TravelRing`]s, one a part (a halftone's dots are thousands).
struct TravelRings {
    rings: Vec<TravelRing>,
    /// Every ring's blocks of edges in turn, and the boxes they're within.
    blocks: Vec<(usize, usize)>,
    boxes: Boxes,
}

impl TravelRings {
    fn new(rings: Vec<TravelRing>) -> Self {
        let blocks: Vec<(usize, usize)> = rings
            .iter()
            .enumerate()
            .flat_map(|(i, r)| (0..r.blocks.len()).map(move |k| (i, k)))
            .collect();
        let boxes = Boxes::new(blocks.iter().map(|&(i, k)| rings[i].blocks[k].0).collect());
        Self { rings, blocks, boxes }
    }

    fn inset(rings: &[Polyline], rule: FillRule) -> Self {
        let rings = travel_ring(rings, rule);
        Self::new(rings.into_iter().filter(|r| r.len() >= 3).map(TravelRing::new).collect())
    }

    /// The outline itself, for rows that end right on it.
    fn edge(rings: &[Polyline], rule: FillRule) -> Self {
        let mut rings = boolean::offset(rings, rule, 0.0);
        rings.retain(|r| r.len() >= 3);
        for r in &mut rings {
            if r.first() != r.last() {
                r.push(r[0]);
            }
        }
        Self::new(rings.into_iter().map(TravelRing::new).collect())
    }

    /// The ring nearest `p`, and how far along it that is.
    fn pick(&self, p: P) -> Option<(usize, f64)> {
        let near = self.boxes.nearest(p, |n| {
            let (i, k) = self.blocks[n];
            let (dist, along) = self.rings[i].nearest_of_block(k, p)?;
            Some((dist, (i, along)))
        });
        near.map(|n| n.1)
    }
}

/// The points of closed `ring` from `a` to `b` (distances along it),
/// forward (`a` to `b`, wrapping) or backward.
fn ring_walk(inset: &TravelRing, a: f64, b: f64, forward: bool) -> Polyline {
    let ring = &inset.points;
    let total = inset.total;
    let at = |s: f64| {
        let mut want = s.rem_euclid(total);
        for (w, &d) in ring.windows(2).zip(&inset.lengths) {
            if want <= d {
                return if d > 0.0 {
                    w[0].lerp(w[1], want / d)
                } else {
                    w[0]
                };
            }
            want -= d;
        }
        *ring.last().unwrap()
    };
    let mut out = vec![at(a)];
    // The vertices strictly between a and b, in walking order.
    let mut along = 0.0;
    let mut verts: Vec<(f64, P)> = Vec::new();
    for (&point, &d) in ring[1..].iter().zip(&inset.lengths) {
        along += d;
        verts.push((along, point));
    }
    let between = |s: f64| {
        if forward {
            if a <= b {
                s > a && s < b
            } else {
                s > a || s < b
            }
        } else if a >= b {
            s < a && s > b
        } else {
            s < a || s > b
        }
    };
    let mut mid: Vec<(f64, P)> = verts.into_iter().filter(|(s, _)| between(*s)).collect();
    if forward {
        // Wrapping: the vertices past a, then those before b.
        mid.sort_by(|x, y| {
            let kx = if x.0 > a { x.0 - a } else { x.0 + total - a };
            let ky = if y.0 > a { y.0 - a } else { y.0 + total - a };
            kx.total_cmp(&ky)
        });
    } else {
        mid.sort_by(|x, y| {
            let kx = if x.0 < a { a - x.0 } else { a + total - x.0 };
            let ky = if y.0 < a { a - y.0 } else { a + total - y.0 };
            kx.total_cmp(&ky)
        });
    }
    out.extend(mid.into_iter().map(|(_, p)| p));
    out.push(at(b));
    out
}

/// Travel stitches from `from` to `to` that stay inside the fill: along
/// the inside of its outline (0.5 mm in), the shorter way round, when
/// that's no longer than `max_len`. The points returned exclude `from`.
pub fn route_inside(
    rings: &[Polyline],
    rule: FillRule,
    from: P,
    to: P,
    max_len: f64,
) -> Option<Polyline> {
    route_along(&TravelRings::inset(rings, rule), from, to, max_len)
}

/// The rings travel stitches follow: the fill's outline, 0.5 mm in.
pub fn travel_ring(rings: &[Polyline], rule: FillRule) -> Vec<Polyline> {
    let mut inset = boolean::offset(rings, rule, -5.0);
    for r in &mut inset {
        if r.len() >= 3 && r.first() != r.last() {
            r.push(r[0]);
        }
    }
    inset
}

/// The furthest a travel ring can be from where travel along it begins and
/// ends, units.
const RING_HOP: f64 = 15.0;

/// [`route_inside`] along rings already worked out by [`travel_ring`].
fn route_along(inset: &TravelRings, from: P, to: P, max_len: f64) -> Option<Polyline> {
    // Both ends must be nearest the same inset ring.
    let (ia, a) = inset.pick(from)?;
    let (ib, b) = inset.pick(to)?;
    if ia != ib {
        return None;
    }
    let ring = &inset.rings[ia];
    let total = ring.total;
    let fwd = (b - a).rem_euclid(total);
    let forward = fwd <= total - fwd;
    let mut path = ring_walk(ring, a, b, forward);
    // The ring is half a millimetre in from the outline, so the hop onto
    // it and off it is short. A long one means the ring nearest isn't this
    // part's (a stroke too thin to have one of its own): that hop would
    // cross open cloth.
    if from.dist(path[0]) > RING_HOP || path.last().unwrap().dist(to) > RING_HOP {
        return None;
    }
    let len =
        from.dist(path[0]) + crate::geom::polyline_length(&path) + path.last().unwrap().dist(to);
    if len > max_len {
        return None;
    }
    path.insert(0, from);
    path.push(to);
    // Stitches every 3 mm along it (not one at each of the ring's points:
    // see `stitch_along`).
    let mut out = crate::geom::stitch_along(&path, 30.0, crate::stitch::stroke::RUN_TOLERANCE);
    out.remove(0);
    if out.is_empty() {
        out.push(to);
    }
    Some(out)
}

/// What a shape's stitches cover (none, for a run), once it's been asked.
type Cover = Option<(Vec<Polyline>, FillRule)>;

/// A shape's [`Cover`] as a plan holds it: with its fingerprint
/// ([`area_key`]), taken once, when a hiding zone is first made of it.
/// Zones are found again by the fingerprints of what they're made of (see
/// [`Kept::zone`]), and one is asked for at every gap between pieces.
struct Covered {
    cover: Cover,
    key: std::cell::OnceCell<u64>,
}

impl Covered {
    fn new(cover: Cover) -> Self {
        Covered {
            cover,
            key: std::cell::OnceCell::new(),
        }
    }

    /// The area with its fingerprint, when there's one.
    fn keyed(&self) -> Option<Keyed<'_>> {
        let area = self.cover.as_ref()?;
        Some((area, *self.key.get_or_init(|| area_key(&area.0, area.1))))
    }
}

/// An area and its fingerprint ([`area_key`], or what stands for it: see
/// [`hidden_zone`]).
type Keyed<'a> = (&'a (Vec<Polyline>, FillRule), u64);

/// A fill's rows no further apart than this (mm) hide travel under them.
const HIDING_SPACING: f64 = 1.0;

/// Where travel within the shape being sewn is out of sight, as worked
/// out from some point with some of a satin's columns done (they're kept
/// by both: see [`hidden_zone`], which takes in the point): the ground it
/// may run over (`ways`), and what of that covers it once sewn (`cover`:
/// the same, but for a satin's parts that are filled instead, whose rows
/// already sewn nothing covers).
struct Ground {
    ways: Option<Arc<Zone>>,
    cover: Option<Arc<Zone>>,
}

/// Where travel to and within the shape sewn at `order[pos]` is out of
/// sight: under its own fill (`own`, when its stitches hide what's under
/// them; `thin`: its hairlines, as wide as travel needs, see
/// [`satin_thin`]) and under whatever's sewn later on top. `from` is where the
/// needle's coming from: taken in when it's within `reach` (the last
/// object, close by).
///
/// `own` and each of `thin` come with a fingerprint: of every coordinate
/// and the fill rule ([`area_key`]), or of all the area is put together
/// from (a satin's columns still to sew: the fingerprints of each, in
/// order). The zone is looked up by those, not by the coordinates again.
#[allow(clippy::too_many_arguments)]
fn hidden_zone(
    shapes: &[Shape],
    order: &[usize],
    pos: usize,
    own: Option<Keyed>,
    thin: &[(&Polyline, u64)],
    from: P,
    reach: f64,
    covers: &mut [Option<Covered>],
    shape_bounds: &mut Option<Vec<Bounds>>,
    kept: &Kept,
) -> Option<Arc<Zone>> {
    let bounds = shape_bounds.get_or_insert_with(|| {
        shapes
            .iter()
            .map(|s| geometry_bounds(s))
            .collect()
    });
    let mut b = match own {
        Some(((rings, _), _)) => {
            let mut b = Bounds::empty();
            rings.iter().flatten().for_each(|&p| b.add(p));
            b
        }
        None => bounds[order[pos]],
    };
    if b.is_empty() {
        return None;
    }
    if from.x > b.min.x - reach
        && from.x < b.max.x + reach
        && from.y > b.min.y - reach
        && from.y < b.max.y + reach
    {
        b.add(from);
    }
    // Room to go round the outside of a part, under what covers it there.
    let grow = |b: &Bounds, by: f64| Bounds {
        min: P::new(b.min.x - by, b.min.y - by),
        max: P::new(b.max.x + by, b.max.y + by),
    };
    let b = grow(&b, 20.0);
    // (A satin's bounds are its centerline's: its width reaches further.)
    let near = grow(&b, 50.0);
    let mut later: Vec<usize> = Vec::new();
    for &j in &order[pos + 1..] {
        if bounds[j].is_empty() || !overlaps(&near, &bounds[j]) {
            continue;
        }
        if covers[j]
            .get_or_insert_with(|| Covered::new(kept.coverage(&shapes[j])))
            .cover
            .is_some()
        {
            later.push(j);
        }
    }
    let mut parts: Vec<(&[Polyline], FillRule)> = Vec::new();
    let mut keys: Vec<u64> = Vec::new();
    if let Some(((rings, rule), key)) = own {
        parts.push((rings.as_slice(), *rule));
        keys.push(key);
    }
    // (Each on its own: where one lies over a column beside it, that's
    // ground twice over, not a hole.)
    for &(ring, key) in thin {
        parts.push((std::slice::from_ref(ring), THIN_RULE));
        keys.push(key);
    }
    for j in later {
        if let Some(((rings, rule), key)) = covers[j].as_ref().and_then(Covered::keyed) {
            parts.push((rings.as_slice(), *rule));
            keys.push(key);
        }
    }
    if parts.is_empty() {
        return None;
    }
    kept.zone(&parts, &keys, b)
}

/// How a satin's hairline, widened to travel under (see [`thin_ground`]),
/// is filled as part of a zone.
const THIN_RULE: FillRule = FillRule::EvenOdd;

/// The outline a shape's start and end points are measured along: a
/// fill's biggest ring (closed), or a stroke's first line.
fn outline_of(g: &Geometry) -> Option<std::borrow::Cow<'_, Polyline>> {
    use std::borrow::Cow;
    match g {
        Geometry::Fill { rings, .. } => {
            let r = rings
                .iter()
                .filter(|r| r.len() >= 2)
                .max_by(|a, b| boolean::ring_area(a).total_cmp(&boolean::ring_area(b)))?;
            if r.first() == r.last() {
                Some(Cow::Borrowed(r))
            } else {
                let mut c = r.clone();
                c.push(r[0]);
                Some(Cow::Owned(c))
            }
        }
        Geometry::Stroke { lines, .. } => {
            lines.iter().find(|(l, _)| l.len() >= 2).map(|(l, closed)| {
                if *closed && l.first() != l.last() {
                    let mut c = l.clone();
                    c.push(l[0]);
                    Cow::Owned(c)
                } else {
                    Cow::Borrowed(l)
                }
            })
        }
    }
}

/// Where a shape's end point is, if it has one.
fn end_point(shape: &Shape) -> Option<P> {
    shape.params.end.and_then(|t| outline_at(&shape.geometry, t))
}

/// The point `t` (0–1) of the way along a shape's outline (where its start
/// or end point is; see `Params::start`).
pub fn outline_at(g: &Geometry, t: f64) -> Option<P> {
    let pts = outline_of(g)?;
    let total = crate::geom::polyline_length(&pts);
    if total <= 0.0 {
        return pts.first().copied();
    }
    let mut want = t.rem_euclid(1.0) * total;
    for w in pts.windows(2) {
        let d = w[0].dist(w[1]);
        if want <= d {
            return Some(if d > 0.0 {
                w[0].lerp(w[1], want / d)
            } else {
                w[0]
            });
        }
        want -= d;
    }
    pts.last().copied()
}

/// Where along a shape's outline (0–1) the point nearest `p` is: the
/// inverse of [`outline_at`].
pub fn outline_param(g: &Geometry, p: P) -> Option<f64> {
    let pts = outline_of(g)?;
    let total = crate::geom::polyline_length(&pts);
    if total <= 0.0 {
        return Some(0.0);
    }
    let (mut best, mut best_d, mut along) = (0.0, f64::INFINITY, 0.0);
    for w in pts.windows(2) {
        let d = w[0].dist(w[1]);
        let t = if d > 0.0 {
            ((p - w[0]).dot(w[1] - w[0]) / (d * d)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = w[0].lerp(w[1], t);
        let dist = q.dist(p);
        if dist < best_d {
            best_d = dist;
            best = along + t * d;
        }
        along += d;
    }
    Some((best / total).clamp(0.0, 0.9999))
}

fn mm(v: f64) -> f64 {
    v * 10.0
}

/// A filled shape's rings, the ones that cross themselves or each other
/// told from the rest (see [`untangled`]).
struct Untangled<'a> {
    /// The rings that cross nothing, as they were and in their order.
    plain: std::borrow::Cow<'a, [Polyline]>,
    /// Each group of rings that cross (and the ones inside those): as
    /// they were, and as the outline of what they fill together.
    tangles: Vec<(Vec<Polyline>, Vec<Polyline>)>,
}

/// Rings, each that touches itself at a point as the rings either side of
/// that point, and the points: `None` if none of them does.
///
/// The arm and leg of a k may meet its stem at a point: one outline that
/// goes through that point twice, of a shape that's two, touching. Taken
/// as one, the join between them is a neck of no width, and the cut across
/// it lands wherever the last bit of its coordinates puts it: the same
/// letter comes out clean in one place and leaning in another.
fn unpinched(rings: &[Polyline]) -> Option<(Vec<Polyline>, Vec<P>)> {
    // Where a ring first comes back to a point it has been at (not a
    // point doubled, or a spike out and back: a loop each side of it).
    let pinch = |ring: &[P]| -> Option<(usize, usize)> {
        let n = ring.len();
        let mut seen: HashMap<(i64, i64), usize> = HashMap::with_capacity(n);
        for (j, p) in ring.iter().enumerate() {
            let at = ((p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64);
            match seen.get(&at) {
                Some(&i) if j - i >= 3 && n - (j - i) >= 3 => return Some((i, j)),
                Some(_) => {}
                None => {
                    seen.insert(at, j);
                }
            }
        }
        None
    };
    if rings.iter().all(|r| pinch(r).is_none()) {
        return None;
    }
    let mut out = Vec::with_capacity(rings.len() + 1);
    let mut at = Vec::new();
    let mut todo: Vec<Polyline> = rings.iter().rev().cloned().collect();
    while let Some(ring) = todo.pop() {
        match pinch(&ring) {
            Some((i, j)) => {
                // (Each from the point after the one they share, which
                // is on the other's outline.)
                let mut near: Polyline = ring[i..j].to_vec();
                let mut far: Polyline = ring[j..].iter().chain(&ring[..i]).copied().collect();
                near.rotate_left(1);
                far.rotate_left(1);
                at.push(ring[i]);
                todo.push(far);
                todo.push(near);
            }
            None => out.push(ring),
        }
    }
    Some((out, at))
}

/// A filled shape's rings, with the overlaps found in them: the rings
/// that cross themselves or each other (and the ones inside those), in
/// groups, each with the outline of what it fills.
///
/// A variable font draws a letter in overlapping pieces (a b as a stem
/// laid over a bowl, an e as one outline that crosses itself), which
/// fill as one shape by the nonzero rule but aren't the outline of one:
/// taken for it, a stem is a part of its own and the bowl a ring with a
/// bite out of it. The letters of a script that run into each other
/// overlap as well, but are letters each of its own: which a tangle is,
/// [`satin_rails`] tells by which way it can be sewn.
fn untangled(rings: &[Polyline], rule: FillRule) -> Untangled<'_> {
    use std::borrow::Cow;
    let n = rings.len();
    // Every edge, by the ring it's of, sorted by where it starts across:
    // only edges that overlap across can cross.
    struct Edge {
        ring: usize,
        at: usize,
        a: P,
        b: P,
    }
    let mut edges: Vec<Edge> = Vec::new();
    for (ring, r) in rings.iter().enumerate() {
        let m = r.len();
        if m < 3 {
            continue;
        }
        edges.extend((0..m).map(|at| Edge {
            ring,
            at,
            a: r[at],
            b: r[(at + 1) % m],
        }));
    }
    edges.sort_by(|x, y| x.a.x.min(x.b.x).total_cmp(&y.a.x.min(y.b.x)));
    let side = |a: P, b: P, c: P| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    // The groups of rings that cross (a ring that crosses itself is a
    // group of one).
    let mut group: Vec<usize> = (0..n).collect();
    fn root(group: &mut [usize], mut k: usize) -> usize {
        while group[k] != k {
            group[k] = group[group[k]];
            k = group[k];
        }
        k
    }
    let mut tangled = vec![false; n];
    for (i, e) in edges.iter().enumerate() {
        let reach = e.a.x.max(e.b.x);
        for f in edges[i + 1..]
            .iter()
            .take_while(|f| f.a.x.min(f.b.x) <= reach)
        {
            // (Edges next to each other on a ring meet, and don't cross.)
            let m = rings[e.ring].len();
            if e.ring == f.ring && ((e.at + 1) % m == f.at || (f.at + 1) % m == e.at) {
                continue;
            }
            if e.a.y.max(e.b.y) < f.a.y.min(f.b.y) || f.a.y.max(f.b.y) < e.a.y.min(e.b.y) {
                continue;
            }
            if side(e.a, e.b, f.a) * side(e.a, e.b, f.b) < 0.0
                && side(f.a, f.b, e.a) * side(f.a, f.b, e.b) < 0.0
            {
                let (x, y) = (root(&mut group, e.ring), root(&mut group, f.ring));
                group[x] = y;
                tangled[e.ring] = true;
                tangled[f.ring] = true;
            }
        }
    }
    if !tangled.contains(&true) {
        return Untangled {
            plain: Cow::Borrowed(rings),
            tangles: Vec::new(),
        };
    }
    for k in 0..n {
        if tangled[k] {
            let r = root(&mut group, k);
            tangled[r] = true;
        }
    }
    // A ring inside one of a group's is that group's too (a counter, for
    // the fill rule to make of what it will), and so is one that has one
    // of a group's inside it (a letter's outer outline, round counters
    // drawn as one contour that crosses itself): until there are no more.
    let ring_boxes: Vec<Bounds> = rings
        .iter()
        .map(|r| {
            let mut b = Bounds::empty();
            r.iter().for_each(|&p| b.add(p));
            b
        })
        .collect();
    let inside = |j: usize, k: usize| {
        if rings[j].len() < 3 || rings[k].len() < 3 {
            return false;
        }
        let p = rings[k][0];
        let b = &ring_boxes[j];
        p.x >= b.min.x
            && p.x <= b.max.x
            && p.y >= b.min.y
            && p.y <= b.max.y
            && crate::geom::point_inside(&rings[j..=j], FillRule::NonZero, p)
    };
    loop {
        let mut joined = false;
        for k in 0..n {
            for j in 0..n {
                let (own, of) = (root(&mut group, k), root(&mut group, j));
                if own != of && tangled[of] && (inside(j, k) || inside(k, j)) {
                    group[own] = of;
                    joined = true;
                }
            }
        }
        if !joined {
            break;
        }
    }
    let mut plain: Vec<Polyline> = Vec::with_capacity(n);
    let mut tangles = Vec::new();
    let mut done = vec![false; n];
    for k in 0..n {
        let own = root(&mut group, k);
        if !tangled[own] {
            plain.push(rings[k].clone());
        } else if !done[own] {
            done[own] = true;
            let pieces: Vec<Polyline> = (0..n)
                .filter(|&j| root(&mut group, j) == own)
                .map(|j| rings[j].clone())
                .collect();
            let whole = boolean::normalize(&pieces, rule);
            tangles.push((pieces, whole));
        }
    }
    Untangled {
        plain: Cow::Owned(plain),
        tangles,
    }
}

/// `at`, a satin's position on a closed line (see
/// [`satin::rails_from_centerline_at`]), for `ring` among `rings`: the
/// other way round on a hole, whose inside is outside the shape.
fn ring_position(rings: &[&Polyline], ring: &Polyline, at: f64) -> f64 {
    let Some(&q) = ring.first() else { return at };
    let around = rings
        .iter()
        .filter(|r| !std::ptr::eq(**r, ring))
        .filter(|r| crate::geom::point_inside(std::slice::from_ref(**r), FillRule::EvenOdd, q))
        .count();
    if around % 2 == 1 { 1.0 - at } else { at }
}

/// The satin rails a shape will be sewn with, or why a part couldn't be.
/// Parts that fail fall back to fill (returned as `Err` with the component).
pub fn satin_rails(shape: &Shape) -> Vec<Result<Rails, (Vec<Polyline>, String)>> {
    satin_rails_sewn(shape)
        .into_iter()
        .map(|r| r.map(|(rails, _)| rails))
        .collect()
}

/// A column, and where its stitches run on past its ends.
type Sewn = (Rails, satin::Laps);

/// [`satin_rails`], and where each column's stitches run on past its
/// ends: one that ends against the side of another is sewn a little way
/// under it (see [`laps`]). The columns themselves, which are what's
/// shown, measured and planned with, end where they meet.
fn satin_rails_sewn(shape: &Shape) -> Vec<Result<Sewn, (Vec<Polyline>, String)>> {
    satin_rails_with_guide_status(shape).0
}

fn satin_rails_with_guide_status(shape: &Shape) -> (Vec<Result<Sewn, (Vec<Polyline>, String)>>, bool, Option<GuideError>) {
    let Some(g) = shape.guides() else { return (automatic_satin_rails(shape), false, None) };
    let drawn = |rails: Vec<Rails>| (rails.into_iter().map(|r| Ok((r, satin::NO_LAPS))).collect(), true, None);
    // Parted by hand: a column of each region.
    let divided = g.divided();
    let mut unused: Option<GuideError> = None;
    if divided || g.invalid {
        match g.checked_rails() {
            Ok(rails) => return drawn(rails),
            Err(why) => unused = Some(why),
        }
    }
    let mut automatic = automatic_satin_rails(shape);
    if divided && !g.invalid && let Some(why) = unused.take() {
        let found: Vec<Rails> = automatic.iter().flatten().map(|(r, _)| r.clone()).collect();
        match g.usable_rails(why, &found) {
            Ok((parts, why)) => {
                // (A part that can't follow them as one column is sewn as
                // satin finds that part by itself.)
                let mut sewn = Vec::new();
                for part in parts {
                    match part {
                        Ok(rails) => sewn.push(Ok((rails, satin::NO_LAPS))),
                        Err(region) => {
                            let mut alone = shape.clone();
                            alone.geometry = Geometry::Fill { rings: vec![region], rule: crate::geom::FillRule::NonZero };
                            alone.satin_guides = None;
                            sewn.extend(automatic_satin_rails(&alone));
                        }
                    }
                }
                return (sewn, true, Some(why));
            }
            Err(why) => unused = Some(why),
        }
    }
    if g.invalid {
        return (automatic, false, unused);
    }
    // A wide shape may come back as a single turning column, with one rail
    // cutting across a notch. Filled, if that shortcut leaves the shape.
    if let Geometry::Fill { rings, .. } = &shape.geometry
        && rings.len() == 1
        && !g.angle_lines.is_empty()
        && let [Ok((rails, _))] = automatic.as_slice()
        && [&rails.a, &rails.b].iter().any(|rail| {
            rail.windows(2).any(|w| !covered_satin_link(shape, w[0], w[1]))
        })
    {
        automatic[0] = Err((rings.clone(), "has a gap across the automatic column".into()));
    }
    // Too wide for satin by itself, but a column across the directions.
    if !divided && !g.angle_lines.is_empty() && let [Err(_)] = automatic.as_slice() {
        match g.checked_rails() {
            Ok(rails) => return drawn(rails),
            Err(why) if why.gap.is_some() => unused = Some(why),
            Err(_) => {}
        }
    }
    // Any other shape is sewn as the columns it's found to be, however many
    // (a letter's arms, the way round its hole), each with its stitches
    // turned to lie along the directions over it.
    let (rails, astray) = {
        let columns: Vec<&Rails> = automatic.iter().flatten().map(|(r, _)| r).collect();
        let filled: Vec<&[Polyline]> =
            automatic.iter().filter_map(|r| r.as_ref().err()).map(|(comp, _)| comp.as_slice()).collect();
        g.bend(&columns, &filled)
    };
    for ((own, _), bent) in automatic.iter_mut().flatten().zip(rails) {
        *own = bent;
    }
    (automatic, false, unused.or(astray))
}

/// The columns satin `shape` is found to be by itself, whatever directions
/// and divisions it has, and its parts that are filled instead.
pub fn satin_columns_found(shape: &Shape) -> (Vec<Rails>, Vec<Vec<Polyline>>) {
    let (mut columns, mut filled) = (Vec::new(), Vec::new());
    for r in automatic_satin_rails(shape) {
        match r {
            Ok((rails, _)) => columns.push(rails),
            Err((comp, _)) => filled.push(comp),
        }
    }
    (columns, filled)
}

/// The direction (false) or division (true) of satin `shape` that isn't
/// used as it is, if it's one line that's why, and its id.
pub fn satin_guide_unused(shape: &Shape) -> Option<(bool, u64)> {
    satin_rails_with_guide_status(shape).2.and_then(|e| e.line)
}

/// Keep automatic travel and rails out of a diagnosed gap, allowing
/// 0.2 mm for edge rounding. Geometry is in tenths of a millimetre.
fn covered_satin_link(shape: &Shape, a: P, b: P) -> bool {
    let Geometry::Fill { rings, rule } = &shape.geometry else { return true };
    let n = a.dist(b).ceil().min(8192.0) as usize;
    (1..n).all(|k| {
        let p = a.lerp(b, k as f64 / n as f64);
        crate::geom::point_inside(rings, *rule, p)
            || rings.iter().any(|ring| dist_to_ring(ring, p) <= 2.0)
    })
}

/// A satin line's columns (see [`satin::brush_rails`]), turned round its
/// sharp corners as `corner` says (see [`satin::cornered_rails`]): one
/// column, or none if the line has no length, unless it has corners to
/// turn that way.
fn cornered(
    line: &[P],
    closed: bool,
    width: f64,
    at: f64,
    brush: satin::SatinBrush,
    turn: f64,
    corner: satin::SatinCorner,
) -> Vec<Sewn> {
    if let Some(columns) = satin::cornered_rails(line, closed, width, at, brush, turn, corner) {
        return lapped_among(columns);
    }
    let r = satin::brush_rails(line, closed, width, at, brush, turn);
    if r.a.len() > 1 { vec![(r, satin::NO_LAPS)] } else { Vec::new() }
}

/// Whether `shape` is a satin line or border sewn round its sharp corners
/// in columns of their own (a corner style but Auto's: see [`cornered`]).
fn cornered_line(shape: &Shape) -> bool {
    let p = &shape.params;
    shape.joined.is_empty()
        && p.satin_corner.is_some_and(|c| c != satin::SatinCorner::Auto)
        && match &shape.geometry {
            Geometry::Stroke { .. } => true,
            Geometry::Fill { .. } => p.is_border(),
        }
}

/// How many columns each of `shape`'s lines is sewn in, in the order its
/// columns come, and whether the line is closed, `shape` being sewn round
/// its corners ([`cornered_line`]).
fn columns_of_lines(shape: &Shape) -> Vec<(usize, bool)> {
    let p = &shape.params;
    let at = p.satin_position_pct() / 100.0;
    let turn = p.satin_brush_turn.unwrap_or(0.0);
    let (brush, corner) = (p.satin_brush.unwrap_or_default(), p.satin_corner.unwrap_or_default());
    let count = |line: &[P], closed: bool, width: f64, at: f64| {
        satin::cornered_rails(line, closed, width, at, brush, turn, corner).map_or_else(
            || usize::from(satin::brush_rails(line, closed, width, at, brush, turn).a.len() > 1),
            |columns| columns.len(),
        )
    };
    match &shape.geometry {
        Geometry::Stroke { lines, width } => {
            let w = p.width.map(mm).unwrap_or(*width);
            let closed: Vec<&Polyline> = lines.iter().filter(|(_, c)| *c).map(|(l, _)| l).collect();
            lines
                .iter()
                .map(|(l, c)| (count(l, *c, w, if *c { ring_position(&closed, l, at) } else { at }), *c))
                .collect()
        }
        Geometry::Fill { rings, rule } => {
            let Untangled { plain, tangles } = untangled(rings, *rule);
            let w = p.width.map(mm).unwrap_or(mm(defaults::OUTLINE_SATIN_WIDTH));
            let all: Vec<&Polyline> =
                plain.iter().chain(tangles.iter().flat_map(|(_, whole)| whole)).collect();
            all.iter().map(|r| (count(r, true, w, ring_position(&all, r, at)), true)).collect()
        }
    }
}

/// Columns sewn as one satin, each lapped where it ends against the side
/// of another (see [`laps`]).
fn lapped_among(columns: Vec<Rails>) -> Vec<Sewn> {
    let outlines: Vec<(Polyline, Bounds)> = columns
        .iter()
        .filter(|r| !r.closed)
        .map(|r| {
            let ring = r.outline().remove(0);
            let mut b = Bounds::empty();
            ring.iter().for_each(|&q| b.add(q));
            (ring, b)
        })
        .collect();
    let inside = |q: P| {
        outlines.iter().any(|(ring, b)| {
            q.x >= b.min.x
                && q.x <= b.max.x
                && q.y >= b.min.y
                && q.y <= b.max.y
                && crate::geom::point_inside(std::slice::from_ref(ring), FillRule::EvenOdd, q)
        })
    };
    let laps = laps(&columns, &inside);
    columns.into_iter().zip(laps).collect()
}

fn automatic_satin_rails(shape: &Shape) -> Vec<Result<Sewn, (Vec<Polyline>, String)>> {
    let alone = |r: Rails| Ok((r, satin::NO_LAPS));
    let p = &shape.params;
    let at = p.satin_position_pct() / 100.0;
    let turn = p.satin_brush_turn.unwrap_or(0.0);
    match &shape.geometry {
        Geometry::Stroke { lines, width } => {
            // (Satin columns sewn as one satin: each its own subpaths',
            // lapped where it ends against another as a shape's are, the
            // satin being all of them.)
            if !shape.joined.is_empty() {
                let mut rest = &lines[..];
                let columns: Vec<Rails> = shape
                    .joined
                    .iter()
                    .filter_map(|&n| {
                        let (own, after) = rest.split_at(n.min(rest.len()));
                        rest = after;
                        satin::rails_from_subpaths(own, p.satin_rails())
                    })
                    .collect();
                return lapped_among(columns).into_iter().map(Ok).collect();
            }
            let w = p.width.map(mm).unwrap_or(*width);
            // (A shape's outline is sewn along each of its edges: a shape
            // in two parts, or with a hole, isn't a column between them.)
            if shape.can_pair_rails()
                && let Some(r) = satin::rails_from_subpaths(lines, p.satin_rails())
            {
                return vec![alone(r)];
            }
            // (A subpath without length, a dot drawn as `M p L p`, has no
            // column to sew.)
            let closed: Vec<&Polyline> = lines.iter().filter(|(_, c)| *c).map(|(l, _)| l).collect();
            let brush = p.satin_brush.unwrap_or_default();
            let corner = p.satin_corner.unwrap_or_default();
            lines
                .iter()
                .flat_map(|(l, c)| {
                    let at = if *c { ring_position(&closed, l, at) } else { at };
                    cornered(l, *c, w, at, brush, turn, corner)
                })
                .map(Ok)
                .collect()
        }
        Geometry::Fill { rings, rule } => {
            let Untangled { plain, tangles } = untangled(rings, *rule);
            if p.is_border() {
                let w = p.width.map(mm).unwrap_or(mm(defaults::OUTLINE_SATIN_WIDTH));
                let all: Vec<&Polyline> =
                    plain.iter().chain(tangles.iter().flat_map(|(_, whole)| whole)).collect();
                let (brush, corner) =
                    (p.satin_brush.unwrap_or_default(), p.satin_corner.unwrap_or_default());
                return all
                    .iter()
                    .flat_map(|r| {
                        cornered(r, true, w, ring_position(&all, r, at), brush, turn, corner)
                    })
                    .map(Ok)
                    .collect();
            }
            // Each part as one column if it is one; else as the columns
            // it can be cut into (a stem and a bowl, a bar and a stem); and
            // failing that, filled.
            let how = Strokes::of(p);
            // (The parts, letters, each on its own: probe MEMO first, compute
            // each unique cache-miss key ONCE in deterministic first-seen order
            // so duplicate letters/shapes never race on `component_memo()`, and
            // run unique misses in parallel.)
            let columns = |rings: &[Polyline]| -> Vec<_> {
                let comps = satin::components(rings, *rule);
                let mut slots: Vec<Option<Vec<Result<Sewn, (Vec<Polyline>, String)>>>> =
                    vec![None; comps.len()];
                let mut unique_misses: Vec<(usize, u64, Vec<Polyline>)> = Vec::new();
                let mut dup_misses: Vec<(usize, u64, P, Vec<Polyline>)> = Vec::new();
                let mut seen_miss_keys: HashSet<u64> = HashSet::new();
                let probed: Vec<(usize, Option<(u64, P, Option<Result<Vec<Sewn>, String>>)>)> = {
                    let mut m = component_memo().lock().ok();
                    comps
                        .iter()
                        .enumerate()
                        .map(|(i, comp)| {
                            let info = component_key(comp, how).map(|(key, origin)| {
                                let hit = m.as_mut().and_then(|m| {
                                    if let Some(h) = m.0.get(&key) {
                                        return Some(h.clone());
                                    }
                                    let h = m.1.remove(&key)?;
                                    m.0.insert(key, h.clone());
                                    Some(h)
                                });
                                (key, origin, hit)
                            });
                            (i, info)
                        })
                        .collect()
                };
                for ((i, info), comp) in probed.into_iter().zip(comps) {
                    match info {
                        None => slots[i] = Some(Vec::new()),
                        Some((_, origin, Some(hit))) => {
                            slots[i] = Some(restore_component(comp, origin, hit));
                        }
                        Some((key, origin, None)) => {
                            if seen_miss_keys.insert(key) {
                                unique_misses.push((i, key, comp));
                            } else {
                                dup_misses.push((i, key, origin, comp));
                            }
                        }
                    }
                }
                if !unique_misses.is_empty() {
                    let computed = in_parallel(unique_misses, |(i, _key, comp)| {
                        (i, component_columns(comp, how))
                    });
                    for (i, res) in computed {
                        slots[i] = Some(res);
                    }
                }
                if !dup_misses.is_empty() {
                    for (i, key, origin, comp) in dup_misses {
                        let hit = component_memo().lock().ok().and_then(|m| {
                            m.0.get(&key).or_else(|| m.1.get(&key)).cloned()
                        });
                        slots[i] = Some(match hit {
                            Some(h) => restore_component(comp, origin, h),
                            None => component_columns(comp, how),
                        });
                    }
                }
                slots.into_iter().flatten().flatten().collect()
            };
            // How much of what came of some rings is filled, by area.
            let filled = |parts: &[Result<Sewn, (Vec<Polyline>, String)>]| -> f64 {
                parts
                    .iter()
                    .filter_map(|c| c.as_ref().err())
                    .filter_map(|(comp, _)| comp.first())
                    .map(|outer| boolean::ring_area(outer).abs())
                    .sum()
            };
            let mut out = columns(&plain);
            // (Each tangle's whole worked out together first, in parallel,
            // for the one at a time below to find kept: a font that draws
            // its letters in overlapping pieces, as variable fonts do, had
            // them cut into columns one after another.)
            if tangles.len() > 1 {
                let wholes: Vec<Polyline> =
                    tangles.iter().flat_map(|(_, whole)| whole.iter().cloned()).collect();
                columns(&wholes);
            }
            for (pieces, whole) in &tangles {
                // Rings that overlap, as the one shape they fill, if that
                // can be sewn in columns: a letter drawn in pieces is. If
                // it can't, and less of them would be filled taken as
                // they are, as they are: the letters of a script that run
                // into each other, each lapped over the next.
                let together = columns(whole);
                if filled(&together) > 0.0 {
                    let apart = columns(pieces);
                    if filled(&apart) < filled(&together) {
                        out.extend(apart);
                        continue;
                    }
                }
                out.extend(together);
            }
            // Parts too wide for a satin's stitches, but strokes all the
            // same (a brush stroke widened, a thick band): each the one
            // column it is, sewn in rows that turn with it (see
            // [`crate::stitch::turning`]). All of them or none: a word
            // isn't sewn with its S in turning rows and its A filled.
            let wide = |r: &Result<Sewn, (Vec<Polyline>, String)>| {
                matches!(r, Err((_, why)) if satin::says_too_wide(why))
            };
            let turned: Option<Vec<Rails>> = out
                .iter()
                .filter(|r| wide(r))
                .map(|r| r.as_ref().err().and_then(|(comp, _)| turning_column(comp)))
                .collect();
            if let Some(turned) = turned {
                let mut turned = turned.into_iter();
                for r in out.iter_mut().filter(|r| wide(r)) {
                    if let Some(rails) = turned.next() {
                        *r = alone(rails);
                    }
                }
            }
            out
        }
    }
}

/// Two outlines that differ by less than this, a design unit over it, are
/// the same outline to [`component_columns`] (a hundredth of a micron:
/// the rounding of putting one somewhere else is a billionth of that).
const COLUMN_GRAIN: f64 = 1e-4;

/// Threads [`in_parallel`] has started that are still at it, over every
/// call there is: one inside another only takes the cores left over.
static HELPERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Some of [`HELPERS`], given back when dropped.
struct Helpers(usize);

impl Helpers {
    /// As many as `wanted`, and as there are cores for.
    fn take(wanted: usize) -> Helpers {
        use std::sync::atomic::Ordering;
        let most = std::thread::available_parallelism().map_or(0, |c| c.get() - 1);
        let mut busy = HELPERS.load(Ordering::Relaxed);
        loop {
            let taken = wanted.min(most.saturating_sub(busy));
            match HELPERS.compare_exchange_weak(busy, busy + taken, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return Helpers(taken),
                Err(now) => busy = now,
            }
        }
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        HELPERS.fetch_sub(self.0, std::sync::atomic::Ordering::Relaxed);
    }
}

/// `f` of each of `items`, in their order, the work shared among the
/// computer's cores (each takes the next item as it's free, this thread
/// among them). With one item, or no core free, just in turn. A panic in
/// `f` is the caller's, as it would be in turn.
pub fn in_parallel<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let n = items.len();
    let helpers = Helpers::take(n.saturating_sub(1));
    if helpers.0 == 0 {
        return items.into_iter().map(f).collect();
    }
    let items: Vec<Mutex<Option<T>>> = items.into_iter().map(|t| Mutex::new(Some(t))).collect();
    let out: Vec<Mutex<Option<R>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    // (A panic is the caller's: as much caught on a worker as it is here,
    // for a panic hook to tell (see [`catching`]), and handed back whole
    // rather than as a thread's having panicked.)
    let caller_catching = CATCHING.with(|c| c.get());
    let panicked: Mutex<Option<Box<dyn std::any::Any + Send>>> = Mutex::new(None);
    let work = || {
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                break;
            }
            let Some(t) = items[i].lock().ok().and_then(|mut t| t.take()) else {
                continue;
            };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(t))) {
                Ok(r) => {
                    if let Ok(mut slot) = out[i].lock() {
                        *slot = Some(r);
                    }
                }
                Err(why) => {
                    if let Ok(mut first) = panicked.lock() {
                        first.get_or_insert(why);
                    }
                    // (No more begun: the rest is the caller's to drop.)
                    next.store(n, Ordering::Relaxed);
                    break;
                }
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..helpers.0 {
            s.spawn(|| {
                CATCHING.with(|c| c.set(caller_catching));
                work();
            });
        }
        work();
    });
    drop(helpers);
    if let Some(why) = panicked.into_inner().ok().flatten() {
        std::panic::resume_unwind(why);
    }
    out.into_iter()
        .filter_map(|m| m.into_inner().ok().flatten())
        .collect()
}

/// A part too wide for a satin's stitches as a column of rows that turn
/// with it (see [`crate::stitch::turning::column`]), if it's one.
///
/// Found for the part's shape, not for where it lies, as its columns are
/// (see [`component_columns`]): for its outline from its own first point,
/// and moved back; and kept by that outline, since finding it means
/// triangulating the part, and the plan, the checks and the rails on the
/// canvas each ask.
fn turning_column(comp: &[Polyline]) -> Option<Rails> {
    static MEMO: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, Option<Rails>>>> =
        std::sync::OnceLock::new();
    let memo = MEMO.get_or_init(Default::default);
    let (key, origin) = component_key(comp, Strokes::Auto)?;
    let moved = |r: Rails| Rails {
        a: r.a.iter().map(|&q| q + origin).collect(),
        b: r.b.iter().map(|&q| q + origin).collect(),
        closed: r.closed,
        sync: r.sync,
    };
    if let Some(hit) = memo.lock().ok().and_then(|m| m.get(&key).cloned()) {
        return hit.map(moved);
    }
    let home: Vec<Polyline> = comp
        .iter()
        .map(|ring| ring.iter().map(|&q| grain_point(grain_cell(q - origin))).collect())
        .collect();
    let found = crate::stitch::turning::column(&home);
    if let Ok(mut m) = memo.lock() {
        // (A shape being reshaped asks with a new outline every time.)
        if m.len() >= 256 {
            m.clear();
        }
        m.insert(key, found.clone());
    }
    found.map(moved)
}

type ComponentMemo = HashMap<u64, Result<Vec<Sewn>, String>>;

fn component_memo() -> &'static std::sync::Mutex<(ComponentMemo, ComponentMemo)> {
    // (In two halves, the older dropped when the newer fills up: what was
    // asked for lately, the letters on the canvas now, is never what goes.)
    static MEMO: std::sync::OnceLock<std::sync::Mutex<(ComponentMemo, ComponentMemo)>> =
        std::sync::OnceLock::new();
    MEMO.get_or_init(Default::default)
}

/// Where a point `d` from a part's first point is on the grid of
/// [`COLUMN_GRAIN`] its outline is told apart by.
fn grain_cell(d: P) -> (i64, i64) {
    let d = d * (1.0 / COLUMN_GRAIN);
    (d.x.round() as i64, d.y.round() as i64)
}

/// The point a cell of that grid stands for. (Divided, not multiplied by
/// the grain: a whole number of units comes out as that number, exactly.)
fn grain_point(at: (i64, i64)) -> P {
    P::new(
        at.0 as f64 / (1.0 / COLUMN_GRAIN),
        at.1 as f64 / (1.0 / COLUMN_GRAIN),
    )
}

/// Forget the columns kept for `comp`, so the next to ask finds them anew.
#[cfg(test)]
fn forget_columns(comp: &[Polyline], how: Strokes) {
    if let (Some((key, _)), Ok(mut m)) = (component_key(comp, how), component_memo().lock()) {
        m.0.remove(&key);
        m.1.remove(&key);
    }
}

/// Zero-allocation fingerprint of a component relative to its first point.
fn component_key(comp: &[Polyline], how: Strokes) -> Option<(u64, P)> {
    use std::hash::{Hash, Hasher};
    let &origin = comp.first().and_then(|r| r.first())?;
    let mut h = hasher();
    how.hash(&mut h);
    for ring in comp {
        ring.len().hash(&mut h);
        for &p in ring {
            grain_cell(p - origin).hash(&mut h);
        }
    }
    Some((h.finish(), origin))
}

/// The outline [`component_key`] is the fingerprint of: `comp` read from
/// its first point, each point on the grid. Every outline with the same
/// fingerprint has this one outline, to the bit, and it's this one the
/// columns are found for: what's kept for a fingerprint is then the same
/// whichever of those outlines was asked for first. (Found for the outline
/// as it came, the columns of two that differ by a rounding could differ,
/// a cut that lies along an edge falling in on one and out on the other,
/// and whichever was planned first decided for both.)
fn component_home(comp: &[Polyline], origin: P) -> Vec<Polyline> {
    comp.iter()
        .map(|ring| {
            ring.iter()
                .map(|&p| grain_point(grain_cell(p - origin)))
                .collect()
        })
        .collect()
}

fn restore_component(
    comp: Vec<Polyline>,
    origin: P,
    found: Result<Vec<Sewn>, String>,
) -> Vec<Result<Sewn, (Vec<Polyline>, String)>> {
    match found {
        Ok(columns) => {
            let total_pts: usize = comp.iter().map(Vec::len).sum();
            let mut corners: HashMap<(i64, i64), P> = HashMap::with_capacity(total_pts);
            for ring in &comp {
                for &p in ring {
                    corners.insert(grain_cell(p - origin), p);
                }
            }
            columns
                .into_iter()
                .map(|(mut r, mut laps)| {
                    // (A point of the outline is that point again, to the
                    // bit, not a rounding away from it: the columns were
                    // found for the outline on the grid, see
                    // [`component_home`].)
                    r.a.iter_mut().chain(&mut r.b).for_each(|p| {
                        let at = grain_cell(*p);
                        let corner = corners
                            .get(&at)
                            .filter(|_| grain_point(at).dist(*p) < 1e-9);
                        *p = corner.copied().unwrap_or(*p + origin);
                    });
                    laps.iter_mut().flatten().for_each(|row| {
                        *row = (row.0 + origin, row.1 + origin);
                    });
                    Ok((r, laps))
                })
                .collect()
        }
        Err(why) => vec![Err((comp, why))],
    }
}

/// The columns one part of a filled shape (its outer ring, then its
/// holes) is sewn in, or the part and why it's filled instead.
///
/// Found for the part's shape, not for where it lies: its outline is read
/// from its own first point, the columns found for that, and moved back.
/// So a letter has the same columns wherever it's put, and they're found
/// once (they're kept by that outline): the second l of a word, or a line
/// of text moved across the design, costs nothing more. Finding them is
/// most of the work of planning a satin, and the rails on the canvas and
/// the checks ask for them as well.
///
/// `how`: the way its strokes are read (see [`Strokes`]).
fn component_columns(
    comp: Vec<Polyline>,
    how: Strokes,
) -> Vec<Result<Sewn, (Vec<Polyline>, String)>> {
    let Some((key, origin)) = component_key(&comp, how) else {
        return Vec::new();
    };
    let memo = component_memo();
    let kept = memo.lock().ok().and_then(|mut m| {
        if let Some(hit) = m.0.get(&key) {
            return Some(hit.clone());
        }
        let hit = m.1.remove(&key)?;
        m.0.insert(key, hit.clone());
        Some(hit)
    });
    let found = kept.unwrap_or_else(|| {
        let home = component_home(&comp, origin);
        let found = columns_at_home(&home, how).map(|columns| {
            let laps = laps(&columns, &|p| {
                crate::geom::point_inside(&home, FillRule::EvenOdd, p)
            });
            columns.into_iter().zip(laps).collect::<Vec<Sewn>>()
        });
        if let Ok(mut m) = memo.lock() {
            if m.0.len() >= 1024 {
                m.1 = std::mem::take(&mut m.0);
            }
            m.0.insert(key, found.clone());
        }
        found
    });
    restore_component(comp, origin, found)
}

/// [`component_columns`] of a part read from its own first point: each
/// part as one column if it is one; else as the columns it can be cut
/// into (a stem and a bowl, a bar and a stem); and failing that, why not.
fn columns_at_home(comp: &[Polyline], how: Strokes) -> Result<Vec<Rails>, String> {
    // A part that touches itself at a point (see [`unpinched`]) is cut
    // into columns as the parts it's made of, and those sewn as the one
    // letter they are: the thread goes through from one to the next
    // where they touch. (If any of them can't be cut into columns, as
    // the one part after all.)
    if let Some((rings, touching)) = unpinched(comp) {
        let parts = satin::components(&rings, FillRule::EvenOdd);
        let each: Result<Vec<Vec<Rails>>, String> =
            parts.iter().map(|part| part_columns(part, how)).collect();
        if let (true, Ok(each)) = (parts.len() > 1, each) {
            return Ok(through(each.concat(), &touching));
        }
    }
    part_columns(comp, how).map(|columns| through(columns, &[]))
}

/// How a filled satin's strokes are read into columns (its settings).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Strokes {
    /// By its chordal axis (see [`crate::stitch::cat`]): each stroke a
    /// column, corners mitred, joins butted; unless a corner is too sharp
    /// to mitre cleanly or a join can't be read clearly, when it's `Cut`.
    /// (Not the default: a shape is `Cut` unless it is asked for otherwise.)
    Auto,
    /// By its chordal axis, whatever its corners (the `mitred` setting).
    Mitred,
    /// Cut where its strokes part (see [`crate::stitch::columns::split`]):
    /// corners squared, one stroke run on and the other ended against it
    /// (the `cut` setting).
    Cut,
    /// Its strokes as whole columns laid over each other where they meet
    /// (the `overlap` setting, no longer offered).
    Overlap,
}

impl Strokes {
    fn of(p: &Params) -> Strokes {
        if p.satin_overlap() {
            Strokes::Overlap
        } else if p.satin_cut() {
            Strokes::Cut
        } else if p.satin_mitred() {
            Strokes::Mitred
        } else {
            Strokes::Auto
        }
    }
}

/// [`columns_at_home`], of a part that's one shape and not two that
/// touch, and before any of its columns is cut in two for the thread.
/// Whether every end of `was` that `now` has moved came to a point:
/// narrower than [`POINTED`] of the column's usual width.
pub(crate) fn only_pointed_ends_moved(was: &Rails, now: &Rails) -> bool {
    let ps = satin::pairs(was, 3.0);
    let mut widths: Vec<f64> = ps.iter().map(|(a, b)| a.dist(*b)).collect();
    widths.sort_by(f64::total_cmp);
    let Some(&usual) = widths.get(widths.len() / 2) else {
        return false;
    };
    let end = |r: &Rails, last: bool| {
        if last {
            (r.a[r.a.len() - 1], r.b[r.b.len() - 1])
        } else {
            (r.a[0], r.b[0])
        }
    };
    [false, true].iter().all(|&last| {
        let ((a, b), (c, d)) = (end(was, last), end(now, last));
        let moved = a.dist(c) > 1e-6 || b.dist(d) > 1e-6;
        !moved || a.dist(b) < POINTED * usual
    })
}

/// A column's end narrower than this share of its usual width comes to
/// a point.
pub(crate) const POINTED: f64 = 0.25;

fn part_columns(comp: &[Polyline], how: Strokes) -> Result<Vec<Rails>, String> {
    // Its strokes laid over each other, when that's asked for and they
    // can be read (as they're found: their ends are their own); or by its
    // chordal axis (where it's asked for: `Cut` is the default), where that
    // reads them and they cover it;
    // else cut into columns as below (asked for, or a square, a dot, a
    // shape whose axis is all corners).
    if how == Strokes::Overlap
        && let Some(strokes) = crate::stitch::columns::overlapping(comp)
    {
        return Ok(strokes);
    }
    if matches!(how, Strokes::Auto | Strokes::Mitred)
        && let Some(columns) = crate::stitch::cat::columns(comp, how == Strokes::Auto)
    {
        // (A stroke cut off at a slant, the top of a v, that the axis
        // brings to a point at the cut's sharp corner, the stitches
        // fanned in to it: ended on the cut instead, as below, its
        // stitches turned to meet it. Only an end that came to a point:
        // one already across the stroke, a serif's foot, is left.)
        return Ok(columns
            .into_iter()
            .map(|r| match satin::flat_ends(&r, comp) {
                Some(flat)
                    if crate::stitch::columns::holds(comp, &flat, &r)
                        && only_pointed_ends_moved(&r, &flat) =>
                {
                    flat
                }
                _ => r,
            })
            .collect());
    }

    if let [ring] = comp
        && let Some(bar) = satin::rectangular_column(ring)
    {
        return Ok(vec![bar]);
    }
    let one = satin::auto_rails(comp);
    // A ring whose stitches lean (one with corners: a triangle
    // and the triangle cut out of it) is better cut into
    // columns too, where those come out clearly squarer. (Only
    // a ring: a column between two tips is left as it is.)
    let leaning = one
        .as_ref()
        .ok()
        .filter(|r| r.closed)
        .map(|r| satin::lean(std::slice::from_ref(r)))
        .filter(|l| *l > satin::RING_LEAN);
    // So is one taken for a column whose stitches would cross
    // each other or span two strokes (a V, serif to serif
    // round its foot): its strokes, if it can be cut into them.
    let unsound = one
        .as_ref()
        .is_ok_and(|r| !crate::stitch::columns::sound(comp, r));
    // (With, apart, the shape cut along its stems' sides where that might
    // be better: taken below only where it sews no worse.)
    let cut = if one.is_err() || leaning.is_some() || unsound {
        let squarer = |c: &Vec<Rails>| leaning.is_none_or(|l| satin::lean(c) < l * 0.7);
        let (cut, stems) = crate::stitch::columns::split_stems(comp, one.is_err());
        cut.filter(squarer).map(|c| (c, stems.filter(squarer)))
    } else {
        None
    };
    // A line through the shape, off its outline: a cut between columns.
    let is_cut = |a: P, b: P| {
        [0.25, 0.5, 0.75].iter().all(|&t| {
            let q = a.lerp(b, t);
            crate::geom::point_inside(comp, FillRule::EvenOdd, q)
                && comp.iter().all(|ring| dist_to_ring(ring, q) > 1.0)
        })
    };
    // Each column's ends where the shape's are, however the
    // column was come by.
    // And its stitches square to it where nothing has said how they
    // cross it (a column found by its corners has rungs only there; one
    // between two tips has none), unless that takes them off the shape.
    // Report whether the new end runs along a cut between columns.
    // Only then are there two different versions to square and score.
    let flat_end = |r: &Rails| {
        let flat = satin::flat_ends(r, comp)?;
        if !crate::stitch::columns::holds(comp, &flat, r) {
            return None;
        }
        let cut = [true, false].iter().any(|&last| {
            let end = |x: &Rails| {
                if last {
                    (x.a[x.a.len() - 1], x.b[x.b.len() - 1])
                } else {
                    (x.a[0], x.b[0])
                }
            };
            let ((fa, fb), (ra, rb)) = (end(&flat), end(r));
            (fa.dist(ra) > 1e-6 || fb.dist(rb) > 1e-6) && is_cut(fa, fb)
        });
        Some((flat, cut))
    };
    let square = |r: Rails| {
        let square = satin::squared(&r);
        if square.sync != r.sync
            && crate::stitch::columns::astray(comp, &square)
                > crate::stitch::columns::astray(comp, &r)
        {
            r
        } else {
            square
        }
    };
    let ended = |r: Rails| square(flat_end(&r).map_or(r, |(flat, _)| flat));
    // A column that ends on a steep cut against another (two diagonals
    // cut apart on a mitre, an arm against a stem at a sharp angle) comes
    // to a point there, the cut its side (see [`satin::pointed`]); and
    // one that comes to a point against another already isn't given a
    // flat end along the cut. Each only where it leaves the column's
    // stitches squarer to the shape's own edge, and none of them off the
    // shape: not where the cut is long (a bowl leaving its stem all but
    // along it), and the wedge it makes is sewn no squarer than the end
    // was.
    let finished = |r: Rails| -> Rails {
        // (Not closed up on itself at an end first: see
        // [`satin::unfolded`].)
        let r = satin::unfolded(&r);
        if r.closed || r.a.len() < 2 || r.b.len() < 2 {
            return ended(r);
        }
        let ends = [(r.a[r.a.len() - 1], r.b[r.b.len() - 1]), (r.a[0], r.b[0])];
        let score = |x: &Rails| {
            (
                crate::stitch::columns::astray(comp, x),
                crate::stitch::columns::off_square(comp, x),
            )
        };
        let better = |now: &Rails, was: &Rails| {
            let (now, was) = (score(now), score(was));
            now.0 <= was.0 && now.1 < was.1
        };
        let mut best = match flat_end(&r) {
            Some((flat, true)) => {
                let flat = square(flat);
                let plain = square(r.clone());
                if better(&plain, &flat) { plain } else { flat }
            }
            Some((flat, false)) => square(flat),
            None => square(r.clone()),
        };
        let mut raw = r;
        for (ea, eb) in ends {
            let this = |a: P, b: P| a.dist(ea) < 1e-9 && b.dist(eb) < 1e-9 && is_cut(a, b);
            let point = satin::pointed(&raw, satin::POINT_SHEAR, this);
            if point.a.len() == raw.a.len() && point.b.len() == raw.b.len() {
                continue;
            }
            let pointed = square(match flat_end(&point) {
                Some((flat, false)) => flat,
                _ => point.clone(),
            });
            if better(&pointed, &best) {
                (raw, best) = (point, pointed);
            }
        }
        best
    };
    match (cut, one) {
        (Some((columns, stems)), _) => {
            let columns: Vec<Rails> = columns.into_iter().map(finished).collect();
            let columns = match stems {
                Some(stems) => {
                    let stems: Vec<Rails> = stems.into_iter().map(finished).collect();
                    if crate::stitch::columns::sewn_no_worse(comp, &stems, &columns) {
                        stems
                    } else {
                        columns
                    }
                }
                None => columns,
            };
            // A stroke that only bends, cut where it curls (an s), is
            // one column along its axis if that's no worse.
            let stroke = (how == Strokes::Cut)
                .then(|| crate::stitch::columns::one_stroke(comp, &columns))
                .flatten();
            Ok(stroke.map_or(columns, |r| vec![r]))
        }
        (None, Ok(rails)) => Ok(vec![ended(rails)]),
        (None, Err(e)) => {
            // "Too wide" as one column may only mean it
            // isn't one: say so only of a shape that's
            // wide whichever way it's sewn (its area over
            // half its outline's length is how thick it
            // is, as a stroke).
            let area: f64 = comp
                .iter()
                .enumerate()
                .map(|(k, r)| {
                    let a = boolean::ring_area(r).abs();
                    if k == 0 { a } else { -a }
                })
                .sum();
            let around: f64 = comp
                .iter()
                .map(|r| crate::geom::polyline_length(r) + r.last().map_or(0.0, |l| l.dist(r[0])))
                .sum();
            let thick = 2.0 * area / around.max(1.0);
            let why = match e {
                satin::AutoSatinError::TooWide(_) if thick < 50.0 => {
                    satin::AutoSatinError::TooComplex
                }
                e => e,
            };
            Err(why.to_string())
        }
    }
}

fn mean_width(r: &Rails) -> f64 {
    let ps = satin::pairs(r, 10.0);
    ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64
}

/// The shape's motif in design units (see [`crate::stitch::motif`]): its
/// lines moved so their top-left corner is the tile's, the tile their size
/// unless it's set.
pub fn shape_motif(p: &Params) -> Option<crate::stitch::motif::Motif> {
    let lines = p.motif.as_ref()?;
    let pts = lines.iter().flatten();
    let lo = (pts.clone()).fold((f64::INFINITY, f64::INFINITY), |a, q| {
        (a.0.min(q.0), a.1.min(q.1))
    });
    let hi = pts.fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |a, q| {
        (a.0.max(q.0), a.1.max(q.1))
    });
    let (w, h) = p.tile.unwrap_or((hi.0 - lo.0, hi.1 - lo.1));
    let m = crate::stitch::motif::Motif {
        lines: lines
            .iter()
            .map(|l| l.iter().map(|&(x, y)| P::new(mm(x - lo.0), mm(y - lo.1))).collect())
            .collect(),
        w: mm(w),
        h: mm(h),
        layout: p.layout.unwrap_or_default(),
    };
    m.usable().then_some(m)
}

/// A drawing as a motif's lines (mm, to a thousandth, from its top-left
/// corner): a line's points, a closed ring back to its first. What Use as
/// Motif keeps of the object it's given.
pub fn motif_lines(g: &Geometry) -> Vec<Vec<(f64, f64)>> {
    let lines: Vec<Polyline> = match g {
        Geometry::Stroke { lines, .. } => lines
            .iter()
            .map(|(l, closed)| {
                let mut l = l.clone();
                if *closed && l.len() > 2 {
                    l.push(l[0]);
                }
                l
            })
            .collect(),
        Geometry::Fill { rings, .. } => rings
            .iter()
            .map(|r| {
                let mut r = r.clone();
                if r.len() > 2 {
                    r.push(r[0]);
                }
                r
            })
            .collect(),
    };
    let pts = lines.iter().flatten();
    let lo = pts.fold(P::new(f64::INFINITY, f64::INFINITY), |a, q| {
        P::new(a.x.min(q.x), a.y.min(q.y))
    });
    let round = |v: f64| (v / 10.0 * 1000.0).round() / 1000.0;
    lines
        .iter()
        .map(|l| {
            let mut out: Vec<(f64, f64)> = Vec::new();
            for q in l {
                let p = (round(q.x - lo.x), round(q.y - lo.y));
                if out.last() != Some(&p) {
                    out.push(p);
                }
            }
            out
        })
        .filter(|l| l.len() >= 2)
        .collect()
}

/// `exit`: where the object's end point is, for rows to finish at (see
/// [`crate::stitch::fill::tatami_toward`]).
fn fill_runs(
    rings: &[Polyline],
    rule: FillRule,
    shape: &Shape,
    opt: &PlanOptions,
    exit: Option<P>,
) -> ShapeRuns {
    let p = &shape.params;
    let f = &opt.fabric;
    // A fill with a direction line drawn across it: its rows follow the
    // line (see `fill::guided`); what lies under them runs across the
    // way the line goes.
    let line = fill_line(shape);
    let angle = match line.as_deref() {
        Some([from, .., to]) if from.dist(*to) > 1e-6 => (to.y - from.y).atan2(to.x - from.x),
        _ => p.fill_angle().to_radians(),
    };
    let mut groups = Vec::new();
    let fade = p.fill_fade();
    // (A fill that fades has no underlay: see `Params::fill_underlay_on`.)
    let passes = p.fill_underlay_for(f);
    let texture = p.fill_texture();
    // Even without underlay the thread may have to travel between
    // sections. Use the same solid area for both, including after clipping.
    // (`rings` are what's left of the shape under what's on top of it.)
    let whole = match &shape.geometry {
        Geometry::Fill { rings: whole, rule } if whole.as_slice() != rings => Some((whole.as_slice(), *rule)),
        _ => None,
    };
    let (base, base_rule) = texture.core(rings, rule, angle, line.is_some(), whole);
    if passes & fill_underlay::WALK != 0 {
        let inset = boolean::offset(&base, base_rule, -p.underlay_inset.map_or(5.0, mm));
        let walk_len = mm(p.underlay_len_mm(defaults::FILL_WALK_LEN_MM));
        let walk: Vec<Piece> = inset
            .iter()
            .filter(|r| r.len() >= 3 && boolean::ring_area(r) > 100.0)
            .map(|r| Piece::reversible(running(r, true, walk_len, 1)))
            .collect();
        if !walk.is_empty() {
            groups.push(walk);
        }
    }
    if passes & fill_underlay::ROWS != 0 {
        let across = p.underlay_angle_deg().to_radians();
        let under = FillParams {
            angle: angle + across,
            spacing: mm(p.underlay_spacing_mm(f.fill_underlay_spacing)),
            len: mm(p.underlay_len_mm(defaults::FILL_UNDERLAY_LEN_MM)),
            inset: mm(p.underlay_inset_mm()),
            pull: 0.0,
            texture: Texture { stagger: 1, ..Default::default() },
            bottom_up: opt.hat_order,
            min_stitch: opt.min_stitch,
            origin: shape.origin,
            pattern: None,
            pattern_only: None,
            fade: 0.0,
            blend: None,
        };
        // (Under rows that follow a line: across the line, wherever it
        // has turned to.)
        let under_rows = match &line {
            Some(line) => {
                let by = FillParams { angle, ..under };
                crate::stitch::fill::guided_at(&base, base_rule, &by, line, across)
            }
            None => tatami(&base, base_rule, &under),
        };
        let u: Vec<Piece> = under_rows.into_iter().map(Piece::reversible).collect();
        if !u.is_empty() {
            groups.push(u);
        }
    }
    let top_pattern = shape_motif(p);
    let top = FillParams {
        angle,
        spacing: mm(p.fill_spacing(f)),
        len: mm(p.fill_len(f)),
        inset: 0.0,
        pull: mm(p.fill_pull(f)),
        texture,
        bottom_up: opt.hat_order,
        min_stitch: opt.min_stitch,
        origin: shape.origin,
        pattern: top_pattern,
        pattern_only: p.pattern_only().then(|| mm(f.fill_len)),
        fade,
        blend: None,
    };
    let sew = |top: &FillParams, exit: Option<P>| -> Vec<Piece> {
        let (rows, toward) = match (&line, whole) {
            // (Partly covered, a blend's colors stay where they were, and
            // feathering at its own outline.)
            (Some(line), Some((whole, _))) => (crate::stitch::fill::guided_part(rings, whole, rule, top, line), 0),
            (Some(line), None) => (crate::stitch::fill::guided(rings, rule, top, line), 0),
            (None, Some((whole, _))) => crate::stitch::fill::tatami_part(rings, whole, rule, top, exit),
            (None, None) => match exit {
                Some(exit) => crate::stitch::fill::tatami_toward(rings, rule, top, exit),
                None => (tatami(rings, rule, top), 0),
            },
        };
        // (Those sewn toward the exit are sewn as they are.)
        let turnable = rows.len() - toward;
        rows.into_iter()
            .enumerate()
            .map(|(i, r)| if i < turnable { Piece::reversible(r) } else { Piece::fixed(r) })
            .collect()
    };
    // (Every thread's rows show: none is a way for the next to travel.)
    let (mut colors, mut tops) = (Vec::new(), Vec::new());
    if let Some((threads, stops)) = p.blend_threads(shape.color) {
        // Its own thread's rows, then each of the others', in the places
        // left for them. Only the last can finish at the end point.
        // (Rows that follow a line are laid where it's straight: the whole
        // shape's reach is worked out there, see `fill::guided_part`.)
        let reach = if line.is_some() { None } else { across_rows(shape, angle) };
        for (which, &color) in threads.iter().enumerate() {
            let blend = Some(crate::stitch::fill::Blend { stops: stops.clone(), which, reach });
            let last = which + 1 == threads.len();
            let rows = sew(&FillParams { blend, ..top.clone() }, exit.filter(|_| last));
            if which > 0 {
                colors.push((groups.len(), color));
            }
            tops.push(groups.len());
            groups.push(rows);
        }
    } else {
        groups.push(sew(&top, exit));
    }
    let mut sr = ShapeRuns::new(groups, (!base.is_empty()).then_some((base, base_rule)));
    sr.colors = colors;
    sr.tops = tops;
    sr
}

/// A fill's whole outline's reach across rows at `angle` (radians), from
/// its origin.
fn across_rows(shape: &Shape, angle: f64) -> Option<(f64, f64)> {
    let Geometry::Fill { rings, .. } = &shape.geometry else { return None };
    let (sin, cos) = angle.sin_cos();
    let at = |q: &P| (q.y - shape.origin.y) * cos - (q.x - shape.origin.x) * sin;
    let (lo, hi) = rings
        .iter()
        .flatten()
        .map(at)
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    (lo < hi).then_some((lo, hi))
}

/// The line a fill's gradient runs along, across its rows through the
/// middle of it: from where its stops are at 0 to where they're at 100.
pub fn gradient_line(shape: &Shape) -> Option<(P, P)> {
    let way = shape.params.rows_way();
    let angle = way.y.atan2(way.x);
    let (lo, hi) = across_rows(shape, angle)?;
    let (sin, cos) = angle.sin_cos();
    let Geometry::Fill { rings, .. } = &shape.geometry else { return None };
    let along = |q: &P| (q.x - shape.origin.x) * cos + (q.y - shape.origin.y) * sin;
    let (l, r) = rings
        .iter()
        .flatten()
        .map(along)
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), v| (l.min(v), r.max(v)));
    let mid = (l + r) / 2.0;
    let to = |v: f64| shape.origin + P::new(mid * cos - v * sin, mid * sin + v * cos);
    Some((to(lo), to(hi)))
}

/// The direction line laid across a fill, if it has one (see
/// [`Params::guide`]), in design units: where it is on the canvas.
pub fn fill_line(shape: &Shape) -> Option<Polyline> {
    let path = fill_line_path(shape)?;
    crate::svg::flatten_bez(&vec![path]).pop().map(|(line, _)| line)
}

/// [`fill_line`] as the path it is: its points, with their handles.
pub fn fill_line_path(shape: &Shape) -> Option<crate::bezier::SubPath> {
    let line = shape.params.guide.as_ref().filter(|g| g.len() >= 2)?;
    let anchors = line
        .iter()
        .map(|q| {
            let p = shape.origin + P::new(mm(q.x), mm(q.y));
            crate::bezier::Anchor {
                p,
                h_in: p + P::new(mm(q.h_in.0), mm(q.h_in.1)),
                h_out: p + P::new(mm(q.h_out.0), mm(q.h_out.1)),
            }
        })
        .collect();
    Some(crate::bezier::SubPath { anchors, closed: false })
}

/// Give a fill the direction line `line` (design units), or none. One of
/// two points with no handles is straight: the fill's angle, and no line.
/// Any other is kept from the shape's own origin, the angle with it (the
/// way it goes from end to end: what the fill is sewn at, were the line
/// taken away).
/// Its gradient stays on the side it was, whichever way the line goes.
pub fn set_fill_line(shape: &mut Shape, line: Option<&crate::bezier::SubPath>) {
    let was = shape.params.rows_way();
    lay_fill_line(shape, line);
    if was.dot(shape.params.rows_way()) < 0.0 {
        shape.params.reverse_gradient();
    }
}

fn lay_fill_line(shape: &mut Shape, line: Option<&crate::bezier::SubPath>) {
    let Some(line) = line else {
        shape.params.guide = None;
        return;
    };
    let (Some(a), Some(b)) = (line.anchors.first(), line.anchors.last()) else {
        shape.params.guide = None;
        return;
    };
    let d = b.p - a.p;
    if d.len() > 1e-6 {
        // (Rows have no direction: 30° and 210° are the same fill.)
        let deg = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
        let deg = if deg > 90.0 { deg - 180.0 } else { deg };
        shape.params.angle = Some((deg * 10.0).round() / 10.0);
    }
    let straight = line.anchors.len() == 2 && !line.anchors.iter().any(|a| a.has_handles());
    shape.params.guide = if straight { None } else { fill_line_from(line, shape.origin) };
}

/// A path (design units) as the direction line of a shape whose own
/// origin is `origin`: what [`Params::guide`] keeps, to a hundredth of a
/// millimetre. `None` for one that isn't a line (a point, or closed).
pub fn fill_line_from(path: &crate::bezier::SubPath, origin: P) -> Option<Vec<crate::params::LinePoint>> {
    if path.anchors.len() < 2 || path.closed {
        return None;
    }
    let r = |v: f64| (v * 10.0).round() / 100.0;
    // (As many as are kept: the ends, and what's between them thinned
    // evenly, were there ever more.)
    let n = path.anchors.len();
    let most = crate::params::MAX_LINE;
    let keep: Vec<usize> = if n <= most {
        (0..n).collect()
    } else {
        (0..most).map(|k| k * (n - 1) / (most - 1)).collect()
    };
    Some(
        keep.into_iter()
            .map(|k| {
                let a = &path.anchors[k];
                let (i, o) = (a.h_in - a.p, a.h_out - a.p);
                crate::params::LinePoint {
                    x: r(a.p.x - origin.x),
                    y: r(a.p.y - origin.y),
                    h_in: (r(i.x), r(i.y)),
                    h_out: (r(o.x), r(o.y)),
                }
            })
            .collect(),
    )
}

fn satin_pieces(
    shape: &Shape,
    opt: &PlanOptions,
    notes: &mut Vec<String>,
    cached: Option<&[Result<Sewn, (Vec<Polyline>, String)>]>,
) -> (Vec<Piece>, Vec<Vec<Piece>>, Vec<usize>) {
    satin_pieces_strip(shape, opt, notes, 0.0, 1.0, cached)
}

/// [`satin_pieces`] for the strip of the column between fractions `t0`
/// and `t1` of its width (rail a at 0, rail b at 1): a multicolor satin
/// is several of these.
fn satin_pieces_strip(
    shape: &Shape,
    opt: &PlanOptions,
    notes: &mut Vec<String>,
    t0: f64,
    t1: f64,
    cached: Option<&[Result<Sewn, (Vec<Polyline>, String)>]>,
) -> (Vec<Piece>, Vec<Vec<Piece>>, Vec<usize>) {
    let p = &shape.params;
    let f = &opt.fabric;
    let mut pieces = Vec::new();
    let mut fallback = Vec::new();
    // (Which of the fallback's groups are a filled part's top rows: the
    // last of each part's.)
    let mut tops = Vec::new();
    let whole = t0 <= 0.0 && t1 >= 1.0;
    let owned;
    let sewn_list: &[Result<Sewn, (Vec<Polyline>, String)>] = match cached {
        Some(list) => list,
        None => {
            owned = satin_rails_sewn(shape);
            &owned
        }
    };
    for r in sewn_list {
        match r {
            Ok((rails, laps)) => {
                // (Part of a column, sewn for show, ends where it's cut.)
                let (rails_cow, laps): (std::borrow::Cow<'_, Rails>, satin::Laps) = if whole {
                    (std::borrow::Cow::Borrowed(rails), *laps)
                } else {
                    (
                        std::borrow::Cow::Owned(satin::strip(rails, t0, t1)),
                        satin::NO_LAPS,
                    )
                };
                let rails: &Rails = &rails_cow;
                let w = mean_width(rails);
                // A column too wide for a stitch straight across is sewn
                // in rows that turn with it (see `SatinParams::rows`): as
                // closely as a fill's, unless its spacing is set, and of
                // stitches as long as a fill's.
                // (A filled shape's, whose column is worked out and
                // would otherwise be a flat fill. A line's or drawn
                // rails' is the width it was given: its long stitches
                // are split, or not, as it's set.)
                let rows = (satin::is_wide(rails)
                    && matches!(shape.geometry, Geometry::Fill { .. }))
                .then(|| mm(p.fill_len(f)));
                let spacing = match (rows, p.spacing_set()) {
                    (Some(_), None) => 2.0 * p.fill_spacing(f),
                    _ => p.satin_spacing_for(f, w / 10.0),
                };
                let sp = SatinParams {
                    spacing: mm(spacing),
                    pull: mm(p.satin_pull(f)),
                    underlay: p.satin_underlay_for(f, w / 10.0),
                    underlay_inset: mm(p.underlay_inset_mm()),
                    underlay_spacing: mm(p.underlay_spacing_mm(crate::params::defaults::ZIGZAG_SPACING_MM)),
                    run_len: mm(p.underlay_len_mm(defaults::SATIN_UNDERLAY_LEN_MM)),
                    short_stitches: p.short_stitches_on(),
                    split: p.satin_split().map(mm),
                    split_random: p.satin_split_random(),
                    edges: p.satin_edges(),
                    style: p.satin_style(),
                    lean: p.satin_lean().to_radians(),
                    even: p.satin_even(),
                    rows,
                };
                let (fwd, sewn, under) = satin::column_marked(rails, &sp, &laps);
                let (alt, alt_sewn, alt_under) = if !rails.closed {
                    let rev = satin::reversed(rails);
                    let (a, a_sewn, a_under) = satin::column_marked(&rev, &sp, &[laps[1], laps[0]]);
                    (Some(a), a_sewn, a_under)
                } else {
                    (None, None, 0)
                };

                pieces.push(Piece {
                    pts: fwd,
                    alt,
                    ring: false,
                    sewn,
                    alt_sewn,
                    column: Some((pieces.len(), false)),
                    under: (under, alt_under),
                    glyph: None,
                    part: 0,
                });
            }
            Err((comp, why)) => {
                notes.push(format!("{}: part of this shape {why}.", crate::checks::SAID_FILLED));
                // (Its rows along the direction drawn over it, if one is.)
                let along = shape.guides().and_then(|g| g.row_angle(comp)).map(|a| {
                    let mut s = shape.clone();
                    s.params.angle = Some(a);
                    s
                });
                let fill = fill_runs(comp, FillRule::EvenOdd, along.as_ref().unwrap_or(shape), opt, None);
                fallback.extend(fill.groups);
                tops.push(fallback.len() - 1);
            }
        }
    }
    (pieces, fallback, tops)
}

/// Concentric rows following the outline, outside in.
fn contour_runs(
    rings: &[Polyline],
    rule: FillRule,
    shape: &Shape,
    opt: &PlanOptions,
) -> Vec<Vec<Piece>> {
    let p = &shape.params;
    let sp = mm(p.contour_spacing()).max(2.0);
    let len = mm(p.run_len(&opt.fabric));
    let outline = boolean::Outline::new(rings, rule);
    levels(1000, |i| {
        // (Half a spacing in, then a spacing on each time, added up: what
        // a level's distance rounds to is part of what's sewn.)
        let d = (0..i).fold(sp * 0.5, |d, _| d + sp);
        let level: Vec<Piece> = outline
            .offset(-d)
            .iter()
            .filter(|r| r.len() >= 3 && boolean::ring_area(r) > sp * sp)
            .map(|r| Piece::ring(running(r, true, len, 1)))
            .collect();
        (!level.is_empty()).then_some(level)
    })
}

/// `f` of 0, 1, 2 and on, up to the first there's none of (or `most`): the
/// levels of a shape going inward, each worked out by itself, several at
/// once.
///
/// How many there are isn't known until one is empty, and one past the last
/// can take longer than all the rest (an outline moved in by many times its
/// width crosses itself everywhere). So no more are begun at once than have
/// been found, and none once an earlier one is known to be empty.
pub(crate) fn levels<R: Send>(most: usize, f: impl Fn(usize) -> Option<R> + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut found = Vec::new();
    let end = AtomicUsize::new(most);
    while found.len() < end.load(Ordering::Relaxed) {
        let from = found.len();
        let to = (from + from.clamp(1, 32)).min(most);
        let batch = in_parallel((from..to).collect(), |i| {
            if i >= end.load(Ordering::Relaxed) {
                return None;
            }
            let level = f(i);
            if level.is_none() {
                end.fetch_min(i, Ordering::Relaxed);
            }
            level
        });
        found.extend(batch.into_iter().map_while(|level| level));
    }
    found
}

/// What a contour's circles go round: where it's set, or the middle of the
/// shape (the center of mass of its biggest ring). An older design's spiral,
/// which doesn't say where it starts, goes on round what it did: its start
/// point, or the average of the points it's drawn with.
pub fn contour_middle(shape: &Shape) -> Option<P> {
    let Geometry::Fill { rings, .. } = &shape.geometry else {
        return None;
    };
    Some(middle_of(rings, shape))
}

/// How a contour's even rows turn at a corner into the shape: as it's set, or
/// round one sharper than square (an older design's rings, never).
pub fn contour_bends(shape: &Shape) -> contour::Bends {
    let p = &shape.params;
    match (&shape.geometry, p.bends) {
        (_, Some(b)) => b,
        (Geometry::Fill { rings, rule }, None) if p.spiral == Some(true) || p.rings.is_some() => {
            contour::usual_bends(rings, *rule)
        }
        _ => contour::Bends::Sharp,
    }
}

/// `at` (design units) as [`crate::params::Params::middle`] keeps it.
pub fn contour_middle_from(shape: &Shape, at: P) -> (f64, f64) {
    let r = |v: f64| (v * 10.0).round() / 100.0;
    (r(at.x - shape.origin.x), r(at.y - shape.origin.y))
}

fn middle_of(rings: &[Polyline], shape: &Shape) -> P {
    let p = &shape.params;
    if let Some((x, y)) = p.middle {
        return shape.origin + P::new(mm(x), mm(y));
    }
    let biggest = |rings: &[Polyline]| {
        rings.iter().max_by(|a, c| boolean::ring_area(a).total_cmp(&boolean::ring_area(c))).cloned()
    };
    let older = p.spiral == Some(true) && p.from.is_none();
    if older && let Some(at) = p.start.and_then(|t| outline_at(&shape.geometry, t)) {
        return at;
    }
    if !older
        && let Geometry::Fill { rings, .. } = &shape.geometry
        && let Some(r) = biggest(rings).filter(|r| r.len() > 2)
    {
        return contour::centroid(&r);
    }
    biggest(rings)
        .map(|r| {
            let n = r.len().max(1) as f64;
            r.iter().fold(P::default(), |acc, q| acc + *q) * (1.0 / n)
        })
        .unwrap_or(geometry_bounds(shape).center())
}

/// What a contour's circles go round, and how far from there the shape goes.
fn circled(rings: &[Polyline], shape: &Shape) -> (P, f64) {
    let b = geometry_bounds(shape);
    let center = middle_of(rings, shape);
    let reach = [
        b.min,
        P::new(b.max.x, b.min.y),
        b.max,
        P::new(b.min.x, b.max.y),
    ]
    .iter()
    .map(|c| c.dist(center))
    .fold(0.0, f64::max);
    (center, reach)
}

/// A contour fill's rows, whichever way they go, and how they're joined.
fn contour_fill(rings: &[Polyline], rule: FillRule, shape: &Shape, opt: &PlanOptions) -> ShapeRuns {
    let p = &shape.params;
    let sp = mm(p.contour_spacing()).max(2.0);
    let len = mm(p.run_len(&opt.fabric));
    let area = Some((rings.to_vec(), rule));
    let spiral = p.spiral == Some(true);
    // Rows no further apart than a hop the planner makes anywhere hide
    // the way from one part to another; between open ones it'd show.
    let open = sp > opt.max_jump_no_trim;
    let mut links = RowLinks {
        rings: if spiral { RingJoin::Sewn } else { p.contour_rings() },
        apart: open || (!spiral && p.contour_rings() == RingJoin::Cut),
        in_order: false,
        lined_up: false,
        begin: None,
        on_edge: p.contour_follow() == Follow::Circle,
        ends_inside: spiral && !p.contour_from_center(),
        starts_under: false,
        round_within: 0.0,
    };
    let join_at = p.join_at.filter(|_| !spiral).and_then(|t| outline_at(&shape.geometry, t));
    if p.contour_follow() == Follow::Circle {
        if spiral {
            let groups = spiral_runs(rings, rule, shape, opt);
            // (Said outright, it begins at that end of it. An older
            // design's begins at whichever is nearer.)
            let from = p.from.and(groups.first()).and_then(|pieces| {
                if p.contour_from_center() {
                    pieces.first()?.pts.first().copied()
                } else {
                    pieces.last()?.pts.last().copied()
                }
            });
            let mut sr = ShapeRuns::new(groups, area);
            sr.links = from.map(|at| RowLinks { begin: Some(at), apart: false, ..links });
            return sr;
        }
        let (center, reach) = circled(rings, shape);
        // (Joined along a line from the middle to there; or to where it's to
        // finish, so that the last of them is reached beside the ones before
        // it, not across them.)
        let end_at = p.end.and_then(|t| outline_at(&shape.geometry, t));
        let toward = join_at.or(end_at).filter(|at| at.dist(center) > 1.0);
        // (From the middle out: with a start point as well, only where the way
        // in from it is hidden under them.)
        let near_middle = |at: P| center + (at - center).norm() * (sp * 0.5);
        links.begin = toward.filter(|_| join_at.is_some() || p.start.is_none()).map(near_middle);
        // (Rows that hide the way go round from wherever it comes. Between
        // others it'd show: only from the ring beside it.)
        links.round_within = if open && join_at.is_none() { sp * 2.5 } else { f64::INFINITY };
        let mut pieces: Vec<Piece> = contour::circles(rings, rule, center, sp, reach)
            .iter()
            .filter(|(line, _)| crate::geom::polyline_length(line) >= opt.min_stitch.max(1.0) * 2.0)
            .map(|(line, whole)| {
                let line = match toward.filter(|_| *whole) {
                    Some(at) => {
                        let on = center + (at - center).norm() * line[0].dist(center);
                        contour::lined_up(std::slice::from_ref(line), sp, on).remove(0)
                    }
                    None => line.clone(),
                };
                let sewn = running(&line, *whole, len, 1);
                if *whole { Piece::ring(sewn) } else { Piece::reversible(sewn) }
            })
            .collect();
        if let Some(inner) = pieces.first().filter(|piece| piece.ring && links.begin.is_some()) {
            links.begin = Some(inner.pts[0]);
        }
        // (The innermost begun on the start point's side, and gone on round
        // to where the others are joined.)
        if let (false, None, Some(_), Some(st)) =
            (open, join_at, toward, p.start.and_then(|t| outline_at(&shape.geometry, t)))
            && let Some(inner) = pieces.first_mut().filter(|piece| piece.ring)
        {
            let join = inner.pts[0];
            let (_, i) = inner.nearest_start(st);
            inner.pts = rotate_ring(&inner.pts, i);
            links.begin = Some(inner.pts[0]);
            links.starts_under = true;
            go_on_round(inner, join);
        }
        let mut sr = ShapeRuns::new(vec![pieces], area);
        // (Arcs that end at the outline go from one to the next along it,
        // as a fill's rows do, unless they're set to be cut.)
        links.apart = false;
        sr.links = Some(links);
        return sr;
    }
    let plain = !spiral && !p.contour_flexible() && p.rings.is_none() && join_at.is_none() && p.bends.is_none();
    // (With an end point, the same rings, but in the order below.)
    if plain && p.end.is_none() {
        let rows = contour_runs(rings, rule, shape, opt);
        if !rows.is_empty() || !p.contour_opens() {
            return ShapeRuns::new(rows, area);
        }
    }
    let bends = if plain { Some(contour::Bends::Sharp) } else { p.bends };
    let parts = contour::parts(rings, rule, sp, p.contour_flexible(), spiral, bends);
    links.in_order = true;
    links.lined_up = join_at.is_some();
    let outward = p.contour_from_center();
    // (The outer end of a spiral is what a point on the outline can say.)
    let outer = if outward { p.end } else { p.start }.and_then(|t| outline_at(&shape.geometry, t));
    let sewn: Vec<Vec<Piece>> = in_parallel(parts, |part| {
        if !spiral {
            let part = match join_at {
                Some(at) => contour::lined_up(&part, sp, at),
                None => part,
            };
            return part.iter().map(|r| Piece::ring(running(r, true, len, 1))).collect();
        }
        if let [ring] = &part[..] {
            return vec![Piece::ring(running(ring, true, len, 1))];
        }
        let mut line = contour::spiral(&part, sp, outer);
        if outward {
            line.reverse();
        }
        vec![Piece::fixed(running(&line, false, len, 1))]
    });
    let pieces = sewn
        .into_iter()
        .enumerate()
        .flat_map(|(k, part)| part.into_iter().map(move |piece| Piece { part: k, ..piece }))
        .collect();
    let mut sr = ShapeRuns::new(vec![pieces], area);
    sr.links = Some(links);
    sr
}

/// A contour's pieces in the order they're sewn, from `here`: a part at a
/// time, the nearest next, its rings outside in and each begun beside where
/// the one before ends. With an `end` to finish at, the part nearest it is
/// last, its rings inside out and the outermost begun nearest the end. If
/// it has to begin at the start point too (`starts`), and that's by the same
/// part, the way in is under its rings; or, where that would show between
/// them (`apart`), only its outermost ring is left for last, and the thread
/// cut to it.
fn in_part_order(pieces: Vec<Piece>, links: RowLinks, here: Option<P>, starts: bool, end: Option<P>) -> Vec<Piece> {
    let RowLinks { lined_up, apart, .. } = links;
    let mut parts: Vec<Vec<Piece>> = Vec::new();
    for piece in pieces {
        match parts.last_mut() {
            Some(part) if part[0].part == piece.part => part.push(piece),
            _ => parts.push(vec![piece]),
        }
    }
    // A ring begun nearest `at`: where that is.
    let begin_by = |piece: &mut Piece, at: P| -> P {
        let (_, i) = piece.nearest_start(at);
        piece.pts = rotate_ring(&piece.pts, i);
        piece.pts[0]
    };
    // Its rings begun one beside the other, near `at`: from the innermost
    // out, since from a ring to the nearest point of the one round it is
    // always the short way between them.
    let line_up = |part: &mut Vec<Piece>, mut at: P| {
        for piece in part.iter_mut().rev().filter(|p| p.ring && !lined_up) {
            at = begin_by(piece, at);
        }
    };
    let finish = |part: &Vec<Piece>, e: P| {
        let q = &part[0];
        if q.ring { q.nearest_start(e).0 } else { part.last().unwrap().pts.last().unwrap().dist(e) }
    };
    let last = end.and_then(|e| {
        let k = (0..parts.len()).min_by(|&a, &b| finish(&parts[a], e).total_cmp(&finish(&parts[b], e)))?;
        let mut part = parts.remove(k);
        if !part[0].ring {
            return Some(part);
        }
        let by_start = here.is_none_or(|h| parts.iter().all(|other| finish(&part, h) <= finish(other, h)));
        if starts && by_start && if part.len() == 1 { parts.is_empty() } else { apart } {
            let mut outer = part.remove(0);
            if part.is_empty() {
                begin_by(&mut outer, here.unwrap_or(e));
                go_on_round(&mut outer, e);
            } else {
                // (Joined along a line that's asked for, the first goes on
                // round to that.)
                if lined_up && part[0].ring {
                    let join = part[0].pts[0];
                    begin_by(&mut part[0], here.unwrap_or(join));
                    go_on_round(&mut part[0], join);
                }
                begin_by(&mut outer, e);
                outer.part = usize::MAX;
                parts.push(part);
            }
            return Some(vec![outer]);
        }
        // (From the outermost in, so that it's the one that's by the end.
        // Joined along a line that's asked for, it goes on round to it.)
        if lined_up {
            go_on_round(&mut part[0], e);
        } else {
            part.iter_mut().fold(e, |at, piece| begin_by(piece, at));
        }
        part.reverse();
        Some(part)
    });
    let mut out: Vec<Piece> = Vec::new();
    let mut at = here;
    while !parts.is_empty() {
        let k = at.map_or(0, |at| {
            (0..parts.len())
                .min_by(|&a, &b| parts[a][0].nearest_start(at).0.total_cmp(&parts[b][0].nearest_start(at).0))
                .unwrap()
        });
        let mut part = parts.remove(k);
        let from = at.unwrap_or(part[0].pts[0]);
        line_up(&mut part, from);
        at = part.last().and_then(|p| p.pts.last().copied()).or(at);
        out.extend(part);
    }
    out.extend(last.into_iter().flatten());
    out
}

/// Ring `piece`, once round, gone on along itself to its point nearest
/// `to`, the shorter way. (Still a ring to what joins it to the one before.)
fn go_on_round(piece: &mut Piece, to: P) {
    let (_, i) = piece.nearest_start(to);
    let on: Polyline = piece.pts[..=i].to_vec();
    let back: Polyline = piece.pts[i..].iter().rev().copied().collect();
    let on = if crate::geom::polyline_length(&on) <= crate::geom::polyline_length(&back) { on } else { back };
    piece.pts.extend(on.into_iter().skip(1));
}

/// One spiral out from the shape's center (its start point, if set), the
/// turns `spacing` apart, clipped to the shape: Ink/Stitch's circular
/// fill. Each turn is cut where it meets the outline, so a part narrower
/// than a stitch is long is sewn across from edge to edge; the planner
/// joins the pieces.
fn spiral_runs(
    rings: &[Polyline],
    rule: FillRule,
    shape: &Shape,
    opt: &PlanOptions,
) -> Vec<Vec<Piece>> {
    let p = &shape.params;
    let sp = mm(p.contour_spacing()).max(2.0);
    let len = mm(p.run_len(&opt.fabric)).max(5.0);
    let (center, reach) = circled(rings, shape);
    let reach = reach + sp;
    // Archimedean spiral, its points as close as keeps it round (0.05 mm
    // off a true curve): the needle's own are placed along what's left of
    // it inside the shape.
    let mut inside = Vec::new();
    spiral_arcs(center, geometry_bounds(shape), reach, sp, len, |pts| {
        inside.extend(crate::stitch::patterns::cut_at_outline(pts, rings, rule));
    });
    // (Where a turn only grazes the outline, the crumb of it inside is
    // left: it's shorter than a stitch.)
    let pieces: Vec<Piece> = inside
        .iter()
        .filter(|piece| crate::geom::polyline_length(piece) >= opt.min_stitch.max(1.0))
        .map(|piece| Piece::reversible(running(piece, false, len, 1)))
        .collect();
    if pieces.is_empty() {
        return Vec::new();
    }
    vec![pieces]
}

/// Emit only arcs that could cross the shape. At a distant custom
/// center the work should depend on the shape's size, not the vast
/// empty disk between it and the center.
fn spiral_arcs(center: P, b: Bounds, reach: f64, sp: f64, len: f64, mut emit: impl FnMut(&[P])) {
    use std::f64::consts::{FRAC_PI_6, TAU};
    let mut pts = Vec::new();
    let mut arc = |mut theta: f64, end: f64| {
        pts.clear();
        loop {
            let r = theta * sp / TAU;
            pts.push(center + P::new(r * theta.cos(), r * theta.sin()));
            if theta > end {
                break;
            }
            let r = r.max(1.0);
            let step = (len / r).min((8.0 * 0.5 / r).sqrt()).min(FRAC_PI_6);
            if theta + step <= theta {
                break;
            }
            theta += step;
        }
        emit(&pts);
    };
    let delta = b.center() - center;
    let d = center.dist(b.center());
    // A disk around the bounds, padded by one chord at each end.
    let radius = b.min.dist(b.max) * 0.5 + len;
    if d <= 2.0 * radius {
        arc(0.0, reach * TAU / sp);
        return;
    }
    let angle = delta.y.atan2(delta.x);
    let half = (radius / d).asin();
    // Keep the spiral's phase. Clip each arc separately so there's no
    // straight stitch back across the shape between successive turns.
    let first = (((d - radius) / sp) - (angle + half) / TAU).ceil() as i64;
    let last = (reach / sp - (angle - half) / TAU).floor() as i64;
    for turn in first..=last {
        let mid = turn as f64 * TAU + angle;
        arc((mid - half).max(0.0), mid + half);
    }
}

/// Blanket (E-stitch): a running line with prongs of `width` every `spacing`,
/// on the `side` (+1 left of travel, -1 right). The line keeps its corners
/// (each stretch between two is spaced out on its own, so the line goes
/// through every corner rather than across it), and a corner's prong
/// points between its two sides.
pub fn blanket(line: &[P], closed: bool, spacing: f64, width: f64, side: f64) -> Polyline {
    pronged(line, closed, spacing, width, side, false)
}

/// V stitch (PE-Design's): [`blanket`]'s running line, with a V into the
/// `side` every `spacing` in place of each straight prong: the line steps
/// off to the V's point, `width` in, and back to the line a little further
/// on.
pub fn v_stitch(line: &[P], closed: bool, spacing: f64, width: f64, side: f64) -> Polyline {
    pronged(line, closed, spacing, width, side, true)
}

fn pronged(line: &[P], closed: bool, spacing: f64, width: f64, side: f64, v: bool) -> Polyline {
    let mut base: Polyline = Vec::with_capacity(line.len() + 1);
    for &q in line {
        if base.last().is_none_or(|l: &P| l.dist(q) > 1e-6) {
            base.push(q);
        }
    }
    if closed && base.len() > 2 && base[0].dist(base[base.len() - 1]) > 1e-6 {
        base.push(base[0]);
    }
    if base.len() < 2 {
        return Vec::new();
    }
    // A turn sharper than this is a corner (a curve's points turn far less).
    let corner = |a: P, b: P, c: P| (b - a).norm().dot((c - b).norm()) < 0.82;
    let n = base.len();
    // (Not one closer than half a prong's spacing to the corner before
    // it or to the line's end: a tight little curve turns that sharply at
    // every point, and would get a prong at each.)
    let mut along = vec![0.0; n];
    for k in 1..n {
        along[k] = along[k - 1] + base[k - 1].dist(base[k]);
    }
    let apart = spacing * 0.5;
    let mut cuts: Vec<usize> = Vec::new();
    let mut last = 0.0;
    for k in 1..n - 1 {
        if corner(base[k - 1], base[k], base[k + 1])
            && along[k] - last >= apart
            && along[n - 1] - along[k] >= apart
        {
            cuts.push(k);
            last = along[k];
        }
    }
    // (A closed line's first point is a corner too if the line turns there.)
    let wraps = closed && n > 3 && corner(base[n - 2], base[0], base[1]);
    cuts.insert(0, 0);
    cuts.push(n - 1);
    let stretches: Vec<Vec<(P, P)>> = cuts
        .windows(2)
        .map(|w| crate::geom::sample_by_arclength(&base[w[0]..=w[1]], spacing))
        .filter(|s| s.len() >= 2)
        .collect();
    // (A V's two feet: on the line, either side of where a prong would be.)
    let foot = (width * 0.35).min(spacing * 0.3);
    // (`into` and `from` are the line's way in to `q` and on from it, so
    // at a corner each foot stays on its own side of the corner.)
    let prong = |out: &mut Polyline, q: P, dir: P, into: P, from: P| {
        if v {
            out.push(q - into * foot);
            out.push(q + dir * (width * side));
            out.push(q + from * foot);
        } else {
            out.push(q);
            out.push(q + dir * (width * side));
            out.push(q);
        }
    };
    // The prong at a corner: between the two sides' (or the one before
    // the corner's, where the line doubles back on itself).
    let between = |before: P, after: P| {
        let d = before.perp() + after.perp();
        if d.len() > 1e-6 {
            d.norm()
        } else {
            before.perp()
        }
    };
    let mut out = Vec::new();
    for (j, st) in stretches.iter().enumerate() {
        let last = st.len() - 1;
        for (k, (q, t)) in st.iter().enumerate() {
            if k == 0 {
                // A stretch begins where the one before ended, with that
                // corner's prong: only the line's first point is new.
                if j == 0 {
                    match stretches.last().filter(|_| wraps) {
                        Some(prev) => {
                            let before = prev[prev.len() - 1].1;
                            prong(&mut out, *q, between(before, *t), before, *t)
                        }
                        None => prong(&mut out, *q, t.perp(), *t, *t),
                    }
                }
            } else if k < last {
                prong(&mut out, *q, t.perp(), *t, *t);
            } else if let Some(next) = stretches.get(j + 1) {
                prong(&mut out, *q, between(*t, next[0].1), *t, next[0].1);
            } else if closed {
                // Back at the start, whose prong is sewn already.
                out.push(*q);
            } else {
                prong(&mut out, *q, t.perp(), *t, *t);
            }
        }
    }
    out
}

/// Which side of closed line `r` (one of `rings`) a blanket's prongs go on
/// to point into the shape the rings enclose (see [`blanket`]).
fn prongs_inward(rings: &[Polyline], rule: FillRule, r: &[P]) -> f64 {
    let probe = crate::geom::sample_by_arclength(r, 20.0);
    probe
        .get(probe.len() / 2)
        .map(|(q, t)| {
            if crate::geom::point_inside(rings, rule, *q + t.perp() * 3.0) {
                1.0
            } else {
                -1.0
            }
        })
        .unwrap_or(1.0)
}

/// A blanket stitch along open line `line`, prongs to its `side`, that
/// finishes at the point of it nearest `to`: sewn whole, to the end that's
/// nearer there, and then back along the line, in stitches of the line's
/// own. Straight to `to` from the end of a line that bends, it would show.
/// With a start point, `from`, it begins at the end by that instead, unless
/// that's little nearer and it'd go back over much more of the line.
fn blanket_to(line: &Polyline, spacing: f64, width: f64, side: f64, from: Option<P>, to: P) -> Polyline {
    let long = crate::geom::polyline_length(line);
    let along = |p: P| nearest_along(line, p).1;
    // (How far `from` is from the end it begins at counts twice over how
    // far it goes back.)
    let begun = from.map_or([0.0; 2], |p| [2.0 * along(p), 2.0 * (long - along(p))]);
    let turned = begun[1] + along(to) < begun[0] + long - along(to);
    let mut line = line.clone();
    if turned {
        line.reverse();
    }
    let mut out = blanket(&line, false, spacing, width, if turned { -side } else { side });
    // (From its end, as far as `to`.)
    let (_, mut back) = split_line(&line, if turned { long - along(to) } else { along(to) }, 0.0);
    back.reverse();
    if crate::geom::polyline_length(&back) > 1e-6 {
        out.extend(running(&back, false, spacing.min(mm(2.5)), 1).into_iter().skip(1));
    }
    out
}

fn blanket_pieces(shape: &Shape, geometry: &Geometry) -> Vec<Piece> {
    let p = &shape.params;
    let sp = mm(p.spacing_set().unwrap_or(defaults::BLANKET_SPACING));
    let w = mm(p.width.unwrap_or(defaults::BLANKET_WIDTH));
    let point = |t: Option<f64>| t.and_then(|t| outline_at(&shape.geometry, t));
    let (start, end) = (point(p.start), point(p.end));
    match geometry {
        Geometry::Fill { rings, rule } => {
            let closed: Vec<&Polyline> = rings.iter().filter(|r| r.len() >= 3).collect();
            // (Round the ring its end point is on from there and back.)
            let begun = match end {
                Some(e) => begun_at(&closed, e, sp / 2.0),
                None => closed.into_iter().cloned().collect(),
            };
            begun
                .iter()
                .map(|r| {
                    // Prongs point into the shape.
                    Piece::fixed(blanket(r, true, sp, w, prongs_inward(rings, *rule, r)))
                })
                .collect()
        }
        Geometry::Stroke { lines, .. } => {
            // A shape's outline: prongs into the shape too, whichever way
            // its path was drawn (a hole's count as outside: where one
            // part of the path is inside another). A line's are on its left.
            let rings: Vec<Polyline> = if shape.outline {
                lines
                    .iter()
                    .filter(|(l, c)| *c && l.len() >= 3)
                    .map(|(l, _)| l.clone())
                    .collect()
            } else {
                Vec::new()
            };
            // (The line its end point is on.)
            let ender = end.and_then(|e| Some((nearest_line(lines, e)?, e)));
            lines
                .iter()
                .enumerate()
                .map(|(k, (l, c))| {
                    let side = if shape.outline && *c && l.len() >= 3 {
                        prongs_inward(&rings, FillRule::EvenOdd, l)
                    } else {
                        1.0
                    };
                    let line = match ender.filter(|&(last, _)| last == k) {
                        Some((_, e)) if *c && l.len() >= 3 => blanket(&begun_at(&[l], e, sp / 2.0)[0], true, sp, w, side),
                        Some((_, e)) if !*c => blanket_to(l, sp, w, side, start, e),
                        _ => blanket(l, *c, sp, w, side),
                    };
                    Piece::fixed(line)
                })
                .collect()
        }
    }
}

/// Couching (see [`crate::stitch::couching`]): each of the shape's lines
/// (a filled shape's, its outline, or with `border=0` the rows that
/// fill it) a group of its own, sewn the way it was
/// drawn, as its triangles point that way. The machine stops before each:
/// the yarn is threaded through the foot and laid at the line's start.
///
/// The line its end point is on comes last: a closed one round from there,
/// and an open one toward the end nearer it. It goes no further: yarn lies
/// wherever the needle goes, and going back over it catches on the foot.
/// (Rows that fill a shape have an order and an end of their own.)
fn couching_runs(shape: &Shape, geometry: &Geometry, notes: &mut Vec<String>) -> ShapeRuns {
    let p = &shape.params;
    let pitch = mm(p.couching_spacing());
    let w = mm(p.couching_width());
    let rows = matches!(geometry, Geometry::Fill { .. }) && p.couching_fills();
    let mut lines: Vec<(Polyline, bool)> = match geometry {
        // Filled: rows of yarn round and round inward, a triangle's width
        // apart, so the triangles of one row meet the next's.
        Geometry::Fill { rings, rule } if p.couching_fills() => {
            let gap = w.max(mm(1.0));
            let rows = match fill_line(shape) {
                // (Zigzag rows that follow a line laid across, as a fill's.)
                Some(line) => crate::stitch::couching::fill_lines_along(rings, *rule, gap, &p.couching_order(), &line),
                None => crate::stitch::couching::fill_lines_in(rings, *rule, gap, &p.couching_order()),
            };
            let narrow = match p.couching_order().sequence {
                crate::stitch::couching::Sequence::Spiral => {
                    crate::stitch::couching::narrow_parts(rings, *rule, gap)
                }
                crate::stitch::couching::Sequence::Zigzag => {
                    crate::stitch::couching::narrow_parts_of_rows(rings, *rule, gap, &rows)
                }
            };
            let mut lines: Vec<(Polyline, bool)> = rows.into_iter().map(|l| (l, false)).collect();
            for (part, alone) in narrow {
                // (An end of a wider part that a row came short of is
                // only worth a line of its own if it's an arm.)
                let least = if alone { w } else { 3.0 * w };
                let found = narrow_lines(part, least);
                if found.is_empty() && alone {
                    notes.push(say!(COUCHING_SMALL));
                }
                lines.extend(found);
            }
            notes.dedup();
            lines
        }
        Geometry::Fill { rings, .. } => rings.iter().filter(|r| r.len() >= 3).map(|r| (r.clone(), true)).collect(),
        Geometry::Stroke { lines, .. } => lines.iter().map(|(l, c)| (l.clone(), *c)).collect(),
    };
    if !rows
        && let Some(e) = end_point(shape)
        && let Some(last) = nearest_line(&lines, e)
    {
        let (mut line, closed) = lines.remove(last);
        if closed && line.len() >= 3 {
            line = begun_at(&[&line], e, 1.0).remove(0);
        } else if nearest_along(&line, e).1 < crate::geom::polyline_length(&line) / 2.0 {
            line.reverse();
        }
        lines.push((line, closed));
    }
    let groups: Vec<Vec<Piece>> = lines
        .into_iter()
        .map(|(l, c)| crate::stitch::couching::couching(&l, c, pitch, w))
        .filter(|s| s.len() >= 2)
        .map(|s| vec![Piece::fixed(s)])
        .collect();
    let mut sr = ShapeRuns::new(groups, None);
    sr.stops = (0..sr.groups.len()).collect();
    sr
}

/// The lines down the middle of a part too narrow for rows of yarn beside
/// each other, one for each of its strokes (as a satin's columns are
/// found), none shorter than `least`.
fn narrow_lines(part: Vec<Polyline>, least: f64) -> Vec<(Polyline, bool)> {
    component_columns(part, Strokes::of(&Params::default()))
        .into_iter()
        .filter_map(|column| match column {
            Ok((rails, _)) => {
                let middle = satin::pairs(&rails, 2.0).into_iter().map(|(a, b)| a.lerp(b, 0.5)).collect();
                Some((middle, rails.closed))
            }
            Err((comp, _)) => Some((crate::stitch::turning::middle_line(&comp)?, false)),
        })
        .filter(|(line, _): &(Polyline, bool)| crate::geom::polyline_length(line) >= least)
        .collect()
}

/// `line`, back to its first point if it's `closed`.
fn closed_up(line: &Polyline, closed: bool) -> Polyline {
    let mut line = line.clone();
    if closed && line.first() != line.last() {
        line.extend(line.first().copied());
    }
    line
}

/// Closed `line`, begun at its point nearest `from`: along itself to its
/// point nearest `to`, by the fewest of its stitches, and from there all
/// round and back.
fn round_from_to(line: &Polyline, from: P, to: P) -> Polyline {
    use std::collections::{HashMap, VecDeque};
    let key = |p: P| ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64);
    let nearest = |p: P| (0..line.len()).min_by(|&a, &b| line[a].dist(p).total_cmp(&line[b].dist(p))).unwrap_or(0);
    let (from, to) = (nearest(from), nearest(to));
    // Which of its points are a stitch apart, and which each is come to
    // from, out from `to`: so back from `from` is the way there.
    let mut beside: HashMap<_, Vec<P>> = HashMap::new();
    for w in line.windows(2) {
        beside.entry(key(w[0])).or_default().push(w[1]);
        beside.entry(key(w[1])).or_default().push(w[0]);
    }
    let mut onward = HashMap::from([(key(line[to]), line[to])]);
    let mut reached = VecDeque::from([line[to]]);
    while let Some(here) = reached.pop_front().filter(|_| !onward.contains_key(&key(line[from]))) {
        for &p in &beside[&key(here)] {
            onward.entry(key(p)).or_insert_with(|| {
                reached.push_back(p);
                here
            });
        }
    }
    let mut out = vec![line[from]];
    while let Some(&next) = out.last().and_then(|p| onward.get(&key(*p)))
        && key(next) != key(*out.last().unwrap())
    {
        out.push(next);
    }
    out.extend(rotate_ring(line, to).into_iter().skip(1));
    out
}

/// Closed lines, for stitching that goes once round each and finishes where
/// it began: the one nearest `at` begun there, the others as they are. At
/// a point of the line's own if there's one within `keep` of it: a corner
/// that near would be too close to the line's end to be sewn as one.
fn begun_at(rings: &[&Polyline], at: P, keep: f64) -> Vec<Polyline> {
    let mut out: Vec<Polyline> = rings.iter().map(|r| r.to_vec()).collect();
    let Some((i, along)) = rings
        .iter()
        .map(|r| nearest_along(&closed_up(r, true), at))
        .enumerate()
        .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
        .map(|(i, (_, along))| (i, along))
    else {
        return out;
    };
    let mut ring = closed_up(&out[i], true);
    // (The side it's on, from its point `k`: `t` of the way along.)
    let (mut k, mut left) = (0, along);
    while k + 2 < ring.len() && left > ring[k].dist(ring[k + 1]) {
        left -= ring[k].dist(ring[k + 1]);
        k += 1;
    }
    let long = ring[k].dist(ring[k + 1]);
    ring.pop();
    let n = ring.len();
    if left.min(long - left) <= keep {
        ring.rotate_left(if left <= long - left { k } else { (k + 1) % n });
    } else {
        let begin = ring[k].lerp(ring[(k + 1) % n], left / long);
        ring.rotate_left((k + 1) % n);
        ring.insert(0, begin);
    }
    out[i] = ring;
    out
}

/// Appliqué: placement line, stop, tack-down, stop, cover; or placement
/// line, stop, cover, where there's no tack-down.
fn applique_runs(
    rings: &[Polyline],
    rule: FillRule,
    shape: &Shape,
    opt: &PlanOptions,
) -> ShapeRuns {
    use crate::params::{AppliqueCover, AppliqueStep, AppliqueTack};
    let p = &shape.params;
    let f = &opt.fabric;
    let closed: Vec<&Polyline> = rings.iter().filter(|r| r.len() >= 3).collect();
    // (Sewn twice, there and back, it shows up better on the fabric.)
    let passes = if p.applique_place_twice == Some(true) { 2 } else { 1 };
    let placement: Vec<Piece> = closed
        .iter()
        .map(|r| Piece::ring(running(r, true, mm(2.5), passes)))
        .collect();
    // The outline sewn on the appliqué fabric, to cut the piece out on:
    // the placement line's own shape, so the piece fits it.
    let material: Option<Vec<Piece>> = (p.applique_material == Some(true)).then(|| {
        closed
            .iter()
            .map(|r| Piece::ring(running(r, true, mm(2.5), 1)))
            .collect()
    });
    // With an end point, the tack-down and the cover go round the ring it's
    // on from there and back to it. (Each is begun afresh after a stop, so
    // it can begin anywhere. Begun at the outline's first point, it would
    // go on from there to the end point straight across the piece.)
    let end = p.end.and_then(|t| outline_at(&shape.geometry, t));
    let begun = |keep: f64| -> Vec<Polyline> {
        match end {
            Some(e) => begun_at(&closed, e, keep),
            None => closed.iter().map(|r| r.to_vec()).collect(),
        }
    };
    // A line of prongs on each ring's edge, pointing into the piece.
    let prongs = |v: bool, spacing: f64, width: f64| -> Vec<Piece> {
        begun(mm(spacing) / 2.0)
            .iter()
            .map(|r| {
                let side = prongs_inward(rings, rule, r);
                let line = if v {
                    v_stitch(r, true, mm(spacing), mm(width), side)
                } else {
                    blanket(r, true, mm(spacing), mm(width), side)
                };
                Piece::fixed(line)
            })
            .collect()
    };
    let tack: Option<Vec<Piece>> = p.applique_tack().map(|tack| match tack {
        AppliqueTack::Zigzag | AppliqueTack::Off => {
            let tack_params = SatinParams {
                spacing: 25.0,
                pull: 0.0,
                underlay: 0,
                underlay_inset: satin::UNDERLAY_INSET,
                underlay_spacing: satin::ZIGZAG_UNDERLAY_SPACING,
                run_len: 25.0,
                short_stitches: false,
                split: None,
                split_random: 0.0,
                edges: [0.; 2],
                style: Default::default(),
                lean: 0.0,
                even: false,
                rows: None,
            };
            begun(1.0)
                .iter()
                .map(|r| {
                    Piece::fixed(satin::column(
                        &satin::rails_from_centerline(r, true, mm(defaults::APPLIQUE_TACK_WIDTH)),
                        &tack_params,
                    ))
                })
                .collect()
        }
        AppliqueTack::E => prongs(
            false,
            defaults::APPLIQUE_TACK_E_SPACING,
            defaults::APPLIQUE_TACK_PRONG,
        ),
        AppliqueTack::V => prongs(
            true,
            defaults::APPLIQUE_TACK_V_SPACING,
            defaults::APPLIQUE_TACK_PRONG,
        ),
        // (A little inside the cut edge, so it catches the piece even if
        // it has shifted. A ring too small to have an inside keeps to its
        // edge.)
        AppliqueTack::Run => {
            let owned: Vec<Polyline> = closed.iter().map(|r| r.to_vec()).collect();
            let inset =
                crate::boolean::offset(&owned, rule, -mm(defaults::APPLIQUE_TACK_RUN_INSET));
            let lines = if inset.is_empty() { owned } else { inset };
            lines
                .iter()
                .filter(|r| r.len() >= 3)
                .map(|r| Piece::ring(running(r, true, mm(2.5), 1)))
                .collect()
        }
    });
    let cover: Vec<Piece> = match p.applique_cover() {
        AppliqueCover::Satin => {
            let w = mm(p.width.unwrap_or(defaults::APPLIQUE_WIDTH));
            let cover_params = SatinParams {
                spacing: mm(p.satin_spacing_for(f, w / 10.0)),
                pull: mm(p.satin_pull(f)),
                underlay: if p.underlay_on() { underlay::CENTER } else { 0 },
                underlay_inset: satin::UNDERLAY_INSET,
                underlay_spacing: satin::ZIGZAG_UNDERLAY_SPACING,
                run_len: mm(2.5),
                short_stitches: p.short_stitches_on(),
                split: p.satin_split().map(mm),
                split_random: p.satin_split_random(),
                edges: [0.; 2],
                style: Default::default(),
                lean: 0.0,
                even: p.satin_even(),
                rows: None,
            };
            // (The cover may be moved a little off the edge, inside or out; the
            // placement line and the tack-down stay on it, where the fabric is
            // cut, and the cover's underlay goes with the cover.)
            let at = p.applique_position_pct() / 100.0;
            let begun = begun(1.0);
            let begun: Vec<&Polyline> = begun.iter().collect();
            begun
                .iter()
                .map(|r| {
                    Piece::fixed(satin::column(
                        &satin::rails_from_centerline_at(r, true, w, ring_position(&begun, r, at)),
                        &cover_params,
                    ))
                })
                .collect()
        }
        // (On the cut edge, the prongs into the piece: they hold it down
        // themselves, so there's no tack-down before them.)
        cover @ (AppliqueCover::E | AppliqueCover::V) => {
            let (width, spacing) = p.applique_prongs();
            prongs(cover == AppliqueCover::V, spacing, width)
        }
    };
    // (One step alone, once the appliqué is broken apart: its stops are
    // its objects' own. A tack-down that isn't sewn sews nothing.)
    if let Some(step) = p.step {
        let group = match step {
            AppliqueStep::Material => material.unwrap_or_default(),
            AppliqueStep::Placement => placement,
            AppliqueStep::TackDown => tack.unwrap_or_default(),
            AppliqueStep::Cover => cover,
        };
        return ShapeRuns::new(vec![group], None);
    }
    // A stop before each step after the first: to take the cut-out
    // piece's outline off (with the appliqué material step), to lay the
    // piece on, and (with a tack-down) to trim it.
    let mut groups: Vec<Vec<Piece>> = material.into_iter().collect();
    groups.push(placement);
    groups.extend(tack);
    groups.push(cover);
    ShapeRuns {
        stops: (1..groups.len()).collect(),
        groups,
        area: None,
        colors: Vec::new(),
        islands: Vec::new(),
        tops: Vec::new(),
        links: None,
    }
}

/// The decorative fills (see `stitch::patterns`): each a group of pieces
/// the planner joins, plus a tartan's per-colour groups.
fn pattern_runs(
    rings: &[Polyline],
    rule: FillRule,
    shape: &Shape,
    kind: Kind,
    opt: &PlanOptions,
) -> ShapeRuns {
    use crate::stitch::patterns;
    let p = &shape.params;
    let f = &opt.fabric;
    let len = mm(p.run_len(f));
    let area = Some((rings.to_vec(), rule));
    // With a start or an end point, lines that come back to where they
    // began are begun there, so nothing's sewn across the fill to it; with
    // both, the line they're on goes from the one to the other.
    let point = |t: Option<f64>| t.and_then(|t| outline_at(&shape.geometry, t));
    let (start, end) = (point(p.start), point(p.end));
    let pieces = |lines: Vec<Polyline>| -> Vec<Piece> {
        if start.is_none() && end.is_none() {
            return lines.into_iter().map(Piece::reversible).collect();
        }
        let whole: Vec<(Polyline, bool)> = lines.into_iter().map(|l| (l, false)).collect();
        let on = |p: Option<P>| p.and_then(|p| nearest_line(&whole, p));
        let through = on(start).filter(|k| on(end) == Some(*k));
        whole
            .iter()
            .enumerate()
            .map(|(k, (line, _))| match (start, end) {
                _ if line.len() < 4 || line.first() != line.last() => Piece::reversible(line.clone()),
                (Some(a), Some(b)) if through == Some(k) => Piece::fixed(round_from_to(line, a, b)),
                _ => Piece::ring(line.clone()),
            })
            .collect()
    };
    match kind {
        Kind::Meander => {
            let seed = shape.uid as u64 + 1;
            let spacing = mm(p.meander_spacing()).max(10.0);
            let lines = patterns::meander(rings, rule, spacing, len, seed);
            ShapeRuns::new(vec![pieces(lines)], area)
        }
        Kind::Cross => {
            let cell = mm(p.cross_cell()).max(10.0);
            let rows = if start.is_some() || end.is_some() {
                patterns::cross_loops(rings, rule, cell)
            } else {
                patterns::cross_stitch(rings, rule, cell)
            };
            ShapeRuns::new(vec![pieces(rows)], area)
        }
        Kind::Tartan => {
            let sett: Vec<patterns::Stripe> = p
                .tartan_sett(shape.color)
                .into_iter()
                .map(|(color, w)| patterns::Stripe {
                    color,
                    width: mm(w),
                })
                .collect();
            let per = patterns::tartan(
                rings,
                rule,
                &sett,
                mm(p.fill_spacing(f)),
                mm(p.fill_len(f)),
                p.fill_angle().to_radians(),
                opt.min_stitch,
            );
            let mut sr = ShapeRuns::new(Vec::new(), area);
            for (gi, (color, rows)) in per.into_iter().enumerate() {
                sr.groups
                    .push(rows.into_iter().map(Piece::reversible).collect());
                sr.colors.push((gi, color));
            }
            sr
        }
        _ => ShapeRuns::new(Vec::new(), None),
    }
}

fn manual_pieces(geometry: &Geometry) -> Vec<Vec<Piece>> {
    let closed_loop = |l: &Polyline| {
        let mut v = l.clone();
        if v.len() >= 2 {
            v.push(v[0]);
        }
        v
    };
    // One group per path: manual stitching keeps its order exactly.
    match geometry {
        Geometry::Fill { rings, .. } => rings
            .iter()
            .map(|r| vec![Piece::fixed(closed_loop(r))])
            .collect(),
        Geometry::Stroke { lines, .. } => lines
            .iter()
            .map(|(l, c)| vec![Piece::fixed(if *c { closed_loop(l) } else { l.clone() })])
            .collect(),
    }
}

thread_local! {
    /// How many [`caught`] calls this thread is inside.
    static CATCHING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Run `f`, catching a panic in it (an internal error on some odd
/// geometry) so the caller can carry on without that piece. While it runs,
/// [`catching`] is true on this thread: a panic hook can tell a failure
/// that's being handled from one that ends the program.
pub fn caught<R>(f: impl FnOnce() -> R) -> std::thread::Result<R> {
    CATCHING.with(|c| c.set(c.get() + 1));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    CATCHING.with(|c| c.set(c.get().saturating_sub(1)));
    r
}

/// Whether a panic on this thread now would be caught by [`caught`].
pub fn catching() -> bool {
    CATCHING.with(|c| c.get() > 0)
}

/// [`shape_runs`], but an object whose stitching hits an internal error
/// (a panic in the fill, satin or boolean code on some odd outline) is
/// left out with a note, rather than taking the whole plan (and the app,
/// and the recovered document on the next launch) down with it.
fn shape_runs_guarded(
    shape: &Shape,
    geometry: &Geometry,
    opt: &PlanOptions,
    notes: &mut Vec<String>,
    satin_info: Option<(u64, Option<std::sync::Arc<KeptSatin>>)>,
) -> (ShapeRuns, Option<(u64, std::sync::Arc<KeptSatin>)>) {
    let mut tried = Vec::new();
    let mut computed_satin: Option<(u64, std::sync::Arc<KeptSatin>)> = None;
    let r = caught(|| {
        let satin_arc = match &satin_info {
            Some((_, Some(ks))) => Some(ks.clone()),
            Some((skey, None)) => {
                let ks = std::sync::Arc::new(KeptSatin::new(shape));
                computed_satin = Some((*skey, ks.clone()));
                Some(ks)
            }
            None => None,
        };
        shape_runs(shape, geometry, opt, &mut tried, satin_arc.as_deref())
    });
    match r {
        Ok(mut sr) => {
            notes.append(&mut tried);
            // A piece without stitches (a subpath without length) has no
            // start or end to route to. The groups stay: stops count them.
            for g in &mut sr.groups {
                g.retain(|p| !p.pts.is_empty());
            }
            if sr.area.is_some() && shape.params.kind.unwrap_or(Kind::Fill) == Kind::Fill {
                sr.find_islands(geometry);
            }
            (sr, computed_satin)
        }
        Err(e) => {
            let what = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown error".into());
            notes.push(say!(NOT_SEWN, error = what));
            (ShapeRuns::new(Vec::new(), None), None)
        }
    }
}

/// How near a single-line font's strokes must come to be one (units:
/// 0.5 mm, a gap a stitch hides): where one ends on another, or they
/// cross.
const SINGLE_LINE_MEET: f64 = 5.0;

fn shape_runs(
    shape: &Shape,
    geometry: &Geometry,
    opt: &PlanOptions,
    notes: &mut Vec<String>,
    kept_satin: Option<&KeptSatin>,
) -> ShapeRuns {
    let p = &shape.params;
    let f = &opt.fabric;
    let kind = p.kind.unwrap_or(Kind::Fill);
    // Stitches edited by hand are sewn as they are, in their order: its
    // outline and settings have no say until they're made from them again.
    // (With the stops they were kept with: an appliqué's steps.)
    if let Some(edited) = shape.stitches.as_ref().filter(|_| kind != Kind::Skip) {
        let mut sr = ShapeRuns::new(
            edited
                .placed(shape.origin)
                .into_iter()
                .map(|run| vec![Piece::fixed(run)])
                .collect(),
            None,
        );
        sr.stops = (0..sr.groups.len())
            .filter(|&k| edited.stops().get(k) == Some(&true))
            .collect();
        return sr;
    }
    match (geometry, kind) {
        (_, Kind::Skip) => ShapeRuns::new(Vec::new(), None),
        (_, Kind::Manual) => ShapeRuns::new(manual_pieces(geometry), None),
        (_, Kind::Blanket) => ShapeRuns::new(vec![blanket_pieces(shape, geometry)], None),
        (_, Kind::Couching) => couching_runs(shape, geometry, notes),
        (Geometry::Fill { rings, rule }, Kind::Fill) => {
            if let Some(m) = shape_motif(p) {
                if !m.fits(rings, shape.origin, Some((p.fill_angle().to_radians(), mm(p.fill_spacing(f))))) {
                    notes.push(say!(MOTIF_LIMIT));
                }
                notes.extend(crate::stitch::motif::problems(
                    &m,
                    true,
                    p.fill_angle().to_radians(),
                ));
            }
            fill_runs(rings, *rule, shape, opt, end_point(shape))
        }
        (Geometry::Fill { rings, rule }, Kind::Motif) => {
            let Some(m) = shape_motif(p) else {
                // (Filled as usual: an artwork's group called "motif" is
                // read as asking for one, and should still sew.)
                notes.push(say!(NO_MOTIF));
                return fill_runs(rings, *rule, shape, opt, end_point(shape));
            };
            if !m.fits(rings, shape.origin, None) {
                notes.push(say!(MOTIF_LIMIT));
                return ShapeRuns::new(Vec::new(), None);
            }
            notes.extend(crate::stitch::motif::problems(&m, false, 0.0));
            let rows = crate::stitch::motif::motif_fill(
                rings,
                *rule,
                &m,
                shape.origin,
                mm(p.run_len(f)),
                mm(1.0),
            );
            ShapeRuns::new(
                vec![rows.into_iter().map(Piece::reversible).collect()],
                Some((rings.clone(), *rule)),
            )
        }
        (Geometry::Fill { rings, rule }, Kind::Photo) => {
            let Some(source) = &shape.photo else {
                // (A frame whose picture is missing: shared without its
                // images, say. Filled meanwhile. Artwork only called
                // "photo" never gets here: a document gives it no kind.)
                notes.push(say!(NO_PICTURE));
                return fill_runs(rings, *rule, shape, opt, end_point(shape));
            };
            // Its rows, sewn anew over its frame as that is now: each
            // line of them in its order, as manual stitches are.
            let o = crate::photo::FlashOptions::of(p);
            match crate::photo::picture(source).and_then(|pic| crate::photo::sew_frame(&pic, rings, *rule, &o)) {
                Ok(lines) => {
                    let mut sr = ShapeRuns::new(
                        lines.into_iter().map(|l| vec![Piece::fixed(l)]).collect(),
                        None,
                    );
                    sr.tops = (0..sr.groups.len()).collect();
                    sr
                }
                Err(why) => {
                    notes.push(say!(PHOTO, why = why));
                    ShapeRuns::new(Vec::new(), None)
                }
            }
        }
        (Geometry::Fill { rings, rule }, Kind::Contour) => contour_fill(rings, *rule, shape, opt),
        (Geometry::Fill { rings, rule }, Kind::Ripple) => {
            let mut contour = shape.clone();
            contour.params = contour.params.ripple_as_contour();
            contour_fill(rings, *rule, &contour, opt)
        }
        (Geometry::Stroke { lines, .. }, Kind::Ripple) => {
            let len = mm(p.run_len(f));
            let pieces = match crate::stitch::patterns::between_rails(
                lines, p.satin_rails(), p.ripple_count(), len, p.ripple_reverse == Some(true),
            ) {
                Some(pts) => vec![Piece::fixed(pts)],
                None => lines.iter().map(|(l, c)| Piece::reversible(running(l, *c, len, 1))).collect(),
            };
            ShapeRuns::new(vec![pieces], None)
        }
        (Geometry::Fill { rings, rule }, Kind::Applique) => applique_runs(rings, *rule, shape, opt),
        (
            Geometry::Fill { rings, rule },
            Kind::Meander | Kind::Cross | Kind::Tartan,
        ) => pattern_runs(rings, *rule, shape, kind, opt),
        (_, Kind::Satin) => {
            let local;
            let kept_satin = match kept_satin {
                Some(kept) => kept,
                None => {
                    local = KeptSatin::new(shape);
                    &local
                }
            };
            if let Some(why) = &kept_satin.guide_error {
                notes.push(say!(GUIDES, why = why.message));
            }
            let area = if kept_satin.guided {
                Some((kept_satin.columns.iter().flatten().cloned().collect(), FillRule::NonZero))
            } else {
                match geometry {
                    Geometry::Fill { rings, rule } => Some((rings.clone(), *rule)),
                    _ => None,
                }
            };
            let cached_sewn = Some(kept_satin.sewn.as_slice());
            if let Some(colors) = p.colors.as_ref().filter(|c| c.len() >= 2) {
                // Multicolor: the column as side-by-side strips, one per
                // thread, each its own color group.
                let mut sr = ShapeRuns::new(Vec::new(), area);
                let n = colors.len();
                for (k, &color) in colors.iter().enumerate() {
                    let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
                    let (pieces, fallback, tops) =
                        satin_pieces_strip(shape, opt, notes, t0, t1, cached_sewn);
                    sr.tops.extend(tops.iter().map(|k| sr.groups.len() + k));
                    let mut groups = fallback;
                    if !pieces.is_empty() {
                        groups.push(pieces);
                    }
                    for g in groups {
                        sr.colors.push((sr.groups.len(), color));
                        sr.groups.push(g);
                    }
                }
                return sr;
            }
            let (pieces, mut fallback, tops) = satin_pieces(shape, opt, notes, cached_sewn);
            if !pieces.is_empty() {
                fallback.push(pieces);
            }
            let mut sr = ShapeRuns::new(fallback, area);
            sr.tops = tops;
            sr
        }
        (Geometry::Fill { rings, .. }, _) => {
            // Running stitch along each outline.
            let lines: Vec<(Polyline, bool)> = rings.iter().map(|r| (r.clone(), true)).collect();
            ShapeRuns::new(vec![run_pieces(&lines, shape, opt)], None)
        }
        (Geometry::Stroke { lines, .. }, _) if shape.part == Part::Fill => {
            // Lettering in a single-line font (the only lines that are a
            // fill's: see `svg::retraced`): each letter's strokes in one
            // piece of thread, going back along a stroke where they branch.
            let plain: Vec<Polyline> = lines.iter().map(|(l, _)| l.clone()).collect();
            let lines: Vec<(Polyline, bool)> =
                crate::stitch::stroke::joined(&plain, SINGLE_LINE_MEET).into_iter().map(|l| (l, false)).collect();
            ShapeRuns::new(vec![run_pieces(&lines, shape, opt)], None)
        }
        (Geometry::Stroke { lines, .. }, _) => ShapeRuns::new(vec![run_pieces(lines, shape, opt)], None),
    }
}

/// Running stitch along `lines` (closed ones round to where they began),
/// the one the shape's end point is on finishing there (see [`run_to`]).
fn run_pieces(lines: &[(Polyline, bool)], shape: &Shape, opt: &PlanOptions) -> Vec<Piece> {
    let p = &shape.params;
    let (len, passes) = (mm(p.run_len(&opt.fabric)), p.run_repeats());
    let ender = end_point(shape).and_then(|e| Some((nearest_line(lines, e)?, e)));
    // (Of several lines, the start point is where the first begins, and the
    // end point's is sewn last.)
    let start = p
        .start
        .filter(|_| lines.iter().filter(|(l, _)| l.len() >= 2).count() == 1)
        .and_then(|t| outline_at(&shape.geometry, t));
    lines
        .iter()
        .enumerate()
        .map(|(k, (l, c))| {
            let to_end = ender
                .filter(|&(last, _)| last == k)
                .and_then(|(_, e)| run_to(l, *c, len, passes, start, e, opt.min_stitch));
            if let Some(run) = to_end {
                return Piece::fixed(run);
            }
            let run = running(l, *c, len, passes);
            if *c && passes == 1 { Piece::ring(run) } else { Piece::reversible(run) }
        })
        .collect()
}

/// Running stitch along `line`, `passes` times back and forth, that
/// finishes at the point of it nearest `to` by going on along the line,
/// over its own stitches, rather than straight there: an open line from
/// the end it leaves least to go back over, a closed one round the shorter
/// way. From the start point, `from`, if there's one: a closed line begins
/// there, and an open one at the end by it, unless that's little nearer
/// and it'd go back over much more. `None` where a line that may be sewn
/// either way, or begun anywhere, finishes there as it is. (At a point of
/// the line's own within `least` of `to`.)
fn run_to(line: &Polyline, closed: bool, len: f64, passes: u32, from: Option<P>, to: P, least: f64) -> Option<Polyline> {
    let passes = passes.max(1);
    let closed = closed && line.len() >= 3;
    if line.len() < 2 {
        return None;
    }
    let turn = |l: &[P]| -> Polyline { l.iter().rev().copied().collect() };
    let stitched = |l: &[P]| crate::geom::stitch_along(l, len, crate::stitch::stroke::RUN_TOLERANCE);
    // The line stitched as far as `at` along it, and on from there: each by
    // itself, so that going back over it is into the same holes.
    let in_two = |line: &Polyline, at: f64| {
        let (upto, on) = split_line(line, at, least);
        (stitched(&upto), stitched(&on))
    };
    let joined = |a: &[P], b: &[P]| -> Polyline { a.iter().chain(b.iter().skip(1)).copied().collect() };
    // (All of it, and which way it's sewn first; then the way on to `to`.)
    let (whole, first, on) = if closed {
        let Some(from) = from else {
            return (passes > 1).then(|| running(&begun_at(&[line], to, least)[0], true, len, passes));
        };
        let line = closed_up(&begun_at(&[line], from, least)[0], true);
        let at = first_along(&line, to);
        let (mut upto, mut rest) = in_two(&line, at);
        if at > crate::geom::polyline_length(&line) / 2.0 {
            (upto, rest) = (turn(&rest), turn(&upto));
        }
        // (Its last pass is the way it goes on.)
        (joined(&upto, &rest), passes % 2 == 0, upto)
    } else {
        // The way along it to a point from its first end or its last, no
        // further round than it need go where it meets itself.
        let way = |from_last: bool, p: P| {
            let l = if from_last { turn(line) } else { line.clone() };
            without_loops(split_line(&l, first_along(&l, p), least).0)
        };
        let far = |l: &Polyline| crate::geom::polyline_length(l);
        let back = [way(false, to), way(true, to)];
        let begun = from.map_or([0.0; 2], |p| [far(&way(false, p)), far(&way(true, p))]);
        // (Sewn an even number of times, it finishes where it began. How
        // far it begins from its start point counts twice over how far it
        // goes back.)
        let there = passes % 2 == 1;
        let ends_last = |turned: bool| there != turned;
        let cost = |turned: bool| 2.0 * begun[usize::from(turned)] + far(&back[usize::from(ends_last(turned))]);
        let turned = cost(true) < cost(false);
        let ends_last = ends_last(turned);
        let back = &back[usize::from(ends_last)];
        if from.is_none() && there && far(back) <= least {
            return None;
        }
        let at = if ends_last { far(line) - first_along(&turn(line), to) } else { first_along(line, to) };
        let (upto, rest) = in_two(line, at);
        let back = if ends_last { turn(&stitched(&turn(back))) } else { stitched(back) };
        (joined(&upto, &rest), turned, back)
    };
    let mut out: Polyline = Vec::with_capacity(whole.len() * passes as usize + on.len());
    for pass in 0..passes {
        let skip = usize::from(pass > 0);
        if (pass % 2 == 1) == first {
            out.extend(whole.iter().skip(skip));
        } else {
            out.extend(whole.iter().rev().skip(skip));
        }
    }
    out.extend(on.iter().skip(1));
    Some(out)
}

/// How far along `line` it first comes as near `p` as it does anywhere.
fn first_along(line: &[P], p: P) -> f64 {
    let near = nearest_along(line, p).0 + 1e-3;
    let mut along = 0.0;
    for w in line.windows(2) {
        let (d, t) = nearest_along(w, p);
        if d <= near {
            return along + t;
        }
        along += w[0].dist(w[1]);
    }
    along
}

/// `line` without the parts of it that go away from a point of its own and
/// come back to it: the way from its first point to its last through a
/// letter's strokes, say, and not down each branch on the way.
fn without_loops(line: Polyline) -> Polyline {
    let mut out: Polyline = Vec::with_capacity(line.len());
    let mut seen = std::collections::HashMap::new();
    for p in line {
        let key = ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64);
        match seen.get(&key) {
            Some(&k) if out.get(k).is_some_and(|q: &P| q.dist(p) < 2e-3) => out.truncate(k + 1),
            _ => {
                seen.insert(key, out.len());
                out.push(p);
            }
        }
    }
    out
}

/// `line` in two, as far as `along` it and on from there: at a point of its
/// own if there's one within `keep`.
fn split_line(line: &[P], along: f64, keep: f64) -> (Polyline, Polyline) {
    let (mut k, mut left) = (0, along);
    while k + 2 < line.len() && left > line[k].dist(line[k + 1]) {
        left -= line[k].dist(line[k + 1]);
        k += 1;
    }
    let long = line[k].dist(line[k + 1]);
    if left <= keep.min(long / 2.0) {
        (line[..=k].to_vec(), line[k..].to_vec())
    } else if long - left <= keep {
        (line[..=k + 1].to_vec(), line[k + 1..].to_vec())
    } else {
        let at = line[k].lerp(line[k + 1], left / long);
        (
            line[..=k].iter().copied().chain([at]).collect(),
            std::iter::once(at).chain(line[k + 1..].iter().copied()).collect(),
        )
    }
}

/// Which of `lines` (closed or not) `p` is on, or nearest.
fn nearest_line(lines: &[(Polyline, bool)], p: P) -> Option<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, (l, _))| l.len() >= 2)
        .map(|(k, (l, c))| (k, nearest_along(&closed_up(l, *c), p).0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// Both overlap caches must notice a change to the area the fill hides.
fn hash_fill_cover(p: &crate::params::Params, h: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    p.fill_opens().hash(h);
    // (A contour's rows cover or not by how far apart they are.)
    (p.kind == Some(Kind::Contour) && p.contour_opens()).hash(h);
    let t = p.fill_texture();
    if t.feathers_inside() {
        t.feather_mm.to_bits().hash(h);
        t.side.hash(h);
        p.fill_angle().to_bits().hash(h);
        p.guide.is_some().hash(h);
    }
}

/// Area a shape's stitches will cover, for overlap removal (None for runs,
/// and for a fill that fades: what's under it shows through, so nothing
/// is cut away for it or hidden by it).
pub fn coverage(shape: &Shape) -> Option<(Vec<Polyline>, FillRule)> {
    if shape.params.fill_opens() && shape.params.kind.unwrap_or(Kind::Fill) == Kind::Fill {
        return None;
    }
    match (shape.params.kind.unwrap_or(Kind::Fill), &shape.geometry) {
        // (Open rows let what's under them show, too.)
        (Kind::Contour, _) if shape.params.contour_opens() => None,
        (Kind::Fill, Geometry::Fill { rings, rule }) => {
            // Keep the thread underneath just where the gaps can show.
            let p = &shape.params;
            let core = p.fill_texture().core(rings, *rule, p.fill_angle().to_radians(), p.guide.is_some(), None);
            (!core.0.is_empty()).then_some(core)
        }
        (Kind::Contour | Kind::Applique, Geometry::Fill { rings, rule }) => {
            Some((rings.clone(), *rule))
        }
        (Kind::Satin, Geometry::Fill { rings, rule }) if shape.is_stitched_area() => {
            Some((rings.clone(), *rule))
        }
        (Kind::Satin, _) => Some((
            satin_columns(shape).into_iter().flatten().collect(),
            FillRule::NonZero,
        )),
        _ => None,
    }
}

/// What each of a satin's columns covers, column by column: a column
/// between two rails is one ring, a closed one (a ring of satin) its two
/// rails, and a part that's filled instead its outline.
///
/// Each column's rings are wound alike (see [`wound_alike`]), so that any
/// of them together are what they cover by the nonzero rule: columns that
/// overlap (see the `overlap` setting) cover where they overlap. (By the
/// even-odd rule, that would be a hole in what they cover, between every
/// two strokes; one column alone is the same by either rule.)
fn satin_columns(shape: &Shape) -> Vec<Vec<Polyline>> {
    satin_rails(shape)
        .into_iter()
        .map(|r| match r {
            Ok(rails) => rails.outline(),
            Err((comp, _)) => comp,
        })
        .map(wound_alike)
        .collect()
}

/// One part's rings, its outermost wound one way and the rest (its holes)
/// the other: what's inside it by the even-odd rule, and by the nonzero
/// rule as well, alone or with other parts wound so.
fn wound_alike(mut rings: Vec<Polyline>) -> Vec<Polyline> {
    let signed = |r: &[P]| -> f64 {
        (0..r.len())
            .map(|i| crate::geom::cross(r[i], r[(i + 1) % r.len()]))
            .sum()
    };
    let outer = (0..rings.len())
        .max_by(|&i, &j| signed(&rings[i]).abs().total_cmp(&signed(&rings[j]).abs()));
    for (i, ring) in rings.iter_mut().enumerate() {
        if (signed(ring) > 0.0) != (Some(i) == outer) {
            ring.reverse();
        }
    }
    rings
}

/// A column narrower than this (units) is taken to be this wide as ground
/// for travel: thread run down the middle of a hairline lies under its
/// stitches, but the hairline itself is narrower than the cells travel is
/// routed over, and no way is found along it.
const GROUND_WIDTH: f64 = 6.0;

/// An open column's outline with its hairlines widened to
/// [`GROUND_WIDTH`] about their middle; `None` if it has none (or is a
/// ring).
fn thin_ground(rails: &Rails) -> Option<Polyline> {
    if rails.closed {
        return None;
    }
    let pairs = satin::pairs(rails, 5.0);
    if pairs.iter().all(|(a, b)| a.dist(*b) >= GROUND_WIDTH) {
        return None;
    }
    let wide: Vec<(P, P)> = pairs
        .iter()
        .map(|&(a, b)| {
            let w = a.dist(b);
            // (Not where it comes to a point: there's no saying which way
            // is across it.)
            if w >= GROUND_WIDTH || w < 0.5 {
                return (a, b);
            }
            let (mid, out) = (a.lerp(b, 0.5), (a - b).norm() * (GROUND_WIDTH * 0.5));
            (mid + out, mid - out)
        })
        .collect();
    let mut ring: Polyline = wide.iter().map(|w| w.0).collect();
    ring.extend(wide.iter().rev().map(|w| w.1));
    Some(ring)
}

/// Everything derived from a single `satin_rails_sewn` call for one satin
/// shape, cached once in [`Kept`] and shared via `Arc`.
struct KeptSatin {
    guided: bool,
    guide_error: Option<GuideError>,
    /// Directions drawn across a notch in it: the thread keeps to the
    /// shape on its way from column to column.
    across_gap: bool,
    sewn: Vec<Result<Sewn, (Vec<Polyline>, String)>>,
    columns: Vec<Vec<Polyline>>,
    filled: Vec<bool>,
    /// Map a column's index to its part, including parts sewn as fills.
    by_column: Vec<usize>,
    thin: Vec<Option<Polyline>>,
    /// A fingerprint of each of `columns` and of each of `thin`
    /// ([`area_key`]; nothing, where there's no hairline): what a zone
    /// made of them is found again by (see [`hidden_zone`]).
    column_keys: Vec<u64>,
    thin_keys: Vec<u64>,
}

impl KeptSatin {
    fn new(shape: &Shape) -> Self {
        let (sewn, guided, guide_error) = satin_rails_with_guide_status(shape);
        let across_gap = !guided
            && shape.guides().is_some_and(|g| {
                !g.angle_lines.is_empty() && g.checked_rails().is_err_and(|e| e.gap.is_some())
            });
        let columns: Vec<Vec<Polyline>> = sewn
            .iter()
            .map(|r| match r {
                Ok((rails, _)) => rails.outline(),
                Err((comp, _)) => comp.clone(),
            })
            .map(wound_alike)
            .collect();
        let filled = sewn.iter().map(|r| r.is_err()).collect();
        let by_column = sewn.iter().enumerate().filter_map(|(i, r)| r.is_ok().then_some(i)).collect();
        let thin: Vec<Option<Polyline>> = sewn
            .iter()
            .map(|r| r.as_ref().ok().and_then(|(rails, _)| thin_ground(rails)))
            .collect();
        let column_keys = columns
            .iter()
            .map(|c| area_key(c, FillRule::NonZero))
            .collect();
        let thin_keys = thin
            .iter()
            .map(|t| {
                t.as_ref()
                    .map_or(0, |ring| area_key(std::slice::from_ref(ring), THIN_RULE))
            })
            .collect();
        KeptSatin {
            guided,
            guide_error,
            across_gap,
            sewn,
            columns,
            filled,
            by_column,
            thin,
            column_keys,
            thin_keys,
        }
    }
}

/// What one plan works out that the next can use as it is, kept in the
/// [`PlanCache`]: each satin's columns (found from its rails: most of the
/// work of planning a design with satins in it, and the same until that
/// satin's outline or settings change), and the zones travel can hide in
/// (the same while what covers the ground there is) and each fill's
/// travel ring and its area as its rows cover it (the same while its
/// area is), and the order found for each letter's columns (the same
/// while the letter, where the thread comes to it and what it leads on to
/// are). Moving one object leaves nearly all of them as they were.
#[derive(Default)]
struct Kept {
    /// By [`satin_key`].
    satins: RefCell<HashMap<u64, std::sync::Arc<KeptSatin>>>,
    /// By what the zone is made of and the box it's in.
    zones: RefCell<HashMap<u64, Option<Arc<Zone>>>>,
    /// By the area the ring is inset from (see [`travel_ring`]).
    travels: RefCell<HashMap<u64, Arc<TravelRings>>>,
    /// By the area and how far it's grown.
    grown: RefCell<HashMap<u64, Arc<Grown>>>,
    /// By all the search of a letter's columns was given (see
    /// [`LetterGraph::search`]).
    letters: RefCell<HashMap<u64, Arc<KeptLetter>>>,
    /// The zones, rings and letters the plan under way has asked for: the
    /// rest are forgotten when it's done.
    used: RefCell<HashSet<u64>>,
}

/// What the search of one letter's columns found (see
/// [`LetterGraph::search`]), kept in [`Kept`]: how many steps it took, the
/// first order it finished and the best, each with its cuts.
///
/// The search asks one thing that isn't in the key it's kept by: whether
/// the next object is reached from where an order ends (`asked`: each
/// place it asked of, and the answer). What it found holds for as long as
/// those answers do: it asks of the same places while it's answered the
/// same, so they're asked again before it's used (memoization checked
/// against a trace of what was read, as a build system checks a target's
/// inputs).
struct KeptLetter {
    asked: Vec<(P, bool)>,
    steps: usize,
    first: Option<(usize, Vec<usize>)>,
    best: Option<(usize, Vec<usize>)>,
}

/// A fingerprint of every coordinate of `parts`, with their fill rules.
fn parts_key(h: &mut impl std::hash::Hasher, parts: &[(&[Polyline], FillRule)]) {
    use std::hash::Hash;
    parts.len().hash(h);
    for (rings, rule) in parts {
        (*rule == FillRule::EvenOdd).hash(h);
        rings.len().hash(h);
        for r in rings.iter() {
            r.len().hash(h);
            for p in r {
                p.x.to_bits().hash(h);
                p.y.to_bits().hash(h);
            }
        }
    }
}

/// A fingerprint of an area: of its every coordinate, and its fill rule.
fn area_key(rings: &[Polyline], rule: FillRule) -> u64 {
    use std::hash::Hasher;
    let mut h = hasher();
    parts_key(&mut h, &[(rings, rule)]);
    h.finish()
}

/// The fingerprint [`Kept::grown`] keeps an area by.
fn grown_key(rings: &[Polyline], rule: FillRule, by: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = hasher();
    parts_key(&mut h, &[(rings, rule)]);
    by.to_bits().hash(&mut h);
    h.finish()
}

/// An area with its outline moved out by `by` units, as
/// [`boolean::offset`] moves it: see [`Kept::grown`]. (Asked of each point
/// as it comes. The outline itself took seconds to find for a roughened
/// edge, whose every notch crosses the next once it's moved.)
struct Grown {
    area: Banded,
    rings: Vec<Polyline>,
    edges: Edges,
    by: f64,
}

impl Grown {
    fn new(rings: &[Polyline], rule: FillRule, by: f64) -> Self {
        let area = Banded::new(rings, rule);
        let rings = if by > 0.0 { boolean::normalize(rings, rule) } else { Vec::new() };
        Self { area, edges: Edges::new(&rings), rings, by }
    }

    fn inside(&self, p: P) -> bool {
        self.area.inside(p) || self.edges.within(&self.rings, p, self.by)
    }

    /// Whether the straight stitch from `a` to `b` stays inside, looked at
    /// every `step` (see [`crate::geom::segment_inside`]).
    fn segment_inside(&self, a: P, b: P, step: f64) -> bool {
        let n = (a.dist(b) / step).ceil().max(1.0) as usize;
        (1..n).all(|i| self.inside(a.lerp(b, i as f64 / n as f64)))
    }
}

/// How far past its outline a shape's stitches hide what's under them: as
/// far as a fill's rows reach (widened for pull) and a little more, so a
/// row's end is inside it, not on its edge (judged on the edge, a line
/// from one goes in or out by where its samples happen to fall, which
/// changes when the shape is moved).
fn hides_past(shape: &Shape, opt: &PlanOptions) -> f64 {
    let row_past = if shape.params.kind == Some(Kind::Fill) {
        mm(shape.params.fill_pull(&opt.fabric)).max(0.0)
    } else {
        0.0
    };
    // At a feathered edge allow just enough for rounding at the end of a
    // compensated row.
    if shape.params.fill_texture().feather_mm > 0.0 {
        row_past + 0.01
    } else if row_past > 0.0 {
        row_past + 1.0
    } else {
        0.0
    }
}

/// What travel within a shape will ask [`Kept`] for, made beside its
/// stitches: each is an outline of its own to work out.
/// (None of what's kept already: most edits leave the outline as it is.)
enum Underway {
    Ring(u64, TravelRings),
    Grown(u64, Grown),
}

/// What a satin's columns depend on: its outline, its settings, its part,
/// and whether it's a shape's outline (see [`satin_rails`]).
fn satin_key(shape: &Shape) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = hasher();
    geometry_key(&shape.geometry).hash(&mut h);
    shape.params.hash_canonical(&mut h);
    shape.part.hash(&mut h);
    shape.outline.hash(&mut h);
    shape.joined.hash(&mut h);
    shape.satin_guides.hash(&mut h);
    h.finish()
}

impl Kept {
    /// Unified cached satin data, from last time when the satin is as it was.
    fn satin(&self, shape: &Shape) -> std::sync::Arc<KeptSatin> {
        let key = satin_key(shape);
        if let Some(s) = self.satins.borrow().get(&key) {
            return s.clone();
        }
        let s = std::sync::Arc::new(KeptSatin::new(shape));
        self.satins.borrow_mut().insert(key, s.clone());
        s
    }

    /// Find the satins among `shapes` that aren't kept yet, several at
    /// once. (What's found for a part is the same whichever shape asks
    /// first: see [`component_home`].)
    fn satins_ahead<'a>(&self, shapes: impl Iterator<Item = &'a Shape>) {
        let mut asked = HashSet::new();
        let missing: Vec<(u64, &Shape)> = shapes
            .map(|s| (satin_key(s), s))
            .filter(|&(k, _)| !self.satins.borrow().contains_key(&k) && asked.insert(k))
            .collect();
        for (key, s) in in_parallel(missing, |(key, s)| (key, KeptSatin::new(s))) {
            self.insert_satin(key, std::sync::Arc::new(s));
        }
    }

    fn get_satin(&self, key: u64) -> Option<std::sync::Arc<KeptSatin>> {
        self.satins.borrow().get(&key).cloned()
    }

    fn insert_satin(&self, key: u64, s: std::sync::Arc<KeptSatin>) {
        self.satins.borrow_mut().insert(key, s);
    }

    /// [`coverage`], a satin's from its kept columns.
    fn coverage(&self, shape: &Shape) -> Cover {
        if shape.params.kind.unwrap_or(Kind::Fill) == Kind::Satin && !shape.is_stitched_area() {
            return Some((
                self.satin(shape)
                    .columns
                    .iter()
                    .flatten()
                    .cloned()
                    .collect(),
                FillRule::NonZero,
            ));
        }
        coverage(shape)
    }

    /// [`Zone::new`], from last time when it was asked for the same ground.
    ///
    /// `keys` has a fingerprint of each of `parts` (every coordinate and
    /// the fill rule: [`area_key`], or one made of such): the zone is
    /// found by those and the box. The parts themselves aren't read again
    /// unless the zone has to be made: it's asked for at every gap between
    /// pieces, in every order of a satin's columns that's tried out.
    fn zone(
        &self,
        parts: &[(&[Polyline], FillRule)],
        keys: &[u64],
        bounds: Bounds,
    ) -> Option<Arc<Zone>> {
        use std::hash::{Hash, Hasher};
        debug_assert_eq!(parts.len(), keys.len());
        let key = {
            let mut h = hasher();
            for v in [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y] {
                v.to_bits().hash(&mut h);
            }
            keys.hash(&mut h);
            h.finish()
        };
        self.used.borrow_mut().insert(key);
        if let Some(z) = self.zones.borrow().get(&key) {
            return z.clone();
        }
        let z = Zone::new(parts, bounds).map(Arc::new);
        self.zones.borrow_mut().insert(key, z.clone());
        z
    }

    /// [`travel_ring`], from last time when the area is as it was.
    fn travel_ring(&self, rings: &[Polyline], rule: FillRule) -> Arc<TravelRings> {
        let key = area_key(rings, rule);
        self.used.borrow_mut().insert(key);
        if let Some(t) = self.travels.borrow().get(&key) {
            return t.clone();
        }
        let t = Arc::new(TravelRings::inset(rings, rule));
        self.travels.borrow_mut().insert(key, t.clone());
        t
    }

    /// What the search of a letter's columns found when it was last given
    /// what `key` is of, if the next object is still reached from the
    /// places it asked of then, and not from the others (`reaches_next`).
    fn letter(&self, key: u64, reaches_next: Option<&dyn Fn(P) -> bool>) -> Option<Arc<KeptLetter>> {
        self.used.borrow_mut().insert(key);
        let found = self.letters.borrow().get(&key).cloned()?;
        let holds = match reaches_next {
            Some(f) => found.asked.iter().all(|&(p, was)| f(p) == was),
            None => found.asked.is_empty(),
        };
        holds.then_some(found)
    }

    fn keep_letter(&self, key: u64, found: Arc<KeptLetter>) {
        self.used.borrow_mut().insert(key);
        self.letters.borrow_mut().insert(key, found);
    }

    /// An area grown by `by` units (as it is, for none), to ask of a point
    /// whether it's inside: from last time when the area is as it was.
    fn grown(&self, rings: &[Polyline], rule: FillRule, by: f64) -> Arc<Grown> {
        let key = grown_key(rings, rule, by);
        self.used.borrow_mut().insert(key);
        if let Some(g) = self.grown.borrow().get(&key) {
            return g.clone();
        }
        let g = Arc::new(Grown::new(rings, rule, by));
        self.grown.borrow_mut().insert(key, g.clone());
        g
    }

    /// A plan of `shapes` is starting: forget the satins that aren't
    /// among them any more (or aren't as they were).
    fn begin(&self, shapes: &[Shape]) {
        let live: HashSet<u64> = shapes
            .iter()
            .filter(|s| s.params.kind == Some(Kind::Satin))
            .map(satin_key)
            .collect();
        self.satins.borrow_mut().retain(|k, _| live.contains(k));
        self.used.borrow_mut().clear();
    }

    /// The plan is made: forget the zones, rings and letters it didn't ask for.
    fn end(&self) {
        let used = self.used.borrow();
        self.zones.borrow_mut().retain(|k, _| used.contains(k));
        self.travels.borrow_mut().retain(|k, _| used.contains(k));
        self.letters.borrow_mut().retain(|k, _| used.contains(k));
        self.grown.borrow_mut().retain(|k, _| used.contains(k));
    }
}

/// How far a shape's stitches reach either side of its lines, units: half
/// a stroke's width, and as far again as a satin or an appliqué's cover is
/// moved off its line (see [`Params::satin_position`]).
pub fn line_reach(s: &Shape) -> f64 {
    let p = &s.params;
    let moved = |w: f64| {
        if p.kind == Some(Kind::Satin) { w * (p.satin_position_pct() / 100.0 - 0.5).abs() } else { 0.0 }
    };
    match &s.geometry {
        Geometry::Stroke { width, .. } => {
            if p.kind == Some(Kind::Blanket) {
                let bw = p.width.map(mm).unwrap_or(mm(defaults::BLANKET_WIDTH));
                (*width / 2.0).max(bw)
            } else if p.kind == Some(Kind::Couching) {
                let cw = mm(p.couching_width());
                (*width / 2.0).max(cw / 2.0)
            } else {
                let w = if p.kind == Some(Kind::Satin) {
                    p.width.map(mm).unwrap_or(*width)
                } else {
                    *width
                };
                let lines = match &s.geometry {
                    Geometry::Stroke { lines, .. } => lines.iter().map(|(l, c)| (l, *c)).collect(),
                    _ => Vec::new(),
                };
                (w / 2.0 + moved(w)).max(corner_reach(s, lines, w))
            }
        }
        Geometry::Fill { rings, .. } if p.is_border() && p.kind == Some(Kind::Satin) => {
            let w = p.width.map(mm).unwrap_or(mm(defaults::OUTLINE_SATIN_WIDTH));
            (w / 2.0 + moved(w)).max(corner_reach(s, rings.iter().map(|r| (r, true)).collect(), w))
        }
        Geometry::Fill { .. } if p.kind == Some(Kind::Applique) => {
            let w = p.width.map(mm).unwrap_or(mm(defaults::APPLIQUE_WIDTH));
            w / 2.0 + w * (p.applique_position_pct() / 100.0 - 0.5).abs()
        }
        // Outside tips can overlap another color even if the outlines
        // don't touch. Keep their sewing order without cutting away the
        // color underneath the fringe.
        Geometry::Fill { .. } if p.feather_position == Some(FeatherPosition::Outside) => {
            mm(p.fill_texture().feather_mm)
        }
        // (Couched along its outline, half of each triangle is outside.)
        Geometry::Fill { .. } if p.kind == Some(Kind::Couching) && !p.couching_fills() => {
            mm(p.couching_width()) / 2.0
        }
        // (A Blanket round a shape points its prongs in: nothing outside.)
        Geometry::Fill { .. } => 0.0,
    }
}

/// How far a satin's stitches reach from its lines where it turns their
/// corners as its Corner setting says (see [`satin::cornered_reach`]): a
/// mitre's point sticks out past half the width, and what's sewn after it
/// there is sewn over it. 0 for Auto, which turns within that.
fn corner_reach(s: &Shape, lines: Vec<(&Polyline, bool)>, w: f64) -> f64 {
    let p = &s.params;
    let corner = p.satin_corner.unwrap_or_default();
    if p.kind != Some(Kind::Satin) || corner == satin::SatinCorner::Auto {
        return 0.0;
    }
    // Hit testing and layer ordering ask repeatedly, even for distant paths.
    // Hash the geometry and settings, never a transient shape address or UID.
    thread_local! {
        static REACH: RefCell<HashMap<u64, f64>> = RefCell::new(HashMap::new());
    }
    let key = satin_key(s);
    if let Some(r) = REACH.with(|cache| cache.borrow().get(&key).copied()) {
        return r;
    }
    let (brush, turn) = (p.satin_brush.unwrap_or_default(), p.satin_brush_turn.unwrap_or(0.0));
    let at = p.satin_position_pct() / 100.0;
    // A closed line's inside depends on nesting. Measure both directions
    // only for off-center closed lines.
    let reach = lines.into_iter().flat_map(|(l, closed)| {
        let positions = [Some(at), (closed && at != 0.5).then_some(1.0 - at)];
        positions.into_iter().flatten().filter_map(move |pos| {
            satin::cornered_reach(l, closed, w, pos, brush, turn, corner)
        })
    }).fold(0.0, f64::max);
    REACH.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 1024 { cache.clear(); }
        cache.insert(key, reach);
    });
    reach
}

pub(crate) fn geometry_bounds(s: &Shape) -> Bounds {
    let mut b = Bounds::empty();
    match &s.geometry {
        Geometry::Fill { rings, .. } => rings.iter().flatten().for_each(|&p| b.add(p)),
        Geometry::Stroke { lines, .. } => lines.iter().flat_map(|(l, _)| l).for_each(|&p| b.add(p)),
    }
    let r = line_reach(s);
    if !b.is_empty() && r > 0.0 {
        b.add(b.min - P::new(r, r));
        b.add(b.max + P::new(r, r));
    }
    b
}

fn overlaps(a: &Bounds, b: &Bounds) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.min.x <= b.max.x
        && b.min.x <= a.max.x
        && a.min.y <= b.max.y
        && b.min.y <= a.max.y
}

/// Sewing order: document order, or cap order (center-out, bottom-up, grouping
/// colors) that still sews anything underneath an object before the object.
/// Satin columns sewn as one satin: two or more two-rail satins one after
/// another in the sewing order, in the same group, in the same thread and
/// with the same settings, none of them saying where it begins or ends.
/// One that says to cut or stop after it is the last of them, and the
/// satin they make cuts or stops there. What Break into Columns makes, and columns
/// drawn by hand and grouped. They're planned as a satin shape's columns
/// are, the thread going on under the columns still to come, so a satin
/// broken into its columns sews as it did; but in the order and direction
/// they're drawn, which is what drawing them is for.
///
/// The shapes from `pos` in `order` that are, and the one satin they
/// make: their subpaths one after another, [`Shape::joined`] saying how
/// many are each's. `None` if fewer than two are.
/// A two-rail satin column that may be sewn as one satin with the columns
/// next to it (see [`joined_satin`]): its subpaths and width.
fn satin_column(s: &Shape) -> Option<(&Vec<(Polyline, bool)>, f64)> {
    let p = &s.params;
    match &s.geometry {
        Geometry::Stroke { lines, width }
            if p.kind == Some(Kind::Satin)
                && s.can_pair_rails()
                && !s.groups.is_empty()
                && p.start.is_none()
                && p.end.is_none()
                && p.colors.as_ref().is_none_or(|c| c.len() < 2)
                && satin::rails_from_subpaths(lines, p.satin_rails()).is_some() =>
        {
            Some((lines, *width))
        }
        _ => None,
    }
}

fn joined_satin(shapes: &[Shape], order: &[usize], pos: usize, opt: &PlanOptions) -> Option<(Vec<usize>, Shape)> {
    let column = satin_column;
    let members = joined_members(shapes, order, pos, opt)?;
    let first = &shapes[*members.first()?];
    let (_, width) = column(first)?;
    let last = &shapes[*members.last()?];
    let mut params = first.params.clone();
    (params.trim, params.stop, params.join) = (last.params.trim, last.params.stop, last.params.join);
    let mut lines = Vec::new();
    let mut joined = Vec::new();
    for &j in &members {
        let (own, _) = column(&shapes[j])?;
        joined.push(own.len());
        lines.extend(own.iter().cloned());
    }
    Some((
        members,
        Shape {
            geometry: Geometry::Stroke { lines, width },
            joined,
            stitches: None,
            photo: None,
            params,
            ..first.clone()
        },
    ))
}

/// The shapes from `pos` in `order` that [`joined_satin`] sews as one
/// satin (two or more), while they're listed one after another.
fn joined_members(shapes: &[Shape], order: &[usize], pos: usize, opt: &PlanOptions) -> Option<Vec<usize>> {
    let column = satin_column;
    let first = &shapes[*order.get(pos)?];
    // (One whose stitches were edited by hand is sewn as they are, alone.)
    if first.stitches.is_some() {
        return None;
    }
    column(first)?;
    // (Settings but for what happens after: that's the last one's to say.)
    let settings_of = |s: &Shape| -> u64 {
        use std::hash::Hasher;
        let mut p = s.params.clone();
        (p.trim, p.stop, p.trim_before, p.join) = (None, None, None, None);
        let mut h = hasher();
        p.hash_canonical(&mut h);
        h.finish()
    };
    let ends = |s: &Shape| {
        s.params.trim == Some(true) || s.params.stop == Some(true) || s.params.join.is_some()
    };
    let settings = settings_of(first);
    let mut members: Vec<usize> = Vec::new();
    for &j in &order[pos..] {
        let s = &shapes[j];
        if column(s).is_none()
            || s.stitches.is_some()
            || (!members.is_empty() && s.params.trim_before == Some(true))
            || s.groups != first.groups
            || opt.thread(s) != opt.thread(first)
            || settings_of(s) != settings
        {
            break;
        }
        members.push(j);
        if ends(s) {
            break;
        }
    }
    (members.len() >= 2).then_some(members)
}

fn sew_order(shapes: &[Shape], opt: &PlanOptions, keys: &[u64], layered: &mut Layered) -> Vec<usize> {
    let n = shapes.len();
    if !opt.hat_order {
        let mut order: Vec<usize> = (0..n).collect();
        if opt.group_colors {
            order = fewest_changes(shapes, &order, keys, layered, opt);
        }
        if opt.short_travel {
            shorten_travel(shapes, &mut order, opt);
        }
        return order;
    }
    let bounds: Vec<Bounds> = shapes
        .iter()
        .map(|s| geometry_bounds(s))
        .collect();
    let mut all = Bounds::empty();
    for b in &bounds {
        if !b.is_empty() {
            all.add(b.min);
            all.add(b.max);
        }
    }
    let bottom = all.max.y;
    let center_x = if all.is_empty() { 0.0 } else { all.center().x };
    // deps[j] = shapes that must come before j (earlier in the document and overlapping,
    // or separated by a stop / pinned in order with `keep`).
    let deps: Vec<Vec<usize>> = (0..n)
        .map(|j| {
            let j_keep = shapes[j].params.keep == Some(true);
            (0..j)
                .filter(|&i| {
                    overlaps(&bounds[i], &bounds[j])
                        || shapes[i].params.stop == Some(true)
                        || shapes[i].params.keep == Some(true)
                        || j_keep
                })
                .collect()
        })
        .collect();
    let mut done = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let threads: Vec<_> = shapes.iter().map(|s| opt.thread(s)).collect();
    let mut color: Option<ThreadKey<'_>> = None;
    while order.len() < n {
        let pick = (0..n)
            .filter(|&j| !done[j] && deps[j].iter().all(|&i| done[i]))
            .min_by(|&a, &b| {
                let key = |j: usize| {
                    let c = bounds[j].center();
                    let change = (color.is_some() && Some(threads[j]) != color) as u8;
                    (change, (c.x - center_x).abs() + 0.5 * (bottom - c.y))
                };
                let (ka, kb) = (key(a), key(b));
                ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
            })
            .expect("dependencies only point backwards, so something is always available");
        done[pick] = true;
        color = Some(threads[pick]);
        order.push(pick);
    }
    order
}

/// The gap between two boxes (0 where they touch or overlap).
fn box_gap(a: &Bounds, b: &Bounds) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    dx.hypot(dy)
}

/// How far `p` is from the segment `a`–`b`.
fn dist_to_segment(p: P, a: P, b: P) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    a.lerp(b, t).dist(p)
}

/// How far apart two segments are (0 where they cross).
fn segment_gap((a, b): (P, P), (c, d): (P, P)) -> f64 {
    use crate::geom::cross;
    let (d1, d2) = (cross(b - a, c - a), cross(b - a, d - a));
    let (d3, d4) = (cross(d - c, a - c), cross(d - c, b - c));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    dist_to_segment(a, c, d)
        .min(dist_to_segment(b, c, d))
        .min(dist_to_segment(c, a, b))
        .min(dist_to_segment(d, a, b))
}

/// A geometry's edges: a fill's outlines, a stroke's lines (how far its
/// stitches reach either side of them is [`line_reach`]).
fn edges(g: &Geometry) -> Vec<(P, P)> {
    let mut out = Vec::new();
    let mut add = |l: &[P], closed: bool| {
        out.extend(l.windows(2).map(|w| (w[0], w[1])));
        if closed && l.len() > 2 {
            out.push((l[l.len() - 1], l[0]));
        }
        if l.len() == 1 {
            out.push((l[0], l[0]));
        }
    };
    match g {
        Geometry::Fill { rings, .. } => rings.iter().for_each(|r| add(r, true)),
        Geometry::Stroke { lines, .. } => lines.iter().for_each(|(l, closed)| add(l, *closed)),
    }
    out
}

/// A stroke ripple's sewn rows, including the connecting stitches. Picking
/// and ordering use these lines, never a solid area between the rails.
pub fn ripple_path(shape: &Shape, fabric: &Fabric) -> Option<Arc<Polyline>> {
    let p = &shape.params;
    if p.kind != Some(Kind::Ripple) { return None; }
    let Geometry::Stroke { lines, .. } = &shape.geometry else { return None };
    let len = mm(p.run_len(fabric));
    let key = (satin_key(shape), len.to_bits());
    thread_local! {
        static ROWS: RefCell<HashMap<(u64, u64), Arc<Polyline>>> = RefCell::new(HashMap::new());
    }
    if let Some(path) = ROWS.with(|cache| cache.borrow().get(&key).cloned()) {
        return Some(path);
    }
    let path = Arc::new(crate::stitch::patterns::between_rails(
        lines, p.satin_rails(), p.ripple_count(), len, p.ripple_reverse == Some(true),
    )?);
    ROWS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 32 || cache.values().map(|v| v.len()).sum::<usize>() > 250_000 {
            cache.clear();
        }
        cache.insert(key, path.clone());
    });
    Some(path)
}

/// Pre-extracted edges of a geometry with per-edge AABBs for fast [`object_gap_edges`].
struct ShapeEdges {
    segs: Vec<((P, P), f64, f64, f64, f64)>,
    half_width: f64,
    /// Two-rail satin column area (when `shape.geometry` is a Stroke whose
    /// subpaths define a filled column between rails rather than bare lines).
    cover: Option<Vec<Polyline>>,
}

impl ShapeEdges {
    fn of(shape: &Shape, fabric: &Fabric) -> Self {
        let p = &shape.params;
        if let Geometry::Stroke { lines, .. } = &shape.geometry
            && p.kind == Some(Kind::Satin)
            && shape.can_pair_rails()
            && let Some(rails) = satin::rails_from_subpaths(lines, p.satin_rails())
        {
            let rings = rails.outline();
            let mut segs = Vec::new();
            for r in &rings {
                for w in r.windows(2) {
                    segs.push(((w[0], w[1]), w[0].x.min(w[1].x), w[0].y.min(w[1].y), w[0].x.max(w[1].x), w[0].y.max(w[1].y)));
                }
                if r.len() >= 3 && r.first() != r.last() {
                    let (a, b) = (*r.last().unwrap(), r[0]);
                    segs.push(((a, b), a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)));
                }
            }
            return ShapeEdges { segs, half_width: 0.0, cover: Some(rings) };
        }
        let raw = match ripple_path(shape, fabric) {
            Some(path) => {
                // Needle points on a straight run do not change its extent.
                // Keep bends, the connecting stitches and any change of direction.
                let mut lines: Vec<(P, P)> = Vec::new();
                for w in path.windows(2) {
                    if let Some((a, b)) = lines.last_mut()
                        && crate::geom::cross(*b - *a, w[1] - *b) == 0.0
                        && (*b - *a).dot(w[1] - *b) > 0.0
                    {
                        *b = w[1];
                    } else {
                        lines.push((w[0], w[1]));
                    }
                }
                lines
            }
            None => edges(&shape.geometry),
        };
        let half_width = line_reach(shape);
        let segs = raw
            .into_iter()
            .map(|(a, b)| ((a, b), a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)))
            .collect();
        ShapeEdges { segs, half_width, cover: None }
    }
}

fn geometry_inside(f: &Geometry, ef: &ShapeEdges, o: &Geometry, eo: &ShapeEdges) -> bool {
    let any_sample_in = |rings: &[Polyline], rule: FillRule| -> bool {
        if let Some(cover) = &eo.cover {
            return cover
                .iter()
                .filter_map(|r| r.first())
                .any(|&p| crate::geom::point_inside(rings, rule, p));
        }
        match o {
            Geometry::Fill { rings: rs, .. } => rs
                .iter()
                .filter_map(|r| r.first())
                .any(|&p| crate::geom::point_inside(rings, rule, p)),
            Geometry::Stroke { lines, .. } => lines
                .iter()
                .filter_map(|(l, _)| l.first())
                .any(|&p| crate::geom::point_inside(rings, rule, p)),
        }
    };
    if let Some(cover) = &ef.cover {
        return any_sample_in(cover, FillRule::EvenOdd);
    }
    match f {
        Geometry::Fill { rings, rule } => any_sample_in(rings, *rule),
        Geometry::Stroke { .. } => false,
    }
}

/// Whether two objects' stitches come within `limit` of one another (one
/// over the other counts): [`object_gap_edges`] `<= limit`, without
/// measuring further than it needs to. Only the edges near the other
/// object's box are compared, and the first close pair answers.
fn objects_within(
    ga: &Geometry,
    ea: &ShapeEdges,
    gb: &Geometry,
    eb: &ShapeEdges,
    limit: f64,
) -> bool {
    if geometry_inside(ga, ea, gb, eb) || geometry_inside(gb, eb, ga, ea) {
        return true;
    }
    let reach = limit + ea.half_width + eb.half_width;
    let span = |e: &ShapeEdges| {
        e.segs.iter().fold(
            (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
            |(x0, y0, x1, y1), &(_, a, b, c, d)| (x0.min(a), y0.min(b), x1.max(c), y1.max(d)),
        )
    };
    let near = |e: &ShapeEdges, (x0, y0, x1, y1): (f64, f64, f64, f64)| -> Vec<((P, P), f64, f64, f64, f64)> {
        e.segs
            .iter()
            .copied()
            .filter(|&(_, a, b, c, d)| a <= x1 + reach && c >= x0 - reach && b <= y1 + reach && d >= y0 - reach)
            .collect()
    };
    let a = near(ea, span(eb));
    if a.is_empty() {
        return false;
    }
    let b = near(eb, span(ea));
    if b.is_empty() {
        return false;
    }
    // The other's edges on a grid (each in the cells its box, grown by
    // `reach`, covers), cells about an edge long, so each edge here meets
    // only the few near it, not all of them.
    let (bx0, by0, bx1, by1) = b.iter().fold(
        (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
        |(x0, y0, x1, y1), &(_, a, b, c, d)| (x0.min(a), y0.min(b), x1.max(c), y1.max(d)),
    );
    let cell = (((bx1 - bx0) * (by1 - by0)).max(1.0) / b.len() as f64)
        .sqrt()
        .max((bx1 - bx0).max(by1 - by0) / 64.0)
        .max(reach)
        .max(1.0);
    let at = |v: f64, o: f64| ((v - o) / cell).floor() as i64;
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    for (k, &(_, x0, y0, x1, y1)) in b.iter().enumerate() {
        for cx in at(x0 - reach, bx0)..=at(x1 + reach, bx0) {
            for cy in at(y0 - reach, by0)..=at(y1 + reach, by0) {
                grid.entry((cx, cy)).or_default().push(k as u32);
            }
        }
    }
    let (gx0, gy0, gx1, gy1) = (
        at(bx0 - reach, bx0),
        at(by0 - reach, by0),
        at(bx1 + reach, bx0),
        at(by1 + reach, by0),
    );
    let mut seen = vec![usize::MAX; b.len()];
    for (n, &(x, ax0, ay0, ax1, ay1)) in a.iter().enumerate() {
        for cx in at(ax0, bx0).max(gx0)..=at(ax1, bx0).min(gx1) {
            for cy in at(ay0, by0).max(gy0)..=at(ay1, by0).min(gy1) {
                let Some(ks) = grid.get(&(cx, cy)) else { continue };
                for &k in ks {
                    let k = k as usize;
                    if std::mem::replace(&mut seen[k], n) == n {
                        continue;
                    }
                    let (y, qx0, qy0, qx1, qy1) = b[k];
                    if (ax0 - qx1).max(qx0 - ax1) > reach || (ay0 - qy1).max(qy0 - ay1) > reach {
                        continue;
                    }
                    if segment_gap(x, y) <= reach {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// How far apart two objects' stitches are: 0 where one is over the
/// other (edges crossing, or one inside a fill).
fn object_gap_edges(ga: &Geometry, ea: &ShapeEdges, gb: &Geometry, eb: &ShapeEdges) -> f64 {
    if geometry_inside(ga, ea, gb, eb) || geometry_inside(gb, eb, ga, ea) {
        return 0.0;
    }
    // Consecutive stitches are close together. Cull whole stretches of a
    // dense ripple at a time, retaining every edge for the exact distance.
    const GROUP: usize = 32;
    let bounds = |edges: &ShapeEdges| {
        edges.segs.chunks(GROUP).map(|chunk| {
            let mut b = Bounds::empty();
            for &((a, z), ..) in chunk {
                b.add(a);
                b.add(z);
            }
            b
        }).collect::<Vec<_>>()
    };
    let mut best = f64::INFINITY;
    let dense = ea.segs.len().saturating_mul(eb.segs.len()) > 4096;
    let groups = dense.then(|| (bounds(ea), bounds(eb)));
    for (i, a) in ea.segs.chunks(GROUP).enumerate() {
        for (j, b) in eb.segs.chunks(GROUP).enumerate() {
            if let Some((left, right)) = &groups
                && box_gap(&left[i], &right[j]) > best + 1e-9
            {
                continue;
            }
            for &(x, ax0, ay0, ax1, ay1) in a {
                for &(y, bx0, by0, bx1, by1) in b {
                    if (ax0 - bx1).max(bx0 - ax1) > best + 1e-9
                        || (ay0 - by1).max(by0 - ay1) > best + 1e-9
                    {
                        continue;
                    }
                    best = best.min(segment_gap(x, y));
                    if best == 0.0 {
                        return 0.0;
                    }
                }
            }
        }
    }
    (best - ea.half_width - eb.half_width).max(0.0)
}

/// Objects nearer than this (units) may be over one another once sewn
/// (pull compensation, underlay, a fill's edge stitches): their order is
/// kept.
const LAYERED: f64 = 5.0;

/// Of an object's pieces (or parts) nearest where the thread is, how many
/// are asked whether the thread gets to them out of sight before the
/// nearest is taken anyway: each asking is a way looked for.
/// (On traced pictures and real designs: none tried, 1,936 trims; six,
/// 1,681; twelve, 1,643; twenty-four, 1,636 for half as much time again.
/// Pictures plan about a quarter slower at twelve than at six; drawn
/// designs no slower.)
const NEXT_TRIED: usize = 12;

/// Objects whose boxes are further apart than this (units) are told apart
/// by their boxes alone: the exact gap matters only to choose among near
/// ones.
const NEAR: f64 = 100.0;

/// Stretches longer than this are ordered by their boxes alone, without
/// the exact gaps or 2-opt's passes, which grow with the square of the
/// stretch.
const TOUR_MAX: usize = 300;

/// Reorder each stretch of `order` that's objects one after another in the
/// same thread so the thread travels less between them: the open-path
/// travelling-salesman heuristics, a nearest-neighbour tour (as the pieces
/// of one object are chosen, in [`plan_shown`]) improved by 2-opt (Croes,
/// 1958: reverse a stretch of the tour wherever that shortens it), the
/// distance between two objects the gap between their stitches.
///
/// Only where nothing visible can change: two objects of a stretch that
/// are over one another, or nearly (see [`LAYERED`]), keep their order
/// (which is on top, and so what overlap removal cuts out of what), as
/// [`sew_order`]'s cap order does; and the first of a stretch stays first.
/// An object that says where it begins or ends, is kept where it's listed
/// (`keep=1`: put there by hand), cuts or stops after it,
/// sews more than one thread, is a satin column sewn as one satin with its
/// neighbours, is turned off or has no geometry stays where it is and
/// ends the stretch. Traced artwork lists a color's small pieces in the
/// tracer's order, which jumps between them.
fn shorten_travel(shapes: &[Shape], order: &mut [usize], opt: &PlanOptions) {
    let bounds: Vec<Bounds> = shapes
        .iter()
        .map(|s| geometry_bounds(s))
        .collect();
    let movable = |i: usize| {
        let s = &shapes[i];
        let p = &s.params;
        p.kind != Some(Kind::Skip)
            && p.kind != Some(Kind::Tartan)
            && !(p.kind == Some(Kind::Applique) && p.step.is_none())
            // (The machine stops before and after couched yarn.)
            && p.kind != Some(Kind::Couching)
            && p.start.is_none()
            && p.end.is_none()
            && p.trim != Some(true)
            && p.join.is_none()
            && p.trim_before != Some(true)
            && p.stop != Some(true)
            && p.keep != Some(true)
            && p.colors.as_ref().is_none_or(|c| c.len() < 2)
            && p.blend_threads(s.color).is_none_or(|(threads, _)| threads.len() < 2)
            && satin_column(s).is_none()
            && !bounds[i].is_empty()
    };
    let mut at = 0;
    while at < order.len() {
        let mut end = at + 1;
        if movable(order[at]) {
            while end < order.len()
                && movable(order[end])
                && opt.thread(&shapes[order[end]]) == opt.thread(&shapes[order[at]])
            {
                end += 1;
            }
        }
        if end - at >= 3 {
            short_tour(shapes, &bounds, &mut order[at..end], &opt.fabric);
        }
        at = end;
    }
}

/// [`shorten_travel`] for one stretch.
fn short_tour(shapes: &[Shape], bounds: &[Bounds], stretch: &mut [usize], fabric: &Fabric) {
    let m = stretch.len();
    let b: Vec<Bounds> = stretch.iter().map(|&i| bounds[i]).collect();
    let exact = m <= TOUR_MAX;
    let mut over_after: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut indeg = vec![0usize; m];
    let mut gap: Vec<f64> = Vec::new();
    let mut over_adj: Vec<Vec<usize>> = Vec::new();
    if exact {
        let mut cached_edges: Vec<Option<ShapeEdges>> = (0..m).map(|_| None).collect();
        gap = vec![0.0; m * m];
        over_adj = vec![Vec::new(); m];
        let exact_limit = NEAR.max(LAYERED);
        for x in 0..m {
            for y in x + 1..m {
                let boxes = box_gap(&b[x], &b[y]);
                let g = if boxes > exact_limit {
                    boxes
                } else {
                    if cached_edges[x].is_none() {
                        cached_edges[x] = Some(ShapeEdges::of(&shapes[stretch[x]], fabric));
                    }
                    if cached_edges[y].is_none() {
                        cached_edges[y] = Some(ShapeEdges::of(&shapes[stretch[y]], fabric));
                    }
                    object_gap_edges(
                        &shapes[stretch[x]].geometry,
                        cached_edges[x].as_ref().unwrap(),
                        &shapes[stretch[y]].geometry,
                        cached_edges[y].as_ref().unwrap(),
                    )
                };
                gap[x * m + y] = g;
                gap[y * m + x] = g;
                if g <= LAYERED {
                    over_after[x].push(y);
                    indeg[y] += 1;
                    over_adj[x].push(y);
                    over_adj[y].push(x);
                }
            }
        }
    } else {
        // Large stretch: avoid O(m^2) memory by finding overlapping boxes via
        // sweep-and-prune on `min.x` and computing box gaps on demand below.
        let mut by_x: Vec<usize> = (0..m).collect();
        by_x.sort_by(|&x, &y| b[x].min.x.total_cmp(&b[y].min.x));
        for (pos, &x) in by_x.iter().enumerate() {
            for &y in &by_x[pos + 1..] {
                if b[y].min.x > b[x].max.x + LAYERED {
                    break;
                }
                if box_gap(&b[x], &b[y]) <= LAYERED {
                    let (first, second) = if x < y { (x, y) } else { (y, x) };
                    over_after[first].push(second);
                    indeg[second] += 1;
                }
            }
        }
    }
    // Nearest neighbour, among those whose layered earlier ones are sewn
    // (tracked with in-degree counters, preserving lowest-index ties).
    let mut tour = Vec::with_capacity(m);
    tour.push(0);
    for &y in &over_after[0] {
        indeg[y] -= 1;
    }
    let mut ready: Vec<usize> = (1..m).filter(|&j| indeg[j] == 0).collect();
    while tour.len() < m {
        let here = *tour.last().unwrap();
        let dist = |x: usize| {
            if exact {
                gap[here * m + x]
            } else {
                box_gap(&b[here], &b[x])
            }
        };
        let (pos, &next) = ready
            .iter()
            .enumerate()
            .min_by(|&(_, &x), &(_, &y)| dist(x).total_cmp(&dist(y)).then(x.cmp(&y)))
            .expect("layering only holds back later objects, so one is free");
        ready.swap_remove(pos);
        tour.push(next);
        for &y in &over_after[next] {
            indeg[y] -= 1;
            if indeg[y] == 0 {
                ready.push(y);
            }
        }
    }
    // 2-opt: reverse tour[i..=k] where that's shorter, and where no two of
    // those are layered (reversing would swap them).
    if exact {
        let mut pos = vec![0usize; m];
        for (idx, &node) in tour.iter().enumerate() {
            pos[node] = idx;
        }
        for _ in 0..m {
            let mut better = false;
            for i in 1..m - 1 {
                for k in i + 1..m {
                    let after_k = |x: usize| {
                        if k + 1 < m {
                            gap[x * m + tour[k + 1]]
                        } else {
                            0.0
                        }
                    };
                    let before = gap[tour[i - 1] * m + tour[i]] + after_k(tour[k]);
                    let after = gap[tour[i - 1] * m + tour[k]] + after_k(tour[i]);
                    if after < before - 1e-6
                        && !(i..=k).any(|x| {
                            over_adj[tour[x]]
                                .iter()
                                .any(|&v| pos[v] > x && pos[v] <= k)
                        })
                    {
                        tour[i..=k].reverse();
                        for (off, &node) in tour[i..=k].iter().enumerate() {
                            pos[node] = i + off;
                        }
                        better = true;
                    }
                }
            }
            if !better {
                break;
            }
        }
    }
    let was: Vec<usize> = stretch.to_vec();
    for (slot, &t) in stretch.iter_mut().zip(&tour) {
        *slot = was[t];
    }
}

/// Geometry each shape is actually stitched with, after overlap removal.
pub fn effective_geometry(shapes: &[Shape], order: &[usize], opt: &PlanOptions) -> Vec<Geometry> {
    effective_geometry_cached(shapes, order, opt, &mut HashMap::new(), &Kept::default())
}

/// [`effective_geometry`], reusing `cache` (keyed by what each result
/// depends on) for every shape whose outline, and the outlines and stitch
/// types of what's sewn over it, haven't changed. Moving one object redoes
/// only the objects it overlaps, not the whole design.
fn effective_geometry_cached(
    shapes: &[Shape],
    order: &[usize],
    opt: &PlanOptions,
    cache: &mut HashMap<u64, Geometry>,
    kept: &Kept,
) -> Vec<Geometry> {
    effective_geometry_for(shapes, order, opt, cache, kept, |_| true, |_, _| true)
}

/// Display stitches and the fills that differ from the last routed plan.
#[cfg(feature = "editor")]
pub struct DragPreview {
    pub plan: Design,
    restored: Vec<bool>,
}

#[cfg(feature = "editor")]
impl Design {
    /// The canvas while a selection is lifted out of the design. Only
    /// fills cut by the other group can change. Keep the cuts within each
    /// group and leave actual holes in the artwork alone. Routing waits
    /// until release, so even a slow plan needn't leave a gap mid-drag.
    pub fn preview_lift(
        &self,
        shapes: &[Shape],
        moving: &[bool],
        opt: &PlanOptions,
        previous: Option<&DragPreview>,
    ) -> Option<DragPreview> {
        if !opt.remove_overlaps
            || self.sew_order.len() != shapes.len()
            || moving.len() != shapes.len()
            || self.stitch_shapes.len() != self.blocks.len()
            || self.block_shapes.len() != self.blocks.len()
        {
            return None;
        }
        let mut covers = [Vec::new(), Vec::new()];
        let mut targets = vec![false; shapes.len()];
        for &i in self.sew_order.iter().rev() {
            let s = &shapes[i];
            if s.params.hidden() {
                continue;
            }
            let kind = s.params.kind.unwrap_or(Kind::Fill);
            let fill = matches!(s.geometry, Geometry::Fill { .. });
            let open = kind == Kind::Contour && s.params.contour_opens();
            let cuttable = fill && !open && matches!(kind, Kind::Fill | Kind::Contour);
            let covers_others = match kind {
                Kind::Satin => true,
                Kind::Fill => fill && !s.params.fill_opens(),
                Kind::Contour | Kind::Applique => fill && !open,
                _ => false,
            };
            if !cuttable && !covers_others {
                continue;
            }
            let b = geometry_bounds(s);
            let group = usize::from(moving[i]);
            // A second drag can start before the worker finishes the first
            // drop. The old plan still has holes at the first position.
            targets[i] = cuttable && s.stitches.is_none()
                && (previous.is_some_and(|p| p.restored[i])
                    || covers[1 - group].iter().any(|c| overlaps(&b, c)));
            if covers_others {
                covers[group].push(b);
            }
        }
        if !targets.iter().any(|&yes| yes) {
            return None;
        }
        let geometry = effective_geometry_for(
            shapes,
            &self.sew_order,
            opt,
            &mut HashMap::new(),
            &Kept::default(),
            |i| targets[i],
            |i, j| moving[i] == moving[j] && !shapes[j].params.hidden(),
        );

        // Replace whole fills, including their old travel around the holes.
        // Split shared color blocks before removing the affected stitches.
        let mut preview = Design {
            blocks: self.blocks.clone(),
            block_shapes: self.block_shapes.clone(),
            stitch_shapes: self.stitch_shapes.clone(),
            ..Default::default()
        };
        let mut rank = vec![0; shapes.len()];
        let mut fills = Vec::new();
        for (k, &i) in self.sew_order.iter().enumerate() {
            rank[i] = k;
            if !targets[i] {
                continue;
            }
            let s = &shapes[i];
            let pieces = shape_runs(s, &geometry[i], opt, &mut Vec::new(), None);
            let mut sewn: Vec<Block> = Vec::new();
            for (gi, group) in pieces.groups.into_iter().enumerate() {
                // (A blended fill's groups are in threads of their own.)
                let color = pieces.colors.iter().find(|c| c.0 == gi).map_or(s.color, |c| c.1);
                let runs = group
                    .into_iter()
                    .filter(|p| !p.pts.is_empty())
                    .map(|p| Run { pts: p.pts, trim_before: false });
                match sewn.last_mut() {
                    Some(b) if b.color == color => b.runs.extend(runs),
                    _ => sewn.push(Block { color, runs: runs.collect() }),
                }
            }
            sewn.retain(|b| !b.runs.is_empty());
            fills.extend(sewn.into_iter().map(|b| (b, vec![i])));
        }
        if fills.is_empty() {
            return None;
        }
        let replaced: Vec<_> = fills.iter().map(|(_, owners)| owners[0]).collect();
        preview.drop_shapes(&replaced);
        // A completely covered object has no block to replace.
        let mut blocks: Vec<_> = preview
            .blocks
            .into_iter()
            .zip(preview.block_shapes)
            .collect();
        blocks.extend(fills);
        blocks.sort_by_key(|(_, owners)| owners.first().map(|&i| rank[i]));
        (preview.blocks, preview.block_shapes) = blocks.into_iter().unzip();
        preview.stitch_shapes.clear();
        Some(DragPreview { plan: preview, restored: targets })
    }
}

fn effective_geometry_for(
    shapes: &[Shape],
    order: &[usize],
    opt: &PlanOptions,
    cache: &mut HashMap<u64, Geometry>,
    kept: &Kept,
    needed: impl Fn(usize) -> bool,
    cuts: impl Fn(usize, usize) -> bool,
) -> Vec<Geometry> {
    use std::hash::{Hash, Hasher};
    let mut out: Vec<Geometry> = shapes.iter().map(|s| s.geometry.clone()).collect();
    if !opt.remove_overlaps {
        return out;
    }
    let bounds: Vec<Bounds> = shapes
        .iter()
        .map(|s| geometry_bounds(s))
        .collect();
    // What each shape covers (a satin's coverage comes from its rails, so
    // it's worked out only for shapes that are actually on top of another),
    // normalized once for all the shapes under it.
    struct Cover {
        rings: Vec<Polyline>,
        bounds: Bounds,
        /// `rings` simplified, for where it's within reach whole.
        simple: std::sync::OnceLock<Vec<Polyline>>,
    }
    let geo_keys: Vec<u64> = shapes.iter().map(|s| geometry_key(&s.geometry)).collect();
    let cover_keys: Vec<u64> = shapes
        .iter()
        .zip(&geo_keys)
        .map(|(s, k)| {
            let mut h = hasher();
            k.hash(&mut h);
            let kind = s.params.kind.unwrap_or(Kind::Fill);
            kind.hash(&mut h);
            hash_fill_cover(&s.params, &mut h);
            if kind == Kind::Satin {
                s.params.hash_canonical(&mut h);
                (s.outline, s.part, &s.joined, s.is_stitched_area()).hash(&mut h);
                s.satin_guides.hash(&mut h);
            }
            h.finish()
        })
        .collect();
    let mut used = std::collections::HashSet::new();
    // What there's no answer for from last time: the shape, what it's kept
    // under and what's on top of it.
    let mut missing: Vec<(usize, u64, Vec<usize>)> = Vec::new();
    for (pos, &i) in order.iter().enumerate() {
        if !needed(i) {
            continue;
        }
        let s = &shapes[i];
        let Geometry::Fill { rule, .. } = &s.geometry else {
            continue;
        };
        // (Open rows are sewn whole, whatever's over them.)
        if match s.params.kind.unwrap_or(Kind::Fill) {
            Kind::Fill => false,
            Kind::Contour => s.params.contour_opens(),
            _ => true,
        } {
            continue;
        }
        let on_top: Vec<usize> = order[pos + 1..]
            .iter()
            .copied()
            .filter(|&j| cuts(i, j) && overlaps(&bounds[i], &bounds[j]))
            .collect();
        if on_top.is_empty() {
            continue;
        }
        let key = {
            let mut h = hasher();
            geo_keys[i].hash(&mut h);
            (*rule == FillRule::EvenOdd).hash(&mut h);
            opt.overlap.to_bits().hash(&mut h);
            for &j in &on_top {
                cover_keys[j].hash(&mut h);
            }
            h.finish()
        };
        used.insert(key);
        match cache.get(&key) {
            Some(g) => out[i] = g.clone(),
            None => missing.push((i, key, on_top)),
        }
    }
    // What covers those, then each cover tidied and each shape cut on its
    // own, shared among the cores.
    kept.satins_ahead(
        missing
            .iter()
            .flat_map(|(_, _, on_top)| on_top)
            .map(|&j| &shapes[j])
            .filter(|s| s.params.kind.unwrap_or(Kind::Fill) == Kind::Satin && !s.is_stitched_area()),
    );
    let mut asked = HashSet::new();
    let covers: Vec<(usize, (Vec<Polyline>, FillRule))> = missing
        .iter()
        .flat_map(|(_, _, on_top)| on_top)
        .filter(|&&j| asked.insert(j))
        .filter_map(|&j| Some((j, kept.coverage(&shapes[j])?)))
        .collect();
    let cover: HashMap<usize, Cover> = in_parallel(covers, |(j, (r, f))| {
        let rings = boolean::normalize(&r, f);
        let mut bounds = Bounds::empty();
        rings.iter().flatten().for_each(|&p| bounds.add(p));
        (j, Cover { rings, bounds, simple: std::sync::OnceLock::new() })
    })
    .into_iter()
    .collect();
    let left = in_parallel(missing, |(i, key, on_top)| {
        let Geometry::Fill { rings, rule } = &shapes[i].geometry else {
            return (i, key, shapes[i].geometry.clone());
        };
        let whole = || (i, key, shapes[i].geometry.clone());
        // Only what's on top within reach of this shape matters (clipping
        // first gives the same result, faster), and shrinking an outline
        // traced to a few hundredths of a millimetre by half a millimetre
        // doesn't need every one of its points.
        let reach = opt.overlap.abs() + 2.0;
        let (lo, hi) = (
            P::new(bounds[i].min.x - reach, bounds[i].min.y - reach),
            P::new(bounds[i].max.x + reach, bounds[i].max.y + reach),
        );
        let mut above: Vec<Vec<Polyline>> = Vec::new();
        for &j in &on_top {
            let Some(c) = cover.get(&j) else { continue };
            let b = &c.bounds;
            if b.is_empty() || b.min.x > hi.x || b.max.x < lo.x || b.min.y > hi.y || b.max.y < lo.y
            {
                continue;
            }
            let within = b.min.x >= lo.x && b.max.x <= hi.x && b.min.y >= lo.y && b.max.y <= hi.y;
            let piece = if within {
                c.simple
                    .get_or_init(|| boolean::simplify_rings(&c.rings, 0.5))
                    .clone()
            } else {
                boolean::simplify_rings(&boolean::clip_normalized_to_rect(&c.rings, lo, hi), 0.5)
            };
            if !piece.is_empty() {
                above.push(piece);
            }
        }
        if above.is_empty() {
            return whole();
        }
        let covered = boolean::simplify_rings(&boolean::union_normalized(&above), 0.5);
        let shrunk = boolean::offset(&covered, FillRule::EvenOdd, -opt.overlap);
        if shrunk.is_empty() {
            return whole();
        }
        // Scraps the cover leaves (under 1.5 mm²: specks between the
        // shapes on top, too small to sew) go. A ring the cover didn't
        // touch stays whatever its size: drawn that small (a letter's
        // counter, once the design is scaled down), it's sewn as it is
        // where nothing is on top of it.
        let ring_bounds = |r: &[P]| {
            let mut b = Bounds::empty();
            r.iter().for_each(|&q| b.add(q));
            b
        };
        let mut small: Option<Vec<(f64, Bounds)>> = None;
        let remaining: Vec<Polyline> = boolean::difference(rings, *rule, &shrunk)
            .into_iter()
            .filter(|r| {
                if r.len() < 3 {
                    return false;
                }
                let area = boolean::ring_area(r);
                if area > 150.0 {
                    return true;
                }
                let small = small.get_or_insert_with(|| {
                    boolean::normalize(rings, *rule)
                        .iter()
                        .map(|w| (boolean::ring_area(w), ring_bounds(w)))
                        .filter(|(a, _)| *a <= 160.0)
                        .collect()
                });
                let b = ring_bounds(r);
                small.iter().any(|(a, wb)| {
                    (a - area).abs() <= 0.01 * area + 0.1
                        && wb.min.dist(b.min) < 0.1
                        && wb.max.dist(b.max) < 0.1
                })
            })
            .collect();
        let cut = Geometry::Fill {
            rings: remaining,
            rule: FillRule::EvenOdd,
        };
        (i, key, cut)
    });
    for (i, key, g) in left {
        cache.insert(key, g.clone());
        out[i] = g;
    }
    // Forget shapes no longer there (or no longer under the same things).
    cache.retain(|k, _| used.contains(k));
    out
}

/// What planning keeps between runs, so a change re-plans only what it
/// touched: the overlap removal (each shape's redone only when its outline,
/// or the outlines and stitch types of what's sewn over it, change) and
/// each shape's stitches (redone only when that shape, its settings, or
/// what's sewn over it change).
#[derive(Default)]
pub struct PlanCache {
    overlaps: Option<(u64, Vec<Geometry>)>,
    /// Each shape's geometry after overlap removal, by what it depends on.
    overlap_shapes: HashMap<u64, Geometry>,
    runs: std::collections::HashMap<u64, (ShapeRuns, Vec<String>)>,
    /// Satins' columns, travel's hiding places and the orders of letters'
    /// columns (see [`Kept`]).
    kept: Kept,
    /// Which objects are over one another, for grouping colors.
    layered: Layered,
}

fn hasher() -> std::collections::hash_map::DefaultHasher {
    std::collections::hash_map::DefaultHasher::new()
}

/// A fingerprint of a geometry's every coordinate.
pub(crate) fn geometry_key(g: &Geometry) -> u64 {
    use std::hash::{Hash, Hasher};
    fn eat(h: &mut impl Hasher, pts: &[P]) {
        pts.len().hash(h);
        for p in pts {
            p.x.to_bits().hash(h);
            p.y.to_bits().hash(h);
        }
    }
    let mut h = hasher();
    match g {
        Geometry::Fill { rings, rule } => {
            0u8.hash(&mut h);
            (*rule == FillRule::EvenOdd).hash(&mut h);
            for r in rings {
                eat(&mut h, r);
            }
        }
        Geometry::Stroke { lines, width } => {
            1u8.hash(&mut h);
            width.to_bits().hash(&mut h);
            for (l, closed) in lines {
                closed.hash(&mut h);
                eat(&mut h, l);
            }
        }
    }
    h.finish()
}

/// Build the stitch plan. Consecutive shapes of the same color share a color block.
pub fn plan(name: &str, shapes: &[Shape], opt: &PlanOptions) -> Design {
    plan_cached(name, shapes, opt, &mut PlanCache::default())
}

/// [`plan`], reusing what `cache` kept from the last run where nothing it
/// depends on changed.
pub fn plan_cached(
    name: &str,
    shapes: &[Shape],
    opt: &PlanOptions,
    cache: &mut PlanCache,
) -> Design {
    // A hidden object isn't sewn: planned as one that's turned off (so
    // nothing under it is left out for it, and nothing travels under it).
    if shapes.iter().any(|s| s.params.hidden()) {
        let shown: Vec<Shape> = shapes
            .iter()
            .map(|s| {
                let mut s = s.clone();
                if s.params.hidden() {
                    s.params.kind = Some(Kind::Skip);
                }
                s
            })
            .collect();
        return plan_shown(name, &shown, opt, cache);
    }
    plan_shown(name, shapes, opt, cache)
}

fn plan_shown(name: &str, shapes: &[Shape], opt: &PlanOptions, cache: &mut PlanCache) -> Design {
    use std::hash::{Hash, Hasher};
    let geo_keys: Vec<u64> = shapes.iter().map(|s| geometry_key(&s.geometry)).collect();
    let layer_keys: Vec<u64> = shapes.iter().zip(&geo_keys).map(|(s, &k)| layer_key(s, k, &opt.fabric)).collect();
    let order = sew_order(shapes, opt, &layer_keys, &mut cache.layered);
    let kept = &cache.kept;
    kept.begin(shapes);
    // Hash only the `PlanOptions` fields that `shape_runs` actually reads
    // (`fabric`, `min_stitch`, `hat_order`), so changing routing, connect,
    // blend, trim, or overlap settings keeps cached shape stitches intact.
    let opt_key = {
        let mut h = hasher();
        let f = &opt.fabric;
        f.id.hash(&mut h);
        f.fill_spacing.to_bits().hash(&mut h);
        f.fill_len.to_bits().hash(&mut h);
        f.fill_pull.to_bits().hash(&mut h);
        f.fill_edge_walk.hash(&mut h);
        f.fill_underlay_spacing.to_bits().hash(&mut h);
        f.satin_spacing.to_bits().hash(&mut h);
        f.satin_pull.to_bits().hash(&mut h);
        f.satin_underlay_from.to_bits().hash(&mut h);
        f.run_len.to_bits().hash(&mut h);
        opt.min_stitch.to_bits().hash(&mut h);
        opt.hat_order.hash(&mut h);
        h.finish()
    };
    // Overlap removal depends on outlines, stitch types (a satin's coverage
    // on its settings too), the sewing order and the overlap options.
    let overlap_key = {
        let mut h = hasher();
        order.hash(&mut h);
        opt.remove_overlaps.hash(&mut h);
        opt.overlap.to_bits().hash(&mut h);
        for (s, k) in shapes.iter().zip(&geo_keys) {
            k.hash(&mut h);
            let kind = s.params.kind.unwrap_or(Kind::Fill);
            kind.hash(&mut h);
            if matches!(kind, Kind::Fill | Kind::Contour) {
                hash_fill_cover(&s.params, &mut h);
            }
            if kind == Kind::Satin {
                s.params.hash_canonical(&mut h);
                (s.outline, s.part, &s.joined, s.is_stitched_area()).hash(&mut h);
                s.satin_guides.hash(&mut h);
            }
        }
        h.finish()
    };
    if !matches!(&cache.overlaps, Some((k, g)) if *k == overlap_key && g.len() == shapes.len()) {
        let g = effective_geometry_cached(shapes, &order, opt, &mut cache.overlap_shapes, kept);
        cache.overlaps = Some((overlap_key, g));
    }
    let geometry = &cache.overlaps.as_ref().unwrap().1;
    let mut used = std::collections::HashSet::new();
    let mut design = Design {
        vp3_threads: HashMap::new(),
        applique_steps: HashMap::new(),
        name: name.to_string(),
        blocks: Vec::new(),
        per_shape: vec![0; shapes.len()],
        sew_order: order.clone(),
        notes: Vec::new(),
        block_shapes: Vec::new(),
        covered: shapes
            .iter()
            .zip(geometry)
            .map(|(s, g)| {
                matches!(
                    (&s.geometry, g),
                    (Geometry::Fill { rings: a, .. }, Geometry::Fill { rings: b, .. })
                        if !a.is_empty() && b.is_empty()
                )
            })
            .collect(),
        bridges: Vec::new(),
        blends: Vec::new(),
        routes: Vec::new(),
        stitch_shapes: Vec::new(),
        sample_jump_locks: Vec::new(),
        travels: Vec::new(),
        satin_columns: Vec::new(),
        arrivals: Vec::new(),
        marks: Vec::new(),
    };
    // What each shape covers and where it is, worked out when travel first
    // looks for cover.
    let covers: RefCell<Vec<Option<Covered>>> = RefCell::new(shapes.iter().map(|_| None).collect());
    // (The same as a thread crossing it asks what it lies on: see [`Backdrop`].)
    let grounds: RefCell<Vec<Option<Option<Arc<Banded>>>>> = RefCell::new(vec![None; shapes.len()]);
    let shape_bounds: RefCell<Option<Vec<Bounds>>> = RefCell::new(None);
    let mut cursor: Option<P> = None;
    // Set by the last object: cut before the next run, or pause before
    // the next object.
    let mut force_trim = false;
    // The object before says the thread isn't cut after it, and how it
    // goes on ([`Params::join`]): for the first piece of the next object
    // in the block.
    let mut join_next: Option<crate::params::Join> = None;
    let mut stop_next = false;
    // The last run sewn belongs to the object being sewn, so its outline
    // can be used to route travel within the same shape.
    let mut same_shape = false;
    // Up to where satin columns sewn as one satin (see [`joined_satin`])
    // have been sewn with the first of them.
    struct PlanEntry {
        start_pos: usize,
        pos: usize,
        si: usize,
        members: Vec<usize>,
        joined: Option<Shape>,
        key: u64,
    }
    let mut entries: Vec<PlanEntry> = Vec::new();
    let mut uncached: Vec<(usize, u64, Option<(u64, Option<std::sync::Arc<KeptSatin>>)>)> =
        Vec::new();
    let mut queued_keys: HashSet<u64> = HashSet::new();
    let mut joined_until = 0;
    for (pos, &si) in order.iter().enumerate() {
        if pos < joined_until {
            continue;
        }
        let start_pos = pos;
        let (members, joined) = match joined_satin(shapes, &order, pos, opt) {
            Some((members, shape)) => (members, Some(shape)),
            None => (vec![si], None),
        };
        joined_until = pos + members.len();
        // (What's sewn after it is what's after all of them.)
        let pos = joined_until - 1;
        let shape = joined.as_ref().unwrap_or(&shapes[si]);
        let shape_geometry = joined.as_ref().map_or(&geometry[si], |s| &s.geometry);
        if shape.params.kind == Some(Kind::Skip) {
            continue;
        }
        // This shape's stitches: kept from last time when its outline, what's
        // left of it after overlaps, its settings and the options are the same.
        let key = {
            let mut h = hasher();
            joined
                .as_ref()
                .map_or(geo_keys[si], |s| geometry_key(&s.geometry))
                .hash(&mut h);
            shape.joined.hash(&mut h);
            shape.satin_guides.hash(&mut h);
            shape.outline.hash(&mut h);
            shape.origin.x.to_bits().hash(&mut h);
            shape.origin.y.to_bits().hash(&mut h);
            geometry_key(shape_geometry).hash(&mut h);
            shape.params.hash_canonical(&mut h);
            shape.part.hash(&mut h);
            shape.stitches.as_ref().map(|s| s.key()).hash(&mut h);
            shape.photo.as_ref().map(|p| p.key()).hash(&mut h);
            // A tartan's default sett comes from the thread color, and a
            // meander's seed from the uid.
            shape.color.hash(&mut h);
            shape.uid.hash(&mut h);
            opt_key.hash(&mut h);
            h.finish()
        };
        used.insert(key);
        let entry_idx = entries.len();
        if !cache.runs.contains_key(&key) && queued_keys.insert(key) {
            let satin_info = (shape.params.kind == Some(Kind::Satin)
                && shape.stitches.is_none())
            .then(|| {
                let skey = satin_key(shape);
                (skey, kept.get_satin(skey))
            });
            uncached.push((entry_idx, key, satin_info));
        }
        entries.push(PlanEntry {
            start_pos,
            pos,
            si,
            members,
            joined,
            key,
        });
    }
    if !uncached.is_empty() {
        // The satins' columns first (each asked for once, however many
        // shapes are the same), then every shape's stitches.
        kept.satins_ahead(uncached.iter().filter(|(_, _, satin)| satin.is_some()).map(|(entry_idx, ..)| {
            let entry = &entries[*entry_idx];
            entry.joined.as_ref().unwrap_or(&shapes[entry.si])
        }));
        for (entry_idx, _, satin_info) in &mut uncached {
            if let Some((skey, slot @ None)) = satin_info {
                let ks = kept.get_satin(*skey).unwrap_or_else(|| {
                    let entry = &entries[*entry_idx];
                    let shape = entry.joined.as_ref().unwrap_or(&shapes[entry.si]);
                    let ks = std::sync::Arc::new(KeptSatin::new(shape));
                    kept.insert_satin(*skey, ks.clone());
                    ks
                });
                *slot = Some(ks);
            }
        }
        let known: HashSet<u64> =
            kept.travels.borrow().keys().chain(kept.grown.borrow().keys()).copied().collect();
        let computed = in_parallel(uncached, |(entry_idx, key, satin_info)| {
            let entry = &entries[entry_idx];
            let shape = entry.joined.as_ref().unwrap_or(&shapes[entry.si]);
            let shape_geometry = entry
                .joined
                .as_ref()
                .map_or(&geometry[entry.si], |s| &s.geometry);
            let mut notes = Vec::new();
            let (sr, new_satin) =
                shape_runs_guarded(shape, shape_geometry, opt, &mut notes, satin_info);
            let mut underway = Vec::new();
            if let Some((rings, rule)) = &sr.area
                && opt.travel_route > 0.0
                && sr.groups.iter().any(|g| g.len() > 1)
            {
                let past = hides_past(shape, opt);
                let (ring, grown) = (area_key(rings, *rule), grown_key(rings, *rule, past));
                let mut wanted = vec![(ring, true), (grown, false)];
                wanted.retain(|(key, _)| !known.contains(key));
                underway = in_parallel(wanted, |(key, is_ring)| {
                    if is_ring {
                        Underway::Ring(key, TravelRings::inset(rings, *rule))
                    } else {
                        Underway::Grown(key, Grown::new(rings, *rule, past))
                    }
                });
            }
            (key, sr, notes, new_satin, underway)
        });
        for (key, sr, notes, new_satin, underway) in computed {
            for made in underway {
                match made {
                    Underway::Ring(key, ring) => _ = kept.travels.borrow_mut().insert(key, Arc::new(ring)),
                    Underway::Grown(key, area) => _ = kept.grown.borrow_mut().insert(key, Arc::new(area)),
                }
            }
            if let Some((skey, ks)) = new_satin {
                kept.insert_satin(skey, ks);
            }
            cache.runs.insert(key, (sr, notes));
        }
    }
    for entry in entries {
        let PlanEntry {
            start_pos,
            pos,
            si,
            members,
            joined,
            key,
        } = entry;
        // (One whose stitches were edited by hand is sewn as manual
        // stitches are: nothing of its own type says where the thread may
        // go between its runs, or where it starts and ends.)
        let as_edited = shapes[si].stitches.is_some().then(|| {
            let mut s = shapes[si].clone();
            s.params.kind = Some(Kind::Manual);
            (s.params.start, s.params.end) = (None, None);
            s
        });
        let shape = as_edited.as_ref().or(joined.as_ref()).unwrap_or(&shapes[si]);
        // The fill's travel ring, worked out when a gap first needs it.
        let travel: std::cell::OnceCell<Arc<TravelRings>> = std::cell::OnceCell::new();
        // A tatami fill's rows sewn so far (when it's in several
        // sections): the way to the next section goes straight across the
        // fill only where that isn't over them.
        // (A satin whose shape couldn't all be columns has parts filled
        // the same way.)
        let is_tatami = matches!(
            shape.params.kind.unwrap_or(Kind::Fill),
            Kind::Fill | Kind::Satin
        );
        // (A contour in one spiral is cut into turns side by side wherever
        // the outline crosses it, and the thread between them shows on
        // those already sewn just as it does on a fill's rows.)
        let rows_show = is_tatami
            || (shape.params.kind == Some(Kind::Contour)
                && (shape.params.spiral == Some(true) || shape.params.contour_follow() == Follow::Circle));
        let fill_sewn: std::cell::RefCell<Rows> = std::cell::RefCell::default();
        let mut fill_sewing: Option<Vec<(P, P)>> = None;
        // Likewise where travel is out of sight (and, for a satin, how
        // many of its columns had been sewn when that was worked out).
        // (By the satin's columns sewn and where the thread is: an order is
        // tried out before it's sewn, from other places with other columns
        // done.)
        let mut zones: HashMap<(Vec<usize>, [u64; 2]), Ground> = HashMap::new();
        // (And where it's under what's sewn later, whatever this shape
        // has sewn: for a fill's travel over its own finished rows.)
        let mut later_zone: Option<Option<Arc<Zone>>> = None;
        // (A fill's own area is part of each of those: its fingerprint,
        // which a zone is found again by, taken when one's first asked for.)
        let area_print: std::cell::OnceCell<u64> = std::cell::OnceCell::new();
        // Under a fill's own stitches, if they're close enough to hide it.
        let own_hides = shape.params.kind.unwrap_or(Kind::Fill) == Kind::Fill
            && shape.params.fill_hides(&opt.fabric, HIDING_SPACING);
        // Or under a satin's own columns, which always are: the way to a
        // column and between its parts can run where it's about to sew
        // (worked out when a gap first needs it). Not where it has sewn:
        // travel through a column that's done would lie on top of it, a
        // line down the middle of the satin.
        let is_satin = shape.params.kind == Some(Kind::Satin);
        let satin_data: std::cell::OnceCell<std::sync::Arc<KeptSatin>> =
            std::cell::OnceCell::new();
        let authored = (is_satin && shape.guides().is_some())
            .then(|| satin_data.get_or_init(|| kept.satin(shape)));
        let guided_satin = authored.is_some_and(|s| s.guided);
        // A short hop between fallback columns can bridge the very slot
        // that ruled out the guided rows. Require a covered route there.
        // Explicit Connect and Blend choices still apply.
        let across_gap = authored.is_some_and(|s| s.across_gap);
        let clear_of_gap = |a: P, b: P| !across_gap || covered_satin_link(shape, a, b);
        let satin_sewn: std::cell::RefCell<Vec<usize>> = std::cell::RefCell::new(Vec::new());
        // (The column of the piece in hand: sewn once the way to it has
        // been found, which may be under it.)
        let mut satin_sewing: Option<usize> = None;
        // Whether the piece just sewn was of a part of the satin that's
        // filled instead: the thread leaves it as it leaves a fill, with
        // no hop over its rows taken for free.
        let left_fill = std::cell::Cell::new(false);
        let start_at = shape
            .params
            .start
            .and_then(|t| outline_at(&shape.geometry, t));
        let end_at = shape
            .params
            .end
            .and_then(|t| outline_at(&shape.geometry, t));
        // What a straight stitch between two of the shape's stitches is
        // hidden under: the outline, grown (see [`hides_past`]).
        let feathered = shape.params.fill_texture().feather_mm > 0.0;
        let grown = |(rings, rule): &(Vec<Polyline>, FillRule)| kept.grown(rings, *rule, hides_past(shape, opt));
        let covered: std::cell::OnceCell<Option<Arc<Grown>>> = std::cell::OnceCell::new();
        let (sr, notes) = cache.runs[&key].clone();
        let travel_area = || covered.get_or_init(|| sr.area.as_ref().map(grown)).as_deref();
        // A hop to the inset ring can itself draw a hook across the
        // fringe. Only attach automatic travel at solid row ends.
        let solid_ends = |a: P, b: P| {
            !feathered || travel_area().is_some_and(|g| g.inside(a) && g.inside(b))
        };
        design.notes.extend(notes.into_iter().map(|n| (si, n)));
        if sr.groups.iter().all(|g| g.is_empty()) {
            continue;
        }
        // (Fabric of its own to put in first. What the object before says
        // of the thread to the next one isn't for across a stop.)
        if shape.params.stops_before() {
            stop_next = true;
            join_next = None;
        }
        // (Its own thread, but for a gradient with none of it.)
        let first_color = sr
            .groups
            .iter()
            .position(|g| !g.is_empty())
            .and_then(|gi| sr.colors.iter().find(|c| c.0 == gi))
            .map_or(shape.color, |c| c.1);
        // Two separately placed files have no shared import-time stop.
        // Split before routing so no travel stitch joins distinct threads.
        let changed_thread = !opt.vp3_threads.is_empty()
            && design.blocks.last().zip(design.block_shapes.last()).is_some_and(|(b, v)| {
                // (The thread in the needle: a multicolor satin's last.)
                v.last().is_some_and(|&prev| opt.thread_in(&shapes[prev], b.color) != opt.thread_in(shape, first_color))
            });
        // (Nor does an appliqué's step from a file share its block.)
        let mark = |s: &Shape| opt.applique_marks.get(&s.id);
        let changed_step = !opt.applique_marks.is_empty()
            && design.block_shapes.last().and_then(|v| v.last()).is_some_and(|&prev| mark(&shapes[prev]) != mark(shape));
        if design.blocks.last().is_none_or(|b| b.color != first_color)
            || changed_thread
            || changed_step
            || (stop_next && design.blocks.last().is_some_and(|b| !b.runs.is_empty()))
        {
            design.blocks.push(Block {
                color: first_color,
                runs: Vec::new(),
            });
            design.block_shapes.push(Vec::new());
            design.stitch_shapes.push(Vec::new());
        }
        // Consume this request only at the first sewn piece, alongside any prior cut.
        force_trim |= shape.params.trim_before == Some(true);
        let last_group = sr.groups.iter().rposition(|g| !g.is_empty()).unwrap_or(0);
        // (A text whose letters say what the thread does after them.)
        let letter_marks: Option<&[LetterMark]> =
            opt.letters.iter().find(|l| l.0 == si).map(|l| l.1.as_slice());
        // (The letter the piece sewn before this one was of.)
        let mut letter_was: Option<usize> = None;
        let tops = sr.tops.clone();
        let links = sr.links;
        let end_at = end_at.filter(|_| !links.is_some_and(|l| l.ends_inside));
        // (The contour row sewn before this one: its part, and whether
        // it's a ring.)
        let mut row_was: Option<(usize, bool)> = None;
        // The object sewn next in the same thread, if nothing says to cut
        // before it: what it will cover (travel can run under that), and
        // where a line of it can begin.
        let next_at =
            (pos + 1..order.len()).find(|&k| shapes[order[k]].params.kind != Some(Kind::Skip));
        let next_reach: Option<(Cover, Vec<P>)> = next_at
            .map(|k| order[k])
            .filter(|&j| {
                opt.thread(&shapes[j]) == opt.thread(shape)
                    && sr.colors.is_empty()
                    && sr.stops.is_empty()
                    && shapes[j].params.trim_before != Some(true)
                    && !shapes[j].params.stops_before()
                    && shape.params.trim != Some(true)
                    && shape.params.stop != Some(true)
            })
            .map(|j| {
                let cover = covers.borrow_mut()[j]
                    .get_or_insert_with(|| Covered::new(kept.coverage(&shapes[j])))
                    .cover
                    .clone();
                let ends = match &shapes[j].geometry {
                    Geometry::Stroke { lines, .. } => lines
                        .iter()
                        .filter(|(l, _)| !l.is_empty())
                        .flat_map(|(l, _)| [l[0], *l.last().unwrap()])
                        .collect(),
                    Geometry::Fill { .. } => Vec::new(),
                };
                (cover, ends)
            });
        // Whether the next object can be reached from `p` without a cut:
        // a short hop from where it can begin or from what it will cover,
        // or a way to it under what's sewn later.
        let reaches_next = |p: P| -> bool {
            let Some((cover, ends)) = &next_reach else {
                return false;
            };
            let near = opt.max_jump_no_trim;
            let beside = match cover {
                Some((rings, rule)) => {
                    crate::geom::point_inside(rings, *rule, p)
                        || rings.iter().any(|r| dist_to_ring(r, p) <= near)
                }
                None => ends.iter().any(|e| e.dist(p) <= near),
            };
            if beside || opt.travel_route <= 0.0 {
                return beside;
            }
            let Some(at) = next_at else {
                return false;
            };
            let next = &shapes[order[at]];
            // (Under the next object itself only where its stitches hide
            // what's beneath them, as for travel within it.)
            let hides = match next.params.kind.unwrap_or(Kind::Fill) {
                Kind::Satin => true,
                Kind::Fill => next.params.fill_hides(&opt.fabric, HIDING_SPACING),
                _ => false,
            };
            // Where travel to it is out of sight: under it, and under
            // what's sewn after it.
            // (Its cover's fingerprint is kept with the plan's own copy.)
            let own = cover.as_ref().filter(|_| hides).map(|area| {
                let key = covers.borrow()[order[at]]
                    .as_ref()
                    .and_then(Covered::keyed)
                    .map_or_else(|| area_key(&area.0, area.1), |(_, key)| key);
                (area, key)
            });
            let zone = hidden_zone(
                shapes,
                &order,
                at,
                own,
                &[],
                p,
                opt.travel_route,
                &mut covers.borrow_mut(),
                &mut shape_bounds.borrow_mut(),
                kept,
            );
            let Some(zone) = zone else {
                return false;
            };
            // Somewhere the next object can begin: on each of its
            // outlines, or at a line's ends.
            let begins: Vec<P> = match cover {
                Some((rings, _)) => rings.iter().filter_map(|r| r.first().copied()).collect(),
                None => ends.clone(),
            };
            begins.iter().any(|&q| zone.joined(p, near, q))
        };
        // The stitches from the last run (ending at `prev`) to a piece
        // starting at `start`, when the thread needn't be cut between
        // them; and whether they're a bridge in the open.
        // (Which way the last travel it found was.)
        let how = std::cell::Cell::new(TravelHow::Across);
        // What's been sewn before this shape, the last first: what a
        // thread sewn across the open here would lie on (see `blends`).
        let sewn_under: std::cell::OnceCell<Vec<(Arc<Banded>, [u8; 3])>> = std::cell::OnceCell::new();
        // (And its own area, for a gap within it.)
        let own_ground: std::cell::OnceCell<Option<Banded>> = std::cell::OnceCell::new();
        // The way a gap can be sewn across because the thread blends into
        // what it crosses: straight if that fits, or else round by what
        // it's like in color (each stretch let go as far as its color
        // allows, and the whole way within that). Remembered: orders are
        // tried out from the same places over and over.
        let blend_ways: RefCell<HashMap<[i64; 5], Option<Vec<P>>>> = RefCell::new(HashMap::new());
        let blend_taken: RefCell<Option<Vec<P>>> = RefCell::new(None);
        let sewn_before = || {
            sewn_under.get_or_init(|| {
                order[..start_pos]
                    .iter()
                    .rev()
                    .filter(|&&j| shapes[j].params.kind != Some(Kind::Skip))
                    .filter_map(|&j| {
                        let banded = grounds.borrow_mut()[j]
                            .get_or_insert_with(|| {
                                let mut covers = covers.borrow_mut();
                                let (rings, rule) = covers[j]
                                    .get_or_insert_with(|| Covered::new(kept.coverage(&shapes[j])))
                                    .cover
                                    .as_ref()?;
                                Some(Arc::new(Banded::new(rings, *rule)))
                            })
                            .clone()?;
                        Some((banded, shapes[j].color))
                    })
                    .collect()
            })
        };
        let blends = |prev: P, start: P, same_shape: bool| -> Option<Vec<P>> {
            let gap = prev.dist(start);
            if opt.blend <= 0.0 || gap > opt.blend.max(opt.connect) {
                return None;
            }
            let key = [prev.x, prev.y, start.x, start.y, same_shape as u8 as f64]
                .map(|v| (v * 4.0).round() as i64);
            if let Some(hit) = blend_ways.borrow().get(&key) {
                return hit.clone();
            }
            let under = sewn_before();
            let own = own_ground
                .get_or_init(|| sr.area.as_ref().map(|(rings, rule)| Banded::new(rings, *rule)));
            let ground = Backdrop {
                under,
                // (Coming to it from another object, none of it is sewn
                // yet: there's nothing of its own to sew over.)
                own: own.as_ref().filter(|_| same_shape),
                cloth: opt.cloth,
                thread: shape.color,
            };
            let way = ground
                .least_seen(
                    prev,
                    start,
                    &|w| blend_reach(opt, w),
                    opt.blend.max(opt.connect),
                    1.0,
                )
                .map(|(line, _)| line);
            blend_ways.borrow_mut().insert(key, way.clone());
            way
        };
        // The lines a way round the shape is sewn along.
        let ways_round = |rings: &[Polyline], rule: FillRule| {
            if sr.links.is_some_and(|l| l.on_edge) {
                Arc::new(TravelRings::edge(rings, rule))
            } else {
                kept.travel_ring(rings, rule)
            }
        };
        let mut connect =
            |prev: P, start: P, force_trim: bool, same_shape: bool| -> (Option<Vec<P>>, bool) {
                let gap = prev.dist(start);
                how.set(TravelHow::Across);
                let solid = solid_ends(prev, start);
                let inside = solid
                    && gap <= opt.travel_inside
                    && travel_area().is_some_and(|g| g.segment_inside(prev, start, 2.0))
                    && (opt.over_sewn || fill_sewn.borrow().crossed_by(&[prev, start]) <= FEW_ROWS);
                let straight = || -> Vec<P> {
                    let n = (gap / 30.0).ceil() as usize;
                    (1..n)
                        .map(|i| prev.lerp(start, i as f64 / n as f64))
                        .collect()
                };
                if force_trim {
                    // Cut here, whatever's near.
                    return (None, false);
                }
                let short = gap <= opt.max_jump_no_trim && (!feathered || gap <= opt.min_stitch);
                if (short || inside) && (!same_shape || clear_of_gap(prev, start)) {
                    // Too short to matter, or straight across the fill.
                    return (Some(straight()), false);
                }
                let mut across: Option<Vec<P>> = None;
                // Within a fill: round the inside of its outline
                // (Ink/Stitch's underpath).
                if same_shape
                    && solid
                    && opt.travel_route > 0.0
                    && let Some((rings, rule)) = sr.area.as_ref()
                {
                    across = route_along(
                        travel.get_or_init(|| ways_round(rings, *rule)),
                        prev,
                        start,
                        opt.travel_route,
                    );
                    how.set(TravelHow::Edge);
                    // (Not over rows already sewn, there either: at the
                    // edge it shows less, but it shows.)
                    if rows_show
                        && !opt.over_sewn
                        && !fill_sewn.borrow().rows.is_empty()
                        && let Some(path) = &across
                        && over_sewn(
                            prev,
                            path,
                            start,
                            &fill_sewn.borrow(),
                            &mut later_zone,
                            || {
                                hidden_zone(
                                    shapes,
                                    &order,
                                    pos,
                                    None,
                                    &[],
                                    prev,
                                    opt.travel_route,
                                    &mut covers.borrow_mut(),
                                    &mut shape_bounds.borrow_mut(),
                                    kept,
                                )
                            },
                            0.0,
                        ) > FEW_ROWS
                    {
                        across = None;
                    }
                }
                // Or any way that's out of sight: through the fill (round its
                // holes, through its necks), under a satin's own columns and
                // under what's sewn later on top.
                if across.is_none() && opt.travel_route > 0.0 {
                    how.set(TravelHow::Under);
                    let mut sewn = satin_sewn.borrow().clone();
                    sewn.sort_unstable();
                    let key = (sewn, [prev.x.to_bits(), prev.y.to_bits()]);
                    if !zones.contains_key(&key) {
                        // The satin's columns still to sew; and its parts
                        // that are filled instead, whose rows hide what's
                        // under them as a fill's do (`parts`: with those,
                        // or the columns alone).
                        let ks = is_satin.then(|| satin_data.get_or_init(|| kept.satin(shape)));
                        let any_filled = ks.is_some_and(|k| k.filled.contains(&true));
                        let fill_hides = shape.params.fill_hides(&opt.fabric, HIDING_SPACING);
                        // (With a fingerprint of them, from each one's:
                        // the zone is found again by it.)
                        let still = |parts: bool| -> Option<((Vec<Polyline>, FillRule), u64)> {
                            use std::hash::{Hash, Hasher};
                            let ks = ks?;
                            let mut done = vec![false; ks.columns.len()];
                            for &c in satin_sewn.borrow().iter() {
                                if let Some(d) = done.get_mut(c) {
                                    *d = true;
                                }
                            }
                            let mut h = hasher();
                            let rings = ks
                                .columns
                                .iter()
                                .enumerate()
                                .filter(|(k, _)| {
                                    if ks.filled.get(*k).copied().unwrap_or(false) {
                                        parts && fill_hides
                                    } else {
                                        !done[*k]
                                    }
                                })
                                .flat_map(|(k, c)| {
                                    ks.column_keys[k].hash(&mut h);
                                    c.iter().cloned()
                                })
                                .collect();
                            Some(((rings, FillRule::NonZero), h.finish()))
                        };
                        let to_sew = still(true);
                        let own = if is_satin {
                            to_sew
                                .as_ref()
                                .filter(|((rings, _), _)| !rings.is_empty())
                                .map(|(area, key)| (area, *key))
                        } else {
                            sr.area.as_ref().filter(|_| own_hides).map(|area| {
                                (area, *area_print.get_or_init(|| area_key(&area.0, area.1)))
                            })
                        };
                        // (And its hairlines still to sew, wide enough to
                        // travel under.)
                        let thin: Vec<(&Polyline, u64)> = ks
                            .iter()
                            .flat_map(|k| k.thin.iter().zip(&k.thin_keys).enumerate())
                            .filter(|(k, _)| !satin_sewn.borrow().contains(k))
                            .filter_map(|(_, (ring, &key))| Some((ring.as_ref()?, key)))
                            .collect();
                        let ways = hidden_zone(
                            shapes,
                            &order,
                            pos,
                            own,
                            &thin,
                            prev,
                            opt.travel_route,
                            &mut covers.borrow_mut(),
                            &mut shape_bounds.borrow_mut(),
                            kept,
                        );
                        // What covers travel there once it's sewn: the
                        // same ground, but for the filled parts. Thread
                        // can run under one where its rows are still to
                        // come, but its rows already sewn aren't covered
                        // by anything.
                        let cover = if any_filled {
                            let columns = still(false);
                            hidden_zone(
                                shapes,
                                &order,
                                pos,
                                columns
                                    .as_ref()
                                    .filter(|((rings, _), _)| !rings.is_empty())
                                    .map(|(area, key)| (area, *key)),
                                &thin,
                                prev,
                                opt.travel_route,
                                &mut covers.borrow_mut(),
                                &mut shape_bounds.borrow_mut(),
                                kept,
                            )
                        } else {
                            ways.clone()
                        };
                        zones.insert(key.clone(), Ground { ways, cover });
                    }
                    let zone = &zones[&key];
                    across = zone.ways.as_ref().and_then(|z| {
                        z.route_from(prev, start, opt.travel_route, opt.max_jump_no_trim)
                    });
                    // A fill's rows hide what's sewn before them, not
                    // after: a way over rows already sewn is in plain
                    // sight, unless something sewn later covers it there.
                    // (For a satin, its own columns still to sew are such
                    // cover: what the way crosses under them, the last
                    // stitches of a column that butts into one, they hide.)
                    let mut own_zone = is_satin.then(|| zone.cover.clone());
                    if rows_show
                        && !opt.over_sewn
                        && !fill_sewn.borrow().rows.is_empty()
                        && let Some(path) = &across
                        && over_sewn(
                            prev,
                            path,
                            start,
                            &fill_sewn.borrow(),
                            if is_satin {
                                &mut own_zone
                            } else {
                                &mut later_zone
                            },
                            || {
                                hidden_zone(
                                    shapes,
                                    &order,
                                    pos,
                                    None,
                                    &[],
                                    prev,
                                    opt.travel_route,
                                    &mut covers.borrow_mut(),
                                    &mut shape_bounds.borrow_mut(),
                                    kept,
                                )
                            },
                            if is_satin { opt.max_jump_no_trim } else { 0.0 },
                        ) > FEW_ROWS
                    {
                        across = None;
                    }
                    // (And that hop no more across finished stitching than
                    // the checks would say shows: a column's stitches
                    // fanning into its tip are many in a little way.)
                    if is_satin
                        && let Some(path) = &across
                        && over_sewn(
                            prev,
                            path,
                            start,
                            &fill_sewn.borrow(),
                            &mut own_zone,
                            || None,
                            0.0,
                        ) >= crate::checks::EXPOSED_ROWS
                    {
                        across = None;
                    }
                    // (Leaving a filled part, nothing still to sew is
                    // taken to cover the way out over its rows: the
                    // columns' outlines reach past their stitches there.)
                    if is_satin
                        && left_fill.get()
                        && let Some(path) = &across
                        && over_sewn(
                            prev,
                            path,
                            start,
                            &fill_sewn.borrow(),
                            &mut Some(None),
                            || None,
                            0.0,
                        ) >= LEFT_FILL_ROWS
                    {
                        across = None;
                    }
                }
                if same_shape && across_gap && let Some(way) = &across {
                    let line = std::iter::once(prev).chain(way.iter().copied()).chain([start]);
                    if !line.clone().zip(line.skip(1)).all(|(a, b)| clear_of_gap(a, b)) {
                        across = None;
                    }
                }
                // Or in the open, where the document says gaps this short are
                // sewn across.
                if across.is_none() && gap <= opt.connect {
                    how.set(TravelHow::Open);
                    return (Some(straight()), true);
                }
                // Or where the thread doesn't show against what it crosses.
                if across.is_none()
                    && let Some(line) = blends(prev, start, same_shape)
                {
                    how.set(TravelHow::Blend);
                    let stretches: Vec<Polyline> = line.windows(2).map(|w| w.to_vec()).collect();
                    let way = sewn_along(&stretches);
                    *blend_taken.borrow_mut() = Some(line);
                    return (Some(way), false);
                }
                (across, false)
            };
        // What sewing a piece of group `gi` leaves for the way to the
        // next, from its stitches as planned (`pts`) and the satin's column
        // it's of (`column`, by its place among those that are columns):
        // the satin's part that's no longer ground for travel, the rows a
        // way may cross (a fill's or a satin's), and whether the thread
        // leaves a fill. (Sewing, and trying out an order: the same.)
        //
        // A satin's column, once sewn, is no longer somewhere for travel
        // to hide: the one the piece is of (its place among the satin's
        // parts, the filled ones too). Not the one a stitch of it lies in:
        // columns that overlap both have their stitches there. (A part
        // that's filled instead is many pieces, and stays ground for
        // travel while any is to come: where its rows are sewn, they're
        // counted.) Every section's rows, whether its group has others or
        // it's a part of its own: the next may be reached across it. And a
        // satin's columns are its last group, if it has any: every other
        // group is of a part that's filled.
        let after = |pts: &Polyline, column: Option<usize>, gi: usize, more: bool| {
            let part = column
                .filter(|_| is_satin && pts.len() >= 2)
                .and_then(|k| satin_data.get_or_init(|| kept.satin(shape)).by_column.get(k).copied())
                .filter(|i| !satin_sewn.borrow().contains(i));
            let rows =
                (more && rows_show && (gi == last_group || tops.contains(&gi)))
                    .then(|| straight_runs(pts));
            let left = is_satin && (gi != last_group || tops.contains(&gi));
            (part, rows, left)
        };
        // A satin column there's no way to that's out of sight (column
        // `c`, by its place among the satin's parts), but which begins
        // straight across its own ground from where the thread is (the
        // thread at one corner of the end it starts from, or a hop off it;
        // the column starting from the middle of that end): run to it
        // under the column itself, which is about to cover the way.
        let under_own = |prev: P, start: P, c: usize, same_shape: bool| -> Option<Vec<P>> {
            if !is_satin || opt.travel_route <= 0.0 || prev.dist(start) > satin::AUTO_MAX_WIDTH
                || (same_shape && !clear_of_gap(prev, start))
            {
                return None;
            }
            let cols = &satin_data.get_or_init(|| kept.satin(shape)).columns;
            let gap = prev.dist(start);
            let steps = (gap / 2.0).ceil().max(1.0) as usize;
            let on_it = |k: usize| {
                let p = prev.lerp(start, k as f64 / steps as f64);
                crate::geom::point_inside(&cols[c], FillRule::EvenOdd, p)
                    || cols[c].iter().any(|r| dist_to_ring(r, p) <= OWN_GROUND)
            };
            let reached = (0..=steps).find(|&k| on_it(k))?;
            (gap * reached as f64 / steps as f64 <= opt.max_jump_no_trim
                && (reached..=steps).all(on_it)
                // (The hop onto it over no more finished stitching than
                // the checks would say shows.)
                && fill_sewn
                    .borrow()
                    .crossed_by(&[prev, prev.lerp(start, reached as f64 / steps as f64)])
                    < crate::checks::EXPOSED_ROWS)
                .then(|| {
                    let n = (gap / 30.0).ceil() as usize;
                    (1..n)
                        .map(|i| prev.lerp(start, i as f64 / n as f64))
                        .collect()
                })
        };
        // A column of a line turned round its corners in columns (see
        // [`cornered_line`]), sewn from its far end: the way to there down
        // its own middle, under the stitches it's about to be given, as
        // its underlay is. (`pts`: the piece as it'll be sewn, the first
        // `under` of them underlay; it's sewn out along its underlay and
        // back in its top stitching, so it leaves the thread where it
        // took it up, and the next column begins at its other end. A way
        // however long: none of it shows. Without it the thread was cut
        // at each side longer than a hidden way may be, `travel_route`.)
        let cornered_shape = is_satin && cornered_line(shape);
        let along_own = |prev: P, pts: &[P], under: usize, c: usize, same_shape: bool| -> Option<Vec<P>> {
            if !cornered_shape || under == 0 || pts.len() < under + 4 {
                return None;
            }
            let top = &pts[under..];
            if top[top.len() - 1].dist(pts[0]) > satin::AUTO_MAX_WIDTH {
                return None;
            }
            let mut way = under_own(prev, top[0], c, same_shape)?;
            // Sample the rails before the top is split into shorter stitches.
            // Midpoints of the split pieces would zigzag across the column.
            let (rails, _) = satin_data.get()?.sewn.get(c)?.as_ref().ok()?;
            let mut middle: Vec<_> = satin::pairs(rails, 30.0)
                .into_iter().map(|(a, b)| a.lerp(b, 0.5)).collect();
            if middle.first()?.dist(pts[0]) < middle.last()?.dist(pts[0]) {
                middle.reverse();
            }
            // The approach and the turn into the underlay may be off-center.
            for q in middle.into_iter().chain([pts[0]]) {
                let p = way.last().copied().unwrap_or(prev);
                let n = (p.dist(q) / 30.0).ceil() as usize;
                way.extend((1..n).map(|k| p.lerp(q, k as f64 / n as f64)));
                way.push(q);
            }
            way.pop(); // The underlay supplies its own first point.
            Some(way)
        };
        // The groups in sewing order: one after another, or (a fill in
        // separate parts, with no start or end point to honour) part by
        // part, each part's groups together, nearest part next.
        let mut queue: std::collections::VecDeque<(usize, Vec<Piece>)> =
            std::collections::VecDeque::new();
        let mut parts: Vec<Vec<(usize, Vec<Piece>)>> = Vec::new();
        // (And what each of them can begin within.)
        let mut boxes: Vec<Bounds> = Vec::new();
        // The lines of a text still to sew, each in its parts.
        let mut lines: std::collections::VecDeque<Vec<Vec<(usize, Vec<Piece>)>>> =
            std::collections::VecDeque::new();
        let mut lines_begun = 0;
        // Plan all the groups of one line (including its underlay) before
        // starting the next. Keep the original group indices and column ids
        // so directional stitching and travel still work within each line.
        if let Some(marks) = letter_marks.filter(|m| m.iter().any(|g| g.line != m[0].line))
            && sr.colors.is_empty() && sr.stops.is_empty()
        {
            let mut by_line = std::collections::BTreeMap::new();
            for (gi, group) in sr.groups.into_iter().enumerate() {
                for (i, mut piece) in group.into_iter().enumerate() {
                    let k = letter_at(marks, middle(&piece.pts)).unwrap_or(0);
                    piece.glyph = Some(k);
                    let island = sr.islands.get(gi).map_or(0, |of| of[i]);
                    by_line.entry(marks[k].line).or_insert_with(Vec::new).push((gi, island, piece));
                }
            }
            // As for a fill in parts below: each part's underlay and top
            // together, but for a line sewn from the start point or to
            // the end point.
            let last = by_line.len() - 1;
            for (n, pieces) in by_line.into_values().enumerate() {
                let whole = (n == 0 && start_at.is_some()) || (n == last && end_at.is_some());
                let mut islands: std::collections::BTreeMap<usize, Vec<(usize, Vec<Piece>)>> =
                    std::collections::BTreeMap::new();
                for (gi, island, piece) in pieces {
                    let part = islands.entry(if whole { 0 } else { island }).or_default();
                    match part.last_mut() {
                        Some((g, pieces)) if *g == gi => pieces.push(piece),
                        _ => part.push((gi, vec![piece])),
                    }
                }
                lines.push_back(islands.into_values().collect());
            }
        } else if !sr.islands.is_empty() && start_at.is_none() && end_at.is_none() {
            let own = sr.first_thread();
            for (gi, (group, of)) in sr.groups.into_iter().zip(&sr.islands).enumerate() {
                // (A blend's other threads: each over the whole of it, once
                // every part has its underlay and its own.)
                if gi >= own {
                    lines.push_back(vec![vec![(gi, group)]]);
                    continue;
                }
                for (piece, &k) in group.into_iter().zip(of) {
                    if parts.len() <= k {
                        parts.resize_with(k + 1, Vec::new);
                    }
                    match parts[k].last_mut() {
                        Some((g, pieces)) if *g == gi => pieces.push(piece),
                        _ => parts[k].push((gi, vec![piece])),
                    }
                }
            }
            parts.retain(|p| !p.is_empty());
        } else {
            queue.extend(sr.groups.into_iter().enumerate());
        }
        loop {
            if queue.is_empty() && parts.is_empty()
                && let Some(line) = lines.pop_front()
            {
                parts = line;
                lines_begun += 1;
            }
            // (Of a text's lines, the first begins at the start point, and
            // the last finishes at the end point.)
            let start_at = start_at.filter(|_| lines_begun <= 1);
            let end_at = end_at.filter(|_| lines.is_empty());
            if queue.is_empty() && !parts.is_empty() {
                if boxes.len() != parts.len() {
                    boxes = parts.iter().map(|part| begins_within(&part[0].1)).collect();
                }
                let next = cursor.map_or(0, |here| {
                    // How near a part comes, and where.
                    let reach = |part: &Vec<(usize, Vec<Piece>)>| -> (f64, P) {
                        part[0]
                            .1
                            .iter()
                            .flat_map(|piece| {
                                let (d, at) = piece.nearest_start(here);
                                std::iter::once((d, piece.pts[at]))
                                    .chain(piece.alt.as_ref().map(|alt| (here.dist(alt[0]), alt[0])))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .unwrap_or((f64::INFINITY, here))
                    };
                    let near = nearest_few(NEXT_TRIED, &boxes, here, |i| [reach(&parts[i])]);
                    // The nearest the thread gets to out of sight, of the
                    // nearest few (as for the pieces of one, below).
                    if near.len() > 1 && !force_trim && design.blocks.last().is_some_and(|b| !b.runs.is_empty()) {
                        let taken = blend_taken.borrow().clone();
                        let uncut = near.iter().find(|n| {
                            let (way, shows) = connect(here, n.2, false, true);
                            way.is_some() && !shows
                        });
                        *blend_taken.borrow_mut() = taken;
                        if let Some(n) = uncut {
                            return n.1;
                        }
                    }
                    near.first().map_or(0, |n| n.1)
                });
                boxes.swap_remove(next);
                queue.extend(parts.swap_remove(next));
            }
            let Some((gi, mut group)) = queue.pop_front() else {
                break;
            };
            // The group's thread: the object's, unless the group names one.
            let group_color = sr
                .colors
                .iter()
                .find(|(g, _)| *g == gi)
                .map(|(_, c)| *c)
                .unwrap_or(shape.color);
            let stop_here = sr.stops.contains(&gi);
            // (A thread of a gradient's with no rows needs no block.)
            if group.is_empty() && !stop_here && !sr.colors.is_empty() {
                continue;
            }
            let last_nonempty = design.blocks.last().is_some_and(|b| !b.runs.is_empty());
            if (stop_here && last_nonempty)
                || design.blocks.last().is_none_or(|b| b.color != group_color)
            {
                // A machine stop (same thread, new block) or a change of thread.
                design.blocks.push(Block {
                    color: group_color,
                    runs: Vec::new(),
                });
                design.block_shapes.push(Vec::new());
                design.stitch_shapes.push(Vec::new());
            }
            let bs = design.block_shapes.last_mut().unwrap();
            for &m in &members {
                if !bs.contains(&m) {
                    bs.push(m);
                }
            }
            let block_index = design.blocks.len() - 1;
            let block = design.blocks.last_mut().unwrap();
            // Where the needle comes into this group from.
            let entry = if gi == 0 { start_at.or(cursor) } else { cursor };
            // The object's end point: in its last group, the piece that can
            // end nearest it is kept for last, and sewn so it does. (Of
            // pieces that end about as near, as a fill's two halves sewn
            // toward it do, the one that begins furthest from where the
            // needle comes in: the other is sewn first, on the way.)
            let mut ender = (gi == last_group).then_some(end_at).flatten().map(|e| {
                let ends: Vec<(usize, f64, bool, f64)> = group
                    .iter()
                    .enumerate()
                    .map(|(i, piece)| {
                        let d = piece.pts.last().map_or(f64::INFINITY, |q| q.dist(e));
                        let d_alt = piece
                            .alt
                            .as_ref()
                            .and_then(|a| a.last())
                            .map_or(f64::INFINITY, |q| q.dist(e));
                        if piece.ring {
                            // A ring ends where it starts: nearest vertex to e.
                            (i, piece.nearest_start(e).0, false, 0.0)
                        } else {
                            let alt = d_alt < d;
                            // (A satin's column the end point is partway
                            // along finishes there: see [`sewn_toward`].)
                            let nearest = if is_satin && piece.column.is_some() {
                                finishes_from(piece, e)
                            } else {
                                d.min(d_alt)
                            };
                            let begins = if alt {
                                piece.alt.as_ref().and_then(|a| a.first())
                            } else {
                                piece.pts.first()
                            };
                            let far = match (entry, begins) {
                                (Some(f), Some(&b)) => f.dist(b),
                                _ => 0.0,
                            };
                            (i, nearest, alt, far)
                        }
                    })
                    .collect();
                let nearest = ends.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
                ends.iter()
                    .filter(|x| x.1 <= nearest + END_TIE)
                    .max_by(|a, b| a.3.total_cmp(&b.3).then(b.1.total_cmp(&a.1)))
                    .map(|&(i, _, alt, _)| (i, alt))
                    .unwrap_or((0, false))
            });
            let mut first = gi == 0;
            // A fill's sections, where going to the nearest each time
            // would take the thread over rows already sewn: the order
            // (and which way each is sewn) that doesn't.
            let mut planned = false;
            // A satin's columns, likewise: a column that ends against the
            // side of another is sewn before it, so the thread goes on
            // under the one still to come instead of being cut.
            //
            // The search counts cuts quickly, by which columns touch; the
            // sewing below finds its way by the travel it routes. So each
            // order it finds is tried out as it would be sewn, the search
            // told what each of its steps came to (cut or not, whatever it
            // had counted), and run again while it's learning something
            // and its count was wrong (lazy constraint generation).
            // Whichever of the orders found sews with fewest cuts is sewn,
            // going to the nearest piece each time among them (first, on a
            // tie): what's sewn is what was tried out.
            // (What the last piece of the group before left being sewn is
            // sewn by now: the orders tried out begin from that, as the
            // sewing below does.)
            if let Some(c) = satin_sewing.take() {
                satin_sewn.borrow_mut().push(c);
            }
            if let Some(rows) = fill_sewing.take() {
                fill_sewn.borrow_mut().extend(rows);
            }
            // (With an end point, the column it's on comes last: the order's
            // of the others. Not of a line turned round its corners, whose
            // columns come as they go round it, nor of linked letters, each
            // of which is left where the next begins.)
            let kept_last = ender.filter(|&(i, _)| {
                !guided_satin
                    && !cornered_shape
                    && joined.is_none()
                    && group[i].column.is_some()
                    && !letter_marks.is_some_and(|marks| marks.iter().any(|m| m.link_reach().is_some()))
            });
            let columns = if is_satin
                && gi == last_group
                && sr.colors.is_empty()
                && start_at.is_none()
                && (end_at.is_none() || kept_last.is_some())
                && group.len() >= 2
            {
                let ks = satin_data.get_or_init(|| kept.satin(shape));
                let from = cursor.filter(|_| !block.runs.is_empty() && !force_trim);
                // (With an end point it's left there, whatever the order.)
                let reach = (next_reach.is_some() && lines.is_empty() && kept_last.is_none())
                    .then_some(&reaches_next as &dyn Fn(P) -> bool);
                let drawn = joined.is_some() || ks.guided;
                // (A linked text's letters: the glyph each piece is of, by
                // where the middle of its stitches is, as sewing tells
                // them; and how far on from each the thread may go uncut.)
                let link_of: Option<(Vec<Option<usize>>, Vec<Option<f64>>)> = letter_marks
                    .filter(|marks| marks.iter().any(|m| m.link_reach().is_some()))
                    .map(|marks| {
                        let glyph = group.iter().map(|piece| letter_at(marks, middle(&piece.pts))).collect();
                        (glyph, marks.iter().map(LetterMark::link_reach).collect())
                    });
                let linked = link_of.as_ref().map(|(glyph, reach)| Linked { glyph, reach });
                // (Whether the thread goes on uncut from piece `a` to piece
                // `b` by Link Letters: from one letter to another, where
                // they come near enough to be joined (see [`link_pieces`]).
                // Each oriented pair worked out once.)
                let can_split_style = !matches!(
                    shape.params.satin_style(),
                    crate::stitch::satin::SatinStyle::Zigzag | crate::stitch::satin::SatinStyle::SStitch
                );
                let piece_bounds: Vec<Bounds> = if linked.is_some() {
                    group
                        .iter()
                        .map(|p| {
                            // (Either way round, as the hop is asked for both.)
                            let mut b = Bounds::empty();
                            for &pt in p.sewn.as_deref().unwrap_or(&p.pts) {
                                b.add(pt);
                            }
                            for &pt in p.alt_sewn.as_deref().or(p.alt.as_deref()).unwrap_or(&[]) {
                                b.add(pt);
                            }
                            b
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let near_pairs: RefCell<HashMap<(usize, bool, usize, bool), bool>> = RefCell::new(HashMap::new());
                let link_hop = |a: usize, ta: bool, b: usize, tb: bool| -> bool {
                    let Some(l) = linked else { return false };
                    let (Some(ga), gb) = (l.glyph[a], l.glyph[b]) else { return false };
                    let Some(reach) = l.reach[ga].filter(|_| Some(ga) != gb) else { return false };
                    if !bounds_within(&piece_bounds[a], &piece_bounds[b], reach) {
                        return false;
                    }
                    *near_pairs.borrow_mut().entry((a, ta, b, tb)).or_insert_with(|| {
                        let oriented = |idx: usize, turned: bool| -> (&[P], usize, bool) {
                            let p = &group[idx];
                            if turned && p.alt.is_some() {
                                (
                                    p.alt_sewn.as_deref().or(p.alt.as_deref()).unwrap_or(&p.pts),
                                    p.under.1,
                                    p.column.is_some() && can_split_style,
                                )
                            } else {
                                (
                                    p.sewn.as_deref().unwrap_or(&p.pts),
                                    p.under.0,
                                    p.column.is_some() && can_split_style,
                                )
                            }
                        };
                        let (sa, ua, col_a) = oriented(a, ta);
                        let (sb, ub, col_b) = oriented(b, tb);
                        if sa.len() < 2 || sb.len() < 2 {
                            return false;
                        }
                        let r2 = reach * reach;
                        let mut ba = Bounds::empty();
                        sa.iter().for_each(|&p| ba.add(p));
                        let mut bb = Bounds::empty();
                        sb.iter().for_each(|&p| bb.add(p));
                        if !bounds_within(&ba, &bb, reach) {
                            return false;
                        }
                        let exit_range = if col_a { ua.max(2)..sa.len().saturating_sub(4) } else { 0..0 };
                        let entry_range = if col_b { ub.max(1)..sb.len().saturating_sub(1) } else { 0..0 };
                        let exits: Vec<P> = std::iter::once(sa[sa.len() - 1])
                            .chain(exit_range.map(|j| sa[j + 1]))
                            .filter(|p| {
                                p.x >= bb.min.x - reach
                                    && p.x <= bb.max.x + reach
                                    && p.y >= bb.min.y - reach
                                    && p.y <= bb.max.y + reach
                            })
                            .collect();
                        if exits.is_empty() {
                            return false;
                        }
                        let entries: Vec<P> = std::iter::once(sb[0])
                            .chain(sb.get(entry_range).unwrap_or(&[]).iter().copied())
                            .filter(|q| {
                                q.x >= ba.min.x - reach
                                    && q.x <= ba.max.x + reach
                                    && q.y >= ba.min.y - reach
                                    && q.y <= ba.max.y + reach
                            })
                            .collect();
                        if entries.is_empty() {
                            return false;
                        }
                        if exits.len() * entries.len() <= 256 {
                            for p in exits {
                                if entries.iter().any(|&q| {
                                    let d = p - q;
                                    d.x * d.x + d.y * d.y <= r2
                                }) {
                                    return true;
                                }
                            }
                            return false;
                        }
                        let cell = reach.max(1.0);
                        let mut grid: HashMap<(i64, i64), Vec<P>> = HashMap::new();
                        for q in entries {
                            let k = ((q.x / cell).floor() as i64, (q.y / cell).floor() as i64);
                            grid.entry(k).or_default().push(q);
                        }
                        for p in exits {
                            let (cx, cy) = ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
                            for dx in -1..=1 {
                                for dy in -1..=1 {
                                    let Some(pts) = grid.get(&(cx + dx, cy + dy)) else { continue };
                                    if pts.iter().any(|&q| {
                                        let d = p - q;
                                        d.x * d.x + d.y * d.y <= r2
                                    }) {
                                        return true;
                                    }
                                }
                            }
                        }
                        false
                    })
                };
                // An order as it'd be sewn: its cuts, and which of its
                // steps are cut (by their places in it). As the loop below
                // sews it: each piece as planned and as sewn, and what
                // sewing it leaves (`after`) taken in where the loop takes
                // it in; all put back as it was after.
                let mut try_out = |order: &PieceOrder| -> (usize, Vec<usize>) {
                    let done = satin_sewn.borrow().clone();
                    let rows = fill_sewn.borrow().rows.len();
                    let left = left_fill.get();
                    let mut prev = from;
                    let mut prev_piece: Option<(usize, bool)> = None;
                    let mut cut_at = Vec::new();
                    for (k, &(i, turned, leave)) in order.iter().enumerate() {
                        let piece = &group[i];
                        let (mut planned, mut sewn) = if turned {
                            (
                                piece.alt.clone().unwrap_or_else(|| piece.pts.clone()),
                                piece.alt_sewn.clone(),
                            )
                        } else {
                            (piece.pts.clone(), piece.sewn.clone())
                        };
                        if let Some(to) = leave {
                            planned.push(to);
                            if let Some(sewn) = &mut sewn {
                                sewn.push(to);
                            }
                        }
                        let (part, rows, left) = after(&planned, piece.column.map(|(c, _)| c), gi, true);
                        left_fill.set(left);
                        let mut pts = sewn.unwrap_or(planned);
                        if !dedupe_sewable(&mut pts, opt.min_stitch) {
                            pts.clear();
                        }
                        if let Some(p) = prev
                            && let Some(&start) = pts.first()
                            && connect(p, start, false, k > 0 || same_shape).0.is_none()
                            && part.is_none_or(|c| under_own(p, start, c, k > 0 || same_shape).is_none())
                            && part.is_none_or(|c| {
                                let under = if turned { piece.under.1 } else { piece.under.0 };
                                along_own(p, &pts, under, c, k > 0 || same_shape).is_none()
                            })
                            && !prev_piece.is_some_and(|(a, ta)| link_hop(a, ta, i, turned))
                        {
                            cut_at.push(k);
                        }
                        if !pts.is_empty() {
                            prev_piece = Some((i, turned));
                        }
                        satin_sewn.borrow_mut().extend(part);
                        fill_sewn.borrow_mut().extend(rows.into_iter().flatten());
                        prev = pts.last().copied().or(prev);
                    }
                    let missed = reach.is_some_and(|f| prev.is_some_and(|p| !f(p)));
                    *satin_sewn.borrow_mut() = done;
                    fill_sewn.borrow_mut().truncate(rows);
                    left_fill.set(left);
                    (cut_at.len() + missed as usize, cut_at)
                };
                let mut known: HashMap<Step, bool> = HashMap::new();
                let mut best: Option<(usize, PieceOrder)> = None;
                let (mut expected, mut searches) = (None, 0);
                // (The steps those searches took between them.)
                let mut searched = 0;
                if let Some(((last, alt), e)) = kept_last.zip(end_at) {
                    let others: Vec<usize> = (0..group.len()).filter(|&i| i != last).collect();
                    // (From either end, where it's sewn toward the end point
                    // from both; else the way that ends there.)
                    let ways: &[bool] = match (&group[last].alt, alt) {
                        (None, _) => &[false],
                        (Some(_), _) if sewn_toward(&group[last], false, e, opt.min_stitch).is_some() => &[false, true],
                        (Some(_), false) => &[false],
                        (Some(_), true) => &[true],
                    };
                    // An order of the others tried out, then that one: its
                    // cuts and where. The fewest so far is kept.
                    let mut consider = |order: PieceOrder| -> (usize, Vec<usize>) {
                        let mut fewest = (usize::MAX, Vec::new());
                        for &turned in ways {
                            let mut order = order.clone();
                            order.push((last, turned, None));
                            let tried = try_out(&order);
                            if best.as_ref().is_none_or(|b| tried.0 < b.0) {
                                best = Some((tried.0, order));
                            }
                            if tried.0 < fewest.0 {
                                fewest = tried;
                            }
                        }
                        fewest
                    };
                    // Going to the nearest each time, then the orders a
                    // search finds that leave the thread beside that one.
                    let mut left = others.clone();
                    let mut here = from.unwrap_or(group[left[0]].pts[0]);
                    let mut nearest: PieceOrder = Vec::with_capacity(group.len());
                    while !left.is_empty() {
                        let begins = |i: usize| {
                            let alt = group[i].alt.as_ref().map(|alt| (here.dist(alt[0]), true));
                            std::iter::once((here.dist(group[i].pts[0]), false)).chain(alt)
                        };
                        let Some((k, turned)) = (0..left.len())
                            .flat_map(|k| begins(left[k]).map(move |(d, turned)| (d, k, turned)))
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .map(|(_, k, turned)| (k, turned))
                        else {
                            break;
                        };
                        let i = left.remove(k);
                        let sewn = group[i].alt.as_ref().filter(|_| turned).unwrap_or(&group[i].pts);
                        here = sewn.last().copied().unwrap_or(here);
                        nearest.push((i, turned, None));
                    }
                    let mut fewest = consider(nearest).0;
                    if let [i] = others[..] {
                        for turned in [false, true] {
                            if fewest > 0 && (!turned || group[i].alt.is_some()) {
                                fewest = fewest.min(consider(vec![(i, turned, None)]).0);
                            }
                        }
                    } else if fewest > 0 {
                        let ground = group[last].column.and_then(|(c, _)| ks.columns.get(*ks.by_column.get(c)?));
                        let beside = |p: P| {
                            ground.is_some_and(|rings| {
                                crate::geom::point_inside(rings, FillRule::EvenOdd, p)
                                    || rings.iter().any(|r| dist_to_ring(r, p) <= opt.max_jump_no_trim)
                            })
                        };
                        let pieces: Vec<Piece> = others.iter().map(|&i| group[i].clone()).collect();
                        let prep = ColumnOrderPrep::new(&pieces, ks, from, opt, drawn);
                        for _ in 0..ORDER_SEARCHES {
                            let Some(plan) = prep.as_ref().and_then(|p| p.plan(Some(&beside), &known, kept, None))
                            else {
                                break;
                            };
                            let (cuts, cut_at) =
                                consider(plan.order.iter().map(|&(k, turned, to)| (others[k], turned, to)).collect());
                            let mut learned = false;
                            for (k, &step) in plan.steps.iter().enumerate() {
                                learned |= known.insert(step, cut_at.contains(&k)).is_none();
                            }
                            fewest = fewest.min(cuts);
                            (expected, searches) = (Some(plan.expected), searches + 1);
                            searched += plan.searched;
                            // (As the search with no end point, below.)
                            if fewest == 0
                                || pieces.len() > SEARCH_COLUMNS
                                || cuts == plan.expected
                                || !learned
                                || searched >= ORDER_SEARCH_STEPS
                            {
                                break;
                            }
                        }
                    }
                }
                // A line turned round its corners in columns: they come
                // in the order they go round it, each beginning where the
                // one before ends, so there's no order to search for. One
                // after another, each sewn from its far end and so left at
                // the corner the next begins from (see `along_own`); or
                // the other way round the line, whichever cuts less from
                // where the thread is. (The search goes by which columns
                // touch: it cut the thread at each long side, at every
                // corner of a line with many, and took seconds over it.)
                // (Between one line and the next there is: an outline of
                // many, or many outlines, begins each where the thread
                // is nearest. With no corners in any, it's all search.)
                let of_lines = if cornered_shape && group.iter().all(|p| p.column.is_some() && p.alt.is_some()) {
                    columns_of_lines(shape)
                } else {
                    Vec::new()
                };
                if of_lines.iter().any(|&(n, _)| n > 1) {
                    let mut round: Vec<usize> = (0..group.len()).collect();
                    round.sort_by_key(|&i| group[i].column.map(|(c, _)| c));
                    // (Each the way round that leaves the thread at the
                    // corner it shares with the next: sewn from there and
                    // back, if it has underlay; from its other end, if
                    // it's too short for any.)
                    let ends = |i: usize| {
                        let p = &group[i];
                        let (a, b) = (p.sewn.as_ref().unwrap_or(&p.pts), p.alt_sewn.as_ref().or(p.alt.as_ref()));
                        let b = b.unwrap_or(a);
                        [a[0], a[a.len() - 1], b[0], b[b.len() - 1]]
                    };
                    let shared = |i: usize, j: usize| {
                        let theirs = ends(j);
                        let far = |q: &P| theirs.iter().map(|t| t.dist(*q)).fold(f64::INFINITY, f64::min);
                        ends(i).into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or_default()
                    };
                    let chain = |order: &[usize]| -> PieceOrder {
                        (0..order.len())
                            .map(|k| {
                                let i = order[k];
                                let [_, plain, _, turned] = ends(i);
                                let turn = if k + 1 < order.len() {
                                    let to = shared(i, order[k + 1]);
                                    turned.dist(to) < plain.dist(to)
                                } else {
                                    let from = shared(i, order[k - 1]);
                                    turned.dist(from) > plain.dist(from)
                                };
                                (i, turn, None)
                            })
                            .collect()
                    };
                    let on = chain(&round);
                    round.reverse();
                    let back = chain(&round);
                    let (on_cuts, back_cuts) = (try_out(&on).0, try_out(&back).0);
                    let mut fewest = if back_cuts < on_cuts { (back_cuts, back) } else { (on_cuts, on) };
                    // (Each line's columns, both ways round it.)
                    let line_of: Vec<usize> =
                        of_lines.iter().enumerate().flat_map(|(l, &(n, _))| std::iter::repeat_n(l, n)).collect();
                    let mut lines_of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
                    for &i in round.iter().rev() {
                        if let Some(l) = group[i].column.and_then(|(c, _)| line_of.get(c)) {
                            lines_of.entry(*l).or_default().push(i);
                        }
                    }
                    let whole = lines_of.values().map(Vec::len).sum::<usize>() == group.len();
                    if lines_of.len() > 1 && whole && !drawn && fewest.0 > 0 {
                        let ways: Vec<LineWays> = lines_of
                            .into_iter()
                            .map(|(l, mut own)| {
                                if let [i] = own[..] {
                                    return [vec![vec![(i, false, None)]], vec![vec![(i, true, None)]]];
                                }
                                // (A closed one from any of its corners: a
                                // capped one's columns and caps by turns.)
                                let (n, closed) = of_lines[l];
                                let each = if shape.params.satin_corner == Some(satin::SatinCorner::Capped) { 2 } else { 1 };
                                let corners = if closed && own.len() == n && n % each == 0 { n / each } else { 1 };
                                let step = corners.div_ceil(LINE_CORNERS) * each;
                                let round = |own: &[usize], first: usize| -> Vec<PieceOrder> {
                                    (first..corners * each)
                                        .step_by(step)
                                        .map(|k| {
                                            let mut own = own.to_vec();
                                            own.rotate_left(k);
                                            chain(&own)
                                        })
                                        .collect()
                                };
                                let on = round(&own, 0);
                                own.reverse();
                                // (Never from a cap: it lies over the ends
                                // of the columns either side of it.)
                                [on, round(&own, usize::from(corners > 1 && each == 2))]
                            })
                            .collect();
                        let lines = NearestLines::new(&ways, |&(i, turned, _)| {
                            let [a, b, c, d] = ends(i);
                            if turned { (c, d) } else { (a, b) }
                        });
                        // (Each line left toward the next, as one round of
                        // them all is.)
                        let mut tried = |way: usize, first: Option<usize>| -> usize {
                            let order = chain(&lines.walk(from, first, way));
                            let cuts = try_out(&order).0;
                            if cuts < fewest.0 {
                                fewest = (cuts, order);
                            }
                            cuts
                        };
                        // All the same way round: which way matters most,
                        // by how the corners' columns lap. Then that way
                        // from some of the other lines.
                        let way = usize::from(tried(1, None) < tried(0, None));
                        let starts = line_starts(ways.len());
                        let step = ways.len().div_ceil(starts.max(1)).max(1);
                        for l in (0..ways.len()).step_by(step).take(starts) {
                            tried(way, Some(l));
                        }
                    }
                    best = Some(fewest);
                    expected = Some(0);
                }
                if best.is_none()
                    && let Some(prep) = ColumnOrderPrep::new(&group, ks, from, opt, drawn)
                {
                    for _ in 0..ORDER_SEARCHES {
                        let Some(plan) = prep.plan(reach, &known, kept, linked) else {
                            break;
                        };
                        searches += 1;
                        expected.get_or_insert(plan.expected);
                        if best.is_none() && !drawn {
                            best = Some((try_out(&plan.first).0, plan.first.clone()));
                        }
                        let (cuts, cut_at) = try_out(&plan.order);
                        let mut learned = false;
                        for (k, &step) in plan.steps.iter().enumerate() {
                            learned |= known.insert(step, cut_at.contains(&k)).is_none();
                        }
                        if best.as_ref().is_none_or(|b| cuts < b.0) {
                            best = Some((cuts, plan.order));
                        }
                        searched += plan.searched;
                        // When `n > SEARCH_COLUMNS`, `fewest_cuts` ignores `known`,
                        // so a second iteration would repeat the exact same search.
                        if group.len() > SEARCH_COLUMNS
                            || cuts == plan.expected
                            || !learned
                            || searched >= ORDER_SEARCH_STEPS
                        {
                            break;
                        }
                    }
                }
                if trim_report()
                    && let Some((cuts, _)) = &best
                {
                    eprintln!(
                        "column order: {} columns, expected {} cuts; tried out, {cuts} ({searches} searches); taken",
                        group.len(),
                        expected.unwrap_or(0),
                    );
                }
                best.map(|b| b.1)
            } else {
                None
            };
            if let Some(order) = columns {
                let mut from: Vec<Option<Piece>> = group.drain(..).map(Some).collect();
                for (i, turned, leave) in order {
                    let Some(mut piece) = from[i].take() else {
                        continue;
                    };
                    if turned && let Some(alt) = piece.alt.take() {
                        piece.pts = alt;
                        piece.sewn = piece.alt_sewn.take();
                        piece.under.0 = piece.under.1;
                        if let Some((_, t)) = &mut piece.column {
                            *t = !*t;
                        }
                    }
                    piece.alt = None;
                    piece.alt_sewn = None;
                    if let Some(to) = leave {
                        piece.pts.push(to);
                        if let Some(sewn) = &mut piece.sewn {
                            sewn.push(to);
                        }
                    }
                    group.push(piece);
                }
                planned = true;
                ender = None;
                // Link Letters: a letter that ends further from where the
                // next begins than its text links has its last column
                // split to finish beside it (see [`link_pieces`]), for the
                // thread to go on uncut.
                if let Some(marks) = letter_marks.filter(|m| m.iter().any(|m| m.link_reach().is_some()))
                    && !matches!(
                        shape.params.satin_style(),
                        crate::stitch::satin::SatinStyle::Zigzag | crate::stitch::satin::SatinStyle::SStitch
                    )
                {
                    for p in &mut group {
                        p.glyph = letter_at(marks, middle(&p.pts));
                    }
                    let mut out: Vec<Piece> = Vec::with_capacity(group.len());
                    let mut iter = group.into_iter();
                    if let Some(mut cur) = iter.next() {
                        for mut next in iter {
                            let (a, b) = (cur.glyph, next.glyph);
                            let reach = a.filter(|_| a != b).and_then(|a| marks[a].link_reach());
                            if let Some(reach) = reach
                                && let Some((left, entered)) =
                                    link_pieces(&cur, &next, reach, opt.min_stitch, opt.max_jump_no_trim)
                            {
                                next = entered;
                                if let Some((first, last)) = left {
                                    out.push(first);
                                    cur = last;
                                }
                            }
                            out.push(cur);
                            cur = next;
                        }
                        out.push(cur);
                    }
                    group = out;
                }
            } else if is_tatami
                && gi == last_group
                // (A start point alone is sewn from nearest first; with an
                // end point, a fill's sections are sewn toward it.)
                && if end_at.is_some() {
                    shape.params.kind.unwrap_or(Kind::Fill) == Kind::Fill
                } else {
                    start_at.is_none()
                }
                && let Some(area) = travel_area()
                && let Some(order) = section_order(
                    &group,
                    entry,
                    gi == 0 && start_at.is_some(),
                    end_at,
                    area,
                    &solid_ends,
                    travel.get_or_init(|| {
                        let (rings, rule) = sr.area.as_ref().unwrap();
                        kept.travel_ring(rings, *rule)
                    }),
                    // (What's sewn later covers, as ground between sections.)
                    &|| {
                        (opt.travel_route > 0.0).then(|| {
                            hidden_zone(
                                shapes,
                                &order,
                                pos,
                                None,
                                &[],
                                entry.unwrap_or(group[0].pts[0]),
                                opt.travel_route,
                                &mut covers.borrow_mut(),
                                &mut shape_bounds.borrow_mut(),
                                kept,
                            )
                        })
                        .flatten()
                    },
                    opt,
                )
            {
                let mut from: Vec<Option<Piece>> = group.drain(..).map(Some).collect();
                for (i, turned) in order {
                    let Some(mut piece) = from[i].take() else {
                        continue;
                    };
                    if turned && let Some(alt) = piece.alt.take() {
                        piece.pts = alt;
                        piece.sewn = piece.alt_sewn.take();
                        piece.under.0 = piece.under.1;
                        if let Some((_, t)) = &mut piece.column {
                            *t = !*t;
                        }
                    }
                    piece.alt = None;
                    piece.alt_sewn = None;
                    group.push(piece);
                }
                planned = true;
            } else if let Some(links) = links.filter(|l| l.in_order) {
                let at = start_at.or(cursor);
                group = in_part_order(std::mem::take(&mut group), links, at, start_at.is_some(), end_at);
                planned = true;
                ender = None;
            } else if joined.is_some() {
                // Columns sewn as one satin, too many to search: as
                // they're drawn.
                for piece in &mut group {
                    piece.alt = None;
                    piece.alt_sewn = None;
                }
                planned = true;
            } else if guided_satin
                // (Its regions keep the order they're divided in, from
                // whichever end suits the start and end points better. The
                // way from the one and on to the other is any satin's.)
                && gi == last_group
                && (start_at.is_some() || end_at.is_some())
                && !group.is_empty()
            {
                let turn = |p: &mut Piece| {
                    if let Some(alt) = p.alt.take() {
                        p.alt = Some(std::mem::replace(&mut p.pts, alt));
                        std::mem::swap(&mut p.sewn, &mut p.alt_sewn);
                        std::mem::swap(&mut p.under.0, &mut p.under.1);
                        if let Some((_, t)) = &mut p.column {
                            *t = !*t;
                        }
                    }
                };
                // (With an end point: those on one side of the region it's
                // in, in their order; those on the other, from the far end
                // back, the thread carried there under them; and that one
                // last. Each left at the side the next is on.)
                if let Some(e) = end_at.filter(|_| group.len() > 1) {
                    let near: Vec<f64> = group.iter().map(|p| finishes_from(p, e)).collect();
                    let least = near.iter().copied().fold(f64::INFINITY, f64::min);
                    // (At where two meet, either would do: the first.)
                    let k = near.iter().position(|&d| d <= least + END_TIE).unwrap_or(0);
                    let n = group.len();
                    // (Each region's sides toward the first and the last of
                    // them, by where the next one is: which way it's drawn
                    // says little, nor does where it begins. With its
                    // underlay sewn out and the satin back over it, that's
                    // the side it finishes at; with none, the other.)
                    let sides = |p: &Piece| {
                        let last = p.pts[p.pts.len() - 1];
                        [last, p.alt.as_ref().and_then(|alt| alt.last()).copied().unwrap_or(p.pts[0])]
                    };
                    let ends: Vec<[P; 2]> = (0..n)
                        .map(|i| {
                            let [a, b] = sides(&group[i]);
                            let to = |p: P, j: usize| sides(&group[j]).iter().map(|q| q.dist(p)).fold(f64::INFINITY, f64::min);
                            let b_is_on = if i + 1 < n { to(b, i + 1) < to(a, i + 1) } else { to(a, i - 1) < to(b, i - 1) };
                            if b_is_on { [a, b] } else { [b, a] }
                        })
                        .collect();
                    let back_first = k + 1 < n
                        && (k == 0 || start_at.or(cursor).is_some_and(|s| s.dist(ends[n - 1][1]) < s.dist(ends[0][0])));
                    let mut back: Vec<Piece> = group.drain(k + 1..).rev().collect();
                    let mut last = group.remove(k);
                    let mut on = std::mem::take(&mut group);
                    let leaves = |p: &Piece, to: P| -> bool {
                        let far = |pts: &Polyline| pts.last().map_or(f64::INFINITY, |q| q.dist(to));
                        p.alt.as_ref().is_some_and(|alt| far(alt) < far(&p.pts))
                    };
                    for (p, [_, on]) in on.iter_mut().zip(&ends) {
                        if leaves(p, *on) {
                            turn(p);
                        }
                    }
                    for (p, [back, _]) in back.iter_mut().zip(ends.iter().rev()) {
                        if leaves(p, *back) {
                            turn(p);
                        }
                    }
                    // (Partway along, it's sewn from the side the thread
                    // comes from, then back from the other.)
                    let from_end = if back_first { on.is_empty() } else { !back.is_empty() };
                    let far = ends[k][usize::from(!from_end)];
                    let partway = sewn_toward(&last, false, e, opt.min_stitch).is_some();
                    if leaves(&last, if partway { far } else { e }) {
                        turn(&mut last);
                    }
                    let (first, then) = if back_first { (back, on) } else { (on, back) };
                    group = first.into_iter().chain(then).chain([last]).collect();
                    planned = true;
                    ender = None;
                }
            }
            if !planned
                && guided_satin
                && gi == last_group
                && (start_at.is_some() || end_at.is_some())
                && !group.is_empty()
            {
                let fwd_score = {
                    let s_cost = start_at
                        .or(cursor)
                        .and_then(|st| group.first()?.pts.first().map(|p| st.dist(*p)))
                        .unwrap_or(0.0);
                    let e_cost = end_at
                        .and_then(|e| group.last()?.pts.last().map(|p| p.dist(e)))
                        .unwrap_or(0.0);
                    s_cost + e_cost
                };
                let rev_score = {
                    let s_cost = start_at
                        .or(cursor)
                        .and_then(|st| {
                            group
                                .last()?
                                .alt
                                .as_ref()
                                .and_then(|a| a.first())
                                .map(|p| st.dist(*p))
                        })
                        .unwrap_or(f64::INFINITY);
                    let e_cost = end_at
                        .and_then(|e| {
                            group
                                .first()?
                                .alt
                                .as_ref()
                                .and_then(|a| a.last())
                                .map(|p| p.dist(e))
                        })
                        .unwrap_or(0.0);
                    s_cost + e_cost
                };
                if rev_score < fwd_score {
                    group.reverse();
                    for p in &mut group {
                        if let Some(alt) = p.alt.take() {
                            p.alt = Some(std::mem::replace(&mut p.pts, alt));
                            std::mem::swap(&mut p.sewn, &mut p.alt_sewn);
                            std::mem::swap(&mut p.under.0, &mut p.under.1);
                            if let Some((_, t)) = &mut p.column {
                                *t = !*t;
                            }
                        }
                    }
                }
                planned = true;
                ender = None;
            }
            // Greedy nearest-neighbour ordering within the group.
            while !group.is_empty() {
                if let Some(c) = satin_sewing.take() {
                    satin_sewn.borrow_mut().push(c);
                }
                if let Some(rows) = fill_sewing.take() {
                    fill_sewn.borrow_mut().extend(rows);
                }
                // The object's start point stands in for where the needle is
                // when choosing its first piece.
                let begin = links.and_then(|l| l.begin).filter(|_| first);
                let here_is_start = first && (start_at.is_some() || begin.is_some());
                let here = match (first, begin.or(start_at), cursor) {
                    (true, Some(s), _) => s,
                    (_, _, Some(c)) => c,
                    _ => group[0].pts[0],
                };
                first = false;
                let (mut best, mut best_d, mut best_alt, mut best_at) =
                    (0, f64::INFINITY, false, 0);
                let mut goes_round = None;
                let from_start = here_is_start;
                // (The one piece left, sewn toward the end point. Also the
                // first, a fill's or a satin's column is sewn so all the
                // same, begun from the start point under its own rows still
                // to be sewn; a line, with nothing to hide the way from the
                // start, from the start.)
                let finishing = group.len() == 1
                    && ender.is_some()
                    && (!from_start
                        || shape.params.kind.unwrap_or(Kind::Fill) == Kind::Fill
                        || (is_satin && group[0].column.is_some()));
                let held = if group.len() > 1 {
                    ender.map(|(i, _)| i)
                } else {
                    None
                };
                // Nearest next, but of the nearest few, the first the thread
                // gets to out of sight (under what's sewn later, round the
                // inside of the outline) before one it'd be cut for: the
                // nearest is often across a gap the next one over isn't.
                let reachable = !planned
                    && !finishing
                    && !from_start
                    && group.len() > 1
                    && cursor.is_some()
                    && !block.runs.is_empty()
                    && !force_trim;
                if reachable {
                    let mut near: Vec<(f64, usize, bool, usize, P)> = Vec::with_capacity(group.len() * 2);
                    for (i, piece) in group.iter().enumerate() {
                        if held == Some(i) {
                            continue;
                        }
                        let (d, at) = piece.nearest_start(here);
                        near.push((d, i, false, at, piece.pts[at]));
                        if let Some(alt) = &piece.alt {
                            near.push((here.dist(alt[0]), i, true, 0, alt[0]));
                        }
                    }
                    near.sort_by(|a, b| a.0.total_cmp(&b.0));
                    // (Only asked: what a way found leaves behind is the
                    // way that's taken's to say.)
                    let taken = blend_taken.borrow().clone();
                    let uncut = near.iter().take(NEXT_TRIED).find(|n| {
                        let (way, shows) = connect(here, n.4, false, same_shape);
                        way.is_some() && !shows
                    });
                    *blend_taken.borrow_mut() = taken;
                    if let Some(&(d, i, alt, at, _)) = uncut.or(near.first()) {
                        (best, best_d, best_alt, best_at) = (i, d, alt, at);
                    }
                }
                for (i, piece) in group.iter().enumerate() {
                    if planned || reachable {
                        // (In the order worked out: the first. Or chosen.)
                        break;
                    }
                    if held == Some(i) {
                        continue;
                    }
                    if finishing {
                        // Whichever way ends nearest the end point.
                        let (_, mut turned) = ender.unwrap();
                        // (A satin's column turned back beside it ends there
                        // both ways: from the end that's nearer, of those the
                        // thread gets to uncut.)
                        if is_satin
                            && let (Some(e), Some(alt)) = (end_at, &piece.alt)
                            && sewn_toward(piece, false, e, opt.min_stitch).is_some()
                        {
                            let (a, b) = (piece.pts[0], alt[0]);
                            turned = here.dist(b) < here.dist(a);
                            if !from_start && cursor.is_some() && !block.runs.is_empty() && !force_trim {
                                let taken = blend_taken.borrow().clone();
                                let mut uncut = |to: P| {
                                    let (way, shows) = connect(here, to, false, same_shape);
                                    way.is_some() && !shows
                                };
                                let (near, far) = if turned { (b, a) } else { (a, b) };
                                if !uncut(near) && uncut(far) {
                                    turned = !turned;
                                }
                                *blend_taken.borrow_mut() = taken;
                            }
                        }
                        (best, best_alt, best_at) = (i, turned && piece.alt.is_some(), 0);
                        if piece.ring
                            && let Some(e) = end_at
                        {
                            let (gap, at) = piece.nearest_start(here);
                            let near = links.is_some_and(|l| {
                                let beside = row_was.is_some_and(|was| was == (piece.part, true));
                                l.on_edge && l.rings == RingJoin::Sewn && gap <= l.round_within && (beside || l.round_within.is_infinite())
                            });
                            (goes_round, best_at) = (near.then_some(e), if near { at } else { piece.nearest_start(e).1 });
                        }
                        break;
                    }
                    let (d0, at) = piece.nearest_start(here);
                    if d0 < best_d {
                        (best, best_d, best_alt, best_at) = (i, d0, false, at);
                    }
                    if let Some(alt) = &piece.alt {
                        let d1 = here.dist(alt[0]);
                        if d1 < best_d {
                            (best, best_d, best_alt, best_at) = (i, d1, true, 0);
                        }
                    }
                }
                // (The only circle there is, from the start point: on round to
                // the end point too.)
                if from_start && group.len() == 1 && group[0].ring && links.is_some_and(|l| l.on_edge && l.round_within > 0.0) {
                    goes_round = end_at;
                }
                let mut last_piece = group.len() == 1;
                let mut piece = if planned {
                    group.remove(0)
                } else {
                    group.swap_remove(best)
                };
                if let Some(e) = goes_round {
                    piece.pts = rotate_ring(&piece.pts, best_at);
                    go_on_round(&mut piece, e);
                    best_at = 0;
                } else if finishing && piece.ring && links.is_some_and(|l| l.on_edge && l.rings == RingJoin::Sewn) {
                    // (Not the next ring after the one before: not simply
                    // sewn to.)
                    piece.part = usize::MAX;
                }
                // (A satin's last column, with the end point partway along
                // it: as far as there, and then the rest back to it.)
                if last_piece
                    && is_satin
                    && gi == last_group
                    && let Some(e) = end_at
                    && let Some((as_far, back)) = sewn_toward(&piece, best_alt, e, opt.min_stitch)
                {
                    piece = as_far;
                    group.push(back);
                    (last_piece, best_alt, planned, ender) = (false, false, true, None);
                }
                // (That moved the last piece into the gap: the one kept
                // for the end, if it was last.)
                if let Some((held, _)) = &mut ender
                    && *held == group.len()
                {
                    *held = best;
                }
                // The object's last piece, which can be sewn from either
                // end, with another object to follow: sewn toward the end
                // the next object can be reached from, when that saves a
                // cut (counting the one it may cost on the way in).
                // (Or with another part of this one to follow: toward the
                // end one of the nearest few is reached from out of sight.)
                if last_piece
                    && gi == last_group
                    && queue.is_empty()
                    && !piece.ring
                    && ender.is_none()
                    && !from_start
                    && (!parts.is_empty() || (next_reach.is_some() && lines.is_empty()))
                    && let Some(alt) = piece.alt.as_ref()
                    && let (Some(&a0), Some(&a1)) = (piece.pts.first(), piece.pts.last())
                    && let (Some(&b0), Some(&b1)) = (alt.first(), alt.last())
                {
                    let sewing = cursor.filter(|_| !block.runs.is_empty());
                    let taken = blend_taken.borrow().clone();
                    let mut cuts = |from: P, to: P| -> usize {
                        let cut_in = sewing.is_some_and(|prev| {
                            connect(prev, from, force_trim, same_shape).0.is_none()
                        });
                        let out = if parts.is_empty() {
                            reaches_next(to)
                        } else {
                            if boxes.len() != parts.len() {
                                boxes = parts.iter().map(|part| begins_within(&part[0].1)).collect();
                            }
                            let near = nearest_few(NEXT_TRIED / 2, &boxes, to, |i| {
                                parts[i][0].1.iter().flat_map(|pc| {
                                    let (d, at) = pc.nearest_start(to);
                                    std::iter::once((d, pc.pts[at]))
                                        .chain(pc.alt.as_ref().map(|a| (to.dist(a[0]), a[0])))
                                })
                            });
                            near.into_iter().any(|(_, _, p)| {
                                let (way, shows) = connect(to, p, false, true);
                                way.is_some() && !shows
                            })
                        };
                        cut_in as usize + !out as usize
                    };
                    let (plain, turned) = (cuts(a0, a1), cuts(b0, b1));
                    *blend_taken.borrow_mut() = taken;
                    if best_alt && plain < turned {
                        best_alt = false;
                    } else if !best_alt && turned < plain {
                        best_alt = true;
                    }
                }
                // (The object the piece is of: of columns sewn as one
                // satin, its column's.)
                let si = piece
                    .column
                    .and_then(|(c, _)| members.get(c).copied())
                    .unwrap_or(si);
                // (Which of the satin's columns this sews, among those
                // that are columns.)
                let own_column = piece.column.map(|(c, _)| c);
                // (Once: a satin of several threads sews each column
                // once a thread.)
                if let Some((c, turned)) = piece.column
                    && joined.is_none()
                    && !design
                        .satin_columns
                        .iter()
                        .rev()
                        .take_while(|e| e.0 == si)
                        .any(|e| e.1 == c)
                {
                    design.satin_columns.push((si, c, turned != best_alt));
                }
                let sewn = if best_alt { piece.alt_sewn } else { piece.sewn };
                let under = if best_alt { piece.under.1 } else { piece.under.0 };
                let mut pts = if best_alt {
                    piece.alt.unwrap()
                } else if piece.ring && best_at > 0 {
                    rotate_ring(&piece.pts, best_at)
                } else {
                    piece.pts
                };
                let row = (piece.part, piece.ring);
                let left;
                // Rows matter only for travel to another piece or a chosen exit.
                let more = end_at.is_some() || !group.is_empty() || !queue.is_empty() || !parts.is_empty();
                (satin_sewing, fill_sewing, left) = after(&pts, own_column, gi, more);
                left_fill.set(left);
                // (Planned as the column that ends where it meets the
                // next; sewn with its stitches run on under that one.)
                if let Some(sewn) = sewn {
                    pts = sewn;
                }
                // (Its first top stitch, to find again once points too
                // near each other have gone.)
                let top_at = (under > 0).then(|| pts.get(under).copied()).flatten();
                if !dedupe_sewable(&mut pts, opt.min_stitch) {
                    continue;
                }
                // How many of its points are underlay: all of a group
                // that's sewn under another, or what a column begins
                // with. (Stitches edited by hand say so themselves.)
                let all_under = gi != last_group && !tops.contains(&gi);
                let mut under = match top_at {
                    _ if as_edited.is_some() => 0,
                    _ if all_under => usize::MAX,
                    Some(q) => {
                        let upto = (under + 1).min(pts.len());
                        pts[..upto].iter().rposition(|x| *x == q).unwrap_or(under.min(pts.len()))
                    }
                    None => 0,
                };
                // The inside of the fill's outline, to run round (Ink/Stitch's
                // underpath), as far as a way round may go.
                let round = |from: P, to: P| -> Option<Vec<P>> {
                    let (rings, rule) = sr.area.as_ref()?;
                    if opt.travel_route <= 0.0 {
                        return None;
                    }
                    route_along(
                        travel.get_or_init(|| ways_round(rings, *rule)),
                        from,
                        to,
                        opt.travel_route,
                    )
                };
                // Begin at the start point: a few stitches from it to the
                // first row, hidden under the fill: straight there, or
                // where that would leave the shape, round the inside of
                // its outline. (A satin's column with neither way there, a
                // line's say, with no outline to keep to: down its own
                // middle. A run just starts at its nearest end.)
                if from_start
                    && let Some(st) = start_at
                    // (Circles begin at the nearest of them to it, unless
                    // they're to finish at an end point.)
                    && (shape.params.kind != Some(Kind::Contour)
                        || shape.params.contour_follow() != Follow::Circle
                        || links.is_some_and(|l| l.starts_under))
                    && st.dist(pts[0]) > opt.min_stitch
                {
                    let within = travel_area().filter(|_| solid_ends(st, pts[0]));
                    let lead: Option<Vec<P>> = within.and_then(|g| {
                        if g.segment_inside(st, pts[0], 2.0) {
                            let n = (st.dist(pts[0]) / 30.0).ceil() as usize;
                            Some((0..n).map(|k| st.lerp(pts[0], k as f64 / n as f64)).collect())
                        } else {
                            round(st, pts[0]).map(|mut way| {
                                way.pop();
                                way.insert(0, st);
                                way
                            })
                        }
                    });
                    let lead = lead.or_else(|| {
                        // (Only a satin has columns: they're slow to find.)
                        let column = satin_sewing?;
                        let satin = satin_data.get_or_init(|| kept.satin(shape));
                        let (rails, _) = satin.sewn.get(column)?.as_ref().ok()?;
                        lead_down(rails, st, pts[0], opt.min_stitch)
                    });
                    if let Some(lead) = lead {
                        // (Under a satin's column, whether or not it has
                        // underlay of its own.)
                        if under > 0 || satin_sewing.is_some() {
                            under = under.saturating_add(lead.len());
                        }
                        pts.splice(0..0, lead);
                    }
                }
                // Finish at the end point: a few stitches on to it. (Not
                // straight across the rows sewn: round the inside of the
                // outline instead, where it can go. Nor with yarn, which
                // would lie all the way there: see [`couching_runs`].)
                if last_piece
                    && gi == last_group
                    && shape.params.kind != Some(Kind::Couching)
                    && let Some(e) = end_at
                    && let Some(&q) = pts.last()
                    && solid_ends(q, e)
                    && q.dist(e) > opt.min_stitch
                {
                    let over = |way: &[P]| {
                        fill_sewn.borrow().crossed_by(way)
                            + fill_sewing.as_ref().map_or(0, |rows| crossings(way, rows))
                    };
                    let leaves_core = feathered && !travel_area().is_some_and(|g| g.segment_inside(q, e, 2.0));
                    let way = if leaves_core || (rows_show && over(&[q, e]) > FEW_ROWS) {
                        round(q, e)
                    } else {
                        None
                    };
                    match way {
                        Some(way) => pts.extend(way),
                        None if leaves_core => {}
                        None => {
                            let n = (q.dist(e) / 30.0).ceil() as usize;
                            for k in 1..=n {
                                pts.push(q.lerp(e, k as f64 / n as f64));
                            }
                        }
                    }
                }
                let start = pts[0];
                // The letter this piece is of: where the middle of its
                // stitches is. (Not where it begins or ends: a stroke's
                // end can reach into the space of the letter beside it.)
                let letter_now = piece.glyph.or_else(|| {
                    letter_marks.and_then(|marks| {
                        let n = pts.len().max(1) as f64;
                        let mid = pts.iter().fold(P::default(), |a, &q| a + q) * (1.0 / n);
                        letter_at(marks, mid)
                    })
                });
                let mut trim_before = false;
                let (travel_block, travel_run) = (block_index, block.runs.len().saturating_sub(1));
                if let (Some(prev), Some(run)) = (cursor, block.runs.last_mut()) {
                    // From one letter of a text to another: what the one
                    // it leaves says of that, if it says.
                    // (Or, by its text's Link Letters, not cut where the
                    // thread goes no further than that.)
                    let letter = letter_marks.filter(|_| same_shape).and_then(|marks| {
                        let (a, b) = (letter_was?, letter_now?);
                        if a == b {
                            return None;
                        }
                        marks[a].after.or_else(|| {
                            let (how, reach) = marks[a].link?;
                            (prev.dist(start) <= reach).then_some(how)
                        })
                    });
                    let link = links.zip(row_was).and_then(|(l, was)| l.between(was, row));
                    let cut_here = force_trim
                        || letter == Some(crate::params::Link::Trim)
                        || link == Some(RingJoin::Cut);
                    let (mut across, mut bridged) = if link == Some(RingJoin::Sewn) && !cut_here {
                        // From ring to ring: straight there, as it's set to.
                        let n = (prev.dist(start) / 30.0).ceil() as usize;
                        how.set(TravelHow::Across);
                        (Some((1..n).map(|i| prev.lerp(start, i as f64 / n as f64)).collect()), false)
                    } else {
                        connect(prev, start, cut_here, same_shape)
                    };
                    // The way drawn for it by hand, from the object before:
                    // sewn as drawn, whatever the planner would have done
                    // (but a cut that's asked for is made).
                    if !same_shape
                        && !cut_here
                        && let Some(via) = &shape.params.via
                    {
                        const MAX_VIA_UNITS: f64 = 100_000.0;
                        let path = route_path(prev, via, start);
                        let line: Vec<P> = path.anchors.iter().map(|a| a.p).collect();
                        // (As drawn, or joined to its drawn part nearest
                        // where the thread is and leaves it nearest where
                        // the object begins, when that lies on less it
                        // stands out against, of what's sewn already.)
                        let drawn = route_pieces(&path);
                        let nearest = shortest_legs(drawn.clone(), prev, start);
                        // (The same way, however it's cut into pieces,
                        // where it joins at the first drawn point and
                        // leaves at the last: nothing to judge, and none
                        // of the design's ground looked up for it.)
                        let points = |ps: &[Polyline]| -> Polyline {
                            let mut v: Polyline = ps.iter().flatten().copied().collect();
                            v.dedup_by(|a, b| a.dist(*b) < 1e-9);
                            v
                        };
                        let same = nearest == drawn || {
                            let (a, b) = (points(&nearest), points(&drawn));
                            a.len() == b.len() && a.iter().zip(&b).all(|(p, q)| p.dist(*q) < 1e-6)
                        };
                        let pieces = if !same {
                            let ground = Backdrop {
                                under: sewn_before(),
                                own: None,
                                cloth: opt.cloth,
                                thread: shape.color,
                            };
                            // (What's sewn later and hides what's under it.)
                            let later: Vec<Arc<Banded>> = order[pos + 1..]
                                .iter()
                                .filter(|&&j| match shapes[j].params.kind.unwrap_or(Kind::Fill) {
                                    Kind::Satin => true,
                                    Kind::Fill => shapes[j].params.fill_hides(&opt.fabric, HIDING_SPACING),
                                    _ => false,
                                })
                                .filter_map(|&j| {
                                    grounds.borrow_mut()[j]
                                        .get_or_insert_with(|| {
                                            let mut covers = covers.borrow_mut();
                                            let (rings, rule) = covers[j]
                                                .get_or_insert_with(|| Covered::new(kept.coverage(&shapes[j])))
                                                .cover
                                                .as_ref()?;
                                            Some(Arc::new(Banded::new(rings, *rule)))
                                        })
                                        .clone()
                                })
                                .collect();
                            let hidden = |q: P| later.iter().any(|b| b.inside(q));
                            // (By a millimetre at least: what was drawn is
                            // what's sewn, but for a leg that clearly shows.)
                            if ground.shows_along(&nearest, &hidden) + 10.0
                                <= ground.shows_along(&drawn, &hidden)
                            {
                                nearest
                            } else {
                                drawn
                            }
                        } else {
                            drawn
                        };
                        let total_len: f64 = pieces
                            .iter()
                            .flat_map(|l| l.windows(2))
                            .map(|w| w[0].dist(w[1]))
                            .sum();
                        if pieces.iter().flatten().all(|p| p.x.is_finite() && p.y.is_finite())
                            && total_len.is_finite()
                            && total_len <= MAX_VIA_UNITS
                        {
                            let way = sewn_along(&pieces);
                            design.routes.push((si, line));
                            across = Some(way);
                            bridged = false;
                            how.set(TravelHow::Routed);
                        }
                    }
                    if bridged {
                        design.bridges.push((prev, start));
                    } else if across.is_some() && how.get() == TravelHow::Blend {
                        design
                            .blends
                            .push(blend_taken.take().unwrap_or_else(|| vec![prev, start]));
                    }
                    if across.is_none()
                        && !cut_here
                        && !from_start
                        && let Some(c) = satin_sewing
                        && let Some(way) = under_own(prev, start, c, same_shape)
                    {
                        across = Some(way);
                        how.set(TravelHow::Under);
                    }
                    if across.is_none()
                        && !cut_here
                        && !from_start
                        && let Some(c) = satin_sewing
                        && let Some(way) = along_own(prev, &pts, under, c, same_shape)
                    {
                        across = Some(way);
                        how.set(TravelHow::Under);
                    }
                    // Not to be cut here, the object before says: by a
                    // run, sewn straight there in the open, where no way
                    // of the planner's own was found. (A cut asked for
                    // is made all the same.)
                    let joined_by = if same_shape {
                        match letter {
                            Some(crate::params::Link::Jump) => Some(crate::params::Join::Jump),
                            Some(crate::params::Link::Run) => Some(crate::params::Join::Run),
                            _ => None,
                        }
                    } else {
                        join_next.filter(|_| !cut_here)
                    };
                    if across.is_none() && joined_by == Some(crate::params::Join::Run) {
                        let n = (prev.dist(start) / 30.0).ceil() as usize;
                        across = Some((1..n).map(|i| prev.lerp(start, i as f64 / n as f64)).collect());
                        how.set(TravelHow::Open);
                        design.bridges.push((prev, start));
                    }
                    if let Some(across) = across {
                        // No stitch shorter than the shortest allowed where
                        // the two meet: the way across gives up its last
                        // points to the piece's first, and the piece any of
                        // its own that are still too near.
                        let joined = run.pts.len();
                        if let Some(spans) =
                            design.stitch_shapes.last_mut().and_then(|b| b.last_mut())
                            && spans.last().is_none_or(|s| s.1 != si)
                        {
                            spans.push((joined, si));
                        }
                        extend_run(&mut run.pts, across, opt.min_stitch);
                        while run.pts.len() > joined
                            && run
                                .pts
                                .last()
                                .is_some_and(|q| q.dist(start) < opt.min_stitch)
                        {
                            run.pts.pop();
                        }
                        if !same_shape {
                            design.arrivals.push((travel_block, travel_run, joined, run.pts.len()));
                        } else if as_edited.is_none() && run.pts.len() > joined {
                            design.marks.push(Mark {
                                block: travel_block,
                                run: travel_run,
                                from: joined,
                                to: run.pts.len(),
                                layer: crate::edited::Layer::Travel,
                            });
                        }
                        if prev.dist(start) > opt.max_jump_no_trim {
                            design.travels.push(Travel {
                                how: how.get(),
                                shape: si,
                                block: travel_block,
                                run: travel_run,
                                from: joined.saturating_sub(1),
                                to: run.pts.len(),
                            });
                        }
                        let (first, given) = (run.pts.len(), pts.len());
                        let added = extend_run(&mut run.pts, pts, opt.min_stitch);
                        design.per_shape[si] += added;
                        // (Points it gave up to the way there were its first.)
                        let under = under.min(given).saturating_sub(given - added);
                        if under > 0 {
                            design.marks.push(Mark {
                                block: travel_block,
                                run: travel_run,
                                from: first,
                                to: first + under,
                                layer: crate::edited::Layer::Underlay,
                            });
                        }
                        cursor = run.pts.last().copied();
                        force_trim = false;
                        join_next = None;
                        same_shape = true;
                        row_was = Some(row);
                        letter_was = letter_now;
                        continue;
                    }
                    // (Or by a jump: a run of its own, begun without a
                    // cut. The needle is carried there; the thread lies
                    // across until it's snipped.)
                    trim_before = joined_by != Some(crate::params::Join::Jump);
                    if trim_report() {
                        eprintln!(
                            "trim before shape {si} ({}): {} -> {}, {:.1} mm (a hop is {:.1}){}",
                            shape.id,
                            at_mm(prev),
                            at_mm(start),
                            prev.dist(start) / 10.0,
                            opt.max_jump_no_trim / 10.0,
                            if force_trim { ", asked for" } else { "" },
                        );
                    }
                }
                force_trim = false;
                join_next = None;
                same_shape = true;
                row_was = Some(row);
                letter_was = letter_now;
                cursor = pts.last().copied();
                design.per_shape[si] += pts.len();
                let under = under.min(pts.len());
                if under > 0 {
                    design.marks.push(Mark {
                        block: block_index,
                        run: block.runs.len(),
                        from: 0,
                        to: under,
                        layer: crate::edited::Layer::Underlay,
                    });
                }
                block.runs.push(Run { pts, trim_before });
                if let Some(b) = design.stitch_shapes.last_mut() {
                    b.push(vec![(0, si)]);
                }
            }
        }
        // What it says of the thread after it. (One that sewed nothing,
        // wholly under what's sewn on top say, adds what it asks for to
        // what the object before it asked: it doesn't take that away.)
        if same_shape {
            force_trim = shape.params.trim == Some(true);
            stop_next = shape.params.stop == Some(true);
            join_next = shape.params.join;
        } else {
            force_trim |= shape.params.trim == Some(true);
            stop_next |= shape.params.stop == Some(true);
            join_next = shape.params.join.or(join_next);
        }
        // (Couched yarn is cut by hand: the machine stops after it, the
        // thread cut, before whatever's sewn next, for the yarn and the
        // foot to come off.)
        if shape.params.kind == Some(Kind::Couching) {
            force_trim = true;
            stop_next = true;
        }
        join_next = join_next.filter(|_| !force_trim && !stop_next);
        same_shape = false;
    }
    // Forget shapes no longer there (or no longer like that).
    cache.runs.retain(|k, _| used.contains(k));
    kept.end();
    let keep: Vec<bool> = design.blocks.iter().map(|b| !b.runs.is_empty()).collect();
    if keep.iter().any(|k| !k) {
        // (Blocks that came to nothing go: the ones after them move up.)
        let mut now = Vec::with_capacity(keep.len());
        let mut n = 0;
        for &k in &keep {
            now.push(n);
            n += k as usize;
        }
        for a in &mut design.arrivals {
            a.0 = now[a.0];
        }
        for m in &mut design.marks {
            m.block = now[m.block];
        }
        design.travels.retain(|t| keep.get(t.block).copied().unwrap_or(false));
        for t in &mut design.travels {
            t.block = now[t.block];
        }
    }
    let mut k = keep.iter();
    design.block_shapes.retain(|_| *k.next().unwrap());
    let mut k = keep.iter();
    design.stitch_shapes.retain(|_| *k.next().unwrap());
    design.blocks.retain(|b| !b.runs.is_empty());
    design.applique_steps = applique_steps(&design.block_shapes, shapes, &opt.applique_marks);
    // Recolouring or mixing different threads in a block makes the
    // original record ambiguous. Fall back to a plain thread then.
    if !opt.vp3_threads.is_empty() {
        for (bi, indices) in design.block_shapes.iter().enumerate() {
            let thread = |i: &usize| opt.thread_in(&shapes[*i], design.blocks[bi].color).1;
            if let Some(t) = indices.first().and_then(thread)
                && indices.iter().all(|i| thread(i) == Some(t))
            {
                design.vp3_threads.insert(bi, t.clone());
            }
        }
    }
    design
}

impl Design {
    /// Whether a block is sewn on fabric of its own, not on the design's: an
    /// appliqué's outline, to cut the piece out by. Its thread and needle
    /// holes add nothing to those of what's sewn after it.
    pub fn sewn_apart(&self, block: usize) -> bool {
        self.applique_steps.get(&block) == Some(&crate::params::AppliqueStep::Material)
    }
}

/// Which step of an appliqué each block is, where that's all it sews. One
/// broken apart says its step; a whole one sews those it has
/// ([`Params::applique_steps`]: no tack-down under an E or V stitch cover)
/// in as many blocks, in order. (A placement line sewn on from an object
/// before it in the same thread shares that object's block, and isn't one.)
/// One whose stitches were edited has as many only with all its steps: with
/// one taken out, which are left isn't known. `marks`: what a file said its
/// objects are, by element id.
fn applique_steps(
    block_shapes: &[Vec<usize>],
    shapes: &[Shape],
    marks: &HashMap<String, crate::params::AppliqueStep>,
) -> HashMap<usize, crate::params::AppliqueStep> {
    let mut seen: HashMap<usize, usize> = HashMap::new();
    let mut out = HashMap::new();
    let whole = |i: usize| {
        shapes[i].stitches.is_none()
            || block_shapes.iter().filter(|b| b.contains(&i)).count()
                == shapes[i].params.applique_steps().len()
    };
    for (bi, members) in block_shapes.iter().enumerate() {
        let mut steps = members.iter().map(|&i| {
            let p = &shapes[i].params;
            if let Some(&mark) = marks.get(&shapes[i].id) {
                return Some(mark);
            }
            if p.kind != Some(Kind::Applique) {
                return None;
            }
            p.step.or_else(|| {
                if !whole(i) {
                    return None;
                }
                let n = seen.entry(i).or_default();
                *n += 1;
                p.applique_steps().get(*n - 1).copied()
            })
        }).collect::<Vec<_>>().into_iter();
        if let Some(Some(step)) = steps.next()
            && steps.all(|s| s == Some(step))
        {
            out.insert(bi, step);
        }
    }
    out
}

/// A run's stitches as the straight lines they lie along: a fill's rows
/// (and the turns between them), far fewer than its stitches. For
/// counting what a travel path would cross.
fn straight_runs(pts: &[P]) -> Vec<(P, P)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < pts.len() {
        let a = pts[i];
        let d = pts[i + 1] - a;
        let mut j = i + 1;
        while j + 1 < pts.len() {
            let e = pts[j + 1] - pts[j];
            let (cross, dot) = (d.x * e.y - d.y * e.x, d.x * e.x + d.y * e.y);
            if dot > 0.0 && cross.abs() <= 1e-6 * dot {
                j += 1;
            } else {
                break;
            }
        }
        out.push((a, pts[j]));
        i = j;
    }
    out
}

/// How many of `rows` the path `path` crosses: as many rows' worth of
/// them as it does (see [`crate::checks::rows_worth`]: stitches crowded
/// together, round the inside of a bend or fanned into a corner, are no
/// more to travel across than the same distance of plain rows).
fn crossings(path: &[P], rows: &[(P, P)]) -> usize {
    crossings_among(path, |_, _, look| look(rows))
}

/// [`crossings`], of the rows `near` finds: given two opposite corners of
/// the box one stretch of the path is in, all that meet that box.
fn crossings_among(path: &[P], near: impl Fn(P, P, &mut dyn FnMut(&[(P, P)]))) -> usize {
    let side = |a: P, b: P, c: P| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    // How far along the path each crossing is.
    let mut at: Vec<f64> = Vec::new();
    let mut gone = 0.0;
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (lo, hi) = (
            P::new(a.x.min(b.x), a.y.min(b.y)),
            P::new(a.x.max(b.x), a.y.max(b.y)),
        );
        let len = a.dist(b);
        near(lo, hi, &mut |rows| {
            for &(c, d) in rows {
                if c.x.max(d.x) < lo.x
                    || c.x.min(d.x) > hi.x
                    || c.y.max(d.y) < lo.y
                    || c.y.min(d.y) > hi.y
                {
                    continue;
                }
                let (sa, sb) = (side(c, d, a), side(c, d, b));
                if side(a, b, c) * side(a, b, d) < 0.0 && sa * sb < 0.0 {
                    at.push(gone + len * sa / (sa - sb));
                }
            }
        });
        gone += len;
    }
    crate::checks::rows_worth(at)
}

/// The rows of a fill sewn so far, and the box every few of them are in:
/// the way to each of its sections is held against all of them.
#[derive(Default)]
struct Rows {
    rows: Vec<(P, P)>,
    boxes: Vec<Bounds>,
}

impl Rows {
    /// How many rows there are to a box.
    const RUN: usize = 32;

    fn extend(&mut self, rows: impl IntoIterator<Item = (P, P)>) {
        for row in rows {
            if self.rows.len().is_multiple_of(Self::RUN) {
                self.boxes.push(Bounds::empty());
            }
            let b = self.boxes.last_mut().unwrap();
            b.add(row.0);
            b.add(row.1);
            self.rows.push(row);
        }
    }

    /// The first `n` of them only.
    fn truncate(&mut self, n: usize) {
        self.rows.truncate(n);
        self.boxes.truncate(n.div_ceil(Self::RUN));
    }

    /// How many of them `path` crosses (see [`crossings`]).
    fn crossed_by(&self, path: &[P]) -> usize {
        crossings_among(path, |lo, hi, look| {
            for (b, rows) in self.boxes.iter().zip(self.rows.chunks(Self::RUN)) {
                if b.max.x >= lo.x && b.min.x <= hi.x && b.max.y >= lo.y && b.min.y <= hi.y {
                    look(rows);
                }
            }
        })
    }
}

/// The way out of a satin's part that's filled instead may cross fewer
/// of its finished rows than this, nothing taken to cover them: one
/// under what the checks say shows. (Over the census's 2,423 letters
/// with a filled part, at 7 the letters with travel in sight went from 34
/// to 10 for 302 more trims; at 6, to 4 for 832 more.)
const LEFT_FILL_ROWS: usize = 7;

/// A travel path may cross this many rows already sewn and still count
/// as out of sight: a millimetre or so at a section's edge, as a short
/// hop is.
const FEW_ROWS: usize = 4;

/// Pieces that end within this of each other's distance from an object's
/// end point end about as near it, units (a mm: a row or two).
const END_TIE: f64 = 10.0;

/// How many of a fill's rows already sewn (`rows`) the way from `prev` by
/// `path` to `start` crosses in plain sight: not counting where it's
/// under what's sewn later (`later`: that zone, made by `zone` when first
/// needed).
///
/// Nor the first `free` units of the way: the hop off where the last piece
/// ended, as short as the gaps that are sewn straight across anyway.
fn over_sewn(
    prev: P,
    path: &[P],
    start: P,
    rows: &Rows,
    later: &mut Option<Option<Arc<Zone>>>,
    zone: impl FnOnce() -> Option<Arc<Zone>>,
    free: f64,
) -> usize {
    let mut whole = vec![prev];
    whole.extend(path.iter().copied());
    whole.push(start);
    // (The way from where the hop is over.)
    let mut left = free;
    while left > 0.0 && whole.len() >= 2 {
        let len = whole[0].dist(whole[1]);
        if len > left {
            whole[0] = whole[0].lerp(whole[1], left / len);
            break;
        }
        left -= len;
        whole.remove(0);
    }
    let mut zone = Some(zone);
    let mut over = 0;
    for w in whole.windows(2) {
        let n = rows.crossed_by(w);
        if n == 0 {
            continue;
        }
        if later.is_none() {
            *later = Some(zone.take().and_then(|z| z()));
        }
        let covered = later
            .as_ref()
            .and_then(|z| z.as_ref())
            .is_some_and(|z| z.contains(w[0].lerp(w[1], 0.5)));
        if !covered {
            over += n;
        }
    }
    over
}

/// The most columns [`through`] cuts in two at their joins, and the
/// most it leaves after (each a column the order search tries).
const ORDER_COLUMNS: usize = 16;
/// How many steps [`column_order`]'s search takes before it settles for
/// the best order it has (a bound on its time).
const ORDER_BUDGET: usize = 30_000;
/// The most times a satin's columns are searched for an order, each time
/// told what the last one's steps came to, tried out (see `plan_shown`):
/// a bound on the time. (Most of the census's letters stop after one;
/// a few dozen go on, and one or two take all of these.)
const ORDER_SEARCHES: usize = 50;
/// The most steps those searches take between them: a bound on the time
/// for a satin of many letters (a line of type), where each search can use
/// all of [`ORDER_BUDGET`] and the next learns little (2026-11-21: a 38
/// column line searched 50 times over in 9 s, none better than the first).
/// Over the letter census no satin comes near it.
const ORDER_SEARCH_STEPS: usize = 5 * ORDER_BUDGET;

/// An order to sew a satin's pieces in: each piece, whether it's sewn
/// from its other end, and where it leaves the thread if not where its
/// last stitch ends (see [`end_stitch`]).
type PieceOrder = Vec<(usize, bool, Option<P>)>;

/// How many of its lines a satin's order is begun from, to see which way
/// round them cuts least, by how many lines it has (see [`NearestLines`]).
fn line_starts(lines: usize) -> usize {
    match lines {
        0..=64 => 8,
        65..=500 => 2,
        _ => 0,
    }
}

/// How many of a closed line's corners it's tried from.
const LINE_CORNERS: usize = 8;

/// The ways to sew one line of a satin, its columns kept together: one way
/// round it, and the other, each from one or more of its corners.
type LineWays = [Vec<PieceOrder>; 2];

/// Orders for a satin of several lines, each sewn one of its `ways`.
struct NearestLines<'a> {
    ways: &'a [LineWays],
    /// Where each is entered and left.
    ends: Vec<[Vec<(P, P)>; 2]>,
}

impl<'a> NearestLines<'a> {
    /// `ends`: where a piece is entered and left.
    fn new(ways: &'a [LineWays], ends: impl Fn(&(usize, bool, Option<P>)) -> (P, P)) -> Self {
        let ends = ways
            .iter()
            .map(|w| [0, 1].map(|k| w[k].iter().map(|o| (ends(&o[0]).0, ends(&o[o.len() - 1]).1)).collect()))
            .collect();
        NearestLines { ways, ends }
    }

    /// The pieces in order, every line gone round the same `way`: from
    /// where the thread is (`at`), or from line `first`, the nearest place
    /// to begin what's left each time.
    fn walk(&self, mut at: Option<P>, first: Option<usize>, way: usize) -> Vec<usize> {
        let mut left: Vec<usize> = (0..self.ways.len()).collect();
        let mut order = Vec::new();
        let mut next = first.map(|l| (l, 0));
        while !left.is_empty() {
            let (line, corner) = next.take().unwrap_or_else(|| {
                let mut best = (f64::INFINITY, (left[0], 0));
                for &l in &left {
                    for (c, (enter, _)) in self.ends[l][way].iter().enumerate() {
                        let d = at.map_or(0.0, |p| p.dist(*enter));
                        if d < best.0 {
                            best = (d, (l, c));
                        }
                    }
                }
                best.1
            });
            left.retain(|&l| l != line);
            order.extend(self.ways[line][way][corner].iter().map(|&(i, ..)| i));
            at = Some(self.ends[line][way][corner].1);
        }
        order
    }
}

/// What [`column_order`] found: the order with fewest cuts as its search
/// counts them (`expected`), each of its steps (to tell the search what
/// each came to, tried out: see [`Step`]), and the order going to the
/// nearest piece each time would take (`first`), for comparison.
struct ColumnPlan {
    /// How many steps its search took (see [`ORDER_BUDGET`]).
    searched: usize,
    order: PieceOrder,
    steps: Vec<Step>,
    expected: usize,
    first: PieceOrder,
}

/// Static precomputation for [`ColumnOrderPrep::plan`] across the up to
/// [`ORDER_SEARCHES`] lazy-constraint iterations of a satin's column ordering.
struct ColumnOrderPrep<'a> {
    outlines: Vec<&'a Vec<Polyline>>,
    ends: Vec<ColumnWay>,
    leaves: Vec<Option<P>>,
    graph: Option<LetterGraph>,
    from: Option<P>,
    near: f64,
    drawn: bool,
}

impl<'a> ColumnOrderPrep<'a> {
    fn new(
        pieces: &[Piece],
        satin: &'a KeptSatin,
        from: Option<P>,
        opt: &PlanOptions,
        drawn: bool,
    ) -> Option<Self> {
        let n = pieces.len();
        if n < 2 {
            return None;
        }
        // (What each piece covers: the column it sews, by its place among
        // the satin's parts, the filled ones too.)
        let outlines: Vec<&'a Vec<Polyline>> = pieces
            .iter()
            .map(|p| {
                let (column, _) = p.column?;
                satin.columns.get(*satin.by_column.get(column)?)
            })
            .collect::<Option<_>>()?;
        // Each way of sewing each piece: from either end, and with the thread
        // left where its last stitch ends or back along it (`leaves`: where,
        // if back; see [`end_stitch`]). (As it comes first.) Each as it's
        // sewn: with its stitches run on under the column it ends against.
        let mut ends: Vec<ColumnWay> = Vec::new();
        let mut leaves: Vec<Option<P>> = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let mut add = |pts: &Polyline, turned: bool| {
                if let (Some(&start), Some(&end)) = (pts.first(), pts.last()) {
                    ends.push(ColumnWay {
                        piece: i,
                        turned,
                        start,
                        end,
                    });
                    leaves.push(None);
                    for end in end_stitch(pts, opt.min_stitch) {
                        ends.push(ColumnWay {
                            piece: i,
                            turned,
                            start,
                            end,
                        });
                        leaves.push(Some(end));
                    }
                }
            };
            add(piece.sewn.as_ref().unwrap_or(&piece.pts), false);
            if let Some(alt) = piece.alt.as_ref().filter(|_| !drawn) {
                add(piece.alt_sewn.as_ref().unwrap_or(alt), true);
            }
        }
        let near = opt.max_jump_no_trim;
        let graph = if outlines.len() <= SEARCH_COLUMNS {
            Some(LetterGraph::build(&outlines, &ends, from, near, drawn)?)
        } else {
            None
        };
        Some(ColumnOrderPrep {
            outlines,
            ends,
            leaves,
            graph,
            from,
            near,
            drawn,
        })
    }

    /// `kept`: what the searches of its letters found before, and where
    /// what these find is kept (see [`LetterGraph::search`]).
    fn plan(
        &self,
        reaches_next: Option<&dyn Fn(P) -> bool>,
        known: &HashMap<Step, bool>,
        kept: &Kept,
        linked: Option<Linked>,
    ) -> Option<ColumnPlan> {
        let found = match &self.graph {
            Some(g) => g.search(
                self.from,
                reaches_next,
                self.near,
                self.drawn,
                known,
                usize::MAX,
                Some(kept),
                linked.map(|l| (l, self.outlines.as_slice())),
                0,
            )?,
            None => fewest_cuts(
                &self.outlines,
                &self.ends,
                self.from,
                reaches_next,
                self.near,
                self.drawn,
                known,
                usize::MAX,
                Some(kept),
                linked,
            )?,
        };
        let as_pieces = |ways: &[usize]| -> PieceOrder {
            ways.iter()
                .map(|&w| (self.ends[w].piece, self.ends[w].turned, self.leaves[w]))
                .collect()
        };
        let mut sewn = 0u64;
        let mut last = usize::MAX;
        let steps = found
            .order
            .iter()
            .map(|&w| {
                let step = (sewn, last, w);
                sewn |= 1u64.checked_shl(self.ends[w].piece as u32).unwrap_or(0);
                last = w;
                step
            })
            .collect();
        Some(ColumnPlan {
            searched: found.searched,
            order: as_pieces(&found.order),
            steps,
            expected: found.cuts,
            first: as_pieces(&found.first),
        })
    }
}

/// Whether the thread gets from a point (how far from each column:
/// `here`, infinitely if more than a hop) to column `to` under columns
/// not yet sewn (`sewn`: a bit each), as the travel that's sewn will have
/// to ([`Zone::route_from`]): onto the ground the column is on, if that's
/// within a hop; or onto the nearest ground, and from that by one hop to
/// the column's. Not hop after hop: three serifs in a row, each a hop
/// from the next, are no way from the first to the third. (`joined`:
/// which columns are one piece of ground; `touch`: which are within a
/// hop. Each by both columns' places, row by row.)
#[cfg(test)]
fn hidden_way(here: &[f64], to: usize, sewn: u64, joined: &[bool], touch: &[bool]) -> bool {
    let n = here.len();
    hidden_way_from(
        &Reach::of(here),
        to,
        sewn,
        &bit_masks(joined, n),
        &bit_masks(touch, n),
    )
}

/// The columns a point is at (in, or a hop from): a bit each, and each of
/// them nearest first. (What [`hidden_way`] asks of the point, worked out
/// once for each column's end, as the order search asks at every step.)
struct Reach {
    at: u64,
    nearest: Vec<usize>,
}

impl Reach {
    /// From how far the point is from each column (infinitely, if more
    /// than a hop).
    fn of(here: &[f64]) -> Reach {
        let mut nearest: Vec<usize> = (0..here.len()).filter(|&j| here[j].is_finite()).collect();
        nearest.sort_by(|&a, &b| here[a].total_cmp(&here[b]));
        Reach {
            at: nearest.iter().fold(0u64, |m, &j| m | 1 << j),
            nearest,
        }
    }
}

/// [`hidden_way`], from a point's [`Reach`], with which columns are one
/// piece of ground with each (`joined`) and which are within a hop
/// (`touch`) as a bit each.
#[cfg(test)]
fn hidden_way_from(here: &Reach, to: usize, sewn: u64, joined: &[u64], touch: &[u64]) -> bool {
    hidden_destinations(here, sewn, joined, touch) & (1 << to) != 0
}

/// All unsewn columns reachable without a cut. The thread can enter any
/// ground within reach, but only the nearest ground gets an extra hop.
/// Expand along joined columns after that hop so it can't chain into two.
fn hidden_destinations(here: &Reach, sewn: u64, joined: &[u64], touch: &[u64]) -> u64 {
    let mut reachable = here.at & !sewn;
    let Some(&nearest) = here.nearest.iter().find(|&&j| reachable & (1 << j) != 0) else {
        return 0;
    };
    let mut from = flood(1 << nearest, !sewn, joined);
    while from != 0 {
        reachable |= touch[from.trailing_zeros() as usize];
        from &= from - 1;
    }
    flood(reachable & !sewn, !sewn, joined)
}

/// A quick hash for the tables the order search looks things up in at
/// every step (the states it has come to, the steps tried out): keyed by
/// whole numbers, asked millions of times in a line of type, and never
/// read in the order the table holds them, so nothing found depends on
/// it. (The standard one, made to stand up to keys chosen to collide, was
/// a third of the search's time.) Each number multiplied in, as FxHash
/// does, and the bits mixed at the end (splitmix64's finish), as the
/// table takes its place from the low ones.
#[derive(Default)]
struct QuickHasher(u64);

impl std::hash::Hasher for QuickHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

type QuickMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<QuickHasher>>;

/// Each of `n` columns' neighbours in `adj` (`n` by `n`), a bit each.
fn bit_masks(adj: &[bool], n: usize) -> Vec<u64> {
    (0..n)
        .map(|i| {
            (0..n)
                .filter(|&j| adj[i * n + j])
                .fold(0u64, |m, j| m | 1 << j)
        })
        .collect()
}

/// The columns reached from `start` by way of neighbours (`adj`, a bit
/// each) among `within`.
fn flood(start: u64, within: u64, adj: &[u64]) -> u64 {
    let (mut reached, mut edge) = (start, start);
    while edge != 0 {
        let mut grow = 0u64;
        let mut e = edge;
        while e != 0 {
            grow |= adj[e.trailing_zeros() as usize];
            e &= e - 1;
        }
        edge = grow & within & !reached;
        reached |= edge;
    }
    reached
}

/// Two columns no further apart than this (a cell of the ground travel is
/// routed over) are one piece of ground, with no hop between.
const ONE_GROUND: f64 = crate::route::CELL;

/// How near a column's outline (units) the thread is on the column's own
/// ground: its stitches reach a little past the outline they're drawn to.
const OWN_GROUND: f64 = 3.0;

/// Whether a piece's stitches (deduplicated: see [`dedupe`]) are any to
/// sew: not none, nor a sliver all within the shortest stitch (`min`) of
/// where it starts, which would be one stitch shorter than that. (A
/// single point is: a needle down, no stitch.)
fn sewable(pts: &Polyline, min: f64) -> bool {
    pts.first()
        .is_some_and(|&p| pts.len() == 1 || pts.iter().any(|q| q.dist(p) >= min))
}

/// [`sewable`], or made so: a piece too small for a stitch as long as
/// `min` that a stitch as short as there is (0.1 mm) would sew, a dot over
/// a letter's i, say, is sewn as a dot, back and forth over it in stitches
/// `min` long. (So a shortest stitch longer than ever never loses the
/// dots it used to sew.)
/// [`dedupe`], then [`sewable_or_dot`]. (A piece that ends where it
/// begins, a loop smaller than `min` across, is left one point by
/// `dedupe`, which looks sewable, a needle down: the furthest it went is
/// kept with it, so it's a dot too.)
fn dedupe_sewable(pts: &mut Polyline, min: f64) -> bool {
    let far = match (pts.first(), pts.last()) {
        (Some(&a), Some(&z)) if pts.len() > 2 && a.dist(z) < min => pts
            .iter()
            .copied()
            .max_by(|p, q| p.dist(a).total_cmp(&q.dist(a)))
            .filter(|b| b.dist(a) >= *crate::document::MIN_STITCH_MM.start() * 10.0),
        _ => None,
    };
    dedupe(pts, min);
    if let (1, Some(b)) = (pts.len(), far) {
        pts.push(b);
    }
    sewable_or_dot(pts, min)
}

fn sewable_or_dot(pts: &mut Polyline, min: f64) -> bool {
    if sewable(pts, min) {
        return true;
    }
    let least = *crate::document::MIN_STITCH_MM.start() * 10.0;
    let Some(&a) = pts.first() else {
        return false;
    };
    let Some(b) = pts
        .iter()
        .copied()
        .filter(|q| q.dist(a) >= least)
        .max_by(|p, q| p.dist(a).total_cmp(&q.dist(a)))
    else {
        return false;
    };
    let (c, u) = (a.lerp(b, 0.5), (b - a).norm());
    let h = u * (min / 2.0 + 1e-2);
    *pts = vec![c - h, c + h, c - h, c + h];
    true
}

/// Where else a satin column can leave the thread: back along its last
/// stitch, which hides the thread going there. Back to where it began
/// (the column's other side), or halfway (the middle of its end: where a
/// square end comes nearest what's beyond it, the dot over an i, which
/// either corner can miss by a hop). Not by a stitch shorter than
/// `shortest` (the shortest the machine is to sew).
fn end_stitch(pts: &Polyline, shortest: f64) -> Vec<P> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    // (The last stitch is to the last point, from the last before it that
    // isn't the same: a column's stitches can end with a needle down
    // twice in one place.)
    let last = pts[n - 1];
    let Some(&back) = pts[..n - 1].iter().rev().find(|q| q.dist(last) > 1e-9) else {
        return Vec::new();
    };
    [back, last.lerp(back, 0.5)]
        .into_iter()
        .filter(|q| q.dist(last) >= shortest)
        .collect()
}

/// Whether to say, on stderr, why the planner cuts the thread where it
/// does (`ZIGZAG_TRIMS` set): each trim, how far the jump was, and what
/// the searches that ordered and cut the columns expected. For finding
/// the cause of a trim in a letter without adding prints of one's own;
/// `zigzag convert` and the census pass it through.
fn trim_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ZIGZAG_TRIMS").is_some())
}

/// A point in mm, for [`trim_report`].
fn at_mm(p: P) -> String {
    format!("({:.1}, {:.1})", p.x / 10.0, p.y / 10.0)
}

/// A way of sewing one of a satin's columns: which (its place among the
/// columns), from which end (`turned`: its other one), and where that
/// starts and ends. (A column can end on either side, or between: see
/// [`end_stitch`].)
struct ColumnWay {
    piece: usize,
    turned: bool,
    start: P,
    end: P,
}

/// What [`fewest_cuts`] found: the cuts its order takes, the order (the
/// ways it was given, by their place among them), and the order going to
/// the nearest each time would take (`first`), likewise.
struct ColumnOrder {
    cuts: usize,
    /// How many steps the search took.
    searched: usize,
    order: Vec<usize>,
    first: Vec<usize>,
}

/// A step of an order of a satin's columns, as [`fewest_cuts`] can be told
/// what it came to tried out (`known`): the columns sewn before it (a bit
/// each), the way the last was sewn (`usize::MAX` for none: from where the
/// thread was), and the way to be sewn (each by its place among those it
/// was given).
type Step = (u64, usize, usize);

/// As many columns as [`letter_cuts`] searches at once (a bit each).
const SEARCH_COLUMNS: usize = 64;

/// [`column_order`]'s search, on what each column covers (`outlines`) and
/// the ways each can be sewn: the order with fewest cuts, a letter (the
/// columns that touch) at a time.
///
/// A word has more columns than are searched at once: its letters are
/// taken one after another, the nearest next, each from where the last
/// left the thread. (Each is searched as it would be alone: a word's
/// letters are cut no oftener than they are one at a time.) `None` if one
/// letter has too many, or a column no way to sew it.
///
/// `drawn`: the columns in the order given, a way of each chosen (see
/// [`in_turn`]). `below`: only an order of fewer cuts than that is wanted
/// (`None` if there's none): what [`through`] has already found, which
/// the search's bound then cuts it short at. `kept`: what the search of
/// each letter found before, to use again (see [`LetterGraph::search`]).
/// A linked text's letters (its Link Letters, see [`LetterMark::link`]),
/// for the column order search: which glyph each piece is of, by its place
/// in the group, and how far each glyph's thread may go on to the next
/// without a cut.
#[derive(Clone, Copy)]
struct Linked<'a> {
    glyph: &'a [Option<usize>],
    reach: &'a [Option<f64>],
}

/// Whether two bounding boxes come within `reach` of each other.
fn bounds_within(a: &Bounds, b: &Bounds, reach: f64) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    dx * dx + dy * dy <= reach * reach
}

fn outline_bounds(rings: &[Polyline]) -> Bounds {
    let mut b = Bounds::empty();
    for p in rings.iter().flatten() {
        b.add(*p);
    }
    b
}

impl Linked<'_> {
    /// Where a letter whose last column is piece `last` should be left
    /// from, for the next glyph's search to begin beside it: the point of
    /// that column's outline nearest the next glyph's columns still to be
    /// sewn (pieces in `rest`; `outlines`, every piece's), within its text's
    /// link. The two are then joined there (see [`link_pieces`]). `None`
    /// where it isn't linked, or a part of its glyph is still to come (the
    /// dot of an i), or the next glyph is out of reach.
    fn exit(&self, last: usize, outlines: &[&Vec<Polyline>], rest: &[Vec<usize>]) -> Option<(P, f64)> {
        let of = |i: usize| self.glyph.get(i).copied().flatten();
        let g = of(last)?;
        let reach = self.reach.get(g).copied().flatten()?;
        if rest.iter().flatten().any(|&i| of(i) == Some(g)) {
            return None;
        }
        let target = g + 1;
        let outline = outlines[last];
        let b_last = outline_bounds(outline);
        let r2 = reach * reach;
        let mut best: Option<(f64, P)> = None;
        for &i in rest.iter().flatten().filter(|&&i| of(i) == Some(target)) {
            if !bounds_within(&b_last, &outline_bounds(outlines[i]), reach) {
                continue;
            }
            for &s in outlines[i].iter().flatten() {
                if s.x < b_last.min.x - reach
                    || s.x > b_last.max.x + reach
                    || s.y < b_last.min.y - reach
                    || s.y > b_last.max.y + reach
                {
                    continue;
                }
                for r in outline.iter().filter(|r| r.len() > 1) {
                    let (d2, on) = nearest_on_ring_sq(r, s);
                    if d2 <= r2 && best.is_none_or(|(bd2, _)| d2 < bd2) {
                        best = Some((d2, on));
                    }
                }
            }
        }
        best.map(|(_, on)| (on, reach))
    }
}

/// The columns among `pieces` (a bit each, by their place in `outlines`)
/// that come within `reach` of `p`: a linked letter left from `p` goes on
/// to one of them uncut, entered there (see [`link_pieces`]).
fn within_reach(outlines: &[&Vec<Polyline>], pieces: impl Iterator<Item = usize>, p: P, reach: f64) -> u64 {
    let r2 = reach * reach;
    let pb = Bounds { min: p, max: p };
    pieces
        .filter(|&i| {
            i < 64
                && bounds_within(&outline_bounds(outlines[i]), &pb, reach)
                && outlines[i]
                    .iter()
                    .filter(|r| r.len() > 1)
                    .any(|r| nearest_on_ring_sq(r, p).0 <= r2)
        })
        .fold(0, |m, i| m | (1u64 << i))
}

/// The point of closed ring `ring` nearest `p`, with its squared distance.
fn nearest_on_ring_sq(ring: &[P], p: P) -> (f64, P) {
    let n = ring.len();
    let mut best = (f64::INFINITY, ring[0]);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let ab = b - a;
        let l2 = ab.dot(ab);
        let t = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = a + ab * t;
        let v = q - p;
        let d2 = v.x * v.x + v.y * v.y;
        if d2 < best.0 {
            best = (d2, q);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn fewest_cuts(
    outlines: &[&Vec<Polyline>],
    ends: &[ColumnWay],
    from: Option<P>,
    reaches_next: Option<&dyn Fn(P) -> bool>,
    near: f64,
    drawn: bool,
    known: &HashMap<Step, bool>,
    below: usize,
    kept: Option<&Kept>,
    linked: Option<Linked>,
) -> Option<ColumnOrder> {
    let n = outlines.len();
    if n <= SEARCH_COLUMNS {
        return LetterGraph::build(outlines, ends, from, near, drawn)?.search(
            from,
            reaches_next,
            near,
            drawn,
            known,
            below,
            kept,
            linked.map(|l| (l, outlines)),
            0,
        );
    }
    // The columns that touch (a point of one's outline in the other, or
    // a hop from it), a letter each.
    let boxes: Vec<Bounds> = outlines
        .iter()
        .map(|rings| {
            let mut b = Bounds::empty();
            rings.iter().flatten().for_each(|&p| b.add(p));
            Bounds {
                min: P::new(b.min.x - near, b.min.y - near),
                max: P::new(b.max.x + near, b.max.y + near),
            }
        })
        .collect();
    let at = |p: P, i: usize| {
        crate::geom::point_inside(outlines[i], FillRule::EvenOdd, p)
            || outlines[i].iter().any(|r| dist_to_ring(r, p) <= near)
    };
    let touch = |i: usize, j: usize| {
        overlaps(&boxes[i], &boxes[j])
            && (outlines[i].iter().flatten().any(|&p| at(p, j))
                || outlines[j].iter().flatten().any(|&p| at(p, i)))
    };
    let mut letters: Vec<Vec<usize>> = Vec::new();
    let mut placed = vec![false; n];
    for i in 0..n {
        if placed[i] {
            continue;
        }
        let mut letter = vec![i];
        placed[i] = true;
        let mut k = 0;
        while k < letter.len() {
            let from = letter[k];
            for (j, done) in placed.iter_mut().enumerate() {
                if !*done && touch(from, j) {
                    *done = true;
                    letter.push(j);
                }
            }
            k += 1;
        }
        letters.push(letter);
    }
    if drawn {
        letters = in_turn(&letters, n);
    }
    let mut here = from;
    // (Where a linked letter was left from, and how near the next must be.)
    let mut left_at: Option<(P, f64)> = None;
    let mut found = ColumnOrder {
        cuts: 0,
        searched: 0,
        order: Vec::with_capacity(n),
        first: Vec::with_capacity(n),
    };
    // Each letter's ways, and the box of where they start. (There may be
    // thousands of letters: a halftone's dots.)
    let mut letter_of = vec![0; n];
    for (l, letter) in letters.iter().enumerate() {
        letter.iter().for_each(|&i| letter_of[i] = l);
    }
    let mut ways_of: Vec<Vec<usize>> = vec![Vec::new(); letters.len()];
    let mut starts = vec![Bounds::empty(); letters.len()];
    for (w, way) in ends.iter().enumerate() {
        ways_of[letter_of[way.piece]].push(w);
        starts[letter_of[way.piece]].add(way.start);
    }
    while !letters.is_empty() {
        // The nearest letter next.
        let k = here.filter(|_| !drawn).map_or(0, |p| {
            let reach = |l: usize| {
                let from = ways_of[l].iter().map(|&w| p.dist(ends[w].start));
                [(from.fold(f64::INFINITY, f64::min), p)]
            };
            nearest_few(1, &starts, p, reach)[0].1
        });
        let letter = letters.remove(k);
        let which = ways_of.remove(k);
        starts.remove(k);
        if letter.len() > SEARCH_COLUMNS {
            return None;
        }
        // The letter's columns and ways, by their places among its own.
        let its: Vec<&Vec<Polyline>> = letter.iter().map(|&i| outlines[i]).collect();
        let ways: Vec<ColumnWay> = which
            .iter()
            .map(|&w| ColumnWay {
                piece: letter.iter().position(|&i| i == ends[w].piece).unwrap_or(0),
                turned: ends[w].turned,
                start: ends[w].start,
                end: ends[w].end,
            })
            .collect();
        // (Only the last letter leads on to the next object.)
        let next = reaches_next.filter(|_| letters.is_empty());
        // (Its columns that a linked letter left beside goes on to uncut.)
        let entry = left_at
            .take()
            .map_or(0, |(p, r)| within_reach(&its, 0..its.len(), p, r));
        // (A word too long to search at once isn't told of steps cut.)
        let one = LetterGraph::build(&its, &ways, here, near, drawn)?.search(
            here,
            next,
            near,
            drawn,
            &HashMap::new(),
            usize::MAX,
            kept,
            None,
            entry,
        )?;
        found.cuts += one.cuts;
        found.searched += one.searched;
        here = one.order.last().map(|&w| ways[w].end).or(here);
        // (A linked letter is left from beside the next.)
        if let Some(l) = linked
            && let Some(&w) = one.order.last()
        {
            let last = letter[ways[w].piece];
            if let Some((e, r)) = l.exit(last, outlines, &letters) {
                here = Some(e);
                left_at = Some((e, r));
            }
        }
        found.order.extend(one.order.iter().map(|&w| which[w]));
        found.first.extend(one.first.iter().map(|&w| which[w]));
    }
    Some(found)
}

/// The middle of points `pts` (their mean): which letter a piece is of
/// goes by it, not by where it begins or ends.
fn middle(pts: &[P]) -> P {
    let n = pts.len().max(1) as f64;
    pts.iter().fold(P::default(), |a, &q| a + q) * (1.0 / n)
}

/// How far apart the stitches of the way back along a split column are
/// (see [`link_pieces`]), units: a running stitch, under the column's
/// covering stitches still to come.
const SPLIT_RUN: f64 = 25.0;

/// The way along the middle of a column sewn as `base` (top stitching
/// from `from` on, in pairs across it) from its point `i` (between stitches
/// `i` and `i + 1`) toward its point `to`, a stitch at most [`SPLIT_RUN`]
/// apart and held within 0.2 mm of curved centerlines: the thread carried
/// under its covering stitches still to come.
fn along_middle(base: &[P], i: usize, to: usize, min_stitch: f64) -> Polyline {
    let mid = |k: usize| base[k].lerp(base[k + 1], 0.5);
    let mids: Polyline = if to >= i {
        (i..=to).map(mid).collect()
    } else {
        (to..=i).rev().map(mid).collect()
    };
    let mut way = crate::geom::stitch_along(&mids, SPLIT_RUN, 2.0);
    if way.len() > 2 && way.last().is_some_and(|l| l.dist(way[way.len() - 2]) < min_stitch) {
        let last = way.pop().unwrap();
        *way.last_mut().unwrap() = last;
    }
    way
}

/// Leave the end of `way` no nearer `next`, what's sewn after it, than a
/// stitch's length, without stretching the last stitch to it past
/// [`SPLIT_RUN`].
fn short_of(way: &mut Polyline, next: P, min_stitch: f64) {
    let min_gap = 2.0 * min_stitch.max(1.0);
    while way.len() > 1
        && way.last().is_some_and(|p| p.dist(next) < min_gap)
        && way[way.len() - 2].dist(next) <= SPLIT_RUN
    {
        way.pop();
    }
}

/// A column (as `a`'s points sew it) in two, for the thread to finish at its
/// point `k` in place of its end: sewn as far as there; then `way`, the
/// thread along the middle of the rest to its far end (marked as underlay:
/// it's under the stitches still to come), and those sewn back to `k`. The
/// same stitches as before, either side of it.
fn turned_back(a: &Piece, k: usize, way: Polyline, min_stitch: f64) -> (Piece, Piece) {
    let pts = a.sewn.as_ref().unwrap_or(&a.pts);
    let mut back = vec![pts[k]];
    back.extend(way);
    short_of(&mut back, pts[pts.len() - 1], min_stitch);
    let run = back.len();
    back.extend(pts[k..].iter().rev().copied());
    let mut first = Piece::fixed(pts[..=k].to_vec());
    first.column = a.column;
    first.under = (a.under.0, 0);
    first.glyph = a.glyph;
    let mut last = Piece::fixed(back);
    last.column = a.column.map(|(c, t)| (c, !t));
    last.under = (run, 0);
    last.glyph = a.glyph;
    (first, last)
}

/// Where the rows of a column's top stitching end (their places in `pts`,
/// the first `under` of them underlay): each point the thread turns back
/// at, and not those a long stitch is split at on its way across.
fn row_ends(pts: &[P], under: usize) -> Vec<usize> {
    let n = pts.len();
    let mut ends: Vec<usize> = Vec::with_capacity(n.saturating_sub(under));
    ends.extend((under < n).then_some(under));
    ends.extend((under + 1..n.saturating_sub(1)).filter(|&k| (pts[k] - pts[k - 1]).dot(pts[k + 1] - pts[k]) < 0.0));
    ends.extend((under + 1 < n).then(|| n - 1));
    ends
}

/// Where a column (`pts`, the first `under` of them underlay) is turned
/// back to finish beside `to`, a point partway along it: the row's end
/// nearest it, among its [`row_ends`]. `None` where that's at an end of the
/// column, which it's sewn to anyway.
fn turn_beside(pts: &[P], ends: &[usize], to: P) -> Option<usize> {
    let nearest = (0..ends.len()).min_by(|&a, &b| pts[ends[a]].dist(to).total_cmp(&pts[ends[b]].dist(to)))?;
    // (Two rows on either side of it, and as much of the column as any part
    // of one cut in two has.)
    if nearest < 2 || nearest + 3 > ends.len() {
        return None;
    }
    let mid = |k: usize| pts[ends[k]].lerp(pts[ends[k + 1]], 0.5);
    let long = |from: usize, to: usize| (from..to).map(|k| mid(k).dist(mid(k + 1))).sum::<f64>();
    (long(0, nearest - 1) >= THROUGH_PART && long(nearest, ends.len() - 2) >= THROUGH_PART).then_some(nearest)
}

/// A satin's column (from its other end, `turned`) that the satin's end
/// point, `to`, is partway along, sewn toward it from both of its ends (see
/// [`turned_back`]): not from one to the other, and then on to the end
/// point in a line of running stitch over the satin just sewn. `None`
/// where it's at an end of the column.
fn sewn_toward(piece: &Piece, turned: bool, to: P, min_stitch: f64) -> Option<(Piece, Piece)> {
    let (c, t) = piece.column?;
    let (pts, under) = match (&piece.alt, turned) {
        (Some(alt), true) => (piece.alt_sewn.as_ref().unwrap_or(alt), piece.under.1),
        _ => (piece.sewn.as_ref().unwrap_or(&piece.pts), piece.under.0),
    };
    let ends = row_ends(pts, under);
    let at = turn_beside(pts, &ends, to)?;
    // (Along the middle of its rows: of the pieces a long stitch is split
    // into, the middles would go from side to side.)
    let rows: Polyline = ends.iter().map(|&k| pts[k]).collect();
    let middle = along_middle(&rows, at, rows.len() - 2, min_stitch);
    // (To the middle and from it, half the column's width each, in stitches
    // no longer than those along it.)
    let (from, far) = (pts[ends[at]], pts[pts.len() - 1]);
    let mut way: Polyline = middle.first().map_or(Vec::new(), |&m| between(from, m).collect());
    way.extend(&middle);
    way.extend(middle.last().into_iter().flat_map(|&m| between(m, far)));
    let mut whole = Piece::fixed(pts.clone());
    whole.column = Some((c, t != turned));
    whole.under = (under, 0);
    whole.glyph = piece.glyph;
    Some(turned_back(&whole, ends[at], way, min_stitch))
}

/// The points a straight way from `a` to `b` is split at, neither of them
/// among them, for no stitch along it to be longer than [`SPLIT_RUN`].
fn between(a: P, b: P) -> impl Iterator<Item = P> {
    let n = (a.dist(b) / SPLIT_RUN - 1e-6).ceil().max(1.0) as usize;
    (1..n).map(move |k| a.lerp(b, k as f64 / n as f64))
}

/// How far off a column a point may be and still be on it, for the thread
/// to go in under its stitches from there (see [`lead_down`]).
const ON_COLUMN: f64 = 5.0;

/// The thread from `from`, a point partway along a column, down its middle
/// to `to`, where it's sewn from: under the column, which is still to be
/// sewn. `None` where `from` is beside that end, or isn't on this column (a
/// start point on another one of the same satin, bare cloth between them).
fn lead_down(rails: &Rails, from: P, to: P, min_stitch: f64) -> Option<Polyline> {
    let across = satin::pairs(rails, 5.0);
    let off = |&(a, b): &(P, P)| dist_to_segment(from, a, b);
    let i = (0..across.len()).min_by(|&a, &b| off(&across[a]).total_cmp(&off(&across[b])))?;
    if off(&across[i]) > ON_COLUMN {
        return None;
    }
    let middle: Polyline = across.iter().map(|(a, b)| a.lerp(*b, 0.5)).collect();
    let j = (0..middle.len()).min_by(|&a, &b| middle[a].dist(to).total_cmp(&middle[b].dist(to)))?;
    let mut way: Polyline = if i <= j { middle[i..=j].to_vec() } else { middle[j..=i].iter().rev().copied().collect() };
    if crate::geom::polyline_length(&way) < THROUGH_PART {
        return None;
    }
    way[0] = from;
    let mut way = crate::geom::stitch_along(&way, SPLIT_RUN, 2.0);
    let last = way[way.len() - 1];
    way.extend(between(last, to));
    short_of(&mut way, to, min_stitch);
    Some(way)
}

/// How near `to` a satin's column can finish: at whichever end, or partway
/// along it (see [`sewn_toward`]).
fn finishes_from(piece: &Piece, to: P) -> f64 {
    let along = |pts: &Polyline, under: usize| {
        let ends = row_ends(pts, under);
        turn_beside(pts, &ends, to).map(|k| pts[ends[k]].dist(to))
    };
    let last = |pts: &Polyline| pts.last().map(|q| q.dist(to));
    [Some((&piece.pts, piece.under.0)), piece.alt.as_ref().map(|alt| (alt, piece.under.1))]
        .into_iter()
        .flatten()
        .flat_map(|(pts, under)| [last(pts), along(pts, under)])
        .flatten()
        .fold(f64::INFINITY, f64::min)
}

/// Two columns of a linked text, `a` sewn last in one letter and `b` first
/// in the next, joined where they come nearest, if that's within `reach`:
/// `a` to finish there and `b` to begin there. `a` in two where its end is
/// further (see the first part of the answer): sewn as far as beside the
/// join, the thread back along the middle of the rest to its far end under
/// its covering stitches still to come, and those sewn back to the join.
/// `b` begun at the join where its start is further (the second part):
/// the thread along its middle to its start, under the whole column, which
/// is then sewn as it was. Both cut in their top stitching, past the
/// underlay (which goes the whole length first), so their laps stay. `None`
/// where they come no nearer than `reach`, or where their natural ends are
/// already within `max_jump_no_trim`.
fn link_pieces(
    a: &Piece,
    b: &Piece,
    reach: f64,
    min_stitch: f64,
    max_jump_no_trim: f64,
) -> Option<(Option<(Piece, Piece)>, Piece)> {
    let (sa, sb) = (a.sewn.as_ref().unwrap_or(&a.pts), b.sewn.as_ref().unwrap_or(&b.pts));
    let (na, nb) = (sa.len(), sb.len());
    if na < 2 || nb < 2 {
        return None;
    }
    // Already touching seamlessly at their natural ends: no split needed.
    if sa[na - 1].dist(sb[0]) <= max_jump_no_trim {
        return None;
    }
    let (mut ba, mut bb) = (Bounds::empty(), Bounds::empty());
    for &p in sa {
        ba.add(p);
    }
    for &p in sb {
        bb.add(p);
    }
    if !bounds_within(&ba, &bb, reach) {
        return None;
    }
    // Where `a` can finish (its end, or a split: the last part ends at
    // `j + 1`) and where `b` can begin (its start, or along its middle).
    let mut exits: Vec<(Option<usize>, P)> = vec![(None, sa[na - 1])];
    if a.column.is_some() {
        exits.extend((a.under.0.max(2)..na.saturating_sub(4)).map(|j| (Some(j), sa[j + 1])));
    }
    let mut entries: Vec<(Option<usize>, P)> = vec![(None, sb[0])];
    if b.column.is_some() {
        let from = b.under.0.max(1);
        entries.extend((from..nb.saturating_sub(1)).map(|i| (Some(i), sb[i])));
    }
    // (The nearest, the ends where they're as near.)
    let r2 = reach * reach;
    let filtered_exits: Vec<(Option<usize>, P)> = exits
        .into_iter()
        .filter(|&(_, p)| {
            p.x >= bb.min.x - reach
                && p.x <= bb.max.x + reach
                && p.y >= bb.min.y - reach
                && p.y <= bb.max.y + reach
        })
        .collect();
    let filtered_entries: Vec<(Option<usize>, P)> = entries
        .into_iter()
        .filter(|&(_, q)| {
            q.x >= ba.min.x - reach
                && q.x <= ba.max.x + reach
                && q.y >= ba.min.y - reach
                && q.y <= ba.max.y + reach
        })
        .collect();
    // (Of pairs as near, the first exit, then the first entry, wins:
    // whichever way they're visited.)
    let mut best: Option<(f64, usize, usize, Option<usize>, Option<usize>)> = None;
    let mut consider = |xi: usize, (x, p): (Option<usize>, P), yi: usize, (y, q): (Option<usize>, P)| {
        let v = p - q;
        let d2 = v.x * v.x + v.y * v.y;
        if d2 > r2 {
            return;
        }
        let d = d2.sqrt() + 1e-6 * (x.is_some() as u8 + y.is_some() as u8) as f64;
        if best.is_none_or(|b| d.total_cmp(&b.0).then((xi, yi).cmp(&(b.1, b.2))).is_lt()) {
            best = Some((d, xi, yi, x, y));
        }
    };
    if filtered_exits.len() * filtered_entries.len() <= 256 {
        for (xi, &e) in filtered_exits.iter().enumerate() {
            for (yi, &n) in filtered_entries.iter().enumerate() {
                consider(xi, e, yi, n);
            }
        }
    } else {
        let cell = reach.max(1.0);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (yi, &(_, q)) in filtered_entries.iter().enumerate() {
            let k = ((q.x / cell).floor() as i64, (q.y / cell).floor() as i64);
            grid.entry(k).or_default().push(yi);
        }
        for (xi, &e) in filtered_exits.iter().enumerate() {
            let (cx, cy) = ((e.1.x / cell).floor() as i64, (e.1.y / cell).floor() as i64);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(near) = grid.get(&(cx + dx, cy + dy)) else { continue };
                    for &yi in near {
                        consider(xi, e, yi, filtered_entries[yi]);
                    }
                }
            }
        }
    }
    let (d, _, _, x, y) = best?;
    if d > reach + 2e-6 || (x.is_none() && y.is_none()) {
        return None;
    }
    let left = x.map(|j| turned_back(a, j + 1, along_middle(sa, j + 1, na - 2, min_stitch), min_stitch));
    let entered = match y {
        Some(i) => {
            // (Toward the end the column begins at: its top stitching may
            // run either way, its underlay having gone up it and back or
            // only up it. On closed rings where both ends meet `sb[0]`,
            // walk the shorter arc around the ring.)
            let from = b.under.0.max(1);
            let mid = |k: usize| sb[k].lerp(sb[k + 1], 0.5);
            let (df, dl) = (mid(from).dist(sb[0]), mid(nb - 2).dist(sb[0]));
            let to = if (df - dl).abs() <= SPLIT_RUN && df.max(dl) <= SPLIT_RUN {
                if i.saturating_sub(from) <= (nb - 2).saturating_sub(i) {
                    from
                } else {
                    nb - 2
                }
            } else if df <= dl {
                from
            } else {
                nb - 2
            };
            let mut way = vec![sb[i]];
            way.extend(along_middle(sb, i, to, min_stitch));
            short_of(&mut way, sb[0], min_stitch);
            let run = way.len();
            way.extend(sb.iter().copied());
            let mut p = Piece::fixed(way);
            p.column = b.column;
            p.under = (b.under.0 + run, 0);
            p.glyph = b.glyph;
            p
        }
        None => b.clone(),
    };
    // (No stitch longer than either column's own longest, or SPLIT_RUN.)
    let longest = |pts: &[P]| pts.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max);
    let most = longest(sa).max(longest(sb)).max(SPLIT_RUN) + 1e-6;
    let fits = |p: &Piece| longest(&p.pts) <= most;
    if !fits(&entered) || left.as_ref().is_some_and(|(f, l)| !fits(f) || !fits(l)) {
        return None;
    }
    Some((left, entered))
}

/// Each way of sewing a column in [`LetterGraph`], and the columns its end is at.
struct LetterWay {
    piece: usize,
    start: P,
    end: P,
    reach: Reach,
}

/// Static column-touch/join graph for up to [`SEARCH_COLUMNS`] columns, built
/// once and reused across [`ORDER_SEARCHES`] lazy-constraint search passes.
struct LetterGraph {
    ways: Vec<LetterWay>,
    joined_bits: Vec<u64>,
    touch_bits: Vec<u64>,
    letters: Vec<Vec<usize>>,
    from_at: Reach,
    /// A fingerprint of all of it that a search reads whatever letter it's
    /// of: the ways, and which columns are joined and which touch.
    key: u64,
}

impl LetterGraph {
    fn build(
        outlines: &[&Vec<Polyline>],
        ends: &[ColumnWay],
        from: Option<P>,
        near: f64,
        drawn: bool,
    ) -> Option<Self> {
        let n = outlines.len();
        if n == 0 || n > SEARCH_COLUMNS {
            return None;
        }
        let boxes: Vec<Bounds> = outlines
            .iter()
            .map(|rings| {
                let mut b = Bounds::empty();
                rings.iter().flatten().for_each(|&p| b.add(p));
                Bounds {
                    min: P::new(b.min.x - near, b.min.y - near),
                    max: P::new(b.max.x + near, b.max.y + near),
                }
            })
            .collect();
        // A point is at a column when it's in it or a hop from its outline:
        // how far from it (nothing, in it), or infinitely far if further.
        let at = |p: P, i: usize| -> f64 {
            let b = &boxes[i];
            if p.x < b.min.x || p.x > b.max.x || p.y < b.min.y || p.y > b.max.y {
                return f64::INFINITY;
            }
            let rings = outlines[i];
            if crate::geom::point_inside(rings, FillRule::EvenOdd, p) {
                return 0.0;
            }
            let d = rings
                .iter()
                .map(|r| dist_to_ring(r, p))
                .fold(f64::INFINITY, f64::min);
            if d <= near { d } else { f64::INFINITY }
        };
        // Columns touch when a point of one's outline is at the other; and
        // they're one piece of ground when it's on the other, or all but.
        let mut touch = vec![false; n * n];
        let mut joined = vec![false; n * n];
        for i in 0..n {
            for j in i + 1..n {
                if !overlaps(&boxes[i], &boxes[j]) {
                    continue;
                }
                let d = outlines[i]
                    .iter()
                    .flatten()
                    .map(|&p| at(p, j))
                    .chain(outlines[j].iter().flatten().map(|&p| at(p, i)))
                    .fold(f64::INFINITY, f64::min);
                for k in [i * n + j, j * n + i] {
                    touch[k] = d.is_finite();
                    joined[k] = d <= ONE_GROUND;
                }
            }
        }
        let ways: Vec<LetterWay> = ends
            .iter()
            .map(|w| {
                let end_at: Vec<f64> = (0..n).map(|j| at(w.end, j)).collect();
                LetterWay {
                    piece: w.piece,
                    start: w.start,
                    end: w.end,
                    reach: Reach::of(&end_at),
                }
            })
            .collect();
        let (joined_bits, touch_bits) = (bit_masks(&joined, n), bit_masks(&touch, n));
        // The columns that touch, a letter at a time: each is sewn whole, the
        // nearest next.
        let mut letters: Vec<Vec<usize>> = Vec::new();
        let mut placed = vec![false; n];
        for i in 0..n {
            if placed[i] {
                continue;
            }
            let mut letter = vec![i];
            placed[i] = true;
            let mut k = 0;
            while k < letter.len() {
                for j in 0..n {
                    if touch[letter[k] * n + j] && !placed[j] {
                        placed[j] = true;
                        letter.push(j);
                    }
                }
                k += 1;
            }
            letters.push(letter);
        }
        if drawn {
            letters = in_turn(&letters, n);
        }
        let from_at = Reach::of(
            &(0..n)
                .map(|j| from.map_or(f64::INFINITY, |p| at(p, j)))
                .collect::<Vec<f64>>(),
        );
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = hasher();
            ways.len().hash(&mut h);
            for w in &ways {
                w.piece.hash(&mut h);
                for v in [w.start.x, w.start.y, w.end.x, w.end.y] {
                    v.to_bits().hash(&mut h);
                }
                w.reach.at.hash(&mut h);
                w.reach.nearest.hash(&mut h);
            }
            joined_bits.hash(&mut h);
            touch_bits.hash(&mut h);
            h.finish()
        };
        Some(LetterGraph {
            ways,
            joined_bits,
            touch_bits,
            letters,
            from_at,
            key,
        })
    }

    /// `kept`: what the search of each letter found the last time it was
    /// given the same, used again in place of searching, and where what's
    /// found now is kept for the next time (memoization). A letter is
    /// searched on its own, from where the letter before left the thread,
    /// so it's kept on its own, by everything its search reads: the graph,
    /// the letter, where the thread is and which columns that's at, the
    /// columns sewn, the way sewn last, the steps of it that are `known`,
    /// `near`, `drawn` and `below`; and, of the last letter, what
    /// `reaches_next` said of each place it was asked about (see
    /// [`KeptLetter`]). So a search with it finds what one without does,
    /// its count of steps too.
    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        from: Option<P>,
        reaches_next: Option<&dyn Fn(P) -> bool>,
        near: f64,
        drawn: bool,
        known: &HashMap<Step, bool>,
        below: usize,
        kept: Option<&Kept>,
        linked: Option<(Linked, &[&Vec<Polyline>])>,
        entry: u64,
    ) -> Option<ColumnOrder> {
        let n = self.touch_bits.len();
        // Every order of a letter's columns, nearest next first (so the first
        // one finished is the order sewing would take anyway), keeping the
        // one with fewest cuts. (Drawn, only the next column's ways.)
        use std::collections::hash_map::Entry;
        struct Search<'a> {
            ways: &'a [LetterWay],
            /// The pieces to order (a bit each), and how many; and the ways
            /// to sew them, in the order they were given.
            letter: u64,
            count: usize,
            mine: Vec<usize>,
            near: f64,
            /// The columns the thread is at as it comes to the letter.
            from_at: &'a Reach,
            /// Which columns each is one piece of ground with, and which
            /// each touches, a bit each.
            joined: &'a [u64],
            touch: &'a [u64],
            reaches_next: Option<&'a dyn Fn(P) -> bool>,
            drawn: bool,
            /// The columns the letter can begin with uncut, a linked letter
            /// having been left beside them (see [`within_reach`]).
            entered: u64,
            /// Steps tried out (see [`Step`]) that are this letter's: whether
            /// each was cut, whatever the hop or the ground says; and the
            /// way sewn before the letter, for those.
            told: QuickMap<Step, bool>,
            before: usize,
            budget: usize,
            /// The steps taken.
            steps: usize,
            /// Only orders of fewer cuts than this are wanted.
            below: usize,
            first: Option<(usize, Vec<usize>)>,
            best: Option<(usize, Vec<usize>)>,
            path: Vec<usize>,
            /// The fewest cuts each state has been come to with: the columns
            /// sewn, and the way the last was.
            seen: QuickMap<(u64, usize), usize>,
            /// The letter's ways nearest first from where each way leaves
            /// the thread (by the way's place; and last, from where the
            /// thread comes to the letter), each with how far: sorted when
            /// first gone on from, as every step from there goes on by the
            /// same ones in the same order, but for those sewn by then.
            nearest: Vec<Option<Arc<Vec<(f64, usize)>>>>,
        }
        impl Search<'_> {
            /// The fewest cuts sewing what's left takes: thread goes on
            /// unseen only under columns still to sew (or a hop, to one that
            /// touches), so every group of them that touches no other, but
            /// the one it goes on to, is come to by a cut (branch and bound's
            /// lower bound).
            fn least(&self, sewn: u64) -> usize {
                let mut left = self.letter & !sewn;
                let mut groups: usize = 0;
                while left != 0 {
                    left &= !flood(1 << left.trailing_zeros(), left, self.touch);
                    groups += 1;
                }
                groups.saturating_sub(1)
            }
            fn go(&mut self, here: Option<P>, sewn: u64, cuts: usize, bound: &mut Option<u8>) {
                if self.budget == 0 && (self.first.is_some() || self.below != usize::MAX) {
                    return;
                }
                let limit = self
                    .best
                    .as_ref()
                    .map_or(self.below, |b| b.0.min(self.below));
                if limit <= cuts {
                    return;
                }
                // (What's left to sew and where the thread is are all that
                // what follows depends on: come to again with as many cuts
                // made, there's nothing better to find from here.)
                let state = (sewn, self.path.last().copied().unwrap_or(usize::MAX));
                match self.seen.entry(state) {
                    Entry::Occupied(least) if *least.get() <= cuts => return,
                    Entry::Occupied(mut least) => *least.get_mut() = cuts,
                    Entry::Vacant(new) => {
                        new.insert(cuts);
                    }
                }
                if limit != usize::MAX
                    && limit <= cuts + usize::from(*bound.get_or_insert_with(|| self.least(sewn) as u8))
                {
                    return;
                }
                self.budget = self.budget.saturating_sub(1);
                self.steps += 1;
                if self.path.len() == self.count {
                    let last = &self.ways[*self.path.last().unwrap()];
                    let cuts = cuts + self.reaches_next.is_some_and(|f| !f(last.end)) as usize;
                    if self.first.is_none() {
                        self.first = Some((cuts, self.path.clone()));
                    }
                    if self.best.as_ref().is_none_or(|b| cuts < b.0) {
                        self.best = Some((cuts, self.path.clone()));
                    }
                    return;
                }
                let ways = self.ways;
                let first_left = (self.letter & !sewn).trailing_zeros() as usize;
                // (A stable sort, so those as near as each other stay in
                // the order given, with or without the ones between them
                // that are sewn already.)
                let from = self.path.last().copied().unwrap_or(ways.len());
                let next = match &self.nearest[from] {
                    Some(next) => next.clone(),
                    None => {
                        // (Squared distances: they sort the same, and need
                        // no root.)
                        let mut next: Vec<(f64, usize)> = self
                            .mine
                            .iter()
                            .map(|&w| {
                                let d = here.map_or(0.0, |p| {
                                    let v = p - ways[w].start;
                                    v.x * v.x + v.y * v.y
                                });
                                (d, w)
                            })
                            .collect();
                        next.sort_by(|a, b| a.0.total_cmp(&b.0));
                        let next = Arc::new(next);
                        self.nearest[from] = Some(next.clone());
                        next
                    }
                };
                let last = self.path.last().copied().unwrap_or(self.before);
                let here_at: &Reach = match self.path.last() {
                    Some(&last) => &ways[last].reach,
                    None => self.from_at,
                };
                // Each way of sewing a piece leaves the same groups behind.
                // At most 64 pieces, so the cut bound fits in one byte.
                let mut bounds = [None; SEARCH_COLUMNS];
                let mut hidden = None;
                for &(d, w) in next.iter() {
                    let way = &ways[w];
                    if sewn & (1 << way.piece) != 0 || (self.drawn && way.piece != first_left) {
                        continue;
                    }
                    // (Nothing more is searched once the time's up, or the
                    // best order has no more cuts than there are already.)
                    if self.budget == 0 && (self.first.is_some() || self.below != usize::MAX) {
                        break;
                    }
                    let limit = self
                        .best
                        .as_ref()
                        .map_or(self.below, |b| b.0.min(self.below));
                    if limit <= cuts {
                        break;
                    }
                    let after = sewn | 1 << way.piece;
                    // (Nor from a state come to before with no more cuts
                    // than there are without this step's.)
                    let seen = self.seen.get(&(after, w));
                    if seen.is_some_and(|&least| least <= cuts) {
                        continue;
                    }
                    let cut = here.is_some()
                        && !(self.path.is_empty() && self.entered & (1 << way.piece) != 0)
                        && match self.told.get(&(sewn, last, w)) {
                            Some(&cut) => cut,
                            None if d > self.near * self.near => {
                                let reachable = hidden.get_or_insert_with(|| {
                                    hidden_destinations(here_at, sewn, self.joined, self.touch)
                                });
                                *reachable & (1 << way.piece) == 0
                            }
                            None => false,
                        };
                    self.path.push(w);
                    self.go(Some(way.end), after, cuts + cut as usize, &mut bounds[way.piece]);
                    self.path.pop();
                }
            }
        }
        let mut letters = self.letters.clone();
        // (A linked letter is left from beside the next: see
        // [`Linked::exit`].)
        let leave = |last: &LetterWay, letters: &[Vec<usize>]| -> Option<(P, f64)> {
            let (l, outlines) = linked?;
            l.exit(last.piece, outlines, letters)
        };
        // (The columns a linked letter left beside goes on to uncut: see
        // [`within_reach`]. The first letter's, as the caller says.)
        let empty_reach = Reach { at: 0, nearest: Vec::new() };
        let mut entered: u64 = entry;
        let mut here: Option<P> = from;
        let mut here_at: &Reach = &self.from_at;
        let mut sewn: u64 = 0;
        let mut order: Vec<usize> = Vec::with_capacity(n);
        let mut first_order: Vec<usize> = Vec::with_capacity(n);
        let mut total = 0;
        let mut searched = 0;
        while !letters.is_empty() {
            let reach = |letter: &Vec<usize>| {
                here.map_or(0.0, |p| {
                    self.ways
                        .iter()
                        .filter(|w| letter.contains(&w.piece))
                        .map(|w| p.dist(w.start))
                        .fold(f64::INFINITY, f64::min)
                })
            };
            let k = (0..letters.len())
                .filter(|_| !drawn)
                .min_by(|&a, &b| reach(&letters[a]).total_cmp(&reach(&letters[b])))
                .unwrap_or(0);
            let letter = letters.remove(k);
            let letter_bits: u64 = letter.iter().fold(0, |m, &i| m | 1 << i);
            let before = order.last().copied().unwrap_or(usize::MAX);
            // (Only the last letter leads on to the next object.)
            let reaches_next = reaches_next.filter(|_| letters.is_empty());
            // The steps tried out that are this letter's: from the columns
            // sewn before it and any of its own, to one of its ways. (The
            // search looks up no others.)
            let mut told: Vec<(Step, bool)> = known
                .iter()
                .filter(|((s, _, w), _)| {
                    s & !letter_bits == sewn
                        && self
                            .ways
                            .get(*w)
                            .is_some_and(|w| letter_bits & (1 << w.piece) != 0)
                })
                .map(|(&step, &cut)| (step, cut))
                .collect();
            told.sort_unstable();
            let key = kept.map(|_| {
                use std::hash::{Hash, Hasher};
                let mut h = hasher();
                self.key.hash(&mut h);
                letter_bits.hash(&mut h);
                here.map(|p| [p.x.to_bits(), p.y.to_bits()]).hash(&mut h);
                here_at.at.hash(&mut h);
                here_at.nearest.hash(&mut h);
                sewn.hash(&mut h);
                before.hash(&mut h);
                told.hash(&mut h);
                near.to_bits().hash(&mut h);
                drawn.hash(&mut h);
                below.hash(&mut h);
                reaches_next.is_some().hash(&mut h);
                (entered & letter_bits).hash(&mut h);
                h.finish()
            });
            let again = kept
                .zip(key)
                .and_then(|(kept, key)| kept.letter(key, reaches_next));
            if let Some(found) = again {
                searched += found.steps;
                let (first, (cuts, path)) = (found.first.as_ref()?, found.best.as_ref()?);
                total += cuts;
                first_order.extend(&first.1);
                let last = &self.ways[*path.last()?];
                let left = leave(last, &letters);
                here = left.map(|l| l.0).or(Some(last.end));
                entered = left.zip(linked).map_or(0, |((p, r), (_, outlines))| {
                    within_reach(outlines, letters.iter().flatten().copied(), p, r)
                });
                here_at = if left.is_some() { &empty_reach } else { &last.reach };
                sewn |= letter_bits;
                order.extend(path);
                continue;
            }
            // (Each place it asks whether the next object is reached from,
            // and the answer: asked once, and kept with what's found.)
            let asked: RefCell<Vec<(P, bool)>> = RefCell::new(Vec::new());
            let ask = |p: P| -> bool {
                let bits = |q: P| [q.x.to_bits(), q.y.to_bits()];
                let was = asked
                    .borrow()
                    .iter()
                    .find(|(q, _)| bits(*q) == bits(p))
                    .map(|a| a.1);
                if let Some(was) = was {
                    return was;
                }
                let reached = reaches_next.is_some_and(|f| f(p));
                asked.borrow_mut().push((p, reached));
                reached
            };
            let reaches_next = match (kept, reaches_next) {
                (Some(_), Some(_)) => Some(&ask as &dyn Fn(P) -> bool),
                (_, f) => f,
            };
            let mut search = Search {
                ways: &self.ways,
                letter: letter_bits,
                count: letter.len(),
                mine: (0..self.ways.len())
                    .filter(|&w| letter_bits & (1 << self.ways[w].piece) != 0)
                    .collect(),
                near,
                from_at: here_at,
                joined: &self.joined_bits,
                touch: &self.touch_bits,
                reaches_next,
                drawn,
                entered: entered & letter_bits,
                told: told.into_iter().collect(),
                before,
                // (A letter of many columns as long as one of few: the best
                // order it finds in that time. In the order drawn, there are
                // only a few ways to each.)
                budget: if drawn { usize::MAX } else { ORDER_BUDGET },
                steps: 0,
                below,
                first: None,
                best: None,
                path: Vec::new(),
                seen: QuickMap::default(),
                nearest: vec![None; self.ways.len() + 1],
            };
            search.go(here, sewn, 0, &mut None);
            searched += search.steps;
            let (steps, first, best) = (search.steps, search.first, search.best);
            if let (Some(kept), Some(key)) = (kept, key) {
                kept.keep_letter(
                    key,
                    Arc::new(KeptLetter {
                        asked: asked.take(),
                        steps,
                        first: first.clone(),
                        best: best.clone(),
                    }),
                );
            }
            let (first, (cuts, path)) = (first?, best?);
            total += cuts;
            first_order.extend(first.1);
            let last = &self.ways[*path.last()?];
            let left = leave(last, &letters);
            here = left.map(|l| l.0).or(Some(last.end));
            entered = left.zip(linked).map_or(0, |((p, r), (_, outlines))| {
                within_reach(outlines, letters.iter().flatten().copied(), p, r)
            });
            here_at = if left.is_some() { &empty_reach } else { &last.reach };
            sewn |= letter_bits;
            order.extend(path);
        }
        Some(ColumnOrder {
            cuts: total,
            searched,
            order,
            first: first_order,
        })
    }
}


/// Columns that touch (`letters`, of `n` columns) taken in the order
/// they're drawn: each run of them one after another in the same letter,
/// in turn. (A column of one letter sewn between two of another's parts
/// it in two, as sewing does.)
fn in_turn(letters: &[Vec<usize>], n: usize) -> Vec<Vec<usize>> {
    let mut of = vec![0; n];
    for (k, letter) in letters.iter().enumerate() {
        for &i in letter {
            of[i] = k;
        }
    }
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|&j| of[j] == of[i]) => run.push(i),
            _ => runs.push(vec![i]),
        }
    }
    runs
}

/// How far the stitches of a column that ends against the side of another
/// are carried on under it, units.
const BUTT_LAP: f64 = 4.0;

/// Where the stitches of each of a part's columns run on past its ends:
/// one that ends against the side of another (a stem at its serif, a bar
/// at a stem, a bowl at its stem) is sewn a little way under it.
///
/// Ended at the cut between them, the stem's last stitch lies along the
/// cut, and the serif's come down to it end on: a row of points, with the
/// fabric showing between them. A row of the stem's stitches
/// [`BUTT_LAP`] past the cut lies across those points.
///
/// Not an end that meets the end of another column (the halves
/// [`through`] makes, a stroke cut across): their stitches lie side by
/// side there, as they do within a column. And the columns are left as
/// they are, ending where they meet: it's only stitches that lap.
fn laps(columns: &[Rails], inside: &dyn Fn(P) -> bool) -> Vec<satin::Laps> {
    // Each open column's ends: the column, whether it's the end it starts
    // at, and where its rails end there.
    let ends: Vec<(usize, bool, P, P)> = columns
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.closed && r.a.len() > 1 && r.b.len() > 1)
        .flat_map(|(k, r)| {
            [
                (k, true, r.a[0], r.b[0]),
                (k, false, r.a[r.a.len() - 1], r.b[r.b.len() - 1]),
            ]
        })
        .collect();
    // The way a rail runs out of its end (from a few units back along it).
    let out = |rail: &[P], start: bool| -> P {
        let tip = if start { rail[0] } else { rail[rail.len() - 1] };
        let mut back = tip;
        for k in 1..rail.len() {
            back = if start {
                rail[k]
            } else {
                rail[rail.len() - 1 - k]
            };
            if back.dist(tip) >= 3.0 {
                break;
            }
        }
        tip - back
    };
    // (Each open column's outline, for what's carried on under it.)
    let rings: Vec<Option<Polyline>> = columns
        .iter()
        .map(|r| if r.closed { None } else { r.outline().into_iter().next() })
        .collect();
    let mut laps = vec![satin::NO_LAPS; columns.len()];
    for (i, &(k, start, pa, pb)) in ends.iter().enumerate() {
        let met = ends.iter().enumerate().any(|(j, &(_, _, qa, qb))| {
            j != i
                && ((pa.dist(qa) < 1.0 && pb.dist(qb) < 1.0)
                    || (pa.dist(qb) < 1.0 && pb.dist(qa) < 1.0))
        });
        let r = &columns[k];
        let u = out(&r.a, start).norm() + out(&r.b, start).norm();
        if pa.dist(pb) < 1.0 || met || u.len() < 1e-6 {
            continue;
        }
        let u = u.norm();
        // An end on the shape's own outline has nothing beyond it.
        let mid = pa.lerp(pb, 0.5);
        if !inside(mid) || !inside(mid + u) {
            continue;
        }
        // Nor one that's carried on under the stem already (see
        // `columns::stem_end`): its stitches end well inside the column it
        // ends against, which covers them, and a row more is a heap. (Both
        // corners and the middle: an end with a corner out of the other
        // isn't under it.)
        let buried = rings.iter().enumerate().any(|(j, ring)| {
            j != k
                && ring.as_ref().is_some_and(|ring| {
                    [pa, pb, mid].iter().all(|&p| {
                        crate::geom::point_inside(std::slice::from_ref(ring), FillRule::EvenOdd, p)
                            && dist_to_ring(ring, p) > crate::stitch::columns::BURIED
                    })
                })
        });
        if buried {
            continue;
        }
        // (Less far under a thin column: no further than halfway
        // through it, where its own stitches hide the row.)
        laps[k][if start { 0 } else { 1 }] = [BUTT_LAP, BUTT_LAP * 0.5]
            .into_iter()
            .find(|&lap| {
                [pa, pb, mid]
                    .iter()
                    .all(|&p| inside(p + u * lap) && inside(p + u * (2.0 * lap)))
            })
            .map(|lap| (pa + u * lap, pb + u * lap));
    }
    laps
}

/// The shortest part [`through`] cuts a column into, and the hop it takes
/// the thread to make without a cut, units: the planner's usual one
/// (`PlanOptions::max_jump_no_trim`, 10) less the most a stitch reaches
/// past its rails (pull compensation, 0.3 mm at most). `through` works
/// from the outline alone, before there are stitches or settings, from
/// where the rails end; an order that needs a whole hop there needs more
/// than one from where the stitches end, and is cut after all. (Its
/// guess is the one thing in a satin's order not tried out: see
/// `plan_shown`. Measured on the letter census, this margin saves CAT's
/// letters 23 cuts and costs Cut's 3.)
const THROUGH_PART: f64 = 12.0;
const THROUGH_HOP: f64 = 7.0;
/// The most choices of joins [`through`] tries (a bound on its time:
/// every choice of up to 6 joins). Capitals with a serif on every stroke
/// need several cut: every choice of up to 4 (15 tries) cost the letter
/// census over a hundred cuts.
const THROUGH_TRIES: usize = 63;

/// A part's columns, with those cut in two that the thread couldn't
/// otherwise get past without a cut of its own.
///
/// A column that another ends against the side of (the serif under a
/// stem) is a dead end: sewn from one tip to the other, the thread comes
/// out at a tip, with the stem it has to go on from back in the middle
/// and the serif just sewn in the way. A letter can end on one of those,
/// but not on two (the feet of an n, the serifs of a v). Cut in two where
/// the stem meets it, each half is sewn from its tip in to the stem, and
/// the thread is where it needs to be. (The halves' stitches lie the same
/// way, side by side, so the join doesn't show as one.) Only where that
/// saves a cut, and at as few joins as do.
fn through(columns: Vec<Rails>, touching: &[P]) -> Vec<Rails> {
    let n = columns.len();
    if !(2..=ORDER_COLUMNS).contains(&n) || columns.iter().any(|r| r.closed) {
        if trim_report() && n >= 2 {
            eprintln!(
                "through: {n} columns, not cut ({})",
                if n > ORDER_COLUMNS {
                    "too many"
                } else {
                    "a ring among them"
                }
            );
        }
        return columns;
    }
    let tips = |r: &Rails| -> Option<(P, P)> {
        Some((
            r.a.first()?.lerp(*r.b.first()?, 0.5),
            r.a.last()?.lerp(*r.b.last()?, 0.5),
        ))
    };
    let outline = Rails::outline;
    // (The fewest cuts an order of them takes, if fewer than `below`.)
    let cuts = |columns: &[Rails], below: usize| -> Option<usize> {
        let outlines: Vec<Vec<Polyline>> = columns.iter().map(outline).collect();
        let mut ends = Vec::with_capacity(columns.len() * 2);
        for (piece, r) in columns.iter().enumerate() {
            let (start, end) = tips(r)?;
            // (It can end on either side: see `end_stitch`.)
            for (turned, start, sides) in [
                (false, start, [r.a.last()?, r.b.last()?]),
                (true, end, [r.a.first()?, r.b.first()?]),
            ] {
                for &end in sides {
                    ends.push(ColumnWay {
                        piece,
                        turned,
                        start,
                        end,
                    });
                }
            }
        }
        let outlines: Vec<&Vec<Polyline>> = outlines.iter().collect();
        fewest_cuts(
            &outlines,
            &ends,
            None,
            None,
            THROUGH_HOP,
            false,
            &HashMap::new(),
            below,
            None,
            None,
        )
        .map(|found| found.cuts)
    };
    let Some(whole) = cuts(&columns, usize::MAX) else {
        return columns;
    };
    if whole == 0 {
        return columns;
    }
    // Where a column's end is against another's side, far enough from
    // that one's ends to cut it there: the column to cut, and where.
    let mut joins: Vec<(usize, P)> = Vec::new();
    for (i, r) in columns.iter().enumerate() {
        let Some((start, end)) = tips(r) else {
            continue;
        };
        for tip in [start, end] {
            for (j, bar) in columns.iter().enumerate() {
                let ring = &outline(bar)[0];
                if j != i
                    && (crate::geom::point_inside(
                        std::slice::from_ref(ring),
                        FillRule::EvenOdd,
                        tip,
                    ) || dist_to_ring(ring, tip) <= THROUGH_HOP)
                    && satin::split_at(bar, tip, THROUGH_PART).is_some()
                {
                    joins.push((j, tip));
                }
            }
        }
    }
    // And where two parts of the letter touch at a point (`touching`),
    // each column that runs past it: the thread goes from one part to the
    // other there, and nowhere else.
    for &at in touching {
        for (j, bar) in columns.iter().enumerate() {
            if dist_to_ring(&outline(bar)[0], at) <= THROUGH_HOP
                && satin::split_at(bar, at, THROUGH_PART).is_some()
            {
                joins.push((j, at));
            }
        }
    }
    if joins.is_empty() {
        return columns;
    }
    // The columns with some of the joins cut (a bit each).
    let cut_at = |chosen: u32| -> Vec<Rails> {
        let mut out = Vec::with_capacity(n + joins.len());
        for (j, bar) in columns.iter().enumerate() {
            let mut parts = vec![bar.clone()];
            for (k, &(at, tip)) in joins.iter().enumerate() {
                if at != j || chosen & (1 << k) == 0 {
                    continue;
                }
                // (A column two others end against is cut at each: the
                // part this one is on is the one that can be.)
                if let Some((i, (head, tail))) = parts
                    .iter()
                    .enumerate()
                    .find_map(|(i, part)| Some((i, satin::split_at(part, tip, THROUGH_PART)?)))
                {
                    parts.splice(i..=i, [head, tail]);
                }
            }
            out.extend(parts);
        }
        out
    };
    // Every choice of them, fewest joins first (at most 31: a bit each),
    // for as many tries as `THROUGH_TRIES`: the first that saves most.
    let m = joins.len().min(31) as u32;
    let mut best: Option<(usize, Vec<Rails>)> = None;
    let mut tries = 0;
    'sizes: for k in 1..=m {
        // (The choices of k of them in turn: Gosper's hack.)
        let mut chosen: u32 = (1 << k) - 1;
        while chosen < 1 << m {
            if tries == THROUGH_TRIES {
                break 'sizes;
            }
            tries += 1;
            let cut = cut_at(chosen);
            if cut.len() <= ORDER_COLUMNS
                && let Some(c) = cuts(&cut, best.as_ref().map_or(whole, |b| b.0))
            {
                best = Some((c, cut));
                if c == 0 {
                    break 'sizes;
                }
            }
            let low = chosen & chosen.wrapping_neg();
            let up = chosen + low;
            chosen = up | (((chosen ^ up) >> 2) / low);
        }
    }
    if trim_report() {
        eprintln!(
            "through: {n} columns, expected {whole} cuts whole; {}",
            match &best {
                Some((c, cut)) => format!("cut at {} joins, expecting {c}", cut.len() - n),
                None => "no join cut saves one".to_string(),
            }
        );
    }
    best.map_or(columns, |b| b.1)
}

/// The order to sew a fill's sections in, and which way each (true: from
/// its other end), when that keeps the thread's way between them off
/// rows already sewn: under rows still to come instead, where it's
/// covered. `None` to go on as usual (nearest next): when that's as
/// good, or there are too many sections to try every order.
///
/// Going to whichever section is nearest can sew the big one first and
/// leave a small one beside where it began; the way to that is then
/// across the big one, a line of running stitch on top of the fill.
///
/// With an end point (`exit`), only orders that finish on a section that
/// ends about as near it as any can are tried, and the best of them is
/// taken even where the usual way would do: a section may then be one
/// that's sewn as it is (sewn toward the end point; see
/// [`crate::stitch::fill::tatami_toward`]).
///
/// `from_start`: `from` is the object's start point, which the first
/// section is reached from under the fill (see the sewing: straight, or
/// round the inside of the outline) or the start isn't kept to, which is
/// as good as a cut (the thread comes from wherever the object before left
/// it, which is likely why the start is where it is).
#[allow(clippy::too_many_arguments)]
fn section_order(
    pieces: &[Piece],
    from: Option<P>,
    from_start: bool,
    exit: Option<P>,
    area: &Grown,
    solid_ends: &dyn Fn(P, P) -> bool,
    ring: &TravelRings,
    zone: &dyn Fn() -> Option<Arc<crate::route::Zone>>,
    opt: &PlanOptions,
) -> Option<Vec<(usize, bool)>> {
    let n = pieces.len();
    let most = 8;
    if !(2..=most).contains(&n)
        || pieces.iter().any(|p| {
            p.ring || p.pts.len() < 2 || (p.alt.is_none() && exit.is_none())
        })
    {
        return None;
    }
    // A state `s` is a section (`s / 2`) and whether it's turned (odd):
    // one that can't be turned has no turned state.
    let can = |s: usize| s % 2 == 0 || pieces[s / 2].alt.is_some();
    let rows: Vec<Vec<(P, P)>> = pieces.iter().map(|p| straight_runs(&p.pts)).collect();
    // Which states an order may finish on.
    let last_ok: Vec<bool> = match exit {
        None => vec![true; 2 * n],
        Some(e) => {
            let d = |s: usize| {
                let pts = if s % 2 == 1 {
                    pieces[s / 2].alt.as_ref().unwrap()
                } else {
                    &pieces[s / 2].pts
                };
                pts.last().unwrap().dist(e)
            };
            let nearest = (0..2 * n).filter(|&s| can(s)).map(d).fold(f64::INFINITY, f64::min);
            (0..2 * n).map(|s| can(s) && d(s) <= nearest + END_TIE).collect()
        }
    };
    // A section sewn one way or the other: where it starts and ends.
    let ends = |i: usize, turned: bool| -> (P, P) {
        let pts = if turned {
            pieces[i].alt.as_ref().unwrap()
        } else {
            &pieces[i].pts
        };
        (pts[0], *pts.last().unwrap())
    };
    // The ways from the end of one to the start of another: each as how
    // long it is, how many rows of each section it crosses, and whether
    // it's round the edge (where a line over rows shows least, and is how
    // it's always been done) or straight across. (None at all: the
    // thread is cut.) A short hop crosses nothing that matters.
    type Way = (f64, Vec<usize>, bool);
    // (The ground under what's sewn later is worked out when a way first
    // needs it: most fills never get that far.)
    let zone_once: std::cell::OnceCell<Option<Arc<crate::route::Zone>>> = Default::default();
    let ways = |a: P, b: P| -> Vec<Way> {
        let gap = a.dist(b);
        if gap > opt.min_stitch && !solid_ends(a, b) {
            return Vec::new();
        }
        if gap <= opt.max_jump_no_trim {
            return vec![(gap, vec![0; n], false)];
        }
        let mut out: Vec<Way> = Vec::new();
        let mut add = |path: Vec<P>, edge: bool| {
            let len = crate::geom::polyline_length(&path);
            out.push((
                len,
                rows.iter().map(|r| crossings(&path, r)).collect(),
                edge,
            ));
        };
        if gap <= opt.travel_inside && area.segment_inside(a, b, 2.0) {
            add(vec![a, b], false);
        }
        if opt.travel_route > 0.0
            && let Some(mut path) = route_along(ring, a, b, opt.travel_route)
        {
            path.insert(0, a);
            add(path, true);
        }
        // Under what's sewn later: covered by a later object, so rows of
        // this fill already sewn beneath it won't show the travel line.
        // (Not when the straight way can't be bettered: no longer, and
        // over too few rows to count, whatever's been sewn.)
        let straight = out.first().is_some_and(|w| !w.2 && w.1.iter().sum::<usize>() <= FEW_ROWS);
        if !straight
            && let Some(z) = zone_once.get_or_init(zone).as_deref()
            && let Some(mut path) = z.route_from(a, b, opt.travel_route, opt.max_jump_no_trim)
        {
            path.insert(0, a);
            out.push((crate::geom::polyline_length(&path), vec![0; n], false));
        }
        out
    };
    // (Cuts, rows crossed round the edge, length): less is better, in
    // that order. Straight across rows already sewn isn't a way at all.
    type Cost = (usize, usize, f64);
    let plus = |a: Cost, b: Cost| (a.0 + b.0, a.1 + b.1, a.2 + b.2);
    let less =
        |a: &Cost, b: &Cost| (a.0, a.1) < (b.0, b.1) || ((a.0, a.1) == (b.0, b.1) && a.2 < b.2);
    // (Each looked for when first asked: the usual order alone may show
    // there's nothing to better.)
    let between: Vec<std::cell::OnceCell<Vec<Way>>> = (0..4 * n * n).map(|_| Default::default()).collect();
    let between_ways = |s: usize, t: usize| -> &Vec<Way> {
        between[s * 2 * n + t].get_or_init(|| {
            if s / 2 == t / 2 || !can(s) || !can(t) {
                Vec::new()
            } else {
                ways(ends(s / 2, s % 2 == 1).1, ends(t / 2, t % 2 == 1).0)
            }
        })
    };
    // From state `s` (a section and which way it was sewn) to `t`, with
    // the sections in `sewn` done.
    let step = |sewn: usize, s: usize, t: usize| -> Cost {
        between_ways(s, t)
            .iter()
            .filter_map(|(len, over, edge)| {
                let seen: usize = (0..n).filter(|k| sewn >> k & 1 == 1).map(|k| over[k]).sum();
                // Over rows already sewn it isn't a way, unless the
                // document says to sew over them: then round the edge is,
                // the fewer rows the better.
                match (seen > FEW_ROWS, opt.over_sewn && *edge) {
                    (false, _) => Some((0, 0, *len)),
                    (true, true) => Some((0, seen, *len)),
                    (true, false) => None,
                }
            })
            .reduce(|a, b| if less(&b, &a) { b } else { a })
            .unwrap_or((1, 0, 0.0))
    };
    let first = |t: usize| -> Cost {
        let Some(f) = from else {
            return (0, 0, 0.0);
        };
        let to = ends(t / 2, t % 2 == 1).0;
        let gap = f.dist(to);
        if !from_start || gap <= opt.min_stitch || (solid_ends(f, to) && area.segment_inside(f, to, 2.0)) {
            return (0, 0, gap);
        }
        ways(f, to)
            .iter()
            .map(|w| (0, 0, w.0))
            .reduce(|a, b| if less(&b, &a) { b } else { a })
            .unwrap_or((1, 0, gap))
    };

    // As usual: whichever start is nearest, each time. (With an end
    // point, the usual way is the planner's own, which keeps a section
    // for last: not this, so not compared with.)
    let usual: Cost = if exit.is_some() {
        (usize::MAX, usize::MAX, f64::INFINITY)
    } else {
        let mut here = from.unwrap_or(pieces[0].pts[0]);
        let (mut sewn, mut at, mut cost): (usize, Option<usize>, Cost) = (0, None, (0, 0, 0.0));
        while sewn != (1 << n) - 1 {
            let t = (0..2 * n)
                .filter(|t| sewn >> (t / 2) & 1 == 0)
                .min_by(|a, b| {
                    here.dist(ends(a / 2, a % 2 == 1).0)
                        .total_cmp(&here.dist(ends(b / 2, b % 2 == 1).0))
                })
                .unwrap();
            cost = plus(cost, at.map_or_else(|| first(t), |s| step(sewn, s, t)));
            sewn |= 1 << (t / 2);
            here = ends(t / 2, t % 2 == 1).1;
            at = Some(t);
        }
        cost
    };
    if (usual.0, usual.1) == (0, 0) {
        return None;
    }
    // Every order: the best way to have sewn each set of sections,
    // ending on each.
    let full = (1usize << n) - 1;
    let mut best: Vec<Option<(Cost, usize)>> = vec![None; (full + 1) * 2 * n];
    for t in (0..2 * n).filter(|&t| can(t)) {
        best[(1 << (t / 2)) * 2 * n + t] = Some((first(t), usize::MAX));
    }
    for sewn in 1..=full {
        for s in 0..2 * n {
            let Some((cost, _)) = best[sewn * 2 * n + s] else {
                continue;
            };
            for t in (0..2 * n).filter(|&t| sewn >> (t / 2) & 1 == 0 && can(t)) {
                let next = plus(cost, step(sewn, s, t));
                let slot = &mut best[(sewn | 1 << (t / 2)) * 2 * n + t];
                if slot.as_ref().is_none_or(|(c, _)| less(&next, c)) {
                    *slot = Some((next, s));
                }
            }
        }
    }
    let (mut at, cost) = (0..2 * n)
        .filter(|&t| last_ok[t])
        .filter_map(|t| best[full * 2 * n + t].map(|(c, _)| (t, c)))
        .reduce(|a, b| if less(&b.1, &a.1) { b } else { a })?;
    if (cost.0, cost.1) >= (usual.0, usual.1) {
        return None;
    }
    let mut order = Vec::with_capacity(n);
    let mut sewn = full;
    loop {
        order.push((at / 2, at % 2 == 1));
        let (_, came) = best[sewn * 2 * n + at]?;
        sewn &= !(1 << (at / 2));
        if came == usize::MAX {
            break;
        }
        at = came;
    }
    order.reverse();
    Some(order)
}

/// How far `p` is from a closed ring's outline.
fn dist_to_ring(ring: &[P], p: P) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 {
                (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            a.lerp(b, t).dist(p)
        })
        .fold(f64::INFINITY, f64::min)
}

/// Add `pts` to a run, leaving out any nearer than `min` to the point
/// before it (so no stitch is shorter than that). Returns how many went in.
fn extend_run(run: &mut Polyline, pts: impl IntoIterator<Item = P>, min: f64) -> usize {
    let before = run.len();
    for q in pts {
        if run.last().is_none_or(|last| last.at_least(q, min)) {
            run.push(q);
        }
    }
    run.len() - before
}

/// A sewing order with fewer color changes: objects of the current color go
/// first, but nothing moves above an object it overlaps that was meant to be
/// on top. Returns shape indices.
pub fn grouped_by_color(shapes: &[Shape]) -> Vec<usize> {
    let order: Vec<usize> = (0..shapes.len()).collect();
    let opt = PlanOptions::default();
    let keys: Vec<u64> = shapes.iter().map(|s| layer_key(s, geometry_key(&s.geometry), &opt.fabric)).collect();
    fewest_changes(shapes, &order, &keys, &mut Layered::default(), &opt)
}

/// An object's key in [`Layered`]: its geometry's (`geo`) and how far its
/// stitches reach off its lines ([`line_reach`]: a satin's position moves
/// it without moving the geometry).
fn layer_key(s: &Shape, geo: u64, fabric: &Fabric) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = hasher();
    geo.hash(&mut h);
    line_reach(s).to_bits().hash(&mut h);
    let two_rail = matches!(s.geometry, Geometry::Stroke { .. })
        && s.params.kind == Some(Kind::Satin)
        && s.can_pair_rails();
    if s.params.kind == Some(Kind::Ripple) && matches!(s.geometry, Geometry::Stroke { .. }) {
        s.params.satin_rails().hash(&mut h);
        s.params.ripple_count().hash(&mut h);
        s.params.ripple_reverse.hash(&mut h);
        s.params.run_len(fabric).to_bits().hash(&mut h);
    }
    two_rail.hash(&mut h);
    if two_rail {
        s.params.satin_rails().hash(&mut h);
    }
    h.finish()
}

/// Which pairs of objects, by their keys ([`layer_key`]), were found within
/// [`LAYERED`] of one another: kept from one plan to the next, so an edit
/// measures again only the pairs it touched.
#[derive(Default)]
pub(crate) struct Layered(HashMap<(u64, u64), bool>);

/// `order` regrouped so each thread is sewn in as few blocks as the
/// layering allows: the greedy list schedule digitizers' "sort by color"
/// is, over a precedence graph. Two objects whose stitches are over one
/// another, or nearly (see [`LAYERED`], measured on the objects
/// themselves, not their boxes: the hands and feet of a figure in one
/// thread share a box with everything between them), keep their order,
/// which is what overlap removal and the eye go by. So does everything
/// either side of an object kept where it's listed (`keep=1`: put there
/// by hand) or a machine stop. Otherwise the next object sewn is the first
/// listed that's free in the thread already in the needle, else the first
/// listed that's free: of one thread, objects keep their listed order.
fn fewest_changes(
    shapes: &[Shape], order: &[usize], keys: &[u64], layered: &mut Layered, opt: &PlanOptions,
) -> Vec<usize> {
    let m = order.len();
    if m < 3 {
        return order.to_vec();
    }
    let mut kept: HashMap<(u64, u64), bool> = HashMap::new();
    let at = |k: usize| &shapes[order[k]];
    let sewn = |k: usize| !at(k).params.hidden() && at(k).params.kind != Some(Kind::Skip);
    let bounds: Vec<Bounds> = (0..m).map(|k| geometry_bounds(at(k))).collect();
    let pinned = |k: usize| sewn(k) && (at(k).params.keep == Some(true) || at(k).params.stop == Some(true));
    // The thread on the machine after object `k`: a multicolor satin ends
    // on its last; a Tartan's last stripe isn't known here.
    let threads: Vec<_> = order.iter().map(|&i| opt.thread(&shapes[i])).collect();
    let thread = |k: usize| threads[k];
    let ends_on = |k: usize| {
        let p = &at(k).params;
        if p.kind == Some(Kind::Tartan) {
            None
        } else if let Some(c) = p.last_thread(at(k).color) {
            Some(opt.thread_in(at(k), c))
        } else {
            Some(thread(k))
        }
    };
    // Only where two threads meet can the order matter: an object of one
    // thread never moves past another of the same.
    let mut edges: Vec<Option<ShapeEdges>> = (0..m).map(|_| None).collect();
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut indeg = vec![0usize; m];
    // By left edge, so each object meets only those that reach it across.
    // Hidden and skipped objects aren't sewn, so they create no constraints.
    let mut by_x: Vec<usize> = (0..m).filter(|&k| sewn(k) && !bounds[k].is_empty()).collect();
    by_x.sort_by(|&a, &b| bounds[a].min.x.total_cmp(&bounds[b].min.x));
    let link = |x: usize, y: usize, after: &mut Vec<Vec<usize>>, indeg: &mut Vec<usize>| {
        let (x, y) = if x < y { (x, y) } else { (y, x) };
        after[x].push(y);
        indeg[y] += 1;
    };
    for (pos, &x) in by_x.iter().enumerate() {
        for &y in &by_x[pos + 1..] {
            if bounds[y].min.x > bounds[x].max.x + LAYERED {
                break;
            }
            if thread(x) == thread(y) || box_gap(&bounds[x], &bounds[y]) > LAYERED {
                continue;
            }
            let (kx, ky) = (keys[order[x]], keys[order[y]]);
            let pair = (kx.min(ky), kx.max(ky));
            let near = match layered.0.get(&pair) {
                Some(&near) => near,
                None => {
                    for k in [x, y] {
                        if edges[k].is_none() {
                            edges[k] = Some(ShapeEdges::of(at(k), &opt.fabric));
                        }
                    }
                    objects_within(
                        &at(x).geometry,
                        edges[x].as_ref().unwrap(),
                        &at(y).geometry,
                        edges[y].as_ref().unwrap(),
                        LAYERED,
                    )
                }
            };
            kept.insert(pair, near);
            if near {
                link(x, y, &mut after, &mut indeg);
            }
        }
    }
    // Same thread: listed order. A pinned object: everything listed before
    // it, before; everything after, after.
    let mut last_of: Vec<(ThreadKey<'_>, usize)> = Vec::new();
    let mut last_pin: Option<usize> = None;
    for k in 0..m {
        if let Some(p) = last_pin {
            link(p, k, &mut after, &mut indeg);
        }
        if pinned(k) {
            for j in 0..k {
                if Some(j) != last_pin {
                    link(j, k, &mut after, &mut indeg);
                }
            }
            last_pin = Some(k);
        }
        match last_of.iter_mut().find(|(c, _)| *c == thread(k)) {
            Some(l) => {
                if !pinned(k) && last_pin != Some(l.1) {
                    link(l.1, k, &mut after, &mut indeg);
                }
                l.1 = k;
            }
            None => last_of.push((thread(k), k)),
        }
    }
    // What this plan measured, and nothing older.
    layered.0 = kept;
    // What's sewn as one stays together, moved as one: columns sewn as a
    // single satin (see `joined_satin`, which needs them one after
    // another), and an object joined to the next with the next sewn
    // after it (`join`: a run or a jump to what's listed after it, which
    // another thread sewn between would lose, and another object of its
    // thread moved between would get instead). `unit[k]`: the first of
    // `k`'s.
    let mut unit: Vec<usize> = (0..m).collect();
    let mut k = 0;
    while k < m {
        let stretch = |from: usize| joined_members(shapes, order, from, opt).map_or(1, |members| members.len());
        let mut end = k + stretch(k);
        while end < m
            && (k..end).rev().find(|&x| sewn(x)).is_some_and(|x| at(x).params.join.is_some())
        {
            end += stretch(end);
        }
        let end = end.min(m);
        unit[k..end].fill(k);
        k = end;
    }
    // (A link into any of a unit holds all of it back; links only point
    // down the list, and a unit is a stretch of it, so none turns back.)
    let mut waits = vec![0usize; m];
    for x in 0..m {
        for &y in &after[x] {
            if unit[y] != unit[x] {
                waits[unit[y]] += 1;
            }
        }
    }
    let mut ready: std::collections::BTreeSet<usize> =
        (0..m).filter(|&k| unit[k] == k && waits[k] == 0).collect();
    let mut out = Vec::with_capacity(m);
    let mut color: Option<ThreadKey<'_>> = None;
    while let Some(&first) = ready.iter().next() {
        let pick = ready
            .iter()
            .copied()
            .find(|&k| Some(thread(k)) == color)
            .unwrap_or(first);
        ready.remove(&pick);
        let mut x = pick;
        while x < m && unit[x] == pick {
            if sewn(x) {
                color = ends_on(x);
            }
            out.push(order[x]);
            for &y in &after[x] {
                if unit[y] != pick {
                    waits[unit[y]] -= 1;
                    if waits[unit[y]] == 0 {
                        ready.insert(unit[y]);
                    }
                }
            }
            x += 1;
        }
    }
    debug_assert_eq!(out.len(), m, "links only point down the list");
    out
}

/// Default satin width (mm) for a shape: its stroke width, or the outline default.
pub fn default_satin_width(shape: &Shape) -> f64 {
    match &shape.geometry {
        Geometry::Stroke { width, .. } => width / 10.0,
        Geometry::Fill { .. } => defaults::OUTLINE_SATIN_WIDTH,
    }
}

/// An object's part of a run, excluding travel from the previous object.
struct ShapeSpan {
    block: usize,
    run: usize,
    from: usize,
    end: usize,
    /// Needle points sewn before this run, across all colors.
    offset: usize,
}

/// A needle point in the stitch-out, including which pass through it.
pub struct NumberedStitch {
    /// One-based position in the whole design.
    pub number: usize,
    /// Zero-based block, run and point in the run.
    pub at: (usize, usize, usize),
    pub p: P,
}

impl Design {
    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds::empty();
        for blk in &self.blocks {
            for r in &blk.runs {
                for &p in &r.pts {
                    b.add(p);
                }
            }
        }
        b
    }

    /// How far the design reaches, in mm from its origin, as the few points
    /// that decide whether it fits `hoop`: the corners of its box for a
    /// rectangle, and for any other shape the corners of the stitches'
    /// outline (a round badge fits a round hoop its box's corners don't).
    /// None for a design with no stitches.
    pub fn reach_in(&self, hoop: &crate::hoop::Hoop) -> Vec<(f64, f64)> {
        let mm = |p: &P| (p.x / 10.0, p.y / 10.0);
        let b = self.bounds();
        if b.is_empty() {
            return Vec::new();
        }
        if hoop.shape == crate::hoop::HoopShape::Rect {
            return crate::hoop::corners(mm(&b.min), mm(&b.max)).to_vec();
        }
        crate::hoop::hull(self.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.iter().map(mm)).collect())
    }

    /// Move the design so its bounding box is centered on the origin.
    pub fn center(&mut self) {
        let c = self.bounds().center();
        for blk in &mut self.blocks {
            for r in &mut blk.runs {
                for p in &mut r.pts {
                    *p = *p - c;
                }
            }
        }
        for (a, b) in &mut self.bridges {
            (*a, *b) = (*a - c, *b - c);
        }
        for q in self.blends.iter_mut().flatten() {
            *q = *q - c;
        }
        for q in self.routes.iter_mut().flat_map(|r| &mut r.1) {
            *q = *q - c;
        }
    }

    pub fn stitch_count(&self) -> usize {
        self.blocks
            .iter()
            .flat_map(|b| &b.runs)
            .map(|r| r.pts.len())
            .sum()
    }

    /// Input shape `si`'s own stitches, as runs of needle points in the
    /// order they're sewn: what's its in each run of the design, without
    /// the way the thread came to it from another shape's stitches. (What
    /// carries the thread between its own pieces is its own.) A run of
    /// the design it's sewn in twice, with another shape's stitches
    /// between, gives two. Empty for a design that doesn't say whose its
    /// stitches are (see [`Design::stitch_shapes`]).
    pub fn shape_stitches(&self, si: usize) -> Vec<Polyline> {
        self.shape_stitches_marked(si).into_iter().map(|(run, _)| run).collect()
    }

    /// [`Design::shape_stitches`], with what each needle point is of: the
    /// shape's top stitching, its underlay, or thread carried under it
    /// from one part of it to the next.
    pub fn shape_stitches_marked(&self, si: usize) -> Vec<(Polyline, Vec<crate::edited::Layer>)> {
        self.shape_spans(si)
            .into_iter()
            .map(|ShapeSpan { block: b, run: r, from, end, .. }| {
                (self.blocks[b].runs[r].pts[from..end].to_vec(), self.shape_layers(b, r, from, end))
            })
            .collect()
    }

    fn shape_layers(&self, b: usize, r: usize, from: usize, end: usize) -> Vec<crate::edited::Layer> {
        let mut layers = vec![crate::edited::Layer::Top; end - from];
        for m in &self.marks {
            if (m.block, m.run) == (b, r) {
                for at in m.from.max(from)..m.to.min(end) {
                    layers[at - from] = m.layer;
                }
            }
        }
        layers
    }

    /// An object's needle points numbered as in the stitch-out bar. Skipping
    /// travel between pieces leaves the numbers of later needles unchanged.
    pub fn numbered_stitches(&self, si: usize, include_travel: bool) -> impl Iterator<Item = NumberedStitch> + '_ {
        self.shape_spans(si).into_iter().flat_map(move |span| {
            let ShapeSpan { block: b, run: r, from, end, offset } = span;
            let layers = (!include_travel).then(|| self.shape_layers(b, r, from, end));
            (from..end).filter_map(move |k| {
                if layers.as_ref().is_some_and(|l| l[k - from] == crate::edited::Layer::Travel) {
                    return None;
                }
                Some(NumberedStitch {
                    number: offset + k + 1,
                    at: (b, r, k),
                    p: self.blocks[b].runs[r].pts[k],
                })
            })
        })
    }

    /// For each of [`Design::shape_stitches`]'s runs, whether the machine
    /// stops before it: it's sewn in the same thread as the shape's run
    /// before it, after a stop (the steps of an appliqué).
    pub fn shape_stitch_stops(&self, si: usize) -> Vec<bool> {
        let spans = self.shape_spans(si);
        (0..spans.len())
            .map(|k| {
                k > 0 && {
                    let (was, now) = (spans[k - 1].block, spans[k].block);
                    now != was && self.blocks[now].color == self.blocks[was].color
                }
            })
            .collect()
    }

    /// Where shape `si`'s own stitches are, in the order they're sewn.
    fn shape_spans(&self, si: usize) -> Vec<ShapeSpan> {
        let mut out = Vec::new();
        let mut offset = 0;
        for (b, block) in self.blocks.iter().enumerate() {
            for (r, run) in block.runs.iter().enumerate() {
                let before = offset;
                offset += run.pts.len();
                let Some(spans) = self.stitch_shapes.get(b).and_then(|runs| runs.get(r)) else { continue };
                for (k, &(start, shape)) in spans.iter().enumerate() {
                    if shape != si {
                        continue;
                    }
                    let end = spans.get(k + 1).map_or(run.pts.len(), |s| s.0).min(run.pts.len());
                    let from = self
                        .arrivals
                        .iter()
                        .find(|a| (a.0, a.1, a.2) == (b, r, start))
                        .map_or(start, |a| a.3)
                        .min(end);
                    if end - from >= 2 {
                        out.push(ShapeSpan { block: b, run: r, from, end, offset: before });
                    }
                }
            }
        }
        out
    }

    /// Remove inter-object travel from a temporary transform preview when
    /// exactly one endpoint moves. The real plan is regenerated on release.
    /// Do this before splitting blocks, while travel indices still refer to
    /// the original runs. Keep the endpoints and every object's own stitches.
    pub fn hide_crossing_travel(&mut self, picked: &[usize]) -> bool {
        use std::collections::BTreeMap;
        let mut gaps = BTreeMap::<(usize, usize), Vec<std::ops::Range<usize>>>::new();
        let picked: std::collections::HashSet<_> = picked.iter().copied().collect();
        for t in &self.travels {
            let Some(spans) = self.stitch_shapes.get(t.block).and_then(|b| b.get(t.run)) else {
                continue;
            };
            let Some(run) = self.blocks.get(t.block).and_then(|b| b.runs.get(t.run)) else {
                continue;
            };
            if t.to >= run.pts.len() || t.from.saturating_add(1) >= t.to {
                continue;
            }
            let owner = |at| {
                spans
                    .partition_point(|&(start, _)| start <= at)
                    .checked_sub(1)
                    .map(|i| spans[i].1)
            };
            if let (Some(a), Some(b)) = (owner(t.from), owner(t.to))
                && picked.contains(&a) != picked.contains(&b)
            {
                gaps.entry((t.block, t.run))
                    .or_default()
                    .push(t.from + 1..t.to);
            }
        }
        let any = !gaps.is_empty();
        if any {
            // (Points go: where the thread arrives isn't where it was.)
            self.arrivals.clear();
            self.marks.clear();
        }
        for ((b, r), ranges) in gaps {
            let run = &mut self.blocks[b].runs[r];
            let mut remove = vec![false; run.pts.len()];
            for range in ranges {
                remove[range].fill(true);
            }
            let mut kept = vec![0; remove.len() + 1];
            for (i, &gone) in remove.iter().enumerate() {
                kept[i + 1] = kept[i] + usize::from(!gone);
            }
            for (at, _) in &mut self.stitch_shapes[b][r] {
                *at = kept[(*at).min(remove.len())];
            }
            let mut i = 0;
            run.pts.retain(|_| {
                let keep = !remove[i];
                i += 1;
                keep
            });
        }
        any
    }

    /// Put the stitches of the input shapes `picked` (see
    /// [`Design::stitch_shapes`]) in blocks of their own: a block with
    /// their stitches and others' becomes two in the same thread, the
    /// others' and then theirs, each run cut where stitching went to the
    /// other. So that they can be shown apart from the rest (moving with a
    /// drag, or not at all): it isn't a plan to sew, with its extra
    /// blocks. True if any block was split.
    pub fn split_shapes(&mut self, picked: &[usize]) -> bool {
        if picked.is_empty()
            || self.stitch_shapes.len() != self.blocks.len()
            || self.block_shapes.len() != self.blocks.len()
        {
            return false;
        }
        // (Runs are cut up: where the thread arrives isn't where it was.)
        self.arrivals.clear();
        self.marks.clear();
        // The stretches of `run` that are (or aren't) the picked shapes'.
        fn part(
            run: &Run,
            spans: &[(usize, usize)],
            of: impl Fn(usize) -> bool,
        ) -> Vec<(Run, Vec<(usize, usize)>)> {
            let mut out = Vec::new();
            let mut piece: Option<(Run, Vec<(usize, usize)>)> = None;
            let mut cut = run.trim_before;
            for (k, &(from, shape)) in spans.iter().enumerate() {
                let to = spans.get(k + 1).map_or(run.pts.len(), |s| s.0);
                let (from, to) = (from.min(run.pts.len()), to.min(run.pts.len()));
                if !of(shape) || from >= to {
                    if let Some(done) = piece.take() {
                        out.push(done);
                    }
                    cut |= !of(shape);
                    continue;
                }
                let (r, owners) = piece.get_or_insert_with(|| {
                    (
                        Run {
                            pts: Vec::new(),
                            trim_before: cut,
                        },
                        Vec::new(),
                    )
                });
                owners.push((r.pts.len(), shape));
                r.pts.extend_from_slice(&run.pts[from..to]);
            }
            out.extend(piece);
            out
        }
        let mut any = false;
        let mut blocks = Vec::with_capacity(self.blocks.len() + 1);
        let mut block_shapes = Vec::with_capacity(self.blocks.len() + 1);
        let mut stitch_shapes = Vec::with_capacity(self.blocks.len() + 1);
        let old = (
            std::mem::take(&mut self.blocks),
            std::mem::take(&mut self.block_shapes),
            std::mem::take(&mut self.stitch_shapes),
        );
        for ((blk, shapes), owners) in old.0.into_iter().zip(old.1).zip(old.2) {
            let theirs = |s: usize| picked.contains(&s);
            let mixed = owners.len() == blk.runs.len()
                && owners.iter().flatten().any(|(_, s)| theirs(*s))
                && owners.iter().flatten().any(|(_, s)| !theirs(*s));
            if !mixed {
                blocks.push(blk);
                block_shapes.push(shapes);
                stitch_shapes.push(owners);
                continue;
            }
            any = true;
            for pick in [false, true] {
                let (runs, spans): (Vec<Run>, Vec<Vec<(usize, usize)>>) = blk
                    .runs
                    .iter()
                    .zip(&owners)
                    .flat_map(|(run, spans)| part(run, spans, |s| theirs(s) == pick))
                    .unzip();
                if runs.is_empty() {
                    continue;
                }
                blocks.push(Block {
                    color: blk.color,
                    runs,
                });
                block_shapes.push(
                    shapes
                        .iter()
                        .copied()
                        .filter(|s| theirs(*s) == pick)
                        .collect(),
                );
                stitch_shapes.push(spans);
            }
        }
        self.blocks = blocks;
        self.block_shapes = block_shapes;
        self.stitch_shapes = stitch_shapes;
        any
    }

    /// Take the stitches of the input shapes `gone` out of the plan (see
    /// [`Design::stitch_shapes`]): what's left is the others' stitches as
    /// they were, with a cut where stitching was taken out of the middle
    /// of a run. For showing a plan without objects that have just gone
    /// (or are hidden) until it's planned again: it isn't a plan to sew,
    /// since the others aren't planned afresh without them. True if
    /// anything was taken out.
    pub fn drop_shapes(&mut self, gone: &[usize]) -> bool {
        if gone.is_empty()
            || self.stitch_shapes.len() != self.blocks.len()
            || self.block_shapes.len() != self.blocks.len()
        {
            return false;
        }
        self.split_shapes(gone);
        // Now every block is theirs or the others'.
        let keep: Vec<bool> = self
            .stitch_shapes
            .iter()
            .map(|runs| !runs.iter().flatten().any(|(_, s)| gone.contains(s)))
            .collect();
        if keep.iter().all(|k| *k) {
            return false;
        }
        let mut k = keep.iter();
        self.blocks.retain(|_| *k.next().unwrap());
        let mut k = keep.iter();
        self.block_shapes.retain(|_| *k.next().unwrap());
        let mut k = keep.iter();
        self.stitch_shapes.retain(|_| *k.next().unwrap());
        for shapes in &mut self.block_shapes {
            shapes.retain(|s| !gone.contains(s));
        }
        for &s in gone {
            if let Some(n) = self.per_shape.get_mut(s) {
                *n = 0;
            }
        }
        true
    }

    pub fn trim_count(&self) -> usize {
        self.blocks
            .iter()
            .flat_map(|b| &b.runs)
            .filter(|r| r.trim_before)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::measure::{Lettered, layers, lettered, seams};
    use super::*;
    use crate::params::Params;
    use crate::svg::Part;

    fn shape(geometry: Geometry, kind: Kind, color: [u8; 3]) -> Shape {
        Shape {
            id: String::new(),
            // (As read from a drawing: a path's lines are its stroke. Lines
            // that are a fill's are single-line lettering.)
            part: if matches!(geometry, Geometry::Stroke { .. }) {
                Part::Stroke
            } else {
                Part::Fill
            },
            label: String::new(),
            color,
            paint: color,
            geometry,
            params: Params {
                kind: Some(kind),
                underlay: Some(false),
                ..Params::default()
            },
            uid: 0,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        }
    }

    fn sq(x: f64, y: f64, w: f64) -> Polyline {
        vec![
            P::new(x, y),
            P::new(x + w, y),
            P::new(x + w, y + w),
            P::new(x, y + w),
        ]
    }

    fn fill(r: Polyline) -> Geometry {
        Geometry::Fill {
            rings: vec![r],
            rule: FillRule::NonZero,
        }
    }

    /// A rectangle of `w` by `h` with its corner at (x, y).
    fn rect(x: f64, y: f64, w: f64, h: f64) -> Polyline {
        vec![P::new(x, y), P::new(x + w, y), P::new(x + w, y + h), P::new(x, y + h)]
    }

    #[test]
    fn underlay_spacing_changes_fill_rows_without_changing_top_rows() {
        let rings = vec![rect(0., 0., 400., 400.)];
        let opt = PlanOptions::default();
        let counts = |spacing| {
            let mut sh = shape(fill(rings[0].clone()), Kind::Fill, [0; 3]);
            sh.params.underlay = Some(true);
            sh.params.fill_underlay = Some(crate::params::fill_underlay::ROWS);
            sh.params.underlay_spacing = spacing;
            let groups = fill_runs(&rings, FillRule::NonZero, &sh, &opt, None).groups;
            groups.iter().map(|g| g.iter().map(|pc| pc.pts.len()).sum::<usize>()).collect::<Vec<_>>()
        };
        let dense = counts(Some(0.8));
        let open = counts(Some(3.));
        assert!(dense.len() >= 2 && dense[0] > open[0]);
        assert_eq!(dense[1..], open[1..]);
        assert_eq!(counts(None), counts(Some(opt.fabric.fill_underlay_spacing)));
    }

    #[test]
    fn underlay_len_changes_fill_walk_and_rows_without_changing_top_rows() {
        use crate::params::fill_underlay;
        let rings = vec![rect(0., 0., 400., 400.)];
        let opt = PlanOptions::default();
        let counts = |passes: u8, len: Option<f64>| {
            let mut sh = shape(fill(rings[0].clone()), Kind::Fill, [0; 3]);
            sh.params.underlay = Some(true);
            sh.params.fill_underlay = Some(passes);
            sh.params.underlay_len = len;
            let groups = fill_runs(&rings, FillRule::NonZero, &sh, &opt, None).groups;
            groups.iter().map(|g| g.iter().map(|pc| pc.pts.len()).sum::<usize>()).collect::<Vec<_>>()
        };
        let short_rows = counts(fill_underlay::ROWS, Some(1.5));
        let long_rows = counts(fill_underlay::ROWS, Some(6.0));
        assert!(short_rows.len() >= 2 && short_rows[0] > long_rows[0]);
        assert_eq!(short_rows[1..], long_rows[1..]);
        assert_eq!(counts(fill_underlay::ROWS, None), counts(fill_underlay::ROWS, Some(3.0)));

        let short_walk = counts(fill_underlay::WALK, Some(1.5));
        let long_walk = counts(fill_underlay::WALK, Some(6.0));
        assert!(short_walk.len() >= 2 && short_walk[0] > long_walk[0]);
        assert_eq!(short_walk[1..], long_walk[1..]);
        assert_eq!(counts(fill_underlay::WALK, None), counts(fill_underlay::WALK, Some(2.0)));
    }

    #[test]
    fn angled_underlay_follows_the_inside_of_a_curved_fill() {
        use crate::document::Document;
        use crate::edited::Layer;
        // A half ring, radii 3 and 7 mm, with its guide down the middle.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="30mm" viewBox="0 0 30 30">
            <path id="band_fill_fu=rows_ulen=7_guide=10:15:0:0:0:2.761425+15:20:-2.761425:0:2.761425:0+20:15:0:2.761425:0:0"
                  d="M8 15 A7 7 0 0 0 22 15 L18 15 A3 3 0 0 1 12 15 Z"/>
        </svg>"#;
        let mut doc = Document::from_svg(svg, "band", None).unwrap();
        let center = doc.shapes[0].origin + P::new(150., 150.);
        for angle in [15., -15., 0., 1., 45., 90.] {
            doc.shapes[0].params.underlay_angle = Some(angle);
            let plan = doc.plan();
            let mut checked = 0;
            for mark in plan.marks.iter().filter(|m| m.layer == Layer::Underlay) {
                let pts = &plan.blocks[mark.block].runs[mark.run].pts[mark.from..mark.to];
                for w in pts.windows(2) {
                    // Test the whole stitch. Both ends can be on the band
                    // while the middle crosses the opening.
                    let v = w[1] - w[0];
                    let t = ((center - w[0]).dot(v) / v.dot(v)).clamp(0., 1.);
                    let radius = w[0].lerp(w[1], t).dist(center);
                    assert!(radius >= 29.5, "{angle} degrees, radius {radius}: {w:?}");
                    checked += 1;
                }
            }
            assert!(checked > 5);
        }
    }

    #[test]
    fn underlay_angle_rotates_fill_rows_without_changing_top_rows() {
        let rings = vec![rect(0., 0., 400., 400.)];
        let opt = PlanOptions::default();
        let groups_for = |ua: Option<f64>| {
            let mut sh = shape(fill(rings[0].clone()), Kind::Fill, [0; 3]);
            sh.params.underlay = Some(true);
            sh.params.fill_underlay = Some(crate::params::fill_underlay::ROWS);
            sh.params.underlay_angle = ua;
            fill_runs(&rings, FillRule::NonZero, &sh, &opt, None).groups
        };
        let default_g = groups_for(None);
        let perp_g = groups_for(Some(90.0));
        let diag_g = groups_for(Some(45.0));
        assert_eq!(default_g[0][0].pts, perp_g[0][0].pts);
        assert_ne!(default_g[0][0].pts, diag_g[0][0].pts);
        // Top fill rows remain unchanged.
        assert_eq!(default_g[1][0].pts, diag_g[1][0].pts);
    }

    #[test]
    fn a_fills_underlay_inset_moves_its_edge_walk_and_rows_and_none_is_as_it_was() {
        use crate::params::fill_underlay;
        let rings = vec![rect(0.0, 0.0, 100.0, 400.0)];
        let opt = PlanOptions::default();
        // How near the edge the first group's pieces come: the walk's x, and
        // the rows' y (they run across the top fill's, which is at 0 degrees).
        let left = |inset: Option<f64>, passes: u8| {
            let mut sh = shape(fill(rings[0].clone()), Kind::Fill, [0; 3]);
            sh.params.underlay = Some(true);
            sh.params.fill_underlay = Some(passes);
            sh.params.underlay_inset = inset;
            let groups = fill_runs(&rings, FillRule::NonZero, &sh, &opt, None).groups;
            groups[0]
                .iter()
                .flat_map(|pc| pc.pts.iter().map(|q| if passes == fill_underlay::WALK { q.x } else { q.y }))
                .fold(f64::MAX, f64::min)
        };
        // None: the walk 0.5 mm in, rows 0.4 mm in (as before).
        assert!((left(None, fill_underlay::WALK) - 5.0).abs() < 1e-6);
        assert!((left(None, fill_underlay::ROWS) - 4.0).abs() < 1e-6);
        assert!((left(Some(1.0), fill_underlay::WALK) - 10.0).abs() < 1e-6);
        assert!((left(Some(1.0), fill_underlay::ROWS) - 10.0).abs() < 1e-6);
        assert!(left(Some(0.0), fill_underlay::ROWS) < 1e-6);
    }

    fn same_stitches(a: &Design, b: &Design) -> bool {
        a.blocks.len() == b.blocks.len()
            && a.blocks.iter().zip(&b.blocks).all(|(x, y)| {
                x.color == y.color
                    && x.runs.len() == y.runs.len()
                    && x.runs.iter().zip(&y.runs).all(|(r, s)| {
                        r.trim_before == s.trim_before
                            && r.pts.len() == s.pts.len()
                            && r.pts.iter().zip(&s.pts).all(|(p, q)| p.dist(*q) < 1e-9)
                    })
            })
    }

    /// Overlap removal is cached per shape: after moving one object, the
    /// cached plan must still equal a plan made from scratch (what moved
    /// and what it overlapped are redone; the rest is reused).
    #[test]
    fn dropping_a_shapes_stitches_leaves_the_others_as_they_were() {
        // Three squares in one thread: one block, sewn one after another.
        let sq = |x: f64| Shape {
            id: format!("s{x}"),
            part: crate::svg::Part::Fill,
            label: String::new(),
            color: [0, 0, 0],
            paint: [0, 0, 0],
            geometry: Geometry::Fill {
                rings: vec![vec![
                    P::new(x, 0.0),
                    P::new(x + 100.0, 0.0),
                    P::new(x + 100.0, 100.0),
                    P::new(x, 100.0),
                ]],
                rule: FillRule::NonZero,
            },
            params: Params {
                kind: Some(Kind::Fill),
                ..Default::default()
            },
            uid: x as usize,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        };
        let shapes = [sq(0.0), sq(105.0), sq(210.0)];
        let whole = plan("t", &shapes, &PlanOptions::default());
        assert_eq!(whole.blocks.len(), 1);
        let inside = |d: &Design, x: f64| {
            d.blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| &r.pts)
                .filter(|p| p.x > x + 4.0 && p.x < x + 96.0)
                .count()
        };
        let (a, b, c) = (
            inside(&whole, 0.0),
            inside(&whole, 105.0),
            inside(&whole, 210.0),
        );
        assert!(a > 50 && b > 50 && c > 50);
        // The middle one out: nothing of it left, the other two whole.
        let mut d = whole.clone();
        assert!(d.drop_shapes(&[1]));
        assert_eq!(inside(&d, 105.0), 0);
        assert_eq!((inside(&d, 0.0), inside(&d, 210.0)), (a, c));
        assert_eq!(d.per_shape[1], 0);
        assert_eq!(d.block_shapes, vec![vec![0, 2]]);
        assert_eq!(d.stitch_shapes.len(), 1);
        assert_eq!(d.stitch_shapes[0].len(), d.blocks[0].runs.len());
        assert!(
            d.blocks[0].runs.iter().skip(1).any(|r| r.trim_before),
            "a cut where it was"
        );
        // Or in a block of its own, for showing it apart from the others.
        let mut e = whole.clone();
        assert!(e.split_shapes(&[1]));
        assert_eq!(e.block_shapes, vec![vec![0, 2], vec![1]]);
        assert_eq!(e.stitch_count(), whole.stitch_count());
        assert_eq!(e.blocks[0].color, e.blocks[1].color);
        let of = |blk: &Block, x: f64| {
            blk.runs
                .iter()
                .flat_map(|r| &r.pts)
                .filter(|p| p.x > x + 4.0 && p.x < x + 96.0)
                .count()
        };
        assert_eq!((of(&e.blocks[1], 105.0), of(&e.blocks[0], 105.0)), (b, 0));
        assert_eq!((of(&e.blocks[0], 0.0), of(&e.blocks[0], 210.0)), (a, c));
        assert!(!e.split_shapes(&[1]), "already apart");
        // All of them out: nothing left at all.
        assert!(d.drop_shapes(&[0, 2]));
        assert!(d.blocks.is_empty() && d.block_shapes.is_empty());
        // Nothing to take out: nothing changes.
        let mut e = whole.clone();
        assert!(!e.drop_shapes(&[7]));
        assert_eq!(e.stitch_count(), whole.stitch_count());
    }

    #[test]
    fn a_caught_panic_is_known_to_be_one_while_its_caught() {
        assert!(!catching());
        // (Quiet: this panic is the point.)
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let inside = caught(|| {
            let seen = catching();
            let nested = caught(|| -> bool { panic!("inner") });
            assert!(nested.is_err() && catching(), "still inside the outer one");
            seen
        });
        let failed = caught(|| -> u8 { panic!("odd geometry") });
        std::panic::set_hook(hook);
        assert_eq!(inside.ok(), Some(true));
        assert!(failed.is_err());
        assert!(!catching(), "and not afterwards");
    }

    #[test]
    fn cached_overlap_removal_matches_a_fresh_plan_after_a_move() {
        let grid = |dx: f64| -> Vec<Shape> {
            let mut shapes = Vec::new();
            for k in 0..40 {
                let (x, y) = ((k % 8) as f64 * 90.0, (k / 8) as f64 * 90.0);
                let c = [(k * 37 % 256) as u8, 60, 120];
                shapes.push(shape(fill(sq(x, y, 100.0)), Kind::Fill, c));
            }
            // One on top of the first row, to be moved along it.
            shapes.push(shape(
                fill(sq(40.0 + dx, 40.0, 120.0)),
                Kind::Fill,
                [200, 10, 10],
            ));
            shapes
        };
        let opt = PlanOptions {
            remove_overlaps: true,
            ..PlanOptions::default()
        };
        let mut cache = PlanCache::default();
        let first = plan_cached("t", &grid(0.0), &opt, &mut cache);
        assert!(same_stitches(&first, &plan("t", &grid(0.0), &opt)));
        let moved = grid(150.0);
        let t = std::time::Instant::now();
        let cached = plan_cached("t", &moved, &opt, &mut cache);
        let warm = t.elapsed();
        let t = std::time::Instant::now();
        let fresh = plan("t", &moved, &opt);
        let cold = t.elapsed();
        assert!(same_stitches(&cached, &fresh), "the cached plan differs");
        eprintln!("warm replan {warm:?}, cold {cold:?}");
        // And once nothing has changed, nothing is redone.
        let again = plan_cached("t", &moved, &opt, &mut cache);
        assert!(same_stitches(&again, &fresh));
    }

    /// A way drawn by hand is joined to its drawn part where that comes
    /// nearest the thread, and left where it comes nearest the object,
    /// not dragged out to its first and last points.
    #[test]
    fn a_drawn_way_is_joined_where_it_comes_nearest() {
        let p = |x: f64, y: f64| P::new(x, y);
        // Drawn from (0, 100) to (300, 100); the thread is at (100, 90)
        // and the object begins at (200, 90).
        let pieces = vec![
            vec![p(100.0, 90.0), p(0.0, 100.0)],
            vec![p(0.0, 100.0), p(300.0, 100.0)],
            vec![p(300.0, 100.0), p(200.0, 90.0)],
        ];
        let joined = shortest_legs(pieces, p(100.0, 90.0), p(200.0, 90.0));
        let way: Vec<P> = joined.iter().flatten().copied().collect();
        let len: f64 = joined.iter().flat_map(|l| l.windows(2)).map(|w| w[0].dist(w[1])).sum();
        assert!((len - 120.0).abs() < 1e-6, "{way:?}");
        assert_eq!(way.first(), Some(&p(100.0, 90.0)));
        assert_eq!(way.last(), Some(&p(200.0, 90.0)));
        assert!(way.iter().all(|q| q.x >= 100.0 && q.x <= 200.0), "{way:?}");
        // The drawn part is still sewn in its own order: one going back
        // past where it was joined isn't turned round.
        let back = vec![
            vec![p(100.0, 90.0), p(300.0, 100.0)],
            vec![p(300.0, 100.0), p(0.0, 100.0)],
            vec![p(0.0, 100.0), p(200.0, 90.0)],
        ];
        let joined = shortest_legs(back, p(100.0, 90.0), p(200.0, 90.0));
        let way: Vec<P> = joined.iter().flatten().copied().collect();
        // (Joined at (100, 100), heading away from the object: it's left
        // there, rather than sewn back along the line.)
        let mut want = vec![p(100.0, 90.0), p(100.0, 100.0), p(200.0, 90.0)];
        want.dedup();
        let mut got = way.clone();
        got.dedup();
        assert_eq!(got, want);
    }

    /// A hiding zone is found again by the fingerprints of what it's made
    /// of and the box it's in: the same ground is the same zone, and any
    /// other (a later object moved, a point of the shape's own area, a
    /// hairline more, where the thread comes from) is another.
    #[test]
    fn a_hiding_zone_kept_is_the_zone_of_the_same_ground() {
        let kept = Kept::default();
        let area = |r: Polyline| (vec![r], FillRule::NonZero);
        let zone = |own: &(Vec<Polyline>, FillRule), over: Polyline, thin: &[Polyline], from: P| {
            let shapes = [
                shape(fill(own.0[0].clone()), Kind::Fill, [0, 0, 0]),
                shape(fill(over), Kind::Fill, [0, 0, 0]),
            ];
            let thin: Vec<(&Polyline, u64)> = thin
                .iter()
                .map(|r| (r, area_key(std::slice::from_ref(r), THIN_RULE)))
                .collect();
            hidden_zone(
                &shapes,
                &[0, 1],
                0,
                Some((own, area_key(&own.0, own.1))),
                &thin,
                from,
                50.0,
                &mut [None, None],
                &mut None,
                &kept,
            )
            .expect("ground to hide in")
        };
        let (own, over, from) = (
            area(sq(0.0, 0.0, 100.0)),
            sq(60.0, 0.0, 100.0),
            P::new(10.0, 10.0),
        );
        let first = zone(&own, over.clone(), &[], from);
        assert!(
            Arc::ptr_eq(&first, &zone(&own, over.clone(), &[], from)),
            "the same again"
        );
        assert!(
            Arc::ptr_eq(&first, &zone(&own, over.clone(), &[], P::new(20.0, 30.0))),
            "from elsewhere within the same box"
        );
        let mut nudged = own.clone();
        nudged.0[0][2].y += 1.0;
        let others = [
            (
                "what's sewn later moved",
                zone(&own, sq(61.0, 0.0, 100.0), &[], from),
            ),
            (
                "a point of its own area moved",
                zone(&nudged, over.clone(), &[], from),
            ),
            (
                "its own area by the other rule",
                zone(&(own.0.clone(), FillRule::EvenOdd), over.clone(), &[], from),
            ),
            (
                "a hairline too",
                zone(&own, over.clone(), &[sq(40.0, 40.0, 8.0)], from),
            ),
            (
                "from outside it, near by",
                zone(&own, over.clone(), &[], P::new(-30.0, 10.0)),
            ),
        ];
        for (i, (what, z)) in others.iter().enumerate() {
            assert!(!Arc::ptr_eq(&first, z), "{what}");
            for (other, y) in &others[..i] {
                assert!(!Arc::ptr_eq(y, z), "{what}, {other}");
            }
        }
        // (And each of those is kept in its turn.)
        assert!(Arc::ptr_eq(
            &others[0].1,
            &zone(&own, sq(61.0, 0.0, 100.0), &[], from)
        ));
    }

    /// What one plan keeps for the next (satins' columns, the zones travel
    /// hides in, fills' travel rings, the orders of letters' columns) never
    /// changes a plan: with any one object moved, or gone, the plan from a
    /// warm cache is the plan from nothing, stitch for stitch.
    #[test]
    fn a_plan_from_a_warm_cache_is_the_plan_from_nothing() {
        for file in ["badge.svg", "groups.svg", "lettering.svg"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples")
                .join(file);
            let base = crate::document::Document::open(&path).unwrap();
            let opt = PlanOptions {
                remove_overlaps: true,
                ..base.plan_options()
            };
            let mut cache = PlanCache::default();
            let whole = plan("t", &base.shapes, &opt);
            assert!(same_stitches(
                &plan_cached("t", &base.shapes, &opt, &mut cache),
                &whole
            ));
            for i in 0..base.shapes.len() {
                let mut doc = base.clone();
                doc.preview_transform_from(&base, &[i], [1.0, 0.0, 0.0, 1.0, 37.0, -12.0]);
                assert!(
                    same_stitches(
                        &plan_cached("t", &doc.shapes, &opt, &mut cache),
                        &plan("t", &doc.shapes, &opt)
                    ),
                    "{file}: object {i} moved"
                );
                let rest: Vec<Shape> = (0..base.shapes.len())
                    .filter(|&j| j != i)
                    .map(|j| base.shapes[j].clone())
                    .collect();
                assert!(
                    same_stitches(
                        &plan_cached("t", &rest, &opt, &mut cache),
                        &plan("t", &rest, &opt)
                    ),
                    "{file}: object {i} gone"
                );
                // And back as it was: what was kept is still right.
                assert!(
                    same_stitches(&plan_cached("t", &base.shapes, &opt, &mut cache), &whole),
                    "{file}: object {i} back"
                );
            }
            // A setting changed: a satin's columns are its settings' too.
            for i in 0..base.shapes.len() {
                let mut shapes = base.shapes.clone();
                shapes[i].params.kind = Some(match shapes[i].params.kind {
                    Some(Kind::Satin) => Kind::Fill,
                    _ => Kind::Satin,
                });
                assert!(
                    same_stitches(
                        &plan_cached("t", &shapes, &opt, &mut cache),
                        &plan("t", &shapes, &opt)
                    ),
                    "{file}: object {i} sewn another way"
                );
            }
        }
    }

    #[test]
    fn grouping_colors_keeps_layers() {
        let red = [200, 0, 0];
        let blue = [0, 0, 200];
        // red A, blue B (on top of A), red C (apart), blue D (apart).
        let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, red);
        let b = shape(fill(sq(50.0, 50.0, 100.0)), Kind::Fill, blue);
        let c = shape(fill(sq(500.0, 0.0, 50.0)), Kind::Fill, red);
        let d = shape(fill(sq(800.0, 0.0, 50.0)), Kind::Fill, blue);
        let order = grouped_by_color(&[a.clone(), b.clone(), c.clone(), d.clone()]);
        assert_eq!(order, vec![0, 2, 1, 3]);
        // C on top of B must stay after it.
        let c2 = shape(fill(sq(120.0, 120.0, 50.0)), Kind::Fill, red);
        assert_eq!(grouped_by_color(&[a, b, c2, d]), vec![0, 1, 3, 2]);
    }

    #[test]
    fn a_figures_hands_and_feet_sew_in_one_go() {
        let skin = [240, 180, 150];
        let shirt = [0, 120, 60];
        let jeans = [30, 40, 120];
        // A body, a shirt across it, a hand off the shirt's sleeve end,
        // trousers, the other hand, two feet, as a drawing lists them.
        // The shirt is a triangle whose box takes in the left hand, which
        // its stitches are nowhere near.
        let tri = vec![P::new(0.0, 0.0), P::new(400.0, 0.0), P::new(400.0, 300.0)];
        let shapes = vec![
            shape(fill(sq(100.0, 0.0, 200.0)), Kind::Fill, skin),
            shape(fill(tri), Kind::Fill, shirt),
            shape(fill(sq(10.0, 250.0, 40.0)), Kind::Fill, skin),
            shape(fill(sq(120.0, 400.0, 160.0)), Kind::Fill, jeans),
            shape(fill(sq(450.0, 100.0, 40.0)), Kind::Fill, skin),
            shape(fill(sq(110.0, 700.0, 50.0)), Kind::Fill, skin),
            shape(fill(sq(240.0, 700.0, 50.0)), Kind::Fill, skin),
        ];
        let listed = PlanOptions {
            group_colors: false,
            ..PlanOptions::default()
        };
        assert_eq!(plan("t", &shapes, &listed).blocks.len(), 5);
        // Box by box the left hand had to wait for the shirt: 4 blocks.
        assert_eq!(grouped_by_color(&shapes), vec![0, 2, 4, 5, 6, 1, 3]);
        let d = plan("t", &shapes, &PlanOptions::default());
        assert_eq!(d.blocks.len(), 3, "skin, shirt, jeans");
        // What's on top stays on top: the shirt after the body under it.
        let at = |i: usize| d.sew_order.iter().position(|&k| k == i).unwrap();
        assert!(at(0) < at(1));
    }

    #[test]
    fn grouping_colors_keeps_a_fill_under_a_mitres_point() {
        let red = [200, 0, 0];
        let blue = [0, 0, 200];
        // A blue satin line turning a square corner, 4 mm wide: mitred,
        // its outside point is 2.8 mm out from the corner, past the 2 mm
        // half width. A red square under that point, listed before it, and
        // a blue square apart, listed first.
        let line = |corner| {
            let mut l = stroke(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], 40.0, Kind::Satin);
            (l.color, l.paint) = (blue, blue);
            l.params.satin_corner = corner;
            l
        };
        let under = shape(fill(sq(119.0, -119.0, 100.0)), Kind::Fill, red);
        let apart = shape(fill(sq(800.0, 0.0, 50.0)), Kind::Fill, blue);
        use satin::SatinCorner;
        // (Fanned round, it's clear of the square: the blues sew together.)
        assert_eq!(grouped_by_color(&[apart.clone(), under.clone(), line(None)]), vec![0, 2, 1]);
        for corner in [SatinCorner::Mitered, SatinCorner::HandSewn] {
            let mitred = line(Some(corner));
            assert!(line_reach(&mitred) > 25.0, "{corner:?}");
            let order = grouped_by_color(&[apart.clone(), under.clone(), mitred]);
            let at = |i: usize| order.iter().position(|&k| k == i).unwrap();
            assert!(at(1) < at(2), "{corner:?}: {order:?}");
        }
    }

    #[test]
    fn grouping_leaves_an_object_put_there_by_hand() {
        let red = [200, 0, 0];
        let blue = [0, 0, 200];
        let mut shapes = vec![
            shape(fill(sq(0.0, 0.0, 50.0)), Kind::Fill, red),
            shape(fill(sq(200.0, 0.0, 50.0)), Kind::Fill, blue),
            shape(fill(sq(400.0, 0.0, 50.0)), Kind::Fill, red),
            shape(fill(sq(600.0, 0.0, 50.0)), Kind::Fill, blue),
        ];
        assert_eq!(grouped_by_color(&shapes), vec![0, 2, 1, 3]);
        // Kept second: the rest still group after it.
        shapes[1].params.keep = Some(true);
        assert_eq!(grouped_by_color(&shapes), vec![0, 1, 3, 2]);
        shapes[1].params.keep = None;
        shapes[2].params.stop = Some(true);
        assert_eq!(grouped_by_color(&shapes), vec![0, 1, 2, 3]);
    }

    /// Fills whose lines show finish at their end point with no line of
    /// stitches across them: the thread there is what's sewn with no end
    /// point, and little more.
    #[test]
    fn open_fills_finish_at_their_end_point_and_sew_nothing_across() {
        use crate::stitch::couching::Start;
        let circle = |r: f64, turns: bool| -> Polyline {
            (0..72)
                .map(|k| {
                    let a = std::f64::consts::TAU * f64::from(if turns { 71 - k } else { k }) / 72.0;
                    P::new(250.0 + r * a.cos(), 250.0 + r * a.sin())
                })
                .collect()
        };
        let notched: Polyline = [(0.0, 0.0), (180.0, 0.0), (200.0, 160.0), (220.0, 0.0), (400.0, 0.0), (400.0, 260.0), (200.0, 420.0), (0.0, 260.0)]
            .map(|(x, y)| P::new(x, y))
            .to_vec();
        let shapes = [
            ("a square", fill(sq(0.0, 0.0, 400.0))),
            ("a ring", Geometry::Fill { rings: vec![circle(250.0, false), circle(120.0, true)], rule: FillRule::EvenOdd }),
            ("a notched shape", fill(notched)),
        ];
        type Set = fn(&mut Params);
        let kinds: [(&str, Kind, Set); 10] = [
            ("meander", Kind::Meander, |_| ()),
            ("cross", Kind::Cross, |_| ()),
            ("contour", Kind::Contour, |_| ()),
            ("open contour", Kind::Contour, |p| p.spacing = Some(3.0)),
            ("cut contour", Kind::Contour, |p| (p.spacing, p.rings) = (Some(3.0), Some(RingJoin::Cut))),
            ("joined contour", Kind::Contour, |p| (p.spacing, p.rings) = (Some(3.0), Some(RingJoin::Sewn))),
            ("contour joined in a line", Kind::Contour, |p| (p.spacing, p.join_at) = (Some(3.0), Some(0.2))),
            ("flexible contour", Kind::Contour, |p| (p.spacing, p.rows) = (Some(3.0), Some(contour::Rows::Flexible))),
            ("ripple", Kind::Ripple, |_| ()),
            ("spiral from the edge", Kind::Contour, |p| {
                (p.spacing, p.spiral, p.follow, p.from) = (Some(3.0), Some(true), Some(Follow::Shape), Some(Start::Edge));
            }),
        ];
        let mut wrong: Vec<String> = Vec::new();
        for (what, geometry) in &shapes {
            for (name, kind, set) in &kinds {
                let mut sh = shape(geometry.clone(), *kind, [0; 3]);
                set(&mut sh.params);
                let sewn = |sh: &Shape| -> (Vec<Polyline>, usize) {
                    let d = plan("p", &[sh.clone()], &PlanOptions::default());
                    (d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.clone()).collect(), d.trim_count())
                };
                let long = |runs: &[Polyline]| runs.iter().map(|r| crate::geom::polyline_length(r)).sum::<f64>();
                // Each of cross-stitch's rows turns round at both ends to
                // come back to where it began, not at one only: that's half
                // an arm over the one there, twice.
                let turns = match (kind, geometry) {
                    (Kind::Cross, Geometry::Fill { rings, rule }) => {
                        let cell = mm(sh.params.cross_cell());
                        crate::stitch::patterns::cross_stitch(rings, *rule, cell).len() as f64 * cell * std::f64::consts::SQRT_2
                    }
                    _ => 0.0,
                };
                let (whole, cuts) = sewn(&sh);
                for t in [0.0, 0.27, 0.4, 0.9] {
                    for start in [None, Some(0.12), Some(0.55)] {
                        (sh.params.start, sh.params.end) = (start, Some(t));
                        let end = end_point(&sh).unwrap();
                        let (runs, now) = sewn(&sh);
                        let case = format!("{name}, {what}, {start:?} to {t}");
                        if *name == "spiral from the edge" {
                            // (It finishes in the middle, as it's set to.)
                            sh.params.end = None;
                            if runs != sewn(&sh).0 {
                                wrong.push(format!("{case}: isn't as with no end point"));
                            }
                            continue;
                        }
                        let last = *runs.last().unwrap().last().unwrap();
                        if last.dist(end) > 6.0 {
                            wrong.push(format!("{case}: ends at {last:?}, not {end:?}"));
                        }
                        // The last stitches on to it come from its nearest
                        // row, not from across the fill.
                        let on: Vec<P> = runs.last().unwrap().iter().rev().copied().take_while(|p| whole.iter().all(|r| nearest_along(r, *p).0 > 3.0)).collect();
                        let hop = on.last().map_or(0.0, |p| p.dist(end));
                        if hop >= 60.0 {
                            wrong.push(format!("{case}: {hop:.0} to it"));
                        }
                        // From the start point it goes in under a contour's
                        // close rows, back along lines of its own, or once
                        // across the ring's band (130) to the rows round its
                        // hole. Flexible rows, joined where they meet at the
                        // notch, are joined from the middle to the end point.
                        // (A meander goes over its own line between the two,
                        // however that winds.)
                        let more = long(&runs) - long(&whole);
                        let most = match (*name, start) {
                            ("contour" | "cross", Some(_)) => 700.0,
                            ("flexible contour", _) => 250.0,
                            ("meander", Some(_)) => 0.5 * long(&whole),
                            // (Half round, over a ring's own stitches.)
                            ("contour joined in a line", None) => 800.0,
                            ("contour joined in a line", _) => 1600.0,
                            _ => 145.0,
                        } + turns;
                        if more > most {
                            wrong.push(format!("{case}: {more:.0} more thread, over {most:.0}"));
                        }
                        let own = |p: P| whole.iter().any(|r| nearest_along(r, p).0 < 4.0);
                        let across: f64 = runs
                            .iter()
                            .flat_map(|r| r.windows(2))
                            .filter(|w| !own(w[0].lerp(w[1], 0.5)))
                            .map(|w| w[0].dist(w[1]))
                            .sum();
                        // (Rings are joined from the middle out: to a corner
                        // of the square, that's 283.)
                        let most = match *name {
                            "meander" | "cross" => 60.0,
                            "contour joined in a line" => 100.0,
                            _ => 290.0,
                        };
                        if across > most {
                            wrong.push(format!("{case}: {across:.0} off its lines, over {most:.0}"));
                        }
                        if now > cuts + 2 {
                            wrong.push(format!("{case}: {now} cuts, not {cuts}"));
                        }
                        // All of it sewn still.
                        let step = whole.iter().map(Vec::len).sum::<usize>() / 150 + 1;
                        for p in whole.iter().flat_map(|r| r.windows(2)).map(|w| w[0].lerp(w[1], 0.5)).step_by(step) {
                            let off = runs.iter().map(|r| nearest_along(r, p).0).fold(f64::INFINITY, f64::min);
                            if off >= 16.0 {
                                wrong.push(format!("{case}: nothing within {off:.0} of {p:?}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn contour_fill_rows_follow_the_outline_inside() {
        let s = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Contour, [0, 0, 0]);
        let d = plan("t", &[s], &PlanOptions::default());
        let pts: Vec<P> = d
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        assert!(
            pts.iter()
                .all(|p| p.x >= -0.5 && p.x <= 200.5 && p.y >= -0.5 && p.y <= 200.5)
        );
        // ~0.45 mm rows across a 20 mm square: about 22 concentric rings, sewn in one piece.
        let near_center = pts
            .iter()
            .filter(|p| p.dist(P::new(100.0, 100.0)) < 15.0)
            .count();
        assert!(near_center > 0, "rows reach the middle");
        assert_eq!(d.trim_count(), 0, "rings connect without trims");
        assert!(d.stitch_count() > 300, "{}", d.stitch_count());
    }

    #[test]
    fn a_contours_rings_are_joined_or_cut_as_theyre_set() {
        // Rings 8 mm apart in a 60 mm square: further than the planner
        // joins them unasked.
        let with = |rings: Option<RingJoin>, follow: Option<Follow>| {
            let mut s = shape(fill(sq(0.0, 0.0, 600.0)), Kind::Contour, [0, 0, 0]);
            s.params.spacing = Some(8.0);
            s.params.rings = rings;
            s.params.follow = follow;
            plan("t", &[s], &PlanOptions::default())
        };
        assert_eq!(with(Some(RingJoin::Sewn), None).trim_count(), 0);
        let cut = with(Some(RingJoin::Cut), None);
        let runs: Vec<&Run> = cut.blocks.iter().flat_map(|b| &b.runs).collect();
        assert_eq!((runs.len(), cut.trim_count()), (3, 2));
        for r in &runs {
            assert!(r.pts[0].dist(*r.pts.last().unwrap()) < 1.0, "a ring, and nothing more");
        }
        // Dense rows are as set too.
        let mut s = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Contour, [0, 0, 0]);
        s.params.rings = Some(RingJoin::Cut);
        let d = plan("t", &[s], &PlanOptions::default());
        assert!(d.trim_count() >= 9, "{}", d.trim_count());
        // And whole circles.
        let whole = |d: &Design| {
            d.blocks.iter().flat_map(|b| &b.runs).filter(|r| r.pts[0].dist(*r.pts.last().unwrap()) < 1.0).count()
        };
        // Unsaid, rings this far apart are cut whichever way they go (as
        // the panel says they are), unless they're told where to join.
        assert!(with(None, None).trim_count() > 0);
        let circles = with(None, Some(Follow::Circle));
        assert_eq!(circles.trim_count(), with(Some(RingJoin::Cut), Some(Follow::Circle)).trim_count());
        let mut s = shape(fill(sq(0.0, 0.0, 600.0)), Kind::Contour, [0, 0, 0]);
        (s.params.spacing, s.params.rows) = (Some(8.0), Some(contour::Rows::Flexible));
        let unsaid = plan("t", &[s.clone()], &PlanOptions::default()).trim_count();
        s.params.rings = Some(RingJoin::Cut);
        assert_eq!(unsaid, plan("t", &[s.clone()], &PlanOptions::default()).trim_count());
        assert!(unsaid >= 2, "{unsaid}");
        (s.params.rings, s.params.join_at) = (None, Some(0.1));
        assert_eq!(s.params.contour_rings(), RingJoin::Sewn);
        assert_eq!(plan("t", &[s], &PlanOptions::default()).trim_count(), 0);
        // Four of them, and one that's left only in the corners.
        let cut = with(Some(RingJoin::Cut), Some(Follow::Circle));
        assert_eq!((whole(&cut), cut.trim_count()), (4, 7));
        assert_eq!(whole(&with(Some(RingJoin::Sewn), Some(Follow::Circle))), 0);
    }

    #[test]
    fn a_contours_spiral_follows_the_shape_with_nothing_sewn_between_its_parts() {
        let h: Polyline = [
            (0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (300.0, 200.0), (300.0, 0.0), (500.0, 0.0),
            (500.0, 500.0), (300.0, 500.0), (300.0, 310.0), (200.0, 310.0), (200.0, 500.0), (0.0, 500.0),
        ]
        .map(|(x, y)| P::new(x, y))
        .to_vec();
        for center in [true, false] {
            let mut s = shape(fill(h.clone()), Kind::Contour, [0, 0, 0]);
            s.params.spacing = Some(3.0);
            s.params.spiral = Some(true);
            s.params.follow = Some(Follow::Shape);
            s.params.from = Some(if center {
                crate::stitch::couching::Start::Center
            } else {
                crate::stitch::couching::Start::Edge
            });
            let d = plan("t", &[s], &PlanOptions::default());
            // One round the whole H and one down each leg, cut apart.
            assert_eq!(d.blocks.iter().map(|b| b.runs.len()).sum::<usize>(), 3);
            assert_eq!((d.trim_count(), d.bridges.len(), d.travels.len()), (2, 0, 0));
            // The longest begins at the end it's set to.
            let round = d.blocks[0].runs.iter().max_by_key(|r| r.pts.len()).unwrap();
            let deep = |p: &P| dist_to_ring(&h, *p);
            let (first, last) = (deep(&round.pts[0]), deep(round.pts.last().unwrap()));
            assert_eq!(first > last, center, "{first} in at first, {last} at last");
        }
    }

    /// An H, one leg wider than the rest: only that has room for its
    /// innermost rings.
    fn lopsided_h() -> Polyline {
        [
            (0.0, 0.0), (350.0, 0.0), (250.0, 310.0), (435.0, 310.0), (435.0, 0.0), (600.0, 0.0),
            (600.0, 753.0), (435.0, 753.0), (435.0, 443.0), (162.0, 443.0), (162.0, 753.0), (0.0, 753.0),
        ]
        .map(|(x, y)| P::new(x, y))
        .to_vec()
    }

    #[test]
    fn a_contour_never_crosses_from_one_leg_to_another() {
        let h = lopsided_h();
        let inside = |d: &Design, what: &str| {
            for r in d.blocks.iter().flat_map(|b| &b.runs) {
                for w in r.pts.windows(2) {
                    assert!(w[0].dist(w[1]) < 50.0, "{what}: {w:?}");
                    let mid = w[0].lerp(w[1], 0.5);
                    assert!(crate::geom::point_inside(std::slice::from_ref(&h), FillRule::NonZero, mid), "{what}: {w:?}");
                }
            }
        };
        let make = |set: &dyn Fn(&mut crate::params::Params)| {
            let mut s = shape(fill(h.clone()), Kind::Contour, [0, 0, 0]);
            s.params.follow = Some(Follow::Shape);
            s.params.spacing = Some(2.5);
            set(&mut s.params);
            plan("t", &[s], &PlanOptions::default())
        };
        inside(&make(&|p| p.rings = Some(RingJoin::Sewn)), "wherever");
        // Joined where it's asked, all round the outline.
        for k in 0..12 {
            let d = make(&|p| {
                p.rings = Some(RingJoin::Sewn);
                p.join_at = Some(k as f64 / 12.0);
            });
            inside(&d, &format!("joined at {k}/12"));
        }
        for spacing in [0.8, 1.2, 2.5, 4.0] {
            let d = make(&|p| {
                p.spacing = Some(spacing);
                p.set_spiral(true);
            });
            inside(&d, &format!("a spiral of {spacing} mm"));
        }
    }

    #[test]
    fn a_contours_rows_pass_inner_corners_as_theyre_set() {
        // A heart of sorts, its notch only a little sharper than square.
        let heart: Polyline = [(0.0, 0.0), (230.0, 270.0), (460.0, 0.0), (600.0, 150.0), (230.0, 700.0), (-140.0, 150.0)]
            .map(|(x, y)| P::new(x, y))
            .to_vec();
        // The rows; and how far under the notch the first of them passes.
        let runs = |spiral: bool, bends: Option<contour::Bends>| {
            let mut s = shape(fill(heart.clone()), Kind::Contour, [0, 0, 0]);
            (s.params.rings, s.params.bends, s.params.spacing) = (Some(RingJoin::Cut), bends, Some(3.0));
            (s.params.follow, s.params.spiral, s.params.from) =
                (Some(Follow::Shape), spiral.then_some(true), Some(crate::stitch::couching::Start::Center));
            assert_eq!(contour_bends(&s) == contour::Bends::Round, bends != Some(contour::Bends::Sharp));
            let d = plan("t", &[s], &PlanOptions::default());
            d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.clone()).collect::<Vec<_>>()
        };
        let below = |rows: &[Vec<P>]| {
            let mut at: Vec<f64> = rows
                .iter()
                .flat_map(|r| r.windows(2))
                .filter(|w| (w[0].x - 230.0) * (w[1].x - 230.0) <= 0.0 && w[0].dist(w[1]) > 0.1)
                .map(|w| w[0].lerp(w[1], ((230.0 - w[0].x) / (w[1].x - w[0].x)).clamp(0.0, 1.0)).y - 270.0)
                .collect();
            at.sort_by(f64::total_cmp);
            at[0]
        };
        let (round, sharp) = (runs(false, None), runs(false, Some(contour::Bends::Sharp)));
        assert!((below(&round) - 15.0).abs() < 2.0, "{}", below(&round));
        assert!(below(&sharp) > 20.0, "{}", below(&sharp));
        assert_eq!(round, runs(false, Some(contour::Bends::Round)));
        assert_eq!(runs(true, None).len(), 1, "one spiral");
    }

    #[test]
    fn a_contours_rings_are_joined_where_asked() {
        let ring = sq(0.0, 0.0, 600.0);
        for follow in [Follow::Shape, Follow::Circle] {
            for at in [P::new(600.0, 300.0), P::new(300.0, 0.0), P::new(0.0, 300.0)] {
                let mut s = shape(fill(ring.clone()), Kind::Contour, [0, 0, 0]);
                (s.params.follow, s.params.rings, s.params.spacing) = (Some(follow), Some(RingJoin::Sewn), Some(3.0));
                s.params.join_at = outline_param(&s.geometry, at);
                let d = plan("t", &[s], &PlanOptions::default());
                let first = &d.blocks[0].runs[0].pts;
                let begins = if follow == Follow::Shape { at } else { P::new(300.0, 300.0) };
                assert!(first[0].dist(begins) < 17.0, "{follow:?} {at:?}: {:?}", first[0]);
                // (Straight in from there: the rings' own stitches lie across
                // or round it.)
                let way = (P::new(300.0, 300.0) - at).norm();
                let joins = first
                    .windows(2)
                    .filter(|w| {
                        let on = |p: P| crate::geom::cross(way, p - at).abs() < 1.0 && (p - at).dot(way) < 301.0;
                        on(w[0]) && on(w[1]) && w[0].dist(w[1]) > 10.0
                    })
                    .count();
                assert!(joins >= 8, "{follow:?} {at:?}: {joins}");
            }
        }
    }

    #[test]
    fn distant_spirals_only_sample_the_arcs_near_the_shape() {
        let mut s = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Contour, [0, 0, 0]);
        s.params.spiral = Some(true);
        s.params.spacing = Some(0.25);
        for x in [-100_000.0, 10_000.0, 100_000.0] {
            let c = P::new(x, 100.0);
            s.params.middle = Some(contour_middle_from(&s, c));
            let mut samples = 0;
            spiral_arcs(c, geometry_bounds(&s), x.abs() + 300.0, 2.5, 25.0, |pts| samples += pts.len());
            assert!(samples < 5000, "{samples}");
            let d = plan("t", std::slice::from_ref(&s), &PlanOptions::default());
            assert!(d.bounds().width() > 190.0 && d.bounds().height() > 190.0);
            assert!((600..1000).contains(&d.stitch_count()), "{}", d.stitch_count());
        }
    }

    #[test]
    fn a_contours_circles_go_round_the_middle_or_wherever_its_put() {
        // A square drawn with far more points along one side.
        let mut ring = vec![P::new(0.0, 0.0)];
        ring.extend((1..=50).map(|k| P::new(k as f64 * 4.0, 0.0)));
        ring.extend([P::new(200.0, 200.0), P::new(0.0, 200.0)]);
        let mut s = shape(fill(ring), Kind::Contour, [0, 0, 0]);
        s.params.set_spiral(true);
        let older = contour_middle(&s).unwrap();
        s.params.follow = Some(Follow::Circle);
        assert!(contour_middle(&s).unwrap().dist(P::new(100.0, 100.0)) < 1.0, "{older:?}");
        // One that says no more than an older design did stays where it was.
        s.params.from = None;
        assert!(contour_middle(&s).unwrap().y < 20.0);
        s.params.middle = Some(contour_middle_from(&s, P::new(50.0, 60.0)));
        s.params.spacing = Some(3.0);
        let first = plan("t", &[s], &PlanOptions::default()).blocks[0].runs[0].pts[0];
        assert!(first.dist(P::new(50.0, 60.0)) < 20.0, "{first:?}");
    }

    #[test]
    fn arcs_are_joined_along_the_outline_with_no_hook() {
        // A round contour in a square: how many of its stitches begin or
        // end on the outline, and how many have an end a little inside it.
        let edge = |set: &dyn Fn(&mut Shape)| {
            let mut s = shape(fill(sq(0.0, 0.0, 600.0)), Kind::Contour, [0, 0, 0]);
            s.params.spacing = Some(6.0);
            s.params.follow = Some(Follow::Circle);
            set(&mut s);
            let d = plan("t", &[s], &PlanOptions::default());
            let pts: Vec<P> = d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect();
            let depth = |p: &P| p.x.min(p.y).min(600.0 - p.x).min(600.0 - p.y);
            assert!(pts.iter().all(|p| depth(p) > -0.1));
            // (Joins are the stitches that run along a side.)
            let along = |a: &P, b: &P| (a.x - b.x).abs().min((a.y - b.y).abs()) < 0.1;
            let joins = |at: f64| {
                pts.windows(2)
                    .filter(|w| w.iter().all(|p| (depth(p) - at).abs() < 0.2) && along(&w[0], &w[1]))
                    .count()
            };
            (joins(0.0), joins(5.0))
        };
        let (on, inside) = edge(&|s| s.params.rings = Some(RingJoin::Sewn));
        assert!(on > 8 && inside == 0, "{on} {inside}");
        let (on, inside) = edge(&|s| {
            s.params.set_spiral(true);
            s.params.follow = Some(Follow::Circle);
        });
        assert!(on > 8 && inside == 0, "{on} {inside}");
    }

    /// Whether a contour hides what's under it goes by its spacing, or by
    /// what it was in an older design, and is worked out again when that
    /// changes.
    #[test]
    fn a_contour_covers_by_its_spacing_unless_it_was_open() {
        let opt = PlanOptions::default();
        let under = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [200, 0, 0]);
        let whole = plan("t", std::slice::from_ref(&under), &opt).per_shape[0];
        let mut over = shape(fill(sq(100.0, 100.0, 100.0)), Kind::Contour, [0, 0, 200]);
        let mut cache = PlanCache::default();
        for (spacing, open) in [(1.0, false), (3.0, true), (1.0, false)] {
            over.params.spacing = Some(spacing);
            let pair = [under.clone(), over.clone()];
            let d = plan_cached("t", &pair, &opt, &mut cache);
            assert_eq!(d.per_shape[0] == whole, open, "{spacing}");
            assert_eq!(d.per_shape, plan("t", &pair, &opt).per_shape, "{spacing}");
        }
        // An older design's open rows as near as that: nothing's cut away
        // under them, nor they for what's on top.
        for id in ["ripple s=1", "ripple s=0.5", "ripple s=1.5 spiral"] {
            over.params = Params::parse(id).ripple_as_contour();
            let alone = plan("t", std::slice::from_ref(&over), &opt).per_shape[0];
            let top = shape(fill(sq(130.0, 130.0, 40.0)), Kind::Fill, [0, 200, 0]);
            assert_eq!(plan("t", &[under.clone(), over.clone()], &opt).per_shape[0], whole, "{id}");
            assert_eq!(plan("t", &[over.clone(), top], &opt).per_shape[0], alone, "{id}");
        }
    }

    #[test]
    fn open_contour_rows_dont_hide_whats_under_them() {
        let mut s = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Contour, [0, 0, 0]);
        assert!(coverage(&s).is_some());
        s.params.spacing = Some(3.0);
        assert!(coverage(&s).is_none());
        // And spaced wider than the shape is, there's still a ring of it.
        s.params.spacing = Some(20.0);
        assert!(plan("t", &[s], &PlanOptions::default()).stitch_count() > 8);
    }

    #[test]
    fn ring_walks_follow_the_ring_both_ways_round() {
        let n = 36;
        let ring: Polyline = (0..=n)
            .map(|k| {
                let a = k as f64 / n as f64 * std::f64::consts::TAU;
                P::new(100.0 + 100.0 * a.cos(), 100.0 + 100.0 * a.sin())
            })
            .collect();
        let total = crate::geom::polyline_length(&ring);
        let edge = ring[0].dist(ring[1]);
        let ring = TravelRing::new(ring);
        for (a, b) in [
            (0.1 * total, 0.4 * total),
            (0.4 * total, 0.1 * total),
            (0.95 * total, 0.05 * total),
            (0.05 * total, 0.95 * total),
            (0.5 * total, 0.5 * total + 1.0),
        ] {
            for forward in [true, false] {
                let w = ring_walk(&ring, a, b, forward);
                for q in w.windows(2) {
                    assert!(
                        q[0].dist(q[1]) <= edge + 1e-6,
                        "{a} -> {b} forward={forward}: jump {:?} -> {:?}",
                        q[0],
                        q[1]
                    );
                }
                let want = if forward {
                    (b - a).rem_euclid(total)
                } else {
                    (a - b).rem_euclid(total)
                };
                let len = crate::geom::polyline_length(&w);
                assert!(
                    (len - want).abs() < 1.0,
                    "{a} -> {b} forward={forward}: {len} vs {want}"
                );
            }
        }
    }

    #[test]
    fn rows_crossed_are_counted_the_same_a_box_at_a_time() {
        // Rows 0.4 mm apart in three blocks, one of them slanted.
        let row = |i: i32| {
            let (block, k) = (f64::from(i / 200), f64::from(i % 200) * 4.0);
            (P::new(block * 300.0, k), P::new(block * 300.0 + 250.0, k + block * 60.0))
        };
        let plain: Vec<(P, P)> = (0..600).map(row).collect();
        let mut rows = Rows::default();
        rows.extend(plain[..450].iter().copied());
        // (Some taken back, as when an order is only tried out.)
        rows.truncate(333);
        rows.extend(plain[333..].iter().copied());
        assert_eq!(rows.rows, plain);
        let mut most = 0;
        for k in 0..200 {
            let at = |n: i32| P::new(f64::from(k * n % 900) - 20.0, f64::from(k * n * 7 % 880) - 30.0);
            let path = [at(13), at(29), at(31), at(53)];
            let n = rows.crossed_by(&path);
            assert_eq!(n, crossings(&path, &plain), "{path:?}");
            most = most.max(n);
        }
        assert!(most > 200, "{most}");
    }

    #[test]
    fn the_nearest_parts_are_found_without_measuring_them_all() {
        // Parts scattered about, some of them in the same place.
        let at: Vec<P> = (0..2000)
            .map(|i| P::new(f64::from(i * 7919 % 211), f64::from(i * 104_729 % 197)))
            .collect();
        let boxes: Vec<Bounds> = at
            .iter()
            .map(|&p| {
                let mut b = Bounds::empty();
                b.add(p - P::new(1.0, 2.0));
                b.add(p);
                b
            })
            .collect();
        for here in [P::new(100.0, 100.0), P::new(-40.0, 12.5), P::new(3.0, 190.0)] {
            let mut all: Vec<(f64, usize, P)> = at.iter().enumerate().map(|(i, &p)| (here.dist(p), i, p)).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let asked = std::cell::Cell::new(0);
            let near = nearest_few(12, &boxes, here, |i| {
                asked.set(asked.get() + 1);
                [(here.dist(at[i]), at[i])]
            });
            assert_eq!(near, all[..12]);
            assert!(asked.get() < 400, "{} of {} measured", asked.get(), at.len());
        }
        let few = nearest_few(12, &boxes[..3], P::default(), |i| [(at[i].len(), at[i])]);
        assert_eq!(few.len(), 3);
    }

    #[test]
    fn levels_past_the_last_are_hardly_begun() {
        // However few there are, those worked out for nothing are no more
        // than those there are (and one, to find that out).
        for n in [0, 1, 2, 3, 7, 40, 100] {
            let begun = std::sync::atomic::AtomicUsize::new(0);
            let found = levels(1000, |i| {
                begun.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                (i < n).then_some(i)
            });
            assert_eq!(found, (0..n).collect::<Vec<_>>());
            let begun = begun.into_inner();
            assert!(begun <= 2 * n + 1, "{begun} begun for {n}");
        }
        assert_eq!(levels(5, Some).len(), 5, "no more than asked for");
    }

    #[test]
    fn a_spiral_is_sewn_right_across_the_narrow_parts_and_into_the_corners() {
        let spiral = |ring: Polyline| {
            let mut s = shape(fill(ring), Kind::Contour, [0, 0, 0]);
            s.params.spiral = Some(true);
            plan("t", &[s], &PlanOptions::default())
        };
        // A bar 96 x 1.5 mm: narrower than a stitch is long.
        let bar = vec![P::new(0.0, 0.0), P::new(960.0, 0.0), P::new(960.0, 15.0), P::new(0.0, 15.0)];
        let d = spiral(bar);
        let runs = || d.blocks.iter().flat_map(|b| &b.runs);
        for x in (5..960).step_by(10).map(f64::from) {
            let mut here = Bounds::empty();
            runs().flat_map(|r| &r.pts).filter(|p| (p.x - x).abs() < 10.0).for_each(|&p| here.add(p));
            assert!(here.height() > 13.0, "{} across at {x}", here.height());
        }
        // And a square's corners, each to within a turn or so.
        let d = spiral(sq(0.0, 0.0, 200.0));
        for corner in sq(0.0, 0.0, 200.0) {
            let near = all_points(&d).iter().map(|p| p.dist(corner)).fold(f64::INFINITY, f64::min);
            assert!(near < 8.0, "{near} from {corner:?}");
        }
    }

    #[test]
    fn spiral_fill_winds_out_from_the_center_inside_the_shape() {
        let mut s = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Contour, [0, 0, 0]);
        s.params.spiral = Some(true);
        let d = plan("t", &[s], &PlanOptions::default());
        let pts: Vec<P> = d
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        assert!(pts.len() > 300, "{}", pts.len());
        assert!(
            pts.iter()
                .all(|p| p.x >= -0.5 && p.x <= 200.5 && p.y >= -0.5 && p.y <= 200.5)
        );
        assert!(
            pts[0].dist(P::new(100.0, 100.0)) < 5.0,
            "starts at the center: {:?}",
            pts[0]
        );
        // Winds out: distance from the center grows along the stitches.
        let d0 = pts[20].dist(P::new(100.0, 100.0));
        let d1 = pts[pts.len() / 2].dist(P::new(100.0, 100.0));
        assert!(d1 > d0 + 20.0, "{d0} {d1}");
        // Inside a square, the spiral is clipped at the corners into
        // pieces: those of a corner joined by travel, and the thread cut
        // from one corner to the next at most, where the way there would be
        // sewn over turns already done.
        assert!(d.trim_count() <= 3, "{}", d.trim_count());
        let shows = crate::checks::exposed_travel(&d);
        assert!(shows.iter().all(|e| e.rows < crate::checks::EXPOSED_ROWS), "{shows:?}");
    }

    fn all_points(d: &Design) -> Vec<P> {
        d.blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.iter().copied())
            .collect()
    }

    #[test]
    fn a_fill_can_be_only_its_pattern() {
        // Upright lines 20 mm apart on a 60 mm square, sewn no longer than
        // 12 mm: one needle point between each two, off the middle by the
        // row's stagger; with lines 10 mm apart, none.
        let sewn = |apart: f64, len: Option<f64>, only: bool| {
            let mut s = shape(fill(sq(0.0, 0.0, 600.0)), Kind::Fill, [0, 0, 0]);
            s.params.motif = Some(vec![vec![(0.0, 0.0), (0.0, 4.0)]]);
            s.params.tile = Some((apart, 4.0));
            s.params.layout = Some(crate::stitch::motif::Layout::Grid);
            s.params.underlay = Some(false);
            s.params.only_pattern = only.then_some(true);
            s.params.len = len;
            plan("t", &[s], &PlanOptions::default())
        };
        // Points well inside the square that aren't on a line.
        let off = |d: &Design, apart: f64| {
            let on = |x: f64| (x - (x / (apart * 10.0)).round() * apart * 10.0).abs() < 0.3;
            let pts = all_points(d);
            pts.iter().filter(|p| p.x > 12.0 && p.x < 588.0 && !on(p.x)).map(|p| p.x).collect::<Vec<_>>()
        };
        let longest = |d: &Design| {
            let pts = all_points(d);
            pts.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max)
        };
        assert!(!off(&sewn(10.0, None, false), 10.0).is_empty());
        assert!(!off(&sewn(10.0, Some(12.0), false), 10.0).is_empty(), "long stitches alone don't do it");
        let d = sewn(10.0, None, true);
        assert_eq!(off(&d, 10.0), Vec::<f64>::new());
        let d = sewn(20.0, None, true);
        assert!(longest(&d) <= 120.0 + 1e-6, "{}", longest(&d));
        let between = off(&d, 20.0);
        let places: std::collections::BTreeSet<i64> = between.iter().map(|x| (x % 200.0).round() as i64).collect();
        assert!(places.len() >= 4, "they'd draw a line of their own: {places:?}");
        // Length shortens them.
        let d = sewn(20.0, Some(5.0), true);
        assert!(longest(&d) <= 50.0 + 1e-6, "{}", longest(&d));
    }

    #[test]
    fn only_a_pattern_that_gives_no_needle_points_is_an_ordinary_fill() {
        // Lines along the rows: no row crosses one, so there's no pattern
        // to stand out, and nothing to sew 12 mm stitches for.
        let sewn = |only: bool, len: Option<f64>| {
            let mut s = shape(fill(sq(0.0, 0.0, 600.0)), Kind::Fill, [0, 0, 0]);
            s.params.motif = Some(vec![vec![(0.0, 0.0), (4.0, 0.0)]]);
            s.params.tile = Some((4.0, 4.0));
            s.params.layout = Some(crate::stitch::motif::Layout::Grid);
            s.params.underlay = Some(false);
            s.params.only_pattern = only.then_some(true);
            s.params.len = len;
            plan("t", &[s], &PlanOptions::default())
        };
        let longest = |d: &Design| {
            let pts = all_points(d);
            pts.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max)
        };
        let (plain, only) = (sewn(false, None), sewn(true, None));
        assert!(longest(&only) <= longest(&plain) + 1e-6, "{} {}", longest(&only), longest(&plain));
        assert_eq!(only.stitch_count(), plain.stitch_count());
        // A shorter length that's been set is still kept to.
        assert!(longest(&sewn(true, Some(2.0))) <= 20.0 + 1e-6);
    }

    #[test]
    fn a_patterned_fill_puts_needles_on_its_motif_lines() {
        // Vertical lines 4 mm apart: every row goes down on each.
        let on_lines = |d: &Design| {
            all_points(d)
                .iter()
                .filter(|p| (p.x - (p.x / 40.0).round() * 40.0).abs() < 0.3)
                .count()
        };
        let plain = plan(
            "t",
            &[shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0, 0, 0])],
            &PlanOptions::default(),
        );
        let mut s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0, 0, 0]);
        s.params.motif = Some(vec![vec![(0.0, 0.0), (0.0, 4.0)]]);
        s.params.tile = Some((4.0, 4.0));
        s.params.layout = Some(crate::stitch::motif::Layout::Grid);
        let d = plan("t", &[s.clone()], &PlanOptions::default());
        assert!(
            on_lines(&d) > 3 * on_lines(&plain).max(1),
            "{} vs {}",
            on_lines(&d),
            on_lines(&plain)
        );
        assert!(all_points(&d).iter().all(|p| p.x >= -5.0 && p.x <= 305.0));
        // Still a solid fill: about as many stitches, not an open one.
        let (a, b) = (d.stitch_count() as f64, plain.stitch_count() as f64);
        assert!(a > b * 0.9 && a < b * 1.6, "{a} vs {b}");
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        // Rows along the motif's lines: said, and nothing breaks.
        s.params.angle = Some(90.0);
        let d = plan("t", &[s], &PlanOptions::default());
        assert!(d.notes.iter().any(|(_, n)| n.contains("along the fill's rows")), "{:?}", d.notes);
    }

    #[test]
    fn a_motif_fill_sews_open_rows_and_falls_back_without_a_motif() {
        let mut s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Motif, [0, 0, 0]);
        s.params.motif = Some(vec![vec![(0.0, 0.0), (2.0, 3.0), (4.0, 0.0)]]);
        let d = plan("t", &[s], &PlanOptions::default());
        let pts = all_points(&d);
        assert!(pts.len() > 100, "{}", pts.len());
        assert!(pts.iter().all(|p| p.x >= -0.5 && p.x <= 300.5 && p.y >= -0.5 && p.y <= 300.5));
        let t = plan(
            "t",
            &[shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0, 0, 0])],
            &PlanOptions::default(),
        );
        assert!(d.stitch_count() * 3 < t.stitch_count(), "open, not solid");
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        // No motif (a group called "motif"): filled as usual, and said.
        let bare = plan(
            "t",
            &[shape(fill(sq(0.0, 0.0, 300.0)), Kind::Motif, [0, 0, 0])],
            &PlanOptions::default(),
        );
        assert_eq!(bare.stitch_count(), t.stitch_count());
        assert_eq!(bare.notes.len(), 1);
    }

    #[test]
    fn decorative_fills_stay_inside_and_tartan_splits_into_threads() {
        for kind in [Kind::Meander, Kind::Ripple, Kind::Cross] {
            let s = shape(fill(sq(0.0, 0.0, 200.0)), kind, [0, 0, 0]);
            let d = plan("t", &[s], &PlanOptions::default());
            let pts: Vec<P> = d
                .blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| r.pts.iter().copied())
                .collect();
            assert!(pts.len() > 50, "{kind:?}: {}", pts.len());
            assert!(
                pts.iter()
                    .all(|p| p.x >= -0.5 && p.x <= 200.5 && p.y >= -0.5 && p.y <= 200.5),
                "{kind:?} leaves the shape"
            );
            assert_eq!(d.blocks.len(), 1);
            // A tatami fill of the same square is denser than any of these.
            let t = plan(
                "t",
                &[shape(fill(sq(0.0, 0.0, 200.0)), Kind::Fill, [0, 0, 0])],
                &PlanOptions::default(),
            );
            assert!(
                d.stitch_count() < t.stitch_count(),
                "{kind:?} is lighter than tatami"
            );
        }
        let mut s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Tartan, [200, 0, 0]);
        s.params.sett = Some(vec![([200, 0, 0], 4.0), ([0, 0, 200], 2.0)]);
        let d = plan("t", &[s], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 2, "one block per stripe colour");
        assert_eq!(d.blocks[0].color, [200, 0, 0]);
        assert_eq!(d.blocks[1].color, [0, 0, 200]);
        assert_eq!(d.block_shapes, vec![vec![0], vec![0]]);
    }

    /// How far across a gradient `q` is, 0 to 1.
    fn across(s: &Shape, q: P) -> f64 {
        let (a, b) = super::gradient_line(s).unwrap();
        (q - a).dot(b - a) / (b - a).dot(b - a)
    }

    #[test]
    fn a_fill_fades_into_other_threads_as_solidly_as_a_plain_one() {
        let square = fill(sq(0.0, 0.0, 400.0));
        let mut s = shape(square, Kind::Fill, [0, 0, 200]);
        let plain = plan("t", &[s.clone()], &PlanOptions::default());
        let stop = |color, at| crate::params::FadeStop { color, at, opacity: 100.0 };
        let bare = |color, at| crate::params::FadeStop { color, at, opacity: 0.0 };
        s.params.stops =
            Some(vec![stop(None, 0.0), stop(Some([200, 0, 0]), 30.0), stop(Some([250, 220, 0]), 100.0)]);
        let d = plan("t", &[s.clone()], &PlanOptions::default());
        let colors: Vec<_> = d.blocks.iter().map(|b| b.color).collect();
        assert_eq!(colors, [[0, 0, 200], [200, 0, 0], [250, 220, 0]]);
        let (a, b) = (plain.stitch_count() as f64, d.stitch_count() as f64);
        assert!((b / a - 1.0).abs() < 0.05, "as many stitches: {a} {b}");
        assert!(super::coverage(&s).is_some(), "what's under it is cut away");
        assert_eq!(s.params.last_thread(s.color), Some([250, 220, 0]));
        // A thread that comes back is one block still.
        s.params.stops = Some(vec![stop(None, 0.0), stop(Some([200, 0, 0]), 50.0), stop(None, 100.0)]);
        assert_eq!(plan("t", &[s.clone()], &PlanOptions::default()).blocks.len(), 2);
        let read = |v: &str| Params::parse_part(&format!("sky stops={v}"), false).stops;
        // Blended, then faded: fewer rows, which cover nothing.
        s.params.stops = Some(vec![stop(None, 0.0), stop(Some([200, 0, 0]), 50.0), bare(None, 100.0)]);
        let d = plan("t", &[s.clone()], &PlanOptions::default());
        assert_eq!(d.blocks.iter().map(|b| b.color).collect::<Vec<_>>(), [[0, 0, 200], [200, 0, 0]]);
        assert!((d.stitch_count() as f64) < a * 0.85, "{} of {a}", d.stitch_count());
        assert!(super::coverage(&s).is_none() && !s.params.fill_underlay_on());
        assert_eq!(read("own:0+ff0000:50+own:100:0"), Some(vec![
            stop(None, 0.0), stop(Some([255, 0, 0]), 50.0), bare(None, 100.0),
        ]));
        // Turned a little past upright, the gradient turns as much: its
        // angle is written as from the other side, and its stops with it.
        let mut turned = s.clone();
        turned.params.stops = Some(vec![stop(None, 0.0), stop(Some([200, 0, 0]), 100.0)]);
        turned.params.angle = Some(88.0);
        let start = |s: &Shape| {
            let (a, b) = super::gradient_line(s).unwrap();
            if s.params.stops.as_ref().unwrap()[0].color.is_none() { a } else { b }
        };
        let was = start(&turned);
        let a = 92f64.to_radians();
        let line = [P::new(0.0, 0.0), P::new(a.cos(), a.sin()) * 100.0]
            .map(|p| crate::bezier::Anchor { p, h_in: p, h_out: p });
        super::set_fill_line(&mut turned, Some(&crate::bezier::SubPath { anchors: line.to_vec(), closed: false }));
        assert_eq!(turned.params.angle, Some(-88.0));
        assert!(start(&turned).dist(was) < 40.0, "{was:?} {:?}", start(&turned));
        // Something over one end leaves the colors where they were: the
        // rows still seen are in the threads they had.
        s.params.stops = Some(vec![stop(None, 0.0), stop(Some([200, 0, 0]), 100.0)]);
        let (from, to) = super::gradient_line(&s).unwrap();
        assert!((from.dist(to) - 400.0).abs() < 1e-6, "{from:?} {to:?}");
        let share = |shapes: &[Shape]| {
            let d = plan("t", shapes, &PlanOptions::default());
            let seen = |c: [u8; 3]| {
                let runs = d.blocks.iter().filter(|b| b.color == c).flat_map(|b| &b.runs);
                runs.flat_map(|r| &r.pts).filter(|q| across(&s, **q) < 0.45).count() as f64
            };
            seen([0, 0, 200]) / (seen([0, 0, 200]) + seen([200, 0, 0]))
        };
        let mut lid = shape(fill(sq(0.0, 0.0, 400.0)), Kind::Fill, [0, 90, 0]);
        let Geometry::Fill { rings, .. } = &mut lid.geometry else { unreachable!() };
        rings[0].iter_mut().for_each(|q| *q = to + (*q - P::new(200.0, 200.0)));
        assert!((share(&[s.clone()]) - share(&[s.clone(), lid])).abs() < 0.04);
        // Without the stops it fades to bare cloth, which covers nothing.
        s.params.stops = None;
        s.params.fade = Some(100.0);
        assert!(super::coverage(&s).is_none());
        // Written and read back in order; one that isn't a blend is none.
        assert_eq!(read("ff0000:80+own:20"), Some(vec![stop(None, 20.0), stop(Some([255, 0, 0]), 80.0)]));
        for bad in ["own:0", "ff0000:0+00ff00:100", "own:0+zz:5", "own:0+ff0000:nan", "own:0+ff0000:5:5:5"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    /// A gradient's threads as blocks: no more of them than its threads need,
    /// among other objects and in separate parts, and where they were when
    /// some of it is covered.
    #[test]
    fn a_gradients_blocks_are_only_those_it_needs() {
        let stop = |color, at, opacity| crate::params::FadeStop { color, at, opacity };
        let (blue, red) = ([0, 0, 200], [200, 0, 0]);
        let colors = |d: &Design| d.blocks.iter().map(|b| b.color).collect::<Vec<_>>();
        let two = Some(vec![stop(None, 0.0, 100.0), stop(Some(red), 100.0, 100.0)]);
        let opt = PlanOptions::default();
        // After the others in its first thread, not moved in among them,
        // which would take that thread up again.
        let mut row: Vec<Shape> = [0.0, 600.0, 300.0]
            .into_iter()
            .enumerate()
            .map(|(k, x)| Shape { uid: k, id: format!("s{k}"), ..shape(fill(sq(x, 0.0, 100.0)), Kind::Fill, blue) })
            .collect();
        row[2].params.stops = two.clone();
        assert_eq!(colors(&plan("t", &row, &opt)), [blue, red]);
        // With its own thread nowhere in it, that one isn't asked for: it's
        // sewn on from what's before it in its first.
        let mut bare = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, blue);
        bare.params.stops = Some(vec![stop(None, 0.0, 0.0), stop(Some(red), 50.0, 100.0), stop(Some(red), 100.0, 100.0)]);
        let first = Shape { uid: 5, id: "first".into(), ..shape(fill(sq(120.0, 0.0, 100.0)), Kind::Fill, red) };
        assert_eq!(colors(&plan("t", &[first, bare.clone()], &opt)), [red]);
        assert_eq!(colors(&plan("t", &[bare], &opt)), [red]);
        // Separate parts: each with its underlay and its own thread's rows,
        // as a plain fill's are, then the other thread's over them all.
        let rings: Vec<Polyline> = (0..12)
            .map(|k| {
                let (x, y) = ((k % 4) as f64 * 150.0, (k / 4) as f64 * 150.0);
                vec![P::new(x, y), P::new(x + 90.0, y), P::new(x + 90.0, y + 90.0), P::new(x, y + 90.0)]
            })
            .collect();
        let mut parts = shape(Geometry::Fill { rings, rule: FillRule::NonZero }, Kind::Fill, blue);
        let plain = plan("t", &[parts.clone()], &opt).trim_count();
        parts.params.stops = two.clone();
        let d = plan("t", &[parts], &opt);
        assert_eq!(colors(&d), [blue, red]);
        assert!(d.trim_count() <= plain * 2 + 1, "{} of {plain}", d.trim_count());
        // Its rows along a curve, one end covered: the rest is as it was.
        let mut s = shape(fill(sq(0.0, 0.0, 400.0)), Kind::Fill, blue);
        s.params.stops = two;
        s.params.guide = Some([(20.0, 200.0), (200.0, 260.0), (380.0, 200.0)].map(|(x, y)| crate::params::LinePoint::corner(x / 10.0, y / 10.0)).to_vec());
        let share = |shapes: &[Shape]| {
            let d = plan("t", shapes, &PlanOptions::default());
            let seen = |c: [u8; 3]| {
                let runs = d.blocks.iter().filter(|b| b.color == c).flat_map(|b| &b.runs);
                runs.flat_map(|r| &r.pts).filter(|q| q.y > 230.0).count() as f64
            };
            seen(blue) / (seen(blue) + seen(red))
        };
        let lid = Shape { uid: 9, id: "lid".into(), ..shape(fill(vec![P::new(-20.0, -20.0), P::new(420.0, -20.0), P::new(420.0, 200.0), P::new(-20.0, 200.0)]), Kind::Fill, [0, 90, 0]) };
        let (alone, under) = (share(&[s.clone()]), share(&[s, lid]));
        assert!((alone - under).abs() < 0.04, "{alone} {under}");
    }

    #[test]
    fn multicolor_satin_and_styles() {
        // A 4 mm wide bar as a satin column.
        let bar = fill(vec![
            P::new(0.0, 0.0),
            P::new(300.0, 0.0),
            P::new(300.0, 40.0),
            P::new(0.0, 40.0),
        ]);
        let mut s = shape(bar.clone(), Kind::Satin, [0, 0, 0]);
        let plain = plan("t", &[s.clone()], &PlanOptions::default());
        assert_eq!(plain.blocks.len(), 1);
        s.params.colors = Some(vec![[255, 0, 0], [0, 0, 255]]);
        let d = plan("t", &[s.clone()], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 2, "two threads across the column");
        assert_eq!(d.blocks[0].color, [255, 0, 0]);
        // The red strip is the top half (y in 0..20), the blue the bottom.
        let red_y: Vec<f64> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().map(|p| p.y))
            .collect();
        let blue_y: Vec<f64> = d.blocks[1]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().map(|p| p.y))
            .collect();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        assert!(
            (mean(&red_y) - mean(&blue_y)).abs() > 12.0,
            "{} {}",
            mean(&red_y),
            mean(&blue_y)
        );
        // Zigzag is lighter than plain; S-stitch has more points.
        let mut z = shape(bar.clone(), Kind::Satin, [0, 0, 0]);
        z.params.style = Some(crate::stitch::satin::SatinStyle::Zigzag);
        let mut ss = shape(bar, Kind::Satin, [0, 0, 0]);
        ss.params.style = Some(crate::stitch::satin::SatinStyle::SStitch);
        let (zp, sp) = (
            plan("t", &[z], &PlanOptions::default()),
            plan("t", &[ss], &PlanOptions::default()),
        );
        assert!(
            zp.stitch_count() < plain.stitch_count() / 2,
            "{} vs {}",
            zp.stitch_count(),
            plain.stitch_count()
        );
        assert!(
            sp.stitch_count() > plain.stitch_count(),
            "{} vs {}",
            sp.stitch_count(),
            plain.stitch_count()
        );
    }

    #[test]
    fn a_blanket_outline_keeps_corners_and_points_into_the_shape() {
        let all = |d: &Design| -> Vec<P> {
            d.blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| r.pts.iter().copied())
                .collect()
        };
        // A square's outline, drawn either way round: the line goes
        // through all four corners, and no prong leaves the square.
        for reversed in [false, true] {
            let mut ring = sq(0.0, 0.0, 200.0);
            if reversed {
                ring.reverse();
            }
            let mut s = shape(
                Geometry::Stroke {
                    lines: vec![(ring.clone(), true)],
                    width: 20.0,
                },
                Kind::Blanket,
                [0, 0, 0],
            );
            s.outline = true;
            let pts = all(&plan("t", &[s], &PlanOptions::default()));
            for c in &ring {
                assert!(
                    pts.iter().any(|p| p.dist(*c) < 0.5),
                    "through the corner {c:?} (reversed: {reversed})"
                );
            }
            assert!(
                pts.iter()
                    .all(|p| p.x > -1.0 && p.y > -1.0 && p.x < 201.0 && p.y < 201.0),
                "none point outward (reversed: {reversed})"
            );
            let inner = pts
                .iter()
                .filter(|p| p.x > 10.0 && p.x < 190.0 && p.y > 10.0 && p.y < 190.0)
                .count();
            assert!(inner > 20, "prongs reach in: {inner}");
        }
        // A square with a square hole: the hole's prongs point away from
        // the hole, into what's filled.
        let mut s = shape(
            Geometry::Stroke {
                lines: vec![(sq(0.0, 0.0, 300.0), true), (sq(100.0, 100.0, 100.0), true)],
                width: 20.0,
            },
            Kind::Blanket,
            [0, 0, 0],
        );
        s.outline = true;
        let pts = all(&plan("t", &[s], &PlanOptions::default()));
        assert!(
            pts.iter()
                .all(|p| !(p.x > 105.0 && p.x < 195.0 && p.y > 105.0 && p.y < 195.0)),
            "none in the hole"
        );
        assert!(
            pts.iter()
                .all(|p| p.x > -1.0 && p.y > -1.0 && p.x < 301.0 && p.y < 301.0)
        );
        // Tight little curves (a dot under a millimetre across, the corners
        // of a rounded box) aren't a prong at every point: no closer
        // together than half the spacing asked for.
        let dot: Polyline = (0..10)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / 10.0;
                P::new(4.0 * a.cos(), 4.0 * a.sin())
            })
            .collect();
        let around = 2.0 * std::f64::consts::PI * 4.0;
        let b = blanket(&dot, true, 30.0, 25.0, 1.0);
        let prongs = b.iter().filter(|p| p.len() > 6.0).count();
        assert!(
            prongs as f64 <= around / 15.0 + 2.0,
            "{prongs} prongs round a {around:.0}-unit dot"
        );
        // A line (not a shape's outline) keeps its prongs on its left, and
        // its corner.
        let bend = vec![P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(100.0, 100.0)];
        let b = blanket(&bend, false, 30.0, 25.0, 1.0);
        assert!(b.iter().any(|p| p.dist(P::new(100.0, 0.0)) < 1e-6));
        let on_line = |p: &P| (p.y.abs() < 1e-6 && p.x <= 100.0) || ((p.x - 100.0).abs() < 1e-6);
        assert!(b.iter().filter(|p| !on_line(p)).count() >= 6, "{b:?}");
    }

    #[test]
    fn blanket_prongs_point_into_the_shape() {
        let s = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Blanket, [0, 0, 0]);
        let d = plan("t", &[s], &PlanOptions::default());
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        let inner = pts
            .iter()
            .filter(|p| p.x > 10.0 && p.x < 190.0 && p.y > 10.0 && p.y < 190.0)
            .count();
        assert!(inner > 20, "prong tips land 2.5 mm inside: {inner}");
        assert!(
            pts.iter()
                .all(|p| p.x > -1.0 && p.y > -1.0 && p.x < 201.0 && p.y < 201.0),
            "none point outward"
        );
        // Reversed ring direction gives the same inward prongs.
        let mut ring = sq(0.0, 0.0, 200.0);
        ring.reverse();
        let d2 = plan(
            "t",
            &[shape(fill(ring), Kind::Blanket, [0, 0, 0])],
            &PlanOptions::default(),
        );
        assert!(
            d2.blocks[0]
                .runs
                .iter()
                .flat_map(|r| &r.pts)
                .all(|p| p.x > -1.0 && p.y > -1.0 && p.x < 201.0 && p.y < 201.0)
        );
    }

    #[test]
    fn applique_stops_twice_in_the_same_thread() {
        let s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Applique, [10, 20, 30]);
        let d = plan("t", &[s], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 3, "placement | tack-down | cover");
        assert!(d.blocks.iter().all(|b| b.color == [10, 20, 30]));
        let n: Vec<usize> = d
            .blocks
            .iter()
            .map(|b| b.runs.iter().map(|r| r.pts.len()).sum())
            .collect();
        assert!(
            n[0] < n[1] && n[1] < n[2],
            "placement is lightest, cover heaviest: {n:?}"
        );
        let pes = crate::formats::pes::write_pes(&d).unwrap();
        let back = crate::formats::read::read_stitch_file(&pes, "pes").unwrap();
        assert_eq!(back.blocks.len(), 3, "machine stops survive export");
    }

    /// How near a fill's first and last stitch come to its start and end
    /// points: within the shortest stitch (a stitch shorter than that
    /// isn't sewn to reach them).
    const NEAR: f64 = 3.0;

    #[test]
    fn start_and_end_points_place_the_first_and_last_stitch() {
        // A 20 mm square: start at the top-left corner (t = 0), end at the
        // bottom-right (t = 0.5).
        let mut sh = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Fill, [0; 3]);
        let plain = plan("p", &[sh.clone()], &PlanOptions::default());
        sh.params.start = Some(0.0);
        sh.params.end = Some(0.5);
        let d = plan("p", &[sh.clone()], &PlanOptions::default());
        let first = d.blocks[0].runs[0].pts[0];
        let last = *d.blocks[0].runs.last().unwrap().pts.last().unwrap();
        assert!(
            first.dist(P::new(0.0, 0.0)) < 15.0,
            "starts near the corner: {first:?}"
        );
        assert!(
            last.dist(P::new(200.0, 200.0)) < NEAR,
            "ends at the corner: {last:?}"
        );
        assert_eq!(outline_at(&sh.geometry, 0.5), Some(P::new(200.0, 200.0)));
        assert!((outline_param(&sh.geometry, P::new(205.0, 205.0)).unwrap() - 0.5).abs() < 1e-6);
        // The other way round: the same rows, sewn from the other corner.
        sh.params.start = Some(0.5);
        sh.params.end = Some(0.0);
        let d = plan("p", &[sh.clone()], &PlanOptions::default());
        let first = d.blocks[0].runs[0].pts[0];
        assert!(first.dist(P::new(200.0, 200.0)) < 15.0, "{first:?}");
        assert!(d.stitch_count() >= plain.stitch_count());
    }

    /// Stitches that cross a row of the fill sewn before them (rows: the
    /// stitches that run level, longer than a turn), and the stitches.
    fn over_finished_rows(d: &Design) -> (usize, Vec<P>) {
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        let mut rows: Vec<(P, P)> = Vec::new();
        let mut over = 0;
        for w in pts.windows(2) {
            if (w[0].y - w[1].y).abs() < 1e-6 && w[0].dist(w[1]) > 5.0 {
                rows.push((w[0], w[1]));
            } else {
                over += crossings(w, &rows);
            }
        }
        (over, pts)
    }

    /// A fill with its start and end points side by side (as a customer
    /// set them): the needle goes in at the start, runs under the rows to
    /// come to the far side, and the rows are sewn back to the end point.
    /// Never the rows away from it and a line back across them.
    #[test]
    fn a_fill_is_sewn_toward_its_end_point_not_back_across_its_rows() {
        let square = sq(0.0, 0.0, 300.0);
        for (start, end) in [
            (P::new(300.0, 300.0), P::new(300.0, 300.0)),
            (P::new(300.0, 300.0), P::new(260.0, 300.0)),
            (P::new(0.0, 0.0), P::new(300.0, 0.0)),
            (P::new(0.0, 0.0), P::new(0.0, 0.0)),
        ] {
            for underlay in [false, true] {
                let mut sh = shape(fill(square.clone()), Kind::Fill, [0; 3]);
                sh.params.underlay = Some(underlay);
                sh.params.start = outline_param(&sh.geometry, start);
                sh.params.end = outline_param(&sh.geometry, end);
                let d = plan("p", &[sh], &PlanOptions::default());
                let (over, pts) = over_finished_rows(&d);
                let case = format!("{start:?} to {end:?}, underlay {underlay}");
                assert!(pts[0].dist(start) < NEAR, "{case}: begins at {:?}", pts[0]);
                assert!(pts.last().unwrap().dist(end) < NEAR, "{case}: ends at the end point");
                assert_eq!(d.trim_count(), 0, "{case}");
                if !underlay {
                    // (Underlay rows run across the top ones: they'd count.)
                    assert_eq!(over, 0, "{case}: a line across rows already sewn");
                }
                // The last row is sewn beside the end point: it's the
                // last long stitches that run level.
                let last_row = pts
                    .windows(2)
                    .rposition(|w| (w[0].y - w[1].y).abs() < 1e-6 && w[0].dist(w[1]) > 5.0)
                    .unwrap();
                assert!((pts[last_row].y - end.y).abs() < 10.0, "{case}: last row far from it");
            }
        }
    }

    /// An end point partway down a fill's side: the rows on either side of
    /// it are sewn toward it, one half and then the other, the thread taken
    /// between them under the half still to come.
    #[test]
    fn a_fill_ending_partway_along_is_sewn_in_halves_toward_it() {
        let mut sh = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0; 3]);
        let (start, end) = (P::new(0.0, 0.0), P::new(0.0, 150.0));
        sh.params.start = outline_param(&sh.geometry, start);
        sh.params.end = outline_param(&sh.geometry, end);
        let plain = plan("p", &[shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0; 3])], &PlanOptions::default());
        let d = plan("p", &[sh], &PlanOptions::default());
        let (over, pts) = over_finished_rows(&d);
        assert_eq!(over, 0);
        assert_eq!(d.trim_count(), 0);
        assert!(pts[0].dist(start) < NEAR);
        assert!(pts.last().unwrap().dist(end) < NEAR);
        // Every row is sewn, once: as many as without the points, and as
        // many stitches give or take the way between the halves.
        let rows = |pts: &[P]| {
            let mut ys: Vec<i64> = pts
                .windows(2)
                .filter(|w| (w[0].y - w[1].y).abs() < 1e-6 && w[0].dist(w[1]) > 5.0)
                .map(|w| (w[0].y * 100.0).round() as i64)
                .collect();
            ys.sort_unstable();
            ys.dedup();
            ys
        };
        let plain_pts: Vec<P> = plain.blocks[0].runs.iter().flat_map(|r| r.pts.clone()).collect();
        assert_eq!(rows(&pts), rows(&plain_pts));
        assert!(d.stitch_count() < plain.stitch_count() + 150);
        // Both halves end at the end point: the rows nearest it are sewn
        // last, from both sides.
        let tail: Vec<f64> = pts[pts.len() - 100..].iter().map(|q| q.y).collect();
        assert!(tail.iter().all(|&y| (y - 150.0).abs() < 30.0), "{tail:?}");
    }

    /// Where the far side can't be reached under the fill (a C, entered at
    /// the tip of one arm and left at the same arm), both points are still
    /// kept to, at the cost of a cut across the open middle.
    #[test]
    fn a_fills_start_and_end_points_are_both_kept_to() {
        let cee = vec![
            P::new(0.0, 0.0),
            P::new(300.0, 0.0),
            P::new(300.0, 80.0),
            P::new(80.0, 80.0),
            P::new(80.0, 220.0),
            P::new(300.0, 220.0),
            P::new(300.0, 300.0),
            P::new(0.0, 300.0),
        ];
        for (start, end) in [
            (P::new(300.0, 30.0), P::new(300.0, 60.0)),
            (P::new(300.0, 40.0), P::new(300.0, 260.0)),
        ] {
            let mut sh = shape(fill(cee.clone()), Kind::Fill, [0; 3]);
            sh.params.start = outline_param(&sh.geometry, start);
            sh.params.end = outline_param(&sh.geometry, end);
            let d = plan("p", &[sh], &PlanOptions::default());
            let (over, pts) = over_finished_rows(&d);
            assert_eq!(over, 0, "{start:?} to {end:?}");
            assert!(d.trim_count() <= 1, "{start:?} to {end:?}");
            assert!(pts[0].dist(start) < NEAR, "{start:?} to {end:?}: {:?}", pts[0]);
            assert!(pts.last().unwrap().dist(end) < NEAR, "{start:?} to {end:?}");
        }
    }

    /// The needle points of a design's one block, each with what it's of.
    fn layered(d: &Design) -> Vec<(P, crate::edited::Layer)> {
        assert_eq!(d.blocks.len(), 1);
        (0..d.blocks[0].runs.len())
            .flat_map(|r| {
                let pts = &d.blocks[0].runs[r].pts;
                pts.iter().copied().zip(d.shape_layers(0, r, 0, pts.len()))
            })
            .collect()
    }

    /// How many finished rows of a satin the thread is sewn over: what each
    /// stitch crosses of the top stitches sewn before it. (Rows side by side
    /// share a needle point at most: they don't cross.)
    fn over_finished_satin(pts: &[(P, crate::edited::Layer)]) -> usize {
        let mut rows: Vec<(P, P)> = Vec::new();
        let mut over = 0;
        for w in pts.windows(2) {
            over += crossings(&[w[0].0, w[1].0], &rows);
            if w[0].1 == crate::edited::Layer::Top && w[1].1 == crate::edited::Layer::Top {
                rows.push((w[0].0, w[1].0));
            }
        }
        over
    }

    /// Its top stitches, to compare whichever order they're sewn in.
    fn top_points(pts: &[(P, crate::edited::Layer)]) -> Vec<(i64, i64)> {
        let mut top: Vec<(i64, i64)> = pts
            .iter()
            .filter(|p| p.1 == crate::edited::Layer::Top)
            .map(|p| ((p.0.x * 100.0).round() as i64, (p.0.y * 100.0).round() as i64))
            .collect();
        top.sort_unstable();
        top.dedup();
        top
    }

    /// A satin 6 mm wide and two inches tall, as a customer drew it, with
    /// its end point at its foot, moved halfway up its side: sewn up to
    /// there from the foot and down to it from the top, the thread carried
    /// to the top under the stitches still to come. Never the whole column
    /// and then a line of running stitch over it to the end point.
    #[test]
    fn a_satin_is_sewn_toward_its_end_point_from_both_its_ends() {
        let bar = rect(0.0, 0.0, 60.0, 508.0);
        let filled = shape(fill(bar.clone()), Kind::Satin, [0; 3]);
        let line = stroke(&[(30.0, 0.0), (30.0, 508.0)], 60.0, Kind::Satin);
        let (top, foot) = (P::new(30.0, 0.0), P::new(30.0, 508.0));
        for (what, sh, underlay) in [
            ("a filled bar", &filled, true),
            ("a filled bar, no underlay", &filled, false),
            ("a line", &line, true),
            ("a line, no underlay", &line, false),
        ] {
            let mut sh = sh.clone();
            sh.params.underlay = Some(underlay);
            // (Sewn whole, from either end: which its rows are spaced from.)
            let wholes = [top, foot].map(|e| {
                let mut sh = sh.clone();
                sh.params.end = outline_param(&sh.geometry, e);
                layered(&plan("p", &[sh], &PlanOptions::default()))
            });
            for start in [None, Some(top), Some(foot), Some(P::new(60.0, 254.0)), Some(P::new(0.0, 100.0))] {
                for end in [P::new(60.0, 254.0), P::new(0.0, 127.0), P::new(60.0, 480.0), top, foot] {
                    let mut sh = sh.clone();
                    sh.params.start = start.and_then(|s| outline_param(&sh.geometry, s));
                    sh.params.end = outline_param(&sh.geometry, end);
                    let end = end_point(&sh).unwrap();
                    let d = plan("p", &[sh.clone()], &PlanOptions::default());
                    let pts = layered(&d);
                    let case = format!("{what}, {start:?} to {end:?}");
                    assert_eq!(d.trim_count(), 0, "{case}");
                    assert!(pts.last().unwrap().0.dist(end) < NEAR, "{case}: ends at {:?}", pts.last());
                    // (To an end point at one of its ends, the last stitch
                    // may go along its last row to it.)
                    assert!(over_finished_satin(&pts) <= 1, "{case}: over {} rows", over_finished_satin(&pts));
                    if let Some(s) = sh.params.start.and_then(|t| outline_at(&sh.geometry, t)) {
                        // (At an end of a line, it's a corner of its column.)
                        assert!(pts[0].0.dist(s) < 33.0, "{case}: begins at {:?}", pts[0]);
                    }
                    // The same rows, whatever order they're sewn in.
                    let now = top_points(&pts);
                    let moved = wholes
                        .iter()
                        .map(|w| top_points(w).iter().filter(|q| now.binary_search(q).is_err()).count())
                        .min()
                        .unwrap();
                    assert!(moved <= 2, "{case}: {moved} top stitches aren't where they were");
                    assert!(pts.len() < wholes[0].len() + 60, "{case}: {} stitches", pts.len());
                }
            }
        }
    }

    /// A wide satin's end point partway along it: the thread goes from its
    /// edge to its middle, and from the middle to its far end, in stitches as
    /// short as the rest. One of half its width would catch and pull.
    #[test]
    fn the_way_along_a_wide_satin_has_no_long_stitches() {
        let longest = |sh: &Shape| {
            let d = plan("p", &[sh.clone()], &PlanOptions::default());
            layered(&d).windows(2).map(|w| w[0].0.dist(w[1].0)).fold(0.0, f64::max)
        };
        for width in [120.0, 240.0] {
            for underlay in [true, false] {
                let mut sh = shape(fill(rect(0.0, 0.0, width, 800.0)), Kind::Satin, [0; 3]);
                sh.params.underlay = Some(underlay);
                let whole = longest(&sh).max(SPLIT_RUN);
                for (start, end) in [(None, Some(0.3)), (Some(0.3), None), (Some(0.3), Some(0.7)), (Some(0.9), Some(0.2))] {
                    let mut sh = sh.clone();
                    (sh.params.start, sh.params.end) = (start, end);
                    let now = longest(&sh);
                    assert!(now <= whole + 1.0, "{width} wide, underlay {underlay}, {start:?} to {end:?}: {now}, {whole} without");
                }
            }
        }
    }

    /// Two bars in one satin, the start point on one of them and the other
    /// sewn first: the thread is cut between them, not led across the cloth.
    #[test]
    fn a_start_point_on_another_column_leads_nowhere() {
        let bars = [rect(0.0, 0.0, 40.0, 400.0), rect(300.0, 170.0, 30.0, 60.0)];
        let near = [rect(0.0, 0.0, 40.0, 400.0), rect(100.0, 170.0, 40.0, 60.0)];
        for rings in [&bars, &near] {
            let sh = shape(Geometry::Fill { rings: rings.to_vec(), rule: FillRule::NonZero }, Kind::Satin, [0; 3]);
            for k in 0..20 {
                for end in [None, Some(0.7)] {
                    let mut sh = sh.clone();
                    sh.params.start = Some(k as f64 / 20.0);
                    sh.params.end = end;
                    let d = plan("p", &[sh], &PlanOptions::default());
                    // (The gap's own middle, a millimetre and more from both.)
                    let bare = |p: P| {
                        p.x > 50.0 && p.x < rings[1][0].x.min(rings[1][2].x) - 10.0
                    };
                    let sewn = d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.windows(2));
                    let across: Vec<_> = sewn.filter(|w| (0..=8).any(|t| bare(w[0].lerp(w[1], t as f64 / 8.0)))).collect();
                    assert!(across.is_empty(), "{rings:?} from {k}/20 to {end:?}: {across:?}");
                }
            }
        }
    }

    /// Circles with an end point are sewn out to it, or round to it: never
    /// straight across the ones already sewn, nor over the hole of a ring.
    #[test]
    fn circles_reach_their_end_point_without_crossing_each_other() {
        let round = |r: f64| -> Polyline {
            (0..90)
                .map(|k| std::f64::consts::TAU * k as f64 / 90.0)
                .map(|a| P::new(a.cos(), a.sin()) * r)
                .collect()
        };
        for (radius, hole) in [(100.0, None), (225.0, None), (150.0, Some(75.0)), (310.0, Some(155.0))] {
            let rings: Vec<Polyline> = std::iter::once(round(radius))
                .chain(hole.map(|h| round(h).into_iter().rev().collect()))
                .collect();
            for spacing in [None, Some(1.0), Some(3.0)] {
                let mut sh = shape(Geometry::Fill { rings: rings.clone(), rule: FillRule::EvenOdd }, Kind::Contour, [0; 3]);
                sh.params.follow = Some(crate::stitch::contour::Follow::Circle);
                sh.params.spacing = spacing;
                let apart = mm(sh.params.contour_spacing());
                for (start, join) in [(None, None), (Some(0.8), None), (None, Some(0.1)), (Some(0.8), Some(0.1))] {
                    for end in [0.0, 0.37, 0.5, 0.83] {
                        let mut sh = sh.clone();
                        (sh.params.start, sh.params.end, sh.params.join_at) = (start, Some(end), join);
                        let d = plan("p", &[sh.clone()], &PlanOptions::default());
                        let case = format!("{radius} {hole:?}, {spacing:?} apart, {start:?} to {end}, joined at {join:?}");
                        let last = *d.blocks.last().unwrap().runs.last().unwrap().pts.last().unwrap();
                        assert!(last.dist(end_point(&sh).unwrap()) < 15.0, "{case}: ends at {last:?}");
                        for run in d.blocks.iter().flat_map(|b| &b.runs) {
                            // Straight stretches, whatever they're split into.
                            let mut from = 0;
                            for i in 1..run.pts.len() {
                                let (a, b) = (run.pts[from], run.pts[i]);
                                let (way, next) = ((b - a).norm(), run.pts.get(i + 1).map(|n| (*n - b).norm()));
                                if next.is_some_and(|n| n.dot(way) > 0.9995) {
                                    continue;
                                }
                                from = i;
                                let dip = a.len().min(b.len()) - dist_to_segment(P::default(), a, b);
                                assert!(dip <= (apart * 1.2).max(5.0), "{case}: straight from {a:?} to {b:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// The same on a curve, round a ring, and in every way a satin's rows
    /// are sewn: split where they're long, evenly, in an S, as a zigzag.
    #[test]
    fn a_satin_of_any_kind_is_sewn_toward_its_end_point() {
        use crate::stitch::satin::SatinStyle;
        let bend: Vec<(f64, f64)> = (0..=40)
            .map(|k| {
                let a = std::f64::consts::PI * k as f64 / 40.0;
                (200.0 - 200.0 * a.cos(), 200.0 * a.sin())
            })
            .collect();
        let mut ring = stroke(&bend, 40.0, Kind::Satin);
        ring.geometry = Geometry::Stroke {
            lines: vec![(
                (0..60)
                    .map(|k| {
                        let a = std::f64::consts::TAU * k as f64 / 60.0;
                        P::new(150.0 * a.cos(), 150.0 * a.sin())
                    })
                    .collect(),
                true,
            )],
            width: 40.0,
        };
        let straight = |width: f64| stroke(&[(0.0, 0.0), (0.0, 400.0)], width, Kind::Satin);
        let with = |mut sh: Shape, set: &dyn Fn(&mut Params)| {
            set(&mut sh.params);
            sh
        };
        let cases: Vec<(&str, Shape)> = vec![
            ("a bend", stroke(&bend, 40.0, Kind::Satin)),
            ("a ring", ring),
            ("split rows", with(straight(110.0), &|p| p.split = Some(4.0))),
            ("even rows", with(stroke(&bend, 60.0, Kind::Satin), &|p| p.even = Some(true))),
            ("an S-stitch", with(straight(50.0), &|p| p.style = Some(SatinStyle::SStitch))),
            ("a zigzag", with(straight(50.0), &|p| p.style = Some(SatinStyle::Zigzag))),
            ("no underlay", with(straight(30.0), &|p| p.underlay = Some(false))),
        ];
        for (what, sh) in cases {
            // (An S-stitch's rows bulge over the ones beside them as it is,
            // and over the thread where it turns back.)
            let own = over_finished_satin(&layered(&plan("p", &[sh.clone()], &PlanOptions::default())));
            for t in [0.2, 0.5, 0.7] {
                let mut sh = sh.clone();
                sh.params.end = Some(t);
                let end = end_point(&sh).unwrap();
                let d = plan("p", &[sh], &PlanOptions::default());
                let pts = layered(&d);
                let over = over_finished_satin(&pts);
                assert_eq!(d.trim_count(), 0, "{what} to {t}");
                assert!(pts.last().unwrap().0.dist(end) < NEAR, "{what} to {t}: ends at {:?}", pts.last());
                assert!(over <= own + own / 100 + 2, "{what} to {t}: over {over} rows, {own} of them its own");
            }
        }
    }

    /// A satin divided into regions keeps their order as far as its end
    /// point; the ones past it are sewn back to it from the far end.
    #[test]
    fn a_divided_satin_is_sewn_toward_its_end_point() {
        use crate::stitch::satin_guides::SatinGuides;
        let mut sh = shape(fill(rect(0.0, 0.0, 40.0, 480.0)), Kind::Satin, [0; 3]);
        let mut guides = SatinGuides::new(crate::bezier::from_svg_d("M0 0H40V480H0Z"));
        // (Divided at three places, with a stitch direction in each region.)
        for (slice, y) in [(true, 120.0), (true, 240.0), (true, 360.0), (false, 60.0), (false, 180.0), (false, 300.0), (false, 420.0)] {
            let beads = [P::new(0.0, y), P::new(40.0, y)].map(|p| guides.nearest(p).unwrap().0);
            guides.add(slice, beads);
        }
        assert!(guides.rails().is_ok());
        sh.satin_guides = Some(guides);
        // (With no underlay and no end point, the thread is cut between its
        // regions: never more than that with one.)
        let cuts = [false, true].map(|underlay| {
            let mut sh = sh.clone();
            sh.params.underlay = Some(underlay);
            let whole = plan("p", &[sh], &PlanOptions::default());
            assert_eq!(whole.satin_columns.len(), 4, "{:?}", whole.satin_columns);
            whole.trim_count()
        });
        assert_eq!(cuts[1], 0);
        for start in [None, Some(P::new(20.0, 0.0)), Some(P::new(20.0, 480.0))] {
            for (y, underlay) in [60.0, 180.0, 240.0, 300.0, 420.0].into_iter().flat_map(|y| [(y, false), (y, true)]) {
                let mut sh = sh.clone();
                sh.params.underlay = Some(underlay);
                sh.params.start = start.and_then(|s| outline_param(&sh.geometry, s));
                let end = P::new(40.0, y);
                sh.params.end = outline_param(&sh.geometry, end);
                let d = plan("p", &[sh], &PlanOptions::default());
                let pts = layered(&d);
                let (over, case) = (over_finished_satin(&pts), format!("{start:?} to {y}, underlay {underlay}"));
                let order: Vec<usize> = d.satin_columns.iter().map(|c| c.1).collect();
                assert!(d.trim_count() <= cuts[underlay as usize], "{case}: {} cuts, {order:?}", d.trim_count());
                assert!(pts.last().unwrap().0.dist(end) < 12.0, "{case}: ends at {:?}, {order:?}", pts.last());
                // (Regions lap where they meet: a step over those rows.)
                assert!(over <= 6, "{case}: over {over} rows, {order:?}");
            }
        }
    }

    /// A satin of several columns with an end point on one of them: the
    /// others are sewn in an order that keeps the thread uncut, as with no
    /// end point, and that one last, toward the point.
    #[test]
    fn a_satin_of_columns_is_sewn_toward_its_end_point_with_few_cuts() {
        // (An E.)
        let e = [(100, 100), (450, 100), (450, 170), (170, 170), (170, 320), (400, 320), (400, 390), (170, 390), (170, 550), (450, 550), (450, 620), (100, 620), (100, 100)];
        let mut sh = shape(fill(e.map(|(x, y)| P::new(x as f64, y as f64)).to_vec()), Kind::Satin, [0; 3]);
        sh.params.underlay = Some(true);
        let whole = plan("p", &[sh.clone()], &PlanOptions::default());
        assert!(whole.satin_columns.len() >= 4, "{:?}", whole.satin_columns);
        let mut cuts = Vec::new();
        for t in [0.1, 0.25, 0.4, 0.55, 0.7, 0.85] {
            let mut sh = sh.clone();
            sh.params.end = Some(t);
            let end = outline_at(&sh.geometry, t).unwrap();
            let d = plan("p", &[sh], &PlanOptions::default());
            let last = layered(&d).last().unwrap().0;
            assert!(last.dist(end) < 40.0, "{t}: ends {:.0} from it", last.dist(end));
            cuts.push(d.trim_count());
        }
        // (Going to the nearest column each time: 3, 3, 2, 0, 2 and 0.)
        assert!(cuts.iter().sum::<usize>() <= 2, "{cuts:?} cuts, {} with no end point", whole.trim_count());
    }

    /// An appliqué's cover goes once round its edge from its end point and
    /// back to it: never round from the outline's first point, and then
    /// straight across the piece of fabric to the end point.
    #[test]
    fn an_applique_finishes_at_its_end_point_round_its_edge() {
        use crate::params::{AppliqueCover, AppliqueStep};
        let ring = |r: f64, turns: bool| -> Polyline {
            let mut ring: Polyline = (0..72)
                .map(|k| {
                    let a = std::f64::consts::TAU * k as f64 / 72.0;
                    P::new(250.0 + r * a.cos(), 250.0 + r * a.sin())
                })
                .collect();
            if turns {
                ring.reverse();
            }
            ring
        };
        let shapes = [
            ("a square", vec![rect(0.0, 0.0, 400.0, 400.0)]),
            ("a ring", vec![ring(250.0, false), ring(100.0, true)]),
        ];
        let covers = [None, Some(AppliqueCover::E), Some(AppliqueCover::V)];
        let steps = [None, Some(AppliqueStep::TackDown), Some(AppliqueStep::Cover)];
        for (what, rings) in &shapes {
            let on_edge = |p: P| rings.iter().map(|r| dist_to_ring(r, p)).fold(f64::INFINITY, f64::min);
            for (cover, step) in covers.iter().flat_map(|&c| steps.iter().map(move |&s| (c, s))) {
                let mut sh = shape(Geometry::Fill { rings: rings.clone(), rule: FillRule::EvenOdd }, Kind::Applique, [0; 3]);
                (sh.params.applique_cover, sh.params.step) = (cover, step);
                // (Its runs, the thread cut between them: a ring's two edges.)
                let last_layer = |sh: &Shape| -> (Vec<Polyline>, usize) {
                    let d = plan("p", &[sh.clone()], &PlanOptions::default());
                    (d.blocks.last().unwrap().runs.iter().map(|r| r.pts.clone()).collect(), d.trim_count())
                };
                let count = |runs: &[Polyline]| runs.iter().map(Vec::len).sum::<usize>();
                // (E and V stitches hold the piece down themselves.)
                if step == Some(AppliqueStep::TackDown) && sh.params.applique_tack().is_none() {
                    continue;
                }
                let (whole, cuts) = last_layer(&sh);
                // (At its corners, just past one, and partway along.)
                for t in [0.0, 0.1, 0.25, 0.253, 0.4, 0.62, 0.9] {
                    for start in [None, Some(0.8)] {
                        let mut sh = sh.clone();
                        (sh.params.start, sh.params.end) = (start, Some(t));
                        let end = end_point(&sh).unwrap();
                        let (runs, now) = last_layer(&sh);
                        let case = format!("{what}, {cover:?} {step:?}, {start:?} to {t}");
                        let last = *runs.last().unwrap().last().unwrap();
                        assert!(last.dist(end) < 20.0, "{case}: ends at {last:?}, not {end:?}");
                        // (No further from the edge than the cover reaches.)
                        let reach = runs.iter().flat_map(|r| r.windows(2)).map(|w| on_edge(w[0].lerp(w[1], 0.5))).fold(0.0, f64::max);
                        assert!(reach < 40.0, "{case}: {reach:.0} off the edge");
                        let (sewn, of) = (count(&runs), count(&whole));
                        assert!(sewn.abs_diff(of) <= 8, "{case}: {sewn} stitches, {of} with no end point");
                        assert!(now <= cuts, "{case}: {now} cuts, {cuts} with no end point");
                    }
                }
            }
        }
    }

    /// A blanket stitch gets to its end point along its own line: round a
    /// closed one from there and back to it, and back over an open one from
    /// whichever end is nearer. Never straight across the shape.
    #[test]
    fn a_blanket_reaches_its_end_point_along_its_line() {
        let circle = |r: f64, turns: bool| -> Polyline {
            (0..72)
                .map(|k| {
                    let a = std::f64::consts::TAU * f64::from(if turns { 71 - k } else { k }) / 72.0;
                    P::new(250.0 + r * a.cos(), 250.0 + r * a.sin())
                })
                .collect()
        };
        let ring = Geometry::Fill { rings: vec![circle(250.0, false), circle(100.0, true)], rule: FillRule::EvenOdd };
        let closed = Geometry::Stroke { lines: vec![(rect(0.0, 0.0, 400.0, 400.0), true)], width: 4.0 };
        let bend: Vec<(f64, f64)> = (0..=56)
            .map(|k| {
                let a = (40.0 + 5.0 * f64::from(k)).to_radians();
                (200.0 * a.cos(), 200.0 * a.sin())
            })
            .collect();
        let shapes = [
            ("a square", shape(fill(rect(0.0, 0.0, 400.0, 400.0)), Kind::Blanket, [0; 3]), true),
            ("a ring", shape(ring, Kind::Blanket, [0; 3]), true),
            ("a closed line", shape(closed, Kind::Blanket, [0; 3]), true),
            ("a bend", stroke(&bend, 4.0, Kind::Blanket), false),
            ("a zigzag line", stroke(&[(0.0, 400.0), (100.0, 0.0), (250.0, 380.0), (400.0, 20.0)], 4.0, Kind::Blanket), false),
            ("a straight line", stroke(&[(0.0, 0.0), (400.0, 0.0)], 4.0, Kind::Blanket), false),
        ];
        for (what, sh, closed) in shapes {
            let lines: Vec<Polyline> = match &sh.geometry {
                Geometry::Fill { rings, .. } => rings.iter().map(|r| [&r[..], &r[..1]].concat()).collect(),
                Geometry::Stroke { lines, .. } => {
                    lines.iter().map(|(l, c)| if *c { [&l[..], &l[..1]].concat() } else { l.clone() }).collect()
                }
            };
            let off = |p: P| lines.iter().map(|l| nearest_along(l, p).0).fold(f64::INFINITY, f64::min);
            let sewn = |sh: &Shape| -> (Vec<Polyline>, usize) {
                let d = plan("p", &[sh.clone()], &PlanOptions::default());
                (d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.clone()).collect(), d.trim_count())
            };
            let long = |runs: &[Polyline]| runs.iter().map(|r| crate::geom::polyline_length(r)).sum::<f64>();
            let tips = |runs: &[Polyline]| -> Polyline { runs.iter().flatten().copied().filter(|&p| off(p) > 15.0).collect() };
            let (whole, cuts) = sewn(&sh);
            assert!(tips(&whole).len() > 10, "{what}");
            // (At a corner, just past one, and partway along.)
            for t in [0.0, 0.1, 0.25, 0.253, 0.4, 0.62, 0.9, 0.9999] {
                for start in [None, Some(0.05), Some(0.6), Some(0.95)] {
                    let mut sh = sh.clone();
                    (sh.params.start, sh.params.end) = (start, Some(t));
                    let end = end_point(&sh).unwrap();
                    let (runs, now) = sewn(&sh);
                    let case = format!("{what}, {start:?} to {t}");
                    let last = *runs.last().unwrap().last().unwrap();
                    assert!(last.dist(end) <= NEAR, "{case}: ends at {last:?}, not {end:?}");
                    let strays = runs.iter().flat_map(|r| r.windows(2)).map(|w| off(w[0].lerp(w[1], 0.5))).fold(0.0, f64::max);
                    assert!(strays < 16.0, "{case}: {strays:.0} off its line");
                    assert_eq!(now, cuts, "{case}: cuts");
                    // (Back over no more of an open line than it has to.)
                    let line = crate::geom::polyline_length(&lines[0]);
                    let back = match start {
                        _ if closed => 60.0,
                        None => line * t.min(1.0 - t) + 10.0,
                        // (Begun partway, not from the end it finishes at.)
                        Some(0.6) if t > 0.7 => line * (1.0 - t) + 10.0,
                        Some(s) => line * (if s < 0.5 { 1.0 - t } else { t }) + 10.0,
                    };
                    let more = long(&runs) - long(&whole);
                    assert!(more <= back, "{case}: {more:.0} more thread, not {back:.0}");
                    // Its prongs on the side they were, and an open line's
                    // where they were.
                    let (now, were) = (tips(&runs), tips(&whole));
                    for q in &now {
                        let near = were.iter().map(|w| w.dist(*q)).fold(f64::INFINITY, f64::min);
                        assert!(near < if closed { 20.0 } else { 1.0 }, "{case}: a prong at {q:?}, {near:.0} from any before");
                    }
                    assert!(now.len().abs_diff(were.len()) <= if closed { 2 } else { 0 }, "{case}: {} prongs, not {}", now.len(), were.len());
                }
            }
        }
    }

    /// A running line gets to its end point along itself, however many
    /// times it's sewn over: never straight across from where it finishes.
    #[test]
    fn a_run_reaches_its_end_point_along_its_line() {
        let circle = |r: f64, turns: bool| -> Polyline {
            (0..72)
                .map(|k| {
                    let a = std::f64::consts::TAU * f64::from(if turns { 71 - k } else { k }) / 72.0;
                    P::new(250.0 + r * a.cos(), 250.0 + r * a.sin())
                })
                .collect()
        };
        let ring = Geometry::Fill { rings: vec![circle(250.0, false), circle(100.0, true)], rule: FillRule::EvenOdd };
        let line = |pts: &[(f64, f64)]| (pts.iter().map(|&(x, y)| P::new(x, y)).collect::<Polyline>(), false);
        let strokes = |lines: Vec<(Polyline, bool)>| shape(Geometry::Stroke { lines, width: 4.0 }, Kind::Run, [0; 3]);
        let bend: Vec<(f64, f64)> = (0..=56)
            .map(|k| {
                let a = (40.0 + 5.0 * f64::from(k)).to_radians();
                (200.0 * a.cos(), 200.0 * a.sin())
            })
            .collect();
        let zigzag = [(0.0, 400.0), (100.0, 0.0), (250.0, 380.0), (400.0, 20.0)];
        // (A letter of a single-line font, its strokes sewn as one.)
        let mut letter = strokes(vec![
            line(&[(0.0, 0.0), (0.0, 300.0)]),
            line(&[(200.0, 0.0), (200.0, 300.0)]),
            line(&[(0.0, 150.0), (200.0, 150.0)]),
        ]);
        letter.part = Part::Fill;
        let shapes = [
            ("a square", shape(fill(rect(0.0, 0.0, 400.0, 400.0)), Kind::Run, [0; 3])),
            ("a ring", shape(ring, Kind::Run, [0; 3])),
            ("a closed line", strokes(vec![(rect(0.0, 0.0, 400.0, 400.0), true)])),
            ("a bend", strokes(vec![line(&bend)])),
            ("a zigzag line", strokes(vec![line(&zigzag)])),
            ("a straight line", strokes(vec![line(&[(0.0, 0.0), (400.0, 0.0)])])),
            ("two lines", strokes(vec![line(&zigzag), line(&[(800.0, 0.0), (1000.0, 0.0), (1000.0, 200.0)])])),
            ("a letter", letter),
        ];
        for (what, sh) in shapes {
            let lines: Vec<(Polyline, bool)> = match &sh.geometry {
                Geometry::Fill { rings, .. } => rings.iter().map(|r| (closed_up(r, true), true)).collect(),
                Geometry::Stroke { lines, .. } => lines.iter().map(|(l, c)| (closed_up(l, *c), *c)).collect(),
            };
            let off = |p: P| lines.iter().map(|(l, _)| nearest_along(l, p).0).fold(f64::INFINITY, f64::min);
            let sewn = |sh: &Shape| -> (Vec<Polyline>, usize) {
                let d = plan("p", &[sh.clone()], &PlanOptions::default());
                (d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.clone()).collect(), d.trim_count())
            };
            let long = |runs: &[Polyline]| runs.iter().map(|r| crate::geom::polyline_length(r)).sum::<f64>();
            for passes in 1..=3 {
                let mut sh = sh.clone();
                sh.params.repeats = Some(passes);
                let (whole, cuts) = sewn(&sh);
                // (At a corner, just past one, and partway along.)
                for t in [0.0, 0.1, 0.25, 0.253, 0.4, 0.62, 0.9, 0.9999] {
                    for start in [None, Some(0.05), Some(0.6), Some(0.95)] {
                        (sh.params.start, sh.params.end) = (start, Some(t));
                        let end = end_point(&sh).unwrap();
                        let (runs, now) = sewn(&sh);
                        let case = format!("{what} {passes} times, {start:?} to {t}");
                        let last = *runs.last().unwrap().last().unwrap();
                        assert!(last.dist(end) <= 6.0, "{case}: ends at {last:?}, not {end:?}");
                        let strays = runs.iter().flat_map(|r| r.windows(2)).map(|w| off(w[0].lerp(w[1], 0.5))).fold(0.0, f64::max);
                        assert!(strays < 5.0, "{case}: {strays:.0} off its line");
                        assert_eq!(now, cuts, "{case}: cuts");
                        // Every bit of it sewn still, as many times over.
                        for (l, _) in &lines {
                            for w in l.windows(2) {
                                let p = w[0].lerp(w[1], 0.37);
                                let over = runs
                                    .iter()
                                    .flat_map(|r| r.windows(2))
                                    .filter(|s| nearest_along(&s[..], p).0 < 3.0)
                                    .count();
                                assert!(over >= passes as usize, "{case}: sewn {over} times at {p:?}");
                            }
                        }
                        // And back over no more than it has to, by the end
                        // it begins at with a start point.
                        let (outline, closed) = &lines[0];
                        let around = |s: f64| (s - t).abs().min(1.0 - (s - t).abs());
                        let share = match start.filter(|_| lines.len() == 1) {
                            None if *closed => 0.0,
                            None => t.min(1.0 - t),
                            Some(s) if *closed => around(s),
                            Some(s) => {
                                let from_end = if passes % 2 == 1 { 2.0 * (1.0 - s) + t < 2.0 * s + 1.0 - t } else { 2.0 * (1.0 - s) + 1.0 - t < 2.0 * s + t };
                                if from_end == (passes % 2 == 1) { t } else { 1.0 - t }
                            }
                        };
                        let more = long(&runs) - long(&whole);
                        // (A letter's: from a foot of it to the furthest.)
                        let most = if what == "a letter" { 520.0 } else { share * crate::geom::polyline_length(outline) + 20.0 };
                        assert!(more <= most, "{case}: {more:.0} more thread, not {most:.0}");
                    }
                }
            }
        }
    }

    /// The piece kept back to end on stays kept back while the others are
    /// sewn (taking one out of the list moves the last one into its place).
    #[test]
    fn the_end_point_piece_is_sewn_last_among_several() {
        // A 30 mm square with a hole: rows above, either side of and below
        // the hole. The rows below finish at the bottom-left corner, so
        // ending there, they go last.
        let mut sh = shape(
            Geometry::Fill {
                rings: vec![sq(0.0, 0.0, 300.0), sq(100.0, 100.0, 100.0)],
                rule: FillRule::EvenOdd,
            },
            Kind::Fill,
            [0; 3],
        );
        let corner = P::new(0.0, 300.0);
        sh.params.end = outline_param(&sh.geometry, corner);
        let d = plan("p", &[sh], &PlanOptions::default());
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.clone())
            .collect();
        assert!(pts.last().unwrap().dist(corner) < NEAR, "ends at the corner");
        let below = pts.iter().position(|q| q.y > 230.0).expect("rows below");
        assert!(
            pts[below..].iter().all(|q| q.y > 195.0),
            "once below the hole, it stays there to the end"
        );
    }

    #[test]
    fn a_subpath_without_length_is_left_out_not_fatal() {
        let dot = (vec![P::new(50.0, 50.0), P::new(50.0, 50.0)], false);
        let line = (vec![P::new(0.0, 0.0), P::new(200.0, 0.0)], false);
        for kind in [Kind::Satin, Kind::Blanket, Kind::Run] {
            let both = shape(
                Geometry::Stroke {
                    lines: vec![dot.clone(), line.clone()],
                    width: 30.0,
                },
                kind,
                [0; 3],
            );
            let only_dot = shape(
                Geometry::Stroke {
                    lines: vec![dot.clone()],
                    width: 30.0,
                },
                kind,
                [0; 3],
            );
            let shapes = [both, only_dot];
            let opt = PlanOptions::default();
            let d = plan("p", &shapes, &opt);
            assert!(d.notes.is_empty(), "{kind:?}: {:?}", d.notes);
            assert!(d.per_shape[0] > 0, "{kind:?}: the line is sewn");
            // The checks read the same rails.
            crate::checks::check(&shapes, &d, &opt, None, opt.cloth);
        }
    }

    #[test]
    fn a_zero_spacing_or_length_is_floored_not_endless() {
        for kind in [Kind::Fill, Kind::Satin, Kind::Run, Kind::Contour] {
            let mut sh = shape(fill(sq(-20.0, -20.0, 40.0)), kind, [0; 3]);
            sh.params.spacing = Some(0.0);
            sh.params.len = Some(0.0);
            let d = plan("p", &[sh], &PlanOptions::default());
            assert!(d.stitch_count() < 200_000, "{kind:?}");
        }
    }

    #[test]
    fn a_new_thread_color_replans_a_tartan_from_the_cache() {
        let mut sh = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Tartan, [200, 30, 30]);
        let opt = PlanOptions::default();
        let mut cache = PlanCache::default();
        plan_cached("p", &[sh.clone()], &opt, &mut cache);
        sh.color = [30, 30, 200];
        let cached = plan_cached("p", &[sh.clone()], &opt, &mut cache);
        assert!(same_stitches(&cached, &plan("p", &[sh], &opt)));
    }

    #[test]
    fn a_gap_is_sewn_across_where_the_thread_blends_in() {
        let red = [200, 0, 0];
        // Two red squares 2 mm apart, on a backdrop sewn first. (The
        // thread leaves the first at its far side: 10 mm back over its own
        // red, then 2 mm of backdrop.)
        let on = |backdrop: [u8; 3], opt: &PlanOptions| {
            let under = shape(fill(sq(-50.0, -50.0, 400.0)), Kind::Fill, backdrop);
            let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, red);
            let b = shape(fill(sq(120.0, 0.0, 100.0)), Kind::Fill, red);
            plan("p", &[under, a, b], opt)
        };
        let blend = PlanOptions {
            blend: 150.0,
            ..PlanOptions::default()
        };
        // Light red under it: the red thread goes across, and nothing
        // says it shows.
        let d = on([255, 120, 120], &blend);
        let trims_light = d.trim_count();
        assert_eq!(d.blends.len(), 1, "sewn across where it blends");
        assert!(d.bridges.is_empty(), "not a bridge in plain view");
        assert_eq!(crate::checks::exposed_travel(&d), []);
        // Black under it: cut, as without.
        let d = on([0, 0, 0], &blend);
        assert!(d.blends.is_empty());
        assert_eq!(d.trim_count(), trims_light + 1);
        // And off, it's cut on anything.
        let d = on([255, 120, 120], &PlanOptions::default());
        assert!(d.blends.is_empty());
        assert_eq!(d.trim_count(), trims_light + 1);
        // How far it reaches falls off with how plainly it would show.
        let reach = |a, b| blend_reach(&blend, contrast(a, b));
        assert_eq!(reach(red, red), 150.0);
        assert_eq!(reach([255; 3], [0; 3]), 0.0);
        let (light, navy) = (
            reach([255, 120, 120], red),
            reach([20, 30, 90], [30, 80, 200]),
        );
        assert!((75.0..105.0).contains(&light), "{light}");
        assert!(
            navy > light,
            "a darker shade of the same blue is nearer still"
        );
        // On bare cloth it's the cloth's color that counts.
        let apart = |cloth: [u8; 3], thread: [u8; 3]| {
            let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, thread);
            let b = shape(fill(sq(120.0, 0.0, 100.0)), Kind::Fill, thread);
            plan(
                "p",
                &[a, b],
                &PlanOptions {
                    cloth,
                    ..blend.clone()
                },
            )
            .blends
            .len()
        };
        assert_eq!(
            apart([250, 250, 250], [255, 255, 255]),
            1,
            "white on a white shirt"
        );
        assert_eq!(apart([250, 250, 250], [0, 0, 0]), 0, "black on white");
    }

    #[test]
    fn a_gap_is_sewn_round_by_what_the_thread_is_like() {
        let red = [200, 0, 0];
        // Two small red squares 6 mm apart on a backdrop of nearly the
        // same red, with a black bar lying between them, past both
        // their tops and bottoms.
        let bar = |x: f64, y: f64, w: f64, h: f64| {
            fill(vec![
                P::new(x, y),
                P::new(x + w, y),
                P::new(x + w, y + h),
                P::new(x, y + h),
            ])
        };
        let shapes = vec![
            shape(fill(sq(-100.0, -100.0, 300.0)), Kind::Fill, [210, 10, 10]),
            shape(bar(55.0, -30.0, 30.0, 90.0), Kind::Fill, [0, 0, 0]),
            shape(fill(sq(0.0, 0.0, 40.0)), Kind::Fill, red),
            shape(fill(sq(100.0, 0.0, 40.0)), Kind::Fill, red),
        ];
        let off = plan("p", &shapes, &PlanOptions::default());
        let blend = PlanOptions {
            blend: 150.0,
            ..PlanOptions::default()
        };
        let d = plan("p", &shapes, &blend);
        assert_eq!(d.trim_count() + 1, off.trim_count(), "one cut saved");
        assert_eq!(d.blends.len(), 1);
        let way = &d.blends[0];
        assert!(way.len() > 2, "not straight across: {way:?}");
        // Round the bar, not over it: no stitch of the way on the black.
        let on_bar = |q: P| q.x > 56.0 && q.x < 84.0 && q.y > -29.0 && q.y < 59.0;
        for w in way.windows(2) {
            for k in 0..=10 {
                let q = w[0].lerp(w[1], k as f64 / 10.0);
                assert!(!on_bar(q), "{q:?} of {way:?}");
            }
        }
        let len: f64 = way.windows(2).map(|w| w[0].dist(w[1])).sum();
        assert!(len <= 150.0 + 1e-6, "{len}");
        assert_eq!(crate::checks::exposed_travel(&d), []);
        // With the backdrop black too there's no way round: cut.
        let mut dark = shapes.clone();
        dark[0].color = [0, 0, 0];
        let d = plan("p", &dark, &blend);
        assert!(
            !d.blends
                .iter()
                .any(|w| w.last().is_some_and(|q| (q.x - 100.0).abs() < 1.0)),
            "{:?}",
            d.blends
        );
    }

    #[test]
    fn the_thread_goes_the_way_its_drawn_by_hand() {
        let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let mut b = shape(fill(sq(400.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        // 30 mm apart: cut.
        let d = plan("p", &[a.clone(), b.clone()], &PlanOptions::default());
        assert_eq!(d.trim_count(), 1);
        // Drawn a way round, through two points: sewn through them, no cut.
        let at = crate::params::LinePoint::corner;
        b.params.via = Some(vec![at(20.0, 30.0), at(40.0, 30.0)]);
        let d = plan("p", &[a.clone(), b.clone()], &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
        assert_eq!(d.routes.len(), 1);
        assert_eq!(d.routes[0].0, 1);
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.clone())
            .collect();
        for q in [P::new(200.0, 300.0), P::new(400.0, 300.0)] {
            assert!(pts.iter().any(|p| p.dist(q) < 1.0), "through {q:?}");
        }
        // No stitch of it longer than a running stitch.
        let i = pts
            .iter()
            .position(|p| p.dist(P::new(200.0, 300.0)) < 1.0)
            .unwrap();
        assert!(pts[i].dist(pts[i + 1]) <= 30.0 + 1e-6);
        assert_eq!(
            crate::checks::exposed_travel(&d),
            [],
            "the person's own way"
        );
        // Curved through a point (a handle each side, 10 mm long): sewn
        // round the curve, in stitches no longer than a running stitch,
        // and none of them a corner at the point.
        b.params.via = Some(vec![crate::params::LinePoint {
            x: 30.0,
            y: 30.0,
            h_in: (-10.0, 0.0),
            h_out: (10.0, 0.0),
        }]);
        let d = plan("p", &[a.clone(), b.clone()], &PlanOptions::default());
        assert_eq!((d.trim_count(), d.routes.len()), (0, 1));
        assert_eq!(d.routes[0].1.len(), 3, "its two ends and the point");
        let pts: Vec<P> = d.blocks[0].runs.iter().flat_map(|r| r.pts.clone()).collect();
        let t = d.travels.iter().find(|t| t.how == TravelHow::Routed).unwrap();
        let way = &d.blocks[t.block].runs[t.run].pts[t.from..=t.to];
        assert!(way.windows(2).all(|w| w[0].dist(w[1]) <= 30.0 + 1e-6));
        assert!(pts.iter().any(|p| p.dist(P::new(300.0, 300.0)) < 1.0), "through it");
        let turn = |w: &[P]| {
            let (u, v) = (w[1] - w[0], w[2] - w[1]);
            (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y).abs()
        };
        let k = way.iter().position(|p| p.dist(P::new(300.0, 300.0)) < 1.0).unwrap();
        assert!(turn(&way[k - 1..=k + 1]) < 0.6, "{}", turn(&way[k - 1..=k + 1]));
        // None given: straight there. And a trim asked for is still made.
        b.params.via = Some(Vec::new());
        assert_eq!(
            plan("p", &[a.clone(), b.clone()], &PlanOptions::default()).trim_count(),
            0
        );
        let mut cut = a.clone();
        cut.params.trim = Some(true);
        assert_eq!(
            plan("p", &[cut, b.clone()], &PlanOptions::default()).trim_count(),
            1
        );
    }

    #[test]
    fn transform_preview_omits_travel_only_between_moving_and_fixed_objects() {
        let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let mut b = shape(fill(sq(400.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        b.params.via = Some(Vec::new());
        let whole = plan("preview", &[a, b], &PlanOptions::default());
        let travel = whole
            .travels
            .iter()
            .find(|t| t.how == TravelHow::Routed)
            .unwrap();
        let n = travel.to - travel.from - 1;
        assert!(n > 0);
        let mut together = whole.clone();
        assert!(!together.hide_crossing_travel(&[0, 1]));
        assert_eq!(together.stitch_count(), whole.stitch_count());
        for i in [0, 1] {
            let mut preview = whole.clone();
            assert!(preview.hide_crossing_travel(&[i]));
            assert!(preview.split_shapes(&[i]));
            assert_eq!(preview.stitch_count(), whole.stitch_count() - n);
            let original = &whole.blocks[travel.block].runs[travel.run].pts;
            let preview_points: Vec<_> = preview
                .blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| &r.pts)
                .collect();
            for p in &original[travel.from + 1..travel.to] {
                assert!(!preview_points.contains(&p), "stale travel point: {p:?}");
            }
        }
    }

    #[test]
    fn trim_before_joined_satin_only_cuts_at_entry() {
        let column = |x| {
            let mut s = shape(
                Geometry::Stroke {
                    lines: vec![
                        (vec![P::new(x, 0.0), P::new(x, 100.0)], false),
                        (vec![P::new(x + 20.0, 0.0), P::new(x + 20.0, 100.0)], false),
                    ],
                    width: 20.0,
                },
                Kind::Satin,
                [0; 3],
            );
            s.groups = vec!["columns".into()];
            s.params.rails = Some((1, 2));
            s
        };
        let mut a = column(0.0);
        let mut b = column(20.0);
        a.params.trim_before = Some(true);
        let (_, joined) = joined_satin(&[a.clone(), b.clone()], &[0, 1], 0, &PlanOptions::default()).unwrap();
        assert_eq!(joined.params.trim_before, Some(true));
        assert_eq!(
            plan("p", &[a.clone(), b.clone()], &PlanOptions::default()).trim_count(),
            0
        );
        let prior = shape(fill(sq(-100.0, 0.0, 50.0)), Kind::Fill, [0; 3]);
        assert_eq!(
            plan("p", &[prior, a.clone(), b.clone()], &PlanOptions::default()).trim_count(),
            1
        );
        b.params.trim_before = Some(true);
        assert!(
            joined_satin(&[a, b], &[0, 1], 0, &PlanOptions::default()).is_none(),
            "an explicit boundary splits the join"
        );
    }

    #[test]
    fn trim_before_overrides_a_short_same_color_hop() {
        let line = |x| {
            shape(
                Geometry::Stroke {
                    lines: vec![(vec![P::new(x, 0.0), P::new(x + 50.0, 0.0)], false)],
                    width: 1.0,
                },
                Kind::Run,
                [0; 3],
            )
        };
        let a = line(0.0);
        let mut b = line(55.0);
        let opt = PlanOptions::default();
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 0);
        b.params.trim_before = Some(true);
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 1);
        b.params.trim_before = None;
        assert_eq!(plan("p", &[a, b], &opt).trim_count(), 0);
    }

    #[test]
    fn an_object_joined_to_the_next_isnt_cut_after_however_far() {
        use crate::formats::{Op, StreamOptions, commands};
        use crate::params::Join;
        // Two squares of one thread, 40 mm apart: a cut, left to itself.
        let mut a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let mut b = shape(fill(sq(500.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let opt = PlanOptions::default();
        let own = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!((own.trim_count(), own.blocks[0].runs.len()), (1, 2));
        let stream = StreamOptions::new(&crate::formats::ExportOptions::default(), 121.0);
        let ops = |d: &Design| -> Vec<Op> { commands(d, &stream).iter().map(|c| c.op).collect() };
        let stitches = |d: &Design| ops(d).iter().filter(|&&o| o == Op::Stitch).count();
        // (Cuts at the machine: one the fewer, without the one between.)
        let cuts = |d: &Design| ops(d).iter().filter(|&&o| o == Op::Trim).count();
        // By a run: sewn straight there, one piece of thread, and said to
        // be in the open (the preview and the checks show it).
        a.params.join = Some(Join::Run);
        let run = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!((run.trim_count(), run.blocks[0].runs.len()), (0, 1));
        assert_eq!(run.bridges.len(), 1);
        assert_eq!(cuts(&run) + 1, cuts(&own));
        // By a jump: the needle carried there, nothing sewn between and no
        // cut; tied off before it and in after it, for snipping by hand
        // (the stitches a cut there has, without the cut).
        a.params.join = Some(Join::Jump);
        let jump = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!((jump.trim_count(), jump.blocks[0].runs.len()), (0, 2));
        assert!(!jump.blocks[0].runs[1].trim_before);
        assert_eq!(jump.blocks[0].runs[1].pts, own.blocks[0].runs[1].pts);
        assert_eq!(cuts(&jump) + 1, cuts(&own));
        assert_eq!(stitches(&jump), stitches(&own));
        assert!(ops(&jump).iter().filter(|&&o| o == Op::Jump).count() >= 2);
        // A cut asked for wins: after it, or before the next.
        b.params.trim_before = Some(true);
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 1);
        b.params.trim_before = None;
        a.params.trim = Some(true);
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 1);
        // And it's said of the next object only: one after that is cut to
        // as ever.
        a.params.trim = None;
        let c = shape(fill(sq(1000.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        assert_eq!(plan("p", &[a.clone(), b.clone(), c], &opt).trim_count(), 1);
        // Written in the id, and read back.
        assert_eq!(Params::parse(&format!("x_{}", a.params.tokens().join("_"))).join, Some(Join::Jump));
    }

    #[test]
    fn a_join_on_the_last_of_joined_columns_is_the_joined_satins() {
        use crate::params::Join;
        let column = |x| {
            let mut s = shape(
                Geometry::Stroke {
                    lines: vec![
                        (vec![P::new(x, 0.0), P::new(x, 100.0)], false),
                        (vec![P::new(x + 20.0, 0.0), P::new(x + 20.0, 100.0)], false),
                    ],
                    width: 20.0,
                },
                Kind::Satin,
                [0; 3],
            );
            s.groups = vec!["columns".into()];
            s.params.rails = Some((1, 2));
            s
        };
        let a = column(0.0);
        let mut b = column(20.0);
        let far = shape(fill(sq(600.0, 0.0, 80.0)), Kind::Fill, [0; 3]);
        let opt = PlanOptions::default();
        let cut = plan("p", &[a.clone(), b.clone(), far.clone()], &opt);
        assert_eq!(cut.trim_count(), 1, "far off: a cut, left to itself");
        // Run to the next, said of the last column: the two columns are
        // sewn as one satin still, and that satin runs on.
        b.params.join = Some(Join::Run);
        let (members, joined) = joined_satin(&[a.clone(), b.clone()], &[0, 1], 0, &PlanOptions::default()).unwrap();
        assert_eq!((members.len(), joined.params.join), (2, Some(Join::Run)));
        assert_eq!(plan("p", &[a, b, far], &opt).trim_count(), 0);
    }

    #[test]
    fn a_letters_link_holds_where_the_next_letter_reaches_into_its_space() {
        use crate::params::Link;
        // Two parts of one shape (two letters of a text): cut between,
        // left to itself.
        let s = shape(
            Geometry::Fill {
                rings: vec![sq(0.0, 0.0, 100.0), sq(105.0, 0.0, 100.0)],
                rule: FillRule::EvenOdd,
            },
            Kind::Fill,
            [0; 3],
        );
        let own = plan("p", &[s.clone()], &PlanOptions::default());
        assert_eq!(own.trim_count(), 1);
        // The first letter's space runs a little over the second's edge
        // (as a t's bar reaches back over an x): where the second begins
        // is in the first's space, and it's still the second letter.
        let space = |x0: f64, x1: f64, after| LetterMark {
            line: 0,
            link: None,
            corners: [P::new(x0, -10.0), P::new(x1, -10.0), P::new(x1, 110.0), P::new(x0, 110.0)],
            after,
        };
        let opt = PlanOptions {
            letters: vec![(0, vec![space(-5.0, 130.0, Some(Link::Run)), space(130.0, 210.0, None)])],
            ..PlanOptions::default()
        };
        assert_eq!(plan("p", &[s.clone()], &opt).trim_count(), 0, "run on from the first, as it says");
        // And nothing said: as it was.
        let opt = PlanOptions {
            letters: vec![(0, vec![space(-5.0, 130.0, None), space(130.0, 210.0, None)])],
            ..PlanOptions::default()
        };
        assert_eq!(plan("p", &[s], &opt).trim_count(), 1);
    }

    #[test]
    fn trim_before_is_one_object_boundary_cut() {
        let mut a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let mut b = shape(fill(sq(130.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let opt = PlanOptions {
            connect: 150.0,
            ..PlanOptions::default()
        };
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 0);
        a.params.trim_before = Some(true);
        assert_eq!(plan("p", &[a.clone()], &opt).trim_count(), 0);
        b.params.trim_before = Some(true);
        let d = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!(d.trim_count(), 1);
        assert!(!d.blocks[0].runs[0].trim_before);
        assert!(d.blocks[0].runs[1].trim_before);
        assert!(
            crate::formats::dst::stream(&d)
                .iter()
                .any(|c| c.op == crate::formats::Op::Trim)
        );
        a.params.trim = Some(true);
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 1);
        let mut empty = shape(fill(Vec::new()), Kind::Fill, [0; 3]);
        empty.params.trim_before = Some(true);
        let mut skip = b.clone();
        skip.params.kind = Some(Kind::Skip);
        assert_eq!(
            plan(
                "p",
                &[a.clone(), empty.clone(), skip.clone(), b.clone()],
                &opt
            )
            .trim_count(),
            1
        );
        let mut automatic = b.clone();
        automatic.params.trim_before = None;
        assert_eq!(
            plan(
                "p",
                &[a.clone(), empty.clone(), skip.clone(), automatic.clone()],
                &opt
            )
            .trim_count(),
            1
        );
        assert_eq!(plan("p", &[empty, skip, automatic], &opt).trim_count(), 0);
        a.params.trim = None;
        b.params.via = Some(vec![crate::params::LinePoint::corner(20.0, 30.0)]);
        let d = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!(d.trim_count(), 1);
        assert!(d.routes.is_empty());
        b.params.trim_before = None;
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 0);
        b.params.trim_before = Some(false);
        assert_eq!(plan("p", &[a.clone(), b.clone()], &opt).trim_count(), 0);
        b.color = [255; 3];
        b.params.trim_before = Some(true);
        assert_eq!(
            plan("p", &[a, b], &opt).trim_count(),
            0,
            "no prior run in a new thread block"
        );
    }

    /// A fill is sewn over the underlay it's given: its edge walk, its
    /// rows, both or neither; and over the fabric's when it's given none,
    /// just as if that had been picked.
    #[test]
    fn a_fills_underlay_passes_are_sewn_as_picked() {
        let sewn = |f: &Fabric, pick: Option<u8>| {
            let mut s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Fill, [0; 3]);
            s.params.underlay = None;
            s.params.fill_underlay = pick;
            let opt = PlanOptions { fabric: f.clone(), ..PlanOptions::default() };
            let d = plan("p", &[s], &opt);
            d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect::<Vec<P>>()
        };
        for f in &crate::params::FABRICS {
            let of = |m| sewn(f, Some(m));
            let (none, walk) = (of(0), of(fill_underlay::WALK));
            let (rows, both) = (of(fill_underlay::ROWS), of(fill_underlay::WALK | fill_underlay::ROWS));
            // (Round a 30 mm square in 2 mm stitches: about 58. Its rows
            // are at least 14 of about 10 each.)
            assert!(walk.len() >= none.len() + 40, "{}: {} {}", f.id, none.len(), walk.len());
            assert!(rows.len() >= none.len() + 100, "{}: {} {}", f.id, none.len(), rows.len());
            assert!(both.len() >= rows.len() + 40, "{}: {} {}", f.id, rows.len(), both.len());
            // Automatic's the same, stitch for stitch, as picking them.
            let auto = if f.fill_edge_walk { both } else { rows };
            assert!(sewn(f, None) == auto, "{}", f.id);
        }
    }

    #[test]
    fn trim_stop_and_connect_between_objects() {
        let a = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        let b = shape(fill(sq(130.0, 0.0, 100.0)), Kind::Fill, [0; 3]);
        // 3 mm apart: cut by default.
        let d = plan("p", &[a.clone(), b.clone()], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 1);
        assert_eq!(d.trim_count(), 1);
        // Connect gaps up to 15 mm: sewn across, no cut.
        let opt = PlanOptions {
            connect: 150.0,
            ..PlanOptions::default()
        };
        let d = plan("p", &[a.clone(), b.clone()], &opt);
        assert_eq!(d.trim_count(), 0, "sewn across the gap");
        assert_eq!(d.blocks[0].runs.len(), 1);
        // Trim after A cuts even though they'd connect.
        let mut at = a.clone();
        at.params.trim = Some(true);
        let d = plan("p", &[at, b.clone()], &opt);
        assert_eq!(d.trim_count(), 1);
        // Stop after A: a second block in the same thread.
        let mut ast = a.clone();
        ast.params.stop = Some(true);
        let d = plan("p", &[ast, b.clone()], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 2);
        assert_eq!(d.blocks[0].color, d.blocks[1].color);
        assert_eq!(d.block_shapes, vec![vec![0], vec![1]]);
    }

    /// One object in two separate 10 mm squares, `gap` apart.
    fn two_squares(gap: f64) -> Shape {
        shape(
            Geometry::Fill {
                rings: vec![sq(0.0, 0.0, 100.0), sq(100.0 + gap, 0.0, 100.0)],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
            [0; 3],
        )
    }

    /// Every point along the thread of `run` (each stitch, and between).
    fn along(run: &Run) -> Vec<P> {
        run.pts
            .windows(2)
            .flat_map(|w| {
                let n = w[0].dist(w[1]).ceil().max(1.0) as usize;
                (0..=n).map(move |i| w[0].lerp(w[1], i as f64 / n as f64))
            })
            .collect()
    }

    #[test]
    fn each_part_of_a_fill_is_sewn_whole_before_the_next() {
        let mut s = two_squares(200.0);
        s.params.underlay = Some(true);
        let d = plan("p", &[s.clone()], &PlanOptions::default());
        // One cut, between the parts: not one after the first's underlay
        // and another back for its top.
        assert_eq!(d.trim_count(), 1);
        let runs = &d.blocks[0].runs;
        assert_eq!(runs.len(), 2);
        let left = |r: &Run| r.pts.iter().all(|p| p.x < 150.0);
        let right = |r: &Run| r.pts.iter().all(|p| p.x > 150.0);
        assert!(
            (left(&runs[0]) && right(&runs[1])) || (right(&runs[0]) && left(&runs[1])),
            "a run to each square"
        );
        // A start point to honour: sewn group by group, as it was.
        s.params.start = Some(0.0);
        assert!(plan("p", &[s], &PlanOptions::default()).trim_count() > 1);
    }

    #[test]
    fn travel_between_parts_goes_under_what_is_sewn_on_top() {
        // Two squares 4 mm apart, and a later object across the gap.
        let under = two_squares(40.0);
        let over = shape(
            fill(vec![
                P::new(80.0, 20.0),
                P::new(160.0, 20.0),
                P::new(160.0, 80.0),
                P::new(80.0, 80.0),
            ]),
            Kind::Fill,
            [255, 0, 0],
        );
        let d = plan("p", &[under.clone(), over.clone()], &PlanOptions::default());
        assert_eq!(d.blocks[0].runs.len(), 1, "no cut between the squares");
        assert!(d.bridges.is_empty(), "and nothing in the open");
        // What crosses the gap is under the object on top, off its edges.
        let crossing: Vec<P> = along(&d.blocks[0].runs[0])
            .into_iter()
            .filter(|p| p.x > 105.0 && p.x < 135.0)
            .collect();
        assert!(!crossing.is_empty());
        assert!(
            crossing.iter().all(|p| p.y > 24.0 && p.y < 76.0),
            "{crossing:?}"
        );
        // Nothing on top: the gap is bare cloth, and the thread is cut.
        let d = plan("p", std::slice::from_ref(&under), &PlanOptions::default());
        assert_eq!(d.trim_count(), 1);
        // Sewn the other way up, the cover is underneath: no hiding there.
        let d = plan("p", &[over.clone(), under.clone()], &PlanOptions::default());
        assert_eq!(d.blocks[1].runs.len(), 2);
        // And no routing asked for: cut.
        let off = PlanOptions {
            travel_route: 0.0,
            ..PlanOptions::default()
        };
        let d = plan("p", &[under, over], &off);
        assert!(d.blocks[0].runs.len() >= 2);
        assert!(
            d.blocks[0]
                .runs
                .iter()
                .all(|r| along(r).iter().all(|p| p.x < 105.0 || p.x > 135.0)),
            "nothing sewn across the gap"
        );
    }

    fn stroke(pts: &[(f64, f64)], width: f64, kind: Kind) -> Shape {
        shape(
            Geometry::Stroke {
                lines: vec![(pts.iter().map(|&(x, y)| P::new(x, y)).collect(), false)],
                width,
            },
            kind,
            [0, 0, 0],
        )
    }

    #[test]
    fn couching_keeps_its_own_spacing_and_width() {
        // A fill's 0.4 mm rows and a satin's 6 mm column, kept when the
        // object is made couching, are sewn at couching's closest and
        // widest: a triangle every 1.5 mm, 4 mm across.
        let mut yarn = stroke(&[(0.0, 0.0), (300.0, 0.0)], 5.0, Kind::Couching);
        yarn.params.spacing = Some(0.4);
        yarn.params.width = Some(6.0);
        let d = plan("t", &[yarn], &PlanOptions::default());
        let pts: Vec<P> = d.blocks.iter().flat_map(|b| b.runs.iter().flat_map(|r| r.pts.iter().copied())).collect();
        let bases = pts.windows(2).filter(|w| w[0].y.abs() > 15.0 && w[1].y.abs() > 15.0).count();
        assert_eq!(bases, 20);
        assert!(pts.iter().all(|p| p.y.abs() <= 20.0 + 1e-6));
    }

    #[test]
    fn couching_is_sewn_where_its_listed_and_reaches_past_an_outline() {
        let line = |y: f64, k: Kind| stroke(&[(0.0, y), (250.0, y)], 5.0, k);
        let mut shapes = vec![
            line(0.0, Kind::Couching),
            line(450.0, Kind::Run),
            line(50.0, Kind::Couching),
            line(500.0, Kind::Run),
            line(100.0, Kind::Couching),
        ];
        for (i, s) in shapes.iter_mut().enumerate() {
            s.uid = i;
        }
        let d = plan("t", &shapes, &PlanOptions::default());
        let ys: Vec<f64> = d.blocks.iter().map(|b| (b.runs[0].pts[0].y / 50.0).round() * 50.0).collect();
        assert_eq!(ys, [0.0, 450.0, 50.0, 500.0, 100.0]);
        let mut ring = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Couching, [0; 3]);
        ring.params.width = Some(3.0);
        assert_eq!(line_reach(&ring), 15.0);
        ring.params.border = Some(false);
        assert_eq!(line_reach(&ring), 0.0);
    }

    #[test]
    fn narrow_parts_filled_with_yarn_get_a_line_down_the_middle() {
        let sewn = |ring: Polyline| {
            let mut s = shape(fill(ring), Kind::Couching, [0; 3]);
            s.params.border = Some(false);
            let d = plan("t", &[s], &PlanOptions::default());
            let pts: Vec<P> = d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect();
            (pts, d.blocks.len(), d.notes.len())
        };
        let bar = |x: f64, y: f64, w: f64, h: f64| -> Polyline {
            vec![P::new(x, y), P::new(x + w, y), P::new(x + w, y + h), P::new(x, y + h)]
        };
        for (w, h) in [(300.0, 15.0), (140.0, 20.0), (140.0, 8.0)] {
            let (pts, lines, notes) = sewn(bar(0.0, 0.0, w, h));
            assert_eq!((lines, notes), (1, 0), "{w} x {h}");
            assert!(pts.iter().all(|p| (p.y - h / 2.0).abs() <= 9.5), "down the middle");
            let reach = pts.iter().fold((w, 0.0f64), |(a, b), p| (a.min(p.x), b.max(p.x)));
            assert!(reach.0 < 12.0 && reach.1 > w - 12.0, "end to end: {reach:?}");
        }
        // A block with a thin arm: the block's rows, and a line for the arm.
        let arm = [(0., 0.), (100., 0.), (100., 45.), (300., 45.), (300., 57.), (100., 57.), (100., 100.), (0., 100.)];
        let (pts, lines, notes) = sewn(arm.iter().map(|&(x, y)| P::new(x, y)).collect());
        assert_eq!((lines, notes), (2, 0));
        assert!(pts.iter().any(|p| p.x > 288.0));
        // A wide shape has only its rows: no bits for its corners.
        assert_eq!(sewn(bar(0.0, 0.0, 200.0, 200.0)).1, 1);
        // A speck can't hold yarn: it's said.
        let (pts, _, notes) = sewn(bar(0.0, 0.0, 10.0, 10.0));
        assert_eq!((pts.len(), notes), (0, 1));
    }

    /// However wide an arm is for a row, and whichever way the rows run
    /// across it, yarn is laid from one end of it to the other.
    #[test]
    fn no_width_of_bar_or_stem_is_left_without_yarn() {
        use crate::stitch::couching::{Sequence, Start};
        let reaches = |ring: Polyline, sequence: Sequence, angle: f64, ends: [P; 2]| {
            let mut s = shape(fill(ring), Kind::Couching, [0; 3]);
            s.params.border = Some(false);
            s.params.sequence = Some(sequence);
            s.params.angle = Some(angle);
            s.params.from = (sequence == Sequence::Zigzag).then_some(Start::Auto);
            let d = plan("t", &[s], &PlanOptions::default());
            let pts: Vec<P> = d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect();
            let far = |e: P| pts.iter().map(|p| p.dist(e)).fold(f64::INFINITY, f64::min);
            (far(ends[0]).max(far(ends[1])), d.blocks.len())
        };
        for w in (8..=40).map(f64::from) {
            for (sequence, angle) in [
                (Sequence::Spiral, 0.0),
                (Sequence::Zigzag, 0.0),
                (Sequence::Zigzag, 45.0),
                (Sequence::Zigzag, 90.0),
            ] {
                let h = w / 2.0;
                let bar = vec![P::new(0., 0.), P::new(w, 0.), P::new(w, 300.), P::new(0., 300.)];
                let (gap, lines) = reaches(bar, sequence, angle, [P::new(h, 0.), P::new(h, 300.)]);
                assert!(gap < 30.0, "bar {w} {sequence:?} {angle}: {gap} from an end");
                assert_eq!(lines, 1, "bar {w} {sequence:?} {angle}");
                let tee = vec![
                    P::new(-150., 0.),
                    P::new(150., 0.),
                    P::new(150., 60.),
                    P::new(h, 60.),
                    P::new(h, 300.),
                    P::new(-h, 300.),
                    P::new(-h, 60.),
                    P::new(-150., 60.),
                ];
                let (gap, lines) = reaches(tee, sequence, angle, [P::new(0., 300.), P::new(0., 90.)]);
                assert!(gap < 30.0, "stem {w} {sequence:?} {angle}: {gap} from an end");
                assert!(lines <= 2, "stem {w} {sequence:?} {angle}: {lines} lines");
            }
        }
    }

    #[test]
    fn couching_stops_before_each_line_and_after() {
        // Two lines couched as one object, then a run in the same thread.
        let mut yarn = stroke(&[(0.0, 0.0), (300.0, 0.0)], 5.0, Kind::Couching);
        if let Geometry::Stroke { lines, .. } = &mut yarn.geometry {
            lines.push((vec![P::new(0.0, 100.0), P::new(300.0, 100.0)], false));
        }
        let mut detail = stroke(&[(0.0, 200.0), (300.0, 200.0)], 5.0, Kind::Run);
        detail.uid = 1;
        let d = plan("t", &[yarn, detail], &PlanOptions::default());
        // A block for each line of yarn and one for the run after them:
        // the machine stops between them, in the one thread.
        assert_eq!(d.blocks.len(), 3, "{:?}", d.blocks.iter().map(|b| b.runs.len()).collect::<Vec<_>>());
        assert!(d.blocks.iter().all(|b| b.color == [0, 0, 0]));
        for (b, y) in d.blocks.iter().zip([0.0, 100.0]) {
            let pts: Vec<P> = b.runs.iter().flat_map(|r| r.pts.iter().copied()).collect();
            // Sewn the way it was drawn: left to right, from the line's start.
            assert!(pts.first().unwrap().x < 5.0, "{:?}", pts.first());
            assert!(pts.iter().all(|p| (p.y - y).abs() <= 9.0 + 1e-6));
            // Its triangles: 1.8 mm across, every 3 mm.
            let bases = pts.windows(2).filter(|w| (w[0].y - y).abs() > 8.0 && (w[1].y - y).abs() > 8.0).count();
            assert_eq!(bases, 10);
        }
        // The thread's cut at each stop (as at every new block).
        let cmds = crate::formats::commands(
            &d,
            &crate::formats::StreamOptions::new(&Default::default(), 120.0),
        );
        let ops: Vec<crate::formats::Op> = cmds.iter().map(|c| c.op).collect();
        let stops: Vec<usize> = (0..ops.len()).filter(|&i| ops[i] == crate::formats::Op::ColorChange).collect();
        assert_eq!(stops.len(), 2);
        assert!(stops.iter().all(|&i| ops[i - 1] == crate::formats::Op::Trim));
    }

    /// Yarn lies wherever the needle goes, so couching never goes on to its
    /// end point off its line, nor back over it: a closed line goes round
    /// from there, and an open one is sewn toward the end nearer it.
    #[test]
    fn couching_finishes_by_its_end_point_and_lays_no_more_yarn() {
        let sq = |at: f64, side: f64| rect(at, at, at + side, at + side);
        let hole = Geometry::Fill {
            rings: vec![sq(0.0, 400.0), sq(120.0, 160.0).into_iter().rev().collect()],
            rule: FillRule::EvenOdd,
        };
        let bend: Polyline = (0..=56)
            .map(|k| {
                let a = (40.0 + 5.0 * f64::from(k)).to_radians();
                P::new(200.0 * a.cos(), 200.0 * a.sin())
            })
            .collect();
        let flat = |y: f64| (vec![P::new(0.0, y), P::new(400.0, y)], false);
        let yarn = |g: Geometry| shape(g, Kind::Couching, [0; 3]);
        let strokes = |lines| yarn(Geometry::Stroke { lines, width: 5.0 });
        let shapes = [
            ("a square", yarn(fill(sq(0.0, 400.0)))),
            ("a square with a hole", yarn(hole)),
            ("a closed line", strokes(vec![(sq(0.0, 400.0), true)])),
            ("a bend", strokes(vec![(bend, false)])),
            ("a straight line", strokes(vec![flat(0.0)])),
            ("three lines", strokes(vec![flat(0.0), flat(100.0), flat(200.0)])),
        ];
        let blocks = |sh: &Shape| -> Vec<Vec<Polyline>> {
            let d = plan("t", &[sh.clone()], &PlanOptions::default());
            d.blocks.iter().map(|b| b.runs.iter().map(|r| r.pts.clone()).collect()).collect()
        };
        let long = |b: &[Vec<Polyline>]| b.iter().flatten().map(|r| crate::geom::polyline_length(r)).sum::<f64>();
        for (what, mut sh) in shapes {
            let lines: Vec<(Polyline, bool)> = match &sh.geometry {
                Geometry::Fill { rings, .. } => rings.iter().map(|r| (closed_up(r, true), true)).collect(),
                Geometry::Stroke { lines, .. } => lines.iter().map(|(l, c)| (closed_up(l, *c), *c)).collect(),
            };
            let off = |p: P| lines.iter().map(|(l, _)| nearest_along(l, p).0).fold(f64::INFINITY, f64::min);
            let whole = blocks(&sh);
            for t in [0.0, 0.1, 0.25, 0.253, 0.4, 0.62, 0.9, 0.9999] {
                for start in [None, Some(0.05), Some(0.6)] {
                    (sh.params.start, sh.params.end) = (start, Some(t));
                    let end = end_point(&sh).unwrap();
                    let now = blocks(&sh);
                    let case = format!("{what}, {start:?} to {t}");
                    // (The end point is on the first line, or the biggest.)
                    let (line, closed) = &lines[0];
                    let by = match closed {
                        true => end,
                        false if t < 0.5 => line[0],
                        false => line[line.len() - 1],
                    };
                    let last = *now.last().unwrap().last().unwrap().last().unwrap();
                    assert!(last.dist(by) <= 3.0, "{case}: ends at {last:?}, not {by:?}");
                    let strays = now.iter().flatten().flat_map(|r| r.windows(2)).map(|w| off(w[0].lerp(w[1], 0.5))).fold(0.0, f64::max);
                    assert!(strays < 12.0, "{case}: {strays:.0} off its line");
                    assert_eq!(now.len(), whole.len(), "{case}: lines of yarn");
                    assert!((long(&now) - long(&whole)).abs() < 30.0, "{case}: {:.0} of thread, not {:.0}", long(&now), long(&whole));
                }
            }
        }
        // A shape filled with yarn has its own order, and keeps to it.
        let mut filled = yarn(fill(sq(0.0, 400.0)));
        filled.params.border = Some(false);
        let whole = blocks(&filled);
        filled.params.end = Some(0.4);
        assert_eq!(blocks(&filled), whole);
    }

    #[test]
    fn stroke_satin_takes_its_position() {
        let mut line = stroke(&[(0.0, 50.0), (200.0, 50.0)], 30.0, Kind::Satin);
        line.params.satin_position = Some(100.0);
        let r = satin_rails(&line).remove(0).unwrap();
        assert!(r.a.iter().chain(&r.b).all(|q| q.y <= 50.0 + 1e-6));
        assert!(r.a.iter().chain(&r.b).any(|q| q.y < 21.0));
    }

    #[test]
    fn border_position_is_inside_the_shape() {
        // A circle of radius 60 as a filled shape sewn as a satin border.
        let ring: Vec<P> = (0..64)
            .map(|k| {
                let t = k as f64 / 64.0 * std::f64::consts::TAU;
                P::new(100.0 + 60.0 * t.cos(), 100.0 + 60.0 * t.sin())
            })
            .collect();
        let mut s = shape(
            Geometry::Fill { rings: vec![ring], rule: FillRule::NonZero },
            Kind::Satin,
            [0, 0, 0],
        );
        s.params.border = Some(true);
        s.params.width = Some(2.0);
        s.params.satin_position = Some(100.0);
        let c = P::new(100.0, 100.0);
        let rails = satin_rails(&s);
        assert!(!rails.is_empty());
        for r in rails {
            let r = r.unwrap();
            assert!(r.a.iter().chain(&r.b).all(|q| q.dist(c) <= 60.0 + 0.5));
        }
    }

    #[test]
    fn an_applique_material_outline_is_sewn_first_with_a_stop_after_it() {
        use crate::params::{AppliqueCover, AppliqueStep};
        let base = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Applique, [0; 3]);
        let opt = PlanOptions::default();
        let runs = |s: &Shape| {
            let Geometry::Fill { rings, rule } = &s.geometry else {
                unreachable!()
            };
            let sr = applique_runs(rings, *rule, s, &opt);
            let groups: Vec<Vec<Polyline>> = sr
                .groups
                .iter()
                .map(|g| g.iter().map(|p| p.pts.clone()).collect())
                .collect();
            (groups, sr.stops)
        };
        let (plain, plain_stops) = runs(&base);
        let mut s = base.clone();
        s.params.applique_material = Some(true);
        let (g, stops) = runs(&s);
        // Its outline, a stop to cut the piece out, then as before.
        assert_eq!(g.len(), 4);
        assert_eq!(stops, [1, 2, 3]);
        assert_eq!(g[0], plain[0], "the outline is the placement line's shape");
        assert_eq!(g[1..], plain[..]);
        assert_eq!(plain_stops, [1, 2]);
        // With an E or V cover too: outline, placement, cover.
        s.params.applique_cover = Some(AppliqueCover::V);
        let (g, stops) = runs(&s);
        assert_eq!((g.len(), stops), (3, vec![1, 2]));
        // Sewn twice, the placement line goes round and back: twice the
        // stitches, on the same line.
        let mut s = base.clone();
        s.params.applique_place_twice = Some(true);
        let (g, stops) = runs(&s);
        assert_eq!(stops, [1, 2]);
        let (once, twice) = (&plain[0][0], &g[0][0]);
        assert_eq!(twice.len(), once.len() * 2 - 1);
        assert_eq!(twice.first(), twice.last());
        assert_eq!(g[1..], plain[1..]);
        // Broken apart: the outline alone, or nothing where it isn't sewn.
        let mut s = base.clone();
        s.params.step = Some(AppliqueStep::Material);
        assert!(runs(&s).0[0].is_empty());
        s.params.applique_material = Some(true);
        assert_eq!(runs(&s).0, vec![plain[0].clone()]);
        // In an id, and back.
        let p = Params::parse("applique material=1 place2=1");
        assert_eq!(
            (p.applique_material, p.applique_place_twice),
            (Some(true), Some(true))
        );
        assert!(p.tokens().iter().any(|t| t == "material=1"));
        assert!(p.tokens().iter().any(|t| t == "place2=1"));
        // (A plain word in a name stays a name.)
        assert_eq!(Params::parse("applique material").applique_material, None);
        let p = Params::parse("applique material=0");
        assert_eq!(p.applique_material, None);
        assert_eq!(Params::parse("applique").applique_steps().len(), 3);
    }

    #[test]
    fn an_applique_is_sewn_with_the_tack_down_and_cover_asked_for() {
        use crate::params::{AppliqueCover, AppliqueStep, AppliqueTack};
        // A 30 mm square patch.
        let base = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Applique, [0; 3]);
        let opt = PlanOptions::default();
        let runs = |s: &Shape| {
            let Geometry::Fill { rings, rule } = &s.geometry else {
                unreachable!()
            };
            let sr = applique_runs(rings, *rule, s, &opt);
            let groups: Vec<Vec<Polyline>> = sr
                .groups
                .iter()
                .map(|g| g.iter().map(|p| p.pts.clone()).collect())
                .collect();
            (groups, sr.stops)
        };
        let with = |tack: Option<AppliqueTack>, cover: Option<AppliqueCover>| {
            let mut s = base.clone();
            (s.params.applique_tack, s.params.applique_cover) = (tack, cover);
            runs(&s)
        };
        // How far inside the square a point is (negative: outside).
        let inside = |q: &P| q.x.min(300.0 - q.x).min(q.y).min(300.0 - q.y);
        let reach = |g: &[Polyline]| {
            let d: Vec<f64> = g.iter().flatten().map(inside).collect();
            (
                d.iter().copied().fold(f64::INFINITY, f64::min),
                d.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            )
        };
        // Unsaid is as before: placement, stop, zigzag, stop, satin.
        let (stock, stops) = runs(&base);
        assert_eq!((stock.len(), stops), (3, vec![1, 2]));
        assert_eq!(
            with(Some(AppliqueTack::Zigzag), Some(AppliqueCover::Satin)).0,
            stock,
            "the defaults said aloud"
        );
        // A tack-down of each kind, between the same placement line and cover.
        for tack in [AppliqueTack::E, AppliqueTack::V, AppliqueTack::Run] {
            let (g, stops) = with(Some(tack), None);
            assert_eq!((g.len(), stops), (3, vec![1, 2]), "{tack:?}");
            assert_eq!((&g[0], &g[2]), (&stock[0], &stock[2]), "{tack:?}");
            assert_ne!(g[1], stock[1], "{tack:?}");
            let (lo, hi) = reach(&g[1]);
            match tack {
                // On the edge, prongs 1.5 mm into the piece.
                AppliqueTack::E | AppliqueTack::V => {
                    assert!(lo > -0.5 && (hi - 15.0).abs() < 0.5, "{tack:?} {lo} {hi}")
                }
                // 1 mm inside the edge all the way round.
                _ => assert!((lo - 10.0).abs() < 0.5 && hi < 150.0, "{lo} {hi}"),
            }
        }
        // No tack-down: one stop, to lay the piece (cut to shape) on.
        let (g, stops) = with(Some(AppliqueTack::Off), None);
        assert_eq!((g.len(), stops), (2, vec![1]));
        assert_eq!((&g[0], &g[1]), (&stock[0], &stock[2]));
        // An E or V stitch cover holds the piece itself: no tack-down, whatever's said.
        for cover in [AppliqueCover::E, AppliqueCover::V] {
            for tack in [None, Some(AppliqueTack::Run)] {
                let (g, stops) = with(tack, Some(cover));
                assert_eq!((g.len(), stops), (2, vec![1]), "{cover:?}");
                assert_eq!(g[0], stock[0]);
                // Its line on the edge, its prongs into the piece.
                let (lo, hi) = reach(&g[1]);
                let w = if cover == AppliqueCover::E {
                    25.0
                } else {
                    30.0
                };
                assert!(lo > -0.5 && (hi - w).abs() < 0.5, "{cover:?} {lo} {hi}");
            }
        }
        // E's prongs straight in; V's points between two feet on the edge.
        let (e, _) = with(None, Some(AppliqueCover::E));
        let (v, _) = with(None, Some(AppliqueCover::V));
        let tips = |g: &[Polyline]| g.iter().flatten().filter(|q| inside(q) > 20.0).count();
        assert!(
            tips(&e[1]) > tips(&v[1]),
            "V stitch's points are further apart"
        );
        let line = &v[1][0];
        let k = line.iter().position(|q| inside(q) > 20.0).unwrap();
        let (a, b) = (line[k - 1], line[k + 1]);
        assert!(
            inside(&a).abs() < 0.5 && inside(&b).abs() < 0.5 && a.dist(b) > 10.0,
            "{a:?} {b:?}"
        );
        // Broken apart, a tack-down that isn't sewn sews nothing.
        let mut s = base.clone();
        s.params.applique_cover = Some(AppliqueCover::E);
        s.params.step = Some(AppliqueStep::TackDown);
        assert!(runs(&s).0.iter().all(|g| g.is_empty()));
        // And it's what's read back from an id.
        let p = Params::parse("applique tack=run cover=v");
        assert_eq!(
            (p.applique_tack, p.applique_cover),
            (Some(AppliqueTack::Run), Some(AppliqueCover::V))
        );
        assert!(
            p.tokens().contains(&"tack=run".to_string())
                && p.tokens().contains(&"cover=v".to_string())
        );
    }

    #[test]
    fn an_applique_cover_moves_off_its_edge_only_as_far_as_still_covers_it() {
        // A 30 mm square patch with the stock 3 mm cover.
        let mut s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Applique, [0; 3]);
        let opt = PlanOptions::default();
        let runs = |s: &Shape| -> Vec<Vec<Polyline>> {
            let Geometry::Fill { rings, .. } = &s.geometry else {
                unreachable!()
            };
            applique_runs(rings, FillRule::NonZero, s, &opt)
                .groups
                .iter()
                .map(|g| g.iter().map(|p| p.pts.clone()).collect())
                .collect()
        };
        // How far outside the square a point is (negative: inside).
        let out = |q: &P| (-q.x).max(q.x - 300.0).max(-q.y).max(q.y - 300.0);
        let reach = |g: &[Polyline]| {
            let d: Vec<f64> = g.iter().flatten().map(out).collect();
            (d.iter().copied().fold(f64::INFINITY, f64::min), d.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        };
        let pull = mm(s.params.satin_pull(&opt.fabric));
        let centered = runs(&s);
        let (lo, hi) = reach(&centered[2]);
        assert!((lo + 15.0).abs() < pull + 0.5 && (hi - 15.0).abs() < pull + 0.5, "{lo} {hi}");
        // All outside is asked for; a quarter inside is what it gets, the
        // raw edge still 0.75 mm under the cover.
        s.params.satin_position = Some(0.0);
        assert_eq!(s.params.applique_position_pct(), 25.0);
        let outside = runs(&s);
        assert_eq!(centered[..2], outside[..2], "the placement line and tack-down stay on the edge");
        let (lo, hi) = reach(&outside[2]);
        assert!((lo + 7.5).abs() < pull + 0.5 && (hi - 22.5).abs() < pull + 0.5, "{lo} {hi}");
        assert!((line_reach(&s) - 22.5).abs() < 1e-9);
        // And all inside, the other way.
        s.params.satin_position = Some(100.0);
        let (lo, hi) = reach(&runs(&s)[2]);
        assert!((lo + 22.5).abs() < pull + 0.5 && (hi - 7.5).abs() < pull + 0.5, "{lo} {hi}");
        // A narrow cover moves less: the tack-down, 0.6 mm each side of the
        // edge, stays under it.
        s.params.width = Some(1.5);
        assert_eq!(s.params.applique_position_range(), 40.0..=60.0);
        s.params.width = Some(1.2);
        assert_eq!(s.params.applique_position_pct(), 50.0);
        s.params.width = Some(6.0);
        assert_eq!(s.params.applique_position_range(), 25.0..=75.0);
    }

    #[test]
    fn a_moved_satin_reaches_as_far_as_its_column() {
        let mut line = stroke(&[(0.0, 50.0), (200.0, 50.0)], 30.0, Kind::Satin);
        assert_eq!(line_reach(&line), 15.0);
        line.params.satin_position = Some(100.0);
        assert_eq!(line_reach(&line), 30.0);
        assert!(geometry_bounds(&line).min.y <= 20.0);
        line.params.kind = Some(Kind::Run);
        assert_eq!(line_reach(&line), 15.0);
    }

    #[test]
    fn line_reach_covers_satin_borders_and_stroke_width_override() {
        let mut border = shape(
            Geometry::Fill {
                rings: vec![vec![
                    P::new(0.0, 0.0),
                    P::new(100.0, 0.0),
                    P::new(100.0, 100.0),
                    P::new(0.0, 100.0),
                ]],
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        border.params.border = Some(true);
        border.params.width = Some(4.0); // 40 units
        assert_eq!(line_reach(&border), 20.0);
        border.params.satin_position = Some(100.0);
        assert_eq!(line_reach(&border), 40.0);

        let mut line = stroke(&[(0.0, 50.0), (200.0, 50.0)], 10.0, Kind::Satin);
        line.params.width = Some(5.0); // 50 units overrides 10-unit SVG stroke
        assert_eq!(line_reach(&line), 25.0);
    }

    #[test]
    fn objects_within_catches_compound_subpath_inside_fill() {
        let big = shape(
            Geometry::Fill {
                rings: vec![vec![
                    P::new(0.0, 0.0),
                    P::new(200.0, 0.0),
                    P::new(200.0, 200.0),
                    P::new(0.0, 200.0),
                ]],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
            [200, 0, 0],
        );
        let compound = shape(
            Geometry::Fill {
                rings: vec![
                    // Subpath 0: far outside `big`.
                    vec![
                        P::new(500.0, 500.0),
                        P::new(520.0, 500.0),
                        P::new(520.0, 520.0),
                        P::new(500.0, 520.0),
                    ],
                    // Subpath 1: wholly inside `big`.
                    vec![
                        P::new(80.0, 80.0),
                        P::new(120.0, 80.0),
                        P::new(120.0, 120.0),
                        P::new(80.0, 120.0),
                    ],
                ],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
            [0, 0, 200],
        );
        let ea = ShapeEdges::of(&big, &crate::params::FABRICS[0]);
        let eb = ShapeEdges::of(&compound, &crate::params::FABRICS[0]);
        assert!(objects_within(&big.geometry, &ea, &compound.geometry, &eb, LAYERED));
        assert_eq!(object_gap_edges(&big.geometry, &ea, &compound.geometry, &eb), 0.0);
    }

    #[test]
    fn fewest_changes_ignores_hidden_and_skipped_shapes() {
        let rect = |x: f64, y: f64| {
            vec![
                P::new(x, y),
                P::new(x + 100.0, y),
                P::new(x + 100.0, y + 100.0),
                P::new(x, y + 100.0),
            ]
        };
        let a = shape(Geometry::Fill { rings: vec![rect(0.0, 0.0)], rule: FillRule::NonZero }, Kind::Fill, [200, 0, 0]);
        let mut hidden = shape(Geometry::Fill { rings: vec![rect(0.0, 0.0)], rule: FillRule::NonZero }, Kind::Fill, [0, 0, 200]);
        hidden.params.hide = Some(true);
        let b = shape(Geometry::Fill { rings: vec![rect(200.0, 0.0)], rule: FillRule::NonZero }, Kind::Fill, [0, 200, 0]);
        let c = shape(Geometry::Fill { rings: vec![rect(0.0, 0.0)], rule: FillRule::NonZero }, Kind::Fill, [200, 0, 0]);
        // `hidden` overlaps both `a` and `c` (and has a different color), but is
        // hidden, so `a` and `c` can still group together without a color change!
        let shapes = [a, hidden, b, c];
        let order = grouped_by_color(&shapes);
        let sewn_colors: Vec<[u8; 3]> = order
            .iter()
            .filter(|&&i| !shapes[i].params.hidden())
            .map(|&i| shapes[i].color)
            .collect();
        assert_eq!(sewn_colors, vec![[200, 0, 0], [200, 0, 0], [0, 200, 0]]);
    }

    /// Columns sewn as one satin stay one after another when threads are
    /// grouped, though only the second is over the other thread; and an
    /// object joined to the next keeps the next, of whatever thread.
    #[test]
    fn fewest_changes_keeps_what_is_sewn_as_one_together() {
        let rect = |x: f64, y: f64, w: f64, h: f64| Geometry::Fill {
            rings: vec![vec![P::new(x, y), P::new(x + w, y), P::new(x + w, y + h), P::new(x, y + h)]],
            rule: FillRule::NonZero,
        };
        let (red, blue) = ([200, 0, 0], [0, 0, 200]);
        let column = |x: f64| {
            let mut s = shape(
                Geometry::Stroke {
                    lines: vec![
                        (vec![P::new(x, 0.0), P::new(x, 100.0)], false),
                        (vec![P::new(x + 20.0, 0.0), P::new(x + 20.0, 100.0)], false),
                    ],
                    width: 20.0,
                },
                Kind::Satin,
                red,
            );
            s.groups = vec!["columns".into()];
            s.params.rails = Some((1, 2));
            s
        };
        // A red fill far off, a blue fill, and two red columns of one
        // letter: the second lies on the blue fill, the first clear of it.
        let far = shape(rect(-900.0, 0.0, 100.0, 100.0), Kind::Fill, red);
        let under = shape(rect(300.0, 0.0, 200.0, 100.0), Kind::Fill, blue);
        let shapes = [far, under, column(100.0), column(350.0)];
        assert!(joined_satin(&shapes, &[0, 1, 2, 3], 2, &PlanOptions::default()).is_some());
        let order = grouped_by_color(&shapes);
        let at = |i: usize| order.iter().position(|&x| x == i).unwrap();
        assert_eq!(at(3), at(2) + 1, "{order:?}");
        assert!(at(1) < at(3), "the column over the fill is still sewn after it: {order:?}");
        assert!(joined_satin(&shapes, &order, at(2), &PlanOptions::default()).is_some());

        // Red joined by a run to the blue listed after it (no join is
        // sewn between threads), then red far away: the far one isn't
        // moved in between, to be run to in the open instead.
        let mut a = shape(rect(0.0, 0.0, 100.0, 100.0), Kind::Fill, red);
        a.params.join = Some(crate::params::Join::Run);
        let x = shape(rect(300.0, 0.0, 100.0, 100.0), Kind::Fill, blue);
        let b = shape(rect(900.0, 0.0, 100.0, 100.0), Kind::Fill, red);
        assert_eq!(grouped_by_color(&[a.clone(), x.clone(), b.clone()]), vec![0, 1, 2]);
        // Without the join, the two reds are sewn together.
        a.params.join = None;
        assert_eq!(grouped_by_color(&[a, x, b]), vec![0, 2, 1]);
    }

    #[test]
    fn moving_a_satin_measures_its_layering_again() {
        // (The geometry is the same: the layering cache must still tell.)
        let mut line = stroke(&[(0.0, 50.0), (200.0, 50.0)], 30.0, Kind::Satin);
        let geo = geometry_key(&line.geometry);
        let centered = layer_key(&line, geo, &crate::params::FABRICS[0]);
        line.params.satin_position = Some(100.0);
        assert_eq!(geometry_key(&line.geometry), geo);
        assert_ne!(layer_key(&line, geo, &crate::params::FABRICS[0]), centered);
    }

    #[test]
    fn a_border_holes_satin_stays_in_the_shape() {
        // A ring between radii 30 and 60, its hole wound either way.
        let circle = |r: f64| -> Vec<P> {
            (0..64)
                .map(|k| {
                    let t = k as f64 / 64.0 * std::f64::consts::TAU;
                    P::new(100.0 + r * t.cos(), 100.0 + r * t.sin())
                })
                .collect()
        };
        let c = P::new(100.0, 100.0);
        for hole in [circle(30.0), circle(30.0).into_iter().rev().collect()] {
            for (pos, inside) in [(100.0, true), (0.0, false)] {
                let mut s = shape(
                    Geometry::Fill { rings: vec![circle(60.0), hole.clone()], rule: FillRule::EvenOdd },
                    Kind::Satin,
                    [0, 0, 0],
                );
                s.params.border = Some(true);
                s.params.width = Some(2.0);
                s.params.satin_position = Some(pos);
                let pts: Vec<f64> = satin_rails(&s)
                    .into_iter()
                    .flat_map(|r| {
                        let r = r.unwrap();
                        r.a.into_iter().chain(r.b).map(|q| q.dist(c)).collect::<Vec<_>>()
                    })
                    .collect();
                let in_ink = |d: f64| (30.0 - 0.5..=60.0 + 0.5).contains(&d);
                assert_eq!(pts.iter().all(|&d| in_ink(d)), inside, "pos {pos}: {pts:?}");
            }
        }
    }

    #[test]
    fn travel_to_a_satin_goes_under_the_satin_itself() {
        // A T in two 1.6 mm satin strokes. Stem first: where it ends, at
        // the top, is under the bar to come, and so is the way along to
        // where the bar begins. One run, no cut.
        let stem = stroke(&[(50.0, 8.0), (50.0, 140.0)], 16.0, Kind::Satin);
        let bar = stroke(&[(0.0, 8.0), (100.0, 8.0)], 16.0, Kind::Satin);
        let d = plan("t", &[stem.clone(), bar.clone()], &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
        assert!(d.bridges.is_empty());
        // The stitches between the two are inside the bar, off its ends.
        let run = &d.blocks[0].runs[0];
        let between = &run.pts[d.per_shape[0]..run.pts.len() - d.per_shape[1]];
        assert!(!between.is_empty());
        assert!(
            between
                .iter()
                .all(|q| q.y > 0.0 && q.y < 16.0 && q.x > 0.0 && q.x < 100.0),
            "{between:?}"
        );
        // Bar first: it's sewn, so the way from its end to the stem would
        // lie on top of it. That's a cut.
        let d = plan("t", &[bar.clone(), stem.clone()], &PlanOptions::default());
        assert_eq!(d.trim_count(), 1);
        // A stroke that begins a short hop from where the last one ended
        // (a corner of its column), the hop over what it will cover.
        let bowl = stroke(
            &[(50.0, 16.0), (90.0, 16.0), (90.0, 70.0)],
            16.0,
            Kind::Satin,
        );
        let d = plan("p", &[stem.clone(), bowl], &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
        // Nothing of the kind when routing is off.
        let off = PlanOptions {
            travel_route: 0.0,
            ..PlanOptions::default()
        };
        assert_eq!(plan("t", &[stem, bar], &off).trim_count(), 1);
    }

    #[test]
    fn a_fills_sections_are_sewn_so_the_thread_stays_off_finished_rows() {
        // A body with a tower at each end of its top: three sections (the
        // towers, and the body under both). Nearest first, it's a tower,
        // the body under it, and then the other tower, reached round the
        // edge of the body already sewn: running stitch on top of the
        // fill. Sewn tower, tower, body, the way between the towers is
        // along the top of the body, under rows still to come.
        let castle = fill(vec![
            P::new(0.0, 0.0),
            P::new(60.0, 0.0),
            P::new(60.0, 60.0),
            P::new(180.0, 60.0),
            P::new(180.0, 0.0),
            P::new(240.0, 0.0),
            P::new(240.0, 260.0),
            P::new(0.0, 260.0),
        ]);
        let d = plan(
            "c",
            &[shape(castle.clone(), Kind::Fill, [0, 0, 0])],
            &PlanOptions::default(),
        );
        assert_eq!(d.trim_count(), 0);
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        // Rows are the stitches that run level; the rest, when longer
        // than a turn between rows, are the thread getting somewhere.
        let mut rows: Vec<(P, P)> = Vec::new();
        let mut over = 0;
        for w in pts.windows(2) {
            if (w[0].y - w[1].y).abs() < 1e-6 {
                rows.push((w[0], w[1]));
            } else if w[0].dist(w[1]) > 8.0 {
                over += crossings(w, &rows);
            }
        }
        assert!(rows.len() > 500);
        assert!(over <= FEW_ROWS, "travel crosses {over} rows already sewn");
        // All three parts are filled.
        for (x, y) in [(30.0, 20.0), (210.0, 20.0), (120.0, 200.0)] {
            assert!(
                rows.iter()
                    .any(|(a, b)| (a.y - y).abs() < 3.0 && a.x.min(b.x) <= x && x <= a.x.max(b.x)),
                "nothing sewn at {x}, {y}"
            );
        }
        // And the check that reads the stitches back agrees: no travel
        // over finished stitching.
        assert_eq!(crate::checks::exposed_travel(&d), []);

        // Made to begin at the top of the left tower (a start point), it's
        // sewn nearest first: tower, body, and the other tower with the
        // body in the way. Out of sight there's no way to it, so the
        // thread is cut...
        let mut from_tower = shape(castle.clone(), Kind::Fill, [0, 0, 0]);
        from_tower.params.start = Some(0.0);
        let cut = plan(
            "c",
            std::slice::from_ref(&from_tower),
            &PlanOptions::default(),
        );
        assert_eq!(cut.trim_count(), 1);
        assert_eq!(crate::checks::exposed_travel(&cut), []);
        // ...unless the document says to sew over the fill instead: no
        // cut, and running stitch up the edge of the body, which the
        // check finds.
        let over = PlanOptions {
            over_sewn: true,
            ..PlanOptions::default()
        };
        let sewn = plan("c", &[from_tower], &over);
        assert_eq!(sewn.trim_count(), 0);
        let shows = crate::checks::exposed_travel(&sewn);
        assert_eq!(shows.len(), 1, "{shows:?}");
        assert!(shows[0].mm > 10.0 && shows[0].rows > 40, "{shows:?}");
        // Either way the sections are sewn in the order that needs least
        // of it: with no start point, sewing over changes nothing.
        let free = plan("c", &[shape(castle, Kind::Fill, [0, 0, 0])], &over);
        assert_eq!(free.trim_count(), 0);
        assert_eq!(crate::checks::exposed_travel(&free), []);
    }

    #[test]
    fn travel_between_a_satins_columns_keeps_off_the_ones_already_sewn() {
        // One satin object in two bars, and a patch sewn later over their
        // right ends. The first bar is sewn from the left and back to it
        // (underlay out, satin back); the hidden way from there to the
        // second bar used to be along the first again (taken for cover,
        // though it was sewn by then), under the patch and back along the
        // second: a line of running stitch down the middle of the
        // finished satin. Now it's a cut.
        let bar = |y: f64| {
            vec![
                P::new(0.0, y),
                P::new(120.0, y),
                P::new(120.0, y + 30.0),
                P::new(0.0, y + 30.0),
            ]
        };
        let bars = shape(
            Geometry::Fill {
                rings: vec![bar(0.0), bar(100.0)],
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let patch = shape(
            fill(vec![
                P::new(80.0, -30.0),
                P::new(140.0, -30.0),
                P::new(140.0, 160.0),
                P::new(80.0, 160.0),
            ]),
            Kind::Fill,
            [0, 0, 0],
        );
        let d = plan("b", &[bars, patch], &PlanOptions::default());
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        // The bars' stitches, in order, up to the first in the second bar.
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .take(d.per_shape[0])
            .collect();
        let first_bar: Vec<P> = pts.iter().copied().take_while(|q| q.y < 60.0).collect();
        assert!(
            first_bar.len() > 40 && first_bar.len() < pts.len(),
            "{} of {}",
            first_bar.len(),
            pts.len()
        );
        // Its zigzag reaches the rails (15 from the middle); once that's
        // begun, nothing more runs down its middle.
        let zigzag = first_bar
            .iter()
            .position(|q| (q.y - 15.0).abs() > 10.0)
            .unwrap();
        let down_the_middle: Vec<&P> = first_bar[zigzag..]
            .iter()
            .filter(|q| (q.y - 15.0).abs() < 5.0 && q.x > 10.0 && q.x < 110.0)
            .collect();
        assert!(down_the_middle.is_empty(), "{down_the_middle:?}");
        // The second bar is all there too.
        assert!(pts.iter().filter(|q| q.y > 125.0).count() > 15);
    }

    #[test]
    fn a_line_is_sewn_toward_the_object_that_comes_next() {
        // A run from left to right, then one that begins by its left end:
        // sewn right to left, the two join; as drawn, they'd be cut apart.
        let first = stroke(&[(0.0, 0.0), (200.0, 0.0)], 3.0, Kind::Run);
        let second = stroke(&[(0.0, 6.0), (0.0, 120.0)], 3.0, Kind::Run);
        let d = plan(
            "l",
            &[first.clone(), second.clone()],
            &PlanOptions::default(),
        );
        assert_eq!(d.trim_count(), 0);
        let run = along(&d.blocks[0].runs[0]);
        assert_eq!(
            (run[0], *run.last().unwrap()),
            (P::new(200.0, 0.0), P::new(0.0, 120.0))
        );
        // With nothing after it, or a cut asked for, it's sewn as drawn.
        let d = plan("l", std::slice::from_ref(&first), &PlanOptions::default());
        assert_eq!(along(&d.blocks[0].runs[0])[0], P::new(0.0, 0.0));
        let mut cut = first.clone();
        cut.params.trim = Some(true);
        let d = plan("l", &[cut, second.clone()], &PlanOptions::default());
        assert_eq!(along(&d.blocks[0].runs[0])[0], P::new(0.0, 0.0));
        assert_eq!(d.trim_count(), 1);
        // Nor is it turned round when the next object is out of reach of
        // both ends, or in another thread.
        let far = stroke(&[(100.0, 60.0), (100.0, 120.0)], 3.0, Kind::Run);
        let d = plan("l", &[first.clone(), far], &PlanOptions::default());
        assert_eq!(along(&d.blocks[0].runs[0])[0], P::new(0.0, 0.0));
        let mut red = second;
        red.color = [255, 0, 0];
        let d = plan("l", &[first, red], &PlanOptions::default());
        assert_eq!(along(&d.blocks[0].runs[0])[0], P::new(0.0, 0.0));
    }

    /// One path of many outlines, each sewn round its corners, in no
    /// useful order: they're gone round by what's near, as Auto's are.
    #[test]
    fn many_cornered_outlines_are_sewn_nearest_first() {
        let mut squares = Vec::new();
        for k in 0..36usize {
            let at = k * 23 % 36;
            squares.push(format!("M{} {}h8v8h-8z", 5 + at % 6 * 10, 5 + at / 6 * 10));
        }
        let trims = |corner: &str| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="k{corner}" d="{}" fill="none" stroke="#00c" stroke-width="1.6"/></svg>"##,
                squares.join("")
            );
            let d = crate::document::Document::from_svg(&svg, "k", None).unwrap().plan();
            d.blocks.iter().flat_map(|b| &b.runs).filter(|r| r.trim_before).count()
        };
        // (In the order drawn: 22, 35 and 35. Capped, each corner a column
        // of its own over two others, takes a few more than Auto's 10.)
        for (corner, most) in [("mitre", 10), ("hand", 3), ("cap", 18)] {
            let n = trims(&format!("_satin_corner={corner}"));
            assert!(n <= most, "{corner}: {n} trims");
        }
    }

    #[test]
    fn indexed_travel_matches_a_full_search_including_ties() {
        let mut ring: Polyline = (0..87)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 87.0;
                P::new(51.0 * a.cos(), 38.0 * a.sin())
            })
            .collect();
        ring.insert(16, ring[15]);
        ring.push(ring[0]);
        let mut square = sq(100.0, 0.0, 50.0);
        square.push(square[0]);
        let rings = TravelRings::new([ring.clone(), square, ring].map(TravelRing::new).into());
        assert_eq!(TravelRings::new(Vec::new()).pick(P::default()), None);
        let check = |p| {
            let expected = rings
                .rings
                .iter()
                .enumerate()
                .map(|(i, r)| (i, nearest_along(&r.points, p)))
                .min_by(|a, b| (a.1).0.total_cmp(&(b.1).0))
                .map(|(i, (_, along))| (i, along));
            assert_eq!(rings.pick(p), expected, "{p:?}");
        };
        for ring in &rings.rings {
            for &p in &ring.points {
                check(p);
            }
        }
        for x in -10..25 {
            for y in -10..10 {
                check(P::new(f64::from(x) * 7.5, f64::from(y) * 6.7));
            }
        }
    }

    #[test]
    fn travel_round_an_outline_begins_and_ends_beside_it() {
        // A 10 mm square: its travel ring is half a millimetre inside it.
        let rings = vec![sq(0.0, 0.0, 100.0)];
        let ring = TravelRings::inset(&rings, FillRule::NonZero);
        // From one edge round to another: along the ring.
        let way = route_along(&ring, P::new(0.0, 50.0), P::new(100.0, 50.0), 500.0).unwrap();
        assert!(
            way.iter()
                .all(|q| q.x >= 0.0 && q.x <= 100.0 && q.y >= 0.0 && q.y <= 100.0)
        );
        // From a point 3 mm outside it (another part of the shape, too
        // thin for a ring of its own): no way by this ring, which the
        // needle would have to cross open cloth to reach.
        assert!(route_along(&ring, P::new(-30.0, 50.0), P::new(100.0, 50.0), 500.0).is_none());
        assert!(route_along(&ring, P::new(0.0, 50.0), P::new(130.0, 50.0), 500.0).is_none());
    }

    #[test]
    fn travel_goes_through_a_neck_of_a_close_fill_but_not_an_open_one() {
        // Two blocks joined by a neck 0.6 mm wide: one outline, but the
        // walk round its inside (0.5 mm in) can't get through.
        let necked: Polyline = vec![
            P::new(0.0, 0.0),
            P::new(100.0, 0.0),
            P::new(100.0, 47.0),
            P::new(120.0, 47.0),
            P::new(120.0, 0.0),
            P::new(220.0, 0.0),
            P::new(220.0, 100.0),
            P::new(120.0, 100.0),
            P::new(120.0, 53.0),
            P::new(100.0, 53.0),
            P::new(100.0, 100.0),
            P::new(0.0, 100.0),
        ];
        let mut sh = shape(fill(necked.clone()), Kind::Fill, [0; 3]);
        sh.params.angle = Some(90.0);
        let d = plan("p", &[sh.clone()], &PlanOptions::default());
        assert_eq!(d.trim_count(), 0, "through the neck");
        // All of it inside the outline (a row's end may pull a little past).
        let grown = boolean::offset(&[necked], FillRule::NonZero, 6.0);
        for run in &d.blocks[0].runs {
            assert!(along(run).iter().all(|&p| crate::geom::point_inside(
                &grown,
                FillRule::NonZero,
                p
            )));
        }
        // Rows 2 mm apart hide nothing under them: cut instead.
        sh.params.spacing = Some(2.0);
        let d = plan("p", &[sh], &PlanOptions::default());
        assert!(d.trim_count() > 0);
    }

    #[test]
    fn connect_bridges_the_parts_of_one_object_and_says_where() {
        let s = two_squares(30.0);
        let d = plan("p", std::slice::from_ref(&s), &PlanOptions::default());
        assert_eq!(d.trim_count(), 1);
        assert!(d.bridges.is_empty());
        let opt = PlanOptions {
            connect: 300.0,
            ..PlanOptions::default()
        };
        let d = plan("p", &[s], &opt);
        assert_eq!(d.trim_count(), 0, "sewn across the gap");
        assert_eq!(d.bridges.len(), 1);
        let (a, b) = d.bridges[0];
        assert!(a.dist(b) <= 300.0);
        assert!(a.x.min(b.x) < 105.0 && a.x.max(b.x) > 125.0, "{a:?} {b:?}");
        // Further apart than that: still cut.
        let d = plan("p", &[two_squares(500.0)], &opt);
        assert_eq!(d.trim_count(), 1);
        assert!(d.bridges.is_empty());
        // Centered, the bridges move with the stitches.
        let mut d = plan("p", &[two_squares(30.0)], &opt);
        let before = (d.bridges[0].0, d.blocks[0].runs[0].pts[0]);
        d.center();
        let after = (d.bridges[0].0, d.blocks[0].runs[0].pts[0]);
        assert!((before.0 - after.0).dist(before.1 - after.1) < 1e-9);
    }

    #[test]
    fn travel_follows_the_inside_of_a_fill_instead_of_cutting() {
        // A C shape: the two arms' rows can't be joined by a straight line
        // inside it, but a walk round the inside of the outline joins them.
        let c: Polyline = vec![
            P::new(0.0, 0.0),
            P::new(300.0, 0.0),
            P::new(300.0, 60.0),
            P::new(60.0, 60.0),
            P::new(60.0, 240.0),
            P::new(300.0, 240.0),
            P::new(300.0, 300.0),
            P::new(0.0, 300.0),
        ];
        let mut sh = shape(fill(c.clone()), Kind::Fill, [0; 3]);
        sh.params.angle = Some(90.0);
        let routed = plan(
            "c",
            &[sh.clone()],
            &PlanOptions {
                travel_route: 1000.0,
                ..PlanOptions::default()
            },
        );
        let cut = plan(
            "c",
            &[sh],
            &PlanOptions {
                travel_route: 0.0,
                ..PlanOptions::default()
            },
        );
        assert!(cut.trim_count() > 0, "the arms need a cut without routing");
        assert_eq!(routed.trim_count(), 0, "routed round the inside instead");
        // Every travel stitch stays inside the shape.
        for r in routed.blocks.iter().flat_map(|b| &b.runs) {
            for w in r.pts.windows(2) {
                assert!(
                    crate::geom::segment_inside(
                        std::slice::from_ref(&c),
                        FillRule::NonZero,
                        w[0],
                        w[1],
                        5.0
                    ) || w[0].dist(w[1]) < 1.0,
                    "{:?} -> {:?} leaves the shape",
                    w[0],
                    w[1]
                );
            }
        }
        let route = route_inside(
            std::slice::from_ref(&c),
            FillRule::NonZero,
            P::new(290.0, 30.0),
            P::new(290.0, 270.0),
            1000.0,
        )
        .unwrap();
        assert!(route.len() > 10, "stitched every 3 mm: {}", route.len());
        assert_eq!(*route.last().unwrap(), P::new(290.0, 270.0));
    }

    #[test]
    fn manual_stitches_are_kept_exactly() {
        let pts = vec![
            P::new(0.0, 0.0),
            P::new(17.0, 3.0),
            P::new(5.0, 40.0),
            P::new(60.0, 41.0),
        ];
        let mut s = shape(
            Geometry::Stroke {
                lines: vec![(pts.clone(), false)],
                width: 4.0,
            },
            Kind::Manual,
            [0, 0, 0],
        );
        s.part = Part::Stroke;
        let d = plan("t", &[s], &PlanOptions::default());
        assert_eq!(d.blocks[0].runs[0].pts, pts);
    }

    #[test]
    fn wide_satin_is_auto_split() {
        let line = vec![P::new(0.0, 0.0), P::new(300.0, 0.0)];
        let mut s = shape(
            Geometry::Stroke {
                lines: vec![(line, false)],
                width: 90.0,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        s.part = Part::Stroke;
        s.params.underlay = Some(false);
        let longest = |d: &Design| {
            d.blocks[0]
                .runs
                .iter()
                .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
                .fold(0.0, f64::max)
        };
        let split = plan("t", std::slice::from_ref(&s), &PlanOptions::default());
        assert!(longest(&split) <= 75.0, "{}", longest(&split));
        // However its splits are varied, none is longer; and with none
        // asked for, it's sewn as before.
        s.params.split_random = Some(80.0);
        let varied = plan("t", std::slice::from_ref(&s), &PlanOptions::default());
        assert!(longest(&varied) <= 75.0, "{}", longest(&varied));
        assert_ne!(varied.blocks[0].runs.last().unwrap().pts, split.blocks[0].runs.last().unwrap().pts);
        s.params.split = Some(0.0);
        let whole = plan("t", &[s], &PlanOptions::default());
        assert!(longest(&whole) > 85.0);
    }

    #[test]
    fn dense_fill_keeps_every_row_start() {
        // 10 mm square, 0.25 mm rows: every row reaches both sides.
        let s = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0, 0, 0]);
        let d = plan("t", &[s], &PlanOptions::default());
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        // (Each row widened for pull, its ends that far past the edge.)
        let pull = mm(Params::default().fill_pull(&PlanOptions::default().fabric));
        // Every row reaches either side: to the edge itself, or (one that
        // turns from a row ended beside it, with rows closer together
        // than the shortest stitch) to within a shortest stitch of it.
        let mut rows: std::collections::BTreeMap<i64, (f64, f64)> = Default::default();
        for p in &pts {
            let r = rows.entry((p.y * 100.0).round() as i64).or_insert((f64::MAX, f64::MIN));
            *r = (r.0.min(p.x), r.1.max(p.x));
        }
        let near = PlanOptions::default().min_stitch;
        let reach = rows
            .values()
            .filter(|(lo, hi)| *lo <= -pull + near && *hi >= 100.0 + pull - near)
            .count();
        assert_eq!(reach, 40, "40 rows, from side to side: {rows:?}");
        let edge_hits = pts
            .iter()
            .filter(|p| (p.x + pull).abs() < 1e-6 || (p.x - 100.0 - pull).abs() < 1e-6)
            .count();
        assert!(edge_hits >= 40, "every row's end on the edge: {edge_hits}");
        assert_eq!(d.per_shape, vec![pts.len()]);
    }

    #[test]
    fn overlap_removal_skips_fill_under_later_objects() {
        let base = shape(fill(sq(0.0, 0.0, 200.0)), Kind::Fill, [0, 0, 80]);
        let top = shape(fill(sq(50.0, 50.0, 100.0)), Kind::Fill, [255, 200, 0]);
        let mut opt = PlanOptions::default();
        let with = plan("t", &[base.clone(), top.clone()], &opt);
        opt.remove_overlaps = false;
        let without = plan("t", &[base, top], &opt);
        let hidden = |d: &Design| {
            d.blocks[0]
                .runs
                .iter()
                .flat_map(|r| &r.pts)
                .filter(|p| p.x > 60.0 && p.x < 140.0 && p.y > 60.0 && p.y < 140.0)
                .count()
        };
        assert!(hidden(&without) > 30, "{}", hidden(&without));
        assert_eq!(
            hidden(&with),
            0,
            "no base stitches deep under the top object"
        );
        // ...but the base still reaches 0.5 mm under its edge (and its
        // rows a pull's width more), so no gap shows.
        let pull = mm(Params::default().fill_pull(&PlanOptions::default().fabric));
        let near_edge = with.blocks[0]
            .runs
            .iter()
            .flat_map(|r| &r.pts)
            .any(|p| p.x > 52.0 && p.x < 56.0 + pull && p.y > 80.0 && p.y < 120.0);
        assert!(near_edge);
    }

    #[test]
    fn overlap_removal_keeps_small_islands_nothing_covers() {
        // A field with a letter-like hole and a 1 mm counter in it (as a
        // traced 'o', scaled down), and beside it a small piece of the same
        // shape that another is sewn over but for a sliver: the sliver,
        // too small to sew, goes; the counter, which nothing covers, is
        // sewn.
        let base = shape(
            Geometry::Fill {
                rings: vec![
                    sq(0.0, 0.0, 200.0),
                    sq(60.0, 60.0, 80.0),
                    sq(95.0, 95.0, 10.0),
                    rect(250.0, 0.0, 30.0, 15.0),
                ],
                rule: FillRule::EvenOdd,
            },
            Kind::Fill,
            [0, 0, 0],
        );
        let top = shape(fill(rect(245.0, -10.0, 31.0, 35.0)), Kind::Fill, [255, 200, 0]);
        let sewn_in = |d: &Design, lo: P, hi: P| {
            d.blocks[0]
                .runs
                .iter()
                .flat_map(|r| r.pts.windows(2))
                .filter(|w| {
                    let m = w[0].lerp(w[1], 0.5);
                    m.x > lo.x && m.x < hi.x && m.y > lo.y && m.y < hi.y
                })
                .count()
        };
        let d = plan("t", &[base, top], &PlanOptions::default());
        assert!(
            sewn_in(&d, P::new(96.0, 96.0), P::new(104.0, 104.0)) > 0,
            "the counter is sewn"
        );
        assert_eq!(
            sewn_in(&d, P::new(272.0, 1.0), P::new(279.0, 14.0)),
            0,
            "the sliver isn't"
        );
    }

    /// Two clusters of small same-thread pieces 20 mm apart, listed
    /// alternately (as a tracer lists them): three 3 mm runs 1.5 mm apart
    /// and a small fill in each.
    fn two_clusters() -> Vec<Shape> {
        let piece = |cluster: f64, k: usize| -> Shape {
            if k == 3 {
                return shape(fill(sq(cluster + 50.0, 0.0, 30.0)), Kind::Fill, [0, 0, 0]);
            }
            let x = cluster + 15.0 * k as f64;
            stroke(&[(x, 0.0), (x, 30.0)], 1.0, Kind::Run)
        };
        (0..4)
            .flat_map(|k| [piece(0.0, k), piece(200.0, k)])
            .collect()
    }

    #[test]
    fn small_pieces_of_one_thread_sew_cluster_by_cluster() {
        let shapes = two_clusters();
        let opt = PlanOptions {
            connect: 30.0,
            ..PlanOptions::default()
        };
        let listed = PlanOptions {
            short_travel: false,
            ..opt.clone()
        };
        let before = plan("t", &shapes, &listed);
        let after = plan("t", &shapes, &opt);
        assert_eq!(before.sew_order, (0..8).collect::<Vec<_>>());
        assert!(before.trim_count() >= 6, "{} trims", before.trim_count());
        assert_eq!(after.sew_order, vec![0, 2, 4, 6, 1, 3, 5, 7]);
        assert_eq!(after.trim_count(), 1, "one jump between the clusters");
    }

    #[test]
    fn same_thread_objects_over_one_another_keep_their_order() {
        // Each cluster's pieces overlap: fills stacked a little apart, the
        // second cluster 20 mm away. Every overlapping pair keeps its
        // order; only which cluster comes when changes.
        let shapes: Vec<Shape> = (0..3)
            .flat_map(|k| {
                let o = 10.0 * k as f64;
                [0.0, 200.0].map(|x| shape(fill(sq(x + o, o, 40.0)), Kind::Fill, [0, 0, 0]))
            })
            .collect();
        let d = plan("t", &shapes, &PlanOptions::default());
        assert_eq!(d.sew_order, vec![0, 2, 4, 1, 3, 5]);
        let pos = |i: usize| d.sew_order.iter().position(|&x| x == i).unwrap();
        assert!(pos(0) < pos(2) && pos(2) < pos(4), "{:?}", d.sew_order);
        assert!(pos(1) < pos(3) && pos(3) < pos(5), "{:?}", d.sew_order);
        // All over one another: as listed, stitch for stitch.
        let stack: Vec<Shape> = (0..4)
            .map(|k| shape(fill(sq(10.0 * k as f64, 0.0, 40.0)), Kind::Fill, [0, 0, 0]))
            .collect();
        let off = PlanOptions {
            short_travel: false,
            ..PlanOptions::default()
        };
        let a = plan("t", &stack, &PlanOptions::default());
        assert_eq!(a.sew_order, vec![0, 1, 2, 3]);
        assert!(same_stitches(&a, &plan("t", &stack, &off)));
    }

    #[test]
    fn an_object_that_cuts_or_stops_after_it_stays_where_it_is() {
        let mut shapes = two_clusters();
        shapes[3].params.trim = Some(true);
        let d = plan("t", &shapes, &PlanOptions::default());
        assert_eq!(d.sew_order[3], 3, "{:?}", d.sew_order);
        // Each side of it is a stretch of its own, shortened.
        assert_eq!(&d.sew_order[..3], &[0, 2, 1]);
        assert_eq!(&d.sew_order[4..], &[4, 6, 5, 7]);
    }

    #[test]
    fn hat_order_sews_center_then_out_and_keeps_layering() {
        let left = shape(fill(sq(-300.0, 0.0, 50.0)), Kind::Fill, [1, 1, 1]);
        let center = shape(fill(sq(-25.0, 0.0, 50.0)), Kind::Fill, [1, 1, 1]);
        let under = shape(fill(sq(200.0, 0.0, 80.0)), Kind::Fill, [2, 2, 2]);
        let over = shape(fill(sq(220.0, 20.0, 40.0)), Kind::Fill, [1, 1, 1]);
        let opt = PlanOptions {
            hat_order: true,
            ..PlanOptions::default()
        };
        let d = plan("t", &[left, center, under, over], &opt);
        let pos = |i: usize| d.sew_order.iter().position(|&x| x == i).unwrap();
        assert_eq!(d.sew_order[0], 1, "center first");
        assert!(pos(2) < pos(3), "the object underneath still sews first");
    }

    /// An axis-aligned box: x0, y0, x1, y1.
    type Box4 = (f64, f64, f64, f64);

    /// The outline of the stems and arms given (each a box), joined into
    /// one shape.
    fn boxes(parts: &[Box4]) -> Geometry {
        let rings: Vec<(Vec<Polyline>, FillRule)> = parts
            .iter()
            .map(|&(x0, y0, x1, y1)| {
                (
                    vec![vec![
                        P::new(x0, y0),
                        P::new(x1, y0),
                        P::new(x1, y1),
                        P::new(x0, y1),
                    ]],
                    FillRule::NonZero,
                )
            })
            .collect();
        Geometry::Fill {
            rings: boolean::union(&rings),
            rule: FillRule::NonZero,
        }
    }

    /// A geometric e: a ring 35 thick, a bar 20 deep across it whose
    /// lower edge runs out to the right, the ring cut off level below it.
    fn round_e() -> Shape {
        let arc = |r: f64, from: f64, to: f64| -> Vec<P> {
            let n = ((to - from).abs() / 0.08).ceil() as usize;
            (0..=n)
                .map(|k| {
                    let t = from + (to - from) * k as f64 / n as f64;
                    P::new(r * t.cos(), r * t.sin())
                })
                .collect()
        };
        // (y down: angles run clockwise on the page from 3 o'clock.)
        let (out, inn) = (70.0f64, 35.0f64);
        let at = |r: f64, y: f64| (y / r).asin();
        let tau = std::f64::consts::TAU;
        // From the terminal round under, up the left and over to the arm's
        // foot…
        let mut outer: Vec<P> = arc(out, at(out, 24.0), at(out, 12.0) + tau);
        // …in along the bar's lower edge, round the inside under the bar,
        // and out along the cut.
        let mut inside = arc(inn, at(inn, 24.0), std::f64::consts::PI - at(inn, 12.0));
        inside.reverse();
        outer.extend(inside);
        // The counter over the bar.
        let counter = arc(inn, std::f64::consts::PI + at(inn, 8.0), tau - at(inn, 8.0));
        shape(
            Geometry::Fill {
                rings: vec![outer, counter],
                rule: FillRule::EvenOdd,
            },
            Kind::Satin,
            [0, 0, 0],
        )
    }

    #[test]
    fn a_shape_that_touches_itself_at_a_point_is_the_shapes_either_side() {
        // Two bars that meet corner to corner, drawn as one outline that
        // goes through the corner twice (as the arm and leg of a k meet
        // its stem in some faces): two shapes, touching.
        let ring = vec![
            P::new(0.0, 0.0),
            P::new(100.0, 0.0),
            P::new(100.0, 20.0),
            P::new(200.0, 20.0),
            P::new(200.0, 40.0),
            P::new(100.0, 40.0),
            P::new(100.0, 20.0),
            P::new(0.0, 20.0),
        ];
        let (rings, at) = unpinched(std::slice::from_ref(&ring)).expect("it touches itself");
        assert_eq!(rings.len(), 2);
        assert_eq!(at, vec![P::new(100.0, 20.0)]);
        assert!(rings.iter().all(|r| r.len() == 4));
        assert!(
            (rings
                .iter()
                .map(|r| boolean::ring_area(r).abs())
                .sum::<f64>()
                - 4000.0)
                .abs()
                < 1e-6
        );
        // (Not a ring that doesn't, or one with a point doubled.)
        assert!(unpinched(&[ring[..4].to_vec()]).is_none());
        let doubled = vec![ring[0], ring[1], ring[1], ring[2], ring[7]];
        assert!(unpinched(&[doubled]).is_none());
        // A column each, and wherever it's put: no cut across a neck of
        // no width, placed by the last bit of where the letter lies.
        for by in [P::new(0.0, 0.0), P::new(0.37, 913.11), P::new(-77.7, 3.3)] {
            let bars = shape(
                Geometry::Fill {
                    rings: vec![ring.iter().map(|p| *p + by).collect()],
                    rule: FillRule::EvenOdd,
                },
                Kind::Satin,
                [0, 0, 0],
            );
            let columns = satin_rails(&bars);
            assert_eq!(columns.len(), 2, "moved {by:?}");
            assert!(columns.iter().all(|c| c.is_ok()));
        }
    }

    #[test]
    fn a_column_can_leave_the_thread_back_along_its_last_stitch() {
        // A column's last stitches across its end: from (0, 90) to
        // (20, 100), then over to (0, 100).
        let pts = vec![P::new(0.0, 90.0), P::new(20.0, 100.0), P::new(0.0, 100.0)];
        // Back where that stitch began, or halfway: the middle of the end.
        assert_eq!(
            end_stitch(&pts, 4.0),
            vec![P::new(20.0, 100.0), P::new(10.0, 100.0)]
        );
        // Not by a stitch shorter than the shortest to be sewn, nor with no
        // stitch across to go back along.
        assert_eq!(end_stitch(&pts, 15.0), vec![P::new(20.0, 100.0)]);
        assert!(end_stitch(&pts, 25.0).is_empty());
        assert!(end_stitch(&pts[..2].to_vec(), 4.0).is_empty());
        // Ending with the needle down twice in the last place, the same.
        let mut twice = pts.clone();
        twice.push(P::new(0.0, 100.0));
        assert_eq!(end_stitch(&twice, 4.0), end_stitch(&pts, 4.0));
    }

    /// A T: a bar, and a stem that ends against the middle of it. `count`
    /// of them in a row, well apart: what each column covers, and the ways
    /// to sew each.
    fn word_of_ts(count: usize) -> (Vec<Vec<Polyline>>, Vec<ColumnWay>) {
        let (mut outlines, mut ends) = (Vec::new(), Vec::new());
        for k in 0..count {
            let x = k as f64 * 160.0;
            let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
                vec![vec![
                    P::new(x0, y0),
                    P::new(x1, y0),
                    P::new(x1, y1),
                    P::new(x0, y1),
                ]]
            };
            let bar = (P::new(x, 5.0), P::new(x + 60.0, 5.0));
            let stem = (P::new(x + 30.0, 80.0), P::new(x + 30.0, 10.0));
            outlines.push(rect(x, 0.0, x + 60.0, 10.0));
            outlines.push(rect(x + 25.0, 10.0, x + 35.0, 80.0));
            for (piece, (a, b)) in [(2 * k, bar), (2 * k + 1, stem)] {
                for (turned, start, end) in [(false, a, b), (true, b, a)] {
                    ends.push(ColumnWay {
                        piece,
                        turned,
                        start,
                        end,
                    });
                }
            }
        }
        (outlines, ends)
    }

    #[test]
    fn a_words_letters_are_ordered_as_each_would_be_alone() {
        let word = word_of_ts;
        let cuts = |count: usize| {
            let (outlines, ends) = word(count);
            let outlines: Vec<&Vec<Polyline>> = outlines.iter().collect();
            let found = fewest_cuts(
                &outlines,
                &ends,
                None,
                None,
                10.0,
                false,
                &HashMap::new(),
                usize::MAX,
                None,
                None,
            )
            .expect("an order");
            // Every column once, and each letter's two together.
            let pieces: Vec<usize> = found.order.iter().map(|&w| ends[w].piece).collect();
            let mut sorted = pieces.clone();
            sorted.sort();
            assert_eq!(sorted, (0..2 * count).collect::<Vec<_>>());
            assert!(pieces.chunks(2).all(|c| c[0] / 2 == c[1] / 2), "{pieces:?}");
            found.cuts
        };
        // One T takes no cut: its stem up to the bar, then the bar.
        assert_eq!(cuts(1), 0);
        // A word of them takes one between each two, and no more: thirty
        // (sixty columns, searched all at once), and forty (eighty: more
        // than are searched at once, so a letter at a time).
        assert_eq!(cuts(30), 29);
        assert_eq!(cuts(40), 39);
    }

    /// The order of a letter's columns kept from one search (see
    /// [`Kept`]) is the order a search finds: whatever was searched
    /// before, with the thread coming from elsewhere, the next object
    /// reached from other places, or steps found cut since. And kept, a
    /// letter isn't searched again.
    #[test]
    fn a_letters_order_kept_is_the_order_a_search_finds() {
        let same = |a: &Option<ColumnOrder>, b: &Option<ColumnOrder>| match (a, b) {
            (Some(a), Some(b)) => {
                (a.cuts, a.searched, &a.order, &a.first) == (b.cuts, b.searched, &b.order, &b.first)
            }
            (None, None) => true,
            _ => false,
        };
        // Three Ts (searched all at once), and forty (a letter at a time).
        for count in [3, 40] {
            let (outlines, ends) = word_of_ts(count);
            let outlines: Vec<&Vec<Polyline>> = outlines.iter().collect();
            let kept = Kept::default();
            // The next object reached from the left end of the last bar,
            // from its right end, or from nowhere.
            let last = (count - 1) as f64 * 160.0;
            let left = |p: P| p.x < last + 10.0 && p.y < 10.0;
            let right = |p: P| p.x > last + 50.0;
            let nowhere = |_: P| false;
            let nexts: [Option<&dyn Fn(P) -> bool>; 4] =
                [None, Some(&left), Some(&right), Some(&nowhere)];
            let froms = [None, Some(P::new(-20.0, 5.0)), Some(P::new(30.0, 120.0))];
            let mut known: HashMap<Step, bool> = HashMap::new();
            for round in 0..3 {
                for from in froms {
                    for next in nexts {
                        let search = |kept: Option<&Kept>| {
                            fewest_cuts(
                                &outlines,
                                &ends,
                                from,
                                next,
                                10.0,
                                false,
                                &known,
                                usize::MAX,
                                kept,
                                None,
                            )
                        };
                        let fresh = search(None);
                        assert!(fresh.is_some());
                        let what = format!("{count} Ts, round {round}, from {from:?}");
                        assert!(same(&search(Some(&kept)), &fresh), "{what}");
                        let had: Vec<Arc<KeptLetter>> =
                            kept.letters.borrow().values().cloned().collect();
                        assert!(!had.is_empty());
                        assert!(same(&search(Some(&kept)), &fresh), "{what}, again");
                        assert!(
                            kept.letters
                                .borrow()
                                .values()
                                .all(|l| had.iter().any(|h| Arc::ptr_eq(h, l))),
                            "{what}: searched again"
                        );
                    }
                }
                // Tried out, the second step of an order is cut after all
                // (told to a search of them all at once): another order, or
                // another count, with or without what's kept.
                if count == 3 && round == 0 {
                    let search = |known: &HashMap<Step, bool>| {
                        fewest_cuts(
                            &outlines,
                            &ends,
                            froms[1],
                            None,
                            10.0,
                            false,
                            known,
                            usize::MAX,
                            None,
                            None,
                        )
                    };
                    let before = search(&known);
                    let order = &before.as_ref().unwrap().order;
                    let sewn = 1u64 << ends[order[0]].piece;
                    known.insert((sewn, order[0], order[1]), true);
                    assert!(!same(&search(&known), &before));
                }
            }
        }
    }

    #[test]
    fn only_the_nearest_unsewn_ground_gets_an_extra_hop() {
        // The thread can enter either 0 or 1. Each touches a different
        // destination, and 1 is joined to the last column in the mask.
        let mut here = [f64::INFINITY; 64];
        here[0] = 1.0;
        here[1] = 2.0;
        let reach = Reach::of(&here);
        let mut joined = [0; 64];
        joined[1] = 1 << 63;
        joined[63] = 1 << 1;
        let mut touch = joined;
        touch[0] = 1 << 2;
        touch[2] = 1 << 0;
        touch[63] |= 1 << 3;
        touch[3] = 1 << 63;
        let destinations = |sewn| hidden_destinations(&reach, sewn, &joined, &touch);
        assert_eq!(destinations(0), (1 << 63) | 0b0111);
        assert_eq!(destinations(1), (1 << 63) | 0b1010);
        assert_eq!(destinations(1 | (1 << 63)), 0b0010);
        assert_eq!(destinations(3), 0);
    }

    #[test]
    fn thread_gets_to_a_column_by_one_hop_not_hop_after_hop() {
        // Four serifs in a row, each within a hop of the next and none
        // joined to another; the first is sewn, and the thread is at the
        // second (3 units from it).
        let n = 4;
        let mut touch = vec![false; n * n];
        for (i, j) in [(0, 1), (1, 2), (2, 3)] {
            touch[i * n + j] = true;
            touch[j * n + i] = true;
        }
        let none = vec![false; n * n];
        let far = f64::INFINITY;
        let here = [0.0, 3.0, far, far];
        // To the second: it's on it. To the third: on to the second, and
        // a hop from that. To the fourth: two hops, which travel isn't
        // given.
        assert!(hidden_way(&here, 1, 1, &none, &touch));
        assert!(hidden_way(&here, 2, 1, &none, &touch));
        assert!(!hidden_way(&here, 3, 1, &none, &touch));
        // With the third and fourth one piece of ground (a stem and its
        // serif), the fourth is a hop from the second's ground.
        let mut joined = none.clone();
        joined[2 * n + 3] = true;
        joined[3 * n + 2] = true;
        assert!(hidden_way(&here, 3, 1, &joined, &touch));
        // Not through a column that's sewn: with the third done too, the
        // fourth is cut off.
        assert!(!hidden_way(&here, 3, 1 | 1 << 2, &joined, &touch));
        // And from nowhere near a column still to sew, there's no way.
        assert!(!hidden_way(&[0.0, far, far, far], 1, 1, &none, &touch));
    }

    #[test]
    fn a_hairline_is_wide_enough_to_travel_under() {
        // A hairline 0.2 mm wide, 18 mm long, on the slant: narrower than
        // the cells travel is routed over, so as it's drawn there's no way
        // along it.
        let line = [P::new(0.0, 0.0), P::new(150.0, 100.0)];
        let hair = satin::rails_from_centerline(&line, false, 2.0);
        let mut drawn = hair.a.clone();
        drawn.extend(hair.b.iter().rev());
        let mut bounds = Bounds::empty();
        drawn.iter().for_each(|&p| bounds.add(p));
        let bounds = Bounds {
            min: bounds.min - P::new(20.0, 20.0),
            max: bounds.max + P::new(20.0, 20.0),
        };
        let way = |ring: &Polyline| {
            Zone::new(&[(std::slice::from_ref(ring), FillRule::EvenOdd)], bounds)
                .and_then(|z| z.route(P::new(6.0, 4.0), P::new(144.0, 96.0), 500.0))
        };
        assert!(way(&drawn).is_none());
        // Taken as wide as travel needs, there is: down its middle, under
        // its stitches.
        let ground = thin_ground(&hair).expect("a hairline");
        let route = way(&ground).expect("a way along it");
        assert!(route.iter().all(|p| {
            let t = ((p.x * 150.0 + p.y * 100.0) / (150.0 * 150.0 + 100.0 * 100.0)).clamp(0.0, 1.0);
            p.dist(P::new(150.0 * t, 100.0 * t)) <= GROUND_WIDTH * 0.5 + 0.5
        }));
        // A column that's wide all along is its own ground; so is a ring.
        assert!(thin_ground(&satin::rails_from_centerline(&line, false, 30.0)).is_none());
    }

    #[test]
    fn columns_that_cross_cover_where_they_cross() {
        // A plus: two two-rail satins, one across the other, sewn as one
        // satin (grouped, the same settings). Where they cross is covered
        // (by both), not a hole between them: travel can hide there.
        let column = |a: Polyline, b: Polyline| {
            let mut s = shape(
                Geometry::Stroke {
                    lines: vec![(a, false), (b, false)],
                    width: 0.0,
                },
                Kind::Satin,
                [0, 0, 0],
            );
            s.groups = vec!["plus".into()];
            s.params.rails = Some((1, 2));
            s
        };
        let shapes = [
            column(
                vec![P::new(-20.0, -100.0), P::new(-20.0, 100.0)],
                vec![P::new(20.0, -100.0), P::new(20.0, 100.0)],
            ),
            column(
                vec![P::new(-100.0, -20.0), P::new(100.0, -20.0)],
                vec![P::new(-100.0, 20.0), P::new(100.0, 20.0)],
            ),
        ];
        let (_, plus) = joined_satin(&shapes, &[0, 1], 0, &PlanOptions::default()).expect("one satin");
        for cover in [coverage(&plus), Kept::default().coverage(&plus)] {
            let (rings, rule) = cover.expect("a satin covers");
            assert!(
                crate::geom::point_inside(&rings, rule, P::new(0.0, 0.0)),
                "where they cross"
            );
            assert!(
                crate::geom::point_inside(&rings, rule, P::new(0.0, 60.0)),
                "one alone"
            );
            assert!(
                !crate::geom::point_inside(&rings, rule, P::new(60.0, 60.0)),
                "neither"
            );
        }
    }

    #[test]
    fn overlap_lays_a_letters_strokes_over_each_other() {
        // An H: stems 3 mm wide, a bar 2 mm.
        let h = vec![vec![
            P::new(100.0, 100.0),
            P::new(130.0, 100.0),
            P::new(130.0, 190.0),
            P::new(270.0, 190.0),
            P::new(270.0, 100.0),
            P::new(300.0, 100.0),
            P::new(300.0, 300.0),
            P::new(270.0, 300.0),
            P::new(270.0, 210.0),
            P::new(130.0, 210.0),
            P::new(130.0, 300.0),
            P::new(100.0, 300.0),
        ]];
        let mut shape = shape(
            Geometry::Fill {
                rings: h,
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let outline = |r: &Rails| r.outline().remove(0);
        // How far into another column each column's ends reach.
        let overlap = |cols: &[Rails]| -> f64 {
            let mut most: f64 = 0.0;
            for (i, r) in cols.iter().enumerate() {
                for (j, other) in cols.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    let ring = outline(other);
                    for p in [r.a[0], r.b[0], *r.a.last().unwrap(), *r.b.last().unwrap()] {
                        if crate::geom::point_inside(
                            std::slice::from_ref(&ring),
                            FillRule::EvenOdd,
                            p,
                        ) {
                            most = most.max(dist_to_ring(&ring, p));
                        }
                    }
                }
            }
            most
        };
        let cut: Vec<Rails> = satin_rails(&shape)
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        assert!(overlap(&cut) < 0.1, "cut: the columns meet edge to edge");
        shape.params.overlap = Some(true);
        let laid: Vec<Rails> = satin_rails(&shape)
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        // (A square join has no bracket to fill: the bar ends just inside
        // each stem, as wide as it is, and its stitches lap on under.)
        assert!(
            overlap(&laid) > 0.1,
            "overlapping: the bar runs on into the stems"
        );
        assert!(
            overlap(&laid) < 5.0,
            "no wider into the join than the bar is"
        );
        // Either way it sews in one piece.
        let d = plan("t", &[shape], &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
    }

    #[test]
    fn a_letters_columns_dont_depend_on_which_copy_was_planned_first() {
        // An H, and the same H somewhere else and a hair larger: the same
        // outline to [`COLUMN_GRAIN`], so the same kept columns. They're the
        // same columns whichever is asked for first. (Found for each
        // outline as it came, they weren't: every cut of an H lies along an
        // edge, in or out by that hair, and the moved H had the columns of
        // whichever had been planned first in the program, by any plan.)
        let h: Polyline = [
            (100.0, 100.0),
            (130.0, 100.0),
            (130.0, 190.0),
            (280.0, 190.0),
            (280.0, 100.0),
            (310.0, 100.0),
            (310.0, 300.0),
            (280.0, 300.0),
            (280.0, 210.0),
            (130.0, 210.0),
            (130.0, 300.0),
            (100.0, 300.0),
        ]
        .iter()
        .map(|&(x, y)| P::new(x, y))
        .collect();
        // (As a drawing's units leave it: a few millionths of a unit
        // larger, far less than tells two outlines apart.)
        let by = P::new(-204.9999944, -199.9999944);
        let larger = 1.0000000556;
        let moved: Polyline = h.iter().map(|&p| (p + by) * larger).collect();
        let satin = |ring: &Polyline| {
            shape(
                Geometry::Fill {
                    rings: vec![ring.clone()],
                    rule: FillRule::NonZero,
                },
                Kind::Satin,
                [0, 0, 0],
            )
        };
        // (Its columns, as they'd be where the H itself is.)
        let columns = |ring: &Polyline, by: P| -> Vec<Rails> {
            satin_rails(&satin(ring))
                .into_iter()
                .map(|r| r.unwrap())
                .map(|mut r| {
                    r.a.iter_mut().chain(&mut r.b).for_each(|p| *p = *p - by);
                    r
                })
                .collect()
        };
        let forget = || {
            let how = Strokes::of(&satin(&h).params);
            forget_columns(std::slice::from_ref(&h), how);
            forget_columns(std::slice::from_ref(&moved), how);
        };
        let same = |a: &[Rails], b: &[Rails]| {
            let near = |a: &[P], b: &[P]| {
                a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.dist(*q) < 1e-3)
            };
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(r, s)| near(&r.a, &s.a) && near(&r.b, &s.b))
        };
        forget();
        let alone = columns(&moved, by);
        forget();
        let first = columns(&h, P::new(0.0, 0.0));
        let after = columns(&moved, by);
        assert!(
            same(&alone, &after),
            "the moved H's columns changed with what was planned before it"
        );
        assert!(same(&first, &after), "the same columns, moved");
        // And its own corners are its own, to the bit.
        let corners = |cols: &[Rails]| {
            cols.iter()
                .flat_map(|r| r.a.iter().chain(&r.b))
                .filter(|p| moved.iter().any(|c| *c == **p))
                .count()
        };
        let there: Vec<Rails> = satin_rails(&satin(&moved))
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        assert!(corners(&there) >= 8, "{} corners", corners(&there));
    }

    #[test]
    fn a_letter_has_the_same_columns_wherever_it_lies() {
        // Its columns are found for its shape, read from its own first
        // point: the same ones, moved, wherever it's put on the design
        // (and so found once for a line of text that's moved about).
        let e = round_e();
        let was: Vec<Rails> = satin_rails(&e).into_iter().map(|r| r.unwrap()).collect();
        for by in [P::new(1234.5678, -987.6543), P::new(-0.3, 77_777.7)] {
            let mut moved = e.clone();
            if let Geometry::Fill { rings, .. } = &mut moved.geometry {
                rings.iter_mut().flatten().for_each(|p| *p = *p + by);
            }
            let now: Vec<Rails> = satin_rails(&moved)
                .into_iter()
                .map(|r| r.unwrap())
                .collect();
            assert_eq!(was.len(), now.len());
            for (w, n) in was.iter().zip(&now) {
                assert_eq!((w.a.len(), w.b.len()), (n.a.len(), n.b.len()));
                assert_eq!(w.sync, n.sync);
                for (p, q) in w.a.iter().zip(&n.a).chain(w.b.iter().zip(&n.b)) {
                    assert!((*p + by).dist(*q) < 1e-6, "{p:?} + {by:?} is not {q:?}");
                }
            }
        }
        // A rail's point that's a point of the outline is that point, to
        // the bit.
        let Geometry::Fill { rings, .. } = &e.geometry else {
            unreachable!()
        };
        let near = |p: P| rings.iter().flatten().find(|q| q.dist(p) < 1e-6);
        let on: Vec<(P, &P)> = was
            .iter()
            .flat_map(|r| r.a.iter().chain(&r.b))
            .filter_map(|p| near(*p).map(|q| (*p, q)))
            .collect();
        assert!(on.len() > 4);
        assert!(on.iter().all(|(p, q)| p == *q));
    }

    #[test]
    fn the_bar_of_an_e_ends_square_and_its_bowl_on_its_cuts() {
        // The bar butts into the end of the bowl where the counter's curve
        // meets it at a slant: cut along that curve, the bar's end slants
        // and its stitches fan to meet it. And the bowl's foot is cut
        // level where the stroke is still climbing: its end is the cut,
        // not the sharp corner of it. (As cut into columns, corners
        // squared: the `cut` setting. By the chordal axis the bar and bowl
        // meet on a mitre instead.)
        let mut e = round_e();
        e.params.cut = Some(true);
        let columns: Vec<Rails> = satin_rails(&e).into_iter().map(|r| r.unwrap()).collect();
        assert_eq!(columns.len(), 2, "a bar and a bowl");
        let bar = columns
            .iter()
            .min_by(|x, y| {
                crate::geom::polyline_length(&x.a).total_cmp(&crate::geom::polyline_length(&y.a))
            })
            .unwrap();
        let bowl = columns.iter().find(|c| !std::ptr::eq(*c, bar)).unwrap();
        // Every stitch of the bar stands straight up.
        for (a, b) in satin::pairs(bar, 3.0) {
            assert!((a.x - b.x).abs() < 1.5, "a bar stitch leans: {a:?} {b:?}");
        }
        // The bowl's two ends lie level: along the bar's lower edge (y 12)
        // and along the cut across its foot (y 24), each a stroke wide.
        let ends = [
            (bowl.a[0], bowl.b[0]),
            (*bowl.a.last().unwrap(), *bowl.b.last().unwrap()),
        ];
        for y in [12.0, 24.0] {
            assert!(
                ends.iter().any(|(a, b)| {
                    (a.y - y).abs() < 1.0 && (b.y - y).abs() < 1.0 && a.dist(*b) > 25.0
                }),
                "no end along y {y}: {ends:?}"
            );
        }
    }

    /// How a letter's satin columns came out: what a change to how
    /// columns are found, ended or ordered must not make worse.
    /// How many degrees further a letter's worst column may lean than it
    /// did before [`letters_in_faces_of_your_own`] says it's worse.
    const LEAN_MORE: usize = 5;
    /// And how many more of its stitches may be skewed.
    const SKEWED_MORE: usize = 3;
    /// And how much more of it may be bare (hundredths of a square mm).
    const BARE_MORE: usize = 30;

    fn bar(a: (f64, f64), b: (f64, f64), across: f64, lean: f64) -> Rails {
        // A straight column from `a` to `b`, `across` wide, its stitches
        // leaning `lean` units along it (rail b's points moved on).
        let (a, b) = (P::new(a.0, a.1), P::new(b.0, b.1));
        let n = (b - a).norm().perp() * across;
        let along = (b - a).norm() * lean;
        Rails {
            a: vec![a, b],
            b: vec![a + n + along, b + n + along],
            closed: false,
            sync: Vec::new(),
        }
    }

    #[test]
    fn the_seam_measure_sees_a_stroke_sewn_in_pieces_whose_stitches_jump() {
        let outline = vec![vec![
            P::new(0.0, 0.0),
            P::new(200.0, 0.0),
            P::new(200.0, 30.0),
            P::new(0.0, 30.0),
        ]];
        // One bar in two pieces end to end, stitches square in both: no
        // seam (a column cut in two for the thread is sewn so).
        let square = [
            bar((0.0, 0.0), (100.0, 0.0), 30.0, 0.0),
            bar((100.0, 0.0), (200.0, 0.0), 30.0, 0.0),
        ];
        assert_eq!(seams(&outline, FillRule::NonZero, &square), 0);
        // The second piece's stitches leaning 40°: a seam where they meet.
        let lean = 30.0 * 40f64.to_radians().tan();
        let jumps = [
            bar((0.0, 0.0), (100.0, 0.0), 30.0, 0.0),
            bar((100.0, 0.0), (200.0, 0.0), 30.0, lean),
        ];
        assert!(seams(&outline, FillRule::NonZero, &jumps) > 0);
        // A bar meeting a stem across it (an L): a join, not a seam.
        let l = vec![vec![
            P::new(0.0, 0.0),
            P::new(30.0, 0.0),
            P::new(30.0, 170.0),
            P::new(200.0, 170.0),
            P::new(200.0, 200.0),
            P::new(0.0, 200.0),
        ]];
        let join = [
            bar((0.0, 0.0), (0.0, 200.0), -30.0, 0.0),
            bar((30.0, 170.0), (200.0, 170.0), 30.0, 0.0),
        ];
        assert_eq!(seams(&l, FillRule::NonZero, &join), 0);
    }

    #[test]
    fn the_layer_measure_counts_three_columns_over_each_other() {
        let two = [
            bar((0.0, 0.0), (100.0, 0.0), 30.0, 0.0),
            bar((50.0, -50.0), (50.0, 80.0), -30.0, 0.0),
        ];
        assert_eq!(layers(&two), 0, "two crossing is how a crossing is sewn");
        let three = [
            two[0].clone(),
            two[1].clone(),
            bar((0.0, 10.0), (100.0, 10.0), 10.0, 0.0),
        ];
        assert!(layers(&three) > 30);
    }

    #[test]
    fn overlapping_strokes_that_cross_are_two_layers_at_most() {
        // A t without its curl: a stem 3 mm wide, a bar 2 mm across it.
        let t = vec![vec![
            P::new(100.0, 0.0),
            P::new(130.0, 0.0),
            P::new(130.0, 60.0),
            P::new(180.0, 60.0),
            P::new(180.0, 80.0),
            P::new(130.0, 80.0),
            P::new(130.0, 250.0),
            P::new(100.0, 250.0),
            P::new(100.0, 80.0),
            P::new(50.0, 80.0),
            P::new(50.0, 60.0),
            P::new(100.0, 60.0),
        ]];
        let mut s = shape(
            Geometry::Fill {
                rings: t,
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        s.params.overlap = Some(true);
        let l = lettered(&[s]);
        assert_eq!(l.layers, 0, "{l:?}");
        assert_eq!(l.trims, 0, "{l:?}");
    }

    /// The font families installed, one per line as `FAMILY\t<name>`:
    /// what `tools/census/census.sh` sweeps.
    #[test]
    #[ignore]
    fn installed_font_families() {
        for family in crate::document::font_families() {
            println!("FAMILY\t{family}");
        }
    }

    /// Every letter and digit as a satin, in typefaces of your own: the
    /// faces `ZIGZAG_FACES` names (`Futura:bold;Georgia;Times New
    /// Roman:italic`), and every `.svg` in the folder `ZIGZAG_DESIGNS`
    /// names, if it does. With `ZIGZAG_LETTERS` naming a file, what each
    /// came to is written there the first time, and held to after: a
    /// letter with more of it filled, more trims, more stitches off the
    /// shape, more travel in plain sight or stitches leaning clearly
    /// further than they did fails. (Delete the file to take what there is
    /// now as the measure.) With `ZIGZAG_OVERLAP` set, the faces' letters
    /// are sewn with the `overlap` setting; `ZIGZAG_FONT_SIZE` sets how
    /// big they're set, in mm (21, letters about 15 mm tall, unless it
    /// says; 11 is about the 8 mm new text starts at). Fonts that aren't
    /// installed can be tried from a folder: `ZIGZAG_FONT_DIR` (see
    /// [`crate::svg::bundled_font_dir`]).
    /// `cargo test --lib -- --ignored letters_in_faces_of_your_own --nocapture`
    #[test]
    #[ignore]
    fn letters_in_faces_of_your_own() {
        let mut found: Vec<(String, Lettered)> = Vec::new();
        // (The letters as one setting or another sews them: `ZIGZAG_AUTO`,
        // mitred where that's clean, else cut; `ZIGZAG_MITRED`, every corner
        // mitred; `ZIGZAG_OVERLAP`, strokes laid over each other. Cut, the
        // default, otherwise; `ZIGZAG_CUT` says so too.)
        let id = if std::env::var_os("ZIGZAG_OVERLAP").is_some() {
            "satin_overlap"
        } else if std::env::var_os("ZIGZAG_CUT").is_some() {
            "satin_cut"
        } else if std::env::var_os("ZIGZAG_MITRED").is_some() {
            "satin_mitred"
        } else if std::env::var_os("ZIGZAG_AUTO").is_some() {
            "satin_cut=0"
        } else {
            "satin"
        };
        let size: f64 = std::env::var("ZIGZAG_FONT_SIZE")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v: &f64| *v > 0.0)
            .unwrap_or(21.0);
        for face in std::env::var("ZIGZAG_FACES")
            .unwrap_or_default()
            .split(';')
            .map(str::trim)
            .filter(|f| !f.is_empty())
        {
            let mut parts = face.split(':');
            let family = parts.next().unwrap();
            let rest: Vec<&str> = parts.collect();
            let weight = if rest.contains(&"bold") {
                "bold"
            } else {
                "normal"
            };
            let style = if rest.contains(&"italic") {
                "italic"
            } else {
                "normal"
            };
            for ch in ('a'..='z').chain('A'..='Z').chain('0'..='9') {
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><text id="{id}" x="6" y="28" font-family="{family}" font-weight="{weight}" font-style="{style}" font-size="{size}" fill="#000000">{ch}</text></svg>"##
                );
                let shapes = crate::svg::load(svg.as_bytes()).unwrap_or_default();
                // (For tools/census/trims.py: whose trims the report's
                // lines that follow are.)
                if trim_report() {
                    eprintln!("LETTER {face} {ch}");
                }
                found.push((format!("{face} {ch}"), lettered(&shapes)));
            }
        }
        if let Ok(dir) = std::env::var("ZIGZAG_DESIGNS") {
            let mut paths: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "svg"))
                .collect();
            paths.sort();
            for path in paths {
                let shapes = crate::svg::load_file(&path).unwrap_or_default();
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                found.push((name, lettered(&shapes)));
            }
        }
        assert!(
            !found.is_empty(),
            "ZIGZAG_FACES or ZIGZAG_DESIGNS: something to sew"
        );
        let sum = |f: &dyn Fn(&Lettered) -> usize| found.iter().map(|(_, l)| f(l)).sum::<usize>();
        println!(
            "{} letters: {} columns, {} filled, {} pointed ends, {} stitches astray, {} trims",
            found.len(),
            sum(&|l| l.columns),
            sum(&|l| l.fills),
            sum(&|l| l.pointed),
            sum(&|l| l.astray),
            sum(&|l| l.trims),
        );
        // A letter in one piece is one piece of thread: the trims over
        // what its separate parts take.
        let broken: Vec<&(String, Lettered)> =
            found.iter().filter(|(_, l)| l.trims > l.owed).collect();
        println!(
            "{} letters break the thread ({} trims more than their parts take)",
            broken.len(),
            broken.iter().map(|(_, l)| l.trims - l.owed).sum::<usize>(),
        );
        println!(
            "{} letters with travel in plain sight ({} stretches)",
            found.iter().filter(|(_, l)| l.exposed > 0).count(),
            sum(&|l| l.exposed),
        );
        println!(
            "{:.1} sq mm bare inside satin letters, {} letters with over 1 sq mm",
            found
                .iter()
                .filter(|(_, l)| l.fills == 0)
                .map(|(_, l)| l.bare)
                .sum::<usize>() as f64
                / 100.0,
            found
                .iter()
                .filter(|(_, l)| l.fills == 0 && l.bare > 100)
                .count(),
        );
        if std::env::var("ZIGZAG_BROKEN").is_ok() {
            for (name, l) in &broken {
                println!(
                    "  {name}: {} columns, {} filled, {} trims, {} owed",
                    l.columns, l.fills, l.trims, l.owed
                );
            }
            for (name, l) in found.iter().filter(|(_, l)| l.exposed > 0) {
                println!("  {name}: {} stretches of travel in plain sight", l.exposed);
            }
        }
        let Ok(file) = std::env::var("ZIGZAG_LETTERS") else {
            return;
        };
        let line = |name: &str, l: &Lettered| {
            format!(
                "{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                l.columns,
                l.fills,
                l.pointed,
                l.astray,
                l.trims,
                l.exposed,
                l.lean,
                l.skewed,
                l.bare,
                l.off_edge,
                l.seams,
                l.layers,
                l.outside,
                l.crowded
            )
        };
        let Ok(was) = std::fs::read_to_string(&file) else {
            let all: Vec<String> = found.iter().map(|(n, l)| line(n, l)).collect();
            std::fs::write(&file, all.join("\n") + "\n").unwrap();
            println!("written to {file}");
            return;
        };
        let was: std::collections::HashMap<&str, Vec<usize>> = was
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                let name = f.next()?;
                Some((name, f.filter_map(|v| v.parse().ok()).collect()))
            })
            .collect();
        let mut worse = Vec::new();
        for (name, l) in &found {
            let Some(w) = was.get(name.as_str()).filter(|w| w.len() >= 5) else {
                continue;
            };
            // (A file from before travel in plain sight was counted: none
            // to hold it to.)
            let exposed = w.get(5).copied().unwrap_or(usize::MAX);
            // (A letter that was filled had no stitches to go astray:
            // made into columns, it's held to what it comes to next time.)
            let astray = l.fills >= w[1] && l.astray > w[3] + 1;
            // (Nor to how its stitches leaned: and a file from before
            // that was measured has none to hold it to.)
            let leans = l.fills >= w[1]
                && (w.get(6).is_some_and(|was| l.lean > was + LEAN_MORE)
                    || w.get(7).is_some_and(|was| l.skewed > was + SKEWED_MORE));
            // (Nor to how much of it was bare.)
            let barer = l.fills >= w[1] && w.get(8).is_some_and(|was| l.bare > was + BARE_MORE);
            if l.fills > w[1] || astray || leans || barer || l.trims > w[4] || l.exposed > exposed {
                worse.push(format!(
                    "{name}: filled {} → {}, astray {} → {}, trims {} → {}, travel in sight {} → {}, lean {} → {}, skewed {} → {}, bare {} → {}",
                    w[1],
                    l.fills,
                    w[3],
                    l.astray,
                    w[4],
                    l.trims,
                    w.get(5).map_or("?".to_string(), |e| e.to_string()),
                    l.exposed,
                    w.get(6).map_or("?".to_string(), |e| e.to_string()),
                    l.lean,
                    w.get(7).map_or("?".to_string(), |e| e.to_string()),
                    l.skewed,
                    w.get(8).map_or("?".to_string(), |e| e.to_string()),
                    l.bare
                ));
            }
        }
        assert!(
            worse.is_empty(),
            "{} worse:\n{}",
            worse.len(),
            worse.join("\n")
        );
    }

    #[test]
    fn a_letter_drawn_in_overlapping_pieces_is_split_as_one_shape() {
        // A T as a variable font draws it: a bar, and a stem laid over
        // it from inside the bar down, the two outlines crossing. Filled
        // by the nonzero rule that's one shape, and it's sewn as that
        // shape is: a bar and a stem butted under it, nothing filled, the
        // same as if its outline had been drawn in one piece.
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<P> {
            vec![
                P::new(x0, y0),
                P::new(x1, y0),
                P::new(x1, y1),
                P::new(x0, y1),
            ]
        };
        let (bar, stem) = (rect(0.0, 0.0, 120.0, 14.0), rect(53.0, 5.0, 67.0, 140.0));
        let pieces = shape(
            Geometry::Fill {
                rings: vec![bar.clone(), stem.clone()],
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let columns = satin_rails(&pieces);
        assert!(
            columns.iter().all(Result::is_ok),
            "filled: {:?}",
            columns
                .iter()
                .filter_map(|c| c.as_ref().err().map(|e| e.1.clone()))
                .collect::<Vec<_>>()
        );
        assert_eq!(columns.len(), 2, "a bar and a stem");
        // (No stitch of the stem's inside the bar: it stops under it.)
        for r in columns.iter().flatten() {
            let tall = r.a.iter().chain(&r.b).any(|q| q.y > 100.0);
            if tall {
                assert!(r.a.iter().chain(&r.b).all(|q| q.y > 13.0), "{r:?}");
            }
        }
        let d = plan("t", std::slice::from_ref(&pieces), &PlanOptions::default());
        assert_eq!(d.trim_count(), 0, "one piece of thread");
        // Rings that don't cross are handed back as they were: the
        // letters either side of such a one are none the worse.
        let apart = vec![bar.clone(), rect(200.0, 0.0, 214.0, 140.0)];
        let none = untangled(&apart, FillRule::NonZero);
        assert!(none.tangles.is_empty());
        assert!(matches!(none.plain, std::borrow::Cow::Borrowed(_)));
        // And with a tangle after them, they still come first, in order.
        let mut mixed = apart.clone();
        mixed.push(rect(400.0, 0.0, 520.0, 14.0));
        mixed.push(rect(453.0, 5.0, 467.0, 140.0));
        let out = untangled(&mixed, FillRule::NonZero);
        assert_eq!(out.plain[..], apart[..]);
        assert_eq!(out.tangles.len(), 1);
        assert_eq!(out.tangles[0].0.len(), 2, "the two that crossed");
        assert_eq!(out.tangles[0].1.len(), 1, "are one outline together");
        // A contour that crosses itself inside another that does (a B's
        // two counters drawn as one, in an outline drawn as one) is that
        // one's: its counters, not shapes of their own.
        let knot = |x: f64, y: f64, w: f64, h: f64| -> Vec<P> {
            vec![
                P::new(x, y),
                P::new(x + w, y + h),
                P::new(x + w, y),
                P::new(x, y + h),
            ]
        };
        let nested = vec![knot(0.0, 0.0, 200.0, 200.0), knot(20.0, 80.0, 20.0, 40.0)];
        assert_eq!(untangled(&nested, FillRule::NonZero).tangles.len(), 1);
    }

    #[test]
    fn an_eight_is_two_rings_one_over_the_other() {
        // Two rings that run into each other at the waist, heavy enough
        // that there's one bar of it between the two counters. Each ring
        // is sewn round its own counter, the waist cut along between the
        // nips in the outline: not a ring round both with a bar across
        // it, whose stitches would lean all the way round, nor a fill.
        let circle = |cy: f64, r: f64, from: f64, to: f64| -> Vec<P> {
            let n = ((to - from).abs() / 0.1).ceil() as usize;
            (0..=n)
                .map(|k| {
                    let t = from + (to - from) * k as f64 / n as f64;
                    P::new(r * t.cos(), cy + r * t.sin())
                })
                .collect()
        };
        // (Each outer circle from one nip round to the other: they cross
        // where y is 0.)
        let (r, off) = (40.0f64, 30.0f64);
        let nip = (off / r).asin();
        let tau = std::f64::consts::TAU;
        let pi = std::f64::consts::PI;
        let mut outer = circle(off, r, -nip, pi + nip);
        outer.extend(circle(-off, r, pi - nip, tau + nip));
        let mut eight = shape(
            Geometry::Fill {
                rings: vec![
                    outer.clone(),
                    circle(off, 16.0, 0.0, tau - 0.1),
                    circle(-off, 16.0, 0.0, tau - 0.1),
                ],
                rule: FillRule::EvenOdd,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        // By its chordal axis (the default), one stroke round both counters
        // and across the waist, as a pen draws an 8: all satin, its
        // stitches square to the stroke, in one piece of thread.
        let axis: Vec<Rails> = satin_rails(&eight)
            .into_iter()
            .map(|r| r.expect("a column, not a fill"))
            .collect();
        for c in &axis {
            let lean = satin::lean(std::slice::from_ref(c));
            assert!(lean < 5.0, "stitches lean {lean:.1}°");
        }
        let d = plan("8", std::slice::from_ref(&eight), &PlanOptions::default());
        assert_eq!(d.trim_count(), 0, "one piece of thread");
        // Cut into columns (the `cut` setting): two rings, as below.
        eight.params.cut = Some(true);
        let columns: Vec<Rails> = satin_rails(&eight)
            .into_iter()
            .map(|r| r.expect("a column, not a fill"))
            .collect();
        assert_eq!(columns.len(), 2);
        assert!(columns.iter().all(|c| c.closed), "two rings");
        // (Their stitches square to the stroke all the way round.)
        for c in &columns {
            let lean = satin::lean(std::slice::from_ref(c));
            assert!(lean < 5.0, "stitches lean {lean:.1}°");
        }
        let d = plan("8", std::slice::from_ref(&eight), &PlanOptions::default());
        assert_eq!(d.trim_count(), 0, "one piece of thread");
    }

    #[test]
    fn a_letter_with_two_serifs_is_still_one_piece_of_thread() {
        // A serif across the end of a stem is a dead end: sewn tip to
        // tip, the thread comes out at a tip, with the stem back in the
        // middle. A letter can end on one; with two, one of them is cut
        // in two at its stem and each half sewn in to it, so the thread
        // goes on from there.
        let with = |mut s: Shape, center: bool| {
            s.params.underlay = None;
            s.params.satin_underlay = Some(if center { underlay::CENTER } else { 0 });
            s
        };
        let letters: [(&str, Vec<Box4>, usize); 4] = [
            // A stem with a bar across its top: nothing to cut.
            (
                "T",
                vec![(0.0, 0.0, 120.0, 14.0), (53.0, 14.0, 67.0, 140.0)],
                2,
            ),
            // A stem between two serifs: one of them in two halves.
            (
                "I",
                vec![
                    (0.0, 0.0, 120.0, 14.0),
                    (53.0, 14.0, 67.0, 126.0),
                    (0.0, 126.0, 120.0, 140.0),
                ],
                4,
            ),
            // Two stems, a foot under each, a bar across their tops.
            (
                "n",
                vec![
                    (20.0, 0.0, 34.0, 126.0),
                    (0.0, 126.0, 54.0, 140.0),
                    (106.0, 0.0, 120.0, 126.0),
                    (86.0, 126.0, 140.0, 140.0),
                    (34.0, 0.0, 106.0, 14.0),
                ],
                6,
            ),
            // Two stems with a serif across each end, and a bar between
            // them: more joins than every choice of can be tried, and no
            // one of them cut that saves a trim alone.
            (
                "H",
                vec![
                    (20.0, 14.0, 34.0, 126.0),
                    (0.0, 0.0, 54.0, 14.0),
                    (0.0, 126.0, 54.0, 140.0),
                    (106.0, 14.0, 120.0, 126.0),
                    (86.0, 0.0, 140.0, 14.0),
                    (86.0, 126.0, 140.0, 140.0),
                    (34.0, 63.0, 106.0, 77.0),
                ],
                0,
            ),
        ];
        for (name, parts, columns) in &letters {
            for center in [false, true] {
                let s = with(shape(boxes(parts), Kind::Satin, [0, 0, 0]), center);
                // (However many the H is cut into: as few as do.)
                if *columns > 0 {
                    assert_eq!(satin_rails(&s).len(), *columns, "{name}: columns");
                }
                let d = plan("t", std::slice::from_ref(&s), &PlanOptions::default());
                assert!(d.notes.is_empty(), "{name}: {:?}", d.notes);
                assert_eq!(
                    d.trim_count(),
                    0,
                    "{name}, center walk {center}: one piece of thread"
                );
                let shows = crate::checks::exposed_travel(&d);
                assert!(shows.is_empty(), "{name}, center walk {center}: {shows:?}");
            }
        }
    }

    /// A filled stroke `width` wide along a third of a circle 30 mm in
    /// radius, its ends round.
    #[cfg(test)]
    fn wide_stroke(width: f64) -> Vec<Polyline> {
        let line: Polyline = (0..=60)
            .map(|k| {
                let t = (200.0 + 140.0 * k as f64 / 60.0).to_radians();
                P::new(300.0 * t.cos(), 300.0 * t.sin())
            })
            .collect();
        boolean::stroke_area(&[(line, false)], width)
    }

    #[test]
    fn a_filled_stroke_too_wide_for_satin_is_sewn_in_rows_that_turn_with_it() {
        let stroke = |width: f64| {
            shape(
                Geometry::Fill { rings: wide_stroke(width), rule: FillRule::NonZero },
                Kind::Satin,
                [0, 0, 0],
            )
        };
        let opt = PlanOptions::default();
        for width in [90.0, 140.0, 200.0] {
            let s = stroke(width);
            let d = plan("t", std::slice::from_ref(&s), &opt);
            assert!(d.notes.is_empty(), "{width}: {:?}", d.notes);
            assert_eq!(d.trim_count(), 0, "{width}: one piece of thread");
            // No stitch longer than a fill's (and a little: its rows are
            // further apart on the outside of the bend).
            let longest = d.blocks[0]
                .runs
                .iter()
                .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
                .fold(0.0, f64::max);
            assert!(longest <= mm(s.params.fill_len(&opt.fabric)) * 1.5, "{width}: {longest}");
            // Across the stroke, not at the one angle a fill's rows keep:
            // at each end of it, most stitches lie along its radius there.
            for at in [215.0f64, 325.0] {
                let (sin, cos) = at.to_radians().sin_cos();
                let near = P::new(300.0 * cos, 300.0 * sin);
                let (mut along, mut all) = (0, 0);
                for r in &d.blocks[0].runs {
                    for w in r.pts.windows(2) {
                        let (mid, v) = (w[0].lerp(w[1], 0.5), w[1] - w[0]);
                        if mid.dist(near) < 30.0 && v.len() > 15.0 {
                            all += 1;
                            let off = (v.norm().dot(P::new(cos, sin))).abs().acos().to_degrees();
                            along += (off < 20.0) as usize;
                        }
                    }
                }
                assert!(all > 10 && along * 10 >= all * 8, "{width} at {at}°: {along} of {all}");
            }
            let said = crate::checks::check(std::slice::from_ref(&s), &d, &opt, None, opt.cloth);
            assert!(
                said.iter().any(|i| i.message.starts_with(crate::checks::SAID_ROWS)),
                "{width}: {said:?}"
            );
        }
        // Under 8 mm it's plain satin, as it was; and all of an object is
        // sewn one way: with a disc beside it that can only be filled,
        // the stroke is filled too.
        let narrow = stroke(70.0);
        let d = plan("t", std::slice::from_ref(&narrow), &opt);
        let said = crate::checks::check(std::slice::from_ref(&narrow), &d, &opt, None, opt.cloth);
        assert!(!said.iter().any(|i| i.message.starts_with(crate::checks::SAID_ROWS)));
        let disc: Polyline = (0..72)
            .map(|k| {
                let t = k as f64 / 72.0 * std::f64::consts::TAU;
                P::new(150.0 * t.cos(), 800.0 + 150.0 * t.sin())
            })
            .collect();
        let mut rings = wide_stroke(140.0);
        rings.push(disc);
        let both = shape(Geometry::Fill { rings, rule: FillRule::NonZero }, Kind::Satin, [0, 0, 0]);
        assert_eq!(satin_rails(&both).iter().filter(|r| r.is_err()).count(), 2);
    }

    #[test]
    fn a_satins_part_thats_filled_instead_isnt_travelled_across_once_sewn() {
        // A disc 40 mm across with a hole 6 mm across in it (too wide for
        // satin, and no stroke for rows to turn with: it's filled
        // instead), with a bar 3 mm wide beside it that is sewn as a
        // column. The disc's rows are sewn in several sections, round its
        // hole.
        let circle = |r: f64| -> Polyline {
            (0..72)
                .map(|k| {
                    let t = k as f64 / 72.0 * std::f64::consts::TAU;
                    P::new(r * t.cos(), r * t.sin())
                })
                .collect()
        };
        let mut rings = boolean::union(&[(vec![circle(200.0), circle(30.0)], FillRule::EvenOdd)]);
        rings.extend(boolean::union(&[(
            vec![vec![
                P::new(230.0, -150.0),
                P::new(260.0, -150.0),
                P::new(260.0, 150.0),
                P::new(230.0, 150.0),
            ]],
            FillRule::NonZero,
        )]));
        let mixed = shape(
            Geometry::Fill {
                rings,
                rule: FillRule::EvenOdd,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let parts = satin_rails(&mixed);
        assert_eq!(parts.iter().filter(|r| r.is_err()).count(), 1);
        assert_eq!(parts.iter().filter(|r| r.is_ok()).count(), 1);
        let ground = KeptSatin::new(&mixed);
        assert_eq!(
            ground.by_column,
            [parts.iter().position(Result::is_ok).unwrap()]
        );
        assert_eq!(
            ground.filled,
            parts.iter().map(Result::is_err).collect::<Vec<_>>()
        );
        // No travel lies on top of the ring's finished rows: the way from
        // one section of it to the next, and on to the bar, is under rows
        // still to come, or the thread is cut. (The rows of a part that's
        // filled are top stitching, as a fill's are, though the satin's
        // columns are sewn after them.)
        let d = plan("t", std::slice::from_ref(&mixed), &PlanOptions::default());
        let shows: Vec<_> = crate::checks::exposed_travel(&d)
            .into_iter()
            .filter(|e| e.rows >= crate::checks::EXPOSED_ROWS)
            .collect();
        assert!(shows.is_empty(), "{shows:?}");
        // And it's cut no oftener than the same ring is as a plain fill.
        let mut fill = mixed.clone();
        fill.params.kind = Some(Kind::Fill);
        let as_fill = plan("t", std::slice::from_ref(&fill), &PlanOptions::default());
        assert!(
            d.trim_count() <= as_fill.trim_count() + 1,
            "{} {}",
            d.trim_count(),
            as_fill.trim_count()
        );
    }

    #[test]
    fn an_arm_that_meets_a_stem_at_a_sharp_angle_is_sewn_square_to_itself() {
        // A stem 3 mm wide, and an arm nearly as wide rising from its
        // side at 35° to it (a k's, a Y's), its far end square: where the
        // arm ends against the stem it's cut off 55° from square.
        let (sin, cos) = 35f64.to_radians().sin_cos();
        let (arm, across) = (P::new(sin, -cos), P::new(cos, sin));
        let top = P::new(15.0, 65.0) + arm * 110.0;
        let rings = boolean::union(&[
            (
                vec![vec![
                    P::new(0.0, -30.0),
                    P::new(30.0, -30.0),
                    P::new(30.0, 140.0),
                    P::new(0.0, 140.0),
                ]],
                FillRule::NonZero,
            ),
            (
                vec![vec![
                    P::new(15.0, 115.0),
                    P::new(15.0, 65.0),
                    top,
                    top + across * (50.0 * sin),
                ]],
                FillRule::NonZero,
            ),
        ]);
        // (As cut into columns, corners squared: the `cut` setting. By the
        // chordal axis the arm and stem meet on a mitre instead.)
        let mut k = shape(
            Geometry::Fill {
                rings,
                rule: FillRule::NonZero,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        k.params.cut = Some(true);
        let columns: Vec<Rails> = satin_rails(&k).into_iter().map(|r| r.unwrap()).collect();
        assert!(columns.len() >= 2, "{}", columns.len());
        // Every stitch of the arm is within 30° of square to it, right
        // down to the stem: none lies along the cut, with the ones before
        // it fanned round. And the stem's are straight across it.
        let (mut seen, mut leaning) = (0, 0);
        for r in &columns {
            for (a, b) in satin::pairs(r, 3.0) {
                let mid = a.lerp(b, 0.5);
                if a.dist(b) < 10.0 {
                    continue;
                }
                let stroke = if mid.x > 31.0 { arm } else { P::new(0.0, 1.0) };
                seen += 1;
                leaning += usize::from((b - a).norm().dot(stroke).abs() > 0.5);
            }
        }
        assert!(seen > 60, "{seen}");
        assert_eq!(leaning, 0, "of {seen}");
        // And it's all one piece of thread.
        let d = plan("t", std::slice::from_ref(&k), &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
    }

    #[test]
    fn a_column_already_carried_under_another_gets_no_lap_row() {
        // A stem 30 wide and a bar across it, 14 deep, ended against its side
        // (a row lapped under the stem), carried on to the middle of it (7 or
        // more inside: sewn under it already, a row more would heap), and
        // carried on with one corner out of the stem (not under it).
        let rails = |from: f64, to: f64, y: (f64, f64)| Rails {
            a: vec![P::new(from, y.0), P::new(to, y.0)],
            b: vec![P::new(from, y.1), P::new(to, y.1)],
            closed: false,
            sync: Vec::new(),
        };
        let stem = Rails {
            a: vec![P::new(0.0, 0.0), P::new(0.0, 100.0)],
            b: vec![P::new(30.0, 0.0), P::new(30.0, 100.0)],
            closed: false,
            sync: Vec::new(),
        };
        let all = |_: P| true;
        let end = |bar: Rails| laps(&[stem.clone(), bar], &all)[1][1];
        assert!(end(rails(120.0, 30.0, (40.0, 54.0))).is_some(), "an end against the side is lapped");
        assert!(end(rails(120.0, 15.0, (40.0, 54.0))).is_none(), "an end carried on under the stem is not");
        assert!(end(rails(120.0, 15.0, (50.0, 130.0))).is_some(), "an end with a corner out of the stem is");
    }

    #[test]
    fn a_column_that_ends_against_the_side_of_another_is_sewn_on_under_it() {
        // A T, the bar 3 mm deep: the stem ends at the underside of the
        // bar, where the bar's stitches come down end on. Sewn to there
        // and no further, fabric shows between the points of them.
        let mut t = shape(
            boxes(&[(0.0, 0.0, 120.0, 30.0), (53.0, 30.0, 67.0, 140.0)]),
            Kind::Satin,
            [0, 0, 0],
        );
        t.params.underlay = None;
        t.params.satin_underlay = Some(0);
        // The stem's stitches run on under the bar, and nothing else's
        // anywhere: a row across it, the lap past the cut.
        let sewn: Vec<Sewn> = satin_rails_sewn(&t)
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        let rows: Vec<(P, P)> = sewn
            .iter()
            .flat_map(|(_, laps)| laps)
            .flatten()
            .copied()
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let (a, b) = rows[0];
        assert!((a.y - (30.0 - BUTT_LAP)).abs() < 1e-6 && (b.y - a.y).abs() < 1e-6);
        assert!((a.x.min(b.x) - 53.0).abs() < 1e-6 && (a.x.max(b.x) - 67.0).abs() < 1e-6);
        // The columns themselves end where they meet: what's shown,
        // measured and planned with is as it was.
        let stem = sewn
            .iter()
            .find(|(_, laps)| *laps != satin::NO_LAPS)
            .unwrap();
        assert!(stem.0.a.iter().chain(&stem.0.b).all(|p| p.y >= 30.0 - 1e-6));
        // And so is the thread: one piece of it, with stitches of the
        // stem's under the bar that the bar's own never make (theirs run
        // from its top edge to its bottom one).
        let d = plan("t", std::slice::from_ref(&t), &PlanOptions::default());
        assert_eq!(d.trim_count(), 0);
        assert!(crate::checks::exposed_travel(&d).is_empty());
        let under: Vec<P> = d
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| &r.pts)
            .copied()
            .filter(|p| (p.y - (30.0 - BUTT_LAP)).abs() < 1e-6 && p.x > 45.0 && p.x < 75.0)
            .collect();
        assert_eq!(under.len(), 2, "{under:?}");
        assert!((under[0].x - under[1].x).abs() > 14.0, "across the stem");
        // Not a stem that ends on the shape's own outline, or a column
        // cut across (the halves of a serif cut in two at its stem).
        let i = shape(
            boxes(&[
                (0.0, 0.0, 120.0, 14.0),
                (53.0, 14.0, 67.0, 126.0),
                (0.0, 126.0, 120.0, 140.0),
            ]),
            Kind::Satin,
            [0, 0, 0],
        );
        let laps = satin_rails_sewn(&i)
            .into_iter()
            .flat_map(|r| r.unwrap().1)
            .flatten()
            .count();
        assert_eq!(laps, 2, "the stem at each serif, and nothing else");
    }

    #[test]
    fn a_letters_columns_are_sewn_in_the_order_that_needs_no_cut() {
        // Letters whose columns end against the side of another: sewn
        // after the one they lean on, there's no way to them but across
        // it, and the thread is cut. Sewn before it, the thread goes on
        // under the column still to come.
        // (With a center walk under it a column ends where it began;
        // without, at its other end. As cut into columns, corners squared:
        // the `cut` setting, whose columns these are.)
        let with = |mut s: Shape, center: bool| {
            s.params.underlay = None;
            s.params.satin_underlay = Some(if center { underlay::CENTER } else { 0 });
            s.params.cut = Some(true);
            s
        };
        let letters: [(&str, Vec<Box4>); 4] = [
            // A stem with a bar across its top.
            (
                "T",
                vec![(0.0, 0.0, 120.0, 14.0), (53.0, 14.0, 67.0, 140.0)],
            ),
            // A stem and three arms.
            (
                "E",
                vec![
                    (0.0, 0.0, 14.0, 140.0),
                    (14.0, 0.0, 90.0, 14.0),
                    (14.0, 63.0, 70.0, 77.0),
                    (14.0, 126.0, 90.0, 140.0),
                ],
            ),
            // A stem with a foot and two arms to one side.
            (
                "F",
                vec![
                    (30.0, 0.0, 44.0, 126.0),
                    (0.0, 126.0, 74.0, 140.0),
                    (44.0, 0.0, 110.0, 14.0),
                    (44.0, 56.0, 96.0, 70.0),
                ],
            ),
            // A stem on a slab serif, with an arm.
            (
                "r",
                vec![
                    (30.0, 0.0, 44.0, 126.0),
                    (0.0, 126.0, 74.0, 140.0),
                    (44.0, 20.0, 100.0, 34.0),
                ],
            ),
        ];
        for (name, parts) in &letters {
            for center in [false, true] {
                let s = with(shape(boxes(parts), Kind::Satin, [0, 0, 0]), center);
                let d = plan("t", std::slice::from_ref(&s), &PlanOptions::default());
                assert!(d.notes.is_empty(), "{name}: {:?}", d.notes);
                assert_eq!(
                    d.trim_count(),
                    0,
                    "{name}, center walk {center}: one piece of thread"
                );
                // And none of the travel is over satin already sewn.
                let shows = crate::checks::exposed_travel(&d);
                assert!(shows.is_empty(), "{name}, center walk {center}: {shows:?}");
            }
        }
        // Two letters in one object: each sewn whole, one cut between.
        let two: Vec<Box4> = letters[0]
            .1
            .iter()
            .copied()
            .chain(
                letters[3]
                    .1
                    .iter()
                    .map(|&(a, b, c, d)| (a + 200.0, b, c + 200.0, d)),
            )
            .collect();
        let d = plan(
            "t",
            &[shape(boxes(&two), Kind::Satin, [0, 0, 0])],
            &PlanOptions::default(),
        );
        assert_eq!(d.trim_count(), 1);
    }

    #[test]
    fn a_satin_is_sewn_toward_the_next_when_the_way_is_under_what_comes_later() {
        // Three columns, each its own object, sewn in this order: a stem,
        // a second stem some way off, and last a bar that lies across the
        // tops of both. The way from the first stem to the second is under
        // the bar, from the first stem's top: so that's where it's left,
        // though its bottom is where sewing began (at the end of a line
        // that leads up to it).
        let lead = stroke(&[(0.0, 220.0), (0.0, 156.0)], 3.0, Kind::Run);
        // (Whether a column ends where it began, with a center walk
        // under it, or at its other end, without.)
        for center in [false, true] {
            let satin = |pts: &[(f64, f64)]| {
                let mut s = stroke(pts, 14.0, Kind::Satin);
                s.params.underlay = None;
                s.params.satin_underlay = Some(if center { underlay::CENTER } else { 0 });
                s
            };
            let stem = |x: f64| satin(&[(x, 150.0), (x, 0.0)]);
            let bar = satin(&[(-10.0, 5.0), (110.0, 5.0)]);
            let d = plan(
                "t",
                &[lead.clone(), stem(0.0), stem(100.0), bar],
                &PlanOptions::default(),
            );
            assert_eq!(d.trim_count(), 0, "center walk {center}");
            assert!(
                crate::checks::exposed_travel(&d).is_empty(),
                "center walk {center}"
            );
        }
    }

    #[test]
    fn satin_on_filled_bar_is_a_column() {
        let bar = vec![
            P::new(0.0, 0.0),
            P::new(200.0, 0.0),
            P::new(200.0, 30.0),
            P::new(0.0, 30.0),
        ];
        let s = shape(fill(bar), Kind::Satin, [0, 0, 0]);
        let d = plan("t", &[s], &PlanOptions::default());
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        let pts: Vec<P> = d.blocks[0]
            .runs
            .iter()
            .flat_map(|r| r.pts.iter().copied())
            .collect();
        // Satin stitches cross the bar: consecutive points alternate between the long edges.
        let crossings = pts
            .windows(2)
            .filter(|w| (w[0].y - w[1].y).abs() > 25.0)
            .count();
        assert!(crossings > pts.len() / 2, "{crossings} of {}", pts.len());
    }

    #[test]
    fn satin_on_a_blob_falls_back_to_fill_with_a_note() {
        let s = shape(fill(sq(0.0, 0.0, 300.0)), Kind::Satin, [0, 0, 0]);
        let d = plan("t", &[s], &PlanOptions::default());
        assert_eq!(d.notes.len(), 1);
        assert!(d.stitch_count() > 100);
    }

    #[test]
    fn a_ring_with_corners_is_sewn_as_columns_and_a_round_one_as_a_ring() {
        // A Δ: round between its outlines every stitch would point at its
        // middle, leaning. A column a side instead, each sewn square across.
        let delta = shape(
            Geometry::Fill {
                rings: vec![
                    vec![P::new(0.0, 0.0), P::new(300.0, 0.0), P::new(150.0, -259.8)],
                    vec![
                        P::new(51.96, -30.0),
                        P::new(248.04, -30.0),
                        P::new(150.0, -199.8),
                    ],
                ],
                rule: FillRule::EvenOdd,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let rails: Vec<Rails> = satin_rails(&delta)
            .into_iter()
            .map(|r| r.expect("a column"))
            .collect();
        assert_eq!(rails.len(), 3);
        assert!(rails.iter().all(|r| !r.closed));
        assert!(satin::lean(&rails) < satin::RING_LEAN);

        // An O has no corners to get out of step at: one ring, as ever.
        let circle = |r: f64| -> Polyline {
            (0..64)
                .map(|i| {
                    let t = i as f64 / 64.0 * std::f64::consts::TAU;
                    P::new(r * t.cos(), r * t.sin())
                })
                .collect()
        };
        let o = shape(
            Geometry::Fill {
                rings: vec![circle(60.0), circle(40.0)],
                rule: FillRule::EvenOdd,
            },
            Kind::Satin,
            [0, 0, 0],
        );
        let rails = satin_rails(&o);
        assert_eq!(rails.len(), 1);
        assert!(rails[0].as_ref().is_ok_and(|r| r.closed));
    }

    #[test]
    fn feather_preserves_the_base_at_the_selected_edge_and_keeps_underlay_inside() {
        use crate::stitch::fill::FeatherSide;
        let under = shape(fill(sq(71.0, 41.0, 18.0)), Kind::Fill, [200, 0, 0]);
        let mut over = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0, 0, 200]);
        over.params.angle = Some(0.0);
        over.params.underlay = Some(true);
        over.params.fill_underlay = Some(fill_underlay::WALK | fill_underlay::ROWS);
        let opt = PlanOptions::default();
        let mut cache = PlanCache::default();
        for (depth, side, hidden) in [
            (0.0, FeatherSide::Both, true),
            (3.0, FeatherSide::End, false),
            (3.0, FeatherSide::Start, true),
            (0.5, FeatherSide::End, true),
            (3.0, FeatherSide::Both, false),
        ] {
            over.params.feather = Some(depth);
            over.params.feather_side = Some(side);
            let pair = [under.clone(), over.clone()];
            let d = plan_cached("t", &pair, &opt, &mut cache);
            assert_eq!(d.covered[0], hidden, "{depth} {side:?}");
            assert_eq!(d.per_shape, plan("t", &pair, &opt).per_shape);
        }
        let groups = fill_runs(&[sq(0.0, 0.0, 100.0)], FillRule::NonZero, &over, &opt, None).groups;
        assert_eq!(groups.len(), 3);
        for piece in groups[..2].iter().flatten() {
            assert!(piece.pts.iter().all(|q| (29.99..=70.01).contains(&q.x)));
        }
        // Moving just the tips outside restores the entire solid body.
        over.params.feather_position = Some(FeatherPosition::Outside);
        let pair = [under, over.clone()];
        let d = plan_cached("t", &pair, &opt, &mut cache);
        assert!(d.covered[0]);
        assert!(same_stitches(&d, &plan("t", &pair, &opt)));
        let groups = fill_runs(&[sq(0.0, 0.0, 100.0)], FillRule::NonZero, &over, &opt, None).groups;
        for piece in groups[..2].iter().flatten() {
            assert!(piece.pts.iter().all(|q| (0.0..=100.0).contains(&q.x)));
        }
        assert!(groups[2].iter().flat_map(|p| &p.pts).any(|q| q.x > 110.0));
    }

    #[test]
    fn an_appliques_cover_stitches_are_split_where_a_satins_would_be() {
        // Wide all round, or only round the point of a narrow corner.
        let point = vec![P::new(0.0, 0.0), P::new(500.0, 0.0), P::new(60.0, 160.0)];
        for (outline, width) in [(sq(0.0, 0.0, 600.0), 20.0), (sq(0.0, 0.0, 600.0), 3.5), (point, 5.0)] {
            let mut badge = shape(fill(outline), Kind::Applique, [200, 0, 0]);
            badge.params.width = Some(width);
            let longest = |s: &Shape| {
                let d = plan("t", std::slice::from_ref(s), &PlanOptions::default());
                let runs = d.shape_stitches(0);
                let of = runs.iter().flat_map(|r| r.windows(2)).map(|w| w[0].dist(w[1]));
                of.fold(0.0, f64::max)
            };
            let split = mm(defaults::SATIN_SPLIT);
            assert!(longest(&badge) <= split + 1.0, "{width} mm: {:.1}", longest(&badge));
            // (Off, they go straight across.)
            badge.params.split = Some(0.0);
            assert!(width < 4.0 || longest(&badge) > split + 5.0, "{width} mm: {:.1}", longest(&badge));
        }
    }

    #[test]
    fn a_fill_is_feathered_at_its_own_outline_only_not_where_one_on_top_covers_it() {
        // A square with a smaller one cut out of its middle: across that,
        // rows end as near it as those of a fill that isn't feathered.
        let mut under = shape(fill(sq(0.0, 0.0, 400.0)), Kind::Fill, [200, 0, 0]);
        let top = shape(fill(sq(150.0, 150.0, 100.0)), Kind::Fill, [0, 0, 200]);
        let opt = PlanOptions::default();
        let level = vec![P::new(-20.0, 200.0), P::new(420.0, 200.0)];
        let bent = vec![P::new(-20.0, 170.0), P::new(200.0, 230.0), P::new(420.0, 170.0)];
        for line in [None, Some(level), Some(bent)] {
            under.params.angle = Some(0.0);
            let corner = |q: &P| crate::params::LinePoint::corner(q.x / 10.0, q.y / 10.0);
            under.params.guide = line.as_ref().map(|line| line.iter().map(corner).collect());
            let mut ends = |feather: Option<f64>| -> (f64, f64, f64) {
                under.params.feather = feather;
                under.params.feather_side = Some(crate::stitch::fill::FeatherSide::Both);
                let d = plan("t", &[under.clone(), top.clone()], &opt);
                let rows: Vec<P> = d.shape_stitches(0).concat();
                // Of each band of rows across the cut, how far short of it
                // they stop; and of the outline's left side.
                let short = |lo: f64, hi: f64, far: fn(f64, f64) -> f64, to: f64| {
                    (16..24)
                        .map(|k| {
                            let band = |q: &&P| (q.y - k as f64 * 10.0 - 5.0).abs() < 5.0 && q.x > lo && q.x < hi;
                            let x = rows.iter().filter(band).map(|q| q.x).fold(f64::NAN, far);
                            (x - to).abs()
                        })
                        .fold(0.0, f64::max)
                };
                (short(0.0, 200.0, f64::max, 150.0), short(200.0, 400.0, f64::min, 250.0), {
                    let mut xs: Vec<f64> =
                        rows.windows(2).filter(|w| w[0].x < 60.0 && w[1].x > w[0].x + 5.0).map(|w| w[0].x).collect();
                    xs.sort_by(f64::total_cmp);
                    xs[xs.len() * 9 / 10] - xs[0]
                })
            };
            let (left, right, _) = ends(None);
            let (feathered_left, feathered_right, outline) = ends(Some(4.0));
            assert!(feathered_left < left + 2.0 && feathered_right < right + 2.0,
                "{line:?}: {feathered_left:.1} and {feathered_right:.1} short of the cut, {left:.1} and {right:.1} plain");
            assert!(outline > 15.0, "{line:?}: feathered at its own outline: {outline:.1}");
        }
    }

    #[test]
    fn a_feathered_fill_routes_connectors_under_the_solid_rows() {
        // The curved lower edge was an attractive shortcut between
        // sections, visible as a line underneath the thread tips.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="44.8mm" height="31.36mm" viewBox="0 0 1600 1120">
            <path id="fold_fill_a=48_s=0.25_l=3_pc=0.20_stagger=7_random=96_feather=5_featherside=end"
                d="M260 355 Q480 346 846 27 Q1040 300 1316 429 Q1226 683 880 677
                   Q700 834 524 578 Q280 553 260 355Z"/></svg>"#;
        let mut doc = crate::document::Document::from_svg(svg, "fold", None).unwrap();
        let fold = &mut doc.shapes[0];
        fold.origin = P::new(2.0, 9.0);
        let opt = PlanOptions::default();
        for position in [FeatherPosition::Inside, FeatherPosition::Outside] {
            fold.params.feather_position = Some(position);
            let (core, rule) = coverage(fold).unwrap();
            // Allow the normal 0.2 mm pull at the unfeathered ends.
            let solid = Banded::new(&boolean::offset(&core, rule, 2.1), FillRule::EvenOdd);
            for underlay in [true, false] {
                fold.params.underlay = Some(underlay);
                let d = plan("fold", std::slice::from_ref(fold), &opt);
                assert!(d.per_shape[0] > 400);
                if underlay {
                    assert!(!d.travels.is_empty(), "keep a covered connection where possible");
                }
                for travel in &d.travels {
                    let pts = &d.blocks[travel.block].runs[travel.run].pts[travel.from..=travel.to];
                    assert!(pts.iter().all(|&q| solid.inside(q)), "{position:?} {travel:?}");
                    assert!(pts.windows(2).all(|w| solid.segment_inside(w[0], w[1], 1.0)));
                }
            }
        }
    }

    #[test]
    fn outside_feather_preserves_the_layer_order_beyond_the_outline() {
        let first = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [200, 0, 0]);
        let base = shape(fill(sq(50.0, 50.0, 100.0)), Kind::Fill, [0, 0, 200]);
        let mut top = shape(fill(sq(170.0, 50.0, 100.0)), Kind::Fill, first.color);
        top.params = Params::parse("fill a=0 feather=4 featherside=start featherposition=outside");
        let pair = [first, base, top];
        assert_eq!(grouped_by_color(&pair), vec![0, 1, 2]);
    }

    #[test]
    fn toggling_fill_fade_invalidates_plan_cache_overlaps() {
        let under = shape(fill(sq(20.0, 20.0, 60.0)), Kind::Fill, [200, 0, 0]);
        let mut over = shape(fill(sq(0.0, 0.0, 100.0)), Kind::Fill, [0, 0, 200]);
        let opt = PlanOptions::default();
        let mut cache = PlanCache::default();

        let d1 = plan_cached("t", &[under.clone(), over.clone()], &opt, &mut cache);
        assert!(d1.covered[0], "solid upper fill should cover lower fill");
        assert_eq!(d1.per_shape[0], 0);

        over.params.fade = Some(80.0);
        let d2 = plan_cached("t", &[under.clone(), over.clone()], &opt, &mut cache);
        assert!(!d2.covered[0], "faded upper fill must not cover lower fill");
        assert!(d2.per_shape[0] > 0);
        let fresh = plan("t", &[under.clone(), over.clone()], &opt);
        assert_eq!(d2.per_shape[0], fresh.per_shape[0]);

        over.params.fade = None;
        let d3 = plan_cached("t", &[under, over], &opt, &mut cache);
        assert!(d3.covered[0]);
        assert_eq!(d3.per_shape[0], 0);
    }

    /// A satin text letter's columns (bundled faces: the same on any machine).
    fn letter_columns(font: &str, ch: &str) -> (Vec<Polyline>, Vec<Rails>) {
        let mut d = crate::document::Document::empty();
        let spec = crate::document::TextSpec {
            text: ch.into(),
            font: font.into(),
            size_mm: 20.0,
            kind: Kind::Satin,
            ..crate::document::TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let Geometry::Fill { rings, rule } = &d.shapes[i].geometry else {
            panic!("a fill")
        };
        let comp = satin::components(rings, *rule).remove(0);
        let columns = satin_rails(&d.shapes[i])
            .into_iter()
            .map(|r| r.expect("a column"))
            .collect();
        (comp, columns)
    }

    #[test]
    fn a_single_curved_stroke_is_one_column_not_cut_where_it_bends() {
        // An s (Oswald, Righteous), a C, an S with rounded ends (Fredoka):
        // one column from terminal to terminal, its stitches crossing it
        // square along the spine, where the cuts at their bends made three.
        for (font, ch) in [
            ("Oswald", "s"),
            ("Oswald", "C"),
            ("Righteous", "s"),
            ("Fredoka", "S"),
        ] {
            let (comp, columns) = letter_columns(font, ch);
            assert_eq!(columns.len(), 1, "{font} {ch}");
            let one = &columns[0];
            assert!(!one.closed);
            assert!(crate::stitch::columns::sound(&comp, one), "{font} {ch} is not sound: stitches cross");
            assert_eq!(crate::stitch::columns::astray(&comp, one), 0, "{font} {ch}");
            let split = crate::stitch::columns::split(&comp).expect("cut columns");
            assert!(split.len() > 1, "{font} {ch}: premise");
            let skews = |c: &[Rails]| -> usize {
                c.iter()
                    .map(|r| measure::skewed(&comp, r, &satin::pairs(r, 3.0)))
                    .sum()
            };
            assert!(skews(&columns) <= skews(&split), "{font} {ch} skewed");
            assert!(satin::lean(&columns) <= satin::lean(&split) + 3.0, "{font} {ch} lean");
        }
    }

    #[test]
    fn a_letter_with_a_real_junction_is_cut_as_before() {
        // An h, a k, a t, a rounded V: strokes that meet or turn a corner
        // are columns butted at the joins, not one column round them (the
        // counts are what they were before a bending stroke was one column).
        for (font, ch, count) in [
            ("Oswald", "h", 4),
            ("Oswald", "k", 3),
            ("Fredoka", "V", 2),
            ("Fredoka", "k", 3),
        ] {
            let (_, columns) = letter_columns(font, ch);
            assert_eq!(columns.len(), count, "{font} {ch}");
        }
    }
}

#[cfg(test)]
mod concave_fill_tests {
    use super::*;
    use crate::params::Params;
    use crate::svg::Part;

    /// An "H": stems meet a crossbar, so fill rows change length abruptly.
    /// No stitch may cut across the notches above or below the crossbar.
    #[test]
    fn fill_never_cuts_across_notches() {
        let pts = [
            (27.5, 3.0),
            (30.1, 3.0),
            (30.1, 10.6),
            (33.5, 10.6),
            (33.5, 3.0),
            (36.1, 3.0),
            (36.1, 21.0),
            (33.5, 21.0),
            (33.5, 13.2),
            (30.1, 13.2),
            (30.1, 21.0),
            (27.5, 21.0),
        ];
        let ring: Polyline = pts
            .iter()
            .map(|&(x, y)| P::new(x * 10.0, y * 10.0))
            .collect();
        for angle in [0.0, 30.0, 90.0] {
            let s = Shape {
                id: String::new(),
                part: Part::Fill,
                label: String::new(),
                color: [0, 0, 0],
                paint: [0, 0, 0],
                geometry: Geometry::Fill {
                    rings: vec![ring.clone()],
                    rule: FillRule::NonZero,
                },
                params: Params {
                    kind: Some(Kind::Fill),
                    angle: Some(angle),
                    ..Params::default()
                },
                uid: 0,
                groups: Vec::new(),
                outline: false,
                origin: P::default(),
                joined: Vec::new(),
                stitches: None,
                photo: None,
                satin_guides: None,
                layered: Vec::new(),
            };
            let d = plan("t", &[s], &PlanOptions::default());
            // (Rows widened for pull reach that far past the outline, a
            // notch's sides included: the notch sewn that much narrower
            // comes out its own width.)
            let pull = mm(Params::default().fill_pull(&PlanOptions::default().fabric));
            let m0 = 1.0 + pull;
            for r in d.blocks.iter().flat_map(|b| &b.runs) {
                for w in r.pts.windows(2) {
                    let m = w[0].lerp(w[1], 0.5);
                    let in_notch = m.x > 301.0 + m0
                        && m.x < 335.0 - m0
                        && (m.y < 106.0 - m0 || m.y > 132.0 + m0);
                    assert!(
                        !in_notch,
                        "angle {angle}: stitch {:?} -> {:?} crosses a notch",
                        w[0], w[1]
                    );
                }
            }
        }
    }

    #[test]
    fn a_panic_on_a_shared_core_is_the_callers_and_as_caught() {
        if std::thread::available_parallelism().map_or(1, |c| c.get()) < 2 {
            return;
        }
        // Work shared among the cores is inside the caller's `caught`...
        let inside = caught(|| in_parallel(vec![0; 8], |_| catching())).unwrap();
        assert_eq!(inside, vec![true; 8]);
        assert_eq!(in_parallel(vec![0; 8], |_| catching()), vec![false; 8]);
        // ...and what fails there comes back as what it was.
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let r = caught(|| {
            in_parallel((0..8).collect(), |k: usize| {
                if k == 3 {
                    panic!("odd outline");
                }
                k
            })
        });
        std::panic::set_hook(before);
        let why = r.expect_err("the panic is the caller's");
        assert_eq!(why.downcast_ref::<&str>().copied(), Some("odd outline"));
    }

    #[test]
    fn changing_connect_or_blend_reuses_cached_shape_runs_with_identical_output() {
        let sq = |x: f64, uid: usize| Shape {
            id: format!("sq{uid}"),
            part: Part::Fill,
            label: format!("sq{uid}"),
            color: [20, 40, 120],
            paint: [20, 40, 120],
            geometry: Geometry::Fill {
                rings: vec![vec![
                    P::new(x, 0.0),
                    P::new(x + 60.0, 0.0),
                    P::new(x + 60.0, 60.0),
                    P::new(x, 60.0),
                ]],
                rule: FillRule::NonZero,
            },
            params: Params {
                kind: Some(Kind::Fill),
                ..Params::default()
            },
            uid,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        };
        let shapes = vec![sq(0.0, 0), sq(80.0, 1)];
        let mut cache = PlanCache::default();
        let opt0 = PlanOptions::default();
        let _d0 = plan_cached("t", &shapes, &opt0, &mut cache);
        assert_eq!(cache.runs.len(), 2);
        let ptrs_before: HashMap<u64, *const P> = cache
            .runs
            .iter()
            .map(|(&k, (sr, _))| (k, sr.groups[0][0].pts.as_ptr()))
            .collect();

        for (connect, blend) in [(30.0, 0.0), (0.0, 50.0), (25.0, 40.0)] {
            let opt = PlanOptions {
                connect,
                blend,
                ..opt0.clone()
            };
            let cached = plan_cached("t", &shapes, &opt, &mut cache);
            let ptrs_after: HashMap<u64, *const P> = cache
                .runs
                .iter()
                .map(|(&k, (sr, _))| (k, sr.groups[0][0].pts.as_ptr()))
                .collect();
            assert_eq!(
                ptrs_after, ptrs_before,
                "changing connect={connect}/blend={blend} should hit cache.runs without regenerating"
            );
            let fresh = plan("t", &shapes, &opt);
            assert_eq!(cached.blocks.len(), fresh.blocks.len());
            for (bc, bf) in cached.blocks.iter().zip(&fresh.blocks) {
                assert_eq!(bc.color, bf.color);
                assert_eq!(bc.runs.len(), bf.runs.len());
                for (rc, rf) in bc.runs.iter().zip(&bf.runs) {
                    assert_eq!(rc.trim_before, rf.trim_before);
                    assert_eq!(rc.pts.len(), rf.pts.len());
                    for (pc, pf) in rc.pts.iter().zip(&rf.pts) {
                        assert_eq!(pc.x.to_bits(), pf.x.to_bits());
                        assert_eq!(pc.y.to_bits(), pf.y.to_bits());
                    }
                }
            }
        }
    }

    #[test]
    fn forty_copies_of_one_satin_shape_are_deterministic_across_runs() {
        // 40 copies of a curved satin shape with sub-grain coordinate deltas so
        // they collide in `component_memo()`'s COLUMN_GRAIN key space. Planning
        // across 6 runs with cleared component memo must produce bit-identical
        // stitch output every time.
        let mut base = Vec::new();
        for k in 0..=12 {
            let t = k as f64 / 12.0;
            let a = t * std::f64::consts::PI * 0.75;
            base.push(P::new(a.cos() * 45.0, a.sin() * 45.0));
        }
        for k in (0..=12).rev() {
            let t = k as f64 / 12.0;
            let a = t * std::f64::consts::PI * 0.75;
            base.push(P::new(a.cos() * 25.0, a.sin() * 25.0));
        }
        let shapes: Vec<Shape> = (0..40)
            .map(|k| {
                let col = (k % 8) as f64;
                let row = (k / 8) as f64;
                let dx = col * 80.0 + (k as f64) * 1.3e-5;
                let dy = row * 80.0 - (k as f64) * 1.7e-5;
                Shape {
                    id: format!("satin_{k}"),
                    part: Part::Fill,
                    label: format!("satin_{k}"),
                    color: [20, 40, 180],
                    paint: [20, 40, 180],
                    geometry: Geometry::Fill {
                        rings: vec![base.iter().map(|&p| P::new(p.x + dx, p.y + dy)).collect()],
                        rule: FillRule::NonZero,
                    },
                    params: Params {
                        kind: Some(Kind::Satin),
                        ..Params::default()
                    },
                    uid: k,
                    groups: Vec::new(),
                    outline: false,
                    origin: P::default(),
                    joined: Vec::new(),
                    stitches: None,
                    photo: None,
                    satin_guides: None,
                    layered: Vec::new(),
                }
            })
            .collect();
        let opt = PlanOptions::default();
        let mut first: Option<(usize, usize, Vec<(bool, Vec<(u64, u64)>)>)> = None;
        for run in 0..6 {
            {
                let mut m = component_memo().lock().unwrap();
                m.0.clear();
                m.1.clear();
            }
            let d = plan("t", &shapes, &opt);
            let sig: Vec<(bool, Vec<(u64, u64)>)> = d
                .blocks
                .iter()
                .flat_map(|b| b.runs.iter())
                .map(|r| {
                    (
                        r.trim_before,
                        r.pts.iter().map(|p| (p.x.to_bits(), p.y.to_bits())).collect(),
                    )
                })
                .collect();
            let snapshot = (d.stitch_count(), d.trim_count(), sig);
            match &first {
                None => {
                    assert!(snapshot.0 > 1000);
                    first = Some(snapshot);
                }
                Some(want) => {
                    assert_eq!(
                        snapshot.0, want.0,
                        "run {run}: stitch count drifted ({} vs {})",
                        snapshot.0, want.0
                    );
                    assert_eq!(snapshot.1, want.1, "run {run}: trim count drifted");
                    assert_eq!(snapshot.2, want.2, "run {run}: stitch coordinates drifted");
                }
            }
        }
    }

    #[test]
    fn plan_remaps_travels_when_an_empty_block_is_dropped() {
        let empty = Shape {
            id: "empty".into(),
            part: Part::Stroke,
            label: "empty".into(),
            color: [220, 20, 20],
            paint: [220, 20, 20],
            geometry: Geometry::Stroke { lines: Vec::new(), width: 10.0 },
            params: Params { kind: Some(Kind::Run), ..Params::default() },
            uid: 1,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        };
        let box_shape = |uid: usize, x: f64| Shape {
            id: format!("box_{uid}"),
            part: Part::Fill,
            label: format!("box_{uid}"),
            color: [20, 60, 200],
            paint: [20, 60, 200],
            geometry: Geometry::Fill {
                rings: vec![vec![
                    P::new(x, 0.0),
                    P::new(x + 80.0, 0.0),
                    P::new(x + 80.0, 80.0),
                    P::new(x, 80.0),
                ]],
                rule: FillRule::NonZero,
            },
            params: Params::default(),
            uid,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        };
        let d = plan("t", &[empty, box_shape(2, 0.0), box_shape(3, 120.0)], &PlanOptions::default());
        assert_eq!(d.blocks.len(), 1, "empty block dropped");
        assert!(!d.travels.is_empty(), "two same-color fills produce a travel");
        assert!(d.travels.iter().all(|t| t.block < d.blocks.len()), "{:?}", d.travels);
    }
}

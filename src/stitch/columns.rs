//! Satin columns for filled shapes that one column can't sew: letters with
//! a stem and a bowl, a bar across a stem, a counter (the hole in a P or an
//! e), a stroke that curls round on itself.
//!
//! A branching shape is cut where its branches part: at its sharp inside
//! corners, across to another such corner or straight on along an edge to
//! the outline opposite. Each cut either takes a piece off or opens a hole
//! onto the outline. A piece whose two ends are cuts is a column between
//! them; one with a single cut end runs from it to its tip. Cuts are tried
//! nearest-first and kept only if every piece left is a column whose
//! stitches stay inside it and aren't too wide; if no set of cuts does that
//! the caller fills the shape, as before. Columns that run straight or
//! curve are tried for first; ones that turn a sharp corner (their
//! stitches fanning round it) only if those won't do.
//!
//! A ring (an O) is one column round between its outline and its hole, but
//! not one whose two outlines turn corners out of step (a triangle with a
//! triangle cut out of it, a D): its stitches would lean, so it's cut at
//! its corners like any other shape.
//!
//! A stroke that only bends (a C, an S) has no such corners: its tips are
//! found as the pair of points that makes the narrowest column.
//!
//! A stem that another stroke leaves at its side (the arch of an h or an n,
//! the bowl of a u) may be cut along the stem's side instead, past the notch
//! there to where the stem's other side straightens again: the stem a column
//! straight from end to end, the stroke ending against it, square to itself
//! and carried on under it so the stem is sewn over its end. Tried after
//! the rest, and kept only where it is no worse.
//!
//! A piece with no cut to end at may also end its column on a flat edge
//! (the top of a u's stem) where the stitches leave it square, instead of
//! at a point a little below, fanning from it. The shape is cut both ways
//! (the second only where a piece could end flat) and the flat-ended
//! columns kept only if they lean clearly less and nothing is worse for
//! them: more stitches off the shape, pointed ends, bare cloth or heaped
//! needle points.

use super::near::{self, Boxes, Edges};
use super::satin::{self, AUTO_MAX_WIDTH, RING_LEAN, Rails, lean, pairs, split_at_tips};
use crate::design::{POINTED, measure::crowded_among};
use crate::geom::{Banded, FillRule, P, Polyline, cross, point_inside, polyline_length};

/// A corner turns at least this sharply (radians), measured a little way
/// either side of it: the flattened curves of a letter turn less.
const CORNER: f64 = 0.6;
/// How far either side of a vertex its turn is measured, units.
const WINDOW: f64 = 2.5;
/// A cut is a column's end when the outline turns at least this much at
/// both of its ends (else it lies along the column's side).
const END_TURN: f64 = 0.7;
/// A flat end is square to its column when the cosine of the angle
/// between the end and the way the column runs is under this.
const SQUARE_END: f64 = 0.15;
/// A column between flat ends is kept over one between tips only if its
/// stitches lean this many degrees less on average.
const SQUARER: f64 = 1.0;
/// A column between flat ends is taken over one between tips when its
/// stitches lean less than this share as much.
const FLAT_SQUARER: f64 = 0.7;
/// A piece smaller than this (square units) isn't worth a column.
const MIN_AREA: f64 = 40.0;
/// How far apart along a column its stitches are looked at to tell whether
/// it can be sewn (see [`sewable`]). One of those no wider than
/// [`AUTO_MAX_WIDTH`] is nowhere wider than that and this together: no
/// place is further than half of it from one looked at, and the two sides
/// move on together by twice as far as the column does.
const VALID_STEP: f64 = 8.0;
/// How many cuts deep the search goes, and how many pieces it will try.
const MAX_DEPTH: usize = 7;
const BUDGET: usize = 600;
const MAX_RAIL_WORK: usize = 16_000_000;
/// The same for a ring that would do as one column, its stitches leaning:
/// there's the ring to fall back on, so less looking for better is worth it.
const RING_BUDGET: usize = 60;
/// Cuts tried at each step, nearest first.
const TRIES: usize = 6;
/// How near a line the outline comes back to it to be alongside it, and
/// the least way along the line (units): see [`Piece::alongside`].
const ALONGSIDE: f64 = 4.0;
const APART: f64 = 10.0;
/// Columns whose stitches lean less than this from square across them, on
/// average (degrees), are as good as columns get.
const SQUARE: f64 = 3.0;

/// A closed outline with the material on its left (an outer ring one way
/// round, a hole the other), and which of its edges are cuts.
#[derive(Clone, Debug)]
struct Ring {
    pts: Vec<P>,
    /// `cut[i]`: the edge from point `i` to the next is a cut.
    cut: Vec<bool>,
}

#[derive(Clone, Debug)]
struct Piece {
    outer: Ring,
    holes: Vec<Ring>,
}

/// What a piece is as one column (see [`Piece::column`]).
#[derive(Clone)]
enum Found {
    None,
    /// A ring round its hole, if that's a column.
    Ring(Option<Rails>),
    /// A column between its ends, whether its stitches stay inside the
    /// shape, and whether it turns a corner. (Whether it may is the
    /// asker's to say.)
    Open {
        rails: Rails,
        valid: bool,
        turns: bool,
    },
}

/// What a search has worked out about the pieces it has come to, by
/// [`Piece::key`]. Cutting a shape one way and then another leaves the
/// pieces that the other order does, and the search for columns that
/// turn corners goes over the ground of the one for columns that don't:
/// most pieces are met many times, and finding one's column (or that it
/// has none), its cuts, and what each cut leaves is nearly all the work.
#[derive(Default)]
struct Seen {
    // The piece count alone does not bound work on traced outlines.
    // Charge each new candidate once across retries and alternate cuts.
    work: usize,
    columns: std::collections::HashMap<u64, Found>,
    cuts: std::collections::HashMap<u64, std::rc::Rc<Vec<(At, At)>>>,
    /// By piece and which of its cuts.
    pieces: std::collections::HashMap<(u64, usize), Option<std::rc::Rc<Vec<Piece>>>>,
    /// Whether a column may end flat where its piece has no cut to end
    /// at (see [`tip_rails`]).
    flats: bool,
    /// Whether a cut may run along a stem's side (see [`Piece::alongside`])
    /// and a column be given rungs square across it ([`squarer`]): the way
    /// of cutting a stem and what leaves it that [`stemmed`] tries.
    chords: bool,
    /// The pieces that, with `flats` off, could have ended flat (two edges
    /// to end on: [`squarely_flat`]): the only ones whose column changes
    /// when it's turned on, and the one reason to search again.
    could_be_flat: std::collections::HashSet<u64>,
    /// Their columns between points, which turning `flats` on leaves as
    /// they were (and is the work of finding, for a long stroke).
    points: std::collections::HashMap<u64, Option<Rails>>,
    /// The pieces with one cut end, the only ones whose column `chords`
    /// changes (see [`squarer`]).
    one_ended: std::collections::HashSet<u64>,
}

/// What a piece's [`Piece::found`] has to go by, and tells the search.
#[derive(Default)]
struct Ends {
    /// Whether a column may end flat (see [`tip_rails`]).
    flats: bool,
    /// See [`Seen::chords`].
    chords: bool,
    /// Whether, with `flats` off, the piece could have ended flat.
    chance: bool,
    /// Whether it has one cut end (see [`Seen::one_ended`]).
    one_end: bool,
    /// Its column between points, once it's been found.
    points: Option<Option<Rails>>,
}

pub(super) fn area(pts: &[P]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| cross(pts[i], pts[(i + 1) % n])).sum::<f64>() * 0.5
}

impl Ring {
    /// `pts` without repeated points, turning the way that puts the
    /// material on the left (`outer`: anticlockwise in the plane's own
    /// sense; a hole, clockwise).
    fn new(pts: &[P], outer: bool) -> Option<Ring> {
        let mut p: Vec<P> = Vec::with_capacity(pts.len());
        for &q in pts {
            if p.last().is_none_or(|l| l.dist(q) > 1e-6) {
                p.push(q);
            }
        }
        while p.len() > 1 && p[0].dist(*p.last().unwrap()) <= 1e-6 {
            p.pop();
        }
        if p.len() < 3 {
            return None;
        }
        if (area(&p) > 0.0) != outer {
            p.reverse();
        }
        let n = p.len();
        Some(Ring {
            pts: p,
            cut: vec![false; n],
        })
    }

    fn len(&self) -> usize {
        self.pts.len()
    }

    /// The point `d` along the outline from point `i`, forward or back.
    fn along(&self, i: usize, d: f64, forward: bool) -> P {
        let n = self.len();
        let mut at = i;
        let mut left = d;
        for _ in 0..n {
            let next = if forward {
                (at + 1) % n
            } else {
                (at + n - 1) % n
            };
            let seg = self.pts[at].dist(self.pts[next]);
            if seg >= left && seg > 0.0 {
                return self.pts[at].lerp(self.pts[next], left / seg);
            }
            left -= seg;
            at = next;
        }
        self.pts[i]
    }

    /// How far the outline turns at point `i` (radians; negative: to the
    /// right, into the material: an inside corner), measured between
    /// points [`WINDOW`] either side so a corner rounded off over a few
    /// short edges still counts.
    fn turn(&self, i: usize) -> f64 {
        let v = self.pts[i];
        let (a, b) = (
            v - self.along(i, WINDOW, false),
            self.along(i, WINDOW, true) - v,
        );
        cross(a, b).atan2(a.x * b.x + a.y * b.y)
    }

    /// The outline's direction into and out of point `i` (unit vectors).
    fn directions(&self, i: usize) -> (P, P) {
        let v = self.pts[i];
        (
            (v - self.along(i, WINDOW, false)).norm(),
            (self.along(i, WINDOW, true) - v).norm(),
        )
    }

    /// Its sharp inside corners: the sharpest point of each.
    fn inside_corners(&self) -> Vec<usize> {
        let n = self.len();
        let turns: Vec<f64> = (0..n).map(|i| self.turn(i)).collect();
        let mut out = Vec::new();
        for i in 0..n {
            if turns[i] > -CORNER {
                continue;
            }
            // Not if a neighbour within the window turns more (the same
            // corner): the first of equals is the one kept.
            let mut sharpest = true;
            let mut d = 0.0;
            let mut k = i;
            while d < WINDOW {
                let next = (k + 1) % n;
                d += self.pts[k].dist(self.pts[next]);
                k = next;
                if k == i || d >= WINDOW {
                    break;
                }
                if turns[k] < turns[i] {
                    sharpest = false;
                }
            }
            let (mut d, mut k) = (0.0, i);
            while d < WINDOW {
                let prev = (k + n - 1) % n;
                d += self.pts[k].dist(self.pts[prev]);
                k = prev;
                if k == i || d >= WINDOW {
                    break;
                }
                if turns[k] <= turns[i] {
                    sharpest = false;
                }
            }
            if sharpest {
                out.push(i);
            }
        }
        out
    }
}

/// A place on a piece's outline: ring 0 is the outer one, ring k its hole
/// k − 1; the point is `t` of the way along the edge from point `edge`.
#[derive(Clone, Copy, Debug)]
struct At {
    ring: usize,
    edge: usize,
    t: f64,
    p: P,
}

/// A piece's outlines, for asking many times where a line meets them and
/// whether a place is inside.
struct Lines {
    rings: Vec<Polyline>,
    edges: Edges,
    area: Banded,
}

impl Lines {
    fn new(rings: Vec<Polyline>) -> Lines {
        let edges = Edges::new(&rings);
        let area = Banded::new(&rings, FillRule::EvenOdd);
        Lines { rings, edges, area }
    }

    /// See [`Edges::hit`].
    fn hit(&self, from: P, dir: P, reach: f64) -> Option<At> {
        let hit = self.edges.hit(&self.rings, from, dir, reach);
        hit.map(|(ring, edge, t, p)| At { ring, edge, t, p })
    }
}

impl Piece {
    fn ring(&self, k: usize) -> &Ring {
        if k == 0 {
            &self.outer
        } else {
            &self.holes[k - 1]
        }
    }

    fn rings(&self) -> impl Iterator<Item = &Ring> {
        std::iter::once(&self.outer).chain(&self.holes)
    }

    fn outlines(&self) -> Vec<Polyline> {
        self.rings().map(|r| r.pts.clone()).collect()
    }

    /// The edges of the outline that are the shape's own (not cuts).
    fn walls(&self) -> Vec<(P, P)> {
        let mut out = Vec::new();
        for r in self.rings() {
            let n = r.len();
            for i in 0..n {
                if !r.cut[i] {
                    out.push((r.pts[i], r.pts[(i + 1) % n]));
                }
            }
        }
        out
    }

    /// Whether the straight line from `a` to `b` stays in the material,
    /// touching the outline only at its ends.
    fn clear(&self, lines: &Lines, a: P, b: P) -> bool {
        let d = b - a;
        let len = d.len();
        if len < 1.0 {
            return false;
        }
        let dir = d.norm();
        // Nothing of the outline in the way…
        if lines
            .hit(a, dir, len - 1e-3)
            .is_some_and(|h| h.p.dist(b) > 1e-3 && h.p.dist(a) > 1e-3)
        {
            return false;
        }
        // …and it's material, not a hole or outside, that it crosses.
        [0.25, 0.5, 0.75]
            .iter()
            .all(|&t| lines.area.inside(a.lerp(b, t)))
    }

    /// The cuts worth trying, best first: each from a sharp inside corner,
    /// across to another, or on along one of the corner's edges (or
    /// between them) to the outline opposite.
    fn cuts(&self, chords: bool) -> Vec<(At, At)> {
        let lines = Lines::new(self.outlines());
        let mut corners: Vec<At> = Vec::new();
        for (k, r) in self.rings().enumerate() {
            for i in r.inside_corners() {
                corners.push(At {
                    ring: k,
                    edge: i,
                    t: 0.0,
                    p: r.pts[i],
                });
            }
        }
        // (rank, length, from, to): corner to corner before corner to edge.
        let mut found: Vec<(u8, f64, At, At)> = Vec::new();
        for (x, a) in corners.iter().enumerate() {
            for b in &corners[x + 1..] {
                let len = a.p.dist(b.p);
                if len <= AUTO_MAX_WIDTH && self.clear(&lines, a.p, b.p) {
                    found.push((0, len, *a, *b));
                }
            }
            let (into, out) = self.ring(a.ring).directions(a.edge);
            let between = (into - out).norm();
            for (rank, dir) in [(1, into), (1, -out), (2, between)] {
                if dir.len() < 0.5 {
                    continue;
                }
                let Some(h) = lines.hit(a.p, dir, AUTO_MAX_WIDTH) else {
                    continue;
                };
                // (One that lands on a corner is that corner's own cut.)
                if corners.iter().any(|c| c.p.dist(h.p) < 1.5) {
                    continue;
                }
                let len = a.p.dist(h.p);
                if self.clear(&lines, a.p, h.p) {
                    found.push((rank, len, *a, h));
                }
            }
            // (And, along the side of a stem that the outline comes back to
            // a little way on, if it's wanted: the cut that leaves the stem
            // straight and its other stroke ending against it.)
            if chords {
                for dir in [into, -out] {
                    if let Some(v) = self.alongside(&lines, a.p, dir) {
                        found.push((1, a.p.dist(v.p), *a, v));
                    }
                }
            }
        }
        found.sort_by(|x, y| (x.0, x.1).partial_cmp(&(y.0, y.1)).unwrap());
        // Much the same cut twice is one cut.
        let mut out: Vec<(At, At)> = Vec::new();
        for (_, _, a, b) in found {
            let same = |p: &(At, At)| {
                (p.0.p.dist(a.p) < 1.5 && p.1.p.dist(b.p) < 1.5)
                    || (p.0.p.dist(b.p) < 1.5 && p.1.p.dist(a.p) < 1.5)
            };
            if !out.iter().any(same) {
                out.push((a, b));
            }
        }
        out
    }

    /// Where the outline first comes back alongside the line from `from`
    /// along `dir`, within [`ALONGSIDE`] of it and at least [`APART`] on:
    /// the end of a cut that runs the way a stem's side does, past the
    /// notch where another stroke leaves it, to where its other side
    /// straightens again.
    fn alongside(&self, lines: &Lines, from: P, dir: P) -> Option<At> {
        if dir.len() < 0.5 {
            return None;
        }
        let mut best: Option<(f64, At)> = None;
        for (k, r) in self.rings().enumerate() {
            for (i, &p) in r.pts.iter().enumerate() {
                let (s, off) = ((p - from).dot(dir), cross(dir, p - from).abs());
                if (APART..=AUTO_MAX_WIDTH).contains(&s)
                    && off <= ALONGSIDE
                    && best.is_none_or(|(bs, _)| s < bs)
                    && self.clear(lines, from, p)
                {
                    let at = At {
                        ring: k,
                        edge: i,
                        t: 0.0,
                        p,
                    };
                    best = Some((s, at));
                }
            }
        }
        best.map(|(_, at)| at)
    }

    /// The pieces a cut from `a` to `b` leaves: two, when both ends are on
    /// the outer outline; one with a hole fewer, when it joins a hole to
    /// the outer outline or to another hole. `None` for a cut that can't
    /// be made (both ends on one hole, or a piece too small to sew).
    fn cut(&self, a: At, b: At) -> Option<Vec<Piece>> {
        let mut piece = self.clone();
        // The places as points of their rings (new points where they fall
        // inside an edge; the later one on a ring first, so the earlier
        // one's number doesn't move).
        let put = |piece: &mut Piece, at: At| -> usize {
            let r = if at.ring == 0 {
                &mut piece.outer
            } else {
                &mut piece.holes[at.ring - 1]
            };
            let n = r.len();
            if at.t < 1e-6 || r.pts[at.edge].dist(at.p) < 1e-6 {
                return at.edge;
            }
            if at.t > 1.0 - 1e-6 || r.pts[(at.edge + 1) % n].dist(at.p) < 1e-6 {
                return (at.edge + 1) % n;
            }
            r.pts.insert(at.edge + 1, at.p);
            let tag = r.cut[at.edge];
            r.cut.insert(at.edge + 1, tag);
            at.edge + 1
        };
        let (ia, ib);
        if a.ring == b.ring {
            let a_later = (a.edge, a.t) > (b.edge, b.t);
            let (later, earlier) = if a_later { (a, b) } else { (b, a) };
            let mut hi = put(&mut piece, later);
            let before = piece.ring(a.ring).len();
            let lo = put(&mut piece, earlier);
            // (A point put in at or before the later one moves it on.)
            if piece.ring(a.ring).len() > before && lo <= hi {
                hi += 1;
            }
            (ia, ib) = if a_later { (hi, lo) } else { (lo, hi) };
        } else {
            ia = put(&mut piece, a);
            ib = put(&mut piece, b);
        }
        if a.ring == b.ring {
            if a.ring != 0 || ia == ib {
                return None;
            }
            let r = &piece.outer;
            let n = r.len();
            let (lo, hi) = (ia.min(ib), ia.max(ib));
            // lo … hi and back across the cut; hi … round … lo and back.
            let one = Ring {
                pts: r.pts[lo..=hi].to_vec(),
                cut: r.cut[lo..hi]
                    .iter()
                    .copied()
                    .chain(std::iter::once(true))
                    .collect(),
            };
            let two = Ring {
                pts: r.pts[hi..n].iter().chain(&r.pts[0..=lo]).copied().collect(),
                cut: r.cut[hi..n]
                    .iter()
                    .chain(&r.cut[0..lo])
                    .copied()
                    .chain(std::iter::once(true))
                    .collect(),
            };
            if one.len() < 3
                || two.len() < 3
                || area(&one.pts) < MIN_AREA
                || area(&two.pts) < MIN_AREA
            {
                return None;
            }
            let mut out = vec![
                Piece {
                    outer: one,
                    holes: Vec::new(),
                },
                Piece {
                    outer: two,
                    holes: Vec::new(),
                },
            ];
            for h in &piece.holes {
                let k = point_inside(
                    std::slice::from_ref(&out[0].outer.pts),
                    FillRule::EvenOdd,
                    h.pts[0],
                );
                out[if k { 0 } else { 1 }].holes.push(h.clone());
            }
            return Some(out);
        }
        // Two rings into one: round the first from the cut and back to it,
        // across, round the second, and back across.
        let (first, second, (ix, iy)) = if a.ring < b.ring {
            (a.ring, b.ring, (ia, ib))
        } else {
            (b.ring, a.ring, (ib, ia))
        };
        let (x, y) = (piece.ring(first).clone(), piece.ring(second).clone());
        let round = |r: &Ring, i: usize| -> (Vec<P>, Vec<bool>) {
            let n = r.len();
            let pts: Vec<P> = (0..=n).map(|k| r.pts[(i + k) % n]).collect();
            let cut: Vec<bool> = (0..n).map(|k| r.cut[(i + k) % n]).collect();
            (pts, cut)
        };
        let (mut pts, mut cuts) = round(&x, ix);
        cuts.push(true);
        let (p2, c2) = round(&y, iy);
        pts.extend(p2);
        cuts.extend(c2);
        cuts.push(true);
        let joined = Ring { pts, cut: cuts };
        piece.holes.remove(second - 1);
        if first == 0 {
            piece.outer = joined;
        } else {
            piece.holes[first - 1] = joined;
        }
        Some(vec![piece])
    }

    /// A fingerprint of the piece: every point of its outlines, and which
    /// of their edges are cuts.
    fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.holes.len().hash(&mut h);
        for r in self.rings() {
            r.pts.len().hash(&mut h);
            for p in &r.pts {
                p.x.to_bits().hash(&mut h);
                p.y.to_bits().hash(&mut h);
            }
            r.cut.hash(&mut h);
        }
        h.finish()
    }

    /// This piece as one column, if it is one: between its two cut ends,
    /// from its one cut end to its tip, between its own two tips, or (a
    /// ring) round between its outer outline and its hole.
    /// With `turns`, a column may turn sharp corners (its stitches fanning
    /// round each); without, only straight and curving columns will do.
    fn column(&self, key: u64, turns: bool, seen: &mut Seen) -> Option<Rails> {
        let mut how = Ends {
            flats: seen.flats,
            chords: seen.chords,
            points: if seen.columns.contains_key(&key) {
                None
            } else {
                seen.points.remove(&key)
            },
            ..Ends::default()
        };
        let found = seen
            .columns
            .entry(key)
            .or_insert_with(|| self.found(&mut how));
        if how.chance {
            seen.could_be_flat.insert(key);
        }
        if how.one_end {
            seen.one_ended.insert(key);
        }
        if let Some(points) = how.points.filter(|_| how.chance) {
            seen.points.insert(key, points);
        }
        match found {
            Found::None => None,
            Found::Ring(rails) => rails.clone(),
            Found::Open {
                rails,
                valid,
                turns: corner,
            } => {
                if !turns && *corner {
                    return None;
                }
                valid.then(|| rails.clone())
            }
        }
    }

    /// What [`Piece::column`] goes by, whichever columns will do: the
    /// work of finding it, done once for a piece however often the
    /// search comes to it.
    fn found(&self, how: &mut Ends) -> Found {
        let outlines = self.outlines();
        let walls = self.walls();
        match self.holes.len() {
            0 => match self.open_column(how, &outlines, &walls) {
                Some(rails) => {
                    let rails = squared(rails);
                    let valid = valid(&rails, &outlines, &walls);
                    // (By its corner rungs alone: not the rungs square
                    // across a column [`tip_rails`] ended flat came with.)
                    let turns = turns_corner(&Rails {
                        sync: corner_rungs(&rails),
                        ..rails.clone()
                    });
                    Found::Open {
                        rails,
                        valid,
                        turns,
                    }
                }
                None => Found::None,
            },
            // (Not a ring whose stitches would lean, its outlines turning
            // corners out of step: that one is cut at the corners.)
            1 if self.rings().all(|r| !r.cut.contains(&true)) => Found::Ring(
                super::satin::auto_rails(&outlines)
                    .ok()
                    .filter(|r| lean(std::slice::from_ref(r)) <= RING_LEAN),
            ),
            _ => Found::None,
        }
    }

    fn open_column(
        &self,
        how: &mut Ends,
        outlines: &[Polyline],
        walls: &[(P, P)],
    ) -> Option<Rails> {
        let r = &self.outer;
        let n = r.len();
        // The cuts that are ends of the column: (first point, last point).
        // (Cut edges one after another are one cut while they run straight
        // on; where they turn a corner, two that meet there.)
        let dir = |a: usize, b: usize| (r.pts[b] - r.pts[a]).norm();
        let turn = |a: P, b: P| cross(a, b).atan2(a.x * b.x + a.y * b.y);
        let edge = |i: usize| dir(i, (i + 1) % n);
        let runs_on = |i: usize| {
            let next = (i + 1) % n;
            r.cut[i] && r.cut[next] && turn(edge(i), edge(next)).abs() < END_TURN
        };
        let mut ends: Vec<(usize, usize)> = Vec::new();
        for i in 0..n {
            if !r.cut[i] || runs_on((i + n - 1) % n) {
                continue;
            }
            let mut j = i;
            let mut steps = 0;
            while runs_on(j) {
                j = (j + 1) % n;
                steps += 1;
                if steps > n {
                    return None;
                }
            }
            // The cut is from point i to the point after edge j.
            let j = (j + 1) % n;
            // The outline turns onto the cut and off it again, or the cut
            // lies along the column's side.
            let before = edge((i + n - 1) % n);
            let after = edge(j);
            let face = (r.pts[j] - r.pts[i]).norm();
            if turn(before, face) > END_TURN && turn(face, after) > END_TURN {
                ends.push((i, j));
            }
        }
        // The outline from point `from` on to point `to`.
        let path = |from: usize, to: usize| -> Polyline {
            let mut out = vec![r.pts[from]];
            let mut k = from;
            while k != to {
                k = (k + 1) % n;
                out.push(r.pts[k]);
            }
            out
        };
        match ends.as_slice() {
            [] => {
                // (Flat ends only for a piece with at most one cut along
                // its side: a column that two others end against, a
                // t's crossbar, is the middle of a letter, and where it
                // ends the thread leaves the letter is the planner's to
                // choose from the columns as they were.)
                let cuts = (0..n).filter(|&i| r.cut[i] && !r.cut[(i + n - 1) % n]).count();
                how.chance |= !how.flats && cuts <= 1 && squarely_flat(&r.pts) >= 2;
                tip_rails(&r.pts, how.flats && cuts <= 1, &mut how.points, outlines, walls)
            }
            &[(i, j)] => {
                how.one_end = true;
                // From the cut's far point round to its near one, with the
                // column's other end somewhere between: a flat end (an edge
                // between two corners) or a point, whichever makes the
                // narrowest column.
                let whole = path(j, i);
                let rails = |a: &[P], b: &[P]| Rails {
                    a: a.to_vec(),
                    b: b.iter().rev().copied().collect(),
                    closed: false,
                    sync: Vec::new(),
                };
                let mut tries: Vec<Rails> = Vec::new();
                let m = whole.len();
                for k in 1..m.saturating_sub(2) {
                    let d = |a: usize, b: usize| (whole[b] - whole[a]).norm();
                    let turn = |a: P, b: P| cross(a, b).atan2(a.x * b.x + a.y * b.y);
                    if whole[k].dist(whole[k + 1]) <= AUTO_MAX_WIDTH
                        && turn(d(k - 1, k), d(k, k + 1)) > END_TURN
                        && turn(d(k, k + 1), d(k + 1, k + 2)) > END_TURN
                    {
                        tries.push(rails(&whole[..=k], &whole[k + 1..]));
                    }
                }
                let flat = tries.len();
                let step = (polyline_length(&whole) / 200.0).max(1.0);
                let pts = crate::geom::resample_keep_corners(&whole, step);
                for k in 1..pts.len().saturating_sub(1) {
                    tries.push(rails(&pts[..=k], &pts[k..]));
                }
                narrowest(tries, flat, outlines, walls).map(|r| {
                    if how.chords {
                        squarer(r, outlines, walls)
                    } else {
                        r
                    }
                })
            }
            &[(i, j), (k, l)] => {
                let a = path(j, k);
                let b: Polyline = path(l, i).into_iter().rev().collect();
                Some(Rails {
                    a,
                    b,
                    closed: false,
                    sync: Vec::new(),
                })
            }
            _ => None,
        }
    }
}

/// Rungs for a column that turns sharp corners, so its stitches stay
/// square to it along the straights and fan only round each corner: at an
/// inside corner, the places on the far rail square across from it, on the
/// way in and on the way out. (Without them each rail is followed in
/// proportion to its length, and a corner slants every stitch before it.)
fn corner_rungs(r: &Rails) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (near, far, swap) in [(&r.a, &r.b, false), (&r.b, &r.a, true)] {
        let far_arc = satin::Arc::new(far);
        let mut arc = 0.0;
        for k in 1..near.len().saturating_sub(1) {
            arc += near[k - 1].dist(near[k]);
            let (d1, d2) = (
                (near[k] - near[k - 1]).norm(),
                (near[k + 1] - near[k]).norm(),
            );
            if cross(d1, d2).atan2(d1.x * d2.x + d1.y * d2.y).abs() < CORNER {
                continue;
            }
            // Square across from the corner, by the leg before it and by
            // the leg after: the nearer of the two sides each time (which
            // side, and how far along the far rail).
            let across = |d: P| -> Option<(P, f64)> {
                [P::new(-d.y, d.x), P::new(d.y, -d.x)]
                    .into_iter()
                    .filter_map(|n| far_arc.ray(near[k], n).map(|(s, t)| (s, n, t)))
                    .filter(|(s, _, _)| *s <= AUTO_MAX_WIDTH * 1.2)
                    .min_by(|x, y| x.0.total_cmp(&y.0))
                    .map(|(_, n, t)| (n, t))
            };
            // The far rail's direction a little way along it.
            let far_dir = |t: f64| {
                (far_arc.at(t + 2.0) - far_arc.at((t - 2.0).max(0.0))).norm()
            };
            if let (Some((n1, t1)), Some((_, t2))) = (across(d1), across(d2))
                && t2 > t1 + 1.0
                // An inside corner: the rail turns away from the far rail.
                // (A corner of the column's own end turns toward it.)
                && cross(d1, n1) * cross(d1, d2) < 0.0
                // And the column turns there: the far rail too, between the
                // two places across from the corner. (Not where the near
                // rail only bulges toward it and back, a counter running
                // into a stem: that side straight, the stitches square to
                // it.)
                && {
                    let (u, v) = (far_dir(t1), far_dir(t2));
                    cross(u, v).atan2(u.dot(v)).abs() > CORNER * 0.5
                }
            {
                let pair = |near_arc: f64, far_arc: f64| {
                    if swap {
                        (far_arc, near_arc)
                    } else {
                        (near_arc, far_arc)
                    }
                };
                out.push(pair(arc - 0.25, t1));
                out.push(pair(arc + 0.25, t2));
            }
        }
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    // In step along both rails, or not a rung.
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (a, b) in out {
        if kept.last().is_none_or(|l| a > l.0 + 0.1 && b > l.1 + 0.1) {
            kept.push((a, b));
        }
    }
    kept
}

/// How far apart (units) the rungs [`ray_rungs`] sets are along a side.
const RAY: f64 = 5.0;

/// Rungs square across a column from each of its sides: from a point every
/// [`RAY`] units along one, where the line square to it meets the other.
/// (In step along both rails, or not a rung.)
fn ray_rungs(r: &Rails) -> Vec<(f64, f64)> {
    let (la, lb) = (polyline_length(&r.a), polyline_length(&r.b));
    let (arc_a, arc_b) = (satin::Arc::new(&r.a), satin::Arc::new(&r.b));
    let mut found: Vec<(f64, f64)> = Vec::new();
    for (far, swap, len, arc) in [(&arc_b, false, la, &arc_a), (&arc_a, true, lb, &arc_b)] {
        let mut s = RAY;
        while s < len - RAY {
            let p = arc.at(s);
            let d = (arc.at((s + 1.5).min(len)) - arc.at((s - 1.5).max(0.0))).norm();
            let hit = [d.perp(), -d.perp()]
                .into_iter()
                .filter_map(|n| far.ray(p, n))
                .filter(|h| h.0 <= AUTO_MAX_WIDTH * 1.2)
                .min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, t)) = hit {
                found.push(if swap { (t, s) } else { (s, t) });
            }
            s += RAY;
        }
    }
    found.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (a, b) in found {
        if a > RAY * 0.5
            && b > RAY * 0.5
            && a < la - RAY * 0.5
            && b < lb - RAY * 0.5
            && kept.last().is_none_or(|l| a > l.0 + 1.0 && b > l.1 + 1.0)
        {
            kept.push((a, b));
        }
    }
    kept
}

/// `rails` with rungs square across it (see [`ray_rungs`]), where that
/// leaves its stitches leaning clearly less and still inside the shape: a
/// column that runs the length of a stem and round a bowl, whose sides
/// differ in length, would lean all the way along it with its rungs only
/// where its corners are.
fn squarer(rails: Rails, outlines: &[Polyline], walls: &[(P, P)]) -> Rails {
    let mut square = rails.clone();
    square.sync = ray_rungs(&rails);
    let lean_of = |r: &Rails| lean(std::slice::from_ref(r));
    if valid(&square, outlines, walls) && lean_of(&square) + SQUARER < lean_of(&rails) {
        square
    } else {
        rails
    }
}

/// How far a column that ends against a straight one's side is carried
/// on into it, units: its last stitches are sewn under the stem.
const ENTER: f64 = 10.0;
/// How far inside the stem the last row of a column carried on under it lies, at
/// the least, units: [`ENTER`] along a way at least 45° off the stem's side
/// ([`ENTER_COS`]) is 7.1 deep. A column that ends deeper than this in another
/// is sewn under it already (the planner adds no row to lap it).
pub(crate) const BURIED: f64 = 0.7 * ENTER;
/// The most the way a column runs may lie along the stem's side (cosine
/// of 45°) for it to be carried on under it.
const ENTER_COS: f64 = 0.7;
/// A row of a column is square across it when its cosine with the way the
/// column runs is under this; and how far back from its end the last such
/// row is looked for (units).
const SQUARE_ROW: f64 = 0.3;
const SQUARE_REACH: f64 = 40.0;
/// How much a stem's side may turn where another column ends on it for
/// the stem to be straight there (radians), and how far back from the end
/// of the cut that is looked at (units).
const STRAIGHT_SIDE: f64 = 0.45;
const STRAIGHT_FROM: f64 = 20.0;

/// `line` as far as arc `arc` (`at`, the point there), then straight on to
/// `to`.
fn run_on(line: &[P], arc: f64, at: P, to: P) -> Polyline {
    let mut out: Polyline = Vec::new();
    let mut gone = 0.0;
    for (k, &p) in line.iter().enumerate() {
        if k > 0 {
            gone += p.dist(line[k - 1]);
        }
        if gone >= arc - 1e-9 {
            break;
        }
        out.push(p);
    }
    if out.last().is_none_or(|l| l.dist(at) > 1e-9) {
        out.push(at);
    }
    out.push(to);
    out
}

/// The last end of column `k` made square and carried on under the straight
/// side of another that it ends against (a bowl or an arch leaving a stem).
///
/// Its end is the cut along the stem's side, and the stitches turn round
/// to lie along it over the column's last stretch: they fan in to the
/// cut's corner, a pile of needle points on the notch with the stem's
/// own. The column stops instead at its last row that's still square
/// across it, and is carried on from there, rows parallel, past the cut and
/// [`ENTER`] more into the stem.
///
/// The two overlap by that much, and either may be sewn last: the stem over
/// the end carried under it, or the stroke after the stem, its first rows on
/// top of the stem's. The planner chooses by where the letter then ends
/// (beside the next letter, for an exit); the rows are the same either way.
///
/// `None` where the end is square already (an arm against its stem), or
/// the cut isn't along a straight side of another column, or the way on
/// would leave the shape.
fn stem_end(comp: &[Polyline], columns: &[Rails], k: usize) -> Option<Rails> {
    let r = &columns[k];
    let (pa, pb) = (*r.a.last()?, *r.b.last()?);
    if r.closed || r.a.len() < 2 || r.b.len() < 2 || pa.dist(pb) < 1.0 {
        return None;
    }
    let chord = (pb - pa).norm();
    // The cut is a stretch of another column's side, that runs straight
    // into it.
    let straight = columns.iter().enumerate().any(|(j, o)| {
        j != k
            && !o.closed
            && [&o.a, &o.b].iter().any(|side| {
                side.windows(2).enumerate().any(|(i, w)| {
                    let on = (w[0].dist(pa) < 0.5 && w[1].dist(pb) < 0.5)
                        || (w[0].dist(pb) < 0.5 && w[1].dist(pa) < 0.5);
                    on && side[..=i]
                        .iter()
                        .rev()
                        .find(|q| q.dist(w[0]) >= STRAIGHT_FROM)
                        .is_some_and(|&q| {
                            let (into, onto) = ((w[0] - q).norm(), (w[1] - w[0]).norm());
                            cross(into, onto).atan2(into.dot(onto)).abs() < STRAIGHT_SIDE
                        })
                })
            })
    });
    if !straight {
        return None;
    }
    let rows = pairs(r, 3.0);
    let n = rows.len();
    if n < 6 {
        return None;
    }
    let mid = |k: usize| rows[k].0.lerp(rows[k].1, 0.5);
    let cos = |k: usize| {
        let along = (mid(k + 1) - mid(k - 1)).norm();
        (rows[k].1 - rows[k].0).norm().dot(along).abs()
    };
    // (Square at its end already: left as it is. Else, the last row
    // that's square.)
    if cos(n - 2) < SQUARE_ROW {
        return None;
    }
    let last = (1..n - 1).rev().find(|&k| cos(k) < SQUARE_ROW)?;
    if mid(last).dist(mid(n - 1)) > SQUARE_REACH {
        return None;
    }
    let (a, b) = rows[last];
    let d = (mid(last + 1) - mid(last - 1)).norm();
    // (Not one that leaves the stem at a slant, a diagonal: carried on
    // under the stem it would run on into it, the way the stem does.)
    if d.dot(chord).abs() > ENTER_COS {
        return None;
    }
    // How far on the cut is, the way the column runs, and ENTER more: as
    // far as the shape goes.
    let c = cross(d, chord);
    if c.abs() < 1e-9 {
        return None;
    }
    let reach = cross(pa - mid(last), chord) / c;
    if reach <= 0.0 {
        return None;
    }
    let inside = |p: P| point_inside(comp, FillRule::EvenOdd, p);
    let mut on = reach + ENTER;
    while on >= reach
        && !(0..=4).all(|i| inside((a + d * on).lerp(b + d * on, f64::from(i) / 4.0)))
    {
        on -= 1.0;
    }
    if on < reach {
        return None;
    }
    let (arc_a, arc_b) = (crate::design::nearest_along(&r.a, a).1, crate::design::nearest_along(&r.b, b).1);
    let mut sync: Vec<(f64, f64)> = r
        .sync
        .iter()
        .copied()
        .filter(|&(sa, sb)| sa < arc_a - 1.0 && sb < arc_b - 1.0)
        .collect();
    sync.push((arc_a, arc_b));
    Some(Rails {
        a: run_on(&r.a, arc_a, a, a + d * on),
        b: run_on(&r.b, arc_b, b, b + d * on),
        closed: false,
        sync,
    })
}

/// `columns` with each end that meets the straight side of another made
/// square and carried on into it (see [`stem_end`]; the order they're sewn in
/// is the planner's), where that leaves no more of its stitches astray or the
/// shape's cloth bare; and how many ends were.
fn stem_over(comp: &[Polyline], mut columns: Vec<Rails>) -> (Vec<Rails>, usize) {
    let mut made = 0;
    let mut grid: Option<BareGrid> = None;
    let mut cur_bare: Option<usize> = None;
    for k in 0..columns.len() {
        let mut base_astray: Option<usize> = None;
        for turned in [false, true] {
            let flip = |r: &Rails| if turned { satin::reversed(r) } else { r.clone() };
            let mut trial = columns.clone();
            trial[k] = flip(&columns[k]);
            let Some(now) = stem_end(comp, &trial, k) else {
                continue;
            };
            trial[k] = flip(&now);
            let old_astray = *base_astray.get_or_insert_with(|| astray(comp, &columns[k]));
            let new_astray = astray(comp, &trial[k]);
            if new_astray > old_astray {
                continue;
            }
            let g = grid.get_or_insert_with(|| BareGrid::new(comp));
            let old_bare = *cur_bare.get_or_insert_with(|| g.bare_sewn(&columns));
            let new_bare = g.bare_sewn(&trial);
            if new_bare <= old_bare + 1 {
                columns = trial;
                base_astray = Some(new_astray);
                cur_bare = Some(new_bare);
                made += 1;
            }
        }
    }
    (columns, made)
}

/// `rails` with the rungs its corners want.
fn squared(mut rails: Rails) -> Rails {
    // (Rungs it came with are kept: those of a column [`tip_rails`] ended
    // flat, whose sides differ in length.)
    if rails.sync.is_empty() {
        rails.sync = corner_rungs(&rails);
    }
    rails
}

/// Whether a column's stitches stay inside the shape, aren't too wide and
/// each cross one stroke of it: what an automatic satin has to be.
/// (`walls`: the shape's own outline, without the cuts made in it.)
pub(super) fn valid(rails: &Rails, outlines: &[Polyline], walls: &[(P, P)]) -> bool {
    sewable(rails, outlines, walls, 0, 12.0)
}

/// [`valid`], for a column known to be one stroke. It forgives `spare`
/// stitches that span a notch besides the few any column may have: a
/// stroke that ends in a ball has one where the ball joins it, and the
/// stitches across the ball pass it, however short the stroke. And its
/// stitches may be as long as `swell` (units) however thin it is elsewhere:
/// a hairline widens where it runs into a point or takes a corner.
pub(super) fn sewable(
    rails: &Rails,
    outlines: &[Polyline],
    walls: &[(P, P)],
    spare: usize,
    swell: f64,
) -> bool {
    let ps = pairs(rails, VALID_STEP);
    if ps.len() < 2 {
        return false;
    }
    let widths: Vec<f64> = ps.iter().map(|&(a, b)| a.dist(b)).collect();
    if widths.iter().any(|&w| w > AUTO_MAX_WIDTH) {
        return false;
    }
    // A column is about as wide all along: a stitch several times the
    // usual length is one side doubling back on itself (round a branch
    // that should have been cut off), not a wide place.
    let mut sorted = widths.clone();
    sorted.sort_by(f64::total_cmp);
    let (median, widest) = (sorted[sorted.len() / 2], sorted[sorted.len() - 1]);
    if widest > (median * 3.0).max(swell) {
        return false;
    }
    // A stitch across a stroke is as long as the stroke is thick, so its
    // middle is half its length from the outline. One whose middle is much
    // nearer the outline than that spans two strokes and the notch between
    // them (a tail and the stem it leaves): not a column. (Not counting
    // the stitches within half a width of the column's own ends, which
    // are that near the outline there. Nor those too short for it to
    // matter.)
    let near_walls = Boxes::new(
        walls
            .chunks(WALL_RUN)
            .map(|run| near::within(run.iter().flat_map(|(p, q)| [p, q])))
            .collect(),
    );
    let spans_notch = |k: usize| {
        let (w, mid) = (widths[k], ps[k].0.lerp(ps[k].1, 0.5));
        let mut spans = false;
        near_walls.each(
            |b| near::off(b, mid) <= w / 3.6 + 1e-6,
            |run| {
                let from = run * WALL_RUN;
                let run = &walls[from..(from + WALL_RUN).min(walls.len())];
                spans = spans
                    || run.iter().any(|&(p, q)| {
                        w > super::skeleton::nearest_on(p, q, mid).1.dist(mid) * 3.6
                    });
            },
        );
        spans
    };
    let margin = (median * 0.5 / 8.0).ceil() as usize + 1;
    let spans = (margin..ps.len().saturating_sub(margin))
        .filter(|&k| widths[k] > 6.0 && spans_notch(k))
        .count();
    if spans.saturating_sub(spare) as f64 > ps.len() as f64 * 0.1 {
        return false;
    }
    // (The first and last stitch lie along the column's ends: on the
    // outline, neither in nor out.)
    let area = Banded::new(outlines, FillRule::EvenOdd);
    let bad = (1..ps.len() - 1)
        .filter(|&k| {
            let (a, b) = ps[k];
            widths[k] > 1.0 && [0.25, 0.5, 0.75].iter().any(|&t| !area.inside(a.lerp(b, t)))
        })
        .count();
    (bad as f64) <= ps.len() as f64 * 0.06
}

/// How many of a shape's own edges [`sewable`] passes over together, where
/// they're all too far from a stitch.
const WALL_RUN: usize = 8;

/// The narrowest of `tries` that's a column. The first `flat` of them end
/// square (not at a point): preferred unless a pointed one is clearly
/// narrower.
fn narrowest(
    tries: Vec<Rails>,
    flat: usize,
    outlines: &[Polyline],
    walls: &[(P, P)],
) -> Option<Rails> {
    let mut ranked: Vec<(f64, usize)> = tries
        .iter()
        .enumerate()
        .map(|(k, rails)| {
            let (la, lb) = (polyline_length(&rails.a), polyline_length(&rails.b));
            // (Sides too unlike each other aren't the two sides of a column.)
            if la.min(lb) < la.max(lb) * 0.45 {
                return (f64::INFINITY, k);
            }
            let ps = pairs(rails, (la.max(lb) / 24.0).max(1.0));
            let w = ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64;
            (if k < flat { w * 0.8 } else { w }, k)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut tries: Vec<Option<Rails>> = tries.into_iter().map(Some).collect();
    ranked
        .into_iter()
        .take(8)
        .filter(|(w, _)| w.is_finite())
        .filter_map(|(_, k)| tries[k].take())
        .map(squared)
        .find(|rails| valid(rails, outlines, walls))
}

/// A column for a ring with no cuts: split at its tips as ever, or (a
/// stroke that curls round, whose tips are near each other) at the pair of
/// points that makes the narrowest column.
fn point_rails(ring: &[P], outlines: &[Polyline], walls: &[(P, P)]) -> Option<Rails> {
    if let Some(r) = split_at_tips(ring).filter(|r| valid(r, outlines, walls)) {
        return Some(r);
    }
    let mut closed = ring.to_vec();
    closed.push(ring[0]);
    let step = (polyline_length(&closed) / 96.0).max(1.0);
    let mut pts = crate::geom::resample_keep_corners(&closed, step);
    pts.pop();
    let n = pts.len();
    if n < 8 {
        return None;
    }
    narrowest_splits(&pts, AUTO_MAX_WIDTH + VALID_STEP)
        .into_iter()
        .map(|(_, i, j)| split_between(&pts, i, j))
        .find(|rails| valid(rails, outlines, walls))
}

/// The ring `pts` as a column from point `i` to point `j`: one side the
/// way round from `i` to `j`, the other the other way round.
fn split_between(pts: &[P], i: usize, j: usize) -> Rails {
    let n = pts.len();
    let a: Polyline = (i..=j).map(|k| pts[k]).collect();
    let b: Polyline = (0..=(n - j + i)).map(|k| pts[(i + n - k) % n]).collect();
    Rails {
        a,
        b,
        closed: false,
        sync: Vec::new(),
    }
}

/// The twelve narrowest columns the ring `pts` can be split into at two of
/// its points: (mean width, the points), narrowest first.
///
/// Of those no wider than `limit`, that is: any wider one may be left out.
/// (A wide lump, most of what a jagged shape is cut into, has no column
/// narrow enough to sew, and ranking the ones too wide took seconds.)
fn narrowest_splits(pts: &[P], limit: f64) -> Vec<(f64, usize, usize)> {
    let n = pts.len();
    // How wide the column split at `i` and `j` is, across: the mean over a
    // dozen places along it (none for one whose sides are too unlike).
    let width = |i: usize, j: usize| -> Option<f64> {
        let rails = split_between(pts, i, j);
        let (la, lb) = (polyline_length(&rails.a), polyline_length(&rails.b));
        if la.min(lb) < la.max(lb) * 0.45 {
            return None;
        }
        let ps = pairs(&rails, la.max(lb) / 12.0);
        Some(ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64)
    };
    // Every pair of points is a candidate, and measuring one walks the whole
    // outline: for a traced shape of a thousand points that was half a
    // million walks, a minute of planning for one object. So each is first
    // measured roughly, from one table of distances round the ring (the same
    // places across, found by looking them up), and only the narrowest few
    // are measured for real. The rough figure is the real one to within
    // rounding, except where noted (`sure`): those are all measured.
    //
    // Nor is the rough figure worked out for every pair. An end moved some
    // way along the ring moves each place across by no more than that at
    // the two sides together, so the mean width changes by no more than the
    // ends have moved: one pair found far too wide rules out those near it
    // (`low`). A zig-zagged edge had a few hundred such rings tried, 70,000
    // pairs each, for seconds of planning.
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0);
    for k in 0..n {
        cum.push(cum[k] + pts[k].dist(pts[(k + 1) % n]));
    }
    let round = cum[n];
    if !round.is_finite() || round <= 0.0 {
        return Vec::new();
    }
    let at = |s: f64| -> P {
        // (`s.rem_euclid(round)`, to the bit: never as much as a round off.)
        let s = if s < 0.0 { s + round } else { s };
        let k = cum.partition_point(|&c| c <= s).clamp(1, n);
        let seg = cum[k] - cum[k - 1];
        let t = if seg > 1e-12 { (s - cum[k - 1]) / seg } else { 0.0 };
        pts[k - 1].lerp(pts[k % n], t)
    };
    const MARGIN: f64 = 1e-6;
    // The twelve narrowest are tried: these are surely among the `KEEP`
    // narrowest by the rough figure. Track the `KEEP`-th smallest rough
    // width online so large rings don't allocate O(n^2) candidate memory.
    const KEEP: usize = 64;
    #[derive(Clone, Copy)]
    struct OrdF64(f64);
    impl PartialEq for OrdF64 {
        fn eq(&self, other: &Self) -> bool {
            self.0.to_bits() == other.0.to_bits()
        }
    }
    impl Eq for OrdF64 {}
    impl PartialOrd for OrdF64 {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for OrdF64 {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.0.total_cmp(&other.0)
        }
    }
    let mut top: std::collections::BinaryHeap<OrdF64> =
        std::collections::BinaryHeap::with_capacity(KEEP + 1);
    let mut cut = limit * (1.0 + MARGIN) + 1e-9;
    // (Cleared out when it's twice what it was left at: on a regular ring
    // whole rows of pairs tie, and can't be, however often it's tried.)
    let mut clear_at = KEEP * 8;
    // (Rough width, whether it can be relied on, the pair.)
    let mut rough: Vec<(f64, bool, usize, usize)> = Vec::new();
    // What the rough width is at least, as last found for each `j` (at an
    // earlier `i`), with the number of steps it's for: less how far `i` has
    // come since, it still is. (Kept with `cum[i]` added, so there's only
    // the new one to take off; `slack` is far more than the rounding of it.)
    let mut above: Vec<(usize, f64)> = vec![(0, 0.0); n];
    let slack = round * 1e-9;
    for i in 0..n {
        // (The same along the row, from one `j` to the next.)
        let mut before: (usize, f64) = (0, 0.0);
        for j in i + 2..n {
            let la = cum[j] - cum[i];
            let lb = round - la;
            let (lo, hi) = (la.min(lb), la.max(lb));
            if hi <= 0.0 || lo < hi * 0.45 * (1.0 - MARGIN) {
                continue;
            }
            // As `pairs` places them: `m` equal steps along, each side
            // followed in proportion (the first and last are the two ends,
            // no width at all).
            let mean = |m: usize| -> f64 {
                let sum: f64 = (1..m)
                    .map(|k| {
                        let t = k as f64 / m as f64;
                        at(cum[i] + la * t).dist(at(cum[i] - lb * t))
                    })
                    .sum();
                sum / (m + 1) as f64
            };
            let steps = (la + lb) * 0.5 / (hi / 12.0);
            let whole = steps.round();
            // Not to be relied on: sides so nearly 0.45 of each other that
            // rounding decides whether it counts, or a number of steps so
            // nearly whole that rounding decides how many there are.
            let sure = lo >= hi * 0.45 * (1.0 + MARGIN) && (steps - whole).abs() > MARGIN;
            if !sure {
                rough.push((0.0, false, i, j));
                continue;
            }
            let m = steps.ceil().max(1.0) as usize;
            let mut low = 0.0f64;
            if above[j].0 == m {
                low = low.max(above[j].1 - cum[i]);
            }
            if before.0 == m {
                low = low.max(before.1 - cum[j]);
            }
            let w = if low > cut + slack { low } else { mean(m) };
            above[j] = (m, w + cum[i]);
            before = (m, w + cum[j]);
            if low > cut + slack {
                continue;
            }
            if top.len() < KEEP {
                top.push(OrdF64(w));
                if top.len() == KEEP {
                    cut = cut.min(top.peek().unwrap().0 * (1.0 + MARGIN) + 1e-9);
                }
            } else if w < top.peek().unwrap().0 {
                top.pop();
                top.push(OrdF64(w));
                cut = cut.min(top.peek().unwrap().0 * (1.0 + MARGIN) + 1e-9);
            }
            if w <= cut {
                rough.push((w, true, i, j));
                if rough.len() >= clear_at {
                    rough.retain(|&(rw, rs, _, _)| !rs || rw <= cut);
                    clear_at = (rough.len() * 2).max(KEEP * 8);
                }
            }
        }
    }
    // (In the order they'd have been measured in, which settles a tie.)
    let mut ranked: Vec<(f64, usize, usize)> = rough
        .into_iter()
        .filter(|&(w, sure, _, _)| !sure || w <= cut)
        .filter_map(|(_, _, i, j)| width(i, j).map(|w| (w, i, j)))
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked.truncate(12);
    ranked
}

/// [`narrowest_splits`] as it was first written, every pair measured in
/// full: what the quicker one is held to.
#[cfg(test)]
fn narrowest_splits_in_full(pts: &[P]) -> Vec<(f64, usize, usize)> {
    let n = pts.len();
    let mut ranked: Vec<(f64, usize, usize)> = Vec::new();
    for i in 0..n {
        for j in i + 2..n {
            let rails = split_between(pts, i, j);
            let (la, lb) = (polyline_length(&rails.a), polyline_length(&rails.b));
            if la.min(lb) < la.max(lb) * 0.45 {
                continue;
            }
            let ps = pairs(&rails, la.max(lb) / 12.0);
            let w = ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64;
            ranked.push((w, i, j));
        }
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked.truncate(12);
    ranked
}

/// Whether a column leaves its end square, its rails (taken from that
/// end) running off at right angles to the end rung: within
/// [`SQUARE_END`]. Not the slanted cut that ends a c, an e or an s,
/// whose rung is only the nearer of two corners.
fn leaves_square(a: impl Iterator<Item = P>, b: impl Iterator<Item = P>) -> bool {
    let (a, b): (Vec<P>, Vec<P>) = (a.collect(), b.collect());
    let (edge, half) = ((b[0] - a[0]).norm(), a[0].dist(b[0]) * 0.5);
    // The way a rail runs on over half the rung's length.
    let run = |v: &[P]| (*v.iter().find(|q| q.dist(v[0]) >= half).unwrap_or(&v[0]) - v[0]).norm();
    let axis = run(&a) + run(&b);
    axis.len() > 1e-6 && axis.norm().dot(edge).abs() <= SQUARE_END
}

/// The edges of `ring` that a column could end on: short ones between two
/// corners, where the outline turns in on the letter at both ends.
fn flat_edges(ring: &[P]) -> Vec<usize> {
    let m = ring.len();
    let turn = |a: P, b: P| cross(a, b).atan2(a.x * b.x + a.y * b.y);
    let dir = |k: usize| (ring[(k + 1) % m] - ring[k]).norm();
    (0..m)
        .filter(|&k| {
            ring[k].dist(ring[(k + 1) % m]) <= AUTO_MAX_WIDTH
                && turn(dir((k + m - 1) % m), dir(k)) > END_TURN
                && turn(dir(k), dir((k + 1) % m)) > END_TURN
        })
        .collect()
}

/// How many of `ring`'s flat edges its outline leaves square, both ways
/// (see [`leaves_square`]): the ends a flat-ended column could have. Fewer
/// than two and [`flat_rails`] has nothing to find, which is told far
/// sooner than by looking.
fn squarely_flat(ring: &[P]) -> usize {
    let m = ring.len();
    flat_edges(ring)
        .into_iter()
        .filter(|&e| {
            leaves_square(
                (0..m).map(|k| ring[(e + 1 + k) % m]),
                (0..m).map(|k| ring[(e + m - k) % m]),
            )
        })
        .count()
}

/// A column for a ring with no cuts, between two flat ends: edges between
/// two corners (where the outline turns in on the letter at both ends)
/// that the column leaves square, as the tops of a u's stems are. The pair
/// that makes the narrowest column. Its rungs are square across it, as
/// it's sewn: a stroke whose sides differ in length (a u's, the inner
/// rail shorter than the outer) fans where its rails are followed in
/// proportion, and isn't a column without them.
fn flat_rails(ring: &[P], outlines: &[Polyline], walls: &[(P, P)]) -> Option<Rails> {
    let m = ring.len();
    let flat = flat_edges(ring);
    // The column from flat edge i to flat edge j: its first rung edge i,
    // its last edge j. Check length balance and squareness before paying for
    // `satin::squared`.
    let mut ranked: Vec<(f64, Rails)> = Vec::new();
    for (x, &i) in flat.iter().enumerate() {
        for &j in &flat[x + 1..] {
            if j < i + 2 || j - i > m - 2 {
                continue;
            }
            let raw = Rails {
                a: (i + 1..=j).map(|k| ring[k]).collect(),
                b: (0..m - j + i).map(|k| ring[(i + m - k) % m]).collect(),
                closed: false,
                sync: Vec::new(),
            };
            let (la, lb) = (polyline_length(&raw.a), polyline_length(&raw.b));
            if la.min(lb) < la.max(lb) * 0.45
                || !leaves_square(raw.a.iter().copied(), raw.b.iter().copied())
                || !leaves_square(raw.a.iter().rev().copied(), raw.b.iter().rev().copied())
            {
                continue;
            }
            let rails = satin::squared(&squared(raw));
            let ps = pairs(&rails, la.max(lb) / 12.0);
            let w = ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64;
            ranked.push((w, rails));
        }
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked
        .into_iter()
        .take(12)
        .map(|(_, rails)| rails)
        .find(|rails| valid(rails, outlines, walls))
}

/// A column for a ring with no cuts: between its tips, or between flat
/// ends where that's clearly squarer (a u comes to a point a little below
/// each flat top, and its stitches fan from there).
fn tip_rails(
    ring: &[P],
    flats: bool,
    points: &mut Option<Option<Rails>>,
    outlines: &[Polyline],
    walls: &[(P, P)],
) -> Option<Rails> {
    let points = points
        .get_or_insert_with(|| point_rails(ring, outlines, walls))
        .clone();
    let Some(flat) = flats.then(|| flat_rails(ring, outlines, walls)).flatten() else {
        return points;
    };
    let flat_lean = lean(std::slice::from_ref(&flat));
    match points {
        Some(p) if flat_lean >= lean(&[satin::squared(&squared(p.clone()))]) * FLAT_SQUARER => Some(p),
        _ => Some(flat),
    }
}

/// The columns `piece` can be sewn as, cutting it up to `depth` more times
/// (`turns`: see [`Piece::column`]).
fn solve(
    piece: &Piece,
    depth: usize,
    budget: &mut usize,
    turns: bool,
    seen: &mut Seen,
) -> Option<Vec<Rails>> {
    if *budget == 0 || seen.work > MAX_RAIL_WORK {
        return None;
    }
    *budget -= 1;
    // Each corner and each rung may probe the entire opposite rail.
    // Stop searching at a deterministic work limit, preserving any valid
    // solution already found (otherwise the caller reports a fill).
    let key = piece.key();
    if !seen.columns.contains_key(&key) {
        let vertices: usize = piece.rings().map(|r| r.pts.len()).sum();
        let samples = piece.rings().map(|r| crate::geom::polyline_length(&r.pts)).sum::<f64>()
            / satin::SQUARE_STEP;
        let cost = vertices.saturating_mul(vertices.saturating_add(samples as usize));
        seen.work = seen.work.saturating_add(cost);
        if seen.work > MAX_RAIL_WORK {
            *budget = 0;
            return None;
        }
    }
    if let Some(rails) = piece.column(key, turns, seen) {
        return Some(vec![rails]);
    }
    if depth == 0 {
        return None;
    }
    let seen_chords = seen.chords;
    let cuts = seen
        .cuts
        .entry(key)
        .or_insert_with(|| std::rc::Rc::new(piece.cuts(seen_chords)))
        .clone();
    let mut tried = 0;
    for (k, &(a, b)) in cuts.iter().enumerate() {
        let Some(pieces) = seen
            .pieces
            .entry((key, k))
            .or_insert_with(|| piece.cut(a, b).map(std::rc::Rc::new))
            .clone()
        else {
            continue;
        };
        tried += 1;
        if tried > TRIES {
            break;
        }
        let mut all = Vec::new();
        let mut ok = true;
        for p in pieces.iter() {
            match solve(p, depth - 1, budget, turns, seen) {
                Some(rails) => all.extend(rails),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some(all);
        }
    }
    None
}

/// Whether a column turns a corner: one of its corner rungs (see
/// [`corner_rungs`]) is away from its ends. A kink in an outline within
/// [`END_KINK`] of the end of a column (where a cut meets it, a point or
/// two from a corner of the shape's own) is part of the end, not a
/// corner the column turns.
fn turns_corner(r: &Rails) -> bool {
    let (la, lb) = (polyline_length(&r.a), polyline_length(&r.b));
    r.sync
        .iter()
        .any(|&(sa, sb)| sa > END_KINK && sa < la - END_KINK && sb > END_KINK && sb < lb - END_KINK)
}

/// See [`turns_corner`] (units).
const END_KINK: f64 = 4.0;

/// Whether the one column a shape was taken for (see
/// [`super::satin::auto_rails`]) is fit to sew as it is: its stitches each
/// cross one stroke, and none crosses the next. A V passes for a column
/// between its two serifs, its stitches fanning across each and crossing
/// one another at its foot: that one is better cut into its strokes (see
/// [`split`]), if it can be.
pub fn sound(comp: &[Polyline], rails: &Rails) -> bool {
    if rails.closed {
        return true;
    }
    let walls: Vec<(P, P)> = comp
        .iter()
        .flat_map(|ring| (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()])))
        .collect();
    valid(rails, comp, &walls) && !super::skeleton::crossed(rails)
}

/// Whether a column of the shape still sews with its ends put where the
/// shape's are (see [`super::satin::flat_ends`]): its stitches inside the
/// shape (no more of them astray than `was`, the column before), and none
/// crossing the next.
pub fn holds(comp: &[Polyline], rails: &Rails, was: &Rails) -> bool {
    let walls: Vec<(P, P)> = comp
        .iter()
        .flat_map(|ring| (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()])))
        .collect();
    sewable(rails, comp, &walls, 3, 20.0)
        && !super::skeleton::crossed(rails)
        && astray(comp, rails) <= astray(comp, was)
}

/// A stitch no further than this outside a shape's outline is on it,
/// for counting those that leave it (units).
const ON_EDGE: f64 = 0.5;

/// How many of a column's stitches leave the shape.
pub(crate) fn astray(comp: &[Polyline], rails: &Rails) -> usize {
    astray_in(comp, FillRule::EvenOdd, rails)
}

/// How many of a column's stitches are more than 30° from square to the
/// shape's own edge where they end on it (to both edges, taken together,
/// where both ends do): the stitches that lean, as the eye judges them,
/// against the stroke as it's drawn. Not against the column's middle
/// line, which bends toward a cut where two strokes are cut apart on a
/// mitre. (Nor its last stitch, lying along its end, nor the short ones
/// into a point.)
pub(crate) fn off_square(rings: &[Polyline], rails: &Rails) -> usize {
    // The outline's edge nearest a point: how far, and which way it runs.
    let edge = |p: P| -> (f64, P) {
        let mut best = (f64::INFINITY, P::new(1.0, 0.0));
        for ring in rings {
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                if a.dist(b) < 1e-9 {
                    continue;
                }
                let d = super::skeleton::nearest_on(a, b, p).1.dist(p);
                if d < best.0 {
                    best = (d, (b - a).norm());
                }
            }
        }
        best
    };
    pairs(rails, 3.0)
        .iter()
        .filter(|&&(a, b)| {
            let across = b - a;
            if across.len() < 10.0 || edge(a.lerp(b, 0.5)).0 <= 1.0 {
                return false;
            }
            let ((da, ta), (db, tb)) = (edge(a), edge(b));
            let along = match (da <= 1.0, db <= 1.0) {
                (true, true) => ta + if ta.dot(tb) < 0.0 { -tb } else { tb },
                (true, false) => ta,
                (false, true) => tb,
                (false, false) => return false,
            };
            along.len() > 1e-6 && along.norm().dot(across.norm()).abs() > 0.5
        })
        .count()
}

/// [`astray`], in a shape of several parts (`rings`, filled by `rule`).
///
/// A stitch lying along the outline hasn't left the shape: the last
/// stitches of a column that runs out to a flat end lie along that end.
/// (Which side of the line rounding puts them is chance: counted, the
/// same letter would be cut one way here and another way there.)
pub(crate) fn astray_in(rings: &[Polyline], rule: FillRule, rails: &Rails) -> usize {
    let off = |p: P| {
        !point_inside(rings, rule, p)
            && rings.iter().all(|ring| {
                (0..ring.len()).all(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                    super::skeleton::nearest_on(a, b, p).1.dist(p) > ON_EDGE
                })
            })
    };
    let ps = pairs(rails, 4.0);
    ps.iter()
        .skip(1)
        .take(ps.len().saturating_sub(2))
        .filter(|(a, b)| a.dist(*b) > 1.0 && [0.25, 0.5, 0.75].iter().any(|&t| off(a.lerp(*b, t))))
        .count()
}

/// The component's strokes as whole columns overlapping where they meet,
/// for a satin set to overlap them: see [`super::skeleton::overlapping`].
pub fn overlapping(comp: &[Polyline]) -> Option<Vec<Rails>> {
    super::skeleton::overlapping(comp)
}

/// The satin columns for one filled component (its outer ring, then its
/// holes) that isn't a single column: `None` if it can't be made into
/// columns whose stitches stay inside it. (Cut along a stem's side, see
/// [`stemmed`], only where a piece could end flat, and where its columns
/// look better for it: [`split_stems`] leaves that to the caller, to judge
/// as they're sewn.)
pub fn split(comp: &[Polyline]) -> Option<Vec<Rails>> {
    let (cut, stems) = split_stems(comp, true);
    stems.or(cut)
}

/// [`split`]'s columns, and apart from them the shape cut along its stems'
/// sides (see [`stemmed`]) where that might be better, for the caller to
/// judge finished as they'll be sewn (see [`sewn_no_worse`]): the columns'
/// own lean, which is all [`stemmed`] has to go by, can say it's better
/// where the stitches lean more (an r's arm carried into its stem).
///
/// `turning`: whether a shape that can't be cut as it lies may be read
/// turned (see [`super::skeleton::turned_columns`]). That's for one that
/// would be sewn as a fill otherwise: columns only just found that way are
/// no match for a single one that goes round its curves, even one whose
/// stitches lean.
pub fn split_stems(comp: &[Polyline], turning: bool) -> (Option<Vec<Rails>>, Option<Vec<Rails>>) {
    let shared = Shared { turning, ..Shared::default() };
    let mut seen = Seen::default();
    let plain = split_with(comp, &shared, &mut seen);
    // (Only a shape with a piece that could end flat has another way to
    // be cut. And what the search found of the rest of its pieces, and
    // where they can be cut, stands.)
    if seen.could_be_flat.is_empty() {
        return (plain, None);
    }
    seen.columns.retain(|k, _| !seen.could_be_flat.contains(k));
    seen.flats = true;
    // The same, with columns that may end flat where a piece has no cut to
    // end at (the tops of a u's stems, not a point a little below each):
    // taken where it's squarer, and nothing else is worse for it. (A piece
    // of a letter ending flat can leave the cut it was taken from a wedge,
    // or a column that comes to a point.)
    let Some(flat) = split_with(comp, &shared, &mut seen) else {
        return (plain, None);
    };
    // (With no columns the other way there's nothing to be better than
    // but a fill: they're taken only with none of their stitches off the
    // shape. A bold M whose middle point is ended flat: 2 astray, 22
    // heaped needle points, against a part filled.)
    let Some(was) = plain else {
        let off = flat.iter().map(|r| astray(comp, r)).sum::<usize>();
        return ((off == 0).then_some(flat), None);
    };
    let better = clearly_better(comp, &flat, &was);
    let was = if better { flat } else { was };
    let stems = stemmed(comp, &shared, &seen, &was);
    (Some(was), stems)
}

/// How many more of any one of [`sewn_no_worse`]'s counts (but the lean)
/// are no worse: an r's arm carried into its stem leans 13 degrees where
/// it leaned 25, its seams and pointed end gone and 7 fewer needle points
/// heaped, with 2 stitches more off square to the edge.
const SEWN_SLACK: usize = 2;

/// Whether columns `now` sew no worse than `was`, both finished as they'll
/// be sewn, as the letter census counts it: the most any one leans, and
/// (give or take [`SEWN_SLACK`]) stitches skewed or off square to the
/// edge, stitches off the shape, pointed ends, seams and heaped needle
/// points.
pub fn sewn_no_worse(comp: &[Polyline], now: &[Rails], was: &[Rails]) -> bool {
    let counts = |c: &[Rails]| {
        let most_lean = c
            .iter()
            .map(|r| lean(std::slice::from_ref(r)).round() as usize)
            .max()
            .unwrap_or(0);
        let pointed: usize = c
            .iter()
            .filter(|r| !r.closed && !r.a.is_empty() && !r.b.is_empty())
            .map(|r| {
                let ps = pairs(r, 3.0);
                let mut w: Vec<f64> = ps.iter().map(|(a, b)| a.dist(*b)).collect();
                w.sort_by(f64::total_cmp);
                let usual = w.get(w.len() / 2).copied().unwrap_or(0.0).max(1.0);
                [(r.a[0], r.b[0]), (r.a[r.a.len() - 1], r.b[r.b.len() - 1])]
                    .iter()
                    .filter(|(a, b)| a.dist(*b) < 0.25 * usual)
                    .count()
            })
            .sum();
        [
            most_lean,
            skewed(comp, c),
            c.iter().map(|r| off_square(comp, r)).sum(),
            c.iter().map(|r| astray(comp, r)).sum(),
            pointed,
            seams(comp, c),
            crowded_sewn(c),
        ]
    };
    let (now, was) = (counts(now), counts(was));
    now[0] <= was[0] && now.iter().zip(&was).all(|(n, w)| *n <= w + SEWN_SLACK)
}

/// How far either side of a point a rail's turn is looked at for a
/// corner, of the column's usual width: an outer side of a bend turns this
/// much less than [`CORNER`] (a quarter of a width each way round a radius
/// of at least one width), a mitred corner turns all of its angle.
const BEND_WINDOW: f64 = 0.25;
/// How far from each end of a column, of its usual width, a turn is part
/// of the end and not a corner of the stroke.
const BEND_END: f64 = 1.6;

/// Whether a column only bends: neither of its sides has a corner (a
/// mitre), however tightly the other curls round inside it. Its ends are
/// not looked at.
fn only_bends(r: &Rails) -> bool {
    let ps = pairs(r, 3.0);
    let mut w: Vec<f64> = ps.iter().map(|(a, b)| a.dist(*b)).collect();
    w.sort_by(f64::total_cmp);
    let Some(&usual) = w.get(w.len() / 2) else {
        return false;
    };
    let win = (BEND_WINDOW * usual).max(1.0);
    // (A rounded end turns all of a right angle within a width of its tip.)
    let end = (BEND_END * usual).max(win);
    [(&r.a, &r.b), (&r.b, &r.a)].into_iter().all(|(near, far)| {
        let arc = satin::Arc::new(near);
        let len = polyline_length(near);
        let mut s = end;
        while s < len - end {
            let (p, q, t) = (arc.at(s - win), arc.at(s), arc.at(s + win));
            let (d1, d2) = ((q - p).norm(), (t - q).norm());
            let turn = cross(d1, d2).atan2(d1.dot(d2));
            // The outer side of a turn is the one the other side lies on
            // the inside of.
            let toward = far
                .iter()
                .min_by(|x, y| x.dist(q).total_cmp(&y.dist(q)))
                .is_some_and(|f| cross(d1, *f - q) * turn > 0.0);
            if turn.abs() >= CORNER && toward {
                return false;
            }
            s += win;
        }
        true
    })
}

/// A stroke curls when its axis turns at least this much (radians) in all,
/// one way or the other: an s, a c, a hook.
const CURL: f64 = 1.5;
/// And it curls gently, not turning more than this within a width of its
/// length (a right angle and a little more): a V with a rounded foot, a
/// 5 with a rounded corner, turn a corner there, and are better
/// left to the cuts that square it.
const GENTLE: f64 = 1.75;

/// How much a column's axis turns in all, either way, and the most it
/// turns within a width of its length (radians).
fn axis_turns(r: &Rails) -> (f64, f64) {
    let ps = pairs(r, 3.0);
    let mut w: Vec<f64> = ps.iter().map(|(a, b)| a.dist(*b)).collect();
    w.sort_by(f64::total_cmp);
    let usual = w.get(w.len() / 2).copied().unwrap_or(0.0);
    // (Rows half a width apart, the first and last, which lie along the
    // ends, left out.)
    let rows = pairs(r, (0.5 * usual).max(2.0));
    let heads: Vec<P> = rows
        .iter()
        .skip(1)
        .take(rows.len().saturating_sub(2))
        .map(|(a, b)| a.lerp(*b, 0.5))
        .collect::<Vec<P>>()
        .windows(2)
        .map(|m| (m[1] - m[0]).norm())
        .collect();
    let turn = |a: P, b: P| cross(a, b).atan2(a.dot(b)).abs();
    let total = heads.windows(2).map(|h| turn(h[0], h[1])).sum();
    let steepest = heads.windows(3).map(|h| turn(h[0], h[2])).fold(0.0, f64::max);
    (total, steepest)
}

/// A column sewn as a stock satin is: the spacing and underlay its width
/// gets, short stitches on the inside of a bend. What the rows of
/// [`crowded`] and [`bare_sewn`] can't say: a column whose inner side
/// curls tightly has its points pulled apart (and cloth left bare) by
/// short stitches, or heaped by the underlay a column just wide enough
/// for it is given and the narrower pieces it replaces aren't.
fn stitched(r: &Rails) -> Polyline {
    let (p, f) = (crate::params::Params::default(), &crate::params::FABRICS[0]);
    let ps = pairs(r, 10.0);
    let w = ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len().max(1) as f64 / 10.0;
    let sp = satin::SatinParams {
        spacing: p.satin_spacing_for(f, w) * 10.0,
        pull: p.satin_pull(f) * 10.0,
        underlay: p.satin_underlay_for(f, w),
        underlay_inset: p.underlay_inset_mm() * 10.0,
        underlay_spacing: satin::ZIGZAG_UNDERLAY_SPACING,
        run_len: 25.0,
        short_stitches: p.short_stitches_on(),
        split: p.satin_split().map(|m| m * 10.0),
        split_random: p.satin_split_random(),
        edges: p.satin_edges(),
        style: p.satin_style(),
        lean: p.satin_lean().to_radians(),
        even: p.satin_even(),
        rows: None,
    };
    satin::column(r, &sp)
}

/// How many needle points of `columns` are crowded (see [`crowded_among`])
/// as they're [`stitched`].
fn crowded_sewn(columns: &[Rails]) -> usize {
    let pts: Vec<P> = columns.iter().flat_map(stitched).collect();
    crowded_among(&pts)
}

/// A shape that is one stroke which only bends (an s, a c, a hook: no
/// corner, no junction, no hole) as the one column its chordal axis makes
/// of it, from one end to the other, with `was`, the columns it was cut
/// into, the alternative: the column only where nothing is worse for it
/// (stitches off the shape, bare cloth, heaped needle points, pointed
/// ends, seams, skewed or crossing stitches, lean). A stroke like that is
/// cut where it bends in two or three, its stitches fanning round each
/// tight inside turn at the joins, where one column keeps them square
/// across the spine.
pub fn one_stroke(comp: &[Polyline], was: &[Rails]) -> Option<Rails> {
    if comp.len() != 1 || was.len() < 2 {
        return None;
    }
    let mut cat = super::cat::columns(comp, true)?;
    if cat.len() != 1 {
        return None;
    }
    let r = cat.remove(0);
    if r.closed {
        return None;
    }
    // Its ends flat where the stroke's are (an s's terminals), as for any
    // stroke read by its axis.
    let r = match satin::flat_ends(&r, comp) {
        Some(flat) if holds(comp, &flat, &r) && crate::design::only_pointed_ends_moved(&r, &flat) => flat,
        _ => r,
    };
    let now = std::slice::from_ref(&r);
    let off = |c: &[Rails]| c.iter().map(|r| astray(comp, r)).sum::<usize>();
    let (total, steepest) = axis_turns(&r);
    if !only_bends(&r) || total < CURL || steepest > GENTLE {
        return None;
    }
    if super::skeleton::crossed(&r) || off(now) > off(was) || tips(now) > tips(was).max(2) {
        return None;
    }
    let (seams_now, seams_was) = (seams(comp, now), seams(comp, was));
    let (crowd_now, crowd_was) = (crowded_sewn(now), crowded_sewn(was));
    let (skew_now, skew_was) = (skewed(comp, now), skewed(comp, was));
    if seams_now > seams_was || crowd_now > crowd_was || skew_now > skew_was {
        return None;
    }
    let better = seams_now < seams_was || crowd_now < crowd_was || skew_now < skew_was;
    let (lean_now, lean_was) = (lean(now), lean(was));
    if !(lean_now <= lean_was || (better && lean_now <= lean_was + SQUARE)) {
        return None;
    }
    let grid = BareGrid::new(comp);
    (grid.bare_sewn(now) <= grid.bare_sewn(was)
        && grid.bare_stitched(now) <= grid.bare_stitched(was))
    .then_some(r)
}

/// Whether `now` has columns that lean clearly less than `was`, and nothing
/// else worse for it: more stitches off the shape, pointed ends, bare cloth
/// or heaped needle points.
fn clearly_better(comp: &[Polyline], now: &[Rails], was: &[Rails]) -> bool {
    let worst = |c: &[Rails]| c.iter().map(|r| lean(std::slice::from_ref(r))).fold(0.0, f64::max);
    let off = |c: &[Rails]| c.iter().map(|r| astray(comp, r)).sum::<usize>();
    if lean(now) + SQUARER > lean(was) || worst(now) > worst(was) {
        return false;
    }
    let (tips_now, tips_was) = (tips(now), tips(was));
    let (off_now, off_was) = (off(now), off(was));
    if !(tips_now < tips_was || off_now < off_was) || tips_now > tips_was || off_now > off_was {
        return false;
    }
    let grid = BareGrid::new(comp);
    grid.bare(now) <= grid.bare(was) && crowded(now) <= crowded(was)
}

/// The seams of `columns` (see [`crate::design::measure::seams`]), as the
/// census counts them, for a shape `comp`.
fn seams(comp: &[Polyline], columns: &[Rails]) -> usize {
    crate::design::measure::seams(comp, FillRule::EvenOdd, columns)
}

/// How many stitches of `columns` are skewed ([`crate::design::measure::skewed`]),
/// as the census counts them, for a shape `comp`.
fn skewed(comp: &[Polyline], columns: &[Rails]) -> usize {
    columns
        .iter()
        .map(|r| crate::design::measure::skewed(comp, r, &pairs(r, 3.0)))
        .sum()
}

/// `was`, or the shape cut along its stems' sides where that is better: a
/// stem a column straight from end to end, and a bowl or an arch that
/// leaves it ending against its side, square to itself and carried on into
/// the stem (see [`stem_end`]). Cut at the neck of what leaves it, or across
/// it on a slant, the stem's stitches fan round the notch with the stroke's
/// and the row that laps them: a heap of needle points.
///
/// Only where the columns lean clearly less (on average, or the worst of
/// them), some stroke is carried into a stem, and none is more astray,
/// pointed, bare, seamed or skewed. (Needle points heaped on a notch are
/// what the columns' own ends say little of: this was judged on the stitches,
/// over the bundled faces.) Taken only for a shape with a piece that could end
/// flat ([`split`] looks no further).
fn stemmed(comp: &[Polyline], shared: &Shared, flat: &Seen, was: &[Rails]) -> Option<Vec<Rails>> {
    // (The pieces' columns found with flat ends stand, but for those with
    // one cut end: a piece's cuts, and so what it's cut into, are new.)
    let mut seen = Seen {
        flats: true,
        chords: true,
        columns: flat
            .columns
            .iter()
            .filter(|(k, _)| !flat.one_ended.contains(k))
            .map(|(k, f)| (*k, f.clone()))
            .collect(),
        ..Seen::default()
    };
    let cut = split_with(comp, shared, &mut seen)?;
    let (now, made) = stem_over(comp, cut);
    let off = |c: &[Rails]| c.iter().map(|r| astray(comp, r)).sum::<usize>();
    let worst = |c: &[Rails]| c.iter().map(|r| lean(std::slice::from_ref(r))).fold(0.0, f64::max);
    let better = made > 0
        && lean(&now) <= lean(was)
        && worst(&now) <= worst(was)
        && (lean(&now) + SQUARER <= lean(was) || worst(&now) + SQUARER <= worst(was))
        && tips(&now) <= tips(was)
        && off(&now) <= off(was)
        && {
            let grid = BareGrid::new(comp);
            grid.bare_sewn(&now) <= grid.bare_sewn(was)
        }
        && seams(comp, &now) <= seams(comp, was)
        && skewed(comp, &now) <= skewed(comp, was);
    better.then_some(now)
}

/// Reusable grid of cells well inside `comp` for counting bare cloth across
/// multiple candidate column layouts without rebuilding `Banded` or rescanning
/// the outline each time.
struct BareGrid {
    lo: P,
    size: f64,
    w: usize,
    h: usize,
    deep: Vec<usize>,
}

impl BareGrid {
    fn new(comp: &[Polyline]) -> Self {
        let (mut lo, mut hi) = (
            P::new(f64::INFINITY, f64::INFINITY),
            P::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for p in comp.iter().flatten() {
            lo = P::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = P::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        if !lo.x.is_finite() || !hi.x.is_finite() {
            return BareGrid {
                lo: P::default(),
                size: 1.0,
                w: 0,
                h: 0,
                deep: Vec::new(),
            };
        }
        let size = ((hi.x - lo.x + 1.0) * (hi.y - lo.y + 1.0) / BARE_CELLS)
            .sqrt()
            .max(1.0);
        let (w, h) = (
            ((hi.x - lo.x) / size).ceil() as usize + 1,
            ((hi.y - lo.y) / size).ceil() as usize + 1,
        );
        let shape = crate::geom::Banded::new(comp, FillRule::EvenOdd);
        let inside = |p: P| shape.inside(p);
        let mut deep = Vec::new();
        for y in 0..h {
            let py = lo.y + (y as f64 + 0.5) * size;
            for x in 0..w {
                let p = P::new(lo.x + (x as f64 + 0.5) * size, py);
                if inside(p)
                    && [(3.0, 0.0), (-3.0, 0.0), (0.0, 3.0), (0.0, -3.0)]
                        .iter()
                        .all(|&(dx, dy)| inside(P::new(p.x + dx, p.y + dy)))
                {
                    deep.push(y * w + x);
                }
            }
        }
        BareGrid { lo, size, w, h, deep }
    }

    fn count(&self, columns: &[Rails], rows: impl Fn(&Rails) -> Vec<(P, P)>) -> usize {
        if self.deep.is_empty() {
            return 0;
        }
        // (A row covers what lies within 2 units of it.)
        let r_cells = 2.0 / self.size;
        let r2 = r_cells * r_cells;
        let reach = r_cells.ceil() as i32;
        let mut sewn = vec![false; self.w * self.h];
        for (a, b) in columns.iter().flat_map(rows) {
            let n = a.dist(b).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = a.lerp(b, k as f64 / n as f64);
                let (cx, cy) = ((p.x - self.lo.x) / self.size, (p.y - self.lo.y) / self.size);
                let (ix, iy) = (cx.floor() as i32, cy.floor() as i32);
                for dy in -reach..=reach {
                    let y = iy.saturating_add(dy);
                    if y < 0 || (y as usize) >= self.h {
                        continue;
                    }
                    let dy2 = y as f64 + 0.5 - cy;
                    let dy2_sq = dy2 * dy2;
                    if dy2_sq > r2 {
                        continue;
                    }
                    let row = y as usize * self.w;
                    for dx in -reach..=reach {
                        let x = ix.saturating_add(dx);
                        if x < 0 || (x as usize) >= self.w {
                            continue;
                        }
                        let dx2 = x as f64 + 0.5 - cx;
                        if dx2 * dx2 + dy2_sq <= r2 {
                            sewn[row + x as usize] = true;
                        }
                    }
                }
            }
        }
        self.deep.iter().filter(|&&idx| !sewn[idx]).count()
    }

    fn bare(&self, columns: &[Rails]) -> usize {
        self.count(columns, |r| pairs(r, 4.0))
    }

    fn bare_sewn(&self, columns: &[Rails]) -> usize {
        self.count(columns, |r| satin::pairs_leaning(r, 3.5, 0.0))
    }

    fn bare_stitched(&self, columns: &[Rails]) -> usize {
        self.count(columns, |r| {
            let line = stitched(r);
            line.windows(2).map(|w| (w[0], w[1])).collect()
        })
    }
}

/// [`bare_sewn`] for callers evaluating a single layout (tests).
#[cfg(test)]
fn bare_sewn(comp: &[Polyline], columns: &[Rails]) -> usize {
    BareGrid::new(comp).bare_sewn(columns)
}

/// How many cells [`bare`] looks at, at most.
const BARE_CELLS: f64 = 4_000_000.0;

/// How many needle points (the ends of rows 4 units apart) the census
/// would count as crowded: where rows fan from one place and the thread
/// heaps up.
fn crowded(columns: &[Rails]) -> usize {
    let pts: Vec<P> = columns
        .iter()
        .flat_map(|r| pairs(r, 4.0))
        .flat_map(|(a, b)| [a, b])
        .collect();
    crowded_among(&pts)
}

/// How many column ends come to a point: narrower than [`POINTED`] of the
/// column's usual width.
fn tips(columns: &[Rails]) -> usize {
    columns
        .iter()
        .map(|r| {
            let ps = pairs(r, 8.0);
            let mut w: Vec<f64> = ps.iter().map(|(a, b)| a.dist(*b)).collect();
            w.sort_by(f64::total_cmp);
            let usual = w.get(w.len() / 2).copied().unwrap_or(0.0);
            [ps.first(), ps.last()]
                .into_iter()
                .flatten()
                .filter(|(a, b)| a.dist(*b) < usual * POINTED)
                .count()
        })
        .sum()
}

/// What [`split_with`] works out the same whether columns may end flat or
/// not, once and only if asked.
#[derive(Default)]
struct Shared {
    /// Whether the shape is a ring one column would do round.
    ring: std::cell::OnceCell<bool>,
    /// The columns of its skeleton's strokes.
    skeleton: std::cell::OnceCell<Option<(Vec<Rails>, bool)>>,
    /// The same, read with the shape turned.
    turned: std::cell::OnceCell<Option<Vec<Rails>>>,
    /// Whether it may be read turned at all (see [`split_stems`]).
    turning: bool,
}

/// [`split`], with columns allowed to end flat or not (`seen.flats`).
fn split_with(comp: &[Polyline], shared: &Shared, seen: &mut Seen) -> Option<Vec<Rails>> {
    (|| {
        let outer = Ring::new(comp.first()?, true)?;
        let holes: Vec<Ring> = comp[1..]
            .iter()
            .filter_map(|h| Ring::new(h, false))
            .collect();
        // Straight and curving columns, butted where they meet, if the
        // shape can be cut into those: cleaner than a column turning a
        // sharp corner. Else columns that turn corners too.
        let piece = Piece { outer, holes };
        let ring = piece.holes.len() == 1
            && *shared
                .ring
                .get_or_init(|| super::satin::auto_rails(comp).is_ok());
        let tries = if ring {
            RING_BUDGET
        } else {
            BUDGET
        };
        let chords = seen.chords;
        let mut cut = |turns: bool| {
            let mut budget = tries;
            let first = solve(&piece, MAX_DEPTH, &mut budget, turns, seen);
            // The search takes the first way of cutting the shape that
            // works, trying the shortest cuts first, and that needn't be
            // the best. So it starts again from each of the first few
            // cuts it could make, each with a search of its own, and the
            // squarest result is taken.
            let mut best = first.map(|c| (lean(&c), c));
            if best.as_ref().is_some_and(|(l, _)| *l < SQUARE) {
                return best.map(|(_, c)| c);
            }
            if seen.work > MAX_RAIL_WORK {
                return best.map(|(_, c)| c);
            }
            let cuts = piece.cuts(chords);
            for &(a, b) in cuts.iter().take(TRIES) {
                if seen.work > MAX_RAIL_WORK {
                    break;
                }
                let Some(pieces) = piece.cut(a, b) else {
                    continue;
                };
                let mut budget = tries;
                let mut all = Vec::new();
                let whole = pieces.iter().all(|p| {
                    solve(p, MAX_DEPTH - 1, &mut budget, turns, seen)
                        .map(|rails| all.extend(rails))
                        .is_some()
                });
                if !whole {
                    continue;
                }
                let l = lean(&all);
                if best.as_ref().is_none_or(|(bl, _)| l < *bl) {
                    best = Some((l, all));
                }
            }
            best.map(|(_, c)| c)
        };
        // Cut at its corners, if that leaves columns that run straight or
        // curve; else, or if the columns lean (a letter with brackets for
        // corners: the cuts that could be found weren't where its strokes
        // meet), a column a stroke of its skeleton, where those are
        // squarer; and failing both, columns that turn corners.
        let cornered = cut(false);
        let leaning = cornered.as_deref().map(lean);
        if leaning.is_some_and(|l| l < SQUARE) {
            return cornered;
        }
        // (And no more of their stitches off the shape, give or take one:
        // a stroke's column may span a nick in the outline that the cut
        // pieces stop at.)
        let off = |c: &[Rails]| c.iter().map(|r| astray(comp, r)).sum::<usize>();
        let stroked = shared
            .skeleton
            .get_or_init(|| super::skeleton::columns(comp))
            .clone()
            .filter(|(c, _)| {
                leaning.is_none_or(|l| lean(c) < l * 0.7)
                    && cornered.as_deref().is_none_or(|was| off(c) <= off(was) + 1)
            });
        match stroked {
            Some((columns, false)) => Some(columns),
            // (Strokes only to be had by one of the less sure readings:
            // held to columns that turn corners, likewise.)
            Some((columns, true)) => match cornered.or_else(|| cut(true)) {
                Some(was) if off(&columns) > off(&was) + 1 => Some(was),
                _ => Some(columns),
            },
            // (And before giving up, its skeleton read with the shape
            // turned.)
            None => cornered
                .or_else(|| cut(true))
                .or_else(|| {
                    let read = || super::skeleton::turned_columns(comp);
                    shared.turning.then(|| shared.turned.get_or_init(read).clone())?
                }),
        }
    })()
}

#[cfg(test)]
mod tests {

    /// The quick search for where to split a ring gives exactly what
    /// measuring every pair in full gives: the same twelve, the same widths,
    /// in the same order. On rings of every sort it's asked about: curled
    /// strokes, lumpy and spiky outlines, and ones so regular that many
    /// splits tie or fall right on a limit.
    /// How long the quick search takes on a ring of even points, where most
    /// pairs tie with others. (Clearing out what's kept at each one that
    /// ties made 4,000 points take over a minute, from 9 seconds.)
    #[test]
    #[ignore]
    fn split_search_on_regular_rings_speed() {
        for n in [500usize, 1000, 2000, 4000] {
            let ring: Vec<P> = (0..n)
                .map(|k| {
                    let a = k as f64 / n as f64 * std::f64::consts::TAU;
                    P::new(100.0 * a.cos(), 100.0 * a.sin())
                })
                .collect();
            let t = std::time::Instant::now();
            let found = narrowest_splits(&ring, f64::INFINITY).len();
            println!("{n} points: {:.1} ms, {found} found", t.elapsed().as_secs_f64() * 1e3);
        }
    }

    #[test]
    fn the_quick_split_search_gives_what_the_full_one_does() {
        // (A small generator of its own: the same rings every run.)
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut rings: Vec<Polyline> = Vec::new();
        // Regular: polygons, a square and a long rectangle, point by point.
        for sides in [8usize, 12, 37, 96, 200] {
            rings.push(
                (0..sides)
                    .map(|k| {
                        let a = k as f64 / sides as f64 * std::f64::consts::TAU;
                        P::new(100.0 * a.cos(), 100.0 * a.sin())
                    })
                    .collect(),
            );
        }
        rings.push(vec![P::new(0.0, 0.0), P::new(120.0, 0.0), P::new(120.0, 120.0), P::new(0.0, 120.0)]);
        rings.push(vec![P::new(0.0, 0.0), P::new(400.0, 0.0), P::new(400.0, 30.0), P::new(0.0, 30.0)]);
        // Lumpy and spiky outlines, of a few points to a few hundred.
        for k in 0..40 {
            let m = 10 + (rnd() * if k % 4 == 0 { 260.0 } else { 120.0 }) as usize;
            let (lobes, depth) = (2.0 + (rnd() * 6.0).floor(), rnd() * 0.6);
            let (size, squash, jitter) = (20.0 + rnd() * 300.0, 0.2 + rnd(), rnd() * 0.15);
            let phase = rnd() * 6.0;
            let mut ring = Vec::with_capacity(m);
            for q in 0..m {
                let a = q as f64 / m as f64 * std::f64::consts::TAU;
                let r = size * (1.0 + depth * (lobes * a + phase).sin() + jitter * (rnd() - 0.5));
                ring.push(P::new(r * a.cos(), r * a.sin() * squash));
            }
            rings.push(ring);
        }
        // Strokes that curl round (a C, tighter and looser): what the
        // search is for.
        for k in 0..12 {
            let (r, w) = (60.0 + rnd() * 200.0, 6.0 + rnd() * 30.0);
            let sweep = 3.5 + rnd() * 2.6;
            let m = 12 + k * 9;
            let arc = |rad: f64, t: f64| P::new(rad * (t * sweep).cos(), rad * (t * sweep).sin());
            let mut ring: Polyline = (0..=m).map(|q| arc(r + w, q as f64 / m as f64)).collect();
            ring.extend((0..=m).rev().map(|q| arc(r - w, q as f64 / m as f64)));
            rings.push(ring);
        }
        let mut compared = 0;
        for ring in &rings {
            let mut closed = ring.clone();
            closed.push(ring[0]);
            let step = (polyline_length(&closed) / 96.0).max(1.0);
            let mut pts = crate::geom::resample_keep_corners(&closed, step);
            pts.pop();
            if pts.len() < 8 {
                continue;
            }
            let (quick, full) = (narrowest_splits(&pts, f64::INFINITY), narrowest_splits_in_full(&pts));
            assert_eq!(quick.len(), full.len(), "a ring of {} points", pts.len());
            for (q, f) in quick.iter().zip(&full) {
                assert!(
                    q.0.to_bits() == f.0.to_bits() && (q.1, q.2) == (f.1, f.2),
                    "a ring of {} points: {q:?} for {f:?}",
                    pts.len()
                );
            }
            // Held to a width, the same less the ones wider than it (give
            // or take any that it needn't have left out).
            let widths = full.iter().map(|s| s.0);
            for limit in widths.clone().take(1).map(|w| w * 0.9).chain(widths.step_by(5)) {
                let within = |v: &[(f64, usize, usize)]| -> Vec<(u64, usize, usize)> {
                    v.iter().filter(|s| s.0 <= limit).map(|s| (s.0.to_bits(), s.1, s.2)).collect()
                };
                assert_eq!(within(&narrowest_splits(&pts, limit)), within(&full), "{limit} wide");
            }
            compared += quick.len();
        }
        assert!(compared > 500, "{compared}");
    }
    use super::*;

    fn poly(pts: &[(f64, f64)]) -> Polyline {
        pts.iter().map(|&(x, y)| P::new(x, y)).collect()
    }

    /// Every column's stitches inside the shape, and the columns together
    /// covering about all of it.
    fn covers(comp: &[Polyline], rails: &[Rails]) {
        let total: f64 =
            area(&comp[0]).abs() - comp[1..].iter().map(|h| area(h).abs()).sum::<f64>();
        let mut sewn = 0.0;
        for r in rails {
            let walls: Vec<(P, P)> = comp
                .iter()
                .flat_map(|ring| {
                    (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()]))
                })
                .collect();
            assert!(valid(r, comp, &walls), "a column leaves the shape");
            let ring: Polyline = r.a.iter().chain(r.b.iter().rev()).copied().collect();
            sewn += area(&ring).abs();
        }
        assert!(
            (sewn - total).abs() < total * 0.03,
            "columns cover {sewn} of {total}"
        );
    }

    #[test]
    fn a_t_is_a_bar_and_a_stem() {
        // Bar 100 × 16 on top, stem 16 wide below its middle.
        let t = vec![poly(&[
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 16.0),
            (58.0, 16.0),
            (58.0, 120.0),
            (42.0, 120.0),
            (42.0, 16.0),
            (0.0, 16.0),
        ])];
        assert!(
            super::super::satin::auto_rails(&t).is_err(),
            "not one column"
        );
        let rails = split(&t).expect("columns");
        assert_eq!(rails.len(), 2);
        covers(&t, &rails);
        // One runs the bar's length, the other the stem's.
        let spans: Vec<(f64, f64)> = rails
            .iter()
            .map(|r| {
                let xs = r.a.iter().chain(&r.b).map(|p| p.x);
                let ys = r.a.iter().chain(&r.b).map(|p| p.y);
                (
                    xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min),
                    ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min),
                )
            })
            .collect();
        assert!(spans.contains(&(100.0, 16.0)), "{spans:?}");
        assert!(spans.contains(&(16.0, 104.0)), "{spans:?}");
    }

    #[test]
    fn a_column_turns_a_corner_only_where_both_its_sides_do() {
        // An L, 3 mm wide: its inner side turns at (30, 100), its outer at
        // (0, 130). Square across from the inner corner on the way in and
        // on the way out are two places on the outer side.
        let l = Rails {
            a: poly(&[(0.0, 0.0), (0.0, 130.0), (100.0, 130.0)]),
            b: poly(&[(30.0, 0.0), (30.0, 100.0), (100.0, 100.0)]),
            closed: false,
            sync: Vec::new(),
        };
        let rungs = corner_rungs(&l);
        assert_eq!(rungs.len(), 2, "{rungs:?}");
        assert!(turns_corner(&squared(l)));
        // A stem whose inner side bulges into it and back (a counter
        // running into it), its outer side straight: no corner.
        let stem = Rails {
            a: poly(&[(0.0, 0.0), (0.0, 200.0)]),
            b: poly(&[
                (30.0, 0.0),
                (30.0, 80.0),
                (20.0, 100.0),
                (30.0, 120.0),
                (30.0, 200.0),
            ]),
            closed: false,
            sync: Vec::new(),
        };
        assert!(corner_rungs(&stem).is_empty(), "{:?}", corner_rungs(&stem));
        // Nor is a kink where a column's side meets its end (a cut a point
        // from a corner of the shape) a corner it turns.
        let kinked = Rails {
            a: poly(&[(0.0, 0.0), (0.0, 200.0)]),
            b: poly(&[(30.0, 0.0), (30.0, 197.0), (28.0, 200.0)]),
            closed: false,
            sync: vec![(196.5, 196.75), (197.5, 197.25)],
        };
        assert!(!turns_corner(&kinked));
        assert!(turns_corner(&Rails {
            sync: vec![(100.0, 100.0)],
            ..kinked.clone()
        }));
    }

    #[test]
    fn a_p_is_a_stem_and_a_bowl_round_its_counter() {
        // Stem 16 wide and 140 tall; a square bowl to its right, 16 thick.
        let outer = poly(&[
            (0.0, 0.0),
            (80.0, 0.0),
            (80.0, 76.0),
            (16.0, 76.0),
            (16.0, 140.0),
            (0.0, 140.0),
        ]);
        let counter = poly(&[(16.0, 16.0), (64.0, 16.0), (64.0, 60.0), (16.0, 60.0)]);
        let p = vec![outer, counter];
        assert!(super::super::satin::auto_rails(&p).is_err());
        let rails = split(&p).expect("columns");
        covers(&p, &rails);
        assert!(rails.len() >= 2 && rails.len() <= 4, "{}", rails.len());
        // No stitch wider than the strokes are thick (give or take a mitre).
        for r in &rails {
            let widest = pairs(r, 5.0)
                .iter()
                .map(|(a, b)| a.dist(*b))
                .fold(0.0, f64::max);
            assert!(widest < 16.0 * 1.6, "{widest}");
        }
    }

    #[test]
    fn an_e_with_three_bars_is_four_columns() {
        let e = vec![poly(&[
            (0.0, 0.0),
            (70.0, 0.0),
            (70.0, 16.0),
            (16.0, 16.0),
            (16.0, 52.0),
            (60.0, 52.0),
            (60.0, 68.0),
            (16.0, 68.0),
            (16.0, 104.0),
            (70.0, 104.0),
            (70.0, 120.0),
            (0.0, 120.0),
        ])];
        let rails = split(&e).expect("columns");
        covers(&e, &rails);
        assert_eq!(rails.len(), 4, "a stem and three bars");
    }

    #[test]
    fn a_stroke_that_curls_round_is_one_column_between_its_ends() {
        // A C: three quarters of a ring 12 wide, its ends near each other.
        let mut c: Polyline = Vec::new();
        let (from, to) = (0.6f64, std::f64::consts::TAU - 0.6);
        for k in 0..=60 {
            let t = from + (to - from) * k as f64 / 60.0;
            c.push(P::new(50.0 * t.cos(), 50.0 * t.sin()));
        }
        for k in (0..=60).rev() {
            let t = from + (to - from) * k as f64 / 60.0;
            c.push(P::new(38.0 * t.cos(), 38.0 * t.sin()));
        }
        let c = vec![c];
        let rails = split(&c).expect("a column");
        assert_eq!(rails.len(), 1);
        covers(&c, &rails);
        let mean = {
            let ps = pairs(&rails[0], 5.0);
            ps.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / ps.len() as f64
        };
        assert!((mean - 12.0).abs() < 1.0, "as wide as the stroke: {mean}");
    }

    #[test]
    fn a_blob_is_still_not_a_satin() {
        // 30 mm across: wider than any satin stitch should be.
        let blob: Polyline = (0..40)
            .map(|k| {
                let t = k as f64 / 40.0 * std::f64::consts::TAU;
                P::new(150.0 * t.cos(), 150.0 * t.sin())
            })
            .collect();
        assert!(split(&[blob]).is_none());
    }

    /// A 30 mm triangle with a triangle cut out of it, its stroke 3 mm
    /// thick (a Δ).
    fn delta() -> Vec<Polyline> {
        vec![
            poly(&[(0.0, 0.0), (300.0, 0.0), (150.0, -259.8)]),
            poly(&[(51.96, -30.0), (248.04, -30.0), (150.0, -199.8)]),
        ]
    }

    #[test]
    fn a_triangle_round_a_triangle_is_three_columns_not_a_leaning_ring() {
        let delta = delta();
        // Round between the two outlines its stitches stay inside it, so
        // that was taken for a column: but they point at its middle, leaning
        // more the nearer a corner.
        let ring = super::super::satin::auto_rails(&delta).expect("a ring");
        let leaning = lean(std::slice::from_ref(&ring));
        assert!(leaning > RING_LEAN, "the ring leans {leaning}°");
        let rails = split(&delta).expect("columns");
        assert_eq!(rails.len(), 3, "a column a side");
        assert!(rails.iter().all(|r| !r.closed));
        covers(&delta, &rails);
        let now = lean(&rails);
        assert!(
            now < leaning * 0.5,
            "{now}° across, where the ring's {leaning}°"
        );
    }

    /// A polygon with its corners rounded: each point, and the radius of
    /// the arc that takes its place (0: left sharp). Inside corners
    /// become brackets, outside ones round ends.
    fn rounded(pts: &[(f64, f64, f64)]) -> Polyline {
        let n = pts.len();
        let mut out = Vec::new();
        for i in 0..n {
            let at = |k: usize| P::new(pts[k % n].0, pts[k % n].1);
            let (before, v, after) = (at(i + n - 1), at(i), at(i + 1));
            let r = pts[i].2;
            if r <= 0.0 {
                out.push(v);
                continue;
            }
            let (u, w) = ((before - v).norm(), (after - v).norm());
            let half = (u.dot(w).clamp(-1.0, 1.0).acos()) * 0.5;
            let centre = v + (u + w).norm() * (r / half.sin());
            let (from, to) = (v + u * (r / half.tan()), v + w * (r / half.tan()));
            let (a, b) = (from - centre, to - centre);
            let sweep = cross(a, b).atan2(a.dot(b));
            for k in 0..=8 {
                let t = sweep * k as f64 / 8.0;
                out.push(centre + a.rotate(t.cos(), t.sin()));
            }
        }
        out
    }

    /// Where a column's points lie: (least x, least y, most x, most y).
    fn extent(r: &Rails) -> (f64, f64, f64, f64) {
        r.a.iter().chain(&r.b).fold(
            (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    }

    /// How far a column's stitches run across (x) and up and down (y), on
    /// average: which way they lie.
    fn lie(r: &Rails) -> (f64, f64) {
        let ps = pairs(r, 4.0);
        let n = ps.len() as f64;
        ps.iter().fold((0.0, 0.0), |(x, y), (a, b)| {
            (x + (b.x - a.x).abs() / n, y + (b.y - a.y).abs() / n)
        })
    }

    /// Every column fit to sew, none with crossed stitches, and together
    /// covering the shape (but for the slivers past the last stitch of a
    /// round end).
    fn sews(comp: &[Polyline], rails: &[Rails]) {
        let total: f64 =
            area(&comp[0]).abs() - comp[1..].iter().map(|h| area(h).abs()).sum::<f64>();
        let mut sewn = 0.0;
        for r in rails {
            assert!(!super::super::skeleton::crossed(r), "crossed stitches");
            assert!(
                pairs(r, 4.0)
                    .iter()
                    .all(|(a, b)| a.dist(*b) <= AUTO_MAX_WIDTH),
                "a stitch too long"
            );
            let ring: Polyline = r.a.iter().chain(r.b.iter().rev()).copied().collect();
            sewn += area(&ring).abs();
        }
        assert!(
            (sewn - total).abs() < total * 0.05,
            "columns cover {sewn} of {total}"
        );
    }

    /// A stem 16 wide standing on a slab serif 12 thick, the corners
    /// between them bracketed and the serif's ends round.
    fn stem_on_slab() -> Vec<Polyline> {
        vec![rounded(&[
            (42.0, 0.0, 0.0),
            (58.0, 0.0, 0.0),
            (58.0, 100.0, 6.0),
            (90.0, 100.0, 4.0),
            (90.0, 112.0, 4.0),
            (10.0, 112.0, 4.0),
            (10.0, 100.0, 4.0),
            (42.0, 100.0, 6.0),
        ])]
    }

    #[test]
    fn a_stem_stands_on_its_slab_serif() {
        let t = stem_on_slab();
        // No sharp inside corner to cut it at: it was filled.
        assert!(super::super::satin::auto_rails(&t).is_err());
        let rails = split(&t).expect("columns");
        assert_eq!(rails.len(), 2, "a stem and a serif");
        sews(&t, &rails);
        // The serif is a column of its own right across the foot, its
        // stitches lying the way the stem runs; the stem stops on top of it.
        let serif = rails
            .iter()
            .find(|r| extent(r).2 - extent(r).0 > 70.0)
            .expect("the serif");
        let (across, along) = lie(serif);
        assert!(
            along > 10.0 && across < 2.0,
            "{across} across, {along} along"
        );
        let stem = rails
            .iter()
            .find(|r| extent(r).3 - extent(r).1 > 90.0)
            .expect("the stem");
        let (across, along) = lie(stem);
        assert!(
            across > 14.0 && along < 2.0,
            "{across} across, {along} along"
        );
        assert!(extent(stem).1 < 1.0 && extent(stem).3 < 106.0);
    }

    /// A slab-serif n, 110 tall: a stem with a flag serif at its head, an
    /// arch off its side into a second stem, a slab serif across the foot
    /// of each, every join bracketed.
    fn serif_n() -> Vec<Polyline> {
        vec![rounded(&[
            (0.0, 0.0, 3.0),
            (36.0, 0.0, 2.0),
            (36.0, 14.0, 3.0),
            (90.0, 14.0, 26.0),
            (90.0, 100.0, 5.0),
            (100.0, 100.0, 3.0),
            (100.0, 110.0, 3.0),
            (64.0, 110.0, 3.0),
            (64.0, 100.0, 3.0),
            (74.0, 100.0, 5.0),
            (74.0, 30.0, 12.0),
            (36.0, 30.0, 4.0),
            (36.0, 100.0, 5.0),
            (46.0, 100.0, 3.0),
            (46.0, 110.0, 3.0),
            (10.0, 110.0, 3.0),
            (10.0, 100.0, 3.0),
            (20.0, 100.0, 5.0),
            (20.0, 10.0, 5.0),
            (0.0, 10.0, 3.0),
        ])]
    }

    #[test]
    fn a_serif_n_is_its_strokes() {
        let n = serif_n();
        let rails = split(&n).expect("columns");
        sews(&n, &rails);
        assert_eq!(rails.len(), 5, "two stems, a flag and two foot serifs");
        // The first stem runs its full height, head to foot serif, the
        // flag and the arch butting into its sides.
        let stem = rails
            .iter()
            .find(|r| {
                let (x0, y0, x1, y1) = extent(r);
                x0 > 17.0 && x1 < 40.0 && y0 < 2.0 && y1 > 95.0
            })
            .expect("a stem its full height");
        let (across, along) = lie(stem);
        assert!(
            across > 14.0 && along < 2.5,
            "{across} across, {along} along"
        );
        // Each foot serif right across under its stem.
        let feet = rails
            .iter()
            .filter(|r| extent(r).1 > 90.0 && extent(r).2 - extent(r).0 > 30.0)
            .count();
        assert_eq!(feet, 2);
        assert!(lean(&rails) < 6.0, "{}°", lean(&rails));
    }

    /// A slab-serif v: two strokes 16 wide meeting at a point, a serif
    /// across the head of each.
    fn serif_v() -> Vec<Polyline> {
        vec![rounded(&[
            (4.0, 0.0, 3.0),
            (40.0, 0.0, 3.0),
            (40.0, 10.0, 3.0),
            (30.0, 10.0, 4.0),
            (50.0, 74.0, 1.0),
            (70.0, 10.0, 4.0),
            (60.0, 10.0, 3.0),
            (60.0, 0.0, 3.0),
            (96.0, 0.0, 3.0),
            (96.0, 10.0, 3.0),
            (86.0, 10.0, 4.0),
            (58.0, 100.0, 3.0),
            (42.0, 100.0, 3.0),
            (14.0, 10.0, 4.0),
            (4.0, 10.0, 3.0),
        ])]
    }

    #[test]
    fn a_serif_v_is_two_strokes_and_two_serifs_with_no_stitch_crossing() {
        let v = serif_v();
        // Taken for one column, serif to serif round the foot, its
        // stitches cross there: not fit to sew as that.
        if let Ok(one) = super::super::satin::auto_rails(&v) {
            assert!(!sound(&v, &one));
        }
        let rails = split(&v).expect("columns");
        sews(&v, &rails);
        assert_eq!(rails.len(), 4);
        let serifs = rails.iter().filter(|r| extent(r).3 < 20.0).count();
        assert_eq!(serifs, 2);
        // One stroke runs on to the foot; the other butts into its side.
        let to_foot = rails.iter().filter(|r| extent(r).3 > 99.0).count();
        assert_eq!(to_foot, 1);
    }

    /// A slab-serif P: a stem 16 wide with a flag serif at its head and a
    /// slab serif across its foot, and a bowl 10 thick round a counter,
    /// every join bracketed.
    fn serif_p() -> Vec<Polyline> {
        vec![
            rounded(&[
                (4.0, 0.0, 3.0),
                (90.0, 0.0, 28.0),
                (90.0, 66.0, 28.0),
                (36.0, 66.0, 5.0),
                (36.0, 120.0, 5.0),
                (50.0, 120.0, 3.0),
                (50.0, 130.0, 3.0),
                (6.0, 130.0, 3.0),
                (6.0, 120.0, 3.0),
                (20.0, 120.0, 5.0),
                (20.0, 10.0, 5.0),
                (4.0, 10.0, 3.0),
            ]),
            rounded(&[
                (36.0, 10.0, 4.0),
                (78.0, 10.0, 16.0),
                (78.0, 56.0, 16.0),
                (36.0, 56.0, 4.0),
            ]),
        ]
    }

    #[test]
    fn a_bracketed_p_is_columns_not_a_fill() {
        let p = serif_p();
        assert!(super::super::satin::auto_rails(&p).is_err());
        let rails = split(&p).expect("columns");
        sews(&p, &rails);
        assert_eq!(rails.len(), 4, "a stem, a flag, a bowl and a foot serif");
        // The stem its full height, the bowl butting into it at both ends.
        let stem = rails
            .iter()
            .find(|r| {
                let (x0, y0, x1, y1) = extent(r);
                x0 > 17.0 && x1 < 40.0 && y0 < 2.0 && y1 > 115.0
            })
            .expect("a stem its full height");
        let (across, along) = lie(stem);
        assert!(
            across > 14.0 && along < 2.5,
            "{across} across, {along} along"
        );
        assert!(lean(&rails) < 6.0, "{}°", lean(&rails));
    }

    #[test]
    fn a_plain_bar_is_sound_as_one_column() {
        let bar = vec![poly(&[
            (0.0, 0.0),
            (120.0, 0.0),
            (120.0, 16.0),
            (0.0, 16.0),
        ])];
        let one = super::super::satin::auto_rails(&bar).expect("a column");
        assert!(sound(&bar, &one));
    }

    #[test]
    fn a_round_ring_is_still_one_column_round_its_hole() {
        let circle = |r: f64| -> Polyline {
            (0..64)
                .map(|i| {
                    let t = i as f64 / 64.0 * std::f64::consts::TAU;
                    P::new(r * t.cos(), r * t.sin())
                })
                .collect()
        };
        let o = vec![circle(60.0), circle(40.0)];
        let rails = split(&o).expect("a column");
        assert_eq!(rails.len(), 1);
        assert!(rails[0].closed);
        assert!(lean(&rails) < 2.0);
    }

    // An h and a u (outlines in 0.1 mm: a stem with an arch, a bowl, leaving
    // its side, the foot of the u's stem a hair out from the rest of it),
    // as a serif-less face draws them.
    #[allow(clippy::approx_constant)] // (a glyph's coordinate that happens to read 3.14)
    const H: [(f64, f64); 41] = [
        (-27.08, -100.00), (-27.08, -26.47), (-19.37, -34.28),
        (-11.08, -40.35), (-2.21, -44.69), (7.23, -47.29),
        (17.26, -48.16), (25.79, -47.61), (33.75, -45.98),
        (41.13, -43.25), (47.64, -39.67), (52.99, -35.49),
        (57.16, -30.70), (61.70, -22.65), (64.53, -13.78),
        (65.63, -6.46), (66.29, 3.14), (66.51, 15.01),
        (66.51, 100.00), (28.17, 100.00), (28.17, 23.47),
        (28.04, 13.11), (27.63, 4.84), (26.94, -1.35),
        (25.99, -5.46), (22.97, -10.97), (18.28, -15.21),
        (12.06, -17.92), (4.43, -18.83), (-1.71, -18.31),
        (-7.39, -16.77), (-12.62, -14.19), (-17.17, -10.57),
        (-20.84, -5.91), (-23.60, -0.20), (-25.53, 7.02),
        (-26.69, 16.23), (-27.08, 27.42), (-27.08, 100.00),
        (-65.42, 100.00), (-65.42, -100.00),
    ];
    const U: [(f64, f64); 44] = [
        (30.29, 70.81), (30.29, 49.11), (24.46, 56.30),
        (17.52, 62.39), (9.48, 67.39), (0.73, 71.11),
        (-8.34, 73.34), (-17.74, 74.08), (-27.13, 73.37),
        (-35.86, 71.23), (-43.93, 67.67), (-50.95, 62.82),
        (-56.54, 56.81), (-60.71, 49.66), (-63.59, 40.94),
        (-65.32, 30.26), (-65.89, 17.60), (-65.89, -74.08),
        (-27.56, -74.08), (-27.56, -7.50), (-27.47, 3.77),
        (-27.22, 13.16), (-26.80, 20.65), (-26.20, 26.24),
        (-25.44, 29.95), (-22.46, 36.12), (-17.74, 40.86),
        (-13.67, 43.10), (-8.94, 44.44), (-3.55, 44.88),
        (2.77, 44.29), (8.64, 42.49), (14.05, 39.50),
        (18.69, 35.61), (22.24, 31.16), (24.69, 26.13),
        (25.72, 22.01), (26.53, 16.04), (27.10, 8.22),
        (27.44, -1.44), (27.56, -12.96), (27.56, -74.08),
        (65.89, -74.08), (65.89, 70.81),
    ];

    /// How far a point is from a polyline's nearest edge (closed up).
    fn off_ring(ring: &[P], p: P) -> f64 {
        (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let e = b - a;
                let t = ((p - a).dot(e) / e.dot(e).max(1e-12)).clamp(0.0, 1.0);
                a.lerp(b, t).dist(p)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Whether a side runs straight: within `slack` units of the line
    /// from its first point to its last.
    fn runs_straight(side: &[P], slack: f64) -> bool {
        let (a, b) = (side[0], *side.last().unwrap());
        side.iter().all(|&p| off_ring(&[a, b], p) <= slack)
    }

    /// The column of `columns` that runs straight, both sides, from one
    /// end of the shape at least `long` units off to the other.
    fn straight_column(columns: &[Rails], long: f64) -> Option<&Rails> {
        columns.iter().find(|r| {
            runs_straight(&r.a, 3.0)
                && runs_straight(&r.b, 3.5)
                && r.a[0].dist(*r.a.last().unwrap()) >= long
        })
    }

    #[test]
    fn an_arch_ends_square_under_the_stem_it_leaves() {
        // The stem a column straight from top to foot (not cut at the
        // neck of the arch, its side bulging round the foot of it, the
        // stitches fanning round the notch); the arch ends against it square
        // across itself, carried on under the stem, to be sewn over.
        let comp = vec![poly(&H)];
        let columns = split(&comp).expect("columns");
        assert_eq!(columns.len(), 2, "a stem and an arch with its leg");
        let stem = straight_column(&columns, 190.0).expect("a stem its full height");
        let arch = columns
            .iter()
            .find(|r| !std::ptr::eq(*r, stem))
            .expect("the arch");
        let ring = &stem.outline()[0];
        // (Its end, the one that's inside the stem.)
        let (a, b) = [(arch.a[0], arch.b[0]), (*arch.a.last().unwrap(), *arch.b.last().unwrap())]
            .into_iter()
            .find(|&(a, b)| point_inside(std::slice::from_ref(ring), FillRule::EvenOdd, a.lerp(b, 0.5)))
            .expect("the arch's end inside the stem");
        let mid = a.lerp(b, 0.5);
        assert!(
            off_ring(ring, mid) > 5.0,
            "the arch's end is only {:.1} units inside the stem",
            off_ring(ring, mid)
        );
        // Square to the arch's own direction there, and no narrower than
        // the arch is where it leaves the stem (not a neck to fan from).
        let rows = pairs(arch, 3.0);
        let first = if rows[0].0.dist(a) < 1.0 { 0 } else { rows.len() - 1 };
        let toward = |k: usize| if first == 0 { k } else { rows.len() - 1 - k };
        let centre = |k: usize| rows[toward(k)].0.lerp(rows[toward(k)].1, 0.5);
        let along = (centre(0) - centre(4)).norm();
        assert!(
            (b - a).norm().dot(along).abs() < 0.3,
            "the arch's end runs {:.2} along its own direction",
            (b - a).norm().dot(along).abs()
        );
        assert!(a.dist(b) >= 0.9 * rows[toward(4)].0.dist(rows[toward(4)].1));
        // And everything of the shape is covered, inside it.
        assert!(columns.iter().all(|r| astray(&comp, r) == 0));
        assert!(bare_sewn(&comp, &columns) <= 1, "{} bare", bare_sewn(&comp, &columns));
    }

    #[test]
    fn a_bowl_ends_square_against_a_stem_with_a_foot() {
        // A u whose right stem is a hair out at its foot, where the bowl
        // meets it: the stem is one column from its flat top to the foot, not
        // a wedge at the foot with the bowl's last rows fanned over its
        // diagonal; the bowl ends against it.
        let comp = vec![poly(&U)];
        let columns = split(&comp).expect("columns");
        assert_eq!(columns.len(), 2, "a stem and the bowl with the other stem");
        let stem = straight_column(&columns, 140.0).expect("the right stem its full height");
        assert!(stem.a[0].x > 0.0 && stem.b[0].x > 0.0, "the right one");
        let bowl = columns
            .iter()
            .find(|r| !std::ptr::eq(*r, stem))
            .expect("the bowl");
        // Its end is under the stem's side.
        let ring = &stem.outline()[0];
        let in_stem = |p: P| point_inside(std::slice::from_ref(ring), FillRule::EvenOdd, p);
        let (a, b) = (bowl.a[0], bowl.b[0]);
        let (c, d) = (*bowl.a.last().unwrap(), *bowl.b.last().unwrap());
        assert!(
            in_stem(a.lerp(b, 0.5)) || in_stem(c.lerp(d, 0.5)),
            "the bowl doesn't end in the stem"
        );
        assert!(columns.iter().all(|r| astray(&comp, r) == 0));
        assert!(lean(&columns) < 5.0, "{}", lean(&columns));
    }

    const S_ARIAL: [(f64, f64); 90] = [
        (-67.67, 31.11), (-29.2, 25.24), (-27.0, 32.1),
        (-23.68, 37.76), (-19.24, 42.22), (-13.57, 45.44),
        (-6.56, 47.38), (1.77, 48.02), (10.87, 47.42),
        (18.33, 45.6), (24.15, 42.56), (26.95, 39.73),
        (28.63, 36.32), (29.2, 32.33), (28.51, 28.34),
        (26.47, 25.1), (23.77, 23.33), (19.49, 21.65),
        (13.64, 20.05), (-0.88, 16.69), (-13.51, 13.43),
        (-24.25, 10.27), (-33.11, 7.2), (-40.08, 4.23),
        (-45.16, 1.36), (-51.35, -3.69), (-56.16, -9.48),
        (-59.6, -16.01), (-61.66, -23.26), (-62.35, -31.24),
        (-61.42, -40.28), (-58.63, -48.57), (-53.98, -56.11),
        (-47.48, -62.89), (-40.87, -67.51), (-32.96, -71.1),
        (-23.74, -73.66), (-13.21, -75.2), (-1.36, -75.72),
        (12.55, -75.11), (24.56, -73.29), (34.65, -70.27),
        (42.84, -66.03), (49.51, -60.61), (55.05, -54.02),
        (59.46, -46.28), (62.76, -37.38), (26.6, -30.7),
        (24.59, -35.9), (21.66, -40.22), (17.8, -43.66),
        (12.87, -46.16), (6.71, -47.66), (-0.68, -48.16),
        (-9.82, -47.69), (-17.05, -46.28), (-22.37, -43.93),
        (-25.65, -40.48), (-26.74, -36.15), (-25.78, -32.37),
        (-22.92, -29.2), (-19.83, -27.54), (-14.7, -25.64),
        (-7.54, -23.48), (1.66, -21.08), (12.89, -18.42),
        (27.05, -14.74), (38.9, -10.68), (48.44, -6.22),
        (55.66, -1.36), (60.91, 4.25), (64.67, 10.88),
        (66.92, 18.51), (67.67, 27.15), (66.63, 36.76),
        (63.51, 45.67), (58.3, 53.88), (51.02, 61.39),
        (43.73, 66.55), (35.15, 70.56), (25.3, 73.42),
        (14.18, 75.14), (1.77, 75.72), (-12.26, 74.97),
        (-24.74, 72.71), (-35.69, 68.96), (-45.09, 63.71),
        (-52.97, 57.17), (-59.36, 49.56), (-64.26, 40.87),
    ];

    #[test]
    fn an_s_is_one_column_from_terminal_to_terminal() {
        // Arial's s (20 mm): cut at the inside of its bends into three
        // columns, its stitches fanning at the joins and leaning along the
        // spine. It is one stroke that only bends, and one column
        // along its axis, flat at both terminals, is no worse.
        let comp = vec![poly(&S_ARIAL)];
        let split = split(&comp).expect("columns");
        assert_eq!(split.len(), 3, "the premise: the cuts make three");
        let one = one_stroke(&comp, &split).expect("one column");
        assert!(!one.closed);
        assert!(!super::super::skeleton::crossed(&one), "stitches cross");
        assert_eq!(astray(&comp, &one), 0);
        assert_eq!(tips(std::slice::from_ref(&one)), 0, "an end comes to a point");
        assert!(lean(std::slice::from_ref(&one)) <= lean(&split));
        assert!(skewed(&comp, std::slice::from_ref(&one)) <= skewed(&comp, &split));
        assert!(crowded_sewn(std::slice::from_ref(&one)) <= crowded_sewn(&split));
        assert!(bare_sewn(&comp, std::slice::from_ref(&one)) <= bare_sewn(&comp, &split));
        // From one terminal to the other: its ends are the two terminals
        // (the rows at its ends are as long as the terminals are across).
        let ends = [
            (one.a[0], one.b[0]),
            (*one.a.last().unwrap(), *one.b.last().unwrap()),
        ];
        let terminals = [P::new(62.76, -37.38), P::new(-67.67, 31.11)];
        for t in terminals {
            assert!(
                ends.iter().any(|&(a, b)| a.dist(t) < 1.0 || b.dist(t) < 1.0),
                "no end at the terminal {t:?}"
            );
        }
    }

    /// A letter is cut into columns whichever way up it is. Thinned as it
    /// lay on the pixels alone, this r was three columns at some angles and
    /// a fill at others. (Yellowtail comes with ZigZag.)
    #[test]
    fn a_letter_turned_is_still_columns() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='90mm' height='90mm' viewBox='0 0 90 90'>\
            <text x='30' y='57' font-family='Yellowtail' font-size='32'>r</text></svg>";
        let doc = crate::document::Document::from_svg(svg, "r", None).unwrap();
        let crate::svg::Geometry::Fill { rings, rule } = &doc.shapes[0].geometry else {
            panic!("a filled letter");
        };
        let comp = satin::components(rings, *rule).remove(0);
        for deg in (0..360).step_by(15) {
            let (sin, cos) = f64::from(deg).to_radians().sin_cos();
            let turned: Vec<Polyline> = comp
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&p| p - comp[0][0])
                        .map(|p| P::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos))
                        .collect()
                })
                .collect();
            let columns = split(&turned).unwrap_or_else(|| panic!("a fill at {deg} degrees"));
            let off: usize = columns.iter().map(|r| astray(&turned, r)).sum();
            assert!(off <= 2, "{off} stitches off the letter at {deg} degrees");
            let bare = bare_sewn(&turned, &columns);
            assert!(bare <= 5, "{bare} cells of the letter bare at {deg} degrees");
            // Between them they're the letter: none of it left out or
            // sewn twice.
            let sewn: f64 = columns
                .iter()
                .map(|r| area(&r.a.iter().chain(r.b.iter().rev()).copied().collect::<Vec<_>>()).abs())
                .sum();
            let whole: f64 = turned.iter().map(|r| area(r)).sum::<f64>().abs();
            assert!((sewn / whole - 1.0).abs() < 0.1, "{sewn} of {whole} at {deg} degrees");
        }
    }

    /// Reading a shape turned is slow, and for letters: nothing with more
    /// holes than one has, or as many points as a tracing's outline. Nor is
    /// anything read that way that's a column as it is.
    #[test]
    fn only_what_could_be_a_letter_is_read_turned() {
        let plate = |holes: usize, points: usize| -> Vec<Polyline> {
            let round = |c: P, r: f64, n: usize| -> Polyline {
                (0..n)
                    .map(|k| std::f64::consts::TAU * k as f64 / n as f64)
                    .map(|a| c + P::new(a.cos(), a.sin()) * r)
                    .collect()
            };
            let mut comp = vec![round(P::new(0.0, 0.0), 100.0, points)];
            comp.extend((0..holes).map(|k| round(P::new(k as f64 * 40.0 - 50.0, 0.0), 12.0, 24)));
            comp
        };
        let read = |comp: &[Polyline]| {
            let began = std::time::Instant::now();
            let found = super::super::skeleton::turned_columns(comp);
            (found.is_some(), began.elapsed())
        };
        for comp in [plate(3, 60), plate(12, 60), plate(0, 5000)] {
            let (found, took) = read(&comp);
            assert!(!found && took.as_millis() < 20, "{} rings: {took:?}", comp.len());
        }
        let shared = Shared::default();
        let _ = split_with(&plate(1, 60), &shared, &mut Seen::default());
        assert!(shared.turned.get().is_none(), "read turned unasked");
    }

    #[test]
    fn a_letter_with_a_junction_is_not_one_stroke() {
        // The H's stem and crossbar meet: it stays the columns it was cut
        // into, however well one might lean.
        let comp = vec![poly(&H)];
        let columns = split(&comp).expect("columns");
        assert!(columns.len() >= 2);
        assert!(one_stroke(&comp, &columns).is_none());
    }
}

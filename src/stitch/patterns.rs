//! Decorative fills, after Ink/Stitch's: meander (a wandering line),
//! cross-stitch (a grid of X's) and tartan (stripes), and ripple rows
//! between two lines. Each returns polylines in design units (0.1 mm); the
//! planner joins and routes them.

use crate::geom::{FillRule, P, Polyline, point_inside, segment_inside};

/// Keep the parts of `pts` (a path) that lie inside the shape: a list of
/// runs, each at least two points.
pub fn clip_inside(pts: &[P], rings: &[Polyline], rule: FillRule) -> Vec<Polyline> {
    let mut out = Vec::new();
    let mut cur: Polyline = Vec::new();
    for w in pts.windows(2) {
        if point_inside(rings, rule, w[0])
            && point_inside(rings, rule, w[1])
            && segment_inside(rings, rule, w[0], w[1], 2.0)
        {
            if cur.is_empty() {
                cur.push(w[0]);
            }
            cur.push(w[1]);
        } else if cur.len() >= 2 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.clear();
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// The parts of `pts` (a path) inside the shape, cut exactly where it
/// crosses the outline: [`clip_inside`] leaves out the whole of a step that
/// crosses it.
pub fn cut_at_outline(pts: &[P], rings: &[Polyline], rule: FillRule) -> Vec<Polyline> {
    use crate::geom::cross;
    let shape = crate::geom::Banded::new(rings, rule);
    // The outline's edges by how far down they are, for a step of the path
    // to look only at those it could meet.
    let (lo, hi) = bounds(rings);
    let edges: Vec<(P, P)> = rings
        .iter()
        .filter(|r| r.len() >= 3)
        .flat_map(|r| (0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])))
        .collect();
    let n = ((edges.len() as f64).sqrt() * 2.0).ceil().max(1.0);
    let band = |y: f64| ((y - lo.y) / (hi.y - lo.y).max(1e-9) * n).clamp(0.0, n - 1.0) as usize;
    let mut bands: Vec<Vec<(P, P)>> = vec![Vec::new(); n as usize];
    for &(c, d) in &edges {
        for b in &mut bands[band(c.y.min(d.y))..=band(c.y.max(d.y))] {
            b.push((c, d));
        }
    }
    let mut out = Vec::new();
    let mut cur: Polyline = Vec::new();
    let mut end = |cur: &mut Polyline| {
        if cur.len() >= 2 {
            out.push(std::mem::take(cur));
        }
        cur.clear();
    };
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        // How far along the step each crossing is, and whether what's
        // between each two is in.
        let mut at = vec![0.0, 1.0];
        for &(c, d) in bands[band(a.y.min(b.y))..=band(a.y.max(b.y))].iter().flatten() {
            let (from, to) = (cross(d - c, a - c), cross(d - c, b - c));
            let (left, right) = (cross(b - a, c - a), cross(b - a, d - a));
            if (from > 0.0) != (to > 0.0) && left.min(right) <= 0.0 && left.max(right) >= 0.0 {
                at.push(from / (from - to));
            }
        }
        at.sort_unstable_by(f64::total_cmp);
        for t in at.windows(2) {
            if t[1] - t[0] < 1e-9 {
                continue;
            }
            if !shape.inside(a.lerp(b, (t[0] + t[1]) * 0.5)) {
                end(&mut cur);
                continue;
            }
            if cur.is_empty() {
                cur.push(a.lerp(b, t[0]));
            }
            cur.push(a.lerp(b, t[1]));
        }
    }
    end(&mut cur);
    out
}

fn bounds(rings: &[Polyline]) -> (P, P) {
    let mut lo = P::new(f64::INFINITY, f64::INFINITY);
    let mut hi = P::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for q in rings.iter().flatten() {
        lo = P::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = P::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    (lo, hi)
}

/// A small deterministic random source (xorshift), so a design plans the
/// same way every time.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.max(1) ^ 0x9E37_79B9_7F4A_7C15)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Meander: one wandering line that visits every `spacing`-sized cell of
/// the shape (a random walk with backtracking, so it's a single path),
/// its corners rounded, stitched every `len`. Light and quilting-like.
/// (The line comes back along itself to where it began, so it can be begun
/// anywhere.)
pub fn meander(
    rings: &[Polyline],
    rule: FillRule,
    spacing: f64,
    len: f64,
    seed: u64,
) -> Vec<Polyline> {
    let (lo, hi) = bounds(rings);
    if !lo.x.is_finite() {
        return Vec::new();
    }
    let cols = ((hi.x - lo.x) / spacing).ceil() as usize + 1;
    let rows = ((hi.y - lo.y) / spacing).ceil() as usize + 1;
    if cols * rows > 400_000 {
        return Vec::new();
    }
    let at = |c: usize, r: usize| P::new(lo.x + c as f64 * spacing, lo.y + r as f64 * spacing);
    // Cells whose center is inside, and whose links to neighbours stay inside.
    let inside: Vec<bool> = (0..cols * rows)
        .map(|k| point_inside(rings, rule, at(k % cols, k / cols)))
        .collect();
    let mut visited = vec![false; cols * rows];
    let mut rng = Rng::new(seed);
    let mut out: Vec<Polyline> = Vec::new();
    let link_ok = |a: usize, b: usize| {
        segment_inside(
            rings,
            rule,
            at(a % cols, a / cols),
            at(b % cols, b / cols),
            2.0,
        )
    };
    for start in 0..cols * rows {
        if !inside[start] || visited[start] {
            continue;
        }
        // A depth-first walk from here: every step goes to an unvisited
        // neighbour (random order); when stuck it walks back along its own
        // path to the last cell with a free neighbour, which is still one
        // continuous line.
        let mut path: Vec<usize> = vec![start];
        let mut stack: Vec<usize> = vec![start];
        visited[start] = true;
        while let Some(&here) = stack.last() {
            let (c, r) = (here % cols, here / cols);
            let mut opts: Vec<usize> = Vec::with_capacity(4);
            if c > 0 {
                opts.push(here - 1);
            }
            if c + 1 < cols {
                opts.push(here + 1);
            }
            if r > 0 {
                opts.push(here - cols);
            }
            if r + 1 < rows {
                opts.push(here + cols);
            }
            // Random order.
            for i in (1..opts.len()).rev() {
                let j = rng.below(i + 1);
                opts.swap(i, j);
            }
            let next = opts
                .into_iter()
                .find(|&n| inside[n] && !visited[n] && link_ok(here, n));
            match next {
                Some(n) => {
                    visited[n] = true;
                    stack.push(n);
                    path.push(n);
                }
                None => {
                    stack.pop();
                    if let Some(&back) = stack.last() {
                        path.push(back);
                    }
                }
            }
        }
        if path.len() < 2 {
            continue;
        }
        // Round the corners: a point a third of the way along each step,
        // a Chaikin pass, then stitches every `len`.
        let pts: Polyline = path.iter().map(|&k| at(k % cols, k / cols)).collect();
        let mut smooth: Polyline = vec![pts[0]];
        for w in pts.windows(2) {
            smooth.push(w[0].lerp(w[1], 0.3));
            smooth.push(w[0].lerp(w[1], 0.7));
        }
        smooth.push(*pts.last().unwrap());
        let dense = crate::geom::resample_keep_corners(&smooth, len.max(5.0));
        out.extend(clip_inside(&dense, rings, rule));
    }
    out
}

/// Open ripples between a pair of editable rails. Sample corresponding
/// points (including rung constraints), then sew alternate rows backwards.
/// Include the joins in the length limit, even across a wide gap.
pub fn between_rails(
    lines: &[(Polyline, bool)], marked: Option<(usize, usize)>,
    count: usize, len: f64, reverse: bool,
) -> Option<Polyline> {
    let r = super::satin::rails_from_subpaths(lines, marked.or_else(|| (lines.len() == 2).then_some((0, 1))))?;
    if r.closed { return None; }
    let samples = super::satin::pairs(&r, 3.0);
    if samples.len() < 2 { return None; }
    let mut run = Vec::<P>::new();
    let n = count.clamp(2, 100);
    for k in 0..n {
        let t = k as f64 / (n - 1) as f64;
        let mut row: Polyline = samples.iter().map(|(a, b)| a.lerp(*b, t)).collect();
        if k % 2 == 1 { row.reverse(); }
        if let Some(&last) = run.last() {
            let join = super::stroke::running(&[last, row[0]], false, len, 1);
            run.extend(join.iter().skip(1).take(join.len().saturating_sub(2)));
        }
        run.extend(super::stroke::running(&row, false, len, 1));
    }
    if reverse { run.reverse(); }
    Some(run)
}

/// Cross-stitch: an X in every `cell`-sized square whose center is inside
/// the shape, sewn as rows out and back, one row of cells at a time: one
/// arm of every X on the way out, the other on the way back. Only the arms
/// are sewn. (Leaning all of a pass's arms the same way, as by hand, would
/// need a stitch down the side of every cell, which by hand is behind the
/// cloth and by machine is in plain sight.)
pub fn cross_stitch(rings: &[Polyline], rule: FillRule, cell: f64) -> Vec<Polyline> {
    cross_runs(rings, rule, cell)
        .into_iter()
        .map(|(r, ca, cb)| {
            let y0 = r as f64 * cell;
            let y1 = y0 + cell;
            let mut row: Polyline = Vec::new();
            // A corner of the grid: at column line `c`, on the row's top or
            // bottom line, `flip` for the opposite one.
            let corner = |c: i64, flip: bool| {
                let low = ((c - ca) % 2 == 0) != flip;
                P::new(c as f64 * cell, if low { y1 } else { y0 })
            };
            // Out: one diagonal of each cell, up and down in turn, so each
            // begins where the last ended and nothing joins them.
            row.extend((ca..=cb + 1).map(|c| corner(c, false)));
            // Across to the other corner by the last cell's middle: over
            // the arm just sewn and under the one about to be.
            row.push(P::new((cb as f64 + 0.5) * cell, y0 + cell * 0.5));
            // Back: the other diagonals.
            row.extend((ca..=cb + 1).rev().map(|c| corner(c, true)));
            row
        })
        .collect()
}

/// Cross-stitch's cells, on a global grid so neighbouring shapes line up:
/// each run of them side by side, as its row and its first and last column.
fn cross_runs(rings: &[Polyline], rule: FillRule, cell: f64) -> Vec<(i64, i64, i64)> {
    if !cell.is_finite() || cell <= 0.0 {
        return Vec::new();
    }
    let (lo, hi) = bounds(rings);
    if !lo.x.is_finite() || !lo.y.is_finite() || !hi.x.is_finite() || !hi.y.is_finite() {
        return Vec::new();
    }
    let c0 = (lo.x / cell).floor();
    let c1 = (hi.x / cell).ceil();
    let r0 = (lo.y / cell).floor();
    let r1 = (hi.y / cell).ceil();
    if !c0.is_finite() || !c1.is_finite() || !r0.is_finite() || !r1.is_finite() {
        return Vec::new();
    }
    let cols = (c1 - c0).max(0.0);
    let rows = (r1 - r0).max(0.0);
    if cols > 1_000_000.0 || rows > 1_000_000.0 || cols * rows > 1_000_000.0 {
        return Vec::new();
    }
    let (c0, c1, r0, r1) = (c0 as i64, c1 as i64, r0 as i64, r1 as i64);
    let mut out = Vec::new();
    for r in r0..r1 {
        let y0 = r as f64 * cell;
        let cells: Vec<i64> = (c0..c1)
            .filter(|&c| {
                let x = c as f64 * cell;
                point_inside(rings, rule, P::new(x + cell * 0.5, y0 + cell * 0.5))
            })
            .collect();
        // Runs of adjacent cells share one out-and-back row.
        let mut i = 0;
        while i < cells.len() {
            let mut j = i;
            while j + 1 < cells.len() && cells[j + 1] == cells[j] + 1 {
                j += 1;
            }
            out.push((r, cells[i], cells[j]));
            i = j + 1;
        }
    }
    out
}

/// [`cross_stitch`] as closed lines that can be begun anywhere, and come
/// back to there: its rows, each gone round from the first corner it's
/// come to by, with the rows that share a corner gone round from that on
/// the way. Only arms are sewn, and only half of a row's end ones twice,
/// where it turns, as [`cross_stitch`]'s do at one end.
pub fn cross_loops(rings: &[Polyline], rule: FillRule, cell: f64) -> Vec<Polyline> {
    use std::collections::HashMap;
    /// A corner of the grid: its column line and its row line.
    type Corner = (i64, i64);
    let runs = cross_runs(rings, rule, cell);
    // A row's way round, from its corner `from`: out, across at the end,
    // back, and across again.
    let round = |k: usize, from: Corner| {
        let (r, ca, cb) = runs[k];
        let corner = |c: i64, flip: bool| {
            let row = if ((c - ca) % 2 == 0) != flip { r + 1 } else { r };
            (P::new(c as f64 * cell, row as f64 * cell), Some((c, row)))
        };
        let middle = |c: i64| (P::new((c as f64 + 0.5) * cell, (r as f64 + 0.5) * cell), None);
        let mut line: Vec<(P, Option<Corner>)> = (ca..=cb + 1).map(|c| corner(c, false)).collect();
        line.push(middle(cb));
        line.extend((ca..=cb + 1).rev().map(|c| corner(c, true)));
        line.push(middle(ca));
        let i = line.iter().position(|p| p.1 == Some(from)).unwrap_or(0);
        line.rotate_left(i);
        line.push(line[0]);
        line.into_iter()
    };
    let mut runs_at: HashMap<Corner, Vec<usize>> = HashMap::new();
    for (k, &(r, ca, cb)) in runs.iter().enumerate() {
        for c in ca..=cb + 1 {
            runs_at.entry((c, r)).or_default().push(k);
            runs_at.entry((c, r + 1)).or_default().push(k);
        }
    }
    let mut done = vec![false; runs.len()];
    let mut out = Vec::new();
    for first in 0..runs.len() {
        if std::mem::replace(&mut done[first], true) {
            continue;
        }
        let (r, ca, _) = runs[first];
        let mut stack = vec![round(first, (ca, r + 1))];
        let mut line: Polyline = Vec::new();
        while let Some(way) = stack.last_mut() {
            let Some((p, corner)) = way.next() else {
                stack.pop();
                continue;
            };
            if line.last().is_none_or(|q| q.dist(p) > 1e-9) {
                line.push(p);
            }
            for (at, &k) in corner.iter().flat_map(|c| runs_at[c].iter().map(move |k| (*c, k))) {
                if !std::mem::replace(&mut done[k], true) {
                    stack.push(round(k, at));
                }
            }
        }
        out.push(line);
    }
    out
}

/// One tartan stripe: its colour and width (units).
#[derive(Clone, Debug, PartialEq)]
pub struct Stripe {
    pub color: [u8; 3],
    pub width: f64,
}

/// Tartan: the shape filled with horizontal and vertical stripes of
/// `sett` (repeated, mirrored as a symmetric sett), each stripe tatami
/// rows `spacing` apart; the vertical stripes are sewn over the horizontal
/// ones at 45° the other way, as woven tartan reads. Returns, per colour,
/// the rows to sew (one entry per distinct colour, in sett order).
pub fn tartan(
    rings: &[Polyline],
    rule: FillRule,
    sett: &[Stripe],
    spacing: f64,
    len: f64,
    angle: f64,
    min_stitch: f64,
) -> Vec<([u8; 3], Vec<Polyline>)> {
    use crate::stitch::fill::{FillParams, tatami};
    if sett.is_empty() {
        return Vec::new();
    }
    // No stripe narrower than the Stitch panel allows (0.5 mm). A width
    // written by hand or by an agent can be anything above zero, and each
    // repeat of the sett is clipped out of the shape: a sett of a thousandth
    // of a millimetre was a hundred thousand of them, and planning never
    // came back.
    const NARROWEST: f64 = 5.0;
    const MAX_BAND_PASSES: f64 = 10_000.0;
    let width = |s: &Stripe| if s.width.is_finite() { s.width.max(NARROWEST) } else { NARROWEST };
    let total: f64 = sett.iter().map(width).sum::<f64>() * 2.0;
    if !total.is_finite() || total <= 0.0 {
        return Vec::new();
    }
    // The sett out and back (mirrored).
    let mut bands: Vec<(f64, f64, [u8; 3])> = Vec::new();
    let mut at = 0.0;
    for s in sett.iter().chain(sett.iter().rev()) {
        bands.push((at, at + width(s), s.color));
        at += width(s);
    }
    let (lo, hi) = bounds(rings);
    if !(lo.x.is_finite() && lo.y.is_finite() && hi.x.is_finite() && hi.y.is_finite()) {
        return Vec::new();
    }
    let (c, s) = (angle.cos(), angle.sin());
    let rot = |p: P| P::new(p.x * c - p.y * s, p.x * s + p.y * c);
    let unrot = |p: P| P::new(p.x * c + p.y * s, -p.x * s + p.y * c);
    // Work in the rotated frame: stripes along x and along y.
    let rr: Vec<Polyline> = rings
        .iter()
        .map(|r| r.iter().map(|&p| unrot(p)).collect())
        .collect();
    let (rlo, rhi) = bounds(&rr);
    if !(rlo.x.is_finite() && rlo.y.is_finite() && rhi.x.is_finite() && rhi.y.is_finite()) {
        return Vec::new();
    }
    let reach = (rhi.x - rlo.x).max(rhi.y - rlo.y) + total;
    if !reach.is_finite() || reach <= 0.0 {
        return Vec::new();
    }
    if ((reach / total).ceil() + 2.0) * (bands.len() as f64) > MAX_BAND_PASSES {
        return Vec::new();
    }
    // Clean once, for every band's clip.
    let rr = crate::boolean::normalize(&rr, rule);
    let mut per_color: Vec<([u8; 3], Vec<Polyline>)> = Vec::new();
    let mut push = |color: [u8; 3], rows: Vec<Polyline>| {
        if rows.is_empty() {
            return;
        }
        match per_color.iter_mut().find(|(cc, _)| *cc == color) {
            Some((_, v)) => v.extend(rows),
            None => per_color.push((color, rows)),
        }
    };
    for horizontal in [true, false] {
        let start = if horizontal { rlo.y } else { rlo.x };
        let first = ((start / total).floor()) * total;
        let repeats = ((start + reach - first) / total).floor().max(0.0);
        if !repeats.is_finite() || (repeats + 1.0) * (bands.len() as f64) > MAX_BAND_PASSES {
            return Vec::new();
        }
        for rep in 0..=(repeats as usize) {
            let k = rep as f64 * total;
            for &(b0, b1, color) in &bands {
                let (p0, p1) = (first + k + b0, first + k + b1);
                // Past the shape's side: nothing of it in this band.
                let (s0, s1) = if horizontal {
                    (rlo.y, rhi.y)
                } else {
                    (rlo.x, rhi.x)
                };
                if p1 <= s0 || p0 >= s1 {
                    continue;
                }
                // The band as a rectangle across the shape, intersected with it.
                let (bmin, bmax) = if horizontal {
                    (P::new(rlo.x - total, p0), P::new(rhi.x + total, p1))
                } else {
                    (P::new(p0, rlo.y - total), P::new(p1, rhi.y + total))
                };
                let clipped = crate::boolean::clip_normalized_to_rect(&rr, bmin, bmax);
                if clipped.is_empty() {
                    continue;
                }
                let fp = FillParams {
                    // Rows along the stripe: a woven look.
                    angle: if horizontal {
                        0.0
                    } else {
                        std::f64::consts::FRAC_PI_2
                    },
                    spacing,
                    len,
                    inset: 0.0,
                    pull: 0.0,
                    texture: Default::default(),
                    bottom_up: false,
                    min_stitch,
                    // (As the cells are: on the canvas's grid.)
                    origin: P::default(),
                    pattern: None,
                    pattern_only: None,
                    fade: 0.0,
                    blend: None,
                };
                let rows: Vec<Polyline> = tatami(&clipped, FillRule::EvenOdd, &fp)
                    .into_iter()
                    .map(|row| row.into_iter().map(rot).collect())
                    .collect();
                push(color, rows);
            }
        }
    }
    per_color
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(w: f64) -> Vec<Polyline> {
        vec![vec![
            P::new(0.0, 0.0),
            P::new(w, 0.0),
            P::new(w, w),
            P::new(0.0, w),
        ]]
    }

    fn all_inside(runs: &[Polyline], w: f64) -> bool {
        runs.iter()
            .flatten()
            .all(|p| p.x >= -0.5 && p.x <= w + 0.5 && p.y >= -0.5 && p.y <= w + 0.5)
    }

    #[test]
    fn a_path_is_cut_exactly_at_the_outline() {
        // A square with a square hole: a line through both, one along a
        // side, one that ends inside, and one that misses.
        let mut rings = sq(100.0);
        rings.push(sq(20.0).remove(0).iter().map(|&p| p + P::new(40.0, 40.0)).collect());
        let cut = |pts: &[P]| cut_at_outline(pts, &rings, FillRule::EvenOdd);
        let line = |x0: f64, y0: f64, x1: f64, y1: f64| [P::new(x0, y0), P::new(x1, y1)];
        let near = |runs: Vec<Polyline>, want: &[(P, P)]| {
            assert_eq!(runs.len(), want.len(), "{runs:?}");
            for (run, (a, b)) in runs.iter().zip(want) {
                assert!(run[0].dist(*a) < 1e-6 && run[run.len() - 1].dist(*b) < 1e-6, "{run:?}");
            }
        };
        near(
            cut(&line(-10.0, 50.0, 110.0, 50.0)),
            &[(P::new(0.0, 50.0), P::new(40.0, 50.0)), (P::new(60.0, 50.0), P::new(100.0, 50.0))],
        );
        near(cut(&line(50.0, -5.0, 50.0, 20.0)), &[(P::new(50.0, 0.0), P::new(50.0, 20.0))]);
        near(cut(&line(10.0, 90.0, 30.0, 90.0)), &[(P::new(10.0, 90.0), P::new(30.0, 90.0))]);
        near(cut(&line(-10.0, 120.0, 110.0, 120.0)), &[]);
        // In and out again within a step, by a corner and right across it.
        near(
            cut(&line(-10.0, 20.0, 20.0, -10.0)),
            &[(P::new(0.0, 10.0), P::new(10.0, 0.0))],
        );
        assert!(cut_at_outline(&line(0.0, 0.0, 9.0, 9.0), &[], FillRule::EvenOdd).is_empty());
    }

    #[test]
    fn meander_is_one_line_covering_the_shape() {
        let rings = sq(200.0);
        let runs = meander(&rings, FillRule::NonZero, 30.0, 20.0, 7);
        assert!(all_inside(&runs, 200.0));
        let n: usize = runs.iter().map(|r| r.len()).sum();
        assert!(n > 80, "{n}");
        // The same seed gives the same walk.
        let again = meander(&rings, FillRule::NonZero, 30.0, 20.0, 7);
        assert_eq!(runs, again);
        // It visits all four corners of the square.
        let near = |x: f64, y: f64| runs.iter().flatten().any(|p| p.dist(P::new(x, y)) < 45.0);
        assert!(near(0.0, 0.0) && near(200.0, 0.0) && near(0.0, 200.0) && near(200.0, 200.0));
    }

    #[test]
    fn ripple_runs_alternate_and_reverse_as_a_whole() {
        let rails = [
            (vec![P::new(0., 0.), P::new(100., 0.)], false),
            (vec![P::new(100., 80.), P::new(0., 80.)], false),
        ];
        let run = between_rails(&rails, None, 3, 20., false).unwrap();
        let mut reverse = between_rails(&rails, None, 3, 20., true).unwrap();
        reverse.reverse();
        assert_eq!(run, reverse);
        assert_eq!(run.first(), Some(&P::new(0., 0.)));
        assert_eq!(run.last(), Some(&P::new(100., 80.)));
        assert!(run.contains(&P::new(0., 40.)));
        assert!(run.windows(2).all(|p| p[0].dist(p[1]) <= 20.01));
    }

    /// Gone round as closed lines, its arms are the same ones, and nothing
    /// else is sewn; rows that touch are all one line.
    #[test]
    fn cross_loops_sew_the_same_arms() {
        let sq = |x: f64, y: f64, w: f64, h: f64| vec![P::new(x, y), P::new(x + w, y), P::new(x + w, y + h), P::new(x, y + h)];
        let h = [(0.0, 0.0), (90.0, 0.0), (90.0, 140.0), (210.0, 140.0), (210.0, 0.0), (300.0, 0.0), (300.0, 400.0), (210.0, 400.0), (210.0, 240.0), (90.0, 240.0), (90.0, 400.0), (0.0, 400.0)]
            .map(|(x, y)| P::new(x, y))
            .to_vec();
        for (rings, lines) in [
            (vec![sq(0.0, 0.0, 400.0, 400.0)], 1),
            (vec![sq(0.0, 0.0, 25.0, 25.0)], 1),
            (vec![sq(0.0, 0.0, 200.0, 300.0), sq(300.0, 0.0, 100.0, 300.0)], 2),
            (vec![sq(0.0, 0.0, 400.0, 400.0), sq(100.0, 100.0, 200.0, 200.0)], 1),
            (vec![h], 1),
        ] {
            // Half an arm: from a corner to the middle of a cell.
            let halves = |lines: &[Polyline]| -> std::collections::BTreeSet<[i64; 4]> {
                let mut out = std::collections::BTreeSet::new();
                for w in lines.iter().flat_map(|l| l.windows(2)) {
                    let (dx, dy) = ((w[1].x - w[0].x).abs(), (w[1].y - w[0].y).abs());
                    assert!((dx - dy).abs() < 1e-6 && dx < 25.1, "{w:?} isn't an arm");
                    let mid = w[0].lerp(w[1], 0.5);
                    let ends = if dx > 13.0 { vec![(w[0], mid), (w[1], mid)] } else { vec![(w[0], w[1])] };
                    for (a, b) in ends {
                        let mut ab = [a, b].map(|p| [(p.x * 2.0).round() as i64, (p.y * 2.0).round() as i64]);
                        ab.sort();
                        out.insert([ab[0][0], ab[0][1], ab[1][0], ab[1][1]]);
                    }
                }
                out
            };
            let round = cross_loops(&rings, FillRule::EvenOdd, 25.0);
            assert_eq!(halves(&round), halves(&cross_stitch(&rings, FillRule::EvenOdd, 25.0)));
            assert_eq!(round.len(), lines);
            assert!(round.iter().all(|l| l.first() == l.last()));
        }
    }

    #[test]
    fn cross_stitch_puts_an_x_in_every_cell() {
        let rings = sq(100.0);
        let rows = cross_stitch(&rings, FillRule::NonZero, 25.0);
        // 4 rows of 4 cells, each row one out-and-back run.
        assert_eq!(rows.len(), 4);
        for r in &rows {
            // Five corners each way, and the turn at the end.
            assert_eq!(r.len(), 11);
            // Every stitch lies along an X's arm: none up a cell's side.
            for w in r.windows(2) {
                let d = w[1] - w[0];
                assert!((d.x.abs() - d.y.abs()).abs() < 1e-9 && d.x.abs() > 1.0, "{w:?}");
            }
        }
        assert!(all_inside(&rows, 100.0));
        // Invalid or huge grids return empty without OOM or hang.
        assert!(cross_stitch(&rings, FillRule::NonZero, 0.0).is_empty());
        assert!(cross_stitch(&rings, FillRule::NonZero, -5.0).is_empty());
        assert!(cross_stitch(&rings, FillRule::NonZero, f64::NAN).is_empty());
        assert!(cross_stitch(&sq(1e6), FillRule::NonZero, 1.0).is_empty());
    }

    #[test]
    fn tartan_makes_one_block_per_color_and_stays_inside() {
        let rings = sq(300.0);
        let sett = vec![
            Stripe {
                color: [200, 0, 0],
                width: 40.0,
            },
            Stripe {
                color: [0, 80, 0],
                width: 20.0,
            },
        ];
        let out = tartan(&rings, FillRule::NonZero, &sett, 4.0, 30.0, 0.0, 0.0);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, [200, 0, 0]);
        for (_, rows) in &out {
            assert!(!rows.is_empty());
            assert!(all_inside(rows, 300.0));
        }
        let red: usize = out[0].1.iter().map(|r| r.len()).sum();
        let green: usize = out[1].1.iter().map(|r| r.len()).sum();
        assert!(red > green, "wider stripes sew more: {red} vs {green}");
    }

    /// A sett far finer than thread (written by hand, or by an agent) is
    /// sewn as the narrowest the panel allows, not clipped out of the
    /// shape a hundred thousand times over.
    #[test]
    fn a_sett_finer_than_thread_is_sewn_as_the_narrowest() {
        let rings = sq(300.0);
        let stripes = |w: f64| {
            vec![Stripe { color: [200, 0, 0], width: w }, Stripe { color: [0, 80, 0], width: w }]
        };
        let t = std::time::Instant::now();
        let fine = tartan(&rings, FillRule::NonZero, &stripes(0.001), 4.0, 30.0, 0.0, 0.0);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
        let floor = tartan(&rings, FillRule::NonZero, &stripes(5.0), 4.0, 30.0, 0.0, 0.0);
        assert_eq!(fine, floor);
    }

    #[test]
    fn tartan_rejects_huge_or_non_finite_shapes_without_hanging() {
        let sett = vec![Stripe { color: [200, 0, 0], width: 5.0 }];
        assert!(tartan(&sq(1e6), FillRule::NonZero, &sett, 4.0, 30.0, 0.0, 0.0).is_empty());
        let inf = vec![vec![
            P::new(-1e308, 0.0),
            P::new(1e308, 0.0),
            P::new(1e308, 100.0),
            P::new(-1e308, 100.0),
        ]];
        assert!(tartan(&inf, FillRule::NonZero, &sett, 4.0, 30.0, 0.0, 0.0).is_empty());
    }
}

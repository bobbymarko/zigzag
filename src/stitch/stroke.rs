//! Running stitch along a line (satin columns live in `satin.rs`).

use crate::geom::{P, Polyline, stitch_along};

/// How far a running stitch may pass from the line it's sewn along, units
/// (0.1 mm, a quarter of a 40 wt thread's width): what shortens stitches
/// round a curve.
pub const RUN_TOLERANCE: f64 = 1.0;

/// Running stitch along `line`, `passes` times back and forth (odd = ends at the far end).
/// Stitches of `len`, shorter round curves and up to corners (see
/// [`stitch_along`]).
pub fn running(line: &[P], closed: bool, len: f64, passes: u32) -> Polyline {
    let mut base: Polyline = line.to_vec();
    if closed && base.len() > 2 {
        base.push(base[0]);
    }
    let one = stitch_along(&base, len, RUN_TOLERANCE);
    let mut out = one.clone();
    for pass in 1..passes.max(1) {
        if pass % 2 == 1 {
            out.extend(one.iter().rev().skip(1));
        } else {
            out.extend(one.iter().skip(1));
        }
    }
    out
}

/// Lines that meet, each group of them as one line to sew: what a letter
/// of a single-line font is (an H is three strokes, touching), sewn in
/// one piece of thread the way hand embroiderers and digitizers sew
/// redwork. Where the strokes branch it goes down one, comes back along
/// it over its own stitches, and carries on; strokes are joined where one
/// ends on another or they cross (within `tol`). The groups come out in
/// the order their first strokes are in.
pub fn joined(lines: &[Polyline], tol: f64) -> Vec<Polyline> {
    // Each line's points, with the places others meet it added.
    let mut pts: Vec<Polyline> = lines.iter().filter(|l| l.len() >= 2).cloned().collect();
    let bounds: Vec<(P, P)> = pts
        .iter()
        .map(|l| {
            let mut lo = P::new(f64::MAX, f64::MAX);
            let mut hi = P::new(f64::MIN, f64::MIN);
            for q in l {
                lo = P::new(lo.x.min(q.x), lo.y.min(q.y));
                hi = P::new(hi.x.max(q.x), hi.y.max(q.y));
            }
            (lo - P::new(tol, tol), hi + P::new(tol, tol))
        })
        .collect();
    let near = |a: usize, b: usize| {
        let ((alo, ahi), (blo, bhi)) = (bounds[a], bounds[b]);
        alo.x <= bhi.x && blo.x <= ahi.x && alo.y <= bhi.y && blo.y <= ahi.y
    };
    // (line, segment, where along it) for every meeting found.
    let mut cuts: Vec<(usize, usize, P)> = Vec::new();
    for a in 0..pts.len() {
        for b in 0..pts.len() {
            if !near(a, b) {
                continue;
            }
            // A point (end or interior vertex) of `a` on a segment of `b`.
            if a != b {
                for &end in &pts[a] {
                    for (k, w) in pts[b].windows(2).enumerate() {
                        let q = closest_on(w[0], w[1], end);
                        if q.dist(end) <= tol {
                            cuts.push((b, k, q));
                        }
                    }
                }
            }
            // Crossings (each pair once; a line may cross itself).
            if b < a {
                continue;
            }
            for (i, u) in pts[a].windows(2).enumerate() {
                for (k, v) in pts[b].windows(2).enumerate() {
                    if a == b && k <= i + 1 {
                        continue;
                    }
                    if let Some(x) = crossing(u[0], u[1], v[0], v[1]) {
                        cuts.push((a, i, x));
                        cuts.push((b, k, x));
                    }
                }
            }
        }
    }
    // Put the cuts into the lines, the last segment first so the indices
    // of those before stay put, in order along each segment.
    cuts.sort_by(|x, y| {
        (x.0, x.1)
            .cmp(&(y.0, y.1))
            .then_with(|| {
                let s = pts[x.0][x.1];
                s.dist(x.2).total_cmp(&s.dist(y.2))
            })
    });
    let mut cut_at: Vec<Vec<usize>> = vec![Vec::new(); pts.len()];
    for (line, seg, q) in cuts.into_iter().rev() {
        let l = &mut pts[line];
        let (s, e) = (l[seg], l[seg + 1]);
        let k = if q.dist(s) <= tol * 0.25 {
            seg
        } else if q.dist(e) <= tol * 0.25 {
            seg + 1
        } else {
            l.insert(seg + 1, q);
            for c in cut_at[line].iter_mut() {
                if *c > seg {
                    *c += 1;
                }
            }
            seg + 1
        };
        cut_at[line].push(k);
    }
    // Nodes: the lines' ends and cuts, those within `tol` one node.
    // Spatial hash grid with cell >= tol so every candidate within `tol` lies
    // in the 3x3 neighborhood; keep the lowest matching index for exact parity.
    let mut nodes: Vec<P> = Vec::new();
    let cell = tol.max(1e-6);
    let mut node_grid: std::collections::HashMap<(i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    let mut node_of = |q: P| -> usize {
        let cx = (q.x / cell).floor() as i64;
        let cy = (q.y / cell).floor() as i64;
        let mut best: Option<usize> = None;
        for dy in -1..=1i64 {
            for dx in -1..=1i64 {
                if let Some(bucket) = node_grid.get(&(cx + dx, cy + dy)) {
                    for &i in bucket {
                        if best.is_none_or(|b| i < b) && nodes[i].dist(q) <= tol {
                            best = Some(i);
                        }
                    }
                }
            }
        }
        match best {
            Some(i) => i,
            None => {
                let i = nodes.len();
                nodes.push(q);
                node_grid.entry((cx, cy)).or_default().push(i);
                i
            }
        }
    };
    // Edges: the pieces of line between nodes.
    let mut edges: Vec<(usize, usize, Polyline)> = Vec::new();
    for (li, l) in pts.iter().enumerate() {
        let mut at: Vec<usize> = cut_at[li].clone();
        at.push(0);
        at.push(l.len() - 1);
        at.sort_unstable();
        at.dedup();
        // (A whole stroke, short as it may be, is something drawn: a full
        // stop, the dot of an i. Only what a cut leaves over is dropped.)
        let whole = at.len() == 2;
        for w in at.windows(2) {
            let piece = l[w[0]..=w[1]].to_vec();
            let short = crate::geom::polyline_length(&piece) <= tol && !whole;
            if short && w[0] != 0 {
                continue;
            }
            let (a, b) = (node_of(piece[0]), node_of(*piece.last().unwrap()));
            if a == b && short {
                continue;
            }
            edges.push((a, b, piece));
        }
    }
    let n = nodes.len();
    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, (a, b, _)) in edges.iter().enumerate() {
        at_node[*a].push(k);
        if b != a {
            at_node[*b].push(k);
        }
    }
    let len_of: Vec<f64> = edges
        .iter()
        .map(|(_, _, l)| crate::geom::polyline_length(l))
        .collect();
    let other = |k: usize, from: usize| {
        if edges[k].0 == from {
            edges[k].1
        } else {
            edges[k].0
        }
    };
    // The edge from `from`, in its direction.
    let walk = |k: usize, from: usize| -> Polyline {
        let l = &edges[k].2;
        if edges[k].0 == from {
            l.clone()
        } else {
            l.iter().rev().copied().collect()
        }
    };
    // Partition connected components once upfront so each group searches only
    // its own nodes (sorted ascending to preserve exact lowest-index ties).
    let mut comp_id = vec![usize::MAX; n];
    let mut local_idx = vec![0usize; n];
    let mut comp_nodes: Vec<Vec<usize>> = Vec::new();
    let mut stack = Vec::new();
    for v0 in 0..n {
        if comp_id[v0] != usize::MAX {
            continue;
        }
        let cid = comp_nodes.len();
        let mut members = Vec::new();
        comp_id[v0] = cid;
        stack.push(v0);
        while let Some(v) = stack.pop() {
            members.push(v);
            for &k in &at_node[v] {
                let u = other(k, v);
                if comp_id[u] == usize::MAX {
                    comp_id[u] = cid;
                    stack.push(u);
                }
            }
        }
        members.sort_unstable();
        for (li, &u) in members.iter().enumerate() {
            local_idx[u] = li;
        }
        comp_nodes.push(members);
    }

    let mut sewn = vec![false; edges.len()];
    let mut out = Vec::new();
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize)>> =
        std::collections::BinaryHeap::new();
    for first in 0..edges.len() {
        if sewn[first] {
            continue;
        }
        // Start at an end (a node with an odd number of strokes) of this
        // group if there is one: the leftmost, else the first stroke's.
        let members = &comp_nodes[comp_id[edges[first].0]];
        let cn = members.len();
        let mut cur = members
            .iter()
            .copied()
            .filter(|&v| at_node[v].len() % 2 == 1)
            .min_by(|&a, &b| nodes[a].x.total_cmp(&nodes[b].x))
            .unwrap_or(edges[first].0);
        let mut dist = vec![f64::INFINITY; cn];
        let mut came: Vec<Option<(usize, usize)>> = vec![None; cn];
        let mut done = vec![false; cn];
        let mut path: Polyline = vec![nodes[cur]];
        loop {
            let free: Vec<usize> = at_node[cur].iter().copied().filter(|&k| !sewn[k]).collect();
            if !free.is_empty() {
                // A dead end first (shortest), to come back from at once.
                let dead = |k: usize| {
                    let v = other(k, cur);
                    v != cur && at_node[v].iter().all(|&j| j == k || sewn[j])
                };
                let k = free
                    .iter()
                    .copied()
                    .filter(|&k| dead(k))
                    .min_by(|&a, &b| len_of[a].total_cmp(&len_of[b]))
                    .unwrap_or(free[0]);
                sewn[k] = true;
                path.extend(walk(k, cur).into_iter().skip(1));
                cur = other(k, cur);
                continue;
            }
            // Stuck: back along what's sewn to the nearest node with a
            // stroke still to sew (shortest way, along the strokes).
            dist.fill(f64::INFINITY);
            came.fill(None);
            done.fill(false);
            heap.clear();
            let lcur = local_idx[cur];
            dist[lcur] = 0.0;
            heap.push(std::cmp::Reverse((0.0f64.to_bits(), cur)));
            let mut target = None;
            while let Some(std::cmp::Reverse((_, v))) = heap.pop() {
                let lv = local_idx[v];
                if done[lv] {
                    continue;
                }
                done[lv] = true;
                if at_node[v].iter().any(|&k| !sewn[k]) {
                    target = Some(v);
                    break;
                }
                for &k in &at_node[v] {
                    let u = other(k, v);
                    let lu = local_idx[u];
                    let nd = dist[lv] + len_of[k];
                    if nd < dist[lu] {
                        dist[lu] = nd;
                        came[lu] = Some((k, v));
                        heap.push(std::cmp::Reverse((nd.to_bits(), u)));
                    }
                }
            }
            let Some(t) = target else { break };
            let mut back = Vec::new();
            let mut v = t;
            while let Some((k, from)) = came[local_idx[v]] {
                back.push((k, from));
                v = from;
            }
            for (k, from) in back.into_iter().rev() {
                path.extend(walk(k, from).into_iter().skip(1));
            }
            cur = t;
        }
        out.push(path);
    }
    out
}

/// The point of segment `a b` nearest `q`.
fn closest_on(a: P, b: P, q: P) -> P {
    let d = b - a;
    let l2 = d.dot(d);
    if l2 <= 1e-12 {
        return a;
    }
    a + d * ((q - a).dot(d) / l2).clamp(0.0, 1.0)
}

/// Where segments `a b` and `c d` cross, strictly inside both.
fn crossing(a: P, b: P, c: P, d: P) -> Option<P> {
    let r = b - a;
    let s = d - c;
    let den = crate::geom::cross(r, s);
    if den.abs() < 1e-12 {
        return None;
    }
    let t = crate::geom::cross(c - a, s) / den;
    let u = crate::geom::cross(c - a, r) / den;
    let eps = 1e-6;
    (t > eps && t < 1.0 - eps && u > eps && u < 1.0 - eps).then(|| a + r * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::stitch_along;

    fn line(p: &[(f64, f64)]) -> Polyline {
        p.iter().map(|&(x, y)| P::new(x, y)).collect()
    }

    #[test]
    fn an_h_is_sewn_in_one_piece_going_back_along_a_stroke_once() {
        // Two stems and a bar between their middles.
        let h = [
            line(&[(0.0, 0.0), (0.0, 100.0)]),
            line(&[(60.0, 0.0), (60.0, 100.0)]),
            line(&[(0.0, 50.0), (60.0, 50.0)]),
        ];
        let paths = joined(&h, 2.0);
        assert_eq!(paths.len(), 1);
        let len = crate::geom::polyline_length(&paths[0]);
        // Every stroke once (260), and back along half a stem each side
        // of the bar at most.
        assert!((260.0..=360.0).contains(&len), "{len}");
        // Everything is sewn: each stroke's middle is on the path.
        for q in [(0.0, 25.0), (0.0, 75.0), (60.0, 25.0), (60.0, 75.0), (30.0, 50.0)] {
            let q = P::new(q.0, q.1);
            assert!(
                paths[0]
                    .windows(2)
                    .any(|w| closest_on(w[0], w[1], q).dist(q) < 0.01)
            );
        }
    }

    #[test]
    fn crossing_strokes_join_at_middle_vertices_too() {
        // An X whose crossing is a point in the middle of both lines.
        let x = [
            line(&[(0.0, 0.0), (50.0, 50.0), (100.0, 100.0)]),
            line(&[(0.0, 100.0), (50.0, 50.0), (100.0, 0.0)]),
        ];
        let paths = joined(&x, 2.0);
        assert_eq!(paths.len(), 1, "{paths:?}");
        let len = crate::geom::polyline_length(&paths[0]);
        assert!(len >= 282.0, "{len}");
        // A corner of one on the middle of another, likewise.
        let t = [
            line(&[(0.0, 0.0), (100.0, 0.0)]),
            line(&[(50.0, 0.0), (100.0, 100.0)]),
        ];
        let paths = joined(&t, 2.0);
        assert_eq!(paths.len(), 1, "{paths:?}");
    }

    #[test]
    fn crossing_strokes_join_and_apart_ones_do_not() {
        let x = [
            line(&[(0.0, 0.0), (100.0, 100.0)]),
            line(&[(0.0, 100.0), (100.0, 0.0)]),
            // An i's dot, apart.
            line(&[(200.0, 0.0), (200.0, 5.0)]),
        ];
        let paths = joined(&x, 2.0);
        assert_eq!(paths.len(), 2);
        let len = crate::geom::polyline_length(&paths[0]);
        // Both diagonals (283), and back along two of the four arms to
        // reach the last (141): four ends, so two of them have to be
        // joined by stitches sewn twice. No shorter way exists.
        assert!(len > 282.0 && len < 425.0, "{len}");
    }

    #[test]
    fn a_stroke_shorter_than_the_tolerance_is_still_sewn() {
        // A full stop beside a stem: 0.3 units long, tolerance 5.
        let dot = line(&[(40.0, 100.0), (40.3, 100.0)]);
        let paths = joined(&[line(&[(0.0, 0.0), (0.0, 100.0)]), dot.clone()], 5.0);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[1], dot);
        // (What a crossing leaves over, as short, is still dropped: the
        // bar of a T overshooting its stem by a hair.)
        let t = [
            line(&[(0.0, 0.0), (0.0, 100.0)]),
            line(&[(-1.0, 50.0), (60.0, 50.0)]),
        ];
        let paths = joined(&t, 5.0);
        assert_eq!(paths.len(), 1);
        assert!(paths[0].iter().all(|p| p.x > -0.5), "{:?}", paths[0]);
    }

    #[test]
    fn a_closed_stroke_is_sewn_round_once() {
        let o = [line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)])];
        let paths = joined(&o, 1.0);
        assert_eq!(paths.len(), 1);
        assert!((crate::geom::polyline_length(&paths[0]) - 40.0).abs() < 1e-9);
    }

    /// What broke a customer's thread (2026-12-03): the walk round the
    /// inside of a fill's outline, sewn with a stitch at every point of
    /// it, a tenth of a millimetre from the next where the outline was a
    /// curve drawn in many short pieces.
    #[test]
    fn a_curve_in_many_short_pieces_is_sewn_in_stitches_of_a_length() {
        // A 6 mm circle, its points in pairs 0.1 mm apart every 0.5 mm.
        let mut ring = Vec::new();
        let n = 38;
        for i in 0..n {
            for da in [0.0, 0.0033] {
                let a = std::f64::consts::TAU * i as f64 / n as f64 + da;
                ring.push(P::new(30.0 * a.cos(), 30.0 * a.sin()));
            }
        }
        let r = running(&ring, true, 20.0, 1);
        let shortest = r.windows(2).map(|w| w[0].dist(w[1])).fold(f64::MAX, f64::min);
        let longest = r.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max);
        assert!(shortest > 10.0 && longest <= 20.0 + 1e-3, "{shortest} {longest}");
        assert_eq!(r.first(), r.last(), "all the way round");
        // No stitch cuts further inside the curve than the tolerance
        // (from the ring, itself up to 0.01 mm inside the circle).
        for w in r.windows(2) {
            let mid = w[0].lerp(w[1], 0.5);
            assert!(mid.len() > 30.0 - RUN_TOLERANCE - 0.15, "{}", mid.len());
        }
    }

    #[test]
    fn corners_are_sewn_and_the_points_of_a_straight_line_are_not() {
        // A line with points along it that turn nothing: stitches of one
        // length, as if they weren't there.
        let line = vec![P::new(0.0, 0.0), P::new(7.0, 0.0), P::new(8.0, 0.0), P::new(100.0, 0.0)];
        let r = stitch_along(&line, 25.0, 1.0);
        assert_eq!(r.len(), 5);
        assert!(r.windows(2).all(|w| (w[0].dist(w[1]) - 25.0).abs() < 1e-3), "{r:?}");
        // A square's corners each get a stitch, and its sides are divided
        // evenly: what keeping every point gave.
        let sq = vec![
            P::new(0.0, 0.0),
            P::new(70.0, 0.0),
            P::new(70.0, 70.0),
            P::new(0.0, 70.0),
            P::new(0.0, 0.0),
        ];
        let r = stitch_along(&sq, 20.0, 1.0);
        let old = crate::geom::resample_keep_corners(&sq, 20.0);
        assert_eq!(r.len(), old.len());
        assert!(r.iter().zip(&old).all(|(a, b)| a.dist(*b) < 1e-3), "{r:?}");
        // A corner an outline moved inward turns in two steps is one
        // corner: no stitch between the two.
        let bevel = vec![P::new(0.0, 0.0), P::new(50.0, 0.0), P::new(50.7, 0.7), P::new(50.7, 50.0)];
        let r = stitch_along(&bevel, 25.0, 1.0);
        let shortest = r.windows(2).map(|w| w[0].dist(w[1])).fold(f64::MAX, f64::min);
        assert!(shortest > 15.0, "{r:?}");
    }

    #[test]
    fn what_is_left_at_the_end_of_a_curve_is_shared_with_the_stitch_before() {
        // A quarter of a 2 mm circle and a little more: stitches as long
        // as the curve lets them be would leave a sliver at the end.
        for extra in [0.01, 0.05, 0.1, 0.2, 0.3] {
            let arc: Vec<P> = (0..=200)
                .map(|i| {
                    let a = (std::f64::consts::FRAC_PI_2 + extra) * i as f64 / 200.0;
                    P::new(10.0 * a.cos(), 10.0 * a.sin())
                })
                .collect();
            let r = stitch_along(&arc, 25.0, 1.0);
            let lens: Vec<f64> = r.windows(2).map(|w| w[0].dist(w[1])).collect();
            let longest = lens.iter().copied().fold(0.0, f64::max);
            let shortest = lens.iter().copied().fold(f64::MAX, f64::min);
            assert!(shortest > 0.3 * longest, "{extra}: {lens:?}");
            assert_eq!(r.last(), arc.last());
        }
    }

    #[test]
    fn running_respects_length_and_passes() {
        let line = vec![P::new(0.0, 0.0), P::new(100.0, 0.0)];
        let r = running(&line, false, 25.0, 1);
        assert_eq!(r.len(), 5);
        let double = running(&line, false, 25.0, 2);
        assert_eq!(double.len(), 9);
        assert!(double.iter().eq(double.iter().rev()));
        let bean = running(&line, false, 25.0, 3);
        assert_eq!(bean.len(), 13);
        assert_eq!(bean.last().unwrap().x, 100.0);
    }
}

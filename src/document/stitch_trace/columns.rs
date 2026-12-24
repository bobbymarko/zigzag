//! The satin columns in a run's needle points: where each has its two
//! edges, the way its stitches lie, and where it breaks off.
use crate::bezier::{BezPath, SubPath};
use crate::design::simplify_line;
use crate::document::columns::{open, rung};
use crate::geom::{P, polyline_length};

/// Stitches over and back that go on a step further along (0.1 mm) are an
/// open zigzag, underlay as a rule, not satin.
const STEP: f64 = 9.0;
/// Fewer stitches across than this are a tie or a turn in the travel.
const FEWEST: usize = 5;
/// An edge that steps in or out along the stitches by more than this much of
/// their length is where a wide shape has another beside it.
const STEPS: f64 = 0.25;
/// And by more than this, it's another shape.
const ELSEWHERE: f64 = 0.7;
/// How far a stitch between two rungs may land from where it did, of the
/// column's width: with few rungs to move by hand, and as closely as it
/// takes.
pub const LOOSELY: f64 = 0.25;
pub const CLOSELY: f64 = 0.1;
/// Whatever its width, no less than needle points jitter, and no more than
/// a stitch (0.1 mm).
const TURN_TOL: (f64, f64) = (1.5, 6.0);
/// How far an edge's curve may run from its needle points, once they're
/// evened out: about what they're rounded to in a file.
const EDGE_TOL: f64 = 2.0;
/// An edge that turns this far within a few stitches (degrees) has a corner.
const CORNER: f64 = 50.0;
/// Two columns' ends nearer than this are at one place.
const SAME_END: f64 = 15.0;

/// One satin column as sewn: each stitch across it, all the same way over.
pub(super) struct Column {
    pub across: Vec<[P; 2]>,
}

/// Where the needle turns: without the points along a stitch that's split.
fn turns(pts: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::new();
    for &p in pts {
        if out.last().is_some_and(|q| q.dist(p) < 0.5) {
            continue;
        }
        if let [.., a, b] = out[..]
            && (b - a).norm().dot((p - b).norm()) > 0.94
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

/// The columns in a run, each as far as its edges go on smoothly: where one
/// steps, it breaks off.
pub(super) fn columns(pts: &[P]) -> Vec<Column> {
    let q = turns(pts);
    find(&q, |k| q[k].dist(q[k + 2]), |_| false)
}

/// The columns in a run, followed on where an edge steps in or out along the
/// stitches, as a wide shape's does. They break off there too, but only
/// into columns: what's between two steps and too short to be one goes with
/// what's before it.
pub(super) fn followed(pts: &[P]) -> Vec<Column> {
    let q = turns(pts);
    let on = |k: usize| {
        let (stitch, on) = (q[k + 1] - q[k], q[k + 2] - q[k]);
        let along = on.dot(stitch.norm());
        (on, stitch.norm() * along, along.abs() / stitch.len().max(q[k + 1].dist(q[k + 2])))
    };
    let far = |k: usize| {
        let (on, along, share) = on(k);
        if share > ELSEWHERE { on.len() } else { (on - along).len() }
    };
    find(&q, far, |k| on(k).2 > STEPS)
}

/// The columns through the turns `q`: `far` is how far on the needle is when
/// it's back on the side it was at turn `k`, `steps` whether an edge steps
/// there.
fn find(q: &[P], far: impl Fn(usize) -> f64, steps: impl Fn(usize) -> bool) -> Vec<Column> {
    // (Along both edges, on average: round a bend the outer one's is long.)
    let step = |k: usize| {
        let one = far(k);
        let next = if k + 3 < q.len() { far(k + 1) } else { one };
        let last = if k > 0 { far(k - 1) } else { one };
        (one + next.min(last)) * 0.5
    };
    let back = |k: usize| {
        k + 2 < q.len()
            && step(k) < STEP
            && (q[k + 1] - q[k]).norm().dot((q[k + 2] - q[k + 1]).norm()) < -0.5
    };
    let mut out = Vec::new();
    let mut k = 0;
    while k + 2 < q.len() {
        let first = k;
        while back(k) {
            k += 1;
        }
        // Points `first` to `k + 1`, a stitch across between each two.
        let mut from = first;
        for to in first..=k {
            let n = to + 1 - from;
            if n < FEWEST || (to < k && (k - to < FEWEST || !steps(to))) {
                continue;
            }
            let across: Vec<[P; 2]> = (from..=to)
                .map(|j| if (j - from).is_multiple_of(2) { [q[j], q[j + 1]] } else { [q[j + 1], q[j]] })
                .collect();
            from = to + 1;
            let mut widths: Vec<f64> = across.iter().map(|[a, b]| a.dist(*b)).collect();
            widths.sort_by(f64::total_cmp);
            let c = Column { across };
            // (Over and back in one place, it's a tie.)
            if widths[widths.len() / 2] >= 8.0 && c.length() >= 5.0 {
                out.push(c);
            }
        }
        k = k.max(first + 1);
    }
    out
}

impl Column {
    fn length(&self) -> f64 {
        let middles: Vec<P> = self.across.windows(2).map(|w| (w[0][0] + w[0][1] + w[1][0] + w[1][1]) * 0.25).collect();
        polyline_length(&middles)
    }

    /// How far on each stitch over is from the one before it, square to the
    /// way they lie (0.1 mm): how an outline's satin is spaced.
    pub fn spacing(&self) -> f64 {
        self.step(|v, along| (v - along * v.dot(along)).len())
    }

    /// How far on it is along the edge (0.1 mm): how a satin between two
    /// rails is spaced.
    pub fn spacing_along(&self) -> f64 {
        self.step(|v, _| v.len())
    }

    /// `far` from one stitch over to the next, on the edge where it's
    /// furthest: on average, but for the odd ones.
    fn step(&self, far: impl Fn(P, P) -> f64) -> f64 {
        let mut steps: Vec<f64> = self
            .across
            .windows(3)
            .map(|w| {
                let along = (w[1][1] - w[1][0]).norm();
                let on = |s: usize| far(w[2][s] - w[0][s], along);
                on(0).max(on(1))
            })
            .collect();
        steps.sort_by(f64::total_cmp);
        // (Needle points are to a tenth of a millimetre: one step's 4, the
        // next one's 5.)
        let half = &steps[steps.len() / 4..steps.len() - steps.len() / 4];
        half.iter().sum::<f64>() / half.len() as f64
    }

    /// It drawn: its two edges, then a rung wherever its stitches turn, so
    /// they land within `by` of its width from where they did.
    pub fn path(&self, by: f64) -> Option<BezPath> {
        let side = |s: usize| -> Vec<P> {
            // (Each point is the end of two stitches.)
            let mut l: Vec<P> = Vec::new();
            for c in &self.across {
                if l.last().is_none_or(|q| q.dist(c[s]) > 0.05) {
                    l.push(c[s]);
                }
            }
            // Short stitches stop inside the edge: the two on either side
            // of one say where it is.
            let inner = |k: usize| {
                let m = l[k - 1].lerp(l[k + 1], 0.5);
                let over = self
                    .across
                    .iter()
                    .find(|c| c[s].dist(l[k]) < 0.05)
                    .map_or(P::default(), |c| c[1 - s] - c[s]);
                let deep = (l[k] - m).dot(over.norm());
                deep > 3.0 && deep > 0.1 * over.len()
            };
            (0..l.len()).filter(|&k| k == 0 || k + 1 == l.len() || !inner(k)).map(|k| l[k]).collect()
        };
        let (a, b) = (side(0), side(1));
        if a.len() < 2 || b.len() < 2 {
            return None;
        }
        // How far along both edges each stitch is, but for the short ones.
        let along = |l: &[P]| {
            let mut at = vec![0.0];
            for w in l.windows(2) {
                at.push(at[at.len() - 1] + w[0].dist(w[1]));
            }
            at
        };
        let (at_a, at_b) = (along(&a), along(&b));
        let on = |l: &[P], at: &[f64], p: P| l.iter().position(|q| q.dist(p) < 0.05).map(|k| at[k]);
        let steps: Vec<P> = self
            .across
            .iter()
            .filter_map(|c| Some(P::new(on(&a, &at_a, c[0])?, on(&b, &at_b, c[1])?)))
            .collect();
        let mut widths: Vec<f64> = self.across.iter().map(|c| c[0].dist(c[1])).collect();
        widths.sort_by(f64::total_cmp);
        let turns = simplify_line(&steps, (widths[widths.len() / 2] * by).clamp(TURN_TOL.0, TURN_TOL.1));
        let turns = turns.get(1..turns.len().saturating_sub(1)).unwrap_or(&[]);
        let at = |l: &[P], along: &[f64], x: f64| l[along.partition_point(|&d| d < x - 1e-6).min(l.len() - 1)];
        // As few points as follow it, so it can be reshaped by hand.
        let mut path = vec![edge(&a), edge(&b)];
        path.extend(turns.iter().map(|q| rung(at(&a, &at_a, q.x), at(&b, &at_b, q.y))));
        Some(path)
    }

    /// Stitches of it to lay a shape's along: near both ends, and wherever
    /// they turn between.
    pub fn directions(&self) -> Vec<[P; 2]> {
        let n = self.across.len();
        let angles: Vec<P> = self
            .across
            .iter()
            .scan((0.0, None::<P>), |(at, last), c| {
                let m = c[0].lerp(c[1], 0.5);
                *at += last.map_or(0.0, |l| l.dist(m));
                *last = Some(m);
                let v = c[1] - c[0];
                Some(P::new(*at, v.y.atan2(v.x)))
            })
            .scan(None::<f64>, |last, q| {
                // (Unwound, so a turn past half way round goes on.)
                let mut a = q.y;
                if let Some(l) = *last {
                    a -= ((a - l) / std::f64::consts::TAU).round() * std::f64::consts::TAU;
                }
                *last = Some(a);
                // (A tenth of a radian counts as a unit.)
                Some(P::new(q.x * 0.01, a * 10.0))
            })
            .collect();
        let mut keep: Vec<usize> = simplify_line(&angles, 1.5)
            .iter()
            .filter_map(|q| angles.iter().position(|p| p.dist(*q) < 1e-9))
            .map(|k| k.clamp((n / 20).max(1), n - 1 - (n / 20).max(1)))
            .chain([n / 2])
            .collect();
        keep.sort_unstable();
        keep.dedup();
        keep.into_iter().map(|k| self.across[k]).collect()
    }

    /// Its two ends, the first and last stitch across it.
    pub fn ends(&self) -> [[P; 2]; 2] {
        [self.across[0], self.across[self.across.len() - 1]]
    }
}

/// How many ends of either's columns the other has nowhere near: where one
/// breaks and the other doesn't. A few stitches' worth hardly shows, and
/// isn't counted.
pub(super) fn breaks_apart(a: &[Column], b: &[Column]) -> usize {
    let ends = |c: &[Column]| -> Vec<[P; 2]> {
        c.iter().filter(|c| c.across.len() >= 8 && c.length() >= 10.0).flat_map(Column::ends).collect()
    };
    let all = |c: &[Column]| -> Vec<[P; 2]> { c.iter().flat_map(Column::ends).collect() };
    let lost = |from: &[[P; 2]], to: &[[P; 2]]| {
        from.iter()
            .filter(|e| {
                let (m, wide) = (e[0].lerp(e[1], 0.5), e[0].dist(e[1]));
                !to.iter().any(|t| t[0].lerp(t[1], 0.5).dist(m) < SAME_END.max(0.35 * wide))
            })
            .count()
    };
    lost(&ends(a), &all(b)) + lost(&ends(b), &all(a))
}

/// A column's edge through its needle points, `l`.
fn edge(l: &[P]) -> SubPath {
    let n = l.len();
    // (To a tenth of a millimetre, they jitter: each goes to the middle of
    // it and its neighbours, but for a corner.)
    let even: Vec<P> = (0..n)
        .map(|k| {
            let r = k.min(n - 1 - k).min(2);
            if r == 0 {
                return l[k];
            }
            let (into, out) = ((l[k] - l[k - r]).norm(), (l[k + r] - l[k]).norm());
            if into.dot(out) < CORNER.to_radians().cos() {
                return l[k];
            }
            let sum = l[k - r..=k + r].iter().fold(P::default(), |s, p| s + *p);
            sum * (1.0 / (2 * r + 1) as f64)
        })
        .collect();
    crate::bezier::fit_outline(&even, false, EDGE_TOL, 2.0 * CORNER)
        .filter(|s| s.anchors.len() >= 2)
        .unwrap_or_else(|| open(&even))
}

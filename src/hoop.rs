//! Hoop shapes: the sewing field a hoop really has, and how a design sits in
//! one.
//!
//! A hoop's size is its sewing field in mm, width by height, centred on the
//! design's origin. One that isn't a plain rectangle says so with its
//! [`HoopShape`]. Shapes come from what makers publish (`machine/profiles.json`
//! and `machine/accessory_hoops.json`); a hoop nobody publishes a shape for is
//! a plain rectangle, never a guess.
//!
//! (`crates/core/build.rs` compiles this file too, to read the hoops in those
//! files by the same rules: it uses nothing else of the crate.)

/// The outline of a hoop's sewing field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoopShape {
    /// A plain rectangle: the whole sewing field is sewable.
    Rect,
    /// A rectangle with corners rounded off by this radius, mm.
    Rounded { radius: f64 },
    /// A circle, the smaller of the hoop's two sides across.
    Round,
    /// An ellipse as wide and as high as the hoop.
    Oval,
}

impl HoopShape {
    /// As files and agents write it: `rect`, `round`, `oval`, or a corner
    /// radius in mm, `r19`.
    pub fn parse(v: &str) -> Option<HoopShape> {
        match v {
            "rect" => Some(HoopShape::Rect),
            "round" => Some(HoopShape::Round),
            "oval" => Some(HoopShape::Oval),
            _ => {
                let radius: f64 = v.strip_prefix('r')?.parse().ok()?;
                (radius.is_finite() && radius > 0.0 && radius <= 500.0).then_some(HoopShape::Rounded { radius })
            }
        }
    }

    /// [`HoopShape::parse`]'s inverse.
    pub fn id(&self) -> String {
        match self {
            HoopShape::Rect => "rect".into(),
            HoopShape::Round => "round".into(),
            HoopShape::Oval => "oval".into(),
            HoopShape::Rounded { radius } => format!("r{radius}"),
        }
    }
}

/// A hoop's sewing field: its size and its shape, in mm, centred on the
/// design's origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hoop {
    /// Width, mm.
    pub w: f64,
    /// Height, mm.
    pub h: f64,
    pub shape: HoopShape,
}

/// A point this close to the edge counts as inside: arithmetic, mm.
pub const SLACK: f64 = 1e-6;

impl Hoop {
    pub const fn new(w: f64, h: f64, shape: HoopShape) -> Hoop {
        Hoop { w, h, shape }
    }

    /// A plain rectangular hoop.
    pub const fn rect(w: f64, h: f64) -> Hoop {
        Hoop::new(w, h, HoopShape::Rect)
    }

    pub fn size(&self) -> (f64, f64) {
        (self.w, self.h)
    }

    /// A hoop as files and agents write it: `130x180`, or with its shape
    /// after it, `130x130 round`, `83x83 r19`. A round one is as wide as
    /// it's high.
    pub fn parse(v: &str) -> Option<Hoop> {
        Self::parse_with(v, |_| HoopShape::Rect)
    }

    /// A machine may know the shape of a size given without a suffix.
    /// Spaces around the separator are part of the size in either case.
    pub fn parse_with(v: &str, default: impl FnOnce((f64, f64)) -> HoopShape) -> Option<Hoop> {
        let (w, rest) = v.trim().split_once(['x', 'X', '×'])?;
        let mut rest = rest.split_whitespace();
        let (w, h): (f64, f64) = (w.trim().parse().ok()?, rest.next()?.parse().ok()?);
        let shape = match rest.next() {
            Some(s) => HoopShape::parse(s)?,
            None => default((w, h)),
        };
        if rest.next().is_some() {
            return None;
        }
        let sides = 10.0..=1000.0;
        (sides.contains(&w) && sides.contains(&h) && (shape != HoopShape::Round || w == h))
            .then_some(Hoop::new(w, h, shape))
    }

    /// The corner radius in mm: 0 for a plain rectangle, half the smaller
    /// side for a circle, and never more than that.
    pub fn corner_radius(&self) -> f64 {
        let half = self.w.min(self.h) / 2.0;
        match self.shape {
            HoopShape::Rect | HoopShape::Oval => 0.0,
            HoopShape::Rounded { radius } => radius.clamp(0.0, half),
            HoopShape::Round => half,
        }
    }

    /// How far the point `(x, y)` mm from the hoop's centre is inside the
    /// sewing field: positive inside, 0 on the edge, negative outside.
    pub fn clearance(&self, x: f64, y: f64) -> f64 {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        match self.shape {
            HoopShape::Round => a.min(b) - x.hypot(y),
            HoopShape::Oval => oval_clearance(a, b, x.abs(), y.abs()),
            HoopShape::Rect | HoopShape::Rounded { .. } => {
                let r = self.corner_radius();
                let (dx, dy) = (x.abs() - (a - r), y.abs() - (b - r));
                if dx > 0.0 && dy > 0.0 && r > 0.0 {
                    r - dx.hypot(dy)
                } else {
                    (a - x.abs()).min(b - y.abs())
                }
            }
        }
    }

    /// The least clearance of any of `pts` (mm from the centre): negative
    /// if any is outside, `INFINITY` if there are none.
    pub fn room_over(&self, pts: &[(f64, f64)]) -> f64 {
        pts.iter().map(|&(x, y)| self.clearance(x, y)).fold(f64::INFINITY, f64::min)
    }

    /// Whether `pts` (mm, wherever they are) fit with `margin` mm to spare
    /// all round once their bounding box is centred: as they sit, or with
    /// `turn`, a quarter turn round.
    pub fn holds(&self, pts: &[(f64, f64)], margin: f64, turn: bool) -> bool {
        let pts = centred(pts);
        let room = |h: &Hoop| h.room_over(&pts) >= margin - SLACK;
        // (Every shape is the same mirrored: turning the hoop does for
        // turning the design.)
        room(self) || (turn && room(&Hoop::new(self.h, self.w, self.shape)))
    }

    /// Whether a box `w` × `h` mm, centred, fits, corners and all: for a
    /// design of which only the size is known.
    pub fn fits_size(&self, w: f64, h: f64, turn: bool) -> bool {
        self.holds(&corners((0.0, 0.0), (w, h)), 0.0, turn)
    }

    /// The largest scale at which `pts`, centred, fit with `margin` mm to
    /// spare all round: over 1 for a design smaller than the hoop. `None`
    /// for one with no size, or a hoop with no room.
    pub fn fit_scale(&self, pts: &[(f64, f64)], margin: f64) -> Option<f64> {
        let pts = centred(pts);
        let (bw, bh) = pts.iter().fold((0.0f64, 0.0f64), |m, p| (m.0.max(p.0.abs() * 2.0), m.1.max(p.1.abs() * 2.0)));
        if bw.max(bh) < 1e-6 || self.w.min(self.h) <= 2.0 * margin {
            return None;
        }
        // What the hoop's bounding box allows; inside a shape, less.
        let most = ((self.w - 2.0 * margin) / bw.max(1e-9)).min((self.h - 2.0 * margin) / bh.max(1e-9));
        let fits = |k: f64| pts.iter().all(|&(x, y)| self.clearance(x * k, y * k) >= margin - SLACK);
        if fits(most) {
            return Some(most);
        }
        let (mut low, mut high) = (0.0, most);
        for _ in 0..48 {
            let mid = (low + high) / 2.0;
            if fits(mid) { low = mid } else { high = mid }
        }
        (low > 1e-9).then_some(low)
    }

    /// The field `by` mm in from its edge all round. `None` if there's
    /// nothing left.
    pub fn inset(&self, by: f64) -> Option<Hoop> {
        let (w, h) = (self.w - 2.0 * by, self.h - 2.0 * by);
        let shape = match self.shape {
            HoopShape::Rounded { .. } if self.corner_radius() > by => {
                HoopShape::Rounded { radius: self.corner_radius() - by }
            }
            HoopShape::Rounded { .. } => HoopShape::Rect,
            s => s,
        };
        (w > 0.0 && h > 0.0).then_some(Hoop::new(w, h, shape))
    }

    /// The outline as a closed polygon of points mm from the centre, with
    /// `steps` points to each rounded quarter.
    pub fn outline(&self, steps: usize) -> Vec<(f64, f64)> {
        use std::f64::consts::FRAC_PI_2;
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        // Each quarter: an arc about a centre, rx by ry.
        let (rx, ry) = match self.shape {
            HoopShape::Oval => (a, b),
            _ => (self.corner_radius(), self.corner_radius()),
        };
        if rx <= 0.0 {
            return vec![(a, -b), (a, b), (-a, b), (-a, -b)];
        }
        let (a, b) = if self.shape == HoopShape::Round { (rx, ry) } else { (a, b) };
        let steps = steps.max(1);
        let mut out = Vec::with_capacity(4 * (steps + 1));
        for (k, (sx, sy)) in [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)].into_iter().enumerate() {
            for i in 0..=steps {
                let t = FRAC_PI_2 * (k as f64 - 1.0 + i as f64 / steps as f64);
                out.push((sx * (a - rx) + rx * t.cos(), sy * (b - ry) + ry * t.sin()));
            }
        }
        out
    }
}

/// How far `(x, y)`, both 0 or more, is inside the ellipse of semi-axes
/// `a`, `b`: the distance to its nearest point, by halving the angle to it.
fn oval_clearance(a: f64, b: f64, x: f64, y: f64) -> f64 {
    let gap = |t: f64| (a * t.cos() - x).hypot(b * t.sin() - y);
    // (The nearest point of the quarter is where the curve is square to the
    // way there. Inside, more than one may be: the best of a few stretches.)
    const STRETCHES: usize = 16;
    let step = std::f64::consts::FRAC_PI_2 / STRETCHES as f64;
    let at = (0..=STRETCHES).min_by(|&i, &j| gap(i as f64 * step).total_cmp(&gap(j as f64 * step))).unwrap_or(0) as f64 * step;
    let (mut low, mut high) = ((at - step).max(0.0), (at + step).min(std::f64::consts::FRAC_PI_2));
    for _ in 0..40 {
        let (m, n) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if gap(m) < gap(n) { high = n } else { low = m }
    }
    let d = gap((low + high) / 2.0);
    if (x / a).powi(2) + (y / b).powi(2) <= 1.0 { d } else { -d }
}

/// The corners of a box, for a design of which only the box counts.
pub fn corners(min: (f64, f64), max: (f64, f64)) -> [(f64, f64); 4] {
    [min, (max.0, min.1), max, (min.0, max.1)]
}

/// `pts` moved so their bounding box is centred on the origin.
pub fn centred(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let (mut min, mut max) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in pts {
        min = (min.0.min(p.0), min.1.min(p.1));
        max = (max.0.max(p.0), max.1.max(p.1));
    }
    let c = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
    pts.iter().map(|p| (p.0 - c.0, p.1 - c.1)).collect()
}

/// The corners of the convex hull of `pts`. A hoop's shape is convex, so a
/// design fits one exactly where its hull does: a few points to ask about
/// instead of every stitch.
pub fn hull(mut pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.retain(|p| p.0.is_finite() && p.1.is_finite());
    pts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut out: Vec<(f64, f64)> = Vec::new();
    for back in [false, true] {
        let from = out.len();
        let mut add = |p: (f64, f64)| {
            while out.len() >= from + 2 {
                let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
                if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(p);
        };
        if back { pts.iter().rev().for_each(|&p| add(p)) } else { pts.iter().for_each(|&p| add(p)) }
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUND: Hoop = Hoop::new(100.0, 100.0, HoopShape::Round);

    fn circle(r: f64, c: (f64, f64)) -> Vec<(f64, f64)> {
        (0..360).map(|d| (d as f64).to_radians()).map(|t| (c.0 + r * t.cos(), c.1 + r * t.sin())).collect()
    }

    #[test]
    fn a_hoop_is_written_and_read_with_its_shape() {
        assert_eq!(Hoop::parse("130x180"), Some(Hoop::rect(130.0, 180.0)));
        assert_eq!(Hoop::parse("130 × 180"), Some(Hoop::rect(130.0, 180.0)));
        assert_eq!(Hoop::parse("100x100 round"), Some(ROUND));
        for size in ["100x100", "100 x 100", "100 × 100", "100X 100", "100\t×\t100"] {
            assert_eq!(Hoop::parse_with(size, |_| HoopShape::Round), Some(ROUND));
            assert_eq!(Hoop::parse_with(&format!("{size} rect"), |_| HoopShape::Round), Some(Hoop::rect(100., 100.)));
            assert_eq!(Hoop::parse(&format!("{size} round")), Some(ROUND));
        }
        assert!(Hoop::parse("100x100 round rect").is_none());
        assert_eq!(Hoop::parse("83x83 r18.5").unwrap().shape, HoopShape::Rounded { radius: 18.5 });
        for bad in ["100x120 round", "100x100 star", "100x100 r-3", "100x100 rNaN", "5x100", "100"] {
            assert_eq!(Hoop::parse(bad), None, "{bad}");
        }
        for s in [HoopShape::Rect, HoopShape::Round, HoopShape::Oval, HoopShape::Rounded { radius: 18.5 }] {
            assert_eq!(HoopShape::parse(&s.id()), Some(s));
        }
    }

    #[test]
    fn a_plain_rectangle_is_its_bounding_box() {
        let h = Hoop::rect(100.0, 60.0);
        assert!((h.clearance(40.0, 20.0) - 10.0).abs() < 1e-9);
        assert!(h.fits_size(100.0, 60.0, false));
        assert!(!h.fits_size(60.0, 100.0, false));
        assert!(h.fits_size(60.0, 100.0, true));
        assert!(!h.fits_size(100.5, 60.0, true));
    }

    #[test]
    fn a_round_badge_fits_a_round_hoop_its_box_does_not() {
        assert!(!ROUND.fits_size(90.0, 90.0, true));
        assert!(ROUND.holds(&circle(45.0, (300.0, -20.0)), 5.0, false));
        assert!(!ROUND.holds(&circle(45.0, (0.0, 0.0)), 5.1, false));
    }

    #[test]
    fn a_rounded_hoop_cuts_its_corners_by_the_radius() {
        let h = Hoop::new(100.0, 100.0, HoopShape::Rounded { radius: 20.0 });
        assert!((h.clearance(49.0, 29.0) - 1.0).abs() < 1e-9);
        // (45, 45) is 21.21 mm from the corner arc's centre at (30, 30).
        assert!((h.clearance(45.0, 45.0) + 1.213_203_44).abs() < 1e-6);
        assert!(!h.fits_size(100.0, 100.0, true));
    }

    #[test]
    fn an_oval_is_measured_to_its_nearest_edge() {
        let h = Hoop::new(200.0, 100.0, HoopShape::Oval);
        assert!((h.clearance(0.0, 0.0) - 50.0).abs() < 1e-6);
        assert!((h.clearance(110.0, 0.0) + 10.0).abs() < 1e-6);
        assert!((h.clearance(0.0, 40.0) - 10.0).abs() < 1e-6);
        assert!(h.clearance(90.0, 40.0) < 0.0);
        for (x, y) in h.outline(16) {
            assert!(h.clearance(x, y).abs() < 1e-6, "{x},{y}");
        }
        // As wide as high, it's a circle.
        let o = Hoop::new(100.0, 100.0, HoopShape::Oval);
        for (x, y) in [(3.0, 4.0), (30.0, 30.0), (60.0, 10.0)] {
            assert!((o.clearance(x, y) - ROUND.clearance(x, y)).abs() < 1e-6);
        }
    }

    #[test]
    fn fitting_makes_a_small_design_bigger_and_a_big_one_smaller() {
        let rect = Hoop::rect(100.0, 60.0);
        let small = corners((0.0, 0.0), (20.0, 10.0));
        assert!((rect.fit_scale(&small, 2.0).unwrap() - 4.8).abs() < 1e-9);
        assert!((ROUND.fit_scale(&circle(10.0, (7.0, 7.0)), 2.0).unwrap() - 4.8).abs() < 1e-3);
        assert!((ROUND.fit_scale(&circle(100.0, (0.0, 0.0)), 2.0).unwrap() - 0.48).abs() < 1e-4);
        assert_eq!(rect.fit_scale(&[(1.0, 1.0)], 2.0), None);
        assert_eq!(rect.fit_scale(&small, 30.0), None);
    }

    #[test]
    fn every_outline_lies_on_the_edge() {
        for shape in [HoopShape::Rect, HoopShape::Round, HoopShape::Rounded { radius: 12.0 }, HoopShape::Oval] {
            let h = Hoop::new(100.0, if shape == HoopShape::Round { 100.0 } else { 60.0 }, shape);
            for (x, y) in h.outline(9) {
                assert!(h.clearance(x, y).abs() < 1e-6, "{shape:?} {x},{y}");
            }
            let safe = h.inset(3.0).unwrap();
            assert_eq!(safe.size(), (h.w - 6.0, h.h - 6.0));
        }
        assert_eq!(Hoop::rect(20.0, 100.0).inset(10.0), None);
    }

    #[test]
    fn the_hull_keeps_what_reaches_furthest() {
        let mut pts = circle(40.0, (5.0, 5.0));
        let all = pts.clone();
        pts.extend((0..500).map(|i| (5.0 + (i % 40) as f64 / 2.0, 5.0 + (i % 23) as f64 / 2.0)));
        let h = hull(pts);
        assert!(h.len() <= 360);
        assert!((ROUND.room_over(&h) - ROUND.room_over(&all)).abs() < 1e-9);
        assert_eq!(hull(vec![(1.0, 1.0), (1.0, 1.0)]), vec![(1.0, 1.0)]);
    }
}

//! Authorial satin controls. The outline stays artwork; only derived rails
//! reach the existing satin generator. Directions can be drawn freely;
//! divisions and legacy direction endpoints can reference Bézier segments.
use crate::issue_text::say;
use super::bend::{self, Crossing};
use super::satin::{Rails, pairs};
use crate::bezier::{self, BezPath};
use crate::geom::{
    Affine, Banded, Bounds, FillRule, IDENTITY, P, Polyline, affine_apply, affine_inv, affine_mul, cross,
    point_inside, polyline_length,
};
use std::hash::{Hash, Hasher};

pub const ATTR: &str = "data-zigzag-satin";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bead {
    pub segment: usize,
    pub t: f64,
    pub slice: Option<u64>,
    pub free: Option<P>,
}
impl Bead {
    pub fn free(point: P) -> Self {
        Self {
            free: Some(point),
            ..Self::outline(0, 0.0)
        }
    }

    pub fn outline(segment: usize, t: f64) -> Self {
        Self {
            segment,
            t,
            slice: None,
            free: None,
        }
    }
    pub fn on_slice(slice: u64, t: f64) -> Self {
        Self {
            segment: 0,
            t,
            slice: Some(slice),
            free: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuideLine {
    pub id: u64,
    pub beads: [Bead; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SatinGuides {
    pub angle_lines: Vec<GuideLine>,
    pub slice_lines: Vec<GuideLine>,
    /// Unsupported or corrupt metadata falls back to automatic satin.
    pub invalid: bool,
    pub reverse: bool,
    /// The user deleted the last suggested join. Keep it dismissed until
    /// reset, including after saving and reopening the design.
    pub hide_joins: bool,
    /// The attribute as it was, when it couldn't be read (a newer
    /// ZigZag's, say): written back as it is, never lost to a save.
    pub unread: Option<String>,
    /// The attribute from before the element's live effect, which is for
    /// the outline the effect starts from: changing the effect or taking it
    /// off goes back to it.
    pub before_effect: Option<String>,
    /// Runtime outline, in the same units as Shape::geometry. Not serialized.
    pub outline: BezPath,
    /// Element coordinates to runtime design coordinates.
    frame: Affine,
}

fn hash_coord(value: f64, state: &mut impl Hasher) {
    // Hash must agree with f64's equality: -0.0 and 0.0 compare equal.
    (if value == 0.0 { 0 } else { value.to_bits() }).hash(state);
}

fn hash_point(point: P, state: &mut impl Hasher) {
    hash_coord(point.x, state);
    hash_coord(point.y, state);
}

impl Hash for Bead {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.segment.hash(state);
        hash_coord(self.t, state);
        self.slice.hash(state);
        if let Some(point) = self.free {
            hash_point(point, state);
        }
    }
}

impl Hash for GuideLine {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.beads.hash(state);
    }
}

impl Hash for SatinGuides {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.angle_lines.hash(state);
        self.slice_lines.hash(state);
        self.invalid.hash(state);
        self.reverse.hash(state);
        self.hide_joins.hash(state);
        self.outline.len().hash(state);
        for path in &self.outline {
            path.closed.hash(state);
            path.anchors.len().hash(state);
            for anchor in &path.anchors {
                hash_point(anchor.p, state);
                hash_point(anchor.h_in, state);
                hash_point(anchor.h_out, state);
            }
        }
    }
}

#[derive(Debug)]
pub struct GuideError {
    pub message: String,
    pub gap: Option<P>,
    /// The line that's the trouble, where it's one: a division (true) or
    /// a direction, and its id.
    pub line: Option<(bool, u64)>,
    /// A division beside a part that has no direction to be sewn along.
    bare: Option<u64>,
}

impl GuideError {
    fn of(slice: bool, id: u64, message: String) -> Self {
        Self { message, gap: None, line: Some((slice, id)), bare: None }
    }
}

/// A failed line does not change the regions already built. During
/// fallback, skip it and carry on with those regions. Strict checks and
/// interactive edits still stop at the first error.
#[derive(Default)]
struct Omitted {
    divisions: std::collections::HashSet<u64>,
    directions: std::collections::HashSet<u64>,
    first: Option<GuideError>,
}

impl Omitted {
    fn record(&mut self, why: GuideError) -> bool {
        let Some((division, id)) = why.line else {
            return false;
        };
        self.first.get_or_insert(why);
        if division {
            self.divisions.insert(id)
        } else {
            self.directions.insert(id)
        }
    }

    fn reject(omitted: &mut Option<&mut Self>, why: GuideError) -> Result<(), GuideError> {
        let Some(o) = omitted else { return Err(why) };
        o.record(why);
        Ok(())
    }

    fn depends_on_omitted(&self, l: &GuideLine) -> bool {
        l.beads
            .iter()
            .any(|b| b.slice.is_some_and(|id| self.divisions.contains(&id)))
    }
}

impl From<String> for GuideError {
    fn from(message: String) -> Self {
        Self { message, gap: None, line: None, bare: None }
    }
}

impl From<&str> for GuideError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl SatinGuides {
    pub fn new(outline: BezPath) -> Self {
        Self {
            angle_lines: vec![],
            slice_lines: vec![],
            invalid: false,
            reverse: false,
            hide_joins: false,
            unread: None,
            before_effect: None,
            outline,
            frame: IDENTITY,
        }
    }

    pub fn with_frame(mut self, frame: Affine) -> Self {
        self.frame = frame;
        self
    }

    pub fn read(text: &str, outline: BezPath) -> Self {
        Self::read_in_frame(text, outline, IDENTITY)
    }

    pub fn read_in_frame(text: &str, outline: BezPath, frame: Affine) -> Self {
        let mut out = Self::new(outline).with_frame(frame);
        let parsed = (|| -> Option<()> {
            let v: serde_json::Value = serde_json::from_str(text).ok()?;
            let version = v["version"].as_u64()?;
            if version != 1 && version != 2 {
                return None;
            }
            out.invalid = v["invalid"].as_bool()?;
            out.reverse = v["reverse"].as_bool().unwrap_or(false);
            out.hide_joins = v["hide_joins"].as_bool().unwrap_or(false);
            out.before_effect = v["before_effect"].as_str().map(str::to_string);
            let mut ids = std::collections::HashSet::new();
            for (key, target) in [
                ("angles", &mut out.angle_lines),
                ("slices", &mut out.slice_lines),
            ] {
                for row in v[key].as_array()? {
                    let a = row.as_array()?;
                    if a.len() != 5
                        && a.len() != 7
                        && !(version == 2 && key == "angles" && a.len() == 3)
                    {
                        return None;
                    }
                    let id = a[0].as_u64()?;
                    if !ids.insert(id) {
                        return None;
                    }
                    if a.len() == 3 {
                        let point = |i: usize| -> Option<Bead> {
                            let p = a[i].as_array()?;
                            if p.len() != 2 {
                                return None;
                            }
                            let q = affine_apply(frame, P::new(p[0].as_f64()?, p[1].as_f64()?));
                            (q.x.is_finite() && q.y.is_finite()).then_some(Bead::free(q))
                        };
                        target.push(GuideLine {
                            id,
                            beads: [point(1)?, point(2)?],
                        });
                        continue;
                    }
                    let bead = |i: usize, si: Option<usize>| -> Option<Bead> {
                        let segment = usize::try_from(a[i].as_u64()?).ok()?;
                        let t = a[i + 1].as_f64()?;
                        let slice = si.and_then(|k| a[k].as_u64());
                        (t.is_finite() && (0.0..=1.0).contains(&t)).then_some(Bead {
                            segment,
                            t,
                            slice,
                            free: None,
                        })
                    };
                    let (s0, s1) = if a.len() == 7 {
                        (Some(5), Some(6))
                    } else {
                        (None, None)
                    };
                    target.push(GuideLine {
                        id,
                        beads: [bead(1, s0)?, bead(3, s1)?],
                    });
                }
            }
            Some(())
        })();
        if parsed.is_none() {
            // (None of it, rather than the part before what's not known.)
            out = Self::new(out.outline).with_frame(frame);
            out.invalid = true;
            out.unread = Some(text.to_string());
        }
        out
    }

    pub fn text(&self) -> String {
        if let Some(text) = &self.unread {
            return text.clone();
        }
        let inv = affine_inv(self.frame);
        let rows = |lines: &[GuideLine]| {
            lines
                .iter()
                .map(|l| {
                    if l.beads.iter().any(|b| b.free.is_some()) {
                        let local = self.line(l).zip(inv).map(|(line, inv)| {
                            line.map(|point| {
                                let q = affine_apply(inv, point);
                                [(q.x * 1e9).round() / 1e9, (q.y * 1e9).round() / 1e9]
                            })
                        });
                        return match local {
                            Some([a, b]) => serde_json::json!([l.id, a, b]),
                            None => serde_json::json!([l.id, null, null]),
                        };
                    }
                    let t0 = (l.beads[0].t * 1e9).round() / 1e9;
                    let t1 = (l.beads[1].t * 1e9).round() / 1e9;
                    if l.beads[0].slice.is_some() || l.beads[1].slice.is_some() {
                        serde_json::json!([
                            l.id,
                            l.beads[0].segment,
                            t0,
                            l.beads[1].segment,
                            t1,
                            l.beads[0].slice,
                            l.beads[1].slice
                        ])
                    } else {
                        serde_json::json!([l.id, l.beads[0].segment, t0, l.beads[1].segment, t1])
                    }
                })
                .collect::<Vec<_>>()
        };
        let version = if self
            .angle_lines
            .iter()
            .any(|l| l.beads.iter().any(|b| b.free.is_some()))
        {
            2
        } else {
            1
        };
        let mut v = serde_json::json!({"version":version,"invalid":self.invalid,"reverse":self.reverse,"angles":rows(&self.angle_lines),"slices":rows(&self.slice_lines)});
        if self.hide_joins {
            v["hide_joins"] = true.into();
        }
        if let Some(was) = &self.before_effect {
            v["before_effect"] = was.as_str().into();
        }
        v.to_string()
    }

    /// Resolve a saved segment number without enumerating all the edges
    /// of a traced outline for every handle drawn.
    fn locate(outline: &BezPath, mut segment: usize) -> Option<(&bezier::SubPath, usize)> {
        for sub in outline {
            let n = sub.anchors.len();
            if n < 2 {
                continue;
            }
            let count = if sub.closed { n } else { n - 1 };
            if segment < count {
                return Some((sub, segment));
            }
            segment -= count;
        }
        None
    }

    pub fn point(&self, b: Bead) -> Option<P> {
        if let Some(p) = b.free {
            return Some(p);
        }
        if !b.t.is_finite() || !(0.0..=1.0).contains(&b.t) {
            return None;
        }
        if let Some(sid) = b.slice {
            let l = self.slice_lines.iter().find(|l| l.id == sid)?;
            if l.beads[0].slice.is_some() || l.beads[1].slice.is_some() {
                return None;
            }
            let a = self.point(l.beads[0])?;
            let z = self.point(l.beads[1])?;
            return Some(a.lerp(z, b.t));
        }
        let (sub, a) = Self::locate(&self.outline, b.segment)?;
        let c = sub.cubic(a, (a + 1) % sub.anchors.len());
        Some(bezier::cubic_at(&c, b.t))
    }

    pub fn line(&self, l: &GuideLine) -> Option<[P; 2]> {
        Some([self.point(l.beads[0])?, self.point(l.beads[1])?])
    }

    /// Closest point on the authorial curve (and optionally on virtual divisions).
    pub fn nearest_for(&self, q: P, allow_slices: bool) -> Option<(Bead, f64)> {
        let mut best: Option<(Bead, f64)> = None;
        // A curve can't leave its control box. An anchor gives a cheap
        // upper bound even when the closest segment is last in a long trace.
        let mut limit = self.outline.iter()
            .filter(|sub| sub.anchors.len() >= 2)
            .flat_map(|sub| &sub.anchors)
            .map(|a| a.p.dist(q))
            .fold(f64::INFINITY, f64::min);
        let mut offset = 0usize;
        for sub in &self.outline {
            let segs = sub.segments();
            for (local, (a, b)) in segs.iter().copied().enumerate() {
                let c = sub.cubic(a, b);
                let mut bounds = crate::geom::Bounds::empty();
                for p in c {
                    bounds.add(p);
                }
                let dx = (q.x - bounds.max.x).max(bounds.min.x - q.x).max(0.0);
                let dy = (q.y - bounds.max.y).max(bounds.min.y - q.y).max(0.0);
                if dx * dx + dy * dy > limit * limit + 1e-9 {
                    continue;
                }
                let mut t = (0..=64).map(|i| i as f64 / 64.0).min_by(|a, b| {
                    bezier::cubic_at(&c, *a)
                        .dist(q)
                        .total_cmp(&bezier::cubic_at(&c, *b).dist(q))
                })?;
                let (mut lo, mut hi) = ((t - 1.0 / 64.0).max(0.0), (t + 1.0 / 64.0).min(1.0));
                for _ in 0..32 {
                    let (u, v) = ((2.0 * lo + hi) / 3.0, (lo + 2.0 * hi) / 3.0);
                    if bezier::cubic_at(&c, u).dist(q) < bezier::cubic_at(&c, v).dist(q) {
                        hi = v;
                    } else {
                        lo = u;
                    }
                }
                t = (lo + hi) * 0.5;
                let d = bezier::cubic_at(&c, t).dist(q);
                if best.as_ref().is_none_or(|(_, was)| d < *was) {
                    limit = d;
                    best = Some((Bead::outline(offset + local, t), d));
                }
            }
            offset += segs.len();
        }
        if allow_slices {
            for l in &self.slice_lines {
                let Some([a, b]) = self.line(l) else {
                    continue;
                };
                let d_vec = b - a;
                let len_sq = d_vec.dot(d_vec);
                if len_sq <= 1e-12 {
                    continue;
                }
                let t = ((q - a).dot(d_vec) / len_sq).clamp(0.0, 1.0);
                let d = q.dist(a.lerp(b, t));
                if best.as_ref().is_none_or(|(_, was)| d <= *was) {
                    best = Some((Bead::on_slice(l.id, t), d));
                }
            }
        }
        best
    }

    /// Closest point on the authorial curve, independent of render flattening.
    pub fn nearest(&self, q: P) -> Option<(Bead, f64)> {
        self.nearest_for(q, false)
    }

    pub fn add(&mut self, slice: bool, beads: [Bead; 2]) -> u64 {
        let id = self
            .angle_lines
            .iter()
            .chain(&self.slice_lines)
            .map(|l| l.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .unwrap_or_else(|| {
                (1..=self.angle_lines.len() as u64 + self.slice_lines.len() as u64 + 1)
                    .find(|id| {
                        !self
                            .angle_lines
                            .iter()
                            .chain(&self.slice_lines)
                            .any(|l| l.id == *id)
                    })
                    .unwrap()
            });
        let lines = if slice {
            self.hide_joins = false;
            &mut self.slice_lines
        } else {
            &mut self.angle_lines
        };
        lines.push(GuideLine { id, beads });
        id
    }

    /// Rounding changes segment counts but preserves the identity of the
    /// outline. Project authorial endpoints onto that known replacement.
    /// Free directions are already in the authorial coordinate system.
    pub fn reproject(&mut self, outline: BezPath) {
        let slice_pts: Option<Vec<_>> = self.slice_lines.iter().map(|l| self.line(l)).collect();
        let angle_pts: Option<Vec<_>> = self.angle_lines.iter().map(|l| self.line(l)).collect();
        self.outline = outline;
        let (Some(slice_pts), Some(angle_pts)) = (slice_pts, angle_pts) else {
            self.invalid = true;
            return;
        };
        let slice_beads: Option<Vec<_>> = slice_pts
            .into_iter()
            .map(|p| Some([self.nearest(p[0])?.0, self.nearest(p[1])?.0]))
            .collect();
        let Some(slice_beads) = slice_beads else {
            self.invalid = true;
            return;
        };
        for (line, beads) in self.slice_lines.iter_mut().zip(slice_beads) {
            line.beads = beads;
        }
        let angle_beads: Option<Vec<_>> = self
            .angle_lines
            .iter()
            .zip(angle_pts)
            .map(|(line, p)| {
                let b0 = if line.beads[0].slice.is_some() || line.beads[0].free.is_some() {
                    line.beads[0]
                } else {
                    self.nearest(p[0])?.0
                };
                let b1 = if line.beads[1].slice.is_some() || line.beads[1].free.is_some() {
                    line.beads[1]
                } else {
                    self.nearest(p[1])?.0
                };
                Some([b0, b1])
            })
            .collect();
        let Some(angle_beads) = angle_beads else {
            self.invalid = true;
            return;
        };
        for (line, beads) in self.angle_lines.iter_mut().zip(angle_beads) {
            line.beads = beads;
        }
    }

    /// These guides once the element's live effect is changed: `base` is
    /// the outline the effect starts from, `drawn` what it draws now, or
    /// `None` when it's taken off (all in design units).
    pub fn through_effect(&self, had: bool, base: &BezPath, drawn: Option<BezPath>) -> Self {
        if self.unread.is_some() {
            return self.clone();
        }
        let mut start = match &self.before_effect {
            Some(text) if had => Self::read_in_frame(text, base.clone(), self.frame),
            _ => {
                let mut g = self.clone();
                // (Changed by hand since: where they now are.)
                if had {
                    g.reproject(base.clone());
                }
                g
            }
        };
        start.before_effect = None;
        let Some(drawn) = drawn else { return start };
        let mut out = start.clone();
        // An effect that only moves the points carries the ends on their
        // segments with it; one that adds points leaves them where they are.
        let alike = drawn.len() == base.len()
            && drawn.iter().zip(base).all(|(a, b)| a.anchors.len() == b.anchors.len());
        if alike {
            out.outline = drawn;
        } else {
            out.reproject(drawn);
        }
        out.before_effect = Some(start.text());
        out
    }

    /// Segment numbers run through the whole path. Each ring reverses in
    /// place, and its closing segment is still the closing segment.
    pub(crate) fn reverse_outline(&mut self) {
        self.reverse = !self.reverse;
        for line in self.angle_lines.iter_mut().chain(&mut self.slice_lines) {
            for b in &mut line.beads {
                if b.free.is_some() || b.slice.is_some() {
                    continue;
                }
                let Some((sub, local)) = Self::locate(&self.outline, b.segment) else {
                    self.invalid = true;
                    continue;
                };
                let n = sub.anchors.len();
                if local != n - 1 {
                    b.segment = b.segment - local + (n - 2 - local);
                }
                b.t = 1.0 - b.t;
            }
        }
    }

    pub fn transform(&mut self, m: Affine) {
        self.frame = affine_mul(m, self.frame);
        for bead in self.angle_lines.iter_mut().flat_map(|line| &mut line.beads) {
            bead.free = bead.free.map(|p| affine_apply(m, p));
        }
        self.outline = bezier::transform(&self.outline, m);
    }

    /// Whether the shape is parted by a division: sewn then as the regions
    /// it makes. (One that isn't through the shape anywhere parts nothing.)
    pub fn divided(&self) -> bool {
        if self.slice_lines.is_empty() {
            return false;
        }
        let rings: Vec<Polyline> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        self.slice_lines.iter().any(|l| self.line(l).is_none_or(|p| divides(&rings, p)))
    }

    /// Where each direction crosses `columns`, the ones the shape is sewn
    /// as by itself: its id, the column it's most over, and where on it.
    pub fn crossings(&self, columns: &[&Rails]) -> Vec<(u64, usize, Crossing)> {
        self.angle_lines
            .iter()
            .filter_map(|l| {
                let (k, at) = most_over(columns, self.line(l)?)?;
                Some((l.id, k, at))
            })
            .collect()
    }

    /// The directions that line `id` crosses on `columns`: they can't both
    /// be followed.
    pub fn crossed_by(&self, columns: &[&Rails], id: u64) -> Vec<u64> {
        let at = self.crossings(columns);
        let Some(&(_, k, mine)) = at.iter().find(|c| c.0 == id) else { return Vec::new() };
        at.iter().filter(|c| c.0 != id && c.1 == k && bend::crossed(columns[k], mine, c.2)).map(|c| c.0).collect()
    }

    /// Whether the line `p` is over the shape anywhere.
    pub fn over_shape(&self, p: [P; 2]) -> bool {
        let rings: Vec<Polyline> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        over(&rings, p) > 0.5
    }

    /// The other directions over the part of `filled` that line `id` is
    /// most over: its rows run one way.
    pub fn other_rows(&self, filled: &[Vec<Polyline>], id: u64) -> Vec<u64> {
        let on = |id: u64| {
            let p = self.line(self.angle_lines.iter().find(|l| l.id == id)?)?;
            filled
                .iter()
                .enumerate()
                .map(|(k, f)| (k, over(f, p)))
                .filter(|(_, o)| *o > 0.5)
                .max_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(k, _)| k)
        };
        let Some(k) = on(id) else { return Vec::new() };
        self.angle_lines.iter().map(|l| l.id).filter(|&l| l != id && on(l) == Some(k)).collect()
    }

    /// `columns` with their stitches turned to lie along the directions:
    /// each turns the column it's over, and the rest stay as they were (the
    /// last one drawn first, where two can't both be kept to). With the
    /// direction that isn't over any of them, or over `filled`, if one isn't.
    pub(crate) fn bend(&self, columns: &[&Rails], filled: &[&[Polyline]]) -> (Vec<Rails>, Option<GuideError>) {
        let mut at = self.crossings(columns);
        at.sort_by_key(|c| std::cmp::Reverse(c.0));
        let rails = columns
            .iter()
            .enumerate()
            .map(|(k, r)| bend::bent(r, &at.iter().filter(|c| c.1 == k).map(|c| c.2).collect::<Vec<_>>()))
            .collect();
        let astray = self.angle_lines.iter().find(|l| {
            !at.iter().any(|c| c.0 == l.id)
                && !filled.iter().any(|f| self.line(l).is_some_and(|p| over(f, p) > 0.5))
        });
        (rails, astray.map(|l| GuideError::of(false, l.id, say!(DIRECTION_OUTSIDE, id = l.id))))
    }

    /// The way the rows of `filled`, a part of the shape that's sewn as a
    /// fill, are to run: along the direction most over it.
    pub(crate) fn row_angle(&self, filled: &[Polyline]) -> Option<f64> {
        self.angle_lines
            .iter()
            .filter_map(|l| self.line(l))
            .map(|p| (over(filled, p), p))
            .filter(|(o, _)| *o > 0.5)
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, [a, b])| (b.y - a.y).atan2(b.x - a.x).to_degrees().rem_euclid(180.0))
    }

    /// These with directions to start from on a shape that's sewn as
    /// `columns`: along their stitches as they lie, every so often. And
    /// one along the rows of each part that's `filled`, at `angle` (radians).
    pub fn suggested_along(&self, columns: &[&Rails], filled: &[&[Polyline]], angle: f64) -> Option<Self> {
        let mut g = Self { angle_lines: Vec::new(), slice_lines: Vec::new(), ..self.clone() };
        let mut by_length: Vec<(f64, &Rails)> = columns
            .iter()
            .map(|r| ((polyline_length(&r.a) + polyline_length(&r.b)) * 0.5, *r))
            .filter(|(len, _)| *len >= SUGGESTED_LENGTH)
            .collect();
        by_length.sort_by(|x, y| y.0.total_cmp(&x.0));
        by_length.truncate(SUGGESTED_COLUMNS);
        let many = by_length.len() > SUGGESTED_COLUMNS / 2;
        for (_, r) in by_length {
            let mut lines = if many { spaced_by(r, 1) } else { spaced(r) };
            // (Only ones that say what's there: in a tight loop the line
            // along a stitch can be over its neighbours more.)
            lines.retain(|&l| {
                most_over(columns, l).is_some_and(|(k, at)| std::ptr::eq(columns[k], r) && at.by.abs() < 0.01)
            });
            g.add_alike(&lines);
        }
        for f in filled.iter().take(SUGGESTED_COLUMNS) {
            let mut b = crate::geom::Bounds::empty();
            f.iter().flatten().for_each(|&p| b.add(p));
            let reach = P::new(angle.cos(), angle.sin()) * (b.width() + b.height());
            // (Where most of it is: up and down from its middle.)
            let side = P::new(-angle.sin(), angle.cos()) * ((b.width() + b.height()) / 8.0);
            let best = (-3..=3)
                .filter_map(|k| {
                    let c = b.center() + side * k as f64;
                    longest_over(f, [c - reach, c + reach])
                })
                .max_by(|x, y| x[0].dist(x[1]).total_cmp(&y[0].dist(y[1])));
            g.add_alike(best.as_slice());
        }
        (!g.angle_lines.is_empty()).then_some(g)
    }

    /// Directions along `lines`, one column's, all the same way round: to
    /// the right, or down, the way one's drawn as a rule.
    fn add_alike(&mut self, lines: &[[P; 2]]) {
        let d = lines.get(lines.len() / 2).map_or(P::default(), |l| l[1] - l[0]);
        let back = if d.x.abs() > d.y.abs() * 0.1 { d.x < 0.0 } else { d.y < 0.0 };
        for &[a, b] in lines {
            self.add(false, if back { [b, a] } else { [a, b] }.map(Bead::free));
        }
    }

    /// These with directions to start from, where the shape is too wide for
    /// satin: along the rows that the first of `lines`, or the shortest way
    /// across its middle, makes of it. None where that takes more than
    /// directions, or for an outline too detailed to try.
    pub fn suggested(&self, lines: &[[P; 2]]) -> Option<Self> {
        let rings: Vec<Polyline> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        let [ring] = &rings[..] else { return None };
        if !(3..=2000).contains(&ring.len()) {
            return None;
        }
        let with = |lines: &[[P; 2]]| {
            let mut g = Self { angle_lines: Vec::new(), slice_lines: Vec::new(), ..self.clone() };
            g.add_alike(lines);
            g.follows().then_some(g)
        };
        let spread = |r: &Rails| with(&spaced(r)).or_else(|| with(&spaced_by(r, 1)));
        // Across its middle: square to the way it's longest, and level
        // and upright, the shortest first.
        let n = ring.len() as f64;
        let c = ring.iter().fold(P::default(), |s, &p| s + p) * (1.0 / n);
        let (xx, xy, yy) = ring.iter().fold((0.0, 0.0, 0.0), |(a, b, d), p| {
            let v = *p - c;
            (a + v.x * v.x, b + v.x * v.y, d + v.y * v.y)
        });
        let t = 0.5 * (2.0 * xy).atan2(xx - yy);
        let reach = ring.iter().map(|p| p.dist(c)).fold(0.0, f64::max) * 2.0 + 1.0;
        let mut across: Vec<[P; 2]> = [P::new(-t.sin(), t.cos()), P::new(1.0, 0.0), P::new(0.0, 1.0)]
            .into_iter()
            .filter_map(|d| {
                free_chords(ring, [c - d * reach, c + d * reach])
                    .into_iter()
                    .map(|(_, l)| l)
                    .min_by(|a, b| {
                        let off = |l: &[P; 2]| distance_segment(c, l[0], l[1]);
                        off(a).total_cmp(&off(b))
                    })
            })
            .collect();
        across.sort_by(|a, b| a[0].dist(a[1]).total_cmp(&b[0].dist(b[1])));
        let one = lines.iter().copied().chain(across).find_map(|l| with(&[l]))?;
        let rails = one.rails().ok()?;
        rails.first().and_then(spread).or(Some(one))
    }

    /// Whether a division between `beads` would part the shape at all.
    pub fn divides(&self, beads: [Bead; 2]) -> bool {
        let rings: Vec<Polyline> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        self.point(beads[0]).zip(self.point(beads[1])).is_some_and(|(a, b)| divides(&rings, [a, b]))
    }

    /// These with one more direction, along the stitches there are now in
    /// the middle of the longest stretch without one, and its id. `rails`
    /// are the columns as they're sewn along these, and `sews` says whether
    /// they can be with the one more.
    pub fn with_another(&self, rails: &[Rails], sews: &dyn Fn(&Self) -> bool) -> Option<(Self, u64)> {
        let mut gaps: Vec<(usize, [P; 2])> = Vec::new();
        for r in rails {
            let rows = pairs(r, 2.0);
            if rows.len() < 2 {
                continue;
            }
            let middle = |(a, b): (P, P)| a.lerp(b, 0.5);
            // (Where along it the lines it has are: its own pass over it.)
            let mut at: Vec<usize> = self
                .angle_lines
                .iter()
                .filter_map(|l| self.line(l))
                .filter_map(|[a, b]| {
                    let m = a.lerp(b, 0.5);
                    let (k, d) = rows
                        .iter()
                        .enumerate()
                        .map(|(k, &row)| (k, middle(row).dist(m)))
                        .min_by(|x, y| x.1.total_cmp(&y.1))?;
                    (d <= rows[k].0.dist(rows[k].1)).then_some(k)
                })
                .chain([0, rows.len() - 1])
                .collect();
            at.sort_unstable();
            gaps.extend(at.windows(2).map(|w| {
                let (a, b) = rows[(w[0] + w[1]) / 2];
                (w[1] - w[0], [a, b])
            }));
        }
        gaps.sort_by_key(|g| std::cmp::Reverse(g.0));
        gaps.into_iter().filter(|g| g.0 >= 4).find_map(|(_, l)| self.insert_along(l, sews))
    }

    /// Only internal ends of open columns are joins. The other purple
    /// strokes are outline edges and sample rows. Two butting columns can
    /// supply the same join, with their endpoints in either order.
    #[cfg(feature = "editor")]
    pub fn suggest_divisions(&mut self, columns: &[Rails]) {
        if columns.len() < 2 || columns.len() > SUGGESTED_COLUMNS {
            return;
        }
        let rings: Vec<_> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        for r in columns.iter().filter(|r| !r.closed) {
            for (a, b) in [r.a.first().zip(r.b.first()), r.a.last().zip(r.b.last())].into_iter().flatten() {
                if a.dist(*b) < 0.6 || !divides(&rings, [*a, *b]) {
                    continue;
                }
                let (Some((u, da)), Some((v, db))) = (self.nearest(*a), self.nearest(*b)) else { continue };
                // Some automatic ends are buried under another column.
                // Don't snap them across to an unrelated part of the outline.
                if da > 1.2 || db > 1.2 {
                    continue;
                }
                let (Some(a), Some(b)) = (self.point(u), self.point(v)) else { continue };
                if self.slice_lines.iter().filter_map(|l| self.line(l)).any(|[x, y]| {
                    (a.dist(x) < 1.2 && b.dist(y) < 1.2) || (b.dist(x) < 1.2 && a.dist(y) < 1.2)
                        || intersects(a, b, x, y)
                }) {
                    continue;
                }
                if rings.iter().any(|r| chord(r, [a, b])) || find_bridge(&rings, [a, b]).is_some() {
                    self.add(true, [u, v]);
                }
            }
        }
    }

    /// The row under a click, shared by direction and division placement.
    fn row_at(rails: &[Rails], p: P) -> Option<[P; 2]> {
        // Sample at 0.1 mm, never taking a distant column.
        rails.iter()
            .flat_map(|r| pairs(r, 1.0))
            .map(|(a, b)| (distance_segment(p, a, b), [a, b]))
            .filter(|(d, [a, b])| *d <= 1.0 && a.dist(*b) > 0.6)
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, row)| row)
    }

    /// A virtual division must end on the actual outline, even on a curve.
    #[cfg(feature = "editor")]
    pub fn division_at(&self, rails: &[Rails], p: P) -> Option<[Bead; 2]> {
        let [a, b] = Self::row_at(rails, p)?;
        let beads = [self.nearest(a)?.0, self.nearest(b)?.0];
        self.divides(beads).then_some(beads)
    }

    /// Where a line drawn over the shape would divide it: from edge to edge,
    /// along the longest stretch of it that's inside.
    pub fn break_along(&self, l: [P; 2]) -> Option<[Bead; 2]> {
        let rings: Vec<Polyline> = crate::svg::flatten_bez(&self.outline).into_iter().map(|(r, _)| r).collect();
        let [a, b] = longest_over(&rings, l)?;
        let beads = [self.nearest(a)?.0, self.nearest(b)?.0];
        self.divides(beads).then_some(beads)
    }

    /// Match a click to a stitch across this part of the column, including
    /// a click near an edge. Keep the existing lines and their orientations.
    pub(crate) fn with_direction_at(
        &self,
        rails: &[Rails],
        p: P,
        sews: &dyn Fn(&Self) -> bool,
    ) -> Option<(Self, u64)> {
        let row = Self::row_at(rails, p)?;
        let mid = row[0].lerp(row[1], 0.5);
        if self.angle_lines.iter().filter_map(|l| self.line(l))
            .any(|[a, b]| distance_segment(mid, a, b) < 1.0)
        {
            return None;
        }
        self.insert_along(row, sews)
    }

    fn insert_along(&self, l: [P; 2], sews: &dyn Fn(&Self) -> bool) -> Option<(Self, u64)> {
        let mut g = self.clone();
        // (The way round the nearest one is.)
        let m = l[0].lerp(l[1], 0.5);
        let near = self
            .angle_lines
            .iter()
            .filter_map(|o| self.line(o))
            .min_by(|x, y| x[0].lerp(x[1], 0.5).dist(m).total_cmp(&y[0].lerp(y[1], 0.5).dist(m)));
        let back = near.is_some_and(|n| (n[1] - n[0]).dot(l[1] - l[0]) < 0.0);
        let id = g.add(false, if back { [l[1], l[0]] } else { l }.map(Bead::free));
        sews(&g).then_some((g, id))
    }

    /// Whether the shape can be sewn along these as they are, as a column of
    /// each region its divisions make.
    pub fn follows(&self) -> bool {
        self.checked_rails().is_ok()
    }

    /// The line that keeps these from being used, if it's one: a division
    /// (true) or a direction, and its id.
    pub fn fault(&self) -> Option<(bool, u64)> {
        self.checked_rails().err().and_then(|e| e.line)
    }

    pub fn rails(&self) -> Result<Vec<Rails>, String> {
        self.checked_rails().map_err(|error| error.message)
    }

    pub(crate) fn checked_rails(&self) -> Result<Vec<Rails>, GuideError> {
        self.resolve(None, None)
    }

    /// The columns, with any line that can't be used left out, and why the
    /// first of those can't: one bad division mustn't take the good ones'
    /// part in the stitches away, so that moving them does nothing.
    /// A part left with no direction of its own is sewn as `found`, the
    /// columns the shape is by itself, lies there. A part that can't be one
    /// column whatever its directions (a lumpy traced spot's) comes back as
    /// its outline, to be sewn as satin finds it by itself: the rest still
    /// follow the guides, so a division moved still moves its stitches.
    /// `first` is what [`Self::checked_rails`] said.
    pub(crate) fn usable_rails(&self, first: GuideError, found: &[Rails]) -> Result<(Vec<Result<Rails, Polyline>>, GuideError), GuideError> {
        let mut omitted = Omitted::default();
        loop {
            let mut why = match self.resolve_parts(Some((found, &mut Vec::new())), Some(&mut omitted)) {
                Ok(parts) => {
                    let mut own = None;
                    let parts = parts
                        .into_iter()
                        .map(|p| {
                            p.map_err(|(region, why)| {
                                own.get_or_insert(why);
                                region
                            })
                        })
                        .collect();
                    return Ok((parts, omitted.first.or(own).unwrap_or(first)));
                }
                Err(why) => why,
            };
            // (No direction to be had there: the division only cuts off a
            // sliver, both its ends on the one side.)
            if let (None, Some(id)) = (why.line, why.bare) {
                why = GuideError::of(true, id, say!(DIVISION_SLIVER, id = id));
            }
            // A sliver or a failure discovered while building the rails
            // can invalidate earlier splits. Only those need another pass.
            // (One that's no line's fault is said as it is: `first`,
            // found with no directions supplied, would only ask for one.)
            if why.line.is_none() {
                return Err(omitted.first.unwrap_or(why));
            }
            if !omitted.record(why) || omitted.divisions.len() >= self.slice_lines.len() {
                return Err(omitted.first.unwrap_or(first));
            }
        }
    }

    /// Only an interactive division edit supplies missing directions. Loading,
    /// checking and sewing an existing file must never invent authorial guides.
    pub fn complete_divisions(&mut self, rails: &[Rails]) -> Result<(), GuideError> {
        let mut extra = Vec::new();
        self.resolve(Some((rails, &mut extra)), None)?;
        if !extra.is_empty() {
            let mut proposed = self.clone();
            for row in extra {
                proposed.add_alike(&[row]);
            }
            // Recheck ownership after clipping, especially round a notch.
            proposed.checked_rails()?;
            *self = proposed;
        }
        Ok(())
    }

    fn resolve(
        &self,
        suggest: Option<(&[Rails], &mut Vec<[P; 2]>)>,
        omitted: Option<&mut Omitted>,
    ) -> Result<Vec<Rails>, GuideError> {
        self.resolve_parts(suggest, omitted)?.into_iter().map(|p| p.map_err(|(_, why)| why)).collect()
    }

    /// [`Self::resolve`], a region by region. With `omitted` (sewing
    /// round what can't be used), a region that can't be one column, no
    /// line's fault, is its outline and why instead.
    fn resolve_parts(
        &self,
        mut suggest: Option<(&[Rails], &mut Vec<[P; 2]>)>,
        mut omitted: Option<&mut Omitted>,
    ) -> Result<Vec<Result<Rails, (Polyline, GuideError)>>, GuideError> {
        let lenient = omitted.is_some();
        if self.invalid {
            return Err(
                say!(GUIDES_INVALID).into(),
            );
        }
        if self.outline.is_empty() || self.outline.iter().any(|s| !s.closed) {
            return Err(say!(GUIDES_OPEN).into());
        }
        let mut regions: Vec<Polyline> = crate::svg::flatten_bez(&self.outline)
            .into_iter()
            .map(|(mut ring, _)| {
                ring.dedup_by(|a, b| a.dist(*b) < 1e-6);
                if ring.len() > 1 && ring[0].dist(*ring.last().unwrap()) < 1e-6 {
                    ring.pop();
                }
                ring
            })
            .collect();
        if regions.iter().any(|ring| ring.len() < 3 || !simple(ring)) {
            return Err(say!(GUIDES_CROSSED).into());
        }
        // (Only a hole, an outline inside another, has to be opened by a
        // division. Spots apart from each other, a traced highlight's, are
        // each a region of their own already.)
        let mut unbridged = if regions.len() <= 1 {
            0
        } else {
            // Even-odd parity of all the other rings is the parity of
            // the whole shape with this ring's own contribution removed.
            let all = Banded::new(&regions, FillRule::EvenOdd);
            regions.iter().filter(|r| {
                all.inside(r[0]) != point_inside(std::slice::from_ref(r), FillRule::EvenOdd, r[0])
            }).count()
        };
        let mut split_slices = Vec::new();
        let mut split_ids = Vec::new();
        let mut all_slices = Vec::new();
        for l in &self.slice_lines {
            if omitted.as_ref().is_some_and(|o| o.divisions.contains(&l.id)) {
                continue;
            }
            let Some(p) = self.line(l).filter(|_| !omitted.as_ref().is_some_and(|o| o.depends_on_omitted(l))) else {
                let why = GuideError::of(true, l.id, say!(DIVISION_BEAD, id = l.id));
                Omitted::reject(&mut omitted, why)?;
                continue;
            };
            // (One that isn't through the shape anywhere parts nothing:
            // left out, not a reason to drop every direction.)
            if !divides(&regions, p) {
                continue;
            }
            // (One whose end is just across a notch from where it leaves
            // the shape parts it there: the stretch of it that's inside.)
            let p = if regions.iter().any(|r| split(r, p).is_some()) || find_bridge(&regions, p).is_some() {
                p
            } else {
                regions
                    .iter()
                    .flat_map(|r| free_chords(r, p))
                    .filter(|(_, c)| c[0].dist(c[1]) > 0.5 * p[0].dist(p[1]) && regions.iter().any(|r| split(r, *c).is_some()))
                    .max_by(|x, y| x.0.total_cmp(&y.0))
                    .map_or(p, |(_, c)| c)
            };
            if all_slices
                .iter()
                .any(|s: &[P; 2]| intersects(s[0], s[1], p[0], p[1]))
            {
                let why = GuideError::of(true, l.id, say!(DIVISION_TOUCHES, id = l.id));
                Omitted::reject(&mut omitted, why)?;
                continue;
            }
            let found: Vec<_> = regions
                .iter()
                .enumerate()
                .filter_map(|(i, r)| split(r, p).map(|parts| (i, parts)))
                .collect();
            if found.len() == 1 {
                let (i, (a, b)) = found.into_iter().next().unwrap();
                regions.remove(i);
                regions.insert(i, b);
                regions.insert(i, a);
                split_slices.push(p);
                split_ids.push(l.id);
                all_slices.push(p);
            } else if regions.len() > 1
                && let Some((ia, ib, a_param, b_param)) = find_bridge(&regions, p)
            {
                let (lo, hi) = if ia < ib { (ia, ib) } else { (ib, ia) };
                let (pa, pb) = if ia < ib {
                    (a_param, b_param)
                } else {
                    (b_param, a_param)
                };
                let rb = regions.remove(hi);
                let ra = regions.remove(lo);
                regions.insert(lo, bridge(&ra, pa, &rb, pb));
                unbridged = unbridged.saturating_sub(1);
                all_slices.push(p);
            } else {
                let why = GuideError::of(true, l.id, say!(DIVISION_REGION, id = l.id));
                Omitted::reject(&mut omitted, why)?;
            }
        }
        if omitted.as_ref().is_some_and(|o| o.divisions.len() >= self.slice_lines.len()) {
            return Err(say!(GUIDES_INVALID).into());
        }
        if unbridged > 0 {
            return Err(say!(GUIDES_HOLE).into());
        }
        let adjacent =
            |r: &Polyline, s: &[P; 2]| boundary(r, s[0]).1 <= 1.2 && boundary(r, s[1]).1 <= 1.2;
        let mut edges = vec![vec![]; regions.len()];
        for s in &split_slices {
            let owners: Vec<_> = regions
                .iter()
                .enumerate()
                .filter(|(_, r)| adjacent(r, s))
                .map(|(i, _)| i)
                .collect();
            if owners.len() != 2 {
                return Err(say!(GUIDES_REGIONS).into());
            }
            edges[owners[0]].push(owners[1]);
            edges[owners[1]].push(owners[0]);
        }
        // Most directions on a compound trace miss almost every spot.
        let bounds: Vec<_> = regions.iter().map(|r| {
            let mut b = Bounds::empty();
            for &p in r {
                b.add(p);
            }
            b
        }).collect();
        let mut assigned = vec![vec![]; regions.len()];
        for l in &self.angle_lines {
            if omitted.as_ref().is_some_and(|o| o.directions.contains(&l.id)) {
                continue;
            }
            let Some(p) = self.line(l).filter(|_| !omitted.as_ref().is_some_and(|o| o.depends_on_omitted(l))) else {
                let why = GuideError::of(false, l.id, say!(DIRECTION_BEAD, id = l.id));
                Omitted::reject(&mut omitted, why)?;
                continue;
            };
            let free = l.beads.iter().any(|b| b.free.is_some());
            // A line drawn freely is the direction of the stretch of shape
            // most of it was drawn over: an outline that wanders across it
            // more than once (a rough edge does, where the line leaves)
            // still has the one direction there.
            let mut line = Bounds::empty();
            line.add(p[0]);
            line.add(p[1]);
            let candidates = regions.iter().enumerate().filter(|&(i, _)| {
                let b = &bounds[i];
                b.min.x <= line.max.x && b.max.x >= line.min.x && b.min.y <= line.max.y && b.max.y >= line.min.y
            });
            let owner = if free {
                candidates
                    .flat_map(|(i, r)| free_chords(r, p).into_iter().map(move |(over, chord)| (over, i, chord)))
                    .max_by(|x, y| x.0.total_cmp(&y.0))
                    .map(|(_, i, chord)| (i, chord))
            } else {
                let mut owners = candidates.filter(|(_, r)| angle_chord(r, p));
                owners.next().filter(|_| owners.next().is_none()).map(|(i, _)| (i, p))
            };
            let Some((owner, p)) = owner else {
                let why = GuideError::of(false, l.id, say!(DIRECTION_OUTSIDE, id = l.id));
                Omitted::reject(&mut omitted, why)?;
                continue;
            };
            if assigned[owner]
                .iter()
                .any(|(_, s): &(u64, [P; 2])| intersects(s[0], s[1], p[0], p[1]))
            {
                let why = GuideError::of(false, l.id, say!(DIRECTION_TOUCHES, id = l.id));
                Omitted::reject(&mut omitted, why)?;
                continue;
            }
            assigned[owner].push((l.id, p));
        }
        let order = region_order(&edges);
        let mut rails: Vec<Result<Rails, (Polyline, GuideError)>> = order
            .into_iter()
            .map(|i| {
                let caps: Vec<_> = split_slices
                    .iter()
                    .copied()
                    .filter(|slice| adjacent(&regions[i], slice))
                    .collect();
                if assigned[i].is_empty()
                    && let Some((rails, extra)) = &mut suggest
                    && let Some(row) = interior_row(&regions[i], rails)
                {
                    extra.push(row);
                    assigned[i].push((0, row));
                }
                let made = region_rails(&regions[i], &assigned[i], &caps).map_err(|mut error| {
                    if assigned[i].is_empty() {
                        let beside = split_slices.iter().rposition(|slice| adjacent(&regions[i], slice));
                        error.bare = beside.map(|k| split_ids[k]);
                    }
                    error.message = say!(GUIDES_REGION, region = i + 1, why = error.message);
                    error
                });
                match made {
                    Ok(r) => Ok(Ok(r)),
                    Err(why) if lenient && why.line.is_none() && why.bare.is_none() => Ok(Err((regions[i].clone(), why))),
                    Err(why) => Err(why),
                }
            })
            .collect::<Result<_, _>>()?;
        if self.reverse {
            rails.reverse();
            rails = rails.into_iter().map(|r| r.map(|r| super::satin::reversed(&r))).collect();
        }
        Ok(rails)
    }
}

/// Visit each spot from its first end, then any components without ends.
/// Scanning the starts once keeps disconnected traces linear in the number
/// of regions and joins, while preserving the drawing order of equal choices.
fn region_order(edges: &[Vec<usize>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(edges.len());
    let mut seen = vec![false; edges.len()];
    let mut stack = Vec::new();
    let ends = (0..edges.len()).filter(|&i| edges[i].len() <= 1);
    for start in ends.chain(0..edges.len()) {
        if seen[start] {
            continue;
        }
        stack.push(start);
        while let Some(at) = stack.pop() {
            if seen[at] {
                continue;
            }
            seen[at] = true;
            order.push(at);
            stack.extend(edges[at].iter().rev().copied());
        }
    }
    order
}

/// Take a stitch well inside this part, far from either end of the new
/// column. Clipping to the region keeps a line from steering its neighbour.
fn interior_row(region: &Polyline, rails: &[Rails]) -> Option<[P; 2]> {
    let mut best = None;
    let mut clearance = 0.25;
    for r in rails {
        for (a, b) in pairs(r, 2.0) {
            let mid = a.lerp(b, 0.5);
            if !point_inside(std::slice::from_ref(region), FillRule::EvenOdd, mid) {
                continue;
            }
            let d = boundary(region, mid).1;
            if d > clearance
                && let Some((_, row)) = free_chords(region, [a, b]).into_iter()
                    .find(|(_, [u, v])| distance_segment(mid, *u, *v) < 0.1)
            {
                best = Some(row);
                clearance = d;
            }
        }
    }
    best
}

/// How far apart the directions to start from are, units: near enough to
/// turn one part of a column by itself, and no nearer than twice its width
/// (short of that one hardly shows beside the next).
const SUGGESTED_APART: f64 = 100.0;
const SUGGESTED_MOST: usize = 12;
/// Columns shorter than this have none of their own to start from (a
/// serif's corner), and no more of them than this do (a word that's one shape).
const SUGGESTED_LENGTH: f64 = 8.0;
const SUGGESTED_COLUMNS: usize = 40;

fn spaced(r: &Rails) -> Vec<[P; 2]> {
    let rows = pairs(r, 4.0);
    let length = rows.windows(2).map(|w| w[0].0.lerp(w[0].1, 0.5).dist(w[1].0.lerp(w[1].1, 0.5))).sum::<f64>();
    let width = rows.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / rows.len().max(1) as f64;
    // (Round a ring, enough that turning one leaves the far side alone.)
    let least = if r.closed { 4 } else { 1 };
    spaced_by(r, ((length / SUGGESTED_APART.max(width * 2.0)).round() as usize).clamp(least, SUGGESTED_MOST))
}

/// `n` of the column's rows, evenly along it.
fn spaced_by(r: &Rails, n: usize) -> Vec<[P; 2]> {
    let rows = pairs(r, 1.0);
    (0..n)
        .filter_map(|k| rows.get((rows.len() * (2 * k + 1)) / (2 * n)))
        .map(|&(a, b)| [a, b])
        .collect()
}

/// Whether the line `p` goes through the shape `rings` are the outlines
/// of, anywhere along it. One from edge to edge over the open side of a
/// curve (the inside of a C) doesn't, nor does one along an edge.
fn divides(rings: &[Polyline], p: [P; 2]) -> bool {
    let n = (p[0].dist(p[1]) / 2.0).ceil().clamp(16.0, 2048.0) as usize;
    (1..n).any(|k| {
        let q = p[0].lerp(p[1], k as f64 / n as f64);
        point_inside(rings, FillRule::EvenOdd, q) && rings.iter().all(|r| boundary(r, q).1 >= 0.25)
    })
}

/// The general satin check samples a row at quarters, which can straddle
/// a narrow slot. Check every 0.1 mm along the row. A rough edge may poke
/// through a few rows, but a notch persists along the column. At nominal
/// 0.4 mm spacing, require about 2 mm of bad rows for a broad gap and
/// about 3 mm for a narrow one. Mark a point in the gap for Issues.
fn sustained_gap(r: &Polyline, rows: &[(P, P)]) -> Option<P> {
    let band = crate::geom::Banded::new(std::slice::from_ref(r), FillRule::EvenOdd);
    let (mut broad, mut narrow) = (0, 0);
    for &(a, b) in rows {
        let steps = a.dist(b).ceil().min(8192.0) as usize;
        let mut depth = 0.0;
        let mut at = a;
        for k in 1..steps {
            let p = a.lerp(b, k as f64 / steps as f64);
            if !band.inside(p) {
                let d = boundary(r, p).1;
                if d > depth {
                    depth = d;
                    at = p;
                }
                if depth > 4.0 {
                    break;
                }
            }
        }
        broad = if depth > 4.0 { broad + 1 } else { 0 };
        narrow = if depth > 2.0 { narrow + 1 } else { 0 };
        if broad >= 6 || narrow >= 9 {
            return Some(at);
        }
    }
    None
}

/// Which of `columns` the line `p` is most over, and where it crosses it.
/// Over two alike, where one overlaps another, it's the one whose stitches
/// lie nearer to it.
fn most_over(columns: &[&Rails], p: [P; 2]) -> Option<(usize, Crossing)> {
    let found: Vec<(usize, Crossing)> =
        columns.iter().enumerate().filter_map(|(k, r)| Some((k, bend::across(r, p)?))).collect();
    let most = found.iter().map(|f| f.1.over).fold(0.0, f64::max);
    found.into_iter().filter(|f| f.1.over >= most * 0.99).min_by(|x, y| x.1.by.abs().total_cmp(&y.1.by.abs()))
}

/// How much of the line `p` is over the shape `rings` are the outlines of,
/// units.
fn over(rings: &[Polyline], p: [P; 2]) -> f64 {
    stretches(rings, p).iter().map(|[a, b]| a.dist(*b)).sum()
}

/// The longest stretch of the line `p` that's over it.
fn longest_over(rings: &[Polyline], p: [P; 2]) -> Option<[P; 2]> {
    stretches(rings, p).into_iter().max_by(|x, y| x[0].dist(x[1]).total_cmp(&y[0].dist(y[1])))
}

fn stretches(rings: &[Polyline], [a, b]: [P; 2]) -> Vec<[P; 2]> {
    let d = b - a;
    let mut at = vec![0.0, 1.0];
    for ring in rings {
        for (&p, &q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let den = cross(d, q - p);
            if den.abs() > 1e-9 && (0.0..=1.0).contains(&(cross(p - a, d) / den)) {
                at.push((cross(p - a, q - p) / den).clamp(0.0, 1.0));
            }
        }
    }
    at.sort_by(f64::total_cmp);
    at.windows(2)
        .filter(|w| w[1] - w[0] > 1e-9 && point_inside(rings, FillRule::EvenOdd, a.lerp(b, (w[0] + w[1]) * 0.5)))
        .map(|w| [a.lerp(b, w[0]), a.lerp(b, w[1])])
        .collect()
}

/// The stretches of the shape a drawn line lies across, each with how much
/// of the line as drawn is over it (units). Extending its ends lets a
/// digitizer grab and move either handle without snapping it to an edge.
fn free_chords(ring: &Polyline, [a, b]: [P; 2]) -> Vec<(f64, [P; 2])> {
    let d = b - a;
    let len = d.len();
    if len <= 1e-6 || !len.is_finite() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (&p, &q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let edge = q - p;
        let denom = cross(d, edge);
        if denom.abs() <= 1e-9 {
            continue;
        }
        let u = cross(p - a, d) / denom;
        if (-1e-9..=1.0 + 1e-9).contains(&u) {
            hits.push(cross(p - a, edge) / denom);
        }
    }
    hits.sort_by(f64::total_cmp);
    hits.dedup_by(|x, y| (*x - *y).abs() * len < 1e-6);
    hits.windows(2)
        .filter_map(|span| {
            let (lo, hi) = (span[0], span[1]);
            let over = hi.min(1.0) - lo.max(0.0);
            if over <= 1e-6 {
                return None;
            }
            let p = [a + d * lo, a + d * hi];
            angle_chord(ring, p).then_some((over * len, p))
        })
        .collect()
}

fn intersects(a: P, b: P, c: P, d: P) -> bool {
    let (u, v) = (b - a, d - c);
    let den = cross(u, v);
    if den.abs() < 1e-9 {
        return distance_segment(a, c, d) < 1e-6
            || distance_segment(b, c, d) < 1e-6
            || distance_segment(c, a, b) < 1e-6
            || distance_segment(d, a, b) < 1e-6;
    }
    let (t, s) = (cross(c - a, v) / den, cross(c - a, u) / den);
    (-1e-7..=1.0 + 1e-7).contains(&t) && (-1e-7..=1.0 + 1e-7).contains(&s)
}
fn distance_segment(q: P, a: P, b: P) -> f64 {
    let d = b - a;
    let t = if d.dot(d) > 1e-15 {
        ((q - a).dot(d) / d.dot(d)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    q.dist(a.lerp(b, t))
}
fn simple(r: &[P]) -> bool {
    // Sweep the edge boxes, keeping the endpoint tolerances of intersects.
    // A detailed trace usually has only a few edges at any one x.
    let mut edges: Vec<_> = r.iter().zip(r.iter().cycle().skip(1))
        .enumerate()
        .map(|(i, (&a, &b))| {
            let pad = 1e-6 + 1e-7 * a.dist(b);
            (i, a.x.min(b.x) - pad, a.x.max(b.x) + pad,
                a.y.min(b.y) - pad, a.y.max(b.y) + pad)
        })
        .collect();
    edges.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    for (k, &(i, _, right, top, bottom)) in edges.iter().enumerate() {
        for &(j, left, _, y0, y1) in &edges[k + 1..] {
            if left > right {
                break;
            }
            if y0 > bottom || y1 < top || i.abs_diff(j) == 1 || i.abs_diff(j) == r.len() - 1 {
                continue;
            }
            if intersects(r[i], r[(i + 1) % r.len()], r[j], r[(j + 1) % r.len()]) {
                return false;
            }
        }
    }
    true
}
/// Position measured in edge-index units (not arc length), and distance.
fn boundary(r: &[P], q: P) -> (f64, f64) {
    (0..r.len())
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let d = b - a;
            let t = if d.dot(d) > 1e-15 {
                ((q - a).dot(d) / d.dot(d)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (i as f64 + t, q.dist(a.lerp(b, t)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0.0, f64::INFINITY))
}
fn chord(r: &Polyline, p: [P; 2]) -> bool {
    if p[0].dist(p[1]) < 0.6 || boundary(r, p[0]).1 > 1.2 || boundary(r, p[1]).1 > 1.2 {
        return false;
    }
    if boundary(r, p[0].lerp(p[1], 0.5)).1 < 0.25 {
        return false;
    }
    // Check every boundary intersection, not only the chord midpoint.
    if (0..r.len()).any(|i| {
        intersects(p[0], p[1], r[i], r[(i + 1) % r.len()])
            && distance_segment(p[0], r[i], r[(i + 1) % r.len()]) > 1.2
            && distance_segment(p[1], r[i], r[(i + 1) % r.len()]) > 1.2
    }) {
        return false;
    }
    (1..16).all(|k| {
        point_inside(
            std::slice::from_ref(r),
            FillRule::EvenOdd,
            p[0].lerp(p[1], k as f64 / 16.0),
        )
    })
}
fn angle_chord(r: &Polyline, p: [P; 2]) -> bool {
    if p[0].dist(p[1]) < 0.6 || boundary(r, p[0]).1 > 1.2 || boundary(r, p[1]).1 > 1.2 {
        return false;
    }
    let mid = p[0].lerp(p[1], 0.5);
    if !point_inside(std::slice::from_ref(r), FillRule::EvenOdd, mid) || boundary(r, mid).1 < 0.15 {
        return false;
    }
    if (0..r.len()).any(|i| {
        intersects(p[0], p[1], r[i], r[(i + 1) % r.len()])
            && distance_segment(p[0], r[i], r[(i + 1) % r.len()]) > 1.2
            && distance_segment(p[1], r[i], r[(i + 1) % r.len()]) > 1.2
    }) {
        return false;
    }
    (1..8).all(|k| {
        let q = p[0].lerp(p[1], k as f64 / 8.0);
        point_inside(std::slice::from_ref(r), FillRule::EvenOdd, q) || boundary(r, q).1 < 0.25
    })
}
fn find_bridge(regions: &[Polyline], p: [P; 2]) -> Option<(usize, usize, f64, f64)> {
    if p[0].dist(p[1]) < 0.6 {
        return None;
    }
    let (ia, (ta, da)) = regions
        .iter()
        .enumerate()
        .map(|(i, r)| (i, boundary(r, p[0])))
        .min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
    let (ib, (tb, db)) = regions
        .iter()
        .enumerate()
        .map(|(i, r)| (i, boundary(r, p[1])))
        .min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
    if ia == ib || da > 1.2 || db > 1.2 {
        return None;
    }
    let mid = p[0].lerp(p[1], 0.5);
    if !point_inside(regions, FillRule::EvenOdd, mid) {
        return None;
    }
    for r in regions {
        if (0..r.len()).any(|i| {
            intersects(p[0], p[1], r[i], r[(i + 1) % r.len()])
                && distance_segment(p[0], r[i], r[(i + 1) % r.len()]) > 1.2
                && distance_segment(p[1], r[i], r[(i + 1) % r.len()]) > 1.2
        }) {
            return None;
        }
    }
    Some((ia, ib, ta, tb))
}
fn bridge(ra: &[P], a: f64, rb: &[P], b: f64) -> Polyline {
    let mut out = walk(ra, a, a);
    // The two sides of a bridge run in opposite directions. Even-odd
    // SVGs can draw both rings the same way. Turn only the derived walk,
    // keeping its seam and the authored segment references in place.
    let mut other = walk(rb, b, b);
    if super::columns::area(ra).signum() == super::columns::area(rb).signum() {
        other.reverse();
    }
    out.extend(other);
    out.dedup_by(|x, y| x.dist(*y) < 1e-7);
    out
}
fn walk(r: &[P], from: f64, to: f64) -> Polyline {
    let n = r.len() as f64;
    let to = if to <= from { to + n } else { to };
    let at = |t: f64| {
        let i = t.floor() as usize % r.len();
        r[i].lerp(r[(i + 1) % r.len()], t.fract())
    };
    let mut out = vec![at(from)];
    let mut k = from.floor() + 1.0;
    while k < to - 1e-9 {
        out.push(r[k as usize % r.len()]);
        k += 1.0;
    }
    out.push(at(to));
    out.dedup_by(|a, b| a.dist(*b) < 1e-7);
    out
}
fn split(r: &Polyline, p: [P; 2]) -> Option<(Polyline, Polyline)> {
    if !chord(r, p) {
        return None;
    }
    let (a, b) = (boundary(r, p[0]).0, boundary(r, p[1]).0);
    // Keep the same region first when the artwork reverses. Only the
    // sewing reversal at the end of checked_rails should change their order.
    let (a, b) = if super::columns::area(r) < 0.0 { (b, a) } else { (a, b) };
    Some((walk(r, a, b), walk(r, b, a)))
}
fn arc_at(line: &[P], q: P) -> Option<f64> {
    let mut along = 0.0;
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let len = d.len();
        if distance_segment(q, w[0], w[1]) < 0.6 && len > 1e-9 {
            return Some(along + ((q - w[0]).dot(d) / len).clamp(0.0, len));
        }
        along += len;
    }
    None
}
fn region_rails(r: &Polyline, lines: &[(u64, [P; 2])], caps: &[[P; 2]]) -> Result<Rails, GuideError> {
    if lines.is_empty() {
        return Err(say!(DIRECTION_NONE).into());
    }
    // The direction of an SVG outline is an editing detail. Give derived
    // regions one winding so reversing the outline does not silently reverse
    // the sewing path before `SatinGuides::reverse` is applied.
    let normalized;
    let r = if super::columns::area(r) < 0.0 {
        normalized = r.iter().rev().copied().collect();
        &normalized
    } else {
        r
    };
    // Prefer guided_caps (which preserves flat caps/divisions even when
    // direction lines are tilted) and fall back to axial_rails if needed.
    let (a, b) = match guided_caps(r, lines) {
        Ok(rails) => rails,
        Err(guided_err) => return axial_rails(r, lines).map_err(|_| guided_err.into()),
    };
    if !caps.is_empty()
        && let Ok((forced_a, forced_b)) = forced_caps(r, a.clone(), b.clone(), caps)
        && let Ok(rails) = finish_rails(r, lines, forced_a, forced_b)
    {
        return Ok(rails);
    }
    finish_rails(r, lines, a, b).or_else(|guided_err| axial_rails(r, lines).map_err(|_| guided_err))
}

/// A virtual division is a real end of each derived region. Use its two
/// endpoints as that end's rail endpoints; a cap inferred solely from the
/// direction lines can otherwise collapse to a corner and fan stitches
/// across the region. The authorial outline and division stay untouched.
fn forced_caps(
    r: &Polyline,
    a: Polyline,
    b: Polyline,
    caps: &[[P; 2]],
) -> Result<(Polyline, Polyline), String> {
    if caps.is_empty() {
        return Ok((a, b));
    }
    if caps.len() > 2 {
        return Err("a satin region needs at most two virtual ends.".into());
    }
    let (mut start_a, mut start_b) = (*a.first().unwrap(), *b.first().unwrap());
    let (mut end_a, mut end_b) = (*a.last().unwrap(), *b.last().unwrap());
    let mut used = [false; 2];
    for cap in caps {
        // The split is one edge of this region's boundary. Its direction
        // identifies which endpoint belongs to each rail at either end.
        let edge = (0..r.len())
            .find_map(|i| {
                let (u, v) = (r[i], r[(i + 1) % r.len()]);
                let same = u.dist(cap[0]) < 1.2 && v.dist(cap[1]) < 1.2;
                let reverse = u.dist(cap[1]) < 1.2 && v.dist(cap[0]) < 1.2;
                (same || reverse).then_some((u, v))
            })
            .ok_or("virtual division is not a boundary of its region")?;
        let center = edge.0.lerp(edge.1, 0.5);
        let starts = center.dist(start_a.lerp(start_b, 0.5));
        let ends = center.dist(end_a.lerp(end_b, 0.5));
        let at_start = if used[0] {
            false
        } else if used[1] {
            true
        } else {
            starts <= ends
        };
        if at_start {
            start_a = edge.1;
            start_b = edge.0;
            used[0] = true;
        } else {
            end_a = edge.0;
            end_b = edge.1;
            used[1] = true;
        }
    }
    let mut b = walk(r, boundary(r, end_b).0, boundary(r, start_b).0);
    b.reverse();
    Ok((walk(r, boundary(r, start_a).0, boundary(r, end_a).0), b))
}

/// A column ends at a corner of the outline this sharp: the cosine of
/// the turn there, taken over [`END_WINDOW`] of the column's width either
/// side, so that an edge that's rough or wavy at a smaller scale than the
/// column has no corners of its own.
const END_CORNER: f64 = 0.7;
const END_WINDOW: f64 = 0.25;
/// A flat end is this straight: no further from the line between its two
/// corners than this share of its length.
const END_FLAT: f64 = 0.08;

/// The point `d` along the ring from its vertex `k`, forward or back.
fn ring_along(r: &[P], k: usize, mut d: f64, forward: bool) -> P {
    let n = r.len();
    let mut at = k % n;
    for _ in 0..n {
        let next = if forward { (at + 1) % n } else { (at + n - 1) % n };
        let len = r[at].dist(r[next]);
        if len >= d && len > 0.0 {
            return r[at].lerp(r[next], d / len);
        }
        d -= len;
        at = next;
    }
    r[at]
}

/// Where a column ends in the stretch of its outline `from..to` (edge
/// positions on `r`, which runs anticlockwise) beyond its last direction:
/// the two ends of its rails there. Between two corners with a straight
/// edge between them, that edge (a bar's end); else at its sharpest
/// corner (a leaf's tip, a comma's tail); where it's round, half way
/// round. A notch is never an end: only corners that point outward are.
fn column_end(r: &[P], from: f64, to: f64, width: f64) -> (f64, f64) {
    let n = r.len();
    let window = (width * END_WINDOW).max(2.0);
    // (How sharp, where, and how far round the stretch.)
    let mut corners: Vec<(f64, f64, f64)> = Vec::new();
    let mut along = 0.0;
    let mut k = from.floor() + 1.0;
    while k < to - 1e-6 {
        let i = k as usize % n;
        along += r[(i + n - 1) % n].dist(r[i]);
        let (u, v) = (r[i] - ring_along(r, i, window, false), ring_along(r, i, window, true) - r[i]);
        if u.len() > 1e-9 && v.len() > 1e-9 && cross(u, v) > 0.0 {
            let cos = u.norm().dot(v.norm());
            if cos < END_CORNER {
                match corners.last_mut() {
                    // (One corner, rounded off over a few points.)
                    Some(last) if along - last.2 < window => {
                        if cos < last.0 {
                            *last = (cos, k, along);
                        }
                    }
                    _ => corners.push((cos, k, along)),
                }
            }
        }
        k += 1.0;
    }
    if let (Some(first), Some(last)) = (corners.first(), corners.last())
        && last.1 > first.1
    {
        let (a, b) = (r[first.1 as usize % n], r[last.1 as usize % n]);
        let flat = ((first.1 as usize + 1)..(last.1 as usize))
            .all(|k| distance_segment(r[k % n], a, b) <= a.dist(b) * END_FLAT);
        if flat && a.dist(b) > 1e-6 {
            return (first.1, last.1);
        }
    }
    if let Some(sharpest) = corners.iter().min_by(|x, y| x.0.total_cmp(&y.0)) {
        return (sharpest.1, sharpest.1);
    }
    // Round: half way round. (A position on the outline, so both rails
    // use exactly the same point and keep the whole of a round end.)
    let half = polyline_length(&walk(r, from, to)) * 0.5;
    let mut along = 0.0;
    let mut t = from;
    while t < to - 1e-9 {
        let next = (t.floor() + 1.0).min(to);
        let len = polyline_length(&walk(r, t, next));
        if along + len >= half && len > 1e-12 {
            let mid = t + (next - t) * (half - along) / len;
            return (mid, mid);
        }
        along += len;
        t = next;
    }
    (to, to)
}

fn guided_caps(r: &Polyline, lines: &[(u64, [P; 2])]) -> Result<(Polyline, Polyline), String> {
    if lines.is_empty() {
        return Err(say!(DIRECTION_NONE).into());
    }
    let mut endpoints: Vec<_> = lines
        .iter()
        .flat_map(|(_, p)| [(boundary(r, p[0]).0, false), (boundary(r, p[1]).0, true)])
        .collect();
    endpoints.sort_by(|a, b| a.0.total_cmp(&b.0));
    let changes: Vec<_> = (0..endpoints.len())
        .filter(|&i| endpoints[i].1 != endpoints[(i + 1) % endpoints.len()].1)
        .collect();
    if changes.len() != 2 {
        return Err(say!(DIRECTION_SIDES).into());
    }
    let width = lines.iter().map(|(_, p)| p[0].dist(p[1])).fold(f64::INFINITY, f64::min);
    let cap = |i: usize| -> (f64, f64) {
        let from = endpoints[i].0;
        let mut to = endpoints[(i + 1) % endpoints.len()].0;
        if to <= from {
            to += r.len() as f64;
        }
        column_end(r, from, to, width)
    };
    let (end_a, end_b) = cap(*changes.iter().find(|&&i| !endpoints[i].1).unwrap());
    let (start_b, start_a) = cap(*changes.iter().find(|&&i| endpoints[i].1).unwrap());
    let a = walk(r, start_a, end_a);
    let mut b = walk(r, end_b, start_b);
    b.reverse();
    Ok((a, b))
}

fn axial_rails(r: &Polyline, lines: &[(u64, [P; 2])]) -> Result<Rails, GuideError> {
    let Some((_, first)) = lines.first() else {
        return Err(say!(DIRECTION_NONE).into());
    };
    let d = first[1] - first[0];
    let v = P::new(-d.y, d.x) * (1.0 / d.len());
    let values: Vec<_> = r.iter().map(|p| p.dot(v)).collect();
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if hi - lo < 0.6 {
        return Err("the region has no column length.".into());
    }
    // Begin at the last vertex of the low cap, following the ring forward.
    let n = r.len();
    let start = (0..n)
        .find(|&i| (values[i] - lo).abs() < 1e-5 && (values[(i + 1) % n] - lo).abs() >= 1e-5)
        .ok_or("ambiguous start cap")?;
    let end = (1..n)
        .map(|k| (start + k) % n)
        .find(|&i| (values[i] - hi).abs() < 1e-5)
        .ok_or("ambiguous end cap")?;
    let end_b = (0..n)
        .find(|&i| (values[i] - hi).abs() < 1e-5 && (values[(i + 1) % n] - hi).abs() >= 1e-5)
        .ok_or("ambiguous end cap")?;
    let start_b = (1..=n)
        .map(|k| (end_b + k) % n)
        .find(|&i| (values[i] - lo).abs() < 1e-5)
        .ok_or("ambiguous start cap")?;
    let mut a = walk(r, start as f64, end as f64);
    let mut b = walk(r, end_b as f64, start_b as f64);
    b.reverse();
    if arc_at(&a, first[0]).is_none() && arc_at(&b, first[0]).is_some() {
        std::mem::swap(&mut a, &mut b);
    }
    finish_rails(r, lines, a, b)
}

/// The share of a column's stitches that may leave the shape, and of its
/// area that may be off it.
const OFF_SHAPE: f64 = 0.06;

fn finish_rails(
    r: &Polyline,
    lines: &[(u64, [P; 2])],
    a: Polyline,
    b: Polyline,
) -> Result<Rails, GuideError> {
    let mut sync = Vec::new();
    for (id, p) in lines {
        let sa = arc_at(&a, p[0]).ok_or_else(|| {
            GuideError::of(false, *id, say!(DIRECTION_FIRST, id = id))
        })?;
        let sb = arc_at(&b, p[1]).ok_or_else(|| {
            GuideError::of(false, *id, say!(DIRECTION_SECOND, id = id))
        })?;
        sync.push((sa, sb));
    }
    sync.sort_by(|a, b| a.0.total_cmp(&b.0));
    if sync
        .windows(2)
        .any(|w| w[1].0 - w[0].0 < 1e-5 || w[1].1 - w[0].1 < 1e-5)
    {
        return Err(say!(DIRECTION_ORDER).into());
    }
    let (la, lb) = (polyline_length(&a), polyline_length(&b));
    if sync
        .iter()
        .any(|&(x, y)| x <= 1e-5 || y <= 1e-5 || x >= la - 1e-5 || y >= lb - 1e-5)
    {
        return Err(say!(DIRECTION_CAPS).into());
    }
    let rails = Rails {
        a,
        b,
        closed: false,
        sync,
    };
    let area = |p: &[P]| {
        (0..p.len())
            .map(|i| cross(p[i], p[(i + 1) % p.len()]))
            .sum::<f64>()
            .abs()
            * 0.5
    };
    // (The column is the shape: but for the roughness of a flat end.)
    if (area(&rails.outline()[0]) - area(r)).abs() > area(r) * OFF_SHAPE + 0.01 {
        return Err(say!(DIRECTION_ENDS).into());
    }
    // As an automatic satin is judged (`columns::sewable`): the few
    // stitches a rough edge or a tight curve puts over the outline sew.
    let rows = pairs(&rails, 4.0);
    if let Some(p) = sustained_gap(r, &rows) {
        return Err(GuideError {
            message: say!(DIRECTION_GAP),
            gap: Some(p),
            line: None,
            bare: None,
        });
    }
    if super::columns::astray_in(std::slice::from_ref(r), FillRule::EvenOdd, &rails) as f64
        > rows.len() as f64 * OFF_SHAPE
    {
        return Err(
            say!(DIRECTION_ASTRAY).into(),
        );
    }
    Ok(rails)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect() -> SatinGuides {
        SatinGuides::new(bezier::from_svg_d("M0 0H40V100H0Z"))
    }
    fn add(g: &mut SatinGuides, slice: bool, a: P, b: P) {
        let beads = [g.nearest(a).unwrap().0, g.nearest(b).unwrap().0];
        g.add(slice, beads);
    }
    #[test]
    fn satin_guides_curved_letter_c_follows_both_sides() {
        let mut g = SatinGuides::new(bezier::from_svg_d(
            "M100 0 C-30 0 -30 160 100 160 L100 140 C0 140 0 20 100 20 Z",
        ));
        for (a, b) in [
            (P::new(65.0, 3.0), P::new(65.0, 23.0)),
            (P::new(8.0, 40.0), P::new(30.0, 48.0)),
            (P::new(2.5, 80.0), P::new(25.0, 80.0)),
            (P::new(8.0, 120.0), P::new(30.0, 112.0)),
            (P::new(65.0, 157.0), P::new(65.0, 137.0)),
        ] {
            add(&mut g, false, a, b);
        }
        let rails = g.rails().unwrap();
        assert_eq!(rails.len(), 1);
        assert_eq!(rails[0].sync.len(), 5);
        assert!(pairs(&rails[0], 1.0).len() > 100);
    }

    #[test]
    fn spots_start_from_the_first_end_and_visit_each_region_once() {
        // A chain with its middle first, an isolated spot, and a cycle.
        let edges = [vec![2, 3], vec![], vec![0], vec![0], vec![5, 6], vec![4, 6], vec![4, 5]];
        assert_eq!(region_order(&edges), [1, 2, 0, 3, 4, 5, 6]);
    }

    /// Spots apart from each other (a traced highlight's) are a region
    /// each, not holes to open with a division; a hole still is one.
    #[test]
    fn separate_spots_are_regions_not_holes() {
        let mut g = SatinGuides::new(bezier::from_svg_d("M0 0H40V100H0Z M100 0H140V100H100Z"));
        add(&mut g, false, P::new(0.0, 50.0), P::new(40.0, 50.0));
        add(&mut g, false, P::new(100.0, 50.0), P::new(140.0, 50.0));
        assert_eq!(g.rails().map(|r| r.len()), Ok(2));
        let mut holed = SatinGuides::new(bezier::from_svg_d("M0 0H100V100H0Z M30 30V70H70V30Z"));
        add(&mut holed, false, P::new(0.0, 10.0), P::new(30.0, 35.0));
        assert_eq!(holed.rails().err(), Some(say!(GUIDES_HOLE).to_string()));
    }

    /// A part that can't be one column whatever its direction (a lumpy
    /// traced spot's, as this one is) comes back as its outline, to be
    /// sewn as satin finds it; the parts that can still follow their
    /// directions, so moving a division still moves stitches.
    #[test]
    fn a_part_that_cant_be_a_column_is_left_to_automatic_satin() {
        let lumpy = "M64.9 -72.0 L63.6 -71.8 L61.5 -71.7 L60.5 -70.2 L70.7 -69.8 L78.2 -69.3 L76.4 -68.0 L69.5 -68.0 L60.5 -67.8 L60.3 -69.8 L55.0 -69.9 L55.1 -83.8 L60.5 -83.9 L62.4 -84.9 L64.5 -85.9 L65.1 -85.9Z";
        let mut g = SatinGuides::new(bezier::from_svg_d(&format!("M0 -100H40V0H0Z {lumpy}")));
        add(&mut g, true, P::new(0.0, -50.0), P::new(40.0, -50.0));
        add(&mut g, false, P::new(0.0, -75.0), P::new(40.0, -75.0));
        add(&mut g, false, P::new(0.0, -25.0), P::new(40.0, -25.0));
        add(&mut g, false, P::new(58.0, -86.0), P::new(58.0, -68.0));
        let first = g.checked_rails().unwrap_err();
        assert!(first.line.is_none(), "{first:?}");
        let (parts, why) = g.usable_rails(first, &[]).map_err(|e| e.message).unwrap();
        assert_eq!(parts.iter().map(Result::is_ok).collect::<Vec<_>>(), [true, true, false], "{}", why.message);
    }

    /// A division over the open side of a curve, both ends on its inner
    /// edge, parts nothing: the directions are followed all the same.
    #[test]
    fn a_division_that_misses_the_shape_doesnt_switch_the_directions_off() {
        let mut g = SatinGuides::new(bezier::from_svg_d(
            "M100 0 C-30 0 -30 160 100 160 L100 140 C0 140 0 20 100 20 Z",
        ));
        for (a, b) in [
            (P::new(61.3, 29.4), P::new(58.7, 10.9)),
            (P::new(25.5, 78.6), P::new(5.3, 66.3)),
            (P::new(73.0, 136.6), P::new(66.5, 157.5)),
        ] {
            g.add(false, [b, a].map(Bead::free));
        }
        let alone = g.rails().unwrap();
        let stray = [Bead::outline(2, 0.616), Bead::outline(2, 0.713)];
        assert!(!g.divides(stray));
        let id = g.add(true, stray);
        let with = g.rails().unwrap();
        assert_eq!((with.len(), &with[0].sync), (1, &alone[0].sync));
        assert_eq!(g.fault(), None);
        // One that does go through it parts it, and each side needs a
        // direction: said, with no one line to blame.
        g.slice_lines.clear();
        let across = [P::new(2.5, 80.0), P::new(25.0, 80.0)].map(|p| g.nearest(p).unwrap().0);
        assert!(g.divides(across));
        g.add(true, across);
        assert_eq!(g.rails().unwrap().len(), 2);
        // A direction off the shape is the one at fault.
        let off = g.add(false, [P::new(60.0, 70.0), P::new(90.0, 70.0)].map(Bead::free));
        assert_eq!(g.fault(), Some((false, off)));
        assert_ne!(id, off);
    }

    #[test]
    fn satin_guides_single_direction_and_roundtrip() {
        let mut g = rect();
        assert!(g.rails().unwrap_err().contains("add a stitch direction"));
        add(&mut g, false, P::new(0.0, 50.0), P::new(40.0, 50.0));
        let r = g.rails().unwrap();
        assert_eq!(r.len(), 1);
        assert!((polyline_length(&r[0].a) - 100.0).abs() < 1e-4);
        assert!(
            pairs(&r[0], 10.0)
                .iter()
                .all(|(a, b)| (a.y - b.y).abs() < 0.01)
        );
        let saved = SatinGuides::read(&g.text(), g.outline.clone());
        assert_eq!(saved.angle_lines[0].id, g.angle_lines[0].id);
        assert!(
            saved.line(&saved.angle_lines[0]).unwrap()[0]
                .dist(g.line(&g.angle_lines[0]).unwrap()[0])
                < 1e-6
        );
        assert_eq!(saved.rails().unwrap().len(), 1);
    }
    #[test]
    fn satin_guides_virtual_divisions_keep_outline_and_require_each_direction() {
        let mut g = rect();
        let outline = g.outline.clone();
        add(&mut g, true, P::new(0.0, 50.0), P::new(40.0, 50.0));
        add(&mut g, false, P::new(0.0, 25.0), P::new(40.0, 25.0));
        assert!(g.rails().is_err());
        add(&mut g, false, P::new(0.0, 75.0), P::new(40.0, 75.0));
        assert_eq!(g.rails().unwrap().len(), 2);
        assert_eq!(g.outline, outline);
        let before = g.rails().unwrap()[0].a.clone();
        g.slice_lines[0].beads = [
            g.nearest(P::new(0.0, 60.0)).unwrap().0,
            g.nearest(P::new(40.0, 60.0)).unwrap().0,
        ];
        assert_ne!(g.rails().unwrap()[0].a, before);
    }
    #[test]
    fn satin_guides_bridge_keeps_the_same_hole_for_either_winding() {
        let mut results = Vec::new();
        for hole in ["M40 40V120H120V40Z", "M40 40H120V120H40Z"] {
            let mut g = SatinGuides::new(bezier::from_svg_d(&format!("M0 0H160V160H0Z{hole}")));
            add(&mut g, true, P::new(0., 80.), P::new(40., 80.));
            for i in 0..8 {
                let t = (i as f64 + 0.5) * std::f64::consts::FRAC_PI_4;
                let dir = P::new(t.cos(), t.sin());
                g.add(false, [95., 30.].map(|d| Bead::free(P::new(80., 80.) + dir * d)));
            }
            let rails = g.rails().unwrap();
            assert_eq!(rails.len(), 1);
            results.push(pairs(&rails[0], 4.0));
        }
        assert_eq!(results[0].len(), results[1].len());
        for (&(a, b), &(c, d)) in results[0].iter().zip(&results[1]) {
            assert!(a.dist(c) < 0.001 && b.dist(d) < 0.001);
        }
    }

    #[test]
    fn satin_guides_snap_to_a_curve_between_distant_anchors() {
        let g = SatinGuides::new(bezier::from_svg_d("M0 0C0 100 100 100 100 0L50 60Z"));
        let (b, d) = g.nearest(P::new(50., 76.)).unwrap();
        assert_eq!(b.segment, 0);
        assert!((b.t - 0.5).abs() < 1e-5 && (d - 1.).abs() < 1e-5);
    }

    #[test]
    fn satin_guides_crossings_and_corrupt_metadata_block() {
        assert!(!simple(&[P::new(0., 0.), P::new(0., 10.), P::new(5., 5.), P::new(-5., 5.)]));
        let mut g = rect();
        add(&mut g, false, P::new(0.0, 20.0), P::new(40.0, 80.0));
        add(&mut g, false, P::new(0.0, 80.0), P::new(40.0, 20.0));
        assert!(g.rails().unwrap_err().contains("crosses"));
        for text in ["{}", r#"{"version":2}"#, "bad"] {
            assert!(SatinGuides::read(text, g.outline.clone()).rails().is_err());
        }
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;
    #[test]
    fn guide_cache_hash_tracks_controls_and_outline() {
        let mut g = SatinGuides::new(bezier::from_svg_d("M0 0H40V100H0Z"));
        let id = g.add(
            false,
            [
                g.nearest(P::new(0.0, 50.0)).unwrap().0,
                g.nearest(P::new(40.0, 50.0)).unwrap().0,
            ],
        );
        let hash = |g: &SatinGuides| {
            let mut state = std::collections::hash_map::DefaultHasher::new();
            g.hash(&mut state);
            state.finish()
        };
        let original = hash(&g);
        let line = g.angle_lines.iter_mut().find(|line| line.id == id).unwrap();
        line.beads[0].t = 0.25;
        assert_ne!(hash(&g), original);
        g.angle_lines.clear();
        assert_ne!(hash(&g), original);
        g.outline[0].anchors[0].p.x = 1.0;
        assert_ne!(hash(&g), original);
        let mut equal_zero = g.clone();
        equal_zero.outline[0].anchors[0].p.y = -0.0;
        assert_eq!(equal_zero, g);
        assert_eq!(hash(&equal_zero), hash(&g));
    }
    #[test]
    fn letter_l_division_caps_and_directions_keep_regular_spacing() {
        let d = crate::document::Document::from_svg(
            include_str!("../../examples/satin-path-letters.svg"),
            "letters",
            None,
        )
        .unwrap();
        let g = d
            .shapes
            .iter()
            .find(|s| s.id == "letter_L_satin")
            .unwrap()
            .satin_guides
            .clone()
            .unwrap();
        let cut = g.line(&g.slice_lines[0]).unwrap();
        let rails = g.rails().unwrap();
        assert_eq!(rails.len(), 2);
        for r in &rails {
            let ends = [
                [*r.a.first().unwrap(), *r.b.first().unwrap()],
                [*r.a.last().unwrap(), *r.b.last().unwrap()],
            ];
            assert!(
                ends.iter().any(|end| {
                    (end[0].dist(cut[0]) < 0.01 && end[1].dist(cut[1]) < 0.01)
                        || (end[0].dist(cut[1]) < 0.01 && end[1].dist(cut[0]) < 0.01)
                }),
                "the virtual division must bound both satin regions: {r:?}"
            );
            let ps = super::super::satin::pairs_leaning(r, 2.0, 0.0);
            assert!(ps.len() > 50);
            assert!(
                ps.windows(2)
                    .all(|w| { w[0].0.dist(w[1].0).max(w[0].1.dist(w[1].1)) < 2.1 }),
                "density should remain steady along the longer rail"
            );
            let [guide] = r.sync.as_slice() else {
                panic!("one direction in each region")
            };
            let (a, b) = (
                super::super::satin::Arc::new(&r.a).at(guide.0),
                super::super::satin::Arc::new(&r.b).at(guide.1),
            );
            let authored = g
                .angle_lines
                .iter()
                .find_map(|line| {
                    let [x, y] = g.line(line).unwrap();
                    ((a.dist(x) < 0.01 && b.dist(y) < 0.01)
                        || (a.dist(y) < 0.01 && b.dist(x) < 0.01))
                        .then_some([x, y])
                })
                .expect("a direction must be honoured by the derived rails");
            // Zig-zag style spaces its rungs three times as far apart. A
            // sampled stitch nearest the guide must still run its way.
            let sampled = super::super::satin::pairs_leaning(r, 6.0, 0.0);
            let nearest = sampled
                .iter()
                .min_by(|x, y| {
                    x.0.lerp(x.1, 0.5)
                        .dist(authored[0].lerp(authored[1], 0.5))
                        .total_cmp(&y.0.lerp(y.1, 0.5).dist(authored[0].lerp(authored[1], 0.5)))
                })
                .unwrap();
            let actual = nearest.1 - nearest.0;
            let wanted = authored[1] - authored[0];
            assert!(
                actual.dot(wanted).abs() / (actual.len() * wanted.len()) > 0.94,
                "stitches near the guide must follow its angle"
            );
        }
    }
    #[test]
    fn satin_guides_manual_elbow_has_distinct_directions_without_new_outlines() {
        let mut g = SatinGuides::new(bezier::from_svg_d("M0 0H120V40H40V120H0Z"));
        let mut add = |slice, a, b| {
            let beads = [g.nearest(a).unwrap().0, g.nearest(b).unwrap().0];
            g.add(slice, beads);
        };
        add(true, P::new(0.0, 0.0), P::new(40.0, 40.0));
        add(false, P::new(80.0, 0.0), P::new(80.0, 40.0));
        add(false, P::new(0.0, 80.0), P::new(40.0, 80.0));
        let r = g.rails().unwrap();
        assert_eq!(r.len(), 2);
        let dirs: Vec<_> = r
            .iter()
            .map(|r| {
                let (a, b) = pairs(r, 5.0)[5];
                (b - a) * (1.0 / (b - a).len())
            })
            .collect();
        assert!(dirs[0].dot(dirs[1]).abs() < 0.8);
        assert_eq!(g.outline.len(), 1);
    }
    #[test]
    fn satin_guides_curved_column_uses_each_authorial_direction() {
        let mut g = SatinGuides::new(bezier::from_svg_d(
            "M0 0C0 30 30 70 30 100L70 100C70 70 40 30 40 0Z",
        ));
        for t in [0.2, 0.5, 0.8] {
            g.add(false, [Bead::outline(0, t), Bead::outline(2, 1.0 - t)]);
        }
        let r = g.rails().unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].sync.len(), 3);
        for l in &g.angle_lines {
            let [a, b] = g.line(l).unwrap();
            assert!(r[0].sync.iter().any(|&(sa, sb)| {
                (arc_at(&r[0].a, a).unwrap() - sa).abs() < 0.01
                    && (arc_at(&r[0].b, b).unwrap() - sb).abs() < 0.01
            }));
        }
    }
    #[test]
    fn satin_guides_letter_r_with_hole_divisions_and_barrier_anchor() {
        let mut g = SatinGuides::new(bezier::from_svg_d(
            "M0 0H65C100 0 105 70 72 82L105 160H78L48 86H26V160H0ZM26 22V66H62C78 66 78 22 62 22Z",
        ));
        // 1. Bridge outer top to hole top.
        let s1 = g.add(
            true,
            [
                g.nearest(P::new(26.0, 0.0)).unwrap().0,
                g.nearest(P::new(26.0, 22.0)).unwrap().0,
            ],
        );
        // 2. Separate bowl from stem+leg.
        let _s2 = g.add(
            true,
            [
                g.nearest(P::new(26.0, 86.0)).unwrap().0,
                g.nearest(P::new(26.0, 66.0)).unwrap().0,
            ],
        );
        // 3. Separate leg from bowl/stem junction.
        let s3 = g.add(
            true,
            [
                g.nearest(P::new(48.0, 86.0)).unwrap().0,
                g.nearest(P::new(72.0, 82.0)).unwrap().0,
            ],
        );
        // Stem directions (one anchored onto barrier s1).
        g.add(
            false,
            [
                g.nearest(P::new(0.0, 11.0)).unwrap().0,
                Bead::on_slice(s1, 0.5),
            ],
        );
        g.add(
            false,
            [
                g.nearest(P::new(0.0, 140.0)).unwrap().0,
                g.nearest(P::new(26.0, 140.0)).unwrap().0,
            ],
        );
        // Bowl directions.
        g.add(
            false,
            [
                g.nearest(P::new(50.0, 0.0)).unwrap().0,
                g.nearest(P::new(50.0, 22.0)).unwrap().0,
            ],
        );
        g.add(
            false,
            [
                g.nearest(P::new(92.0, 44.0)).unwrap().0,
                g.nearest(P::new(74.0, 44.0)).unwrap().0,
            ],
        );
        g.add(
            false,
            [
                g.nearest(P::new(74.0, 72.0)).unwrap().0,
                g.nearest(P::new(62.0, 66.0)).unwrap().0,
            ],
        );
        // Leg directions (one anchored onto barrier s3).
        g.add(
            false,
            [
                Bead::on_slice(s3, 0.2),
                g.nearest(P::new(80.0, 100.0)).unwrap().0,
            ],
        );
        g.add(
            false,
            [
                g.nearest(P::new(66.0, 130.0)).unwrap().0,
                g.nearest(P::new(92.0, 130.0)).unwrap().0,
            ],
        );
        let r = g.rails().unwrap();
        assert_eq!(r.len(), 3);
        let saved = SatinGuides::read(&g.text(), g.outline.clone());
        assert!(!saved.invalid);
        assert_eq!(saved.rails().unwrap().len(), 3);
    }
}

#[cfg(test)]
mod census {
    use super::*;
    use crate::distort::Effect;
    use crate::geom::Bounds;
    use std::collections::BTreeMap;

    fn shapes() -> Vec<(&'static str, &'static str)> {
        vec![
            ("comma", "M105 10C165 10 205 50 205 105C205 190 140 270 50 310C95 260 115 225 112 205C50 205 10 160 10 105C10 50 50 10 105 10Z"),
            ("leaf", "M10 200C40 80 140 20 290 10C280 130 190 210 60 220C45 222 30 215 10 200Z"),
            ("drop", "M100 10C120 80 190 130 190 200C190 250 150 290 100 290C50 290 10 250 10 200C10 130 80 80 100 10Z"),
            ("crescent", "M200 10C80 20 10 90 10 170C10 250 80 320 200 330C130 290 100 230 100 170C100 110 130 50 200 10Z"),
            ("ellipse", "M150 10C230 10 290 50 290 100C290 150 230 190 150 190C70 190 10 150 10 100C10 50 70 10 150 10Z"),
            ("bean", "M60 20C120 -10 200 40 260 30C310 25 330 80 300 120C260 170 180 130 120 150C60 170 10 140 10 90C10 60 30 35 60 20Z"),
            ("band", "M0 0H60V300H0Z"),
            ("wedge", "M0 0H120L80 300H40Z"),
            ("round_bar", "M30 0H270C290 0 300 20 300 40C300 60 290 80 270 80H30C10 80 0 60 0 40C0 20 10 0 30 0Z"),
            ("s_band", "M20 40C100 -20 160 100 240 40L260 90C170 160 110 40 40 90Z"),
            ("petal", "M150 10C220 80 230 180 150 300C70 180 80 80 150 10Z"),
            ("flame", "M120 10C150 90 230 120 220 220C215 280 170 320 120 320C60 320 20 280 20 220C20 170 60 150 70 100C90 130 100 140 110 150C125 100 125 60 120 10Z"),
        ]
    }
    fn rough() -> Vec<(&'static str, Option<Effect>)> {
        vec![
            ("smooth", None),
            ("zigzag 0.1mm", Some(Effect::ZigZag { size: 1.0, relative: false, ridges: 5, smooth: true })),
            ("zigzag 0.3mm sharp", Some(Effect::ZigZag { size: 3.0, relative: false, ridges: 4, smooth: false })),
            ("roughen 0.2mm", Some(Effect::Roughen { size: 2.0, relative: false, detail: 12.0, smooth: false, seed: 7 })),
            ("roughen 0.5mm smooth", Some(Effect::Roughen { size: 5.0, relative: false, detail: 6.0, smooth: true, seed: 3 })),
        ]
    }
    fn bounds(p: &BezPath) -> Bounds {
        let mut b = Bounds::empty();
        for (ring, _) in crate::svg::flatten_bez(p) { for q in ring { b.add(q); } }
        b
    }
    /// Guides across the long way of the box: `n` of them, tilted `tilt` degrees.
    fn guides(b: &Bounds, n: usize, tilt: f64) -> Vec<[P; 2]> {
        let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
        let c = b.center();
        let (along, across, len) = if h >= w { (P::new(0.0, 1.0), P::new(1.0, 0.0), h) } else { (P::new(1.0, 0.0), P::new(0.0, 1.0), w) };
        let t = tilt.to_radians();
        let dir = across * t.cos() + along * t.sin();
        let reach = w.max(h);
        (0..n).map(|k| {
            let f = (k as f64 + 1.0) / (n as f64 + 1.0) - 0.5;
            let m = c + along * (f * len);
            [m - dir * reach, m + dir * reach]
        }).collect()
    }
    fn outline(d: &str, e: &Option<Effect>) -> BezPath {
        let p = bezier::from_svg_d(d);
        match e { Some(e) => e.apply(&p, bounds(&p), 4000), None => p }
    }
    /// Organic shapes, smooth and rough, with one to three directions drawn
    /// straight across them and at a slant: how many sew as guided satin.
    /// `VERBOSE=1 cargo test --lib guide_census -- --nocapture` lists the rest.
    #[test]
    fn guide_census() {
        let mut by_rough: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_shape: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        let verbose = std::env::var("VERBOSE").is_ok();
        for (name, d) in shapes() {
            for (rname, e) in rough() {
                let o = outline(d, &e);
                let b = bounds(&o);
                for n in [1usize, 2, 3] { for tilt in [0.0, 15.0, -15.0] {
                    let mut g = SatinGuides::new(o.clone());
                    for l in guides(&b, n, tilt) { g.add(false, l.map(Bead::free)); }
                    let r = g.rails();
                    let ok = r.is_ok();
                    let e1 = by_rough.entry(rname).or_default(); e1.1 += 1; e1.0 += ok as usize;
                    let e2 = by_shape.entry(name).or_default(); e2.1 += 1; e2.0 += ok as usize;
                    if let Err(m) = r {
                        let key: String = m.split(|c: char| c.is_ascii_digit()).collect::<Vec<_>>().join("#");
                        *why.entry(key).or_default() += 1;
                        if verbose { println!("  {name} / {rname} / {n} guides tilt {tilt}: {m}"); }
                    }
                }}
            }
        }
        let (ok, all) = by_rough.values().fold((0, 0), |a, v| (a.0 + v.0, a.1 + v.1));
        // (All but the flame, which is two tongues: that one needs a division.)
        assert_eq!(by_shape["flame"].0, 0, "a notched shape isn't one column");
        assert!((ok - by_shape["flame"].0) * 100 >= (all - by_shape["flame"].1) * 95, "only {ok} of {all} sewn as guided");
        for (k, v) in &by_rough {
            assert!(v.0 * 100 >= v.1 * 85, "{k}: only {} of {}", v.0, v.1);
        }
        println!("CENSUS sewn as guided: {ok} of {all} ({:.0}%)", 100.0 * ok as f64 / all as f64);
        for (k, v) in &by_rough { println!("CENSUS   {k}: {} of {}", v.0, v.1); }
        for (k, v) in &by_shape { println!("CENSUS   {k}: {} of {}", v.0, v.1); }
        let mut why: Vec<_> = why.into_iter().collect(); why.sort_by_key(|w| std::cmp::Reverse(w.1));
        for (k, v) in why { println!("CENSUS   refused {v}: {k}"); }
    }

}

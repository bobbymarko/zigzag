//! Smart guides for drawn and dragged points, after VectorCraft's
//! `tools/src/guides.rs` (MIT OR Apache-2.0): a point being placed with the
//! Pen or a Shape tool, or dragged with Direct Selection, lands on (in this
//! order) another object's anchor or center, a crossing of two outlines, an
//! outline, a 45° ray from the point it leaves, or in line with a target;
//! each snap is labelled ("anchor", "center", "intersect", "path", "align",
//! "45°") and draws its guide lines. With Shift, the point keeps its 45°
//! angle and slides along it into line with the nearest target.

use crate::bezier::{self, BezPath};
use crate::editor::Editor;
use crate::editor::objects::shape_bounds;
use crate::editor::overlay::{Mark, Overlay};
use crate::editor::tool::Tool;
use crate::editor::workspace::Workspace;
use crate::geom::P;
use epaint::emath::{Align2, Pos2, Rect, Vec2};
use epaint::{Color32, Stroke};
use std::cell::RefCell;

pub const MAGENTA: Color32 = Color32::from_rgb(236, 0, 140);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Anchor,
    Center,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Anchor => "anchor",
            Kind::Center => "center",
        }
    }
}

/// One outline segment with its control-point bounds.
struct Seg {
    c: [P; 4],
    lo: P,
    hi: P,
}

impl Seg {
    fn new(c: [P; 4]) -> Seg {
        let lo = P::new(
            c.iter().map(|p| p.x).fold(f64::MAX, f64::min),
            c.iter().map(|p| p.y).fold(f64::MAX, f64::min),
        );
        let hi = P::new(
            c.iter().map(|p| p.x).fold(f64::MIN, f64::max),
            c.iter().map(|p| p.y).fold(f64::MIN, f64::max),
        );
        Seg { c, lo, hi }
    }
    fn near(&self, p: P, tol: f64) -> bool {
        p.x >= self.lo.x - tol
            && p.x <= self.hi.x + tol
            && p.y >= self.lo.y - tol
            && p.y <= self.hi.y + tol
    }
    /// The nearest point of the segment to `p` and its distance.
    fn nearest(&self, p: P) -> (P, f64) {
        let f = |t: f64| bezier::cubic_at(&self.c, t);
        let n = 32;
        let mut best = (0.0, f64::MAX);
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let d = f(t).dist(p);
            if d < best.1 {
                best = (t, d);
            }
        }
        // Refine by halving the step around the best sample.
        let (mut t, mut d) = best;
        let mut step = 1.0 / n as f64;
        for _ in 0..12 {
            step /= 2.0;
            for c in [t - step, t + step] {
                let c = c.clamp(0.0, 1.0);
                let dc = f(c).dist(p);
                if dc < d {
                    (t, d) = (c, dc);
                }
            }
        }
        (f(t), d)
    }
    fn polyline(&self) -> Vec<P> {
        bezier::sample(&self.c, 24)
    }
}

/// What points snap to, gathered from the document (minus the object being
/// edited), rebuilt when the document changes.
pub struct Targets {
    key: (u64, Option<usize>, u64),
    points: Vec<(P, Kind)>,
    segs: Vec<Seg>,
    /// Open paths' ends, which the Pen joins onto.
    pub ends: Vec<End>,
}

/// An open subpath's end: (object uid, subpath, its start?, where).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    pub uid: usize,
    pub s: usize,
    pub at_start: bool,
    pub p: P,
}

/// A snapped point and the guides that show why.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapped {
    pub p: P,
    pub label: Option<&'static str>,
    /// Guide lines (design units).
    pub lines: Vec<(P, P)>,
}

#[derive(Default)]
pub struct SnapState {
    pub targets: Option<Targets>,
    ruler_guides: Vec<crate::document::Guide>,
    /// The snap made this frame, drawn after the tool.
    shown: RefCell<Option<Snapped>>,
}

impl SnapState {
    pub fn clear_shown(&self) {
        *self.shown.borrow_mut() = None;
    }
}

/// Where two polylines cross, nearest `p`.
fn crossing(a: &[P], b: &[P], p: P, tol: f64) -> Option<P> {
    let mut best: Option<(f64, P)> = None;
    for u in a.windows(2) {
        if u[0].x.max(u[1].x) < p.x - tol
            || u[0].x.min(u[1].x) > p.x + tol
            || u[0].y.max(u[1].y) < p.y - tol
            || u[0].y.min(u[1].y) > p.y + tol
        {
            continue;
        }
        for v in b.windows(2) {
            if v[0].x.max(v[1].x) < p.x - tol
                || v[0].x.min(v[1].x) > p.x + tol
                || v[0].y.max(v[1].y) < p.y - tol
                || v[0].y.min(v[1].y) > p.y + tol
            {
                continue;
            }
            let (r, s) = (u[1] - u[0], v[1] - v[0]);
            let den = r.x * s.y - r.y * s.x;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = v[0] - u[0];
            let t = (w.x * s.y - w.y * s.x) / den;
            let k = (w.x * r.y - w.y * r.x) / den;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&k) {
                let q = u[0] + r * t;
                let d = q.dist(p);
                if d <= tol && best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
        }
    }
    best.map(|b| b.1)
}

impl Targets {
    fn vis_key(doc: &crate::document::Document) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        doc.shapes.len().hash(&mut h);
        for s in &doc.shapes {
            s.uid.hash(&mut h);
            s.params.hidden().hash(&mut h);
            s.params.locked().hash(&mut h);
        }
        h.finish()
    }

    fn build(
        doc: &crate::document::Document,
        exclude: Option<usize>,
        key: (u64, Option<usize>, u64),
    ) -> Targets {
        let mut points = vec![(P::default(), Kind::Center)]; // the hoop's center
        let mut segs = Vec::new();
        let mut ends = Vec::new();
        let paths = doc.all_edit_paths();
        for (s, path) in doc.shapes.iter().zip(paths) {
            if Some(s.uid) == exclude || s.params.hidden() {
                continue;
            }
            let b = shape_bounds(s);
            if !b.is_empty() {
                points.push((b.center(), Kind::Center));
            }
            let Some(path) = path else { continue };
            let locked = s.params.locked();
            for (k, sp) in path.iter().enumerate() {
                if !locked && !sp.closed && sp.anchors.len() >= 2 {
                    let last = sp.anchors[sp.anchors.len() - 1].p;
                    ends.push(End {
                        uid: s.uid,
                        s: k,
                        at_start: true,
                        p: sp.anchors[0].p,
                    });
                    ends.push(End {
                        uid: s.uid,
                        s: k,
                        at_start: false,
                        p: last,
                    });
                }
                points.extend(sp.anchors.iter().map(|a| (a.p, Kind::Anchor)));
                segs.extend(
                    sp.segments()
                        .into_iter()
                        .map(|(a, b)| Seg::new(sp.cubic(a, b))),
                );
            }
        }
        // One target per place (an object's anchors are often shared).
        let mut seen = std::collections::HashSet::with_capacity(points.len());
        points.retain(|(p, _)| {
            let key = ((p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64);
            seen.insert(key)
        });
        Targets {
            key,
            points,
            segs,
            ends,
        }
    }

    /// Snap `p`. `from`: the point it leaves (for 45° rays); `constrain`:
    /// Shift, keep to the 45° ray from `from`; `extra`: more anchors (the
    /// path being drawn or edited).
    pub fn snap(
        &self,
        p: P,
        from: Option<P>,
        constrain: bool,
        extra: &[P],
        tol: f64,
    ) -> Option<Snapped> {
        let points = || {
            self.points
                .iter()
                .copied()
                .chain(extra.iter().map(|&q| (q, Kind::Anchor)))
        };
        // Shift: keep the angle, slide along it into line with a target.
        if let (true, Some(at)) = (constrain, from) {
            let q = bezier::constrain_45(at, p);
            return Some(match self.slide(at, q - at, q, tol, extra) {
                Some((hit, target)) => self.lined_up(hit, target, extra),
                None => Snapped {
                    p: q,
                    label: None,
                    lines: vec![],
                },
            });
        }
        // An anchor or a center.
        if let Some((q, k)) = points()
            .filter(|(q, _)| q.dist(p) <= tol)
            .min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)))
        {
            return Some(Snapped {
                p: q,
                label: Some(k.label()),
                lines: vec![],
            });
        }
        // Where two outlines cross (nearest 24 segments within `tol`).
        let mut near: Vec<(&Seg, P, f64)> = self
            .segs
            .iter()
            .filter(|s| s.near(p, tol))
            .filter_map(|s| {
                let (q, d) = s.nearest(p);
                (d <= tol).then_some((s, q, d))
            })
            .collect();
        if near.len() > 24 {
            near.select_nth_unstable_by(23, |a, b| a.2.total_cmp(&b.2));
            near.truncate(24);
        }
        if near.len() >= 2 {
            let lines: Vec<Vec<P>> = near.iter().map(|(s, _, _)| s.polyline()).collect();
            let mut cross: Option<P> = None;
            for i in 0..lines.len() {
                let si = near[i].0;
                for j in i + 1..lines.len() {
                    let sj = near[j].0;
                    if si.hi.x < sj.lo.x
                        || sj.hi.x < si.lo.x
                        || si.hi.y < sj.lo.y
                        || sj.hi.y < si.lo.y
                    {
                        continue;
                    }
                    if let Some(q) = crossing(&lines[i], &lines[j], p, tol)
                        && cross.is_none_or(|c| q.dist(p) < c.dist(p))
                    {
                        cross = Some(q);
                    }
                }
            }
            if let Some(q) = cross {
                return Some(Snapped {
                    p: q,
                    label: Some("intersect"),
                    lines: vec![],
                });
            }
        }
        // On an outline.
        if let Some(&(_, q, _)) = near.iter().min_by(|a, b| a.2.total_cmp(&b.2)) {
            return Some(Snapped {
                p: q,
                label: Some("path"),
                lines: vec![],
            });
        }
        // A 45° ray from the point it leaves, lined up with a target if one
        // crosses it nearby.
        if let Some(at) = from
            && at.dist(p) > tol
        {
            let ray = (0..8)
                .map(|k| {
                    let a = k as f64 * std::f64::consts::FRAC_PI_4;
                    P::new(a.cos(), a.sin())
                })
                .map(|u| (u, at + u * (p - at).dot(u)))
                .filter(|(u, q)| q.dist(p) <= tol && (p - at).dot(*u) > 0.0)
                .min_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)));
            if let Some((u, q)) = ray {
                return Some(match self.slide(at, u, q, tol, extra) {
                    Some((hit, target)) => {
                        let mut s = self.lined_up(hit, target, extra);
                        s.lines.push((at, hit));
                        s
                    }
                    None => {
                        let deg = (-u.y).atan2(u.x).to_degrees().rem_euclid(360.0).round();
                        Snapped {
                            p: q,
                            label: Some(match deg as i32 {
                                0 | 180 => "horizontal",
                                90 | 270 => "vertical",
                                _ => "45°",
                            }),
                            lines: vec![(at, q)],
                        }
                    }
                });
            }
        }
        // In line with targets, across and down.
        let mut out = p;
        let mut lines = vec![];
        let nearest = |v: f64, of: fn(P) -> f64| {
            points()
                .map(|(q, _)| q)
                .filter(|q| (of(*q) - v).abs() <= tol)
                .min_by(|a, b| {
                    (of(*a) - v)
                        .abs()
                        .total_cmp(&(of(*b) - v).abs())
                        .then(a.dist(p).total_cmp(&b.dist(p)))
                })
        };
        if let Some(q) = nearest(p.x, |q| q.x) {
            out.x = q.x;
            lines.push((q, P::new(q.x, p.y)));
        }
        if let Some(q) = nearest(p.y, |q| q.y) {
            out.y = q.y;
            lines.push((q, P::new(p.x, q.y)));
        }
        // The lines end where the point landed.
        for l in &mut lines {
            if l.1.x == p.x {
                l.1.x = out.x;
            }
            if l.1.y == p.y {
                l.1.y = out.y;
            }
        }
        (!lines.is_empty()).then_some(Snapped {
            p: out,
            label: Some("align"),
            lines,
        })
    }

    /// The anchor or center nearest `p`, within `tol` (VectorCraft's
    /// `snap_pick`): where a point picked on the artwork lands, such as the
    /// Rotate tool's reference point. `centers`: more centers (the
    /// selection's own).
    pub fn pick(&self, p: P, centers: &[P], tol: f64) -> Option<Snapped> {
        self.points
            .iter()
            .copied()
            .chain(centers.iter().map(|&q| (q, Kind::Center)))
            .filter(|(q, _)| q.dist(p) <= tol)
            .min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)))
            .map(|(q, k)| Snapped {
                p: q,
                label: Some(k.label()),
                lines: vec![],
            })
    }

    /// Slide `q`, on the line from `at` along `dir` (forward only), to where
    /// it lines up with the nearest target, at most twice `tol` away: where it
    /// lands and the target.
    fn slide(&self, at: P, dir: P, q: P, tol: f64, extra: &[P]) -> Option<(P, P)> {
        if dir.len() < 1e-9 {
            return None;
        }
        let reach = 2.0 * tol;
        let mut best: Option<(f64, P, P)> = None;
        for t in self.points.iter().map(|x| x.0).chain(extra.iter().copied()) {
            for vertical in [true, false] {
                let (d, a, v) = if vertical {
                    (dir.x, at.x, t.x)
                } else {
                    (dir.y, at.y, t.y)
                };
                if d.abs() <= 1e-9 {
                    continue;
                }
                let s = (v - a) / d;
                if s <= 0.0 {
                    continue;
                }
                let hit = if vertical {
                    P::new(v, at.y + dir.y * s)
                } else {
                    P::new(at.x + dir.x * s, v)
                };
                let moved = hit.dist(q);
                if moved <= reach && best.is_none_or(|b| moved < b.0) {
                    best = Some((moved, hit, t));
                }
            }
        }
        best.map(|(_, hit, t)| (hit, t))
    }

    /// The guides of a point slid into line with `target`.
    fn lined_up(&self, q: P, target: P, extra: &[P]) -> Snapped {
        let on = self
            .points
            .iter()
            .copied()
            .chain(extra.iter().map(|&p| (p, Kind::Anchor)))
            .find(|(p, _)| p.dist(q) < 1e-6);
        match on {
            Some((p, k)) => Snapped {
                p,
                label: Some(k.label()),
                lines: vec![],
            },
            None => Snapped {
                p: q,
                label: Some("align"),
                lines: vec![(target, q)],
            },
        }
    }
}

/// How points are caught as they're placed, told by the window: the
/// grid's step when it shows (design units), smart guides on, and whether
/// points go exactly where they're put (a lesson's teacher drawing point
/// by point: a pull to something nearby would put its shape off the
/// picture it's drawn over).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guides {
    pub grid: Option<f64>,
    pub smart: bool,
    /// Smart guides on for the Pen and Curvature tools.
    pub pen_smart: bool,
    /// Grid snapping on for the Pen and Curvature tools.
    pub pen_grid: bool,
    pub exact: bool,
    /// The key that frees a dragged point is held: it goes where the
    /// pointer is, caught by nothing.
    pub free: bool,
}

impl Default for Guides {
    fn default() -> Self {
        Guides {
            grid: None,
            smart: false,
            pen_smart: true,
            pen_grid: true,
            exact: false,
            free: false,
        }
    }
}

/// Project onto nearby ruler guides. Prefer a crossing within reach;
/// when Shift constrains motion, only slide along that line.
pub(crate) fn ruler_snap(
    guides: &[crate::document::Guide], p: P, tol: f64, ray: Option<crate::document::Guide>,
) -> Option<(P, bool)> {
    let mut nearest = None;
    let mut crossing = None;
    let mut close = Vec::new();
    for &g in guides {
        let offset = g.offset(p);
        if offset.abs() > tol { continue; }
        let q = if let Some(ray) = ray {
            let Some(q) = g.cross(ray) else { continue };
            q
        } else {
            for &other in &close {
                if let Some(at) = g.cross(other)
                    && at.dist(p) <= tol
                    && crossing.is_none_or(|b: P| at.dist(p) < b.dist(p))
                {
                    crossing = Some(at);
                }
            }
            // Bound work even in files full of coincident guides.
            if close.len() < 32 { close.push(g); }
            p - g.direction().perp() * offset
        };
        if q.dist(p) <= tol && nearest.is_none_or(|b: P| q.dist(p) < b.dist(p)) {
            nearest = Some(q);
        }
    }
    crossing.map(|q| (q, true)).or_else(|| nearest.map(|q| (q, false)))
}

impl Workspace {
    /// Snap distance in design units (6 screen points).
    pub fn snap_tol(&self) -> f64 {
        6.0 * 10.0 / self.view.scale as f64
    }

    /// Make sure the snap targets are current. `exclude`: the uid of the
    /// object being edited; `keep`: a drag is under way, so keep the targets
    /// it started with (the document changes as it goes).
    pub fn snap_targets(&mut self, ed: &Editor, exclude: Option<usize>, keep: bool) {
        // Guide-only edits do not change the artwork revision.
        self.snap.ruler_guides.clone_from(&ed.doc.settings.guides);
        if keep && self.snap.targets.as_ref().is_some_and(|t| t.key.1 == exclude) {
            return;
        }
        let key = (ed.doc.rev(), exclude, Targets::vis_key(&ed.doc));
        if self.snap.targets.as_ref().is_some_and(|t| t.key == key) {
            return;
        }
        self.snap.targets = Some(Targets::build(&ed.doc, exclude, key));
    }

    /// Snap a design point to the grid, when the grid is on.
    pub fn snap_to_grid(&self, p: P) -> P {
        match self.guides().grid {
            Some(g) if g.is_finite() && g > 0.0 => P::new((p.x / g).round() * g, (p.y / g).round() * g),
            _ => p,
        }
    }

    /// Snap a drawn or dragged point: to the grid when it's showing, else to
    /// smart guides (when on). The guides are drawn by `draw_snap`. Settings
    /// › General › Pen and Curvature can turn each of the two off for those
    /// two tools.
    pub fn snap_point(&self, p: P, from: Option<P>, constrain: bool, extra: &[P]) -> P {
        let guides = self.guides();
        if guides.exact && matches!(self.tool, Tool::Curvature | Tool::Pen) {
            return match (constrain, from) {
                (true, Some(a)) => bezier::constrain_45(a, p),
                _ => p,
            };
        }
        let plain = match (constrain, from) {
            (true, Some(a)) => bezier::constrain_45(a, p),
            _ => p,
        };
        let pen = matches!(self.tool, Tool::Curvature | Tool::Pen);
        let smart = guides.smart && (!pen || guides.pen_smart);
        if smart && !self.view_tools.hide_guides && !self.snap.ruler_guides.is_empty() {
            let ray = from.filter(|_| constrain).map(|a| {
                let v = bezier::constrain_45(a, p) - a;
                crate::document::Guide { origin: a, angle: v.y.atan2(v.x).to_degrees() }
            });
            if let Some((q, crossing)) = ruler_snap(&self.snap.ruler_guides, p, self.snap_tol(), ray) {
                *self.snap.shown.borrow_mut() = Some(Snapped {
                    p: q, label: Some(if crossing { "intersect" } else { "guide" }), lines: Vec::new()
                });
                return q;
            }
        }
        if guides.grid.is_some() && (!pen || guides.pen_grid) {
            let q = self.snap_to_grid(p);
            return match (constrain, from) {
                (true, Some(a)) => bezier::constrain_45(a, q),
                _ => q,
            };
        }
        if !smart {
            return plain;
        }
        let Some(t) = &self.snap.targets else {
            return plain;
        };
        match t.snap(p, from, constrain, extra, self.snap_tol()) {
            Some(s) => {
                let q = s.p;
                *self.snap.shown.borrow_mut() = Some(s);
                q
            }
            None => plain,
        }
    }

    /// Snap a point picked on the artwork (the Rotate tool's reference
    /// point) to the nearest anchor or center, labelled by `draw_snap`: to
    /// the grid when it's showing, and left where it is with smart guides
    /// off. `centers`: more centers to land on (the selection's own).
    pub fn snap_pick(&self, p: P, centers: &[P]) -> P {
        let guides = self.guides();
        if guides.grid.is_some() {
            return self.snap_to_grid(p);
        }
        if !guides.smart {
            return p;
        }
        let Some(t) = &self.snap.targets else {
            return p;
        };
        match t.pick(p, centers, self.snap_tol()) {
            Some(s) => {
                let q = s.p;
                *self.snap.shown.borrow_mut() = Some(s);
                q
            }
            None => p,
        }
    }

    /// Record this frame's snap (guide lines, a mark and the label).
    pub fn draw_snap(&self, rect: Rect, overlay: &mut Overlay) {
        let Some(s) = self.snap.shown.borrow_mut().take() else {
            return;
        };
        let to = |p: P| self.view.to_screen(rect, p);
        let stroke = Stroke::new(1.0, MAGENTA);
        let cross = |o: &mut Overlay, q: Pos2| {
            o.line_segment([q - Vec2::new(3.0, 3.0), q + Vec2::new(3.0, 3.0)], stroke);
            o.line_segment([q + Vec2::new(-3.0, 3.0), q + Vec2::new(3.0, -3.0)], stroke);
        };
        for (a, b) in &s.lines {
            overlay.line_segment([to(*a), to(*b)], stroke);
            cross(overlay, to(*a));
        }
        let q = to(s.p);
        cross(overlay, q);
        if let Some(label) = s.label {
            // Above and right of the point: tooltips open below it.
            overlay.marks.push(Mark::Label {
                at: q + Vec2::new(8.0, -8.0),
                anchor: Align2::LEFT_BOTTOM,
                text: shown(label).to_string(),
                size: 11.0,
                color: Color32::WHITE,
                fill: MAGENTA,
                pad: Vec2::new(8.0, 4.0),
                radius: 3.0,
                keep_in: None,
            });
        }
    }
}

/// A snap's label in the window's language. Snaps keep the English one:
/// tests and callers tell them apart by it.
fn shown(label: &str) -> &str {
    use crate::i18n::tr;
    match label {
        "anchor" => tr("anchor"),
        "center" => tr("center"),
        "intersect" => tr("intersect"),
        "path" => tr("path"),
        "align" => tr("align"),
        "horizontal" => tr("horizontal"),
        "vertical" => tr("vertical"),
        "guide" => tr("guide"),
        other => other,
    }
}

/// The anchors of a path, except the ones listed (extra snap targets).
pub fn anchors_except(path: &BezPath, skip: &[bezier::AnchorRef]) -> Vec<P> {
    let skipped: std::collections::HashSet<bezier::AnchorRef> = skip.iter().copied().collect();
    path.iter()
        .enumerate()
        .flat_map(|(s, sp)| {
            let skipped = &skipped;
            sp.anchors
                .iter()
                .enumerate()
                .filter(move |(k, _)| !skipped.contains(&(s, *k)))
                .map(|(_, a)| a.p)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
<rect id="a" x="10" y="10" width="30" height="30" fill="#f00"/>
<rect id="b" x="25" y="25" width="30" height="30" fill="#00f"/>
</svg>"##;

    fn targets() -> (Document, Targets) {
        let doc = Document::from_svg(ART, "t", None).unwrap();
        let t = Targets::build(&doc, None, (0, None, 0));
        assert!(t.ends.is_empty(), "rectangles are closed");
        (doc, t)
    }

    #[test]
    fn points_snap_to_anchors_crossings_paths_and_lines() {
        let (doc, t) = targets();
        let tol = 5.0;
        let paths = doc.all_edit_paths();
        let a = paths[0].as_ref().unwrap()[0].anchors[0].p;
        // Near a corner: the anchor.
        let s = t
            .snap(a + P::new(2.0, -1.5), None, false, &[], tol)
            .unwrap();
        assert_eq!((s.p, s.label), (a, Some("anchor")));
        // Where the two squares' outlines cross (a's right edge, b's top).
        let b0 = paths[1].as_ref().unwrap()[0].anchors[0].p;
        let a_right = paths[0].as_ref().unwrap()[0]
            .anchors
            .iter()
            .map(|x| x.p.x)
            .fold(f64::MIN, f64::max);
        let x = P::new(a_right, b0.y);
        let s = t.snap(x + P::new(2.0, 2.0), None, false, &[], tol).unwrap();
        assert_eq!(s.label, Some("intersect"));
        assert!(s.p.dist(x) < 0.5, "{:?} vs {x:?}", s.p);
        // On an edge, away from corners: the path.
        let mid = P::new(a.x + 120.0, a.y + 2.0);
        let s = t.snap(mid, None, false, &[], tol).unwrap();
        assert_eq!(s.label, Some("path"));
        assert!((s.p.y - a.y).abs() < 1e-6);
        // Far from everything but in line with a corner: align.
        let far = P::new(a.x + 3.0, a.y + 900.0);
        let s = t.snap(far, None, false, &[], tol).unwrap();
        assert_eq!(s.label, Some("align"));
        assert_eq!(s.p.x, a.x);
    }

    #[test]
    fn a_picked_point_lands_on_an_anchor_or_a_center_and_nothing_else() {
        let (doc, t) = targets();
        let tol = 5.0;
        let paths = doc.all_edit_paths();
        let a = paths[0].as_ref().unwrap()[0].anchors[0].p;
        let s = t.pick(a + P::new(2.0, -1.5), &[], tol).unwrap();
        assert_eq!((s.p, s.label), (a, Some("anchor")));
        let c = shape_bounds(&doc.shapes[0]).center();
        let s = t.pick(c + P::new(-3.0, 1.0), &[], tol).unwrap();
        assert_eq!((s.p, s.label), (c, Some("center")));
        // On an edge away from the corners, or in line with one: not a
        // place a picked point snaps to (a drawn one would).
        assert_eq!(t.pick(P::new(a.x + 120.0, a.y + 2.0), &[], tol), None);
        assert_eq!(t.pick(P::new(a.x + 3.0, a.y + 900.0), &[], tol), None);
        // A center handed in (the selection's own).
        let mine = P::new(-700.0, 300.0);
        let s = t.pick(mine + P::new(1.0, 1.0), &[mine], tol).unwrap();
        assert_eq!((s.p, s.label), (mine, Some("center")));
    }

    #[test]
    fn a_ray_from_the_last_point_and_shift_slides_into_line() {
        let (_, t) = targets();
        let tol = 5.0;
        let from = P::new(-900.0, 600.0);
        // Nearly level from `from`: lands on the horizontal.
        let s = t
            .snap(P::new(-700.0, 603.0), Some(from), false, &[], tol)
            .unwrap();
        assert_eq!(s.label, Some("horizontal"));
        assert_eq!(s.p.y, 600.0);
        // Shift along 45°, near where a target's x crosses it: slides there.
        let extra = [P::new(-500.0, 0.0)];
        let s = t
            .snap(P::new(-505.0, 200.0), Some(from), true, &extra, tol)
            .unwrap();
        assert_eq!(s.label, Some("align"));
        assert!(
            (s.p.x + 500.0).abs() < 1e-9 && (s.p.y - 200.0).abs() < 1e-9,
            "{:?}",
            s.p
        );
    }
}

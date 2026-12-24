//! The objects as the editor sees them: which can be picked, which shape
//! an outline goes with, what's under a point, what the selection's
//! settings apply to, and which stitch types an object can take.

use super::Editor;
use crate::params::{Kind, Params};
use crate::svg::{Geometry, Shape};
use super::Connection;
use super::selection::SelectionId;
use crate::i18n::tr;
use crate::trn;

/// Every stitch type, in the order the Stitch panel shows them.
pub const ALL_KINDS: [Kind; 13] = [
    Kind::Fill,
    Kind::Satin,
    Kind::Run,
    Kind::Contour,
    Kind::Blanket,
    Kind::Applique,
    Kind::Meander,
    Kind::Cross,
    Kind::Tartan,
    Kind::Motif,
    Kind::Couching,
    Kind::Manual,
    Kind::Skip,
];

/// The stitch type `k` is offered as, wherever they're listed: on a filled
/// shape, Ripple is Contour (see [`Params::ripple_as_contour`]).
pub fn offered_as(k: Kind) -> Kind {
    if k == Kind::Ripple { Kind::Contour } else { k }
}

/// The stitch type `s` is shown as: rows between two lines are Ripple, and
/// a filled shape's are Contour.
pub fn shown_kind(s: &Shape) -> Kind {
    let k = s.params.stitch_style();
    if matches!(s.geometry, Geometry::Stroke { .. }) { k } else { offered_as(k) }
}

/// Whether `s` can be sewn as `k` (offered by that name or not).
pub fn takes_kind(s: &Shape, k: Kind) -> bool {
    if k == Kind::Ripple && let Geometry::Stroke { lines, .. } = &s.geometry {
        return lines.len() >= 2 && lines.iter().take(2).all(|(l,c)| !c && l.len() >= 2);
    }
    allowed_kinds(s).contains(&offered_as(k))
}

/// The stitch types offered for `s`.
pub fn allowed_kinds(s: &Shape) -> Vec<Kind> {
    match s.geometry {
        // (A photo's frame can be sewn as its photo: it has the picture.)
        Geometry::Fill { .. } if s.photo.is_some() => {
            ALL_KINDS.into_iter().chain([Kind::Photo]).collect()
        }
        Geometry::Fill { .. } => ALL_KINDS.to_vec(),
        Geometry::Stroke { .. } => {
            let mut kinds = vec![
                Kind::Satin, Kind::Run, Kind::Blanket, Kind::Couching, Kind::Manual, Kind::Skip,
            ];
            if takes_kind(s, Kind::Ripple) {
                kinds.insert(2, Kind::Ripple);
            }
            kinds
        }
    }
}

/// The stitch types a line (a stroke) can have once it's filled (see
/// `Document::fill_lines`), beyond those it has as a line: a drawn path
/// can always be filled, closed or not. None for anything else.
pub fn kinds_once_filled(s: &Shape) -> Vec<Kind> {
    if !matches!(s.geometry, Geometry::Stroke { .. }) {
        return Vec::new();
    }
    let now = allowed_kinds(s);
    ALL_KINDS.into_iter().chain([Kind::Ripple]).filter(|k| !now.contains(k)).collect()
}

/// `src`'s stitch type and settings onto `shape` (the type only if a shape
/// like it can be sewn that way). It keeps its own thread, its place in
/// the sewing order, where it starts and ends, its trim and stop, and
/// whether it's locked or hidden (which say nothing of how it's sewn).
pub fn give_settings(shape: &mut Shape, src: &Params) {
    let own = shape.params.clone();
    let kind = src
        .kind
        .filter(|&k| takes_kind(shape, k))
        .or(own.kind);
    let given = Params {
        kind,
        thread: own.thread,
        order: own.order,
        rails: own.rails,
        start: own.start,
        end: own.end,
        via: own.via,
        trim: own.trim,
        trim_before: own.trim_before,
        stop: own.stop,
        join: own.join,
        keep: own.keep,
        step: own.step,
        agent_set: own.agent_set,
        // (Its own text's letters: another's are of other glyphs.)
        letters: own.letters,
        lock: own.lock,
        hide: own.hide,
        // (Drawn across this shape, where it is: another's wouldn't fit.)
        guide: own.guide,
        middle: own.middle,
        join_at: own.join_at,
        ..src.clone()
    };
    // (Copied from a ripple between lines, say.)
    let filled = matches!(shape.geometry, Geometry::Fill { .. });
    shape.params = if filled { given.ripple_as_contour() } else { given };
}

/// The box round an object's points.
pub fn shape_bounds(s: &Shape) -> crate::geom::Bounds {
    let mut b = crate::geom::Bounds::empty();
    match &s.geometry {
        Geometry::Fill { rings, .. } => rings.iter().flatten().for_each(|&p| b.add(p)),
        Geometry::Stroke { lines, .. } => lines.iter().flat_map(|(l, _)| l).for_each(|&p| b.add(p)),
    }
    b
}

impl Editor {
    /// The objects with these uids, as indices (those still there).
    pub fn uid_indices(&self, uids: &[usize]) -> Vec<usize> {
        let wanted: std::collections::HashSet<usize> = uids.iter().copied().collect();
        (0..self.doc.shapes.len()).filter(|&i| wanted.contains(&self.doc.shapes[i].uid)).collect()
    }

    /// The document's reference images where they're placed (read once
    /// for each revision).
    pub fn image_placements(&self) -> std::sync::Arc<[crate::document::references::ImagePlacement]> {
        let mut memo = self.placements.borrow_mut();
        if memo.as_ref().is_none_or(|(rev, _)| *rev != self.doc.rev()) {
            let list: std::sync::Arc<[crate::document::references::ImagePlacement]> = self.doc.images().unwrap_or_default().into();
            *memo = Some((self.doc.rev(), list));
        }
        memo.as_ref().unwrap().1.clone()
    }

    /// Thread for new shapes and drawings: the selection's, else the
    /// thread to draw with (`draw_thread`), else dark grey.
    pub fn new_shape_color(&self) -> [u8; 3] {
        self.sel_index()
            .map(|i| self.doc.shapes[i].color)
            .or(self.draw_thread)
            .unwrap_or([40, 40, 40])
    }

    /// Whether object `i` can be picked on the canvas: not locked or hidden.
    pub fn free(&self, i: usize) -> bool {
        self.doc
            .shapes
            .get(i)
            .is_some_and(|s| !s.params.locked() && !s.params.hidden())
    }

    /// The shape that object `i` is the outline of, or `i` itself: for
    /// anything else, and for an outline whose shape can't be picked
    /// (locked or hidden), which is then all there is to pick.
    pub fn shape_of(&self, i: usize) -> usize {
        let Some(s) = self.doc.shapes.get(i).filter(|s| s.outline) else {
            return i;
        };
        self.doc
            .shapes
            .iter()
            .position(|f| f.id == s.id && f.part == crate::svg::Part::Fill)
            .filter(|&f| self.free(f) && self.in_scope(f) == self.in_scope(i))
            .unwrap_or(i)
    }

    /// The object a click at `p` picks: the topmost under it within `tol`
    /// (design units), inside the entered group first. (Not a locked or
    /// hidden one: the pointer goes through those to what's under them.)
    ///
    /// A shape's outline is part of the shape: over it, the object is the
    /// shape (whose task bar has the outline's row), so there's one way to
    /// pick the two on the canvas. The outline by itself is picked from
    /// its row in Layers.
    pub fn pick(&self, p: crate::geom::P, tol: f64) -> Option<usize> {
        use super::hit::hit_test_on;
        let fabric = self.doc.settings.fabric();
        if self.scope().is_some() {
            if let Some(i) = hit_test_on(&self.doc.shapes, p, tol, &fabric, |i| self.in_scope(i) && self.free(i)) {
                return Some(self.shape_of(i));
            }
            return hit_test_on(&self.doc.shapes, p, tol, &fabric, |i| !self.in_scope(i) && self.free(i))
                .map(|i| self.shape_of(i));
        }
        hit_test_on(&self.doc.shapes, p, tol, &fabric, |i| self.free(i)).map(|i| self.shape_of(i))
    }

    /// Whether object `i` is a shape that can have an outline: a filled
    /// shape, not a line (one already) and not text.
    pub fn takes_outline(&self, i: usize) -> bool {
        use crate::svg::Part;
        self.doc.shapes.get(i).is_some_and(|s| {
            s.part == Part::Fill && !s.id.is_empty() && matches!(s.geometry, Geometry::Fill { .. })
        }) && self.doc.lettering(i).is_none()
    }

    /// Shape `i`'s outline (its index among the objects), if it has one:
    /// sewn, or switched off for now (hidden, keeping its settings).
    pub fn outline_index(&self, i: usize) -> Option<usize> {
        if !self.takes_outline(i) {
            return None;
        }
        let id = &self.doc.shapes[i].id;
        self.doc.shapes.iter().position(|o| {
            o.id == *id && o.part == crate::svg::Part::Stroke && o.params.kind != Some(Kind::Skip)
        })
    }

    /// The selection as what its settings are for: every selected object
    /// but an outline whose own shape is selected too (clicked as one
    /// group, or caught in one selection box). Such an outline goes where
    /// its shape goes, but the stitch type and thread shown and set are the
    /// shape's; the outline's are its own, in the task bar's second row.
    pub fn subjects(&self) -> Vec<usize> {
        let sel = self.sel_indices();
        if sel.len() < 2 {
            return sel;
        }
        // (One pass, whatever is selected: a Select All is hundreds.)
        let shapes = &self.doc.shapes;
        let filled: std::collections::HashSet<&str> = sel
            .iter()
            .filter(|&&i| self.takes_outline(i))
            .map(|&i| shapes[i].id.as_str())
            .collect();
        sel.iter()
            .copied()
            .filter(|&i| {
                !(shapes[i].part == crate::svg::Part::Stroke && filled.contains(shapes[i].id.as_str()))
            })
            .collect()
    }
}

impl Editor {
    pub fn selection_label(&self, n: usize) -> String {
        match (n, self.sel_index()) {
            (1, Some(i)) => self
                .names
                .get(i)
                .cloned()
                .unwrap_or_else(|| tr("object").into()),
            _ => trn!("{n} object", "{n} objects", n = n),
        }
    }

    pub fn selected_images(&self) -> Vec<String> {
        if self.images.is_empty() {
            return Vec::new();
        }
        self.image_placements()
            .iter()
            .filter(|i| !i.hidden && !i.locked && self.images.contains(&i.id))
            .map(|i| i.id.clone())
            .collect()
    }

    pub fn selection_ids(&self) -> Vec<SelectionId> {
        let mut ids: Vec<_> = self
            .sel_indices()
            .into_iter()
            .map(|i| SelectionId::Shape(self.doc.shapes[i].uid))
            .collect();
        ids.extend(
            self.image_placements()
                .iter()
                .filter(|i| !i.hidden && !i.locked && self.images.contains(&i.id))
                .map(|i| SelectionId::Image(i.id.clone())),
        );
        ids
    }

    pub fn set_selection_ids(&mut self, ids: &[SelectionId]) {
        let uids: Vec<_> = ids
            .iter()
            .filter_map(|id| match id {
                SelectionId::Shape(uid) => Some(*uid),
                SelectionId::Image(_) => None,
            })
            .collect();
        self.restore_selection(&uids);
        self.images = ids
            .iter()
            .filter_map(|id| match id {
                SelectionId::Image(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
    }

    /// Move the planned stitches of the blocks made only of `indices` by
    /// `m`, as a stand-in until they're planned again (a drop while the
    /// worker is still planning: the stitches stay with their objects).
    pub fn shift_planned(&mut self, indices: &[usize], m: crate::geom::Affine) {
        let mut in_indices = vec![false; self.doc.shapes.len()];
        for &i in indices {
            if let Some(slot) = in_indices.get_mut(i) {
                *slot = true;
            }
        }
        let mut any = false;
        // A slow drop keeps the displayed fills until the new plan arrives.
        let preview = self.drag_preview.as_mut().map(|p| &mut p.plan);
        for plan in std::iter::once(&mut self.design).chain(preview) {
            for (blk, owners) in plan.blocks.iter_mut().zip(&plan.block_shapes) {
                if owners.is_empty()
                    || !owners.iter().all(|&i| in_indices.get(i).copied().unwrap_or(false))
                {
                    continue;
                }
                for p in blk.runs.iter_mut().flat_map(|r| &mut r.pts) {
                    *p = crate::geom::affine_apply(m, *p);
                }
                any = true;
            }
        }
        if any {
            self.replans += 1;
        }
    }

    /// The other selected objects with object `i`'s stitch type: what's
    /// changed of how `i` is stitched is changed for them too. (Not those of
    /// another type: the same setting means something else there. A fill's
    /// spacing is between its rows, a blanket stitch's between its prongs.)
    pub fn sewn_alike(&self, i: usize) -> Vec<usize> {
        let kind = |j: usize| self.doc.shapes[j].params.kind.unwrap_or(Kind::Fill);
        self.subjects()
            .into_iter()
            .filter(|&j| j != i && kind(j) == kind(i))
            .collect()
    }

    /// The thread's connections from one object to another, each with the
    /// object it leads to: the routes kept with objects (as sewn), and
    /// the ones the planner made by itself.
    pub fn connections(&self) -> std::sync::Arc<[Connection]> {
        let key = (self.replans, self.doc.rev(), self.doc.shapes.len());
        if let Some((k, ways)) = self.connections_memo.borrow().as_ref()
            && *k == key
        {
            return std::sync::Arc::clone(ways);
        }
        use crate::design::TravelHow;
        let d = &self.design;
        // What's sewn just before each object a route leads to begins.
        let mut before: std::collections::HashMap<usize, Option<usize>> =
            std::collections::HashMap::new();
        if !d.routes.is_empty() {
            for block in &d.stitch_shapes {
                let mut last = None;
                for &(_, i) in block.iter().flatten() {
                    if last != Some(i) {
                        before.entry(i).or_insert(last);
                        last = Some(i);
                    }
                }
            }
        }
        let uid_of = |i: usize| self.doc.shapes.get(i).map(|s| s.uid);
        let mut seen = std::collections::HashSet::with_capacity(d.routes.len() + d.travels.len());
        let mut out: Vec<Connection> = d
            .routes
            .iter()
            .filter_map(|(si, way)| {
                let s = self.doc.shapes.get(*si)?;
                // (A plan a step behind the document is left for next frame.)
                let via = s.params.via.as_ref()?;
                (via.len() + 2 == way.len()).then(|| {
                    seen.insert(s.uid);
                    // (As it's sewn: round the curves of one that has them.)
                    let curved = via
                        .iter()
                        .any(|q| q.h_in != (0.0, 0.0) || q.h_out != (0.0, 0.0))
                        .then(|| crate::design::route_path(way[0], via, way[way.len() - 1]))
                        .and_then(|path| crate::svg::flatten_bez(&vec![path]).into_iter().next())
                        .map(|(line, _)| line);
                    Connection {
                        uid: s.uid,
                        from: before.get(si).copied().flatten().and_then(uid_of),
                        way: curved.unwrap_or_else(|| way.clone()),
                        kept: true,
                        open: true,
                    }
                })
            })
            .collect();
        for t in &d.travels {
            if t.how == TravelHow::Routed {
                continue;
            }
            let Some(pts) = d
                .blocks
                .get(t.block)
                .and_then(|b| b.runs.get(t.run))
                .map(|r| &r.pts)
            else {
                continue;
            };
            let (from, to) = (t.from, t.to.min(pts.len().saturating_sub(1)));
            if to <= from {
                continue;
            }
            // Between two objects: the stitch it leaves isn't the same
            // object's as the one it comes to.
            let whose = |k: usize| {
                d.stitch_shapes
                    .get(t.block)
                    .and_then(|b| b.get(t.run))
                    .and_then(|spans| spans.iter().rev().find(|s| s.0 <= k))
                    .map(|s| s.1)
            };
            let leaves = whose(from);
            if leaves == Some(t.shape) {
                continue;
            }
            let Some(shape) = self.doc.shapes.get(t.shape) else {
                continue;
            };
            if shape.params.via.is_some() || !seen.insert(shape.uid) {
                continue;
            }
            out.push(Connection {
                uid: shape.uid,
                from: leaves.and_then(uid_of),
                way: pts[from..=to].to_vec(),
                kept: false,
                open: matches!(t.how, TravelHow::Open | TravelHow::Blend),
            });
        }
        let ways: std::sync::Arc<[Connection]> = out.into();
        *self.connections_memo.borrow_mut() = Some((key, std::sync::Arc::clone(&ways)));
        ways
    }
}

impl Editor {
    /// The topmost text whose box (gaps between the letters included)
    /// `p` is in: text is picked as a whole, not letter by letter.
    pub fn text_at(&self, p: crate::geom::P, tol: f64) -> Option<usize> {
        (0..self.doc.shapes.len())
            .rev()
            .find(|&i| self.free(i) && self.doc.lettering(i).is_some() && self.text_box_hit(i, p, tol))
    }

    /// Is `p` on text object `i`: within its box (with a little margin),
    /// gaps between the letters included.
    pub fn text_box_hit(&self, i: usize, p: crate::geom::P, tol: f64) -> bool {
        let b = shape_bounds(&self.doc.shapes[i]);
        if b.is_empty() {
            return false;
        }
        let within = |b: &crate::geom::Bounds, m: f64| {
            p.x >= b.min.x - m && p.x <= b.max.x + m && p.y >= b.min.y - m && p.y <= b.max.y + m
        };
        let m = tol.max(10.0);
        if within(&b, m) {
            return true;
        }
        // The space a font leaves either side of a letter is the text's too:
        // in big letters, more than that. (Never as much as the text's height
        // and width: the letters aren't looked at for a point further off.)
        if !within(&b, m + (b.max.x - b.min.x).max(b.max.y - b.min.y)) {
            return false;
        }
        let mut all = b;
        for g in self.doc.glyph_boxes(i) {
            all.add(g.left_mid());
            all.add(g.right_mid());
        }
        within(&all, m)
    }
}

/// Whether any of a shape is inside the box from `lo` to `hi`: a stretch of
/// its outline, or (the box being inside a filled shape) its fill.
pub fn touches_box(s: &Shape, lo: crate::geom::P, hi: crate::geom::P) -> bool {
    let reach = match &s.geometry {
        Geometry::Stroke { .. } => crate::design::line_reach(s),
        Geometry::Fill { .. } => 0.0,
    };
    let b = shape_bounds(s);
    if b.is_empty()
        || b.max.x + reach < lo.x
        || b.min.x - reach > hi.x
        || b.max.y + reach < lo.y
        || b.min.y - reach > hi.y
    {
        return false;
    }
    let side = |a: crate::geom::P, b: crate::geom::P, c: crate::geom::P| {
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    };
    let segs_touch = |a: crate::geom::P, b: crate::geom::P, c: crate::geom::P, d: crate::geom::P| {
        if a.x.max(b.x) < c.x.min(d.x)
            || c.x.max(d.x) < a.x.min(b.x)
            || a.y.max(b.y) < c.y.min(d.y)
            || c.y.max(d.y) < a.y.min(b.y)
        {
            return false;
        }
        let s1 = side(a, b, c);
        let s2 = side(a, b, d);
        let s3 = side(c, d, a);
        let s4 = side(c, d, b);
        s1 * s2 <= 0.0 && s3 * s4 <= 0.0
    };
    let within = |q: crate::geom::P, by: f64| {
        q.x >= lo.x - by && q.x <= hi.x + by && q.y >= lo.y - by && q.y <= hi.y + by
    };
    // (A line as wide as `by` reaches that much further.)
    let crosses = |a: crate::geom::P, b: crate::geom::P, by: f64| {
        if within(a, by) || within(b, by) {
            return true;
        }
        let elo = crate::geom::P::new(lo.x - by, lo.y - by);
        let ehi = crate::geom::P::new(hi.x + by, hi.y + by);
        let corners = [
            elo,
            crate::geom::P::new(ehi.x, elo.y),
            ehi,
            crate::geom::P::new(elo.x, ehi.y),
        ];
        (0..4).any(|k| segs_touch(a, b, corners[k], corners[(k + 1) % 4]))
    };
    match &s.geometry {
        Geometry::Fill { rings, rule } => {
            rings
                .iter()
                .any(|r| (0..r.len()).any(|k| crosses(r[k], r[(k + 1) % r.len()], 0.0)))
                || crate::geom::point_inside(rings, *rule, lo)
        }
        Geometry::Stroke { .. } if crate::design::ripple_path(s, &crate::params::FABRICS[0])
            .is_some_and(|path| path.windows(2).any(|w| crosses(w[0], w[1], reach))) => true,
        Geometry::Stroke { lines, .. } => lines.iter().any(|(l, closed)| {
            if l.len() == 1 {
                within(l[0], reach)
            } else {
                l.windows(2).any(|w| crosses(w[0], w[1], reach))
                    || (*closed && l.len() >= 2 && crosses(*l.last().unwrap(), l[0], reach))
            }
        }),
    }
}

/// A fill's angle as rows have it: rows have no direction, so 30° and
/// 210° are the same fill (in -90..=90).
pub fn normalize_angle(deg: f64) -> f64 {
    // Rows have no direction: 30° and 210° are the same fill.
    // (Not by stepping there: an agent's 1e300 would never arrive.)
    let d = deg.rem_euclid(180.0);
    if d > 90.0 { d - 180.0 } else { d }
}

/// A stitch type's name, in English: it's also what agents are told (MCP
/// results), so it's translated where it's shown (`kind_label`).
pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Fill => "Fill",
        Kind::Satin => "Satin",
        Kind::Run => "Run",
        Kind::Skip => "Off",
        Kind::Contour => "Contour",
        Kind::Blanket => "Blanket",
        Kind::Couching => "Couching",
        Kind::Applique => "Appliqué",
        Kind::Manual => "Manual",
        Kind::Meander => "Meander",
        Kind::Ripple => "Ripple",
        Kind::Cross => "Cross-stitch",
        Kind::Tartan => "Tartan",
        Kind::Motif => "Pattern Fill",
        Kind::Photo => "Photo",
    }
}

/// Average satin column width (mm) for a shape, for the automatic underlay choice.
/// (The usual one where its stitches are given: it has no columns to measure.)
pub fn mean_satin_width(s: &Shape) -> f64 {
    if s.is_stitched_area() {
        return crate::design::default_satin_width(s);
    }
    let ws: Vec<f64> = crate::design::satin_rails(s)
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .flat_map(|r| {
            crate::stitch::satin::pairs(r, 10.0)
                .into_iter()
                .map(|(a, b)| a.dist(b))
        })
        .collect();
    if ws.is_empty() {
        0.0
    } else {
        ws.iter().sum::<f64>() / ws.len() as f64 / 10.0
    }
}

/// What a design costs to sew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    pub threads: usize,
    /// Times the thread is changed (one fewer than its color blocks).
    pub changes: usize,
    pub stitches: usize,
    pub trims: usize,
    pub minutes: usize,
}

impl Figures {
    pub fn of(d: &crate::design::Design) -> Figures {
        let mut threads: Vec<[u8; 3]> = d.blocks.iter().map(|b| b.color).collect();
        threads.sort_unstable();
        threads.dedup();
        let stitches = d.stitch_count();
        Figures {
            threads: threads.len(),
            changes: d.blocks.len().saturating_sub(1),
            stitches,
            trims: d.trim_count(),
            minutes: (stitches as f64 / super::machines::SPM).ceil() as usize,
        }
    }
}

/// Where a paste goes beside objects `sel` of `doc`, selected or
/// not (an agent's copies go beside what they're copies of).
pub fn paste_beside_of(
    doc: &crate::document::Document,
    sel: &[usize],
    front: bool,
    frags: &[crate::document::Fragment],
) -> (Option<usize>, Option<String>) {
    let shapes = &doc.shapes;
    let uid = |i: usize| shapes.get(i).map(|s| s.uid);
    let anchor = if front { sel.iter().max() } else { sel.iter().min() };
    let Some(&anchor) = anchor.filter(|&&i| i < shapes.len()) else {
        return (if front { None } else { uid(0) }, None);
    };
    let whole = |g: &String| {
        (0..shapes.len())
            .filter(|&i| shapes[i].groups.contains(g))
            .all(|i| sel.contains(&i))
    };
    // (A group selected whole has every group inside it selected
    // whole: the ones that aren't come first.)
    let open: Vec<&String> = shapes[anchor].groups.iter().take_while(|g| !whole(g)).collect();
    let (mut first, mut last) = (anchor, anchor);
    let mut group = open.last().map(|g| g.to_string());
    if let Some(outer) = open.first().filter(|_| !frags.iter().all(crate::document::Fragment::alone)) {
        let members = || (0..shapes.len()).filter(|&i| shapes[i].groups.contains(outer));
        first = members().min().unwrap_or(anchor);
        last = members().max().unwrap_or(anchor);
        group = None;
    }
    (if front { uid(last + 1) } else { uid(first) }, group)
}

/// The objects with `uids` moved to just before the one with uid
/// `before` (none: to the end) in `d`'s sewing order, keeping their own
/// order among themselves.
pub fn reorder(d: &mut crate::document::Document, uids: &[usize], before: Option<usize>) {
    let wanted: std::collections::HashSet<usize> = uids.iter().copied().collect();
    let (moving, stays): (Vec<_>, Vec<_>) = std::mem::take(&mut d.shapes)
        .into_iter()
        .partition(|s| wanted.contains(&s.uid));
    let at = before
        .and_then(|u| stays.iter().position(|s| s.uid == u))
        .unwrap_or(stays.len());
    let mut stays = stays;
    let rest = stays.split_off(at);
    d.shapes = stays.into_iter().chain(moving).chain(rest).collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::P;
    use crate::params::{Kind, Params};
    use crate::svg::{Geometry, Part, Shape};

    fn stroke_shape(pts: Vec<P>, closed: bool, width: f64, kind: Kind) -> Shape {
        Shape {
            uid: 1,
            id: "s".into(),
            part: Part::Stroke,
            label: "s".into(),
            groups: Vec::new(),
            color: [0, 0, 0],
            paint: [0, 0, 0],
            params: Params { kind: Some(kind), width: Some(width / 10.0), ..Params::default() },
            geometry: Geometry::Stroke { lines: vec![(pts, closed)], width },
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
            stitches: None,
        }
    }

    #[test]
    fn touches_box_handles_collinear_and_thick_strokes() {
        // Horizontal line collinear with the top edge of the box (y = 10), overlapping x in [20, 30].
        let collinear = stroke_shape(vec![P::new(0.0, 10.0), P::new(50.0, 10.0)], false, 1.0, Kind::Run);
        assert!(touches_box(&collinear, P::new(20.0, 10.0), P::new(30.0, 20.0)));
        // Thick 10mm satin column centered at y = 0 reaches y = +50 (design units), touching a box at y in [40, 60].
        let thick = stroke_shape(vec![P::new(0.0, 0.0), P::new(100.0, 0.0)], false, 100.0, Kind::Satin);
        assert!(touches_box(&thick, P::new(20.0, 40.0), P::new(40.0, 60.0)));
        assert!(!touches_box(&thick, P::new(20.0, 80.0), P::new(40.0, 100.0)));
    }
}

/// How an object is sewn, as Copy Style takes it: its stitch settings and
/// thread.
#[derive(Clone, Debug)]
pub struct Style {
    pub params: Params,
    pub color: [u8; 3],
}

impl Editor {
    /// Copy Style: how object `i` is sewn.
    pub fn style_of(&self, i: usize) -> Option<Style> {
        let s = self.doc.shapes.get(i)?;
        Some(Style { params: s.params.clone(), color: s.color })
    }

    /// Paste Style: sew objects `indices` (those free to change) as
    /// `style` says, as one undo step. How it's sewn is what carries over
    /// (angle, density, stitch length, underlay, pull, width, thread);
    /// what belongs to each object's own shape stays (where it starts and
    /// ends, its rails, its place in the order), and so does its kind: a
    /// fill's settings on a satin line don't make it a fill. How many
    /// objects took it.
    pub fn paste_style(&mut self, indices: &[usize], style: &Style) -> anyhow::Result<usize> {
        let which: Vec<usize> = indices.iter().copied().filter(|&i| self.free(i)).collect();
        if which.is_empty() {
            return Ok(0);
        }
        let from = &style.params;
        self.edit(|doc| {
            for &i in &which {
                let sh = &mut doc.shapes[i];
                let p = &mut sh.params;
                p.angle = from.angle;
                p.spacing = from.spacing;
                p.len = from.len;
                p.underlay = from.underlay;
                p.satin_underlay = from.satin_underlay;
                p.fill_underlay = from.fill_underlay;
                if p.kind.unwrap_or(Kind::Fill) == Kind::Fill && from.kind.unwrap_or(Kind::Fill) == Kind::Fill {
                    p.stagger = from.stagger;
                    p.randomness = from.randomness;
                    p.feather = from.feather;
                    p.feather_side = from.feather_side;
                    p.feather_position = from.feather_position;
                    if from.gradient().is_some() {
                        p.stops = from.stops.clone();
                        p.fade = from.fade;
                    } else if p.gradient().is_some() {
                        p.clear_gradient(!sh.groups.is_empty());
                    }
                }
                if p.kind == Some(Kind::Satin) && from.kind == Some(Kind::Satin) {
                    p.satin_corner = from.satin_corner;
                    p.edge_a = from.edge_a;
                    p.edge_b = from.edge_b;
                    p.satin_brush = from.satin_brush;
                    p.satin_brush_turn = from.satin_brush_turn;
                }
                p.pull = from.pull;
                p.underlay_inset = from.underlay_inset;
                p.underlay_spacing = from.underlay_spacing;
                p.underlay_len = from.underlay_len;
                p.underlay_angle = from.underlay_angle;
                p.repeats = from.repeats;
                p.width = from.width;
                p.short_stitches = from.short_stitches;
                p.split = from.split;
                p.split_random = from.split_random;
                if p.kind == Some(Kind::Ripple) {
                    p.ripple_lines = from.ripple_lines;
                    p.ripple_reverse = from.ripple_reverse;
                }
                p.lean = from.lean;
                p.even = from.even;
                p.style = from.style.clone();
                p.thread = from.thread;
                sh.color = style.color;
            }
            Ok(())
        })?;
        Ok(which.len())
    }
}

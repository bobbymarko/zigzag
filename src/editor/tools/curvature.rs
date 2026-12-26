//! What the curvature tool keeps between frames (moved from the studio's
//! `curvature.rs`).

use crate::bezier::{AnchorRef, BezPath};
use crate::geom::P;
use epaint::emath::Pos2;
use crate::editor::Editor;
use crate::editor::cursor::Glyph;
use crate::editor::overlay::Overlay;
use crate::editor::workspace::Workspace;
use crate::i18n::tr;
use epaint::{Color32, Shape, Stroke, StrokeKind};
use epaint::emath::{Rect, Vec2};
use std::sync::Arc;
use crate::bezier::{self, Anchor, EndCurve, SubPath};
use crate::params::Kind;
use crate::editor::tools::path_edit::{LINE_COLOR, LineSlot};

/// The path being drawn.
#[derive(Default)]
pub struct CurveDraw {
    /// Its points (design units), and whether each is a corner.
    pub pts: Vec<(P, bool)>,
    /// The point last touched: Backspace takes it out.
    pub current: Option<usize>,
    /// A point pressed on: which, where the press was, and whether it has
    /// moved far enough to be dragging it.
    pub grab: Option<(usize, Pos2, bool)>,
    /// Where a shape was closed, and until when a press there is the
    /// rest of the double-click that closed it: not the first point of
    /// another.
    pub closed_at: Option<(Pos2, f64)>,
    /// The press still down placed the last point.
    pub placed: bool,
    /// A point of the selected object's path that the press still down
    /// is on.
    pub held: Option<Held>,
    /// The end the last click put on the selected object's path, or the
    /// one last turned between smooth and corner.
    pub went_on: Option<Placed>,
}

impl CurveDraw {
    /// Take back what the press still down did: the point it placed, or
    /// its hold on one.
    pub fn call_off(&mut self) {
        self.grab = None;
        self.held = None;
        if std::mem::take(&mut self.placed) {
            self.pts.pop();
            self.current = self.pts.len().checked_sub(1);
        }
    }
}

/// A point of the selected object's path under a press.
pub struct Held {
    /// The path as it was at the press (with the point the press added).
    pub path: BezPath,
    pub at: AnchorRef,
    pub from: Pos2,
    pub moved: bool,
    /// The press added the point: it's kept wherever it's let go.
    pub added: bool,
    /// Shape UID and document revision when the drag started, to guard
    /// against committing onto a different tab/document or stale state.
    pub uid: usize,
    pub rev: u64,
    /// The path as the drag has it.
    pub shown: BezPath,
}

/// An end of an open path that goes on as this tool's own points do:
/// curving through its neighbours, or as a corner. (Any other end keeps
/// the curve it has.) It's that end while the path has as many points.
#[derive(Clone, Copy, PartialEq)]
pub struct Placed {
    pub uid: usize,
    pub sub: usize,
    pub start: bool,
    pub anchors: usize,
    pub corner: bool,
}


pub const BLUE: Color32 = Color32::from_rgb(40, 140, 255);
/// Fill of the point under the pointer, lighter until a click places it.
pub const PREVIEW_FILL: Color32 = Color32::from_rgb(178, 218, 255);
/// How near a press has to be to a point to be on it, and how far a press
/// on one has to move to drag it (screen points).
pub const REACH: f32 = 5.0;
pub const DRAG: f32 = 3.0;

/// A subpath as a line on screen.
pub fn trace(sp: &SubPath, to: impl Fn(P) -> Pos2) -> Vec<Pos2> {
    let mut pts: Vec<Pos2> = Vec::new();
    for (a, b) in sp.segments() {
        let c = sp.cubic(a, b);
        let n = if c[1] == c[0] && c[2] == c[3] { 1 } else { 20 };
        let skip = usize::from(!pts.is_empty());
        pts.extend(bezier::sample(&c, n).into_iter().skip(skip).map(&to));
    }
    pts
}

/// A point of a path being drawn: round for a smooth point, square for a
/// corner, outlined in blue.
fn draw_point(overlay: &mut Overlay, c: Pos2, corner: bool, fill: Color32) {
    if corner {
        let r = Rect::from_center_size(c, Vec2::splat(6.0));
        overlay.rect_filled(r, 0.0, fill);
        overlay.rect_stroke(r, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Inside);
    } else {
        overlay.circle_filled(c, 3.0, fill);
        overlay.circle_stroke(c, 3.0, Stroke::new(1.0, BLUE));
    }
}

/// The curve as the next click would leave it: the pending point under
/// the pointer appended (and curved through), or the shape closed when
/// the pointer is on its first point.
#[derive(Clone, Debug, PartialEq)]
struct CurvePreview {
    path: SubPath,
    /// The point a click would place (round for smooth, square for a
    /// corner), unless hovering the first point would close the shape.
    pending: Option<(P, bool)>,
    /// The pointer would close the shape.
    closing: bool,
}

/// Preview the curve being drawn: the same [`bezier::curvature_spline`]
/// call [`Workspace::finish_curvature`] makes, so the line shown is the
/// curve a click leaves.
fn curve_preview(pts: &[(P, bool)], pending: Option<(P, bool)>, closing: bool) -> CurvePreview {
    let closing = closing && pts.len() >= 3;
    let path = if closing {
        bezier::curvature_spline(pts, true)
    } else {
        let mut shown = pts.to_vec();
        if let Some(p) = pending {
            shown.push(p);
        }
        bezier::curvature_spline(&shown, false)
    };
    CurvePreview { path, pending: pending.filter(|_| !closing), closing }
}

/// The real curvature handles of the newest stretches of `sp`: each
/// `(anchor, handle)` of the two inner points of the last `segments`
/// segments (from the closing stretch and the start when `newest_at_start`
/// on a closed path, from the start of an open path when `newest_at_start`,
/// else from the end). Those are the handles of the last two points and of
/// the point the next click would place; handles that fall on their anchor
/// (a corner, or the straight line of two points) are left out.
fn preview_handles(sp: &SubPath, newest_at_start: bool, segments: usize) -> Vec<(P, P)> {
    let n = sp.anchors.len();
    if n < 2 {
        return Vec::new();
    }
    let total = if sp.closed { n } else { n - 1 };
    let count = segments.min(total);
    let mut out = Vec::with_capacity(count * 2);
    for k in 0..count {
        let seg = if newest_at_start && sp.closed {
            if k == 0 { total - 1 } else { k - 1 }
        } else if newest_at_start {
            k
        } else {
            total - 1 - k
        };
        let (a, b) = if sp.closed && seg == n - 1 { (n - 1, 0) } else { (seg, seg + 1) };
        let c = sp.cubic(a, b);
        let (ap, bp) = (sp.anchors[a].p, sp.anchors[b].p);
        if c[1] != ap && c[1] != bp {
            out.push((ap, c[1]));
        }
        if c[2] != bp && c[2] != ap {
            out.push((bp, c[2]));
        }
    }
    out
}

/// Draw a handle of the path being drawn: its direction line from the
/// anchor to the handle point, and the point itself.
fn draw_handle(overlay: &mut Overlay, anchor: Pos2, handle: Pos2) {
    overlay.line_segment([anchor, handle], Stroke::new(1.0, BLUE));
    overlay.circle_filled(handle, 2.0, BLUE);
}

impl Workspace {
    /// Canvas input and drawing for the Curvature tool.
    pub fn curvature_canvas(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) {
        self.snap_targets(ed, None, false);
        let (pressed, down, alt, shift, press_pos, pos, now) = (
            input.primary_pressed(),
            input.primary_down(),
            input.mods.alt,
            // Shift: the new point straight on from the last, in 45°
            // steps (as with the Pen).
            input.mods.shift,
            input.press_origin,
            input.interact,
            input.time,
        );
        // With no path being drawn, the selected object's is the tool's.
        if self.view_tools.curve.pts.is_empty()
            && self.curvature_edit(ed, input, overlay, rect)
        {
            return;
        }
        let view = self.view;
        let reach = self.grab_radius(REACH);
        let to = |p: P| view.to_screen(rect, p);
        // The drawn point under a place on screen (the first, in the order
        // they were drawn).
        let on = |pts: &[(P, bool)], at: Pos2| {
            pts.iter()
                .position(|&(p, _)| (to(p) - at).length() <= reach)
        };
        let hover = pos.filter(|_| input.hovered());
        let over = hover.and_then(|at| on(&self.view_tools.curve.pts, at));
        let closable = |pts: &[(P, bool)]| pts.len() >= 3;

        // ---- Press. (Not while Space pans the view.)
        let panning = !input.keyboard_taken && input.space_held;
        if pressed
            && input.hovered()
            && !panning
            && let Some(at) = press_pos.or(pos)
            && !self
                .view_tools
                .curve
                .closed_at
                .is_some_and(|(p, until)| now < until && (p - at).length() <= 2.0 * reach)
        {
            match on(&self.view_tools.curve.pts, at) {
                Some(i) => {
                    let d = &mut self.view_tools.curve;
                    d.current = Some(i);
                    let close = !alt && i == 0 && closable(&d.pts);
                    if alt {
                        d.pts[i].1 = !d.pts[i].1;
                    } else if close {
                        d.closed_at = Some((at, now + 0.4));
                    } else {
                        d.grab = Some((i, at, false));
                    }
                    if close {
                        self.finish_curvature(ed, true);
                    }
                }
                None => {
                    let raw = self.view.to_design(rect, at);
                    let own: Vec<P> = self.view_tools.curve.pts.iter().map(|p| p.0).collect();
                    let q = self.snap_point(raw, own.last().copied(), shift, &own);
                    let d = &mut self.view_tools.curve;
                    d.pts.push((q, alt));
                    d.current = Some(d.pts.len() - 1);
                    d.placed = true;
                }
            }
        }
        // ---- A point being dragged: the whole curve follows.
        if down
            && let Some((i, from, moved)) = self.view_tools.curve.grab
            && let Some(at) = pos
            && (moved || (at - from).length() >= DRAG)
        {
            let others: Vec<P> = self
                .view_tools
                .curve
                .pts
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .map(|(_, p)| p.0)
                .collect();
            let q = self.snap_point(self.view.to_design(rect, at), None, false, &others);
            let d = &mut self.view_tools.curve;
            d.grab = Some((i, from, true));
            if let Some(p) = d.pts.get_mut(i) {
                p.0 = q;
            }
            self.repaint = true;
        }
        if !down {
            self.view_tools.curve.grab = None;
            self.view_tools.curve.placed = false;
        }
        // ---- Double-click a point: a corner, or smooth again.
        if input.double_clicked()
            && !alt
            && let Some(i) = pos.and_then(|at| on(&self.view_tools.curve.pts, at))
        {
            let d = &mut self.view_tools.curve;
            d.pts[i].1 = !d.pts[i].1;
            d.current = Some(i);
        }

        // ---- The curve so far; while nothing's held, on to the pointer
        // (as the next click would make it, snapped as click placement does).
        let preview_pt = if !self.view_tools.curve.pts.is_empty()
            && !down
            && over.is_none()
            && let Some(at) = hover
        {
            let raw = self.view.to_design(rect, at);
            let own: Vec<P> = self.view_tools.curve.pts.iter().map(|p| p.0).collect();
            Some(self.snap_point(raw, own.last().copied(), shift, &own))
        } else {
            None
        };
        let d = &self.view_tools.curve;
        let dragging = d.grab.is_some_and(|g| g.2);
        let closing = !down && !alt && over == Some(0) && closable(&d.pts);
        let preview = curve_preview(&d.pts, preview_pt.map(|q| (q, alt)), closing);
        if preview.path.anchors.len() >= 2 {
            let line = trace(&preview.path, to);
            overlay.add(Shape::line(line, Stroke::new(1.0, BLUE)));
        }
        if preview.closing
            && let Some(&(p, _)) = d.pts.first()
        {
            // A ring round the first point: a click here closes the shape.
            overlay.circle_stroke(to(p), 6.0, Stroke::new(1.5, BLUE));
        }
        let segments = if preview.pending.is_some() || preview.closing { 2 } else { 1 };
        for (anchor, handle) in preview_handles(&preview.path, false, segments) {
            draw_handle(overlay, to(anchor), to(handle));
        }
        if let Some((q, corner)) = preview.pending {
            draw_point(overlay, to(q), corner, PREVIEW_FILL);
        }
        for (k, &(p, corner)) in d.pts.iter().enumerate() {
            let fill = if d.current == Some(k) { BLUE } else { Color32::WHITE };
            draw_point(overlay, to(p), corner, fill);
        }
        self.want_cursor(Glyph::Pen(match over {
            Some(_) if alt => "^",
            Some(0) if closable(&d.pts) && !dragging => "o",
            _ => "~",
        }));
        self.hint(if d.pts.is_empty() {
                "Click points: the curve runs through them · Alt-click for a corner"
            } else {
                "Click for the next point (Alt-click: a corner, Shift: 45° steps) · drag a point to move it · double-click one to turn it between smooth and corner · click the first to close · Enter ends the line"
            },
        );
    }

    /// The Curvature tool on the selected object's path, while no path is
    /// being drawn: its input, and the path with its points. False when
    /// there's no such path, or at a press that's off it and starts a new
    /// one: the tool then draws.
    pub fn curvature_edit(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) -> bool {
        let (pressed, down, alt, shift, press_pos, pos, now) = (
            input.primary_pressed(),
            input.primary_down(),
            input.mods.alt,
            // Shift: the new point straight on from the last, in 45°
            // steps (as with the Pen).
            input.mods.shift,
            input.press_origin,
            input.interact,
            input.time,
        );
        let reach = self.grab_radius(REACH);
        let tol = self.tol(f64::from(reach));
        // ---- A point held: it follows the pointer, and is kept when let go.
        if let Some(h) = &self.view_tools.curve.held {
            if down {
                let (s, k) = h.at;
                if let Some(at) = pos
                    && (h.moved || (at - h.from).length() >= DRAG)
                {
                    let others: Vec<P> = h.path[s]
                        .anchors
                        .iter()
                        .enumerate()
                        .filter(|(j, _)| *j != k)
                        .map(|(_, a)| a.p)
                        .collect();
                    let q = self.snap_point(self.view.to_design(rect, at), None, false, &others);
                    if let Some(h) = &mut self.view_tools.curve.held {
                        h.moved = true;
                        h.shown = h.path.clone();
                        bezier::curvature_move(&mut h.shown[s], k, q);
                    }
                    self.repaint = true;
                }
                if let Some(h) = &self.view_tools.curve.held {
                    self.draw_curvature_path(overlay, rect, &h.shown, Some(h.at));
                }
                self.want_cursor(Glyph::Pen("~"));
                return true;
            }
            if let Some(h) = self.view_tools.curve.held.take()
                && (h.moved || h.added)
                && ed.doc.rev() == h.rev
                && ed.sel_index().is_some_and(|i| ed.doc.shapes[i].uid == h.uid)
            {
                let what = if h.added { tr("Added a point.") } else { tr("Moved points.") };
                self.path_edit.selected = vec![h.at];
                self.commit_path(ed, h.shown, what);
            }
        }
        let Some(i) = ed.sel_index() else {
            return false;
        };
        // (Text is edited as text; Create Outlines makes paths of it.)
        if ed.doc.lettering(i).is_some() {
            return false;
        }
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        // (With no outline of its own to edit, there's nothing of it here.)
        if self.path_edit.line_only {
            return false;
        }
        // A fill's direction line is edited as its outline is, but stays
        // open. The connection the thread is sewn to it by (the last of
        // the subpaths) is the Direct Selection tool's to move, not this
        // tool's: `mine` is the path without it.
        let line_at = match self.path_edit.line {
            LineSlot::At(n) => Some(n),
            _ => None,
        };
        let mine = &path[..self.curvature_own(&path)];
        let uid = ed.doc.shapes[i].uid;
        let current = match self.path_edit.selected.as_slice() {
            [r] if r.0 < mine.len() => Some(*r),
            _ => None,
        };
        // The current point as an end of an open path: its subpath, whether
        // it's the start, how many points that has, and its other end.
        let end = current.and_then(|(s, k)| {
            let sp = mine.get(s)?;
            let n = sp.anchors.len();
            let start = k == 0 && n > 1;
            let other = if start { sp.anchors.last() } else { sp.anchors.first() }?.p;
            bezier::open_end(sp, k).then_some((s, start, n, other))
        });
        let view = self.view;
        let design = |at: Pos2| view.to_design(rect, at);
        let over = pos
            .filter(|_| input.hovered())
            .map(|at| (at, bezier::hit_anchor(mine, design(at), tol)));
        let closes =
            |q: P| end.filter(|e| !alt && line_at != Some(e.0) && e.2 >= 3 && e.3.dist(q) <= tol);
        let closing_preview = if down { None } else { over.and_then(|(at, _)| closes(design(at))) };

        // ---- Double-click a point: a corner, or smooth again. (Not the
        // double-click that closed the shape.)
        let closed_at = self.view_tools.curve.closed_at;
        let just_closed = |at: Pos2| {
            closed_at.is_some_and(|(p, until)| now < until && (p - at).length() <= 2.0 * reach)
        };
        let mut used = false;
        if input.double_clicked()
            && !alt
            && let Some((at, Some(r))) = over
            && !just_closed(at)
        {
            self.path_edit.selected = vec![r];
            self.curvature_toggle(ed, r);
            used = true;
        }

        // ---- Press. (Not while Space pans the view, nor as the rest of
        // the double-click that closed a shape.)
        let panning = !input.keyboard_taken && input.space_held;
        if !used
            && pressed
            && input.hovered()
            && !panning
            && let Some(at) = press_pos.or(pos)
            && !just_closed(at)
        {
            let q = design(at);
            if let Some((s, start, n, _)) = closes(q) {
                // The other end of the path going on: it's closed.
                let how = self.curvature_end_curve(uid, s, start, n);
                let mut p = (*path).clone();
                bezier::curvature_close(&mut p[s], start, how);
                self.view_tools.curve.went_on = None;
                self.view_tools.curve.closed_at = Some((at, now + 0.5));
                self.path_edit.selected.clear();
                self.commit_path(ed, p, tr("Closed the path."));
                used = true;
            } else if let Some((s, k)) = bezier::hit_anchor(mine, q, tol) {
                self.path_edit.selected = vec![(s, k)];
                // (Alt-click an end of an open path: it's the current
                // point, as it is, for the path to go on from.)
                if alt && !bezier::open_end(&path[s], k) {
                    self.curvature_toggle(ed, (s, k));
                } else if !alt {
                    self.view_tools.curve.held = Some(Held {
                        path: (*path).clone(),
                        at: (s, k),
                        from: at,
                        moved: false,
                        added: false,
                        uid,
                        rev: ed.doc.rev(),
                        shown: (*path).clone(),
                    });
                }
                used = true;
            } else if let Some((s, start, n, _)) = end {
                // On from the end that's current.
                let sp = &path[s];
                let own: Vec<P> = sp.anchors.iter().map(|a| a.p).collect();
                let from = if start { own.first() } else { own.last() }.copied();
                let q = self.snap_point(q, from, shift, &own);
                let how = self.curvature_end_curve(uid, s, start, n);
                let mut p = (*path).clone();
                bezier::curvature_extend(&mut p[s], start, q, how, alt);
                self.view_tools.curve.went_on = Some(Placed {
                    uid,
                    sub: s,
                    start,
                    anchors: n + 1,
                    corner: alt,
                });
                self.path_edit.selected = vec![(s, if start { 0 } else { n })];
                self.commit_path(ed, 
                    p,
                    &crate::trn!("Extended the path ({n} point).", "Extended the path ({n} points).", n = 1),
                );
                used = true;
            } else if let Some((s, a, t)) = bezier::hit_segment(mine, q, tol) {
                // On the outline: a new point, which a drag moves at once.
                let mut p = (*path).clone();
                if let Some(k) = bezier::curvature_insert(&mut p[s], a, t) {
                    self.path_edit.selected = vec![(s, k)];
                    self.view_tools.curve.held = Some(Held {
                        path: p.clone(),
                        at: (s, k),
                        from: at,
                        moved: false,
                        added: true,
                        uid,
                        rev: ed.doc.rev(),
                        shown: p,
                    });
                    used = true;
                }
            }
        }
        if pressed && !used && input.hovered() && !panning {
            // A press off the path starts a new one.
            return false;
        }

        // ---- The path and its points: round for smooth, square for a
        // corner, the current one filled.
        let path = match &self.view_tools.curve.held {
            Some(h) => Arc::new(h.shown.clone()),
            None => match self.editable_path(ed) {
                Some(p) => p,
                None => return used,
            },
        };
        let mine = &path[..self.curvature_own(&path)];
        let current = match self.path_edit.selected.as_slice() {
            [r] if r.0 < mine.len() => Some(*r),
            _ => None,
        };
        // Hovering the other end of the current end's path: show the
        // closure as the click would make it.
        let closing_preview = closing_preview.map(|(s, start, n, _)| {
            let mut p = (*path).clone();
            let how = self.curvature_end_curve(uid, s, start, n);
            bezier::curvature_close(&mut p[s], start, how);
            p
        });
        let shown_path = closing_preview.as_ref().map_or(path.as_ref(), |p| p);
        self.draw_curvature_path(overlay, rect, shown_path, current);
        if closing_preview.is_some()
            && let Some((s, k)) = current
            && let Some(sp) = shown_path.get(s)
        {
            let newest_at_start = k == 0 && sp.anchors.len() > 1;
            let to = |p: P| view.to_screen(rect, p);
            for (anchor, handle) in preview_handles(sp, newest_at_start, 2) {
                draw_handle(overlay, to(anchor), to(handle));
            }
        }
        // (On from an end: the curve to the pointer, as a click would
        // leave it.)
        let going = current.and_then(|(s, k)| {
            let sp = mine.get(s)?;
            bezier::open_end(sp, k).then_some((s, k == 0 && sp.anchors.len() > 1, sp.anchors.len()))
        });
        let on_point = over.is_some_and(|(_, hit)| hit.is_some());
        let on_outline = !on_point
            && over.is_some_and(|(at, _)| bezier::hit_segment(mine, design(at), tol).is_some());
        if let Some((s, start, n)) = going
            && !down
            && !on_point
            && let Some((at, _)) = over
        {
            let how = self.curvature_end_curve(uid, s, start, n);
            let mut sp = path[s].clone();
            let own: Vec<P> = sp.anchors.iter().map(|a| a.p).collect();
            let from = if start { own.first() } else { own.last() }.copied();
            let q = self.snap_point(design(at), from, shift, &own);
            bezier::curvature_extend(&mut sp, start, q, how, alt);
            let k = if start { 0 } else { n - 1 };
            let c = sp.cubic(k, k + 1);
            let line: Vec<Pos2> = bezier::sample(&c, 20)
                .into_iter()
                .map(|p| view.to_screen(rect, p))
                .collect();
            overlay.add(Shape::line(line, Stroke::new(1.0, BLUE)));
            let to = |p: P| view.to_screen(rect, p);
            for (anchor, handle) in preview_handles(&sp, start, 2) {
                draw_handle(overlay, to(anchor), to(handle));
            }
            let end = if start { 0 } else { sp.anchors.len() - 1 };
            let corner = !bezier::curvature_is_smooth(&sp, end);
            draw_point(overlay, view.to_screen(rect, q), corner, PREVIEW_FILL);
        }
        let closing = over.is_some_and(|(at, _)| closes(design(at)).is_some());
        self.want_cursor(Glyph::Pen(match () {
            _ if closing => "o",
            _ if on_point && alt => "^",
            _ if on_point => "~",
            _ if going.is_some() => "~",
            _ if on_outline => "+",
            _ => "~",
        }));
        self.hint(if going.is_some() {
                tr("Click to go on from this end (Alt-click: a corner, Shift: 45° steps) · click the other end to close · Enter lets go of it")
            } else {
                tr("Drag a point to move it · double-click one to turn it between smooth and corner · click the outline to add a point · Backspace takes the picked one out · click away to draw")
            },
        );
        // (The path, the pointer and the hint are this path's: not also
        // those of a path about to be drawn.)
        true
    }

    /// How many of the subpaths of the path being edited are this tool's:
    /// all but the object's connection, which is the last of them.
    pub fn curvature_own(&self, path: &BezPath) -> usize {
        self.path_edit.route.as_ref().map_or(path.len(), |r| r.at.min(path.len()))
    }

    /// How an end of the selected path bends into the stretch that goes
    /// on from it: as this tool's own points do when it's the end the last
    /// click placed (or turned), else keeping the curve it has.
    pub fn curvature_end_curve(&self, uid: usize, sub: usize, start: bool, anchors: usize) -> EndCurve {
        match self.view_tools.curve.went_on {
            Some(p) if (p.uid, p.sub, p.start, p.anchors) == (uid, sub, start, anchors) => {
                if p.corner {
                    EndCurve::Corner
                } else {
                    EndCurve::Smooth
                }
            }
            _ => EndCurve::Keep,
        }
    }

    /// Turn a point of the selected path between smooth and corner. (A
    /// point with no direction to curve in stays a corner.)
    pub fn curvature_toggle(&mut self, ed: &mut Editor, (s, k): AnchorRef) {
        let Some(i) = ed.sel_index() else { return };
        let uid = ed.doc.shapes[i].uid;
        let Some(path) = self.editable_path(ed) else {
            return;
        };
        let mut p = (*path).clone();
        let Some(sp) = p.get_mut(s).filter(|sp| k < sp.anchors.len()) else {
            return;
        };
        let was_smooth = bezier::curvature_is_smooth(sp, k);
        let changed = if was_smooth {
            sp.anchors[k] = Anchor::corner(sp.anchors[k].p);
            true
        } else {
            bezier::curvature_smooth(sp, k)
        };
        // An end goes on as it was last turned.
        if bezier::open_end(sp, k) {
            self.view_tools.curve.went_on = Some(Placed {
                uid,
                sub: s,
                start: k == 0 && sp.anchors.len() > 1,
                anchors: sp.anchors.len(),
                corner: was_smooth,
            });
        }
        if changed {
            let what = if was_smooth { tr("Made a corner point.") } else { tr("Made a smooth point.") };
            self.commit_path(ed, p, what);
        }
    }

    /// A path as the Curvature tool shows it: its line, and its points
    /// (round for smooth, square for a corner, `current` filled). A fill's
    /// direction line is in its own colour, with its arrow; the object's
    /// connection isn't shown.
    pub fn draw_curvature_path(
        &self,
        overlay: &mut Overlay,
        rect: Rect,
        path: &BezPath,
        current: Option<AnchorRef>,
    ) {
        let view = self.view;
        let to = |p: P| view.to_screen(rect, p);
        let seen = rect.expand(4.0);
        let line_at = match self.path_edit.line {
            LineSlot::At(n) => Some(n),
            _ => None,
        };
        for (s, sp) in path.iter().enumerate().take(self.curvature_own(path)) {
            let line = trace(sp, to);
            if line.len() >= 2 && line_at == Some(s) {
                crate::editor::draw::draw_line_arrow(overlay, &line, Stroke::new(2.0, LINE_COLOR));
            } else if line.len() >= 2 {
                overlay.add(Shape::line(line, Stroke::new(1.0, BLUE)));
            }
            for (k, a) in sp.anchors.iter().enumerate() {
                let c = to(a.p);
                if !seen.contains(c) {
                    continue;
                }
                let fill = if current == Some((s, k)) { BLUE } else { Color32::WHITE };
                if bezier::curvature_is_smooth(sp, k) {
                    overlay.circle_filled(c, 3.0, fill);
                    overlay.circle_stroke(c, 3.0, Stroke::new(1.0, BLUE));
                } else {
                    let r = Rect::from_center_size(c, Vec2::splat(6.0));
                    overlay.rect_filled(r, 0.0, fill);
                    overlay.rect_stroke(r, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Inside);
                }
            }
        }
    }

    /// End the path being drawn: a new object (a fill if it's closed, a
    /// run if not), or nothing if there's too little of it.
    pub fn finish_curvature(&mut self, ed: &mut Editor, closed: bool) {
        let d = &mut self.view_tools.curve;
        let pts = std::mem::take(&mut d.pts);
        d.current = None;
        d.grab = None;
        d.held = None;
        d.went_on = None;
        d.placed = false;
        if pts.len() < if closed { 3 } else { 2 } {
            return;
        }
        let n = pts.len();
        let path = vec![bezier::curvature_spline(&pts, closed)];
        let kind = if closed { Kind::Fill } else { Kind::Run };
        let color = ed.new_shape_color();
        let mut idx = 0;
        match self.edit(ed, |d| {
            idx = d.add_drawing_path(&path, color, kind)?;
            Ok(())
        }) {
            Ok(()) => {
                ed.set_selection(&[idx]);
                self.status = if closed {
                    crate::trn!("Drew a shape through {n} point.", "Drew a shape through {n} points.", n = n)
                } else {
                    crate::trn!("Drew a line through {n} point.", "Drew a line through {n} points.", n = n)
                };
            }
            Err(e) => self.status = crate::tr!("Couldn't add the drawing: {error}", error = format!("{e:#}")),
        }
    }
}

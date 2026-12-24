//! What the layout tool keeps between frames (moved from the studio's
//! `layout.rs`).

use crate::tr;
use crate::document::Document;
use crate::editor::Editor;
use crate::editor::workspace::Workspace;
use crate::geom::{
    Affine, Bounds, IDENTITY, P, rotate_about, scale_about, translation,
};
use crate::editor::objects::shape_bounds;

/// Grab handles on the selection box. Scale handles carry which sides move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    /// (-1, 0, 1) per axis: the side being dragged.
    Scale(i8, i8),
    Rotate,
}

#[derive(Clone, Debug)]
pub enum DragMode {
    Move,
    Scale { handle: (i8, i8), bounds: Bounds },
    Rotate { center: P },
}

/// How far a paste or a duplicate lands from what it copies, in design
/// units (down and right), and from the paste before it.
pub const DUPLICATE_OFFSET: f64 = 30.0;

/// Where a paste puts what it pastes (see [`Workspace::paste_fragments`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteAt {
    /// A step down and right of where it was copied, and of the last paste.
    Offset,
    /// Where it was copied, sewn last.
    InPlace,
    /// Where it was copied, sewn just after the selection.
    Front,
    /// Where it was copied, sewn just before the selection.
    Back,
}

impl Workspace {
    /// Copy the selection: what pastes it here, and the same as SVG for
    /// other apps (None: nothing selected, or it couldn't be copied).
    pub fn copy_selection(&mut self, ed: &mut Editor) -> Option<(Vec<crate::document::Fragment>, String)> {
        let idx = ed.sel_indices();
        if idx.is_empty() {
            return None;
        }
        let mut doc = ed.doc.clone();
        match doc.copy(&idx) {
            Ok(frags) => {
                self.status = did("Copied", &ed.selection_label(idx.len()));
                let svg = doc.fragments_svg(&frags);
                Some((frags, svg))
            }
            Err(e) => {
                self.status = tr!("Couldn't copy: {error}", error = format!("{e:#}"));
                None
            }
        }
    }

    /// Paste `frags` (from [`Workspace::copy_selection`]) as one undo step,
    /// selected: the `pastes`th paste since the copy cascades that many
    /// steps down and right ([`PasteAt::Offset`]); the others go where they
    /// were copied.
    ///
    /// After VectorCraft's (Illustrator's): Paste in Place sews last, as a
    /// paste does. Paste in Front sews just after the last of the selection
    /// and Paste in Back just before the first of it, in the group that
    /// object is in; with nothing selected they sew last and first.
    pub fn paste_fragments(&mut self, ed: &mut Editor, frags: &[crate::document::Fragment], at: PasteAt, pastes: usize) {
        if frags.is_empty() {
            return;
        }
        let off = match at {
            PasteAt::Offset => DUPLICATE_OFFSET * pastes.max(1) as f64,
            _ => 0.0,
        };
        let beside = match at {
            PasteAt::Front | PasteAt::Back => Some(crate::editor::objects::paste_beside_of(
                &ed.doc,
                &ed.sel_indices(),
                at == PasteAt::Front,
                frags,
            )),
            _ => None,
        };
        let mut new = Vec::new();
        match self.structural(ed, |d| {
            new = d.paste(frags, P::new(off, off))?;
            if let Some((before, group)) = &beside {
                let uids: Vec<usize> = new.iter().map(|&i| d.shapes[i].uid).collect();
                if let Some(g) = group {
                    d.regroup(&new, Some(g))?;
                }
                crate::editor::objects::reorder(d, &uids, *before);
                new = (0..d.shapes.len()).filter(|&i| uids.contains(&d.shapes[i].uid)).collect();
            }
            Ok(())
        }) {
            Ok(()) => {
                self.status = crate::trn!("Pasted {n} object.", "Pasted {n} objects.", n = new.len());
                ed.set_selection(&new);
            }
            Err(e) => self.status = tr!("Couldn't paste: {error}", error = format!("{e:#}")),
        }
    }
}

/// A canvas gesture in progress, previewed live and committed on release.
pub struct Drag {
    pub mode: DragMode,
    /// Pointer position where the drag started (design units).
    pub start: P,
    /// The document before the gesture.
    pub base: Document,
    pub indices: Vec<usize>,
    pub images: Vec<String>,
    /// Every object the gesture carries: those, and the other half of
    /// each one's element (a shape's outline goes where the shape goes,
    /// selected with it or not).
    pub carried: Vec<usize>,
    pub(super) in_carried: Vec<bool>,
    /// The plan on show has been split so that what's carried is in
    /// blocks of its own (see `update_drag`).
    pub split: bool,
    pub m: Affine,
    /// The selection's bounds when the gesture started.
    pub bounds: Bounds,
    /// What smart guides snap to: other objects' bounds, and the hoop.
    pub targets: Vec<Bounds>,
    /// Smart guide lines to draw (design units).
    pub guides: Vec<(P, P)>,
    /// Option is held during a move (or the Rotate tool's turn): release
    /// drops a copy.
    pub copy: bool,
    /// The Rotate tool's gesture, not the selection box's rotate corner:
    /// Option leaves a turned copy, and Transform Again repeats it about
    /// the same point.
    pub tool: bool,
}

/// Modifier keys during a canvas gesture.
#[derive(Clone, Copy, Debug, Default)]
pub struct DragMods {
    /// Keep proportions (scale), 45° steps (move, rotate).
    pub shift: bool,
    /// Scale from the center; move a copy.
    pub alt: bool,
    /// Snap to smart guides.
    pub snap: bool,
    /// Snap distance (design units).
    pub tol: f64,
}



/// How far artwork reaches (mm), as the few points that decide which hoop it
/// fits: the corners of its outlines' hull, with a line's width about them.
pub fn reach(shapes: &[crate::svg::Shape]) -> Vec<(f64, f64)> {
    use crate::svg::Geometry;
    let mut pts = Vec::new();
    for s in shapes {
        let r = crate::design::line_reach(s) / 10.0;
        let mut add = |p: &P| {
            let (x, y) = (p.x / 10.0, p.y / 10.0);
            if r <= 0.0 {
                pts.push((x, y));
            } else {
                pts.extend((0..16).map(|i| std::f64::consts::TAU * i as f64 / 16.0).map(|t| (x + r * t.cos(), y + r * t.sin())));
            }
        };
        match &s.geometry {
            Geometry::Fill { rings, .. } => rings.iter().flatten().for_each(&mut add),
            Geometry::Stroke { lines, .. } => lines.iter().flat_map(|(l, _)| l).for_each(&mut add),
        }
    }
    crate::hoop::hull(pts)
}

impl Workspace {
    pub fn selection_bounds(&self, ed: &Editor) -> Bounds {
        if !ed.images.is_empty() {
            let mut b = Bounds::empty();
            for i in ed.sel_indices() {
                let sb = shape_bounds(&ed.doc.shapes[i]);
                if !sb.is_empty() {
                    b.add(sb.min);
                    b.add(sb.max);
                }
            }
            for image in ed
                .image_placements()
                .iter()
                .filter(|i| !i.hidden && !i.locked && ed.images.contains(&i.id))
            {
                for mut p in image.corners {
                    if let Some(drag) = &self.drag
                        && drag.images.contains(&image.id)
                    {
                        p = crate::geom::affine_apply(drag.m, p);
                    }
                    b.add(p);
                }
            }
            return b;
        }
        // (A preview that's drawn into the shapes alone leaves the
        // document's revision as it was: a corner being dragged, a
        // Distort & Transform window.)
        let bypass = self.drag.is_some()
            || ed.dirty
            || self.path_edit.drag.is_some()
            || self.window().distorting;
        if !bypass
            && let Some(m) = ed.sel_memo.borrow().as_ref()
            && ed.sel_memo_valid(m)
            && let Some(b) = m.bounds
        {
            return b;
        }
        let indices = ed.sel_indices();
        let mut b = Bounds::empty();
        for i in indices {
            let sb = shape_bounds(&ed.doc.shapes[i]);
            if !sb.is_empty() {
                b.add(sb.min);
                b.add(sb.max);
            }
        }
        if let Some(m) = ed.sel_memo.borrow_mut().as_mut() {
            m.bounds = if bypass { None } else { Some(b) };
        }
        b
    }

    /// Bounds of objects as sewn: stroke widths included.
    pub fn art_bounds(&self, ed: &Editor, idx: &[usize]) -> Bounds {
        let mut b = Bounds::empty();
        for &i in idx {
            let s = &ed.doc.shapes[i];
            let sb = shape_bounds(s);
            if sb.is_empty() {
                continue;
            }
            let r = crate::design::line_reach(s);
            b.add(sb.min - P::new(r, r));
            b.add(sb.max + P::new(r, r));
        }
        b
    }

    /// Transform the selection by `m` (design units) as one undo step.
    pub fn transform_selected(&mut self, ed: &mut Editor, m: Affine, what: &str) -> bool {
        let idx = ed.sel_indices();
        let images = ed.selected_images();
        if (idx.is_empty() && images.is_empty()) || m == IDENTITY {
            return false;
        }
        let selection = ed.selection_ids();
        let from = self.selection_bounds(ed);
        match self.edit(ed, |d| {
            if !idx.is_empty() {
                d.transform(&idx, m)?;
            }
            if !images.is_empty() {
                d.transform_images(&images, m)?;
            }
            Ok(())
        }) {
            Ok(()) => {
                self.status = did(what, &ed.selection_label(idx.len() + images.len()));
                ed.set_selection_ids(&selection);
                self.last_transform = Some(LastTransform {
                    m,
                    from,
                    copy: false,
                    fixed: false,
                });
                true
            }
            Err(e) => {
                self.status = tr!("Couldn't change it: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    /// Copy the selection, shifted by `d` (design units), and select the copy.
    pub fn copy_selection_by(&mut self, ed: &mut Editor, d: P, what: &str) -> bool {
        let idx = ed.sel_indices();
        if idx.is_empty() {
            return false;
        }
        let from = self.selection_bounds(ed);
        let label = ed.selection_label(idx.len());
        let mut new = Vec::new();
        match self.edit(ed, |doc| {
            new = doc.duplicate(&idx, d)?;
            Ok(())
        }) {
            Ok(()) => {
                self.status = did(what, &label);
                ed.set_selection(&new);
                self.last_transform = Some(LastTransform {
                    m: translation(d),
                    from,
                    copy: true,
                    fixed: false,
                });
                true
            }
            Err(e) => {
                self.status = tr!("Couldn't duplicate: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    /// Leave the selection where it is and add a copy of it transformed by
    /// `m` (design units), selected: one undo step. (A rotated copy; a
    /// copy that only moves is [`Self::copy_selection_by`].)
    pub fn copy_selection_with(&mut self, ed: &mut Editor, m: Affine, what: &str) -> bool {
        let idx = ed.sel_indices();
        if idx.is_empty() {
            return false;
        }
        let from = self.selection_bounds(ed);
        let label = ed.selection_label(idx.len());
        let mut new = Vec::new();
        match self.edit(ed, |doc| {
            let made = doc.duplicate(&idx, P::default())?;
            let uids: Vec<usize> = made.iter().map(|&i| doc.shapes[i].uid).collect();
            // (Lettering, live corners and fill angles turn as they do
            // for any transform.)
            doc.transform(&made, m)?;
            new = uids
                .iter()
                .filter_map(|u| doc.shapes.iter().position(|s| s.uid == *u))
                .collect();
            Ok(())
        }) {
            Ok(()) => {
                self.status = did(what, &label);
                ed.set_selection(&new);
                self.last_transform = Some(LastTransform {
                    m,
                    from,
                    copy: true,
                    fixed: false,
                });
                true
            }
            Err(e) => {
                self.status = tr!("Couldn't copy: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    /// The transform just made was a turn about the Rotate tool's
    /// reference point: Transform Again repeats it about that point.
    pub fn keep_last_fixed(&mut self) {
        if let Some(l) = &mut self.last_transform {
            l.fixed = true;
        }
    }

    pub fn delete_selection(&mut self, ed: &mut Editor) {
        let idx = ed.sel_indices();
        let images = ed.selected_images();
        if idx.is_empty() && images.is_empty() {
            return;
        }
        // (A shape's outline goes with it: named for the shapes alone.)
        let count = ed.subjects().len() + images.len();
        let label = ed.selection_label(count);
        let mut idx = ed.doc.with_outlines(&idx);
        // (And the paths its text was on, left with nothing on them.)
        let paths = ed.doc.paths_left_by(&idx);
        idx.extend(&paths);
        match self.edit(ed, |d| {
            if !idx.is_empty() {
                d.delete_many(&idx)?;
            }
            if !images.is_empty() {
                d.delete_images(&images)?;
            }
            Ok(())
        }) {
            Ok(()) if count == 1 && !paths.is_empty() => {
                self.status = tr!("Deleted {object}, with the path it was on.", object = label)
            }
            Ok(()) => self.status = tr!("Deleted {object}.", object = label),
            Err(e) => self.status = tr!("Couldn't delete: {error}", error = format!("{e:#}")),
        }
        ed.set_selection(&[]);
    }

    /// Start a move/scale/rotate gesture at design point `p`.
    pub fn begin_drag(&mut self, ed: &mut Editor, handle: Option<Handle>, p: P) {
        let indices = ed.sel_indices();
        let images = ed.selected_images();
        if indices.is_empty() && images.is_empty() {
            return;
        }
        let b = self.selection_bounds(ed);
        let mode = match handle {
            Some(Handle::Rotate) => DragMode::Rotate { center: b.center() },
            Some(Handle::Scale(x, y)) => DragMode::Scale {
                handle: (x, y),
                bounds: b,
            },
            None => DragMode::Move,
        };
        let mut in_carried = vec![false; ed.doc.shapes.len()];
        for &i in &indices {
            if let Some(slot) = in_carried.get_mut(i) {
                *slot = true;
            }
        }
        let mut carried = indices.clone();
        let ids: std::collections::HashSet<&str> = indices
            .iter()
            .map(|&i| ed.doc.shapes[i].id.as_str())
            .filter(|id| !id.is_empty())
            .collect();
        if !ids.is_empty() {
            for (j, s) in ed.doc.shapes.iter().enumerate() {
                if !in_carried[j] && !s.id.is_empty() && ids.contains(s.id.as_str()) {
                    in_carried[j] = true;
                    carried.push(j);
                }
            }
        }
        // Snap to the hoop and stationary artwork. An unselected outline
        // moves with its fill, so snapping to it would pin small drags.
        let mut targets = Vec::new();
        if !matches!(mode, DragMode::Rotate { .. }) {
            let (hw, hh) = ed.doc.settings.hoop;
            targets.push(Bounds {
                min: P::new(-hw * 5.0, -hh * 5.0),
                max: P::new(hw * 5.0, hh * 5.0),
            });
            targets.extend(
                ed.doc
                    .shapes
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| !in_carried[*i] && !s.params.hidden())
                    .map(|(i, _)| self.art_bounds(ed, &[i]))
                    .filter(|t| !t.is_empty()),
            );
        }
        self.drag = Some(Drag {
            mode,
            start: p,
            base: ed.doc.clone(),
            indices,
            images,
            carried,
            in_carried,
            split: false,
            m: IDENTITY,
            bounds: b,
            targets,
            guides: Vec::new(),
            copy: false,
            tool: false,
        });
    }

    /// Update the live preview for pointer at `p`.
    pub fn update_drag(&mut self, ed: &mut Editor, p: P, mods: DragMods) {
        let lock = self.window().lock_aspect;
        let shapes = self.shows_shapes();
        let Some(drag) = &mut self.drag else { return };
        let mut guides = Vec::new();
        let rulers = &drag.base.settings.guides;
        let use_rulers = mods.snap && !self.view_tools.hide_guides && !rulers.is_empty();
        let b0 = drag.bounds;
        let m = match &drag.mode {
            DragMode::Move => {
                let mut d = p - drag.start;
                // Shift: the nearest 45° direction.
                let (mut free_x, mut free_y) = (true, true);
                if mods.shift && d.len() > 0.0 {
                    let a = (d.y.atan2(d.x) / std::f64::consts::FRAC_PI_4).round()
                        * std::f64::consts::FRAC_PI_4;
                    let u = P::new(a.cos(), a.sin());
                    d = u * d.dot(u);
                    if u.x.abs() < 1e-9 {
                        d.x = 0.0;
                        free_x = false;
                    } else if u.y.abs() < 1e-9 {
                        d.y = 0.0;
                        free_y = false;
                    } else {
                        (free_x, free_y) = (false, false);
                    }
                }
                if mods.snap {
                    let c = b0.center();
                    if free_x
                        && let Some((dx, _, _)) = snap_axis(
                            [b0.min.x + d.x, c.x + d.x, b0.max.x + d.x],
                            &drag.targets,
                            true,
                            mods.tol,
                        )
                    {
                        d.x += dx;
                    }
                    if free_y
                        && let Some((dy, _, _)) = snap_axis(
                            [b0.min.y + d.y, c.y + d.y, b0.max.y + d.y],
                            &drag.targets,
                            false,
                            mods.tol,
                        )
                    {
                        d.y += dy;
                    }
                }
                if use_rulers && free_x && free_y {
                    // Corners, edge midpoints and center can each meet a
                    // guide or crossing. Apply one translation to the group.
                    let c = b0.center();
                    let mut best: Option<(P, bool)> = None;
                    for x in [c.x, b0.min.x, b0.max.x] {
                        for y in [c.y, b0.min.y, b0.max.y] {
                            let at = P::new(x, y) + d;
                            if let Some((q, cross)) = crate::editor::snap::ruler_snap(rulers, at, mods.tol, None)
                                && best.is_none_or(|(delta, hit)| (cross && !hit) || (hit == cross && q.dist(at) < delta.len()))
                            {
                                best = Some((q - at, cross));
                            }
                        }
                    }
                    if let Some((delta, _)) = best { d = d + delta; }
                }
                translation(d)
            }
            DragMode::Scale {
                handle: (hx, hy),
                bounds: b,
            } => {
                let side = |h: i8, lo: f64, hi: f64, far: bool| match (h, far) {
                    (-1, false) | (1, true) => hi,
                    (1, false) | (-1, true) => lo,
                    _ => (lo + hi) / 2.0,
                };
                let c = b.center();
                // Option: from the center. Otherwise the opposite side stays put.
                let anchor = if mods.alt {
                    c
                } else {
                    P::new(
                        side(*hx, b.min.x, b.max.x, false),
                        side(*hy, b.min.y, b.max.y, false),
                    )
                };
                let grab = P::new(
                    side(*hx, b.min.x, b.max.x, true),
                    side(*hy, b.min.y, b.max.y, true),
                );
                let mut q = p;
                if mods.snap {
                    if *hx != 0
                        && let Some((dx, _, _)) = snap_axis([q.x; 3], &drag.targets, true, mods.tol)
                    {
                        q.x += dx;
                    }
                    if *hy != 0
                        && let Some((dy, _, _)) =
                            snap_axis([q.y; 3], &drag.targets, false, mods.tol)
                    {
                        q.y += dy;
                    }
                }
                if use_rulers && let Some((at, _)) = crate::editor::snap::ruler_snap(rulers, q, mods.tol, None) {
                    q = at;
                }
                // Dragging past the far side flips, as in Illustrator.
                let keep = |r: f64| {
                    if r.abs() < 0.02 {
                        0.02 * if r < 0.0 { -1.0 } else { 1.0 }
                    } else {
                        r
                    }
                };
                let ratio = |a: f64, g: f64, v: f64| {
                    if (g - a).abs() > 1e-6 {
                        keep((v - a) / (g - a))
                    } else {
                        1.0
                    }
                };
                let mut sx = if *hx == 0 {
                    1.0
                } else {
                    ratio(anchor.x, grab.x, q.x)
                };
                let mut sy = if *hy == 0 {
                    1.0
                } else {
                    ratio(anchor.y, grab.y, q.y)
                };
                if mods.shift || lock {
                    // Keep proportions.
                    if *hx != 0 && *hy != 0 {
                        let g = grab - anchor;
                        let s = keep((q - anchor).dot(g) / g.dot(g));
                        (sx, sy) = (s, s);
                    } else if *hx != 0 {
                        sy = sx.abs();
                    } else {
                        sx = sy.abs();
                    }
                }
                scale_about(anchor, sx, sy)
            }
            DragMode::Rotate { center } => {
                let a0 = (drag.start - *center).y.atan2((drag.start - *center).x);
                let a1 = (p - *center).y.atan2((p - *center).x);
                let mut deg = (a1 - a0).to_degrees();
                deg = if mods.shift {
                    (deg / 45.0).round() * 45.0
                } else {
                    deg.round()
                };
                rotate_about(*center, deg)
            }
        };
        // Guides: every line the moved selection now sits on.
        if mods.snap && !matches!(drag.mode, DragMode::Rotate { .. }) {
            let nb = moved(&b0, m);
            let nc = nb.center();
            for t in &drag.targets {
                let tc = t.center();
                for (lines, mine) in [([t.min.x, tc.x, t.max.x], [nb.min.x, nc.x, nb.max.x])] {
                    for l in lines {
                        if mine.iter().any(|v| (v - l).abs() < 0.05) {
                            guides.push(guide(l, true, &nb, t));
                        }
                    }
                }
                for l in [t.min.y, tc.y, t.max.y] {
                    if [nb.min.y, nc.y, nb.max.y]
                        .iter()
                        .any(|v| (v - l).abs() < 0.05)
                    {
                        guides.push(guide(l, false, &nb, t));
                    }
                }
            }
        }
        drag.m = m;
        drag.guides = guides;
        let was_copy = drag.copy;
        drag.copy = drag.images.is_empty()
            && mods.alt
            && (matches!(drag.mode, DragMode::Move) || drag.tool);
        // The outlines follow the pointer (only the moved shapes' points
        // are rewritten, from the document as it was when the gesture
        // began); the stitches are drawn through the transform (see
        // `DrawOptions::moving`) and planned once, when the gesture ends.
        if ed.doc.rev() == drag.base.rev() && ed.doc.shapes.len() == drag.base.shapes.len() {
            ed.doc
                .preview_parts_from(&drag.base, drag.carried.iter().copied(), m);
        } else {
            ed.doc.preview_transform_from(&drag.base, &drag.indices, m);
        }
        // The stitches of what's carried are drawn through the transform a
        // block at a time: any that share a block with stitches staying
        // put (one thread, sewn one after another) get blocks of their own
        // on show, or they'd stay where they were until the drop. (In the
        // Shapes view no stitches show.)
        let first_move = !drag.split;
        if !drag.indices.is_empty() && first_move && m != IDENTITY && !shapes {
            drag.split = true;
            if ed.design.per_shape.len() == ed.doc.shapes.len() {
                let removed = !ed.plan_cut && !ed.planner.pending && !ed.dirty
                    && ed.design.hide_crossing_travel(&drag.carried);
                let split = ed.design.split_shapes(&drag.carried);
                if removed || split {
                    ed.replans += 1;
                    ed.plan_cut = true;
                }
            }
        }
        // Restore stitches on the first moving frame, even when the final
        // routing runs on the worker. Subsequent frames only change the matrix.
        if drag.split
            && !drag.copy
            && (first_move || (was_copy && ed.drag_preview.is_none()))
            && drag.base.settings.remove_overlaps
            && (drag.carried.len() < drag.base.shapes.len() || ed.drag_preview.is_some())
        {
            if ed.drag_preview.is_some() {
                // Invalidate the previous preview's meshes on a quick re-grab.
                ed.replans += 1;
            }
            ed.drag_preview = crate::design::caught(|| {
                ed.design.preview_lift(
                    &drag.base.shapes,
                    &drag.in_carried,
                    &drag.base.plan_options(),
                    ed.drag_preview.as_ref(),
                )
            })
            .unwrap_or_default();
        }
    }

    /// Cancel a move / scale / rotate gesture in progress, putting the
    /// document back as it was before the gesture began.
    pub fn cancel_drag(&mut self, ed: &mut Editor) {
        if let Some(drag) = self.drag.take() {
            ed.drag_preview = None;
            ed.doc = drag.base;
            if drag.split {
                ed.dirty = true;
            }
        }
    }

    /// Finish the gesture: one undo step with the transform written to the SVG.
    pub fn end_drag(&mut self, ed: &mut Editor) {
        let Some(drag) = self.drag.take() else { return };
        // (A plan split for show is planned again, whatever comes of this.)
        if drag.split {
            ed.dirty = true;
        }
        let tiny = (drag.m[4].abs() + drag.m[5].abs()) < 0.5
            && (drag.m[0] - 1.0).abs() < 1e-3
            && (drag.m[3] - 1.0).abs() < 1e-3
            && drag.m[1].abs() < 1e-3
            && drag.m[2].abs() < 1e-3;
        if drag.copy || tiny {
            ed.drag_preview = None;
        }
        if drag.copy && drag.tool {
            // The Rotate tool with Option held: the original stays, a
            // turned copy lands.
            ed.doc = drag.base;
            if !tiny {
                if self.copy_selection_with(ed, drag.m, "Copied") {
                    self.keep_last_fixed();
                }
                self.plan_after_gesture(ed);
            }
            return;
        }
        if drag.copy {
            // Option-drag: the original stays, a copy lands where you let go.
            ed.doc = drag.base;
            if drag.m[4].abs() + drag.m[5].abs() >= 0.5 {
                self.copy_selection_by(ed, P::new(drag.m[4], drag.m[5]), "Copied");
                self.plan_after_gesture(ed);
            }
            return;
        }
        ed.doc = drag.base;
        if tiny {
            return;
        }
        let what = match drag.mode {
            DragMode::Move => "Moved",
            DragMode::Scale { .. } => "Resized",
            DragMode::Rotate { .. } => "Rotated",
        };
        if self.transform_selected(ed, drag.m, what) {
            if drag.tool {
                self.keep_last_fixed();
            }
            if ed.planner.slow || self.stitches_can_wait() || !self.plan_after_gesture(ed) {
                // A big design's new plan comes from the worker a moment
                // later: until then the stitches as planned follow the
                // objects, rather than jumping back to where they were.
                ed.shift_planned(&drag.carried, drag.m);
            }
        }
    }

    /// The stitches for the document as a gesture left it, planned before
    /// the frame it ended in is drawn. While the gesture lasted the
    /// stitches were drawn through its transform; left to the next frame's
    /// plan, the one frame between would draw them back where they
    /// started (a flicker each time something is let go of). Only where
    /// planning is quick: a big design's plan is the worker's to make.
    /// False if the worker has it still.
    pub fn plan_after_gesture(&mut self, ed: &mut Editor) -> bool {
        // (Nor in the Shapes view, where no stitches show.)
        if ed.dirty && !ed.planner.slow && !self.stitches_can_wait() {
            return self.replan_if_quick(ed);
        }
        true
    }
}

/// The last transform, for Transform Again (⌘D).
#[derive(Clone, Debug)]
pub struct LastTransform {
    pub m: Affine,
    /// Selection bounds it was applied to; replays follow the selection.
    pub from: Bounds,
    /// It made a copy (Option-drag, Duplicate).
    pub copy: bool,
    /// A turn about the Rotate tool's reference point: replays keep that
    /// point (as VectorCraft's Transform Again repeats the matrix) rather
    /// than following the selection, so copies go round it.
    pub fixed: bool,
}

/// Snap `vals` (positions on one axis that move together) to the nearest
/// target line within `tol`: (shift to apply, the line snapped to, target).
pub fn snap_axis(
    vals: [f64; 3],
    targets: &[Bounds],
    x_axis: bool,
    tol: f64,
) -> Option<(f64, f64, usize)> {
    let mut best: Option<(f64, f64, usize)> = None;
    for (k, t) in targets.iter().enumerate() {
        let lines = if x_axis {
            [t.min.x, t.center().x, t.max.x]
        } else {
            [t.min.y, t.center().y, t.max.y]
        };
        for l in lines {
            for v in vals {
                let d = l - v;
                if d.abs() <= tol && best.is_none_or(|(b, _, _)| d.abs() < b.abs()) {
                    best = Some((d, l, k));
                }
            }
        }
    }
    best
}

/// A guide line through `at` on one axis, spanning `a` and `b`.
pub fn guide(at: f64, x_axis: bool, a: &Bounds, b: &Bounds) -> (P, P) {
    if x_axis {
        let (lo, hi) = (a.min.y.min(b.min.y), a.max.y.max(b.max.y));
        (P::new(at, lo), P::new(at, hi))
    } else {
        let (lo, hi) = (a.min.x.min(b.min.x), a.max.x.max(b.max.x));
        (P::new(lo, at), P::new(hi, at))
    }
}

pub fn moved(b: &Bounds, m: Affine) -> Bounds {
    let mut out = Bounds::empty();
    for p in [
        b.min,
        b.max,
        P::new(b.min.x, b.max.y),
        P::new(b.max.x, b.min.y),
    ] {
        out.add(crate::geom::affine_apply(m, p));
    }
    out
}

/// The status line for `what` (as `transform_selected` and the copies are
/// told it: "Moved") done to `object` ("Moved Rectangle 1."), in the
/// language in use. (`what` stays English: it's in the agents' errors.)
pub fn did(what: &str, object: &str) -> String {
    match what {
        "Moved" => tr!("Moved {object}.", object = object),
        "Nudged" => tr!("Nudged {object}.", object = object),
        "Resized" => tr!("Resized {object}.", object = object),
        "Rotated" => tr!("Rotated {object}.", object = object),
        "Flipped" => tr!("Flipped {object}.", object = object),
        "Centered" => tr!("Centered {object}.", object = object),
        "Fitted" => tr!("Fitted {object}.", object = object),
        "Transformed" => tr!("Transformed {object}.", object = object),
        "Transformed again:" => tr!("Transformed again: {object}.", object = object),
        "Copied" => tr!("Copied {object}.", object = object),
        "Duplicated" => tr!("Duplicated {object}.", object = object),
        _ => format!("{what} {object}."),
    }
}



impl Workspace {
    /// Start the Rotate tool's gesture at design point `p`: a turn about
    /// `center` (the selection's center, or a point placed by hand).
    pub fn begin_rotate(&mut self, ed: &mut Editor, center: P, p: P) {
        self.begin_drag(ed, Some(Handle::Rotate), p);
        if let Some(d) = &mut self.drag {
            d.mode = DragMode::Rotate { center };
            d.tool = true;
        }
    }
}

//! The Selection tool and the point tools on the canvas: what a click,
//! a double-click, a drag and a box do, the handles of the selection, the
//! connections and fill direction lines picked on the canvas, and the
//! Hand and Fill Angle tools.


use crate::editor::Editor;
use crate::editor::input::Button;
use crate::editor::overlay::Overlay;
use crate::editor::workspace::Workspace;
use crate::i18n::tr;
use epaint::{Color32, Stroke, StrokeKind};
use crate::geom::Affine;
use epaint::emath::{Pos2, Rect, Vec2};
use crate::editor::tool::Tool;
use crate::geom::P;
use crate::params::Kind;
use crate::svg::Geometry;
use crate::editor::tools::layout::Handle;
use crate::editor::workspace::SystemCursor;
use crate::editor::Connection;
use epaint::emath::Align2;
use crate::editor::objects::shape_bounds;
use crate::editor::SatinInfo;
use crate::editor::draw::draw_line_arrow;
use crate::editor::tools::layout::DragMode;
use crate::svg::Shape;
use crate::tr;



impl Workspace {
    /// The objects a selection box from `a` to `b` touches: any part of
    /// their outline or fill inside it, among those that can be selected
    /// (in the entered group, if one is; not locked, not hidden).
    pub fn in_box(&self, ed: &Editor, a: P, b: P) -> Vec<usize> {
        let (lo, hi) = (
            P::new(a.x.min(b.x), a.y.min(b.y)),
            P::new(a.x.max(b.x), a.y.max(b.y)),
        );
        (0..ed.doc.shapes.len())
            .filter(|&i| {
                ed.in_scope(i) && ed.free(i) && crate::editor::objects::touches_box(&ed.doc.shapes[i], lo, hi)
            })
            .collect()
    }

    /// Keep the primary selection on Shift. Box hits are already unique
    /// indices in sewing order, so there's no need to look them up by uid.
    fn select_box(&self, ed: &mut Editor, a: P, b: P, add: bool) {
        let mut hit = self.in_box(ed, a, b);
        if add {
            let mut previous = ed.sel_indices();
            let selected: std::collections::HashSet<_> = previous.iter().copied().collect();
            previous.extend(hit.into_iter().filter(|i| !selected.contains(i)));
            hit = previous;
        }
        let (lo, hi) = (
            P::new(a.x.min(b.x), a.y.min(b.y)),
            P::new(a.x.max(b.x), a.y.max(b.y)),
        );
        let images = ed.image_placements();
        let selected: std::collections::HashSet<_> = ed.images.iter().collect();
        let keep = images
            .iter()
            .filter(|i| {
                if add && !i.hidden && !i.locked && selected.contains(&i.id) {
                    return true;
                }
                let bounds = i.bounds();
                self.image_selectable_on_canvas(i)
                    && bounds.min.x <= hi.x
                    && bounds.max.x >= lo.x
                    && bounds.min.y <= hi.y
                    && bounds.max.y >= lo.y
            })
            .map(|i| i.id.clone())
            .collect();
        ed.set_selection(&hit);
        ed.images = keep;
    }

    /// The connection under screen point `at` that a click there would
    /// pick: one sewn in the open (a kept route, or the document's Connect
    /// or Blend), to an object that can be selected. Not with a point of
    /// the path being edited there: that's the click's.
    pub fn connector_under(&mut self, ed: &mut Editor, rect: Rect, at: Pos2) -> Option<Connection> {
        if !matches!(self.tool, Tool::Select | Tool::Direct)
            || !self.window().edit_connections
            || self.shows_shapes()
        {
            return None;
        }
        let ways = ed.connections();
        let reach = self.grab_radius(5.0);
        let c = ways
            .iter()
            .find(|c| {
                c.open
                    && c.way.windows(2).any(|w| {
                        let (a, b) = (self.view.to_screen(rect, w[0]), self.view.to_screen(rect, w[1]));
                        let ab = b - a;
                        let t = if ab.length_sq() > 0.0 {
                            ((at - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        (a + ab * t).distance(at) <= reach
                    })
            })
            .cloned()?;
        let i = ed.doc.shapes.iter().position(|s| s.uid == c.uid)?;
        if !ed.in_scope(i) || !ed.free(i) {
            return None;
        }
        if self.tool == Tool::Direct {
            let path = self.editable_path(ed);
            let tol = 6.0 * 10.0 / self.view.scale as f64;
            if self.on_path(ed, path.as_deref(), self.view.to_design(rect, at), tol) {
                return None;
            }
        }
        Some(c)
    }

    /// Give the object `uid` the thread route `via` (mm): one undo step.
    pub fn set_route(&mut self, ed: &mut Editor, uid: usize, via: Vec<crate::params::LinePoint>) {
        let Some(i) = ed.doc.shapes.iter().position(|s| s.uid == uid) else {
            return;
        };
        if ed.doc.shapes[i].params.via.as_ref() == Some(&via) {
            return;
        }
        if self
            .edit(ed, |d| {
                d.shapes[i].params.via = Some(via);
                Ok(())
            })
            .is_ok()
        {
            // (Planned with the next frame, on the worker if this design's
            // plans are slow: not here, holding the drag up.)
            ed.names = ed.doc.object_names();
        }
    }

    /// The selected object, when it's sewn in rows at an angle: a fill,
    /// or a shape couched in zigzag rows.
    pub fn selected_fill(&self, ed: &Editor) -> Option<usize> {
        ed.sel_index().filter(|&i| sewn_at_an_angle(&ed.doc.shapes[i]))
    }

    /// Where that line is on the screen, and whether it's a line the rows
    /// follow (or, straight from end to end, the fill's angle). None while
    /// the path editor has it, and in the Shapes view.
    pub fn angle_indicator(&self, ed: &Editor, rect: Rect, i: usize) -> Option<(Vec<Pos2>, bool)> {
        // (Nor in the Shapes view: there are no stitches there for it to
        // be the direction of.)
        // (Nor for a live trace: its direction isn't to be changed.)
        // (Nor under its gradient's line.)
        if self.shows_shapes() || ed.doc.traced_path(i) || self.gradient_line {
            return None;
        }
        // (Nor while points of the outline are picked, see
        // `PathEdit::lines_away`.)
        if (self.path_edit.line != crate::editor::tools::path_edit::LineSlot::None || self.path_edit.lines_away)
            && ed.sel_index() == Some(i)
        {
            return None;
        }
        if let Some(line) = crate::design::fill_line(&ed.doc.shapes[i]) {
            return Some((line.iter().map(|&q| self.view.to_screen(rect, q)).collect(), true));
        }
        let b = shape_bounds(&ed.doc.shapes[i]);
        let c = self.view.to_screen(rect, b.center());
        let len = ((b.width().hypot(b.height()) / 10.0) as f32 * self.view.scale * 0.3)
            .clamp(24.0, 160.0);
        let a = ed.doc.shapes[i].params.fill_angle().to_radians() as f32;
        let d = Vec2::new(a.cos(), a.sin()) * len;
        Some((vec![c - d, c + d], false))
    }

    /// Whether `at` (on the screen) is on the direction line shown across
    /// the selected fill: with the Selection tools, a double-click there
    /// is the Fill Angle tool, the line's points to edit.
    pub fn over_direction_line(&self, ed: &Editor, rect: Rect, at: Pos2) -> bool {
        // (Not with View › Editable Stitch Direction off: the arrow is
        // there to read, and a double-click on it is one on the shape.)
        if !matches!(self.tool, Tool::Select | Tool::Direct)
            || !self.window().edit_direction
            || self.window().hidden_text.is_some()
            || ed.sel_indices().len() != 1
        {
            return false;
        }
        // Direct Selection handles satin guides in satin_guide_direct.
        // Selection must also recognize a line before its first edit.
        if self.tool == Tool::Select
            && let Some(i) = self.selected_satin_guides(ed)
            && self.satin_guides_visible(ed, i, false)
        {
            let shown = self.suggested_satin_guides(ed, i);
            let guides = shown.as_deref().or(ed.doc.shapes[i].satin_guides.as_ref());
            return guides.is_some_and(|g| self.satin_guide_hit(g, rect, at, false).is_some());
        }
        let Some((on, _)) = self.selected_fill(ed).and_then(|i| self.angle_indicator(ed, rect, i)) else {
            return false;
        };
        let pts: Vec<P> = on.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect();
        crate::editor::hit::dist_to_polyline(&pts, false, P::new(at.x as f64, at.y as f64)) <= 6.0
    }
}



impl Workspace {
    /// Screen rect of the selection box (with a little margin).
    pub fn selection_screen_rect(&self, ed: &Editor, rect: Rect) -> Option<Rect> {
        let b = self.selection_bounds(ed);
        if b.is_empty() {
            return None;
        }
        let a = self.view.to_screen(rect, b.min);
        let c = self.view.to_screen(rect, b.max);
        Some(Rect::from_two_pos(a, c).expand(4.0))
    }

    /// The handle under `pos`: a scale handle, or (as in Illustrator) the
    /// rotate zone just outside a corner of the selection box.
    pub fn handle_at(&self, ed: &Editor, rect: Rect, pos: Pos2) -> Option<Handle> {
        let r = self.selection_screen_rect(ed, rect)?;
        if r.width() < 6.0 && r.height() < 6.0 {
            return None;
        }
        let grab = self.grab_radius(7.0);
        if let Some(h) = handle_positions(r)
            .into_iter()
            .find(|(_, p)| p.distance(pos) <= grab)
            .map(|(h, _)| h)
        {
            return Some(h);
        }
        let near_corner = [
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        ]
        .iter()
        .any(|c| c.distance(pos) <= 22.0);
        (near_corner && !r.contains(pos)).then_some(Handle::Rotate)
    }
}



impl Workspace {
    pub fn pick_image(&self, ed: &Editor, p: crate::geom::P) -> Option<String> {
        ed.image_placements()
            .iter()
            .rev()
            .find(|i| {
                if !self.image_selectable_on_canvas(i) {
                    return false;
                }
                let a = i.corners[0];
                let u = i.corners[1] - a;
                let v = i.corners[3] - a;
                let q = p - a;
                let det = u.x * v.y - u.y * v.x;
                let x = (q.x * v.y - q.y * v.x) / det;
                let y = (u.x * q.y - u.y * q.x) / det;
                (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)
            })
            .map(|i| i.id.clone())
    }

    pub fn select_image(&mut self, ed: &mut Editor, id: String, add: bool) {
        use crate::editor::selection::SelectionId;
        let id = SelectionId::Image(id);
        let mut selection = if add {
            ed.selection_ids()
        } else {
            Vec::new()
        };
        if let Some(at) = selection.iter().position(|i| i == &id) {
            selection.remove(at);
        } else {
            selection.push(id);
        }
        ed.set_selection_ids(&selection);
    }
}



impl Workspace {
    /// The tools on the canvas this frame: the Selection tools' clicks,
    /// drags and box, and the point, Rotate, corner, Hand and Fill Angle
    /// tools (the drawing tools are `view_tools_canvas`'s).
    #[allow(clippy::too_many_arguments)]
    pub fn canvas_tools(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
        tol: f64,
        shift: bool,
        alt: bool,
        space: bool,
    ) {
        // What's under the pointer: what a click there picks (with the
        // Selection tool, text anywhere in its box, gaps between the
        // letters included).
        self.hovered = input.hover_pos().and_then(|h| {
            let p = self.view.to_design(rect, h);
            ed.pick(p, tol)
                .or_else(|| (self.tool == Tool::Select).then(|| ed.text_at(p, tol)).flatten())
        });
        // (A selection box being dragged out keeps the pointer till it's let
        // go of, whatever it's over: one of the controls below taking it
        // for its own would leave the box hanging.)
        let boxing = self.marquee.is_some();
        // Text on a path's brackets take the pointer before anything else.
        let bracket_busy = !space && !boxing && self.path_text_canvas(ed, input, rect);
        // With the Selection tools, a double-click on the selected fill's
        // direction line takes up the Fill Angle tool, where the line's
        // points are to drag. (Not dragged where they are with these
        // tools: a point of the line is in the middle of its fill, where
        // a drag moves the fill.) A connection lit under the pointer is
        // clicked to select the object it leads to, with its connection
        // shown; with the Selection tool, a point of that dragged, or a
        // stretch of it, reshapes it there (Direct Selection is taken up
        // for as long as the drag lasts), a double-click on a point it
        // turns at takes the point out, and one on a stretch takes up
        // Direct Selection, to keep.
        if let Some(back) = self.borrowed
            && self.path_edit.drag.is_none()
            && self.angle_drag.is_none()
            && !input.primary_down()
        {
            // (Unless another tool was taken up while it lasted: that one
            // stays, with whatever it has picked.)
            if self.tool == Tool::Direct {
                self.tool = back;
                self.path_edit.selected.clear();
            }
            self.borrowed = None;
        }
        let free = !space && !boxing && !bracket_busy && self.borrowed.is_none();
        if free && self.tool == Tool::Select && !shift && !alt && !input.mods.command && !input.escape {
            self.take_up_division(ed, input, rect);
        }
        let selects = matches!(self.tool, Tool::Select | Tool::Direct);
        let mut lent = false;
        if free
            && selects
            && input.drag_started_by(Button::Primary)
            && let Some(at) = input.press_origin
            && !(self.tool == Tool::Select && self.handle_at(ed, rect, at).is_some())
        {
            let q = self.view.to_design(rect, at);
            // (A stretch of it that lies over the object itself is the
            // object's: a drag there moves it, as one from anywhere else
            // on it does. Its points are the connection's wherever they
            // are.)
            let on_own = matches!(ed.sel_indices()[..], [i] if self.hovered == Some(i));
            let takes = self.tool == Tool::Select
                && match self.on_connection(ed, q, tol) {
                    Some(crate::editor::tools::path_edit::OnRoute::Point(_) | crate::editor::tools::path_edit::OnRoute::Middle(_)) => true,
                    Some(crate::editor::tools::path_edit::OnRoute::Stretch) => !on_own,
                    None => false,
                };
            if takes {
                let mods = crate::editor::tools::layout::DragMods { shift, alt, snap: self.guides().smart, tol };
                let picked = std::mem::take(&mut self.path_edit.selected);
                self.tool = Tool::Direct;
                if self.press_connection(ed, q, tol, mods) {
                    self.borrowed = Some(Tool::Select);
                    lent = true;
                } else {
                    self.tool = Tool::Select;
                    self.path_edit.selected = picked;
                }
            }
        }
        let mut on_line = false;
        // (Not while an object's stitches are edited: no direction line or
        // connection is there to take up, and a click on another object's
        // connection would take that object, and leave the stitches.)
        if free
            && selects
            && self.view_tools.stitch_edit.is_none()
            && input.clicked()
            && let Some(at) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, at);
            let twice = input.double_clicked();
            // (A double-click on a member of a group goes into the group.)
            let into = self.hovered.is_some_and(|i| !ed.in_scope(i) || ed.click_group(i).is_some());
            if self.over_direction_line(ed, rect, at) && !(twice && into) {
                on_line = twice;
                if twice {
                    self.request_tool(Tool::Angle);
                    if self.selected_satin_guides(ed).is_some() {
                        self.satin_guides.slice = false;
                        self.status = tr("Drag a yellow line's point to turn the stitches. Drag across the satin to add a line.").into();
                    } else {
                        self.status = tr("Drag a point of the line to bend it, or an end to turn it.").into();
                    }
                }
            } else if self.tool == Tool::Select
                && let Some(what) = self.on_connection(ed, q, tol)
            {
                on_line = true;
                match what {
                    crate::editor::tools::path_edit::OnRoute::Point(k) if twice => {
                        if let [i] = ed.sel_indices()[..]
                            && let Some(path) = self.route_of(ed, i)
                        {
                            let mut via = crate::design::route_from(&path);
                            if k >= 1 && k <= via.len() {
                                via.remove(k - 1);
                            }
                            let uid = ed.doc.shapes[i].uid;
                            self.set_route(ed, uid, via);
                            self.status = tr("Deleted a point.").into();
                        }
                    }
                    _ if twice => {
                        self.request_tool(Tool::Direct);
                        self.status = tr("Drag a point of the connection to move it, or a straight stretch to pull a point out of it.").into();
                    }
                    _ => {}
                }
            } else if let Some(c) = self.connector_under(ed, rect, at)
                && self.route_hover == Some(c.uid)
                && let Some(i) = ed.doc.shapes.iter().position(|s| s.uid == c.uid)
            {
                on_line = true;
                ed.set_selection(&[i]);
                self.route_taken = Some(c.uid);
                self.status = tr("Drag a point of the connection to move it, or a straight stretch to pull a point out of it.").into();
            }
        }
        let in_stitches = self.view_tools.stitch_edit.is_some();
        // (A satin's stitch directions, before the outline they end on.)
        let guide_busy =
            !space && !boxing && !bracket_busy && !on_line && !lent && self.satin_guide_direct(ed, input, rect, tol);
        // (A contour's own markers, before the outline's points too.)
        let direct = self.tool == Tool::Direct;
        let direct_marker =
            direct && !space && !boxing && !bracket_busy && !guide_busy && self.markers_canvas(ed, input, rect);
        if direct && !space && !bracket_busy && !on_line && !lent && !guide_busy && !direct_marker {
            let mods = crate::editor::tools::layout::DragMods {
                shift,
                alt,
                snap: self.guides().smart,
                tol,
            };
            self.direct_canvas(ed, input, overlay, rect, tol, mods);
        }
        // A double-click that came back out of an object's stitches hands
        // the Selection tool back: the click is spent, and isn't that
        // tool's as well (it would go straight into the stitches of
        // whatever object is under the pointer, or out of the group too).
        let left_stitches = in_stitches && self.view_tools.stitch_edit.is_none();
        if self.tool == Tool::Anchor && !space {
            let mods = crate::editor::tools::layout::DragMods {
                shift,
                alt,
                snap: self.guides().smart,
                tol,
            };
            self.anchor_canvas(ed, input, overlay, rect, tol, mods);
        }
        if matches!(self.tool, Tool::AddAnchor | Tool::DeleteAnchor) && !space {
            self.point_tool_canvas(ed, input, overlay, rect, tol, alt);
        }
        let marker_busy =
            bracket_busy || guide_busy || direct_marker || (!space && !boxing && !direct && self.markers_canvas(ed, input, rect));
        if self.tool == Tool::Rotate && !space && !marker_busy {
            let mods = crate::editor::tools::layout::DragMods {
                shift,
                alt,
                snap: false,
                tol,
            };
            self.rotate_canvas(ed, input, rect, mods);
        }
        // A corner's widget takes the pointer before the selection box's
        // handles and the shape under it.
        let corner_busy = !space && !boxing && !marker_busy && {
            let mods = crate::editor::tools::layout::DragMods {
                shift,
                alt,
                snap: false,
                tol,
            };
            self.corners_canvas(ed, input, rect, mods)
        };
        if self.tool == Tool::Select && !space && !marker_busy && !corner_busy && !left_stitches {
            if self.drag.is_none()
                && let Some(hp) = input.hover_pos()
                && let Some(h) = self.handle_at(ed, rect, hp)
            {
                match h {
                    // A curved arrow facing out from the corner.
                    crate::editor::tools::layout::Handle::Rotate => {
                        let c = self.view.to_screen(rect, self.selection_bounds(ed).center());
                        let d = hp - c;
                        self.want_cursor(crate::editor::cursor::Glyph::Rotate(d.y.atan2(d.x)));
                    }
                    _ => self.system_cursor = Some(SystemCursor::Handle(h)),
                }
            }
            if let Some(d) = &self.drag
                && let crate::editor::tools::layout::DragMode::Rotate { center } = d.mode
                && let Some(hp) = input.interact_pointer_pos()
            {
                let v = hp - self.view.to_screen(rect, center);
                self.want_cursor(crate::editor::cursor::Glyph::Rotate(v.y.atan2(v.x)));
            }
            // Option over something that can be dragged: a drag from here
            // takes a copy of it (Illustrator's doubled arrow says so).
            if alt
                && self.drag.is_none()
                && self.marquee.is_none()
                && self.hovered.is_some()
                && input
                    .hover_pos()
                    .is_some_and(|hp| self.handle_at(ed, rect, hp).is_none())
            {
                self.want_cursor(crate::editor::cursor::Glyph::Copy);
            }
            if input.drag_started_by(Button::Primary) {
                let start = input.press_origin
                    .or(input.interact_pointer_pos())
                    .unwrap_or(rect.center());
                let p = self.view.to_design(rect, start);
                let handle = self.handle_at(ed, rect, start);
                if handle.is_some() {
                    self.begin_drag(ed, handle, p);
                } else if let Some(i) = ed.pick(p, tol).or_else(|| ed.text_at(p, tol)) {
                    if !ed.sel_indices().contains(&i) {
                        let direct = input.mods.command;
                        self.click_select(ed, i, shift, direct);
                    }
                    self.begin_drag(ed, None, p);
                } else if let Some(id) = self.pick_image(ed, p) {
                    if !ed.images.contains(&id) {
                        self.select_image(ed, id, shift);
                    }
                    self.begin_drag(ed, None, p);
                } else {
                    // Over nothing: a box to select with.
                    self.marquee = Some((p, p));
                }
            }
            if let Some((_, to)) = &mut self.marquee
                && input.dragged_by(Button::Primary)
                && let Some(pos) = input.interact_pointer_pos()
            {
                *to = self.view.to_design(rect, pos);
                self.repaint = true;
            }
            if self.drag.is_some()
                && input.dragged_by(Button::Primary)
                && let Some(pos) = input.interact_pointer_pos()
            {
                let mods = crate::editor::tools::layout::DragMods {
                    shift,
                    alt,
                    snap: self.guides().smart,
                    tol,
                };
                self.update_drag(ed, self.view.to_design(rect, pos), mods);
                if self.drag.as_ref().is_some_and(|d| d.copy) {
                    self.want_cursor(crate::editor::cursor::Glyph::Copy);
                }
                self.repaint = true;
            }
            if input.drag_stopped() {
                self.end_drag(ed);
                self.panning = false;
                if let Some((a, b)) = self.marquee.take() {
                    self.select_box(ed, a, b, shift);
                }
            }
            let text_under = self.hovered.filter(|&i| ed.doc.lettering(i).is_some());
            if on_line {
                // (The direction line's: see above.)
            } else if let Some(i) = text_under
                && (input.double_clicked() || input.triple_clicked())
            {
                // Double-click on text edits the text (the Type tool, caret
                // at the click), as in Illustrator.
                let p = input
                    .interact_pointer_pos()
                    .map(|hp| self.view.to_design(rect, hp))
                    .unwrap_or_default();
                self.edit_text_at(i, p);
            } else if input.double_clicked() {
                // Double-click goes into the group (Illustrator's isolation
                // mode); on empty canvas it comes back out.
                // An object with no group left to go into: into its
                // stitches, its needle points to edit one by one.
                match self.hovered {
                    Some(i) if ed.doc.trace_id(i).is_some() && ed.free(i) => {
                        self.click_select(ed, i, false, true);
                        self.trace_request = Some(i);
                    }
                    Some(i) if ed.in_scope(i) && ed.click_group(i).is_none()
                        && ed.doc.shapes[i].params.kind == Some(Kind::Satin)
                        && ed.doc.shapes[i].satin_guides.is_some() => {
                        self.click_select(ed, i, false, false);
                        self.change_tool(ed, Tool::Angle);
                        self.satin_guides.slice = false;
                    }
                    Some(i) if ed.in_scope(i) && ed.click_group(i).is_none() => {
                        self.click_select(ed, i, false, false);
                        self.enter_stitch_edit(ed);
                    }
                    Some(i) => self.enter_group(ed, i),
                    None => self.exit_isolation(ed),
                }
            } else if input.clicked() {
                let direct = input.mods.command;
                match self.hovered {
                    Some(i) => self.click_select(ed, i, shift, direct),
                    None => {
                        let image = input
                            .interact_pointer_pos()
                            .and_then(|p| self.pick_image(ed, self.view.to_design(rect, p)));
                        if let Some(id) = image {
                            self.select_image(ed, id, shift);
                        } else {
                            ed.set_selection(&[]);
                        }
                    }
                }
            }
        }
        // (A right-click among the stitches being edited is on a needle
        // point, not an object: that point picked, for its menu.)
        if input.secondary_clicked()
            && self.stitch_edit_index(ed).is_some()
            && let Some(pos) = input.interact_pointer_pos()
        {
            self.stitch_right_click(ed, self.view.to_design(rect, pos), tol);
        }
        // (Not a right-click that's the Satin Column tool's.)
        if input.secondary_clicked()
            && !self.column_right_click()
            && self.stitch_edit_index(ed).is_none()
            && let Some(i) = self.hovered
            && !ed.sel_indices().contains(&i)
        {
            self.click_select(ed, i, false, false);
        }
        let pan = input.dragged_by(Button::Middle)
            || input.dragged_by(Button::Secondary)
            || (input.dragged_by(Button::Primary)
                && (self.panning || self.tool == Tool::Hand || space));
        if self.tool == Tool::Hand {
            self.system_cursor = Some(if input.dragged() {
                SystemCursor::Grabbing
            } else {
                SystemCursor::Grab
            });
        }
        if pan {
            let d = input.drag_delta();
            self.view.center =
                self.view.center - P::new(d.x as f64, d.y as f64) * (10.0 / self.view.scale as f64);
        }

        self.satin_guide_canvas(ed,input,rect,pan || space);
        if self.tool == Tool::Angle && self.selected_satin_guides(ed).is_none() {
            self.want_cursor(crate::editor::cursor::Glyph::Cross(Some(
                crate::editor::icon::Icon::Angle,
            )));
            // The line across the selected fill is a path: a click on it
            // adds a point, and its points are dragged (see
            // `angle_line_canvas`). A drag from anywhere else sets the
            // angle, and the line goes round with it.
            let mods = crate::editor::tools::layout::DragMods {
                shift,
                alt,
                snap: self.guides().smart,
                tol,
            };
            let on_line = !space && self.angle_line_canvas(ed, input, rect, tol, mods);
            if !space && !on_line && input.drag_started_by(Button::Primary) {
                if self.selected_fill(ed).is_none() {
                    // (One of the selection comes first in it; any other is
                    // selected alone, so the drag turns nothing else.)
                    let mut sel = ed.sel_indices();
                    match self.hovered {
                        Some(h) if sel.contains(&h) => {
                            sel.retain(|&j| j != h);
                            sel.insert(0, h);
                        }
                        h => sel = h.into_iter().collect(),
                    }
                    ed.set_selection(&sel);
                }
                // (From where the button went down: a drag is only known
                // for one a few points on.)
                self.angle_drag = input.press_origin
                    .or(input.interact_pointer_pos());
                self.path_edit.selected.clear();
            }
            if let (Some(a), Some(b), Some(i)) = (
                self.angle_drag,
                input.interact_pointer_pos(),
                self.selected_fill(ed),
            ) {
                self.repaint = true;
                let d = b - a;
                if d.length() > 8.0 {
                    let deg = crate::editor::objects::normalize_angle(d.y.atan2(d.x).to_degrees() as f64);
                    let deg = if input.mods.shift {
                        (deg / 15.0).round() * 15.0
                    } else {
                        deg.round()
                    };
                    let mut of = ed.sewn_alike(i);
                    of.insert(0, i);
                    for j in of {
                        // (A line it follows goes round with it: an Arc,
                        // Peak or Wave laid again that way, any other
                        // line turned. Row Shape's Straight takes a line away.)
                        let from = ed.doc.shapes[j].params.fill_angle();
                        ed.doc.shapes[j].params.angle = Some(deg);
                        if ed.doc.shapes[j].params.guide.is_some() && from != deg {
                            ed.doc.turn_line(j, from);
                        }
                        // (Its gradient turns no more than the rows do:
                        // past upright the angle begins again from the
                        // other side. Told from the start of the drag.)
                        if let Some(was) = ed.stable.shapes.iter().find(|s| s.uid == ed.doc.shapes[j].uid)
                            && was.params.gradient().is_some()
                        {
                            let turned = &mut ed.doc.shapes[j];
                            turned.params.stops.clone_from(&was.params.stops);
                            turned.params.fade = was.params.fade;
                            let (before, now) = (was.params.rows_way(), turned.params.rows_way());
                            if before.dot(now) < 0.0 {
                                turned.params.reverse_gradient();
                            }
                        }
                    }
                    let accent = crate::editor::tools::path_edit::LINE_COLOR;
                    overlay.arrow(a, d, Stroke::new(2.0, accent));
                    overlay.text(
                        b + Vec2::new(10.0, -10.0),
                        Align2::LEFT_BOTTOM,
                        format!("{deg:.0}°"),
                        14.0,
                        accent,
                    );
                }
            }
            if input.drag_stopped() || !input.dragged_by(Button::Primary) {
                self.angle_drag = None;
            }
        }
    }
}

/// Where the selection box's handles are, round `r` on screen.
pub fn handle_positions(r: Rect) -> Vec<(Handle, Pos2)> {
    let mut v = Vec::new();
    for sx in [-1i8, 0, 1] {
        for sy in [-1i8, 0, 1] {
            if sx == 0 && sy == 0 {
                continue;
            }
            let x = match sx {
                -1 => r.left(),
                0 => r.center().x,
                _ => r.right(),
            };
            let y = match sy {
                -1 => r.top(),
                0 => r.center().y,
                _ => r.bottom(),
            };
            v.push((Handle::Scale(sx, sy), Pos2::new(x, y)));
        }
    }
    v
}

impl Workspace {
    pub fn draw_selection_box(&self, ed: &Editor, overlay: &mut Overlay, rect: Rect) {
        let Some(r) = self.selection_screen_rect(ed, rect) else {
            return;
        };
        let accent = Color32::from_rgb(40, 140, 255);
        overlay.rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, accent.gamma_multiply(0.7)),
            StrokeKind::Middle,
        );
        for (_, p) in handle_positions(r) {
            let sq = Rect::from_center_size(p, Vec2::splat(8.0));
            overlay.rect_filled(sq, 1.0, Color32::WHITE);
            overlay.rect_stroke(sq, 1.0, Stroke::new(1.2, accent), StrokeKind::Middle);
        }
    }

    /// Smart guides for the gesture in progress.
    pub fn draw_guides(&self, overlay: &mut Overlay, rect: Rect) {
        let Some(d) = &self.drag else { return };
        let magenta = Color32::from_rgb(236, 0, 140);
        for (a, b) in &d.guides {
            let (a, b) = (self.view.to_screen(rect, *a), self.view.to_screen(rect, *b));
            overlay.line_segment([a, b], Stroke::new(1.0, magenta));
            for q in [a, b] {
                overlay.line_segment(
                    [q - Vec2::new(3.0, 3.0), q + Vec2::new(3.0, 3.0)],
                    Stroke::new(1.0, magenta),
                );
                overlay.line_segment(
                    [q + Vec2::new(-3.0, 3.0), q + Vec2::new(3.0, -3.0)],
                    Stroke::new(1.0, magenta),
                );
            }
        }
    }

    /// The blocks of the plan on show that the gesture under way carries
    /// (a flag for each), and its transform so far: their stitches are
    /// drawn through it.
    pub fn moving_blocks(&self, ed: &Editor) -> Option<(Vec<bool>, Affine)> {
        self.moving_blocks_for(&ed.design)
    }

    /// Use the same block list as the renderer. A lift can expose a
    /// completely covered object that had no block in the original plan.
    pub fn moving_blocks_for(&self, plan: &crate::design::Design) -> Option<(Vec<bool>, Affine)> {
        let d = self.drag.as_ref()?;
        let on = plan
            .block_shapes
            .iter()
            .map(|v| {
                !v.is_empty()
                    && v.iter()
                        .all(|&i| d.in_carried.get(i).copied().unwrap_or(false))
            })
            .collect();
        Some((on, d.m))
    }
}



impl Workspace {
    /// The line through a selected fill showing its fill direction (a
    /// small arrowhead at each end), or the line across it that its rows
    /// follow (one where it ends). (Not with a tool that edits the line:
    /// the path editor draws it then, with its points.)
    pub fn draw_angle_indicator(&self, ed: &Editor, overlay: &mut Overlay, rect: Rect, i: usize) {
        let Some((on, curved)) = self.angle_indicator(ed, rect, i) else {
            return;
        };
        let col = crate::editor::tools::path_edit::LINE_COLOR;
        let stroke = Stroke::new(2.0, col);
        // A small arrowhead where it ends (a straight one, the fill's
        // angle, at both ends: rows have no direction).
        draw_line_arrow(overlay, &on, stroke);
        if !curved {
            let back: Vec<Pos2> = on.iter().rev().copied().collect();
            draw_line_arrow(overlay, &back, stroke);
        }
        // (Its points are handles with the Fill Angle tool: a
        // double-click on it takes that up.)
        let mid = if curved { on[0] } else { on[0] + (on[1] - on[0]) * 0.5 };
        overlay.circle_filled(mid, 4.3, Color32::from_rgba_unmultiplied(0, 0, 0, 130));
        overlay.circle_filled(mid, 3.5, col);
    }

    /// Object `i`'s [`SatinInfo`] for showing (its rails on the canvas,
    /// its width in the Stitch panel), unless the stitches for the
    /// document as it is are still to come. Finding a satin's columns is
    /// most of the work of planning it (seconds, for a line of text in an
    /// ornate font), and the plan finds them too, on the worker when it's
    /// slow, and keeps what it finds where this looks first: so this waits
    /// for the plan, and then costs next to nothing, rather than stop the
    /// window to find them before it.
    pub fn satin_info_shown(&self, ed: &Editor, i: usize) -> Option<std::sync::Arc<SatinInfo>> {
        (!ed.dirty && !ed.planner.pending).then(|| self.satin_info(ed, i))
    }

    /// Object `i`'s [`SatinInfo`], from the memo when it hasn't changed.
    ///
    /// An object a gesture is carrying has the columns it had when the
    /// gesture began, gone through the gesture's transform, as its
    /// stitches have (see `Studio::update_drag`): found again for where
    /// the pointer has taken it, a line of text would stop the window at
    /// every frame of the drag. They're found for where it lands when
    /// it's dropped and planned.
    pub fn satin_info(&self, ed: &Editor, i: usize) -> std::sync::Arc<SatinInfo> {
        let carried = self.drag.as_ref().filter(|d| {
            d.carried.contains(&i)
                && d.base
                    .shapes
                    .get(i)
                    .is_some_and(|b| b.uid == ed.doc.shapes[i].uid)
        });
        match carried {
            Some(d) => {
                let was = self.satin_info_of(ed, &d.base.shapes[i], d.base.rev());
                if d.m == crate::geom::IDENTITY {
                    was
                } else {
                    std::sync::Arc::new(was.through(d.m))
                }
            }
            None => self.satin_info_of(ed, &ed.doc.shapes[i], ed.doc.rev()),
        }
    }

    /// [`SatinInfo`] for `s`, an object of the document at revision `rev`.
    fn satin_info_of(&self, ed: &Editor, s: &Shape, rev: u64) -> std::sync::Arc<SatinInfo> {
        use std::hash::{Hash, Hasher};
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (s.uid, rev).hash(&mut h);
            s.satin_guides.hash(&mut h);
            s.params.hash_canonical(&mut h);
            // Moved without the SVG changing (a drag): the first point says so.
            let first = match &s.geometry {
                Geometry::Fill { rings, .. } => rings.first().and_then(|r| r.first()).copied(),
                Geometry::Stroke { lines, .. } => lines.first().and_then(|l| l.0.first()).copied(),
            };
            first.map(|p| (p.x.to_bits(), p.y.to_bits())).hash(&mut h);
            h.finish()
        };
        if let Some((k, v)) = &*ed.satin_memo.borrow()
            && *k == key
        {
            return v.clone();
        }
        let mut rails = Vec::new();
        let mut rungs = Vec::new();
        let mut widths = Vec::new();
        for r in crate::design::satin_rails(s)
            .iter()
            .filter_map(|r| r.as_ref().ok())
        {
            rails.push((r.a.clone(), r.b.clone()));
            rungs.extend(crate::stitch::satin::pairs(r, 25.0));
            widths.extend(
                crate::stitch::satin::pairs(r, 10.0)
                    .into_iter()
                    .map(|(a, b)| a.dist(b)),
            );
        }
        let mean_width = if widths.is_empty() {
            0.0
        } else {
            widths.iter().sum::<f64>() / widths.len() as f64 / 10.0
        };
        let info = std::sync::Arc::new(SatinInfo {
            rails,
            rungs,
            mean_width,
        });
        *ed.satin_memo.borrow_mut() = Some((key, info.clone()));
        info
    }
}



impl Workspace {
    pub fn drag_label(&self) -> Option<String> {
        let d = self.drag.as_ref()?;
        Some(match &d.mode {
            DragMode::Move => {
                let u = crate::editor::units::current();
                let sign = |v: f64| {
                    let n = u.number(u.amount(v));
                    if n.starts_with('-') {
                        n
                    } else {
                        format!("+{n}")
                    }
                };
                format!("{}, {} {}", sign(d.m[4]), sign(d.m[5]), u.suffix())
            }
            DragMode::Scale { bounds, .. } => crate::editor::units::fmt_size(
                bounds.width() * d.m[0].abs(),
                bounds.height() * d.m[3].abs(),
            ),
            DragMode::Rotate { .. } => {
                let angle = format!("{:.0}", d.m[1].atan2(d.m[0]).to_degrees());
                if d.copy {
                    tr!("{angle}° copy", angle = angle)
                } else {
                    format!("{angle}°")
                }
            }
        })
    }
}

impl Workspace {
    /// The selection over the stitches: the object under the pointer and
    /// the selected ones outlined, the Selection tool's box and guides,
    /// the box being dragged out (and what it would select), the size or
    /// angle a drag has come to, the selected paths' points, and the
    /// selected fill's angle or satin's rails. `clip`: what shows.
    pub fn draw_selection(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
        clip: Rect,
    ) {
        use crate::editor::canvas::{draw_outline, draw_rails};
        let accent = self.look.accent;
        for (i,s) in ed.doc.shapes.iter().enumerate() {
            if s.satin_guides.is_some() && !s.params.hidden()
                && (ed.dirty || ed.planner.pending || ed.design.per_shape.get(i).copied().unwrap_or(0)==0) {
                draw_outline(overlay,rect,clip,&self.view,s,Stroke::new(1.0,accent.gamma_multiply(0.6)));
            }
        }
        self.draw_satin_guides(ed,overlay,rect,accent);
        // (One that's still there: an edit can take the hovered object
        // away before the pointer next moves.)
        if let Some(shape) = self
            .hovered
            .filter(|&h| Some(h) != ed.sel_index())
            .and_then(|i| ed.doc.shapes.get(i))
        {
            draw_outline(overlay, rect, clip, &self.view, shape, Stroke::new(1.0, Color32::from_gray(60)));
        }
        for j in ed.sel_indices().into_iter().skip(1) {
            draw_outline(overlay, rect, clip, &self.view, &ed.doc.shapes[j], Stroke::new(1.2, accent));
        }
        if !self.window().playing
            && (self.tool == Tool::Select || self.direct_shape_box(ed))
        {
            self.draw_selection_box(ed, overlay, rect);
            self.draw_guides(overlay, rect);
        }
        // The selection box being dragged out, and what it would select.
        if let Some((a, b)) = self.marquee {
            // (Direct Selection's selects points: see `draw_point_editing`.)
            if self.tool != Tool::Direct {
                for i in self.in_box(ed, a, b) {
                    draw_outline(overlay, rect, clip, &self.view, &ed.doc.shapes[i], Stroke::new(1.2, accent));
                }
            }
            let r = Rect::from_two_pos(self.view.to_screen(rect, a), self.view.to_screen(rect, b));
            overlay.rect_filled(r, 0.0, accent.gamma_multiply(0.12));
            overlay.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Inside);
        }
        if let (Some(label), Some(pos)) = (self.drag_label(), input.interact_pointer_pos()) {
            overlay.marks.push(crate::editor::overlay::Mark::Label {
                at: pos + Vec2::new(14.0, 14.0),
                anchor: Align2::LEFT_TOP,
                text: label,
                size: 12.0,
                color: Color32::WHITE,
                fill: Color32::from_black_alpha(190),
                pad: Vec2::new(10.0, 6.0),
                radius: 4.0,
                keep_in: None,
            });
        }
        // The Selection tool shows the selected paths' points too (filled,
        // like Illustrator's and VectorCraft's), not while they're moving,
        // nor under a Distort & Transform window: they're the points of
        // the outline in the file, not of what it previews.
        if self.tool == Tool::Select
            && self.drag.is_none()
            && self.path_edit.drag.is_none()
            && !self.window().distorting
        {
            self.draw_selected_points(ed, overlay, rect, accent);
        }
        if let Some(i) = ed.sel_index()
            && self.window().hidden_text != Some(i)
        {
            draw_outline(overlay, rect, clip, &self.view, &ed.doc.shapes[i], Stroke::new(1.5, accent));
            let s = &ed.doc.shapes[i];
            if s.stitches.is_none() {
                match s.params.kind.unwrap_or(Kind::Fill) {
                    _ if sewn_at_an_angle(s) => self.draw_angle_indicator(ed, overlay, rect, i),
                    // (Not while typing into it: the rails of every letter
                    // would be found again at each keystroke.)
                    Kind::Satin if s.satin_guides.is_none()
                        && self.window().typing_uid != Some(s.uid)
                        && self.view_tools.stitch_edit.is_none()
                        && self.selected_satin_guides(ed) != Some(i) => {
                        if let Some(info) = self.satin_info_shown(ed, i) {
                            draw_rails(overlay, rect, &self.view, &info);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Path points being edited, with the point tools (and the Pen before
    /// it has begun a path), or the Selection tool's corners; the Direct
    /// Selection tool's guides.
    pub fn draw_point_editing(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) {
        if matches!(
            self.tool,
            Tool::Direct | Tool::Lasso | Tool::Anchor | Tool::AddAnchor | Tool::DeleteAnchor | Tool::Angle
        ) || (self.tool == Tool::Pen && self.view_tools.pen.is_empty())
        {
            self.draw_path_edit(ed, overlay, rect);
        } else if self.tool == Tool::Select {
            self.draw_select_corners(ed, overlay, rect);
        }
        if self.tool == Tool::Direct {
            if let Some((a, b)) = self.marquee {
                let mode = crate::editor::tools::lasso::Mode::of(input);
                self.draw_boxed_points(ed, overlay, rect, a, b, mode);
            }
            self.draw_guides(overlay, rect);
        }
    }
}

/// Whether `s` is sewn in rows at an angle the Fill Angle tool turns: a
/// fill, or a filled shape couched in zigzag rows.
pub fn sewn_at_an_angle(s: &Shape) -> bool {
    matches!(s.geometry, Geometry::Fill { .. })
        && match s.params.kind.unwrap_or(Kind::Fill) {
            Kind::Fill => true,
            Kind::Couching => {
                s.params.couching_fills()
                    && s.params.couching_order().sequence == crate::stitch::couching::Sequence::Zigzag
            }
            _ => false,
        }
}

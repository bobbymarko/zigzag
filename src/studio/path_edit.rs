//! Point-by-point editing, Illustrator-style. The Direct Selection tool (A)
//! drags anchors, handles and segments of the selected object; with the Pen
//! tool, clicking a selected object's outline adds a point, clicking a point
//! deletes it, and Option-clicking a point turns it between corner and smooth.
//! The Pen's group also has Add Anchor Point (+), Delete Anchor Point (-) and
//! the Anchor Point tool (Shift+C).
//! Every finished edit is one undo step, written into the SVG as path data.
//!
//! The tool's code is the editor's (`zigzag::editor::tools::path_edit`);
//! what's here is Direct Selection's keys, the studio's calls into it, and
//! its tests through the window.
//!
//! A fill's direction line (the line its rows follow, see
//! `Params::guide`) is edited with the same tools while its fill is
//! selected: it's handed out as one more subpath after the outline's own,
//! and kept with the object, not in its outline, when the edit is
//! committed. (As VectorCraft's Direct Selection edits a blend's spine or
//! the path of type on a path: a path that's an object's, but not its
//! outline.) The Fill Angle tool edits the line alone.
//!
//! So is the way the thread is sewn to the selected object from the one
//! before it (its connection: see `Params::via`): one more subpath, last
//! of all, whose two ends stay where the planner has them. The first
//! change to a connection the planner made keeps it with the object.

use crate::app::{Studio, Tool};
use crate::layout::DragMods;
use eframe::egui::{self, Key};
use std::sync::Arc;
use zigzag::bezier::{AnchorRef, BezPath, SubPath};
use zigzag::geom::P;
use zigzag::i18n::tr;
#[allow(unused_imports)]
pub use zigzag::editor::tools::path_edit::*;

impl Studio {
    /// Arrows nudge selected points, Esc deselects them. Delete goes
    /// through the same command as the Edit menu and custom shortcuts.
    pub fn direct_keys(&mut self, ctx: &egui::Context) -> bool {
        if !matches!(self.ws.tool, Tool::Direct | Tool::Angle)
            || ctx.egui_wants_keyboard_input()
            || self.ws.path_edit.drag.is_some()
            || self.ws.path_edit.selected.is_empty()
            // (The stitch-out bar with the keyboard: the arrows are its.)
            || crate::stitch_bar::has_keys(ctx)
        {
            return false;
        }
        let (esc, nudge) = ctx.input_mut(|i| {
            let esc = i.consume_key(egui::Modifiers::NONE, Key::Escape);
            let step = if i.modifiers.shift { 50.0 } else { 5.0 };
            let mut d = P::default();
            for (k, v) in [
                (Key::ArrowLeft, P::new(-step, 0.0)),
                (Key::ArrowRight, P::new(step, 0.0)),
                (Key::ArrowUp, P::new(0.0, -step)),
                (Key::ArrowDown, P::new(0.0, step)),
            ] {
                if i.consume_key(egui::Modifiers::NONE, k)
                    || i.consume_key(egui::Modifiers::SHIFT, k)
                {
                    d = d + v;
                }
            }
            (esc, d)
        });
        if esc {
            self.ws.path_edit.selected.clear();
            return true;
        }
        let Some(path) = self.editable_path() else {
            return false;
        };
        if nudge.len() > 0.0 {
            let mut path = (*path).clone();
            let mut moved = false;
            for &(s, k) in &self.ws.path_edit.selected {
                if self.locked(&path, (s, k)) {
                    continue;
                }
                let Some(a) = path.get_mut(s).and_then(|sp| sp.anchors.get_mut(k)) else {
                    continue;
                };
                a.p = a.p + nudge;
                a.h_in = a.h_in + nudge;
                a.h_out = a.h_out + nudge;
                moved = true;
            }
            if moved {
                // The temporary midpoint of a straight direction becomes a
                // smooth point when nudged, just as when dragged.
                if self.ws.path_edit.middle.is_some()
                    && let LineSlot::At(n) = self.ws.path_edit.line
                    && self.ws.path_edit.selected.as_slice() == [(n, 1)]
                    && let Some(sp) = path.get_mut(n)
                    && let [a, m, b] = sp.anchors.as_slice()
                {
                    *sp = zigzag::bezier::curvature_spline(
                        &[(a.p, false), (m.p, false), (b.p, false)], false,
                    );
                }
                self.commit_path(path, tr("Nudged points."));
                return true;
            }
        }
        false
    }

    /// `Workspace::has_editable_path` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub fn has_editable_path(&mut self) -> bool {
        self.tell_ws();
        let r = self.ws.has_editable_path(&mut self.ed);
        self.after_ws();
        r
    }

    /// `Workspace::editable_path` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub fn editable_path(&mut self) -> Option<Arc<BezPath>> {
        self.tell_ws();
        let r = self.ws.editable_path(&mut self.ed);
        self.after_ws();
        r
    }

    /// `Workspace::is_fill` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn is_fill(&self, i: usize) -> bool {
        self.tell_ws();
        let r = self.ws.is_fill(&self.ed, i);
        r
    }

    /// `Workspace::line_tools` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn line_tools(&self) -> bool {
        self.tell_ws();
        let r = self.ws.line_tools();
        r
    }

    /// `Workspace::route_of` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn route_of(&self, i: usize) -> Option<SubPath> {
        self.tell_ws();
        let r = self.ws.route_of(&self.ed, i);
        r
    }

    /// `Workspace::on_connection` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn on_connection(&self, q: P, tol: f64) -> Option<OnRoute> {
        self.tell_ws();
        let r = self.ws.on_connection(&self.ed, q, tol);
        r
    }

    /// `Workspace::edited_route` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn edited_route(&mut self) -> Option<usize> {
        self.tell_ws();
        let r = self.ws.edited_route(&mut self.ed);
        self.after_ws();
        r
    }

    /// `Workspace::locked` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    fn locked(&self, path: &BezPath, (s, k): AnchorRef) -> bool {
        self.tell_ws();
        let r = self.ws.locked(path, (s, k));
        r
    }

    /// `Workspace::commit_path` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn commit_path(&mut self, path: BezPath, what: &str) {
        self.tell_ws();
        self.ws.commit_path(&mut self.ed, path, what);
        self.after_ws();
    }

    /// `Workspace::cancel_point_drag` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn cancel_point_drag(&mut self) {
        self.tell_ws();
        self.ws.cancel_point_drag(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::delete_selected_points` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    pub(crate) fn delete_selected_points(&mut self) -> bool {
        self.tell_ws();
        let r = self.ws.delete_selected_points(&mut self.ed);
        self.after_ws();
        r
    }

}

impl Studio {
    // (What the tests reach point editing by, through the window.)
    /// `Workspace::corner_widgets` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn corner_widgets(&self) -> Vec<(zigzag::bezier::Corner, P)> {
        self.tell_ws();
        self.ws.corner_widgets(&self.ed)
    }

    /// `Workspace::begin_corner_drag` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn begin_corner_drag(&mut self, path: Arc<BezPath>, at: AnchorRef, q: P) {
        self.tell_ws();
        self.ws.begin_corner_drag(&mut self.ed, path, at, q);
        self.after_ws();
    }

    /// `Workspace::update_point_drag` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn update_point_drag(&mut self, q: P, mods: DragMods) {
        self.tell_ws();
        self.ws.update_point_drag(&mut self.ed, q, mods);
        self.after_ws();
    }

    /// `Workspace::end_point_drag` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn end_point_drag(&mut self) {
        self.tell_ws();
        self.ws.end_point_drag(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::over_point` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn over_point(&self, path: Option<&BezPath>, q: P, tol: f64) -> bool {
        self.tell_ws();
        self.ws.over_point(&self.ed, path, q, tol)
    }

    /// `Workspace::direct_hit` (in `zigzag::editor::tools::path_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn direct_hit(&self, path: Option<&BezPath>, q: P, tol: f64) -> Hit {
        self.tell_ws();
        self.ws.direct_hit(&self.ed, path, q, tol)
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use eframe::egui::{self, Color32, Key, Pos2, Rect, Stroke, Vec2};
    #[allow(unused_imports)]
    use zigzag::bezier::{self, AnchorRef, BezPath, LiveCorners, SubPath};
    #[allow(unused_imports)]
    use zigzag::params::Kind;
    #[allow(unused_imports)]
    use zigzag::svg::Geometry;
    #[allow(unused_imports)]
    use zigzag::{i18n::tr, tr, trn};
    use super::*;
    use crate::app::shape_bounds;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;
    use zigzag::document::Document;
    use zigzag::geom::{rotate_about, scale_about, translation};

    fn studio() -> Harness<'static, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        h.run_steps(4);
        h
    }

    fn screen(h: &Harness<'_, Studio>, p: P) -> Pos2 {
        h.state().ws.view.to_screen(h.state().ws.canvas_rect, p)
    }

    fn drag(h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for k in 1..=4 {
            h.hover_at(from + (to - from) * (k as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
    }

    fn click(h: &mut Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
    }

    fn sun(h: &Harness<'_, Studio>) -> usize {
        h.state().ed.names.iter().position(|n| n == "sun").unwrap()
    }

    /// Two squares side by side, Direct Selection in hand.
    fn squares() -> Harness<'static, Studio> {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="left" fill="#123456" d="M20 40 L40 40 L40 60 L20 60 Z"/>
          <path id="right" fill="#aa3456" d="M60 40 L80 40 L80 60 L60 60 Z"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut()
            .set_document(Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        h
    }

    /// The corners of the box round object `i`, grown by `by` units.
    fn grown(h: &Harness<'_, Studio>, i: usize, by: f64) -> (P, P) {
        let b = shape_bounds(&h.state().ed.doc.shapes[i]);
        (b.min - P::new(by, by), b.max + P::new(by, by))
    }

    fn drag_with(h: &mut Harness<'_, Studio>, m: egui::Modifiers, from: P, to: P) {
        h.event(egui::Event::ModifiersChanged(m));
        h.run_steps(1);
        let (from, to) = (screen(h, from), screen(h, to));
        drag(h, from, to);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
    }

    #[test]
    fn a_box_from_empty_canvas_picks_the_selected_objects_points() {
        let mut h = squares();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let view = h.state().ws.view.center;
        let none = egui::Modifiers::NONE;
        let (l, r) = (grown(&h, 0, 30.0), grown(&h, 1, 30.0));
        let mid = (l.0.y + l.1.y) / 2.0;
        // Round the tops of both: only the selected one's points.
        drag_with(&mut h, none, l.0, P::new(r.1.x, mid));
        assert_eq!(h.state().sel_indices(), vec![0]);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0), (0, 1)]);
        assert_eq!(h.state().ws.view.center, view, "the view stays");
        assert!(h.state().ws.marquee.is_none());
        // Shift adds, and what was picked stays.
        drag_with(&mut h, egui::Modifiers::SHIFT, P::new(l.0.x, l.1.y), P::new((l.0.x + l.1.x) / 2.0, mid));
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0), (0, 1), (0, 3)]);
        // Alt takes away.
        drag_with(&mut h, egui::Modifiers::ALT, l.0, P::new(l.1.x, mid));
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 3)]);
        // Round all of it: every point, not the object whole.
        drag_with(&mut h, none, l.0, l.1);
        assert_eq!(h.state().ws.path_edit.selected.len(), 4);
        // All taken away: the object is still the one selected.
        drag_with(&mut h, egui::Modifiers::ALT, l.0, l.1);
        assert!(h.state().ws.path_edit.selected.is_empty());
        assert_eq!(h.state().sel_indices(), vec![0]);
        assert!(h.state().ed.undo.is_empty(), "no selecting is an edit");
    }

    #[test]
    fn a_box_clear_of_the_selected_object_selects_as_the_lasso_does() {
        let mut h = squares();
        let none = egui::Modifiers::NONE;
        let (l, r) = (grown(&h, 0, 30.0), grown(&h, 1, 30.0));
        // Nothing selected, round part of one: it, with those points.
        drag_with(&mut h, none, l.0, P::new((l.0.x + l.1.x) / 2.0, l.1.y));
        assert_eq!(h.state().sel_indices(), vec![0]);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0), (0, 3)]);
        // Round the other alone: that one, with every point.
        drag_with(&mut h, none, r.1, r.0);
        assert_eq!(h.state().sel_indices(), vec![1]);
        assert_eq!(h.state().ws.path_edit.selected.len(), 4);
        // Shift, round the first: both, whole.
        drag_with(&mut h, egui::Modifiers::SHIFT, l.0, l.1);
        assert_eq!(h.state().sel_indices().len(), 2);
        assert!(h.state().ws.path_edit.selected.is_empty());
        // Round nothing: nothing.
        drag_with(&mut h, none, l.0 - P::new(0.0, 60.0), P::new(l.1.x, l.0.y - 10.0));
        assert!(h.state().sel_indices().is_empty());
    }

    #[test]
    fn command_drag_pulls_out_a_corners_handles_or_the_missing_one() {
        let mut h = squares();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let corner = |h: &mut Harness<'_, Studio>, k: usize| h.state_mut().editable_path().unwrap()[0].anchors[k];
        let at = corner(&mut h, 1).p;
        // A corner: both at once, one under the pointer and the other
        // opposite, and the point stays.
        let by = P::new(25.0, 60.0);
        drag_with(&mut h, egui::Modifiers::COMMAND, at, at + by);
        let a = corner(&mut h, 1);
        assert!(a.p.dist(at) < 0.01 && a.is_smooth(), "{a:?}");
        assert!(a.h_out.dist(at + by) < 1.0 && a.h_in.dist(at - by) < 1.0, "{a:?}");
        assert_eq!(h.state().ed.undo.len(), 1);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 1)], "its handles show");
        // With both it moves, as without the key.
        drag_with(&mut h, egui::Modifiers::COMMAND, at, at + P::new(20.0, -30.0));
        assert!(corner(&mut h, 1).p.dist(at) > 20.0);
        // A point missing one: that one, and the other stays as it is.
        let mut path = (*h.state_mut().editable_path().unwrap()).clone();
        let at = path[0].anchors[2].p;
        path[0].anchors[2].h_out = at + P::new(-50.0, 30.0);
        h.state_mut().commit_path(path, "Test");
        h.run_steps(2);
        let was = corner(&mut h, 2);
        assert!(was.has_handles() && was.h_in == was.p, "{was:?}");
        drag_with(&mut h, egui::Modifiers::COMMAND, at, at + P::new(40.0, -60.0));
        let a = corner(&mut h, 2);
        assert!(a.h_out.dist(was.h_out) < 0.01 && a.h_in.dist(at + P::new(40.0, -60.0)) < 1.0, "{a:?}");
        // Shift alone moves a corner at 45° as ever.
        let at = corner(&mut h, 3).p;
        drag_with(&mut h, egui::Modifiers::SHIFT, at, at + P::new(-41.0, 38.0));
        let c = corner(&mut h, 3);
        let d = c.p - at;
        assert!(!c.has_handles() && d.len() > 20.0 && (d.x + d.y).abs() < 0.1, "{c:?}");
        // On an object that isn't selected too.
        let at = h.state().ed.doc.edit_path(1).unwrap()[0].anchors[0].p;
        drag_with(&mut h, egui::Modifiers::COMMAND, at, at + P::new(60.0, -25.0));
        assert_eq!(h.state().sel_indices(), vec![1]);
        let a = corner(&mut h, 0);
        assert!(a.p.dist(at) < 0.01 && a.is_smooth(), "{a:?}");
    }

    #[test]
    fn command_click_switches_a_point_between_corner_and_curve() {
        let mut h = squares();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let command_click = |h: &mut Harness<'_, Studio>, at: P| {
            h.event(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
            h.run_steps(30);
            let at = screen(h, at);
            click(h, at);
            h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
            h.run_steps(1);
        };
        let at = h.state_mut().editable_path().unwrap()[0].anchors[1].p;
        command_click(&mut h, at);
        let a = h.state_mut().editable_path().unwrap()[0].anchors[1];
        assert!(a.is_smooth() && a.p.dist(at) < 0.01, "{a:?}");
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 1)], "its handles show");
        assert_eq!(h.state().ed.undo.len(), 1);
        command_click(&mut h, at);
        assert!(!h.state_mut().editable_path().unwrap()[0].anchors[1].has_handles());
        assert_eq!(h.state().ed.undo.len(), 2);
        // On an object that isn't selected: it's selected, and the point too.
        let at = h.state().ed.doc.edit_path(1).unwrap()[0].anchors[0].p;
        command_click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![1]);
        assert!(h.state_mut().editable_path().unwrap()[0].anchors[0].is_smooth());
        // A plain click only picks.
        let undo = h.state().ed.undo.len();
        let at = screen(&h, at);
        h.run_steps(30);
        click(&mut h, at);
        assert_eq!(h.state().ed.undo.len(), undo);
    }

    #[test]
    fn escape_calls_the_point_box_off_and_space_still_pans() {
        let mut h = squares();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let (lo, hi) = grown(&h, 0, 30.0);
        let (from, to) = (screen(&h, lo), screen(&h, hi));
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(2);
        assert!(h.state().ws.marquee.is_some());
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ws.marquee.is_none());
        h.drop_at(to);
        h.run_steps(3);
        assert_eq!(h.state().sel_indices(), vec![0]);
        assert!(h.state().ws.path_edit.selected.is_empty());
        let view = h.state().ws.view.center;
        h.key_down(Key::Space);
        h.run_steps(1);
        drag(&mut h, from, to);
        h.key_up(Key::Space);
        h.run_steps(2);
        assert_ne!(h.state().ws.view.center, view);
        assert!(h.state().ws.path_edit.selected.is_empty());
    }

    #[test]
    fn a_box_let_go_over_a_contours_center_is_finished() {
        use zigzag::stitch::contour::Follow;
        for tool in [Tool::Direct, Tool::Select] {
            let mut h = squares();
            h.state_mut().set_tool(tool);
            h.state_mut().set_selection(&[0]);
            let p = &mut h.state_mut().ed.doc.shapes[0].params;
            (p.kind, p.follow) = (Some(Kind::Contour), Some(Follow::Circle));
            h.run_steps(3);
            let (lo, hi) = grown(&h, 0, 30.0);
            let mid = P::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
            drag_with(&mut h, egui::Modifiers::NONE, lo, mid);
            assert!(h.state().ws.marquee.is_none(), "{tool:?}");
            assert_eq!(h.state().sel_indices(), vec![0], "{tool:?}");
            let picked: &[AnchorRef] = if tool == Tool::Direct { &[(0, 0)] } else { &[] };
            assert_eq!(h.state().ws.path_edit.selected, picked, "{tool:?}");
        }
    }

    #[test]
    fn space_pressed_in_the_middle_of_a_box_leaves_it_be() {
        for tool in [Tool::Direct, Tool::Select] {
            let mut h = squares();
            h.state_mut().set_tool(tool);
            h.state_mut().set_selection(&[0]);
            h.run_steps(2);
            let view = h.state().ws.view.center;
            let (lo, hi) = grown(&h, 0, 30.0);
            let (from, to) = (screen(&h, lo), screen(&h, hi));
            h.hover_at(from);
            h.run_steps(1);
            h.drag_at(from);
            h.run_steps(1);
            h.hover_at(from.lerp(to, 0.7));
            h.run_steps(2);
            assert!(h.state().ws.marquee.is_some(), "{tool:?}");
            h.key_down(Key::Space);
            h.run_steps(1);
            h.hover_at(to);
            h.run_steps(1);
            h.drop_at(to);
            h.run_steps(2);
            h.key_up(Key::Space);
            h.run_steps(2);
            assert!(!h.state().ws.has_active_gesture(), "{tool:?}");
            assert_eq!(h.state().ws.view.center, view, "{tool:?}: no pan");
            assert_eq!(h.state().sel_indices(), vec![0], "{tool:?}");
            let picked = if tool == Tool::Direct { 4 } else { 0 };
            assert_eq!(h.state().ws.path_edit.selected.len(), picked, "{tool:?}");
        }
    }

    #[test]
    fn a_box_takes_points_away_from_an_object_with_none_picked() {
        let mut h = squares();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let (lo, hi) = grown(&h, 0, 30.0);
        drag_with(&mut h, egui::Modifiers::ALT, lo, P::new(hi.x, (lo.y + hi.y) / 2.0));
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 2), (0, 3)], "the rest, as with the Lasso");
        assert_eq!(h.state().sel_indices(), vec![0]);
    }

    #[test]
    fn a_broken_out_column_is_picked_inside_and_its_rails_reshaped() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut()
            .set_document(Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        h.state_mut().set_selection(&[0]);
        h.state_mut().break_into_columns_selected();
        h.run_steps(3);
        let n = h.state().ed.doc.shapes.len();
        assert!(n >= 3, "{n} columns");
        // In the middle of a column, nowhere near its rails' lines: halfway
        // across it, halfway along. (Not the middle of its bounds, which a
        // column that turns a corner needn't cover.)
        let inside = match &h.state().ed.doc.shapes[0].geometry {
            Geometry::Stroke { lines, .. } if lines.len() >= 2 => {
                let mid = |l: &[P]| l[0].lerp(l[l.len() - 1], 0.5);
                mid(&lines[0].0).lerp(mid(&lines[1].0), 0.5)
            }
            _ => shape_bounds(&h.state().ed.doc.shapes[0]).center(),
        };
        let at = screen(&h, inside);
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        click(&mut h, at);
        assert_eq!(
            h.state().sel_indices(),
            (0..n).collect::<Vec<_>>(),
            "the group, as a group is"
        );
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![0], "the column itself");
        // Its rails are a few points each, to drag.
        let path = h.state_mut().editable_path().expect("its rails and rungs");
        assert!(
            path[0].anchors.len() <= 4 && path[1].anchors.len() <= 4,
            "{:?}",
            path.iter().map(|sp| sp.anchors.len()).collect::<Vec<_>>()
        );
        let a = path[0].anchors[0].p;
        let was = h.state().ed.doc.shapes.clone();
        let undo = h.state().ed.undo.len();
        let from = screen(&h, a);
        drag(&mut h, from, from + Vec2::new(30.0, 0.0));
        let now = &h.state().ed.doc.shapes;
        assert_ne!(
            format!("{:?}", now[0].geometry),
            format!("{:?}", was[0].geometry),
            "reshaped"
        );
        assert!(
            (1..n).all(|k| format!("{:?}", now[k].geometry) == format!("{:?}", was[k].geometry)),
            "the others as they were"
        );
        assert_eq!(now[0].params.rails, Some((1, 2)), "still two rails");
        assert_eq!(h.state().ed.undo.len(), undo + 1);
    }

    #[test]
    fn holding_delete_cannot_turn_an_anchor_edit_into_object_removal() {
        for key in [Key::Backspace, Key::Delete] {
            let mut h = studio();
            h.key_press(Key::A);
            h.run_steps(2);
            let i = sun(&h);
            h.state_mut().set_selection(&[i]);
            h.run_steps(2);
            let path = h.state_mut().editable_path().unwrap();
            let pt = screen(&h, path[0].anchors[0].p);
            click(&mut h, pt);
            let count = h.state().ed.doc.shapes.len();
            h.key_down(key);
            h.run_steps(2);
            assert_eq!(h.state_mut().editable_path().unwrap()[0].anchors.len(), 3);
            h.key_down(key);
            h.run_steps(2);
            assert_eq!(h.state().ed.doc.shapes.len(), count);
            h.key_up(key);
            h.run_steps(1);
            h.key_press(key);
            h.run_steps(2);
            assert_eq!(h.state().ed.doc.shapes.len(), count - 1);
        }
    }

    #[test]
    fn direct_selection_drags_a_point_and_its_handles() {
        let mut h = studio();
        h.key_press(Key::A);
        h.run_steps(1);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.run_steps(2);
        let path = h.state_mut().editable_path().expect("a circle is editable");
        assert_eq!(path[0].anchors.len(), 4);
        let b0 = shape_bounds(&h.state().ed.doc.shapes[i]);
        // The rightmost point, dragged 3 mm further right.
        let right = path[0]
            .anchors
            .iter()
            .max_by(|a, b| a.p.x.total_cmp(&b.p.x))
            .unwrap()
            .p;
        let from = screen(&h, right);
        let to = screen(&h, right + P::new(30.0, 0.0));
        drag(&mut h, from, to);
        let i = sun(&h);
        let b1 = shape_bounds(&h.state().ed.doc.shapes[i]);
        assert!(b1.max.x > b0.max.x + 25.0, "{} → {}", b0.max.x, b1.max.x);
        assert!((b1.min.x - b0.min.x).abs() < 0.5, "the other side stays");
        assert_eq!(h.state().ed.undo.len(), 1);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);

        // Its handle: drag it up; the point stays smooth.
        let path = h.state_mut().editable_path().unwrap();
        let (s, k) = h.state().ws.path_edit.selected[0];
        let a = path[s].anchors[k];
        let (from, to) = (
            screen(&h, a.h_out),
            screen(&h, a.h_out + P::new(0.0, -20.0)),
        );
        drag(&mut h, from, to);
        let path = h.state_mut().editable_path().unwrap();
        let a2 = path[s].anchors[k];
        assert!(a2.h_out != a.h_out && a2.is_smooth(), "{a2:?}");
        assert_eq!(h.state().ed.undo.len(), 2);

        // Delete removes the point.
        h.key_press(Key::Backspace);
        h.run_steps(3);
        assert_eq!(h.state_mut().editable_path().unwrap()[0].anchors.len(), 3);
        assert!(
            h.state().ed.doc.shapes.iter().any(|s| s.label.contains("sun")),
            "still there"
        );
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state_mut().editable_path().unwrap()[0].anchors.len(), 4);
    }

    #[test]
    fn the_pen_adds_and_deletes_points_on_the_selection() {
        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.key_press(Key::P);
        h.run_steps(2);
        let path = h.state_mut().editable_path().unwrap();
        let c = path[0].cubic(0, 1);
        let mid = bezier::cubic_at(&c, 0.5);
        let at = screen(&h, mid);
        click(&mut h, at);
        assert_eq!(
            h.state_mut().editable_path().unwrap()[0].anchors.len(),
            5,
            "added"
        );
        assert!(h.state().ws.view_tools.pen.is_empty(), "not a new drawing");
        click(&mut h, at);
        assert_eq!(
            h.state_mut().editable_path().unwrap()[0].anchors.len(),
            4,
            "deleted"
        );
    }

    #[test]
    fn the_pen_draws_curves() {
        let mut h = studio();
        h.state_mut().set_selection(&[]);
        h.key_press(Key::P);
        h.run_steps(1);
        let n = h.state().ed.doc.shapes.len();
        let r = h.state().ws.canvas_rect;
        let a = r.center() + Vec2::new(-200.0, 300.0);
        let b = r.center() + Vec2::new(200.0, 300.0);
        // Click-drag at the first point pulls out a handle: a curve.
        drag(&mut h, a, a + Vec2::new(0.0, 80.0));
        click(&mut h, b);
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        let path = h.state_mut().editable_path().unwrap();
        assert!(path[0].anchors[0].has_handles(), "{path:?}");
        let new = &h.state().ed.doc.shapes[h.state().sel_index().unwrap()];
        let bb = shape_bounds(new);
        let low = h.state().ws.view.to_design(r, a).y;
        assert!(bb.max.y > low + 10.0, "it bulges below the straight line");
        assert!(h.state().ed.doc.to_svg().unwrap().contains(" C"));
    }

    #[test]
    fn dragging_a_curved_segment_bends_it_under_the_pointer() {
        let mut h = studio();
        h.state_mut().prefs.smart_guides = false;
        h.key_press(Key::A);
        h.run_steps(1);
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.run_steps(2);
        let path = h.state_mut().editable_path().unwrap();
        let c = path[0].cubic(0, 1);
        let mid = bezier::cubic_at(&c, 0.5);
        let out = (mid - (c[0] + c[3]) * 0.5).norm() * 20.0;
        let (from, to) = (screen(&h, mid), screen(&h, mid + out));
        drag(&mut h, from, to);
        let after = h.state_mut().editable_path().unwrap();
        // The ends stay; the middle of the curve follows the pointer.
        assert_eq!(after[0].anchors[0].p, path[0].anchors[0].p);
        assert_eq!(after[0].anchors[1].p, path[0].anchors[1].p);
        let moved = bezier::cubic_at(&after[0].cubic(0, 1), 0.5);
        assert!(moved.dist(mid + out) < 2.0, "{moved:?} vs {:?}", mid + out);
        // Smooth points stay smooth.
        assert!(after[0].anchors[0].is_smooth() && after[0].anchors[1].is_smooth());
        assert_eq!(h.state().ed.undo.len(), 1, "one undo step");
    }

    /// Two short runs apart: the first's right end, dragged to just beside
    /// the second's left end, with `mods` held through the drag: where it
    /// lands, the anchor it was dragged beside, the pointer, and where it was.
    fn drag_beside_neighbour(
        free_key: Option<&str>, mods: egui::Modifiers, key: Option<Key>, off: Vec2,
    ) -> (P, P, P, P) {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="a" fill="none" stroke="#000" d="M20 50 L40 50"/>
          <path id="b" fill="none" stroke="#000" d="M60 30 L80 30"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(Document::from_svg(svg, "t", None).unwrap());
        h.state_mut().prefs.smart_guides = true;
        if let Some(k) = free_key {
            h.state_mut().prefs.shortcuts.insert(crate::shortcuts::FreeKey::ID.into(), k.into());
        }
        h.run_steps(3);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let end = h.state_mut().editable_path().unwrap()[0].anchors[1].p;
        let other = h.state().ed.doc.edit_path(1).unwrap()[0].anchors[0].p;
        let from = screen(&h, end);
        let to = screen(&h, other) + off;
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.event(egui::Event::ModifiersChanged(mods));
        if let Some(key) = key {
            h.key_down(key);
        }
        for k in 1..=4 {
            h.hover_at(from + (to - from) * (k as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        if let Some(key) = key {
            h.key_up(key);
        }
        h.run_steps(1);
        let landed = h.state().ed.doc.edit_path(0).unwrap()[0].anchors[1].p;
        let pointer = h.state().ws.view.to_design(h.state().ws.canvas_rect, to);
        (landed, other, pointer, end)
    }

    #[test]
    fn a_dragged_point_snaps_onto_a_neighbour_unless_alt_frees_it() {
        let off = Vec2::new(3.0, -2.0);
        let (landed, other, ..) = drag_beside_neighbour(None, egui::Modifiers::NONE, None, off);
        assert!(landed.dist(other) < 1e-6, "snapped: {landed:?} vs {other:?}");
        let (landed, other, pointer, _) = drag_beside_neighbour(None, egui::Modifiers::ALT, None, off);
        // (As written to the SVG: a hundredth of a unit, a thousandth of a mm.)
        assert!(landed.dist(pointer) < 0.05, "under the pointer: {landed:?} vs {pointer:?}");
        assert!(landed.dist(other) > 1.0, "not on the neighbour");
        // With no key chosen, Alt frees nothing.
        let (landed, other, ..) = drag_beside_neighbour(Some(""), egui::Modifiers::ALT, None, off);
        assert!(landed.dist(other) < 1e-6, "snapped: {landed:?} vs {other:?}");
        // Another key chosen: it frees the point, and Alt doesn't.
        let (landed, other, pointer, _) = drag_beside_neighbour(Some("F5"), egui::Modifiers::NONE, Some(Key::F5), off);
        assert!(landed.dist(pointer) < 0.05 && landed.dist(other) > 1.0, "freed by F5: {landed:?}");
        let (landed, other, ..) = drag_beside_neighbour(Some("F5"), egui::Modifiers::ALT, None, off);
        assert!(landed.dist(other) < 1e-6, "Alt isn't the key now: {landed:?}");
    }

    #[test]
    fn alt_and_shift_keep_a_freed_point_at_45_degrees() {
        // (Well off the 45° line through the neighbour, where the pointer is.)
        let (landed, other, pointer, from) =
            drag_beside_neighbour(None, egui::Modifiers::ALT | egui::Modifiers::SHIFT, None, Vec2::new(6.0, 14.0));
        assert!(landed.dist(other) > 1.0, "not on the neighbour");
        let d = landed - from;
        let steps = (d.y.atan2(d.x).to_degrees() / 45.0).round() * 45.0;
        assert!((d.y.atan2(d.x).to_degrees() - steps).abs() < 0.01, "{d:?}");
        assert!(landed.dist(pointer) > 0.5, "kept to the angle, not the pointer");
    }

    fn square() -> Harness<'static, Studio> {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="sq" x="20" y="20" width="60" height="60" fill="#c00"/></svg>"##;
        let doc = Document::from_svg(svg, "sq", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h
    }

    #[test]
    fn dragging_a_corner_widget_rounds_the_corners() {
        let mut h = square();
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let widgets = widgets(&mut h);
        assert_eq!(widgets.len(), 4, "a widget in every corner");
        let (c, w) = widgets[0];
        // Drag it 5 mm further into the corner, along the bisector.
        let inward = (c.u + c.v).norm() * 50.0;
        let (from, to) = (screen(&h, w), screen(&h, w + inward));
        drag(&mut h, from, to);
        let after = h.state_mut().editable_path().unwrap();
        assert_eq!(after[0].anchors.len(), 8, "all four corners cut");
        assert!(
            bezier::path_corners(&after).is_empty(),
            "no sharp corners left"
        );
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    /// The corner widgets showing on the selected object.
    fn widgets(h: &mut Harness<'_, Studio>) -> Vec<(bezier::Corner, P)> {
        h.state_mut().editable_path().unwrap();
        h.state().corner_widgets()
    }

    /// The radius each corner of object `i` is rounded with, in anchor order.
    fn radii(h: &Harness<'_, Studio>, i: usize) -> Vec<f64> {
        h.state().ed.doc.live_corners(i).unwrap().radii.concat()
    }

    /// How far the nearest stitch is from `p`.
    fn nearest_stitch(h: &Harness<'_, Studio>, p: P) -> f64 {
        h.state()
            .ed.design
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| &r.pts)
            .map(|q| q.dist(p))
            .fold(f64::INFINITY, f64::min)
    }

    fn ring_len(h: &Harness<'_, Studio>, i: usize) -> usize {
        match &h.state().ed.doc.shapes[i].geometry {
            Geometry::Fill { rings, .. } => rings[0].len(),
            Geometry::Stroke { lines, .. } => lines[0].0.len(),
        }
    }

    const NO_MODS: DragMods = DragMods {
        shift: false,
        alt: false,
        snap: false,
        tol: 0.0,
    };

    /// A drag of the widget at `at` by `by` along its corner's bisector
    /// (towards the middle of the shape when positive), in design units.
    fn pull(h: &mut Harness<'_, Studio>, (c, at): (bezier::Corner, P), by: f64) {
        let (from, to) = (screen(h, at), screen(h, at + (c.u + c.v).norm() * by));
        drag(h, from, to);
    }

    #[test]
    fn shallow_joins_on_a_satin_border_are_not_corner_handles() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <path id="edge_satin" fill="none" stroke="#198874" stroke-width="2"
                d="M20 30 L40 29 L60 29 L80 30 L80 70 L20 70 Z"/>
        </svg>"##;
        let mut doc = Document::from_svg(svg, "edge", None).unwrap();
        let mut live = doc.live_corners(0).unwrap();
        // The two shallow turns already have live radii from an earlier edit.
        live.set_radius((0, 1), 60.0);
        live.set_radius((0, 2), 60.0);
        doc.set_live_corners(0, &live).unwrap();
        let mut h = square();
        h.state_mut().set_document(doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        for tool in [Tool::Direct, Tool::Select] {
            h.state_mut().set_tool(tool);
            let w = widgets(&mut h);
            let points: Vec<_> = w.iter().map(|(c, _)| c.at_ref.1).collect();
            assert_eq!(points, [0, 3, 4, 5]);
        }
        let before = radii(&h, 0);
        let w = widgets(&mut h);
        pull(&mut h, w[2], 50.0);
        let r = radii(&h, 0);
        assert!((r[4] - 50.0 / 2f64.sqrt()).abs() < 0.5);
        assert_eq!(r[1..3], before[1..3], "the shallow joins stay as drawn");
        assert!(r.iter().all(|&r| r > 0.0));
    }

    #[test]
    fn a_faceted_curve_has_no_corner_widgets_even_zoomed_in() {
        let mut h = square();
        let mut live = LiveCorners::plain(bezier::polygon(P::default(), 130.0, 60, 0.0));
        for radius in [0.0, 23.0] {
            live.radii[0].fill(radius);
            h.state_mut()
                .structural(|d| d.set_live_corners(0, &live))
                .unwrap();
            h.state_mut().set_selection(&[0]);
            h.state_mut().ws.view.scale = 80.0;
            assert!(widgets(&mut h).is_empty());
        }
    }

    #[test]
    fn a_quick_corner_drag_uses_the_first_move_and_release() {
        for tool in [Tool::Select, Tool::Direct] {
            let mut h = square();
            h.state_mut().set_tool(tool);
            h.state_mut().set_selection(&[0]);
            h.run_steps(2);
            let (c, at) = widgets(&mut h)[0];
            let from = screen(&h, at);
            let to = screen(&h, at + (c.u + c.v).norm() * 80.0);
            h.hover_at(from);
            h.run_steps(1);
            h.drag_at(from);
            h.run_steps(1);
            h.hover_at(from + (to - from) * 0.5);
            h.run_steps(1);
            assert!(ring_len(&h, 0) > 4, "preview on the first movement");
            h.drop_at(to);
            h.run_steps(3);
            assert_eq!(h.state().ed.undo.len(), 1);
            for r in radii(&h, 0) {
                assert!((r - 80.0 / 2f64.sqrt()).abs() < 0.5, "radius at release: {r}");
            }
        }
    }

    #[test]
    fn a_corner_swipe_can_be_cancelled_or_finished_in_one_frame() {
        use zigzag::editor::touch::{Kind, Phase, Touches};

        let mut h = square();
        let s = h.state_mut();
        s.set_selection(&[0]);
        s.tell_ws();
        let mut window = s.ws.window();
        window.touch = true;
        s.ws.set_window(window);
        s.ws.editable_path(&mut s.ed).unwrap();
        let (c, at) = s.ws.corner_widgets(&s.ed)[0];
        let rect = s.ws.canvas_rect;
        let from = s.ws.view.to_screen(rect, at);
        let to = s.ws.view.to_screen(rect, at + (c.u + c.v).norm() * 50.0);
        let mut touches = Touches::default();
        let frame = |s: &mut Studio, touches: &mut Touches, time| {
            let input = touches.frame(rect, time, Default::default());
            assert!(s.ws.corners_canvas(&mut s.ed, &input, rect, NO_MODS));
        };
        touches.event(Kind::Finger, Phase::Began, from, 0.0);
        touches.event(Kind::Finger, Phase::Moved, to, 0.1);
        frame(s, &mut touches, 0.1);
        assert!(flat(&s.ed.doc.shapes[0]).len() > 4);
        touches.event(Kind::Finger, Phase::Cancelled, to, 0.2);
        frame(s, &mut touches, 0.2);
        assert!(s.ws.path_edit.drag.is_none());
        assert!(s.ed.undo.is_empty());
        assert_eq!(flat(&s.ed.doc.shapes[0]).len(), 4);

        touches.event(Kind::Finger, Phase::Began, from, 1.0);
        touches.event(Kind::Finger, Phase::Ended, to, 1.01);
        frame(s, &mut touches, 1.01);
        assert!(s.ws.path_edit.drag.is_none());
        assert_eq!(s.ed.undo.len(), 1);
        assert!(flat(&s.ed.doc.shapes[0]).len() > 4);
    }

    #[test]
    fn the_selection_tool_rounds_every_corner_from_one_widget() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Select);
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4, "a widget in every corner");
        let (c, at) = w[0];
        assert!(nearest_stitch(&h, c.at) < 8.0, "stitches reach the corner");
        // 5 mm further into the corner, along the bisector.
        let inward = (c.u + c.v).norm() * 50.0;
        let (from, to) = (screen(&h, at), screen(&h, at + inward));
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + (to - from) * 0.5);
        h.run_steps(2);
        // Halfway: the shape and its stitches show it, the SVG waits.
        assert!(h.state().ws.path_edit.drag.is_some());
        assert!(ring_len(&h, 0) > 4, "the shape previews the rounds");
        assert!(!h.state().ed.dirty, "and its stitches are planned from it");
        assert!(nearest_stitch(&h, c.at) > 3.0, "they've left the corner");
        assert!(h.state().ed.undo.is_empty(), "nothing committed yet");
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 4);
        assert!(h.state().ws.path_edit.drag.as_ref().unwrap().radius.unwrap() > 10.0);
        // Held still, nothing is planned again.
        let plans = h.state().ed.replans;
        h.run_steps(3);
        assert_eq!(h.state().ed.replans, plans, "no plan per frame held");
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
        let after = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(after[0].anchors.len(), 8, "all four corners cut");
        assert!(bezier::path_corners(&after).is_empty());
        // Each cut starts 3.5 mm (50 / √2) along its side.
        let r = 50.0 / 2f64.sqrt();
        assert!(
            after[0]
                .anchors
                .iter()
                .any(|a| a.p.dist(c.at + c.u * r) < 0.5),
            "{after:?}"
        );
        assert_eq!(h.state().ed.undo.len(), 1, "one undo step");
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(h.state().sel_index(), Some(0), "still selected");
        // Undo: square again, in the SVG and in the shape.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 4);
        assert_eq!(ring_len(&h, 0), 4);
        assert!(nearest_stitch(&h, c.at) < 8.0);
    }

    #[test]
    fn rounded_corners_keep_their_widgets_and_round_more_or_less() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let w = widgets(&mut h);
        pull(&mut h, w[0], 50.0);
        let r = 50.0 / 2f64.sqrt();
        for got in radii(&h, 0) {
            assert!((got - r).abs() < 0.5, "{got} for {r}");
        }
        // At 6 points/mm the 3.5 mm round is small enough for the widget
        // to sit at its centre (about 21 points from the arc).
        h.state_mut().ws.view.scale = 6.0;
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4, "a rounded corner keeps its widget");
        let (c, at) = w[0];
        let centre = c.at + (c.u + c.v).norm() * (r * 2f64.sqrt());
        assert!(at.dist(centre) < 1.0, "{at:?} vs {centre:?}");
        // Further in: rounder, from the radius they had.
        pull(&mut h, w[0], 30.0);
        let more = r + 30.0 / 2f64.sqrt();
        for got in radii(&h, 0) {
            assert!((got - more).abs() < 0.5, "{got} for {more}");
        }
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 8);
        assert_eq!(h.state().ed.undo.len(), 2);
        // Back out past the corner: sharp again, a plain square.
        let w = widgets(&mut h);
        pull(&mut h, w[2], -200.0);
        assert_eq!(radii(&h, 0), vec![0.0; 4]);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 4);
        assert!(!h.state().ed.doc.to_svg().unwrap().contains("data-tl-corners"));
        assert_eq!(widgets(&mut h).len(), 4);
        assert_eq!(h.state().ed.undo.len(), 3);
        // As far in as it goes: each corner takes half its sides, no more.
        let w = widgets(&mut h);
        pull(&mut h, w[0], 2000.0);
        for got in radii(&h, 0) {
            assert!((got - 300.0).abs() < 0.5, "{got}");
        }
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4, "a circle now, still four corners");
        // Each handle stays near its arc and can be picked independently,
        // even though all four arcs have the same centre.
        for &(c, at) in &w {
            let s = h.state();
            assert_eq!(s.ws.corner_at(&s.ed, at), Some(c.at_ref));
            let gap = (300.0 - at.len()) * s.ws.view.scale as f64 / 10.0;
            assert!((WIDGET_CLEAR_PX - 0.1..=2.0 * WIDGET_CLEAR_PX + 0.1).contains(&gap));
        }
        let on = screen(&h, w[2].1);
        click(&mut h, on);
        pull(&mut h, w[2], -50.0);
        let r = radii(&h, 0);
        assert!(r[2] < 270.0 && r[0] > 299.0);
    }

    #[test]
    fn live_corners_come_back_from_the_file_and_follow_the_shape() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let w = widgets(&mut h);
        pull(&mut h, w[0], 50.0);
        let r = 50.0 / 2f64.sqrt();
        // Saved and opened again.
        let svg = h.state().ed.doc.to_svg().unwrap();
        let again = Document::from_svg(&svg, "sq", None).unwrap();
        let live = again.live_corners(0).unwrap();
        assert_eq!(live.base[0].anchors.len(), 4);
        assert!(
            live.radii[0].iter().all(|x| (x - r).abs() < 0.5),
            "{live:?}"
        );
        // Moved, turned and scaled evenly, they're the same corners.
        let s = h.state_mut();
        s.transform_selected(translation(P::new(40.0, -25.0)), "Moved");
        s.transform_selected(rotate_about(P::new(0.0, 0.0), 30.0), "Rotated");
        s.transform_selected(scale_about(P::new(0.0, 0.0), 0.5, 0.5), "Resized");
        h.run_steps(2);
        for got in radii(&h, 0) {
            assert!((got - r / 2.0).abs() < 0.3, "{got}");
        }
        assert_eq!(widgets(&mut h).len(), 4);
        // A copy has them too.
        h.state_mut().run_action(crate::commands::Action::Duplicate);
        h.run_steps(2);
        let copy = h.state().sel_index().unwrap();
        assert_ne!(copy, 0);
        assert!(radii(&h, copy).iter().all(|x| (x - r / 2.0).abs() < 0.3));
        // Stretched, its corners stay round (not squashed with it), and
        // live: the outline is the stretched one, cut again.
        let was = bezier::bounds(&h.state().ed.doc.live_corners(copy).unwrap().base);
        h.state_mut()
            .transform_selected(scale_about(P::new(0.0, 0.0), 2.0, 1.0), "Resized");
        h.run_steps(2);
        let i = h.state().sel_index().unwrap();
        let live = h.state().ed.doc.live_corners(i).unwrap();
        let b = bezier::bounds(&live.base);
        assert!((b.width() - was.width() * 2.0).abs() < 0.5, "{b:?}");
        assert!((b.height() - was.height()).abs() < 0.5, "{b:?}");
        let want = r / 2.0 * 2f64.sqrt();
        assert!(
            live.radii[0].iter().all(|x| (x - want).abs() < 0.3),
            "{live:?}"
        );
        let drawn = h.state().ed.doc.edit_path(i).unwrap();
        assert_eq!(drawn[0].anchors.len(), 8);
        let corner = live.base[0].anchors[0].p;
        let near: Vec<f64> = drawn[0]
            .anchors
            .iter()
            .map(|a| a.p.dist(corner))
            .filter(|d| *d < want * 1.5)
            .collect();
        assert_eq!(near.len(), 2, "{near:?}");
        assert!(
            (near[0] - near[1]).abs() < 0.05,
            "a round, not an oval: {near:?}"
        );
        assert_eq!(widgets(&mut h).len(), 4);
        // A path whose points were edited some other way is a plain path,
        // its rounds ordinary points.
        h.state_mut().set_selection(&[0]);
        let mut path = h.state().ed.doc.edit_path(0).unwrap();
        path[0].anchors[0].p.x += 5.0;
        h.state_mut().structural(|d| d.set_path(0, &path)).unwrap();
        h.run_steps(2);
        assert_eq!(radii(&h, 0), vec![0.0; 8]);
        let svg = h.state().ed.doc.to_svg().unwrap();
        assert_eq!(svg.matches("data-tl-corners").count(), 1, "the copy's");
    }

    /// The square with every corner rounded by `r`, under Direct Selection.
    fn rounded(r: f64) -> Harness<'static, Studio> {
        let mut h = square();
        h.state_mut()
            .structural(|d| {
                let mut live = d.live_corners(0)?;
                live.radii[0] = vec![r; 4];
                d.set_live_corners(0, &live)
            })
            .unwrap();
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        h
    }

    #[test]
    fn a_moved_point_keeps_the_corners_live() {
        let mut h = rounded(40.0);
        let undo = h.state().ed.undo.len();
        let was = h.state().ed.doc.live_corners(0).unwrap();
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(path[0].anchors.len(), 8);
        // One of the first corner's two points, dragged out: the corner
        // goes along, round as ever, shown so as it goes.
        let k = (0..8).find(|&k| path[0].anchors[k].p.dist(was.base[0].anchors[0].p) < 41.0).unwrap();
        let by = P::new(-60.0, -35.0);
        let (from, to) = (screen(&h, path[0].anchors[k].p), screen(&h, path[0].anchors[k].p + by));
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for n in 1..=4 {
            h.hover_at(from + (to - from) * (n as f32 / 4.0));
            h.run_steps(1);
        }
        let shown = h.state().ws.path_edit.drag.as_ref().unwrap().path.clone();
        h.drop_at(to);
        h.run_steps(3);
        let s = h.state();
        assert_eq!(s.ed.undo.len(), undo + 1);
        let live = s.ed.doc.live_corners(0).unwrap();
        for (r, w) in live.radii[0].iter().zip(&was.radii[0]) {
            assert!((r - w).abs() < 0.05, "{live:?}");
        }
        let d = live.base[0].anchors[0].p - was.base[0].anchors[0].p;
        assert!(d.dist(by) < 6.0, "the corner moved by {d:?}");
        for n in 1..4 {
            assert!(live.base[0].anchors[n].p.dist(was.base[0].anchors[n].p) < 0.05, "{n} stayed");
        }
        let drawn = s.ed.doc.edit_path(0).unwrap();
        assert_eq!(drawn[0].anchors.len(), 8);
        for (a, b) in shown[0].anchors.iter().zip(&drawn[0].anchors) {
            assert!(a.p.dist(b.p) < 0.05, "what it showed is what it left");
        }
        assert_eq!(h.state().ws.path_edit.selected.len(), 2, "both the corner's points are picked");
        h.state_mut().ws.path_edit.selected.clear();
        assert_eq!(widgets(&mut h).len(), 4);
        // The arrow keys move it too, and a saved file has them all.
        h.state_mut().ws.path_edit.selected = vec![(0, k)];
        let base = h.state().ed.doc.live_corners(0).unwrap().base[0].anchors[0].p;
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        let d = h.state().ed.doc.live_corners(0).unwrap().base[0].anchors[0].p - base;
        assert!((d.x - 5.0).abs() < 0.05 && d.y.abs() < 0.05, "{d:?}");
        let svg = h.state().ed.doc.to_svg().unwrap();
        let live = Document::from_svg(&svg, "sq", None).unwrap().live_corners(0).unwrap();
        assert!(live.radii[0].iter().all(|r| (r - 40.0).abs() < 0.05), "{live:?}");
        // Undone, it's the square it was.
        h.state_mut().apply_history(crate::app::History::Undo);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap(), path);
    }

    #[test]
    fn points_added_and_deleted_keep_the_other_corners_live() {
        let mut h = rounded(40.0);
        let was = h.state().ed.doc.live_corners(0).unwrap();
        let (a, b) = (was.base[0].anchors[0].p, was.base[0].anchors[1].p);
        // The Add Anchor tool in the middle of a side.
        h.state_mut().set_tool(Tool::AddAnchor);
        h.run_steps(2);
        let at = screen(&h, a.lerp(b, 0.4));
        click(&mut h, at);
        let live = h.state().ed.doc.live_corners(0).unwrap();
        assert_eq!(live.base[0].anchors.len(), 5, "{}", h.state().ws.status);
        assert_eq!(live.radii[0].iter().filter(|r| (**r - 40.0).abs() < 0.05).count(), 4);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1, "the new point is picked");
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 9);
        // Delete takes it away again.
        let new = h.state().ws.path_edit.selected.clone();
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(1);
        h.state_mut().ws.path_edit.selected = new;
        assert!(h.state_mut().delete_selected_points());
        h.run_steps(2);
        let live = h.state().ed.doc.live_corners(0).unwrap();
        assert_eq!((live.base[0].anchors.len(), live.is_plain()), (4, false));
        // One point of a round: the corner goes, the other three stay.
        h.state_mut().editable_path();
        h.state_mut().ws.path_edit.selected = vec![(0, 0)];
        assert!(h.state_mut().delete_selected_points());
        h.run_steps(2);
        let live = h.state().ed.doc.live_corners(0).unwrap();
        assert_eq!(live.base[0].anchors.len(), 3);
        assert!(live.radii[0].iter().all(|r| (r - 40.0).abs() < 0.05), "{live:?}");
    }

    #[test]
    fn bending_a_round_makes_its_corners_ordinary_points() {
        let mut h = rounded(40.0);
        let mut path = (*h.state_mut().editable_path().unwrap()).clone();
        let a = &mut path[0].anchors[0];
        let h_in = a.h_in;
        a.h_out = a.h_out + P::new(3.0, 9.0);
        a.h_in = h_in + P::new(2.0, -5.0);
        let want = path.clone();
        h.state_mut().commit_path(path, "Reshaped the curve.");
        h.run_steps(2);
        assert!(h.state().ed.doc.live_corners(0).unwrap().is_plain());
        let now = h.state().ed.doc.edit_path(0).unwrap();
        for (a, b) in now[0].anchors.iter().zip(&want[0].anchors) {
            assert!(a.p.dist(b.p) < 0.05 && a.h_out.dist(b.h_out) < 0.05);
        }
    }

    #[test]
    fn a_path_changed_behind_its_corners_is_a_plain_path() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let w = widgets(&mut h);
        pull(&mut h, w[0], 50.0);
        // Another program rewrote the path and kept the attribute.
        let svg = h.state().ed.doc.to_svg().unwrap();
        assert!(svg.contains("data-tl-corners"));
        let d = svg
            .split(" d=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let other = svg.replace(d, "M 20 20 L 80 20 L 80 80 L 30 80 Z");
        let doc = Document::from_svg(&other, "sq", None).unwrap();
        let live = doc.live_corners(0).unwrap();
        assert!(live.is_plain(), "what's kept is for another outline");
        assert_eq!(live.base, doc.edit_path(0).unwrap());
    }

    #[test]
    fn a_clicked_widget_rounds_its_corner_alone() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let w = widgets(&mut h);
        let (c, at) = w[1];
        // A click picks the corner; every widget still shows.
        let on = screen(&h, at);
        click(&mut h, on);
        assert_eq!(h.state().ws.path_edit.selected, vec![c.at_ref]);
        assert_eq!(widgets(&mut h).len(), 4);
        assert!(h.state().ed.undo.is_empty(), "a click changes nothing");
        assert_eq!(h.state().sel_index(), Some(0));
        pull(&mut h, w[1], 50.0);
        let after = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(after[0].anchors.len(), 5, "one corner cut");
        let r = 50.0 / 2f64.sqrt();
        let got = radii(&h, 0);
        assert!((got[1] - r).abs() < 0.5 && got[0] + got[2] + got[3] == 0.0);
        assert_eq!(h.state().ed.undo.len(), 1);
        // It stays picked: the next drag is its own again.
        assert_eq!(h.state().ws.path_edit.selected, vec![c.at_ref]);
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4);
        pull(&mut h, w[1], 20.0);
        let got = radii(&h, 0);
        assert!(got[1] > r + 10.0 && got[0] + got[2] + got[3] == 0.0);

        // With one picked, a drag on another's widget rounds that one.
        pull(&mut h, w[3], 30.0);
        let now = radii(&h, 0);
        assert!((now[3] - 30.0 / 2f64.sqrt()).abs() < 0.5, "{now:?}");
        assert_eq!((now[0], now[1], now[2]), (0.0, got[1], 0.0));
        assert_eq!(h.state().ws.path_edit.selected, vec![w[3].0.at_ref]);

        // Shift-click picks another as well; again lets go of it.
        let w = widgets(&mut h);
        let on = screen(&h, w[0].1);
        let shift_click = |h: &mut Harness<'_, Studio>, at: Pos2| {
            h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
            click(h, at);
            h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
            h.run_steps(1);
        };
        shift_click(&mut h, on);
        assert_eq!(
            h.state().ws.path_edit.selected,
            vec![w[3].0.at_ref, w[0].0.at_ref]
        );
        // Both round together, to the radius of the one dragged.
        pull(&mut h, w[0], 40.0);
        let now = radii(&h, 0);
        assert!((now[0] - 40.0 / 2f64.sqrt()).abs() < 0.5, "{now:?}");
        assert!((now[3] - now[0]).abs() < 1e-6, "{now:?}");
        assert_eq!((now[1], now[2]), (got[1], 0.0));

        // A click on the only one picked lets go of it; so does a click
        // on the shape, and deselecting.
        let w = widgets(&mut h);
        let on = screen(&h, w[2].1);
        click(&mut h, on);
        assert_eq!(h.state().ws.path_edit.selected, vec![w[2].0.at_ref]);
        click(&mut h, on);
        assert!(h.state().ws.path_edit.selected.is_empty());
        click(&mut h, on);
        let middle = screen(&h, P::new(0.0, 0.0));
        click(&mut h, middle);
        assert!(h.state().ws.path_edit.selected.is_empty());
        assert_eq!(h.state().sel_index(), Some(0));
        click(&mut h, on);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        assert!(h.state().ws.path_edit.selected.is_empty());
        // None picked: every corner takes the radius of the one dragged.
        let w = widgets(&mut h);
        pull(&mut h, w[2], 60.0);
        let now = radii(&h, 0);
        assert!(now.iter().all(|x| (x - 60.0 / 2f64.sqrt()).abs() < 0.5));
    }

    #[test]
    fn a_widget_pressed_and_held_rounds_nothing() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let (c, at) = widgets(&mut h)[0];
        let path = h.state_mut().editable_path().unwrap();
        // A hair of drift (under three pixels on screen), then let go.
        let px = 10.0 / h.state().ws.view.scale as f64;
        let s = h.state_mut();
        s.begin_corner_drag(path, c.at_ref, at);
        s.update_point_drag(at + (c.u + c.v).norm() * (2.0 * px), NO_MODS);
        assert!(s.ws.path_edit.drag.as_ref().unwrap().radius.is_none());
        s.end_point_drag();
        assert!(s.ed.undo.is_empty());
        assert_eq!(ring_len(&h, 0), 4);
        assert_eq!(widgets(&mut h).len(), 4);
    }

    #[test]
    fn a_big_designs_corner_drag_leaves_planning_to_the_release() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let (c, at) = widgets(&mut h)[0];
        let path = h.state_mut().editable_path().unwrap();
        let s = h.state_mut();
        // As after a slow plan: the worker's from now on.
        s.ed.planner.slow = true;
        let plans = s.ed.replans;
        s.begin_corner_drag(path, c.at_ref, at);
        s.update_point_drag(at + (c.u + c.v).norm() * 50.0, NO_MODS);
        s.update_point_drag(at + (c.u + c.v).norm() * 60.0, NO_MODS);
        assert_eq!(s.ed.replans, plans, "no plan while it's dragged");
        assert!(!s.ed.dirty, "and none asked of the worker at every move");
        assert!(ring_len(&h, 0) > 4, "the outline follows");
        let s = h.state_mut();
        s.end_point_drag();
        assert!(s.ed.dirty, "planned when it's let go");
        assert_eq!(s.ed.undo.len(), 1);
    }

    #[test]
    fn a_corner_drag_ends_with_its_stitches_planned() {
        // A square with an outline: one path, two objects.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="sq" x="20" y="20" width="60" height="60" fill="#c00" stroke="#024" stroke-width="2"/></svg>"##;
        let mut h = square();
        h.state_mut()
            .set_document(Document::from_svg(svg, "sq", None).unwrap());
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 2);
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(2);
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4, "the shape and its outline are one thing");
        let (c, at) = w[0];
        // The widget stands clear of the outline's stitches (1 mm each
        // side of the path) by as much as it does of a bare edge.
        let clear = (at - c.at).dot(P::new(-c.u.y, c.u.x)).abs();
        let px = 10.0 / h.state().ws.view.scale as f64;
        assert!(
            (clear - (10.0 + WIDGET_CLEAR_PX * px)).abs() < 0.01,
            "{clear}"
        );
        let path = h.state_mut().editable_path().unwrap();
        let was = (ring_len(&h, 0), ring_len(&h, 1));
        let s = h.state_mut();
        s.begin_corner_drag(path, c.at_ref, at);
        s.update_point_drag(at + (c.u + c.v).norm() * 50.0, NO_MODS);
        assert!(!s.ed.dirty, "planned as it goes");
        assert!(ring_len(&h, 0) > was.0 && ring_len(&h, 1) > was.1);
        assert!(nearest_stitch(&h, c.at) > 3.0);
        // Back out to nothing: the shapes as they were, nothing to undo.
        let s = h.state_mut();
        s.update_point_drag(at - (c.u + c.v).norm() * 5.0, NO_MODS);
        s.end_point_drag();
        assert!(!s.ed.dirty);
        assert!(s.ed.undo.is_empty());
        assert_eq!((ring_len(&h, 0), ring_len(&h, 1)), was);
        assert!(nearest_stitch(&h, c.at) < 15.0);

        // And for real: when the drag ends, the stitches are those of the
        // document it left, before any frame is drawn.
        let path = h.state_mut().editable_path().unwrap();
        let s = h.state_mut();
        s.begin_corner_drag(path, c.at_ref, at);
        s.update_point_drag(at + (c.u + c.v).norm() * 50.0, NO_MODS);
        s.end_point_drag();
        assert!(!s.ed.dirty, "no frame of the old stitches");
        assert_eq!(s.ed.undo.len(), 1);
        let fresh = s.ed.doc.plan_cached(&mut Default::default());
        assert_eq!(fresh.stitch_count(), s.ed.design.stitch_count());
        assert!(nearest_stitch(&h, c.at) > 3.0);
        // The outline is rounded with its shape.
        assert!(ring_len(&h, 0) > was.0 && ring_len(&h, 1) > was.1);
        assert_eq!(h.state().ed.doc.edit_path(1).unwrap()[0].anchors.len(), 8);
    }

    #[test]
    fn an_interrupted_corner_drag_leaves_the_shapes_as_they_were() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let (c, at) = widgets(&mut h)[0];
        let path = h.state_mut().editable_path().unwrap();
        let begin = |s: &mut Studio| {
            s.editable_path();
            s.begin_corner_drag(path.clone(), c.at_ref, at);
            s.update_point_drag(at + (c.u + c.v).norm() * 50.0, NO_MODS);
            assert!(s.ws.path_edit.drag.is_some());
        };
        let ring = |d: &Document| match &d.shapes[0].geometry {
            Geometry::Fill { rings, .. } => rings[0].len(),
            Geometry::Stroke { .. } => 0,
        };
        // Another tool, by its key.
        begin(h.state_mut());
        assert!(ring(&h.state().ed.doc) > 4);
        h.state_mut().set_tool(Tool::Hand);
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        h.state_mut().set_tool(Tool::Select);
        // An edit by a shortcut: its undo step is the square, not the
        // rounds the drag was showing.
        begin(h.state_mut());
        h.state_mut().structural(|_| Ok(())).unwrap();
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        assert_eq!(ring(h.state().ed.undo.last().unwrap()), 4);
        // Undo: what's kept for Redo is as the file has it.
        begin(h.state_mut());
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        assert_eq!(ring(h.state().ed.redo.last().unwrap()), 4);
        // Escape calls it off (and leaves the shape selected).
        begin(h.state_mut());
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        assert_eq!(h.state().sel_index(), Some(0));
        // The document read afresh under it (a save writes settings into
        // the file): the drag is over, and nothing of it is left behind.
        begin(h.state_mut());
        h.state_mut().ed.doc.shapes[0].params.spacing = Some(0.5);
        h.state_mut().ed.doc.sync().unwrap();
        h.state_mut()
            .update_point_drag(at + (c.u + c.v).norm() * 70.0, NO_MODS);
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        // Saving ends it too: what's kept as saved is the square.
        begin(h.state_mut());
        let file = std::env::temp_dir().join(format!("zigzag-corners-{}.svg", std::process::id()));
        h.state_mut().save(Some(&file));
        let _ = std::fs::remove_file(&file);
        assert!(h.state().ws.path_edit.drag.is_none());
        assert_eq!(ring(&h.state().ed.doc), 4);
        h.run_steps(2);
        assert!(
            nearest_stitch(&h, c.at) < 8.0,
            "the stitches are the square's"
        );
    }

    #[test]
    fn no_corner_widgets_on_text_curves_or_several_objects() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="sq" x="10" y="10" width="30" height="30" fill="#c00"/><circle id="dot" cx="70" cy="70" r="15" fill="#06c"/></svg>"##;
        let mut h = square();
        h.state_mut()
            .set_document(Document::from_svg(svg, "two", None).unwrap());
        h.run_steps(3);
        h.state_mut().set_selection(&[0]);
        h.run_steps(1);
        assert_eq!(widgets(&mut h).len(), 4);
        // A circle has no corners.
        h.state_mut().set_selection(&[1]);
        h.run_steps(1);
        assert!(widgets(&mut h).is_empty());
        // Two objects: the box's handles only.
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(1);
        assert!(widgets(&mut h).is_empty());
        // Text is text, however many corners its letters have.
        let spec = zigzag::document::TextSpec {
            text: "EH".into(),
            ..Default::default()
        };
        let t = h.state_mut().add_lettering(&spec, (0.0, 0.0)).unwrap();
        h.run_steps(3);
        assert_eq!(h.state().sel_index(), Some(t));
        let path = h.state_mut().editable_path().unwrap();
        assert!(!bezier::path_corners(&path).is_empty());
        assert!(h.state().corner_widgets().is_empty());
        // A locked shape isn't edited.
        h.state_mut().set_selection(&[0]);
        h.state_mut().ed.doc.shapes[0].params.lock = Some(true);
        h.run_steps(1);
        assert!(widgets(&mut h).is_empty());
    }

    #[test]
    fn direct_selection_picks_a_corner_by_clicking_its_widget() {
        let mut h = square();
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let w = widgets(&mut h);
        let (c, at) = w[2];
        let on = screen(&h, at);
        click(&mut h, on);
        assert_eq!(h.state().ws.path_edit.selected, vec![c.at_ref]);
        assert_eq!(widgets(&mut h).len(), 1, "its widget alone shows");
        pull(&mut h, w[2], 50.0);
        let after = h.state_mut().editable_path().unwrap();
        assert_eq!(after[0].anchors.len(), 5, "that corner alone");
        assert_eq!(h.state().ed.undo.len(), 1);
        // The corner is still the one selected, as its two points now, so
        // its widget is still the one showing: drag it again for more.
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 2), (0, 3)]);
        let w = widgets(&mut h);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0.at_ref, c.at_ref);
        pull(&mut h, w[0], 20.0);
        let got = radii(&h, 0);
        assert!((got[2] - 70.0 / 2f64.sqrt()).abs() < 0.5, "{got:?}");
        assert_eq!(h.state().ws.path_edit.selected.len(), 2);
    }

    fn flat(s: &zigzag::svg::Shape) -> Vec<P> {
        match &s.geometry {
            Geometry::Fill { rings, .. } => rings.concat(),
            Geometry::Stroke { lines, .. } => lines.iter().flat_map(|(l, _)| l.clone()).collect(),
        }
    }

    /// How far the points of `a` stray from the outline through `b`.
    fn stray(a: &[P], b: &[P]) -> f64 {
        let to_segment = |p: P, (u, v): (P, P)| {
            let d = v - u;
            let t = if d.dot(d) > 0.0 {
                ((p - u).dot(d) / d.dot(d)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            p.dist(u + d * t)
        };
        a.iter()
            .map(|&p| {
                (0..b.len())
                    .map(|k| to_segment(p, (b[k], b[(k + 1) % b.len()])))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max)
    }

    /// Round the corners of every object of a design that shows widgets,
    /// all together and one alone, then round them again: what the drag
    /// shows is what it leaves, the corners stay live (through a save and
    /// reopening too), the stitches are planned when it ends, it's one
    /// undo step, and undoing it gives the file back as it was. Returns
    /// how many objects had widgets.
    fn corners_hold_on(name: &str, svg: &str) -> usize {
        let mut h = square();
        h.state_mut()
            .set_document(Document::from_svg(svg, name, None).unwrap());
        h.run_steps(3);
        let mut rounded = 0;
        for i in 0..h.state().ed.doc.shapes.len() {
            for alone in [false, true] {
                let s = h.state_mut();
                s.set_selection(&[i]);
                // Zoomed to the object, as someone working on it would be.
                let b = shape_bounds(&s.ed.doc.shapes[i]);
                s.ws.view.scale = (6000.0 / b.width().max(b.height()).max(1.0)) as f32;
                // (One rounded already starts from its sharp outline, as
                // the rest do.)
                if let Ok(live) = s.ed.doc.live_corners(i)
                    && !live.is_plain()
                {
                    let sharp = LiveCorners::plain(live.base);
                    s.structural(|d| d.set_live_corners(i, &sharp)).unwrap();
                    s.ed.undo.clear();
                    s.set_selection(&[i]);
                    s.replan();
                }
                let Some(path) = s.editable_path() else {
                    continue;
                };
                let w = s.corner_widgets();
                let Some(&(c, at)) = w.last() else {
                    continue;
                };
                let what = format!("{name}, object {i} ({}), alone: {alone}", s.ed.names[i]);
                let before = s.ed.doc.to_svg().unwrap();
                // (By uid: writing the path may spell the element's id anew.)
                let id = &s.ed.doc.shapes[i].id;
                let uids: Vec<usize> = s
                    .ed.doc
                    .shapes
                    .iter()
                    .filter(|x| x.id == *id)
                    .map(|x| x.uid)
                    .collect();
                let mine = |s: &Studio| -> Vec<Vec<P>> {
                    s.ed.doc
                        .shapes
                        .iter()
                        .filter(|x| uids.contains(&x.uid))
                        .map(flat)
                        .collect()
                };
                let was = mine(s);
                let steps = s.ed.undo.len();
                // A group drag includes short sides but skips shallow joins.
                let corners = s.ws.corners_now(&s.ed).unwrap().corners.len();
                s.ws.path_edit.selected = if alone { vec![c.at_ref] } else { vec![] };
                s.ws.path_edit.picks_at = s.ed.doc.rev();
                s.begin_corner_drag(path.clone(), c.at_ref, at);
                // A fifth of the way to as round as the corner can be.
                let reach = c.lu.min(c.lv) * 0.1 / c.radius_change((c.u + c.v).norm());
                s.update_point_drag(at + (c.u + c.v).norm() * reach, NO_MODS);
                let shown = mine(s);
                assert_ne!(shown, was, "{what}: the drag shows");
                assert_eq!(s.ed.doc.to_svg().unwrap(), before, "{what}: the file waits");
                s.end_point_drag();
                assert!(!s.ed.dirty, "{what}: stitches planned at the release");
                assert_eq!(s.ed.undo.len(), steps + 1, "{what}: one undo step");
                let fresh = s.ed.doc.plan_cached(&mut Default::default());
                assert_eq!(fresh.stitch_count(), s.ed.design.stitch_count(), "{what}");
                // What was shown is what was left. (To within the 0.03 mm
                // that curves are flattened to: the file keeps three
                // decimals, and a curve read back from it may flatten to a
                // point more or less.)
                let left = mine(s);
                assert_eq!(shown.len(), left.len(), "{what}");
                for (a, b) in shown.iter().zip(&left) {
                    let d = stray(a, b).max(stray(b, a));
                    assert!(d < 0.5, "{what}: shown {d} from what's left");
                }
                // The corners are still live: as many widgets as before,
                // on the same uncut outline, also once saved and reopened.
                let j = s.sel_index().expect("still selected");
                let live = s.ed.doc.live_corners(j).unwrap();
                let anchors = |p: &BezPath| p.iter().map(|sp| sp.anchors.len()).sum::<usize>();
                assert!(!live.is_plain(), "{what}: kept live");
                assert_eq!(anchors(&live.base), anchors(&path), "{what}");
                assert!(live.radius(c.at_ref) > 0.0, "{what}");
                let cut = live.radii.iter().flatten().filter(|r| **r > 0.0).count();
                assert_eq!(cut, if alone { 1 } else { corners }, "{what}");
                let saved = s.ed.doc.to_svg().unwrap();
                let again = Document::from_svg(&saved, name, None).unwrap();
                let k = again
                    .shapes
                    .iter()
                    .position(|x| x.id == s.ed.doc.shapes[j].id && x.part == s.ed.doc.shapes[j].part)
                    .expect("there after reopening");
                let back = again.live_corners(k).unwrap();
                assert!(!back.is_plain(), "{what}: live after reopening");
                assert_eq!(anchors(&back.base), anchors(&path), "{what}");
                s.editable_path();
                assert_eq!(s.corner_widgets().len(), w.len(), "{what}: widgets stay");
                // Round it again, back to sharp: the outline it started as.
                let now = s.editable_path().unwrap();
                let (c2, at2) = *s
                    .corner_widgets()
                    .iter()
                    .find(|(x, _)| x.at_ref == c.at_ref)
                    .expect("its widget");
                s.begin_corner_drag(now, c2.at_ref, at2);
                s.update_point_drag(at2 - (c2.u + c2.v).norm() * (reach * 3.0), NO_MODS);
                s.end_point_drag();
                assert_eq!(s.ed.undo.len(), steps + 2, "{what}: sharp again, a step");
                let j = s.sel_index().expect("still selected");
                let sharp = s.ed.doc.live_corners(j).unwrap();
                assert!(sharp.is_plain(), "{what}: {:?}", sharp.radii);
                for (a, b) in mine(s).iter().zip(&was) {
                    let d = stray(a, b).max(stray(b, a));
                    assert!(d < 0.5, "{what}: sharp again {d} from where it began");
                }
                assert!(s.apply_history(crate::app::History::Undo));
                assert!(s.apply_history(crate::app::History::Undo));
                assert_eq!(s.ed.doc.to_svg().unwrap(), before, "{what}: undone");
                assert_eq!(mine(s), was, "{what}: undone");
                s.ed.undo.clear();
                s.ed.redo.clear();
                rounded += 1;
            }
        }
        rounded / 2
    }

    #[test]
    fn corner_drags_hold_on_the_example_designs() {
        let mut rounded = 0;
        for name in ["badge", "groups", "lettering"] {
            let path = format!("{}/examples/{name}.svg", env!("CARGO_MANIFEST_DIR"));
            if let Ok(svg) = std::fs::read_to_string(&path) {
                rounded += corners_hold_on(name, &svg);
            }
        }
        assert!(rounded > 0, "no example had a corner to round");
    }

    /// The same of your own designs: every `.svg` in the folder
    /// `ZIGZAG_DESIGNS` names
    /// (`cargo test --features gui -- --ignored corner_drags_hold_on_designs_of_your_own`).
    #[test]
    #[ignore]
    fn corner_drags_hold_on_designs_of_your_own() {
        let dir = std::env::var("ZIGZAG_DESIGNS").expect("ZIGZAG_DESIGNS: a folder of .svg files");
        let (mut seen, mut rounded) = (0, 0);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "svg") {
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                let n = corners_hold_on(&name, &std::fs::read_to_string(&path).unwrap());
                eprintln!("{name}: {n} objects rounded");
                rounded += n;
                seen += 1;
            }
        }
        assert!(seen > 0, "no .svg files in {dir}");
        eprintln!("{seen} designs checked, {rounded} objects rounded");
    }

    #[test]
    fn round_corners_says_and_sets_what_the_handles_do() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        // Rounded by a handle: 3.5 mm (50 / √2 units).
        let w = widgets(&mut h);
        pull(&mut h, w[0], 50.0);
        let r = 50.0 / 2f64.sqrt();
        // The window opens on that radius, for those four corners.
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(3);
        let d = h.state().layout.corner_dialog.as_ref().unwrap();
        assert!((d.radius - r / 10.0).abs() < 0.006, "{}", d.radius);
        assert_eq!(d.cut, 4, "the rounded corners are corners to round");
        h.get_by_label("4 corners. Each rounds as far as its sides allow.");
        // OK with nothing changed: nothing to undo.
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.undo.len(), 1);
        // A radius typed there is the handles' radius from then on.
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(2);
        h.state_mut().layout.corner_dialog.as_mut().unwrap().radius = 6.0;
        h.run_steps(3);
        for got in radii(&h, 0) {
            assert!((got - 60.0).abs() < 0.05, "previewed: {got}");
        }
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.undo.len(), 2);
        for got in radii(&h, 0) {
            assert!((got - 60.0).abs() < 0.05, "{got}");
        }
        let w = widgets(&mut h);
        assert_eq!(w.len(), 4, "still live: the handles are there");
        // And a handle dragged from there is what the window says next.
        pull(&mut h, w[1], 20.0);
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(3);
        let d = h.state().layout.corner_dialog.as_ref().unwrap();
        let now = (60.0 + 20.0 / 2f64.sqrt()) / 10.0;
        assert!((d.radius - now).abs() < 0.02, "{} for {now}", d.radius);
        // Zero makes them sharp again: a plain square.
        h.state_mut().layout.corner_dialog.as_mut().unwrap().radius = 0.0;
        h.run_steps(3);
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert_eq!(radii(&h, 0), vec![0.0; 4]);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 4);
        // A chamfer is cut into the path: ordinary points, no rounds.
        let w = widgets(&mut h);
        pull(&mut h, w[0], 50.0);
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(2);
        h.get_by_label("Chamfer").click();
        h.run_steps(3);
        h.get_by_label("OK").click();
        h.run_steps(3);
        let p = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(p[0].anchors.len(), 8);
        assert!(p[0].anchors.iter().all(|a| !a.has_handles()));
        assert!(h.state().ed.doc.live_corners(0).unwrap().is_plain());
    }

    #[test]
    fn round_corners_previews_and_ok_keeps_it_as_one_step() {
        let mut h = square();
        h.state_mut().set_selection(&[0]);
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(3);
        // Previewed already.
        let p = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(p[0].anchors.len(), 8);
        assert!(h.state().ed.undo.is_empty(), "nothing committed yet");
        // Modal: other edits wait (here Delete would remove the square).
        h.key_press(Key::Delete);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "Delete did nothing");
        // Chamfer instead, then OK.
        h.get_by_label("Chamfer").click();
        h.run_steps(3);
        let p = h.state().ed.doc.edit_path(0).unwrap();
        assert!(
            p[0].anchors.iter().all(|a| !a.has_handles()),
            "straight cuts"
        );
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert!(h.state().layout.corner_dialog.is_none());
        assert_eq!(h.state().ed.undo.len(), 1);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 8);
        // Cancel puts it back.
        h.state_mut()
            .run_action(crate::commands::Action::RoundCorners);
        h.run_steps(3);
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap()[0].anchors.len(), 8);
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    #[test]
    fn the_anchor_point_tool_converts_points_and_moves_handles_alone() {
        let mut h = square();
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().set_selection(&[0]);
        h.key_press_modifiers(egui::Modifiers::SHIFT, Key::C);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Anchor);
        assert!(h.state().ed.doc.shapes[0].params.kind.is_some());
        let path = h.state_mut().editable_path().unwrap();
        let corner = path[0].anchors[0].p;
        // Drag from a corner: smooth handles, the leading one under the pointer.
        let pull = P::new(24.0, -12.0);
        let (from, to) = (screen(&h, corner), screen(&h, corner + pull));
        drag(&mut h, from, to);
        let p = h.state_mut().editable_path().unwrap();
        let a = p[0].anchors[0];
        assert!(a.is_smooth(), "{a:?}");
        assert!((a.h_out - (corner + pull)).len() < 1.0, "{a:?}");
        assert!((a.h_in - (corner - pull)).len() < 1.0);
        // Drag the out handle: it moves alone, the point stops being smooth.
        let (from, to) = (screen(&h, a.h_out), screen(&h, a.h_out + P::new(0.0, 60.0)));
        drag(&mut h, from, to);
        let b = h.state_mut().editable_path().unwrap()[0].anchors[0];
        assert!((b.h_in - a.h_in).len() < 1e-6, "the other handle stayed");
        assert!(!b.is_smooth());
        // Click the in handle's end: just that handle goes back in.
        let at = screen(&h, b.h_in);
        click(&mut h, at);
        let c = h.state_mut().editable_path().unwrap()[0].anchors[0];
        assert_eq!(c.h_in, c.p);
        assert_ne!(c.h_out, c.p);
        // Click the point: a corner.
        let at = screen(&h, c.p);
        click(&mut h, at);
        let d = h.state_mut().editable_path().unwrap()[0].anchors[0];
        assert!(!d.has_handles());
        // Drag a straight side: it bends.
        let p = h.state_mut().editable_path().unwrap();
        let mid = (p[0].anchors[1].p + p[0].anchors[2].p) * 0.5;
        let (from, to) = (screen(&h, mid), screen(&h, mid + P::new(40.0, 0.0)));
        drag(&mut h, from, to);
        let p2 = h.state_mut().editable_path().unwrap();
        let bent = bezier::cubic_at(&p2[0].cubic(1, 2), 0.5);
        assert!(bent.dist(mid + P::new(40.0, 0.0)) < 2.0, "{bent:?}");
        assert_eq!(h.state().ed.undo.len(), 5, "each edit one undo step");
    }

    /// The square, selected and sewn as a fill whose rows follow a line
    /// of three points across it; and the line's points, where they are.
    fn lined_square() -> (Harness<'static, Studio>, Vec<P>) {
        let mut h = square();
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.state_mut().select_index(Some(0));
        h.run_steps(3);
        let b = shape_bounds(&h.state().ed.doc.shapes[0]);
        let (c, w) = (b.center(), b.width());
        let at = [
            P::new(c.x - 0.3 * w, c.y),
            P::new(c.x, c.y - 0.2 * w),
            P::new(c.x + 0.3 * w, c.y),
        ];
        let line = SubPath {
            anchors: at.iter().map(|&p| bezier::Anchor::corner(p)).collect(),
            closed: false,
        };
        h.state_mut()
            .structural(|d| {
                d.shapes[0].params.kind = Some(Kind::Fill);
                set_fill_line(&mut d.shapes[0], Some(&line));
                Ok(())
            })
            .unwrap();
        h.run_steps(2);
        (h, at.to_vec())
    }

    fn line_of(h: &Harness<'_, Studio>) -> Vec<P> {
        zigzag::design::fill_line_path(&h.state().ed.doc.shapes[0])
            .map_or(Vec::new(), |l| l.anchors.iter().map(|a| a.p).collect())
    }

    #[test]
    fn the_path_tools_edit_a_fills_direction_line_with_its_outline() {
        let (mut h, at) = lined_square();
        let outline = h.state().ed.doc.edit_path(0).unwrap();
        let steps = h.state().ed.undo.len();
        // Not with the Selection tool: the line is seen, not edited.
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 1);
        assert_eq!(h.state().ws.path_edit.line, LineSlot::None);

        // Direct Selection: its points after the outline's, dragged as
        // they are. The outline stays as it's written.
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(p.len(), 2, "the outline, then the line");
        assert_eq!(h.state().ws.path_edit.line, LineSlot::At(1));
        assert_eq!(p[1].anchors.len(), 3);
        let (from, to) = (screen(&h, at[1]), screen(&h, at[1] + P::new(0.0, -60.0)));
        drag(&mut h, from, to);
        let now = line_of(&h);
        assert!(now[1].dist(at[1] + P::new(0.0, -60.0)) < 2.0, "{:?}", now[1]);
        assert!(now[0].dist(at[0]) < 0.6 && now[2].dist(at[2]) < 0.6, "the others stay");
        assert_eq!(h.state().ed.doc.edit_path(0).unwrap(), outline);
        assert_eq!(h.state().ed.undo.len(), steps + 1, "one undo step");

        // An outline point dragged leaves the line where it is.
        let corner = outline[0].anchors[0].p;
        let (from, to) = (screen(&h, corner), screen(&h, corner + P::new(-30.0, -30.0)));
        drag(&mut h, from, to);
        assert_ne!(h.state().ed.doc.edit_path(0).unwrap(), outline, "the outline moved");
        assert_eq!(line_of(&h), now);

        // Add Anchor Point on the line: a point more. The Anchor Point
        // tool pulls handles out of it; Delete Anchor Point takes points
        // away, until what's left is no line.
        h.state_mut().ws.tool = Tool::AddAnchor;
        h.run_steps(2);
        let mid = now[0].lerp(now[1], 0.5);
        let on = screen(&h, mid);
        click(&mut h, on);
        let four = line_of(&h);
        assert_eq!(four.len(), 4);
        assert!(four[1].dist(mid) < 2.0);

        h.state_mut().ws.tool = Tool::Anchor;
        h.run_steps(2);
        let (from, to) = (screen(&h, four[1]), screen(&h, four[1] + P::new(40.0, 0.0)));
        drag(&mut h, from, to);
        let g = h.state().ed.doc.shapes[0].params.guide.clone().unwrap();
        assert!(g[1].h_out.0 > 2.0 && g[1].h_in.0 < -2.0, "smooth handles: {:?}", g[1]);
        assert_eq!(line_of(&h), four, "its points where they were");

        h.state_mut().ws.tool = Tool::DeleteAnchor;
        h.run_steps(2);
        let on = screen(&h, line_of(&h)[1]);
        click(&mut h, on);
        assert_eq!(line_of(&h).len(), 3);
        // Undo brings the point back.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(line_of(&h).len(), 4);
    }

    #[test]
    fn the_line_is_out_of_the_way_while_points_of_the_outline_are_picked() {
        let (mut h, at) = lined_square();
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2, "the outline, then the line");
        assert!(!h.state().ws.path_edit.lines_away);
        // A click on a corner of the outline picks it: the outline is
        // what's edited now, and the line isn't there to catch.
        let outline = h.state().ed.doc.edit_path(0).unwrap();
        let corner = screen(&h, outline[0].anchors[0].p);
        click(&mut h, corner);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0)]);
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(p.len(), 1, "the outline alone");
        assert!(h.state().ws.path_edit.lines_away);
        assert_eq!(h.state().ws.path_edit.line, LineSlot::None);
        let rect = h.state().ws.canvas_rect;
        let on_line = screen(&h, at[0].lerp(at[1], 0.5));
        assert!(!h.state().over_direction_line(rect, on_line), "nor the arrow drawn in its place");
        // Its points where they were: a click on one of them is a click
        // on the fill, which lets the corner go, and the line is back.
        let on_point = screen(&h, at[1]);
        click(&mut h, on_point);
        assert!(h.state().ws.path_edit.selected.is_empty());
        assert_eq!(h.state().sel_index(), Some(0));
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2);
        assert!(!h.state().ws.path_edit.lines_away);
        assert!(line_of(&h).iter().zip(&at).all(|(a, b)| a.dist(*b) < 0.01), "nothing moved");
        // The other path tools pick no points: all of it stays in reach.
        click(&mut h, corner);
        assert!(h.state().ws.path_edit.lines_away);
        h.state_mut().ws.tool = Tool::AddAnchor;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2);
    }

    #[test]
    fn a_direction_line_that_isnt_editable_is_drawn_and_the_pointer_goes_through_it() {
        use crate::commands::Action;
        let (mut h, at) = lined_square();
        let rect = h.state().ws.canvas_rect;
        let on_line = screen(&h, at[0].lerp(at[1], 0.5));
        assert!(h.state().over_direction_line(rect, on_line));
        // View › Editable Stitch Direction off: the line is drawn, and
        // isn't the pointer's with the Selection tools.
        assert_eq!(h.state().action_checked(Action::ToggleEditDirection), Some(true));
        h.state_mut().run_action(Action::ToggleEditDirection);
        assert!(!h.state().prefs.edit_direction);
        h.run_steps(2);
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_some(), "drawn still");
        assert!(!h.state().over_direction_line(rect, on_line));
        // Nor a path tool's: Direct Selection has the outline alone, and
        // a drag from a point of the line moves no point of it.
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 1, "the outline alone");
        assert_eq!(h.state().ws.path_edit.line, LineSlot::None);
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_some(), "drawn still");
        let shape = |h: &Harness<'_, Studio>| {
            let l = line_of(h);
            (l[1] - l[0], l[2] - l[1])
        };
        let was = shape(&h);
        let (from, to) = (screen(&h, at[1]), screen(&h, at[1] + P::new(0.0, 30.0)));
        drag(&mut h, from, to);
        let now = shape(&h);
        assert!(now.0.dist(was.0) < 0.01 && now.1.dist(was.1) < 0.01, "{now:?} from {was:?}");
        // The Fill Angle tool is for the line, and has it whatever the
        // switch says.
        h.state_mut().ws.tool = Tool::Angle;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 1);
        assert!(h.state().ws.path_edit.line_only);
        assert_ne!(h.state().ws.path_edit.line, LineSlot::None);
        // On again, Direct Selection has it with the outline.
        h.state_mut().run_action(Action::ToggleEditDirection);
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2);
    }

    /// Switching between Fill and Couching doesn't carry the spacing
    /// over: each has the one it last had, or its own default.
    #[test]
    fn couching_and_fill_keep_their_own_spacing() {
        let mut h = square();
        let spacing = |h: &Harness<Studio>| h.state().ed.doc.shapes[0].params.spacing;
        h.state_mut().set_selection(&[0]);
        h.state_mut().ed.doc.shapes[0].params.spacing = Some(0.6);
        h.state_mut().set_kind_selected(Kind::Couching);
        assert_eq!(spacing(&h), None, "couching's own default");
        h.state_mut().ed.doc.shapes[0].params.spacing = Some(4.0);
        h.state_mut().set_kind_selected(Kind::Fill);
        assert_eq!(spacing(&h), Some(0.6), "the fill's again");
        h.state_mut().set_kind_selected(Kind::Couching);
        assert_eq!(spacing(&h), Some(4.0), "the couching's again");
        h.state_mut().set_kind_selected(Kind::Satin);
        assert_eq!(spacing(&h), Some(0.6), "not couched: the fill's");
        h.state_mut().ed.doc.shapes[0].params.spacing = Some(0.5);
        h.state_mut().set_kind_selected(Kind::Fill);
        assert_eq!(spacing(&h), Some(0.5), "kept between the others");
        // Another design's objects, whose uids start over, have none of it.
        let other = h.state().ed.doc.clone();
        h.state_mut().set_document(other);
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Couching);
        assert_eq!(spacing(&h), None, "another design's");
    }

    /// A shape couched in zigzag rows has the fill's arrow, to turn its
    /// rows with; couched round and round, or as an outline, it has none.
    #[test]
    fn zigzag_couching_has_the_angle_arrow() {
        use zigzag::stitch::couching::Sequence;
        let (mut h, _) = lined_square();
        let rect = h.state().ws.canvas_rect;
        let shown = |h: &Harness<Studio>| { let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0).is_some() && s.ws.selected_fill(&s.ed).is_some() };
        {
            let p = &mut h.state_mut().ed.doc.shapes[0].params;
            p.kind = Some(Kind::Couching);
            p.border = Some(false);
            p.sequence = Some(Sequence::Zigzag);
        }
        h.run_steps(2);
        assert!(shown(&h), "zigzag rows");
        assert!(h.state().is_fill(0), "its line's ends taken hold of as a fill's are");
        h.state_mut().ed.doc.shapes[0].params.sequence = Some(Sequence::Spiral);
        h.run_steps(2);
        assert!(!shown(&h), "round and round");
        h.state_mut().ed.doc.shapes[0].params.sequence = Some(Sequence::Zigzag);
        h.state_mut().ed.doc.shapes[0].params.border = None;
        h.run_steps(2);
        assert!(!shown(&h), "an outline");
    }

    /// The Shapes view is the shapes alone: no direction line across a
    /// selected fill, to see or to take hold of. The Fill Angle tool is
    /// for the line, and has it there too.
    #[test]
    fn the_shapes_view_shows_no_direction_line() {
        use crate::canvas::StitchView;
        let (mut h, at) = lined_square();
        let rect = h.state().ws.canvas_rect;
        let on_line = screen(&h, at[0].lerp(at[1], 0.5));
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_some());
        assert!(h.state().over_direction_line(rect, on_line));
        h.state_mut().set_stitch_view(StitchView::Shapes);
        h.run_steps(2);
        assert!(h.state().shows_shapes());
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_none(), "not drawn");
        assert!(!h.state().over_direction_line(rect, on_line));
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 1, "the outline alone");
        assert_eq!(h.state().ws.path_edit.line, LineSlot::None);
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_none(), "not drawn");
        h.state_mut().ws.tool = Tool::Angle;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 1);
        assert!(h.state().ws.path_edit.line_only);
        assert_ne!(h.state().ws.path_edit.line, LineSlot::None);
        // Back among the stitches, it's back.
        h.state_mut().set_stitch_view(StitchView::Thread);
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2);
        h.state_mut().ws.tool = Tool::Select;
        h.run_steps(2);
        assert!({ let s = h.state(); s.ws.angle_indicator(&s.ed, rect, 0) }.is_some());
    }

    #[test]
    fn a_line_left_with_one_point_is_gone_and_its_fill_stays() {
        let (mut h, at) = lined_square();
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(2);
        h.state_mut().editable_path().unwrap();
        // Two of its three points picked, and deleted.
        h.state_mut().ws.path_edit.selected = vec![(1, 0), (1, 1)];
        h.key_press(Key::Delete);
        h.run_steps(3);
        let _ = at;
        assert_eq!(h.state().ed.doc.shapes[0].params.guide, None, "one point is no line");
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "the fill is still there");
        // (Direct Selection has the straight line of its angle to hold
        // instead, as the Fill Angle tool shows it.)
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(p.len(), 2, "its outline, and the straight line of its angle");
        assert_eq!(p[0].anchors.len(), 4);
        assert_eq!(p[1].anchors.len(), 3);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(line_of(&h).len(), 3, "undo brings the line back");
    }

    #[test]
    fn direct_selection_takes_hold_of_a_fills_straight_direction_line_by_its_points() {
        let mut h = square();
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.state_mut().select_index(Some(0));
        h.state_mut()
            .structural(|d| {
                d.shapes[0].params.kind = Some(Kind::Fill);
                d.shapes[0].params.angle = Some(0.0);
                Ok(())
            })
            .unwrap();
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(3);
        // The arrow drawn across the fill is a path of three points.
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(h.state().ws.path_edit.line, LineSlot::At(1));
        let line: Vec<P> = p[1].anchors.iter().map(|a| a.p).collect();
        assert_eq!(line.len(), 3);
        let undo = h.state().ed.undo.len();
        // A press on it between its points is on the fill, which moves.
        let was = shape_bounds(&h.state().ed.doc.shapes[0]).center();
        let on = screen(&h, line[0].lerp(line[1], 0.5));
        drag(&mut h, on, on + Vec2::new(30.0, 0.0));
        let now = shape_bounds(&h.state().ed.doc.shapes[0]).center();
        assert!(now.x > was.x + 1.0, "the fill moved: {was:?} to {now:?}");
        assert_eq!(h.state().ed.doc.shapes[0].params.guide, None);
        assert_eq!(h.state().ed.doc.shapes[0].params.fill_angle(), 0.0);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.undo.len(), undo);
        // An end dragged round turns the rows: still a straight line, so
        // an angle.
        let p = h.state_mut().editable_path().unwrap();
        let line: Vec<P> = p[1].anchors.iter().map(|a| a.p).collect();
        let half = line[2].dist(line[1]);
        let (from, to) = (screen(&h, line[2]), screen(&h, line[1] + P::new(half * 0.7, half * 0.7)));
        drag(&mut h, from, to);
        let s = &h.state().ed.doc.shapes[0];
        assert_eq!(s.params.guide, None, "a straight line is an angle");
        let a = s.params.fill_angle().rem_euclid(180.0);
        assert!(a > 10.0 && a < 80.0, "turned: {a}");
        // Its middle pulled aside bends them: the fill has a line now.
        let p = h.state_mut().editable_path().unwrap();
        let line: Vec<P> = p[1].anchors.iter().map(|a| a.p).collect();
        let (from, to) = (screen(&h, line[1]), screen(&h, line[1]) + Vec2::new(40.0, -40.0));
        drag(&mut h, from, to);
        assert_eq!(line_of(&h).len(), 3, "a line of three points");
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
    }

    #[test]
    fn a_line_made_straight_is_an_angle() {
        let (mut h, at) = lined_square();
        h.state_mut().ws.tool = Tool::DeleteAnchor;
        h.run_steps(2);
        let on = screen(&h, at[1]);
        click(&mut h, on);
        let s = &h.state().ed.doc.shapes[0];
        assert_eq!(s.params.guide, None, "two points, nothing between them: straight");
        assert_eq!(s.params.angle, Some(0.0));
    }

    #[test]
    fn add_and_delete_anchor_point_tools() {
        let mut h = square();
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.run_steps(3);
        let before = shape_bounds(&h.state().ed.doc.shapes[0]);
        // + (=) takes Add Anchor Point; a click on a side adds a point there.
        h.key_press(Key::Equals);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::AddAnchor);
        assert_eq!(
            h.state().ws.view_tools.pen_slot,
            Tool::AddAnchor,
            "the Pen slot shows it"
        );
        let p = h.state_mut().editable_path();
        assert!(p.is_none(), "nothing selected yet");
        let mid = P::new(before.center().x, before.min.y); // the middle of the top side
        let at = screen(&h, mid);
        click(&mut h, at);
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(
            p[0].anchors.len(),
            5,
            "the click picked the square up and added a point"
        );
        assert!(p[0].anchors.iter().any(|a| a.p.dist(mid) < 3.0));
        let after = shape_bounds(&h.state().ed.doc.shapes[0]);
        assert!(
            (after.width() - before.width()).abs() < 0.5,
            "its shape unchanged"
        );
        // Option with Add Anchor Point deletes instead.
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        let at = screen(
            &h,
            p[0].anchors.iter().find(|a| a.p.dist(mid) < 3.0).unwrap().p,
        );
        click(&mut h, at);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
        assert_eq!(h.state_mut().editable_path().unwrap()[0].anchors.len(), 4);
        // - takes Delete Anchor Point; a click on a corner takes it out.
        h.key_press(Key::Minus);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::DeleteAnchor);
        let corner = h.state_mut().editable_path().unwrap()[0].anchors[0].p;
        let at = screen(&h, corner);
        click(&mut h, at);
        assert_eq!(h.state_mut().editable_path().unwrap()[0].anchors.len(), 3);
        assert_eq!(h.state().ed.undo.len(), 3, "each one undo step");
    }

    #[test]
    fn the_pen_slot_has_illustrators_flyout() {
        let mut h = square();
        // Hold the Pen down: the flyout opens; let go on a tool to take it.
        let pen = h.get_by_label("Pen").rect().center();
        h.hover_at(pen);
        h.run_steps(1);
        h.drag_at(pen);
        h.run_steps(40);
        let item = h.get_by_label("Delete Anchor Point Tool").rect().center();
        h.hover_at(item);
        h.run_steps(1);
        h.drop_at(item);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::DeleteAnchor);
        assert!(h.query_by_label("Pen Tool").is_none(), "closed");
        // The slot shows it now; Option-click steps to the next in the group.
        let slot = h.get_by_label("Delete Anchor Point").rect().center();
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        h.hover_at(slot);
        h.run_steps(1);
        h.drag_at(slot);
        h.run_steps(1);
        h.drop_at(slot);
        h.run_steps(2);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
        assert_eq!(h.state().ws.tool, Tool::Anchor);
        // Right-click for the flyout; tear the group off into a toolbar.
        h.get_by_label("Anchor Point").click_secondary();
        h.run_steps(2);
        assert!(h.query_by_label("Add Anchor Point Tool").is_some());
        h.get_by_label("Tear Off").click();
        h.run_steps(3);
        assert!(
            h.query_by_label("Add Anchor Point Tool").is_none(),
            "the flyout closed"
        );
        assert!(
            h.query_by_label("Pen Tools").is_some(),
            "a toolbar of its own"
        );
        h.get_all_by_label("Add Anchor Point")
            .last()
            .expect("the toolbar's button")
            .click();
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::AddAnchor);
        h.get_by_label("Close Pen Tools").click();
        h.run_steps(2);
        assert!(h.query_by_label("Pen Tools").is_none());
    }

    /// An edit made while a point is still held (a nudge by the arrow
    /// keys) ends the drag: let go afterwards, it doesn't write the path
    /// it began with back over the nudge.
    #[test]
    fn an_edit_under_a_point_drag_ends_the_drag() {
        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let p = h.state_mut().editable_path().unwrap();
        let from = screen(&h, p[0].anchors[0].p);
        let b0 = shape_bounds(&h.state().ed.doc.shapes[i]);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + Vec2::new(12.0, 0.0));
        h.run_steps(1);
        assert!(h.state().ws.path_edit.drag.is_some());
        // 5 mm down, as the arrow keys nudge.
        {
            let s = h.state_mut();
            assert!(s.ws.transform_selected(&mut s.ed, translation(P::new(0.0, 50.0)), "Nudged."));
        }
        assert!(h.state().ws.path_edit.drag.is_none(), "the drag is over");
        h.hover_at(from + Vec2::new(24.0, 0.0));
        h.run_steps(1);
        h.drop_at(from + Vec2::new(24.0, 0.0));
        h.run_steps(3);
        let i = sun(&h);
        let b1 = shape_bounds(&h.state().ed.doc.shapes[i]);
        assert!((b1.min.y - b0.min.y - 50.0).abs() < 0.5, "the nudge is kept: {} → {}", b0.min.y, b1.min.y);
        assert!((b1.width() - b0.width()).abs() < 0.5, "and the point wasn't moved after all");
        assert_eq!(h.state().ed.undo.len(), 1, "one step: the nudge");
    }

    #[test]
    fn dragging_plans_the_stitches_once_when_let_go() {
        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let p = h.state_mut().editable_path().unwrap();
        let a = p[0].anchors[0].p;
        let from = screen(&h, a);
        let n = h.state().ed.replans;
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for k in 1..=6 {
            h.hover_at(from + Vec2::new(4.0 * k as f32, 0.0));
            h.run_steps(1);
        }
        assert_eq!(
            h.state().ed.replans,
            n,
            "nothing re-planned while dragging a point"
        );
        let preview = h.state_mut().editable_path().unwrap();
        assert!(preview[0].anchors[0].p.dist(a) > 1.0, "the outline follows");
        h.drop_at(from + Vec2::new(24.0, 0.0));
        h.run_steps(3);
        assert_eq!(h.state().ed.replans, n + 1, "once on release");
        // Moving the object with the Selection tool: the same.
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(2);
        let c = screen(&h, shape_bounds(&h.state().ed.doc.shapes[i]).center());
        let n = h.state().ed.replans;
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        for k in 1..=6 {
            h.hover_at(c + Vec2::new(0.0, 5.0 * k as f32));
            h.run_steps(1);
        }
        assert_eq!(h.state().ed.replans, n, "nothing re-planned while moving");
        h.drop_at(c + Vec2::new(0.0, 30.0));
        h.run_steps(3);
        assert_eq!(h.state().ed.replans, n + 1);
    }

    #[test]
    fn direct_selection_on_an_unselected_paths_outline_edits_it_right_away() {
        let mut h = square();
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.run_steps(3);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        let b = shape_bounds(&h.state().ed.doc.shapes[0]);
        // Click the top side: the square, its two top points selected.
        let top = screen(&h, P::new(b.center().x, b.min.y));
        click(&mut h, top);
        assert_eq!(h.state().sel_index(), Some(0));
        let sel = h.state().ws.path_edit.selected.clone();
        assert_eq!(sel.len(), 2, "{sel:?}");
        let p = h.state_mut().editable_path().unwrap();
        assert!(
            sel.iter()
                .all(|&(s, k)| (p[s].anchors[k].p.y - b.min.y).abs() < 1e-6)
        );
        // Unselected again: a drag on the side moves that side right away.
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        drag(&mut h, top, top + Vec2::new(0.0, -40.0));
        assert_eq!(h.state().sel_index(), Some(0));
        let after = shape_bounds(&h.state().ed.doc.shapes[0]);
        assert!(after.min.y < b.min.y - 1.0, "the top side moved up");
        assert!((after.max.y - b.max.y).abs() < 1e-6, "the bottom stayed");
        // Inside (the fill): the whole object moves instead.
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        let before = shape_bounds(&h.state().ed.doc.shapes[0]);
        let mid = screen(&h, before.center());
        drag(&mut h, mid, mid + Vec2::new(30.0, 0.0));
        let moved = shape_bounds(&h.state().ed.doc.shapes[0]);
        assert!((moved.width() - before.width()).abs() < 1e-6);
        assert!(moved.min.x > before.min.x + 1.0);
    }

    /// The direction line and the connection of the object that was
    /// selected aren't the next one's: a point of another path dragged
    /// right away leaves that path its hole, and gives it no line.
    #[test]
    fn a_point_dragged_on_another_path_keeps_that_paths_hole() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="a" x="5" y="5" width="30" height="30" fill="#c00"/><path id="b" fill-rule="evenodd" d="M50 50L90 50L90 90L50 90Z M60 60L60 80L80 80L80 60Z" fill="#06c"/></svg>"##;
        let doc = Document::from_svg(svg, "two", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.run_steps(3);
        let (a, b) = (0, 1);
        assert_eq!(h.state().ed.names[..2], ["a", "b"]);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[a]);
        h.run_steps(3);
        // (The selected fill's straight line is in its path, after its
        // outline: where the other path has its hole.)
        h.state_mut().editable_path();
        assert_eq!(h.state().ws.path_edit.line, LineSlot::At(1));
        let rings = |h: &Harness<'_, Studio>| match &h.state().ed.doc.shapes[1].geometry {
            Geometry::Fill { rings, .. } => rings.len(),
            _ => 0,
        };
        assert_eq!(rings(&h), 2);
        let was = shape_bounds(&h.state().ed.doc.shapes[b]);
        let corner = screen(&h, was.max);
        drag(&mut h, corner, corner + Vec2::new(20.0, 20.0));
        assert_eq!(h.state().sel_index(), Some(b));
        assert_eq!(rings(&h), 2, "its hole is still a hole");
        assert!(h.state().ed.doc.shapes[b].params.guide.is_none(), "and no line of its own");
        let now = shape_bounds(&h.state().ed.doc.shapes[b]);
        assert!(now.max.x > was.max.x + 1.0 && now.max.y > was.max.y + 1.0, "the corner moved");
        assert!((now.min.x - was.min.x).abs() < 1e-6, "the rest stayed");
    }

    #[test]
    fn direct_selection_shift_picks_several_objects_and_a_drag_moves_them_together() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="a" x="10" y="10" width="20" height="20" fill="#c00"/><rect id="b" x="40" y="10" width="20" height="20" fill="#0a0"/><rect id="c" x="70" y="10" width="20" height="20" fill="#00c"/></svg>"##;
        let doc = Document::from_svg(svg, "three", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h.state_mut().prefs.smart_guides = false;
        h.state_mut().request_fit();
        h.run_steps(3);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        let mid = |h: &Harness<'_, Studio>, i: usize| {
            screen(h, shape_bounds(&h.state().ed.doc.shapes[i]).center())
        };
        let shift = |h: &mut Harness<'_, Studio>, on: bool| {
            let m = if on { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
            h.event(egui::Event::ModifiersChanged(m));
            h.run_steps(1);
        };
        // A click picks one; Shift-click another picks it as well, the
        // first still the one whose points show.
        let at = mid(&h, 0);
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![0]);
        shift(&mut h, true);
        let at = mid(&h, 1);
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![0, 1]);
        assert_eq!(h.state().sel_index(), Some(0));
        // Shift-click it again lets go of it; and once more, back.
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![0]);
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![0, 1]);
        shift(&mut h, false);
        // A drag on either moves both, and not the third.
        let was: Vec<_> = (0..3).map(|i| shape_bounds(&h.state().ed.doc.shapes[i])).collect();
        let at = mid(&h, 1);
        drag(&mut h, at, at + Vec2::new(0.0, 60.0));
        let now: Vec<_> = (0..3).map(|i| shape_bounds(&h.state().ed.doc.shapes[i])).collect();
        let down = now[1].min.y - was[1].min.y;
        assert!(down > 1.0, "{down}");
        assert!((now[0].min.y - was[0].min.y - down).abs() < 1e-6, "both by the same");
        assert!((now[2].min.y - was[2].min.y).abs() < 1e-6, "the third stayed");
        assert_eq!(h.state().sel_indices(), vec![0, 1], "still both");
        assert_eq!(h.state().ed.undo.len(), 1, "one step to undo");
        // Shift-drag one that isn't selected: it joins, and all three move.
        shift(&mut h, true);
        let at = mid(&h, 2);
        drag(&mut h, at, at + Vec2::new(0.0, 40.0));
        shift(&mut h, false);
        assert_eq!(h.state().sel_indices(), vec![0, 1, 2]);
        let then: Vec<_> = (0..3).map(|i| shape_bounds(&h.state().ed.doc.shapes[i])).collect();
        let more = then[2].min.y - now[2].min.y;
        assert!(more > 1.0, "{more}");
        // (To what a file keeps of a coordinate.)
        assert!((then[0].min.y - now[0].min.y - more).abs() < 1e-3);
        assert!((then[1].min.y - now[1].min.y - more).abs() < 1e-3);
        // A plain click on one picks it alone again.
        let at = mid(&h, 2);
        click(&mut h, at);
        assert_eq!(h.state().sel_indices(), vec![2]);
    }

    #[test]
    fn the_selection_tool_shows_the_selected_paths_points() {
        let mut h = square();
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let uid = h.state().ed.doc.shapes[0].uid;
        let rev = h.state().ed.doc.rev();
        let cached = h.state().ws.path_edit.outlines.get(&uid).cloned();
        assert!(
            cached.is_some_and(|(r, p)| r == rev && p.is_some_and(|p| p[0].anchors.len() == 4)),
            "its outline read once and kept for drawing its points"
        );
    }

    #[test]
    fn hover_marks_the_target_a_press_would_take() {
        use crate::cursors::Glyph;
        use zigzag::editor::input::CanvasInput;
        use zigzag::editor::overlay::{Mark, Overlay};

        fn hover(h: &mut Harness<'_, Studio>, q: P, want: Glyph) -> Overlay {
            let at = screen(h, q);
            let s = h.state_mut();
            s.tell_ws();
            let rect = s.ws.canvas_rect;
            let mut input = CanvasInput::idle(rect);
            input.hover = Some(at);
            input.hovered = true;
            let mut overlay = Overlay::default();
            s.ws.take_cursor();
            s.ws.canvas_tools(&mut s.ed, &input, &mut overlay, rect, 1.0, false, false, false);
            assert_eq!(s.ws.take_cursor(), Some(want));
            overlay
        }

        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        let path = h.state().ed.doc.edit_path(i).unwrap();
        let a = path[0].anchors[0];
        let on = screen(&h, a.p);
        let marks = hover(&mut h, a.p, Glyph::Hollow(true));
        assert!(marks.marks.iter().any(|m| matches!(m,
            Mark::Shape(egui::Shape::Rect(r)) if r.rect.center().distance(on) < 0.1
        )));
        assert!(h.state().sel_indices().is_empty());
        click(&mut h, on);
        hover(&mut h, a.p, Glyph::DirectAnchorSelected);
        let handle = screen(&h, a.h_out);
        let marks = hover(&mut h, a.h_out, Glyph::Hollow(false));
        assert!(marks.marks.iter().any(|m| matches!(m,
            Mark::Shape(egui::Shape::Circle(c)) if c.center.distance(handle) < 0.1
        )));
        let mid = bezier::cubic_at(&path[0].cubic(0, 1), 0.5);
        assert!(hover(&mut h, mid, Glyph::Reshape).is_empty());
        assert!(h.state().ed.undo.is_empty());

        let mut h = square();
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let at = widgets(&mut h)[0].1;
        hover(&mut h, at, Glyph::CornerRadius);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        // (Off the selection box's edge handle, at the side's middle.)
        let mid = bezier::cubic_at(&path[0].cubic(0, 1), 0.35);
        assert!(hover(&mut h, mid, Glyph::Hollow(false)).is_empty());
    }

    #[test]
    fn touch_picks_the_nearer_anchor_or_handle() {
        let mut h = studio();
        let i = sun(&h);
        let s = h.state_mut();
        s.set_selection(&[i]);
        s.set_tool(Tool::Direct);
        let mut path = s.ed.doc.edit_path(i).unwrap();
        let p = path[0].anchors[0].p;
        let handle = p + P::new(2.0, 0.0);
        path[0].anchors[0].h_in = p;
        path[0].anchors[0].h_out = handle;
        s.ws.path_edit.selected = vec![(0, 0)];
        let mut window = s.ws.window();
        window.touch = true;
        s.ws.set_window(window);
        for (q, hit) in [(p, Hit::Anchor((0, 0))), (handle, Hit::Handle((0, 0), true))] {
            assert!(s.ws.over_point(&s.ed, Some(&path), q, 3.0));
            assert_eq!(s.ws.direct_hit(&s.ed, Some(&path), q, 3.0), hit);
        }
    }

    #[test]
    fn a_point_over_a_handles_end_takes_the_press() {
        let mut h = studio();
        let i = sun(&h);
        let s = h.state_mut();
        s.set_selection(&[i]);
        s.set_tool(Tool::Direct);
        let mut path = s.ed.doc.edit_path(i).unwrap();
        // The first point's handle ends 2 units short of the next point.
        let (a, b) = (path[0].anchors[0].p, path[0].anchors[1].p);
        let end = b + (a - b).norm() * 2.0;
        path[0].anchors[0].h_in = a;
        path[0].anchors[0].h_out = end;
        path[0].anchors[1].h_in = b;
        path[0].anchors[1].h_out = b;
        s.ws.path_edit.selected = vec![(0, 0)];
        let tol = 5.0;
        for (q, hit) in [
            (b, Hit::Anchor((0, 1))),
            (b + (end - b) * 0.25, Hit::Anchor((0, 1))),
            (b + (end - b) * 0.75, Hit::Handle((0, 0), true)),
            (end, Hit::Handle((0, 0), true)),
        ] {
            assert_eq!(s.ws.direct_hit(&s.ed, Some(&path), q, tol), hit, "{q:?}");
        }
        // Exactly on the point, the end is under it.
        path[0].anchors[0].h_out = b;
        assert_eq!(s.ws.direct_hit(&s.ed, Some(&path), b, tol), Hit::Anchor((0, 1)));
        // Two ends within reach: the nearer.
        path[0].anchors[0].h_in = a + (b - a) * 0.5;
        path[0].anchors[0].h_out = a + (b - a) * 0.5 + P::new(0.0, 3.0);
        let q = path[0].anchors[0].h_out;
        assert_eq!(s.ws.direct_hit(&s.ed, Some(&path), q, tol), Hit::Handle((0, 0), true));
    }

    #[test]
    fn the_pointer_over_a_point_is_told_without_the_whole_hit_test() {
        // What shows the pointer is over a point (`over_point`) is the
        // start of what a press there finds (`direct_hit`): they agree
        // everywhere, whatever is picked and so whichever handles show.
        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let path = h.state_mut().editable_path().expect("the sun's outline");
        let every: Vec<AnchorRef> = (0..path[0].anchors.len()).map(|k| (0, k)).collect();
        let tol = 6.0 / h.state().ws.view.scale as f64;
        // Round every point and handle end, closer than the reach and
        // further, and across the whole of the shape between them.
        let mut b = zigzag::geom::Bounds::empty();
        let mut at = Vec::new();
        for a in &path[0].anchors {
            for p in [a.p, a.h_in, a.h_out] {
                b.add(p);
                for (dx, dy) in (-4..=4).flat_map(|x| (-4..=4).map(move |y| (x, y))) {
                    at.push(p + P::new(dx as f64, dy as f64) * (tol * 0.45));
                }
            }
        }
        for (gx, gy) in (0..=60).flat_map(|x| (0..=60).map(move |y| (x, y))) {
            at.push(P::new(
                b.min.x + (b.max.x - b.min.x) * gx as f64 / 60.0,
                b.min.y + (b.max.y - b.min.y) * gy as f64 / 60.0,
            ));
        }
        for picked in [vec![], vec![(0, 0)], every] {
            h.state_mut().ws.path_edit.selected = picked.clone();
            let s = h.state();
            let (mut over, mut handles) = (0, 0);
            for &q in &at {
                let hit = s.direct_hit(Some(&path), q, tol);
                let want = matches!(hit, Hit::Anchor(_) | Hit::Handle(..) | Hit::Corner(_));
                assert_eq!(s.over_point(Some(&path), q, tol), want, "{q:?}, {picked:?} picked");
                over += want as usize;
                handles += matches!(hit, Hit::Handle(..)) as usize;
                assert!(!s.over_point(None, q, tol));
            }
            assert!(over > 0 && over < at.len(), "{over} of {}, {picked:?} picked", at.len());
            assert_eq!(handles > 0, !picked.is_empty(), "{picked:?} picked");
        }
    }

    #[test]
    fn a_dragged_points_neighbours_are_gathered_once() {
        // The points a dragged one snaps to are the path's others: found
        // at the drag's first move and kept, and the point still lands on
        // one of them.
        let mut h = studio();
        let i = sun(&h);
        h.state_mut().set_selection(&[i]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let path = h.state_mut().editable_path().expect("the sun's outline");
        let n: usize = path.iter().map(|sp| sp.anchors.len()).sum();
        let (a, to) = (path[0].anchors[0].p, path[0].anchors[1].p);
        let (from, near) = (screen(&h, a), screen(&h, to) + Vec2::new(3.0, 2.0));
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        let mut seen: Option<Arc<[P]>> = None;
        for k in 1..=4 {
            h.hover_at(from + (near - from) * (k as f32 / 4.0));
            h.run_steps(1);
            let others = h.state().ws.path_edit.drag.as_ref().and_then(|d| d.others.clone());
            let others = others.expect("gathered by the first move");
            assert_eq!(others.len(), n - 1);
            assert!(!others.contains(&a) && others.contains(&to));
            if let Some(was) = &seen {
                assert!(Arc::ptr_eq(was, &others), "not gathered again");
            }
            seen = Some(others);
        }
        h.drop_at(near);
        h.run_steps(3);
        let now = h.state().ed.doc.edit_path(i).unwrap();
        assert!(now[0].anchors[0].p.dist(to) < 1e-6, "snapped onto its neighbour: {:?}", now[0].anchors[0].p);
    }
}

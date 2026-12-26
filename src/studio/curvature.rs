//! The Curvature tool (Shift+`): click points and the curve runs smoothly
//! through them. There are no handles to pull, and nothing to hold down:
//! each stretch of three points follows the circle through them
//! (`bezier::curvature_spline`). After VectorCraft's (and Illustrator's):
//!
//! The tool's code is the editor's (`zigzag::editor::tools::curvature`);
//! what's here is its keys, the studio's calls into it, and its tests through the window.
//!
//! - A click adds a smooth point; Alt-click adds a corner. Double-click a
//!   point, or Alt-click it, to turn it between the two.
//! - Drag a point and the whole curve follows.
//! - Click the first point (of three or more) to close the shape: that's
//!   a fill. Enter or Escape ends the line where it is: that's a run.
//!   Taking another tool ends it too.
//! - Backspace takes out the point last touched.
//!
//! Like the Pen's, the path is the tool's until it's ended, and then one
//! object and one undo step.
//!
//! It edits the selected object's path too, whatever drew it, keeping its
//! shape except where it's edited (VectorCraft's rules, `bezier::curvature_*`).
//! There are no handles to pull here either:
//!
//! - Click a point to make it the current one; drag it and only the two
//!   stretches at it re-curve. Double-click it, or Alt-click it, to turn it
//!   between smooth and corner. Backspace takes it out, the curve following
//!   the points that are left.
//! - Click the outline to add a smooth point there, and drag it at once.
//! - While the current point is an end of an open path, clicks go on from
//!   it, and a click on its other end closes it. Enter or Escape lets go
//!   of the point.
//!
//! Each of these is one undo step.

use crate::app::{Studio, Tool};
use crate::path_edit::LineSlot;
use eframe::egui::{self, Key};
use zigzag::bezier::{self, BezPath};
use zigzag::i18n::tr;
#[allow(unused_imports)]
pub use zigzag::editor::tools::curvature::*;

impl Studio {
    /// Enter and Escape end the line being drawn, keeping it; Backspace
    /// takes out the point last touched.
    pub fn curvature_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.ws.tool != Tool::Curvature || crate::stitch_bar::typing(ctx) {
            return false;
        }
        if self.ws.view_tools.curve.pts.is_empty() {
            return self.curvature_edit_keys(ctx);
        }
        let (end, back) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::NONE, Key::Backspace)
                    || i.consume_key(egui::Modifiers::NONE, Key::Delete),
            )
        });
        if end {
            self.finish_curvature(false);
        } else if back
            && let Some(last) = self.ws.view_tools.curve.pts.len().checked_sub(1)
        {
            let d = &mut self.ws.view_tools.curve;
            let k = d.current.filter(|&k| k < d.pts.len()).unwrap_or(last);
            d.pts.remove(k);
            d.current = None;
            d.grab = None;
        }
        end || back
    }

    /// The keys while a point of the selected path is the current one:
    /// Backspace takes it out, Enter and Escape let go of it.
    fn curvature_edit_keys(&mut self, ctx: &egui::Context) -> bool {
        let [(s, k)] = self.ws.path_edit.selected[..] else {
            return false;
        };
        if self.ws.view_tools.curve.held.is_some() {
            return false;
        }
        let (end, back) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::NONE, Key::Backspace)
                    || i.consume_key(egui::Modifiers::NONE, Key::Delete),
            )
        });
        if back
            && let Some(path) = self.editable_path()
            && s < self.curvature_own(&path)
        {
            let mut p = (*path).clone();
            if p.get_mut(s).is_some_and(|sp| bezier::curvature_remove(sp, k)) {
                // (One point isn't a path. Without it, a direction line
                // is gone, and one after it is a place earlier.)
                if p[s].anchors.len() < 2 {
                    p.remove(s);
                    self.ws.path_edit.line = match self.ws.path_edit.line {
                        LineSlot::At(n) if n == s => LineSlot::Gone,
                        LineSlot::At(n) if n > s => LineSlot::At(n - 1),
                        l => l,
                    };
                    if let Some(r) = &mut self.ws.path_edit.route
                        && r.at > s
                    {
                        r.at -= 1;
                    }
                }
                self.ws.path_edit.selected.clear();
                self.ws.view_tools.curve.went_on = None;
                self.commit_path(p, tr("Deleted a point."));
            }
        }
        if end {
            self.ws.path_edit.selected.clear();
            self.ws.view_tools.curve.went_on = None;
        }
        end || back
    }

    /// `Workspace::curvature_own` (in `zigzag::editor::tools::curvature`), with the window told and answered.
    fn curvature_own(&self, path: &BezPath) -> usize {
        self.tell_ws();
        self.ws.curvature_own(path)
    }

    /// `Workspace::finish_curvature` (in `zigzag::editor::tools::curvature`), with the window told and answered.
    pub fn finish_curvature(&mut self, closed: bool) {
        self.tell_ws();
        self.ws.finish_curvature(&mut self.ed, closed);
        self.after_ws();
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use crate::app::{Studio, Tool};
    #[allow(unused_imports)]
    use crate::cursors::Glyph;
    #[allow(unused_imports)]
    use crate::path_edit::{LINE_COLOR, LineSlot};
    #[allow(unused_imports)]
    use eframe::egui::{self, Color32, Key, Pos2, Rect, Stroke};
    #[allow(unused_imports)]
    use std::rc::Rc;
    #[allow(unused_imports)]
    use zigzag::bezier::{self, Anchor, AnchorRef, BezPath, EndCurve, SubPath};
    #[allow(unused_imports)]
    use zigzag::geom::P;
    #[allow(unused_imports)]
    use zigzag::i18n::tr;
    #[allow(unused_imports)]
    use zigzag::params::Kind;
    use egui::Vec2;
    use egui_kittest::Harness;
    use zigzag::editor::tools::curvature::{BLUE, PREVIEW_FILL, trace};
    use zigzag::svg::Geometry;

    fn studio() -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            // (Frames as they come, so two clicks can be a double-click.)
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        h.key_press_modifiers(egui::Modifiers::SHIFT, Key::Backtick);
        h.run_steps(1);
        assert_eq!(h.state().ws.tool, Tool::Curvature);
        assert_eq!(h.state().ws.view_tools.pen_slot, Tool::Curvature);
        h
    }

    fn click(h: &mut Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
    }

    fn with_alt(h: &mut Harness<'_, Studio>, f: impl FnOnce(&mut Harness<'_, Studio>)) {
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        h.run_steps(1);
        f(h);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
    }

    /// Three places on the canvas: left, up in the middle, right.
    fn three(h: &Harness<'_, Studio>) -> [Pos2; 3] {
        let c = h.state().ws.canvas_rect.center();
        [
            c + Vec2::new(-150.0, 60.0),
            c + Vec2::new(0.0, -80.0),
            c + Vec2::new(150.0, 60.0),
        ]
    }

    /// The pending point (round for smooth, square for a corner) drawn
    /// under the pointer.
    fn pending_circles(h: &Harness<'_, Studio>) -> Vec<Pos2> {
        h.output()
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Circle(c) if c.fill == PREVIEW_FILL => Some(c.center),
                _ => None,
            })
            .collect()
    }

    /// The small solid blue dots that show the curvature handles of the
    /// newest stretches (not path points).
    fn handle_dots(h: &Harness<'_, Studio>) -> Vec<Pos2> {
        h.output()
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Circle(c) if c.radius == 2.0 && c.fill == BLUE => Some(c.center),
                _ => None,
            })
            .collect()
    }

    /// The control handles of the segments `segs` of `sp`, on screen.
    fn handles_of(
        h: &Harness<'_, Studio>,
        sp: &SubPath,
        segs: &[(usize, usize)],
    ) -> Vec<Pos2> {
        let to_screen = |p: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
        segs.iter()
            .flat_map(|&(a, b)| {
                let c = sp.cubic(a, b);
                [c[1], c[2]].into_iter().map(to_screen)
            })
            .collect()
    }

    /// Both lists hold the same places (in any order).
    fn same_places(mut a: Vec<Pos2>, b: &[Pos2]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut b = b.to_vec();
        a.sort_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
        b.sort_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
        a.iter().zip(&b).all(|(p, q)| (*p - *q).length() < 0.5)
    }

    /// The blue preview line that starts at `from`.
    fn blue_line_from(h: &Harness<'_, Studio>, from: Pos2) -> Vec<Pos2> {
        h.output()
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Path(p)
                    if p.stroke == Stroke::new(1.0, BLUE).into()
                        && p.points.first().is_some_and(|q| (*q - from).length() < 0.5) =>
                {
                    Some(p.points.clone())
                }
                _ => None,
            })
            .expect("a blue preview line from there")
    }

    #[test]
    fn clicks_draw_a_curve_through_them_and_enter_ends_the_line() {
        let mut h = studio();
        let at = three(&h);
        for p in at {
            click(&mut h, p);
        }
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 3);
        assert!(
            h.state().ed.doc.shapes.is_empty(),
            "the tool's, until it's ended"
        );
        h.key_press(Key::Enter);
        h.run_steps(3);
        let s = h.state();
        assert!(s.ws.view_tools.curve.pts.is_empty());
        assert_eq!(s.ed.doc.shapes.len(), 1);
        assert_eq!(s.ed.undo.len(), 1, "one step");
        assert_eq!(s.ed.doc.shapes[0].params.kind, Some(Kind::Run));
        assert!(matches!(s.ed.doc.shapes[0].geometry, Geometry::Stroke { .. }));
        assert_eq!(s.sel_indices(), vec![0]);
        // Three points, as clicked: the middle one smooth, with the
        // handles the circle through the three gives it; each end with
        // its one handle into the curve.
        let path = s.ed.doc.edit_path(0).unwrap();
        let a = &path[0].anchors;
        assert!(!path[0].closed);
        assert_eq!(a.len(), 3);
        for (k, p) in at.iter().enumerate() {
            let on = s.ws.view.to_screen(s.ws.canvas_rect, a[k].p);
            assert!((on - *p).length() < 1.0, "point {k} where it was clicked");
        }
        assert!(a[1].is_smooth());
        let want = bezier::smooth_handles(a[0].p, a[1].p, a[2].p).unwrap();
        assert!(a[1].h_in.dist(want.0) < 0.5 && a[1].h_out.dist(want.1) < 0.5);
        assert!(a[0].h_out != a[0].p && a[0].h_in == a[0].p);
        assert!(a[2].h_in != a[2].p && a[2].h_out == a[2].p);
        assert!(s.ed.design.stitch_count() > 10, "it sews");
    }

    #[test]
    fn the_preview_shows_the_point_and_curve_the_next_click_will_place() {
        let mut h = studio();
        let at = three(&h);
        click(&mut h, at[0]);
        click(&mut h, at[1]);
        let pts = h.state().ws.view_tools.curve.pts.clone();
        let third = at[2];
        let raw = h.state().ws.view.to_design(h.state().ws.canvas_rect, third);
        h.hover_at(third);
        h.run_steps(2);
        let pending = pending_circles(&h);
        assert_eq!(pending.len(), 1, "the point a click would place");
        assert!((pending[0] - third).length() < 0.5, "{:?}", pending[0]);

        // The line is exactly the spline finishing with that point would
        // make, not a separate approximation.
        let mut shown = pts;
        shown.push((raw, false));
        let want = bezier::curvature_spline(&shown, false);
        let to_screen = |p: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
        let want_line = trace(&want, to_screen);
        let got = blue_line_from(&h, to_screen(shown[0].0));
        assert_eq!(got.len(), want_line.len());
        for (a, b) in got.iter().zip(want_line) {
            assert!((*a - b).length() < 0.05, "{a:?} vs {b:?}");
        }

        // The real handles of the last two stretches (penultimate to last,
        // and last to the point under the pointer): direction lines from
        // their anchors, ending at the handle points.
        let handle_places = handles_of(&h, &want, &[(0, 1), (1, 2)]);
        assert_eq!(handle_places.len(), 4);
        assert!(
            same_places(handle_dots(&h), &handle_places),
            "the handles of the last two points and the next one"
        );
        assert!(
            h.output().shapes.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::LineSegment { points, stroke }
                    if *stroke == Stroke::new(1.0, BLUE)
                        && (points[0].distance(handle_places[0]) < 0.5
                            || points[1].distance(handle_places[0]) < 0.5)
            )),
            "a direction line runs to the handle"
        );

        // Clicking places the point: its handles stay only for the newest
        // stretch (now between the penultimate and the last point).
        click(&mut h, third);
        h.hover_at(third);
        h.run_steps(2);
        let placed = bezier::curvature_spline(&h.state().ws.view_tools.curve.pts, false);
        let places = handles_of(&h, &placed, &[(1, 2)]);
        assert_eq!(places.len(), 2);
        assert!(same_places(handle_dots(&h), &places));
    }

    #[test]
    fn pointing_at_the_first_point_previews_the_closed_shape() {
        let mut h = studio();
        let at = three(&h);
        for p in at {
            click(&mut h, p);
        }
        h.hover_at(at[0]);
        h.run_steps(2);
        assert!(pending_circles(&h).is_empty(), "closing adds no point");
        assert!(
            h.output().shapes.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::Circle(c)
                    if c.radius == 6.0
                        && c.stroke.width == 1.5
                        && (c.center - at[0]).length() < 0.5
            )),
            "a ring round the first point"
        );
        let pts = h.state().ws.view_tools.curve.pts.clone();
        let want = bezier::curvature_spline(&pts, true);
        let to_screen = |p: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
        let want_line = trace(&want, to_screen);
        let got = blue_line_from(&h, to_screen(pts[0].0));
        assert_eq!(got.len(), want_line.len(), "the closed curve, not the open one");
        for (a, b) in got.iter().zip(want_line) {
            assert!((*a - b).length() < 0.05, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn the_preview_point_snaps_like_a_click() {
        let mut h = studio();
        let doc = zigzag::document::Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
                <rect id="square" x="10" y="10" width="10" height="10" fill="#aa0000"/>
            </svg>"##,
            "target",
            None,
        )
        .unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().set_selection(&[]);
        h.run_steps(3);
        let corner = h.state().ed.doc.edit_path(0).unwrap()[0].anchors[0].p;
        let corner_screen = on_screen(&h, corner);
        let first = h.state().ws.canvas_rect.center() + Vec2::new(-140.0, 90.0);
        click(&mut h, first);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1);
        let near = corner_screen + Vec2::new(4.0, 3.0);
        h.hover_at(near);
        h.run_steps(2);
        let pending = pending_circles(&h);
        assert_eq!(pending.len(), 1);
        assert!(
            (pending[0] - corner_screen).length() < 0.5,
            "snapped to the corner, not left at the pointer: {:?}",
            pending[0]
        );
    }

    #[test]
    fn going_on_from_an_end_previews_the_next_point() {
        let mut h = studio();
        let at = line(&mut h);
        click(&mut h, at[2]);
        h.run_steps(30);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 2)]);
        let next = at[2] + Vec2::new(40.0, 120.0);
        h.hover_at(next);
        h.run_steps(2);
        let pending = pending_circles(&h);
        assert_eq!(pending.len(), 1);
        assert!((pending[0] - next).length() < 1.5, "{:?}", pending[0]);
        assert!(
            !handle_dots(&h).is_empty(),
            "the newest stretches show their handles"
        );
    }

    #[test]
    fn closing_from_an_end_previews_the_closed_path() {
        let mut h = studio();
        let at = line(&mut h);
        click(&mut h, at[2]);
        h.run_steps(30);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 2)]);
        h.hover_at(at[0]);
        h.run_steps(2);
        assert!(pending_circles(&h).is_empty(), "closing adds no point");
        assert!(!handle_dots(&h).is_empty());
        let got = blue_line_from(&h, at[0]);
        assert!(
            (got.last().copied().unwrap() - at[0]).length() < 0.5,
            "the blue path runs back to its start"
        );
    }

    #[test]
    fn closing_from_the_start_previews_the_closing_and_first_stretches() {
        let mut h = studio();
        let at = line(&mut h);
        click(&mut h, at[0]);
        h.run_steps(30);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0)]);
        h.hover_at(at[2]);
        h.run_steps(2);
        assert!(pending_circles(&h).is_empty(), "closing adds no point");
        let closed = {
            let s = h.state();
            let mut sp = s.ed.doc.edit_path(0).unwrap()[0].clone();
            let uid = s.ed.doc.shapes[0].uid;
            let how = s.ws.curvature_end_curve(uid, 0, true, sp.anchors.len());
            bezier::curvature_close(&mut sp, true, how);
            sp
        };
        let want = handles_of(&h, &closed, &[(2, 0), (0, 1)]);
        assert_eq!(want.len(), 4);
        assert!(
            same_places(handle_dots(&h), &want),
            "the handles of the closing stretch and the first one"
        );
        let got = blue_line_from(&h, at[0]);
        assert!(
            (got.last().copied().unwrap() - at[0]).length() < 0.5,
            "the blue path runs back to its start"
        );
    }

    #[test]
    fn shift_keeps_the_next_point_at_45_degrees() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        h.run_steps(30);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        h.run_steps(1);
        click(&mut h, c + Vec2::new(150.0, 14.0));
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(30);
        let pts = &h.state().ws.view_tools.curve.pts;
        assert_eq!(pts.len(), 2);
        assert!((pts[1].0.y - pts[0].0.y).abs() < 1e-6, "level: {pts:?}");
    }

    #[test]
    fn clicking_the_first_point_closes_a_shape() {
        let mut h = studio();
        let at = three(&h);
        for p in at {
            click(&mut h, p);
        }
        // (Twice over: the rest of a double-click starts nothing new.)
        click(&mut h, at[0]);
        h.hover_at(at[0]);
        h.drag_at(at[0]);
        h.run_steps(1);
        h.drop_at(at[0]);
        h.run_steps(2);
        let s = h.state();
        assert!(s.ws.view_tools.curve.pts.is_empty());
        assert_eq!(s.ed.doc.shapes.len(), 1);
        assert_eq!(s.ed.doc.shapes[0].params.kind, Some(Kind::Fill));
        assert!(matches!(s.ed.doc.shapes[0].geometry, Geometry::Fill { .. }));
        let path = s.ed.doc.edit_path(0).unwrap();
        assert!(path[0].closed);
        assert_eq!(path[0].anchors.len(), 3);
        assert!(
            path[0].anchors.iter().all(|a| a.is_smooth()),
            "smooth all round"
        );
        // Two points can't close: a click on the first is on a point, and
        // adds nothing.
        let mut h = studio();
        click(&mut h, at[0]);
        click(&mut h, at[1]);
        click(&mut h, at[0]);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 2);
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    #[test]
    fn corners_drags_and_backspace_shape_the_path_being_drawn() {
        let mut h = studio();
        let at = three(&h);
        click(&mut h, at[0]);
        // Alt-click: a corner from the start.
        with_alt(&mut h, |h| click(h, at[1]));
        click(&mut h, at[2]);
        let flags = |h: &Harness<'_, Studio>| -> Vec<bool> {
            h.state().ws.view_tools.curve.pts.iter().map(|p| p.1).collect()
        };
        assert_eq!(flags(&h), [false, true, false]);
        // Alt-click it again: smooth. Double-click it: a corner again.
        with_alt(&mut h, |h| click(h, at[1]));
        assert_eq!(flags(&h), [false, false, false]);
        // (A moment later: these two clicks are the double-click.)
        h.run_steps(30);
        click(&mut h, at[1]);
        h.hover_at(at[1]);
        h.drag_at(at[1]);
        h.run_steps(1);
        h.drop_at(at[1]);
        h.run_steps(2);
        assert_eq!(flags(&h), [false, true, false]);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 3, "no point added");
        // Drag the middle point up: it moves, and nothing else is added.
        let to = at[1] + Vec2::new(20.0, -60.0);
        h.hover_at(at[1]);
        h.run_steps(1);
        h.drag_at(at[1]);
        h.run_steps(1);
        for k in 1..=4 {
            h.hover_at(at[1] + (to - at[1]) * (k as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(2);
        let s = h.state();
        assert_eq!(s.ws.view_tools.curve.pts.len(), 3);
        let moved = s.ws.view.to_screen(s.ws.canvas_rect, s.ws.view_tools.curve.pts[1].0);
        assert!((moved - to).length() < 1.5, "{moved:?}");
        // Backspace: the point last touched goes (the middle one); again,
        // the last.
        h.key_press(Key::Backspace);
        h.run_steps(1);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 2);
        let left = h.state().ws.view_tools.curve.pts[1].0;
        let s = h.state();
        assert!((s.ws.view.to_screen(s.ws.canvas_rect, left) - at[2]).length() < 1.0);
        h.key_press(Key::Backspace);
        h.run_steps(1);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1);
        // One point is nothing to keep: Escape ends it, with no object.
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ws.view_tools.curve.pts.is_empty());
        assert!(h.state().ed.doc.shapes.is_empty() && h.state().ed.undo.is_empty());
        assert_eq!(
            h.state().ws.tool,
            Tool::Curvature,
            "Escape ended the line, not the tool"
        );
    }

    #[test]
    fn another_tool_ends_the_line_keeping_it() {
        let mut h = studio();
        let at = three(&h);
        for p in at {
            click(&mut h, p);
        }
        h.key_press(Key::V);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert!(h.state().ws.view_tools.curve.pts.is_empty());
    }

    #[test]
    fn a_click_elsewhere_right_after_closing_starts_the_next_shape() {
        let mut h = studio();
        let at = three(&h);
        for p in at {
            click(&mut h, p);
        }
        click(&mut h, at[0]);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        // At once, well away from where it closed: a first point.
        let away = at[0] + Vec2::new(-80.0, 120.0);
        h.hover_at(away);
        h.drag_at(away);
        h.run_steps(1);
        h.drop_at(away);
        h.run_steps(2);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1);
        // Space held (to pan): a press places nothing.
        h.key_down(Key::Space);
        h.run_steps(1);
        click(&mut h, at[1]);
        h.key_up(Key::Space);
        h.run_steps(1);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1);
    }

    /// A line through [`three`], ended and selected: what the tool edits.
    fn line(h: &mut Harness<'_, Studio>) -> [Pos2; 3] {
        let at = three(h);
        for p in at {
            click(h, p);
        }
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        at
    }

    fn anchors(h: &Harness<'_, Studio>) -> Vec<Anchor> {
        h.state().ed.doc.edit_path(0).unwrap()[0].anchors.clone()
    }

    fn on_screen(h: &Harness<'_, Studio>, p: P) -> Pos2 {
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

    #[test]
    fn a_drawn_paths_point_is_dragged_and_only_the_stretches_at_it_move() {
        let mut h = studio();
        let at = line(&mut h);
        let was = anchors(&h);
        let steps = h.state().ed.undo.len();
        // A click picks the point, and changes nothing.
        click(&mut h, at[1]);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 1)]);
        assert_eq!(h.state().ed.undo.len(), steps);
        assert!(h.state().ws.view_tools.curve.pts.is_empty(), "no new path");
        // Dragged: it's where it was let go, still smooth; the ends stay.
        let to = at[1] + Vec2::new(30.0, -50.0);
        h.run_steps(30);
        drag(&mut h, at[1], to);
        let now = anchors(&h);
        assert_eq!(h.state().ed.undo.len(), steps + 1, "one step");
        assert_eq!(now.len(), 3);
        assert!((on_screen(&h, now[1].p) - to).length() < 1.5);
        assert!(now[1].is_smooth());
        assert!(now[0].p.dist(was[0].p) < 0.01 && now[2].p.dist(was[2].p) < 0.01);
        assert!(h.state().ed.design.stitch_count() > 10, "and it's sewn again");
    }

    #[test]
    fn a_double_click_turns_a_point_of_a_path_between_smooth_and_corner() {
        let mut h = studio();
        let at = line(&mut h);
        let double = |h: &mut Harness<'_, Studio>| {
            h.run_steps(30);
            click(h, at[1]);
            click(h, at[1]);
        };
        double(&mut h);
        let a = anchors(&h);
        assert!(!a[1].has_handles(), "a corner: no handles");
        assert_eq!(a.len(), 3);
        assert!(h.state().ws.status.contains("corner"), "{}", h.state().ws.status);
        // Again: smooth, by the circle through it and its neighbours.
        double(&mut h);
        let a = anchors(&h);
        let want = bezier::smooth_handles(a[0].p, a[1].p, a[2].p).unwrap();
        assert!(a[1].h_in.dist(want.0) < 0.5 && a[1].h_out.dist(want.1) < 0.5);
        // Alt-click does the same.
        h.run_steps(30);
        with_alt(&mut h, |h| click(h, at[1]));
        assert!(!anchors(&h)[1].has_handles());
    }

    #[test]
    fn a_click_on_the_outline_adds_a_point_and_backspace_takes_one_out() {
        let mut h = studio();
        line(&mut h);
        let was = h.state().ed.doc.edit_path(0).unwrap()[0].clone();
        let mid = bezier::cubic_at(&was.cubic(0, 1), 0.5);
        let spot = on_screen(&h, mid);
        click(&mut h, spot);
        let now = h.state().ed.doc.edit_path(0).unwrap()[0].clone();
        assert_eq!(now.anchors.len(), 4);
        assert!((on_screen(&h, now.anchors[1].p) - spot).length() < 1.5);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 1)]);
        // The curve is where it was.
        for t in [0.2, 0.5, 0.8] {
            let p = bezier::cubic_at(&was.cubic(1, 2), t);
            assert!(bezier::hit_segment(&vec![now.clone()], p, 0.05).is_some());
        }
        // Backspace: the picked point goes, and the curve follows the
        // three that are left, as the tool draws through them.
        h.key_press(Key::Backspace);
        h.run_steps(3);
        let left = anchors(&h);
        assert_eq!(left.len(), 3);
        let pts: Vec<(P, bool)> = left.iter().map(|a| (a.p, false)).collect();
        let drawn = bezier::curvature_spline(&pts, false);
        for (a, b) in left.iter().zip(&drawn.anchors) {
            assert!(a.h_in.dist(b.h_in) < 0.5 && a.h_out.dist(b.h_out) < 0.5);
        }
        assert!(h.state().ws.path_edit.selected.is_empty());
    }

    #[test]
    fn a_path_goes_on_from_its_end_and_closes_on_the_other() {
        let mut h = studio();
        let at = line(&mut h);
        let steps = h.state().ed.undo.len();
        // The end, picked; then a click away goes on from it.
        click(&mut h, at[2]);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 2)]);
        let next = at[2] + Vec2::new(40.0, 120.0);
        h.run_steps(30);
        click(&mut h, next);
        let a = anchors(&h);
        assert_eq!(a.len(), 4);
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "the same path, not a new one");
        assert!((on_screen(&h, a[3].p) - next).length() < 1.5);
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 3)]);
        assert_eq!(h.state().ed.undo.len(), steps + 1);
        // And once more: the end just placed curves through its neighbours,
        // as it would in a path drawn in one go.
        let last = next + Vec2::new(-160.0, 60.0);
        h.run_steps(30);
        click(&mut h, last);
        let a = anchors(&h);
        assert_eq!(a.len(), 5);
        let want = bezier::smooth_handles(a[2].p, a[3].p, a[4].p).unwrap();
        assert!(a[3].h_in.dist(want.0) < 0.5 && a[3].h_out.dist(want.1) < 0.5);
        // A click on the other end closes it.
        h.run_steps(30);
        click(&mut h, at[0]);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert!(path[0].closed);
        assert_eq!(path[0].anchors.len(), 5);
        assert!(h.state().ws.path_edit.selected.is_empty());
    }

    #[test]
    fn a_selected_path_is_the_tools_until_a_click_away_from_it() {
        let mut h = studio();
        let at = line(&mut h);
        // Over the path with nothing held: nothing is drawn.
        h.hover_at(at[1]);
        h.run_steps(2);
        assert!(h.state().ws.view_tools.curve.pts.is_empty());
        // A click away starts a new path, and the old one is as it was.
        h.run_steps(30);
        click(&mut h, at[1] + Vec2::new(0.0, 220.0));
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1);
        assert_eq!(anchors(&h).len(), 3);
    }

    #[test]
    fn turning_curvatures_smart_guides_off_places_points_where_clicked() {
        let mut h = studio();
        let doc = zigzag::document::Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
                <rect id="square" x="10" y="10" width="10" height="10" fill="#aa0000"/>
            </svg>"##,
            "target",
            None,
        )
        .unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().set_selection(&[]);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Curvature);
        let corner = h.state().ed.doc.edit_path(0).unwrap()[0].anchors[0].p;
        let near = on_screen(&h, corner) + Vec2::new(4.0, 3.0);
        let raw = h.state().ws.view.to_design(h.state().ws.canvas_rect, near);
        h.state_mut().prefs.pen_smart_guides = false;
        h.run_steps(1);
        click(&mut h, near);
        let pts = &h.state().ws.view_tools.curve.pts;
        assert_eq!(pts.len(), 1);
        assert_eq!(pts[0].0, raw);
        assert!(raw.dist(corner) > 0.5, "didn't snap to the corner: {:?}", pts[0].0);

        // Back on, a new path snaps to the corner.
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.state_mut().prefs.pen_smart_guides = true;
        h.run_steps(1);
        click(&mut h, near);
        let pts = &h.state().ws.view_tools.curve.pts;
        assert_eq!(pts.len(), 1);
        assert_eq!(pts[0].0, corner);
    }

    #[test]
    fn escape_lets_go_of_the_end_and_a_click_away_draws_a_new_path() {
        let mut h = studio();
        let at = line(&mut h);
        click(&mut h, at[2]);
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ws.path_edit.selected.is_empty());
        assert_eq!(h.state().ws.tool, Tool::Curvature);
        h.run_steps(30);
        click(&mut h, at[2] + Vec2::new(60.0, 140.0));
        assert_eq!(anchors(&h).len(), 3, "the path is as it was");
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1, "a new one begun");
    }

    /// Two squares, 6 mm apart, sewn in one piece of thread; the right
    /// one selected.
    fn two_squares(h: &mut Harness<'_, Studio>) -> usize {
        use serde_json::json;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.prefs.smart_guides = false;
        s.request_fit();
        let right = s.ed.names.iter().position(|n| n == "right").unwrap();
        s.set_selection(&[right]);
        for _ in 0..200 {
            h.run_steps(1);
            if h.state().plan_is_current() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(3);
        assert!(h.state().plan_is_current());
        right
    }

    #[test]
    fn a_fills_direction_line_is_edited_as_its_outline_is_and_stays_open() {
        use crate::path_edit::set_fill_line;
        let mut h = studio();
        let i = two_squares(&mut h);
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let (c, w) = (b.center(), b.width());
        let at = [P::new(c.x - 0.3 * w, c.y), P::new(c.x, c.y - 0.2 * w), P::new(c.x + 0.3 * w, c.y)];
        let line = bezier::curvature_spline(&at.map(|p| (p, false)), false);
        h.state_mut()
            .structural(|d| {
                d.shapes[i].params.kind = Some(Kind::Fill);
                set_fill_line(&mut d.shapes[i], Some(&line));
                Ok(())
            })
            .unwrap();
        h.run_steps(3);
        let line_of = |h: &Harness<'_, Studio>| zigzag::design::fill_line_path(&h.state().ed.doc.shapes[i]);
        let outline = h.state().ed.doc.edit_path(i).unwrap();
        let p = h.state_mut().editable_path().unwrap();
        assert_eq!(h.state().ws.path_edit.line, LineSlot::At(1), "after the outline");
        assert_eq!(p[1].anchors.len(), 3);

        // Its middle point dragged: the line's, and the outline is as it was.
        let to = at[1] + P::new(0.0, -0.2 * w);
        let (from, onto) = (on_screen(&h, at[1]), on_screen(&h, to));
        drag(&mut h, from, onto);
        let now = line_of(&h).expect("still a line");
        assert!(now.anchors[1].p.dist(to) < 0.02 * w, "{:?}", now.anchors[1].p);
        assert_eq!(h.state().ed.doc.edit_path(i).unwrap(), outline);

        // An end picked, then the other clicked: an outline would close;
        // a line never does.
        h.run_steps(30);
        let end = on_screen(&h, at[2]);
        click(&mut h, end);
        h.run_steps(30);
        let start = on_screen(&h, at[0]);
        click(&mut h, start);
        let now = line_of(&h).expect("still a line");
        assert!(!now.closed);
        assert_eq!(now.anchors.len(), 3);

        // A point taken out leaves two, straight across: that's the
        // fill's angle, and no line.
        h.key_press(Key::Backspace);
        h.run_steps(3);
        assert!(line_of(&h).is_none(), "two points straight across are an angle");
        assert_eq!(h.state().ed.doc.edit_path(i).unwrap(), outline);
        // A curve between two, and one of them taken out: one point isn't
        // a line either, and the outline is still all there.
        let mut curve = bezier::curvature_spline(&[(at[0], false), (at[2], false)], false);
        curve.anchors[0].h_out = at[1];
        h.state_mut()
            .structural(|d| {
                set_fill_line(&mut d.shapes[i], Some(&curve));
                Ok(())
            })
            .unwrap();
        h.run_steps(3);
        assert_eq!(line_of(&h).map(|l| l.anchors.len()), Some(2));
        h.run_steps(30);
        let end = on_screen(&h, at[2]);
        click(&mut h, end);
        assert_eq!(h.state().ws.path_edit.selected, vec![(1, 1)]);
        h.key_press(Key::Backspace);
        h.run_steps(3);
        assert!(line_of(&h).is_none(), "one point isn't a line");
        assert_eq!(h.state().ws.path_edit.line, LineSlot::None);
        assert_eq!(h.state().ed.doc.edit_path(i).unwrap(), outline);
        assert_eq!(h.state().ed.doc.shapes.len(), 2);
    }

    #[test]
    fn the_connection_to_the_selected_object_is_not_the_curvature_tools() {
        let mut h = studio();
        let i = two_squares(&mut h);
        assert_eq!(h.state().ed.design.bridges.len(), 1);
        let (a, b) = h.state().ed.design.bridges[0];
        let path = h.state_mut().editable_path().unwrap();
        let slot = h.state().ws.path_edit.route.clone().expect("the connection, in its path");
        assert_eq!(path.len(), slot.at + 1);
        let undo = h.state().ed.undo.len();
        // A press on the middle of it adds no point to it: it's a click
        // away from the outline, and begins a new path.
        let mid = on_screen(&h, a.lerp(b, 0.5));
        click(&mut h, mid);
        assert!(h.state().ed.doc.shapes[i].params.via.is_none());
        assert_eq!(h.state().ed.undo.len(), undo);
        assert_eq!(h.state().ws.view_tools.curve.pts.len(), 1, "a new path begun");
        h.key_press(Key::Escape);
        h.run_steps(3);
        // The outline is still the tool's, with the connection beside it.
        h.state_mut().set_selection(&[i]);
        h.run_steps(3);
        let outline = h.state().ed.doc.edit_path(i).unwrap();
        let corner = outline[0].anchors[0].p;
        let to = corner + P::new(-1.0, -2.0);
        let (from, onto) = (on_screen(&h, corner), on_screen(&h, to));
        h.run_steps(30);
        drag(&mut h, from, onto);
        let now = h.state().ed.doc.edit_path(i).unwrap();
        assert!(now[0].anchors.iter().any(|q| q.p.dist(to) < 0.3), "{:?}", now[0].anchors);
        assert!(h.state().ed.doc.shapes[i].params.via.is_none());
    }
}

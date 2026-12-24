//! The Pen tool, the way Illustrator's works (after VectorCraft's `pen.rs`).
//!
//! The tool's code is the editor's (`zigzag::editor::tools::pen`);
//! what's here is its keys, the studio's calls into it, and its tests through the window.
//!
//! - Click for a corner point; click-drag for a smooth point (the handle you
//!   pull leads the curve on; the other mirrors it). Option while dragging
//!   moves only the leading handle. Shift keeps new points and handles at 45°.
//!   Hold Space while dragging to move the point you're placing.
//! - Click the last point to make it a corner (drag from it for a new handle).
//! - Click the first point to close the shape (drag there to shape the
//!   closing curve).
//! - While drawing, Option lends the Anchor Point tool to the path being
//!   drawn: drag a segment to bend it, a handle to move it alone (click its
//!   end to take it in), drag from a point for new smooth handles (click a
//!   smooth point for a corner). Cmd lends Direct Selection: drag a point,
//!   handles and all, or a handle (a smooth point stays smooth); Cmd-click
//!   elsewhere ends the path.
//! - Enter, Esc or another tool ends an open path.
//! - With a path selected: click an open end to continue it, click the
//!   outline to add a point, a point to delete it; Option-click a point to
//!   turn it corner ↔ smooth, Option-drag from it to pull new handles,
//!   Option-drag a segment to bend it or a handle to move it alone.
//!
//! A hint by the cursor says what a click will do: * new path, + add point,
//! − delete point, o close, / continue, ^ convert, & join.

use crate::app::{Studio, Tool};
use eframe::egui::{self, Key};
#[allow(unused_imports)]
pub use zigzag::editor::tools::pen::*;

impl Studio {
    /// Keys for the pen. Returns true when it used the key.
    pub fn pen_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.ws.tool != Tool::Pen || crate::stitch_bar::typing(ctx) {
            return false;
        }
        if self.ws.view_tools.pen.is_empty() {
            return false;
        }
        let (enter, back, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Backspace)
                    || i.consume_key(egui::Modifiers::NONE, Key::Delete),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        if enter || esc {
            // Illustrator: Enter or Esc ends the path, keeping it.
            self.finish_pen(false);
        }
        if back {
            self.ws.view_tools.pen.pop();
            if self.ws.view_tools.pen.is_empty() {
                self.ws.view_tools.pen_continue = None;
            }
        }
        enter || back || esc
    }

    /// `Workspace::finish_pen` (in `zigzag::editor::tools::pen`), with the window told and answered.
    pub fn finish_pen(&mut self, closed: bool) {
        self.tell_ws();
        self.ws.finish_pen(&mut self.ed, closed);
        self.after_ws();
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use crate::app::{Studio, Tool};
    #[allow(unused_imports)]
    use crate::view_tools::PenMode;
    #[allow(unused_imports)]
    use eframe::egui::{self, Color32, Key, Pos2, Rect, Stroke, Vec2};
    #[allow(unused_imports)]
    use zigzag::bezier::{self, Anchor, AnchorRef, SubPath};
    #[allow(unused_imports)]
    use zigzag::geom::P;
    #[allow(unused_imports)]
    use zigzag::params::Kind;
    #[allow(unused_imports)]
    use zigzag::{i18n::tr, tr, trn};
    use egui_kittest::Harness;

    fn studio() -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        h.state_mut().set_tool(Tool::Pen);
        h.run_steps(1);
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
        h.run_steps(2);
    }

    #[test]
    fn a_closed_pen_shape_can_be_just_a_satin_outline_from_the_toolbar() {
        use egui_kittest::kittest::Queryable;
        use crate::commands::Action;
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        for v in [Vec2::ZERO, Vec2::new(112., 0.), Vec2::new(55., 82.), Vec2::ZERO] {
            click(&mut h, c + v);
        }
        let (i, edge) = h.state().thread_pair().expect("closed Pen shape");
        assert_eq!(edge, None);
        let color = h.state().ed.doc.shapes[i].color;
        let undo = h.state().ed.undo.len();
        h.get_by_label("Outline thread: None").click();
        h.run_steps(5);
        assert!(h.state().picker_targets().is_empty());
        h.get_by_label("None").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.undo.len(), undo);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        h.get_by_label("Thread Color").click();
        h.run_steps(6);
        h.get_by_label("None").click();
        h.run_steps(6);
        let (fill, Some(o)) = h.state().thread_pair().unwrap() else { panic!("missing edge") };
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert_eq!(h.state().ed.doc.shapes[fill].params.kind, Some(Kind::Skip));
        assert!(!h.state().ed.doc.shapes[fill].params.hidden());
        assert_eq!(h.state().ed.doc.shapes[o].params.kind, Some(Kind::Run));
        assert_eq!(h.state().ed.doc.shapes[o].color, color);
        h.state_mut().close_picker();
        h.run_steps(4);
        // The Pen also has a Satin mode. Click the Stitch tile in the right dock.
        h.query_all_by_label("Satin")
            .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .unwrap().click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[o].params.kind, Some(Kind::Satin));
        assert_eq!(h.state().ed.doc.shapes[fill].params.kind, Some(Kind::Skip));
        assert_eq!(h.state().action_checked(Action::Kind(Kind::Satin)), Some(true));
        assert_eq!(h.state().ed.design.per_shape[fill], 0);
        assert!(h.state().ed.design.per_shape[o] > 0);
        for _ in 0..2 {
            h.state_mut().run_action(Action::Undo);
            h.run_steps(4);
        }
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().ed.doc.shapes[i].params.kind, Some(Kind::Fill));
    }

    #[test]
    fn option_drag_breaks_the_handle_and_clicking_the_last_point_makes_a_corner() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        // Option-drag: only the leading handle moves.
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        drag(
            &mut h,
            c + Vec2::new(100.0, 0.0),
            c + Vec2::new(140.0, 40.0),
        );
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
        let a = h.state().ws.view_tools.pen[1];
        assert_eq!(a.h_in, a.p, "the trailing handle stayed put");
        assert!(a.h_out != a.p);
        // Clicking the last point drops its leading handle.
        click(&mut h, c + Vec2::new(100.0, 0.0));
        let a = h.state().ws.view_tools.pen[1];
        assert_eq!(a.h_out, a.p);
        assert_eq!(h.state().ws.view_tools.pen.len(), 2, "no new point");
        // Esc ends the path and keeps it.
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert!(h.state().ws.view_tools.pen.is_empty());
    }

    #[test]
    fn clicking_an_open_end_continues_the_path() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        click(&mut h, c + Vec2::new(120.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        // The new line is selected: click its end, add a point, finish.
        click(&mut h, c + Vec2::new(120.0, 0.0));
        assert_eq!(h.state().ws.view_tools.pen.len(), 2, "picked up the path");
        click(&mut h, c + Vec2::new(120.0, 100.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "the same object, longer");
        let path = h.state_mut().editable_path().unwrap();
        assert_eq!(path[0].anchors.len(), 3);
        // Continue from the other end and close it into a triangle.
        click(&mut h, c);
        assert_eq!(h.state().ws.view_tools.pen.len(), 3);
        click(&mut h, c + Vec2::new(120.0, 100.0));
        h.run_steps(3);
        let path = h.state_mut().editable_path().unwrap();
        assert!(path[0].closed, "{path:?}");
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
    }

    /// Make object 0 a satin moved all to one side (`pos`), and say where
    /// its first line runs: its height and from where to where across.
    fn satin_at(h: &mut Harness<'_, Studio>, pos: f64) -> (f64, f64, f64) {
        let d = &mut h.state_mut().ed.doc;
        d.shapes[0].params.kind = Some(zigzag::params::Kind::Satin);
        d.shapes[0].params.satin_position = Some(pos);
        d.sync().unwrap();
        let zigzag::svg::Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else { panic!() };
        let l = &lines[0].0;
        (l[0].y, l[0].x.min(l[1].x), l[0].x.max(l[1].x))
    }

    /// Whether object 0's satin is all above height `y` along the middle of
    /// `x0..x1` (y down: above is less).
    fn satin_above(h: &Harness<'_, Studio>, (y, x0, x1): (f64, f64, f64)) -> bool {
        let m = (x1 - x0) * 0.2;
        let pts: Vec<P> = zigzag::design::satin_rails(&h.state().ed.doc.shapes[0])
            .into_iter()
            .flat_map(|r| {
                let r = r.unwrap();
                r.a.into_iter().chain(r.b).collect::<Vec<_>>()
            })
            .filter(|q| q.x > x0 + m && q.x < x1 - m && (q.y - y).abs() < (x1 - x0))
            .collect();
        !pts.is_empty() && pts.iter().all(|q| q.y <= y + 1e-6)
    }

    #[test]
    fn continuing_a_line_from_its_start_keeps_its_satin_on_its_side() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        click(&mut h, c + Vec2::new(120.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        // Drawn left to right, 100% is above it.
        let line = satin_at(&mut h, 100.0);
        assert!(satin_above(&h, line));
        // Taken up at its start and drawn on from there: it runs the other way.
        click(&mut h, c);
        click(&mut h, c + Vec2::new(-80.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_position, Some(0.0));
        assert!(satin_above(&h, line), "still above");
        // From its end (now the left one) it runs on the same way: the
        // number stays.
        click(&mut h, c + Vec2::new(-80.0, 0.0));
        click(&mut h, c + Vec2::new(-160.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_position, Some(0.0));
        assert!(satin_above(&h, line));
    }

    #[test]
    fn drawing_onto_a_lines_end_keeps_its_satin_on_its_side() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        click(&mut h, c + Vec2::new(120.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        let line = satin_at(&mut h, 100.0);
        // A new line ending on its end: the joined line runs into it from
        // there, the other way.
        h.state_mut().set_selection(&[]);
        h.run_steps(1);
        click(&mut h, c + Vec2::new(200.0, 0.0));
        click(&mut h, c + Vec2::new(120.0, 0.0));
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "joined");
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_position, Some(0.0));
        assert!(satin_above(&h, line), "still above");
    }

    #[test]
    fn shift_keeps_points_at_45_degrees() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        click(&mut h, c + Vec2::new(100.0, 12.0));
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
        let pen = &h.state().ws.view_tools.pen;
        assert!((pen[1].p.y - pen[0].p.y).abs() < 1e-6, "level");
    }

    #[test]
    fn points_snap_onto_other_paths_anchors() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        // A line to snap to.
        click(&mut h, c + Vec2::new(-150.0, -80.0));
        click(&mut h, c + Vec2::new(150.0, -80.0));
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let line = h.state().ed.doc.edit_path(0).unwrap();
        let end = line[0].anchors[1].p;
        // A new path whose first click is 3 px off that end: it lands on it
        // (no join: it's a new path's first point).
        h.state_mut().set_selection(&[]);
        h.run_steps(1);
        let near = h.state().ws.view.to_screen(h.state().ws.canvas_rect, end) + Vec2::new(3.0, -2.0);
        // Far first, so this is the second point.
        click(&mut h, c + Vec2::new(0.0, 200.0));
        click(&mut h, near);
        h.run_steps(1);
        // Clicking an open end while drawing joins the paths into one.
        assert_eq!(h.state().ed.doc.shapes.len(), 1, "joined, not a second object");
        let joined = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].anchors.len(), 3);
        assert!(joined[0].anchors.iter().any(|a| a.p.dist(end) < 1e-6));
        assert!(h.state().ws.view_tools.pen.is_empty(), "the path ended");
    }

    #[test]
    fn a_new_point_lands_exactly_on_an_anchor_nearby() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        // A closed triangle.
        for p in [
            Vec2::new(-100.0, 60.0),
            Vec2::new(100.0, 60.0),
            Vec2::new(0.0, -100.0),
        ] {
            click(&mut h, c + p);
        }
        click(&mut h, c + Vec2::new(-100.0, 60.0));
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let tri = h.state().ed.doc.edit_path(0).unwrap();
        let apex = tri[0]
            .anchors
            .iter()
            .map(|a| a.p)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        h.state_mut().set_selection(&[]);
        h.run_steps(1);
        let near = h.state().ws.view.to_screen(h.state().ws.canvas_rect, apex) + Vec2::new(4.0, 3.0);
        click(&mut h, near);
        assert_eq!(
            h.state().ws.view_tools.pen[0].p,
            apex,
            "snapped onto the anchor"
        );

        // Turning Smart Guides off for the Pen (and Curvature) in Settings
        // turns that off: a click stays where it was put.
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.state_mut().prefs.pen_smart_guides = false;
        h.run_steps(1);
        let raw = h.state().ws.view.to_design(h.state().ws.canvas_rect, near);
        click(&mut h, near);
        let placed = h.state().ws.view_tools.pen[0].p;
        assert_eq!(placed, raw);
        assert!(placed.dist(apex) > 0.5, "didn't snap to the anchor: {placed:?}");

        // Back on, it snaps again.
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.state_mut().prefs.pen_smart_guides = true;
        h.run_steps(1);
        click(&mut h, near);
        assert_eq!(h.state().ws.view_tools.pen[0].p, apex);
    }

    #[test]
    fn turning_pen_grid_snap_off_places_points_where_clicked() {
        let mut h = studio();
        h.state_mut().ws.view_tools.grid = true;
        h.run_steps(2);
        let c = h.state().ws.canvas_rect.center();
        let probe = h.state().ws.view.to_design(h.state().ws.canvas_rect, c + Vec2::new(120.0, 90.0));
        let target = h.state().ws.snap_to_grid(probe);
        let at = h.state().ws.view.to_screen(
            h.state().ws.canvas_rect,
            target + P::new(0.03, 0.02),
        );
        let raw = h.state().ws.view.to_design(h.state().ws.canvas_rect, at);
        assert_eq!(h.state().ws.snap_to_grid(raw), target);
        let base = h.state().ws.view.to_design(h.state().ws.canvas_rect, c);
        assert!(target.dist(base) > h.state().ws.snap_tol() * 2.0);

        click(&mut h, at);
        assert_eq!(h.state().ws.view_tools.pen[0].p, target, "snapped to the grid");

        // Only the grid snap is turned off: smart guides stay on.
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.state_mut().prefs.pen_grid = false;
        assert!(h.state().prefs.pen_smart_guides && !h.state().prefs.pen_grid);
        h.run_steps(1);
        click(&mut h, at);
        assert_eq!(
            h.state().ws.view_tools.pen[0].p,
            raw,
            "stayed where clicked with grid snapping off"
        );
    }

    fn scr(h: &Harness<'_, Studio>, p: P) -> Pos2 {
        h.state().ws.view.to_screen(h.state().ws.canvas_rect, p)
    }

    fn with_mods(
        h: &mut Harness<'_, Studio>,
        m: egui::Modifiers,
        f: impl FnOnce(&mut Harness<'_, Studio>),
    ) {
        h.event(egui::Event::ModifiersChanged(m));
        h.run_steps(1);
        f(h);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
    }

    #[test]
    fn a_quick_tap_still_places_a_point() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        h.hover_at(c);
        h.run_steps(1);
        // Press and release in one frame, as a trackpad tap can arrive.
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: c,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(2);
        assert_eq!(h.state().ws.view_tools.pen.len(), 1);
    }

    #[test]
    fn option_reshapes_the_path_being_drawn() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        click(&mut h, c + Vec2::new(200.0, 0.0));
        // Option-drag the straight segment's middle: it bends under the pointer.
        let (a, b) = (h.state().ws.view_tools.pen[0], h.state().ws.view_tools.pen[1]);
        let mid = bezier::cubic_at(&[a.p, a.h_out, b.h_in, b.p], 0.5);
        let from = scr(&h, mid);
        with_mods(&mut h, egui::Modifiers::ALT, |h| {
            drag(h, from, from + Vec2::new(0.0, 60.0))
        });
        let pen = h.state().ws.view_tools.pen.clone();
        assert_eq!(pen.len(), 2, "no new point");
        let bent = bezier::cubic_at(&[pen[0].p, pen[0].h_out, pen[1].h_in, pen[1].p], 0.5);
        let want = h
            .state()
            .ws.view
            .to_design(h.state().ws.canvas_rect, from + Vec2::new(0.0, 60.0));
        assert!(bent.dist(want) < 3.0, "{bent:?} {want:?}");
        // A smooth point next: Option-drag one of its handles moves it alone.
        drag(
            &mut h,
            c + Vec2::new(300.0, 100.0),
            c + Vec2::new(360.0, 100.0),
        );
        let p2 = h.state().ws.view_tools.pen[2];
        assert!(p2.is_smooth());
        let from = scr(&h, p2.h_in);
        with_mods(&mut h, egui::Modifiers::ALT, |h| {
            drag(h, from, from + Vec2::new(0.0, -50.0))
        });
        let q2 = h.state().ws.view_tools.pen[2];
        assert_eq!(q2.h_out, p2.h_out, "the other handle stayed");
        assert!(q2.h_in != p2.h_in);
        // Option-click a smooth point: a corner.
        let mut h2 = studio();
        click(&mut h2, c);
        drag(
            &mut h2,
            c + Vec2::new(150.0, 0.0),
            c + Vec2::new(200.0, 40.0),
        );
        click(&mut h2, c + Vec2::new(300.0, 0.0));
        assert!(h2.state().ws.view_tools.pen[1].has_handles());
        let at = scr(&h2, h2.state().ws.view_tools.pen[1].p);
        with_mods(&mut h2, egui::Modifiers::ALT, |h| click(h, at));
        let p = h2.state().ws.view_tools.pen[1];
        assert!(!p.has_handles(), "{p:?}");
        assert_eq!(h2.state().ws.view_tools.pen.len(), 3);
    }

    #[test]
    fn cmd_moves_points_and_handles_while_drawing() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        drag(
            &mut h,
            c + Vec2::new(150.0, 0.0),
            c + Vec2::new(200.0, 40.0),
        );
        let before = h.state().ws.view_tools.pen[1];
        // Cmd-drag the point: it moves, handles and all.
        let at = scr(&h, before.p);
        with_mods(&mut h, egui::Modifiers::COMMAND, |h| {
            drag(h, at, at + Vec2::new(0.0, 50.0))
        });
        let moved = h.state().ws.view_tools.pen[1];
        let d = moved.p - before.p;
        assert!(d.len() > 1.0 && d.x.abs() < 1e-6, "{d:?}");
        assert!(((moved.h_out - moved.p) - (before.h_out - before.p)).len() < 1e-6);
        // Cmd-drag its handle: it stays smooth.
        let at = scr(&h, moved.h_out);
        with_mods(&mut h, egui::Modifiers::COMMAND, |h| {
            drag(h, at, at + Vec2::new(-20.0, 60.0))
        });
        let a = h.state().ws.view_tools.pen[1];
        assert!(a.is_smooth(), "{a:?}");
        assert!(a.h_out != moved.h_out);
        // And drawing goes on.
        click(&mut h, c + Vec2::new(300.0, -80.0));
        assert_eq!(h.state().ws.view_tools.pen.len(), 3);
    }

    #[test]
    fn option_bends_a_selected_paths_segment() {
        let mut h = studio();
        let c = h.state().ws.canvas_rect.center();
        click(&mut h, c);
        click(&mut h, c + Vec2::new(200.0, 0.0));
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let undo = h.state().ed.undo.len();
        let from = c + Vec2::new(100.0, 0.0);
        with_mods(&mut h, egui::Modifiers::ALT, |h| {
            drag(h, from, from + Vec2::new(0.0, 60.0))
        });
        let path = h.state_mut().editable_path().unwrap();
        assert_eq!(path[0].anchors.len(), 2, "bent, no point added");
        let bent = bezier::cubic_at(&path[0].cubic(0, 1), 0.5);
        let want = h
            .state()
            .ws.view
            .to_design(h.state().ws.canvas_rect, from + Vec2::new(0.0, 60.0));
        assert!(bent.dist(want) < 3.0, "{bent:?} {want:?}");
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert!(h.state().ws.view_tools.pen.is_empty(), "no new path started");
    }

    #[test]
    fn satin_pen_guides_survive_pen_and_direct_edits_and_reopen() {
        let mut h = studio();
        h.state_mut()
            .set_tool_option(&zigzag::editor::bars::Change::Choose("mode", 2));
        h.run_steps(2);
        let c = h.state().ws.canvas_rect.center();
        let pt = |x, y| c + Vec2::new(x, y);
        for (x, y) in [(-45., -125.), (45., -125.), (45., 125.), (-45., 125.)] {
            click(&mut h, pt(x, y));
        }
        h.key_press(Key::Enter);
        h.run_steps(4);
        assert_eq!(h.state().ws.tool, Tool::Angle);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Satin));
        drag(&mut h, pt(-65., 0.), pt(65., 0.));
        let before = h.state().ed.doc.shapes[0].guides().unwrap().clone();
        assert!(before.rails().is_ok());
        h.state_mut().set_tool(Tool::Pen);
        h.run_steps(2);
        click(&mut h, pt(45., 0.));
        let after = h.state().ed.doc.shapes[0].guides().unwrap().clone();
        assert_eq!(after.outline[0].anchors.len(), 5);
        assert_eq!(after.angle_lines, before.angle_lines);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        drag(&mut h, pt(45., 0.), pt(75., 0.));
        let moved = h.state().ed.doc.shapes[0].guides().unwrap().clone();
        assert_ne!(after.outline, moved.outline);
        assert_eq!(moved.angle_lines, before.angle_lines);
        assert!(moved.rails().is_ok(), "{:?}", moved.rails());
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(2);
        drag(&mut h, pt(-65., 0.), pt(-70., 25.));
        let saved = h.state_mut().ed.doc.to_svg().unwrap();
        let loaded = zigzag::document::Document::from_svg(&saved, "review", None).unwrap();
        let g = loaded.shapes[0].guides().unwrap();
        assert_ne!(g.angle_lines, moved.angle_lines);
        assert!(g.rails().is_ok(), "{:?}", g.rails());
        assert!(loaded.plan().stitch_count() > 0);
    }

    #[test]
    fn satin_pen_respects_an_explicit_tool_change() {
        let mut h = studio();
        h.state_mut()
            .set_tool_option(&zigzag::editor::bars::Change::Choose("mode", 2));
        h.run_steps(2);
        let c = h.state().ws.canvas_rect.center();
        for (x, y) in [(-45., -125.), (45., -125.), (45., 125.), (-45., 125.)] {
            click(&mut h, c + Vec2::new(x, y));
        }
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Satin));
    }
}

//! The Brush: see `zigzag::editor::tools::brush`. What's here are its
//! tests, through the window.

#[cfg(test)]
mod tests {
    use crate::app::Studio;
    use eframe::egui::{self, Pos2, Vec2};
    use zigzag::params::Kind;
    use crate::app::Tool;
    use egui::Key;
    use egui_kittest::Harness;

    #[test]
    fn run_brush_uses_the_chosen_passes_and_saves_them() {
        use zigzag::editor::bars::Change;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        h.state_mut().ws.set_brush_option(&Change::Choose("kind", 1));
        h.state_mut().ws.set_brush_option(&Change::Choose("passes", 1));
        let c = h.state().ws.canvas_rect.center();
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        for i in 1..=10 {
            h.hover_at(c + Vec2::new(10. * i as f32, 0.));
            h.run_steps(1);
        }
        h.drop_at(c + Vec2::new(100., 0.));
        h.run_steps(3);
        let svg = h.state().ed.doc.to_svg().unwrap();
        let doc = zigzag::document::Document::from_svg(&svg, "run", None).unwrap();
        assert_eq!(doc.shapes[0].params.run_repeats(), 2);
        assert_eq!(doc.shapes[0].params.kind, Some(Kind::Run));
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    #[test]
    fn a_slip_as_the_button_comes_up_doesnt_turn_the_strokes_end() {
        for slip in [1.0f32, 2.0, 3.0] {
            let mut h = Harness::builder()
                .with_size(Vec2::new(1400.0, 1000.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
            h.run_steps(2);
            h.key_press(Key::B);
            h.run_steps(1);
            let c = h.state().ws.canvas_rect.center();
            h.hover_at(c);
            h.run_steps(1);
            h.drag_at(c);
            for i in 1..=40 {
                h.hover_at(c + Vec2::new(4.0 * i as f32, 0.0));
                h.run_steps(1);
            }
            let end = c + Vec2::new(160.0, slip);
            h.hover_at(end);
            h.run_steps(1);
            h.drop_at(end);
            h.run_steps(3);
            let path = h.state().ed.doc.edit_path(0).unwrap();
            let n = path[0].anchors.len();
            let s = path[0].cubic(n - 2, n - 1);
            let from = if s[2] == s[3] { s[0] } else { s[2] };
            let d = s[3] - from;
            let turned = d.y.atan2(d.x).to_degrees();
            assert!(turned.abs() < 15.0, "a slip of {slip} turned the end {turned}°");
        }
    }

    #[test]
    fn choose_a_brush_draw_save_and_reopen_the_editable_stroke() {
        use egui_kittest::kittest::Queryable;
        use zigzag::stitch::satin::SatinBrush;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400., 1000.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(3);
        h.key_press(Key::B);
        h.run_steps(3);
        h.get_by_label("Brush style").click();
        h.run_steps(3);
        h.get_by_label("Tapered").click();
        h.run_steps(3);
        assert_eq!(h.state().ws.brush.nib, SatinBrush::Tapered);
        let c = h.state().ws.canvas_rect.center();
        let end = c + Vec2::new(180., 0.);
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        h.hover_at(end);
        h.run_steps(1);
        h.drop_at(end);
        h.run_steps(3);
        let svg = h.state().ed.doc.to_svg().unwrap();
        let doc = zigzag::document::Document::from_svg(&svg, "taper", None).unwrap();
        assert_eq!(doc.shapes.len(), 1);
        assert_eq!(doc.shapes[0].params.satin_brush, Some(SatinBrush::Tapered));
        assert_eq!(doc.edit_path(0).unwrap().len(), 1);
        let rails = zigzag::design::satin_rails(&doc.shapes[0]).remove(0).unwrap();
        let middle = rails.a.len() / 2;
        assert!(rails.a[0].dist(rails.b[0]) < rails.a[middle].dist(rails.b[middle]));
        assert!(doc.plan().stitch_count() > 0);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    /// A flat brush's Angle, in the Brush's bar: a line painted along the
    /// edge sews thin, and the Stitch panel's Angle row has the same
    /// angle, and changes it.
    #[test]
    fn a_flat_brush_held_at_an_angle_paints_thin_along_its_edge() {
        use egui_kittest::kittest::Queryable;
        use zigzag::editor::bars::Change;
        use zigzag::stitch::satin::SatinBrush;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400., 1000.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(3);
        h.key_press(Key::B);
        h.run_steps(3);
        let ids = |s: &Studio| -> Vec<&'static str> {
            s.tool_bar().unwrap().items.iter().map(zigzag::editor::bars::Item::id).collect()
        };
        assert!(!ids(h.state()).contains(&"angle"), "a round brush has no edge");
        h.get_by_label("Brush style").click();
        h.run_steps(3);
        h.get_by_label("Flat").click();
        h.run_steps(3);
        assert!(ids(h.state()).contains(&"angle"));
        assert_eq!(h.state().ws.brush.angle, 45.0);
        h.state_mut().set_tool_option(&Change::Set("angle", 0.0));
        h.state_mut().ws.brush.width_mm = 4.0;
        h.run_steps(2);
        // Along the edge (lying flat): left to right.
        let c = h.state().ws.canvas_rect.center();
        let end = c + Vec2::new(180., 0.);
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        h.hover_at(end);
        h.run_steps(1);
        h.drop_at(end);
        h.run_steps(3);
        let wide = |s: &Studio| {
            let rails = zigzag::design::satin_rails(&s.ed.doc.shapes[0]).remove(0).unwrap();
            let m = rails.a.len() / 2;
            rails.a[m].dist(rails.b[m]) / 10.0
        };
        let p = h.state().ed.doc.shapes[0].params.clone();
        assert_eq!((p.satin_brush, p.satin_brush_angle()), (Some(SatinBrush::Flat), Some(0.0)));
        assert!((wide(h.state()) - 2.0).abs() < 0.05, "{}", wide(h.state()));
        // The stroke is selected: its Angle row is in the Stitch panel
        // (the bar's own put away, with a round brush in hand).
        h.state_mut().set_tool_option(&Change::Choose("nib", 0));
        h.run_steps(3);
        assert!(h.query_all_by_label("Angle").next().is_some(), "the Stitch panel's row");
        // Upright, the same line is across the edge: all its width.
        h.state_mut().ed.doc.shapes[0].params.set_satin_brush_angle(Some(90.0));
        h.run_steps(2);
        assert!((wide(h.state()) - 4.0).abs() < 0.05, "{}", wide(h.state()));
        // A round brush has no edge to hold: no row.
        h.state_mut().ed.doc.shapes[0].params.set_satin_brush(None);
        h.run_steps(3);
        assert!(h.query_all_by_label("Angle").next().is_none());
        // Another brush in the bar starts at its own angle.
        h.state_mut().set_tool_option(&Change::Choose("nib", 1));
        h.state_mut().set_tool_option(&Change::Set("angle", 30.0));
        h.state_mut().set_tool_option(&Change::Choose("nib", 2));
        assert_eq!((h.state().ws.brush.nib, h.state().ws.brush.angle), (SatinBrush::Oval, 0.0));
    }

    #[test]
    fn closing_a_brush_stroke_keeps_the_nib_and_width_on_its_edge() {
        use zigzag::stitch::satin::SatinBrush;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400., 1000.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(3);
        h.key_press(Key::B);
        h.run_steps(2);
        h.state_mut().ws.brush.nib = SatinBrush::Flat;
        h.state_mut().ws.brush.width_mm = 3.5;
        let c = h.state().ws.canvas_rect.center();
        let at = |i: usize| c + Vec2::angled(i as f32 * std::f32::consts::TAU / 60.) * 96.;
        h.hover_at(at(0));
        h.run_steps(1);
        h.drag_at(at(0));
        for i in 1..=60 {
            h.hover_at(at(i));
            h.run_steps(1);
        }
        h.drop_at(at(60));
        h.run_steps(3);
        let svg = h.state().ed.doc.to_svg().unwrap();
        let doc = zigzag::document::Document::from_svg(&svg, "loop", None).unwrap();
        let shape = &doc.shapes[0];
        assert_eq!(shape.params.satin_brush, Some(SatinBrush::Flat));
        assert_eq!(shape.params.width, Some(3.5));
        assert!(shape.params.is_border());
        assert!(zigzag::design::satin_rails(shape).remove(0).unwrap().closed);
    }

    #[test]
    fn b_paints_a_smooth_satin_line() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        assert_eq!(h.state().ws.tool, Tool::Brush);
        let c = h.state().ws.canvas_rect.center();
        // A wobbly wave, painted.
        let at = |k: usize| {
            let t = k as f32 / 60.0;
            c + Vec2::new(
                -200.0 + t * 400.0,
                (t * std::f32::consts::TAU).sin() * 60.0
                    + if k.is_multiple_of(2) { 1.5 } else { -1.5 },
            )
        };
        h.hover_at(at(0));
        h.run_steps(1);
        h.drag_at(at(0));
        h.run_steps(1);
        for k in 1..=60 {
            h.hover_at(at(k));
            h.run_steps(1);
        }
        h.drop_at(at(60));
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let s = &h.state().ed.doc.shapes[0];
        assert_eq!(s.params.kind, Some(Kind::Satin));
        let zigzag::svg::Geometry::Stroke { width, .. } = &s.geometry else {
            panic!("a stroke: {:?}", s.geometry);
        };
        assert!((width - 20.0).abs() < 0.5, "2 mm wide: {width}");
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert!(!path[0].closed);
        assert!(
            path[0].anchors.len() <= 8,
            "smoothed to a few points: {}",
            path[0].anchors.len()
        );
        assert_eq!(h.state().ed.undo.len(), 1);
        assert!(h.state().ed.design.stitch_count() > 50, "it sews");
    }

    /// The Pencil draws a filled shape by default, closed though the
    /// stroke wasn't; with Line, a running stitch left open.
    #[test]
    fn the_pencil_draws_a_filled_shape_closed_for_you() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        h.state_mut().set_tool(Tool::Pencil);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        // Most of a circle, left open.
        let at = |k: usize| {
            let t = k as f32 / 60.0 * std::f32::consts::TAU * 0.8;
            c + Vec2::new(t.cos(), t.sin()) * 150.0
        };
        let draw = |h: &mut Harness<'_, Studio>| {
            h.hover_at(at(0));
            h.run_steps(1);
            h.drag_at(at(0));
            h.run_steps(1);
            for k in 1..=60 {
                h.hover_at(at(k));
                h.run_steps(1);
            }
            h.drop_at(at(60));
            h.run_steps(3);
        };
        draw(&mut h);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let s = &h.state().ed.doc.shapes[0];
        assert_eq!(s.params.kind, Some(Kind::Fill));
        assert!(matches!(s.geometry, zigzag::svg::Geometry::Fill { .. }), "filled: {:?}", s.geometry);
        assert!(h.state().ed.design.stitch_count() > 100, "it sews");
        // (No settings: the stitch type, set after, is the one setting.)
        assert!(h.state().ws.tool_bar().is_none());
    }

    #[test]
    fn alt_paints_a_straight_line_and_shift_levels_it() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT | egui::Modifiers::SHIFT));
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        // A wobbly path on: only where it ends counts.
        for k in 1..=20 {
            h.hover_at(c + Vec2::new(k as f32 * 10.0, if k % 2 == 0 { 30.0 } else { -10.0 }));
            h.run_steps(1);
        }
        let end = c + Vec2::new(200.0, 16.0);
        h.hover_at(end);
        h.run_steps(1);
        h.drop_at(end);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        let a = &path[0].anchors;
        assert_eq!(a.len(), 2, "one straight line: {a:?}");
        assert!((a[1].p.y - a[0].p.y).abs() < 1e-6, "level: {a:?}");
        assert!(a[1].p.x - a[0].p.x > 100.0);
    }

    #[test]
    fn painting_doesnt_widen_the_right_dock() {
        use crate::dock::PanelId;
        // The dock made as narrow as it goes, without the Stitch and
        // Document panels (whose rows are the widest): the painted line's
        // Transform form is wider than anything there before.
        let mut s = Studio::with_file(None, None);
        s.dock.toggle(PanelId::Stitch);
        s.dock.toggle(PanelId::Document);
        let size = Vec2::new(1180.0, 820.0);
        let mut h = Harness::builder()
            .with_size(size)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(2);
        let edge = Pos2::new(h.state().ws.canvas_rect.max.x + 1.0, 400.0);
        let to = edge + Vec2::new(200.0, 0.0);
        h.hover_at(edge);
        h.run_steps(1);
        h.drag_at(edge);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
        let width = |h: &Harness<'_, Studio>| size.x - h.state().ws.canvas_rect.max.x;
        let before = width(&h);
        assert!(before < 330.0, "narrower than the form needs: {before}");
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        let at = |k: usize| c + Vec2::new(-150.0 + k as f32 * 10.0, (k as f32 / 5.0).sin() * 30.0);
        h.hover_at(at(0));
        h.run_steps(1);
        h.drag_at(at(0));
        h.run_steps(1);
        for k in 1..=30 {
            h.hover_at(at(k));
            h.run_steps(1);
            assert_eq!(width(&h), before, "while painting");
        }
        h.drop_at(at(30));
        h.run_steps(5);
        assert_eq!(h.state().sel_indices(), vec![0], "the line is selected");
        assert_eq!(width(&h), before, "with the line's settings showing");
    }
    /// Paint a square round `c`, half-size `r`, letting the last point
    /// land where it began.
    fn paint_square(h: &mut Harness<'_, Studio>, c: Pos2, r: f32) {
        h.hover_at(c + Vec2::new(-r, -r));
        h.run_steps(1);
        h.drag_at(c + Vec2::new(-r, -r));
        h.run_steps(1);
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let (sx, sy) = match (dx, dy) {
                (1.0, 0.0) => (-r, -r),
                (0.0, 1.0) => (r, -r),
                (-1.0, 0.0) => (r, r),
                _ => (-r, r),
            };
            for k in 1..=12 {
                let t = k as f32 / 12.0;
                h.hover_at(c + Vec2::new(sx + dx * 2.0 * r * t, sy + dy * 2.0 * r * t));
                h.run_steps(1);
            }
        }
    }

    /// Hold the pointer still at the end of the stroke: the circle fills
    /// and the stroke becomes the shape, which the pointer still pressed
    /// resizes before it is let go.
    #[test]
    fn holding_at_the_end_of_a_brush_stroke_makes_a_shape_and_resizes_it() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        paint_square(&mut h, c, 90.0);
        // Still pressed and still: nothing is added yet, the gesture is on.
        h.run_steps(1);
        assert!(h.state().ed.doc.shapes.is_empty());
        assert!(h.state().ws.brush.active());
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes.is_empty(), "not added until released");
        // Drag outward from the shape's middle: it grows under the hold.
        let far = c + Vec2::new(-150.0, -150.0);
        h.hover_at(far);
        h.run_steps(1);
        h.drop_at(far);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Direct, "hands it to Direct Selection");
        assert_eq!(h.state().sel_indices(), vec![0], "and selects it");
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert!(path[0].closed);
        assert_eq!(path[0].anchors.len(), 4, "a rectangle's four points");
        let b = zigzag::bezier::bounds(&path);
        assert!(b.width() > 240.0, "resized outward from 180: {}", b.width());
        assert_eq!(h.state().ed.undo.len(), 1, "one undo step");
        // The selection box is there, with its handles.
        let rect = h.state().ws.canvas_rect;
        assert!(h.state().ws.selection_screen_rect(&h.state().ed, rect).is_some());
        assert!(h.state().ws.direct_shape_box(&h.state().ed));
        assert!(matches!(h.state().ws.brush_return, Some((Tool::Brush, _))));
    }

    /// In Direct Selection the selection box's handles resize the shape,
    /// and a click off it gives the Brush back.
    #[test]
    fn direct_selection_resizes_the_held_shape_and_a_click_away_returns_to_the_brush() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        paint_square(&mut h, c, 90.0);
        // Let the hold complete, then let go without resizing.
        h.run_steps(4);
        let end = c + Vec2::new(-90.0, -90.0);
        h.drop_at(end);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        let before = {
            let s = h.state();
            let p = s.ed.doc.edit_path(0).unwrap();
            let b = zigzag::bezier::bounds(&p);
            let r = s.ws.selection_screen_rect(&s.ed, s.ws.canvas_rect).unwrap();
            (b.width(), r.right_bottom())
        };
        let corner = before.1;
        let to = corner + Vec2::new(70.0, 70.0);
        h.hover_at(corner);
        h.run_steps(1);
        h.drag_at(corner);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(2);
        {
            let s = h.state();
            let p = s.ed.doc.edit_path(0).unwrap();
            let b = zigzag::bezier::bounds(&p);
            assert!(b.width() > before.0 * 1.2, "resized by the box's handle: {} from {}", b.width(), before.0);
            assert_eq!(s.ws.tool, Tool::Direct);
            assert_eq!(s.sel_indices(), vec![0]);
        }
        // A click on empty canvas puts the Brush back in hand.
        let outside = h.state().ws.canvas_rect.left_top() + Vec2::new(50.0, 50.0);
        h.hover_at(outside);
        h.run_steps(1);
        h.drag_at(outside);
        h.run_steps(1);
        h.drop_at(outside);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Brush);
        assert!(h.state().ed.sel_index().is_none());
        assert_eq!(h.state().ws.brush_return, None);
    }

    #[test]
    fn direct_selection_shows_the_resize_box_only_for_a_held_shape() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        let doc = zigzag::document::Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
                <rect id="square" x="10" y="10" width="10" height="10" fill="#aa0000"/>
            </svg>"##,
            "target",
            None,
        )
        .unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        {
            let s = h.state();
            assert!(!s.ws.direct_shape_box(&s.ed));
        }
        let before = {
            let s = h.state();
            let r = s.ws.selection_screen_rect(&s.ed, s.ws.canvas_rect).unwrap();
            (
                zigzag::bezier::bounds(&s.ed.doc.edit_path(0).unwrap()),
                r.right_top(),
            )
        };
        // Just outside the corner (the turn zone): it selects points, it
        // doesn't turn the shape.
        let from = before.1 + Vec2::new(10.0, -10.0);
        let to = from + Vec2::new(60.0, 0.0);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
        let after = zigzag::bezier::bounds(&h.state().ed.doc.edit_path(0).unwrap());
        assert!(after.width() == before.0.width() && after.height() == before.0.height());
    }

    /// A stroke that isn't a standard shape is smoothed when held, and
    /// stays in the Brush.
    #[test]
    fn holding_an_irregular_stroke_smooths_it() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        let at = |k: usize| {
            let t = k as f32 / 40.0;
            c + Vec2::new(
                -160.0 + t * 320.0,
                (t * std::f32::consts::TAU).sin() * 55.0 + if k.is_multiple_of(2) { 1.5 } else { -1.5 },
            )
        };
        h.hover_at(at(0));
        h.run_steps(1);
        h.drag_at(at(0));
        h.run_steps(1);
        for k in 1..=40 {
            h.hover_at(at(k));
            h.run_steps(1);
        }
        let end = at(40);
        h.run_steps(4);
        h.drop_at(end);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Brush, "stays in the Brush");
        assert_eq!(h.state().ws.brush_return, None);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert!(!path[0].closed);
        assert!(path[0].anchors.len() <= 8, "smoothed: {}", path[0].anchors.len());
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    /// Drawing slowly is still drawing: the hold only starts when the
    /// pointer truly rests, not when it creeps along under the old slop.
    #[test]
    fn moving_slowly_while_drawing_does_not_start_the_hold() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        for k in 1..=30 {
            h.hover_at(c + Vec2::new(0.5 * k as f32, 0.0));
            h.run_steps(1);
        }
        let end = c + Vec2::new(15.0, 0.0);
        h.drop_at(end);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Brush, "no hold on a slow stroke");
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().sel_indices(), vec![0]);
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    /// A pen's small jitter while holding doesn't restart the hold: only
    /// moving beyond HOLD_SLOP does.
    #[test]
    fn a_small_wobble_while_holding_does_not_cancel_the_shape() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        paint_square(&mut h, c, 90.0);
        let end = c + Vec2::new(-90.0, -90.0);
        for k in 0..45usize {
            let jitter = if k.is_multiple_of(2) { Vec2::new(0.4, 0.2) } else { Vec2::new(-0.4, -0.2) };
            h.hover_at(end + jitter);
            h.run_steps(1);
        }
        assert!(h.state().ed.doc.shapes.is_empty(), "not added until released");
        h.drop_at(end);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(path[0].anchors.len(), 4, "a rectangle's four points");
    }

    /// A straight line recognized by the hold has its end moved to the
    /// pointer while still pressed, changing its length and direction,
    /// with its start left where it was drawn.
    #[test]
    fn dragging_a_held_line_moves_its_end_to_the_pointer() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.key_press(Key::B);
        h.run_steps(1);
        let c = h.state().ws.canvas_rect.center();
        let start = c + Vec2::new(-80.0, 0.0);
        h.hover_at(start);
        h.run_steps(1);
        h.drag_at(start);
        h.run_steps(1);
        for k in 1..=20 {
            h.hover_at(start + Vec2::new(8.0 * k as f32, 0.0));
            h.run_steps(1);
        }
        // Hold until the straight line is recognized.
        h.run_steps(4);
        let moved = c + Vec2::new(30.0, -85.0);
        h.hover_at(moved);
        h.run_steps(1);
        h.drop_at(moved);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert_eq!(h.state().sel_indices(), vec![0]);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert_eq!(path.len(), 1);
        assert_eq!(path[0].anchors.len(), 2, "still one straight line");
        assert!(!path[0].closed);
        let view = h.state().ws.view;
        let rect = h.state().ws.canvas_rect;
        let want_start = view.to_design(rect, start);
        let want_end = view.to_design(rect, moved);
        assert!(path[0].anchors[0].p.dist(want_start) < 2.0, "the start stayed: {:?} vs {want_start:?}", path[0].anchors[0].p);
        assert!(path[0].anchors[1].p.dist(want_end) < 2.0, "the end followed the pointer: {:?} vs {want_end:?}", path[0].anchors[1].p);
        assert_eq!(h.state().ed.undo.len(), 1);
    }

}

//! Satin guides' toolbar and keyboard; pointer gestures live in Workspace.
use crate::app::{Studio, Tool};
use crate::commands::Action;
use crate::icons::Icon;
use crate::shortcuts::{Target, bindings, key_text};
use eframe::egui::{self, Key};
use zigzag::editor::tools::satin_guides::GuideAction;
use zigzag::i18n::tr;

impl Studio {
    pub(crate) fn activate_satin_editor(&mut self, slice: bool) {
        if self.ws.satin_guides.slice != slice {
            self.ws.satin_guides.selected.clear();
            self.ws.satin_guides.hover = None;
        }
        self.ws.satin_guides.slice = slice;
        self.ws.satin_guides.drag = None;
        self.set_tool(Tool::Angle);
    }

    /// Add in one press, leaving the new line selected and ready to drag.
    pub(crate) fn satin_direction_asked(&mut self, i: usize, add: bool) {
        if !add {
            self.ws.reset_satin_guides(&mut self.ed, i);
        } else {
            if !self.ws.add_satin_direction(&mut self.ed, i) {
                self.activate_satin_editor(false);
                self.ws.status = tr("No room for another line here. Drag across the satin to set a direction.").into();
                return;
            }
            // Keep the new selection when switching out of Virtual Divisions.
            self.ws.satin_guides.slice = false;
            if self.ws.tool != Tool::Angle {
                self.set_tool(Tool::Direct);
                // The Angle tool works even when direct editing is turned
                // off or the view hides direction lines.
                if self.ws.direct_satin_guides(&self.ed) != Some(i) {
                    self.set_tool(Tool::Angle);
                }
            }
        }
        self.after_ws();
        self.replan_soon();
    }

    pub(crate) fn satin_guide_bar(&self) -> Option<crate::tool_options::Bar> {
        use crate::tool_options::{Bar, Item};
        let i = self.ws.selected_satin_guides(&self.ed)?;
        let slice = self.ws.active_satin_guide_tool(&self.ed, i)?;
        // (The ones shown, its own or not yet.)
        let shown = self.ws.division_preview(&self.ed, i)
            .or_else(|| self.ws.suggested_satin_guides(&self.ed, i));
        let [directions, divisions] = shown
            .as_deref()
            .or(self.ed.doc.shapes[i].satin_guides.as_ref())
            .map_or([0, 0], |g| [g.angle_lines.len(), g.slice_lines.len()]);
        let mut items = vec![Item::Words {
            id: "satin-editor",
            options: vec![
                format!("{} ({directions})", tr("Stitch Direction")),
                format!("{} ({divisions})", tr("Virtual Divisions")),
            ],
            chosen: usize::from(slice),
        }];
        if !self.ws.picked_satin_guides(&self.ed, i).is_empty() {
            items.push(Item::Separator);
            for (id, icon, name) in [
                ("satin-swap", Icon::FlipH, tr("Reverse Direction")),
                ("satin-duplicate", Icon::Duplicate, tr("Duplicate")),
                ("satin-delete", Icon::Trash, tr("Delete")),
            ] {
                items.push(Item::Action {
                    id,
                    icon,
                    name: name.into(),
                    tip: None,
                });
            }
        }
        Some(Bar {
            id: "satin-guides",
            items,
        })
    }

    pub(crate) fn set_satin_guide_option(&mut self, change: &crate::tool_options::Change) -> bool {
        use crate::tool_options::Change;
        if self.ws.selected_satin_guides(&self.ed).is_none() || self.ws.tool != Tool::Angle {
            return false;
        }
        if let Change::Choose("satin-editor", kind) = change {
            self.activate_satin_editor(*kind == 1);
            return true;
        }
        let action = match change {
            Change::Press("satin-swap") => GuideAction::Swap,
            Change::Press("satin-duplicate") => GuideAction::Duplicate,
            Change::Press("satin-delete") => GuideAction::Delete,
            _ => return false,
        };
        if let Some(i) = self.ws.selected_satin_guides(&self.ed) {
            let targets = self.ws.picked_satin_guides(&self.ed, i);
            self.ws
                .change_satin_guides(&mut self.ed, i, &targets, action);
        }
        true
    }

    fn satin_guide_targets(&self, i: usize) -> Vec<(bool, u64)> {
        let editor = &self.ws.satin_guides;
        let mut targets = self.ws.picked_satin_guides(&self.ed, i);
        // (With Direct Selection only a line picked: the keys are the
        // object's otherwise.)
        if targets.is_empty()
            && self.ws.active_satin_guide_tool(&self.ed, i).is_some()
            && let Some(hit) = editor.hover
        {
            targets.push((editor.slice, hit.id()));
        }
        targets
    }

    pub fn satin_guide_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.ws.tool != Tool::Angle
            || self.ws.selected_satin_guides(&self.ed).is_none()
            || crate::stitch_bar::typing(ctx)
        {
            return false;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if self.ws.satin_guides.drag.take().is_none() {
                self.set_tool(Tool::Select);
            }
            return true;
        }
        false
    }

    /// The regular command dispatcher resolves the user's assigned keys,
    /// including disabled bindings and aliases for unchanged defaults.
    pub(crate) fn run_satin_guide_action(&mut self, action: Action) -> bool {
        let guide_action = match action {
            Action::ReversePath => GuideAction::Swap,
            Action::Duplicate => GuideAction::Duplicate,
            Action::Delete => GuideAction::Delete,
            _ => return false,
        };
        let Some(i) = self.ws.selected_satin_guides(&self.ed) else {
            return false;
        };
        let targets = self.satin_guide_targets(i);
        if targets.is_empty() {
            // Delete in the guide editor must never delete the satin shape.
            return action == Action::Delete && self.ws.active_satin_guide_tool(&self.ed, i).is_some();
        }
        self.ws
            .change_satin_guides(&mut self.ed, i, &targets, guide_action);
        true
    }

    pub(crate) fn satin_guide_context_menu(&mut self, ui: &mut egui::Ui) -> bool {
        use crate::flyout::{RowIcon, menu_row};
        let Some(i) = self.ws.selected_satin_guides(&self.ed) else {
            return false;
        };
        let targets = self.satin_guide_targets(i);
        if targets.is_empty() {
            return false;
        }
        let shortcuts = bindings();
        for (action, command, icon, label) in [
            (
                GuideAction::Swap,
                Action::ReversePath,
                Icon::FlipH,
                tr("Reverse Direction"),
            ),
            (
                GuideAction::Duplicate,
                Action::Duplicate,
                Icon::Duplicate,
                tr("Duplicate"),
            ),
            (
                GuideAction::Delete,
                Action::Delete,
                Icon::Trash,
                tr("Delete"),
            ),
        ] {
            let shortcut = shortcuts
                .iter()
                .find(|binding| binding.target == Target::Action(command))
                .and_then(|binding| binding.effective(&self.prefs.shortcuts))
                .map(|sc| key_text(ui.ctx(), sc))
                .unwrap_or_default();
            if menu_row(ui, RowIcon::Icon(icon), label, &shortcut, false, true).clicked() {
                self.ws
                    .change_satin_guides(&mut self.ed, i, &targets, action);
                ui.close();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;
    use zigzag::geom::P;
    use zigzag::params::Kind;

    fn studio() -> Harness<'static, Studio> {
        studio_at(0.25)
    }

    fn studio_at(dt: f32) -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_step_dt(dt)
            .with_size(egui::vec2(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let s = h.state_mut();
        let result=s.run_tool("add_svg",&json!({"svg":r##"<svg xmlns="http://www.w3.org/2000/svg" width="4mm" height="10mm" viewBox="0 0 40 100"><path id="band" fill="#123456" d="M0 0H40V100H0Z"/></svg>"##,"replace":true}));
        assert!(!result.is_error, "{result:?}");
        s.select_index(Some(0));
        s.structural(|d| d.prepare_satin_path(0)).unwrap();
        s.ws.tool = Tool::Angle;
        s.ed.undo.clear();
        h.run_steps(3);
        h
    }
    fn choose_editor(h: &mut Harness<'_, Studio>, slice: bool) {
        let wanted = if slice {
            "Virtual Divisions ("
        } else {
            "Stitch Direction ("
        };
        h.get_by_label_contains(wanted).click();
        h.run_steps(2);
    }

    fn drag(h: &mut Harness<'_, Studio>, a: P, b: P) {
        let rect = h.state().ws.canvas_rect;
        let a = h.state().ws.view.to_screen(rect, a);
        let b = h.state().ws.view.to_screen(rect, b);
        h.hover_at(a);
        h.run_steps(1);
        h.drag_at(a);
        h.run_steps(1);
        h.hover_at(a.lerp(b, 0.5));
        h.run_steps(1);
        h.hover_at(b);
        h.run_steps(1);
        h.drop_at(b);
        h.run_steps(3);
    }
    #[test]
    fn a_point_box_let_go_over_a_satins_direction_is_finished() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        assert_eq!(h.state().ws.direct_satin_guides(&h.state().ed), Some(0));
        let was = ends(&h);
        // From off the satin to the middle of its line: the top left corner.
        drag(&mut h, P::new(-60.0, -80.0), P::new(5.0, 0.0));
        assert!(h.state().ws.marquee.is_none());
        assert_eq!(h.state().ws.path_edit.selected, vec![(0, 0)]);
        assert_eq!(ends(&h), was, "the line stays");
    }

    #[test]
    fn satin_guides_canvas_direction_edits_and_history() {
        let mut h = studio();
        assert!(h.state().ed.design.stitch_count() > 0);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        assert_eq!(
            h.state().ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .angle_lines
                .len(),
            1
        );
        assert!(h.state().ed.design.stitch_count() > 0);
        assert_eq!(h.state().ed.undo.len(), 1);
        drag(&mut h, P::new(-20.0, 0.0), P::new(-20.0, -20.0));
        assert_eq!(h.state().ed.undo.len(), 2);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!((g.line(&g.angle_lines[0]).unwrap()[0].y + 20.0).abs() < 0.01);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.line(&g.angle_lines[0]).unwrap()[0].y.abs() < 0.01);
        h.state_mut().apply_history(crate::app::History::Redo);
        h.run_steps(3);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.line(&g.angle_lines[0]).unwrap()[0].y < -19.0);
        h.key_press(Key::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        assert!(h.state().ed.design.stitch_count() > 0);
    }
    fn ends(h: &Harness<'_, Studio>) -> [P; 2] {
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        g.line(&g.angle_lines[0]).unwrap()
    }

    /// Direct Selection takes hold of a satin's stitch directions, as it
    /// does of a fill's direction line: an end, or the whole of one.
    #[test]
    fn direct_selection_edits_a_satins_stitch_directions() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        let outline = h.state().ed.doc.edit_path(0).unwrap();
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        // The cursors a fill's line has: the square beside the arrow over
        // an end, and the arrow alone along the line.
        for (p, over) in [(P::new(20.0, 0.0), true), (P::new(0.0, 0.0), false)] {
            let at = h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
            h.hover_at(at);
            h.run_steps(2);
            let s = h.state_mut();
            assert!(s.ws.satin_guides.hover.is_some());
            let rect = s.ws.canvas_rect;
            let mut input = zigzag::editor::input::CanvasInput::idle(rect);
            input.hover = Some(at);
            s.ws.take_cursor();
            s.ws.satin_guide_direct(&mut s.ed, &input, rect, 1.0);
            assert_eq!(s.ws.take_cursor(), Some(zigzag::editor::cursor::Glyph::Hollow(over)));
        }
        // An end, on the outline itself: the line's, not the outline's.
        drag(&mut h, P::new(20.0, 0.0), P::new(20.0, 20.0));
        assert!((ends(&h)[1].y - 20.0).abs() < 0.5, "{:?}", ends(&h));
        assert!(ends(&h)[0].y.abs() < 0.5);
        assert_eq!(h.state().ed.undo.len(), 2, "one step");
        // The middle: all of it.
        drag(&mut h, P::new(0.0, 10.0), P::new(0.0, -10.0));
        assert!((ends(&h)[0].y + 20.0).abs() < 0.5 && ends(&h)[1].y.abs() < 0.5, "{:?}", ends(&h));
        assert_eq!(outline, h.state().ed.doc.edit_path(0).unwrap(), "the outline as it was");
        assert_eq!(h.state().ws.tool, Tool::Direct);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(2);
        assert!((ends(&h)[1].y - 20.0).abs() < 0.5);
        // Elsewhere on the edge it's the outline's, as ever.
        h.state_mut().ws.satin_guides.selected.clear();
        drag(&mut h, P::new(20.0, -35.0), P::new(26.0, -35.0));
        assert_ne!(outline, h.state().ed.doc.edit_path(0).unwrap());
    }

    /// The stitches lie along a direction as it's turned with Direct
    /// Selection, on a C with a division that misses it (one design
    /// had one, and none of its directions did anything).
    #[test]
    fn the_stitches_follow_a_direction_turned_on_a_c() {
        use zigzag::stitch::satin_guides::Bead;
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/satin-path-letters.svg");
        let mut h = Harness::builder()
            .with_size(egui::vec2(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(file.into()), None));
        h.run_steps(4);
        let s = h.state_mut();
        let mut g = s.ed.doc.shapes[1].satin_guides.clone().unwrap();
        g.add(true, [Bead::outline(2, 0.616), Bead::outline(2, 0.713)]);
        s.structural(|d| d.set_satin_guides(1, g)).unwrap();
        s.select_index(Some(1));
        s.set_tool(Tool::Direct);
        s.ws.view.scale *= 2.5;
        s.ws.view.center = crate::app::shape_bounds(&s.ed.doc.shapes[1]).center();
        h.run_steps(4);
        let line = |h: &Harness<'_, Studio>| {
            let g = h.state().ed.doc.shapes[1].satin_guides.as_ref().unwrap();
            g.line(&g.angle_lines[2]).unwrap()
        };
        // How far the stitch nearest the line's middle is from lying along it.
        let off = |h: &Harness<'_, Studio>| {
            let [a, b] = line(h);
            let (mid, along) = (a.lerp(b, 0.5), (b - a).norm());
            let near = h.state().ed.design.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.windows(2))
                .filter(|w| w[0].dist(w[1]) > 15.0)
                .min_by(|v, w| v[0].lerp(v[1], 0.5).dist(mid).total_cmp(&w[0].lerp(w[1], 0.5).dist(mid)))
                .unwrap();
            (near[1] - near[0]).norm().dot(along).abs().min(1.0).acos().to_degrees()
        };
        let before = line(&h);
        drag(&mut h, before[1], before[1] + P::new(0.0, 12.0));
        assert!((line(&h)[1].y - before[1].y - 12.0).abs() < 0.5);
        assert!(off(&h) < 8.0, "{}", off(&h));
        assert_eq!(h.state().ws.satin_guides_unused(&h.state().ed), None);
    }

    /// A division drawn where it parts nothing isn't made; and while the
    /// directions can't be followed, the canvas says why.
    #[test]
    fn a_stray_division_isnt_made_and_unused_directions_say_why() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, -25.0), P::new(20.0, -25.0));
        assert_eq!(h.state().ws.satin_guides_unused(&h.state().ed), None);
        choose_editor(&mut h, true);
        // Along one side.
        drag(&mut h, P::new(-20.0, -10.0), P::new(-20.0, 10.0));
        assert!(h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap().slice_lines.is_empty());
        assert!(h.state().ws.status.contains("goes through the shape"), "{}", h.state().ws.status);
        // Across: the other half borrows its current stitch direction.
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        let why = |h: &Harness<'_, Studio>| h.state().ws.satin_guides_unused(&h.state().ed).map(str::to_string);
        assert_eq!(why(&h), None);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 2);
        assert!(g.follows());
        // Explicitly deleting a direction leaves that region unfinished.
        let id = g.angle_lines[1].id;
        let s = h.state_mut();
        s.ws.change_satin_guides(&mut s.ed, 0, &[(false, id)], GuideAction::Delete);
        h.run_steps(4);
        assert!(why(&h).is_some_and(|w| w.contains("add a stitch direction")), "{:?}", why(&h));
        h.state_mut().set_tool(Tool::Direct);
        assert!(why(&h).is_some(), "and with Direct Selection");
        h.state_mut().set_tool(Tool::Select);
        assert!(why(&h).is_none(), "not with a tool that doesn't show it");
        h.state_mut().activate_satin_editor(false);
        h.run_steps(2);
        drag(&mut h, P::new(-20.0, 25.0), P::new(20.0, 25.0));
        assert_eq!(why(&h), None);
    }

    fn shape(svg: &str) -> Harness<'static, Studio> {
        let mut h = studio();
        let s = h.state_mut();
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.ed.doc.shapes[0].params.kind = Some(Kind::Satin);
        s.ed.dirty = true;
        s.set_tool(Tool::Select);
        s.select_index(Some(0));
        h.run_steps(5);
        h
    }
    fn shown(h: &Harness<'_, Studio>) -> Vec<[P; 2]> {
        let s = h.state();
        let g = s.ws.suggested_satin_guides(&s.ed, 0);
        let mut lines: Vec<[P; 2]> = g.map_or(Vec::new(), |g| g.angle_lines.iter().filter_map(|l| g.line(l)).collect());
        lines.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
        lines
    }
    const BAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="bar" x="10" y="20" width="60" height="5" fill="#123"/></svg>"##;

    /// A satin shows the way it's sewn from the moment it's selected, a
    /// line every so often, as a fill shows its angle: nothing's changed by
    /// that, and turning one turns the stitches between its neighbours.
    #[test]
    fn a_satin_shows_its_directions_before_it_has_any() {
        let mut h = shape(BAR);
        let lines = shown(&h);
        assert_eq!(lines.len(), 6, "one a centimetre");
        assert!(lines.iter().all(|[a, b]| (a.x - b.x).abs() < 1.0 && b.y - a.y > 49.0), "{lines:?}");
        let before = h.state().ed.design.clone();
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none() && h.state().ed.undo.is_empty());
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        // The third one's end, 2 mm along.
        let at = lines[2][1];
        drag(&mut h, at, at + P::new(20.0, 0.0));
        let s = h.state();
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!((g.angle_lines.len(), s.ed.undo.len()), (6, 1), "its own now, all of them");
        assert!(g.follows());
        let x = |d: &zigzag::design::Design, far: bool| -> Vec<(i64, i64)> {
            d.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| &r.pts)
                .filter(|p| (p.x > lines[4][0].x) == far && (far || p.x > lines[1][0].x + 5.0 && p.x < lines[3][0].x))
                .map(|p| ((p.x * 2.0).round() as i64, (p.y * 2.0).round() as i64)).collect()
        };
        assert_ne!(x(&before, false), x(&s.ed.design, false), "turned there");
        // (Past its neighbours it's sewn square across as it was.)
        // (The top stitches: they reach past the edge, the underlay stays
        // inside it.)
        let mut top = s.ed.design.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.windows(2))
            .filter(|w| w[0].x > lines[4][0].x + 10.0 && (w[0].y - w[1].y).abs() > 50.0);
        assert!(top.all(|w| (w[1].x - w[0].x).abs() < 6.0));
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    /// The Angle tool adds to what's shown; Add does without drawing, in
    /// the widest gap; and Reset goes back to how it was sewn.
    #[test]
    fn directions_are_added_beside_the_ones_shown_and_reset() {
        let mut h = shape(BAR);
        let lines = shown(&h);
        let mid = (lines[0][0].x + lines[1][0].x) / 2.0;
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(2);
        drag(&mut h, P::new(mid, lines[0][0].y - 8.0), P::new(mid, lines[0][1].y + 8.0));
        let count = |h: &Harness<'_, Studio>| h.state().ed.doc.shapes[0].satin_guides.as_ref().map_or(0, |g| g.angle_lines.len());
        assert_eq!(count(&h), 7);
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(3);
        h.get_by_label("Add Line").click();
        h.run_steps(4);
        assert_eq!(count(&h), 8);
        assert_eq!(h.state().ws.tool, Tool::Direct, "its ends are there to drag");
        assert_eq!(h.state().ws.satin_guides.selected.len(), 1);
        assert!(h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap().follows());
        h.get_by_label("Reset").click();
        h.run_steps(4);
        assert_eq!(count(&h), 0);
        assert_eq!(shown(&h).len(), 6);
        // On one that only shows them, Add makes them its own and one more.
        h.get_by_label("Add Line").click();
        h.run_steps(4);
        assert_eq!(count(&h), 7);
    }

    /// Tilted past its neighbour, a direction takes its place: crossed,
    /// none of them would be any use.
    #[test]
    fn a_direction_tilted_over_its_neighbour_takes_its_place() {
        let mut h = shape(BAR);
        let lines = shown(&h);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let at = lines[2][1];
        drag(&mut h, at, P::new(lines[3][1].x + 20.0, at.y));
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.follows());
        assert_eq!(g.angle_lines.len(), 5);
        assert_eq!(h.state().ws.satin_guides_unused(&h.state().ed), None);
    }

    /// One letter as a satin of its own, big enough to draw on.
    fn letter(c: &str, font: &str, size_mm: f64) -> (Harness<'static, Studio>, impl Fn(f64, f64) -> P) {
        let mut h = studio();
        let s = h.state_mut();
        let mut d = zigzag::document::Document::empty();
        let spec = zigzag::document::TextSpec { text: c.into(), font: font.into(), kind: Kind::Satin, size_mm, ..Default::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        s.set_document(d);
        s.select_index(Some(i));
        s.direct_by_letter(i);
        s.ws.satin_guides.slice = false;
        h.run_steps(5);
        let s = h.state_mut();
        assert_eq!(s.ed.doc.shapes.len(), 1);
        let b = crate::app::shape_bounds(&s.ed.doc.shapes[0]);
        s.ws.view.center = b.center();
        s.ws.view.scale = (500.0 / b.height() * 10.0) as _;
        h.run_steps(3);
        (h, move |x, y| P::new(b.min.x + x * b.width(), b.min.y + y * b.height()))
    }

    /// An e has a hole and a bar, and takes directions as they're drawn: no
    /// divisions first. Each turns the stroke it's over.
    #[test]
    fn lines_drawn_on_an_e_turn_its_stitches() {
        let (mut h, at) = letter("e", "Fredoka", 22.0);
        assert!(shown(&h).len() >= 4, "{:?}", shown(&h));
        // Over the bottom, from outside it to inside the bowl.
        let l = [at(0.8, 0.92), at(0.5, 0.7)];
        let off = |h: &Harness<'_, Studio>| {
            let m = at(0.65, 0.81);
            h.state().ed.design.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.windows(2))
                .filter(|w| w[0].dist(w[1]) > 35.0)
                .min_by(|v, w| v[0].lerp(v[1], 0.5).dist(m).total_cmp(&w[0].lerp(w[1], 0.5).dist(m)))
                .map(|w| (w[1] - w[0]).norm().dot((l[1] - l[0]).norm()).abs().min(1.0).acos().to_degrees())
                .unwrap()
        };
        let was = off(&h);
        drag(&mut h, l[0], l[1]);
        assert!(was > 25.0 && off(&h) < 8.0, "{was} then {}", off(&h));
        let count = |h: &Harness<'_, Studio>| h.state().ed.doc.shapes[0].satin_guides.as_ref().map_or(0, |g| g.angle_lines.len());
        let n = count(&h);
        assert!(h.state().ed.design.notes.is_empty(), "{:?}", h.state().ed.design.notes);
        // One beside the letter is no direction of anything.
        drag(&mut h, at(-0.2, 0.2), at(-0.1, 0.5));
        assert_eq!(count(&h), n);
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(3);
        h.get_by_label("Add Line").click();
        h.run_steps(4);
        assert_eq!(count(&h), n + 1);
        assert!(h.state().ed.design.notes.is_empty());
    }

    /// A letter too heavy for satin is filled, its rows one way: the last
    /// line drawn on it.
    #[test]
    fn a_line_on_a_filled_letter_takes_the_last_ones_place() {
        let (mut h, at) = letter("A", "Fredoka", 30.0);
        assert_eq!(shown(&h).len(), 1);
        for l in [[at(0.3, 0.3), at(0.8, 0.5)], [at(0.3, 0.5), at(0.8, 0.2)]] {
            drag(&mut h, l[0], l[1]);
            let s = h.state();
            let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            assert_eq!(g.angle_lines.len(), 1);
            let d = (l[1] - l[0]).norm();
            let (with, all) = s.ed.design.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.windows(2))
                .map(|w| w[1] - w[0]).filter(|v| v.len() > 10.0)
                .fold((0, 0), |n, v| (n.0 + (v.norm().dot(d).abs() > 0.99) as usize, n.1 + 1));
            assert!(with * 3 > all * 2, "{with} of {all}");
        }
    }

    /// A rectangle too wide for satin shows its rows, and a ring the
    /// stitches all the way round it; and a shape being moved doesn't
    /// leave them behind.
    #[test]
    fn what_shows_a_direction_and_what_doesnt() {
        let h = shape(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="r" x="10" y="20" width="50" height="30" fill="#123"/></svg>"##);
        let lines = shown(&h);
        assert!(!lines.is_empty());
        let h = shape(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="r" fill-rule="evenodd" d="M10 10H40V40H10Z M14 14H36V36H14Z" fill="#123"/></svg>"##);
        assert!(shown(&h).len() >= 4, "{:?}", shown(&h));
        let mut h = shape(BAR);
        assert!(!shown(&h).is_empty());
        h.state_mut().begin_drag(None, P::new(0.0, 0.0));
        h.state_mut().update_drag(P::new(40.0, 0.0), Default::default());
        assert!(shown(&h).is_empty());
    }

    /// Delete with a direction picked takes that out, and the satin only
    /// once nothing of it is picked.
    #[test]
    fn direct_selection_deletes_the_direction_picked_not_the_satin() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        drag(&mut h, P::new(-20.0, 25.0), P::new(20.0, 25.0));
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        assert!(h.state().ws.satin_guides.selected.is_empty());
        drag(&mut h, P::new(0.0, 25.0), P::new(0.0, 25.0));
        assert_eq!(h.state().ws.satin_guides.selected.len(), 1);
        h.state_mut().run_action(Action::Delete);
        h.run_steps(2);
        let count = |h: &Harness<'_, Studio>| h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap().angle_lines.len();
        assert_eq!((h.state().ed.doc.shapes.len(), count(&h)), (1, 1));
        assert!(ends(&h)[0].y.abs() < 0.5, "the other one's left");
        h.state_mut().run_action(Action::Delete);
        h.run_steps(2);
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    /// Out of Direct Selection's way where a fill's line is: with points
    /// of the outline picked, in the Shapes view, and with View › Editable
    /// Stitch Direction off (drawn then, and the pointer goes through it).
    #[test]
    fn a_satins_directions_keep_out_of_the_way_as_a_fills_line_does() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let shown = |h: &Harness<'_, Studio>| h.state().ws.satin_guides_visible(&h.state().ed, 0, false);
        let mine = |h: &Harness<'_, Studio>| h.state().ws.direct_satin_guides(&h.state().ed).is_some();
        assert!(shown(&h) && mine(&h));
        // A corner of the outline picked.
        drag(&mut h, P::new(20.0, 50.0), P::new(20.0, 50.0));
        assert!(!h.state().ws.path_edit.selected.is_empty());
        assert!(!shown(&h) && !mine(&h));
        // A click on the satin lets it go, and they're back.
        drag(&mut h, P::new(0.0, 30.0), P::new(0.0, 30.0));
        assert!(shown(&h) && mine(&h));
        h.state_mut().run_action(Action::ToggleEditDirection);
        h.run_steps(2);
        assert!(shown(&h) && !mine(&h));
        let was = ends(&h);
        drag(&mut h, was[1], was[1] + P::new(0.0, 20.0));
        let d = |e: [P; 2]| e[1] - e[0];
        assert!(d(ends(&h)).dist(d(was)) < 0.01, "not turned");
        h.state_mut().run_action(Action::ToggleEditDirection);
        h.state_mut().ws.view_tools.stitch_view = crate::canvas::StitchView::Shapes;
        h.run_steps(2);
        assert!(!shown(&h) && !mine(&h));
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(2);
        assert!(shown(&h), "the Angle tool's all the same");
    }

    /// Escape in the middle of a drag leaves the line where it was, and a
    /// double-click takes up the Angle tool.
    #[test]
    fn direct_selection_lets_go_of_a_direction_and_opens_its_tool() {
        let mut h = studio_at(1.0 / 60.0);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(40);
        let at = |h: &Harness<'_, Studio>, p: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
        let (a, b) = (at(&h, P::new(20.0, 0.0)), at(&h, P::new(20.0, 20.0)));
        h.hover_at(a);
        h.run_steps(1);
        h.drag_at(a);
        h.run_steps(1);
        h.hover_at(b);
        h.run_steps(2);
        assert!(h.state().ws.satin_guides.drag.is_some());
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.drop_at(b);
        h.run_steps(40);
        assert!(ends(&h)[1].y.abs() < 0.5);
        assert_eq!(h.state().ws.tool, Tool::Direct);
        let mid = at(&h, P::new(0.0, 0.0));
        for _ in 0..2 {
            h.drag_at(mid);
            h.run_steps(1);
            h.drop_at(mid);
            h.run_steps(1);
        }
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Angle);
    }

    const TEE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="12mm" height="12mm" viewBox="0 0 120 120"><path id="tee_satin" fill="#123" d="M0 0H120V40H80V120H40V40H0Z"/></svg>"##;

    const U_SHAPE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="12mm" height="12mm" viewBox="0 0 120 120"><path id="u_satin" fill="#123" d="M0 0H30V90H90V0H120V120H0Z"/></svg>"##;

    #[test]
    fn commands_on_a_suggested_join_edit_only_the_guides_and_undo_once() {
        for tool in [Tool::Angle, Tool::Direct, Tool::Select] {
            for action in [Action::Delete, Action::ReversePath, Action::Duplicate] {
                let mut h = shape(TEE);
                if tool == Tool::Angle {
                    h.state_mut().activate_satin_editor(true);
                } else {
                    h.state_mut().set_tool(tool);
                }
                h.run_steps(4);
                let s = h.state();
                let before = s.ed.doc.to_svg().unwrap();
                let auto = s.ws.division_preview(&s.ed, 0).unwrap();
                let first = &auto.slice_lines[0];
                let [a, b] = auto.line(first).unwrap();
                let mid = a.lerp(b, 0.5);
                drag(&mut h, mid, mid);
                let s = h.state_mut();
                assert_eq!(s.ws.picked_satin_guides(&s.ed, 0), [(true, first.id)]);
                assert!(s.ed.doc.shapes[0].satin_guides.is_none());
                assert!(s.run_satin_guide_action(action));
                h.run_steps(4);
                let s = h.state();
                assert_eq!(s.ed.doc.shapes.len(), 1);
                assert_eq!(s.ed.undo.len(), 1, "{tool:?} {action:?}: {}", s.ws.status);
                let svg = s.ed.doc.to_svg().unwrap();
                let reopened = zigzag::document::Document::from_svg(&svg, "tee", None).unwrap();
                let g = reopened.shapes[0].satin_guides.as_ref().unwrap();
                match action {
                    Action::Delete => {
                        assert!(g.slice_lines.is_empty() && g.hide_joins);
                        assert!(s.ws.division_preview(&s.ed, 0).is_none());
                    }
                    Action::ReversePath => {
                        let [u, v] = g.line(&g.slice_lines[0]).unwrap();
                        assert!(u.dist(b) < 0.01 && v.dist(a) < 0.01);
                    }
                    Action::Duplicate => {
                        assert_eq!(g.slice_lines.len(), 2);
                        assert!(g.follows(), "{:?}", g.rails());
                    }
                    _ => unreachable!(),
                }
                assert!(h.state_mut().apply_history(crate::app::History::Undo));
                h.run_steps(4);
                assert_eq!(h.state().ed.doc.to_svg().unwrap(), before);
            }
        }
    }

    #[test]
    fn reset_restores_dismissed_joins_after_reopening() {
        let mut h = shape(TEE);
        h.state_mut().activate_satin_editor(true);
        h.run_steps(4);
        let mid = P::new(0.0, -20.0);
        drag(&mut h, mid, mid);
        h.key_press(Key::Delete);
        h.run_steps(4);
        let svg = h.state().ed.doc.to_svg().unwrap();
        let mut reopened = shape(&svg);
        let s = reopened.state();
        assert!(s.ws.division_preview(&s.ed, 0).is_none());
        reopened.get_by_label("Reset").click();
        reopened.run_steps(4);
        let s = reopened.state();
        assert!(s.ed.doc.shapes[0].satin_guides.is_none());
        assert_eq!(s.ws.division_preview(&s.ed, 0).unwrap().slice_lines.len(), 1);
    }

    #[test]
    fn deleting_one_suggested_join_keeps_the_other() {
        let mut h = shape(U_SHAPE);
        h.state_mut().activate_satin_editor(true);
        h.run_steps(3);
        let s = h.state();
        let auto = s.ws.division_preview(&s.ed, 0).unwrap();
        let [a, b] = auto.line(&auto.slice_lines[0]).unwrap();
        let mid = a.lerp(b, 0.5);
        drag(&mut h, mid, mid);
        h.key_press(Key::Delete);
        h.run_steps(4);
        let s = h.state();
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.slice_lines.len(), 1);
        assert_eq!(g.slice_lines[0].id, auto.slice_lines[1].id);
        assert_eq!(s.ed.undo.len(), 1);
    }

    #[test]
    fn duplicating_a_division_supplies_a_direction_in_the_new_region() {
        let mut h = studio();
        choose_editor(&mut h, true);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        let before = h.state().ed.doc.to_svg().unwrap();
        h.state_mut().run_action(Action::Duplicate);
        h.run_steps(4);
        let s = h.state();
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.slice_lines.len(), 2, "{}", s.ws.status);
        assert_eq!(g.rails().unwrap().len(), 3);
        assert_eq!(g.angle_lines.len(), 3);
        assert!(s.ws.satin_guides_unused(&s.ed).is_none());
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.to_svg().unwrap(), before);
    }

    #[test]
    fn touch_can_reach_the_outline_point_under_a_division() {
        let mut h = shape(TEE);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(4);
        let s = h.state_mut();
        let rect = s.ws.canvas_rect;
        let px = 10.0 / s.ws.view.scale as f64;
        let mut input = zigzag::editor::input::CanvasInput::idle(rect);
        let mut targets_join = |touch, p| {
            let mut window = s.ws.window();
            window.touch = touch;
            s.ws.set_window(window);
            input.hover = Some(s.ws.view.to_screen(rect, p));
            s.ws.satin_guide_direct(&mut s.ed, &input, rect, 12.0 * px)
        };
        let shared = P::new(-20.0, -20.0);
        assert!(targets_join(false, shared));
        assert!(!targets_join(true, shared));
        assert!(targets_join(true, P::new(0.0, -20.0)));
        let near = shared + P::new(0.0, 15.0 * px);
        assert!(!targets_join(false, near));
        assert!(targets_join(true, near));
    }

    #[test]
    fn both_arrows_drag_joins_without_moving_the_outline() {
        for tool in [Tool::Select, Tool::Direct] {
            let mut h = shape(TEE);
            h.state_mut().set_tool(tool);
            h.run_steps(3);
            let outline = h.state().ed.doc.edit_path(0).unwrap();
            let a = P::new(-20.0, -20.0);
            let b = P::new(-20.0, -10.0);
            drag(&mut h, a, b);
            let s = h.state();
            let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            assert_eq!(g.slice_lines.len(), 1);
            assert!(g.line(&g.slice_lines[0]).unwrap().iter().any(|p| p.dist(b) < 0.1));
            assert_eq!(s.ed.doc.edit_path(0).unwrap(), outline);
            assert!(s.ws.view_tools.stitch_edit.is_none());
            if tool == Tool::Direct {
                assert_eq!(s.ws.tool, Tool::Direct);
            }
            drag(&mut h, P::new(0.0, -15.0), P::new(0.0, -5.0));
            let s = h.state();
            let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            assert!(g.line(&g.slice_lines[0]).unwrap().iter().any(|p| p.dist(P::new(-20.0, 0.0)) < 0.1));
            assert_eq!(s.ed.doc.edit_path(0).unwrap(), outline);
            h.key_press(Key::Delete);
            h.run_steps(3);
            assert!(h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap().slice_lines.is_empty());
        }
    }

    #[test]
    fn option_drag_reaches_the_outline_anchor_under_a_join() {
        let mut h = shape(TEE);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        let s = h.state();
        let from = s.ws.view.to_screen(s.ws.canvas_rect, P::new(-20.0, -20.0));
        let to = s.ws.view.to_screen(s.ws.canvas_rect, P::new(-30.0, -10.0));
        let outline = s.ed.doc.edit_path(0).unwrap();
        h.hover_at(from);
        h.run_steps(1);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
        let s = h.state();
        assert_ne!(s.ed.doc.edit_path(0).unwrap(), outline);
        assert!(s.ed.doc.shapes[0].satin_guides.is_none());
        assert_eq!(s.ws.tool, Tool::Direct);
    }

    #[test]
    fn stitch_editor_can_return_to_the_automatic_joins() {
        let mut h = shape(TEE);
        h.state_mut().enter_stitch_edit();
        h.run_steps(4);
        let s = h.state();
        assert!(s.ws.view_tools.stitch_edit.is_some());
        assert!(s.ws.division_preview(&s.ed, 0).is_none());
        h.get_by_label("Virtual Divisions").click();
        h.run_steps(4);
        h.get_by_label("Virtual Divisions (1)");
        let s = h.state();
        assert_eq!(s.ws.active_satin_guide_tool(&s.ed, 0), Some(true));
        assert!(s.ws.view_tools.stitch_edit.is_none());
        assert!(s.ed.undo.is_empty());
    }

    #[test]
    fn moving_a_purple_join_is_one_undoable_division_edit() {
        let mut h = shape(TEE);
        let before = h.state().ed.doc.to_svg().unwrap();
        let points = |s: &Studio| s.ed.design.blocks.iter().flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.iter().copied()).collect::<Vec<_>>();
        let was = points(h.state());
        h.key_press(Key::G);
        h.run_steps(3);
        choose_editor(&mut h, true);
        let s = h.state();
        let automatic = s.ws.division_preview(&s.ed, 0).unwrap();
        assert_eq!(automatic.slice_lines.len(), 1);
        let [a, b] = automatic.line(&automatic.slice_lines[0]).unwrap();
        let mid = a.lerp(b, 0.5);
        drag(&mut h, mid, mid);
        assert_eq!(before, h.state().ed.doc.to_svg().unwrap());
        assert!(h.state().ed.undo.is_empty());
        assert_eq!(points(h.state()), was);
        let to = a + P::new(0.0, 10.0);
        drag(&mut h, a, to);
        let s = h.state();
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(s.ed.undo.len(), 1);
        assert_eq!(g.slice_lines.len(), 1);
        assert!(g.line(&g.slice_lines[0]).unwrap()[0].dist(to) < 0.1);
        assert!(g.follows(), "{:?}", g.rails());
        assert_ne!(points(s), was);
        let svg = s.ed.doc.to_svg().unwrap();
        let reopened = zigzag::document::Document::from_svg(&svg, "tee", None).unwrap();
        assert!(reopened.shapes[0].satin_guides.as_ref().unwrap().follows());
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(4);
        assert_eq!(before, h.state().ed.doc.to_svg().unwrap());
        assert_eq!(points(h.state()), was);
        drag(&mut h, mid, mid + P::new(0.0, 10.0));
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.line(&g.slice_lines[0]).unwrap().iter().all(|p| (p.y + 10.0).abs() < 0.1));
        assert!(g.follows(), "{:?}", g.rails());
        h.key_press(Key::Delete);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap().slice_lines.is_empty());
        assert!(h.state().ws.division_preview(&h.state().ed, 0).is_some());
        h.get_by_label("Reset").click();
        h.run_steps(4);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn moving_one_join_preserves_the_other_side_of_a_u() {
        let mut h = shape(U_SHAPE);
        h.state_mut().activate_satin_editor(true);
        h.run_steps(3);
        let s = h.state();
        let g = s.ws.division_preview(&s.ed, 0).unwrap();
        assert_eq!(g.slice_lines.len(), 2);
        let right = g.slice_lines.iter().find(|l| g.line(l).unwrap()[0].x > 0.0).unwrap();
        drag(&mut h, P::new(-30.0, 60.0), P::new(-40.0, 60.0));
        let s = h.state();
        let now = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        let other = now.slice_lines.iter().find(|l| l.id == right.id).unwrap();
        let points = now.line(other).unwrap();
        // SVG stores the segment parameters rounded to nine decimals.
        for (a, b) in points.into_iter().zip(g.line(right).unwrap()) {
            assert!(a.dist(b) < 0.001, "{a:?} moved to {b:?}");
        }
        assert!(now.slice_lines.iter().filter_map(|l| now.line(l))
            .flatten().any(|q| q.dist(P::new(-40.0, 60.0)) < 0.1));
        assert_eq!(now.rails().unwrap().len(), 3);
        h.get_by_label("Clear All").click();
        h.run_steps(4);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn double_click_adds_a_division_across_the_stitches() {
        let mut h = studio_at(1.0 / 60.0);
        choose_editor(&mut h, true);
        h.run_steps(24);
        let s = h.state();
        let at = s.ws.view.to_screen(s.ws.canvas_rect, P::new(0.0, 0.0));
        h.hover_at(at);
        h.run_steps(1);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(4);
        let s = h.state();
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.slice_lines.len(), 1);
        assert_eq!(g.angle_lines.len(), 2);
        assert!(g.follows());
        assert_eq!(s.ed.undo.len(), 1);
    }

    #[test]
    fn satin_guides_canvas_virtual_regions_preserve_authorial_outline() {
        let mut h = studio();
        let path = h.state().ed.doc.edit_path(0).unwrap();
        choose_editor(&mut h, true);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        assert_eq!(
            h.state().ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .slice_lines
                .len(),
            1
        );
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 2);
        assert!(g.follows(), "{:?}", g.rails());
        choose_editor(&mut h, false);
        drag(&mut h, P::new(-20.0, -25.0), P::new(20.0, -25.0));
        assert!(h.state().ed.design.stitch_count() > 0);
        assert_eq!(h.state().ws.satin_guides_unused(&h.state().ed), None);
        drag(&mut h, P::new(-20.0, 25.0), P::new(20.0, 25.0));
        assert!(h.state().ed.design.stitch_count() > 0);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(path, h.state().ed.doc.edit_path(0).unwrap());
        choose_editor(&mut h, true);
        drag(&mut h, P::new(-20.0, 0.0), P::new(-20.0, 10.0));
        assert_eq!(path, h.state().ed.doc.edit_path(0).unwrap());
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.follows(), "{:?}", g.rails());
    }
    #[test]
    fn satin_guides_escape_discards_the_drag() {
        let mut h = studio();
        let rect = h.state().ws.canvas_rect;
        let a = h.state().ws.view.to_screen(rect, P::new(-20.0, 0.0));
        let b = h.state().ws.view.to_screen(rect, P::new(20.0, 0.0));
        h.hover_at(a);
        h.run_steps(1);
        h.drag_at(a);
        h.run_steps(1);
        h.hover_at(b);
        h.run_steps(1);
        assert!(h.state().ws.satin_guides.drag.is_some());
        h.key_press(Key::Escape);
        h.run_steps(1);
        h.drop_at(b);
        h.run_steps(2);
        assert!(h.state().ws.satin_guides.drag.is_none());
        assert!(
            h.state().ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .angle_lines
                .is_empty()
        );
        assert!(h.state().ed.undo.is_empty());
        assert!(h.state().ed.design.stitch_count() > 0);
    }

    #[test]
    fn satin_guides_pen_creates_satin_ready_for_directions() {
        let mut h = studio();
        let s = h.state_mut();
        s.ws.view_tools.pen_mode = crate::view_tools::PenMode::Satin;
        s.ws.view_tools.pen = [
            P::new(60.0, 0.0),
            P::new(100.0, 0.0),
            P::new(100.0, 80.0),
            P::new(60.0, 80.0),
        ]
        .into_iter()
        .map(zigzag::bezier::Anchor::corner)
        .collect();
        s.ws.tool = Tool::Pen;
        s.finish_pen(false);
        let i = s.sel_index().unwrap();
        assert!(s.ed.doc.shapes[i].satin_guides.is_none());
        assert_eq!(s.ed.doc.shapes[i].params.kind, Some(Kind::Satin));
        assert_eq!(s.ws.tool, Tool::Angle);
        s.plan_now();
        assert!(s.ed.design.per_shape[i] > 0);
    }
    #[test]
    fn satin_guides_capture_near_both_sides_of_the_outline() {
        for (scale, inset, slice) in [
            (8.0, -18.0, false),
            (16.0, 8.0, false),
            (32.0, -18.0, false),
            (8.0, -18.0, true),
            (16.0, 8.0, true),
        ] {
            let mut h = studio();
            choose_editor(&mut h, slice);
            h.state_mut().ws.view.scale = scale;
            h.run_steps(2);
            let rect = h.state().ws.canvas_rect;
            let a = h.state().ws.view.to_screen(rect, P::new(-20.0, 0.0)) + egui::vec2(inset, 0.0);
            let b = h.state().ws.view.to_screen(rect, P::new(20.0, 0.0)) + egui::vec2(-inset, 0.0);
            h.hover_at(a);
            h.run_steps(1);
            h.drag_at(a);
            h.run_steps(1);
            h.hover_at(b);
            h.run_steps(1);
            h.drop_at(b);
            h.run_steps(3);
            let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            let own = if slice {
                &g.slice_lines
            } else {
                &g.angle_lines
            };
            assert_eq!(own.len(), 1, "scale {scale}, inset {inset}");
            let [a, b] = g.line(&own[0]).unwrap();
            let expected = if slice {
                0.0
            } else {
                f64::from(inset) * 10.0 / f64::from(scale)
            };
            assert!((a.x + 20.0 - expected).abs() < 0.01 && (b.x - 20.0 + expected).abs() < 0.01);
            assert!(h.state().ed.design.stitch_count() > 0);
            assert_eq!(h.state().ed.undo.len(), 1);
        }
    }

    #[test]
    fn satin_guides_reverse_drawing_gesture_keeps_direction_correspondence() {
        let mut h = studio();
        h.state_mut().ws.view.scale = 20.0;
        h.run_steps(1);
        drag(&mut h, P::new(-20.0, -25.0), P::new(20.0, -25.0));
        drag(&mut h, P::new(20.0, 25.0), P::new(-20.0, 25.0));
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 3, "these two, and the one it showed between them");
        assert!(g.rails().is_ok());
        assert!(g.angle_lines.iter().all(|l| g.line(l).unwrap()[0].x < 0.0));
        assert!(h.state().ed.design.stitch_count() > 0);
    }

    #[test]
    fn satin_guides_drag_near_the_line_moves_it_without_adding_another() {
        for scale in [5.0, 20.0, 100.0] {
            let mut h = studio();
            h.state_mut().ws.view.scale = scale;
            h.run_steps(1);
            drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
            // Five screen points off the body, not on the mathematical line.
            let x = if scale == 100.0 { 14.0 } else { 0.0 };
            drag(
                &mut h,
                P::new(x, 50.0 / scale as f64),
                P::new(x, 50.0 / scale as f64 + 10.0),
            );
            let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            assert_eq!(g.angle_lines.len(), 1);
            let [a, b] = g.line(&g.angle_lines[0]).unwrap();
            assert!((a.y - 10.0).abs() < 0.01 && (b.y - 10.0).abs() < 0.01);
            assert_eq!(h.state().ed.undo.len(), 2);
            assert!(h.state().ed.design.stitch_count() > 0);
        }
    }

    #[test]
    fn satin_guides_visibility_follows_the_active_editor() {
        let mut h = studio();
        {
            let s = h.state_mut();
            let mut g = s.ed.doc.shapes[0].satin_guides.clone().unwrap();
            for (slice, y) in [(true, 0.0), (false, -25.0), (false, 25.0)] {
                g.add(
                    slice,
                    [
                        g.nearest(P::new(-20.0, y)).unwrap().0,
                        g.nearest(P::new(20.0, y)).unwrap().0,
                    ],
                );
            }
            s.structural(|d| d.set_satin_guides(0, g)).unwrap();
            s.plan_now();
            s.set_tool(Tool::Select);
        }
        h.run_steps(3);
        for slice in [false, true] {
            assert!(h.state().ws.satin_guides_visible(&h.state().ed, 0, slice));
        }
        for slice in [false, true] {
            h.state_mut().ws.satin_guides.slice = slice;
            h.state_mut().set_tool(Tool::Angle);
            h.run_steps(2);
            assert!(h.state().ws.satin_guides_visible(&h.state().ed, 0, slice));
            assert!(!h.state().ws.satin_guides_visible(&h.state().ed, 0, !slice));
        }
        let s = h.state_mut();
        let mut g = s.ed.doc.shapes[0].satin_guides.clone().unwrap();
        g.angle_lines.clear();
        s.structural(|d| d.set_satin_guides(0, g)).unwrap();
        s.set_tool(Tool::Select);
        s.plan_now();
        assert!(s.ws.satin_guides_visible(&s.ed, 0, true));
    }

    #[test]
    fn satin_guides_arrows_stay_visible_during_density_replanning_outside_angle() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        let s = h.state_mut();
        s.set_tool(Tool::Select);
        let draw = |s: &Studio| {
            let mut overlay = zigzag::editor::overlay::Overlay::default();
            s.ws.draw_satin_guides(&s.ed, &mut overlay, s.ws.canvas_rect, egui::Color32::WHITE);
            assert!(s.ws.satin_guides_visible(&s.ed, 0, false));
            assert!(!s.ws.satin_guides_visible(&s.ed, 0, true));
            overlay
        };
        let before = draw(s);
        assert!(before.marks.iter().any(|mark| matches!(
            mark,
            zigzag::editor::overlay::Mark::Shape(egui::Shape::Path(arrow))
                if arrow.points.len() == 3
                    && arrow.stroke.color
                        == egui::epaint::ColorMode::Solid(crate::path_edit::LINE_COLOR)
        )));
        s.ed.doc.shapes[0].params.spacing = Some(0.65);
        s.ed.dirty = true;
        assert_eq!(draw(s), before);
        s.ed.dirty = false;
        s.ed.planner.pending = true;
        assert_eq!(draw(s), before);
        s.ed.planner.pending = false;
        s.ed.design.per_shape.clear();
        assert_eq!(draw(s), before);
        s.plan_now();
        assert_eq!(draw(s), before);
        s.select_index(None);
        assert!(!s.ws.satin_guides_visible(&s.ed, 0, false));
    }

    #[test]
    fn satin_guides_direction_tool_enables_guiding_on_ordinary_satin() {
        let mut h = studio();
        h.state_mut()
            .structural(|d| d.set_satin_guides(0, d.satin_guide_outline(0)?))
            .unwrap();
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        assert!(h.state().ed.design.stitch_count() > 0);
        assert!(h.query_by_label("Satin Path").is_none());
        h.key_press(Key::G);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Angle);
        h.get_by_label("Stitch Direction (1)");
        h.get_by_label("Virtual Divisions (0)");
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        drag(&mut h, P::new(-28.0, 0.0), P::new(29.0, 0.0));
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.rails().is_ok(), "{:?}", g.rails());
        assert!((g.line(&g.angle_lines[0]).unwrap()[0].x + 28.0).abs() < 0.01);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        assert!(h.state().ed.design.stitch_count() > 0);
    }

    #[test]
    fn satin_guides_mode_controls_are_only_in_angle_at_both_window_sizes() {
        let mut h = studio();
        h.state_mut().set_document(
            zigzag::document::Document::from_svg(
                include_str!("../../examples/satin-path-letters.svg"),
                "letters",
                None,
            )
            .unwrap(),
        );
        h.state_mut().select_index(Some(2));
        for width in [980.0, 1400.0] {
            h.set_size(egui::vec2(width, 1000.0));
            h.state_mut().set_tool(Tool::Select);
            h.run_steps(4);
            // The tool strip may show the Angle tool's name. Mode buttons
            // and counts appear only once that tool is open.
            assert!(h.query_by_label("Virtual Divisions").is_none());
            assert!(h.query_by_label_contains("Stitch Direction (").is_none());
            assert!(h.query_by_label_contains("Virtual Divisions (").is_none());
            h.key_press(Key::G);
            h.run_steps(4);
            let canvas = h.state().ws.canvas_rect;
            for label in ["Stitch Direction (", "Virtual Divisions (1)"] {
                let control = h.get_by_label_contains(label).rect();
                assert!(
                    canvas.contains_rect(control),
                    "{control:?} outside {canvas:?}"
                );
            }
        }
    }

    #[test]
    fn satin_guides_double_click_opens_canvas_direction_editing() {
        let mut h = studio_at(1.0 / 60.0);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(2);
        let at = h
            .state()
            .ws
            .view
            .to_screen(h.state().ws.canvas_rect, P::new(0.0, 0.0));
        h.hover_at(at);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_steps(1);
        }
        assert_eq!(h.state().ws.tool, Tool::Angle);
        assert!(!h.state().ws.satin_guides.slice);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        drag(&mut h, P::new(-20.0, 0.0), P::new(-20.0, -15.0));
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 1);
        assert!((g.line(&g.angle_lines[0]).unwrap()[0].y + 15.0).abs() < 0.01);
        assert!(h.state().ed.design.stitch_count() > 0);
    }

    #[test]
    fn satin_guides_tools_are_accessible_from_the_canvas_bars() {
        use crate::tool_options::Change;
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(2);
        h.key_press(Key::G);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Angle);
        h.get_by_label("Stitch Direction (1)");
        h.get_by_label("Virtual Divisions (0)");
        choose_editor(&mut h, true);
        assert!(h.state().ws.satin_guides.slice);
        assert_eq!(h.state().tool_bar().unwrap().id, "satin-guides");
        choose_editor(&mut h, false);
        assert!(!h.state().ws.satin_guides.slice);
        // A body click selects the existing direction, without creating one.
        let at = h
            .state()
            .ws
            .view
            .to_screen(h.state().ws.canvas_rect, P::new(0.0, 0.0));
        h.hover_at(at);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
        let direction = |s: &Studio| {
            s.ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .angle_lines[0]
                .beads
        };
        let before = direction(h.state());
        h.state_mut().set_tool_option(&Change::Press("satin-swap"));
        h.run_steps(2);
        assert_eq!(direction(h.state()), [before[1], before[0]]);
        h.state_mut()
            .set_tool_option(&Change::Press("satin-duplicate"));
        h.run_steps(2);
        h.get_by_label("Stitch Direction (2)");
        h.key_press(Key::Backspace);
        h.run_steps(2);
        h.get_by_label("Stitch Direction (1)");
        h.hover_at(at);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
        h.state_mut()
            .set_tool_option(&Change::Press("satin-delete"));
        h.run_steps(2);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        assert!(h.state().ed.design.stitch_count() > 0);
        h.get_by_label("Stitch Direction (1)");
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert!(h.query_by_label_contains("Stitch Direction (").is_none());
    }

    fn click_guide(h: &mut Harness<'_, Studio>, y: f64, modifiers: egui::Modifiers) {
        let s = h.state();
        let at = s.ws.view.to_screen(s.ws.canvas_rect, P::new(0.0, y));
        h.hover_at(at);
        h.event(egui::Event::ModifiersChanged(modifiers));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            });
            h.run_steps(1);
        }
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(2);
    }

    #[test]
    fn shift_click_in_direct_selection_keeps_the_highlight_and_command_in_sync() {
        let mut h = studio();
        choose_editor(&mut h, true);
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(4);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        let [a, b] = g.line(&g.angle_lines[0]).unwrap();
        let y = a.lerp(b, 0.5).y;
        let angle = (false, g.angle_lines[0].id);
        let division = (true, g.slice_lines[0].id);
        click_guide(&mut h, y, egui::Modifiers::NONE);
        for (at, expected) in [(0.0, division), (y, angle)] {
            click_guide(&mut h, at, egui::Modifiers::SHIFT);
            let s = h.state();
            assert_eq!(s.ws.satin_guides.selected_for(&s.ed.doc.shapes[0]), [expected]);
            assert_eq!(s.ws.picked_satin_guides(&s.ed, 0), [expected]);
        }
    }

    #[test]
    fn satin_guides_shift_click_and_shortcuts_apply_only_to_the_active_mode() {
        let mut h = studio();
        let ids = {
            let s = h.state_mut();
            let mut g = s.ed.doc.shapes[0].satin_guides.clone().unwrap();
            let ids =
                [(false, -34.0), (true, -12.0), (true, 12.0), (false, 34.0)].map(|(slice, y)| {
                    let a = g.nearest(P::new(-20.0, y)).unwrap().0;
                    let b = g.nearest(P::new(20.0, y)).unwrap().0;
                    (slice, g.add(slice, [a, b]))
                });
            s.structural(|d| d.set_satin_guides(0, g)).unwrap();
            ids
        };
        h.run_steps(3);
        let selection = |s: &Studio| s.ws.satin_guides.selected_for(&s.ed.doc.shapes[0]);
        click_guide(&mut h, -34.0, egui::Modifiers::NONE);
        click_guide(&mut h, -12.0, egui::Modifiers::SHIFT);
        assert_eq!(selection(h.state()), [ids[0]]);
        click_guide(&mut h, 34.0, egui::Modifiers::SHIFT);
        assert_eq!(selection(h.state()), [ids[0], ids[3]]);
        click_guide(&mut h, -34.0, egui::Modifiers::SHIFT);
        assert_eq!(selection(h.state()), [ids[3]]);

        choose_editor(&mut h, true);
        assert!(selection(h.state()).is_empty());
        click_guide(&mut h, -34.0, egui::Modifiers::SHIFT);
        assert!(selection(h.state()).is_empty());
        click_guide(&mut h, -12.0, egui::Modifiers::NONE);
        click_guide(&mut h, 12.0, egui::Modifiers::SHIFT);
        assert_eq!(selection(h.state()), ids[1..3]);

        let shortcuts = &mut h.state_mut().prefs.shortcuts;
        shortcuts.insert(Target::Action(Action::Delete).id(), "Alt+Shift+K".into());
        shortcuts.insert(Target::Action(Action::Duplicate).id(), "Alt+Shift+J".into());
        shortcuts.insert(
            Target::Action(Action::ReversePath).id(),
            "Alt+Shift+U".into(),
        );
        let mods = egui::Modifiers::ALT | egui::Modifiers::SHIFT;
        let first_division = |s: &Studio| {
            s.ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .slice_lines[0]
                .beads
        };
        let before = first_division(h.state());
        let undo = h.state().ed.undo.len();
        h.key_press_modifiers(mods, Key::U);
        h.run_steps(3);
        assert_eq!(first_division(h.state()), [before[1], before[0]]);
        assert_eq!(h.state().ed.undo.len(), undo + 1);

        h.key_press_modifiers(mods, Key::J);
        h.run_steps(3);
        h.get_by_label("Stitch Direction (5)");
        h.get_by_label("Virtual Divisions (4)");
        // Both new regions and the formerly empty middle need directions.
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.rails().unwrap().len(), 5);
        for &(_, id) in &[ids[0], ids[3]] {
            assert!(g.angle_lines.iter().any(|l| l.id == id));
        }
        let duplicates = selection(h.state());
        assert_eq!(duplicates.len(), 2);
        assert!(duplicates.iter().all(|id| id.0 && !ids.contains(id)));
        assert_eq!(h.state().ed.undo.len(), undo + 2);

        for key in [Key::Backspace, Key::Delete] {
            h.key_press(key);
            h.run_steps(2);
        }
        assert_eq!(selection(h.state()), duplicates);
        assert_eq!(h.state().ed.undo.len(), undo + 2);
        h.key_press_modifiers(mods, Key::K);
        h.run_steps(3);
        h.get_by_label("Stitch Direction (5)");
        h.get_by_label("Virtual Divisions (2)");
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert!(selection(h.state()).is_empty());
        assert_eq!(h.state().ed.undo.len(), undo + 3);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        h.get_by_label("Virtual Divisions (4)");
    }

    #[test]
    fn satin_guides_live_corner_preview_cancel_and_undo_keep_bindings() {
        let mut h = studio();
        h.state_mut().set_document(
            zigzag::document::Document::from_svg(
                include_str!("../../examples/satin-path-letters.svg"),
                "letters",
                None,
            )
            .unwrap(),
        );
        h.state_mut().select_index(Some(2));
        h.run_steps(3);
        h.state_mut().set_tool(Tool::Select);
        let original = h.state().ed.doc.shapes[2].satin_guides.clone().unwrap();
        let path = h.state_mut().editable_path().unwrap();
        let corner = zigzag::bezier::path_corners(&path)[0].clone();
        let s = h.state_mut();
        s.begin_corner_drag(path.clone(), corner.at_ref, corner.at);
        s.update_point_drag(
            corner.at + (corner.u + corner.v).norm() * 5.0,
            zigzag::editor::tools::layout::DragMods {
                shift: false,
                alt: false,
                snap: false,
                tol: 0.0,
            },
        );
        assert!(!s.ed.doc.shapes[2].satin_guides.as_ref().unwrap().invalid);
        s.ws.cancel_point_drag(&mut s.ed);
        assert_eq!(s.ed.doc.shapes[2].satin_guides.as_ref().unwrap(), &original);
        s.begin_corner_drag(path, corner.at_ref, corner.at);
        s.update_point_drag(
            corner.at + (corner.u + corner.v).norm() * 5.0,
            zigzag::editor::tools::layout::DragMods {
                shift: false,
                alt: false,
                snap: false,
                tol: 0.0,
            },
        );
        s.end_point_drag();
        assert!(s.ed.design.stitch_count() > 0);
        s.apply_history(crate::app::History::Undo);
        assert_eq!(s.ed.doc.shapes[2].satin_guides.as_ref().unwrap(), &original);
    }

    #[test]
    fn satin_guides_switching_stitches_off_preserves_the_path() {
        let mut h = studio();
        drag(&mut h, P::new(-20.0, 0.0), P::new(20.0, 0.0));
        h.state_mut().set_kind_selected(Kind::Skip);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_some());
        assert_eq!(h.state().ed.design.stitch_count(), 0);
        h.state_mut().set_kind_selected(Kind::Satin);
        h.run_steps(3);
        assert_eq!(
            h.state().ed.doc.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .angle_lines
                .len(),
            1
        );
        assert!(h.state().ed.design.stitch_count() > 0);
    }

    #[test]
    fn satin_guides_letter_r_and_canvas_delete_from_hover_and_menu() {
        let mut h = studio();
        h.state_mut().set_document(
            zigzag::document::Document::from_svg(
                include_str!("../../examples/satin-path-letters.svg"),
                "letters",
                None,
            )
            .unwrap(),
        );
        h.run_steps(3);
        h.state_mut().hurry_plan();
        assert_eq!(h.state().ed.doc.shapes.len(), 5);
        for i in 0..5 {
            assert!(
                h.state().ed.doc.shapes[i]
                    .satin_guides
                    .as_ref()
                    .unwrap()
                    .rails()
                    .is_ok(),
                "letter {i} rails should be valid"
            );
        }
        // Select letter R (index 4), enter Angle tool, hover a direction and delete with Delete key.
        h.state_mut().select_index(Some(4));
        h.state_mut().activate_satin_editor(false);
        h.run_steps(2);
        let before = h.state().ed.doc.shapes[4]
            .satin_guides
            .as_ref()
            .unwrap()
            .angle_lines
            .len();
        let line_mid = {
            let g = h.state().ed.doc.shapes[4].satin_guides.as_ref().unwrap();
            let [a, b] = g.line(&g.angle_lines[1]).unwrap();
            a.lerp(b, 0.5)
        };
        let rect = h.state().ws.canvas_rect;
        let screen_mid = h.state().ws.view.to_screen(rect, line_mid);
        h.hover_at(screen_mid);
        h.run_steps(2);
        let mut overlay = zigzag::editor::overlay::Overlay::default();
        h.state()
            .ws
            .draw_satin_guides(&h.state().ed, &mut overlay, rect, egui::Color32::WHITE);
        let labels: Vec<_> = overlay
            .marks
            .iter()
            .filter_map(|mark| match mark {
                zigzag::editor::overlay::Mark::Label { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(labels.is_empty(), "the arrow says which end is which: {labels:?}");
        h.key_press(Key::Delete);
        h.run_steps(2);
        assert_eq!(
            h.state().ed.doc.shapes[4]
                .satin_guides
                .as_ref()
                .unwrap()
                .angle_lines
                .len(),
            before - 1
        );
    }

    #[test]
    fn satin_pen_lets_go_of_a_short_path_and_leaves_open_lines_open() {
        use crate::view_tools::PenMode;
        for n in [1, 2] {
            let mut h = studio();
            let s = h.state_mut();
            s.set_tool(Tool::Pen);
            s.ws.view_tools.pen_mode = PenMode::Satin;
            s.ws.view_tools.pen = (0..n)
                .map(|k| zigzag::bezier::Anchor::corner(P::new(60.0 + 40.0 * k as f64, 0.0)))
                .collect();
            h.key_press(Key::Escape);
            h.run_steps(2);
            assert!(h.state().ws.view_tools.pen.is_empty(), "{n} points");
            assert_eq!(h.state().ed.doc.shapes.len(), 1);
        }
        let mut h = studio();
        let s = h.state_mut();
        let r = s.run_tool("add_svg", &json!({"svg": r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 400 400"><path id="line" fill="none" stroke="#123456" stroke-width="4" d="M50 50L150 50L150 150"/></svg>"##, "replace": true}));
        assert!(!r.is_error, "{r:?}");
        s.select_index(Some(0));
        s.set_tool(Tool::Pen);
        s.ws.view_tools.pen_mode = PenMode::Satin;
        s.ws.view_tools.pen = s.ed.doc.edit_path(0).unwrap()[0].anchors.clone();
        s.ws.view_tools.pen.push(zigzag::bezier::Anchor::corner(P::new(0.0, 80.0)));
        s.ws.view_tools.pen_continue = Some((s.ed.doc.shapes[0].uid, 0, false));
        h.key_press(Key::Enter);
        h.run_steps(2);
        let path = h.state().ed.doc.edit_path(0).unwrap();
        assert!(!path[0].closed);
        assert_eq!(path[0].anchors.len(), 4);
    }

    #[test]
    fn satin_text_is_not_offered_guides() {
        let mut h = studio();
        let r = h.state_mut().run_tool("add_text", &json!({"text": "I", "size_mm": 20.0, "kind": "satin"}));
        assert!(!r.is_error, "{r:?}");
        let s = h.state_mut();
        let i = (0..s.ed.doc.shapes.len()).find(|&i| s.ed.doc.is_lettering(i)).unwrap();
        s.select_index(Some(i));
        s.set_tool(Tool::Angle);
        h.run_steps(3);
        assert!(h.state().tool_bar().is_none_or(|b| b.id != "satin-guides"));
    }

    /// Before any guide is moved, its handles already show a selection.
    /// Commands on that selection must never fall through to the object.
    fn pick_automatic_direction() -> Harness<'static, Studio> {
        let mut h = shape(BAR);
        let [a, b] = shown(&h)[2];
        let mid = a.lerp(b, 0.5);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        drag(&mut h, mid, mid);
        assert_eq!(h.state().ws.satin_guides.selected.len(), 1);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        h
    }

    #[test]
    fn delete_on_a_selected_automatic_direction_keeps_the_satin() {
        let mut h = pick_automatic_direction();
        let uid = h.state().ed.doc.shapes[0].uid;
        h.key_press(Key::Delete);
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().ed.doc.shapes[0].uid, uid);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 5);
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
        assert_eq!(shown(&h).len(), 6);
    }

    #[test]
    fn duplicate_on_a_selected_automatic_direction_does_not_copy_the_satin() {
        let mut h = pick_automatic_direction();
        h.state_mut().run_action(Action::Duplicate);
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 7);
    }

    #[test]
    fn add_line_is_one_press_and_keeps_the_new_line_selected_on_repeat() {
        let mut h = shape(BAR);
        assert!(h.query_by_label("Edit Directions").is_none());
        let initial = shown(&h).len();
        let button = h.get_by_label("Add Line").rect().center();
        // (Column or Border holds still above it, dimmed once there's a line.)
        let border = h.get_by_label("Border").rect();
        for n in 1..=2 {
            assert_eq!(h.get_by_label("Add Line").rect().center(), button);
            assert_eq!(h.get_by_label("Border").rect(), border);
            assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Border")).is_disabled(), n > 1);
            h.get_by_label("Add Line").click();
            h.run_steps(4);
            let s = h.state();
            let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
            assert_eq!(g.angle_lines.len(), initial + n);
            assert_eq!(s.ed.undo.len(), n);
            assert_eq!(s.ws.picked_satin_guides(&s.ed, 0), vec![(false, g.angle_lines.last().unwrap().id)]);
        }
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(4);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), initial + 1);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(4);
        assert_eq!(shown(&h).len(), initial);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn add_line_on_a_curved_column_survives_replanning_and_reopening() {
        let svg = include_str!("../../examples/satin-wave.svg");
        let mut h = studio_at(1.0 / 60.0);
        let s = h.state_mut();
        s.set_document(zigzag::document::Document::from_svg(svg, "wave", None).unwrap());
        s.set_tool(Tool::Select);
        s.select_index(Some(0));
        h.run_steps(10);
        let before = shown(&h).len();
        assert!(before > 1);
        let at = h.get_by_label("Add Line").rect().center();
        h.hover_at(at);
        h.run_steps(2);
        h.drag_at(at);
        h.run_steps(2);
        h.drop_at(at);
        h.run_steps(20);
        let s = h.state();
        assert_eq!(s.ed.sel_index(), Some(0));
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), before + 1);
        assert_eq!(s.ws.picked_satin_guides(&s.ed, 0), vec![(false, g.angle_lines.last().unwrap().id)]);
        assert!(s.ed.design.notes.is_empty(), "{:?}", s.ed.design.notes);
        let saved = s.ed.doc.to_svg().unwrap();
        let reopened = zigzag::document::Document::from_svg(&saved, "wave", None).unwrap();
        assert_eq!(reopened.shapes[0].satin_guides.as_ref().unwrap().angle_lines.len(), before + 1);
    }

    #[test]
    fn add_line_leaves_an_editable_direction_when_direct_editing_is_off() {
        let mut h = shape(BAR);
        h.state_mut().run_action(Action::ToggleEditDirection);
        h.run_steps(3);
        h.get_by_label("Add Line").click();
        h.run_steps(5);
        let s = h.state();
        assert_eq!(s.ws.satin_guides.selected.len(), 1);
        assert_eq!(s.ws.picked_satin_guides(&s.ed, 0).len(), 1);
    }

    #[test]
    fn double_click_on_an_automatic_satin_direction_opens_angle_like_fill() {
        let mut h = studio_at(1.0 / 60.0);
        let s = h.state_mut();
        s.set_document(zigzag::document::Document::from_svg(BAR, "bar", None).unwrap());
        s.ed.doc.shapes[0].params.kind = Some(Kind::Satin);
        s.ed.dirty = true;
        s.set_tool(Tool::Select);
        s.select_index(Some(0));
        s.ws.satin_guides.slice = true;
        h.run_steps(10);
        let [a, b] = shown(&h)[2];
        let at = h.state().ws.view.to_screen(h.state().ws.canvas_rect, a.lerp(b, 0.5));
        h.hover_at(at);
        h.run_steps(1);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(2);
        let s = h.state();
        assert_eq!(s.ws.tool, Tool::Angle);
        assert!(!s.ws.satin_guides.slice);
        assert!(s.ws.view_tools.stitch_edit.is_none());
        assert!(s.ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn the_angle_tool_slides_an_automatic_satin_line_by_its_middle() {
        let mut h = shape(BAR);
        let lines = shown(&h);
        let [a, b] = lines[2];
        let mid = a.lerp(b, 0.5);
        let by = P::new(16.0, 0.0);
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(3);
        drag(&mut h, mid, mid + by);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), lines.len());
        assert!(g.angle_lines.iter().filter_map(|l| g.line(l)).any(|[p, q]| {
            p.dist(a + by) < 0.01 && q.dist(b + by) < 0.01
        }));
    }

    #[test]
    fn shift_drag_draws_a_straight_satin_direction_in_fifteen_degree_steps() {
        let mut h = studio();
        let s = h.state();
        let at = |p| s.ws.view.to_screen(s.ws.canvas_rect, p);
        let a = at(P::new(-30.0, -38.0));
        let b = at(P::new(30.0, -10.0));
        let mods = egui::Modifiers::SHIFT;
        h.hover_at(a);
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::ModifiersChanged(mods));
            h.event(egui::Event::PointerButton {
                pos: if pressed { a } else { b },
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: mods,
            });
            h.run_steps(1);
            if pressed {
                for p in [a.lerp(b, 0.5), b] {
                    h.event(egui::Event::ModifiersChanged(mods));
                    h.hover_at(p);
                    h.run_steps(1);
                }
            }
        }
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(3);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        let [p, q] = g.line(g.angle_lines.last().unwrap()).unwrap();
        let deg = (q.y - p.y).atan2(q.x - p.x).to_degrees().rem_euclid(180.0);
        assert!((deg - 30.0).abs() < 0.1, "{deg}");
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    #[test]
    fn the_angle_button_still_allows_manual_placement_without_inserting() {
        let mut h = shape(BAR);
        h.state_mut().ws.satin_guides.slice = true;
        h.get_by_label("Click the satin to place a line or drag across it to set the angle (G)").click();
        h.run_steps(4);
        let s = h.state();
        assert_eq!(s.ws.tool, Tool::Angle);
        assert!(!s.ws.satin_guides.slice);
        assert!(s.ed.doc.shapes[0].satin_guides.is_none());
        assert!(s.ed.undo.is_empty());
        h.get_by_label("Stitch Direction (6)");
        h.key_press(Key::Escape);
        h.run_steps(4);
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert!(h.state().ed.undo.is_empty());
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn click_on_satin_inserts_at_the_pointer_and_delete_removes_that_line() {
        let mut h = shape(BAR);
        let lines = shown(&h);
        let pick = |h: &mut Harness<'_, Studio>, p| {
            let at = h.state().ws.view.to_screen(h.state().ws.canvas_rect, p);
            h.hover_at(at);
            h.run_steps(1);
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(3);
        };
        h.get_by_label("Click the satin to place a line or drag across it to set the angle (G)").click();
        h.run_steps(4);
        let center = lines[2][0].lerp(lines[2][1], 0.5);
        pick(&mut h, center);
        pick(&mut h, center + P::new(0.0, 70.0));
        assert!(h.state().ed.undo.is_empty(), "selecting and clicking outside");
        let p = lines[3][0].lerp(lines[4][1], 0.35);
        pick(&mut h, p);
        let s = h.state();
        assert_eq!(s.ed.undo.len(), 1, "{}", s.ws.status);
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 7);
        let added = g.angle_lines.last().unwrap();
        assert_eq!(s.ws.picked_satin_guides(&s.ed, 0), vec![(false, added.id)]);
        let [a, b] = g.line(added).unwrap();
        assert!((a.x - p.x).abs() < 1.1 && (b.x - p.x).abs() < 1.1 && a.dist(b) > 49.0);
        assert!(s.ed.design.notes.is_empty());
        h.key_press(Key::Delete);
        h.run_steps(4);
        let g = h.state().ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(g.angle_lines.len(), 6);
        // The SVG round trip rounds design coordinates.
        for l in &g.angle_lines {
            let [a, b] = g.line(l).unwrap();
            assert!(lines.iter().any(|[x, y]| x.dist(a) < 0.001 && y.dist(b) < 0.001),
                "{a:?} {b:?} missing from {lines:?}");
        }
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(4);
        h.get_by_label("Stitch Direction (7)");
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(4);
        assert!(h.state().ed.doc.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn a_fill_has_the_angle_tool_without_satin_controls() {
        let mut h = shape(BAR);
        h.state_mut().ed.doc.shapes[0].params.kind = Some(Kind::Fill);
        h.run_steps(4);
        assert!(h.query_by_label("Add Line").is_none());
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(4);
        assert_eq!(h.state().ws.tool, Tool::Angle);
        assert!(h.query_by_label("Add Line").is_none());
        h.key_press(Key::Escape);
        h.run_steps(4);
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert!(h.state().ed.undo.is_empty());
    }
}

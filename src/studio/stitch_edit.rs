//! Edit Stitches: one object's needle points, moved, added and taken out
//! one by one, with everything else on the canvas dimmed (an isolation
//! mode, as a group entered by a double-click is, for a single object).
//!
//! The mode's code is the editor's (`zigzag::editor::tools::stitch_edit`);
//! what's here is its right-click menu and bar (egui's), the studio's calls
//! into it, and its tests through the window.
//!
//! The points are edited with the point tools as any path's are (Direct
//! Selection, Add and Delete Anchor Point, the Lasso): while the mode is
//! on, the path those tools are handed is the object's stitches, each run
//! of them a line of corner points, and what they keep is the object's
//! stitches as edited by hand (`zigzag::edited`), not its outline. Going
//! in changes nothing: an object's stitches are its own, made from its
//! outline and settings, until one of them is first moved. From then on
//! it's sewn as edited (the Layers panel marks it), until its outline or
//! a stitch setting changes, or the edits are discarded: its stitches are
//! then made again, as Wilcom's are.
//!
//! What's handed over is the stitching on top: the rows of a fill, the
//! stitches across a satin. The underlay beneath it and the thread carried
//! under the object from one part to the next are needle points too, but
//! not what anyone goes in to move, and among the top stitches they read
//! as stitches too many. They stay as they are, out of sight, unless the
//! bar's Underlay switch asks for them (`Shown`).
//!
//! An object that's manual stitches already has its needle points for an
//! outline: they're edited as they always were, the mode only dims the
//! rest.

use crate::app::Studio;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use zigzag::geom::P;
use zigzag::i18n::tr;
#[allow(unused_imports)]
pub use zigzag::editor::tools::stitch_edit::*;

/// The space beside a stitch tab's number.
const GAP: f32 = 7.0;

/// A stitch's number on its blue tab, `clear` of the needle at `at`: to its
/// right, or its left where the canvas ends. The tab takes in `over` too.
/// (By the visible digits, so the gaps either side of them match.)
fn number_tab(painter: &egui::Painter, rect: Rect, at: Pos2, n: usize, clear: f32, over: Option<Rect>) {
    let white = Color32::WHITE;
    let number = painter.layout_no_wrap(crate::widgets::fmt_int(n), crate::theme::semibold(12.5), white);
    let ink = number.mesh_bounds;
    let right = at.x + clear;
    let x = if right + ink.width() + GAP > rect.right() {
        at.x - clear - ink.width()
    } else {
        right
    };
    let y = at.y.clamp(rect.top() + 10.0, rect.bottom() - 10.0);
    let digits = Rect::from_min_size(Pos2::new(x, y - ink.height() / 2.0), ink.size());
    let (left, right) = over.map_or((digits.left(), digits.right()), |o| {
        (o.left().min(digits.left()), o.right().max(digits.right()))
    });
    let tab = Rect::from_x_y_ranges(left - GAP..=right + GAP, y - 10.0..=y + 10.0);
    painter.rect(tab, 5.0, Color32::from_rgb(0, 101, 216), Stroke::new(1.0, white), egui::StrokeKind::Outside);
    painter.galley(digits.min - ink.min.to_vec2(), number, white);
}

/// The number of the stitch Find Stitch found, beside its crosshair.
pub(crate) fn found_tab(painter: &egui::Painter, rect: Rect, at: Pos2, n: usize) {
    if rect.contains(at) {
        number_tab(painter, rect, at, n, crate::stitch_bar::CROSSHAIR + 5.0 + GAP, None);
    }
}

/// Anchor the marker on the needle, even when the number flips to the
/// left.
fn stitch_tab(painter: &egui::Painter, rect: Rect, at: Pos2, n: usize, picked: bool) {
    let white = Color32::WHITE;
    let marker = Rect::from_center_size(at, Vec2::splat(7.0));
    number_tab(painter, rect, at, n, marker.width() / 2.0 + GAP, Some(marker));
    if picked {
        painter.rect_filled(marker, 0.0, white);
    } else {
        painter.circle_stroke(at, 3.0, Stroke::new(1.4, white));
    }
}

impl Studio {
    pub(crate) fn draw_stitch_number(&mut self, painter: &egui::Painter, rect: Rect, input: &zigzag::editor::input::CanvasInput) {
        let ctx = painter.ctx();
        let hover = self.ws.path_edit.hovered_anchor.take();
        let picked = self.ws.path_edit.selected.as_slice();
        let show = point_tool(self.ws.tool) && self.ws.drag.is_none() && self.ws.path_edit.drag.is_none()
            && !self.ws.window().distorting && rect.height() >= 20.0;
        let tab = |at: (usize, usize), picked: bool| {
            if let Some((p, n)) = self.ws.stitch_at(&self.ed, at) {
                let pos = self.ws.view.to_screen(rect, p);
                if rect.contains(pos) {
                    stitch_tab(painter, rect, pos, n, picked);
                }
            }
        };
        // A pause over a point shows its number, picked or not, whatever
        // else is picked. (A picked point shows none of its own: the
        // Stitch panel says which it is, and the canvas stays clear.)
        let id = egui::Id::unique("stitch-hover");
        let preview = hover.filter(|_| show && input.hovered && !input.down_on);
        let Some(at) = preview else {
            ctx.data_mut(|data| data.remove::<(egui::Id, f64)>(id));
            return;
        };
        let key = id.with((self.session.rec, self.ed.replans, self.ws.path_edit.points_of, at));
        let start = ctx.data_mut(|data| {
            let timer = data.get_temp_mut_or_insert_with(id, || (key, input.time));
            if timer.0 != key { *timer = (key, input.time); }
            timer.1
        });
        let left = start + 0.6 - input.time;
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            return;
        }
        tab(at, picked.contains(&at));
    }

    pub(crate) fn say_stitch_edits_lost(&mut self, n: usize) {
        self.ws.say_stitch_edits_lost(n);
    }

    /// The canvas's right-click menu while an object's stitches are being
    /// edited: about its needle points, not the object (whose Delete
    /// would take the whole object away).
    pub(crate) fn stitch_point_menu(&mut self, ui: &mut egui::Ui) {
        use crate::flyout::{RowIcon, menu_row, menu_row_told, menu_separator};
        use crate::icons::Icon;
        let Some(i) = self.stitch_edit_index() else {
            return;
        };
        let n = self.ws.path_edit.selected.len();
        let (before, after) = self.stitch_points_beside();
        if menu_row_told(ui, RowIcon::Icon(Icon::Plus), tr("Add Point Before"), "", false, before, tr("A needle point halfway along the stitch before the one picked"))
            .clicked()
        {
            self.add_stitch_beside(false);
            ui.close();
        }
        if menu_row_told(ui, RowIcon::Icon(Icon::Plus), tr("Add Point After"), "", false, after, tr("A needle point halfway along the stitch after the one picked"))
            .clicked()
        {
            self.add_stitch_beside(true);
            ui.close();
        }
        let del = ui
            .ctx()
            .format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Backspace));
        let esc = ui
            .ctx()
            .format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Escape));
        let label = if n > 1 { tr("Delete Points") } else { tr("Delete Point") };
        if menu_row(ui, RowIcon::Icon(Icon::Minus), label, &del, false, n > 0).clicked() {
            self.delete_selected_points();
            ui.close();
        }
        menu_separator(ui);
        let (under, all) = match &self.ws.view_tools.stitch_edit {
            Some(e) => (e.path.as_ref().is_some_and(|(_, shown)| shown.under), e.all),
            None => (false, false),
        };
        if under && menu_row(ui, RowIcon::None, tr("Underlay"), "", all, true).clicked() {
            self.show_stitch_underlay(!all);
            ui.close();
        }
        if self.ed.doc.shapes[i].stitches.is_some()
            && menu_row(ui, RowIcon::None, tr("Discard Edits"), "", false, true).clicked()
        {
            self.discard_stitch_edits();
            ui.close();
        }
        if menu_row(ui, RowIcon::None, tr("Done"), &esc, false, true).clicked() {
            self.exit_stitch_edit();
            ui.close();
        }
    }

    /// The bar shown while an object's stitches are being edited: Done,
    /// and where it is (Document › a group it's in › its name › Stitches).
    /// False when the mode is off.
    pub(crate) fn stitch_edit_bar(&mut self, ctx: &egui::Context, id: egui::Id, rect: Rect) -> bool {
        let Some(i) = self.stitch_edit_index() else {
            return false;
        };
        let name = self.ed.names.get(i).cloned().unwrap_or_default();
        let edited = self.ed.doc.shapes[i].stitches.is_some();
        // (Something beneath the top stitching to ask for, and whether
        // it's asked for.)
        let (under, mut all) = match &self.ws.view_tools.stitch_edit {
            Some(e) => (e.path.as_ref().is_some_and(|(_, shown)| shown.under), e.all),
            None => (false, false),
        };
        let was_all = all;
        let mut done = false;
        let mut divisions = false;
        let mut discard = false;
        // (Out to the document, or to one of the groups entered.)
        let mut go_to: Option<usize> = None;
        egui::Area::new(id.with("stitches"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.left_top() + Vec2::new(12.0, 10.0))
            .constrain_to(rect)
            .show(ctx, |ui| {
                ui.set_max_width(crate::theme::canvas_bar_width(rect));
                let p = crate::theme::pal_ui(ui);
                egui::Frame::new()
                    .fill(p.toolbar)
                    .stroke(Stroke::new(1.0, p.separator))
                    .corner_radius(7.0)
                    .inner_margin(egui::Margin::symmetric(
                        crate::theme::space::S as i8,
                        crate::theme::space::XS as i8,
                    ))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = crate::theme::space::XS;
                            if ui
                                .add(egui::Button::new(tr("Done")).small())
                                .on_hover_text(tr("Leave this object's stitches (Esc)"))
                                .clicked()
                            {
                                done = true;
                            }
                            ui.add_space(crate::theme::space::XS);
                            if self.ws.selected_satin_guides(&self.ed) == Some(i) {
                                let button = egui::Button::new(tr("Virtual Divisions")).small();
                                divisions = ui.add_enabled(!edited, button)
                                    .on_hover_text(tr("Leave needle points and edit the satin joins"))
                                    .on_disabled_hover_text(tr("Manual stitch edits are active. Undo them or use Discard Edits to return to automatic satin."))
                                    .clicked();
                            }
                            let crumbs: Vec<String> = std::iter::once(tr("Document").to_string())
                                .chain(self.ed.isolated.iter().map(|g| self.group_label(g)))
                                .collect();
                            let chevron = |ui: &mut egui::Ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                crate::icons::paint(
                                    ui.painter(),
                                    r,
                                    crate::icons::Icon::ChevronRight,
                                    p.tertiary,
                                );
                            };
                            for (k, crumb) in crumbs.iter().enumerate() {
                                if k > 0 {
                                    chevron(ui);
                                }
                                let text = egui::RichText::new(crumb).size(12.0).color(p.secondary);
                                if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                    go_to = Some(k);
                                }
                            }
                            chevron(ui);
                            ui.label(egui::RichText::new(&name).size(12.0).color(p.secondary));
                            chevron(ui);
                            ui.label(egui::RichText::new(tr("Stitches")).size(12.0).color(p.text).strong());
                            if under {
                                ui.add_space(crate::theme::space::S);
                                ui.checkbox(&mut all, egui::RichText::new(tr("Underlay")).size(12.0))
                                    .on_hover_text(tr(
                                        "Edit the underlay and the thread carried under the object as well as the stitching on top",
                                    ));
                            }
                            if edited {
                                ui.add_space(crate::theme::space::S);
                                if ui
                                    .add(egui::Button::new(tr("Discard Edits")).small())
                                    .on_hover_text(tr("Make this object's stitches from its shape and settings again"))
                                    .clicked()
                                {
                                    discard = true;
                                }
                            }
                        });
                    });
            });
        if all != was_all {
            self.show_stitch_underlay(all);
        }
        if discard {
            self.discard_stitch_edits();
        }
        if done || divisions || go_to.is_some() {
            self.exit_stitch_edit();
        }
        if divisions {
            self.activate_satin_editor(true);
        }
        if let Some(k) = go_to {
            while self.ed.isolated.len() > k {
                self.exit_group();
            }
        }
        true
    }

    /// `Workspace::stitch_edit_index` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn stitch_edit_index(&self) -> Option<usize> {
        self.tell_ws();
        let r = self.ws.stitch_edit_index(&self.ed);
        r
    }

    /// `Workspace::can_edit_stitches` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub fn can_edit_stitches(&self) -> bool {
        self.tell_ws();
        let r = self.ws.can_edit_stitches(&self.ed);
        r
    }

    /// `Workspace::has_stitch_edits` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub fn has_stitch_edits(&self) -> bool {
        self.tell_ws();
        let r = self.ws.has_stitch_edits(&self.ed);
        r
    }

    /// `Workspace::enter_stitch_edit` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub fn enter_stitch_edit(&mut self) {
        self.tell_ws();
        self.ws.enter_stitch_edit(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::show_stitch_underlay` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn show_stitch_underlay(&mut self, all: bool) {
        self.tell_ws();
        self.ws.show_stitch_underlay(all);
        self.after_ws();
    }

    /// `Workspace::exit_stitch_edit` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub fn exit_stitch_edit(&mut self) -> bool {
        self.tell_ws();
        let r = self.ws.exit_stitch_edit();
        self.after_ws();
        r
    }

    /// `Workspace::tidy_stitch_edit` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn tidy_stitch_edit(&mut self) {
        self.tell_ws();
        self.ws.tidy_stitch_edit(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::discard_stitch_edits` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub fn discard_stitch_edits(&mut self) {
        self.tell_ws();
        self.ws.discard_stitch_edits(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::draw_stitch_edit_wash` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn draw_stitch_edit_wash(&self, painter: &egui::Painter, rect: Rect) {
        self.tell_ws();
        let mut overlay = zigzag::editor::overlay::Overlay::default();
        let r = self.ws.draw_stitch_edit_wash(&self.ed, &mut overlay, rect);
        crate::canvas::paint_overlay(painter, overlay);
        r
    }

    /// `Workspace::stitch_points_beside` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn stitch_points_beside(&mut self) -> (bool, bool) {
        self.tell_ws();
        self.ws.stitch_points_beside(&mut self.ed)
    }

    /// `Workspace::add_stitch_beside` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    pub(crate) fn add_stitch_beside(&mut self, after: bool) {
        self.tell_ws();
        self.ws.add_stitch_beside(&mut self.ed, after);
        self.after_ws();
    }

    /// `Workspace::stitch_right_click` (in `zigzag::editor::tools::stitch_edit`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn stitch_right_click(&mut self, q: P, tol: f64) {
        self.tell_ws();
        self.ws.stitch_right_click(&mut self.ed, q, tol);
        self.after_ws();
    }
}

/// The mark of an object whose stitches were edited by hand: a stitch
/// line with two of its needle points picked out, where its stitch type's
/// picture is otherwise.
pub(crate) fn draw_edited_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let at = |x: f32, y: f32| Pos2::new(r.left() + x * r.width(), r.top() + y * r.height());
    let pts = [at(0.0, 0.8), at(0.3, 0.25), at(0.68, 0.75), at(1.0, 0.2)];
    p.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.2, c)));
    for q in [pts[1], pts[2]] {
        p.rect_filled(Rect::from_center_size(q, Vec2::splat(4.4)), 0.0, c);
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use crate::app::{Studio, Tool};
    #[allow(unused_imports)]
    use std::rc::Rc;
    #[allow(unused_imports)]
    use zigzag::bezier::BezPath;
    #[allow(unused_imports)]
    use zigzag::document::NoStitchEdit;
    #[allow(unused_imports)]
    use zigzag::edited::{Layer, Stitches};
    #[allow(unused_imports)]
    use zigzag::params::Kind;
    #[allow(unused_imports)]
    use zigzag::{i18n::tr, tr};
    use super::*;
    use zigzag::bezier::{Anchor, SubPath};
    use crate::commands::Action;
    use eframe::egui::Key;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    /// Two squares 6 mm apart, sewn in one piece of thread, the right one
    /// selected and its plan made.
    fn studio() -> (Harness<'static, Studio>, usize) {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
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
        planned(&mut h);
        (h, right)
    }

    fn planned(h: &mut Harness<'_, Studio>) {
        for _ in 0..300 {
            h.run_steps(1);
            if h.state().plan_is_current() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(3);
        assert!(h.state().plan_is_current());
    }

    fn on_screen(h: &Harness<'_, Studio>, p: P) -> Pos2 {
        h.state().ws.view.to_screen(h.state().ws.canvas_rect, p)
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
        h.run_steps(3);
    }

    fn points(h: &mut Harness<'_, Studio>) -> Vec<Vec<P>> {
        h.state_mut()
            .editable_path()
            .map_or(Vec::new(), |p| p.iter().map(|sp| sp.anchors.iter().map(|a| a.p).collect()).collect())
    }

    fn sewn(h: &Harness<'_, Studio>, i: usize) -> Vec<Vec<P>> {
        h.state().ed.design.shape_stitches(i)
    }

    /// The object's stitching on top as planned, stretch by stretch, and
    /// how many of its needle points are of something else.
    fn on_top(h: &Harness<'_, Studio>, i: usize) -> (Vec<Vec<P>>, usize) {
        let (mut out, mut rest) = (Vec::new(), 0);
        for (run, of) in h.state().ed.design.shape_stitches_marked(i) {
            let mut line = Vec::new();
            for (q, l) in run.into_iter().zip(of) {
                if l == Layer::Top {
                    line.push(q);
                } else {
                    rest += 1;
                    if !line.is_empty() {
                        out.push(std::mem::take(&mut line));
                    }
                }
            }
            if !line.is_empty() {
                out.push(line);
            }
        }
        (out, rest)
    }

    /// The needle points of the object's kept stitches that are `layer`'s.
    fn kept(h: &Harness<'_, Studio>, i: usize, layer: Layer) -> Vec<P> {
        let s = &h.state().ed.doc.shapes[i];
        let e = s.stitches.as_ref().expect("stitches edited by hand");
        e.placed(s.origin)
            .into_iter()
            .flatten()
            .zip(e.layers().iter().flatten())
            .filter(|(_, l)| **l == layer)
            .map(|(q, _)| q)
            .collect()
    }

    /// A needle point of the object with room round it: not within 3 mm
    /// of another (so a press on it, and on where it's dragged to, is on
    /// nothing else).
    fn lone_point(h: &mut Harness<'_, Studio>) -> (usize, usize, P) {
        let runs = points(h);
        let all: Vec<P> = runs.iter().flatten().copied().collect();
        for (s, run) in runs.iter().enumerate() {
            for (k, &q) in run.iter().enumerate() {
                if all.iter().filter(|o| o.dist(q) < 2.0).count() == 1 {
                    return (s, k, q);
                }
            }
        }
        panic!("no needle point on its own");
    }

    #[test]
    fn escape_leaves_the_preview_before_picked_points_or_stitch_editing() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let (_, _, q) = lone_point(&mut h);
        let at = on_screen(&h, q);
        click(&mut h, at);
        let picked = h.state().ws.path_edit.selected.clone();
        assert_eq!(picked.len(), 1);
        // Scrub once with a point picked, then again with just the object.
        for selected in [picked, Vec::new()] {
            h.get_by_label("Stitch position").click();
            h.run_steps(3);
            assert!(h.state().player.is_some());
            h.key_press(Key::Escape);
            h.run_steps(2);
            assert_eq!(h.state().player, None);
            assert_eq!(h.state().stitch_edit_index(), Some(i));
            assert_eq!(h.state().ws.tool, Tool::Direct);
            assert_eq!(h.state().ws.path_edit.selected, selected);
            h.key_press(Key::Escape);
            h.run_steps(2);
            assert!(h.state().ws.path_edit.selected.is_empty());
        }
        assert_eq!(h.state().stitch_edit_index(), None);
    }

    #[test]
    fn going_into_an_objects_stitches_changes_nothing_until_a_point_is_moved() {
        let (mut h, i) = studio();
        let own = sewn(&h, i);
        assert!(own.iter().map(Vec::len).sum::<usize>() > 50);
        let (undo, tool) = (h.state().ed.undo.len(), h.state().ws.tool);
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        // Its needle points are the path the point tools edit.
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        let (top, under) = on_top(&h, i);
        assert!(under > 10, "a fill has underlay: {under}");
        assert_eq!(points(&mut h), top, "its stitching on top");
        assert!(h.state().ed.doc.shapes[i].stitches.is_none(), "looking changes nothing");
        assert_eq!(h.state().ed.undo.len(), undo);
        let left = sewn(&h, 1 - i);

        // One dragged: the object is sewn as edited, the rest as it was.
        let (s, k, q) = lone_point(&mut h);
        let to = q + P::new(3.0, -4.0);
        let (from, onto) = (on_screen(&h, q), on_screen(&h, to));
        drag(&mut h, from, onto);
        assert_eq!(h.state().ed.undo.len(), undo + 1, "one undo step");
        assert!(h.state().ed.doc.shapes[i].stitches.is_some());
        assert_eq!(h.state().stitch_edit_index(), Some(i), "still in its stitches");
        planned(&mut h);
        let now = sewn(&h, i);
        assert_eq!(now.len(), own.len());
        let shown = points(&mut h);
        assert!(shown[s][k].dist(to) < 0.3, "{:?} for {to:?}", shown[s][k]);
        assert_eq!(now.iter().map(Vec::len).sum::<usize>(), own.iter().map(Vec::len).sum::<usize>());
        for (a, b) in now.iter().flatten().zip(own.iter().flatten()) {
            assert!(a.dist(*b) < 0.11 || b.dist(q) < 1e-9, "{a:?} was {b:?}");
        }
        assert_eq!(sewn(&h, 1 - i), left, "the other object's stitches are its own");
        assert_eq!(shown.iter().map(Vec::len).sum::<usize>(), top.iter().map(Vec::len).sum::<usize>());

        // Undone: its stitches are made from its shape again.
        h.state_mut().apply_history(crate::app::History::Undo);
        planned(&mut h);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        assert_eq!(sewn(&h, i), own);

        // Esc lets go of the picked point, then leaves, back to the tool
        // that was in hand.
        assert!(!h.state().ws.path_edit.selected.is_empty());
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(h.state().ws.path_edit.selected.is_empty());
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().ws.tool, tool);
        assert_eq!(h.state().sel_index(), Some(i), "the object is still selected");
    }

    /// Needle points have no curves between them: a stitch bent, or a
    /// handle pulled out of a point, moves none, and the object isn't one
    /// edited by hand for it.
    #[test]
    fn a_stitch_bent_or_a_handle_pulled_out_is_no_edit() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let undo = h.state().ed.undo.len();
        let own = sewn(&h, i);
        let (s, k, q) = lone_point(&mut h);

        // As a point tool leaves the path: the points where they were, a
        // handle out of one of them.
        let mut bent = (*h.state_mut().editable_path().unwrap()).clone();
        bent[s].anchors[k].h_out = q + P::new(12.0, 7.0);
        h.state_mut().commit_path(bent, "Moved a handle.");
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none(), "not edited by hand");
        assert_eq!(h.state().ed.undo.len(), undo, "nor an undo step");
        assert!(
            h.state_mut().editable_path().unwrap().iter().flat_map(|sp| &sp.anchors).all(|a| !a.has_handles()),
            "its needle points are corners still"
        );

        // By hand: a stitch Option-dragged with Direct Selection, which
        // bends a line between two points of a path.
        let path = h.state_mut().editable_path().unwrap();
        let (a, b) = (path[s].anchors[k].p, path[s].anchors[if k > 0 { k - 1 } else { k + 1 }].p);
        let from = on_screen(&h, a.lerp(b, 0.5));
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        drag(&mut h, from, from + Vec2::new(14.0, -18.0));
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(2);
        assert_eq!(h.state().stitch_edit_index(), Some(i), "still in its stitches");
        assert!(h.state().ed.doc.shapes[i].stitches.is_none(), "not edited by hand");
        assert_eq!(h.state().ed.undo.len(), undo);
        planned(&mut h);
        assert_eq!(sewn(&h, i), own);

        // A point moved is an edit, as ever.
        let (_, _, q) = lone_point(&mut h);
        let from = on_screen(&h, q);
        let to = on_screen(&h, q + P::new(3.0, -4.0));
        drag(&mut h, from, to);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert!(h.state().ed.doc.shapes[i].stitches.is_some());
        assert_eq!(h.state().ed.undo.len(), undo + 1);
    }

    /// As it was reported: a rectangle made an appliqué, then a
    /// double-click on it, or Stitch › Edit Stitches.
    #[test]
    fn an_appliques_stitches_are_edited_and_its_stops_stay() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::Kind(Kind::Applique));
        planned(&mut h);
        assert_eq!(h.state().ed.doc.shapes[i].params.kind, Some(Kind::Applique));
        // (The square beside it and its placement line, a stop, its
        // tack-down, a stop, its cover.)
        assert_eq!(h.state().ed.design.blocks.len(), 3);
        assert_eq!(h.state().ed.design.shape_stitch_stops(i), [false, true, true]);
        assert!(h.state().can_edit_stitches(), "Stitch › Edit Stitches is there for it");
        let own = sewn(&h, i);
        let undo = h.state().ed.undo.len();

        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[]);
        h.run_steps(3);
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let at = on_screen(&h, b.min.lerp(b.max, 0.3));
        h.hover_at(at);
        h.run_steps(30);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(2);
        assert_eq!(h.state().stitch_edit_index(), Some(i), "{}", h.state().ws.status);
        assert!(h.state().ws.status.contains("satin cover"), "{}", h.state().ws.status);
        // What's handed over is its cover; the steps under it wait for
        // the Underlay switch.
        let (top, under) = on_top(&h, i);
        assert_eq!(points(&mut h), top);
        assert!(top.iter().flatten().all(|q| own[2].contains(q)), "all of the cover's");
        assert!(under >= own[0].len() + own[1].len());
        assert!(h.state().ed.doc.shapes[i].stitches.is_none(), "looking changes nothing");

        // A point of the cover moved: sewn as edited, in its three steps.
        let (_, _, q) = lone_point(&mut h);
        let to = q + P::new(3.0, -4.0);
        let (from, onto) = (on_screen(&h, q), on_screen(&h, to));
        drag(&mut h, from, onto);
        assert_eq!(h.state().ed.undo.len(), undo + 1, "{}", h.state().ws.status);
        let kept = h.state().ed.doc.shapes[i].stitches.clone().expect("kept as edited");
        assert_eq!(kept.stops(), [false, true, true]);
        planned(&mut h);
        assert_eq!(h.state().ed.design.blocks.len(), 3, "the machine still stops twice");
        let now = sewn(&h, i);
        assert_eq!(now.len(), 3);
        assert_eq!((now[0].len(), now[1].len(), now[2].len()), (own[0].len(), own[1].len(), own[2].len()));
        assert!(now[2].iter().any(|p| p.dist(to) < 0.1) && !now[2].iter().any(|p| p.dist(q) < 0.1));
        // Saved and opened again, the stops are still between them.
        let svg = h.state().ed.doc.to_svg().unwrap();
        let again = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
        let j = again.shapes.iter().position(|s| s.stitches.is_some()).expect("its stitches");
        assert_eq!(again.shapes[j].stitches.as_ref().unwrap().stops(), [false, true, true]);
        assert_eq!(again.plan().blocks.len(), 3);

        // With Underlay ticked, the placement line and tack-down too; a
        // point of the placement line moved leaves the stops where they were.
        h.state_mut().show_stitch_underlay(true);
        h.run_steps(3);
        let all = points(&mut h);
        assert_eq!(all.len(), 3, "its three steps");
        let q = all[0][2];
        let to = q + P::new(0.0, -6.0);
        let (from, onto) = (on_screen(&h, q), on_screen(&h, to));
        drag(&mut h, from, onto);
        assert_eq!(h.state().ed.undo.len(), undo + 2, "{}", h.state().ws.status);
        let kept = h.state().ed.doc.shapes[i].stitches.clone().unwrap();
        assert_eq!(kept.stops(), [false, true, true]);
        planned(&mut h);
        assert_eq!(h.state().ed.design.blocks.len(), 3);
        assert!(sewn(&h, i)[0].iter().any(|p| p.dist(to) < 0.1));

        // Discarded: an appliqué as its shape and settings make it.
        h.state_mut().discard_stitch_edits();
        planned(&mut h);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        assert_eq!(h.state().ed.design.blocks.len(), 3);
        assert_eq!(sewn(&h, i), own);
    }

    #[test]
    fn a_double_click_on_an_object_goes_into_its_stitches() {
        let (mut h, i) = studio();
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[]);
        h.run_steps(3);
        // (Off its middle: a selected fill's direction line runs through
        // that, and a double-click on the line takes up the Fill Angle tool.)
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let at = on_screen(&h, b.min.lerp(b.max, 0.3));
        h.hover_at(at);
        h.run_steps(30);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(2);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().sel_index(), Some(i));
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        // Out again by Esc, with the Selection tool back in hand; and what
        // has no stitches of its own to edit says why instead.
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().ws.tool, Tool::Select);
        h.state_mut().ed.doc.shapes[i].params.kind = Some(zigzag::params::Kind::Skip);
        assert!(!h.state().can_edit_stitches(), "the command is greyed out");
        h.state_mut().enter_stitch_edit();
        h.run_steps(2);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert!(h.state().ws.status.contains("isn't sewn"), "{}", h.state().ws.status);
    }

    #[test]
    fn a_double_click_with_direct_selection_goes_into_an_objects_stitches_too() {
        let (mut h, i) = studio();
        h.state_mut().set_tool(Tool::Direct);
        h.state_mut().set_selection(&[]);
        h.run_steps(3);
        let twice = |h: &mut Harness<'_, Studio>, at: Pos2| {
            h.hover_at(at);
            h.run_steps(30);
            for _ in 0..2 {
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(1);
            }
            h.run_steps(2);
        };
        // On a point of its outline: the point is picked, and that's all.
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let corner = on_screen(&h, b.min);
        twice(&mut h, corner);
        assert_eq!(h.state().sel_index(), Some(i));
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);
        // On its fill (off the direction line through its middle).
        let at = on_screen(&h, b.min.lerp(b.max, 0.3));
        twice(&mut h, at);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().ws.tool, Tool::Direct);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        assert!(b.center().dist(crate::app::shape_bounds(&h.state().ed.doc.shapes[i]).center()) < 1e-6);
        // Esc leaves, the tool still in hand.
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().ws.tool, Tool::Direct);
        // On its outline between two points, with it selected.
        let edge = on_screen(&h, P::new((b.min.x + b.max.x) / 2.0, b.min.y));
        twice(&mut h, edge);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // In its stitches, one click clear of them picks nothing up and
        // stays in; a double-click among them stays in too.
        let other = on_screen(&h, {
            let o = crate::app::shape_bounds(&h.state().ed.doc.shapes[1 - i]);
            o.min.lerp(o.max, 0.3)
        });
        click(&mut h, other);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().sel_index(), Some(i));
        h.run_steps(40);
        let among = on_screen(&h, b.min.lerp(b.max, 0.31));
        twice(&mut h, among);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // A double-click clear of them comes back out, as out of a group
        // (VectorCraft's and Illustrator's isolation mode): the object
        // still selected, the other one not gone into.
        h.run_steps(40);
        twice(&mut h, other);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().sel_index(), Some(i));
        assert_eq!(h.state().ws.tool, Tool::Direct);
    }

    #[test]
    fn a_double_click_beside_the_object_inside_the_box_round_it_leaves_its_stitches() {
        let (mut h, _) = studio();
        // An L: the top right of the box round it is empty canvas.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <path id="ell" d="M0 0H10V20H30V30H0Z" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        s.request_fit();
        let i = s.ed.names.iter().position(|n| n == "ell").unwrap();
        s.set_selection(&[i]);
        planned(&mut h);
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        let twice = |h: &mut Harness<'_, Studio>, at: Pos2| {
            h.hover_at(at);
            h.run_steps(30);
            for _ in 0..2 {
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(1);
            }
            h.run_steps(2);
        };
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let at = |x: f64, y: f64| P::new(b.min.x + (b.max.x - b.min.x) * x, b.min.y + (b.max.y - b.min.y) * y);
        // In the foot of the L, between two rows of stitches: still in.
        let inside = on_screen(&h, at(0.7, 0.84));
        twice(&mut h, inside);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // In the empty corner of its box: out.
        h.run_steps(40);
        let beside = on_screen(&h, at(0.7, 0.3));
        twice(&mut h, beside);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().sel_index(), Some(i));
    }

    #[test]
    fn the_double_click_that_leaves_an_objects_stitches_goes_into_no_others() {
        // Gone into with the Selection tool, which is handed back on the
        // way out: the same double-click isn't then its own, to go into
        // the stitches of the object it came out over.
        let (mut h, i) = studio();
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(3);
        let twice = |h: &mut Harness<'_, Studio>, at: Pos2| {
            h.hover_at(at);
            h.run_steps(30);
            for _ in 0..2 {
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(1);
            }
            h.run_steps(2);
        };
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let on = on_screen(&h, b.min.lerp(b.max, 0.3));
        twice(&mut h, on);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().ws.tool, Tool::Direct);
        h.run_steps(40);
        let other = on_screen(&h, {
            let o = crate::app::shape_bounds(&h.state().ed.doc.shapes[1 - i]);
            o.min.lerp(o.max, 0.3)
        });
        twice(&mut h, other);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().sel_index(), Some(i));
        assert_eq!(h.state().ws.tool, Tool::Select);
    }

    #[test]
    fn a_click_on_another_objects_connection_leaves_the_stitches_being_edited_alone() {
        // The first sewn of the two: the thread to the other one is the
        // other one's connection.
        let (mut h, right) = studio();
        let i = 1 - right;
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[i]);
        h.run_steps(3);
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        let uid = h.state().ed.doc.shapes[right].uid;
        let ways = h.state().connections();
        let way = &ways.iter().find(|c| c.uid == uid).expect("a connection to the second").way;
        // Where it crosses the gap between the two, in the open.
        let gap = {
            let (l, r) = (
                crate::app::shape_bounds(&h.state().ed.doc.shapes[i]),
                crate::app::shape_bounds(&h.state().ed.doc.shapes[right]),
            );
            (l.max.x + r.min.x) / 2.0
        };
        let q = way
            .windows(2)
            .find(|w| (w[0].x - gap) * (w[1].x - gap) <= 0.0 && w[0].x != w[1].x)
            .map(|w| w[0].lerp(w[1], (gap - w[0].x) / (w[1].x - w[0].x)))
            .expect("it crosses the gap");
        let at = on_screen(&h, q);
        h.hover_at(at);
        h.run_steps(30);
        click(&mut h, at);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().sel_index(), Some(i));
    }

    /// A click with the right button.
    fn right_click(h: &mut Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_steps(1);
        }
        h.run_steps(3);
    }

    /// Where the needle point at `q` is among the ones handed out.
    fn found(h: &mut Harness<'_, Studio>, q: P) -> (usize, usize) {
        let runs = points(h);
        for (s, run) in runs.iter().enumerate() {
            if let Some(k) = run.iter().position(|p| p.dist(q) < 0.11) {
                return (s, k);
            }
        }
        panic!("no needle point at {q:?}");
    }

    #[test]
    fn a_right_click_on_a_needle_point_adds_one_before_or_after_it_or_takes_it_out() {
        let (mut h, i) = studio();
        let objects = h.state().ed.doc.shapes.len();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let before: usize = points(&mut h).iter().map(Vec::len).sum();
        // A point with room round it, and stitches on both sides.
        let runs = points(&mut h);
        let all: Vec<P> = runs.iter().flatten().copied().collect();
        let (s, k) = runs
            .iter()
            .enumerate()
            .flat_map(|(s, run)| (1..run.len().saturating_sub(1)).map(move |k| (s, k)))
            .find(|&(s, k)| all.iter().filter(|o| o.dist(runs[s][k]) < 2.0).count() == 1)
            .expect("a needle point on its own, between two");
        let (prev, q, next) = (runs[s][k - 1], runs[s][k], runs[s][k + 1]);
        // The right-click picks it, and the menu is about needle points.
        { let at = on_screen(&h, q); right_click(&mut h, at); }
        assert_eq!(h.state().ws.path_edit.selected, vec![(s, k)]);
        assert!(h.query_by_role_and_label(egui::accesskit::Role::MenuItem, "Duplicate").is_none(), "not the object's menu");
        assert!(h.query_by_role_and_label(egui::accesskit::Role::MenuItem, "Add Point After").is_some());
        h.get_by_label("Add Point After").click();
        h.run_steps(3);
        planned(&mut h);
        assert_eq!(h.state().stitch_edit_index(), Some(i), "still in its stitches");
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), before + 1);
        let (s1, k1) = found(&mut h, q);
        assert!(points(&mut h)[s1][k1 + 1].dist(q.lerp(next, 0.5)) < 0.11, "halfway to the next");
        assert_eq!(h.state().ws.path_edit.selected, vec![(s1, k1 + 1)], "the new one picked");
        // Before it.
        { let at = on_screen(&h, q); right_click(&mut h, at); }
        assert_eq!(h.state().ws.path_edit.selected, vec![(s1, k1)]);
        h.get_by_label("Add Point Before").click();
        h.run_steps(3);
        planned(&mut h);
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), before + 2);
        let (s2, k2) = found(&mut h, q);
        assert!(points(&mut h)[s2][k2 - 1].dist(prev.lerp(q, 0.5)) < 0.11, "halfway from the one before");
        // Delete takes the point out, not the object.
        { let at = on_screen(&h, q); right_click(&mut h, at); }
        h.get_by_label("Delete Point").click();
        h.run_steps(3);
        planned(&mut h);
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), before + 1);
        assert_eq!(h.state().ed.doc.shapes.len(), objects, "the object stays");
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // Done leaves.
        { let at = on_screen(&h, prev); right_click(&mut h, at); }
        h.get_by_role_and_label(egui::accesskit::Role::MenuItem, "Done").click();
        h.run_steps(3);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
    }

    /// An object that's manual stitches (a machine file's, opened) has
    /// its needle points as its outline: the right-click picks one there
    /// too, and Add Point Before and After work on it.
    #[test]
    fn a_manual_objects_needle_points_take_the_right_click_menu() {
        use zigzag::params::Kind;
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::Kind(Kind::Manual));
        planned(&mut h);
        assert_eq!(h.state().ed.doc.shapes[i].params.kind, Some(Kind::Manual));
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        let (s, k, q) = lone_point(&mut h);
        let last = points(&mut h)[s].len() - 1;
        h.state_mut().ws.path_edit.selected = vec![(s, if k == 0 { last } else { 0 })];
        h.state_mut().stitch_right_click(q, 0.5);
        assert_eq!(h.state().ws.path_edit.selected, vec![(s, k)], "the point clicked, picked alone");
        let (b, a) = h.state_mut().stitch_points_beside();
        assert_eq!((b, a), (k > 0, k < last));
        let before = points(&mut h)[s].len();
        h.state_mut().add_stitch_beside(k == 0);
        planned(&mut h);
        assert_eq!(points(&mut h)[s].len(), before + 1, "{}", h.state().ws.status);
    }

    #[test]
    fn a_point_is_added_after_the_last_of_its_line_only_before_it() {
        let (mut h, _) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let runs = points(&mut h);
        let (s, k) = (0, runs[0].len() - 1);
        h.state_mut().ws.path_edit.selected = vec![(s, k)];
        assert_eq!(h.state_mut().stitch_points_beside(), (true, false));
        h.state_mut().add_stitch_beside(true);
        assert!(h.state().ws.status.contains("last needle point"), "{}", h.state().ws.status);
        assert_eq!(points(&mut h), runs, "nothing added");
        h.state_mut().ws.path_edit.selected.clear();
        assert_eq!(h.state_mut().stitch_points_beside(), (false, false));
    }

    #[test]
    fn needle_points_are_added_taken_out_and_nudged() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let before: usize = points(&mut h).iter().map(Vec::len).sum();
        let under = sewn(&h, i).iter().map(Vec::len).sum::<usize>() - before;
        // A click on one picks it; Delete takes it out.
        let (s, k, q) = lone_point(&mut h);
        let at = on_screen(&h, q);
        click(&mut h, at);
        assert_eq!(h.state().ws.path_edit.selected, vec![(s, k)]);
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        planned(&mut h);
        assert!(points(&mut h)[s][k].dist(q + P::new(5.0, 0.0)) < 0.11, "half a millimetre right");
        h.key_press(Key::Backspace);
        h.run_steps(3);
        planned(&mut h);
        let after: usize = points(&mut h).iter().map(Vec::len).sum();
        assert_eq!(after, before - 1);
        assert_eq!(sewn(&h, i).iter().map(Vec::len).sum::<usize>(), after + under);
        // The Add Anchor Point tool puts one in, on the thread between two.
        h.state_mut().set_tool(Tool::AddAnchor);
        h.run_steps(2);
        assert_eq!(h.state().stitch_edit_index(), Some(i), "a point tool: still in its stitches");
        let runs = points(&mut h);
        let (a, b) = (0..runs[0].len() - 1)
            .map(|k| (runs[0][k], runs[0][k + 1]))
            .find(|(a, b)| a.dist(*b) > 15.0)
            .expect("a stitch long enough to click between its ends");
        let mid = on_screen(&h, a.lerp(b, 0.5));
        h.run_steps(30);
        click(&mut h, mid);
        planned(&mut h);
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), after + 1);
        // Another tool leaves the stitches, and stays in hand.
        h.state_mut().set_tool(Tool::Select);
        h.run_steps(2);
        assert!(h.state().ws.view_tools.stitch_edit.is_none());
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert!(h.state().ed.doc.shapes[i].stitches.is_some(), "the edits are the object's");
    }

    #[test]
    fn the_underlay_stays_as_it_is_out_of_sight_until_its_asked_for() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let all: Vec<P> = sewn(&h, i).into_iter().flatten().collect();
        let (top, under) = on_top(&h, i);
        let top_count: usize = top.iter().map(Vec::len).sum();
        assert_eq!(top_count + under, all.len());
        assert_eq!(points(&mut h), top);
        let under_as_planned: Vec<P> = {
            let marked = h.state().ed.design.shape_stitches_marked(i);
            marked
                .iter()
                .flat_map(|(run, of)| run.iter().zip(of))
                .filter(|(_, l)| **l == Layer::Underlay)
                .map(|(q, _)| *q)
                .collect()
        };

        // A point of the top stitching moved: the underlay is kept with
        // it, where it was and marked as what it is.
        let (_, _, q) = lone_point(&mut h);
        let (from, onto) = (on_screen(&h, q), on_screen(&h, q + P::new(2.0, 3.0)));
        drag(&mut h, from, onto);
        planned(&mut h);
        let text = h.state().ed.doc.shapes[i].stitches.as_ref().unwrap().text().to_string();
        assert!(text.starts_with("u ") && text.contains(" s "), "{}", &text[..40.min(text.len())]);
        let under_kept = kept(&h, i, Layer::Underlay);
        assert_eq!(under_kept.len(), under_as_planned.len());
        for (a, b) in under_kept.iter().zip(&under_as_planned) {
            assert!(a.dist(*b) < 0.08, "{a:?} was {b:?}");
        }
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), top_count, "still out of sight");
        assert_eq!(sewn(&h, i).iter().map(Vec::len).sum::<usize>(), all.len());

        // Asked for: every needle point is there to edit, and one of the
        // underlay's nudged is still the underlay's.
        h.state_mut().show_stitch_underlay(true);
        h.run_steps(2);
        assert!(h.state().ws.path_edit.selected.is_empty());
        let shown = points(&mut h);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].len(), all.len());
        let k = (0..shown[0].len())
            .find(|&k| shown[0][k].dist(under_kept[3]) < 1e-9)
            .expect("the underlay's points are the path's now");
        h.state_mut().ws.path_edit.selected = vec![(0, k)];
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        planned(&mut h);
        let nudged = kept(&h, i, Layer::Underlay);
        assert_eq!(nudged.len(), under_kept.len());
        assert!(nudged[3].dist(under_kept[3] + P::new(5.0, 0.0)) < 0.11, "{:?}", nudged[3]);
        // One taken out of the underlay: one fewer of it, the top as it was.
        h.key_press(Key::Backspace);
        h.run_steps(3);
        planned(&mut h);
        assert_eq!(kept(&h, i, Layer::Underlay).len(), under_kept.len() - 1);
        assert_eq!(kept(&h, i, Layer::Top).len(), top_count);

        // And out of sight again.
        h.state_mut().show_stitch_underlay(false);
        h.run_steps(2);
        assert_eq!(points(&mut h).iter().map(Vec::len).sum::<usize>(), top_count);
        // Saved and read back, each point is still what it was.
        let svg = h.state().ed.doc.to_svg().unwrap();
        let again = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
        let j = again.shapes.iter().position(|s| s.id.starts_with("right")).unwrap();
        let e = again.shapes[j].stitches.as_ref().expect("read back");
        let under_again = e.layers().iter().flatten().filter(|l| **l == Layer::Underlay).count();
        assert_eq!(under_again, under_kept.len() - 1);
    }

    /// What a point tool made of the stitches handed out, put back among
    /// the ones that weren't.
    #[test]
    fn edited_top_stitches_go_back_in_among_the_ones_out_of_sight() {
        use Layer::{Top, Travel, Underlay};
        let at = |x: f64| P::new(x, 0.0);
        // One run: underlay, a stretch on top, thread carried on, another
        // stretch on top; and a second run that's all on top.
        let of0 = vec![Underlay, Underlay, Underlay, Top, Top, Top, Top, Travel, Travel, Top, Top, Top];
        let runs = vec![(0..12).map(|k| at(k as f64 * 10.0)).collect::<Vec<P>>(), vec![at(200.0), at(210.0)]];
        let layers = vec![of0.clone(), vec![Top, Top]];
        let shown = Shown::new(runs.clone(), layers.clone(), Vec::new(), false);
        assert!(shown.under);
        assert_eq!(shown.sections, vec![(0, 3, 7), (0, 9, 12), (1, 0, 2)]);
        let line = |pts: &[P]| SubPath {
            anchors: pts.iter().copied().map(Anchor::corner).collect(),
            closed: false,
        };
        // As handed out: as they were.
        assert_eq!(shown.with(&shown.path), Some((runs.clone(), layers.clone())));
        // A point moved, one added after it and one taken out further on.
        let mut path: BezPath = (*shown.path).clone();
        path[0].anchors[1].p = P::new(41.0, 7.0);
        path[0].anchors.insert(2, Anchor::corner(P::new(45.0, 3.0)));
        path[1].anchors.remove(1);
        let (r, l) = shown.with(&path).unwrap();
        assert_eq!(r[0].len(), 12);
        assert_eq!(r[0][..3], runs[0][..3], "the underlay as it was");
        assert_eq!(r[0][3..8], [at(30.0), P::new(41.0, 7.0), P::new(45.0, 3.0), at(50.0), at(60.0)]);
        assert_eq!(r[0][8..], [at(70.0), at(80.0), at(90.0), at(110.0)]);
        assert_eq!(l[0], [vec![Underlay; 3], vec![Top; 5], vec![Travel; 2], vec![Top; 2]].concat());
        assert_eq!((&r[1], &l[1]), (&runs[1], &layers[1]));
        // A whole stretch taken out (the tools drop a line left with one
        // point): what was either side of it is still there.
        let path: BezPath = vec![line(&runs[0][9..12]), line(&runs[1])];
        let (r, l) = shown.with(&path).unwrap();
        assert_eq!(r[0], [&runs[0][..3], &runs[0][7..]].concat());
        assert_eq!(l[0], [vec![Underlay; 3], vec![Travel; 2], vec![Top; 3]].concat());
        assert_eq!(r[1], runs[1]);
        // The last run taken out whole, and a point of the first stretch.
        let path: BezPath = vec![line(&[at(30.0), at(50.0), at(60.0)]), line(&runs[0][9..12])];
        let (r, _) = shown.with(&path).unwrap();
        assert_eq!(r[0].len(), 11);
        assert!(r[1].is_empty());
        // Not these stitches at all: nothing to keep.
        let path: BezPath = vec![line(&[at(1.0), at(2.0)])];
        assert_eq!(shown.with(&path), None);

        // All of them asked for: a line a run, and each point edited is
        // still of what it was; one added is of what the one before it is.
        let shown = Shown::new(runs.clone(), layers.clone(), Vec::new(), true);
        assert_eq!(shown.sections, vec![(0, 0, 12), (1, 0, 2)]);
        // (One thing at a time, as the tools do it.)
        let mut path: BezPath = (*shown.path).clone();
        path[0].anchors[1].p = P::new(11.0, 5.0);
        let (r, l) = shown.with(&path).unwrap();
        assert_eq!((r[0][1], &l[0]), (P::new(11.0, 5.0), &of0));
        let mut path: BezPath = (*shown.path).clone();
        path[0].anchors.insert(2, Anchor::corner(P::new(15.0, 5.0)));
        let (r, l) = shown.with(&path).unwrap();
        assert_eq!(r[0].len(), 13);
        assert_eq!(l[0], [vec![Underlay; 4], vec![Top; 4], vec![Travel; 2], vec![Top; 3]].concat());
        let mut path: BezPath = (*shown.path).clone();
        path[0].anchors.remove(7);
        path[0].anchors.remove(0);
        let (r, l) = shown.with(&path).unwrap();
        assert_eq!(r[0].len(), 10);
        assert_eq!(l[0], [vec![Underlay; 2], vec![Top; 4], vec![Travel; 1], vec![Top; 3]].concat());
        // Nothing but top stitching: there's nothing to ask for.
        let plain = Shown::new(vec![runs[1].clone()], Vec::new(), Vec::new(), false);
        assert!(!plain.under);
        assert_eq!(plain.sections, vec![(0, 0, 2)]);
    }

    #[test]
    fn nothing_else_is_picked_up_while_an_objects_stitches_are_edited() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        // A click on the other object, and one on the open canvas.
        let other = crate::app::shape_bounds(&h.state().ed.doc.shapes[1 - i]).center();
        let at = on_screen(&h, other);
        click(&mut h, at);
        assert_eq!(h.state().sel_index(), Some(i));
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]);
        let off = on_screen(&h, P::new(b.max.x + 30.0, b.max.y + 30.0));
        h.run_steps(30);
        click(&mut h, off);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // A drag from inside it, between its stitches, doesn't move it.
        let was = b.center();
        let inside = on_screen(&h, was);
        h.run_steps(30);
        drag(&mut h, inside, inside + Vec2::new(40.0, 25.0));
        let now = crate::app::shape_bounds(&h.state().ed.doc.shapes[i]).center();
        assert!(now.dist(was) < 1e-6, "{now:?}");
        // The Lasso picks among its needle points.
        h.state_mut().set_tool(Tool::Lasso);
        h.run_steps(2);
        let (lo, hi) = (on_screen(&h, b.min), on_screen(&h, b.max));
        let mid = lo + (hi - lo) * 0.5;
        let ring = [
            lo + Vec2::new(-10.0, -10.0),
            Pos2::new(mid.x, lo.y - 10.0),
            Pos2::new(mid.x, hi.y + 10.0),
            Pos2::new(lo.x - 10.0, hi.y + 10.0),
        ];
        h.hover_at(ring[0]);
        h.run_steps(1);
        h.drag_at(ring[0]);
        h.run_steps(1);
        for p in &ring[1..] {
            h.hover_at(*p);
            h.run_steps(1);
        }
        h.drop_at(ring[3]);
        h.run_steps(3);
        let all: usize = points(&mut h).iter().map(Vec::len).sum();
        let picked = h.state().ws.path_edit.selected.len();
        assert!(picked > all / 4 && picked < all * 3 / 4, "{picked} of {all}");
        assert_eq!(h.state().sel_index(), Some(i));
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        // And so does Direct Selection's box.
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(30);
        drag(&mut h, lo + Vec2::new(-10.0, -10.0), hi + Vec2::new(10.0, 10.0));
        assert_eq!(h.state().ws.path_edit.selected.len(), all);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
    }

    #[test]
    fn a_stitch_setting_or_the_outline_changed_makes_the_stitches_again() {
        let (mut h, i) = studio();
        let own = sewn(&h, i);
        let edit = |h: &mut Harness<'_, Studio>| {
            h.state_mut().run_action(Action::EditStitches);
            h.run_steps(3);
            let (_, _, q) = lone_point(h);
            let (from, onto) = (on_screen(h, q), on_screen(h, q + P::new(3.0, -4.0)));
            h.run_steps(30);
            drag(h, from, onto);
            planned(h);
            assert!(h.state().ed.doc.shapes[i].stitches.is_some());
            h.key_press(Key::Escape);
            h.run_steps(2);
            h.key_press(Key::Escape);
            h.run_steps(2);
            assert!(h.state().ws.view_tools.stitch_edit.is_none());
            h.state_mut().set_selection(&[i]);
            h.run_steps(2);
        };
        // Moved: its edits go with it.
        edit(&mut h);
        let kept = h.state().ed.doc.shapes[i].stitches.clone();
        h.state_mut()
            .structural(|d| d.transform(&[i], [1.0, 0.0, 0.0, 1.0, 0.0, 30.0]))
            .unwrap();
        assert_eq!(h.state().ed.doc.shapes[i].stitches, kept);
        // Its thread: no stitch of it changes.
        let set = |h: &mut Harness<'_, Studio>, what: serde_json::Value| {
            let mut args = json!({ "object": "right" });
            args.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
            let r = h.state_mut().run_tool("set_object", &args);
            assert!(!r.is_error, "{what}");
            h.run_steps(3);
        };
        set(&mut h, json!({ "color": "#0000c8" }));
        assert_eq!(h.state().ed.doc.shapes[i].color, [0, 0, 200]);
        assert_eq!(h.state().ed.doc.shapes[i].stitches, kept);
        // (An agent is told they're there before it changes anything.)
        let listed = h.state_mut().run_tool("get_design", &json!({}));
        assert!(
            listed.content.iter().any(|c| matches!(c, crate::mcp::Content::Text(t) if t.contains("stitches_edited_by_hand"))),
            "get_design says so"
        );
        // A stitch setting: made again, and the status line says so.
        set(&mut h, json!({ "spacing_mm": 0.6 }));
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        assert!(h.state().ws.status.contains("stitch edits"), "{}", h.state().ws.status);
        // Undo brings the edits back.
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes[i].stitches, kept);
        // Discard Stitch Edits: the same, asked for.
        h.state_mut().run_action(Action::DiscardStitchEdits);
        h.run_steps(2);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
        planned(&mut h);
        let again = sewn(&h, i);
        assert_eq!(again.iter().map(Vec::len).sum::<usize>(), own.iter().map(Vec::len).sum::<usize>());
        // Its outline, with a point tool outside the mode.
        edit(&mut h);
        let mut path = h.state().ed.doc.edit_path(i).unwrap();
        path[0].anchors[0].p = path[0].anchors[0].p + P::new(-10.0, -10.0);
        h.state_mut().commit_path(path, "Moved points.");
        h.run_steps(2);
        assert!(h.state().ed.doc.shapes[i].stitches.is_none());
    }

    #[test]
    fn edited_stitches_are_saved_with_the_design_and_read_back() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let (_, _, q) = lone_point(&mut h);
        let (from, onto) = (on_screen(&h, q), on_screen(&h, q + P::new(3.0, -4.0)));
        drag(&mut h, from, onto);
        planned(&mut h);
        let now = sewn(&h, i);
        let svg = h.state().ed.doc.to_svg().unwrap();
        assert!(svg.contains(zigzag::edited::ATTR));
        let again = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
        let j = again.shapes.iter().position(|s| s.id.starts_with("right")).unwrap();
        assert!(again.shapes[j].stitches.is_some());
        let d = again.plan();
        let offset = again.shapes[j].origin - h.state().ed.doc.shapes[i].origin;
        for (a, b) in d.shape_stitches(j).iter().flatten().zip(now.iter().flatten()) {
            assert!(a.dist(*b + offset) < 0.11, "{a:?} {b:?}");
        }
    }

    #[test]
    fn find_stitch_starts_at_the_picked_number_and_arrows_leave_that_point_alone() {
        let (mut h, i) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let (s, k, p) = lone_point(&mut h);
        h.state_mut().ws.path_edit.selected = vec![(s, k)];
        h.run_steps(2);
        let n = h.state().ws.picked_stitch(&h.state().ed).unwrap();
        let before = h.state().ed.doc.rev();
        h.state_mut().run_action(Action::FindStitch);
        h.run_steps(3);
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().ws.view.center, p);
        h.key_press(Key::ArrowLeft);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(n - 1));
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().stitch_edit_index(), Some(i));
        assert_eq!(h.state().ws.path_edit.selected, vec![(s, k)]);
        assert_eq!(h.state().ed.doc.rev(), before);
    }

    /// A picked point uses the stitch-out bar's numbering. With none or
    /// several picked, the panel keeps the object's count.
    #[test]
    fn the_stitch_panel_says_which_stitch_is_picked() {
        let count = |h: &Harness<'_, Studio>| h.state().stitch_header().unwrap().1;
        let pick = |h: &mut Harness<'_, Studio>, at: &[(usize, usize)]| {
            h.state_mut().ws.path_edit.selected = at.to_vec();
            h.run_steps(2);
        };
        let (mut h, i) = studio();
        let total = h.state().ed.design.stitch_count();
        let plain = format!("{} stitches", h.state().ed.design.per_shape[i]);
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        assert_eq!(count(&h), plain);

        // A fill: its underlay, out of sight, is counted before its rows.
        let marked: Vec<(P, Layer)> = h.state().ed.design.shape_stitches_marked(i)
            .into_iter().flat_map(|(run, of)| run.into_iter().zip(of)).collect();
        let (s, k, q) = lone_point(&mut h);
        let at = marked.iter().position(|(p, l)| *p == q && *l == Layer::Top).unwrap();
        let before = total - marked.len();
        assert!(before > h.state().ed.design.per_shape[0], "travel from the first object");
        assert!(at > k, "underlay comes first");
        let n = before + at + 1;
        assert_eq!(crate::stitch_bar::needle_point(&h.state().ed.design, n - 1).unwrap().0, q);
        { let at = on_screen(&h, q); click(&mut h, at); }
        assert_eq!(h.state().ws.path_edit.selected, vec![(s, k)]);
        assert_eq!(count(&h), format!("{n} of {total} stitches"));
        let drawn = h.output().shapes.iter().any(|c| {
            matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == format!("{n} of {total} stitches"))
        });
        assert!(drawn, "in the panel's header");
        pick(&mut h, &[(s, k), (s, k + 1)]);
        assert_eq!(count(&h), plain, "two picked");
        let last = points(&mut h).iter().map(Vec::len).enumerate().last().unwrap();
        pick(&mut h, &[(last.0, last.1 - 1)]);
        assert_eq!(count(&h), format!("{total} of {total} stitches"));

        // Editing by hand keeps the preceding object's stitches in the count.
        let (from, onto) = (on_screen(&h, q), on_screen(&h, q + P::new(3.0, -4.0)));
        drag(&mut h, from, onto);
        planned(&mut h);
        let total = h.state().ed.design.stitch_count();
        let own = h.state().ed.design.per_shape[i];
        assert_eq!(count(&h), format!("{} of {total} stitches", total - own + at + 1));
        pick(&mut h, &[]);
        assert_eq!(count(&h), format!("{own} stitches"));
    }

    /// An opened machine file's objects are manual stitches: picked with
    /// Direct Selection, with no mode to go into. Stitches the plan leaves
    /// out as too short aren't numbered.
    #[test]
    fn a_manual_objects_picked_stitch_is_numbered() {
        let (mut h, _) = studio();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <path id="line" d="M0 0 L3 0 L6 0 L6.05 0 L9 0 M9.5 0 L12 0 L12.05 0 L15 0" fill="none" stroke="#aa0000"/></svg>"##;
        assert!(!h.state_mut().run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        h.state_mut().set_selection(&[0]);
        h.state_mut().run_action(Action::Kind(Kind::Manual));
        h.state_mut().ws.request_tool(Tool::Direct);
        planned(&mut h);
        let total = h.state().ed.design.per_shape[0];
        let runs = points(&mut h);
        let sewn: Vec<P> = sewn(&h, 0).into_iter().flatten().collect();
        assert_eq!(total, sewn.len());
        for (s, run) in runs.iter().enumerate() {
            for (k, q) in run.iter().enumerate() {
                let Some(n) = sewn.iter().position(|p| p.dist(*q) < 0.01) else {
                    continue;
                };
                h.state_mut().ws.path_edit.selected = vec![(s, k)];
                h.run_steps(1);
                assert_eq!(h.state().stitch_header().unwrap().1, format!("{} of {total} stitches", n + 1));
            }
        }
        h.state_mut().ws.path_edit.selected.clear();
        assert_eq!(h.state().stitch_header().unwrap().1, format!("{total} stitches"));
    }

    /// A run's outline points are numbered too, by the stitch there, and on
    /// the same pass of the thread where the line comes back over itself.
    /// The point clicked is drawn over the others at the same place.
    #[test]
    fn a_runs_picked_point_is_numbered_by_the_stitch_there() {
        let (mut h, _) = studio();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <path id="line" d="M0 0 L10 0 L20 0 L20 5 L20 0 L10 0 L0 0 L0 10" fill="none" stroke="#aa0000"/></svg>"##;
        assert!(!h.state_mut().run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        h.state_mut().set_selection(&[0]);
        h.state_mut().run_action(Action::Kind(Kind::Run));
        h.state_mut().ws.request_tool(Tool::Direct);
        h.state_mut().request_fit();
        planned(&mut h);
        let sewn: Vec<P> = sewn(&h, 0).into_iter().flatten().collect();
        let total = h.state().ed.design.per_shape[0];
        let run = points(&mut h)[0].clone();
        assert_eq!((run.len(), total), (8, sewn.len()));
        let mut last = 0;
        for k in 0..run.len() {
            h.state_mut().ws.path_edit.selected = vec![(0, k)];
            h.run_steps(1);
            let n = h.state().ws.picked_stitch(&h.state().ed).unwrap();
            assert!(n > last, "point {k}: {n} after {last}");
            // (Half a stitch off at most.)
            assert!(sewn[n - 1].dist(run[k]) < 13.0, "point {k}: {:?} for {:?}", sewn[n - 1], run[k]);
            assert_eq!(h.state().stitch_header().unwrap().1, format!("{n} of {total} stitches"));
            last = n;
        }
        assert_eq!(last, total);

        // Clicked where the line passes twice: the point picked shows.
        h.state_mut().ws.path_edit.selected.clear();
        let at = on_screen(&h, run[1]);
        click(&mut h, at);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);
        let top = h.output().shapes.iter().rev().find_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.rect.width() == 6.0 && r.rect.center().distance(at) < 0.5 => Some(r.fill),
            _ => None,
        });
        assert_eq!(top, Some(BLUE), "filled in, not covered");
    }

    /// A curve among manual stitches, or stitches edited by hand, still
    /// leaves every point of the line numbered.
    #[test]
    fn a_manual_line_with_a_curve_in_it_or_edited_by_hand_is_numbered() {
        let (mut h, _) = studio();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <path id="line" d="M0 0 L3 0 L6 0 C6 6 12 6 12 0 L15 0 L12 0 L12 3" fill="none" stroke="#aa0000"/></svg>"##;
        assert!(!h.state_mut().run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        h.state_mut().set_selection(&[0]);
        h.state_mut().run_action(Action::Kind(Kind::Manual));
        h.state_mut().ws.request_tool(Tool::Direct);
        planned(&mut h);
        assert!(h.state_mut().editable_path().unwrap()[0].anchors.iter().any(|a| a.has_handles()));
        let numbered = |h: &mut Harness<'_, Studio>| {
            let sewn: Vec<P> = sewn(h, 0).into_iter().flatten().collect();
            let run = points(h)[0].clone();
            assert!(sewn.len() > run.len(), "the curve is sewn in several");
            let mut last = 0;
            for (k, q) in run.iter().enumerate() {
                h.state_mut().ws.path_edit.selected = vec![(0, k)];
                h.run_steps(1);
                let n = h.state().ws.picked_stitch(&h.state().ed).unwrap_or_else(|| panic!("point {k} has no number"));
                assert!(n > last && sewn[n - 1].dist(*q) < 0.2, "point {k}: {n} after {last}");
                assert_eq!(h.state().stitch_header().unwrap().1, format!("{n} of {} stitches", sewn.len()));
                last = n;
            }
            assert_eq!(last, sewn.len());
        };
        numbered(&mut h);
        // The same stitches kept as edited by hand, picked outside the mode.
        let (own, origin) = (sewn(&h, 0), h.state().ed.doc.shapes[0].origin);
        let kept = Stitches::at_origin(&own, origin);
        let s = h.state_mut();
        s.ws.edit(&mut s.ed, |d| {
            d.set_stitches(0, kept);
            Ok(())
        }).unwrap();
        planned(&mut h);
        assert!(h.state().ed.doc.shapes[0].stitches.is_some() && h.state().stitch_edit_index().is_none());
        numbered(&mut h);
    }

    #[test]
    fn a_stitch_tab_waits_for_a_pause_over_a_point_and_hides_during_a_move() {
        let (mut h, _) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let (_, _, p) = lone_point(&mut h);
        let at = on_screen(&h, p);
        let tab = |h: &Harness<'_, Studio>| h.output().shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.fill == Color32::from_rgb(0, 101, 216) => Some(r.rect),
            _ => None,
        });
        h.hover_at(at);
        h.run_steps(15);
        assert_eq!(tab(&h), None);
        h.run_steps(25);
        let r = tab(&h).expect("a pause reveals the point");
        assert!(r.contains(at));
        h.hover_at(Pos2::ZERO);
        h.run_steps(2);
        assert_eq!(tab(&h), None);

        // Picked, it shows no number of its own: only under the pointer.
        click(&mut h, at);
        h.hover_at(Pos2::ZERO);
        h.run_steps(40);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);
        assert_eq!(tab(&h), None, "nothing pinned to the picked point");
        h.hover_at(at);
        h.run_steps(40);
        let r = tab(&h).expect("a pause over the picked point");
        let n = h.state().ws.picked_stitch(&h.state().ed).unwrap();
        let square = h.output().shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.fill == Color32::WHITE && r.rect.center().distance(at) < 0.5 => Some(r.rect),
            _ => None,
        }).unwrap();
        assert_eq!(square.size(), Vec2::splat(7.0));
        assert!((square.left() - r.left() - 7.0).abs() < 0.1);
        assert!(h.output().shapes.iter().any(|c| matches!(&c.shape,
            egui::Shape::Text(t) if t.galley.text() == n.to_string() && r.contains(t.pos))));
        let to = on_screen(&h, p + P::new(3.0, -4.0));
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.hover_at(to);
        h.run_steps(2);
        assert!(h.state().ws.path_edit.drag.is_some());
        assert_eq!(tab(&h), None);
        h.drop_at(to);
        planned(&mut h);
        h.hover_at(Pos2::ZERO);
        h.run_steps(40);
        assert_eq!(tab(&h), None);
    }

    #[test]
    fn a_pause_over_another_point_shows_its_number_whatever_is_picked() {
        let (mut h, _) = studio();
        h.state_mut().run_action(Action::EditStitches);
        h.run_steps(3);
        let (s, k, p) = lone_point(&mut h);
        let at = on_screen(&h, p);
        let tabs = |h: &Harness<'_, Studio>| -> Vec<Rect> {
            h.output().shapes.iter().filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == Color32::from_rgb(0, 101, 216) => Some(r.rect),
                _ => None,
            }).collect()
        };
        // Another point of the object is picked (not the one under the pointer).
        let other = {
            let st = h.state_mut();
            let path = st.ws.editable_path(&mut st.ed).unwrap();
            let found = path.iter().enumerate().flat_map(|(s2, sp)| (0..sp.anchors.len()).map(move |k2| (s2, k2)))
                .find(|&o| o != (s, k) && st.ws.stitch_at(&st.ed, o).is_some_and(|(q, _)| q.dist(p) > 30.0));
            found.expect("a second numbered point")
        };
        h.state_mut().ws.path_edit.selected = vec![other];
        h.hover_at(Pos2::ZERO);
        h.run_steps(40);
        assert!(tabs(&h).is_empty(), "the picked point shows none");
        h.hover_at(at);
        h.run_steps(15);
        assert!(tabs(&h).is_empty(), "not at once");
        h.run_steps(25);
        let shown = tabs(&h);
        assert_eq!(shown.len(), 1, "the one paused over");
        assert!(shown[0].contains(at));
        let n = h.state().ws.stitch_at(&h.state().ed, (s, k)).unwrap().1;
        assert!(h.output().shapes.iter().any(|c| matches!(&c.shape,
            egui::Shape::Text(t) if t.galley.text() == n.to_string())));
        h.hover_at(Pos2::ZERO);
        h.run_steps(3);
        assert!(tabs(&h).is_empty());
    }

    #[test]
    fn a_later_colors_hover_and_panel_match_the_stitch_out() {
        let (mut h, _) = studio();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="40mm" viewBox="0 0 50 40">
            <rect width="40" height="40" fill="#000000"/>
            <path id="edge" d="M45 15 L45 20 L45 25" fill="none" stroke="#198874"/></svg>"##;
        let st = h.state_mut();
        assert!(!st.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        st.set_selection(&[1]);
        st.run_action(Action::Kind(Kind::Manual));
        st.ws.request_tool(Tool::Direct);
        st.request_fit();
        planned(&mut h);
        let p = points(&mut h)[0][1];
        let design = &h.state().ed.design;
        assert_eq!(design.per_shape[1], 3);
        let total = design.stitch_count();
        assert!(total > 1000);
        assert!(crate::stitch_bar::needle_point(design, total - 2).unwrap().0.dist(p) < 1e-6);
        let number = crate::widgets::fmt_int(total - 1);
        let at = on_screen(&h, p);
        h.hover_at(at);
        h.run_steps(45);
        assert!(h.output().shapes.iter().any(|c| matches!(&c.shape,
            egui::Shape::Text(t) if t.galley.text() == number)));
        click(&mut h, at);
        assert_eq!(h.state().stitch_header().unwrap().1,
            format!("{number} of {} stitches", crate::widgets::fmt_int(total)));
    }

    #[test]
    fn travel_counts_even_when_the_outline_skips_it_or_a_subpath_reverses() {
        let (mut h, _) = studio();
        for (kind, d, at, n) in [
            (Kind::Manual, "M0 0 L0.05 0", (0, 0), None),
            (Kind::Manual, "M0 0 L2 0 L2.2 0 L4 0", (0, 2), None),
            // Six manual points survive the minimum, plus three travel stitches.
            (Kind::Manual, "M0 0 L3 0 L3.05 0 L6 0 M16 0 L19 0 L22 0", (1, 2), Some(9)),
            (Kind::Run, "M0 0 L10 0 L20 0 M20 0 L10 0 L0 0", (1, 2), Some(19)),
            (Kind::Run, "M0 0 L20 0 M17.5 1 L20 1", (1, 1), Some(11)),
            (Kind::Run, "M0 0 L20 0 M0 2 L2 2 L2 1 L20 1", (1, 1), Some(20)),
        ] {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
                <path id="line" d="{d}" fill="none" stroke="#aa0000"/></svg>"##);
            let st = h.state_mut();
            assert!(!st.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
            st.set_selection(&[0]);
            st.run_action(Action::Kind(kind));
            st.ws.request_tool(Tool::Direct);
            planned(&mut h);
            h.state_mut().ws.path_edit.selected = vec![at];
            let st = h.state();
            assert_eq!(st.ws.picked_stitch(&st.ed), n, "{d}");
        }
    }
}

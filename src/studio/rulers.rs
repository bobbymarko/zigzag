//! Ruler strips and the canvas gestures they own. As in VectorCraft's
//! tools/src/rulerguide.rs, preview while dragging, edit once on release.
//! The pivot is part of a ZigZag guide and Shift turns it about that point.
use crate::app::{Studio, Tool};
use crate::canvas_input::CanvasInput;
use eframe::egui::{self, Align2, CursorIcon, FontId, Pos2, Rect, Stroke, Vec2};
use zigzag::document::Guide;
use zigzag::geom::P;
use zigzag::i18n::tr;

pub(crate) const STRIP: f32 = 22.0;

#[derive(Default)]
pub struct Rulers {
    drag: Option<Drag>,
    settings: Option<(usize, Guide, Guide)>,
    hot: Option<usize>,
}

#[derive(Clone, Copy)]
struct Drag {
    index: Option<usize>,
    original: Guide,
    preview: Guide,
    start: P,
    rotate: bool,
}

impl Studio {
    pub fn ruler_canvas(&self, outer: Rect) -> Rect {
        if self.ws.view_tools.rulers && outer.width().min(outer.height()) > 100. {
            Rect::from_min_max(outer.min + Vec2::splat(STRIP), outer.max)
        } else {
            outer
        }
    }

    fn change_guide(&mut self, index: Option<usize>, old: Guide, new: Option<Guide>) {
        if index.is_some() && new == Some(old) {
            return;
        }
        if let Some(i) = index
            && self.ed.doc.settings.guides.get(i) != Some(&old)
        {
            return;
        }
        if let Err(e) = self.structural(|d| {
            let guides = &mut d.settings.guides;
            match (index, new) {
                (Some(i), Some(g)) => guides[i] = g,
                (Some(i), None) => {
                    guides.remove(i);
                }
                (None, Some(g)) => guides.push(g),
                (None, None) => {}
            }
            Ok(())
        }) {
            self.ws.status = e.to_string();
        }
        self.rulers.hot = None;
    }

    /// Called before dispatch to drawing tools. Only a press that started
    /// on a ruler or guide can take the gesture away from a tool.
    pub fn ruler_input(&mut self, resp: &egui::Response, input: &mut CanvasInput, rect: Rect) {
        self.rulers.hot = None;
        let idle = || CanvasInput::idle(rect);
        if self.rulers.settings.is_some() {
            *input = idle();
            return;
        }
        if self.review.annotating || input.space_held || self.teach.acting() {
            self.rulers.drag = None;
            return;
        }
        let pos = input.interact.or(input.hover).or(input.latest);
        let Some(pos) = pos else {
            self.rulers.drag = None;
            return;
        };
        let p = self.ws.view.to_design(rect, pos);
        let strip = resp.rect.contains(pos) && !rect.contains(pos);
        let start = input.primary_pressed() && (input.down_on || input.hovered());
        let can_edit = !self.ws.view_tools.lock_guides && !self.ws.view_tools.hide_guides;
        if self.rulers.drag.is_none()
            && (start || input.hovered() || input.double_clicked())
            && (!input.primary_down() || start)
        {
            if strip {
                if start
                    && !self.ws.view_tools.lock_guides
                    && (pos.x >= rect.left() || pos.y >= rect.top())
                {
                    let guide = Guide {
                        origin: p,
                        angle: if pos.x < rect.left() { 90. } else { 0. },
                    };
                    self.rulers.drag = Some(Drag {
                        index: None,
                        original: guide,
                        preview: guide,
                        start: p,
                        rotate: false,
                    });
                }
                if input.hovered() {
                    let tip = if self.ws.view_tools.lock_guides {
                        tr("Unlock guides in View to create a guide")
                    } else {
                        tr("Drag onto the canvas to create a guide")
                    };
                    resp.clone().on_hover_text(tip);
                }
            } else if can_edit
                && self.ws.tool == Tool::Select
                && self.ws.drag.is_none()
                && self.ws.view_tools.stitch_edit.is_none()
            {
                let tol = 4.0 * 10. / self.ws.view.scale as f64;
                // An edge snapped to a guide has its handles beside it: they
                // come first. (Not the rotate zone, which is much larger.)
                let on_handle = self
                    .ws
                    .handle_at(&self.ed, rect, pos)
                    .is_some_and(|h| h != zigzag::editor::tools::layout::Handle::Rotate);
                let hit = self
                    .ed
                    .doc
                    .settings
                    .guides
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| !on_handle && g.offset(p).abs() <= tol)
                    .min_by(|(_, a), (_, b)| a.offset(p).abs().total_cmp(&b.offset(p).abs()));
                if let Some((i, &g)) = hit {
                    self.rulers.hot = Some(i);
                    if input.double_clicked() {
                        self.rulers.settings = Some((i, g, g));
                    } else if start {
                        self.rulers.drag = Some(Drag {
                            index: Some(i),
                            original: g,
                            preview: g,
                            start: p,
                            rotate: input.mods.shift,
                        });
                    } else if input.hovered() {
                        resp.clone().on_hover_text(tr(
                            "Drag to move · Shift-drag to rotate · Double-click for guide settings",
                        ));
                    }
                }
            }
        }

        if let Some(mut d) = self.rulers.drag.take() {
            if input.escape || (!input.primary_down() && !input.primary_released()) {
                *input = idle();
                return;
            }
            if input.decidedly_dragging || input.drag_stopped() || input.dragged() {
                if d.rotate {
                    let v = p - d.original.origin;
                    if v.len() > 1e-6 {
                        d.preview.angle = v.y.atan2(v.x).to_degrees().rem_euclid(180.);
                    }
                } else {
                    d.preview.origin = if d.index.is_none() {
                        p
                    } else {
                        d.original.origin + (p - d.start)
                    };
                    if self.ws.view_tools.grid && self.prefs.snap_to_grid {
                        self.tell_ws();
                        d.preview.origin = self.ws.snap_to_grid(d.preview.origin);
                    }
                }
            }
            if input.primary_released() || input.drag_stopped() {
                if input.double_clicked() {
                    if let Some(i) = d.index {
                        self.rulers.settings = Some((i, d.original, d.original));
                    }
                } else if rect.contains(pos) && d.preview != d.original {
                    self.ws.view_tools.hide_guides = false;
                    self.keep_view();
                    self.change_guide(d.index, d.original, Some(d.preview));
                } else if strip && d.index.is_some() && !d.rotate {
                    self.change_guide(d.index, d.original, None);
                }
            } else {
                self.rulers.drag = Some(d);
            }
            *input = idle();
        } else if self.rulers.hot.is_some() || (strip && !input.dragged() && !input.drag_stopped())
        {
            *input = idle();
        }
    }

    pub fn draw_rulers(
        &self,
        painter: &egui::Painter,
        outer: Rect,
        rect: Rect,
        pointer: Option<Pos2>,
    ) {
        let view = self.ws.view;
        let pal = crate::theme::pal(painter.ctx());
        let u = crate::units::current();
        let hot = self.rulers.hot;
        let drag = self.rulers.drag;
        if hot.is_some() || drag.is_some() {
            painter.ctx().set_cursor_icon(CursorIcon::Move);
        }
        if outer != rect {
            let top = Rect::from_min_max(outer.min, rect.right_top());
            let left = Rect::from_min_max(outer.min, rect.left_bottom());
            painter.rect_filled(top, 0., pal.toolbar);
            painter.rect_filled(left, 0., pal.toolbar);
            painter.hline(top.x_range(), top.bottom(), Stroke::new(1., pal.separator));
            painter.vline(left.right(), left.y_range(), Stroke::new(1., pal.separator));
            let font = FontId::proportional(10.);
            let (step, major) = crate::view_tools::grid_steps(&view);
            for (v, s, horizontal) in zigzag::editor::canvas::grid_lines(rect, &view, step) {
                let big = (v / major - (v / major).round()).abs() < 1e-6;
                let len = if big { 8. } else { 4. };
                let stroke = Stroke::new(1., if big { pal.text } else { pal.secondary });
                if horizontal {
                    painter.hline(rect.left() - len..=rect.left(), s, stroke);
                } else {
                    painter.vline(s, rect.top() - len..=rect.top(), stroke);
                }
                if big {
                    let text = u.number(u.amount(v));
                    if horizontal {
                        let galley = painter.layout_no_wrap(text, font.clone(), pal.text);
                        let at = Pos2::new(outer.left() + 1., s + galley.size().x / 2.);
                        painter.add(
                            egui::epaint::TextShape::new(at, galley, pal.text)
                                .with_angle(-std::f32::consts::FRAC_PI_2),
                        );
                    } else {
                        painter.text(
                            Pos2::new(s, outer.top() + 1.),
                            Align2::CENTER_TOP,
                            text,
                            font.clone(),
                            pal.text,
                        );
                    }
                }
            }
            if let Some(at) = pointer.filter(|p| rect.contains(*p)) {
                painter.vline(at.x, top.y_range(), Stroke::new(1., pal.accent));
                painter.hline(left.x_range(), at.y, Stroke::new(1., pal.accent));
            }
            let corner = Rect::from_min_max(outer.min, rect.min);
            painter.rect_filled(corner, 0., pal.header);
            painter.text(
                corner.center(),
                Align2::CENTER_CENTER,
                u.suffix(),
                font,
                pal.text,
            );
        }
        let painter = painter.with_clip_rect(rect);
        let low = view.to_design(rect, rect.min);
        let high = view.to_design(rect, rect.max);
        let draw = |g: Guide, active: bool| {
            if let Some(ends) = g.clipped(low, high) {
                let color = if active {
                    pal.accent
                } else {
                    egui::Color32::from_rgb(0, 166, 203)
                };
                painter.line_segment(
                    ends.map(|p| view.to_screen(rect, p)),
                    Stroke::new(if active { 2. } else { 1. }, color),
                );
                let center = view.to_screen(rect, g.origin);
                painter.circle_filled(center, if active { 4. } else { 2.5 }, color);
                painter.circle_stroke(
                    center,
                    if active { 4. } else { 2.5 },
                    Stroke::new(1., pal.toolbar),
                );
            }
        };
        if !self.ws.view_tools.hide_guides {
            for (i, &g) in self.ed.doc.settings.guides.iter().enumerate() {
                if drag.and_then(|d| d.index) == Some(i) {
                    continue;
                }
                if let Some((k, _, preview)) = self.rulers.settings
                    && k == i
                {
                    draw(preview, true);
                } else {
                    draw(g, hot == Some(i));
                }
            }
        }
        if let Some(d) = drag {
            draw(d.preview, true);
            let g = d.preview;
            let label = match g.angle.rem_euclid(180.) {
                0. => format!("Y  {}", u.fmt(g.origin.y)),
                90. => format!("X  {}", u.fmt(g.origin.x)),
                _ => format!("{:.1}°", g.angle),
            };
            if let Some(at) = pointer {
                let text = painter.layout_no_wrap(label, FontId::proportional(12.), pal.text);
                let size = text.size() + Vec2::new(12., 6.);
                let badge = Rect::from_min_size(
                    rect.clamp((at + Vec2::splat(12.)).min(rect.max - size)),
                    size,
                );
                painter.rect_filled(badge, 4., pal.header);
                painter.galley(badge.min + Vec2::new(6., 3.), text, pal.text);
            }
        }
    }

    pub fn guide_window(&mut self, ctx: &egui::Context) {
        let Some((i, old, mut g)) = self.rulers.settings.take() else {
            return;
        };
        let (mut ok, mut delete, mut cancel, mut open) = (false, false, false, true);
        let window = egui::Window::new(tr("Guide Settings"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .title_frame(crate::theme::title_frame(ctx));
        crate::dialog::opens(window, ctx, Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            egui::Grid::new("guide-fields")
                .spacing([16., 8.])
                .show(ui, |ui| {
                    for (label, coord) in [
                        (tr("Origin X"), &mut g.origin.x),
                        (tr("Origin Y"), &mut g.origin.y),
                    ] {
                        let id = ui.label(label).id;
                        let mut mm = *coord / 10.;
                        if ui
                            .add(crate::units::drag_mm(&mut mm, -100000.0..=100000.0, 0.1))
                            .labelled_by(id)
                            .changed()
                        {
                            *coord = mm * 10.;
                        }
                        ui.end_row();
                    }
                    let id = ui.label(tr("Angle")).id;
                    ui.add(
                        crate::units::drag(&mut g.angle)
                            .speed(0.5)
                            .suffix("°")
                            .range(-360.0..=360.0),
                    )
                    .labelled_by(id);
                    ui.end_row();
                });
            ui.separator();
            ui.horizontal(|ui| {
                delete = ui.button(tr("Delete Guide")).clicked();
                cancel = ui.button(tr("Cancel")).clicked();
                ok = crate::dialog::primary(ui, tr("OK"), true).clicked();
            });
        });
        if delete {
            self.change_guide(Some(i), old, None);
        } else if ok {
            self.change_guide(Some(i), old, Some(g));
        } else if open && !cancel && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.rulers.settings = Some((i, old, g));
        }
    }

    pub fn guide_window_open(&self) -> bool {
        self.rulers.settings.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    fn drag(h: &mut Harness<'_, Studio>, a: Pos2, b: Pos2) {
        h.hover_at(a);
        h.run_steps(2);
        h.drag_at(a);
        h.run_steps(1);
        h.hover_at(b);
        h.run_steps(2);
        h.drop_at(b);
        h.run_steps(2);
    }

    #[test]
    fn a_handle_beside_a_guide_resizes_the_object() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 400 400"><path id="a" fill="#123456" d="M100 100H300V300H100Z"/></svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1360., 900.))
            .with_step_dt(1. / 60.)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(10);
        let s = h.state_mut();
        s.ed.doc = zigzag::document::Document::from_svg(svg, "a", None).unwrap();
        let b = zigzag::svg::shapes_bounds(&s.ed.doc.shapes);
        let guide = Guide { origin: b.min, angle: 90. };
        s.ed.doc.settings.guides = vec![guide];
        s.ws.tool = Tool::Select;
        s.ed.select_index(Some(0));
        h.run_steps(5);
        let s = h.state();
        let edge = s.ws.view.to_screen(s.ws.canvas_rect, P::new(b.min.x, b.center().y));
        let on_handle = edge - Vec2::new(3., 0.);
        assert!(s.ws.handle_at(&s.ed, s.ws.canvas_rect, on_handle).is_some());
        drag(&mut h, on_handle, on_handle - Vec2::new(60., 0.));
        let s = h.state();
        assert_eq!(s.ed.doc.settings.guides, [guide]);
        assert!(zigzag::svg::shapes_bounds(&s.ed.doc.shapes).width() > b.width() + 1.);
        // Off the handles, the guide is still what's dragged.
        let clear = s.ws.view.to_screen(s.ws.canvas_rect, P::new(b.min.x, b.min.y - 60.));
        drag(&mut h, clear, clear + Vec2::new(50., 0.));
        assert_ne!(h.state().ed.doc.settings.guides, [guide]);
    }

    #[test]
    fn ruler_drag_move_rotate_settings_and_undo() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1360., 900.))
            .with_step_dt(1. / 60.)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(10);
        let rulers = crate::commands::Action::ToggleRulers;
        assert_eq!(h.state().action_checked(rulers), Some(false));
        let full = h.state().ws.canvas_rect;
        h.state_mut().run_action(rulers);
        h.run_steps(3);
        assert_eq!(h.state().action_checked(rulers), Some(true));
        let rect = h.state().ws.canvas_rect;
        assert_eq!(rect.min, full.min + Vec2::splat(STRIP));
        let a = rect.center() + Vec2::new(64., 35.);
        let b = rect.center() - Vec2::new(55., 25.);
        drag(&mut h, Pos2::new(a.x, rect.top() - 9.), a);
        drag(&mut h, Pos2::new(rect.left() - 9., b.y), b);
        let guides = &h.state().ed.doc.settings.guides;
        assert_eq!(guides.len(), 2);
        assert_eq!((guides[0].angle, guides[1].angle), (0., 90.));
        assert!(h.state().ed.doc.shapes.is_empty());
        let c = a + Vec2::new(0., 40.);
        drag(&mut h, a, c);
        let pivot = h.state().ed.doc.settings.guides[0].origin;
        assert!(h.state().ws.view.to_screen(rect, pivot).distance(c) < 0.1);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        let q = c + Vec2::new(50., 50.);
        drag(&mut h, c + Vec2::new(50., 0.), q);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        let turned = h.state().ed.doc.settings.guides[0];
        assert_eq!(turned.origin, pivot);
        assert!((turned.angle - 45.).abs() < 0.01, "{turned:?}");
        h.run_steps(30);
        for _ in 0..2 {
            h.drag_at(q);
            h.run_steps(1);
            h.drop_at(q);
            h.run_steps(2);
        }
        assert!(h.state().guide_window_open());
        h.get_by_label("Delete Guide").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.settings.guides.len(), 1);
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        assert_eq!(h.state().ed.doc.settings.guides[0], turned);
    }

    #[test]
    fn drawn_points_snap_to_angled_guides_and_crossings() {
        let mut s = Studio::with_file(None, None);
        let a = P::new(100., 150.);
        s.ed.doc.settings.guides = vec![
            Guide {
                origin: a,
                angle: 45.,
            },
            Guide {
                origin: a,
                angle: 90.,
            },
        ];
        s.ws.view.scale = 10.;
        s.tell_ws();
        s.ws.snap_targets(&s.ed, None, false);
        let near = a + P::new(1., 3.);
        assert!(s.ws.snap_point(near, None, false, &[]).dist(a) < 1e-6);
        let p = a + P::new(20., 24.);
        assert!(
            s.ws.snap_point(p, None, false, &[])
                .dist(a + P::new(22., 22.))
                < 1e-6
        );
        s.ws.view_tools.hide_guides = true;
        assert_eq!(s.ws.snap_point(near, None, false, &[]), near);
    }
}

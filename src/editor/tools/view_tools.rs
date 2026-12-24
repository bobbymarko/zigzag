//! What the view tools tool keeps between frames (moved from the studio's
//! `view_tools.rs`).

use crate::editor::tool::Tool;
use crate::geom::P;
use crate::editor::Editor;
use crate::editor::overlay::{Mark, Overlay};
use crate::editor::workspace::Workspace;
use crate::stitch::contour::{Follow, RingJoin};
use crate::i18n::tr;
use crate::tr;
use epaint::{Color32, Stroke};
use epaint::emath::{Pos2, Rect, Vec2};
use epaint::emath::Align2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PenMode {
    /// Closed → filled shape, open → running line.
    #[default]
    Shape,
    /// Closed outline sewn as satin, with the Angle tool next to direct it.
    Satin,
    /// Every click is a needle point.
    Manual,
}

/// A point of an object's, placed and dragged on the canvas: its start or
/// end (see `Params::start`), or a contour's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Start,
    End,
    /// Where on the outline a contour's rings are joined
    /// (`Params::join_at`).
    Join,
    /// What a contour's circles go round (`Params::middle`): shown once
    /// it's set, so an object is still dragged by its middle otherwise.
    Middle,
}

/// Give the object the marker `m` where `at` (design units) is, or on its
/// outline nearest there. False: it has no outline.
fn put_marker(s: &mut crate::svg::Shape, m: Marker, at: P) -> bool {
    if m == Marker::Middle {
        s.params.middle = Some(crate::design::contour_middle_from(s, at));
        return true;
    }
    let Some(t) = crate::design::outline_param(&s.geometry, at) else {
        return false;
    };
    match m {
        Marker::Start => s.params.start = Some(t),
        Marker::End => s.params.end = Some(t),
        Marker::Join => s.params.join_at = Some(t),
        Marker::Middle => {}
    }
    true
}

pub struct ViewTools {
    pub grid: bool,
    pub rulers: bool,
    pub hide_guides: bool,
    pub lock_guides: bool,
    /// View › Density Map and View › Sewing Order.
    pub density: bool,
    pub order_labels: bool,
    /// The next click on the canvas places this marker on the selected
    /// object (the Stitch panel's Start and End buttons).
    pub marker_pick: Option<Marker>,
    /// A marker being dragged along the selected object's outline.
    pub marker_drag: Option<Marker>,
    pub points: bool,
    /// Settings › General › Draw stitches on the GPU (off: egui's painter
    /// draws them).
    pub gpu_stitches: bool,
    pub measure: Option<(P, P)>,
    /// A Measure drag is under way.
    pub measuring: bool,
    /// The path being drawn with the pen.
    pub pen: Vec<crate::bezier::Anchor>,
    /// What the pen's mouse press is doing.
    pub pen_press: Option<crate::editor::tools::pen::PenPress>,
    /// The path being drawn when the press began, and where (a segment
    /// being bent is reshaped from these).
    pub pen_base: Vec<crate::bezier::Anchor>,
    pub pen_press_at: P,
    /// The press has moved far enough to be a drag.
    pub pen_moved: bool,
    /// Pointer position last frame (for Space-moving a point).
    pub pen_pointer: Option<P>,
    /// Continuing a selected path: (object uid, subpath, started from start).
    pub pen_continue: Option<(usize, usize, bool)>,
    pub pen_mode: PenMode,
    /// Which tool of the Pen's group the tool strip shows (Pen or Anchor Point).
    pub pen_slot: Tool,
    /// Which tool of the Brush's group the tool strip shows.
    pub brush_slot: Tool,
    /// And of the others: Direct Selection's (with the Lasso), the Shape
    /// Builder's (with the Knife), the Eyedropper's (with Measure).
    pub direct_slot: Tool,
    pub build_slot: Tool,
    pub sample_slot: Tool,
    /// And Type's (with Type on a Path).
    pub type_slot: Tool,
    /// The Knife, the Blob Brush and the Shape Builder.
    pub build: crate::editor::tools::build_tools::BuildTools,
    /// The path the Curvature tool is drawing.
    pub curve: crate::editor::tools::curvature::CurveDraw,
    /// The object whose stitches are being edited one by one (Stitch ›
    /// Edit Stitches), if any.
    pub stitch_edit: Option<crate::editor::tools::stitch_edit::StitchEdit>,
    /// The Lasso's loop as drawn so far (design units).
    pub lasso: Vec<P>,
    /// The Rotate tool: its reference point, and its window.
    pub rotate: crate::editor::tools::rotate::RotateState,
    pub stitch_view: crate::editor::tools::canvas::StitchView,
    /// The view Stitch Lines was turned on in: what turning it off goes
    /// back to.
    pub before_lines: crate::editor::tools::canvas::StitchView,
}

impl Default for ViewTools {
    fn default() -> Self {
        ViewTools {
            stitch_edit: None,
            grid: false,
            rulers: false,
            hide_guides: false,
            lock_guides: false,
            density: false,
            order_labels: false,
            marker_pick: None,
            marker_drag: None,
            points: false,
            gpu_stitches: true,
            measure: None,
            measuring: false,
            pen: Vec::new(),
            pen_press: None,
            pen_base: Vec::new(),
            pen_press_at: P::default(),
            pen_moved: false,
            pen_pointer: None,
            pen_continue: None,
            pen_mode: PenMode::default(),
            pen_slot: Tool::Pen,
            brush_slot: Tool::Brush,
            direct_slot: Tool::Direct,
            build_slot: Tool::ShapeBuilder,
            sample_slot: Tool::Eyedropper,
            type_slot: Tool::Text,
            build: Default::default(),
            curve: Default::default(),
            lasso: Vec::new(),
            rotate: Default::default(),
            stitch_view: Default::default(),
            before_lines: Default::default(),
        }
    }
}



impl Workspace {
    /// Where the selected object's markers are on screen.
    pub fn marker_positions(&self, ed: &Editor, rect: Rect) -> Vec<(Marker, Pos2)> {
        let Some(i) = ed.sel_index() else {
            return Vec::new();
        };
        let s = &ed.doc.shapes[i];
        let p = &s.params;
        let contour = p.kind == Some(crate::params::Kind::Contour) && matches!(s.geometry, crate::svg::Geometry::Fill { .. });
        let joined = contour && p.spiral != Some(true) && p.contour_rings() == RingJoin::Sewn;
        let middle = (contour && p.contour_follow() == Follow::Circle && p.middle.is_some())
            .then(|| crate::design::contour_middle(s))
            .flatten()
            .map(|at| (Marker::Middle, self.view.to_screen(rect, at)));
        [(Marker::Start, p.start), (Marker::End, p.end), (Marker::Join, p.join_at.filter(|_| joined))]
            .into_iter()
            .filter_map(|(m, t)| {
                let p = crate::design::outline_at(&s.geometry, t?)?;
                Some((m, self.view.to_screen(rect, p)))
            })
            .chain(middle)
            .collect()
    }

    /// The selected object's markers: placed by a click after the Stitch
    /// panel's button for one, and dragged (along the object's outline, but
    /// a contour's middle, which goes anywhere). True while the pointer is busy with one (the
    /// Select tool then leaves it alone).
    pub fn markers_canvas(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        rect: Rect,
    ) -> bool {
        let Some(i) = ed.sel_index() else {
            self.view_tools.marker_pick = None;
            self.view_tools.marker_drag = None;
            return false;
        };
        let view = self.view;
        let at = |pos: Option<Pos2>| pos.map(|pos| view.to_design(rect, pos));
        if let Some(m) = self.view_tools.marker_pick {
            if input.escape {
                self.view_tools.marker_pick = None;
                self.status = tr("Cancelled.").into();
                return true;
            }
            self.want_cursor(crate::editor::cursor::Glyph::Cross(None));
            if input.clicked() || input.drag_started_by(crate::editor::input::Button::Primary) {
                let pos = input.press_origin
                    .or(input.interact_pointer_pos());
                if let Some(q) = at(pos) {
                    put_marker(&mut ed.doc.shapes[i], m, q);
                }
                self.view_tools.marker_pick = None;
                self.status = match m {
                    Marker::Start => tr("Sewing starts there. Drag the marker to move it.").into(),
                    Marker::End => tr("Sewing ends there. Drag the marker to move it.").into(),
                    Marker::Join => tr("The rings are joined as near there as they can be. Drag the marker to move it.").into(),
                    Marker::Middle => tr("Drag the marker to move the center.").into(),
                };
            }
            return true;
        }
        if !matches!(self.tool, Tool::Select | Tool::Direct) {
            return false;
        }
        let mut positions = self.marker_positions(ed, rect);
        if self.tool == Tool::Direct {
            // (A start or end may lie on a point of the outline, which that
            // tool is there to move.)
            positions.retain(|(m, _)| matches!(m, Marker::Join | Marker::Middle));
        }
        let reach = self.grab_radius(8.0);
        let hit = |pos: Option<Pos2>| {
            let pos = pos?;
            positions
                .iter()
                .find(|(_, s)| s.distance(pos) <= reach)
                .map(|(m, _)| *m)
        };
        if input.drag_started_by(crate::editor::input::Button::Primary)
            && let Some(m) = hit(input.press_origin)
        {
            self.view_tools.marker_drag = Some(m);
        }
        if let Some(m) = self.view_tools.marker_drag {
            if input.dragged_by(crate::editor::input::Button::Primary) {
                if let Some(q) = at(input.interact_pointer_pos()) {
                    put_marker(&mut ed.doc.shapes[i], m, q);
                }
                self.system_cursor = Some(crate::editor::workspace::SystemCursor::Grabbing);
                self.repaint = true;
            }
            if input.drag_stopped() || !input.dragged_by(crate::editor::input::Button::Primary) {
                self.view_tools.marker_drag = None;
            }
            return true;
        }
        if hit(input.hover_pos()).is_some() {
            self.system_cursor = Some(crate::editor::workspace::SystemCursor::Grab);
            return true;
        }
        false
    }

    /// Draw the selected object's markers (and, while one is
    /// being placed, where it would land).
    pub fn draw_markers(&self, ed: &Editor, overlay: &mut Overlay, rect: Rect) {
        let p = self.look;
        let mut dot = |m: Marker, s: Pos2, ghost: bool| {
            let c = marker_color(m, &p);
            let c = if ghost { c.gamma_multiply(0.5) } else { c };
            if m == Marker::Middle {
                // A cross in a ring: what the circles go round.
                for (width, ink) in [(4.0, Color32::WHITE), (1.5, c)] {
                    overlay.circle_stroke(s, 5.5, Stroke::new(width, ink));
                    for d in [Vec2::new(9.0, 0.0), Vec2::new(0.0, 9.0)] {
                        overlay.line_segment([s - d, s + d], Stroke::new(width, ink));
                    }
                }
                return;
            }
            overlay.circle_filled(s, 5.5, Color32::WHITE);
            overlay.circle_filled(s, 4.0, c);
            if m == Marker::End {
                // A square inside: "stop".
                overlay.rect_filled(
                    Rect::from_center_size(s, Vec2::splat(3.0)),
                    0.0,
                    Color32::WHITE,
                );
            }
        };
        for (m, s) in self.marker_positions(ed, rect) {
            dot(m, s, false);
        }
        if let Some(m) = self.view_tools.marker_pick
            && let Some(i) = ed.sel_index()
            && let Some(pos) = self.window().pointer
            && rect.contains(pos)
        {
            let g = &ed.doc.shapes[i].geometry;
            if let Some(t) = crate::design::outline_param(g, self.view.to_design(rect, pos))
                && let Some(q) = crate::design::outline_at(g, t)
            {
                dot(m, self.view.to_screen(rect, q), true);
            }
        }
    }

    /// The Measure tool (I), as VectorCraft's: drag between two points to
    /// read the distance, angle, width and height. The ends snap to points,
    /// edges and the hoop (smart guides), or to the grid when it's showing;
    /// Shift keeps the line to 45° steps. The reading stays until the next
    /// drag (Escape clears it); the document isn't changed.
    pub fn measure_canvas(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) {
        // Cyan, as VectorCraft's: apart from the fill angle's yellow arrow.
        let accent = Color32::from_rgb(40, 200, 255);
        self.want_cursor(crate::editor::cursor::Glyph::Cross(Some(
            crate::editor::icon::Icon::Measure,
        )));
        let dragging = input.dragged_by(crate::editor::input::Button::Primary);
        self.snap_targets(ed, None, dragging);
        let shift = input.mods.shift;
        if input.drag_started_by(crate::editor::input::Button::Primary)
            && let Some(p) = input.press_origin
        {
            let a = self.snap_point(self.view.to_design(rect, p), None, false, &[]);
            self.view_tools.measure = Some((a, a));
            self.view_tools.measuring = true;
        }
        if dragging
            && self.view_tools.measuring
            && let (Some(p), Some((a, _))) = (input.interact_pointer_pos(), self.view_tools.measure)
        {
            let b = self.snap_point(self.view.to_design(rect, p), Some(a), shift, &[]);
            self.view_tools.measure = Some((a, b));
            self.repaint = true;
        } else if !dragging {
            self.view_tools.measuring = false;
            // Show where a measurement would start.
            if let Some(p) = input.hover_pos() {
                self.snap_point(self.view.to_design(rect, p), None, false, &[]);
            }
        }
        if input.escape {
            self.view_tools.measure = None;
        }
        let Some((a, b)) = self.view_tools.measure else {
            return;
        };
        if (b - a).len() < 1e-9 {
            return;
        }
        let (sa, sb) = (self.view.to_screen(rect, a), self.view.to_screen(rect, b));
        let halo = Color32::from_black_alpha(90);
        overlay.line_segment([sa, sb], Stroke::new(3.5, halo));
        overlay.line_segment([sa, sb], Stroke::new(1.5, accent));
        for s in [sa, sb] {
            overlay.circle_filled(s, 3.5, accent);
            overlay.circle_stroke(s, 3.5, Stroke::new(1.0, halo));
        }
        // The reading beside the far end, kept on the canvas.
        overlay.marks.push(Mark::Label {
            at: sb + Vec2::new(12.0, 12.0),
            anchor: Align2::LEFT_TOP,
            text: measure_text(a, b),
            size: 12.0,
            color: Color32::WHITE,
            fill: Color32::from_black_alpha(200),
            pad: Vec2::new(12.0, 8.0),
            radius: 5.0,
            keep_in: Some(rect.shrink(4.0)),
        });
    }
}

/// The start marker's green, the end marker's red, a contour's own in the
/// accent color.
pub fn marker_color(m: Marker, look: &crate::editor::overlay::Look) -> Color32 {
    match m {
        Marker::Start => Color32::from_rgb(52, 199, 89),
        Marker::End => look.error,
        Marker::Join | Marker::Middle => look.accent,
    }
}

/// What a measurement reads: distance, angle (degrees, counter-clockwise
/// from the right, as on a protractor) and the horizontal and vertical
/// distances, all in the current unit.
pub fn measure_text(a: P, b: P) -> String {
    let d = b - a;
    let u = crate::editor::units::current();
    let ang = (-d.y).atan2(d.x).to_degrees() + 0.0;
    // (D, W and H: distance, width and height, by their first letters.)
    tr!(
        "D  {distance}\nAngle  {angle}°\nW  {width}    H  {height}",
        distance = u.fmt(d.len()),
        angle = format!("{ang:.1}"),
        width = u.fmt(d.x.abs()),
        height = u.fmt(d.y.abs())
    )
}

impl Workspace {
    /// Reorder to sew each color in as few passes as layering allows.
    pub fn group_colors(&mut self, ed: &mut Editor) {
        // Just after a paste the last plan may still be for the empty
        // document. With Group threads on, it may already sew in groups
        // even though the layers themselves still need reordering.
        let before = ed.plan_is_current().then_some(ed.design.blocks.len());
        let order = crate::design::grouped_by_color(&ed.doc.shapes);
        let reordered = order.iter().enumerate().any(|(k, &i)| k != i);
        if reordered {
            // An edit like any other: one undo step, and unsaved.
            let _ = self.structural(ed, |d| {
                let shapes = std::mem::take(&mut d.shapes);
                let mut slots: Vec<Option<crate::svg::Shape>> =
                    shapes.into_iter().map(Some).collect();
                d.shapes = order
                    .iter()
                    .map(|&i| slots[i].take().expect("permutation"))
                    .collect();
                Ok(())
            });
        }
        self.replan(ed);
        let after = ed.design.blocks.len();
        if ed.planner.failed {
            return;
        }
        self.status = if let Some(before) = before.filter(|&n| after < n) {
            format!(
                "Color changes: {} → {}.",
                before.saturating_sub(1),
                after.saturating_sub(1)
            )
        } else if reordered {
            tr("Grouped layers by thread.").into()
        } else if !ed.doc.shapes.is_empty()
            && ed.doc.shapes.iter().enumerate().all(|(i, s)| {
                s.color == s.paint && ed.doc.original_thread(i).is_some_and(|t| t.color.is_none())
            })
        {
            tr("This file had no thread colors. Assign matching colors in Threads to group them.").into()
        } else {
            "Already in the fewest color changes the layering allows.".into()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::editor::{History, tools::layout::PasteAt};

    #[test]
    fn group_colors_reports_reordered_layers_after_a_paste() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <rect width="8" height="8" fill="red"/>
            <rect width="8" height="8" x="30" fill="blue"/>
            <rect width="8" height="8" x="60" fill="red"/>
        </svg>"#;
        let mut from = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        from.set_selection(&[0, 1, 2]);
        let mut ws = Workspace::default();
        let (frags, _) = ws.copy_selection(&mut from).unwrap();
        for planned in [false, true] {
            let mut ed = Editor::new(Document::empty());
            ws.paste_fragments(&mut ed, &frags, PasteAt::Offset, 1);
            if planned {
                ed.plan().unwrap();
                assert_eq!(ed.design.blocks.len(), 2);
            }
            let colors = |ed: &Editor| ed.doc.shapes.iter().map(|s| s.color).collect::<Vec<_>>();
            let (r, b) = ([255, 0, 0], [0, 0, 255]);
            assert_eq!(colors(&ed), [r, b, r]);
            ws.group_colors(&mut ed);
            assert_eq!(colors(&ed), [r, r, b]);
            assert_eq!(ws.status, tr("Grouped layers by thread."));
            assert_eq!(ed.design.blocks.len(), 2);
            assert!(ed.step(History::Undo));
            assert_eq!(colors(&ed), [r, b, r]);
        }
    }
}

impl Workspace {
    /// The drawing tools on the canvas this frame: the tool in hand takes
    /// its presses and drags and draws what it's part way through (the
    /// Selection tools and the rest are `canvas_tools`'). False: Space is
    /// held, and the view pans instead (what was under way is called off).
    pub fn drawing_tools(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) -> bool {
        // Space and a drag pans the view, whatever the tool: the tools that
        // act on a press or a drag sit that out. (The Pen moves the point
        // it's placing by Space; the Curvature tool goes on showing its
        // path, and takes no presses.)
        let panning = !input.keyboard_taken && input.space_held;
        if panning
            && matches!(
                self.tool,
                Tool::Brush
                    | Tool::Pencil
                    | Tool::Blob
                    | Tool::Knife
                    | Tool::Eraser
                    | Tool::Scissors
                    | Tool::ShapeBuilder
                    | Tool::PaintBucket
                    | Tool::Lasso
                    | Tool::Eyedropper
                    | Tool::Shape
                    | Tool::Measure
                    | Tool::Smooth
                    | Tool::PathEraser
                    | Tool::Join
            )
        {
            self.view_tools.lasso.clear();
            self.cancel_build();
            self.view_tools.measuring = false;
            self.brush.call_off();
            self.shapes.cancel();
            self.gesture = Default::default();
            return false;
        }
        match self.tool {
            Tool::Measure => self.measure_canvas(ed, input, overlay, rect),
            Tool::Eyedropper => self.eyedropper(ed, input, rect),
            Tool::Lasso => self.lasso_canvas(ed, input, overlay, rect),
            Tool::Curvature => self.curvature_canvas(ed, input, overlay, rect),
            Tool::Column => self.column(ed, input, rect, overlay),
            Tool::Knife => self.knife_canvas(ed, input, overlay, rect),
            Tool::Eraser => self.eraser_canvas(ed, input, overlay, rect),
            Tool::Scissors => self.scissors_canvas(ed, input, overlay, rect),
            Tool::Blob => self.blob_canvas(ed, input, overlay, rect),
            Tool::ShapeBuilder => self.builder_canvas(ed, input, overlay, rect),
            Tool::PaintBucket => self.bucket_canvas(ed, input, overlay, rect),
            Tool::Text | Tool::TypeOnPath => self.draw_path_to_type_on(ed, input, overlay, rect),
            Tool::Shape => self.shapes(ed, input, rect, overlay),
            Tool::Rotate => self.draw_rotate(ed, overlay, rect, input.interact_pointer_pos()),
            Tool::Brush => self.brush(ed, input, rect, overlay, false),
            Tool::Pencil => self.brush(ed, input, rect, overlay, true),
            Tool::Smooth | Tool::PathEraser | Tool::Join => self.cleanup_canvas(ed, input, overlay, rect),
            Tool::Pen => self.pen_canvas(ed, input, overlay, rect),
            _ => {}
        }
        true
    }
}

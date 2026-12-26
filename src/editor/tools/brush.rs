//! The Brush (B): paint a line freehand and it comes out as a smooth path,
//! sewn as a satin column at the width you choose, or as a running stitch.
//! The hand's wobble is taken out (Smoothness), sharp turns stay sharp, and
//! ending the stroke where it began closes it. After VectorCraft's
//! Paintbrush (see `bezier::fit_stroke`). Alt held as the stroke begins
//! paints it straight, and Shift keeps that to 45° steps, as the Knife's
//! straight cut does. Holding the pointer still at the end of a stroke
//! reads a standard shape in it (or keeps it smoothed), which dragging
//! still pressed resizes before letting go selects it in Direct Selection.

use crate::bezier::{self, BezPath};
use crate::editor::Editor;
use crate::editor::bars::{Bar, Change};
use crate::editor::cursor::Glyph;
use crate::editor::input::{Button, CanvasInput};
use crate::editor::overlay::Overlay;
use crate::editor::tool::Tool;
use crate::editor::view::View;
use crate::editor::workspace::Workspace;
use crate::editor::tools::sketch::{self, SketchKind};
use crate::geom::{P, scale_about};
use crate::i18n::tr;
use crate::params::Kind;
use crate::stitch::satin::SatinBrush;
use crate::tr;
use epaint::emath::{Pos2, Rect};
use epaint::{Color32, Shape, Stroke};

/// What the Angle of a flat or an oval brush is, where it's set (here and
/// in the Stitch panel).
pub fn angle_tip() -> &'static str {
    tr("How the brush's edge is held, like a calligraphy pen: 0° lying flat, 90° upright. Lines across the edge sew wide, lines along it narrow")
}

pub fn brush_name(brush: SatinBrush) -> &'static str {
    match brush {
        SatinBrush::Round => tr("Round"),
        SatinBrush::Flat => tr("Flat"),
        SatinBrush::Oval => tr("Oval"),
        SatinBrush::Tapered => tr("Tapered"),
    }
}

/// Preview the same width changes as the sewn column. Work in screen
/// points so a long stroke never needs resampling on every pointer move.
pub fn brush_preview(brush: SatinBrush, points: &[Pos2], width: f32, ink: Color32) -> Shape {
    brush_preview_turned(brush, 0.0, points, width, ink)
}

/// [`brush_preview`], the brush turned by `turn` degrees from the way it's
/// held (see `SatinBrush::turn_for`).
pub fn brush_preview_turned(brush: SatinBrush, turn: f64, points: &[Pos2], width: f32, ink: Color32) -> Shape {
    if points.len() < 2 {
        return Shape::Noop;
    }
    if brush == SatinBrush::Round {
        return Shape::line(points.to_vec(), Stroke::new(width, ink));
    }
    // Include the middle of a straight, two-point taper.
    let straight;
    let points = if brush == SatinBrush::Tapered && points.len() == 2 {
        straight = (0..=24)
            .map(|i| points[0].lerp(points[1], i as f32 / 24.))
            .collect::<Vec<_>>();
        &straight[..]
    } else {
        points
    };
    let len: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut d = 0.0;
    let mut mesh = epaint::Mesh::default();
    for (i, &p) in points.iter().enumerate() {
        let prev = points[i.saturating_sub(1)];
        let next = points[(i + 1).min(points.len() - 1)];
        let t = (next - prev).normalized();
        d += p.distance(prev);
        let ratio = brush.turned_width_factor(P::new(t.x as f64, t.y as f64), (d / len.max(0.01)) as f64, turn);
        let side = t.rot90() * (width * ratio as f32 * 0.5);
        mesh.colored_vertex(p + side, ink);
        mesh.colored_vertex(p - side, ink);
        if i > 0 {
            let j = (i as u32 - 1) * 2;
            mesh.add_triangle(j, j + 1, j + 2);
            mesh.add_triangle(j + 1, j + 3, j + 2);
        }
    }
    Shape::mesh(mesh)
}

pub struct BrushState {
    /// Satin or Run.
    pub kind: Kind,
    /// Passes over a running stitch.
    pub repeats: u32,
    /// Cross section of new satin strokes.
    pub nib: SatinBrush,
    /// The angle a flat or an oval brush's edge is held at for new strokes,
    /// degrees (see `SatinBrush::angle`): the brush's own until it's set.
    pub angle: f64,
    /// Satin column width (mm).
    pub width_mm: f64,
    /// 0–100: how much of the hand's wobble is smoothed away.
    pub smoothness: f64,
    /// 0–100: how far the Smooth tool may move a path to smooth it.
    pub smooth_tool: f64,
    /// The stroke being painted (design units).
    samples: Vec<P>,
    /// Begun with Alt held: a straight line from the press to the pointer.
    straight: bool,
    /// Holding the pointer still at the end of the stroke: a circle fills
    /// under it, then the stroke becomes a recognized shape (or its
    /// smoothed self), which moving the pointer still pressed resizes.
    gesture: Option<BrushGesture>,
}

/// How long (seconds) the pointer rests at the end of a stroke before the
/// progress ring starts to fill: a deliberate pause, not a slow hand.
const HOLD_ARM: f64 = 0.18;
/// How long (seconds) the ring then takes to fill, before the stroke
/// becomes its shape.
const HOLD_FILL: f64 = 0.55;
/// How long (seconds) the pointer must be held still altogether.
const HOLD_TIME: f64 = HOLD_ARM + HOLD_FILL;
/// How far (screen points) the pointer may drift from where it came to
/// rest and still count as still: a hand's or pen's small wobble.
const HOLD_SLOP: f32 = 1.5;

struct BrushGesture {
    /// Where the pointer came to rest, if it has.
    rest_pos: Pos2,
    /// When the pointer came to rest, if it has.
    hold_since: Option<f64>,
    /// The shape the stroke became, once the hold completed.
    shape: Option<GestureShape>,
}

/// A stroke turned into a shape at the end of the hold, and how the
/// pointer has dragged it since: a shape scales about its middle, a
/// straight line follows the pointer with its end.
struct GestureShape {
    base: BezPath,
    center: P,
    /// Pointer distance from the center when the hold completed.
    ref_dist: f64,
    scale: f64,
    closed: bool,
    /// `sketch::recognize` read a standard shape (only then does finishing
    /// hand it to Direct Selection).
    recognized: bool,
    /// A straight line's fixed start and the end the pointer moves.
    line: Option<(P, P)>,
}

impl GestureShape {
    fn path(&self) -> BezPath {
        if let Some((start, end)) = self.line {
            return bezier::line(start, end);
        }
        if (self.scale - 1.0).abs() < 1e-9 {
            return self.base.clone();
        }
        bezier::transform(&self.base, scale_about(self.center, self.scale, self.scale))
    }

    fn resize(&mut self, at: P) {
        if let Some((_, end)) = &mut self.line {
            *end = at;
            return;
        }
        let d = at.dist(self.center);
        self.scale = (d / self.ref_dist).clamp(0.05, 20.0);
    }
}

impl BrushState {
    /// Whether a brush stroke is currently being painted.
    pub fn active(&self) -> bool {
        !self.samples.is_empty() || self.gesture.is_some()
    }

    /// Drop the stroke being painted (or smoothed, or erased), nothing
    /// drawn.
    pub fn call_off(&mut self) {
        self.samples.clear();
        self.gesture = None;
    }
}

impl Default for BrushState {
    fn default() -> Self {
        BrushState {
            kind: Kind::Satin,
            repeats: 1,
            nib: SatinBrush::Round,
            angle: FLAT_ANGLE,
            width_mm: 2.0,
            smoothness: SMOOTHNESS,
            smooth_tool: SMOOTHNESS,
            samples: Vec::new(),
            straight: false,
            gesture: None,
        }
    }
}

/// The angle a flat brush is held at to begin with: an italic pen's.
const FLAT_ANGLE: f64 = 45.0;

/// What the Brush's and the Smooth tool's smoothness start as.
pub(crate) const SMOOTHNESS: f64 = 50.0;

/// How much of the hand's wobble the Pencil takes out (0–100).
const PENCIL_SMOOTHNESS: f64 = 50.0;

impl BrushState {
    /// The fitting tolerance (screen points) and relaxation passes for the
    /// smoothness setting.
    fn fidelity(&self, pencil: bool) -> (f64, usize) {
        // (The Pencil has no settings: a filled shape, half smoothed; the
        // stitch type, set after, is what it sews.)
        let s = if pencil { PENCIL_SMOOTHNESS } else { self.smoothness }.clamp(0.0, 100.0) / 100.0;
        (0.6 + 7.4 * s, (s * 4.0).round() as usize)
    }
    /// The stroke `samples` with no hook where the hand pressed or let go
    /// (`bezier::settle_ends`). Not one drawn straight: that's two points.
    fn settled(&self, samples: &[P], px: f64) -> Vec<P> {
        if self.straight {
            return samples.to_vec();
        }
        bezier::settle_ends(samples, self.fidelity(false).0 / px, px)
    }
    /// How far the brush chosen is turned from the way it's held, for the
    /// angle it's set to (none for a brush without an edge).
    fn turn(&self) -> f64 {
        self.nib.turn_for(self.angle).unwrap_or(0.0)
    }
    /// How wide the line sews (mm): the satin width, or a run's thin line.
    fn sewn_width(&self) -> f64 {
        if self.kind == Kind::Satin {
            self.width_mm
        } else {
            0.5
        }
    }

    /// The stroke the hold completed as a shape to preview and resize:
    /// the standard shape it was read as, or (when none was) the stroke
    /// fitted and smoothed as the tool would have sewn it.
    fn gesture_shape(&self, samples: &[P], at: P, px: f64, pencil: bool) -> Option<GestureShape> {
        if samples.len() < 2 {
            return None;
        }
        let length: f64 = samples.windows(2).map(|w| w[0].dist(w[1])).sum();
        if length * px < 4.0 {
            return None;
        }
        let (path, closed, recognized) = if let Some(sk) = sketch::recognize(samples, px) {
            let closed = !matches!(sk.kind, SketchKind::Line);
            (sk.path, closed, true)
        } else if pencil {
            let (tol_pt, passes) = self.fidelity(true);
            let mut sp = bezier::fit_stroke(samples, tol_pt / px, passes, true)?;
            sp.closed = true;
            if sp.anchors.len() < 3 && !sp.anchors.iter().any(|a| a.has_handles()) {
                return None;
            }
            (vec![sp], true, false)
        } else {
            let (tol_pt, passes) = self.fidelity(false);
            let tol = tol_pt / px;
            let closed = samples.len() > 8
                && samples[0].dist(samples[samples.len() - 1]) * px < 10.0
                && length * px > 60.0;
            let sp = if closed {
                bezier::fit_stroke(samples, tol, passes, true)?
            } else {
                let settled = self.settled(samples, px);
                bezier::fit_stroke(&settled, tol, passes, false)?
            };
            (vec![sp], closed, false)
        };
        let bounds = bezier::bounds(&path);
        if bounds.is_empty() {
            return None;
        }
        let center = bounds.center();
        let size = bounds.width().max(bounds.height());
        let ref_dist = at.dist(center).max((size * 0.05).max(1.0));
        let line = if !closed
            && path.len() == 1
            && let Some(sp) = path.first()
            && sp.anchors.len() == 2
            && !sp.anchors.iter().any(|a| a.has_handles())
        {
            Some((sp.anchors[0].p, sp.anchors[1].p))
        } else {
            None
        };
        Some(GestureShape {
            base: path,
            center,
            ref_dist,
            scale: 1.0,
            closed,
            recognized,
            line,
        })
    }
}

impl Workspace {
    /// The Brush (or, `pencil`, the Pencil) on the canvas `rect`: what it
    /// paints drawn into `overlay`.
    pub fn brush(&mut self, ed: &mut Editor, input: &CanvasInput, rect: Rect, overlay: &mut Overlay, pencil: bool) {
        let px = self.view.scale as f64 / 10.0; // screen points per design unit
        let radius = if pencil { 0.75 } else { (self.brush.sewn_width() * 10.0 * px / 2.0) as f32 };
        self.want_cursor(Glyph::Brush(radius.max(1.5)));
        let color = ed.new_shape_color();
        let ink = Color32::from_rgb(color[0], color[1], color[2]);
        let (alt, shift) = (input.mods.alt, input.mods.shift);
        if input.drag_started_by(Button::Primary)
            && let Some(at) = input.press_origin
        {
            self.brush.samples = vec![self.view.to_design(rect, at)];
            self.brush.straight = alt;
            self.brush.gesture = Some(BrushGesture {
                rest_pos: at,
                hold_since: None,
                shape: None,
            });
        }
        if !self.brush.samples.is_empty()
            && input.dragged_by(Button::Primary)
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            if self.brush.gesture.as_ref().is_some_and(|g| g.shape.is_some()) {
                // The shape is up: dragging still pressed scales it about
                // its middle, by how far the pointer is from there now
                // against how far it was when the hold completed (a
                // straight line instead follows the pointer with its end).
                if let Some(g) = &mut self.brush.gesture
                    && let Some(shape) = &mut g.shape
                {
                    shape.resize(q);
                }
                self.repaint = true;
            } else if self.brush.straight {
                // From the press straight to the pointer.
                let b = &mut self.brush;
                let from = b.samples[0];
                b.samples.truncate(1);
                b.samples.push(if shift { bezier::constrain_45(from, q) } else { q });
                if let Some(g) = &mut b.gesture {
                    g.rest_pos = pos;
                    g.hold_since = None;
                }
                self.repaint = true;
            } else {
                let b = &mut self.brush;
                let moved = {
                    let g = b.gesture.get_or_insert(BrushGesture {
                        rest_pos: pos,
                        hold_since: None,
                        shape: None,
                    });
                    let moved = pos.distance(g.rest_pos) > HOLD_SLOP;
                    if moved {
                        g.rest_pos = pos;
                    }
                    moved
                };
                if moved {
                    if b.samples.last().is_none_or(|l| l.dist(q) * px >= 0.75) {
                        b.samples.push(q);
                    }
                    if let Some(g) = &mut b.gesture {
                        g.hold_since = None;
                    }
                    self.repaint = true;
                } else {
                    let since = if let Some(g) = &mut b.gesture {
                        *g.hold_since.get_or_insert(input.time)
                    } else {
                        input.time
                    };
                    if input.time - since >= HOLD_TIME {
                        let length: f64 = b.samples.windows(2).map(|w| w[0].dist(w[1])).sum();
                        if b.samples.len() >= 2 && length * px >= 4.0 {
                            let shape = b.gesture_shape(&b.samples, q, px, pencil);
                            if let Some(g) = &mut b.gesture {
                                if shape.is_some() {
                                    g.shape = shape;
                                    g.hold_since = None;
                                } else {
                                    g.hold_since = Some(input.time);
                                }
                            }
                        }
                    }
                    // While the circle is filling, draw another frame.
                    if b.gesture.as_ref().is_some_and(|g| g.shape.is_none() && g.hold_since.is_some()) {
                        self.repaint = true;
                    }
                }
            }
        }
        let hold_progress = self.brush.gesture.as_ref().and_then(|g| {
            if g.shape.is_none() {
                g.hold_since.and_then(|since| {
                    let elapsed = input.time - since;
                    (elapsed >= HOLD_ARM).then(|| ((elapsed - HOLD_ARM) / HOLD_FILL).clamp(0.0, 1.0) as f32)
                })
            } else {
                None
            }
        });
        if let Some(path) = self
            .brush
            .gesture
            .as_ref()
            .and_then(|g| g.shape.as_ref())
            .map(GestureShape::path)
        {
            draw_gesture_path(self.view, rect, &path, overlay, self.look.accent);
        } else if self.brush.samples.len() > 1 {
            // The stroke so far, at the width it will sew.
            let samples = &self.brush.samples;
            let settled = if pencil { samples.clone() } else { self.brush.settled(samples, px) };
            let pts: Vec<Pos2> = settled.iter().map(|&p| self.view.to_screen(rect, p)).collect();
            let nib = if !pencil && self.brush.kind == Kind::Satin {
                self.brush.nib
            } else {
                SatinBrush::Round
            };
            overlay.add(brush_preview_turned(
                nib,
                self.brush.turn(),
                &pts,
                (radius * 2.0).max(1.5),
                ink.gamma_multiply(0.55),
            ));
            overlay.add(Shape::line(
                pts,
                Stroke::new(1.0, Color32::from_rgb(40, 140, 255)),
            ));
        }
        if let Some(frac) = hold_progress
            && let Some(at) = input.interact_pointer_pos()
        {
            draw_hold_ring(overlay, at, frac, self.look.accent);
        }
        if input.drag_stopped() {
            let samples = std::mem::take(&mut self.brush.samples);
            let shape = self.brush.gesture.take().and_then(|g| g.shape);
            if let Some(shape) = shape {
                self.finish_gesture(ed, &shape, pencil);
            } else if pencil {
                self.finish_pencil(ed, &samples, px);
            } else {
                self.finish_brush(ed, &samples, px);
            }
        } else if !input.dragged_by(Button::Primary) {
            self.brush.call_off();
        }
        self.hint(if pencil {
            tr("Draw a shape freehand: it's smoothed and filled, closed if you don't close it · hold at the end to recognize a shape · Alt for a straight line")
        } else {
            tr("Paint a line: it's smoothed and sewn as satin (or a run) · end where you began to close it · hold at the end to recognize a shape · Alt for a straight line (Shift: 45° steps)")
        });
    }

    /// Commit the shape a completed hold made, select it, and hand it to
    /// Direct Selection to edit points or resize with its box's handles.
    fn finish_gesture(&mut self, ed: &mut Editor, shape: &GestureShape, pencil: bool) {
        let path = shape.path();
        if path.is_empty() {
            return;
        }
        let made = if pencil {
            let fill = shape.closed;
            if fill
                && path
                    .first()
                    .is_some_and(|sp| sp.anchors.len() < 3 && !sp.anchors.iter().any(|a| a.has_handles()))
            {
                self.status = tr("Draw round a shape to fill it.").into();
                false
            } else {
                self.add_pencil_path(ed, &path, fill)
            }
        } else {
            let n = path.first().map_or(0, |sp| sp.anchors.len());
            self.add_brush_path(ed, &path, shape.closed, n)
        };
        if made {
            if shape.recognized {
                if let Some(uid) = ed.sel_index().map(|i| ed.doc.shapes[i].uid) {
                    self.brush_return = Some((if pencil { Tool::Pencil } else { Tool::Brush }, uid));
                }
                self.request_tool(Tool::Direct);
            }
            self.repaint = true;
        }
    }

    /// Fit the painted samples and add the line.
    fn finish_brush(&mut self, ed: &mut Editor, samples: &[P], px: f64) {
        if samples.len() < 2 {
            return;
        }
        let length: f64 = samples.windows(2).map(|w| w[0].dist(w[1])).sum();
        if length * px < 4.0 {
            return; // a click, not a stroke
        }
        let (tol_pt, passes) = self.brush.fidelity(false);
        let tol = tol_pt / px;
        // Ending on the start (on screen) closes it.
        let closed = !self.brush.straight
            && samples.len() > 8
            && samples[0].dist(samples[samples.len() - 1]) * px < 10.0
            && length * px > 60.0;
        let sp = if self.brush.straight {
            bezier::line(samples[0], samples[samples.len() - 1]).remove(0)
        } else {
            // (One that closes has no ends to settle.)
            let samples = if closed { samples.to_vec() } else { self.brush.settled(samples, px) };
            let Some(sp) = bezier::fit_stroke(&samples, tol, passes, closed) else {
                return;
            };
            sp
        };
        let n = sp.anchors.len();
        let path = vec![sp];
        self.add_brush_path(ed, &path, closed, n);
    }

    /// Add `path` as a painted stroke with the Brush's chosen kind, width
    /// and nib, select it, and say what was painted. True if it was added.
    fn add_brush_path(&mut self, ed: &mut Editor, path: &BezPath, closed: bool, n: usize) -> bool {
        let repeats = self.brush.repeats;
        let (nib, turn) = (self.brush.nib, self.brush.turn());
        let (kind, width) = (self.brush.kind, self.brush.sewn_width());
        let color = ed.new_shape_color();
        let mut idx = 0;
        match self.edit(ed, |d| {
            idx = d.add_drawing_stroke(path, color, kind, width)?;
            if kind == Kind::Run {
                d.shapes[idx].params.repeats = Some(repeats);
            } else {
                let p = &mut d.shapes[idx].params;
                p.satin_brush = (nib != SatinBrush::Round).then_some(nib);
                p.satin_brush_turn = (turn != 0.0).then_some(turn);
                // A closed drawing is a fill in the SVG. Sew its edge.
                if closed {
                    p.border = Some(true);
                    p.width = Some(width);
                }
            }
            Ok(())
        }) {
            Ok(()) => {
                ed.set_selection(&[idx]);
                let width = format!("{width:.1}");
                self.status = match (kind, closed) {
                    (Kind::Satin, false) => tr!(
                        "Painted a satin line {width} mm wide ({n} points).",
                        width = width,
                        n = n
                    ),
                    (Kind::Satin, true) => tr!(
                        "Painted a closed satin line {width} mm wide ({n} points).",
                        width = width,
                        n = n
                    ),
                    (_, false) => tr!("Painted a running-stitch line ({n} points).", n = n),
                    (_, true) => tr!("Painted a closed running-stitch line ({n} points).", n = n),
                };
                true
            }
            Err(e) => {
                self.status = tr!("Couldn't add the line: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    /// Fit the Pencil's samples and add the shape, filled (a straight line,
    /// which can't be, sews as a run).
    fn finish_pencil(&mut self, ed: &mut Editor, samples: &[P], px: f64) {
        if samples.len() < 2 {
            return;
        }
        let length: f64 = samples.windows(2).map(|w| w[0].dist(w[1])).sum();
        if length * px < 4.0 {
            return; // a tap, not a stroke
        }
        let fill = !self.brush.straight;
        let (tol_pt, passes) = self.brush.fidelity(true);
        let tol = tol_pt / px;
        // Filled: always closed. A line: closed when it ends where it began.
        let closed = fill
            || (!self.brush.straight
                && samples.len() > 8
                && samples[0].dist(samples[samples.len() - 1]) * px < 10.0
                && length * px > 60.0);
        let sp = if self.brush.straight {
            bezier::line(samples[0], samples[samples.len() - 1]).remove(0)
        } else {
            let Some(mut sp) = bezier::fit_stroke(samples, tol, passes, closed) else {
                return;
            };
            sp.closed = closed;
            sp
        };
        if fill && sp.anchors.len() < 3 && !sp.anchors.iter().any(|a| a.has_handles()) {
            self.status = tr("Draw round a shape to fill it.").into();
            return;
        }
        let path = vec![sp];
        self.add_pencil_path(ed, &path, fill);
    }

    /// Add `path` as the Pencil drew it: filled when `fill`, else a
    /// running stitch. Selects it and says what was drawn. True if it was
    /// added.
    fn add_pencil_path(&mut self, ed: &mut Editor, path: &BezPath, fill: bool) -> bool {
        let color = ed.new_shape_color();
        let kind = if fill { Kind::Fill } else { Kind::Run };
        let mut idx = 0;
        match self.edit(ed, |d| {
            idx = d.add_drawing_stroke(path, color, kind, 0.5)?;
            Ok(())
        }) {
            Ok(()) => {
                ed.set_selection(&[idx]);
                self.status = if fill {
                    tr("Drew a filled shape.").into()
                } else {
                    tr("Drew a running-stitch line.").into()
                };
                true
            }
            Err(e) => {
                self.status = tr!("Couldn't add the line: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    /// The Brush's bar: how the line sews, its width (satin), and how
    /// smooth.
    pub fn brush_bar(&self) -> Bar {
        use crate::editor::bars::{Item, Number, Unit};
        let b = &self.brush;
        let mut items = vec![Item::Words {
            id: "kind",
            options: vec![tr("Satin").into(), tr("Run").into()],
            chosen: usize::from(b.kind != Kind::Satin),
        }];
        if b.kind == Kind::Satin {
            use crate::editor::bars::{MenuIcon, MenuOption};
            items.push(Item::Menu {
                id: "nib",
                name: tr("Brush style").into(),
                label: brush_name(b.nib).into(),
                options: SatinBrush::ALL
                    .into_iter()
                    .map(|nib| MenuOption {
                        name: brush_name(nib).into(),
                        icon: MenuIcon::Brush(nib),
                    })
                    .collect(),
                chosen: SatinBrush::ALL.iter().position(|&nib| nib == b.nib),
            });
            // (A flat or an oval brush has an edge to hold: a calligraphy
            // pen's angle.)
            if b.nib.axis().is_some() {
                items.push(Item::Number(Number {
                    id: "angle",
                    label: tr("Angle").into(),
                    value: b.angle,
                    range: (0.0, 179.0),
                    speed: 1.0,
                    unit: Unit::Degrees,
                    tip: Some(angle_tip().into()),
                    name: None,
                    late: false,
                }));
            }
            items.push(Item::Number(Number {
                id: "width",
                label: tr("Width").into(),
                value: b.width_mm,
                range: (0.5, 8.0),
                speed: 0.05,
                unit: Unit::Mm,
                tip: Some(tr!("Satin column width. Keep it under {limit}.", limit = crate::editor::units::fmt_mm(7.0))),
                name: None,
                late: false,
            }));
        } else {
            items.push(Item::Words {
                id: "passes",
                options: vec![tr("Single").into(), tr("Double").into(), tr("Triple").into()],
                chosen: b.repeats.saturating_sub(1) as usize,
            });
        }
        items.push(Item::Slider {
            id: "smoothness",
            label: tr("Smoothness").into(),
            value: b.smoothness,
            home: SMOOTHNESS,
            range: (0.0, 100.0),
            tip: tr("How much of the hand's wobble is taken out").into(),
        });
        Bar { id: "brush", items }
    }

    pub fn set_brush_option(&mut self, change: &Change) {
        match *change {
            Change::Choose("kind", k) => {
                self.brush.kind = if k == 0 { Kind::Satin } else { Kind::Run }
            }
            Change::Choose("nib", k) if k < SatinBrush::ALL.len() => {
                let nib = SatinBrush::ALL[k];
                // (Another brush, held its own way to begin with.)
                if nib != self.brush.nib {
                    self.brush.angle = nib.angle(0.0).unwrap_or(FLAT_ANGLE);
                }
                self.brush.nib = nib;
            }
            Change::Set("angle", v) if v.is_finite() => self.brush.angle = v.clamp(0.0, 179.0),
            Change::Choose("passes", k) if k < 3 => self.brush.repeats = k as u32 + 1,
            Change::Set("width", v) if v.is_finite() => self.brush.width_mm = v.clamp(0.5, 8.0),
            Change::Set("smoothness", v) if v.is_finite() => self.brush.smoothness = v.clamp(0.0, 100.0),
            _ => {}
        }
    }
}

/// The points of `path` on screen, one polyline per subpath run (the
/// gesture's shape is a single subpath).
fn screen_path(view: View, rect: Rect, path: &BezPath) -> Vec<Pos2> {
    let mut pts: Vec<Pos2> = Vec::new();
    for sp in path {
        for (a, b) in sp.segments() {
            let c = sp.cubic(a, b);
            let reach = (view.to_screen(rect, c[0]) - view.to_screen(rect, c[1])).length()
                + (view.to_screen(rect, c[1]) - view.to_screen(rect, c[2])).length()
                + (view.to_screen(rect, c[2]) - view.to_screen(rect, c[3])).length();
            let straight = c[1] == c[0] && c[2] == c[3];
            let n = if straight {
                1
            } else {
                ((reach / 6.0).ceil() as usize).clamp(2, 32)
            };
            let skip = usize::from(!pts.is_empty());
            pts.extend(
                bezier::sample(&c, n)
                    .into_iter()
                    .skip(skip)
                    .map(|p| view.to_screen(rect, p)),
            );
        }
    }
    pts
}

/// Draw the shape the hold gesture made, over the stroke it replaces.
fn draw_gesture_path(view: View, rect: Rect, path: &BezPath, overlay: &mut Overlay, accent: Color32) {
    let pts = screen_path(view, rect, path);
    if pts.len() < 2 {
        return;
    }
    overlay.add(Shape::line(
        pts.clone(),
        Stroke::new(4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 220)),
    ));
    overlay.add(Shape::line(pts, Stroke::new(2.0, accent)));
}

/// The circular progress under the pointer while a hold is filling, and
/// the ring it fills.
fn draw_hold_ring(overlay: &mut Overlay, at: Pos2, frac: f32, accent: Color32) {
    const R: f32 = 16.0;
    overlay.circle_stroke(at, R, Stroke::new(4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 60)));
    overlay.circle_stroke(at, R, Stroke::new(3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 220)));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.001 {
        return;
    }
    let n = (28.0 * frac).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * frac * k as f32 / n as f32;
            Pos2::new(at.x + a.cos() * R, at.y + a.sin() * R)
        })
        .collect();
    overlay.add(Shape::line(pts, Stroke::new(3.0, accent)));
}

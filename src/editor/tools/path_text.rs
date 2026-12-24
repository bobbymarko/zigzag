//! Text on a path: the Type on a Path tool, and the brackets that set
//! where along its path the text has its room. Selected, with the
//! Selection or Direct Selection tool, it shows a start, a center and an
//! end bracket. Dragging the start or the end one moves that end; dragging
//! the center one slides the text along the path and, across the path,
//! flips it to the other side (with Cmd or Ctrl held it only slides). Each
//! drag is one undo step. After VectorCraft's `crates/tools/src/pathtype.rs`
//! (MIT OR Apache-2.0).

use crate::editor::Editor;
use crate::editor::overlay::Overlay;
use crate::editor::workspace::Workspace;
use crate::i18n::tr;
use epaint::{Shape, Stroke};
use epaint::emath::{Pos2, Rect, Vec2};
use crate::editor::tool::Tool;
use crate::bezier::Measured;
use crate::document::TextSpec;
use crate::geom::{Affine, P, affine_apply, affine_inv};

/// How far a bracket reaches (points): up from the path on the letters'
/// side, down across it, and its foot along the path, into the room.
pub const UP: f32 = 14.0;
pub const DOWN: f32 = 4.0;
pub const FOOT: f32 = 4.0;
/// How far past the path the center bracket goes before the text flips.
pub const FLIP: f32 = 6.0;
/// How near a press is to take a bracket, and how far it goes to move it.
pub const HIT: f32 = 8.0;
pub const MOVE: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Start,
    Center,
    End,
}

impl Bracket {
    /// The first is taken where they're as near: all the way round a
    /// closed path, both ends are where it starts.
    const ALL: [Bracket; 3] = [Bracket::Center, Bracket::Start, Bracket::End];
}

/// A text's brackets, as it was when they were looked for.
#[derive(Clone)]
pub struct Brackets {
    pub uid: usize,
    pub spec: TextSpec,
    pub path: Measured,
    pub span: (f64, f64),
    /// From the path's own units to the design's.
    pub frame: Affine,
    pub back: Affine,
}

impl Brackets {
    pub fn at(&self, b: Bracket) -> f64 {
        match b {
            Bracket::Start => self.span.0,
            Bracket::Center => (self.span.0 + self.span.1) / 2.0,
            Bracket::End => self.span.1,
        }
    }

    /// On screen, the point `f` of the way along the path, the way the
    /// path goes there, and the way the letters stand.
    pub fn stand(&self, s: &Workspace, rect: Rect, f: f64) -> (Pos2, Vec2, Vec2) {
        let (p, dir) = self.path.at(f);
        let to = |q: P| s.view.to_screen(rect, affine_apply(self.frame, q));
        let at = to(p);
        let way = |d: P| (to(p + d * 10.0) - at).normalized();
        (at, way(dir), way(P::new(dir.y, -dir.x)))
    }

    /// The lines bracket `b` is drawn with, on screen.
    pub fn lines(&self, s: &Workspace, rect: Rect, b: Bracket) -> Vec<[Pos2; 2]> {
        let (at, dir, up) = self.stand(s, rect, self.at(b));
        let top = at + up * UP;
        let mut lines = vec![[at - up * DOWN, top]];
        match b {
            Bracket::Center => {}
            Bracket::Start => lines.push([top, top + dir * FOOT]),
            Bracket::End => lines.push([top, top - dir * FOOT]),
        }
        lines
    }

    /// The bracket nearest `pos`, if one's within reach.
    pub fn hit(&self, s: &Workspace, rect: Rect, pos: Pos2, reach: f32) -> Option<Bracket> {
        let far = |[a, b]: [Pos2; 2]| {
            let ab = b - a;
            let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            pos.distance(a + ab * t)
        };
        Bracket::ALL
            .into_iter()
            .map(|b| {
                let d = self.lines(s, rect, b).into_iter().map(far).fold(f32::INFINITY, f32::min);
                (b, d)
            })
            .filter(|x| x.1 <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }

    /// How far along the path the place nearest `pos` is.
    pub fn along(&self, s: &Workspace, rect: Rect, pos: Pos2) -> f64 {
        self.path.nearest(affine_apply(self.back, s.view.to_design(rect, pos)))
    }
}

/// A bracket in hand.
pub struct BracketDrag {
    pub brackets: Brackets,
    pub which: Bracket,
    pub from: Pos2,
    /// Where along the path the press was.
    pub grab: f64,
    pub moving: bool,
    /// The text's been changed (and an undo step made for it).
    pub changed: bool,
    /// The text last asked for, whether or not it could be set: the same
    /// again (the pointer held still, or where no letter fits) isn't set
    /// again. (What the document reads back is rounded, so it's never
    /// quite what was asked for.)
    pub last: Option<TextSpec>,
}

impl BracketDrag {
    /// The text with the bracket brought to the pointer, at `u` along the
    /// path; `across` it, it's on its other side.
    pub fn text(&self, u: f64, across: bool) -> TextSpec {
        let b = &self.brackets;
        let closed = b.path.closed;
        let (s, e) = b.span;
        let mut spec = b.spec.clone();
        let round = closed && e - s >= 1.0 - 1e-6;
        // (With no end set, the room is to the end of the path still.)
        let to_the_end = !closed
            && spec.path_end.is_none()
            && spec.align == crate::document::Align::Left;
        match self.which {
            Bracket::Start if to_the_end => spec.path_offset = u,
            Bracket::Start if round => spec.set_path_span((u, u + 1.0), closed),
            Bracket::Start if closed => spec.set_path_span((u, u + (e - u).rem_euclid(1.0)), closed),
            Bracket::Start => spec.set_path_span((u.min(e), e), closed),
            Bracket::End if closed => spec.set_path_span((s, s + (u - s).rem_euclid(1.0)), closed),
            Bracket::End => spec.set_path_span((s, u.max(s)), closed),
            Bracket::Center => {
                let d = u - self.grab;
                if closed {
                    // (The short way round.)
                    let d = d - d.round();
                    spec.set_path_span((s + d, e + d), closed);
                } else if to_the_end {
                    spec.path_offset = (s + d).clamp(0.0, 1.0);
                } else {
                    // (As long as it was, to either end of the path.)
                    let d = d.clamp(-s, (1.0 - e).max(-s));
                    spec.set_path_span((s + d, e + d), closed);
                }
                if across {
                    spec.flip_path();
                }
            }
        }
        spec
    }
}

impl Workspace {
    /// The brackets of the one selected object, if it's text on a path (a
    /// single line of one).
    pub fn path_brackets(&self, ed: &Editor) -> Option<Brackets> {
        if !matches!(self.tool, Tool::Select | Tool::Direct) || self.drag.is_some() {
            return None;
        }
        let i = ed.sel_index().filter(|_| ed.sel_indices().len() == 1)?;
        if !ed.doc.is_lettering(i) || !ed.free(i) {
            return None;
        }
        let spec = ed.doc.lettering(i)?;
        let path = spec.measured_path()?;
        let frame = ed.doc.text_frame(i)?;
        Some(Brackets {
            uid: ed.doc.shapes[i].uid,
            span: spec.path_span(path.closed),
            path,
            back: affine_inv(frame)?,
            frame,
            spec,
        })
    }

    /// The selected text's brackets, dragged. True when the pointer is
    /// one's this frame, and the tool leaves it alone.
    pub fn path_text_canvas(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        rect: Rect,
    ) -> bool {
        if let Some(mut d) = self.bracket.take() {
            let i = ed.doc.shapes.iter().position(|s| s.uid == d.brackets.uid);
            let (Some(i), true) = (i, input.primary_down()) else {
                if d.changed {
                    ed.stable = ed.doc.clone();
                }
                return true;
            };
            if let Some(pos) = input.interact_pointer_pos() {
                d.moving |= pos.distance(d.from) >= MOVE;
                if d.moving {
                    let u = d.brackets.along(self, rect, pos);
                    let (at, _, up) = d.brackets.stand(self, rect, u);
                    let only_slide = input.mods.command;
                    let across = !only_slide && (pos - at).dot(up) < -FLIP;
                    let spec = d.text(u, across);
                    // (Where no letter fits, or an open path's room is closed
                    // to zero, it stays as it was. The first change is the
                    // undo step, which the rest join.)
                    let zero_open = !d.brackets.path.closed
                        && spec.path_end.is_some()
                        && {
                            let (s, e) = spec.path_span(false);
                            e - s <= 1e-6
                        };
                    let again = d.last.as_ref() == Some(&spec);
                    if !zero_open
                        && !again
                        && ed.doc.lettering(i).as_ref() != Some(&spec)
                        && ed.doc.set_lettering(i, d.last.insert(spec)).is_ok()
                    {
                        if !std::mem::replace(&mut d.changed, true) {
                            self.push_undo(ed, ed.stable.clone());
                            ed.clear_redo();
                        }
                        self.text_changed = true;
                        ed.planner.expect_slow();
                        ed.dirty = true;
                        ed.modified = true;
                    }
                }
            }
            self.bracket_hot = Some(d.which);
            self.bracket = Some(d);
            self.repaint = true;
            self.system_cursor = Some(crate::editor::workspace::SystemCursor::Grabbing);
            return true;
        }
        self.bracket_hot = None;
        let pressed = input.drag_started_by(crate::editor::input::Button::Primary);
        let pos = if pressed {
            input.press_origin.or(input.interact_pointer_pos())
        } else {
            input.hover_pos()
        };
        let Some(pos) = pos else {
            return false;
        };
        let Some(brackets) = self.path_brackets(ed) else {
            return false;
        };
        let reach = self.grab_radius(HIT);
        let Some(which) = brackets.hit(self, rect, pos, reach) else {
            return false;
        };
        self.bracket_hot = Some(which);
        self.system_cursor = Some(crate::editor::workspace::SystemCursor::Grab);
        if pressed {
            let grab = brackets.along(self, rect, pos);
            self.bracket =
                Some(BracketDrag { brackets, which, from: pos, grab, moving: false, changed: false, last: None });
        }
        true
    }

    /// Let go of a bracket, its text back where it was before it was
    /// dragged; and of an appliqué's distance, its outline back as it was.
    pub fn call_off_bracket(&mut self, ed: &mut Editor) {
        self.take_around(ed);
        if self.bracket.take().is_some_and(|d| d.changed) {
            ed.doc = ed.stable.clone();
            ed.undo.pop();
            ed.dirty = true;
        }
    }

    /// Draw the selected text's path and its brackets.
    pub fn draw_path_brackets(&self, ed: &Editor, overlay: &mut Overlay, rect: Rect) {
        let Some(b) = self.path_brackets(ed) else {
            return;
        };
        let accent = self.look.accent;
        let line = b
            .path
            .points()
            .into_iter()
            .map(|q| self.view.to_screen(rect, affine_apply(b.frame, q)))
            .collect();
        overlay.add(Shape::line(line, Stroke::new(1.0, accent.gamma_multiply(0.6))));
        for which in Bracket::ALL {
            let w = if self.bracket_hot == Some(which) { 2.5 } else { 1.5 };
            for l in b.lines(self, rect, which) {
                overlay.line_segment(l, Stroke::new(w, accent));
            }
        }
    }

    /// The object whose outline is at `p`, to put text on. (Not one that's
    /// only under `p` inside it: a background isn't a path to click.)
    pub fn path_at(&self, ed: &Editor, p: P, tol: f64) -> Option<usize> {
        let inside = ed.scope().is_none();
        crate::editor::hit::outline_hit_where(&ed.doc.shapes, p, tol, |i| {
            (inside || ed.in_scope(i)) && ed.free(i) && !ed.doc.is_lettering(i)
        })
        .map(|i| ed.shape_of(i))
    }

    /// The open line at `p`, for the Type tool to put text along, as
    /// Illustrator's and VectorCraft's do. The line's taken from what's
    /// sewn, so it's one that's meant: its own middle that's clicked (not
    /// anywhere on a wide satin), in plain view, and nothing else's. (A
    /// closed shape's edge is the Type on a Path tool's, and so is a
    /// shape's outline; a satin's rails are the satin.)
    pub fn open_line_at(&self, ed: &Editor, p: P, tol: f64) -> Option<usize> {
        use crate::svg::Geometry;
        let shapes = &ed.doc.shapes;
        let inside = ed.scope().is_none();
        let i = (0..shapes.len()).rev().find(|&i| {
            let Geometry::Stroke { lines, .. } = &shapes[i].geometry else {
                return false;
            };
            // (Of several lines, the nearest is the one that's typed on.
            // Each one's box first.)
            let near = lines.iter().filter_map(|(l, closed)| {
                let mut b = crate::geom::Bounds::empty();
                l.iter().for_each(|&q| b.add(q));
                let close = l.len() > 1
                    && p.x >= b.min.x - tol
                    && p.x <= b.max.x + tol
                    && p.y >= b.min.y - tol
                    && p.y <= b.max.y + tol;
                close
                    .then(|| (crate::editor::hit::dist_to_polyline(l, *closed, p), *closed))
                    .filter(|d| d.0 <= tol)
            });
            near.min_by(|a, b| a.0.total_cmp(&b.0)).is_some_and(|(_, closed)| !closed)
                && (inside || ed.in_scope(i))
                && ed.free(i)
                && ed.shape_of(i) == i
                && !ed.doc.is_lettering(i)
                && !crate::editor::hit::is_two_rails(&shapes[i])
        })?;
        // (Under something that's sewn, even locked, it can't be seen.)
        let covered = crate::editor::hit::hit_test_where(shapes, p, 0.0, |j| {
            j > i
                && !shapes[j].params.hidden()
                && shapes[j].params.kind != Some(crate::params::Kind::Skip)
        });
        // (Text there is edited: curved text's box can have its path in it.)
        (covered.is_none() && ed.text_at(p, tol).is_none()).then_some(i)
    }

    /// The path a click at `p` with the type tool in hand puts text along,
    /// whatever's selected. `plain` (Option held): with the Type tool, none.
    pub fn path_to_type_on(&self, ed: &Editor, p: P, tol: f64, plain: bool) -> Option<usize> {
        if self.tool == crate::editor::tool::Tool::TypeOnPath {
            self.path_at(ed, p, tol)
        } else if plain {
            None
        } else {
            self.open_line_at(ed, p, tol)
        }
    }

    /// Light up the path a click with the type tool in hand would take.
    pub fn draw_path_to_type_on(
        &self,
        ed: &Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) {
        if self.window().typing {
            return;
        }
        let Some(pos) = input.hover_pos() else {
            return;
        };
        let plain = input.mods.alt;
        let p = self.view.to_design(rect, pos);
        let Some(i) = self.path_to_type_on(ed, p, self.snap_tol(), plain) else {
            return;
        };
        let stroke = Stroke::new(2.0, self.look.accent);
        let mut draw = |pts: &[P], closed: bool| {
            let pts: Vec<_> = pts.iter().map(|&q| self.view.to_screen(rect, q)).collect();
            overlay.add(if closed {
                crate::editor::overlay::loop_line(pts, stroke)
            } else {
                Shape::line(pts, stroke)
            });
        };
        match &ed.doc.shapes[i].geometry {
            crate::svg::Geometry::Fill { rings, .. } => rings.iter().for_each(|r| draw(r, true)),
            crate::svg::Geometry::Stroke { lines, .. } => {
                lines.iter().for_each(|(l, closed)| draw(l, *closed))
            }
        }
    }

    /// Set `spec` up to go on object `i`'s path, starting at `p` (all the
    /// way round it, if it's closed). Where the text goes: the middle of
    /// the path, which the path in it is relative to. Of several lines, the
    /// path is the nearest.
    pub fn start_on_path(&self, ed: &Editor, spec: &mut TextSpec, i: usize, p: P) -> Option<P> {
        let whole = ed.doc.edit_path(i).ok()?;
        let (sp, m, at) = whole
            .into_iter()
            .filter_map(|sp| {
                let m = Measured::new(&sp)?;
                let at = m.nearest(p);
                Some((sp, m, at))
            })
            .min_by(|a, b| a.1.at(a.2).0.dist(p).total_cmp(&b.1.at(b.2).0.dist(p)))?;
        let path = vec![sp];
        let c = crate::bezier::bounds(&path).center();
        spec.path = Some(crate::bezier::transform(
            &path,
            crate::geom::translation(P::default() - c),
        ));
        spec.arc_mm = 0.0;
        spec.align = crate::document::Align::Left;
        spec.path_flip = false;
        spec.path_offset = at;
        spec.path_end = m.closed.then_some(at);
        Some(c)
    }

    /// With the Type on a Path tool, nothing to type on was clicked.
    pub fn no_path_there(&mut self) {
        self.status = tr("Click a path, or a shape's edge, to put text along it.").into();
    }
}

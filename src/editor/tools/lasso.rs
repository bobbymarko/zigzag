//! The Lasso (Q): draw a loop, and what it goes round is selected. After
//! VectorCraft's (and Illustrator's), where it selects anchor points:
//!
//! - A point is caught when it's inside the loop (which closes straight
//!   back to where it began); an object when any of its points is.
//! - A plain loop selects what it catches and lets go of the rest; Shift
//!   adds to the selection; Alt takes away from it. A click that isn't a
//!   loop deselects everything (with Shift or Alt, nothing).
//! - One object caught in part is selected with just those points
//!   selected, for Direct Selection (A) to move: the points stay selected
//!   going between the two tools. Points are selected in one object at a
//!   time here, so several objects caught are selected whole.
//!
//! Direct Selection's box (a drag from empty canvas) goes by the same
//! rules, but picks points first: see `finish_point_box`.
//!
//! Locked and hidden objects aren't caught, nor anything outside the
//! group that's been entered.

use crate::editor::Editor;
use crate::editor::cursor::Glyph;
use crate::editor::icon::Icon;
use crate::editor::overlay::Overlay;
use crate::editor::workspace::Workspace;
use epaint::{Color32, Shape, Stroke};
use epaint::emath::{Pos2, Rect};
use crate::bezier::AnchorRef;
use crate::geom::{FillRule, P, point_inside};
use crate::svg::Geometry;

/// How a loop changes the selection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Set,
    Add,
    Subtract,
}

impl Mode {
    /// The one the keys held ask for: Shift adds, Alt takes away.
    pub fn of(input: &crate::editor::input::CanvasInput) -> Self {
        if input.mods.alt {
            Mode::Subtract
        } else if input.mods.shift {
            Mode::Add
        } else {
            Mode::Set
        }
    }
}

/// How much of an object is selected.
#[derive(Clone, PartialEq, Debug)]
pub enum Part {
    Whole,
    Points(Vec<AnchorRef>),
}

/// An object the loop caught: its index, the points inside the loop, and
/// how many points it has (none: it has no points to select one by one,
/// and is caught whole).
pub struct Caught {
    index: usize,
    points: Vec<AnchorRef>,
    of: usize,
}

impl Caught {
    pub fn part(&self) -> Part {
        if self.points.len() >= self.of {
            Part::Whole
        } else {
            Part::Points(self.points.clone())
        }
    }
}

impl Workspace {
    /// Canvas input and drawing for the Lasso.
    pub fn lasso_canvas(
        &mut self,
        ed: &mut Editor,
        input: &crate::editor::input::CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
    ) {
        self.want_cursor(Glyph::Cross(Some(Icon::Lasso)));
        let px = self.view.scale as f64 / 10.0; // screen points per design unit
        if input.drag_started_by(crate::editor::input::Button::Primary)
            && let Some(at) = input.press_origin
        {
            self.view_tools.lasso = vec![self.view.to_design(rect, at)];
        }
        let held = input.dragged_by(crate::editor::input::Button::Primary);
        if held
            && !self.view_tools.lasso.is_empty()
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            if self
                .view_tools
                .lasso
                .last()
                .is_none_or(|l| l.dist(q) * px >= 1.0)
            {
                self.view_tools.lasso.push(q);
            }
            self.repaint = true;
        }
        // The loop so far: open, as it will close straight back.
        if self.view_tools.lasso.len() > 1 {
            let pts: Vec<Pos2> = self
                .view_tools
                .lasso
                .iter()
                .map(|&p| self.view.to_screen(rect, p))
                .collect();
            overlay.add(Shape::line(
                pts.clone(),
                Stroke::new(2.5, Color32::from_white_alpha(150)),
            ));
            overlay.extend(Shape::dashed_line(
                &pts,
                Stroke::new(1.0, Color32::from_gray(0x40)),
                4.0,
                3.0,
            ));
        }
        let mode = Mode::of(input);
        if input.drag_stopped() {
            let drawn = std::mem::take(&mut self.view_tools.lasso);
            if drawn.len() >= 3 {
                self.finish_lasso(ed, &drawn, mode);
            } else if !drawn.is_empty() {
                self.lasso_click(ed, mode);
            }
        } else if input.clicked() {
            self.lasso_click(ed, mode);
        } else if !held {
            // (Let go off the canvas, or the tool left mid-loop.)
            self.view_tools.lasso.clear();
        }
        self.hint("Draw a loop round points or objects to select them · Shift adds · Alt takes away",
        );
    }

    /// A click that isn't a loop: everything deselected, unless adding or
    /// taking away (then nothing).
    pub fn lasso_click(&mut self, ed: &mut Editor, mode: Mode) {
        if self.lasso_needle_points(ed, &[], mode) {
            return;
        }
        if mode == Mode::Set {
            ed.set_selection(&[]);
            self.path_edit.selected.clear();
        }
    }

    /// What the loop catches: each object that can be selected with a
    /// point inside it.
    pub fn lasso_catch(&self, ed: &Editor, drawn: &[P]) -> Vec<Caught> {
        let ring = [drawn.to_vec()];
        let inside = |p: P| point_inside(&ring, FillRule::EvenOdd, p);
        let paths = ed.doc.all_edit_paths();
        (0..ed.doc.shapes.len())
            .filter(|&i| ed.in_scope(i) && ed.free(i))
            // (A shape and its outline are one element with one set of
            // points: caught as the shape, as a click on either is.)
            .filter(|&i| ed.shape_of(i) == i)
            .filter_map(|i| match paths.get(i).and_then(Option::as_ref) {
                Some(path) if ed.doc.lettering(i).is_none() => {
                    let of = path.iter().map(|sp| sp.anchors.len()).sum();
                    let points: Vec<AnchorRef> = path
                        .iter()
                        .enumerate()
                        .flat_map(|(s, sp)| {
                            sp.anchors
                                .iter()
                                .enumerate()
                                .filter(|(_, a)| inside(a.p))
                                .map(move |(k, _)| (s, k))
                        })
                        .collect();
                    (!points.is_empty()).then_some(Caught {
                        index: i,
                        points,
                        of,
                    })
                }
                // Text, and anything else not edited point by point: its
                // outline as it's drawn, and it's caught whole.
                _ => {
                    let any = match &ed.doc.shapes[i].geometry {
                        Geometry::Fill { rings, .. } => rings.iter().flatten().any(|&p| inside(p)),
                        Geometry::Stroke { lines, .. } => {
                            lines.iter().flat_map(|(l, _)| l).any(|&p| inside(p))
                        }
                    };
                    any.then_some(Caught {
                        index: i,
                        points: Vec::new(),
                        of: 0,
                    })
                }
            })
            .collect()
    }

    /// The loop drawn: select by it.
    /// While an object's stitches are being edited, the loop picks among
    /// its needle points (a click that isn't a loop: none of them), and
    /// the object stays the one selected. False when no stitches are
    /// being edited.
    pub fn lasso_needle_points(&mut self, ed: &mut Editor, drawn: &[P], mode: Mode) -> bool {
        if self.stitch_edit_index(ed).is_none() {
            return false;
        }
        let Some(path) = self.editable_path(ed) else {
            return true;
        };
        let ring = [drawn.to_vec()];
        let caught: std::collections::HashSet<AnchorRef> = if drawn.len() < 3 {
            Default::default()
        } else {
            path.iter()
                .enumerate()
                .flat_map(|(s, sp)| {
                    let ring = &ring;
                    sp.anchors
                        .iter()
                        .enumerate()
                        .filter(move |(_, a)| point_inside(ring, FillRule::EvenOdd, a.p))
                        .map(move |(k, _)| (s, k))
                })
                .collect()
        };
        let sel = &mut self.path_edit.selected;
        match mode {
            Mode::Set => {
                *sel = caught.into_iter().collect();
                sel.sort_unstable();
            }
            Mode::Add => {
                let had: std::collections::HashSet<AnchorRef> = sel.iter().copied().collect();
                let mut more: Vec<AnchorRef> = caught.into_iter().filter(|r| !had.contains(r)).collect();
                more.sort_unstable();
                sel.extend(more);
            }
            Mode::Subtract => sel.retain(|r| !caught.contains(r)),
        }
        let n = self.path_edit.selected.len();
        self.status = crate::trn!(
            "{n} needle point selected.",
            "{n} needle points selected.",
            n = n
        );
        true
    }

    pub fn finish_lasso(&mut self, ed: &mut Editor, drawn: &[P], mode: Mode) {
        if self.lasso_needle_points(ed, drawn, mode) {
            return;
        }
        let caught = self.lasso_catch(ed, drawn);
        self.select_caught(ed, &caught, mode);
    }

    /// Direct Selection's box, from corner `a` to corner `b`: a loop with
    /// four corners, but for points first. With one object selected, a box
    /// round any of its points picks among those and leaves the other
    /// objects be. Anywhere else it selects as the Lasso does. An object
    /// caught on its own with every point keeps them all picked.
    pub fn finish_point_box(&mut self, ed: &mut Editor, a: P, b: P, mode: Mode) {
        let drawn = [a, P::new(b.x, a.y), b, P::new(a.x, b.y)];
        if self.lasso_needle_points(ed, &drawn, mode) {
            return;
        }
        let caught = self.lasso_catch(ed, &drawn);
        if let [i] = ed.sel_indices()[..]
            && let Some(c) = caught.iter().find(|c| c.index == ed.shape_of(i) && !c.points.is_empty())
        {
            let uid = ed.doc.shapes[i].uid;
            if self.path_edit.points_of != Some(uid) {
                self.path_edit.selected.clear();
                self.path_edit.points_of = Some(uid);
            }
            // (Taking away with none picked: from all of them, as the Lasso
            // does with an object selected whole.)
            if mode == Mode::Subtract && self.path_edit.selected.is_empty() {
                let path = ed.doc.edit_path(c.index).unwrap_or_default();
                self.path_edit.selected = path
                    .iter()
                    .enumerate()
                    .flat_map(|(s, sp)| (0..sp.anchors.len()).map(move |k| (s, k)))
                    .collect();
            }
            let had: std::collections::HashSet<AnchorRef> = self.path_edit.selected.iter().copied().collect();
            let sel = &mut self.path_edit.selected;
            match mode {
                Mode::Set => *sel = c.points.clone(),
                Mode::Add => sel.extend(c.points.iter().filter(|r| !had.contains(r))),
                Mode::Subtract => sel.retain(|r| !c.points.contains(r)),
            }
            self.say_points(ed, i);
            return;
        }
        self.select_caught(ed, &caught, mode);
        if mode != Mode::Subtract
            && let [i] = ed.sel_indices()[..]
            && let Some(c) = caught.iter().find(|c| c.index == i && !c.points.is_empty())
        {
            self.path_edit.points_of = Some(ed.doc.shapes[i].uid);
            self.path_edit.selected = c.points.clone();
            self.say_points(ed, i);
        }
    }

    /// Say how many of object `i`'s points are selected.
    fn say_points(&mut self, ed: &Editor, i: usize) {
        self.status = crate::trn!(
            "{n} point of {object} selected.",
            "{n} points of {object} selected.",
            n = self.path_edit.selected.len(),
            object = ed.doc.shapes[i].label
        );
    }

    /// Select what a loop caught.
    fn select_caught(&mut self, ed: &mut Editor, caught: &[Caught], mode: Mode) {
        // The selection as it is: each object whole, but the one whose
        // points are selected.
        let before = ed.sel_indices();
        let pointed = (before.len() == 1 && !self.path_edit.selected.is_empty())
            .then(|| before[0])
            .filter(|&i| self.path_edit.points_of == Some(ed.doc.shapes[i].uid));
        let mut now: Vec<(usize, Part)> = match mode {
            Mode::Set => Vec::new(),
            _ => before
                .iter()
                .map(|&i| {
                    let part = if pointed == Some(i) {
                        Part::Points(self.path_edit.selected.clone())
                    } else {
                        Part::Whole
                    };
                    (i, part)
                })
                .collect(),
        };
        for c in caught {
            let at = now.iter().position(|(i, _)| *i == c.index);
            match (mode, at) {
                (Mode::Set | Mode::Add, None) => now.push((c.index, c.part())),
                (Mode::Set | Mode::Add, Some(k)) => {
                    if let Part::Points(have) = &mut now[k].1 {
                        let mut seen: std::collections::HashSet<AnchorRef> =
                            have.iter().copied().collect();
                        for &a in &c.points {
                            if seen.insert(a) {
                                have.push(a);
                            }
                        }
                        if have.len() >= c.of {
                            now[k].1 = Part::Whole;
                        }
                    }
                }
                (Mode::Subtract, None) => {}
                (Mode::Subtract, Some(k)) => {
                    let drop_set: std::collections::HashSet<AnchorRef> =
                        c.points.iter().copied().collect();
                    let left: Vec<AnchorRef> = match &now[k].1 {
                        // (An object with no points of its own goes whole.)
                        Part::Whole if c.of == 0 => Vec::new(),
                        Part::Whole => {
                            let path = ed.doc.edit_path(c.index).unwrap_or_default();
                            path.iter()
                                .enumerate()
                                .flat_map(|(s, sp)| (0..sp.anchors.len()).map(move |k| (s, k)))
                                .filter(|a| !drop_set.contains(a))
                                .collect()
                        }
                        Part::Points(have) => have
                            .iter()
                            .copied()
                            .filter(|a| !drop_set.contains(a))
                            .collect(),
                    };
                    if left.is_empty() {
                        now.remove(k);
                    } else {
                        now[k].1 = Part::Points(left);
                    }
                }
            }
        }
        let objects: Vec<usize> = now.iter().map(|(i, _)| *i).collect();
        ed.set_selection(&objects);
        self.path_edit.selected.clear();
        match now.as_slice() {
            // One object, in part: its points.
            [(i, Part::Points(points))] => {
                self.path_edit.points_of = Some(ed.doc.shapes[*i].uid);
                self.path_edit.selected = points.clone();
                self.say_points(ed, *i);
            }
            [] => self.status = crate::i18n::tr("Nothing selected.").into(),
            all => {
                self.status = crate::trn!("{n} object selected.", "{n} objects selected.", n = all.len())
            }
        }
    }
}

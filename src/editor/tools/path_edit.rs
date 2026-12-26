//! What the path edit tool keeps between frames (moved from the studio's
//! `path_edit.rs`).

use crate::bezier::{self, AnchorRef, BezPath, LiveCorners, SubPath};
use crate::tr;
use crate::editor::tool::Tool;
use crate::geom::P;
use crate::svg::Geometry;
use epaint::emath::{Pos2, Rect, Vec2};
use std::sync::Arc;
use crate::editor::Editor;
use crate::editor::overlay::Overlay;
use crate::editor::workspace::Workspace;
use crate::i18n::tr;
use crate::{trn};
use epaint::{Color32, Shape, Stroke, StrokeKind};
use crate::editor::tools::lasso::Mode;
use crate::editor::tools::layout::DragMods;
use crate::editor::tools::select::handle_positions;
use crate::editor::cursor::Glyph;
use crate::editor::input::Button;
use crate::editor::input::CanvasInput;
use crate::editor::workspace::SystemCursor;

// Cache only the geometric search. Selected handles, connection points
// and the active tool can change without the pointer or outline moving.
struct SegmentHover {
    path: std::sync::Weak<BezPath>,
    point: P,
    tolerance: f64,
    hit: Option<(usize, usize, f64)>,
}

#[derive(Default)]
pub struct PathEdit {
    segment_hover: Option<SegmentHover>,
    /// Anchor under Direct Selection this frame, before the hover delay.
    pub hovered_anchor: Option<AnchorRef>,
    pub(super) stitch_numbers: std::cell::RefCell<Option<super::stitch_edit::StitchNumbers>>,
    /// Outlines read from the document, by object uid: (the document
    /// revision read at, the path, or None when it can't be edited point by
    /// point). Reading one re-parses the SVG, so it's done once per change.
    pub outlines: std::collections::HashMap<usize, (u64, Option<Arc<BezPath>>)>,
    /// The object whose points `selected` refers to.
    pub points_of: Option<usize>,
    /// Selected anchors of that outline. With the Selection tool, the
    /// corners picked by clicking their widgets (a drag rounds just those).
    pub selected: Vec<AnchorRef>,
    pub drag: Option<PointDrag>,
    /// Show every handle of the outline (the Pen with Option held lends the
    /// Anchor Point tool, which grabs any of them).
    pub show_all: bool,
    /// The selected object's corners, for their widgets (read once per
    /// change to the document).
    pub corners: Option<Corners>,
    /// The document revision the Selection tool's picked corners are of:
    /// they're let go of when it changes other than by rounding them.
    pub picks_at: u64,
    /// Where the selected fill's direction line is among the subpaths of
    /// the path last handed out for editing (see `Studio::editable_path`).
    pub line: LineSlot,
    /// That path is the line alone (the Fill Angle tool's): the outline
    /// isn't its to change.
    pub line_only: bool,
    /// The path with its line as last put together, and what it was put
    /// together from (see `Studio::with_line`).
    pub with_line: Option<(LineKey, Arc<BezPath>)>,
    /// The connection to the selected object in the path last handed out
    /// for editing, if it's there.
    pub route: Option<RouteSlot>,
    /// The line handed out is a straight one, shown for a fill that has
    /// just an angle, with a point at its middle that isn't the fill's
    /// yet: where that point is. Pulled aside it bends the line, and is
    /// kept; left where it is, it's no part of what's kept.
    pub middle: Option<P>,
    /// Points of the selected object's outline are picked with Direct
    /// Selection, which edits its direction line and its connection as
    /// well: those two are out of the way (not handed out, drawn or taken hold of)
    /// until the points are let go of.
    pub lines_away: bool,
}

/// An object's connection in the path being edited: the subpath it is
/// (the last), the object it leads to (its uid), and the way as it was
/// handed out.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteSlot {
    pub at: usize,
    pub uid: usize,
    pub base: SubPath,
}

/// Where an object's direction line is in the path being edited.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineSlot {
    /// It has none, or it isn't shown with this tool.
    #[default]
    None,
    /// This subpath (the last).
    At(usize),
    /// It was there, and the edit took it away (too few points left).
    Gone,
}

/// What a path with its line was made from: the object, the document's
/// revision, whether it's the line alone, and the line as the object
/// keeps it (or, with none, the angle and the zoom a straight one is
/// shown for).
pub type LineKey = (usize, u64, bool, u64);

/// An object's corners as their widgets show them.
pub struct Corners {
    pub uid: usize,
    pub rev: u64,
    /// None: no widgets for this one (text, or more points than is useful).
    pub live: Option<LiveCorners>,
    /// Turns eligible for a widget, each with the radius it's drawn at.
    pub corners: Vec<(bezier::Corner, f64)>,
    /// For each point of the path as drawn (per subpath), the anchor of
    /// the uncut outline it comes from: a rounded corner's two points come
    /// from that corner.
    pub from: Vec<Vec<usize>>,
}

/// Geometry and authorial controls restored together after a live preview.
pub type CornerPreview = (u64, Vec<(usize, Geometry, Option<crate::stitch::satin_guides::SatinGuides>)>);

/// A point, handle or segment drag in progress.
pub struct PointDrag {
    pub base_path: BezPath,
    pub index: usize,
    pub start: P,
    pub grab: Grab,
    /// The anchor grabbed (it snaps; the other selected ones follow it).
    pub lead: Option<AnchorRef>,
    /// The corner widget grabbed, the corners it rounds (anchors of the
    /// uncut outline), and the radius so far.
    pub corner: Option<bezier::Corner>,
    pub corners: Vec<AnchorRef>,
    pub radius: Option<f64>,
    /// A corner drag: the corners as it began (with the radius the grabbed
    /// one was drawn at) and as they are now, and whether the pointer has
    /// left the press (a press held still rounds nothing).
    pub live: Option<(LiveCorners, f64)>,
    /// (Any other drag of a path with rounded corners: those as it leaves
    /// them, in `now`. None there: it makes them ordinary points.)
    pub now: Option<LiveCorners>,
    pub moved: bool,
    /// A corner drag shows its result in the document's shapes as it goes
    /// (the stitches follow); this is what to put back when it ends: the
    /// document revision, and each shape's geometry and satin controls by uid.
    pub shown: Option<CornerPreview>,
    /// The path's points that stay put, which the dragged one snaps to:
    /// the same for the whole of a drag, so found at its first move.
    pub others: Option<Arc<[P]>>,
    pub path: BezPath,
}

#[derive(Clone, Copy, Debug)]
pub enum Grab {
    /// The selected anchors (with their handles).
    Anchors,
    /// One handle; `smooth`: the opposite one turns with it.
    Handle {
        at: AnchorRef,
        out: bool,
        smooth: bool,
    },
    /// A curved segment, grabbed at `t`: dragging bends it so the point
    /// grabbed follows the pointer (both handles move; smooth anchors stay
    /// smooth).
    Segment { s: usize, a: usize, t: f64 },
    /// A corner widget: dragging it into the corner rounds the corners in
    /// `PointDrag::corners` (Illustrator's Live Corners).
    Corner,
    /// The Anchor Point tool (or Direct Selection with ⌘ or Ctrl, from a
    /// corner) dragging from a point: a pair of smooth
    /// handles pulled out of it, the leading one under the pointer.
    Pull { at: AnchorRef },
    /// Direct Selection with ⌘ (Ctrl) on a point missing one handle: a
    /// `Handle` as soon as the pointer's way says which one it is.
    PullOne { at: AnchorRef },
}

/// Make anchor `k` a corner if it has a handle, else smooth.
fn flip_handles(sp: &mut SubPath, k: usize) {
    let a = &mut sp.anchors[k];
    if a.has_handles() {
        a.h_in = a.p;
        a.h_out = a.p;
    } else {
        bezier::auto_smooth(sp, k);
    }
}

/// How far the pointer goes, on screen, before the way it went says which
/// handle to pull out.
const PULL_ONE_PX: f64 = 3.0;

/// The handle that a pull toward `way` takes out of anchor `k`: of those it
/// hasn't got, the one whose segment leaves nearest that way (true: the out
/// handle). None: it has every handle there's a segment for.
pub fn missing_handle(sp: &SubPath, k: usize, way: P) -> Option<bool> {
    let n = sp.anchors.len();
    let a = sp.anchors.get(k)?;
    let turn = |other: usize| {
        let to = sp.anchors[other].p - a.p;
        let len = to.len() * way.len();
        if len > 1e-9 { to.dot(way) / len } else { 0.0 }
    };
    let next = (n > 1 && a.h_out == a.p && (sp.closed || k + 1 < n)).then(|| turn((k + 1) % n));
    let prev = (n > 1 && a.h_in == a.p && (sp.closed || k > 0)).then(|| turn((k + n - 1) % n));
    match (prev, next) {
        (None, None) => None,
        (Some(p), Some(n)) => Some(n >= p),
        (_, next) => Some(next.is_some()),
    }
}


/// What of a connection is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnRoute {
    /// A point it turns at: which of its path's anchors.
    Point(usize),
    /// A stretch between two.
    Stretch,
    /// The middle of a straight stretch (from which anchor): a point to
    /// pull out, a new turn of the thread.
    Middle(usize),
}

/// The middles of a connection's straight stretches, each with the anchor
/// its stretch starts at: where a point is pulled out to re-route it.
pub fn route_middles(sp: &SubPath) -> Vec<(usize, P)> {
    sp.segments()
        .into_iter()
        .filter(|&(a, b)| {
            let c = sp.cubic(a, b);
            c[1] == c[0] && c[2] == c[3] && c[0] != c[3]
        })
        .map(|(a, b)| (a, sp.anchors[a].p.lerp(sp.anchors[b].p, 0.5)))
        .collect()
}

/// A connection's middle point drawn at `c`: a ring in the connection's
/// colour, emptier than the points it turns at.
pub fn draw_route_middle(overlay: &mut Overlay, c: Pos2) {
    let [r, g, b] = crate::editor::draw::ROUTE_RGB;
    overlay.circle_filled(c, 4.5, Color32::from_rgba_unmultiplied(0, 0, 0, 150));
    overlay.circle_filled(c, 3.5, Color32::from_rgb(r, g, b));
    overlay.circle_filled(c, 2.0, Color32::from_rgb(20, 20, 20));
}

/// Whether a stretch from `a` to `b` on screen is long enough to show a
/// middle point between its ends without crowding them.
pub fn middle_has_room(a: Pos2, b: Pos2) -> bool {
    a.distance(b) >= 28.0
}

/// The colour a direction line is drawn in (the angle arrow's): yellow.
/// (Connections were yellow too, told from it only by being dashed:
/// they're green now, see `tools::ROUTE_RGB`.)
pub const LINE_COLOR: Color32 = Color32::from_rgb(255, 200, 60);

pub use crate::design::set_fill_line;

/// Said when an end of a connection is asked to go.
pub fn locked_end() -> String {
    tr("A connection's ends stay where the thread leaves one object and begins the next.").into()
}

/// How far a corner's widget keeps from the corner's two sides, on screen
/// (beyond the stitches of an outline sewn along them).
pub const WIDGET_CLEAR_PX: f64 = 15.0;
/// Below this change of direction a 40-point drag moves the edge by less
/// than one point. Keep those joins editable as path points.
const WIDGET_MIN_TURN_DEG: f64 = 25.0;
/// Corners with a side shorter than this on screen show no widget.
pub const WIDGET_SIDE_PX: f64 = 36.0;
/// How near a widget takes the pointer, on screen.
const WIDGET_REACH_PX: f64 = 6.0;
/// The three on a touch screen: further in from the corner's point and the
/// selection box's handle, taken hold of from further off, and not shown
/// where they'd leave no room between them to move the shape by.
const TOUCH_WIDGET_CLEAR_PX: f64 = 22.0;
const TOUCH_WIDGET_SIDE_PX: f64 = 72.0;
const TOUCH_WIDGET_REACH_PX: f64 = 16.0;

/// Whether anchor `k` of `sp` is a point with no handles in a straight
/// stretch: its neighbours either side of it, in line with it (as a point
/// clicked onto a straight line is).
pub fn in_a_straight(sp: &SubPath, k: usize) -> bool {
    let (Some(a), Some(m), Some(b)) = (k.checked_sub(1).and_then(|j| sp.anchors.get(j)), sp.anchors.get(k), sp.anchors.get(k + 1))
    else {
        return false;
    };
    let (u, v) = (m.p - a.p, b.p - m.p);
    !m.has_handles()
        && a.h_out == a.p
        && b.h_in == b.p
        && u.dot(v) > 0.0
        && crate::geom::cross(u, v).abs() <= 1e-3 * u.len() * v.len()
}

/// What's under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// A corner's widget.
    Corner(AnchorRef),
    Handle(AnchorRef, bool),
    Anchor(AnchorRef),
    Segment(usize, usize, f64),
    Object(usize),
    Nothing,
}

/// Whether dragging this segment bends it without Option held.
fn bends(sp: &SubPath, a: usize) -> bool {
    let c = sp.cubic(a, (a + 1) % sp.anchors.len());
    c[1] != c[0] || c[2] != c[3]
}

fn direct_cursor(path: &BezPath, hit: Hit, selected: bool, alt: bool) -> Glyph {
    match hit {
        Hit::Anchor(_) if selected => Glyph::DirectAnchorSelected,
        Hit::Anchor(_) => Glyph::Hollow(true),
        Hit::Corner(_) => Glyph::CornerRadius,
        Hit::Segment(s, a, _) if alt || bends(&path[s], a) => Glyph::Reshape,
        _ => Glyph::Hollow(false),
    }
}

pub const BLUE: Color32 = Color32::from_rgb(40, 140, 255);

/// Handles worth showing: those of the selected anchors, and the ones facing
/// them on neighbouring anchors. (anchor, out-handle?)
pub fn visible_handles(path: &BezPath, selected: &[AnchorRef]) -> Vec<(AnchorRef, bool)> {
    let mut v = Vec::new();
    for &(s, k) in selected {
        let Some(sp) = path.get(s) else { continue };
        let n = sp.anchors.len();
        if k >= n {
            continue;
        }
        v.push(((s, k), false));
        v.push(((s, k), true));
        if k > 0 || sp.closed {
            v.push(((s, (k + n - 1) % n), true));
        }
        if k + 1 < n || sp.closed {
            v.push(((s, (k + 1) % n), false));
        }
    }
    v.retain(|&((s, k), out)| {
        let a = path[s].anchors[k];
        (if out { a.h_out } else { a.h_in }) != a.p
    });
    v.sort_unstable();
    v.dedup();
    v
}

/// Every anchor of a path (the Anchor Point tool shows all their handles).
pub fn all_anchors(path: &BezPath) -> Vec<AnchorRef> {
    path.iter()
        .enumerate()
        .flat_map(|(s, sp)| (0..sp.anchors.len()).map(move |k| (s, k)))
        .collect()
}

pub fn handle_pos(path: &BezPath, (s, k): AnchorRef, out: bool) -> P {
    let a = path[s].anchors[k];
    if out { a.h_out } else { a.h_in }
}

impl Workspace {
    /// Whether the selected object can be edited point by point (without
    /// cloning its outline).
    pub fn has_editable_path(&mut self, ed: &mut Editor) -> bool {
        if self.path_edit.drag.is_some() {
            return true;
        }
        let Some(i) = ed.sel_index() else {
            return false;
        };
        self.outline_of(ed, i).is_some()
    }

    /// The selected object's outline, if it can be edited point by point.
    pub fn editable_path(&mut self, ed: &mut Editor) -> Option<Arc<BezPath>> {
        if let Some(d) = &self.path_edit.drag {
            return Some(Arc::new(d.path.clone()));
        }
        // (An object whose stitches are being edited: its needle points
        // are the path, with no line, connection or corners to it.)
        self.path_edit.lines_away = false;
        if let Some(path) = self.stitch_edit_path(ed) {
            self.path_edit.line = LineSlot::None;
            self.path_edit.line_only = false;
            self.path_edit.route = None;
            self.path_edit.middle = None;
            self.path_edit.corners = None;
            return path;
        }
        let Some(i) = ed.sel_index() else {
            self.path_edit.line = LineSlot::None;
            self.path_edit.route = None;
            self.path_edit.middle = None;
            return None;
        };
        let uid = ed.doc.shapes[i].uid;
        if self.path_edit.points_of != Some(uid) {
            self.path_edit.selected.clear();
            self.path_edit.points_of = Some(uid);
        }
        let outline = self.outline_of(ed, i);
        let path = self.with_line(ed, i, outline.clone());
        if let Some(p) = &path {
            self.path_edit
                .selected
                .retain(|&(s, k)| p.get(s).is_some_and(|sp| k < sp.anchors.len()));
        }
        self.refresh_corners(ed, i, outline.as_deref());
        path
    }

    /// Whether object `i` is sewn as a fill whose rows a line can lead
    /// (or couched in zigzag rows, which its line turns).
    pub fn is_fill(&self, ed: &Editor, i: usize) -> bool {
        ed.doc.shapes.get(i).is_some_and(crate::editor::tools::select::sewn_at_an_angle)
    }

    /// Whether the tool in hand edits a selected fill's direction line
    /// along with its outline.
    pub fn line_tools(&self) -> bool {
        matches!(
            self.tool,
            Tool::Direct | Tool::Pen | Tool::Curvature | Tool::AddAnchor | Tool::DeleteAnchor | Tool::Anchor
        )
    }

    /// The straight line the Fill Angle tool shows across fill `i` that
    /// has no line of its own: through its middle at its angle, as long
    /// as the angle's arrow. Three points: its ends, which turn it, and
    /// its middle, which bends it (see `PathEdit::middle`).
    pub fn straight_line(&self, ed: &Editor, i: usize) -> SubPath {
        let s = &ed.doc.shapes[i];
        let b = crate::editor::objects::shape_bounds(s);
        let c = b.center();
        let scale = (self.view.scale as f64).max(1e-6);
        let half = (0.3 * b.width().hypot(b.height())).clamp(240.0 / scale, 1600.0 / scale);
        let a = s.params.fill_angle().to_radians();
        let d = P::new(a.cos(), a.sin()) * half;
        SubPath {
            anchors: vec![bezier::Anchor::corner(c - d), bezier::Anchor::corner(c), bezier::Anchor::corner(c + d)],
            closed: false,
        }
    }

    /// The way the thread is sewn to object `i` from the one before it, as
    /// a path: the route kept with it (as it's sewn: its ends are the
    /// plan's), or the connection the planner made, in as few points as go
    /// the same way. None where the thread is cut before it, or it's the
    /// first thing sewn.
    pub fn route_of(&self, ed: &Editor, i: usize) -> Option<SubPath> {
        let s = &ed.doc.shapes[i];
        if let Some(via) = &s.params.via {
            let (from, to) = match ed.design.routes.iter().find(|(si, _)| *si == i) {
                Some((_, way)) => (*way.first()?, *way.last()?),
                // (A plan a step behind the document hasn't the route of
                // a connection only just made the object's: between the
                // ends it was last shown with, until the plan has.)
                None if !ed.plan_is_current() => {
                    let (_, from, to) = self.route_last.get().filter(|l| l.0 == s.uid)?;
                    (from, to)
                }
                None => return None,
            };
            self.route_last.set(Some((s.uid, from, to)));
            return Some(crate::design::route_path(from, via, to));
        }
        if !ed.plan_is_current() {
            return None;
        }
        let ways = ed.connections();
        let c = ways.iter().find(|c| c.uid == s.uid && !c.kept)?;
        let way = crate::design::simplify_line(&c.way, 1.5);
        if let (Some(&from), Some(&to)) = (way.first(), way.last()) {
            self.route_last.set(Some((s.uid, from, to)));
        }
        (way.len() >= 2).then(|| SubPath {
            anchors: way.iter().map(|&q| bezier::Anchor::corner(q)).collect(),
            closed: false,
        })
    }

    /// Whether `q` is on a point, a handle or a segment of `path`, the
    /// one being edited.
    pub fn on_path(&self, ed: &Editor, path: Option<&BezPath>, q: P, tol: f64) -> bool {
        path.is_some()
            && matches!(
                self.direct_hit(ed, path, q, tol),
                Hit::Anchor(_) | Hit::Handle(..) | Hit::Corner(_) | Hit::Segment(..)
            )
    }

    /// What of the one selected object's connection is at `q`, where the
    /// Selection tool shows it (a route kept with the object, or the
    /// planner's connection once it's been clicked): one of the points it
    /// turns at (which, among its path's), or a stretch of it. Not its
    /// two ends, which aren't its to move.
    /// The stretch of connection `sp` whose middle point is at `q`: one
    /// that's drawn (see [`middle_has_room`]), not one too short to show.
    pub fn route_middle_at(&self, sp: &SubPath, q: P, tol: f64) -> Option<usize> {
        let to = |p: P| self.view.to_screen(self.canvas_rect, p);
        route_middles(sp)
            .into_iter()
            .find(|&(a, m)| {
                let b = (a + 1) % sp.anchors.len();
                m.dist(q) <= tol && middle_has_room(to(sp.anchors[a].p), to(sp.anchors[b].p))
            })
            .map(|(a, _)| a)
    }

    pub fn on_connection(&self, ed: &Editor, q: P, tol: f64) -> Option<OnRoute> {
        if !self.window().edit_connections || self.shows_shapes() {
            return None;
        }
        let [i] = ed.sel_indices()[..] else { return None };
        let s = &ed.doc.shapes[i];
        if s.params.via.is_none() && self.route_taken != Some(s.uid) {
            return None;
        }
        let path = vec![self.route_of(ed, i)?];
        let last = path[0].anchors.len().saturating_sub(1);
        if let Some((_, k)) = bezier::hit_anchor(&path, q, tol) {
            return (k > 0 && k < last).then_some(OnRoute::Point(k));
        }
        if let Some(a) = self.route_middle_at(&path[0], q, tol) {
            return Some(OnRoute::Middle(a));
        }
        bezier::hit_segment(&path, q, tol).map(|_| OnRoute::Stretch)
    }

    /// A press at `q` on the selected object's connection, with Direct
    /// Selection in hand (the Selection tool takes it up for as long as
    /// the drag lasts): a point of it is moved, a straight stretch has a
    /// point pulled out of it, a curved one bends. True when it took the
    /// press.
    pub fn press_connection(&mut self, ed: &mut Editor, q: P, tol: f64, mods: DragMods) -> bool {
        let Some(path) = self.editable_path(ed) else { return false };
        let Some(n) = self.path_edit.route.as_ref().map(|r| r.at) else { return false };
        let Some(sub) = path.get(n) else { return false };
        let alone = vec![sub.clone()];
        if let Some((_, k)) = bezier::hit_anchor(&alone, q, tol) {
            if self.locked(&path, (n, k)) {
                return false;
            }
            self.path_edit.selected = vec![(n, k)];
            self.begin_point_drag(ed, (*path).clone(), q, Grab::Anchors, Some((n, k)));
            return true;
        }
        // (A stretch's middle point: one pulled out right there.)
        if let Some(a) = self.route_middle_at(sub, q, tol) {
            let mods = DragMods { alt: false, ..mods };
            self.press_segment(ed, (*path).clone(), (n, a, 0.5), q, mods);
            return self.path_edit.drag.is_some();
        }
        if let Some((_, a, t)) = bezier::hit_segment(&alone, q, tol) {
            self.press_segment(ed, (*path).clone(), (n, a, t), q, mods);
            return self.path_edit.drag.is_some();
        }
        false
    }

    /// The object whose connection is in the path being edited (its uid).
    pub fn edited_route(&mut self, ed: &mut Editor) -> Option<usize> {
        if !self.line_tools() {
            return None;
        }
        self.editable_path(ed);
        self.path_edit.route.as_ref().map(|r| r.uid)
    }

    /// Object `i`'s path as the tool in hand edits it: its outline, after
    /// it the direction line of a fill that has one, and last the
    /// connection the thread is sewn to it by; for the Fill Angle tool,
    /// the line alone (a straight one, where the fill has just an angle).
    /// Says where the line and the connection are in `PathEdit::line` and
    /// `PathEdit::route`.
    pub fn with_line(&mut self, ed: &mut Editor, i: usize, outline: Option<Arc<BezPath>>) -> Option<Arc<BezPath>> {
        let alone = self.tool == Tool::Angle;
        self.path_edit.line_only = alone;
        self.path_edit.line = LineSlot::None;
        self.path_edit.route = None;
        self.path_edit.middle = None;
        // (A live trace has neither: what they'd change is put back.)
        if ed.doc.traced_path(i) {
            return if alone { None } else { outline };
        }
        // (The outline's own points picked with Direct Selection: it's the
        // outline being edited, and the line and the connection that
        // cross it would only be caught by mistake. They're back when the
        // points are let go of: a click on the object, or off it. The
        // other path tools pick no points to let go of, and keep all
        // three in reach.)
        let own = outline.as_ref().map_or(0, |p| p.len());
        let picked = &self.path_edit.selected;
        self.path_edit.lines_away =
            self.tool == Tool::Direct && !picked.is_empty() && picked.iter().all(|&(s, _)| s < own);
        let tools = self.line_tools() && !self.path_edit.lines_away;
        // (And neither is there to take hold of with View › Editable
        // Stitch Direction or View › Editable Connections off, but the
        // line for the tool that's for it: they're drawn, see
        // `angle_indicator` and `show_routes`, and that's all.)
        // (Nor in the Shapes view, which is the shapes alone: neither is
        // drawn there.)
        let stitches = !self.shows_shapes();
        let (edit_line, edit_route) =
            (self.window().edit_direction && stitches, self.window().edit_connections && stitches);
        let s = &ed.doc.shapes[i];
        let has = s.params.guide.as_ref().is_some_and(|g| g.len() >= 2);
        // (With a path tool, a fill that has just an angle has its straight
        // line to take hold of too, where the arrow is drawn: by its ends
        // and its middle, see `direct_hit`.)
        let straight = matches!(self.tool, Tool::Direct | Tool::Anchor);
        let lined =
            self.is_fill(ed, i) && (alone || ((has || straight) && tools && edit_line && outline.is_some()));
        let straight_bounds = if lined && !has {
            let b = crate::editor::objects::shape_bounds(s);
            self.path_edit.middle = Some(b.center());
            Some(b)
        } else {
            None
        };
        let route = if tools && edit_route { self.route_of(ed, i) } else { None };
        if !lined && route.is_none() {
            return if alone { None } else { outline };
        }
        // (What the line and the connection are made from, in a number:
        // their points, or the angle and the zoom of a straight line.)
        let mut made: u64 = 0xcbf29ce484222325;
        let mut mix = |v: f64| made = (made ^ v.to_bits()).wrapping_mul(0x100000001b3);
        match &s.params.guide {
            _ if !lined => mix(0.5),
            Some(g) if has => {
                for q in g {
                    for v in [q.x, q.y, q.h_in.0, q.h_in.1, q.h_out.0, q.h_out.1] {
                        mix(v);
                    }
                }
                mix(s.origin.x);
                mix(s.origin.y);
            }
            _ => {
                mix(s.params.fill_angle());
                mix(self.view.scale as f64);
                let b = straight_bounds.unwrap_or_else(|| crate::editor::objects::shape_bounds(s));
                for v in [b.min.x, b.min.y, b.max.x, b.max.y] {
                    mix(v);
                }
            }
        }
        for a in route.iter().flat_map(|r| &r.anchors) {
            for v in [a.p.x, a.p.y, a.h_in.x, a.h_in.y, a.h_out.x, a.h_out.y] {
                mix(v);
            }
        }
        let key: LineKey = (s.uid, ed.doc.rev(), alone, made);
        // (With no outline to edit, as text has none: the connection alone.)
        let own = if alone { None } else { outline };
        self.path_edit.line_only = own.is_none();
        let mut at = own.as_ref().map_or(0, |p| p.len());
        if lined {
            self.path_edit.line = LineSlot::At(at);
            at += 1;
        }
        if let Some(r) = &route {
            self.path_edit.route = Some(RouteSlot { at, uid: s.uid, base: r.clone() });
        }
        if let Some((k, p)) = &self.path_edit.with_line
            && *k == key
        {
            return Some(p.clone());
        }
        let mut path = own.map_or(Vec::new(), |p| (*p).clone());
        if lined {
            path.push(crate::design::fill_line_path(s).unwrap_or_else(|| self.straight_line(ed, i)));
        }
        path.extend(route);
        let path = Arc::new(path);
        self.path_edit.with_line = Some((key, path.clone()));
        Some(path)
    }

    /// Whether `(s, k)` is one of the two ends of the connection in the
    /// path being edited: they're where the thread leaves one object and
    /// begins the next, not the path's to move or take out.
    pub fn locked(&self, path: &BezPath, (s, k): AnchorRef) -> bool {
        self.path_edit.route.as_ref().is_some_and(|r| {
            r.at == s && path.get(s).is_some_and(|sp| k == 0 || k + 1 == sp.anchors.len())
        })
    }

    /// Add a point to the path being edited, on its segment from anchor
    /// `a` of subpath `s`, at `t` along it (as `bezier::split`). On a
    /// straight stretch of a connection, a corner: the thread turns there.
    pub fn add_point(&self, path: &mut BezPath, s: usize, a: usize, t: f64) -> AnchorRef {
        let b = (a + 1) % path[s].anchors.len();
        let c = path[s].cubic(a, b);
        let straight = c[1] == c[0] && c[2] == c[3];
        let r = bezier::split(path, s, a, t);
        if straight && self.path_edit.route.as_ref().is_some_and(|x| x.at == s) {
            let n = path[s].anchors.len();
            for (k, both, out) in [(r.1, true, true), (a, false, true), ((r.1 + 1) % n, false, false)] {
                let q = &mut path[s].anchors[k];
                if both || out {
                    q.h_out = q.p;
                }
                if both || !out {
                    q.h_in = q.p;
                }
            }
        }
        r
    }

    /// Take points out of the path being edited (as `bezier::delete`,
    /// which drops a subpath left with too few), keeping track of where
    /// its direction line and its connection end up: a line left with one
    /// point is gone; a connection keeps its two ends.
    pub fn delete_points(&mut self, path: &mut BezPath, which: &[AnchorRef]) {
        // The connection (the last subpath) out of the way first.
        let mut route = None;
        if let Some(n) = self.path_edit.route.as_ref().map(|r| r.at)
            && n < path.len()
        {
            let of_route: Vec<AnchorRef> = which
                .iter()
                .filter(|&&r| r.0 == n && !self.locked(path, r))
                .map(|&(_, k)| (0, k))
                .collect();
            let mut sub = vec![path.remove(n)];
            bezier::delete(&mut sub, &of_route);
            route = sub.pop().map(|sp| (n, sp));
        }
        let which: Vec<AnchorRef> = match &route {
            Some((n, _)) => which.iter().copied().filter(|r| r.0 != *n).collect(),
            None => which.to_vec(),
        };
        match self.path_edit.line {
            LineSlot::At(n) if n < path.len() => {
                let mut line = vec![path.remove(n)];
                let of_line: Vec<AnchorRef> =
                    which.iter().filter(|r| r.0 == n).map(|&(_, k)| (0, k)).collect();
                let rest: Vec<AnchorRef> = which.iter().copied().filter(|r| r.0 != n).collect();
                bezier::delete(path, &rest);
                // (The line through the points left, as the Curvature
                // tool takes one out: two left are a straight line, an
                // angle, however they curved into the one between.)
                let mut ks: Vec<usize> = of_line.iter().map(|r| r.1).collect();
                ks.sort_unstable_by(|a, b| b.cmp(a));
                ks.dedup();
                if line[0].anchors.len() >= ks.len() + 2 {
                    for k in ks {
                        bezier::curvature_remove(&mut line[0], k);
                    }
                } else {
                    bezier::delete(&mut line, &of_line);
                }
                self.path_edit.line = match line.pop() {
                    Some(l) => {
                        path.push(l);
                        LineSlot::At(path.len() - 1)
                    }
                    None => LineSlot::Gone,
                };
            }
            _ => bezier::delete(path, &which),
        }
        if let Some((_, sp)) = route {
            path.push(sp);
            if let Some(r) = &mut self.path_edit.route {
                r.at = path.len() - 1;
            }
        }
    }

    /// Read object `i`'s corners for their widgets, if the document has
    /// changed since they were read. `path`: its outline as drawn.
    pub fn refresh_corners(&mut self, ed: &mut Editor, i: usize, path: Option<&BezPath>) {
        let (uid, rev) = (ed.doc.shapes[i].uid, ed.doc.rev());
        if self
            .path_edit
            .corners
            .as_ref()
            .is_some_and(|c| c.uid == uid && c.rev == rev)
        {
            return;
        }
        // The Selection tool's picked corners are of the outline as it
        // was: a change that wasn't a rounding of them lets go of them.
        if self.tool == Tool::Select && self.path_edit.picks_at != rev {
            self.path_edit.selected.clear();
        }
        // A traced outline's thousands of points get no corner widgets
        // (nor the work of finding its corners).
        let few = path.is_some_and(|p| p.iter().map(|sp| sp.anchors.len()).sum::<usize>() <= 200);
        // (Text's corners are its letters': no live ones, but Direct
        // Selection rounds them as it edits any of its points.)
        let live = match path {
            Some(p) if few => ed
                .doc
                .live_corners(i)
                .ok()
                .or_else(|| Some(LiveCorners::plain(p.clone()))),
            _ => None,
        };
        let mut corners = Vec::new();
        let mut from = Vec::new();
        if let (Some(live), Some(path)) = (&live, path) {
            let fitted = bezier::fitted_radii(&live.base, |r| live.radius(r));
            // On a faceted curve the two outward tangents are almost
            // opposite. Exclude those joins from both handles and group
            // drags, without changing the saved outline or its live radii.
            corners = bezier::path_corners(&live.base)
                .into_iter()
                .filter(|c| c.cos() >= -WIDGET_MIN_TURN_DEG.to_radians().cos())
                .map(|c| {
                    let r = fitted
                        .iter()
                        .find(|(at, _)| *at == c.at_ref)
                        .map_or(0.0, |(_, r)| *r);
                    (c, r)
                })
                .collect();
            // Which corner each drawn point is of, by where it is (a path
            // read back from the file may have dropped a doubled point).
            let (cut, of) = live.path_from();
            from = path
                .iter()
                .enumerate()
                .map(|(s, sp)| {
                    sp.anchors
                        .iter()
                        .map(|a| {
                            cut.get(s)
                                .and_then(|c| {
                                    (0..c.anchors.len())
                                        .map(|k| (k, c.anchors[k].p.dist(a.p)))
                                        .min_by(|x, y| x.1.total_cmp(&y.1))
                                })
                                .filter(|(_, d)| *d < 0.05)
                                .map_or(usize::MAX, |(k, _)| of[s][k])
                        })
                        .collect()
                })
                .collect();
        }
        self.path_edit.corners = Some(Corners {
            uid,
            rev,
            live,
            corners,
            from,
        });
    }

    /// The selected object's corners, as last read (see `editable_path`),
    /// if they're still those of the document as it is.
    pub fn corners_now(&self, ed: &Editor) -> Option<&Corners> {
        let uid = ed.doc.shapes.get(ed.sel_index()?)?.uid;
        self.path_edit
            .corners
            .as_ref()
            .filter(|c| c.uid == uid && c.rev == ed.doc.rev() && c.live.is_some())
    }

    /// The corners (anchors of the uncut outline) that drawn points belong to.
    pub fn corners_of_points(c: &Corners, points: &[AnchorRef]) -> Vec<AnchorRef> {
        points
            .iter()
            .filter_map(|&(s, a)| Some((s, *c.from.get(s)?.get(a)?)))
            .filter(|(_, k)| *k != usize::MAX)
            .collect()
    }

    /// The drawn points of the corner at `at` (of the uncut outline).
    pub fn points_of_corner(c: &Corners, (s, k): AnchorRef) -> Vec<AnchorRef> {
        c.from.get(s).map_or(Vec::new(), |from| {
            (0..from.len())
                .filter(|a| from[*a] == k)
                .map(|a| (s, a))
                .collect()
        })
    }

    /// How far the stitches of an outline reach inside the selected
    /// object's path: half the width its stroke is sewn at.
    pub fn outline_reach(&self, ed: &Editor) -> f64 {
        let Some(id) = ed.sel_index().map(|i| &ed.doc.shapes[i].id) else {
            return 0.0;
        };
        ed.sel_indices()
            .into_iter()
            .map(|i| &ed.doc.shapes[i])
            .chain(
                ed.doc
                    .shapes
                    .iter()
                    .filter(|s| !id.is_empty() && s.id == *id),
            )
            .filter(|s| s.params.kind != Some(crate::params::Kind::Skip) && !s.params.hidden())
            .filter_map(|s| match &s.geometry {
                Geometry::Stroke { width, .. } => Some(width / 2.0),
                Geometry::Fill { .. } => None,
            })
            .fold(0.0, f64::max)
    }

    /// Object `i`'s outline as editable points (cached until the document
    /// changes).
    pub fn outline_of(&mut self, ed: &mut Editor, i: usize) -> Option<Arc<BezPath>> {
        let uid = ed.doc.shapes.get(i)?.uid;
        let rev = ed.doc.rev();
        if let Some((r, p)) = self.path_edit.outlines.get(&uid)
            && *r == rev
        {
            return p.clone();
        }
        let path = ed.doc.edit_path(i).ok().map(Arc::new);
        // Outlines of an older document go.
        self.path_edit.outlines.retain(|_, (r, _)| *r == rev);
        self.path_edit.outlines.insert(uid, (rev, path.clone()));
        path
    }

    /// Whether the Selection tool shows corner widgets: on one selected
    /// shape (its outline, selected with it, is the same path) that can be
    /// edited (neither it nor the other half of its element is locked),
    /// and not on text, which is its letters.
    pub fn select_corners(&self, ed: &Editor) -> bool {
        self.tool == Tool::Select
            && !self.window().playing
            && !self.window().distorting
            && ed.subjects().len() == 1
            && ed.sel_index().is_some_and(|i| {
                let id = &ed.doc.shapes[i].id;
                ed.free(i)
                    && ed.doc.lettering(i).is_none()
                    && ed
                        .doc
                        .shapes
                        .iter()
                        .all(|s| id.is_empty() || s.id != *id || !s.params.locked())
            })
    }

    /// The corner widgets of the selected object (as `editable_path` last
    /// read it): each corner worth one (sides long enough on screen) and
    /// where its circle sits: inside the corner, clear of its sides and of
    /// an outline's stitches, close to the arc on large rounds.
    /// A rounded corner keeps its widget (its corner being the
    /// one of the outline before it was rounded). Direct Selection shows
    /// the selected points' corners when there are any (those round
    /// together); the Selection tool shows every corner of the one shape
    /// selected, the picked ones filled in.
    pub fn corner_widgets(&self, ed: &Editor) -> Vec<(bezier::Corner, P)> {
        let direct = match self.tool {
            Tool::Direct => true,
            Tool::Select if self.select_corners(ed) => false,
            _ => return Vec::new(),
        };
        let Some(c) = self.corners_now(ed) else {
            return Vec::new();
        };
        if c.corners.len() > 64 {
            return Vec::new();
        }
        let shown = (direct && !self.path_edit.selected.is_empty())
            .then(|| Self::corners_of_points(c, &self.path_edit.selected));
        let px = 10.0 / self.view.scale as f64;
        let (margin, side) = match self.window().touch {
            true => (TOUCH_WIDGET_CLEAR_PX, TOUCH_WIDGET_SIDE_PX),
            false => (WIDGET_CLEAR_PX, WIDGET_SIDE_PX),
        };
        let margin = margin * px;
        let clear = margin + self.outline_reach(ed);
        c.corners
            .iter()
            .filter(|(c, _)| shown.as_ref().is_none_or(|s| s.contains(&c.at_ref)))
            .filter(|(c, _)| c.lu.min(c.lv) > side * px)
            .filter_map(|&(c, r)| {
                // Along the bisector: half the angle between the sides
                // has this cosine and sine.
                let b = c.u + c.v;
                let cos = b.len() / 2.0;
                let sin = (1.0 - cos * cos).max(0.0).sqrt();
                if cos <= 1e-9 || sin <= 1e-9 {
                    return None;
                }
                // Keep room for the neighbouring handle on short sides.
                let room = c.lu.min(c.lv) / 4.0;
                let inset = (clear / sin).min(room / cos);
                // The arc crosses the bisector one radius before its
                // centre. Follow the centre for small rounds, then stay
                // near the arc even if several rounds share a centre.
                let centre = r / sin;
                let arc = centre - r;
                let gap = (clear + margin).min(room);
                let distance = inset.max(centre.min(arc + gap));
                Some((c, c.at + b * (distance / b.len())))
            })
            .collect()
    }

    /// The corner whose widget is under `q` (design units), if one is.
    pub fn corner_at(&self, ed: &Editor, q: P) -> Option<AnchorRef> {
        self.corner_near(ed, q).map(|(c, _)| c)
    }

    /// And how far off it is (design units).
    pub(super) fn corner_near(&self, ed: &Editor, q: P) -> Option<(AnchorRef, f64)> {
        let reach = if self.window().touch { TOUCH_WIDGET_REACH_PX } else { WIDGET_REACH_PX };
        let reach = reach * 10.0 / self.view.scale as f64;
        self.corner_widgets(ed)
            .into_iter()
            .map(|(c, w)| (c.at_ref, w.dist(q)))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The handles drawn and grabbable: the selected points' (and their
    /// neighbours'); with the Anchor Point tool, every one.
    pub fn shown_handles(&self, path: &BezPath) -> Vec<(AnchorRef, bool)> {
        // (The Fill Angle tool's line is a few points: all their handles.)
        if matches!(self.tool, Tool::Anchor | Tool::Angle) || self.path_edit.show_all {
            visible_handles(path, &all_anchors(path))
        } else {
            visible_handles(path, &self.path_edit.selected)
        }
    }

    /// Hover and press use the same priority when targets overlap.
    fn point_hit(&self, ed: &Editor, path: &BezPath, q: P, tol: f64) -> Hit {
        let anchor = bezier::hit_anchor(path, q, tol);
        let off = anchor.map(|(s, k)| (path[s].anchors[k].p - q).len());
        // (A finger reaches further, to a point and the widget close by
        // it at once: the point, where it's the nearer.)
        let nearer = off.filter(|_| self.window().touch);
        if let Some((at, d)) = self.corner_near(ed, q)
            && nearer.is_none_or(|n| d <= n)
        {
            return Hit::Corner(at);
        }
        // The nearest handle, unless a point is as near: points are drawn
        // over the handles' ends, and the one on top is the one meant. A
        // press nearer to the end than to the point still takes the handle.
        let handle = self
            .shown_handles(path)
            .into_iter()
            .map(|(a, out)| ((handle_pos(path, a, out) - q).len(), a, out))
            .filter(|(d, ..)| *d <= tol)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, a, out)) = handle
            && off.is_none_or(|n| d < n)
        {
            return Hit::Handle(a, out);
        }
        if let Some(a) = anchor {
            return Hit::Anchor(a);
        }
        Hit::Nothing
    }

    pub fn over_point(&self, ed: &Editor, path: Option<&BezPath>, q: P, tol: f64) -> bool {
        path.is_some_and(|p| self.point_hit(ed, p, q, tol) != Hit::Nothing)
    }

    fn path_hit(&self, ed: &Editor, path: &BezPath, q: P, tol: f64) -> Hit {
        self.point_or_middle(ed, path, q, tol)
            .unwrap_or_else(|| self.segment_hit(bezier::hit_segment(path, q, tol)))
    }

    fn hover_path_hit(&mut self, ed: &Editor, path: &Arc<BezPath>, q: P, tol: f64) -> Hit {
        if let Some(hit) = self.point_or_middle(ed, path, q, tol) {
            return hit;
        }
        if let Some(last) = &self.path_edit.segment_hover
            && last.point == q
            && last.tolerance == tol
            && std::ptr::eq(last.path.as_ptr(), Arc::as_ptr(path))
        {
            return self.segment_hit(last.hit);
        }
        let hit = bezier::hit_segment(path, q, tol);
        self.path_edit.segment_hover = Some(SegmentHover {
            path: Arc::downgrade(path),
            point: q,
            tolerance: tol,
            hit,
        });
        self.segment_hit(hit)
    }

    fn point_or_middle(&self, ed: &Editor, path: &BezPath, q: P, tol: f64) -> Option<Hit> {
        let point = self.point_hit(ed, path, q, tol);
        if point != Hit::Nothing {
            return Some(point);
        }
        // (The middle of a connection's straight stretch: a point
        // pulled out of it there.)
        if let Some(n) = self.path_edit.route.as_ref().map(|r| r.at)
            && let Some(sp) = path.get(n)
            && let Some(a) = self.route_middle_at(sp, q, tol)
        {
            return Some(Hit::Segment(n, a, 0.5));
        }
        None
    }

    fn segment_hit(&self, segment: Option<(usize, usize, f64)>) -> Hit {
        if let Some((s, a, t)) = segment
            // (The straight line of a fill that has just an angle is
            // held by its points alone: between them, the fill is
            // the fill, to pick up and move as ever.)
            && !(self.path_edit.middle.is_some()
                && !self.path_edit.line_only
                && self.path_edit.line == LineSlot::At(s))
        {
            return Hit::Segment(s, a, t);
        }
        Hit::Nothing
    }

    pub fn direct_hit(&self, ed: &Editor, path: Option<&BezPath>, q: P, tol: f64) -> Hit {
        if let Some(path) = path {
            let hit = self.path_hit(ed, path, q, tol);
            if hit != Hit::Nothing {
                return hit;
            }
        }
        // (While an object's stitches are edited, nothing else is there
        // to pick up, nor is the object itself to drag about.)
        if self.stitch_edit_index(ed).is_some() {
            return Hit::Nothing;
        }
        // (An outline's points are its shape's: over it, the shape. Locked,
        // hidden and out-of-scope objects are skipped.)
        match ed.pick(q, tol) {
            Some(i) => Hit::Object(i),
            None => Hit::Nothing,
        }
    }

    /// The selected object's corners, if any is rounded and its outline is
    /// among what's being edited.
    fn rounded_corners(&self, ed: &Editor) -> Option<(&Corners, &LiveCorners)> {
        let c = self.corners_now(ed).filter(|_| !self.path_edit.line_only)?;
        Some((c, c.live.as_ref().filter(|l| !l.is_plain())?))
    }

    /// The selected object's live corners as an edit that moved points or
    /// handles of its path, as `editable_path` handed it out, into `path`
    /// leaves them, and the corners whose points are picked. None: it has
    /// none rounded, or the edit makes them ordinary points.
    fn carried_corners(&mut self, ed: &mut Editor, path: &BezPath) -> Option<(LiveCorners, Vec<AnchorRef>)> {
        self.rounded_corners(ed)?;
        let drawn = self.outline_of(ed, ed.sel_index()?)?;
        let (c, live) = self.rounded_corners(ed)?;
        // (Its line and its connection come after its outline.)
        let now = live.carried(&c.from, &drawn, path.get(..drawn.len())?)?;
        Some((now, Self::corners_of_points(c, &self.path_edit.selected)))
    }

    /// The same for a point about to be added at `t` along the drawn
    /// segment from anchor `a` of subpath `s` of `path`; it's the one picked.
    fn corners_with_point(&self, ed: &Editor, path: &BezPath, s: usize, a: usize, t: f64) -> Option<(LiveCorners, Vec<AnchorRef>)> {
        let (c, live) = self.rounded_corners(ed)?;
        let sp = path.get(s)?;
        let p = bezier::cubic_at(&sp.cubic(a, (a + 1) % sp.anchors.len()), t);
        let (now, at) = live.with_point((s, *c.from.get(s)?.get(a)?), p)?;
        Some((now, vec![at]))
    }

    /// The same for points about to be deleted: a rounded corner goes with
    /// either of its two.
    fn corners_without(&self, ed: &Editor, points: &[AnchorRef]) -> Option<(LiveCorners, Vec<AnchorRef>)> {
        let (c, live) = self.rounded_corners(ed)?;
        let of_outline = points.iter().filter(|r| r.0 < live.base.len()).count();
        let gone = Self::corners_of_points(c, points);
        if gone.len() < of_outline {
            return None;
        }
        Some((live.without(&gone)?, Vec::new()))
    }

    /// Commit a new outline for the selected object as one undo step:
    /// `path` as `editable_path` handed it out and an edit left it. A
    /// fill's direction line among its subpaths is kept with the fill (and
    /// with the others selected that are sewn as it is), not in the
    /// outline. Its rounded corners stay live where the edit allows it.
    pub fn commit_path(&mut self, ed: &mut Editor, path: BezPath, what: &str) {
        let live = self.carried_corners(ed, &path);
        self.commit_path_with(ed, path, live, what);
    }

    /// And with its live corners as the edit leaves them (and which of them
    /// are picked afterwards): its outline is then what they draw.
    fn commit_path_with(&mut self, ed: &mut Editor, path: BezPath, live: Option<(LiveCorners, Vec<AnchorRef>)>, what: &str) {
        // (Needle points being edited are kept as the object's stitches,
        // not as its outline.)
        let Some(mut path) = self.keep_stitch_edit(ed, path, what) else {
            return;
        };
        let Some(i) = ed.sel_index().filter(|&i| ed.free(i)) else { return };
        // (The connection is the last of its subpaths. It's the object's
        // to keep only when the edit changed the way it goes: its ends
        // are the plan's.)
        let mut route = None;
        if let Some(r) = &self.path_edit.route
            && r.at < path.len()
        {
            let via = crate::design::route_from(&path.remove(r.at));
            if via != crate::design::route_from(&r.base) {
                route = Some((r.uid, via));
            }
        }
        let line: Option<Option<SubPath>> = match self.path_edit.line {
            LineSlot::None => None,
            LineSlot::At(n) if n < path.len() => {
                let mut line = path.remove(n);
                // A straight line's middle point that wasn't pulled aside
                // (it has no handles, and is where it was, or between two
                // ends alone) was only shown: it isn't kept.
                let last = line.anchors.len().saturating_sub(1);
                if let Some(c) = self.path_edit.middle
                    && let Some(m) = (1..last).find(|&k| {
                        let a = &line.anchors[k];
                        !a.has_handles() && (last == 2 || a.p.dist(c) < 1e-6)
                    })
                {
                    line.anchors.remove(m);
                    self.path_edit.selected.retain(|&(s, k)| s != n || k != m);
                    for r in self.path_edit.selected.iter_mut().filter(|r| r.0 == n && r.1 > m) {
                        r.1 -= 1;
                    }
                }
                Some(Some(line))
            }
            LineSlot::At(_) | LineSlot::Gone => Some(None),
        };
        let outline_too = !self.path_edit.line_only;
        if outline_too && path.is_empty() {
            self.delete_selection(ed);
            self.path_edit.selected.clear();
            return;
        }
        // (An edit of the line alone leaves the outline as it's written.)
        let outline = (outline_too && self.outline_of(ed, i).as_deref() != Some(&path)).then_some(path);
        let mut lined = Vec::new();
        if line.is_some() {
            lined.push(ed.doc.shapes[i].uid);
            lined.extend(
                ed.sewn_alike(i)
                    .into_iter()
                    .filter(|&j| self.is_fill(ed, j))
                    .map(|j| ed.doc.shapes[j].uid),
            );
        }
        let routed = route.is_some();
        // (Nothing of it changed, as when a straight line's middle point,
        // which was only shown, is taken out: no step to undo.)
        let same_line = line.as_ref().is_none_or(|line| {
            ed.doc.shapes.iter().filter(|s| lined.contains(&s.uid)).all(|s| {
                let mut as_set = s.clone();
                set_fill_line(&mut as_set, line.as_ref());
                as_set.params.guide == s.params.guide
                    && as_set.params.fill_angle() == s.params.fill_angle()
            })
        });
        if outline.is_none() && !routed && same_line {
            return;
        }
        let live = live.filter(|_| outline.is_some());
        let uid = ed.doc.shapes[i].uid;
        let done = self.edit(ed, |d| {
            match (&live, &outline) {
                (Some((live, _)), _) => d.set_live_corners(i, live)?,
                (None, Some(p)) => d.set_path(i, p)?,
                (None, None) => {}
            }
            if let Some(line) = &line {
                for s in d.shapes.iter_mut().filter(|s| lined.contains(&s.uid)) {
                    set_fill_line(s, line.as_ref());
                }
            }
            if let Some((uid, via)) = route
                && let Some(s) = d.shapes.iter_mut().find(|s| s.uid == uid)
            {
                s.params.via = Some(via);
            }
            Ok(())
        });
        match done {
            Ok(()) => {
                self.status = what.into();
                if routed {
                    ed.names = ed.doc.object_names();
                }
                if let Some((live, picked)) = live {
                    // (Writing the path may have moved the object in the list.)
                    if ed.sel_index().is_none() {
                        ed.restore_selection(&[uid]);
                    }
                    self.pick_points_of(ed, live.base.len(), &picked);
                }
            }
            Err(e) => self.status = tr!("Couldn't edit the path: {error}", error = format!("{e:#}")),
        }
    }

    /// Pick the points the corners `picked` are drawn with now (there may
    /// be more or fewer than there were), beside those picked of the line
    /// and the connection, which come after the outline's `n` subpaths.
    fn pick_points_of(&mut self, ed: &mut Editor, n: usize, picked: &[AnchorRef]) {
        self.path_edit.selected.retain(|r| r.0 >= n);
        self.editable_path(ed);
        if let Some(c) = self.corners_now(ed) {
            let points: Vec<AnchorRef> = picked.iter().flat_map(|&k| Self::points_of_corner(c, k)).collect();
            self.path_edit.selected.extend(points);
            self.path_edit.selected.sort_unstable();
            self.path_edit.selected.dedup();
        }
    }

    pub fn begin_point_drag(&mut self, ed: &mut Editor, path: BezPath, start: P, grab: Grab, lead: Option<AnchorRef>) {
        // (One left hanging, its release missed, isn't carried into this.)
        self.cancel_point_drag(ed);
        let Some(index) = ed.sel_index().filter(|&i| ed.free(i)) else {
            return;
        };
        self.snap_targets(ed, Some(ed.doc.shapes[index].uid), false);
        self.path_edit.drag = Some(PointDrag {
            base_path: path.clone(),
            index,
            start,
            grab,
            lead,
            corner: None,
            corners: Vec::new(),
            radius: None,
            live: None,
            now: None,
            moved: false,
            shown: None,
            others: None,
            path,
        });
    }

    /// Start rounding from the widget of the corner at `at` (Illustrator's
    /// Live Corners, as VectorCraft has them): the corners it rounds all
    /// take the radius the pointer gives this one, more or less than they
    /// had. Direct Selection rounds the corners whose widgets show: the
    /// selected points', or all of them. The Selection tool rounds every
    /// corner of the shape, unless some were picked by clicking their
    /// widgets: then just those, or just this one when it isn't among them.
    pub fn begin_corner_drag(&mut self, ed: &mut Editor, path: Arc<BezPath>, at: AnchorRef, q: P) {
        let widgets = self.corner_widgets(ed);
        let Some(c) = widgets
            .iter()
            .find(|(c, _)| c.at_ref == at)
            .map(|(c, _)| *c)
        else {
            return;
        };
        let Some(now) = self.corners_now(ed) else {
            return;
        };
        let Some(live) = now.live.clone() else {
            return;
        };
        let drawn = now
            .corners
            .iter()
            .find(|(c, _)| c.at_ref == at)
            .map_or(0.0, |(_, r)| *r);
        let every: Vec<AnchorRef> = now.corners.iter().map(|(c, _)| c.at_ref).collect();
        let set: Vec<AnchorRef> = if self.tool == Tool::Select {
            let picked = &mut self.path_edit.selected;
            if picked.is_empty() {
                every
            } else {
                if !picked.contains(&at) {
                    *picked = vec![at];
                    self.path_edit.picks_at = ed.doc.rev();
                }
                self.path_edit.selected.clone()
            }
        } else {
            widgets.iter().map(|(c, _)| c.at_ref).collect()
        };
        self.begin_point_drag(ed, (*path).clone(), q, Grab::Corner, None);
        if let Some(d) = &mut self.path_edit.drag {
            d.corner = Some(c);
            d.corners = set;
            d.live = Some((live, drawn));
        }
    }

    pub fn update_point_drag(&mut self, ed: &mut Editor, q: P, mods: DragMods) {
        if let Some(d) = &mut self.path_edit.drag
            && let Grab::PullOne { at } = d.grab
        {
            let way = q - d.start;
            let sp = &d.base_path[at.0];
            if way.len() * self.view.scale as f64 / 10.0 < PULL_ONE_PX {
                return;
            }
            let Some(out) = missing_handle(sp, at.1, way) else {
                return;
            };
            // (From the point itself, whatever spot on it was pressed.)
            d.start = sp.anchors[at.1].p;
            d.grab = Grab::Handle { at, out, smooth: false };
        }
        let selected = self.path_edit.selected.clone();
        let Some(d) = &mut self.path_edit.drag else {
            return;
        };
        let uid = ed.doc.shapes.get(d.index).map(|s| s.uid);
        let (start, base_path, grab, lead) = (d.start, d.base_path.clone(), d.grab, d.lead);
        let gathered = d.others.is_some();
        // (A rounded corner's other point goes with the one dragged.)
        let dragged: Vec<AnchorRef> = match self.rounded_corners(ed) {
            Some((c, _)) if !gathered => Self::corners_of_points(c, &selected)
                .into_iter()
                .flat_map(|k| Self::points_of_corner(c, k))
                .chain(selected.iter().copied())
                .collect(),
            _ => selected.clone(),
        };
        let Some(d) = &mut self.path_edit.drag else {
            return;
        };
        // The rest of this path's points are targets too.
        // Not the points being dragged, nor a handle's own anchor (it
        // would snap onto it and vanish). (Neither the path nor what's
        // dragged changes under a drag: they're gathered once.)
        let others = d
            .others
            .get_or_insert_with(|| {
                let skip: Vec<AnchorRef> = match grab {
                    Grab::Anchors => dragged,
                    Grab::Handle { at, .. } | Grab::Pull { at } | Grab::PullOne { at } => vec![at],
                    _ => vec![],
                };
                crate::editor::snap::anchors_except(&base_path, &skip).into()
            })
            .clone();
        self.snap_targets(ed, uid, true);
        let mut delta = q - start;
        // The grabbed point snaps (Shift: keeps to 45° from where it was,
        // sliding into line with a target); the others move with it. With
        // the freeing key held, it snaps to nothing.
        let free = self.guides().free;
        match grab {
            Grab::Anchors => {
                if free {
                    if mods.shift && delta.len() > 0.0 {
                        delta = bezier::constrain_45(P::default(), delta);
                    }
                } else if let Some((s, k)) = lead
                    && let Some(a) = base_path.get(s).and_then(|sp| sp.anchors.get(k))
                {
                    let from = mods.shift.then_some(a.p);
                    delta = self.snap_point(a.p + delta, from, mods.shift, &others) - a.p;
                } else if mods.shift && delta.len() > 0.0 {
                    delta = bezier::constrain_45(P::default(), delta);
                }
            }
            Grab::Handle {
                at: (s, k), out, ..
            } => {
                let a = base_path[s].anchors[k];
                let h = if out { a.h_out } else { a.h_in };
                // Level and upright from its anchor, other points.
                delta = self.snap_point(h + delta, Some(a.p), mods.shift, &others) - h;
            }
            Grab::Pull { at: (s, k) } => {
                // The leading handle under the pointer, level and upright
                // from its point too.
                let a = base_path[s].anchors[k];
                delta = self.snap_point(a.p + delta, Some(a.p), mods.shift, &others) - a.p;
            }
            Grab::Segment { .. } | Grab::Corner | Grab::PullOne { .. } => {}
        }
        let px = 10.0 / self.view.scale as f64;
        // (A connection's two ends stay where they are, whatever is
        // dragged, and take no handles.)
        let ends = self.path_edit.route.as_ref().and_then(|r| {
            let sp = base_path.get(r.at)?;
            Some((r.at, *sp.anchors.first()?, *sp.anchors.last()?))
        });
        // (A straight line's middle point, while it isn't the fill's yet.)
        let middle = match (self.path_edit.middle, self.path_edit.line) {
            (Some(_), LineSlot::At(n)) => Some(n),
            _ => None,
        };
        // With the Fill Angle tool, a smooth point of the fill's line on
        // its own (or a point in a straight stretch of it) bends the line
        // through it, as the Curvature tool drags a point: only the two
        // stretches at it change, and an end next to it that curves still
        // curves into them. A corner, like a Peak's point, just moves.
        let bend = match (self.tool, grab, lead, self.path_edit.line) {
            (Tool::Angle, Grab::Anchors, Some((s, k)), LineSlot::At(n))
                if s == n && middle.is_none() && selected == [(s, k)] =>
            {
                base_path
                    .get(s)
                    .filter(|sp| !bezier::open_end(sp, k) && (bezier::curvature_is_smooth(sp, k) || in_a_straight(sp, k)))
                    .map(|_| (s, k))
            }
            _ => None,
        };
        let Some(d) = &mut self.path_edit.drag else {
            return;
        };
        let mut path = base_path;
        match d.grab {
            Grab::PullOne { .. } => return,
            Grab::Pull { at: (s, k) } => {
                let a = &mut path[s].anchors[k];
                if delta.len() > 1e-9 {
                    a.h_out = a.p + delta;
                    a.h_in = a.p - delta;
                }
            }
            Grab::Corner => {
                let (Some(c), Some((live, drawn))) = (d.corner, &d.live) else {
                    return;
                };
                // Until the pointer has left the press, nothing: a widget
                // pressed and held, or nudged a hair, rounds no corner.
                if !d.moved && delta.len() < 3.0 * px {
                    return;
                }
                d.moved = true;
                // From the radius it's drawn at, by how far the pointer has
                // gone along the corner's bisector; no more than fits.
                let set = |live: &LiveCorners, r: f64| {
                    let mut now = live.clone();
                    for &k in &d.corners {
                        now.set_radius(k, r);
                    }
                    now
                };
                let asked = (drawn + c.radius_change(delta)).max(0.0);
                let fits = set(live, asked).drawn(c.at_ref);
                let now = set(live, asked.min(fits));
                d.radius = Some(fits.min(asked));
                path = if now == *live { path } else { now.path() };
                d.now = Some(now);
            }
            Grab::Segment { s, a, t } => {
                bezier::bend_segment(&mut path[s], a, t, delta, !mods.alt);
            }
            Grab::Anchors if bend.is_some() => {
                let (s, k) = bend.unwrap_or_default();
                let sp = &mut path[s];
                let to = sp.anchors[k].p + delta;
                let last = sp.anchors.len() - 1;
                if last == 2 {
                    // (Three points: the arc of the circle through them,
                    // an end that was a corner one still.)
                    let ends = [sp.anchors[0].has_handles(), sp.anchors[2].has_handles()];
                    *sp = bezier::curvature_spline(
                        &[(sp.anchors[0].p, !ends[0]), (to, false), (sp.anchors[2].p, !ends[1])],
                        false,
                    );
                } else {
                    if !sp.anchors[k].has_handles() {
                        bezier::curvature_smooth(sp, k);
                    }
                    bezier::curvature_move(sp, k, to);
                    for end in [k - 1, k + 1] {
                        if (end == 0 || end == last) && sp.anchors[end].has_handles() {
                            bezier::curvature_smooth(sp, end);
                        }
                    }
                }
            }
            Grab::Anchors => {
                for &(s, k) in &selected {
                    if let Some(a) = path.get_mut(s).and_then(|sp| sp.anchors.get_mut(k)) {
                        a.p = a.p + delta;
                        a.h_in = a.h_in + delta;
                        a.h_out = a.h_out + delta;
                    }
                }
            }
            Grab::Handle {
                at: (s, k),
                out,
                smooth,
            } => {
                let a = &mut path[s].anchors[k];
                let target = (if out { a.h_out } else { a.h_in }) + delta;
                let other = if out { a.h_in } else { a.h_out };
                // Smooth points stay smooth unless Option breaks them.
                let other = if smooth && !mods.alt {
                    let v = target - a.p;
                    let len = (other - a.p).len();
                    if v.len() > 1e-9 {
                        a.p - v * (len / v.len())
                    } else {
                        other
                    }
                } else {
                    other
                };
                if out {
                    (a.h_out, a.h_in) = (target, other);
                } else {
                    (a.h_in, a.h_out) = (target, other);
                }
            }
        }
        // Only the outline follows the pointer: rewriting the SVG and
        // re-planning every stitch each frame made dragging crawl on big
        // designs. The document changes once, on release. (A corner being
        // rounded shows in the stitches too, without the SVG: see
        // `show_corner_drag`.)
        if let Some((at, first, last)) = ends
            && let Some(sp) = path.get_mut(at)
            && let [a, .., b] = &mut sp.anchors[..]
        {
            (*a, *b) = (first, last);
        }
        // A straight line's middle point: pulled aside, the line bends
        // through it as an arc of the circle through its ends and it
        // (each end curving into it, as the Curvature tool curves three
        // points); with an end pulled, it stays in the middle of a line
        // that's straight still.
        if let Some(n) = middle
            && matches!(d.grab, Grab::Anchors)
            && let Some(sp) = path.get_mut(n)
            && let [a, m, b] = &mut sp.anchors[..]
        {
            if selected.contains(&(n, 1)) {
                *sp = bezier::curvature_spline(&[(a.p, false), (m.p, false), (b.p, false)], false);
            } else {
                *m = bezier::Anchor::corner(a.p.lerp(b.p, 0.5));
            }
        }
        // The path's rounded corners are cut again as it goes, and stay live.
        let mut now = None;
        if !matches!(grab, Grab::Corner)
            && let Some((live, _)) = self.carried_corners(ed, &path)
            && self.rounded_corners(ed).is_some_and(|(_, was)| *was != live)
        {
            path.splice(..live.base.len(), live.path());
            now = Some(live);
        }
        let Some(d) = &mut self.path_edit.drag else {
            return;
        };
        if !matches!(grab, Grab::Corner) {
            d.now = now;
        }
        let same = d.path == path;
        d.path = path;
        if matches!(grab, Grab::Corner) && !same {
            self.show_corner_drag(ed);
        }
    }

    /// A corner being rounded shows as it goes: the shapes of the path take
    /// the geometry the rounded outline will give them (the SVG isn't
    /// touched until the drag ends), and where planning fits in a frame
    /// the stitches are planned from that, here and now. (A bigger
    /// design's outline follows alone, its stitches when the drag ends:
    /// asked of the worker at every move, no plan would be the newest long
    /// enough to be shown.)
    pub fn show_corner_drag(&mut self, ed: &mut Editor) {
        let Some(d) = &mut self.path_edit.drag else {
            return;
        };
        // The document was read afresh under the drag (a save, an edit by
        // a shortcut): its shapes are no longer the ones this began with.
        if d.shown
            .as_ref()
            .is_some_and(|(rev, _)| *rev != ed.doc.rev())
        {
            self.path_edit.drag = None;
            return;
        }
        let Some(shape) = ed.doc.shapes.get(d.index) else {
            return;
        };
        if d.shown.is_none() {
            let id = shape.id.clone();
            let was = ed
                .doc
                .shapes
                .iter()
                .enumerate()
                .filter(|(i, s)| *i == d.index || (!id.is_empty() && s.id == id))
                .map(|(_, s)| (s.uid, s.geometry.clone(), s.satin_guides.clone()))
                .collect();
            d.shown = Some((ed.doc.rev(), was));
        }
        if let Some((_, was)) = &d.shown {
            for (uid, _, guides) in was {
                if let Some(s) = ed.doc.shapes.iter_mut().find(|s| s.uid == *uid) {
                    s.satin_guides = guides.clone();
                }
            }
        }
        ed.doc.preview_path(d.index, &d.path);
        if !ed.planner.slow && !self.stitches_can_wait() {
            ed.dirty = true;
            self.replan_if_quick(ed);
        }
    }

    /// Put back the shapes a corner drag showed its result in. (Not into
    /// a document that has changed since: its shapes were read afresh.)
    pub fn unshow_corner_drag(&mut self, ed: &mut Editor, shown: Option<CornerPreview>) {
        let Some((rev, was)) = shown else { return };
        if ed.doc.rev() != rev {
            return;
        }
        for (uid, geometry, guides) in was {
            if let Some(s) = ed.doc.shapes.iter_mut().find(|s| s.uid == uid) {
                s.geometry = geometry;
                s.satin_guides = guides;
            }
        }
        ed.dirty = true;
    }

    /// Drop the point drag in progress, nothing changed.
    pub fn cancel_point_drag(&mut self, ed: &mut Editor) {
        if let Some(d) = self.path_edit.drag.take() {
            self.unshow_corner_drag(ed, d.shown);
        }
    }

    pub fn end_point_drag(&mut self, ed: &mut Editor) {
        let Some(d) = self.path_edit.drag.take() else {
            return;
        };
        // The undo step keeps the shapes as they were before the drag.
        self.unshow_corner_drag(ed, d.shown);
        if matches!(d.grab, Grab::Corner) {
            if let (Some(now), Some((was, _))) = (d.now, d.live)
                && now != was
            {
                self.commit_corners(ed, now, &d.corners);
            }
            // The stitches of what the drag left, before this frame draws
            // (they followed the drag; a frame of the old ones would flicker).
            self.plan_after_gesture(ed);
            return;
        }
        if d.path != d.base_path {
            let what = match d.grab {
                Grab::Anchors => tr("Moved points."),
                Grab::Handle { .. } | Grab::Segment { .. } | Grab::PullOne { .. } => tr("Reshaped the curve."),
                Grab::Corner => tr("Rounded the corners."),
                Grab::Pull { .. } => tr("Made a smooth point."),
            };
            let live = d.now.map(|live| {
                let picked = self
                    .corners_now(ed)
                    .map_or(Vec::new(), |c| Self::corners_of_points(c, &self.path_edit.selected));
                (live, picked)
            });
            self.commit_path_with(ed, d.path, live, what);
        }
    }

    /// Round the selected object's corners as `live` says, as one undo
    /// step. They stay live: the uncut outline and the radii are kept with
    /// the path, so the same widgets round them more or less afterwards.
    /// `rounded`: the corners this changed, which stay picked (Selection
    /// tool) or selected (Direct Selection, as the points they are now).
    pub fn commit_corners(&mut self, ed: &mut Editor, live: LiveCorners, rounded: &[AnchorRef]) {
        let Some(i) = ed.sel_index().filter(|&i| ed.free(i)) else { return };
        let uid = ed.doc.shapes[i].uid;
        let sharp = live.is_plain();
        match self.edit(ed, |d| d.set_live_corners(i, &live)) {
            Ok(()) => {
                self.status = if sharp {
                    tr("Made the corners sharp.").into()
                } else {
                    tr("Rounded the corners.").into()
                }
            }
            Err(e) => {
                self.status = tr!("Couldn't round the corners: {error}", error = format!("{e:#}"));
                return;
            }
        }
        // (Writing the path may have moved the object in the list.)
        if ed.sel_index().is_none() {
            ed.restore_selection(&[uid]);
        }
        match self.tool {
            Tool::Select => self.path_edit.picks_at = ed.doc.rev(),
            // The points picked are now the points of the same corners.
            _ if !self.path_edit.selected.is_empty() => {
                self.path_edit.selected.clear();
                self.editable_path(ed);
                if let Some(c) = self.corners_now(ed) {
                    self.path_edit.selected = rounded
                        .iter()
                        .flat_map(|&k| Self::points_of_corner(c, k))
                        .collect();
                }
            }
            _ => {}
        }
    }

    /// Both selection tools need the first movement and the final pointer
    /// position. A quick swipe can start and finish in the same frame.
    fn track_corner_drag(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        rect: Rect,
        mods: DragMods,
    ) -> bool {
        if !self.path_edit.drag.as_ref().is_some_and(|d| matches!(d.grab, Grab::Corner)) {
            return false;
        }
        if input.escape {
            self.cancel_point_drag(ed);
            return true;
        }
        if (input.dragged_by(Button::Primary) || input.drag_stopped())
            && let Some(pos) = input.interact_pointer_pos()
        {
            self.update_point_drag(ed, self.view.to_design(rect, pos), mods);
            self.repaint = true;
        }
        if input.drag_stopped() || !input.primary_down() {
            self.end_point_drag(ed);
        } else {
            self.want_cursor(Glyph::CornerRadius);
        }
        true
    }

    /// Corner widgets with the Selection tool: dragging one rounds every
    /// corner of the selected shape; a click on one picks that corner (it
    /// fills in), and a drag then rounds just the picked ones. Shift-click
    /// picks more; a click on the only one picked, or anywhere else, goes
    /// back to all of them. True when the pointer is a widget's this
    /// frame, and the Selection tool leaves it alone.
    pub fn corners_canvas(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        rect: Rect,
        mods: DragMods,
    ) -> bool {
        if self.tool != Tool::Select {
            return false;
        }
        if self.track_corner_drag(ed, input, rect, mods) {
            return true;
        }
        if self.drag.is_some() || self.marquee.is_some() {
            return false;
        }
        if !self.select_corners(ed) {
            // (Picked corners are one shape's, while it's the one selected.)
            self.path_edit.selected.clear();
            return false;
        }
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        let at = |s: &Workspace, ed: &Editor, pos: Option<Pos2>| s.corner_at(ed, s.view.to_design(rect, pos?));
        if input.drag_started_by(Button::Primary) {
            let Some(start) = input.press_origin.or(input.interact_pointer_pos()) else {
                return false;
            };
            let q = self.view.to_design(rect, start);
            let Some(c) = self.corner_at(ed, q) else {
                return false;
            };
            self.begin_corner_drag(ed, path, c, q);
            return self.track_corner_drag(ed, input, rect, mods);
        }
        if input.clicked() {
            let Some(c) = at(self, ed, input.interact_pointer_pos()) else {
                // The Selection tool's click: no corner stays picked.
                self.path_edit.selected.clear();
                return false;
            };
            let picked = &mut self.path_edit.selected;
            if mods.shift {
                match picked.iter().position(|x| *x == c) {
                    Some(k) => {
                        picked.remove(k);
                    }
                    None => picked.push(c),
                }
            } else if picked.as_slice() == [c] {
                picked.clear();
            } else {
                *picked = vec![c];
            }
            self.path_edit.picks_at = ed.doc.rev();
            let picked = &self.path_edit.selected;
            self.status = match picked.len() {
                0 => tr("Drag a corner's circle to round every corner.").into(),
                1 => tr("Drag to round just this corner. Shift-click picks more; click it again for all of them.").into(),
                n => trn!("Drag to round this {n} corner.", "Drag to round these {n} corners.", n = n),
            };
            return true;
        }
        if at(self, ed, input.hover_pos()).is_some() {
            self.system_cursor = Some(SystemCursor::PointingHand);
            return true;
        }
        false
    }

    /// Canvas input and drawing for the Direct Selection tool.
    pub fn direct_canvas(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
        tol: f64,
        mods: DragMods,
    ) {
        let path = self.editable_path(ed);
        if input.drag_started_by(Button::Primary) {
            let start = input.press_origin
                .or(input.interact_pointer_pos())
                .unwrap_or(rect.center());
            let q = self.view.to_design(rect, start);
            if let Some(h) = self.direct_transform_at(ed, rect, start, path.as_deref(), q, tol) {
                // The selection box's handle, before what's on the path:
                // the object resizes or turns, as with the Selection tool.
                self.begin_drag(ed, Some(h), q);
            } else {
                match self.direct_hit(ed, path.as_deref(), q, tol) {
                    Hit::Corner(at) => self.begin_corner_drag(ed, path.clone().unwrap(), at, q),
                    Hit::Handle(at, out) => {
                        let path = (**path.as_ref().unwrap()).clone();
                        let smooth = path[at.0].anchors[at.1].is_smooth();
                        self.begin_point_drag(ed, path, q, Grab::Handle { at, out, smooth }, None);
                    }
                    Hit::Anchor(a) if input.mods.command && self.can_pull_handle(ed, path.as_deref(), a) => {
                        self.path_edit.selected = vec![a];
                        self.begin_handle_pull(ed, (**path.as_ref().unwrap()).clone(), q, a);
                    }
                    Hit::Anchor(a) => {
                        if !self.path_edit.selected.contains(&a) {
                            if !mods.shift {
                                self.path_edit.selected.clear();
                            }
                            self.path_edit.selected.push(a);
                        }
                        self.begin_point_drag(ed,
                            (**path.as_ref().unwrap()).clone(),
                            q,
                            Grab::Anchors,
                            Some(a),
                        );
                    }
                    Hit::Segment(s, a, t) => {
                        self.press_segment(ed, (**path.as_ref().unwrap()).clone(), (s, a, t), q, mods);
                    }
                    // Shift on another object, its fill or its outline: it
                    // joins the selection (VectorCraft's `shift_press`,
                    // Illustrator), and the drag moves them all. One that's
                    // selected already stays so for the drag: it's a click
                    // that lets go of it.
                    Hit::Object(i) if mods.shift => {
                        if !ed.sel_indices().contains(&i) {
                            self.add_to_selection(ed, i);
                        }
                        self.begin_drag(ed, None, q);
                    }
                    Hit::Object(i) => match self.outline_hit(ed, i, q, tol) {
                        // On another path's outline: that path, its points
                        // showing, and the point or segment pressed, as if it
                        // had been selected already (VectorCraft, Illustrator).
                        Some((path, Hit::Anchor(a))) => {
                            ed.set_selection(&[i]);
                            self.path_edit.line = LineSlot::None;
                            self.path_edit.line_only = false;
                            self.path_edit.route = None;
                            self.path_edit.middle = None;
                            self.path_edit.points_of = Some(ed.doc.shapes[i].uid);
                            self.path_edit.selected = vec![a];
                            if input.mods.command && self.can_pull_handle(ed, Some(&path), a) {
                                self.begin_handle_pull(ed, (*path).clone(), q, a);
                            } else {
                                self.begin_point_drag(ed, (*path).clone(), q, Grab::Anchors, Some(a));
                            }
                        }
                        Some((path, Hit::Segment(s, a, t))) => {
                            ed.set_selection(&[i]);
                            self.path_edit.line = LineSlot::None;
                            self.path_edit.line_only = false;
                            self.path_edit.route = None;
                            self.path_edit.middle = None;
                            self.path_edit.points_of = Some(ed.doc.shapes[i].uid);
                            self.path_edit.selected.clear();
                            self.press_segment(ed, (*path).clone(), (s, a, t), q, mods);
                        }
                        // Its fill: the whole object moves, and with it the
                        // others selected, when it's one of several (as a
                        // drag on one of a selection moves the selection).
                        _ => {
                            if !ed.sel_indices().contains(&i) {
                                ed.set_selection(&[i]);
                                self.path_edit.selected.clear();
                            }
                            self.begin_drag(ed, None, q);
                        }
                    },
                    // Over nothing: a box to select points with.
                    Hit::Nothing => self.marquee = Some((q, q)),
                }
            }
        }
        if self.track_corner_drag(ed, input, rect, mods) {
            return;
        }
        if input.dragged_by(Button::Primary)
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            if self.path_edit.drag.is_some() {
                self.update_point_drag(ed, q, mods);
                self.repaint = true;
            } else if self.drag.is_some() {
                self.update_drag(ed, q, mods);
                self.repaint = true;
            } else if let Some((_, to)) = &mut self.marquee {
                *to = q;
                self.repaint = true;
            }
        }
        if input.drag_stopped() {
            self.end_point_drag(ed);
            self.end_drag(ed);
            self.panning = false;
            if let Some((a, b)) = self.marquee.take() {
                self.finish_point_box(ed, a, b, Mode::of(input));
            }
        }
        if input.clicked()
            && let Some(pos) = input.interact_pointer_pos()
            && self.direct_transform_at(ed, rect, pos, path.as_deref(), self.view.to_design(rect, pos), tol).is_none()
        {
            let q = self.view.to_design(rect, pos);
            let convert = input.mods.command && !mods.shift;
            match self.direct_hit(ed, path.as_deref(), q, tol) {
                Hit::Anchor(a) if convert && self.takes_handles(ed, path.as_deref(), a) => {
                    self.convert_point(ed, a);
                }
                Hit::Anchor(a) => {
                    if mods.shift {
                        if let Some(k) = self.path_edit.selected.iter().position(|x| *x == a) {
                            self.path_edit.selected.remove(k);
                        } else {
                            self.path_edit.selected.push(a);
                        }
                    } else {
                        self.path_edit.selected = vec![a];
                    }
                }
                // A corner's widget: its point, so that the next drag on
                // the widget rounds that corner alone (VectorCraft's way).
                Hit::Corner(at) => {
                    // (A rounded corner is two points: both.)
                    let points = self
                        .corners_now(ed)
                        .map_or(Vec::new(), |c| Self::points_of_corner(c, at));
                    let sel = &mut self.path_edit.selected;
                    if !mods.shift {
                        *sel = points;
                    } else if points.iter().all(|a| sel.contains(a)) {
                        sel.retain(|a| !points.contains(a));
                    } else {
                        for a in points {
                            if !sel.contains(&a) {
                                sel.push(a);
                            }
                        }
                    }
                }
                Hit::Handle(..) => {}
                Hit::Segment(..) => self.path_edit.selected.clear(),
                // Shift-click an object: into the selection, or out of it.
                Hit::Object(i) if mods.shift => {
                    if ed.sel_indices().contains(&i) {
                        ed.toggle_selected(i);
                    } else {
                        self.add_to_selection(ed, i);
                    }
                }
                Hit::Object(i) => {
                    // On its outline: the point clicked, or the segment's two.
                    let picked = match self.outline_hit(ed, i, q, tol) {
                        Some((_, Hit::Anchor(a))) => vec![a],
                        Some((p, Hit::Segment(s, a, _))) => {
                            vec![(s, a), (s, (a + 1) % p[s].anchors.len())]
                        }
                        _ => Vec::new(),
                    };
                    ed.set_selection(&[i]);
                    self.path_edit.points_of = Some(ed.doc.shapes[i].uid);
                    self.path_edit.selected = picked;
                    if convert && let [a] = self.path_edit.selected[..] {
                        self.convert_point(ed, a);
                    }
                }
                Hit::Nothing => {
                    // (Editing an object's stitches: its points are let
                    // go of, not the object.)
                    if self.stitch_edit_index(ed).is_none() {
                        ed.set_selection(&[]);
                        // (A shape the Brush or Pencil hold just made: a
                        // click off it hands the Brush or Pencil back.)
                        if let Some((back, _)) = self.brush_return.take() {
                            self.request_tool(back);
                        }
                    }
                    self.path_edit.selected.clear();
                }
            }
        }
        // A double-click on an object goes into its stitches, as with the
        // Selection tool: on its fill, or on its outline between two
        // points. (Not on a point, a handle or a corner's widget, which
        // are clicked one after another; not on its direction line or the
        // connection to it; and text is text.)
        // In an object's stitches already: a double-click off the object,
        // clear of its stitches, comes back out, as it comes out of a group
        // (and out of VectorCraft's and Illustrator's isolation mode; one
        // click there only lets go of the points picked). Off the object
        // itself, not off the box round it: beside an L or in the middle of
        // a ring is outside too. (And that is all the double-click does:
        // see `canvas`, where the Selection tool handed back doesn't take
        // it for its own and go into whatever is under the pointer.)
        if input.double_clicked()
            && !mods.shift
            && let Some(i) = self.stitch_edit_index(ed)
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            let path = self.editable_path(ed);
            let on_object = crate::editor::hit::hit_test_where(&ed.doc.shapes, q, tol, |k| k == i).is_some();
            if !on_object && matches!(self.direct_hit(ed, path.as_deref(), q, tol), Hit::Nothing) {
                self.exit_stitch_edit();
            }
        } else if input.double_clicked()
            && !mods.shift
            && self.stitch_edit_index(ed).is_none()
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            let path = self.editable_path(ed);
            let on = match self.direct_hit(ed, path.as_deref(), q, tol) {
                Hit::Object(i) => Some(i),
                Hit::Segment(s, ..)
                    if self.path_edit.line != LineSlot::At(s)
                        && self.path_edit.route.as_ref().is_none_or(|r| r.at != s) =>
                {
                    ed.sel_index()
                }
                _ => None,
            };
            if let Some(i) = on
                && !matches!(
                    ed.doc.stitches_editable(i),
                    Err(crate::document::NoStitchEdit::Text)
                )
            {
                ed.set_selection(&[i]);
                self.enter_stitch_edit(ed);
            }
        }
        let hover_box = input
            .hover_pos()
            .filter(|_| self.drag.is_none() && self.path_edit.drag.is_none() && self.marquee.is_none() && !self.panning)
            .and_then(|h| {
                let q = self.view.to_design(rect, h);
                self.direct_transform_at(ed, rect, h, path.as_deref(), q, tol)
            });
        if let Some(h) = hover_box {
            match h {
                crate::editor::tools::layout::Handle::Rotate => {
                    let c = self.view.to_screen(rect, self.selection_bounds(ed).center());
                    let hp = input.hover_pos().unwrap_or(c);
                    let d = hp - c;
                    self.want_cursor(Glyph::Rotate(d.y.atan2(d.x)));
                }
                _ => self.system_cursor = Some(SystemCursor::Handle(h)),
            }
            return;
        }
        let cursor = if let Some(drag) = &self.path_edit.drag {
            match drag.grab {
                Grab::Segment { .. } => Glyph::Reshape,
                _ => Glyph::Hollow(false),
            }
        } else if let Some(h) = input.hover_pos().filter(|_| self.drag.is_none() && self.marquee.is_none() && !self.panning) {
            let q = self.view.to_design(rect, h);
            let stitches = self.stitch_edit_index(ed).is_some();
            let hit = path.as_ref().map_or(Hit::Nothing, |p| {
                // Needle points have no bendable segments.
                if stitches {
                    self.point_hit(ed, p, q, tol)
                } else {
                    self.hover_path_hit(ed, p, q, tol)
                }
            });
            if let Some(path) = path.as_ref().filter(|_| hit != Hit::Nothing) {
                if let Hit::Anchor(at) = hit {
                    self.path_edit.hovered_anchor = Some(at);
                }
                self.highlight_point(overlay, rect, path, hit);
                match hit {
                    Hit::Anchor(a) if input.mods.command && self.takes_handles(ed, Some(path), a) => Glyph::Convert,
                    _ => direct_cursor(path, hit, true, mods.alt),
                }
            } else if !stitches && !mods.shift
                && let Some(i) = self.hovered.filter(|&i| ed.sel_index() != Some(i))
                && let Some((other, hit)) = self.outline_hit(ed, i, q, tol)
            {
                // The canvas already picked the frontmost object for this frame.
                self.highlight_point(overlay, rect, &other, hit);
                direct_cursor(&other, hit, ed.sel_indices().contains(&i), mods.alt)
            } else {
                Glyph::Hollow(false)
            }
        } else {
            Glyph::Hollow(false)
        };
        self.want_cursor(cursor);
    }

    /// The selection box's handle under `pos` for the shape the Brush or
    /// Pencil hold just made, unless a point, its handle or a corner's
    /// widget of the selected path is nearer: those are the point editor's,
    /// and sit on the box's corners and edges too. (The object's own box
    /// handles stay usable on the rest of the box and in the turn zone
    /// outside a corner.)
    fn direct_transform_at(
        &self,
        ed: &Editor,
        rect: Rect,
        pos: Pos2,
        path: Option<&BezPath>,
        q: P,
        tol: f64,
    ) -> Option<crate::editor::tools::layout::Handle> {
        if !self.direct_shape_box(ed) {
            return None;
        }
        let handle = self.handle_at(ed, rect, pos)?;
        let r = self.selection_screen_rect(ed, rect)?;
        let hd = handle_positions(r)
            .into_iter()
            .find_map(|(h, p)| (h == handle).then(|| p.distance(pos)));
        if let (Some(p), Some(hd)) = (path, hd)
            && let Some(ps) = match self.path_hit(ed, p, q, tol) {
                Hit::Anchor(a) => p.get(a.0).and_then(|sp| sp.anchors.get(a.1)).map(|an| self.view.to_screen(rect, an.p)),
                Hit::Handle(a, out) => Some(self.view.to_screen(rect, handle_pos(p, a, out))),
                Hit::Corner(a) => p.get(a.0).and_then(|sp| sp.anchors.get(a.1)).map(|an| self.view.to_screen(rect, an.p)),
                _ => None,
            }
            && pos.distance(ps) < hd
        {
            return None;
        }
        Some(handle)
    }

    /// Whether anchor `at` can have handles. (Needle points take none, nor
    /// do a connection's ends, nor the points of a line that's straight
    /// still.)
    fn takes_handles(&self, ed: &Editor, path: Option<&BezPath>, at: AnchorRef) -> bool {
        self.stitch_edit_index(ed).is_none()
            && path.is_some_and(|p| !self.locked(p, at))
            && !(self.path_edit.middle.is_some() && self.path_edit.line == LineSlot::At(at.0))
    }

    /// Whether ⌘ (Ctrl) and a drag from anchor `at` pulls handles out of
    /// it: it's missing one, or both.
    fn can_pull_handle(&self, ed: &Editor, path: Option<&BezPath>, at: AnchorRef) -> bool {
        self.takes_handles(ed, path, at)
            && path
                .and_then(|p| p.get(at.0))
                .is_some_and(|sp| missing_handle(sp, at.1, P::default()).is_some())
    }

    /// Start pulling handles out of point `at`, pressed at `q`: a corner's
    /// two at once, as the Anchor Point tool does, or the one it's missing.
    fn begin_handle_pull(&mut self, ed: &mut Editor, path: BezPath, q: P, at: AnchorRef) {
        let a = path[at.0].anchors[at.1];
        if a.has_handles() {
            self.begin_point_drag(ed, path, q, Grab::PullOne { at }, None);
        } else {
            // From the point itself, whatever spot on it was pressed.
            self.begin_point_drag(ed, path, a.p, Grab::Pull { at }, None);
        }
    }

    /// ⌘ (Ctrl) and a click on point `(s, k)` of the selected path: a
    /// smooth point or one with a handle becomes a corner, a corner smooth.
    /// It's the one picked after.
    fn convert_point(&mut self, ed: &mut Editor, (s, k): AnchorRef) {
        self.path_edit.selected = vec![(s, k)];
        if ed.sel_index().is_none_or(|i| !ed.free(i)) {
            return;
        }
        let Some(path) = self.editable_path(ed) else {
            return;
        };
        let mut path = (*path).clone();
        flip_handles(&mut path[s], k);
        self.commit_path(ed, path, tr("Converted the point."));
    }

    /// Leave the point's selection visible inside a high-contrast outline.
    fn highlight_point(&self, overlay: &mut Overlay, rect: Rect, path: &BezPath, hit: Hit) {
        let halo = Stroke::new(4.0, Color32::WHITE);
        let ink = Stroke::new(2.0, BLUE);
        match hit {
            Hit::Anchor((s, k)) => {
                let c = self.view.to_screen(rect, path[s].anchors[k].p);
                let r = Rect::from_center_size(c, Vec2::splat(11.0));
                overlay.rect_stroke(r, 0.0, halo, StrokeKind::Middle);
                overlay.rect_stroke(r, 0.0, ink, StrokeKind::Middle);
            }
            Hit::Handle(a, out) => {
                let c = self.view.to_screen(rect, handle_pos(path, a, out));
                overlay.circle_stroke(c, 6.0, halo);
                overlay.circle_stroke(c, 6.0, ink);
            }
            _ => {}
        }
    }

    /// Canvas input for the Fill Angle tool on the line across the
    /// selected fill (a straight one, where the fill has just an angle):
    /// click it to add a point, drag a point or a handle to move it (the
    /// line bends with it), click a point to pick it (Delete takes it
    /// away). True when the pointer was the line's: a drag from anywhere
    /// else, the line itself between its points too, is the tool's own, a
    /// new angle (a drag across the middle of a fill is how its angle is
    /// set, and its line runs through there).
    pub fn angle_line_canvas(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        rect: Rect,
        tol: f64,
        mods: DragMods,
    ) -> bool {
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        let hit = |s: &Self, q: P| -> Hit {
            for (a, out) in s.shown_handles(&path) {
                if path[a.0].anchors[a.1].has_handles() && (handle_pos(&path, a, out) - q).len() <= tol {
                    return Hit::Handle(a, out);
                }
            }
            if let Some(a) = bezier::hit_anchor(&path, q, tol) {
                return Hit::Anchor(a);
            }
            match bezier::hit_segment(&path, q, tol) {
                Some((s, a, t)) => Hit::Segment(s, a, t),
                None => Hit::Nothing,
            }
        };
        let mut used = false;
        if input.drag_started_by(Button::Primary) {
            let start = input.press_origin
                .or(input.interact_pointer_pos())
                .unwrap_or(rect.center());
            let q = self.view.to_design(rect, start);
            match hit(self, q) {
                Hit::Handle(at, out) => {
                    let smooth = path[at.0].anchors[at.1].is_smooth();
                    self.begin_point_drag(ed, (*path).clone(), q, Grab::Handle { at, out, smooth }, None);
                }
                Hit::Anchor(a) => {
                    if !self.path_edit.selected.contains(&a) {
                        if !mods.shift {
                            self.path_edit.selected.clear();
                        }
                        self.path_edit.selected.push(a);
                    }
                    self.begin_point_drag(ed, (*path).clone(), q, Grab::Anchors, Some(a));
                }
                _ => {}
            }
        }
        if input.dragged_by(Button::Primary)
            && self.path_edit.drag.is_some()
            && let Some(pos) = input.interact_pointer_pos()
        {
            self.update_point_drag(ed, self.view.to_design(rect, pos), mods);
            self.repaint = true;
            used = true;
        }
        if input.drag_stopped() && self.path_edit.drag.is_some() {
            self.end_point_drag(ed);
            used = true;
        }
        if input.clicked()
            && let Some(pos) = input.interact_pointer_pos()
        {
            match hit(self, self.view.to_design(rect, pos)) {
                Hit::Anchor(a) => {
                    let sel = &mut self.path_edit.selected;
                    match sel.iter().position(|x| *x == a) {
                        Some(k) if mods.shift => {
                            sel.remove(k);
                        }
                        None if mods.shift => sel.push(a),
                        _ => *sel = vec![a],
                    }
                    used = true;
                }
                Hit::Segment(s, a, t) => {
                    if ed.sel_index().is_some_and(|i| !ed.free(i)) {
                        return false;
                    }
                    let mut path = (*path).clone();
                    let r = bezier::split(&mut path, s, a, t);
                    self.path_edit.selected = vec![r];
                    self.commit_path(ed, path, tr("Added a point."));
                    used = true;
                }
                Hit::Handle(..) => used = true,
                _ => self.path_edit.selected.clear(),
            }
        }
        used || self.path_edit.drag.is_some()
    }

    /// Object `i` selected too. The one whose points show stays the one it
    /// was (its picked points with it); with nothing selected, it's this.
    pub fn add_to_selection(&mut self, ed: &mut Editor, i: usize) {
        let mut sel = ed.sel_indices();
        if !sel.contains(&i) {
            sel.push(i);
            ed.set_selection(&sel);
        }
    }

    /// A press on a segment of the selected path: a curved one bends (Option
    /// bends a straight one too); a straight one moves, both ends with it.
    pub fn press_segment(
        &mut self,
        ed: &mut Editor,
        path: BezPath,
        (s, a, t): (usize, usize, f64),
        q: P,
        mods: DragMods,
    ) {
        let b = (a + 1) % path[s].anchors.len();
        if bends(&path[s], a) || mods.alt {
            self.path_edit.selected.clear();
            self.begin_point_drag(ed, path, q, Grab::Segment { s, a, t }, None);
        } else if self.path_edit.route.as_ref().is_some_and(|r| r.at == s) {
            // A straight stretch of a connection: a point pulled out of
            // it where it was pressed (its ends can't go with it).
            let mut path = path;
            let r = self.add_point(&mut path, s, a, t);
            self.path_edit.selected = vec![r];
            self.begin_point_drag(ed, path, q, Grab::Anchors, Some(r));
        } else {
            if !mods.shift {
                self.path_edit.selected.clear();
            }
            for r in [(s, a), (s, b)] {
                if !self.path_edit.selected.contains(&r) {
                    self.path_edit.selected.push(r);
                }
            }
            self.begin_point_drag(ed, path, q, Grab::Anchors, None);
        }
    }

    /// Whether `q` is on object `i`'s outline (not just inside it): the
    /// point or segment there, with the outline.
    pub fn outline_hit(&mut self, ed: &mut Editor, i: usize, q: P, tol: f64) -> Option<(Arc<BezPath>, Hit)> {
        let path = self.outline_of(ed, i)?;
        if let Some(a) = bezier::hit_anchor(&path, q, tol) {
            return Some((path, Hit::Anchor(a)));
        }
        let (s, a, t) = bezier::hit_segment(&path, q, tol)?;
        Some((path, Hit::Segment(s, a, t)))
    }

    /// Canvas input for the Anchor Point tool (Shift+C), as Illustrator's:
    /// click a smooth point to make it a corner; drag from a point to pull
    /// out smooth handles; drag a handle to move it on its own (click its
    /// end to take it back in); drag a segment, straight or curved, to bend
    /// it. Shift-drag a point to move it.
    pub fn anchor_canvas(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
        tol: f64,
        mods: DragMods,
    ) {
        let path = self.editable_path(ed);
        if input.drag_started_by(Button::Primary) {
            let start = input.press_origin
                .or(input.interact_pointer_pos())
                .unwrap_or(rect.center());
            let q = self.view.to_design(rect, start);
            match self.direct_hit(ed, path.as_deref(), q, tol) {
                Hit::Handle(at, out) => {
                    let grab = Grab::Handle {
                        at,
                        out,
                        smooth: false,
                    };
                    self.begin_point_drag(ed, (**path.as_ref().unwrap()).clone(), q, grab, None);
                }
                Hit::Anchor(a) if mods.shift => {
                    self.path_edit.selected = vec![a];
                    self.begin_point_drag(ed, 
                        (**path.as_ref().unwrap()).clone(),
                        q,
                        Grab::Anchors,
                        Some(a),
                    );
                }
                Hit::Anchor(a) => {
                    let path = (**path.as_ref().unwrap()).clone();
                    // From the point itself, whatever spot on it was pressed.
                    let at = path[a.0].anchors[a.1].p;
                    self.begin_point_drag(ed, path, at, Grab::Pull { at: a }, None);
                }
                Hit::Segment(s, a, t) => {
                    self.begin_point_drag(ed, 
                        (**path.as_ref().unwrap()).clone(),
                        q,
                        Grab::Segment { s, a, t },
                        None,
                    );
                }
                Hit::Object(i) => {
                    if ed.sel_index() != Some(i) {
                        ed.set_selection(&[i]);
                        self.path_edit.selected.clear();
                    }
                }
                Hit::Corner(_) | Hit::Nothing => self.panning = true,
            }
        }
        if input.dragged_by(Button::Primary)
            && let Some(pos) = input.interact_pointer_pos()
            && self.path_edit.drag.is_some()
        {
            self.update_point_drag(ed, self.view.to_design(rect, pos), mods);
            self.repaint = true;
        }
        if input.drag_stopped() {
            self.end_point_drag(ed);
            self.panning = false;
        }
        if input.clicked()
            && let Some(pos) = input.interact_pointer_pos()
        {
            let q = self.view.to_design(rect, pos);
            match self.direct_hit(ed, path.as_deref(), q, tol) {
                Hit::Anchor((s, k)) => {
                    let mut path = (**path.as_ref().unwrap()).clone();
                    let a = &mut path[s].anchors[k];
                    if a.has_handles() {
                        a.h_in = a.p;
                        a.h_out = a.p;
                        self.commit_path(ed, path, tr("Made a corner point."));
                    } else {
                        self.status = tr("Already a corner: drag from it to pull out handles.").into();
                    }
                }
                Hit::Handle((s, k), out) => {
                    // A click on a handle's end takes just that handle in.
                    let mut path = (**path.as_ref().unwrap()).clone();
                    let a = &mut path[s].anchors[k];
                    if out {
                        a.h_out = a.p;
                    } else {
                        a.h_in = a.p;
                    }
                    self.commit_path(ed, path, tr("Took the handle in."));
                }
                Hit::Object(i) => {
                    ed.set_selection(&[i]);
                    self.path_edit.selected.clear();
                }
                Hit::Nothing => {
                    // (Editing an object's stitches: its points are let
                    // go of, not the object.)
                    if self.stitch_edit_index(ed).is_none() {
                        ed.set_selection(&[]);
                    }
                    self.path_edit.selected.clear();
                }
                Hit::Segment(..) | Hit::Corner(_) => {}
            }
        }
        let mut cursor = Glyph::Convert;
        if self.path_edit.drag.is_none() && !self.panning
            && let (Some(h), Some(path)) = (input.hover_pos(), path.as_deref())
        {
            let hit = self.path_hit(ed, path, self.view.to_design(rect, h), tol);
            self.highlight_point(overlay, rect, path, hit);
            if matches!(hit, Hit::Segment(..)) {
                cursor = Glyph::Reshape;
            }
        }
        self.want_cursor(cursor);
    }

    /// Add Anchor Point (+) and Delete Anchor Point (-): click a path's
    /// outline to add a point there (its shape unchanged), or a point to
    /// take it out. Option swaps them while held. A path that isn't
    /// selected is picked up by the click. Dragging pans.
    pub fn point_tool_canvas(
        &mut self,
        ed: &mut Editor,
        input: &CanvasInput,
        overlay: &mut Overlay,
        rect: Rect,
        tol: f64,
        alt: bool,
    ) {
        let add = (self.tool == Tool::AddAnchor) != alt;
        self.want_cursor(Glyph::Pen(if add { "+" } else { "-" }));
        if !add && !self.panning && !input.clicked()
            && let Some(h) = input.hover_pos()
        {
            let q = self.view.to_design(rect, h);
            let anchor = |path: Arc<BezPath>| bezier::hit_anchor(&path, q, tol).map(|a| (path, a));
            let target = self.editable_path(ed).and_then(anchor).or_else(|| {
                let i = self.hovered.filter(|&i| ed.sel_index() != Some(i))?;
                self.outline_of(ed, i).and_then(anchor)
            });
            if let Some((path, a)) = target {
                self.highlight_point(overlay, rect, &path, Hit::Anchor(a));
            }
        }
        if input.drag_started_by(Button::Primary) {
            self.panning = true;
        }
        if input.drag_stopped() {
            self.panning = false;
        }
        if !input.clicked() {
            return;
        }
        let Some(pos) = input.interact_pointer_pos() else {
            return;
        };
        let q = self.view.to_design(rect, pos);
        // On the selected path, else the one under the pointer.
        let mut path = self.editable_path(ed);
        let on_selected = path.as_ref().is_some_and(|p| {
            if add {
                bezier::hit_segment(p, q, tol).is_some()
            } else {
                bezier::hit_anchor(p, q, tol).is_some()
            }
        });
        if !on_selected && self.stitch_edit_index(ed).is_none() {
            match ed.pick(q, tol) {
                Some(i) if ed.sel_index() != Some(i) => {
                    ed.set_selection(&[i]);
                    self.path_edit.selected.clear();
                    path = self.editable_path(ed);
                }
                _ => {}
            }
        }
        let Some(path) = path else {
            self.status = if ed.sel_index().is_some() {
                tr("This object has no points to edit.").into()
            } else if add {
                tr("Click a path's outline to add a point.").into()
            } else {
                tr("Click a path's point to delete it.").into()
            };
            return;
        };
        if ed.sel_index().is_some_and(|i| !ed.free(i)) {
            return;
        }
        let mut path = (*path).clone();
        if add {
            if let Some((s, a, t)) = bezier::hit_segment(&path, q, tol) {
                let live = self.corners_with_point(ed, &path, s, a, t);
                let r = self.add_point(&mut path, s, a, t);
                self.path_edit.selected = vec![r];
                self.commit_path_with(ed, path, live, tr("Added a point."));
            } else {
                self.status = tr("Click on the outline to add a point there.").into();
            }
        } else if let Some(a) = bezier::hit_anchor(&path, q, tol) {
            if self.locked(&path, a) {
                self.status = locked_end();
                return;
            }
            let live = self.corners_without(ed, &[a]);
            self.delete_points(&mut path, &[a]);
            self.path_edit.selected.clear();
            self.commit_path_with(ed, path, live, tr("Deleted a point."));
        } else {
            self.status = tr("Click on a point to delete it.").into();
        }
    }

    /// What Option lends the Pen over the selected path: the Anchor Point
    /// tool's handle (moves alone) or segment (bends) under `q`.
    pub fn alt_reshape_hit(&mut self, ed: &mut Editor, q: P, tol: f64) -> Option<bool> {
        let path = self.editable_path(ed)?;
        self.path_edit.show_all = true;
        match self.direct_hit(ed, Some(&path), q, tol) {
            Hit::Handle(..) => Some(true),
            Hit::Segment(..) => Some(false),
            _ => None,
        }
    }

    /// Start that gesture: true when it began.
    pub fn alt_reshape_begin(&mut self, ed: &mut Editor, q: P, tol: f64) -> bool {
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        self.path_edit.show_all = true;
        match self.direct_hit(ed, Some(&path), q, tol) {
            Hit::Handle(at, out) => {
                let grab = Grab::Handle {
                    at,
                    out,
                    smooth: false,
                };
                self.begin_point_drag(ed, (*path).clone(), q, grab, None);
                true
            }
            Hit::Segment(s, a, t) => {
                self.begin_point_drag(ed, (*path).clone(), q, Grab::Segment { s, a, t }, None);
                true
            }
            _ => false,
        }
    }

    /// Follow the pointer (smooth points stay smooth while bending).
    pub fn alt_reshape_drag(&mut self, ed: &mut Editor, q: P, shift: bool) {
        let mods = DragMods {
            shift,
            alt: false,
            snap: self.guides().smart,
            tol: 0.0,
        };
        self.update_point_drag(ed, q, mods);
    }

    /// Finish it. A click without moving on a handle's end takes it in.
    pub fn alt_reshape_end(&mut self, ed: &mut Editor, moved: bool) {
        if !moved && let Some(d) = self.path_edit.drag.take() {
            if let Grab::Handle {
                at: (s, k), out, ..
            } = d.grab
            {
                let mut path = d.base_path;
                let a = &mut path[s].anchors[k];
                if out {
                    a.h_out = a.p;
                } else {
                    a.h_in = a.p;
                }
                self.commit_path(ed, path, tr("Took the handle in."));
            }
            return;
        }
        self.end_point_drag(ed);
    }

    /// The selected objects' points as small filled squares (Selection
    /// tool). Skipped past a few thousand points, where they'd be a smear.
    pub fn draw_selected_points(&mut self, ed: &mut Editor, overlay: &mut Overlay, rect: Rect, color: Color32) {
        const MOST: usize = 4000;
        let mut shown = 0;
        for i in ed.sel_indices() {
            // Text is text, not its letters' outlines: a box, no points
            // (Direct Selection, or Create Outlines, is the way to its paths).
            if ed.doc.lettering(i).is_some() {
                continue;
            }
            let Some(path) = self.outline_of(ed, i) else {
                continue;
            };
            let n: usize = path.iter().map(|sp| sp.anchors.len()).sum();
            shown += n;
            if shown > MOST {
                return;
            }
            for sp in path.iter() {
                for a in &sp.anchors {
                    let c = self.view.to_screen(rect, a.p);
                    if rect.contains(c) {
                        overlay.rect_filled(
                            Rect::from_center_size(c, Vec2::splat(5.0)),
                            0.0,
                            color,
                        );
                    }
                }
            }
        }
    }

    /// Outline, anchors and handles of the object being edited.
    pub fn draw_path_edit(&mut self, ed: &mut Editor, overlay: &mut Overlay, rect: Rect) {
        // (Nor under a Distort & Transform window, which previews another
        // outline than the file's.)
        if self.drag.is_some() || self.window().distorting {
            return;
        }
        let Some(path) = self.editable_path(ed) else {
            return;
        };
        // (Stitches being edited: needle points along their thread.)
        if self.stitch_edit_index(ed).is_some() {
            self.draw_stitch_edit(ed, overlay, rect, &path);
            return;
        }
        let to = |p: P| self.view.to_screen(rect, p);
        // (A fill's direction line, in its own colour and with its arrow.)
        let line_at = match self.path_edit.line {
            LineSlot::At(n) => Some(n),
            _ => None,
        };
        // (And the connection the thread is sewn to it by, as connections
        // are drawn.)
        let route_at = self.path_edit.route.as_ref().map(|r| r.at);
        // (Neither, while points of the outline are dragged: they're out
        // of the way from the first of them picked, see `with_line`.)
        let shown = match [line_at, route_at].into_iter().flatten().min() {
            Some(n) if !self.path_edit.selected.is_empty() && self.path_edit.selected.iter().all(|&(s, _)| s < n) => n,
            _ => path.len(),
        };
        // Each subpath as one line, a curve sampled by its size on screen.
        for (s, sp) in path.iter().enumerate().take(shown) {
            let mut pts: Vec<Pos2> = Vec::new();
            for (a, b) in sp.segments() {
                let c = sp.cubic(a, b);
                let reach = (to(c[0]) - to(c[1])).length()
                    + (to(c[1]) - to(c[2])).length()
                    + (to(c[2]) - to(c[3])).length();
                let straight = c[1] == c[0] && c[2] == c[3];
                let n = if straight {
                    1
                } else {
                    ((reach / 6.0).ceil() as usize).clamp(2, 24)
                };
                let s = bezier::sample(&c, n);
                let skip = usize::from(!pts.is_empty());
                pts.extend(s.into_iter().skip(skip).map(to));
            }
            if pts.len() >= 2 && line_at == Some(s) {
                crate::editor::draw::draw_line_arrow(overlay, &pts, Stroke::new(2.0, LINE_COLOR));
                // (A straight one is the fill's angle: rows have no
                // direction, so it points both ways.)
                if self.path_edit.middle.is_some() && self.path_edit.drag.is_none() {
                    let back: Vec<Pos2> = pts.iter().rev().copied().collect();
                    crate::editor::draw::draw_line_arrow(overlay, &back, Stroke::new(2.0, LINE_COLOR));
                }
            } else if pts.len() >= 2 && route_at == Some(s) {
                crate::editor::draw::draw_route(overlay, &pts);
            } else if pts.len() >= 2 {
                overlay.add(Shape::line(pts, Stroke::new(1.0, BLUE)));
            }
        }
        for ((s, k), out) in self.shown_handles(&path) {
            let a = to(path[s].anchors[k].p);
            let h = to(handle_pos(&path, (s, k), out));
            overlay.line_segment([a, h], Stroke::new(1.0, BLUE));
            overlay.circle_filled(h, 3.0, BLUE);
        }
        let selected: std::collections::HashSet<AnchorRef> =
            self.path_edit.selected.iter().copied().collect();
        let seen = rect.expand(4.0);
        // (The ones picked last, on top: where a path comes back to the same
        // place, the points there later in it would cover them.)
        let mut picked = Vec::new();
        for (s, sp) in path.iter().enumerate().take(shown) {
            for (k, a) in sp.anchors.iter().enumerate() {
                let c = to(a.p);
                if !seen.contains(c) {
                    continue;
                }
                // (A connection's ends are drawn with it: they aren't
                // points to take hold of.)
                if route_at == Some(s) && (k == 0 || k + 1 == sp.anchors.len()) {
                    continue;
                }
                let r = Rect::from_center_size(c, Vec2::splat(6.0));
                if selected.contains(&(s, k)) {
                    picked.push(r);
                } else {
                    overlay.rect_filled(r, 0.0, Color32::WHITE);
                    overlay.rect_stroke(r, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Inside);
                }
            }
        }
        for r in picked {
            overlay.rect_filled(r, 0.0, BLUE);
        }
        // The connection's straight stretches, each with a point at its
        // middle to pull out (not while something's being dragged).
        if let Some(n) = route_at.filter(|&n| n < shown && self.path_edit.drag.is_none())
            && let Some(sp) = path.get(n)
        {
            for (a, m) in route_middles(sp) {
                let b = (a + 1) % sp.anchors.len();
                let c = to(m);
                if seen.contains(c) && middle_has_room(to(sp.anchors[a].p), to(sp.anchors[b].p)) {
                    draw_route_middle(overlay, c);
                }
            }
        }
        if !self.path_edit.line_only {
            self.draw_corner_widgets(ed, overlay, rect);
        }
    }

    /// Direct Selection's box as it's dragged: the points of the selected
    /// object inside it, as they'll be when it's let go (picked, or with
    /// `mode` taking away, not).
    pub fn draw_boxed_points(&mut self, ed: &mut Editor, overlay: &mut Overlay, rect: Rect, a: P, b: P, mode: Mode) {
        let Some(path) = self.editable_path(ed) else {
            return;
        };
        // (Its outline's, or its needle points: not its direction line's
        // or its connection's, which the box leaves alone.)
        let line = match self.path_edit.line {
            LineSlot::At(n) => n,
            _ => path.len(),
        };
        let outline = self.path_edit.route.as_ref().map_or(line, |r| r.at.min(line));
        let area = Rect::from_two_pos(self.view.to_screen(rect, a), self.view.to_screen(rect, b));
        for anchor in path.iter().take(outline).flat_map(|sp| &sp.anchors) {
            let c = self.view.to_screen(rect, anchor.p);
            if !area.contains(c) || !rect.contains(c) {
                continue;
            }
            let r = Rect::from_center_size(c, Vec2::splat(6.0));
            overlay.rect_filled(r, 0.0, if mode == Mode::Subtract { Color32::WHITE } else { BLUE });
            overlay.rect_stroke(r, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Inside);
        }
    }

    /// The Selection tool's corner widgets, on the one shape selected.
    pub fn draw_select_corners(&mut self, ed: &mut Editor, overlay: &mut Overlay, rect: Rect) {
        if self.path_edit.drag.is_none() && (self.drag.is_some() || !self.select_corners(ed)) {
            return;
        }
        if self.editable_path(ed).is_some() {
            self.draw_corner_widgets(ed, overlay, rect);
        }
    }

    /// Corner widgets: a ringed dot inside each corner to drag (filled in
    /// when the Selection tool has picked that corner); while one is
    /// dragged, the radius beside the pointer instead.
    pub fn draw_corner_widgets(&self, ed: &Editor, overlay: &mut Overlay, rect: Rect) {
        let Some(d) = &self.path_edit.drag else {
            let picked: &[AnchorRef] = if self.tool == Tool::Select {
                &self.path_edit.selected
            } else {
                &[]
            };
            // As heavy as the lines of the icons: a whole number of pixels.
            let line = crate::editor::draw::line_width(9.0, self.look.pixels_per_point);
            for (c, w) in self.corner_widgets(ed) {
                let w = self.view.to_screen(rect, w);
                let (fill, ink) = if picked.contains(&c.at_ref) {
                    (BLUE, Color32::WHITE)
                } else {
                    (Color32::WHITE, BLUE)
                };
                let r = if self.window().touch { 6.5 } else { 4.5 };
                overlay.circle_filled(w, r, fill);
                overlay.circle_stroke(w, r, Stroke::new(line, BLUE));
                overlay.circle_filled(w, r / 3.0, ink);
            }
            return;
        };
        if let Some(r) = d.radius
            && let Some(pos) = self.window().pointer
        {
            // (Clear of the finger.)
            let by = if self.window().touch { Vec2::new(-30.0, -62.0) } else { Vec2::new(14.0, 14.0) };
            overlay.label(pos + by,
                tr!("Radius {radius}", radius = crate::editor::units::fmt(r)),
            );
        }
    }

    /// Take the selected points out of the path being edited (the Delete
    /// key, and the needle points' menu). False when there's no path.
    pub fn delete_selected_points(&mut self, ed: &mut Editor) -> bool {
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        if ed.sel_index().is_some_and(|i| !ed.free(i)) {
            return false;
        }
        let mut path = (*path).clone();
        let had = !self.path_edit.selected.is_empty();
        self.path_edit.selected.retain(|&r| {
            path.get(r.0).is_some_and(|sp| {
                r.1 < sp.anchors.len()
                    && !self
                        .path_edit
                        .route
                        .as_ref()
                        .is_some_and(|x| x.at == r.0 && (r.1 == 0 || r.1 + 1 == sp.anchors.len()))
            })
        });
        let n = self.path_edit.selected.len();
        if n == 0 {
            if had {
                self.status = locked_end();
            }
            return had;
        }
        // A partial selection must not silently take the rest of a contour
        // with it. Direction lines, connections and stitches have their own
        // rules for short runs. A fully selected contour can still go.
        if self.stitch_edit_index(ed).is_none() {
            let mut removed = vec![0; path.len()];
            for &(s, _) in &self.path_edit.selected {
                removed[s] += 1;
            }
            for (s, sp) in path.iter().enumerate() {
                if removed[s] == 0 || self.path_edit.line == LineSlot::At(s)
                    || self.path_edit.route.as_ref().is_some_and(|r| r.at == s)
                {
                    continue;
                }
                let left = sp.anchors.len().saturating_sub(removed[s]);
                if left > 0 && left < sp.min_anchors() {
                    self.status = tr("Select fewer points. An open path needs two points and a closed path needs three.").into();
                    return true;
                }
            }
        }
        let gone = std::mem::take(&mut self.path_edit.selected);
        let live = self.corners_without(ed, &gone);
        self.delete_points(&mut path, &gone);
        self.commit_path_with(ed, path, live, &trn!("Deleted {n} point.", "Deleted {n} points.", n = n));
        true
    }

    /// The Pen over a selected object: on its outline, add a point; on a
    /// point, delete it, or with Option turn it corner ↔ smooth. True when
    /// the click was used that way.
    pub fn pen_edits_selected(&mut self, ed: &mut Editor, q: P, tol: f64, alt: bool) -> bool {
        let Some(path) = self.editable_path(ed) else {
            return false;
        };
        if ed.sel_index().is_some_and(|i| !ed.free(i)) {
            return false;
        }
        if let Some((s, k)) = bezier::hit_anchor(&path, q, tol) {
            if self.locked(&path, (s, k)) {
                self.status = locked_end();
                return true;
            }
            let mut path = (*path).clone();
            if alt {
                flip_handles(&mut path[s], k);
                self.commit_path(ed, path, tr("Converted the point."));
            } else {
                let live = self.corners_without(ed, &[(s, k)]);
                self.delete_points(&mut path, &[(s, k)]);
                self.path_edit.selected.clear();
                self.commit_path_with(ed, path, live, tr("Deleted a point."));
            }
            return true;
        }
        if !alt && let Some((s, a, t)) = bezier::hit_segment(&path, q, tol) {
            let mut path = (*path).clone();
            let live = self.corners_with_point(ed, &path, s, a, t);
            let r = self.add_point(&mut path, s, a, t);
            self.path_edit.selected = vec![r];
            self.commit_path_with(ed, path, live, tr("Added a point."));
            return true;
        }
        false
    }
}

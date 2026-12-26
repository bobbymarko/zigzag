//! Working on the canvas: the view, the tool in hand and what each tool
//! is part way through, the status line, the cursor a tool asks for and
//! the hint it gives. The document itself is the [`Editor`]'s: tools work
//! on the two together (`impl Workspace { fn …(&mut self, ed: &mut Editor) }`).
//!
//! A window keeps one beside its editor, tells it each frame what the
//! pointer did ([`CanvasInput`](super::input::CanvasInput)) and how things
//! look ([`Look`]), and draws what it records ([`Overlay`](super::overlay::Overlay)).

use super::Editor;
use super::cursor::Glyph;
use super::overlay::Look;
use super::tool::Tool;
use super::view::View;
use crate::document::Document;
use std::cell::Cell;

/// What the window knows that the tools go by, told before they're
/// asked anything (see [`Workspace::set_window`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Window {
    /// The Shapes view is on: no stitches show.
    pub shows_shapes: bool,
    /// Optional display width supplied by the host, independent of the stitch plan.
    pub preview_thread_mm: Option<f64>,
    /// Nothing needs the stitches yet: they can be planned once editing
    /// pauses.
    pub stitches_can_wait: bool,
    /// The stitch-out is being played.
    pub playing: bool,
    /// Settings › Editing: connections and fill directions can be reshaped
    /// on the canvas.
    pub edit_connections: bool,
    pub edit_direction: bool,
    /// A Distort & Transform window is showing its effect in the shapes.
    pub distorting: bool,
    /// Scaling keeps the width and height in proportion (the Transform
    /// panel's lock).
    pub lock_aspect: bool,
    /// Where the pointer was last seen, on the canvas or not.
    pub pointer: Option<epaint::emath::Pos2>,
    /// Text is being typed on the canvas.
    pub typing: bool,
    /// A touch screen: handles are grabbed from further off.
    pub touch: bool,
    /// The text being typed into, while every letter is deleted (its
    /// stitches and outline hidden, the caret showing instead).
    pub hidden_text: Option<usize>,
    /// The tab in front (its record): what's remembered per tab, such as
    /// who turned a setting on, is kept under it.
    pub tab: u32,
    /// Teaching mode is on: the person learns by hand (agents teach).
    pub teaching: bool,
    /// The text being typed into on the canvas (its uid).
    pub typing_uid: Option<usize>,
    /// The current tool call came from a remote (cloud-relayed) agent.
    pub remote_caller: bool,
}

/// A cursor of the system's own, rather than one the canvas draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SystemCursor {
    PointingHand,
    Grab,
    Grabbing,
    /// The one for the selection box's handle (scaling it, or turning it).
    Handle(super::tools::layout::Handle),
}

pub struct Workspace {
    pub view: View,
    /// The Sequence's objects in the order last listed from a plan of the
    /// document as it was then (by uid): what's listed while a plan is behind.
    pub sequence_listed: Vec<usize>,
    /// Objects (uids) an agent's batch set a cut, a stop or a join on,
    /// and the order listed when the first was (see `apply_agent_pins`).
    pub agent_pins: Vec<usize>,
    pub agent_pin_listed: Option<(Vec<usize>, Vec<usize>)>,
    /// Your machines and ZigZag's (the window loads them).
    pub machines: super::machines::Machines,
    /// The tool in hand.
    pub tool: Tool,
    /// What the status line says: what was just done, or why not.
    pub status: String,
    /// The cursor a tool asked for this frame (see [`Workspace::want_cursor`]).
    cursor: Cell<Option<Glyph>>,
    /// A tool's hint, shown over the foot of the canvas this frame.
    hint: std::cell::RefCell<Option<String>>,
    /// A click left the groups entered (the window says no more that one is).
    pub left_isolation: bool,
    /// The selected text was changed on the canvas (the Text panel's
    /// pending edit of it is out of date).
    pub text_changed: bool,
    /// Open Trace Image for the double-clicked trace.
    pub trace_request: Option<usize>,
    /// Start typing into text object `.0` with the caret nearest `.1`: the
    /// window's (it has the keyboard).
    pub text_request: Option<(usize, crate::geom::P)>,
    /// A group was entered (the window shows it open, and says so).
    pub entered_group: Option<String>,
    /// The reference images the window couldn't show (missing, or not
    /// read yet): they can't be picked on the canvas.
    unavailable: std::cell::RefCell<Vec<std::sync::Arc<str>>>,
    pub look: Look,
    /// The Eyedropper's look last read: the stitch settings and the thread.
    pub sample: Option<(crate::params::Params, [u8; 3])>,
    /// The Brush: how it paints, and the stroke being painted.
    pub brush: super::tools::brush::BrushState,
    /// A tool is part way through something that moves: draw another frame.
    pub repaint: bool,
    /// The selected fill's gradient line is up, in the direction line's
    /// place: it crosses the same middle.
    pub gradient_line: bool,
    /// The Shape tools: which shape, its settings, the one being dragged.
    pub shapes: super::tools::shapes::ShapeState,
    /// The Satin Column tool: the column being drawn.
    pub column: super::tools::column::ColumnDraw,
    pub satin_guides: super::tools::satin_guides::GuideEditor,
    /// Whose clicks the Satin Column tool takes: Wilcom's (a click is a
    /// corner) or Embrilliance's (a click is a curve point).
    pub wilcom_clicks: bool,
    /// The line Edit Thread Route made, and the object whose route it is
    /// (their uids): Route Thread Along Path puts it back from that alone.
    pub route_edit: Option<(usize, usize)>,
    /// The connection shown on the canvas (the uid of the object it
    /// leads to): the way the thread is sewn to the object selected.
    pub route_active: Option<usize>,
    /// The connection under the pointer on the canvas, lit (the uid of
    /// the object it leads to): a click selects that object, and with it
    /// its connection is there to reshape.
    pub route_hover: Option<usize>,
    /// The connection the planner made that was clicked on the canvas
    /// (the uid of the object it leads to): shown with the Selection tool,
    /// its points there to drag, for as long as that object alone stays
    /// selected. (A route kept with an object shows whenever it's
    /// selected.)
    pub route_taken: Option<usize>,
    /// The tool to go back to when the drag in hand ends: the Selection
    /// tool lends an object's connection to Direct Selection for as long
    /// as a point of it is dragged.
    pub borrowed: Option<Tool>,
    /// The Brush or Pencil to go back to when what its hold just made is
    /// clicked away from in Direct Selection, and that shape's uid.
    pub brush_return: Option<(Tool, usize)>,
    /// Where the connection last shown began and ended, and whose it is
    /// (its uid): where it's shown between while a plan a step behind the
    /// document hasn't its route yet (see `Studio::route_of`).
    pub route_last: std::cell::Cell<Option<(usize, crate::geom::P, crate::geom::P)>>,
    /// The objects that connection goes from and to (their uids): marked
    /// in the Layers and Sequence lists too.
    pub route_ends: Option<(Option<usize>, usize)>,
    pub hovered: Option<usize>, // index
    pub canvas_rect: epaint::emath::Rect,
    pub angle_drag: Option<epaint::emath::Pos2>,
    /// Move / scale / rotate gesture in progress.
    pub drag: Option<super::tools::layout::Drag>,
    /// Pan instead of moving objects (drag started on empty canvas).
    pub panning: bool,
    /// The Selection tool's box, dragged out over empty canvas: where it
    /// began and where the pointer is (design units). Let go, what it
    /// touches is selected.
    pub marquee: Option<(crate::geom::P, crate::geom::P)>,
    /// Space held (Illustrator's temporary Hand): Some(true) once it panned.
    /// A tap without dragging plays the stitch-out instead.
    pub space_pan: Option<bool>,
    pub path_edit: super::tools::path_edit::PathEdit,
    /// A drag with Smooth, Path Eraser or Join.
    pub gesture: super::tools::path_tools::Gesture,
    pub view_tools: super::tools::view_tools::ViewTools,
    /// What the window knows that the tools go by.
    window: Cell<Window>,
    /// The last transform, for Transform Again.
    pub last_transform: Option<super::tools::layout::LastTransform>,
    /// A tool the workspace asks the window to change to (the window's
    /// part of a change of tool is its own: see `Studio::after_ws`).
    pub tool_request: Option<Tool>,
    /// A plan made here, for the window to follow (the stitch-out's place).
    pub planned: Option<super::history::Planned>,
    /// A system cursor a tool asks for this frame.
    pub system_cursor: Option<SystemCursor>,
    /// Fit the view to the design (an agent's tool added something).
    pub fit_request: bool,
    /// The person's notes pinned on the canvas, as render_preview draws
    /// them: the window's, told before an agent's tool runs.
    pub note_marks: Vec<crate::formats::preview::Mark>,
    /// Type on a Path: the bracket being dragged, and the one under the
    /// pointer.
    pub bracket: Option<super::tools::path_text::BracketDrag>,
    pub bracket_hot: Option<super::tools::path_text::Bracket>,
    /// An appliqué's distance from its design being dragged, and the
    /// pieces it was last asked of.
    pub around: Option<super::tools::around::Held>,
    pub around_found: super::tools::around::Found,
    /// Smart guides: what points snap to, and the snap to show.
    pub snap: super::snap::SnapState,
    /// How points are caught (see [`Workspace::set_guides`]).
    guides: Cell<super::snap::Guides>,
}

impl Default for Workspace {
    fn default() -> Self {
        Workspace {
            machines: Default::default(),
            fit_request: false,
            note_marks: Vec::new(),
            sequence_listed: Vec::new(),
            agent_pins: Vec::new(),
            agent_pin_listed: None,
            view: View::default(),
            tool: Tool::Select,
            status: String::new(),
            cursor: Cell::new(None),
            hint: Default::default(),
            left_isolation: false,
            text_changed: false,
            trace_request: None,
            text_request: None,
            entered_group: None,
            unavailable: Default::default(),
            look: Look::default(),
            sample: None,
            brush: Default::default(),
            repaint: false,
            gradient_line: false,
            shapes: Default::default(),
            column: Default::default(),
            satin_guides: Default::default(),
            wilcom_clicks: super::tools::column::wilcom_clicks_here(),
            route_edit: None,
            route_active: None,
            route_hover: None,
            route_taken: None,
            borrowed: None,
            brush_return: None,
            route_last: Default::default(),
            route_ends: None,
            hovered: None,
            canvas_rect: epaint::emath::Rect::NOTHING,
            angle_drag: None,
            drag: None,
            panning: false,
            marquee: None,
            space_pan: None,
            path_edit: Default::default(),
            gesture: Default::default(),
            view_tools: Default::default(),
            window: Cell::new(Window::default()),
            last_transform: None,
            tool_request: None,
            planned: None,
            system_cursor: None,
            bracket: None,
            bracket_hot: None,
            around: None,
            around_found: Default::default(),
            snap: Default::default(),
            guides: Cell::new(Default::default()),
        }
    }
}

impl Workspace {
    /// How points are caught as they're placed: told by the window before
    /// a point is snapped (the grid, the smart-guides setting, a teacher).
    pub fn set_guides(&self, g: super::snap::Guides) {
        self.guides.set(g);
    }

    pub fn guides(&self) -> super::snap::Guides {
        self.guides.get()
    }

    /// Whether Direct Selection shows the resize box for the shape the
    /// Brush or Pencil hold just made (while it alone stays selected).
    pub fn direct_shape_box(&self, ed: &Editor) -> bool {
        if self.tool != Tool::Direct || self.stitch_edit_index(ed).is_some() {
            return false;
        }
        let Some((_, uid)) = self.brush_return else {
            return false;
        };
        let sel = ed.sel_indices();
        sel.len() == 1 && ed.doc.shapes.get(sel[0]).is_some_and(|s| s.uid == uid)
    }

    /// What the window knows that the tools go by: told before they're
    /// asked anything.
    pub fn set_window(&self, w: Window) {
        self.window.set(w);
    }

    pub fn window(&self) -> Window {
        self.window.get()
    }

    /// How near (points) a handle `default` points wide is grabbed from:
    /// further on a touch screen, where a finger is blunter.
    pub fn grab_radius(&self, default: f32) -> f32 {
        if self.window().touch { default.max(12.0) } else { default }
    }

    pub fn shows_shapes(&self) -> bool {
        self.window().shows_shapes
    }

    pub fn stitches_can_wait(&self) -> bool {
        self.window().stitches_can_wait
    }

    /// Clear every tool's in-progress gesture and per-document cache when
    /// switching tabs or replacing the document (keeps view/tool preferences).
    pub fn reset_for_document(&mut self) {
        self.sequence_listed.clear();
        self.agent_pins.clear();
        self.agent_pin_listed = None;
        self.route_edit = None;
        self.route_active = None;
        self.route_hover = None;
        self.route_taken = None;
        self.route_last.set(None);
        self.route_ends = None;
        self.borrowed = None;
        self.brush_return = None;
        self.hovered = None;
        self.angle_drag = None;
        self.drag = None;
        self.panning = false;
        self.marquee = None;
        self.space_pan = None;
        self.path_edit = Default::default();
        self.gesture = Default::default();
        self.bracket = None;
        self.bracket_hot = None;
        self.snap.targets = None;
        self.snap.clear_shown();
        self.brush.call_off();
        self.shapes.cancel();
        self.column = Default::default();
        self.satin_guides = Default::default();
        self.view_tools.pen.clear();
        self.view_tools.pen_press = None;
        self.view_tools.pen_base.clear();
        self.view_tools.pen_moved = false;
        self.view_tools.pen_pointer = None;
        self.view_tools.pen_continue = None;
        self.view_tools.measure = None;
        self.view_tools.measuring = false;
        self.view_tools.marker_pick = None;
        self.view_tools.marker_drag = None;
        self.view_tools.curve = Default::default();
        self.view_tools.stitch_edit = None;
        self.view_tools.lasso.clear();
        self.view_tools.build.cancel();
        self.view_tools.build.scissors_boxes = None;
        self.view_tools.build.faces = None;
        self.view_tools.build.bucket = Default::default();
        self.view_tools.rotate = Default::default();
    }

    /// The tool's options bar on the canvas, if it has one.
    pub fn tool_bar(&self) -> Option<super::bars::Bar> {
        match self.tool {
            Tool::Pen => Some(self.pen_bar()),
            Tool::Brush => Some(self.brush_bar()),
            Tool::Smooth => Some(self.smooth_bar()),
            Tool::Blob => Some(self.blob_bar()),
            Tool::PaintBucket => Some(self.bucket_bar()),
            Tool::Eraser => Some(self.eraser_bar()),
            Tool::Shape => Some(self.shape_bar()),
            _ => None,
        }
    }

    /// Take a change made in the current tool's options bar.
    pub fn set_tool_option(&mut self, change: &super::bars::Change) {
        match self.tool {
            Tool::Pen => self.set_pen_option(change),
            Tool::Brush => self.set_brush_option(change),
            Tool::Smooth => self.set_smooth_option(change),
            Tool::Blob => self.set_blob_option(change),
            Tool::PaintBucket => self.set_bucket_option(change),
            Tool::Eraser => self.set_eraser_option(change),
            Tool::Shape => self.set_shape_option(change),
            _ => {}
        }
    }

    /// Coalesce in-place edits made this frame (see [`Editor::finish_in_place`]),
    /// reporting any lost stitch edits on the status line and requesting a
    /// repaint when something changed. Returns `(edited_this_frame, differs_stable)`.
    pub fn finish_in_place(
        &mut self,
        ed: &mut Editor,
        snap: &mut Option<super::history::DocSnap>,
        pointer_down: bool,
        previewing: bool,
        check_stable: bool,
    ) -> (bool, bool) {
        let (edited, differs_stable, lost) =
            ed.finish_in_place(snap, pointer_down, self.drag.is_none() && !previewing, check_stable);
        self.say_stitch_edits_lost(lost);
        if edited {
            self.repaint = true;
        }
        (edited, differs_stable)
    }

    /// Change to tool `t`: what the tool in hand was part way through is
    /// ended (a path being drawn is kept, as in Illustrator), and what the
    /// next one starts with is clear. (The window's part of a change of
    /// tool is its own: see `Studio::set_tool`.)
    pub fn change_tool(&mut self, ed: &mut Editor, t: Tool) {
        if self.tool == t {
            // (A tool chosen explicitly stays: not handed back if it was
            // temporarily borrowed.)
            self.borrowed = None;
            return;
        }
        if self.tool == Tool::Pen && !self.view_tools.pen.is_empty() {
            self.finish_pen(ed, false);
            // An explicit choice wins over the Satin Pen's automatic switch to Angle.
            self.tool_request = None;
        }
        if self.tool == Tool::Curvature {
            self.finish_curvature(ed, false);
        }
        if self.tool == Tool::Column {
            self.finish_column(ed);
        }
        // (The points the Lasso selected are Direct Selection's to move,
        // and the other way round.)
        let keep_points = matches!((self.tool, t), (Tool::Lasso, Tool::Direct) | (Tool::Direct, Tool::Lasso));
        // A Brush or Pencil hold hands its shape to Direct Selection: keep
        // the way back to it until the shape is clicked away from. Any
        // other change of tool lets it go.
        let keeps_brush_return = self.brush_return.is_some()
            && t == Tool::Direct
            && matches!(self.tool, Tool::Brush | Tool::Pencil);
        if !keeps_brush_return {
            self.brush_return = None;
        }
        self.tool = t;
        // (A line picked is let go of with the tools that show it picked.)
        if !matches!(t, Tool::Angle | Tool::Direct) {
            self.satin_guides.selected.clear();
        }
        self.satin_guides.drag=None;
        self.satin_guides.hover=None;
        self.satin_guides.snap=None;
        // (A tool chosen is kept: not handed back for the Selection tool
        // when the drag it lent Direct Selection for is over.)
        self.borrowed = None;
        self.close_rotate_dialog(ed);
        self.cancel_drag(ed);
        self.view_tools.pen.clear();
        self.view_tools.pen_press = None;
        self.view_tools.pen_base.clear();
        self.view_tools.pen_moved = false;
        self.view_tools.pen_pointer = None;
        self.view_tools.pen_continue = None;
        self.view_tools.measuring = false;
        self.view_tools.marker_pick = None;
        self.view_tools.marker_drag = None;
        self.cancel_build();
        self.view_tools.rotate.held = None;
        self.view_tools.lasso.clear();
        self.brush.call_off();
        self.shapes.cancel();
        self.gesture = Default::default();
        self.angle_drag = None;
        self.marquee = None;
        self.panning = false;
        self.bracket_hot = None;
        self.snap.clear_shown();
        if !keep_points {
            self.path_edit.selected.clear();
        }
        self.cancel_point_drag(ed);
        self.call_off_bracket(ed);
        self.path_edit.show_all = false;
    }

    /// Whether any interactive canvas drag or multi-step gesture is active.
    pub fn has_active_gesture(&self) -> bool {
        self.drag.is_some()
            || self.path_edit.drag.is_some()
            || self.panning
            || self.marquee.is_some()
            || self.angle_drag.is_some()
            || self.bracket.is_some()
            || self.around.is_some()
            || self.shapes.drag.is_some()
            || self.brush.active()
            || !self.gesture.trail.is_empty()
            || self.view_tools.measuring
            || self.view_tools.marker_pick.is_some()
            || self.view_tools.marker_drag.is_some()
            || self.view_tools.pen_press.is_some()
            || self.view_tools.curve.held.is_some()
            || self.view_tools.curve.grab.is_some()
            || self.view_tools.build.active()
            || self.view_tools.rotate.held.is_some()
            || !self.view_tools.lasso.is_empty()
    }

    /// Cancel an active canvas drag/gesture on `Escape` without deselecting or
    /// switching tools. Returns `true` when an active gesture was cancelled.
    pub fn cancel_active_gesture(&mut self, ed: &mut Editor) -> bool {
        if self.path_edit.drag.is_some() {
            self.cancel_point_drag(ed);
            return true;
        }
        if self.drag.is_some() {
            self.cancel_drag(ed);
            return true;
        }
        if self.satin_guides.drag.take().is_some() || self.marquee.take().is_some() {
            self.repaint = true;
            return true;
        }
        if self.bracket.is_some() || self.around.is_some() {
            self.call_off_bracket(ed);
            return true;
        }
        if self.view_tools.marker_pick.take().is_some() {
            self.status.clear();
            self.repaint = true;
            return true;
        }
        if self.angle_drag.take().is_some() || self.view_tools.marker_drag.take().is_some() {
            ed.call_off_in_place();
            self.repaint = true;
            return true;
        }
        if self.shapes.drag.is_some() {
            self.shapes.cancel();
            self.repaint = true;
            return true;
        }
        if self.brush.active() {
            self.brush.call_off();
            self.repaint = true;
            return true;
        }
        if !self.gesture.trail.is_empty() {
            self.gesture = Default::default();
            self.repaint = true;
            return true;
        }
        if self.view_tools.build.active() {
            self.cancel_build();
            self.repaint = true;
            return true;
        }
        if self.view_tools.rotate.held.take().is_some() {
            self.repaint = true;
            return true;
        }
        if self.view_tools.curve.grab.take().is_some() {
            self.repaint = true;
            return true;
        }
        if self.view_tools.curve.held.take().is_some() {
            self.repaint = true;
            return true;
        }
        false
    }

    /// Ask the window to change to tool `t` (it ends what the tool in hand
    /// was part way through, and the window's part of it).
    pub fn request_tool(&mut self, t: Tool) {
        self.tool_request = Some(t);
    }

    /// Plan the stitches here and now, for the window to follow.
    pub fn replan(&mut self, ed: &mut Editor) {
        // A machine change (including undo or batch rollback) can be
        // checked in the same call, before the next window update.
        ed.set_limits(self.machines.check_limits(&ed.doc.settings, ed.limits));
        let planned = ed.plan();
        self.planned = Some(planned);
    }

    /// [`Workspace::replan`], but a plan that turns out to be slow is left
    /// to the worker: whether it's in.
    pub fn replan_if_quick(&mut self, ed: &mut Editor) -> bool {
        ed.set_limits(self.machines.check_limits(&ed.doc.settings, ed.limits));
        let planned = ed.plan_if_quick();
        let made = planned.is_some();
        if made {
            self.planned = planned;
        }
        made
    }

    /// The cursor to show over the canvas this frame.
    pub fn want_cursor(&self, g: Glyph) {
        self.cursor.set(Some(g));
    }

    /// The cursor asked for this frame, once: the window takes it to draw.
    pub fn take_cursor(&self) -> Option<Glyph> {
        self.cursor.take()
    }

    /// Show `msg` as this frame's hint.
    pub fn hint(&self, msg: &str) {
        *self.hint.borrow_mut() = Some(msg.to_string());
    }

    /// This frame's hint, once: the window takes it to show.
    pub fn take_hint(&self) -> Option<String> {
        self.hint.borrow_mut().take()
    }

    /// Keep `doc` as an undo step (see `Editor::push_undo`), saying if
    /// stitches edited by hand had to go.
    pub fn push_undo(&mut self, ed: &mut Editor, doc: Document) {
        let lost = ed.push_undo(doc);
        self.say_stitch_edits_lost(lost);
    }

    /// The reference images the window couldn't show (told each frame).
    pub fn set_unavailable(&self, sources: Vec<std::sync::Arc<str>>) {
        *self.unavailable.borrow_mut() = sources;
    }

    /// Whether reference image `i` can be picked on the canvas: shown,
    /// not locked, a picture in the file, and one the window could show.
    pub fn image_selectable_on_canvas(&self, i: &crate::document::references::ImagePlacement) -> bool {
        !i.hidden
            && !i.locked
            && i.source.embedded_raster
            && !self.unavailable.borrow().iter().any(|u| std::sync::Arc::ptr_eq(u, &i.source.source))
    }

    /// Double-click on object `i`: go one level into its group, so clicks
    /// and drags work on the pieces inside, and select the piece clicked.
    pub fn enter_group(&mut self, ed: &mut Editor, i: usize) {
        if !ed.in_scope(i) && ed.exit_isolation() {
            self.left_isolation = true;
        }
        if let Some(g) = ed.enter_group(i) {
            self.entered_group = Some(g);
        }
        self.click_select(ed, i, false, false);
    }

    /// Leave every entered group.
    pub fn exit_isolation(&mut self, ed: &mut Editor) {
        if ed.exit_isolation() {
            self.left_isolation = true;
        }
    }

    /// Start typing into text object `i`, the caret nearest `p` (the
    /// window does it: it has the keyboard).
    pub fn edit_text_at(&mut self, i: usize, p: crate::geom::P) {
        self.text_request = Some((i, p));
    }

    /// Select object `i` the way a click does (see `Editor::click_select`),
    /// telling the window if that left the groups entered.
    pub fn click_select(&mut self, ed: &mut Editor, i: usize, add: bool, direct: bool) {
        if ed.click_select(i, add, direct) {
            self.left_isolation = true;
        }
    }

    /// A pick tolerance of `points` on screen, in design units.
    pub fn tol(&self, points: f64) -> f64 {
        points * 10.0 / self.view.scale as f64
    }

    /// Apply a structural change as one undo step (see [`Editor::edit`]),
    /// saying if stitches edited by hand had to go. A drag of a point, a
    /// corner or a bracket still going ends first (a nudge by the arrow
    /// keys, Transform Again): let go afterwards, it would write the path
    /// it began with over this change, or onto what's selected by then.
    /// (A drag that ends by an edit of its own is taken before it's made.)
    pub fn edit(
        &mut self,
        ed: &mut Editor,
        f: impl FnOnce(&mut Document) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.cancel_point_drag(ed);
        self.call_off_bracket(ed);
        self.view_tools.curve.held = None;
        let lost = ed.edit(f)?;
        self.say_stitch_edits_lost(lost);
        Ok(())
    }

    /// An edit of the document as one undo step (see [`Workspace::edit`]),
    /// after ending a drag of the selection and closing the Rotate dialog
    /// too: the undo step keeps the shapes as they are in the file, not as
    /// a drag shows.
    pub fn structural(
        &mut self,
        ed: &mut Editor,
        f: impl FnOnce(&mut Document) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.close_rotate_dialog(ed);
        self.cancel_drag(ed);
        self.edit(ed, f)
    }

    /// Plan now if the plan is behind the document (or one is on its way,
    /// or has stitches taken out for show): a tool that reads the stitches
    /// waits for them.
    pub fn plan_now(&mut self, ed: &mut Editor) {
        if ed.dirty || ed.planner.pending || ed.plan_cut {
            self.replan(ed);
        }
    }

    /// Undo or redo, after ending any drag (the document kept for the way
    /// back is the one without it). False: nothing to undo or redo.
    pub fn apply_history(&mut self, ed: &mut Editor, h: super::History) -> bool {
        self.close_rotate_dialog(ed);
        self.cancel_drag(ed);
        self.cancel_point_drag(ed);
        self.call_off_bracket(ed);
        self.view_tools.curve.held = None;
        if !ed.step(h) {
            return false;
        }
        // A stroke still being drawn (the Brush, a shape, the Eraser, the
        // Knife, Smooth) goes with the step: let go afterwards, it would
        // edit the document stepped to, and clear the steps to redo.
        self.brush.call_off();
        self.brush_return = None;
        self.shapes.call_off();
        self.gesture = Default::default();
        self.view_tools.build.cancel();
        self.view_tools.rotate.held = None;
        self.status = match h {
            super::History::Undo => crate::i18n::tr("Undone.").into(),
            super::History::Redo => crate::i18n::tr("Redone.").into(),
        };
        true
    }

    /// The status line, when an edit made `n` objects' stitches again and
    /// their stitch edits went with them.
    pub fn say_stitch_edits_lost(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.status = crate::trn!(
            "The stitch edits of {n} object are gone: its stitches were made again. Undo brings them back.",
            "The stitch edits of {n} objects are gone: their stitches were made again. Undo brings them back.",
            n = n
        );
    }
}

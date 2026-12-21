//! Panels, Illustrator-style. Each panel lives in the left dock, the right
//! dock, or floats over the canvas; drag a panel by its header to move it
//! (between panels, to the other dock, or out onto the canvas). A dock can
//! collapse to a strip of icons (» at its top): click an icon and the panel
//! flies out beside the strip. Panels can also be collapsed, hidden, and
//! shown again from the Window menu. The layout is remembered.

use crate::app::{Mixed, RenameOf, Setting, Studio, Tool};
use zigzag::stitch::motif::WarningAt;
pub(crate) use zigzag::editor::sequence::{BlockPin, SeqRun};
use crate::commands::Flag;
use crate::icons::{self, Icon};
use crate::theme::{self, Advanced, Form, ShowValue as _, caption, form_for, icon_button, pal_ui, value_row};
use crate::widgets::*;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use zigzag::checks::Level;
use zigzag::design;
use zigzag::params::{FABRICS, Join, Kind, Params, defaults, fill_underlay, underlay};
use zigzag::i18n::{tr, trc};
use zigzag::svg::Geometry;
use zigzag::{tr, trn};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    Objects,
    Stitch,
    Transform,
    Lettering,
    Threads,
    Document,
    /// The in-app agent (Claude Code or Codex): its conversation and prompt.
    Agent,
    /// The Layers list as it's sewn: color blocks in the sewing order and
    /// the objects each sews (Tajima's Sequence View, Wilcom's
    /// Color-Object List). A tab beside Layers until it's dragged away.
    Sequence,
}

/// How many panels there are.
pub const N: usize = 8;

pub use zigzag::editor::sequence::PlannedAfter;

/// What the thread does between two objects, for showing on the canvas
/// (design units): cut (where), or sewn on (the way it goes).
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Cut(zigzag::geom::P),
    Way(Vec<zigzag::geom::P>),
}

/// A color block's bar in the Sequence panel.
#[derive(Clone, Copy)]
struct Bar {
    /// The machine's color blocks it sews, counted from 1: the first and
    /// the last (the same, but for an object that sews several threads).
    /// None: nothing in it sews.
    at: Option<(usize, usize)>,
    /// Its thread (the first, of several).
    color: Option<[u8; 3]>,
    /// The machine stops before it: the same thread as the block before.
    stop: bool,
    /// Hidden, all of it: named for its thread still, struck through.
    hid: bool,
    /// Where a layer dropped above it and below it goes: before which
    /// object (its first, and the first of the bar after it).
    first: usize,
    after: usize,
}

enum ObjRow {
    Group {
        id: String,
        depth: usize,
        members: Vec<usize>,
        /// The ones listed under this row. All of them, unless other
        /// objects come between the group's in the order listed: then the
        /// group has a row for each run of its own, and this is that run.
        part: Vec<usize>,
        /// Its layers are listed under it.
        open: bool,
        /// The group it's in (none: it's at the top).
        within: Option<String>,
        /// In the Sequence panel, a color block's bar rather than a
        /// group's row: its number in the sewing order, its thread (none
        /// while nothing in it sews), and where a layer dropped above it
        /// and below it goes: before which object (its first, and the
        /// first of the block after it; as many as there are objects:
        /// last of all).
        block: Option<Bar>,
    },
    Item {
        i: usize,
        depth: usize,
        /// The group it's in (none: it's at the top).
        within: Option<String>,
        /// In the Sequence panel, where a layer dropped on the row's top
        /// half and on its bottom half goes: before which object (this
        /// one, and the one listed after it). The rows are in the order
        /// sewn, which among layers of one thread needn't be the
        /// document's.
        drop: Option<(usize, usize)>,
    },
    /// A letter of a text whose row is open, listed under it in the order
    /// sewn: not an object (it can't be selected or moved), a place to
    /// see and say what the thread does on leaving it for the next.
    Letter {
        /// The text.
        i: usize,
        depth: usize,
        visit: LetterVisit,
    },
}

/// One stretch of a text's sewing that's in one letter: which glyph (its
/// place in the text), what to call it, and how the thread leaves it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LetterVisit {
    pub glyph: usize,
    pub label: String,
    pub after: LetterAfter,
}

/// How the plan has the thread leave a letter for the next one sewn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LetterAfter {
    Cut,
    Sewn,
    Jump,
    /// The last of the text sewn: what follows is the text's to say.
    End,
}

pub const ALL: [PanelId; N] = [
    PanelId::Objects,
    PanelId::Stitch,
    PanelId::Transform,
    PanelId::Lettering,
    PanelId::Threads,
    PanelId::Document,
    PanelId::Agent,
    PanelId::Sequence,
];

/// Where a panel lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Left,
    Right,
    Float,
}

impl Place {
    fn key(self) -> &'static str {
        match self {
            Place::Left => "left",
            Place::Right => "right",
            Place::Float => "float",
        }
    }
    fn side(self) -> usize {
        match self {
            Place::Left => 0,
            _ => 1,
        }
    }
}

/// Width of a dock collapsed to icons, and of floating and flyout panels.
pub const ICON_STRIP_W: f32 = 40.0;

/// Padding round the issues list's title and each of its issues.
pub const ISSUE_PAD: egui::Margin = egui::Margin {
    left: 14,
    right: 14,
    top: 10,
    bottom: 10,
};

/// A line across the whole width (between a list's items).
pub fn divider(ui: &mut egui::Ui) {
    let p = pal_ui(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.center().y, Stroke::new(1.0, p.separator));
}
pub const FLOAT_W: f32 = 300.0;

/// The name of a layer or a group being typed, as a field in `field`
/// (where its name was). Just opened (`fresh`): it's given the keyboard,
/// the whole name selected, so typing replaces it. When it's done with,
/// whether the name typed is kept: Enter, or a click somewhere else, keeps
/// it; Escape leaves the old one.
fn name_field(ui: &mut egui::Ui, field: Rect, text: &mut String, fresh: &mut bool) -> Option<bool> {
    let out = ui
        .scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
            egui::TextEdit::singleline(text)
                .font(egui::FontId::proportional(13.0))
                .desired_width(field.width())
                .margin(egui::Margin::symmetric(4, 2))
                .show(ui)
        })
        .inner;
    out.response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Layer name")));
    if *fresh {
        *fresh = false;
        out.response.request_focus();
        let mut state = out.state;
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
        state.store(ui.ctx(), out.response.id);
        None
    } else if out.response.lost_focus() {
        Some(!ui.input(|i| i.key_pressed(egui::Key::Escape)))
    } else {
        None
    }
}

/// A layer's name in its row, inside `rect`: a name too long for it ends
/// in "…" rather than being cut off mid-letter. Whether it was.
fn row_name(painter: &egui::Painter, rect: Rect, name: &str, color: Color32) -> bool {
    row_name_as(painter, rect, name, color, false)
}

/// A row's name, struck through for what's hidden (a block of the
/// Sequence that isn't sewn).
fn row_name_as(
    painter: &egui::Painter,
    rect: Rect,
    name: &str,
    color: Color32,
    struck: bool,
) -> bool {
    if rect.width() <= 0.0 {
        return true;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_string(),
        egui::FontId::proportional(13.0),
        color,
    );
    if struck {
        for s in &mut job.sections {
            s.format.strikethrough = Stroke::new(1.0, color);
        }
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let at = Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0);
    let cut = galley.elided;
    painter.galley(at, galley, color);
    cut
}

/// Whether this is a touch screen, where nothing is hovered to find a
/// dock's edge by: an iPad or Android device, or any screen touched since
/// ZigZag started.
pub fn touch_screen(ctx: &egui::Context) -> bool {
    use egui::os::OperatingSystem;
    let id = egui::Id::unique("touch-screen");
    if ctx.input(|i| i.any_touches()) {
        ctx.data_mut(|d| d.insert_temp(id, true));
    }
    matches!(ctx.os(), OperatingSystem::IOS | OperatingSystem::Android)
        || ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
}

/// How far either side of a dock's edge it can be taken hold of to resize
/// the dock: a finger needs more than egui's few points for a mouse. (On
/// the dock's side, that is: out over the canvas, the canvas is on top.)
pub fn grab_radius(ctx: &egui::Context, default: f32) -> f32 {
    if touch_screen(ctx) {
        default.max(12.0)
    } else {
        default
    }
}

/// The grabber on a dock's resizable edge (at `x`, along `ys`) on a touch
/// screen: a short pill that shows where to drag, brighter while it's
/// dragged. (With a mouse, the edge lights up when hovered instead.) Only
/// shown; the panel's own handle (`handle`) does the resizing.
pub fn paint_grabber(ui: &egui::Ui, x: f32, ys: egui::Rangef, handle: egui::Id) {
    if !touch_screen(ui.ctx()) {
        return;
    }
    let p = pal_ui(ui);
    let (hot, held) = ui
        .ctx()
        .read_response(handle)
        .map_or((false, false), |r| (r.hovered(), r.dragged()));
    let color = if held {
        p.accent
    } else if hot {
        p.secondary
    } else {
        p.tertiary.gamma_multiply(0.8)
    };
    let size = Vec2::new(if hot || held { 5.0 } else { 4.0 }, 36.0);
    let pill = Rect::from_center_size(Pos2::new(x, ys.center()), size);
    // Over the docks and the canvas both, not clipped to either.
    let painter = ui.painter().with_clip_rect(ui.ctx().content_rect());
    painter.rect_filled(pill.expand(1.0), 3.5, p.dock);
    painter.rect_filled(pill, size.x / 2.0, color);
}

/// The room a row's command place takes (Show Trims and Stops), and so how
/// much wider a panel is made for them.
pub const COMMANDS_W: f32 = 20.0;

/// A floating (or flyout) panel's width: the Agent's conversation is wider.
pub fn float_w(p: PanelId) -> f32 {
    match p {
        PanelId::Agent => 330.0,
        // Room for X and Y (W and H) with the reference point (the lock)
        // beside them, on one line.
        PanelId::Transform => FLOAT_W + 40.0,
        _ => FLOAT_W,
    }
}

/// How near the window's side (points; on the left, past the tool strip)
/// a dragged panel opens an empty dock there to drop into.
const DOCK_EDGE: f32 = 32.0;

/// An on/off item in a panel's menu: its words where the other items'
/// are, a box at the far right with a tick when it's on, and the whole
/// row to click.
pub(crate) fn menu_toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    // (A menu's items fill its width; this one asks for room at the right
    // for the box, beyond its words.)
    let words = egui::WidgetText::from(label)
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
        .size()
        .x;
    let pad = ui.spacing().button_padding.x;
    let size = ui.spacing().icon_width;
    let resp = ui.add(egui::Button::new(label).min_size(Vec2::new(words + 2.0 * pad + 3.0 * size, 0.0)));
    if resp.clicked() {
        *on = !*on;
    }
    let r = Rect::from_center_size(
        egui::pos2(
            resp.rect.right() - pad - size / 2.0,
            resp.rect.center().y,
        ),
        Vec2::splat(size),
    );
    let v = ui.visuals().widgets.inactive;
    ui.painter()
        .rect(r, v.corner_radius, v.bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
    if *on {
        icons::paint(ui.painter(), r.shrink(2.0), Icon::Check, ui.visuals().strong_text_color());
    }
    let state = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, state, label));
    resp
}

/// Panel interaction that isn't saved: the open flyout, a panel being
/// dragged, and where things were drawn this frame (for dropping).
#[derive(Default)]
pub struct DockUi {
    pub flyout: Option<PanelId>,
    /// Window › Reset Panels was chosen: the docks go back to the widths
    /// they start at when next drawn.
    pub reset_widths: bool,
    /// What ZigZag does after each object of its own accord, and the
    /// plan that's of: see `Studio::planned_after`.
    planned_after: Option<(u64, std::rc::Rc<PlannedAfter>)>,
    /// What the Stitch panel's Row Shape menu shows.
    laid_rows: LaidRows,
    /// A panel's menu held open for a screenshot (capture mode's
    /// `ZIGZAG_CAPTURE_SHOW=agent-menu`).
    pub peek_menu: Option<PanelId>,
    /// The first row's After menu held open for a screenshot (capture
    /// mode's `ZIGZAG_CAPTURE_SHOW=row-command`).
    pub peek_command: bool,
    /// Every text's letters listed, for a screenshot (capture mode's
    /// `ZIGZAG_CAPTURE_SHOW=letters`).
    pub peek_letters: bool,
    /// A row's command place is pointed at (or its bar is open): what
    /// the thread does there, to light up on the canvas this frame.
    pub link_shown: Vec<Link>,
    /// The issue pointed at in the Issues list this frame, to ring on the
    /// canvas.
    pub issue_hovered: Option<zigzag::checks::Issue>,
    /// While a variation slider is in use, show its side of the satin.
    pub(crate) satin_edge: Option<Setting>,
    /// Last amounts before choosing Straight, by document and shape.
    pub(crate) satin_amounts: std::collections::HashMap<(u32, usize), [Option<f64>; 2]>,
    /// The issue last clicked there, shown until something changes.
    pub issue_shown: Option<crate::issue_spot::Shown>,
    /// The places of the issue last pointed at or clicked, for the plan
    /// they were found in.
    pub issue_found: Option<crate::issue_spot::Found>,
    /// How many places each listed issue has, for a plan and that many
    /// issues: the steps of going through them.
    pub issue_steps: Option<(u64, usize, Vec<usize>)>,
    /// The issues hidden in this design listed too, under the rest (the
    /// Issues menu's Show Ignored).
    pub show_hidden: bool,
    /// Fixes tried on an issue that changed nothing: not offered again.
    /// Those being counted off the window's thread, for a plan and that
    /// many issues.
    pub issue_steps_job: Option<(u64, usize, std::sync::mpsc::Receiver<Vec<usize>>)>,
    /// Each issue's fixes (`Studio::issue_fixes`), for the plan, design,
    /// issue list, fixes tried and tab they were worked out for.
    #[allow(clippy::type_complexity)]
    pub fix_cache: std::cell::RefCell<(
        (u64, u64, usize, usize, u32),
        std::collections::HashMap<(Option<usize>, String), Vec<(zigzag::checks::Fix, String)>>,
    )>,
    /// A limit in Settings › Checks changed and not yet written or
    /// checked against (`Studio::settle_limits`).
    pub limits_unsettled: bool,
    /// The issue to go on to once a fix just made is planned.
    pub show_next: Option<crate::issue_spot::ShowNext>,
    pub fix_tried: Vec<crate::issue_spot::Tried>,
    /// What Fix All came to, said over the list till the design changes:
    /// its tab, its revision then, and the words.
    pub fix_said: Option<(u32, u64, String)>,
    /// Auto-Fix All being worked out off the window's thread.
    pub auto_fixing: Option<crate::issue_spot::AutoFixing>,
    drag: Option<PanelDrag>,
    /// Panels drawn this frame: (where, which, whole panel rect).
    drawn: Vec<(Place, PanelId, Rect)>,
    /// Where each panel was drawn last frame, kept while a lesson is
    /// open (the teacher looks for a panel's controls inside it).
    taught: Vec<(PanelId, Rect)>,
    taught_columns: [Option<Rect>; 2],
    /// The dock columns this frame (left, right).
    columns: [Option<Rect>; 2],
    /// A dock offered to the panel being dragged (left, right): from when
    /// the pointer comes to that edge of the window, while it stays in the
    /// dock. An empty dock opens then; a floating panel docks only then.
    offered: [bool; 2],
    /// Where the panel being drawn lives.
    pub(crate) current: Option<Place>,
    /// The height set for the docked panel being drawn, when it's the
    /// Layers list (which takes it as its list's height; other panels
    /// scroll in theirs, by `body_max`).
    pub(crate) set_h: Option<f32>,
    /// The docked panel being drawn is held at its height (`body_max`)
    /// whatever is in it: the Stitch panel.
    body_fixed: bool,
    /// How tall the docked Stitch panel's body is with all of a fill's
    /// settings in it, as last laid out (none yet: `STITCH_H`): with its
    /// advanced ones put away, and with them showing.
    stitch_fill_h: [Option<f32>; 2],
    /// The layout those are for (Compact, narrow), and what they were in
    /// the others: a fill's settings are laid out again in each.
    stitch_fill_key: (bool, bool),
    stitch_fill_kept: std::collections::HashMap<(bool, bool), [Option<f32>; 2]>,
    /// More (or Less: it's open) for the foot of the scrolling panel
    /// being drawn, and which panels had one there last frame.
    foot_more: Option<(&'static str, bool)>,
    had_foot: [bool; N],
    /// What the Layers panel's body has besides its list (its buttons, its
    /// padding), as last drawn.
    layers_overhead: [f32; 2],
    /// How tall all the Layers list's rows are together.
    layers_rows_h: [f32; 2],
    /// How tall each panel's body would be with nothing holding it in
    /// (by lead), as last drawn: the most its edge is dragged to.
    natural: [f32; N],
    /// A panel's bottom edge being dragged: whose, and its body's height
    /// when the drag began.
    height_drag: Option<(PanelId, f32, Option<f32>)>,
    /// The Layers rows' pictures of their objects.
    pub(crate) thumbs: crate::thumbs::Thumbs,
    /// Height of each dock column (for sizing the Layers list).
    pub(crate) column_h: [f32; 2],
    /// The panel being drawn sits in a rounded window (floating, flyout).
    pub(crate) in_window: bool,
    /// In a window: how tall the panel's body may be, scrolling under its
    /// header (which stays put) past that.
    pub(crate) body_max: Option<f32>,
    /// The most height a floating panel or flyout being shown has room
    /// for (the Agent's keeps to it, whatever height it was given).
    pub(crate) window_max: Option<f32>,
    /// The tab group being drawn: its lead and the tabs showing.
    tabs: Option<(PanelId, Vec<PanelId>)>,
    /// The Agent panel's whole height when it's pinned to the bottom of
    /// the dock being drawn.
    pub(crate) pinned_h: Option<f32>,
    /// Layers being dragged to another place in the sewing order: the
    /// objects (by uid), and what the copy at the pointer says.
    pub(crate) layer_drag: Option<(Vec<usize>, String, Option<String>)>,
    pub(crate) image_drag: Option<String>,
    /// The Sequence panel's color blocks that are closed (each known by
    /// the uid of the first object it sews).
    pub(crate) closed_blocks: std::collections::HashSet<String>,
    /// A layer's row the teacher is looking for (its object's uid, in the
    /// Sequence's list or in Layers', and when it was asked for): the list
    /// is scrolled to it, and a group or a color block it's under that's
    /// closed is opened, as a person would to find it.
    pub(crate) layers_reveal: Option<(usize, bool, f64)>,
    /// Where each object's own row is in the lists as last drawn (its
    /// uid, in the Sequence's list or in Layers'), of the rows in sight,
    /// with a spot on its name; and the frame each list was drawn in.
    /// For the teacher: a group's row may go by the name of an object
    /// under it, and a row's middle may be its Stitch Type button.
    pub(crate) layer_rows: Vec<(usize, bool, Rect, Pos2)>,
    pub(crate) layer_rows_at: [u64; 2],
    /// Texts (uids) whose letters are listed under them.
    pub(crate) open_texts: std::collections::HashSet<usize>,
    /// Each open text's letters as sewn, and the plan that's of (see
    /// `Studio::letter_visits`).
    letters: std::collections::HashMap<usize, (u64, std::rc::Rc<Vec<LetterVisit>>)>,
    /// Its color blocks, as worked out for the frame being drawn.
    seq_runs: Vec<SeqRun>,
    /// The Layers list being drawn or acted on is the Sequence panel's.
    pub(crate) in_sequence: bool,
    /// The layers being dragged are the Sequence panel's rows.
    drag_in_sequence: bool,
}

impl DockUi {
    /// Where the row of the object `uid` is in the Sequence's list (or in
    /// Layers'), if the list was drawn this frame or the last with the
    /// row in sight.
    pub(crate) fn layer_row(&self, uid: usize, sequence: bool, frame: u64) -> Option<(Rect, Pos2)> {
        (frame.saturating_sub(self.layer_rows_at[usize::from(sequence)]) <= 1)
            .then(|| self.layer_rows.iter().find(|r| r.0 == uid && r.1 == sequence).map(|r| (r.2, r.3)))
            .flatten()
    }

    /// Where panel `p` was drawn last frame, while a lesson is open.
    pub(crate) fn drawn_rect(&self, p: PanelId) -> Option<Rect> {
        self.taught.iter().find(|x| x.0 == p).map(|x| x.1)
    }

    /// The dock column that `x` is in, as drawn last frame.
    pub(crate) fn column_at(&self, x: f32) -> Option<Rect> {
        self.taught_columns.iter().flatten().copied().find(|c| c.x_range().contains(x))
    }
}

#[derive(Clone, Copy)]
struct PanelDrag {
    id: PanelId,
    /// Pointer offset from the panel header's top-left.
    grab: Vec2,
    /// The whole group moves (dragged by its header), not one tab.
    whole: bool,
}

/// Where a dragged panel would land.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DropAt {
    /// In a dock, before a panel (or at the end).
    Dock(Place, Option<PanelId>),
    /// Into a panel's tab group.
    Tab(PanelId),
    Float,
}

impl PanelId {
    pub fn icon(self) -> Icon {
        match self {
            PanelId::Objects => Icon::Layers,
            PanelId::Stitch => Icon::Stitch,
            PanelId::Transform => Icon::Transform,
            PanelId::Lettering => Icon::Text,
            PanelId::Threads => Icon::Swatches,
            PanelId::Document => Icon::Page,
            PanelId::Agent => Icon::Sparkle,
            PanelId::Sequence => Icon::Layers,
        }
    }

    /// The name a saved layout knows the panel by. (The Layers panel was
    /// called Objects once, and layouts saved then still say so.)
    fn key(self) -> &'static str {
        match self {
            PanelId::Objects => "Objects",
            p => p.title(),
        }
    }

    /// Its name, in English: a saved layout's key too, so translated where
    /// it's shown (`tr(id.title())`).
    pub fn title(self) -> &'static str {
        match self {
            PanelId::Objects => "Layers",
            PanelId::Stitch => "Stitch",
            PanelId::Transform => "Transform",
            PanelId::Lettering => "Lettering",
            PanelId::Threads => "Threads",
            PanelId::Document => "Document",
            PanelId::Agent => "Agent",
            PanelId::Sequence => "Sequence",
        }
    }
    pub(crate) fn index(self) -> usize {
        ALL.iter().position(|&p| p == self).unwrap()
    }
}

#[derive(Clone, PartialEq)]
pub struct DockState {
    pub left: bool,
    pub right: bool,
    hidden: [bool; N],
    collapsed: [bool; N],
    /// The Threads panel shows a palette to click (its menu's Show Palette).
    /// Off by default: the thread picker has the same palettes.
    pub show_palette: bool,
    /// Layers lists what's sewn first at the top (its menu's List in Sewing
    /// Order; View › Sewing Order is the numbers on the canvas),
    /// as the Threads panel does and embroidery software's object lists.
    /// Off by default: what's on top is at the top, as in Illustrator.
    pub layers_sewing_order: bool,
    /// Every Sequence row shows what the thread does after its object
    /// all the time (the panel's menu, or a click on its count of
    /// trims). Off: what the person set, and the rest for the row that's
    /// pointed at or selected.
    pub sequence_commands: bool,
    /// The same for the Layers panel's rows.
    pub layers_commands: bool,
    /// The Stitch panel keeps its stitch types to one row, the rest
    /// behind "…" (its menu's Auto-Adjust); off, they all show, wrapping.
    pub stitch_types_collapse: bool,
    /// The stitch types' order in the Stitch panel, as dragged there (every
    /// type; empty for the usual order). Kept until Window › Reset Panels.
    pub stitch_order: Vec<Kind>,
    /// The floating Agent panel steps out of the way when you click the
    /// canvas or pick another tool (its menu's Auto-Hide); the
    /// Agent button brings it back. On by default.
    pub agent_auto_hide: bool,
    /// The AI features are off (see `ai`): there's no Agent panel, however
    /// it was left. That's kept for when they're on, and this isn't saved.
    pub without_agent: bool,
    /// Where each panel lives.
    pub place: [Place; N],
    /// Panel order within the docks.
    pub order: Vec<PanelId>,
    /// Bottom-left corners of floating panels (so one collapses down to
    /// its header where it was, not up): `IN_THE_CORNER` until moved.
    pub float_at: [Pos2; N],
    /// Each dock (left, right) collapsed to a strip of icons.
    pub iconic: [bool; 2],
    /// Tab groups: the panel each one is a tab of (the group's lead), and
    /// each lead's tab in front.
    pub tab_of: [Option<PanelId>; N],
    pub active: [Option<PanelId>; N],
    /// The contextual task bar under the selection.
    pub task_bar: bool,
    /// How much of its dock the Agent panel takes (it sits at the bottom).
    pub agent_share: f32,
    /// The floating Agent panel's height (its top edge drags it taller).
    pub agent_float_h: f32,
    /// How tall each docked panel's body is (by its group's lead), once
    /// its bottom edge has been dragged; `None`: as tall as what's in it
    /// (a double click on the edge puts that back).
    pub heights: [Option<f32>; N],
    /// The unit lengths are shown in (View › Units).
    pub units: crate::units::Unit,
    /// Where the layout is remembered between launches (`None`: not saved).
    path: Option<std::path::PathBuf>,
}

fn default_place(p: PanelId) -> Place {
    match p {
        // The conversation floats in the canvas's lower left (see
        // `IN_THE_CORNER`). (Tests keep it docked, as the dock tests
        // expect.) Everything else is on the right.
        PanelId::Agent if cfg!(test) => Place::Left,
        PanelId::Agent => Place::Float,
        _ => Place::Right,
    }
}

/// A floating Agent panel's height at first, and the least it's dragged to.
pub const AGENT_FLOAT_H: f32 = 400.0;
/// The least a docked panel's body is dragged to.
const PANEL_MIN_H: f32 = 48.0;
/// The docked Stitch panel's height until a fill's settings have been laid
/// out and measured (`DockUi::stitch_fill_h`): about what they come to.
const STITCH_H: f32 = 444.0;
/// How tall the place for More is, under a panel that scrolls.
const FOOT_H: f32 = theme::MORE_H + theme::space::XS;
/// How much of a docked panel's bottom edge takes hold of its height.
const PANEL_EDGE: f32 = 5.0;
/// A panel dragged to within this of all that's in it takes all of it.
const PANEL_SNAP: f32 = 36.0;
const AGENT_FLOAT_MIN: f32 = 220.0;

/// A floating panel's place until it's moved: its lower-left corner in the
/// canvas's (wherever that is as the window changes size). Where a panel
/// goes when it's floated from its menu, and the Agent's at first. Not
/// finite, so not saved.
const IN_THE_CORNER: Pos2 = Pos2::new(f32::INFINITY, f32::INFINITY);

impl Default for DockState {
    fn default() -> Self {
        // Tests start without the Agent panel, so the others have the
        // whole dock (its own tests open it).
        let mut hidden = [false; N];
        hidden[PanelId::Agent.index()] = cfg!(test);
        // The Sequence panel is a tab beside Layers.
        let mut tab_of = [None; N];
        tab_of[PanelId::Sequence.index()] = Some(PanelId::Objects);
        DockState {
            left: true,
            right: true,
            hidden,
            collapsed: [false; N],
            show_palette: false,
            layers_sewing_order: false,
            sequence_commands: false,
            layers_commands: false,
            stitch_types_collapse: true,
            stitch_order: Vec::new(),
            agent_auto_hide: true,
            without_agent: false,
            units: Default::default(),
            place: ALL.map(default_place),
            order: ALL.to_vec(),
            float_at: [IN_THE_CORNER; N],
            iconic: [false, false],
            tab_of,
            // (The Sequence in front of Layers to begin with: the list
            // embroidery software opens on, the order things are sewn in.
            // A layout that's been saved keeps the tab it had.)
            active: {
                let mut active = [None; N];
                active[PanelId::Objects.index()] = Some(PanelId::Sequence);
                active
            },
            task_bar: true,
            agent_share: 0.55,
            agent_float_h: AGENT_FLOAT_H,
            heights: [None; N],
            path: None,
        }
    }
}

fn layout_file() -> Option<std::path::PathBuf> {
    config_file("panels.json")
}

/// A settings file in ZigZag's folder (Application Support on a Mac,
/// AppData on Windows).
pub(crate) fn config_file(name: &str) -> Option<std::path::PathBuf> {
    Some(config_dir()?.join(name))
}

/// ZigZag's settings folder. The first time it's missing and one it used
/// to have is there (the app used to be called Threadline, and on Windows
/// it was kept under `.config` when started from a shell that sets HOME),
/// that one is moved over, so sessions, panel layouts and palettes come
/// along.
pub(crate) fn config_dir() -> Option<std::path::PathBuf> {
    // (A copy of ZigZag rehearsing a lesson keeps what it keeps in a
    // folder of its own: nothing of the person's is read or written.)
    if let Some(d) = crate::teach::rehearse::config_dir() {
        return Some(d);
    }
    use std::sync::OnceLock;
    static DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let os = if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        };
        let (new, old) = config_dirs(os, |k| std::env::var_os(k))?;
        if !new.exists()
            && let Some(old) = old.iter().find(|d| d.is_dir())
        {
            // Best effort: if the move fails the app simply starts fresh.
            let _ = std::fs::rename(old, &new);
        }
        Some(new)
    })
    .clone()
}

#[derive(Clone, Copy)]
enum Os {
    Mac,
    Windows,
    Other,
}

/// ZigZag's settings folder on `os`, with the environment `env`, and the
/// folders it used to be kept in (most likely first).
///
/// Windows sets no HOME (only shells such as Git Bash do), so the folder
/// there is in AppData: whether the app is started from Explorer or from
/// a shell, it's the same one. XDG_CONFIG_HOME, where it's set, comes
/// first everywhere but on a Mac.
fn config_dirs(
    os: Os,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<(std::path::PathBuf, Vec<std::path::PathBuf>)> {
    use std::path::PathBuf;
    let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        Os::Mac => {
            let base = var("HOME")?.join("Library/Application Support");
            Some((base.join("ZigZag"), vec![base.join("threadline")]))
        }
        Os::Windows => {
            if let Some(base) = var("XDG_CONFIG_HOME") {
                return Some((base.join("zigzag"), vec![base.join("threadline")]));
            }
            let base = var("APPDATA")
                .or_else(|| Some(var("USERPROFILE")?.join("AppData").join("Roaming")))?;
            let mut old = Vec::new();
            for name in ["zigzag", "threadline"] {
                for home in [var("HOME"), var("USERPROFILE")].into_iter().flatten() {
                    let d = home.join(".config").join(name);
                    if !old.contains(&d) {
                        old.push(d);
                    }
                }
            }
            old.push(base.join("threadline"));
            Some((base.join("ZigZag"), old))
        }
        Os::Other => {
            let base = var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?;
            Some((base.join("zigzag"), vec![base.join("threadline")]))
        }
    }
}

impl DockState {
    /// The panel layout from last time (or the default), saved from now on.
    pub fn load() -> DockState {
        Self::load_from(layout_file())
    }

    fn load_from(path: Option<std::path::PathBuf>) -> DockState {
        let mut d = DockState {
            path: path.clone(),
            ..DockState::default()
        };
        let Some(v) = path
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            return d;
        };
        d.left = v["left"].as_bool().unwrap_or(true);
        d.right = v["right"].as_bool().unwrap_or(true);
        d.show_palette = v["show_palette"].as_bool().unwrap_or(false);
        d.layers_sewing_order = v["layers_sewing_order"].as_bool().unwrap_or(false);
        d.sequence_commands = v["sequence_trims_always"].as_bool().unwrap_or(false);
        d.layers_commands = v["layers_trims_always"].as_bool().unwrap_or(false);
        d.stitch_types_collapse = v["stitch_types_collapse"].as_bool().unwrap_or(true);
        d.stitch_order = v["stitch_order"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|n| n.as_str())
                    .filter_map(|n| ALL_KINDS.iter().copied().find(|k| kind_name(*k) == n))
                    .collect()
            })
            .unwrap_or_default();
        d.agent_auto_hide = v["agent_auto_hide"].as_bool().unwrap_or(true);
        d.units = v["units"]
            .as_str()
            .and_then(crate::units::Unit::named)
            .unwrap_or_default();
        d.task_bar = v["task_bar"].as_bool().unwrap_or(true);
        d.agent_share = v["agent_share"].as_f64().unwrap_or(0.55).clamp(0.15, 0.95) as f32;
        d.agent_float_h = v["agent_float_h"]
            .as_f64()
            .map_or(AGENT_FLOAT_H, |h| (h as f32).clamp(AGENT_FLOAT_MIN, 4000.0));
        for (k, id) in ALL.iter().enumerate() {
            let e = &v["panels"][id.key()];
            d.hidden[k] = e["hidden"].as_bool().unwrap_or(false);
            d.collapsed[k] = e["collapsed"].as_bool().unwrap_or(false);
            d.heights[k] = e["height"]
                .as_f64()
                .map(|h| (h as f32).clamp(PANEL_MIN_H, 4000.0));
            d.place[k] = match e["place"].as_str() {
                Some("left") => Place::Left,
                Some("right") => Place::Right,
                Some("float") => Place::Float,
                _ => default_place(*id),
            };
            // (Saved by its bottom; an older file's "y", its top, is left
            // for the corner.)
            if let (Some(x), Some(y)) = (e["x"].as_f64(), e["bottom"].as_f64()) {
                d.float_at[k] = Pos2::new(x as f32, y as f32);
            }
        }
        let mut order: Vec<PanelId> = v["order"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| ALL.iter().copied().find(|p| Some(p.key()) == t.as_str()))
            .collect();
        for p in ALL {
            if !order.contains(&p) {
                order.push(p);
            }
        }
        d.order = order;
        // A layout saved before the Agent panel: the Layers list moves to
        // the top of the right dock, and the Agent has the left to itself.
        if v["panels"].get("Agent").is_none() {
            d.place[PanelId::Objects.index()] = Place::Right;
            d.place[PanelId::Agent.index()] = Place::Left;
            d.order.retain(|&p| p != PanelId::Objects);
            d.order.insert(0, PanelId::Objects);
            d.left = true;
        }
        d.iconic = [
            v["iconic"]["left"].as_bool().unwrap_or(false),
            v["iconic"]["right"].as_bool().unwrap_or(false),
        ];
        let by_title = |t: Option<&str>| ALL.iter().copied().find(|p| Some(p.key()) == t);
        for (k, id) in ALL.iter().enumerate() {
            let e = &v["panels"][id.key()];
            d.tab_of[k] = by_title(e["tab_of"].as_str()).filter(|l| l != id);
            d.active[k] = by_title(e["active"].as_str());
        }
        // A layout saved before the Sequence panel: it's a tab of Layers.
        if v["panels"].get("Sequence").is_none() {
            let (seq, layers) = (PanelId::Sequence.index(), PanelId::Objects);
            let lead = d.lead_of(layers);
            d.tab_of[seq] = Some(lead);
            // (Where its lead is, as a tab is: in its dock, or its window.)
            d.place[seq] = d.place[lead.index()];
            d.float_at[seq] = d.float_at[lead.index()];
            d.hidden[seq] = d.hidden[layers.index()];
        }
        // A lead can't itself be a tab of another: flatten.
        for k in 0..ALL.len() {
            if let Some(l) = d.tab_of[k]
                && d.tab_of[l.index()].is_some()
            {
                d.tab_of[k] = None;
            }
        }
        for k in 0..ALL.len() {
            if let Some(l) = d.tab_of[k] {
                d.place[k] = d.place[l.index()];
            }
        }
        d
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        self.write(path);
    }

    /// The layout written to `path` (its own file, or a copy for a
    /// lesson's rehearsal).
    pub(crate) fn write(&self, path: &std::path::Path) {
        let panels: serde_json::Map<String, serde_json::Value> = ALL
            .iter()
            .enumerate()
            .map(|(k, id)| {
                (
                    id.key().to_string(),
                    serde_json::json!({
                        "hidden": self.hidden[k],
                        "collapsed": self.collapsed[k],
                        "height": self.heights[k],
                        "place": self.place[k].key(),
                        "x": self.float_at[k].x,
                        "bottom": self.float_at[k].y,
                        "tab_of": self.tab_of[k].map(|l| l.key()),
                        "active": self.active[k].map(|a| a.key()),
                    }),
                )
            })
            .collect();
        let v = serde_json::json!({
            "left": self.left,
            "right": self.right,
            "show_palette": self.show_palette,
            "layers_sewing_order": self.layers_sewing_order,
            "sequence_trims_always": self.sequence_commands,
            "layers_trims_always": self.layers_commands,
            "stitch_types_collapse": self.stitch_types_collapse,
            "stitch_order": self.stitch_order.iter().map(|k| kind_name(*k)).collect::<Vec<_>>(),
            "agent_auto_hide": self.agent_auto_hide,
            "units": self.units.suffix(),
            "task_bar": self.task_bar,
            "agent_share": self.agent_share,
            "agent_float_h": self.agent_float_h,
            "panels": panels,
            "order": self.order.iter().map(|p| p.key()).collect::<Vec<_>>(),
            "iconic": { "left": self.iconic[0], "right": self.iconic[1] },
        });
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = zigzag::safe_write::write(path, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes());
    }
}

impl DockState {
    pub fn visible(&self, p: PanelId) -> bool {
        !self.hidden[p.index()] && !self.lacks(p)
    }
    /// Whether there's no panel `p` to show at all.
    fn lacks(&self, p: PanelId) -> bool {
        p == PanelId::Agent && self.without_agent
    }
    pub fn toggle(&mut self, p: PanelId) {
        if self.lacks(p) {
            return;
        }
        let i = p.index();
        if self.hidden[i] {
            self.reveal(p);
        } else {
            self.hidden[i] = true;
        }
    }

    pub fn place_of(&self, p: PanelId) -> Place {
        self.place[p.index()]
    }

    /// Move panel `p` to `to`, before panel `before` (or at the end). A
    /// group's lead takes its tabs along; a tab leaves its group.
    pub fn move_panel(&mut self, p: PanelId, to: Place, before: Option<PanelId>) {
        if self.tab_of[p.index()].is_some() {
            self.separate(p);
        }
        let group = self.members(p);
        let before = before.filter(|b| !group.contains(b));
        self.order.retain(|x| !group.contains(x));
        let at = before
            .and_then(|b| self.order.iter().position(|&x| x == b))
            .unwrap_or(self.order.len());
        for (k, &q) in group.iter().enumerate() {
            self.order.insert(at + k, q);
            self.place[q.index()] = to;
        }
        // Moving a hidden panel shows it; a group moved by a showing tab
        // keeps its hidden lead hidden.
        if group.iter().all(|q| self.hidden[q.index()]) {
            self.hidden[p.index()] = false;
        }
        match to {
            Place::Left => self.left = true,
            Place::Right => self.right = true,
            Place::Float => {}
        }
    }

    /// The group a panel leads or belongs to.
    pub fn lead_of(&self, p: PanelId) -> PanelId {
        self.tab_of[p.index()].unwrap_or(p)
    }

    /// A group's panels: its lead, then its tabs in panel order.
    pub fn members(&self, lead: PanelId) -> Vec<PanelId> {
        let mut v = vec![lead];
        v.extend(
            self.order
                .iter()
                .copied()
                .filter(|&q| self.tab_of[q.index()] == Some(lead)),
        );
        v
    }

    /// Put panel `p` (and its own tabs, if it leads a group) into the group
    /// of `onto`, in front.
    pub fn join_tab(&mut self, p: PanelId, onto: PanelId) {
        let lead = self.lead_of(onto);
        if self.lead_of(p) == lead {
            return;
        }
        let moving = if self.tab_of[p.index()].is_none() {
            self.members(p)
        } else {
            vec![p]
        };
        for q in moving {
            self.tab_of[q.index()] = Some(lead);
            self.place[q.index()] = self.place[lead.index()];
            // (Not a panel there isn't: that's as it was left.)
            if !self.lacks(q) {
                self.hidden[q.index()] = false;
            }
            // Tabs follow their lead in the order.
            self.order.retain(|&x| x != q);
            let after = self
                .order
                .iter()
                .rposition(|&x| self.lead_of(x) == lead)
                .map_or(self.order.len(), |i| i + 1);
            self.order.insert(after, q);
        }
        self.active[lead.index()] = Some(p);
    }

    /// Take panel `p` out of its group (a lead hands the group to its next tab).
    pub fn separate(&mut self, p: PanelId) {
        if self.tab_of[p.index()].take().is_some() {
            return;
        }
        let followers: Vec<PanelId> = self.members(p).into_iter().skip(1).collect();
        if let Some((&new, rest)) = followers.split_first() {
            self.tab_of[new.index()] = None;
            for &q in rest {
                self.tab_of[q.index()] = Some(new);
            }
            self.float_at[new.index()] = self.float_at[p.index()];
            // The one leaving steps aside rather than covering the group.
            self.float_at[p.index()] = self.float_at[p.index()] + Vec2::new(28.0, 28.0);
            self.collapsed[new.index()] = self.collapsed[p.index()];
            let front = self.active[p.index()].take().filter(|a| *a != p);
            self.active[new.index()] = front;
        }
    }

    /// Back to the standard layout (Window › Reset Panels). The Agent
    /// panel goes back to its place too, but isn't opened, or closed.
    pub fn reset_layout(&mut self) {
        let path = self.path.take();
        let (show_palette, units) = (self.show_palette, self.units);
        let (layers_sewing_order, agent_auto_hide) = (self.layers_sewing_order, self.agent_auto_hide);
        let without_agent = self.without_agent;
        let stitch_types_collapse = self.stitch_types_collapse;
        let sequence_commands = self.sequence_commands;
        let layers_commands = self.layers_commands;
        let mut hidden = DockState::default().hidden;
        hidden[PanelId::Agent.index()] = self.hidden[PanelId::Agent.index()];
        *self = DockState {
            path,
            hidden,
            show_palette,
            layers_sewing_order,
            sequence_commands,
            layers_commands,
            stitch_types_collapse,
            agent_auto_hide,
            without_agent,
            units,
            ..DockState::default()
        };
    }
    pub fn collapsed(&self, p: PanelId) -> bool {
        self.collapsed[p.index()]
    }

    /// Whether panel `p` is open to see: not hidden, its group expanded
    /// with it in front, its dock on.
    pub(crate) fn showing(&self, p: PanelId) -> bool {
        let lead = self.lead_of(p);
        let shown: Vec<PanelId> = self.members(lead).into_iter().filter(|&q| self.visible(q)).collect();
        let front = self.active[lead.index()].filter(|a| shown.contains(a)).or(shown.first().copied());
        front == Some(p)
            && !self.collapsed[lead.index()]
            && match self.place[lead.index()] {
                Place::Left => self.left && !self.iconic[Place::Left.side()],
                Place::Right => self.right && !self.iconic[Place::Right.side()],
                Place::Float => true,
            }
    }

    /// Show panel `p` open: unhidden, its group expanded with it in front,
    /// its dock on.
    pub fn reveal(&mut self, p: PanelId) {
        if self.lacks(p) {
            return;
        }
        let lead = self.lead_of(p);
        self.hidden[p.index()] = false;
        self.collapsed[lead.index()] = false;
        self.active[lead.index()] = Some(p);
        match self.place[lead.index()] {
            Place::Left => self.left = true,
            Place::Right => self.right = true,
            Place::Float => {}
        }
    }
}

/// What stands between a panel and being open to see: the first of them,
/// as a person would meet it (the teacher opens a panel as they would:
/// see `teach`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Way {
    /// It's closed: the Window menu opens it.
    Closed,
    /// Its dock is hidden: the title bar's button shows it.
    Dock(Place),
    /// Its dock is down to a strip of icons.
    Icons(Place),
    /// It's behind another panel's tab.
    Tab,
    /// Its header is all that shows.
    Collapsed,
}

impl DockState {
    #[cfg(test)]
    pub(crate) fn fold(&mut self, p: PanelId) {
        self.collapsed[self.lead_of(p).index()] = true;
    }

    /// What's to be done first for panel `p` to be open to see; nothing,
    /// if it is (or there's no such panel).
    pub(crate) fn way_to(&self, p: PanelId) -> Option<Way> {
        if self.lacks(p) {
            return None;
        }
        if self.hidden[p.index()] {
            return Some(Way::Closed);
        }
        let lead = self.lead_of(p);
        match self.place[lead.index()] {
            side @ Place::Left if !self.left => return Some(Way::Dock(side)),
            side @ Place::Right if !self.right => return Some(Way::Dock(side)),
            side @ (Place::Left | Place::Right) if self.iconic[side.side()] => return Some(Way::Icons(side)),
            _ => {}
        }
        let shown: Vec<PanelId> = self.members(lead).into_iter().filter(|&q| self.visible(q)).collect();
        let front = self.active[lead.index()].filter(|a| shown.contains(a)).or(shown.first().copied());
        if front != Some(p) {
            return Some(Way::Tab);
        }
        self.collapsed[lead.index()].then_some(Way::Collapsed)
    }
}

impl Studio {
    /// The name a panel's header shows: the Agent's is the agent's own
    /// ("Claude Code", "Codex").
    pub fn panel_name(&self, p: PanelId) -> &'static str {
        if p == PanelId::Agent {
            if self.agent.setup_page() { tr("Setup") } else { self.agent.kind.name() }
        } else {
            tr(p.title())
        }
    }
}

/// Where a panel's open/closed animation lives (the same in any dock).
fn body_id(lead: PanelId) -> egui::Id {
    egui::Id::unique(("panel-body", lead.index()))
}

/// The height of a panel header.
pub const HEADER_H: f32 = 26.0;

impl Studio {
    /// A panel: a header bar that collapses it, then its body.
    fn panel(
        &mut self,
        ui: &mut egui::Ui,
        id: PanelId,
        body: impl FnOnce(&mut Studio, &mut egui::Ui),
    ) {
        self.panel_with(ui, id, None, body);
    }

    /// A panel whose header also shows `detail`: (what it's showing, a
    /// figure on the right), like the Stitch panel's object and stitch count.
    fn panel_with(
        &mut self,
        ui: &mut egui::Ui,
        id: PanelId,
        detail: Option<(String, String)>,
        body: impl FnOnce(&mut Studio, &mut egui::Ui),
    ) {
        if !self.dock.visible(id) {
            return;
        }
        let tabs = self.dock_ui.tabs.clone();
        // A group collapses and moves as one, by its lead.
        let key = tabs.as_ref().map_or(id, |t| t.0);
        let p = pal_ui(ui);
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 26.0),
            Sense::click_and_drag(),
        );
        // Drag the header to move the panel (or the whole group).
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            self.begin_panel_drag(key, rect, at, true);
        }
        if resp.hovered() && !resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                tr!("{panel} panel", panel = tr(id.title())),
            )
        });
        if let Some((what, figure)) = &detail {
            resp.clone().on_hover_text(format!("{what} · {figure}"));
        }
        let painter = ui.painter();
        // In a floating window the header follows its rounded top corners.
        let corners = if self.dock_ui.in_window {
            egui::CornerRadius {
                nw: 8,
                ne: 8,
                sw: 0,
                se: 0,
            }
        } else {
            egui::CornerRadius::ZERO
        };
        painter.rect_filled(rect, corners, p.header);
        painter.hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, p.separator),
        );
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, p.separator),
        );
        // Reserve the end of the first header for the entire dock, separate
        // from the single-chevron control for folding one panel.
        let mut rect = rect;
        if let Some(side @ (Place::Left | Place::Right)) = self.dock_ui.current
            && !self.dock_ui.in_window && !self.dock_iconic(side)
            && self.panels_in(side).first() == Some(&key)
        {
            let left = side == Place::Left;
            let b = Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(22.0));
            let r = ui.interact(b, ui.make_persistent_id(("dock-collapse", side.side())), Sense::click());
            let name = if left { tr("Show or Hide Layers") } else { tr("Show or Hide Panels") };
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if r.hovered() {
                painter.rect_filled(b, 4.0, p.hover);
            }
            icons::paint(painter, b.shrink(6.0),
                if left { Icon::ChevronsLeft } else { Icon::ChevronsRight }, p.text);
            let tip = if self.panels_flat_in(side) == [PanelId::Agent] {
                tr("Hide Agent")
            } else {
                self.sidebar_tip(side.side())
            };
            if r.on_hover_text(tip).clicked() {
                self.sidebar_button(side.side());
            }
            rect.max.x -= 26.0;
        }
        // Alone in a dock there's nothing to make room for: it can't be
        // collapsed (no chevron, no Collapse in its menu).
        let alone = tabs.is_none()
            && !self.dock_ui.in_window
            && match self.dock_ui.current {
                Some(side @ (Place::Left | Place::Right)) => self.panels_in(side).len() == 1,
                _ => false,
            };
        if alone && self.dock.collapsed(key) {
            self.dock.collapsed[key.index()] = false;
        }
        let collapsed = self.dock.collapsed(key);
        if !alone {
            let chev = Rect::from_center_size(
                Pos2::new(rect.left() + 14.0, rect.center().y),
                Vec2::splat(9.0),
            );
            icons::paint(
                painter,
                chev,
                if collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                p.secondary,
            );
        }
        let title_x = rect.left() + if alone { 12.0 } else { 26.0 };
        let title = match &tabs {
            // "Agent: Claude Code ⌄": the name picks the agent.
            None if id == PanelId::Agent => {
                let font = egui::FontId::proportional(12.0);
                let a = painter.text(
                    Pos2::new(title_x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    tr("Agent:"),
                    font.clone(),
                    p.secondary,
                );
                let n = painter.text(
                    Pos2::new(a.right() + 4.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.panel_name(PanelId::Agent),
                    font,
                    p.text,
                );
                let chev = Rect::from_center_size(
                    Pos2::new(n.right() + 9.0, rect.center().y + 1.0),
                    Vec2::splat(8.0),
                );
                icons::paint(painter, chev, Icon::ChevronDown, p.secondary);
                a.union(chev)
            }
            None => painter.text(
                Pos2::new(title_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                self.panel_name(id),
                egui::FontId::proportional(12.0),
                p.text,
            ),
            Some((lead, members)) => {
                // One tab per panel: click to bring it to the front, drag
                // it out of the group.
                let mut x = rect.left() + 24.0;
                let mut last = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::ZERO);
                for &t in members {
                    let galley = ui.painter().layout_no_wrap(
                        self.panel_name(t).to_string(),
                        egui::FontId::proportional(12.0),
                        p.text,
                    );
                    let tab = Rect::from_min_max(
                        Pos2::new(x, rect.top() + 3.0),
                        Pos2::new(x + galley.size().x + 16.0, rect.bottom()),
                    );
                    let front = t == id;
                    let tresp = ui.interact(
                        tab,
                        ui.make_persistent_id(("panel-tab", lead.index(), t.index())),
                        Sense::click_and_drag(),
                    );
                    tresp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Tab,
                            true,
                            front,
                            tr!("{panel} tab", panel = tr(t.title())),
                        )
                    });
                    if front {
                        let r = egui::CornerRadius {
                            nw: 5,
                            ne: 5,
                            sw: 0,
                            se: 0,
                        };
                        ui.painter().rect_filled(tab, r, p.dock);
                    } else if tresp.hovered() {
                        let r = egui::CornerRadius {
                            nw: 5,
                            ne: 5,
                            sw: 0,
                            se: 0,
                        };
                        ui.painter().rect_filled(tab, r, p.hover);
                    }
                    ui.painter().galley(
                        Pos2::new(tab.left() + 8.0, tab.center().y - galley.size().y / 2.0),
                        galley,
                        if front { p.text } else { p.secondary },
                    );
                    if tresp.clicked() {
                        self.dock.active[lead.index()] = Some(t);
                        self.dock.collapsed[lead.index()] = false;
                    }
                    if tresp.drag_started_by(egui::PointerButton::Primary)
                        && let Some(at) = ui.input(|i| i.pointer.press_origin())
                    {
                        self.begin_panel_drag(t, tab, at, false);
                    }
                    last = tab;
                    x = tab.right() + 2.0;
                }
                last
            }
        };
        let painter = ui.painter();
        if let Some((what, figure)) = &detail {
            let right = painter.text(
                Pos2::new(rect.right() - 34.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                figure,
                egui::FontId::proportional(11.0),
                p.secondary,
            );
            // The name, cut to fit between the title and the figure.
            let room = (right.left() - title.right() - 22.0).max(0.0);
            let galley = painter.layout(
                what.clone(),
                egui::FontId::proportional(12.0),
                p.secondary,
                f32::INFINITY,
            );
            let mut job = egui::text::LayoutJob::simple_singleline(
                what.clone(),
                egui::FontId::proportional(12.0),
                p.secondary,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            // (With room for hardly a letter, it's left to the hover text.)
            let g = if room < 24.0 {
                painter.layout_no_wrap(String::new(), egui::FontId::proportional(12.0), p.secondary)
            } else if galley.size().x > room {
                painter.layout_job(job)
            } else {
                galley
            };
            painter.galley(
                Pos2::new(title.right() + 8.0, rect.center().y - g.size().y / 2.0),
                g,
                p.secondary,
            );
        }
        // The agent's name opens a small menu of agents.
        let mut picked_agent = false;
        if id == PanelId::Agent && tabs.is_none() {
            let pick = Rect::from_min_max(
                Pos2::new(title.left() - 5.0, rect.top() + 3.0),
                Pos2::new(title.right() + 5.0, rect.bottom() - 3.0),
            );
            let presp = ui.interact(pick, ui.make_persistent_id("agent-pick"), Sense::click());
            presp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Choose Agent"))
            });
            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&presp));
            if presp.hovered() || open {
                ui.painter().rect_filled(pick, 4.0, p.hover);
            }
            picked_agent = presp.clicked();
            egui::Popup::menu(&presp)
                .align(egui::RectAlign::BOTTOM_START)
                .show(|ui| {
                    ui.set_min_width(150.0);
                    // (A menu's own buttons sit tight to the left: room.)
                    ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                    use crate::agent::AgentKind;
                    // Setup: installing and signing in, for any of them.
                    let setup = self.agent.setup_page();
                    if ui.add(egui::Button::new(tr("Setup")).selected(setup)).clicked() {
                        // (Leaving a sign-in for Setup stops it: Setup can
                        // start another.)
                        if matches!(self.agent.setup.step, crate::agent_setup::Step::SigningIn(_)) {
                            self.agent.setup.cancel();
                        }
                        self.agent.on_setup = true;
                        ui.close();
                    }
                    ui.separator();
                    for k in AgentKind::ALL {
                        if ui
                            .add(egui::Button::new(k.name()).selected(!setup && self.agent.kind == k))
                            .clicked()
                        {
                            self.agent.set_kind(k);
                            ui.close();
                        }
                    }
                });
        }
        // The panel menu, at the right of the header (Illustrator's flyout).
        let mrect = Rect::from_center_size(
            Pos2::new(rect.right() - 16.0, rect.center().y),
            Vec2::new(22.0, 20.0),
        );
        let mresp = ui.interact(
            mrect,
            ui.make_persistent_id(("panel-menu", id.index())),
            Sense::click(),
        );
        mresp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                tr!("{panel} menu", panel = tr(id.title())),
            )
        });
        // (Held open, for a screenshot that only shows it.)
        if self.dock_ui.peek_menu == Some(id)
            && !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&mresp))
        {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&mresp));
        }
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&mresp));
        if mresp.hovered() || open {
            ui.painter().rect_filled(mrect, 4.0, p.hover);
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(mrect.center(), Vec2::splat(11.0)),
            Icon::Menu,
            if mresp.hovered() || open {
                p.text
            } else {
                p.secondary
            },
        );
        // The Agent's header: + starts a new chat.
        if id == PanelId::Agent {
            let nrect = Rect::from_center_size(
                Pos2::new(rect.right() - 40.0, rect.center().y),
                Vec2::new(22.0, 20.0),
            );
            let some = !self.agent.log.is_empty() || self.agent.running();
            let nresp = ui.interact(
                nrect,
                ui.make_persistent_id("agent-new-chat"),
                if some { Sense::click() } else { Sense::hover() },
            );
            nresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, some, tr("New Chat")));
            if some && nresp.hovered() {
                ui.painter().rect_filled(nrect, 4.0, p.hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(nrect.center(), Vec2::splat(11.0)),
                Icon::Plus,
                if !some {
                    p.tertiary
                } else if nresp.hovered() {
                    p.text
                } else {
                    p.secondary
                },
            );
            if nresp
                .on_hover_text(tr("New chat: the agent forgets this conversation"))
                .clicked()
            {
                self.agent.new_chat();
            }
            // Beside it, the clock: this design's earlier chats.
            let hrect = Rect::from_center_size(
                Pos2::new(rect.right() - 64.0, rect.center().y),
                Vec2::new(22.0, 20.0),
            );
            let hresp = ui.interact(
                hrect,
                ui.make_persistent_id("agent-history"),
                Sense::click(),
            );
            hresp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Chat History"))
            });
            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&hresp));
            if hresp.hovered() || open {
                ui.painter().rect_filled(hrect, 4.0, p.hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(hrect.center(), Vec2::splat(14.0)),
                Icon::History,
                if hresp.hovered() || open {
                    p.text
                } else {
                    p.secondary
                },
            );
            let hresp = hresp.on_hover_text(tr("Earlier chats about this design"));
            let mut pick: Option<String> = None;
            egui::Popup::menu(&hresp)
                .align(egui::RectAlign::BOTTOM_END)
                .show(|ui| {
                    ui.set_min_width(280.0);
                    ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                    let chats = self.doc_chats();
                    if chats.is_empty() {
                        ui.label(
                            egui::RichText::new(tr("No earlier chats about this design yet."))
                                .color(p.secondary),
                        );
                    }
                    for m in &chats {
                        let current = self.agent.hist_id.as_deref() == Some(m.id.as_str());
                        let title = if m.title.is_empty() {
                            tr("Untitled chat")
                        } else {
                            &m.title
                        };
                        let text = format!("{title}  ·  {}", m.ago());
                        if ui
                            .add(egui::Button::new(text).selected(current).truncate())
                            .on_hover_text(trn!(
                                "{agent} · {n} line",
                                "{agent} · {n} lines",
                                n = m.entries,
                                agent = m.agent.name()
                            ))
                            .clicked()
                        {
                            pick = Some(m.id.clone());
                            ui.close();
                        }
                    }
                });
            if let Some(id) = pick
                && self.agent.hist_id.as_deref() != Some(id.as_str())
            {
                self.open_chat(&id);
            }
        }
        egui::Popup::menu(&mresp)
            .align(egui::RectAlign::BOTTOM_END)
            .show(|ui| {
                ui.set_min_width(170.0);
                if id == PanelId::Agent {
                    // (Which agent: the name in the header.)
                    if ui.button(tr("New Chat")).clicked() {
                        self.agent.new_chat();
                        ui.close();
                    }
                    // (Floating over the canvas, it can step out of the way.)
                    if self.dock.place_of(key) == Place::Float {
                        if menu_toggle(ui, &mut self.dock.agent_auto_hide, tr("Auto-Hide"))
                            .on_hover_text(tr(
                                "Put the panel away when you click the canvas or pick another tool. The Agent button brings it back, with a dot when there's a reply.",
                            ))
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                    ui.menu_button(tr("Notify When Done"), |ui| {
                        ui.set_min_width(130.0);
                        ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
                        for mode in crate::notify::AgentNotify::ALL {
                            let checked = self.prefs.agent_notify == mode;
                            let mut atoms = egui::Atoms::default();
                            atoms.push_right(egui::Atom::paint(
                                Vec2::splat(12.0),
                                move |ui, args| {
                                    if checked {
                                        icons::paint(
                                            ui.painter(),
                                            args.rect,
                                            Icon::Check,
                                            args.fallback_text_color,
                                        );
                                    }
                                },
                            ));
                            atoms.push_right(mode.label());
                            let resp = ui.add(egui::Button::new(atoms));
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::RadioButton,
                                    true,
                                    checked,
                                    mode.label(),
                                )
                            });
                            if resp.clicked() {
                                if !checked {
                                    self.prefs.agent_notify = mode;
                                    self.prefs.save();
                                    if mode == crate::notify::AgentNotify::Banner {
                                        crate::notify::prepare_banners();
                                    }
                                }
                                ui.close();
                            }
                        }
                    });
                    if ui
                        .button(tr("Turn Off AI Features"))
                        .on_hover_text(crate::ai::about_off())
                        .clicked()
                    {
                        self.turn_off_ai(&ui.ctx().clone());
                        ui.close();
                    }
                    ui.separator();
                }
                if id == PanelId::Objects {
                    if menu_toggle(ui, &mut self.dock.layers_sewing_order, tr("List in Sewing Order"))
                        .on_hover_text(tr(
                            "List the layers as they sew, the first at the top. Off: what's on top is at the top, as in Illustrator.",
                        ))
                        .clicked()
                    {
                        ui.close();
                    }
                    self.commands_toggle(ui, id);
                    ui.separator();
                    self.visibility_menu_items(ui);
                    ui.separator();
                }
                if id == PanelId::Sequence {
                    self.commands_toggle(ui, id);
                    ui.separator();
                    self.sequence_menu_items(ui);
                    ui.separator();
                    self.visibility_menu_items(ui);
                    ui.separator();
                    if ui
                        .button(tr("Group Colors"))
                        .on_hover_text(tr("Fewer thread changes, without breaking layering"))
                        .clicked()
                    {
                        self.group_colors();
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(tr("Collapse All"))
                        .on_hover_text(tr("The color blocks alone"))
                        .clicked()
                    {
                        self.sequence_fold(true);
                        ui.close();
                    }
                    if ui.button(tr("Expand All")).clicked() {
                        self.sequence_fold(false);
                        ui.close();
                    }
                    ui.separator();
                    // (Layers put in their place by hand: back to the
                    // shortest way round.)
                    let kept = self.ed.doc.shapes.iter().any(|s| s.params.keep.is_some());
                    if ui
                        .add_enabled(kept, egui::Button::new(tr("Reset Sequence Order")))
                        .on_hover_text(tr(
                            "Sew layers of one thread the shortest way round again, where you've put them in an order of your own.",
                        ))
                        .clicked()
                    {
                        self.sequence_reset();
                        ui.close();
                    }
                    ui.separator();
                }
                if id == PanelId::Stitch {
                    if menu_toggle(ui, &mut self.dock.stitch_types_collapse, tr("Auto-Adjust"))
                        .on_hover_text(tr(
                            "Keep the stitch types to one row: those that don't fit are behind …. Off: they all show, on more rows.",
                        ))
                        .clicked()
                    {
                        ui.close();
                    }
                    ui.separator();
                }
                if id == PanelId::Threads {
                    if ui
                        .button(tr("Group Colors"))
                        .on_hover_text(tr("Fewer thread changes, without breaking layering"))
                        .clicked()
                    {
                        self.group_colors();
                        ui.close();
                    }
                    if ui
                        .button(tr("Convert Threads…"))
                        .on_hover_text(tr(
                            "Every thread in the design to its nearest in another maker's chart, each swap shown first",
                        ))
                        .clicked()
                    {
                        self.open_convert();
                        ui.close();
                    }
                    if ui
                        .button(tr("Recolor Artwork…"))
                        .on_hover_text(tr(
                            "New threads for the design, one by one or from a preset",
                        ))
                        .clicked()
                    {
                        self.open_recolor();
                        ui.close();
                    }
                    // (Only for a design opened from a machine file, once
                    // its colors have been changed.)
                    if self.ed.doc.recolored_from_file()
                        && ui
                            .button(tr("Restore Original Colors"))
                            .on_hover_text(tr("Put every object back in the thread its file gave it"))
                            .clicked()
                    {
                        self.restore_original_colors();
                        ui.close();
                    }
                    ui.separator();
                    if menu_toggle(ui, &mut self.dock.show_palette, tr("Show Palette")).clicked() {
                        ui.close();
                    }
                    let name = self.palettes.name(self.palettes.source);
                    if ui
                        .button(tr!("Match All to {palette}", palette = name))
                        .on_hover_text(tr(
                            "Change every color in the design to the nearest one in this palette",
                        ))
                        .clicked()
                    {
                        self.match_all_to_palette();
                        ui.close();
                    }
                    ui.separator();
                }
                if !alone {
                    if ui
                        .button(if collapsed { tr("Expand") } else { tr("Collapse") })
                        .clicked()
                    {
                        self.dock.collapsed[key.index()] = !collapsed;
                        ui.close();
                    }
                    ui.separator();
                }
                let here = self.dock.place_of(key);
                for (to, label) in [
                    (Place::Left, tr("Dock Left")),
                    (Place::Right, tr("Dock Right")),
                    (Place::Float, tr("Float")),
                ] {
                    if to != here && ui.button(label).clicked() {
                        if to == Place::Float {
                            self.dock.float_at[key.index()] = IN_THE_CORNER;
                        }
                        self.dock.move_panel(key, to, None);
                        self.dock_ui.flyout = None;
                        ui.close();
                    }
                }
                // Its dock down to a strip of icons, each panel opening
                // beside it; from there, all the panels again.
                if here != Place::Float {
                    let side = here.side();
                    let (label, tip) = if self.dock.iconic[side] {
                        (tr("Expand Panels"), tr("Expand the panels"))
                    } else {
                        (tr("Collapse to Icons"), tr("Collapse to icons"))
                    };
                    if ui.button(label).on_hover_text(tip).clicked() {
                        self.dock.iconic[side] = !self.dock.iconic[side];
                        self.dock_ui.flyout = None;
                        ui.close();
                    }
                }
                if tabs.is_some()
                    && ui.button(tr!("Separate {panel}", panel = tr(id.title()))).clicked()
                {
                    // Out of the group, just below it.
                    let place = self.dock.place_of(key);
                    let group = self.dock.members(key);
                    let last = self
                        .dock
                        .order
                        .iter()
                        .rposition(|x| group.contains(x))
                        .unwrap_or(0);
                    let next = self.dock.order[last + 1..].iter().copied().find(|&x| {
                        self.dock.tab_of[x.index()].is_none() && self.dock.place_of(x) == place
                    });
                    self.dock.separate(id);
                    self.dock.move_panel(id, place, next);
                    ui.close();
                }
                ui.separator();
                // (Every panel's, as it is in Settings: not this one's.)
                if menu_toggle(ui, &mut self.prefs.compact, tr("Compact Layout"))
                    .on_hover_text(tr(
                        "Compact has slimmer bars, and panels that fit a narrow dock, leaving more of the window to your design.",
                    ))
                    .clicked()
                {
                    self.prefs.save();
                    ui.close();
                }
                ui.separator();
                if ui.button(tr("Hide Panel")).clicked() {
                    self.dock.toggle(id);
                    self.dock_ui.flyout = None;
                    ui.close();
                }
            });
        if resp.clicked() && !mresp.clicked() && !picked_agent && !alone {
            self.dock.collapsed[key.index()] = !collapsed;
        }
        if id == PanelId::Agent && collapsed {
            // Working with the transcript put away: the step and the time
            // after the title (the transcript's own spinner shows otherwise).
            self.paint_agent_header(ui, title, rect);
        }
        // The body opens and closes smoothly.
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            body_id(key),
            !collapsed,
        );
        state.set_open(!collapsed);
        let scroll = self.dock_ui.body_max;
        state.show_body_unindented(ui, |ui| {
            let padded = |s: &mut Studio, ui: &mut egui::Ui| {
                egui::Frame::new()
                    .inner_margin(theme::pad())
                    .show(ui, |ui| {
                        let w = ui.available_width();
                        ui.set_width(w);
                        theme::fitted(ui, w, |ui| body(s, ui));
                    });
            };
            match scroll {
                Some(h) => {
                    // (In a dock, that tall wherever it is in the dock:
                    // see the Layers list.)
                    // (And no taller than what was in it last, or it
                    // would stand open below that.)
                    // (A panel held at one height is that tall whatever
                    // is in it, and scrolls with the wheel for the rest.)
                    let fixed = self.dock_ui.body_fixed;
                    // (More isn't scrolled away: it's under what is.)
                    let k = key.index();
                    let foot = if self.dock_ui.had_foot[k] { FOOT_H } else { 0.0 };
                    let h = (h - foot).max(0.0);
                    let least = if self.dock_ui.in_window {
                        64.0
                    } else if fixed {
                        h
                    } else {
                        h.min((self.dock_ui.natural[k] - foot).max(0.0))
                    };
                    self.dock_ui.foot_more = None;
                    let out = egui::ScrollArea::vertical()
                        .id_salt(("panel-body", key))
                        .max_height(h)
                        .min_scrolled_height(least)
                        // (In a dock the wheel is the dock's, wherever the
                        // pointer is: a panel made short doesn't catch it
                        // on the way past. Its own bar scrolls it.)
                        .scroll_source(egui::scroll_area::ScrollSource {
                            mouse_wheel: self.dock_ui.in_window || fixed,
                            ..Default::default()
                        })
                        .auto_shrink([false, !fixed])
                        .show(ui, |ui| padded(self, ui));
                    let more = self.dock_ui.foot_more.take();
                    if let Some((panel, open)) = more {
                        let size = Vec2::new(ui.available_width(), FOOT_H);
                        let (foot, _) = ui.allocate_exact_size(size, Sense::hover());
                        let at = foot.shrink2(Vec2::new(theme::space::M, 0.0));
                        let clicked = ui
                            .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                                theme::more_button(ui, open)
                            })
                            .inner;
                        if clicked {
                            self.prefs.set_fold(&format!("more-{panel}"), !open);
                        }
                    }
                    if more.is_some() != self.dock_ui.had_foot[k] {
                        // (Not shown at the wrong height: laid out again.)
                        self.dock_ui.had_foot[k] = more.is_some();
                        ui.ctx().request_discard("a panel's More");
                    }
                    let foot = if more.is_some() { FOOT_H } else { 0.0 };
                    self.dock_ui.natural[k] = out.content_size.y + foot;
                }
                None => padded(self, ui),
            }
        });
        if id == PanelId::Agent {
            // The whole panel, header and all, open or put away, takes an
            // image dropped on it (see `drop_point`).
            let area = Rect::from_x_y_ranges(rect.x_range(), rect.top()..=ui.cursor().top().max(rect.bottom()));
            self.agent.panel_rect = Some(area);
            if self.agent.drop_over {
                self.paint_drop_target(ui, area);
            }
        }
    }

    /// One of the Agent's icons: an image dropped on it goes with the
    /// prompt (see `drop_point`), and while one is held over it, it says so.
    pub(crate) fn agent_drop_icon(&mut self, ui: &egui::Ui, rect: Rect) {
        self.agent.drop_icons.push(rect);
        if self.agent.drop_icon.is_some_and(|r| r.intersects(rect)) {
            let p = pal_ui(ui);
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("agent-drop-icon"),
            ));
            painter.rect(
                rect.expand(2.0),
                8.0,
                p.accent.gamma_multiply(0.18),
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// A file held over the Agent panel: it says it takes it.
    fn paint_drop_target(&self, ui: &egui::Ui, area: Rect) {
        let p = pal_ui(ui);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("agent-drop-target"),
        ));
        let painter = painter.with_clip_rect(ui.clip_rect().union(area));
        let inset = area.shrink(2.0);
        painter.rect(
            inset,
            6.0,
            p.accent.gamma_multiply(0.12),
            Stroke::new(2.0, p.accent),
            egui::StrokeKind::Inside,
        );
        // (On a pill of its own: it lands on whatever the panel shows.)
        let galley = painter.layout_no_wrap(
            tr("Drop to attach").to_string(),
            egui::FontId::proportional(13.0),
            p.on_accent(),
        );
        let pill = Rect::from_center_size(inset.center(), galley.size() + Vec2::new(24.0, 12.0));
        if inset.height() >= pill.height() + 4.0 && inset.width() >= pill.width() + 4.0 {
            painter.rect_filled(pill, pill.height() / 2.0, p.accent);
            painter.galley(pill.center() - galley.size() / 2.0, galley, p.on_accent());
        }
    }

    // ------------------------------------------------------------ left dock

    /// The panels (group leads) in a place, in order, that have something
    /// to show.
    pub fn panels_in(&self, place: Place) -> Vec<PanelId> {
        let mut v: Vec<PanelId> = self
            .dock
            .order
            .iter()
            .copied()
            .filter(|&p| {
                self.dock.tab_of[p.index()].is_none()
                    && self.dock.place_of(p) == place
                    && !self.group_shown(p).is_empty()
            })
            .collect();
        // Lettering comes up its dock while text is selected, as
        // Illustrator brings the Character panel forward: its settings
        // aren't buried under the others. Layers, at the top, stays there:
        // Lettering's under it. (One that's been put above it stays too.)
        if let Some(k) = v.iter().position(|&p| p == PanelId::Lettering)
            && k > 0
        {
            let l = v.remove(k);
            let layers = self.group_shown(v[0]).contains(&PanelId::Objects);
            v.insert(usize::from(layers), l);
        }
        v
    }

    /// The panels of a group that are showing (visible, with something to show).
    pub fn group_shown(&self, lead: PanelId) -> Vec<PanelId> {
        self.dock
            .members(lead)
            .into_iter()
            .filter(|&q| self.dock.visible(q) && self.applies(q))
            .collect()
    }

    /// Every panel showing in a place, tabs included (for icon strips).
    pub fn panels_flat_in(&self, place: Place) -> Vec<PanelId> {
        self.panels_in(place)
            .into_iter()
            .flat_map(|l| self.group_shown(l))
            .collect()
    }

    /// The icons in a place's strip, each with the panels it's for: one
    /// each, but Layers and Sequence, whose icons are the same, have one
    /// between them while they're tabs of one group.
    fn icons_in(&self, place: Place) -> Vec<Vec<PanelId>> {
        let pair = [PanelId::Objects, PanelId::Sequence];
        let mut icons: Vec<Vec<PanelId>> = Vec::new();
        for id in self.panels_flat_in(place) {
            let lead = self.dock.lead_of(id);
            let with = icons.iter_mut().find(|of| {
                pair.contains(&id) && pair.contains(&of[0]) && self.dock.lead_of(of[0]) == lead
            });
            match with {
                Some(of) => of.push(id),
                None => icons.push(vec![id]),
            }
        }
        icons
    }

    /// Lettering only shows with lettering selected.
    fn applies(&self, p: PanelId) -> bool {
        match p {
            PanelId::Lettering => {
                self.sel_indices().len() == 1
                    && self
                        .sel_index()
                        .is_some_and(|i| self.ed.doc.is_lettering(i) && self.ed.doc.lettering(i).is_some())
            }
            _ => true,
        }
    }

    /// Whether a dock has anything in it (or is a drop target mid-drag).
    pub fn dock_shown(&self, side: Place) -> bool {
        let on = match side {
            Place::Left => self.dock.left,
            _ => self.dock.right,
        };
        on && (!self.panels_in(side).is_empty()
            || (self.dock_ui.drag.is_some() && self.dock_ui.offered[side.side()]))
    }

    /// What the thread does after object `i` (or, `after` false, before
    /// it) in the plan: cut there, or on to the next (from the one
    /// before) by stitches or a jump. None at a block's end (its start),
    /// and for an object that sews nothing.
    pub(crate) fn link_at(&self, i: usize, after: bool) -> Option<Link> {
        let d = &self.ed.design;
        if !self.ed.sequence_planned() {
            return None;
        }
        // Where its stitches end (begin): block, run, and its place among
        // the run's spans.
        let mut at: Option<(usize, usize, usize)> = None;
        'find: for (b, runs) in d.stitch_shapes.iter().enumerate() {
            for (r, spans) in runs.iter().enumerate() {
                for (k, s) in spans.iter().enumerate() {
                    if s.1 == i {
                        at = Some((b, r, k));
                        if !after {
                            break 'find;
                        }
                    }
                }
            }
        }
        self.link_from(after, at?)
    }

    /// [`Self::link_at`] after each of `of`, in one look through the plan
    /// however many they are.
    fn links_after(&self, of: &[usize]) -> Vec<Link> {
        if !self.ed.sequence_planned() {
            return Vec::new();
        }
        let mut last: Vec<Option<(usize, usize, usize)>> = vec![None; self.ed.doc.shapes.len()];
        for (b, runs) in self.ed.design.stitch_shapes.iter().enumerate() {
            for (r, spans) in runs.iter().enumerate() {
                for (k, s) in spans.iter().enumerate() {
                    if let Some(at) = last.get_mut(s.1) {
                        *at = Some((b, r, k));
                    }
                }
            }
        }
        of.iter().filter_map(|&i| self.link_from(true, (*last.get(i)?)?)).collect()
    }

    /// [`Self::link_at`], for the place in the plan where an object's
    /// stitches end (begin): block, run, and which of the run's spans.
    fn link_from(&self, after: bool, (b, r, k): (usize, usize, usize)) -> Option<Link> {
        let d = &self.ed.design;
        let runs = &d.blocks.get(b)?.runs;
        let spans = &d.stitch_shapes[b][r];
        let pts = &runs.get(r)?.pts;
        // In one run with its neighbour: sewn on. The way taken, where
        // the plan noted one (travel is the later object's); else the
        // stitch across.
        let sewn = |join: usize| -> Option<Link> {
            let from = join.checked_sub(1)?;
            let last = pts.len().checked_sub(1)?;
            let to = d
                .travels
                .iter()
                .find(|t| t.block == b && t.run == r && t.from.abs_diff(from) <= 1)
                .map_or(join, |t| t.to.max(join));
            Some(Link::Way(pts.get(from..=to.min(last))?.to_vec()))
        };
        // Run to run: a cut. (Uncut, a jump: not lit, since the green
        // of a connection says it can be taken in hand and reshaped, and
        // a jump can't; its dashed line is on the canvas as it is.)
        let between = |from: &zigzag::design::Run, to: &zigzag::design::Run| -> Option<Link> {
            to.trim_before.then_some(Link::Cut(*from.pts.last()?))
        };
        if after {
            match spans.get(k + 1) {
                Some(next) => sewn(next.0),
                None => between(&runs[r], runs.get(r + 1)?),
            }
        } else if k > 0 {
            sewn(spans[k].0)
        } else {
            between(runs.get(r.checked_sub(1)?)?, &runs[r])
        }
    }

    /// What ZigZag does of its own accord after each object, by the
    /// objects' uids: cuts the thread ([`Self::planned_cuts`]), or sews
    /// it on to the next (the connections the canvas shows: travel
    /// longer than a hop). Worked out once for each plan (not each
    /// frame); while a plan is behind the document, the last one's, so
    /// the marks don't blink off as the list is edited.
    fn planned_after(&mut self) -> std::rc::Rc<PlannedAfter> {
        let fresh = self.dock_ui.planned_after.as_ref().is_some_and(|c| c.0 == self.ed.replans);
        if !fresh && (self.ed.sequence_planned() || self.dock_ui.planned_after.is_none()) {
            let made = PlannedAfter::of(&self.ed);
            self.dock_ui.planned_after = Some((self.ed.replans, std::rc::Rc::new(made)));
        }
        self.dock_ui.planned_after.as_ref().map(|c| c.1.clone()).unwrap_or_default()
    }

    /// The object the thread goes on to from `i` by a route of its own
    /// (`via`, drawn on the canvas, kept with the object it goes to):
    /// where there's one, it's sewn, so it's a run that's been set. None
    /// where it doesn't count, the thread being cut or the machine
    /// stopped between them.
    fn routed_next(&mut self, i: usize) -> Option<usize> {
        let j = self.route_kept(i)?;
        let p = &self.ed.doc.shapes[i].params;
        (p.trim != Some(true)
            && p.stop != Some(true)
            && self.ed.doc.shapes[j].params.trim_before != Some(true))
        .then_some(j)
    }

    /// Those of `of` the thread goes on from by a route of its own (see
    /// [`Self::routed_next`]). (Asked each frame of all that's selected:
    /// the search for each only where the design has a route at all.)
    fn routed_after(&mut self, of: &[usize]) -> std::collections::HashSet<usize> {
        if self.ed.doc.shapes.iter().all(|s| s.params.via.is_none()) {
            return Default::default();
        }
        of.iter().copied().filter(|&j| self.routed_next(j).is_some()).collect()
    }

    /// What's sewn after what is another document's now (one opened, or
    /// another tab in front): none of it is this one's, though the same
    /// numbers name its objects.
    pub(crate) fn forget_planned_after(&mut self) {
        self.dock_ui.planned_after = None;
    }

    /// [`Self::route_kept`], to take the route off: only while the plan
    /// is the document's. What was sewn after `i` before an edit may be
    /// another object now, whose route isn't this one's to take.
    fn route_to_take_off(&mut self, i: usize) -> Option<usize> {
        self.plan_is_current().then(|| self.route_kept(i)).flatten()
    }

    /// The object sewn after `i` that has a route from it, whether it's
    /// sewn by that or cut: what's chosen for after `i` takes its place.
    fn route_kept(&mut self, i: usize) -> Option<usize> {
        let uid = self.ed.doc.shapes.get(i)?.uid;
        let next = *self.planned_after().next.get(&uid)?;
        self.ed.doc
            .shapes
            .iter()
            .position(|s| s.uid == next)
            .filter(|&j| self.ed.doc.shapes[j].params.via.is_some())
    }

    /// The objects ZigZag cuts the thread after without being told to (by
    /// index): the plan's trims within a color block, between one object
    /// and the next. (Not a cut inside one object, a letter's pieces say;
    /// nor one that's set on either object, which shows as set; nor the
    /// end of a block, which its bar shows.)
    #[cfg(test)]
    pub(crate) fn planned_cuts(&self) -> Vec<bool> {
        let mut cuts = vec![false; self.ed.doc.shapes.len()];
        let d = &self.ed.design;
        for (block, shapes) in d.blocks.iter().zip(&d.stitch_shapes) {
            for (r, run) in block.runs.iter().enumerate().skip(1) {
                if !run.trim_before {
                    continue;
                }
                let from = shapes.get(r - 1).and_then(|s| s.last()).map(|s| s.1);
                let to = shapes.get(r).and_then(|s| s.first()).map(|s| s.1);
                let (Some(from), Some(to)) = (from, to) else { continue };
                let (Some(a), Some(b)) = (self.ed.doc.shapes.get(from), self.ed.doc.shapes.get(to)) else {
                    continue;
                };
                if from != to && a.params.trim != Some(true) && b.params.trim_before != Some(true) {
                    cuts[from] = true;
                }
            }
        }
        cuts
    }

    /// The extra width a floating Layers or Sequence panel has for its
    /// rows' place for a cut, a stop or a join.
    fn commands_room(&self, id: PanelId) -> f32 {
        if matches!(id, PanelId::Objects | PanelId::Sequence) { COMMANDS_W } else { 0.0 }
    }

    /// How wide panel `id` is out of the docks, floating or opened from its
    /// icon: in the Compact layout, as the right dock starts, so what's in
    /// it is fitted as it is there. (Not the Agent's conversation.)
    fn window_w(&self, id: PanelId) -> f32 {
        let agent = id == PanelId::Agent || self.group_shown(id).contains(&PanelId::Agent);
        if self.prefs.compact && !agent {
            crate::app::RIGHT_DOCK_NARROWEST
        } else {
            float_w(id) + self.commands_room(id)
        }
    }

    /// Layers and Sequence each remember their own sewing action display setting.
    fn commands_toggle(&mut self, ui: &mut egui::Ui, id: PanelId) {
        let on = if id == PanelId::Sequence {
            &mut self.dock.sequence_commands
        } else {
            &mut self.dock.layers_commands
        };
        if menu_toggle(ui, on, tr("Always Show Sewing Actions"))
            .on_hover_text(tr(
                "Show planned actions on every row. When off, hover over or select a row to see them. Actions you set stay visible.",
            ))
            .clicked()
        {
            self.dock.save();
            ui.close();
        }
    }

    pub fn dock_iconic(&self, side: Place) -> bool {
        self.dock.iconic[side.side()]
    }

    /// One panel, header and body.
    fn show_panel(&mut self, ui: &mut egui::Ui, id: PanelId, place: Place) {
        self.dock_ui.current = Some(place);
        let top = ui.cursor().top();
        // A tab group shows one header with a tab each, and its front tab.
        let lead = self.dock.lead_of(id);
        let shown = self.group_shown(lead);
        let id = if shown.len() > 1 {
            let front = self.dock.active[lead.index()]
                .filter(|a| shown.contains(a))
                .unwrap_or(shown[0]);
            self.dock_ui.tabs = Some((lead, shown));
            front
        } else {
            shown.first().copied().unwrap_or(id)
        };
        // In a dock (not a window, a flyout, or the Agent at the foot of
        // one, which has its own divider), a panel is as tall as its
        // bottom edge was dragged to: the Layers list itself that tall,
        // any other panel scrolling within it.
        let docked =
            place != Place::Float && !self.dock_ui.in_window && self.dock_ui.pinned_h.is_none();
        let set = self.dock.heights[lead.index()].filter(|_| docked);
        // (The Sequence panel is the Layers list as it's sewn: a list too,
        // as tall as the same edge was dragged to when they share a panel.)
        let list = matches!(id, PanelId::Objects | PanelId::Sequence);
        // The Stitch panel keeps one height whatever is selected: what's
        // in it changes with the stitch type (a satin has twice a fill's
        // settings), and a panel that grew and shrank with it would move
        // every panel under it at each click on a layer. It scrolls for
        // what doesn't fit, and stands open under what's shorter.
        // (With nothing selected, or objects of several stitch types, it
        // has no settings, and is as tall as what it has: the panels under
        // it are in reach, not below a big empty space.)
        // (One height with its advanced settings put away and another with
        // them showing, as they are now: More changes it once drawn.)
        let rows_shown = self.stitch_rows_shown();
        let fixed = id == PanelId::Stitch
            && docked
            && self.sel_index().is_some()
            && !self.several_kinds();
        if id == PanelId::Stitch && docked {
            // (As wide as its settings will be: see `theme::fitted`.)
            let w = ui.available_width() - theme::pad().sum().x;
            let key = (self.prefs.compact, w < theme::NARROW_W);
            let d = &mut self.dock_ui;
            if d.stitch_fill_key != key {
                // (Not measured in this one yet: as they were, until a
                // fill's selected, rather than a height for neither.)
                let was = d.stitch_fill_h;
                d.stitch_fill_kept.insert(d.stitch_fill_key, was);
                d.stitch_fill_key = key;
                d.stitch_fill_h = d.stitch_fill_kept.get(&key).copied().unwrap_or(was);
            }
        }
        let set = if fixed {
            // (Its own height if its edge was dragged; else a fill's
            // settings exactly, as they were last laid out: no bar to
            // scroll a fill's by a few points.)
            // (With the advanced ones put away, no fill's yet: no taller
            // than what's in it, or it would stand open above More.)
            let usual = match self.dock_ui.natural[lead.index()] {
                now if rows_shown == 0 && now > 0.0 => STITCH_H.min((now + PANEL_EDGE).ceil() + 1.0),
                _ => STITCH_H,
            };
            Some(set.unwrap_or(self.dock_ui.stitch_fill_h[rows_shown].unwrap_or(usual)))
        } else {
            // (A height no less than what's in a panel of settings holds
            // nothing in: it's as tall as that, as if no height were set.)
            set.filter(|h| list || *h + 1.0 < self.dock_ui.natural[lead.index()])
        };
        if list {
            self.dock_ui.set_h = set;
        } else if let Some(h) = set {
            // (Less the strip at its foot that's dragged for its height:
            // what's cut off there would be under it otherwise.)
            self.dock_ui.body_max = Some(h - PANEL_EDGE);
            self.dock_ui.body_fixed = fixed;
        }
        match id {
            PanelId::Stitch => {
                let d = self.stitch_header();
                self.panel_with(ui, id, d, |s, ui| s.stitch_body(ui));
                crate::profile::mark("d:stitch");
            }
            PanelId::Transform => {
                self.panel(ui, id, |s, ui| s.transform_body(ui));
                crate::profile::mark("d:transform");
            }
            PanelId::Lettering => {
                self.panel(ui, id, |s, ui| {
                    if let Some(i) = s.sel_index() {
                        s.lettering_panel(ui, i);
                    }
                });
                crate::profile::mark("d:lettering");
            }
            PanelId::Threads => {
                self.panel(ui, id, |s, ui| s.threads_body(ui));
                crate::profile::mark("d:threads");
            }
            PanelId::Document => {
                self.panel(ui, id, |s, ui| s.document_body(ui));
                crate::profile::mark("d:document");
            }
            PanelId::Objects => {
                self.panel(ui, id, |s, ui| s.objects_body(ui, false));
                crate::profile::mark("d:objects");
            }
            PanelId::Sequence => {
                self.panel(ui, id, |s, ui| s.objects_body(ui, true));
                crate::profile::mark("d:sequence");
            }
            PanelId::Agent => {
                self.panel(ui, id, |s, ui| s.agent_body(ui));
                crate::profile::mark("d:agent");
            }
        }
        self.dock_ui.tabs = None;
        if set.is_some() && !list && !self.dock.collapsed(lead) {
            ui.allocate_exact_size(
                Vec2::new(ui.available_width(), PANEL_EDGE),
                Sense::hover(),
            );
        }
        let r = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        self.dock_ui.drawn.push((place, lead, r));
        if docked {
            self.dock_ui.set_h = None;
            if set.is_some() && !list {
                self.dock_ui.body_max = None;
                self.dock_ui.body_fixed = false;
            }
            // How tall a fill's settings are, for the Stitch panel's own
            // height: what's in it now, when it's showing one fill's. (It
            // differs with the interface's size, and between Basic and
            // Advanced.)
            if fixed
                && self.sel_indices().len() == 1
                && self.sel_index().is_some_and(|i| {
                    let s = &self.ed.doc.shapes[i];
                    s.params.kind.unwrap_or(Kind::Fill) == Kind::Fill
                })
                && !self.dock.collapsed(lead)
            {
                let all = (self.dock_ui.natural[lead.index()] + PANEL_EDGE).ceil() + 1.0;
                if all > PANEL_MIN_H {
                    self.dock_ui.stitch_fill_h[rows_shown] = Some(all);
                }
            }
            self.panel_edge(ui, lead, id, r, set, fixed);
        }
    }

    /// The bottom edge of a docked panel (`lead`'s group, `front` showing,
    /// drawn in `r`): drag it for the panel's height, double-click it to
    /// have the panel as tall as what's in it again (the Stitch panel, as
    /// tall as it is to begin with). `fixed`: it's held at its height,
    /// whatever's in it. (After VectorCraft's
    /// dividers between docked panels; here the dock scrolls as a whole,
    /// so the panels below move rather than give way.)
    fn panel_edge(
        &mut self,
        ui: &mut egui::Ui,
        lead: PanelId,
        front: PanelId,
        r: Rect,
        set: Option<f32>,
        fixed: bool,
    ) {
        let k = lead.index();
        let open = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            body_id(lead),
            !self.dock.collapsed(lead),
        )
        .openness(ui.ctx());
        if self.dock.collapsed(lead) || open < 1.0 || self.dock_ui.drag.is_some() {
            return;
        }
        let body_h = r.height() - HEADER_H;
        // (A list is as tall as it's made; anything else, no taller than
        // what's in it.)
        let list = matches!(front, PanelId::Objects | PanelId::Sequence);
        if set.is_none() || list {
            self.dock_ui.natural[k] = body_h;
        }
        // (Within the panel's margins, as what's in it is.)
        let bar = Rect::from_x_y_ranges(
            r.shrink2(Vec2::new(theme::space::M, 0.0)).x_range(),
            (r.bottom() - PANEL_EDGE)..=r.bottom(),
        );
        let resp = ui.interact(
            bar,
            ui.make_persistent_id(("panel-height", lead)),
            Sense::click_and_drag(),
        );
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Splitter,
                true,
                tr!("{panel} panel height", panel = tr(front.title())),
            )
        });
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ui.painter().hline(
                r.x_range(),
                r.bottom() - 1.0,
                Stroke::new(2.0, pal_ui(ui).accent),
            );
        }
        if resp.drag_started() {
            self.dock_ui.height_drag = Some((lead, body_h, self.dock.heights[k]));
        }
        if let Some((whose, from, was)) = self.dock_ui.height_drag
            && whose == lead
        {
            if resp.dragged() {
                let moved = ui.input(|i| {
                    i.pointer
                        .press_origin()
                        .zip(i.pointer.interact_pos())
                        .map_or(0.0, |(a, b)| b.y - a.y)
                });
                let want = from + moved;
                // Near all of what's in it, it takes all of it, rather
                // than scroll for the sake of a few points: a list at
                // that height, anything else fitted again (and so
                // growing with what's in it).
                // (The Stitch panel, held at one height: any height, as
                // a list has, with all of what's in it now to snap to.)
                self.dock.heights[k] = if list || fixed {
                    let full = if list {
                        // (Of the list in front: Layers', or the Sequence's.)
                        let of = usize::from(front == PanelId::Sequence);
                        self.dock_ui.layers_rows_h[of] + self.dock_ui.layers_overhead[of]
                    } else {
                        self.dock_ui.natural[k] + PANEL_EDGE
                    };
                    let most = self.dock_ui.column_h.iter().copied().fold(0.0, f32::max);
                    Some(if (want - full).abs() <= PANEL_SNAP {
                        full
                    } else {
                        want.clamp(PANEL_MIN_H, most.max(PANEL_MIN_H))
                    })
                } else if want >= self.dock_ui.natural[k] - PANEL_SNAP {
                    // (The Stitch panel with no settings in it: a height
                    // that's for when it has them, as it was.)
                    was.filter(|h| front == PanelId::Stitch && *h + 1.0 >= self.dock_ui.natural[k])
                } else {
                    Some(want.max(PANEL_MIN_H))
                };
            } else {
                self.dock_ui.height_drag = None;
            }
        }
        if resp.double_clicked() {
            self.dock.heights[k] = None;
        }
        resp.on_hover_text(tr("Drag to set this panel's height; double-click to fit what's in it"));
    }

    /// A dock: its panels in a column, or (collapsed) a strip of icons.
    pub fn dock_column(&mut self, ui: &mut egui::Ui, side: Place) {
        let p = pal_ui(ui);
        self.dock_ui.columns[side.side()] = Some(ui.max_rect());
        self.dock_ui.column_h[side.side()] = ui.max_rect().height();
        let ids = self.panels_in(side);
        if self.dock_iconic(side) {
            // A header-high bar over the icons holding » / « (expand), level
            // with the headers beside it.
            let (bar, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER_H), Sense::hover());
            ui.painter().rect_filled(bar, 0.0, p.header);
            ui.painter().hline(
                bar.x_range(),
                bar.bottom() - 0.5,
                Stroke::new(1.0, p.separator),
            );
            let b = Rect::from_center_size(bar.center(), Vec2::new(22.0, 20.0));
            let resp = ui.interact(
                b,
                ui.make_persistent_id(("dock-expand", side.side())),
                Sense::click(),
            );
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Expand Panels"))
            });
            if resp.hovered() {
                ui.painter().rect_filled(b, 4.0, p.hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(b.center(), Vec2::splat(10.0)),
                if side == Place::Left {
                    Icon::ChevronsRight
                } else {
                    Icon::ChevronsLeft
                },
                if resp.hovered() { p.text } else { p.secondary },
            );
            if resp.on_hover_text(tr("Expand the panels")).clicked() {
                self.dock.iconic[side.side()] = false;
                self.dock_ui.flyout = None;
            }
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                ui.add_space(theme::space::S);
                for of in self.icons_in(side) {
                    let id = of[0];
                    let lead = self.dock.lead_of(id);
                    let on = self.dock_ui.flyout.is_some_and(|f| of.contains(&f));
                    let name = of.iter().map(|q| tr(q.title())).collect::<Vec<_>>().join(" · ");
                    // Click for the flyout; drag to move the panel elsewhere.
                    let (rect, r) =
                        ui.allocate_exact_size(Vec2::splat(30.0), Sense::click_and_drag());
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, &name)
                    });
                    let bg = if on {
                        Some(crate::theme::selected_bg(p))
                    } else if r.is_pointer_button_down_on() {
                        Some(p.pressed)
                    } else if r.hovered() {
                        Some(p.hover)
                    } else {
                        None
                    };
                    if let Some(bg) = bg {
                        ui.painter().rect_filled(rect, 6.0, bg);
                    }
                    // (As the tool strip's buttons draw theirs: `icon_button`.)
                    icons::paint(
                        ui.painter(),
                        rect.shrink(rect.width() * 0.22),
                        id.icon(),
                        if on { p.accent } else { p.secondary },
                    );
                    if of.contains(&PanelId::Agent) {
                        self.agent_drop_icon(ui, rect);
                    }
                    // (For each of its panels: a flyout opens beside its own.)
                    self.dock_ui.drawn.extend(of.iter().map(|&q| (side, q, rect)));
                    if r.drag_started_by(egui::PointerButton::Primary)
                        && let Some(at) = ui.input(|i| i.pointer.press_origin())
                    {
                        // (Two panels' icon takes them both, with their group.)
                        let whole = of.len() > 1;
                        self.begin_panel_drag(if whole { lead } else { id }, rect, at, whole);
                    }
                    if r.on_hover_text(&name).clicked() {
                        // A tab opens with its group, itself in front (of
                        // two with one icon, the one that was last).
                        let front = self.dock.active[lead.index()]
                            .filter(|a| of.contains(a))
                            .unwrap_or(id);
                        self.dock_ui.flyout = if on { None } else { Some(front) };
                        self.dock.active[lead.index()] = Some(front);
                    }
                }
            });
            return;
        }
        // The Agent's group sits at the bottom of the dock, the rest above
        // it (scrolling on their own), a divider between to share the height.
        let pinned = ids
            .iter()
            .copied()
            .find(|&l| self.group_shown(l).contains(&PanelId::Agent));
        let rest: Vec<PanelId> = ids.iter().copied().filter(|&l| Some(l) != pinned).collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        let total = ui.available_height();
        const DIVIDER: f32 = 7.0;
        let mut top_h = total;
        let mut block = None;
        if let Some(lead) = pinned {
            let full = if rest.is_empty() {
                total
            } else {
                (total * self.dock.agent_share)
                    .clamp(200.0_f32.min(total), (total - 120.0).max(200.0))
            };
            // Collapsing it gives the others the room back, smoothly.
            let open = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                body_id(lead),
                !self.dock.collapsed(lead),
            )
            .openness(ui.ctx());
            let h = HEADER_H + (full - HEADER_H) * open;
            if !rest.is_empty() {
                top_h = (total - h - DIVIDER).max(0.0);
            }
            block = Some((lead, full));
        }
        if !rest.is_empty() || pinned.is_none() {
            egui::ScrollArea::vertical()
                .id_salt(("dock", side.side()))
                .auto_shrink([false, false])
                .max_height(top_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for id in rest {
                        self.show_panel(ui, id, side);
                    }
                    if self.dock_ui.drag.is_some() {
                        // Room to drop at the end of the column.
                        ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 60.0),
                            Sense::hover(),
                        );
                    }
                });
            if let Some((lead, _)) = block {
                // The divider: drag it to give the Agent more or less room.
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), DIVIDER), Sense::drag());
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Splitter, true, tr("Agent panel divider"))
                });
                let on = resp.hovered() || resp.dragged();
                if on && !self.dock.collapsed(lead) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                }
                ui.painter().hline(
                    r.x_range(),
                    r.center().y,
                    Stroke::new(
                        if on { 2.0 } else { 1.0 },
                        if on { p.accent } else { p.separator },
                    ),
                );
                if resp.dragged() && !self.dock.collapsed(lead) && total > 0.0 {
                    let share = self.dock.agent_share - resp.drag_delta().y / total;
                    self.dock.agent_share = share.clamp(0.15, 0.95);
                }
            }
        }
        if let Some((lead, full)) = block {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.dock_ui.pinned_h = Some(full);
            self.show_panel(ui, lead, side);
            self.dock_ui.pinned_h = None;
        }
        // (Nothing in the dock to carry it: an empty dock mid-drag.)
    }

    /// Panels outside the docks: floating ones, and the flyout from an icon strip.
    pub fn floating_panels(&mut self, ctx: &egui::Context) {
        // (How many wait in the corner so far: each a step from the last.)
        let mut cornered = 0.0;
        for id in self.panels_in(Place::Float) {
            let canvas = if self.ws.canvas_rect.is_positive() {
                self.ws.canvas_rect
            } else {
                ctx.content_rect()
            };
            let mut at = self.dock.float_at[id.index()];
            if !at.is_finite() {
                // In the canvas's lower left, a little in from its edges.
                // (A second one there steps up and across, so neither
                // hides the other's header.)
                at = canvas.left_bottom()
                    + Vec2::new(theme::space::M, -theme::space::M)
                    + Vec2::new(24.0, -(HEADER_H + 4.0)) * cornered;
                cornered += 1.0;
            }
            // Never down over the bar under the canvas (the player).
            let within = Rect::from_min_max(
                ctx.content_rect().min,
                Pos2::new(ctx.content_rect().right(), canvas.bottom()),
            );
            // (By its bottom: collapsed, its header stays where it ended.)
            egui::Area::new(egui::Id::unique(("float-panel", id.index())))
                .order(egui::Order::Middle)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(at)
                .constrain_to(within)
                .show(ctx, |ui| {
                    let frame = egui::Frame::popup(ui.style())
                        .inner_margin(egui::Margin::ZERO)
                        .corner_radius(8)
                        .show(ui, |ui| {
                            ui.set_width(self.window_w(id));
                            ui.spacing_mut().item_spacing.y = 0.0;
                            // Its body scrolls under its header, short of
                            // the window's top (it's placed by its bottom). (Not the Agent's: its
                            // conversation scrolls on its own.)
                            if !self.group_shown(id).contains(&PanelId::Agent) {
                                let room = (at.y - ctx.content_rect().top() - 24.0)
                                    .max(HEADER_H + 120.0);
                                // (All of it, not last frame's size: see the
                                // flyout's.)
                                ui.set_max_height(room);
                                self.dock_ui.body_max = Some(room - HEADER_H);
                            }
                            // (The Agent's own height, never more than the
                            // window has above its bottom: a height set in
                            // a bigger window would put its header, and the
                            // edge that resizes it, off the top.)
                            self.dock_ui.window_max =
                                Some((at.y - ctx.content_rect().top() - 8.0).max(AGENT_FLOAT_MIN));
                            self.dock_ui.in_window = true;
                            self.show_panel(ui, id, Place::Float);
                            self.dock_ui.in_window = false;
                            self.dock_ui.body_max = None;
                            self.dock_ui.window_max = None;
                        })
                        .response
                        .rect;
                    // The Agent's top edge takes hold to make it taller or
                    // shorter (it's placed by its bottom, which stays put).
                    let lead = self.dock.lead_of(id);
                    if self.group_shown(id).contains(&PanelId::Agent)
                        && !self.dock.collapsed[lead.index()]
                    {
                        let grab = grab_radius(ui.ctx(), 3.0);
                        let edge = Rect::from_x_y_ranges(
                            frame.x_range().shrink(10.0),
                            egui::Rangef::new(frame.top() - grab, frame.top() + grab),
                        );
                        let r = ui.interact(edge, egui::Id::unique("agent-float-height"), Sense::drag());
                        if r.hovered() || r.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                        }
                        if r.dragged() {
                            let room = (frame.bottom() - ctx.content_rect().top() - 8.0)
                                .max(AGENT_FLOAT_MIN);
                            self.dock.agent_float_h = (self.dock.agent_float_h
                                - r.drag_delta().y)
                                .clamp(AGENT_FLOAT_MIN, room);
                        }
                    }
                });
        }
        // The flyout beside an icon strip.
        let Some(id) = self.dock_ui.flyout else {
            return;
        };
        let place = self.dock.place_of(id);
        let side_iconic = place != Place::Float && self.dock_iconic(place);
        let anchor = self
            .dock_ui
            .drawn
            .iter()
            .find(|(pl, p, _)| *p == id && *pl == place)
            .map(|x| x.2);
        let (Some(anchor), true) = (anchor, side_iconic) else {
            self.dock_ui.flyout = None;
            return;
        };
        let (pivot, pos) = match place {
            Place::Left => (
                egui::Align2::LEFT_TOP,
                Pos2::new(anchor.right() + theme::space::S, anchor.top()),
            ),
            _ => (
                egui::Align2::RIGHT_TOP,
                Pos2::new(anchor.left() - theme::space::S, anchor.top()),
            ),
        };
        let max_h = (ctx.content_rect().bottom() - pos.y - 40.0).max(200.0);
        let area = egui::Area::new(egui::Id::unique("panel-flyout"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(pos)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::ZERO)
                    .corner_radius(8)
                    .show(ui, |ui| {
                        ui.set_width(self.window_w(id));
                        // All the height it may take, not just last frame's
                        // (an area's room is the size it was): it shrinks to
                        // what's in it, and grows when that does, as a panel
                        // opened in it.
                        ui.set_max_height(max_h);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // Its header stays put; the body scrolls under it.
                        self.dock_ui.body_max = Some(max_h - HEADER_H);
                        self.dock_ui.window_max = Some(max_h);
                        self.dock_ui.in_window = true;
                        self.show_panel(ui, id, place);
                        self.dock_ui.in_window = false;
                        self.dock_ui.body_max = None;
                        self.dock_ui.window_max = None;
                    });
            });
        // A click elsewhere closes it (not one in its own menus). Not the
        // Agent while it waits for a sign-in: coming back from the browser
        // with the code is a click in the window, and closing it would take
        // the field for the code away.
        let lead = self.dock.lead_of(id);
        let group = self.group_shown(lead);
        let shown = if group.len() > 1 {
            self.dock.active[lead.index()]
                .filter(|a| group.contains(a))
                .unwrap_or(group[0])
        } else {
            group.first().copied().unwrap_or(id)
        };
        let signing_in = shown == PanelId::Agent
            && matches!(self.agent.setup.step, crate::agent_setup::Step::SigningIn(_));
        let outside = !signing_in && ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
        });
        if outside && !egui::Popup::is_any_open(ctx) {
            self.dock_ui.flyout = None;
        }
    }

    /// Where a dragged panel would land if dropped at `pos`: on another
    /// panel's header (into its tab group), in a dock before a panel, or
    /// floating.
    fn drop_target(&self, pos: Pos2, d: PanelDrag) -> DropAt {
        let own = if d.whole {
            self.dock.lead_of(d.id)
        } else {
            d.id
        };
        // (A panel floating on its own follows the pointer: its own header
        // is always under it, and says nothing about where it's going.)
        let floating = self.dock.place_of(d.id) == Place::Float
            && (d.whole || self.dock.members(self.dock.lead_of(d.id)).len() == 1);
        // Another panel's header (an icon in a strip counts as one): into
        // its group. Its own group's header leaves things as they are.
        for (_, lead, r) in &self.dock_ui.drawn {
            if floating && self.dock.lead_of(*lead) == own {
                continue;
            }
            let header = Rect::from_min_size(r.min, Vec2::new(r.width(), r.height().min(26.0)));
            // Its top edge inserts above it instead (an icon has no edge).
            let edge = if r.height() > 30.0 { 7.0 } else { 0.0 };
            if header.contains(pos) && pos.y > header.top() + edge {
                return DropAt::Tab(self.dock.lead_of(*lead));
            }
        }
        for side in [Place::Left, Place::Right] {
            // (A floating panel docks from that edge of the window, not
            // wherever it's moved over a dock: see `offered`.)
            if floating && !self.dock_ui.offered[side.side()] {
                continue;
            }
            let over = self.dock_ui.columns[side.side()].is_some_and(|r| {
                r.contains(pos) || (floating && self.floating_rect(pos, d).is_some_and(|f| f.intersects(r)))
            });
            if over {
                let before = self
                    .dock_ui
                    .drawn
                    .iter()
                    .filter(|(pl, p, _)| *pl == side && *p != own)
                    .find(|(_, _, r)| pos.y < r.center().y)
                    .map(|x| x.1);
                return DropAt::Dock(side, before);
            }
        }
        DropAt::Float
    }

    /// Where a panel floating on its own is while it's dragged with the
    /// pointer at `pos` (it follows the pointer). None for one that isn't.
    fn floating_rect(&self, pos: Pos2, d: PanelDrag) -> Option<Rect> {
        let own = self.dock.lead_of(d.id);
        let alone = self.dock.place_of(d.id) == Place::Float
            && (d.whole || self.dock.members(own).len() == 1);
        if !alone {
            return None;
        }
        let (_, _, r) = self
            .dock_ui
            .drawn
            .iter()
            .find(|(pl, p, _)| *pl == Place::Float && self.dock.lead_of(*p) == own)?;
        Some(Rect::from_min_size(pos - d.grab, r.size()))
    }

    /// Start dragging a panel by its header.
    fn begin_panel_drag(&mut self, id: PanelId, header: Rect, pointer: Pos2, whole: bool) {
        self.dock_ui.drag = Some(PanelDrag {
            id,
            grab: pointer - header.min,
            whole,
        });
        self.dock_ui.flyout = None;
    }

    /// Feedback while a panel is dragged, and the drop. Call after the
    /// panels are drawn.
    pub fn panel_drag(&mut self, ctx: &egui::Context) {
        self.dock_ui.taught.clear();
        if self.teach.is_open() || self.teach.look.is_some() {
            self.dock_ui.taught.extend(self.dock_ui.drawn.iter().map(|x| (x.1, x.2)));
            self.dock_ui.taught_columns = self.dock_ui.columns;
        }
        // Each frame starts with a fresh record of where panels were drawn.
        let Some(d) = self.dock_ui.drag else {
            self.dock_ui.drawn.clear();
            self.dock_ui.columns = [None, None];
            return;
        };
        let (pos, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        let Some(pos) = pos else {
            self.dock_ui.drag = None;
            self.dock_ui.offered = [false; 2];
            return;
        };
        // An empty dock opens only at the window's edge, not wherever the
        // panel goes: a floating panel can be moved anywhere over the
        // canvas without the dock opening under it.
        // A floating panel's own edge counts too: over the tool strip, or
        // at the window's right side (the pointer is mid-header, far in).
        let window = ctx.content_rect();
        let panel = self.floating_rect(pos, d);
        for side in [Place::Left, Place::Right] {
            let tools = crate::chrome::bars(&ctx).tools;
            let at_edge = match side {
                Place::Left => {
                    pos.x < window.left() + tools + DOCK_EDGE
                        || panel.is_some_and(|r| r.left() < window.left() + tools)
                }
                _ => {
                    pos.x > window.right() - DOCK_EDGE
                        || panel.is_some_and(|r| r.right() > window.right())
                }
            };
            let inside = self.dock_ui.columns[side.side()].is_some_and(|r| {
                r.contains(pos) || panel.is_some_and(|f| f.intersects(r))
            });
            let k = side.side();
            self.dock_ui.offered[k] = at_edge || (self.dock_ui.offered[k] && inside);
        }
        let target = self.drop_target(pos, d);
        let pal = crate::theme::pal(ctx);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("panel-drag"),
        ));
        // Whether the dragged panel floats on its own already (it then just
        // follows the pointer).
        let floats_alone = self.dock.place_of(d.id) == Place::Float
            && (d.whole || self.dock.members(self.dock.lead_of(d.id)).len() == 1);
        match target {
            DropAt::Float => {
                if floats_alone {
                    let lead = self.dock.lead_of(d.id);
                    self.dock.float_at[lead.index()] = self
                        .floating_rect(pos, d)
                        .map_or(pos - d.grab, |r| r.left_bottom());
                } else {
                    let r = Rect::from_min_size(pos - d.grab, Vec2::new(self.window_w(d.id), 26.0));
                    painter.rect_filled(r, 6.0, pal.accent.gamma_multiply(0.25));
                    painter.rect_stroke(
                        r,
                        6.0,
                        Stroke::new(1.0, pal.accent),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        r.left_center() + Vec2::new(10.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        tr(d.id.title()),
                        egui::FontId::proportional(12.0),
                        pal.text,
                    );
                }
            }
            DropAt::Tab(lead) => {
                // The header it would join, outlined.
                if lead != self.dock.lead_of(d.id)
                    && let Some((_, _, r)) = self.dock_ui.drawn.iter().find(|x| x.1 == lead)
                {
                    let header =
                        Rect::from_min_size(r.min, Vec2::new(r.width(), r.height().min(26.0)));
                    painter.rect_filled(header, 4.0, pal.accent.gamma_multiply(0.2));
                    painter.rect_stroke(
                        header,
                        4.0,
                        Stroke::new(2.0, pal.accent),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            DropAt::Dock(side, before) => {
                let own = self.dock.lead_of(d.id);
                let col = self.dock_ui.columns[side.side()].unwrap_or(Rect::NOTHING);
                let y = match before {
                    Some(b) => self
                        .dock_ui
                        .drawn
                        .iter()
                        .find(|x| x.0 == side && x.1 == b)
                        .map(|x| x.2.top())
                        .unwrap_or(col.top()),
                    None => self
                        .dock_ui
                        .drawn
                        .iter()
                        .filter(|x| x.0 == side && x.1 != own)
                        .map(|x| x.2.bottom())
                        .fold(col.top() + 20.0, f32::max),
                };
                painter.line_segment(
                    [
                        Pos2::new(col.left() + 4.0, y),
                        Pos2::new(col.right() - 4.0, y),
                    ],
                    Stroke::new(3.0, pal.accent),
                );
            }
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        if !down {
            self.dock_ui.drag = None;
            self.dock_ui.offered = [false; 2];
            match target {
                DropAt::Tab(lead) => {
                    if lead != self.dock.lead_of(d.id) {
                        if !d.whole {
                            self.dock.separate(d.id);
                        }
                        self.dock.join_tab(d.id, lead);
                    }
                }
                DropAt::Float if floats_alone => {}
                DropAt::Float => {
                    if !d.whole {
                        self.dock.separate(d.id);
                    }
                    // (As tall as it was in the dock: its top where it's
                    // dropped.)
                    let h = self
                        .dock_ui
                        .drawn
                        .iter()
                        .find(|x| x.1 == d.id)
                        .map_or(HEADER_H, |x| x.2.height());
                    self.dock.float_at[d.id.index()] = pos - d.grab + Vec2::new(0.0, h);
                    self.dock.move_panel(d.id, Place::Float, None);
                }
                DropAt::Dock(side, before) => {
                    if !d.whole {
                        self.dock.separate(d.id);
                    }
                    self.dock.move_panel(d.id, side, before);
                }
            }
        }
        ctx.request_repaint();
        self.dock_ui.drawn.clear();
        self.dock_ui.columns = [None, None];
    }

    /// The Layers list as a tree: groups (open or closed) and their objects,
    /// what's on top first (as Illustrator's Layers, and VectorCraft's): the
    /// list reads as the stack does, so the last layer sewn is the first row
    /// and the background the last. Or, with the panel menu's List in Sewing Order,
    /// the other way up: what's sewn first is first. Layers aren't groups
    /// (see `svg::layer_ids`), and a group of one object is listed as the
    /// object.
    fn object_rows(&self) -> Vec<ObjRow> {
        if self.dock_ui.in_sequence {
            return self.sequence_rows();
        }
        let n = self.ed.doc.shapes.len();
        let mut members: std::collections::HashMap<&str, Vec<usize>> =
            std::collections::HashMap::new();
        for (i, s) in self.ed.doc.shapes.iter().enumerate() {
            for g in &s.groups {
                members.entry(g.as_str()).or_default().push(i);
            }
        }
        let mut rows = Vec::new();
        let mut stack: Vec<String> = Vec::new();
        // The row of each group on the stack (None: not shown).
        let mut open: Vec<Option<usize>> = Vec::new();
        // Whether each is open (its layers listed under it).
        let mut wide: Vec<bool> = Vec::new();
        let sewn = self.dock.layers_sewing_order;
        for i in (0..n).map(|k| if sewn { k } else { n - 1 - k }) {
            // A group of one (a shape and its outline are one) is shown as
            // just its object.
            let gs: Vec<&String> = self.ed.doc.shapes[i]
                .groups
                .iter()
                .filter(|g| !crate::layout::one_thing(&self.ed.doc.shapes, &members[g.as_str()]))
                .collect();
            let mut k = 0;
            while k < stack.len() && k < gs.len() && stack[k] == *gs[k] {
                k += 1;
            }
            stack.truncate(k);
            open.truncate(k);
            wide.truncate(k);
            for g in &gs[k..] {
                // (Open or shut row by row: a group listed in runs has
                // each of them as it was left.)
                let is_open = self.run_open(g, i);
                if wide.iter().all(|&w| w) {
                    open.push(Some(rows.len()));
                    rows.push(ObjRow::Group {
                        id: (*g).clone(),
                        depth: stack.len(),
                        members: members[g.as_str()].clone(),
                        part: Vec::new(),
                        open: is_open,
                        within: stack.last().cloned(),
                        block: None,
                    });
                } else {
                    open.push(None);
                }
                stack.push((*g).clone());
                wide.push(is_open);
            }
            // (Under each group row it's within, shown or not.)
            for &row in open.iter().flatten() {
                if let ObjRow::Group { part, .. } = &mut rows[row] {
                    part.push(i);
                }
            }
            if wide.iter().all(|&w| w) {
                rows.push(ObjRow::Item {
                    i,
                    depth: stack.len(),
                    within: stack.last().cloned(),
                    drop: None,
                });
                self.push_letters(&mut rows, i, stack.len() + 1);
            }
        }
        rows
    }

    /// The letters of text `i`, if its row is open, as rows under it.
    fn push_letters(&self, rows: &mut Vec<ObjRow>, i: usize, depth: usize) {
        let Some(uid) = self.ed.doc.shapes.get(i).map(|s| s.uid) else {
            return;
        };
        if !self.dock_ui.open_texts.contains(&uid) {
            return;
        }
        if let Some((_, visits)) = self.dock_ui.letters.get(&uid) {
            rows.extend(visits.iter().map(|v| ObjRow::Letter { i, depth, visit: v.clone() }));
        }
    }

    /// The letters of each open text in the order they're sewn, with how
    /// the thread leaves each: worked out once for each plan (it reads
    /// every stitch of the text), for the texts that are open.
    fn refresh_letters(&mut self) {
        // (For a screenshot: every text's letters listed.)
        if std::mem::take(&mut self.dock_ui.peek_letters) {
            for i in 0..self.ed.doc.shapes.len() {
                if self.ed.doc.is_lettering(i) {
                    self.dock_ui.open_texts.insert(self.ed.doc.shapes[i].uid);
                }
            }
        }
        let open: Vec<usize> = self.dock_ui.open_texts.iter().copied().collect();
        if open.is_empty() {
            self.dock_ui.letters.clear();
            return;
        }
        self.dock_ui.letters.retain(|uid, _| open.contains(uid));
        if !self.ed.sequence_planned() {
            return;
        }
        for uid in open {
            if self.dock_ui.letters.get(&uid).is_some_and(|l| l.0 == self.ed.replans) {
                continue;
            }
            let Some(i) = self.ed.doc.shapes.iter().position(|s| s.uid == uid) else {
                self.dock_ui.open_texts.remove(&uid);
                continue;
            };
            let visits = self.letter_visits(i);
            self.dock_ui.letters.insert(uid, (self.ed.replans, std::rc::Rc::new(visits)));
        }
    }

    /// Text `i`'s sewing, letter by letter: each stretch of its stitches
    /// that's in one glyph, in the order sewn, and whether the thread is
    /// cut, sewn on or carried from it to the next. (A stitch or two in
    /// another letter's space on the way past isn't a stretch.)
    pub(crate) fn letter_visits(&self, i: usize) -> Vec<LetterVisit> {
        let marks = self.ed.doc.letter_places(i, &[]);
        if marks.is_empty() {
            return Vec::new();
        }
        let text: Vec<char> = self.ed.doc.lettering(i).map(|s| s.text.chars().collect()).unwrap_or_default();
        let boxes = self.ed.doc.glyph_boxes(i);
        let label = |g: usize| -> String {
            boxes
                .get(g)
                .and_then(|b| text.get(b.chars.clone()))
                .map(|c| c.iter().collect::<String>())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("{}", g + 1))
        };
        let d = &self.ed.design;
        let mut out: Vec<LetterVisit> = Vec::new();
        // The glyph being sewn, and how many stitches of it so far.
        let mut cur: Option<(usize, usize)> = None;
        let close = |cur: &mut Option<(usize, usize)>, after: LetterAfter, out: &mut Vec<LetterVisit>| {
            if let Some((g, _)) = cur.take() {
                match out.last_mut() {
                    // (Back in the letter it was in: the same stretch.)
                    Some(last) if last.glyph == g && last.after == LetterAfter::Sewn => last.after = after,
                    _ => out.push(LetterVisit { glyph: g, label: label(g), after }),
                }
            }
        };
        for (b, runs) in d.stitch_shapes.iter().enumerate() {
            for (r, spans) in runs.iter().enumerate() {
                let Some(run) = d.blocks.get(b).and_then(|blk| blk.runs.get(r)) else {
                    continue;
                };
                // (Begun without the text's stitches before it in this
                // block: the run's own cut, or its jump.)
                if cur.is_some() && spans.first().is_some_and(|s| s.1 == i) {
                    let how = if r == 0 || run.trim_before {
                        LetterAfter::Cut
                    } else {
                        LetterAfter::Jump
                    };
                    close(&mut cur, how, &mut out);
                }
                for (k, &(from, shape)) in spans.iter().enumerate() {
                    if shape != i {
                        continue;
                    }
                    let to = spans.get(k + 1).map_or(run.pts.len(), |s| s.0).min(run.pts.len());
                    for &q in run.pts.get(from..to).unwrap_or(&[]) {
                        let Some(g) = zigzag::design::letter_at(&marks, q) else {
                            continue;
                        };
                        match &mut cur {
                            Some((at, n)) if *at == g => *n += 1,
                            // (Passing through: not a stretch of its own.)
                            Some((at, n)) if *n < 3 => (*at, *n) = (g, 1),
                            Some(_) => {
                                close(&mut cur, LetterAfter::Sewn, &mut out);
                                cur = Some((g, 1));
                            }
                            None => cur = Some((g, 1)),
                        }
                    }
                }
            }
        }
        close(&mut cur, LetterAfter::End, &mut out);
        out
    }

    /// The Layers list lists what's sewn first at the top: the Sequence
    /// view, or the panel menu's List in Sewing Order.
    pub(crate) fn layers_sewn(&self) -> bool {
        self.dock_ui.in_sequence || self.dock.layers_sewing_order
    }

    /// The Sequence view's rows: a bar for each color block, and under it
    /// (while it's open) the objects it sews. (From the blocks worked out
    /// for this frame: see [`Self::objects_body`].)
    fn sequence_rows(&self) -> Vec<ObjRow> {
        let n = self.ed.doc.shapes.len();
        let runs = &self.dock_ui.seq_runs;
        let mut rows = Vec::new();
        // An appliqué's steps in one thread are under one bar, numbered as a
        // whole appliqué's is (1–4), rather than the same thread again for
        // each step: the stops between them are marked on their rows.
        let steps = |r: &SeqRun| {
            r.at.is_some() && r.members.iter().all(|&i| self.ed.doc.shapes[i].params.step.is_some())
        };
        let mut bars: Vec<SeqRun> = Vec::with_capacity(runs.len());
        for run in runs {
            match bars.last_mut() {
                Some(b) if run.stop && b.color == run.color && steps(b) && steps(run) => {
                    b.at = b.at.zip(run.at).map(|((a, _), (_, z))| (a, z));
                    b.members.extend(&run.members);
                }
                _ => bars.push(run.clone()),
            }
        }
        for (k, run) in bars.iter().enumerate() {
            let members = &run.members;
            let id = self.ed.doc.shapes[members[0]].uid.to_string();
            let open = !self.dock_ui.closed_blocks.contains(&id);
            // What's listed after the block: the next one's first object.
            let after = bars.get(k + 1).map_or(n, |r| r.members[0]);
            rows.push(ObjRow::Group {
                id,
                depth: 0,
                members: members.clone(),
                part: members.clone(),
                open,
                within: None,
                block: Some(Bar {
                    at: run.at,
                    color: run.color.or(run.hid),
                    stop: run.stop,
                    hid: run.hid.is_some(),
                    first: members[0],
                    after,
                }),
            });
            if open {
                for (j, &i) in members.iter().enumerate() {
                    let below = members.get(j + 1).copied().unwrap_or(after);
                    rows.push(ObjRow::Item {
                        i,
                        depth: 1,
                        within: None,
                        drop: Some((i, below)),
                    });
                    self.push_letters(&mut rows, i, 2);
                }
            }
        }
        rows
    }

    /// A bar's name: the machine's number for its block and its thread
    /// (for an object that sews several, the numbers and the threads).
    /// `short`: without the threads' own numbers.
    fn bar_name(&self, bar: &Bar, short: bool) -> String {
        let thread = |c: [u8; 3]| match self.ed.doc.file_thread(c) {
            Some(t) if short && !t.name.is_empty() => t.name.clone(),
            Some(_) => self.thread_title(c),
            None => {
                let (_, name, number) = crate::threads::named(self.brand, c);
                crate::threads::label(name, number.filter(|_| !short))
            }
        };
        let (Some((a, b)), Some(c)) = (bar.at, bar.color) else {
            // (A hidden block is its thread's still.)
            return match bar.color.filter(|_| bar.hid) {
                Some(c) => thread(c),
                None => tr("Not sewn").to_string(),
            };
        };
        if b > a
            && let Some(blocks) = self.ed.design.blocks.get(a - 1..b)
        {
            let mut names: Vec<String> = blocks.iter().map(|k| thread(k.color)).collect();
            names.dedup();
            return format!("{a}–{b}  {}", names.join(" + "));
        }
        let name = thread(c);
        if bar.stop {
            format!("{a}  {}", tr!("{thread} · stop", thread = name))
        } else {
            format!("{a}  {name}")
        }
    }

    /// Sew the selected objects one after another in the order they were
    /// selected (Wilcom's Sequence by Selects), where the first of them
    /// to be sewn is now.
    pub(crate) fn sequence_by_selection(&mut self) {
        let sel = self.sel_indices();
        if sel.len() < 2 {
            return;
        }
        let blocks = self.sequence_blocks();
        let listed: Vec<usize> = blocks.iter().flat_map(|(_, v)| v.iter().copied()).collect();
        let mut now: Vec<usize> = Vec::with_capacity(listed.len());
        let mut placed = false;
        for &i in &listed {
            if !sel.contains(&i) {
                now.push(i);
            } else if !std::mem::replace(&mut placed, true) {
                now.extend(&sel);
            }
        }
        if !self.sequence_apply(&blocks, now, &sel) {
            self.ws.status = tr("Already sewn in the order selected.").to_string();
        }
    }

    /// The Sequence view's color blocks all closed over their objects (the
    /// colors alone, as Hatch's color list), or all open.
    pub(crate) fn sequence_fold(&mut self, close: bool) {
        self.dock_ui.closed_blocks.clear();
        if close {
            for (_, v) in self.sequence_blocks() {
                let id = self.ed.doc.shapes[v[0]].uid.to_string();
                self.dock_ui.closed_blocks.insert(id);
            }
        }
    }

    /// Show All and Hide All, in the Layers and Sequence menus: every
    /// object and image in the design at once.
    fn visibility_menu_items(&mut self, ui: &mut egui::Ui) {
        let any_hidden = self.ed.doc.shapes.iter().any(|s| s.params.hidden())
            || self.image_placements().iter().any(|i| i.hidden);
        let any_shown = self.ed.doc.shapes.iter().any(|s| !s.params.hidden())
            || self.image_placements().iter().any(|i| !i.hidden);
        let mut hide = None;
        if ui.add_enabled(any_hidden, egui::Button::new(tr("Show All"))).clicked() {
            hide = Some(false);
        }
        if ui.add_enabled(any_shown, egui::Button::new(tr("Hide All"))).clicked() {
            hide = Some(true);
        }
        if let Some(on) = hide {
            self.flag_all(Flag::Hide, on);
            ui.close();
        }
    }

    /// The Sequence panel's commands (its menu, and under a row's).
    fn sequence_menu_items(&mut self, ui: &mut egui::Ui) {
        let n = self.sel_indices().len();
        let fixed = self.ed.doc.settings.hat_order;
        let mut act = None;
        ui.add_enabled_ui(n > 0 && !fixed, |ui| {
            if ui
                .button(tr("Back 1 Color"))
                .on_hover_text(tr("Sew the selection one color block earlier"))
                .clicked()
            {
                act = Some(0);
            }
            if ui
                .button(tr("Forward 1 Color"))
                .on_hover_text(tr("Sew the selection one color block later"))
                .clicked()
            {
                act = Some(1);
            }
        });
        ui.add_enabled_ui(n > 1 && !fixed, |ui| {
            if ui
                .button(tr("Sequence by Selection"))
                .on_hover_text(tr(
                    "Sew the selected layers one after another, in the order you selected them",
                ))
                .clicked()
            {
                act = Some(2);
            }
        });
        match act {
            Some(0) => self.sequence_step_color(-1),
            Some(1) => self.sequence_step_color(1),
            Some(2) => self.sequence_by_selection(),
            _ => return,
        }
        ui.close();
    }

    /// The selected layer one place earlier or later in the Sequence view.
    fn sequence_step(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        let Some(i) = self.sel_index() else { return };
        let n = self.ed.doc.shapes.len();
        let listed: Vec<usize> = self
            .sequence_blocks()
            .iter()
            .flat_map(|(_, v)| v.iter().copied())
            .collect();
        let Some(k) = listed.iter().position(|&x| x == i) else {
            return;
        };
        // Earlier: before the one before it. Later: before the one two on.
        let before = if delta < 0 {
            match k.checked_sub(1) {
                Some(j) => listed[j],
                None => return,
            }
        } else if k + 1 >= listed.len() {
            return;
        } else {
            listed.get(k + 2).copied().unwrap_or(n)
        };
        self.sequence_move(&[i], before);
    }

    /// Back to the shortest way round: nothing is kept where it was put.
    pub(crate) fn sequence_reset(&mut self) {
        if !self.ed.doc.shapes.iter().any(|s| s.params.keep.is_some()) {
            return;
        }
        let _ = self.structural(|d| {
            for s in &mut d.shapes {
                s.params.keep = None;
            }
            Ok(())
        });
        self.ws.status =
            tr("Layers of one thread are sewn the shortest way round again.").to_string();
    }

    /// The Layers panel's list, or (`sequence`) the Sequence panel's.
    fn objects_body(&mut self, ui: &mut egui::Ui, sequence: bool) {
        self.dock_ui.in_sequence = sequence;
        if sequence {
            // The color blocks, once for the frame (its rows and what's
            // counted under them), and the order they list the objects
            // in, for while a plan is behind.
            let runs = self.sequence_runs();
            if self.ed.sequence_planned() {
                self.ws.sequence_listed = runs
                    .iter()
                    .flat_map(|r| &r.members)
                    .map(|&i| self.ed.doc.shapes[i].uid)
                    .collect();
            }
            self.dock_ui.seq_runs = runs;
        }
        self.objects_list(ui);
        self.dock_ui.in_sequence = false;
    }

    fn objects_list(&mut self, ui: &mut egui::Ui) {
        let p = pal_ui(ui);
        let body_top = ui.cursor().top();
        // The stack as drawn, or (the Sequence panel) the sequence as
        // sewn. Cap order sews in an order of its own: nothing to drag to.
        let sequence = self.dock_ui.in_sequence;
        let fixed = sequence && self.ed.doc.settings.hat_order;
        self.refresh_letters();
        self.dock_ui.layer_rows.retain(|r| r.1 != sequence);
        self.dock_ui.layer_rows_at[usize::from(sequence)] = ui.ctx().cumulative_frame_nr();
        let rows = self.object_rows();
        // A row the teacher is looking for (see `DockUi::layers_reveal`):
        // where it is among the rows, for the list to be scrolled to; or,
        // under a row that's closed, that row opened (the list is as it
        // was this frame, and has the row the next).
        let mut reveal_row: Option<usize> = None;
        // For Rename, find the field on the group's own row, even when
        // that row is closed. Its member identifies which run to reveal.
        let rename = self.renaming.as_ref().filter(|(_, _, fresh)| !sequence && *fresh);
        let reveal = match rename {
            Some((RenameOf::Object(uid), ..)) => Some((*uid, None)),
            Some((RenameOf::Group(id, uid), ..)) => Some((*uid, Some(id))),
            None => self.dock_ui.layers_reveal.and_then(|(uid, of_sequence, since)| {
                if ui.input(|i| i.time) - since >= 1.5 {
                    self.dock_ui.layers_reveal = None;
                    return None;
                }
                (sequence == of_sequence).then_some((uid, None))
            }),
        };
        if let Some((uid, group)) = reveal {
            let at = self.ed.doc.shapes.iter().position(|s| s.uid == uid);
            let row = at.and_then(|at| {
                rows.iter().position(|r| match r {
                    ObjRow::Item { i, .. } => group.is_none() && *i == at,
                    ObjRow::Group { id, part, .. } => group == Some(id) && part.contains(&at),
                    _ => false,
                })
            });
            let shut = at.filter(|_| row.is_none()).and_then(|at| {
                rows.iter().find_map(|r| match r {
                    ObjRow::Group { id, part, open: false, block, .. } if part.contains(&at) => {
                        Some((id.clone(), block.is_some(), at))
                    }
                    _ => None,
                })
            });
            match shut {
                Some((id, true, _)) => {
                    self.dock_ui.closed_blocks.remove(&id);
                    ui.ctx().request_repaint();
                }
                Some((id, false, at)) => {
                    self.toggle_run(&id, at);
                    ui.ctx().request_repaint();
                }
                None => {
                    reveal_row = row;
                    if rename.is_none() {
                        self.dock_ui.layers_reveal = None;
                    }
                }
            }
        }
        let images_rc = if sequence {
            std::sync::Arc::from([])
        } else {
            self.image_placements()
        };
        let row_count = rows.len() + images_rc.len();
        // (Most designs have no route drawn by hand: then no row has one
        // to look up, each frame, among all the objects.)
        let any_route = self.ed.doc.shapes.iter().any(|s| s.params.via.is_some());
        // A letter's row: what's said of the thread after it.
        let mut letter_cmd: Option<(usize, usize, Option<zigzag::params::Link>)> = None;
        // A stitch type picked from a row's bar, and for which objects.
        let mut kind_cmd: Option<(Vec<usize>, Kind)> = None;
        let mut open_text: Option<usize> = None;
        // The list fills its dock when it's alone there; sharing, it's as
        // tall as its rows, up to a third of the dock (then it scrolls).
        let list_h = match self.dock_ui.current {
            Some(Place::Float) | None => 320.0,
            Some(side) if self.dock_iconic(side) => 320.0,
            // (As tall as its edge was dragged to, less its buttons.)
            Some(_) if self.dock_ui.set_h.is_some() => {
                (self.dock_ui.set_h.unwrap_or(0.0)
                    - self.dock_ui.layers_overhead[usize::from(sequence)])
                .max(26.0)
            }
            Some(side) => {
                let h = self.dock_ui.column_h[side.side()];
                if self.panels_in(side).len() > 1 {
                    (row_count.max(3) as f32 * 26.0 + 8.0).clamp(110.0, (h * 0.36).max(110.0))
                } else {
                    (h - 20.0 - 26.0 - 64.0).max(120.0)
                }
            }
        };
        let cols = RowCols::of(theme::compact(ui.ctx()) || theme::narrow(ui));
        let sel = self.sel_index();
        let mut all_sel: std::collections::HashSet<usize> = self.sel_indices().into_iter().collect();
        let selected_images: std::collections::HashSet<String> = if images_rc.is_empty() {
            std::collections::HashSet::new()
        } else {
            self.selected_images().into_iter().collect()
        };
        // Objects with a warning, found once rather than per row.
        let warned: std::collections::HashSet<usize> = self
            .ed.issues
            .iter()
            .filter(|x| x.level >= Level::Warning)
            .filter_map(|x| x.shape)
            .collect();
        let toggle = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let mut clicked = None;
        let mut group_click: Option<Vec<usize>> = None;
        // A name being typed for an object that's no longer there (another
        // document, an undo) is dropped.
        if self.renaming.as_ref().is_some_and(|r| {
            let shapes = &self.ed.doc.shapes;
            match &r.0 {
                RenameOf::Object(uid) => !shapes.iter().any(|s| s.uid == *uid),
                RenameOf::Group(g, uid) => !shapes.iter().any(|s| s.uid == *uid && s.groups.contains(g)),
            }
        }) {
            self.renaming = None;
        }
        // The name typed, when it's done with: what it's for and the name,
        // or `None` for the name left as it was.
        let mut renamed: Option<Option<(RenameOf, String)>> = None;
        // Only the rows in view are laid out and painted (a traced design
        // has hundreds; each row is text, an icon and a hover check).
        const ROW: f32 = 26.0;
        // The rows' pictures: checked again when the document or its plan
        // changes, left alone during a drag.
        let thumb_stamp = crate::thumbs::Stamp {
            rev: self.ed.doc.rev(),
            plans: self.ed.replans,
        };
        let thumb_hold = self.ed.editing;
        // An eye or a lock clicked: whose, which, and with Option held
        // (then it's everything else's).
        let mut flag_click: Option<(Vec<usize>, Flag, bool)> = None;
        let others = ui.input(|i| i.modifiers.alt);
        // Layers dragged to another place in the sewing order: where the
        // pointer is while some are (the rows under it say where they'd
        // go: before which layer, and the line that shows it, its height
        // and its left end); and a drag begun this frame.
        let over = self
            .dock_ui
            .layer_drag
            .as_ref()
            .and_then(|_| ui.input(|i| i.pointer.interact_pos()));
        let mut drop: Option<LayerDrop> = None;
        // (The layers, what they're called, and the group whose row it is
        // when it's a group's.)
        let mut drag_start: Option<(Vec<usize>, String, Option<String>)> = None;
        let mut image_drop: Option<(String, bool)> = None;
        // What was chosen from a row's bar or menu: whose, and which.
        let mut command: Option<Vec<(usize, RowCommand)>> = None;
        let mut peek = true;
        // Where ZigZag cuts the thread of its own accord, for the rows'
        // dim marks (Show Commands).
        let cuts = self.planned_after();
        // A connection lit on the canvas (under the pointer, or in hand):
        // the objects at both its ends are marked here too (or the closed
        // groups they're in), with a Run after the one it comes from.
        let lit = self.ws.route_ends;
        let lit_from = lit.and_then(|l| l.0);
        let at_end = |uid: usize| lit.is_some_and(|(from, to)| to == uid || from == Some(uid));
        let route_green = {
            let [r, g, b] = crate::tools::ROUTE_RGB;
            Color32::from_rgb(r, g, b)
        };
        // The widest count there is to show: the column the commands
        // stand beside.
        let count_w = {
            let most = self.ed.design.per_shape.iter().copied().max().unwrap_or(0);
            let wide: String = fmt_int(most)
                .chars()
                .map(|c| if c.is_ascii_digit() { '8' } else { c })
                .collect();
            let w = |s: String| {
                ui.painter()
                    .layout_no_wrap(s, egui::FontId::proportional(11.0), Color32::WHITE)
                    .size()
                    .x
            };
            w(wide)
        };
        // A color block's swatch clicked: its objects, and where the
        // thread picker opens.
        let mut swatch_click: Option<(Vec<usize>, Pos2)> = None;
        // Which way up the list is: a row up is a layer later, unless it's
        // in sewing order (then it's a layer earlier).
        let sewn = self.layers_sewn();
        // (A height that was set is the list's height wherever the panel is
        // in its dock: without the least height too, a list low in a dock
        // is cut to what's left of the dock below it.)
        let held = self.dock_ui.set_h.is_some();
        let list_top = ui.cursor().top();
        self.dock_ui.layers_rows_h[usize::from(sequence)] = row_count as f32 * ROW;
        egui::ScrollArea::vertical()
            .id_salt(("objects", sequence))
            .max_height(list_h)
            .min_scrolled_height(if held { list_h } else { 64.0 })
            .auto_shrink([false, false])
            .show_rows(ui, ROW, row_count, |ui, range| {
                // The last layer's row laid out, for a drop below them all.
                let mut last_row: Option<(Rect, f32, Option<String>)> = None;
                let list = ui.clip_rect();
                // (The rows laid out are the ones in view: the first of
                // them is at the top of this `ui`.)
                if let Some(row) = reveal_row {
                    let step = ROW + ui.spacing().item_spacing.y;
                    let top = ui.max_rect().top() + (row as f32 - range.start as f32) * step;
                    ui.scroll_to_rect(
                        Rect::from_min_size(Pos2::new(ui.max_rect().left(), top), Vec2::new(1.0, ROW)),
                        Some(egui::Align::Center),
                    );
                }
                let shown_to_the_end = range.end == row_count;
                if row_count == 0 {
                    ui.add_space(8.0);
                    caption(
                        ui,
                        tr("No layers yet. Open or drop an SVG, add text, or draw with the pen."),
                    );
                }
                // The rows were listed from the document as it was. A row's
                // menu can change it there and then (Delete, Remove Outline):
                // the rows after it are of layers that may be gone, so
                // they wait for the next frame's list.
                let listed = (self.ed.doc.rev(), self.ed.doc.shapes.len(), self.ed.redo_cleared);
                for row_index in range {
                    if (self.ed.doc.rev(), self.ed.doc.shapes.len(), self.ed.redo_cleared) != listed {
                        ui.ctx().request_repaint();
                        break;
                    }
                    if row_index >= rows.len() {
                        let image = &images_rc[images_rc.len() - 1 - (row_index - rows.len())];
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), ROW),
                            Sense::click_and_drag(),
                        );
                        let selected = selected_images.contains(&image.id);
                        let painter = ui.painter();
                        let body = cols.body(rect);
                        let gutter = cols.flag(rect, resp.interact_pointer_pos());
                        let thumb = Rect::from_center_size(
                            Pos2::new(rect.left() + cols.gutter + cols.picture, rect.center().y),
                            Vec2::splat(THUMB),
                        );
                        let badge = cols.badge(
                            thumb,
                            resp.interact_pointer_pos(),
                            image.hidden,
                            image.locked,
                        );
                        if !cols.compact {
                            eye_and_lock(
                                painter,
                                rect,
                                resp.hover_pos(),
                                image.hidden,
                                image.locked,
                                &p,
                            );
                        }
                        if selected || resp.hovered() {
                            painter.rect_filled(
                                body,
                                5.0,
                                if selected { p.accent } else { p.hover },
                            );
                        }
                        let fg = if selected { p.on_accent() } else { p.text };
                        let fg2 = if selected {
                            fg.gamma_multiply_u8(200)
                        } else {
                            p.secondary
                        };
                        let label = image.label.as_deref().unwrap_or_else(|| tr("Image"));
                        // (On white, as the layers' pictures are.)
                        self.paint_image_thumb(painter, thumb, image, Color32::WHITE);
                        if let Some(kind) = cols.kind {
                            let at = Pos2::new(rect.left() + cols.gutter + kind, rect.center().y);
                            crate::widgets::draw_reference_icon(painter, at, fg2);
                        }
                        let mut right = rect.right() - 8.;
                        // Its menu, as a layer's.
                        let more = cols
                            .compact
                            .then(|| {
                                let id = ui.make_persistent_id(("image-menu", &image.id));
                                row_menu_button(ui, rect, id, fg)
                            })
                            .flatten();
                        // (In a compact row what's hidden or locked says so
                        // over its picture, as a layer's does.)
                        if cols.compact {
                            paint_flags(
                                painter,
                                thumb,
                                image.hidden,
                                image.locked,
                                resp.hover_pos(),
                            );
                            right -= compact_end(0.0, more.is_some());
                        } else if !image.hidden {
                            // Where a layer's count is, how strongly it's
                            // drawn: a click sets it, locked or not.
                            let galley = painter.layout_no_wrap(
                                format!("{}%", self.image_percent(image)),
                                egui::FontId::proportional(11.),
                                fg2,
                            );
                            let size = galley.size();
                            let at = Rect::from_min_max(
                                Pos2::new(right - size.x - 4., rect.top() + 3.),
                                Pos2::new(right + 4., rect.bottom() - 3.),
                            );
                            let id = ui.make_persistent_id(("image-opacity", &image.id));
                            let chip = ui
                                .interact(at, id, Sense::click())
                                .on_hover_text(tr("Opacity"));
                            chip.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    tr("Image opacity"),
                                )
                            });
                            if chip.hovered() {
                                painter.rect_filled(at, 5., fg.gamma_multiply(0.16));
                            }
                            painter.galley(
                                Pos2::new(right - size.x, rect.center().y - size.y / 2.),
                                galley,
                                fg2,
                            );
                            right -= size.x + 6.;
                            egui::Popup::menu(&chip)
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                .show(|ui| {
                                    let ids = [image.id.clone()];
                                    self.image_strength_slider(ui, image, &ids);
                                });
                        } else {
                            let galley = painter.layout_no_wrap(
                                tr("hidden").into(),
                                egui::FontId::proportional(11.),
                                fg2,
                            );
                            right -= galley.size().x;
                            painter.galley(
                                Pos2::new(right, rect.center().y - galley.size().y / 2.),
                                galley,
                                fg2,
                            );
                            right -= 6.;
                        }
                        row_name(
                            painter,
                            Rect::from_min_max(
                                Pos2::new(rect.left() + cols.gutter + cols.name, rect.top()),
                                Pos2::new(right, rect.bottom()),
                            ),
                            label,
                            if image.hidden { fg2 } else { fg },
                        );
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, label)
                        });
                        if resp.drag_started_by(egui::PointerButton::Primary)
                            && gutter.is_none()
                            && !image.locked
                            && !image.hidden
                        {
                            self.dock_ui.image_drag = Some(image.id.clone());
                            if !selected {
                                self.select_image(image.id.clone(), false);
                            }
                        }
                        if let Some(moving) = self.dock_ui.image_drag.as_ref()
                            && moving != &image.id
                            && images_rc
                                .iter()
                                .any(|i| &i.id == moving && i.parent_start == image.parent_start)
                            && let Some(q) = ui
                                .input(|i| i.pointer.interact_pos())
                                .filter(|q| rect.contains(*q))
                        {
                            let above = q.y < rect.center().y;
                            image_drop = Some((image.id.clone(), above));
                            let y = if above { rect.top() } else { rect.bottom() };
                            painter.line_segment(
                                [Pos2::new(body.left(), y), Pos2::new(list.right() - 4., y)],
                                Stroke::new(2., p.accent),
                            );
                        }
                        if resp.clicked() {
                            match gutter.or(badge) {
                                Some(flag) => {
                                    let lock = flag == Flag::Lock;
                                    let on = if lock { !image.locked } else { !image.hidden };
                                    self.flag_images(&[image.id.clone()], lock, on);
                                }
                                None if !image.locked && !image.hidden => {
                                    self.select_image(image.id.clone(), toggle)
                                }
                                None => {}
                            }
                        } else if !selected
                            && gutter.is_none()
                            && !image.locked
                            && !image.hidden
                            && (resp.secondary_clicked()
                                || more.as_ref().is_some_and(|m| m.clicked()))
                        {
                            self.select_image(image.id.clone(), false);
                        }
                        // (Open while its slider's dragged: its rows close
                        // it themselves.)
                        let stay = egui::PopupCloseBehavior::CloseOnClickOutside;
                        if let Some(more) = &more {
                            egui::Popup::menu(more)
                                .close_behavior(stay)
                                .show(|ui| scrolled(ui, |ui| self.image_menu_items(ui, image)));
                        }
                        egui::Popup::context_menu(&resp)
                            .close_behavior(stay)
                            .show(|ui| scrolled(ui, |ui| self.image_menu_items(ui, image)));
                        continue;
                    }
                    let row = &rows[row_index];
                    let drop_at: Option<(usize, usize)>;
                    let (i, depth, within) = match row {
                        ObjRow::Group {
                            id,
                            depth,
                            members: whole,
                            part,
                            open: is_open,
                            within,
                            block,
                        } => {
                            // The row is of the layers under it, and so is
                            // everything done with it (selected, hidden,
                            // locked, dragged): a group listed in runs is,
                            // here, a group for each, since that's what the
                            // list shows. (`whole`: all of it, for the tip.)
                            let members = part;
                            // A color block is called by its number and its
                            // thread; a group by its name.
                            let name = match block {
                                Some(bar) => self.bar_name(bar, false),
                                None => self.group_label(id),
                            };
                            // (A thread without its number, for the room.)
                            let shown_name = match block {
                                Some(bar) if cols.compact => self.bar_name(bar, true),
                                _ => name.clone(),
                            };
                            let indent = *depth as f32 * cols.nest + cols.gutter;
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), ROW),
                                Sense::click_and_drag(),
                            );
                            let body = cols.body(rect);
                            let gutter = cols.flag(rect, resp.interact_pointer_pos());
                            // Dragged: the group's layers go (with the rest
                            // of the selection, when they're all in it).
                            if resp.drag_started_by(egui::PointerButton::Primary)
                                && gutter.is_none()
                            {
                                let mut moving = members.clone();
                                if members.iter().all(|m| all_sel.contains(m)) {
                                    moving.extend(all_sel.iter().filter(|m| !members.contains(m)));
                                }
                                drag_start = Some((
                                    moving,
                                    name.clone(),
                                    block.is_none().then(|| id.clone()),
                                ));
                            }
                            // Dragged over: above the group, or below it
                            // (at the top of it, while it's open).
                            if let Some(q) = over.filter(|q| rect.contains(*q)) {
                                let open = *is_open;
                                let (first, last) = (
                                    members.iter().copied().min().unwrap_or(0),
                                    members.iter().copied().max().unwrap_or(0),
                                );
                                let (above, below) = if sewn {
                                    (first, last + 1)
                                } else {
                                    (last + 1, first)
                                };
                                // Above it or below it, beside it in the
                                // group it's in; or into it: at the top of
                                // it while it's open, and shut, on the
                                // middle of its row (which lights up).
                                let line = |before, y, x, group: &Option<String>| LayerDrop {
                                    before,
                                    y,
                                    x,
                                    group: group.clone(),
                                    onto: None,
                                };
                                let third = rect.height() / 3.0;
                                let inside = Some(id.clone());
                                drop = Some(if let Some(Bar { first, after, .. }) = block {
                                    // A color block: before it, at the top
                                    // of it (open), or after it.
                                    if q.y < rect.center().y {
                                        line(*first, rect.top(), rect.left() + indent, &None)
                                    } else if open {
                                        line(*first, rect.bottom(), rect.left() + indent + cols.nest, &None)
                                    } else {
                                        line(*after, rect.bottom(), rect.left() + indent, &None)
                                    }
                                } else if open && q.y >= rect.center().y {
                                    line(above, rect.bottom(), rect.left() + indent + cols.nest, &inside)
                                } else if open || q.y < rect.top() + third {
                                    line(above, rect.top(), rect.left() + indent, within)
                                } else if q.y > rect.bottom() - third {
                                    line(below, rect.bottom(), rect.left() + indent, within)
                                } else {
                                    LayerDrop {
                                        onto: Some(body),
                                        ..line(below, rect.center().y, rect.left() + indent, &inside)
                                    }
                                });
                            }
                            let (hidden, locked) = (
                                self.flagged(members, Flag::Hide),
                                self.flagged(members, Flag::Lock),
                            );
                            if !cols.compact {
                                eye_and_lock(ui.painter(), rect, resp.hover_pos(), hidden, locked, &p);
                            }
                            // Its picture (a block's, its thread), and
                            // whether a click is on the mark over it.
                            let picture = Rect::from_center_size(
                                Pos2::new(rect.left() + indent + cols.picture, rect.center().y),
                                Vec2::splat(if block.is_some() { 14.0 } else { THUMB }),
                            );
                            let badge =
                                cols.badge(picture, resp.interact_pointer_pos(), hidden, locked);
                            let marked = cols.compact && (hidden || locked);
                            let open = *is_open;
                            let label = name;
                            let all = members.iter().all(|m| all_sel.contains(m));
                            let some = members.iter().any(|m| all_sel.contains(m));
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::ListItem, true, all, &label)
                            });
                            let painter = ui.painter();
                            if all {
                                painter.rect_filled(body, 5.0, p.accent);
                            } else if resp.hovered() {
                                painter.rect_filled(body, 5.0, p.hover);
                            } else if some {
                                painter.rect_filled(body, 5.0, p.accent.gamma_multiply(0.18));
                            }
                            if !open && members.iter().any(|&m| at_end(self.ed.doc.shapes[m].uid)) {
                                paint_route_end(painter, body, route_green);
                            }
                            let fg = if all { p.on_accent() } else { p.text };
                            let fg2 = if all {
                                fg.gamma_multiply_u8(200)
                            } else {
                                p.secondary
                            };
                            let chev = Rect::from_center_size(
                                Pos2::new(rect.left() + indent + cols.arrow, rect.center().y),
                                Vec2::splat(9.0),
                            );
                            icons::paint(
                                painter,
                                chev,
                                if open {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                fg2,
                            );
                            // The objects under this row together (those
                            // shown): the group's, or this run of them.
                            let shown: Vec<&zigzag::svg::Shape> = part
                                .iter()
                                .map(|&m| &self.ed.doc.shapes[m])
                                .filter(|s| !s.params.hidden())
                                .collect();
                            if let Some(Bar { at, color, .. }) = block {
                                // The block's thread, as the Threads panel
                                // shows it. A click on it changes it.
                                let sw = Rect::from_center_size(
                                    Pos2::new(rect.left() + indent + cols.picture, rect.center().y),
                                    Vec2::splat(14.0),
                                );
                                if let Some(c) = color {
                                    painter.rect_filled(sw, 3.0, crate::canvas::color32(*c));
                                }
                                let swr = ui
                                    .interact(
                                        sw.expand(2.0),
                                        ui.make_persistent_id(("block-swatch", id)),
                                        // (Under a mark, a click is the
                                        // mark's: the row's to take.)
                                        if marked { Sense::hover() } else { Sense::click() },
                                    )
                                    .on_hover_text(match (marked, hidden) {
                                        (true, true) => tr("Show"),
                                        (true, false) => tr("Unlock"),
                                        _ => tr("Change this block's thread"),
                                    });
                                swr.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        !marked,
                                        tr!(
                                            "Thread of block {n}",
                                            n = at.map_or(String::new(), |(a, b)| {
                                                if a == b {
                                                    a.to_string()
                                                } else {
                                                    format!("{a}–{b}")
                                                }
                                            })
                                        ),
                                    )
                                });
                                ui.painter().rect_stroke(
                                    sw,
                                    3.0,
                                    Stroke::new(
                                        if swr.hovered() { 1.5 } else { 1.0 },
                                        if swr.hovered() {
                                            p.text
                                        } else {
                                            Color32::from_black_alpha(50)
                                        },
                                    ),
                                    egui::StrokeKind::Middle,
                                );
                                if swr.clicked() {
                                    // Just left of the dock, level with the row.
                                    let w = crate::threads::PICKER_W + 2.0 * theme::space::M;
                                    swatch_click = Some((
                                        members.clone(),
                                        Pos2::new(
                                            list.left() - theme::space::M - theme::space::S - w,
                                            rect.top() - theme::space::M,
                                        ),
                                    ));
                                }
                            } else {
                                self.dock_ui.thumbs.paint(
                                    painter,
                                    Rect::from_center_size(
                                        Pos2::new(rect.left() + indent + cols.picture, rect.center().y),
                                        Vec2::splat(THUMB),
                                    ),
                                    // (A row of its own for each run.)
                                    crate::thumbs::Key::Group(
                                        id.clone(),
                                        part.first().map_or(0, |&m| self.ed.doc.shapes[m].uid),
                                    ),
                                    &shown,
                                    thumb_stamp,
                                    thumb_hold,
                                );
                            }
                            let stitches: usize = part
                                .iter()
                                .map(|&m| self.ed.design.per_shape.get(m).copied().unwrap_or(0))
                                .sum();
                            let right = rect.right() - 8.0;
                            let more = cols
                                .compact
                                .then(|| {
                                    let id = ui.make_persistent_id(("row-menu", self.dock_ui.in_sequence, id, part.first()));
                                    row_menu_button(ui, rect, id, fg)
                                })
                                .flatten();
                            let painter = ui.painter();
                            let galley = painter.layout_no_wrap(
                                if cols.compact {
                                    // (No count: the Threads panel has it.)
                                    String::new()
                                } else {
                                    fmt_int(stitches)
                                },
                                egui::FontId::proportional(11.0),
                                fg2,
                            );
                            let mut cw = galley.size().x + 6.0;
                            if more.is_none() {
                                painter.galley(
                                    Pos2::new(right + 6.0 - cw, rect.center().y - galley.size().y / 2.0),
                                    galley,
                                    fg2,
                                );
                            }
                            if cols.compact {
                                cw = compact_end(0.0, more.is_some());
                                paint_flags(painter, picture, hidden, locked, resp.hover_pos());
                            }
                            let name_rect = Rect::from_min_max(
                                Pos2::new(rect.left() + indent + cols.group_name, rect.top()),
                                Pos2::new(right - cw, rect.bottom()),
                            );
                            // (Its name, or "Group" for one nobody named,
                            // as Illustrator has "<Group>". How many layers,
                            // and how many of them are under this row, is
                            // in its tooltip.)
                            let struck = block.is_some_and(|b| b.hid);
                            let quiet = struck || (cols.compact && hidden);
                            // (A group's row being renamed: the one over
                            // the object it was asked from.)
                            let editing = block.is_none()
                                && self.renaming.as_ref().is_some_and(|r| match &r.0 {
                                    RenameOf::Group(g, uid) => {
                                        g == id && members.iter().any(|&m| self.ed.doc.shapes[m].uid == *uid)
                                    }
                                    RenameOf::Object(_) => false,
                                });
                            if let Some((target, text, fresh)) = self.renaming.as_mut().filter(|_| editing) {
                                let field = Rect::from_min_max(
                                    Pos2::new(name_rect.left() - 4.0, rect.top() + 2.0),
                                    Pos2::new(name_rect.right(), rect.bottom() - 2.0),
                                );
                                if let Some(keep) = name_field(ui, field, text, fresh) {
                                    renamed = Some(keep.then(|| (target.clone(), text.clone())));
                                }
                            } else {
                                row_name_as(painter, name_rect, &shown_name, if quiet { fg2 } else { fg }, struck);
                            }
                            let on_chevron = resp
                                .interact_pointer_pos()
                                .is_some_and(|q| q.x < rect.left() + indent + cols.arrow + 8.0);
                            // A double-click on a group's name renames it, as
                            // an object's does; on the rest of its row it
                            // opens or closes it.
                            let on_name = resp
                                .interact_pointer_pos()
                                .is_some_and(|q| name_rect.contains(q));
                            if let Some(flag) = gutter {
                                if resp.clicked() {
                                    flag_click = Some((members.clone(), flag, others));
                                }
                            } else if let Some(flag) = badge.filter(|_| resp.clicked()) {
                                flag_click = Some((members.clone(), flag, false));
                            } else if resp.double_clicked()
                                && on_name
                                && block.is_none()
                                && !toggle
                                && !editing
                                && let Some(&m) = members.first()
                            {
                                self.renaming = Some((
                                    RenameOf::Group(id.clone(), self.ed.doc.shapes[m].uid),
                                    self.group_label(id),
                                    true,
                                ));
                            } else if (resp.clicked() && on_chevron) || resp.double_clicked() {
                                if block.is_some() {
                                    if !self.dock_ui.closed_blocks.remove(id) {
                                        self.dock_ui.closed_blocks.insert(id.clone());
                                    }
                                } else if let Some(&m) = members.first() {
                                    // (This row: not the group's other runs.)
                                    self.toggle_run(id, m);
                                }
                            } else if resp.clicked() {
                                let free: Vec<usize> =
                                    members.iter().copied().filter(|&m| self.free(m)).collect();
                                if !free.is_empty() {
                                    group_click = Some(free);
                                }
                            } else if !all
                                && (resp.secondary_clicked()
                                    || more.as_ref().is_some_and(|m| m.clicked()))
                            {
                                // (With all that can be selected, selected
                                // already, whatever else is stays so.)
                                let free: Vec<usize> =
                                    members.iter().copied().filter(|&m| self.free(m)).collect();
                                if !free.iter().all(|m| all_sel.contains(m)) {
                                    self.set_selection(&free);
                                    all_sel = free.into_iter().collect();
                                }
                            }
                            let menu = |ui: &mut egui::Ui, s: &mut Studio| {
                                // Locked or hidden children aren't selected, but
                                // Rename still belongs to the group we clicked.
                                let rename = members.iter().min().filter(|_| block.is_none()).map(|&m| {
                                    RenameOf::Group(id.clone(), s.ed.doc.shapes[m].uid)
                                });
                                if cols.compact {
                                    let of = menu_of(members, &all_sel);
                                    s.row_menu_items(ui, &of, rename, &[]);
                                } else {
                                    s.object_menu_items(ui, rename);
                                }
                                // (In a compact row's, they're left to the
                                // panel's menu.)
                                if block.is_some() && !cols.compact {
                                    ui.separator();
                                    s.sequence_menu_items(ui);
                                }
                            };
                            if let Some(more) = &more {
                                egui::Popup::menu(more).show(|ui| scrolled(ui, |ui| menu(ui, self)));
                            }
                            resp.on_hover_text(if block.is_some() {
                                trn!(
                                    "{label}: {n} layer, {stitches} stitches. Click to select what this thread sews here.",
                                    "{label}: {n} layers, {stitches} stitches. Click to select what this thread sews here.",
                                    n = members.len(),
                                    label = label,
                                    stitches = fmt_int(stitches)
                                )
                            } else if part.len() < whole.len() {
                                trn!(
                                    "{label}: {n} layer, {stitches} stitches. Click to select them. (In the file they're grouped with {more} more, listed apart: other layers are sewn between.)",
                                    "{label}: {n} layers, {stitches} stitches. Click to select them. (In the file they're grouped with {more} more, listed apart: other layers are sewn between.)",
                                    n = part.len(),
                                    label = label,
                                    stitches = fmt_int(stitches),
                                    more = whole.len() - part.len()
                                )
                            } else {
                                trn!(
                                    "{label}: {n} layer, {stitches} stitches. Click to select the group.",
                                    "{label}: {n} layers, {stitches} stitches. Click to select the group.",
                                    n = members.len(),
                                    label = label,
                                    stitches = fmt_int(stitches)
                                )
                            })
                            .context_menu(|ui| {
                                if cols.compact {
                                    scrolled(ui, |ui| menu(ui, self));
                                } else {
                                    menu(ui, self);
                                }
                            });
                            continue;
                        }
                        ObjRow::Item {
                            i,
                            depth,
                            within,
                            drop,
                        } => {
                            drop_at = *drop;
                            (*i, *depth, within)
                        }
                        ObjRow::Letter { i, depth, visit } => {
                            // Its name (the letter), and the place for what
                            // the thread does after it, in the column the
                            // objects' are in.
                            let (i, depth) = (*i, *depth);
                            let (rect, resp) = ui
                                .allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
                            let indent = depth as f32 * cols.nest + cols.gutter;
                            let painter = ui.painter();
                            if resp.hovered() {
                                painter.rect_filled(cols.body(rect), 5.0, p.hover);
                            }
                            let said = self.ed.doc.shapes.get(i).and_then(|s| {
                                s.params.letters.as_ref()?.iter().find(|l| l.0 == visit.glyph).map(|l| l.1)
                            });
                            let slot = Rect::from_center_size(
                                Pos2::new(rect.right() - 8.0 - count_w - 6.0 - 9.0, rect.center().y),
                                Vec2::new(18.0, ROW - 4.0),
                            );
                            row_name(
                                painter,
                                Rect::from_min_max(
                                    Pos2::new(rect.left() + indent + cols.letter, rect.top()),
                                    Pos2::new(slot.left() - 4.0, rect.bottom()),
                                ),
                                &visit.label,
                                p.secondary,
                            );
                            // (The last of the text sewn: what's after it
                            // is the text's own to say, on its row.)
                            if visit.after != LetterAfter::End {
                                use zigzag::params::Link;
                                let uid = self.ed.doc.shapes.get(i).map_or(0, |s| s.uid);
                                let place = ui
                                    .interact(
                                        slot,
                                        ui.scope_id().with(("letter", sequence, uid, visit.glyph, row_index)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(match (said, visit.after) {
                                        (Some(Link::Trim), _) => tr("The thread is cut after this letter"),
                                        (Some(Link::Jump), _) => tr("The thread jumps to the next letter, uncut"),
                                        (Some(Link::Run), _) => tr("The thread is sewn on to the next letter, uncut"),
                                        (None, LetterAfter::Cut) => tr("ZigZag cuts the thread after this letter"),
                                        (None, LetterAfter::Jump) => tr("The thread jumps to the next letter, uncut"),
                                        (None, _) => tr("ZigZag sews the thread on to the next letter"),
                                    });
                                place.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::Role::Button, true, tr("After this letter"))
                                });
                                if place.hovered() {
                                    painter.rect_filled(slot.shrink2(Vec2::new(0.0, 1.0)), 5.0, p.hover);
                                }
                                let quiet = if place.hovered() { p.text } else { p.secondary };
                                match (said, visit.after) {
                                    (Some(Link::Trim), _) => paint_mark(painter, slot, Mark::Trim, p.accent),
                                    (Some(Link::Jump), _) => paint_mark(painter, slot, Mark::Jump, p.accent),
                                    (Some(Link::Run), _) => paint_mark(painter, slot, Mark::Run, p.accent),
                                    (None, LetterAfter::Cut) => paint_mark(painter, slot, Mark::Trim, quiet),
                                    (None, LetterAfter::Jump) => paint_mark(painter, slot, Mark::Jump, quiet),
                                    (None, _) => paint_mark(painter, slot, Mark::Run, quiet),
                                }
                                egui::Popup::menu(&place)
                                    .align(egui::RectAlign::BOTTOM)
                                    .gap(2.0)
                                    .frame(
                                        egui::Frame::popup(ui.style())
                                            .corner_radius(9)
                                            .inner_margin(egui::Margin::same(4)),
                                    )
                                    .show(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for (how, mark, label) in [
                                                (Link::Trim, Mark::Trim, tr("Trim After")),
                                                (Link::Jump, Mark::Jump, tr("Jump to Next")),
                                                (Link::Run, Mark::Run, tr("Run to Next")),
                                            ] {
                                                let on = said == Some(how);
                                                if mark_button(ui, &p, mark, label, on) {
                                                    letter_cmd = Some((i, visit.glyph, (!on).then_some(how)));
                                                }
                                            }
                                        });
                                    });
                            }
                            continue;
                        }
                    };
                    let indent = depth as f32 * cols.nest + cols.gutter;
                    let (kind, hidden, locked) = {
                        let s = &self.ed.doc.shapes[i];
                        (
                            s.params.stitch_style(),
                            s.params.hidden(),
                            s.params.locked(),
                        )
                    };
                    let count = self.ed.design.per_shape.get(i).copied().unwrap_or(0);
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), ROW),
                        Sense::click_and_drag(),
                    );
                    let label = self.ed.names.get(i).cloned().unwrap_or_default();
                    // A step of an appliqué broken apart: its row says which
                    // step, in words and in its own picture. (Which shape's
                    // it is, its outline beside that shows.)
                    let step = self.ed.doc.shapes[i].params.step.filter(|_| kind == Kind::Applique);
                    let shown = crate::widgets::step_row_name(&label, step);
                    let selected = all_sel.contains(&i);
                    // Dragged over: above this layer, or below it.
                    if let Some(q) = over.filter(|q| rect.contains(*q)) {
                        let (above, below) = match drop_at {
                            Some(at) => at,
                            None if sewn => (i, i + 1),
                            None => (i + 1, i),
                        };
                        // (Beside it: in the group it's in.)
                        let (before, y) = if q.y < rect.center().y {
                            (above, rect.top())
                        } else {
                            (below, rect.bottom())
                        };
                        drop = Some(LayerDrop {
                            before,
                            y,
                            x: rect.left() + indent,
                            group: within.clone(),
                            onto: None,
                        });
                    }
                    last_row = Some((rect, indent, within.clone()));
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &label)
                    });
                    // A text: an arrow to list its letters under it.
                    // (Painted below, over the row's own background.)
                    let mut letters_arrow: Option<(Rect, bool, bool)> = None;
                    if self.ed.doc.is_lettering(i) && !hidden {
                        let uid = self.ed.doc.shapes[i].uid;
                        let open = self.dock_ui.open_texts.contains(&uid);
                        let at = Rect::from_center_size(
                            Pos2::new(rect.left() + indent + cols.arrow, rect.center().y),
                            Vec2::splat(16.0),
                        );
                        let arrow = ui
                            .interact(at, ui.scope_id().with(("letters of", sequence, uid, row_index)), Sense::click())
                            .on_hover_text(tr("List its letters, to set the thread between them"));
                        arrow.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, open, tr("Letters"))
                        });
                        letters_arrow = Some((at, open, arrow.hovered()));
                        if arrow.clicked() {
                            open_text = Some(uid);
                        }
                    }
                    // Its stitch type, to pick another from a small bar
                    // under it, as what the thread does after it is set.
                    // (Not what's locked or hidden, as it can't be
                    // selected. A compact row's is in its menu.)
                    let kind_at = cols.kind.map(|x| {
                        Rect::from_center_size(
                            Pos2::new(rect.left() + indent + x, rect.center().y),
                            Vec2::new(20.0, ROW - 4.0),
                        )
                    });
                    let kind_place = kind_at.filter(|_| !hidden && !locked).map(|at| {
                        // (Its own in each of Layers and Sequence: both can be
                        // showing.)
                        let id = ui
                            .scope_id()
                            .with(("stitch type", self.ed.doc.shapes[i].uid, sequence));
                        let r = ui.interact(at, id, Sense::click());
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Stitch Type"))
                        });
                        // (Its stitches edited by hand: saying so, with
                        // the type they were made as.)
                        if self.ed.doc.edited_by_hand(i) && kind != Kind::Skip {
                            r.on_hover_text(tr!("{kind}: stitches edited by hand", kind = kind_label(kind)))
                        } else {
                            r.on_hover_text(step.map_or_else(|| kind_label(kind), crate::widgets::step_label))
                        }
                    });
                    let kind_open = kind_place.as_ref().is_some_and(|r| {
                        egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(r))
                    });
                    let on_kind = kind_open || kind_place.as_ref().is_some_and(|r| r.hovered());
                    if let Some(place) = &kind_place {
                        let more = place.id.with("more");
                        if !kind_open {
                            // (Afresh, the next time it's opened.)
                            ui.data_mut(|d| d.remove::<bool>(more));
                        }
                        egui::Popup::menu(place)
                            .align(egui::RectAlign::BOTTOM)
                            .gap(2.0)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .frame(
                                egui::Frame::popup(ui.style())
                                    .corner_radius(9)
                                    .inner_margin(egui::Margin::same(4)),
                            )
                            .show(|ui| {
                                // (One of several selected: for them all.)
                                let of = Some(self.subjects())
                                    .filter(|of| of.contains(&i))
                                    .unwrap_or_else(|| vec![i]);
                                if let Some(k) = self.kind_bar(ui, &of, more) {
                                    kind_cmd = Some((of, k));
                                    ui.close();
                                }
                            });
                    }
                    let painter = ui.painter();
                    let body = cols.body(rect);
                    let gutter = cols.flag(rect, resp.interact_pointer_pos());
                    let picture = Rect::from_center_size(
                        Pos2::new(rect.left() + indent + cols.picture, rect.center().y),
                        Vec2::splat(THUMB),
                    );
                    let badge = cols.badge(picture, resp.interact_pointer_pos(), hidden, locked);
                    if !cols.compact {
                        eye_and_lock(painter, rect, resp.hover_pos(), hidden, locked, &p);
                    }
                    // (The one the panels show is the full accent; others
                    // selected with it are fainter.)
                    let strength = if Some(i) == sel { 1.0 } else { 0.55 };
                    if selected {
                        let c = p.accent.gamma_multiply(strength);
                        painter.rect_filled(body, 5.0, c);
                    } else if resp.hovered() || on_kind || self.ws.hovered == Some(i) {
                        painter.rect_filled(body, 5.0, p.hover);
                    }
                    if at_end(self.ed.doc.shapes[i].uid) {
                        paint_route_end(painter, body, route_green);
                    }
                    let fg = if selected { p.on_faded_accent(strength) } else { p.text };
                    let fg2 = if selected {
                        fg.gamma_multiply_u8(200)
                    } else {
                        p.secondary
                    };
                    if let Some((at, open, hot)) = letters_arrow {
                        icons::paint(
                            painter,
                            Rect::from_center_size(at.center(), Vec2::splat(9.0)),
                            if open { Icon::ChevronDown } else { Icon::ChevronRight },
                            if hot { fg } else { fg2 },
                        );
                    }
                    // Its outline in its thread color (in a column with the
                    // groups' pictures, their arrows to the left of it),
                    // then its stitch type.
                    self.dock_ui.thumbs.paint(
                        painter,
                        Rect::from_center_size(
                            Pos2::new(rect.left() + indent + cols.picture, rect.center().y),
                            Vec2::splat(THUMB),
                        ),
                        crate::thumbs::Key::Shape(self.ed.doc.shapes[i].uid),
                        &[&self.ed.doc.shapes[i]],
                        thumb_stamp,
                        thumb_hold,
                    );
                    if let Some(at) = kind_at {
                        if on_kind {
                            painter.rect_filled(at.shrink2(Vec2::new(0.0, 1.0)), 5.0, p.hover);
                        }
                        let icon = Rect::from_center_size(at.center(), Vec2::splat(13.0));
                        // (Stitches edited by hand: their mark, in blue,
                        // where its stitch type's picture is otherwise.)
                        if self.ed.doc.edited_by_hand(i) && kind != Kind::Skip {
                            crate::stitch_edit::draw_edited_icon(
                                painter,
                                icon,
                                if selected { fg } else { crate::stitch_edit::EDITED_BLUE },
                            );
                        } else if let Some(step) = step {
                            crate::widgets::draw_step_icon(painter, icon, step, if on_kind { fg } else { fg2 });
                        } else {
                            draw_kind_icon(painter, icon, kind, if on_kind { fg } else { fg2 });
                        }
                    }
                    // (Off, or hidden: dimmed, and saying which.)
                    let name_color = if kind == Kind::Skip || hidden {
                        fg2
                    } else {
                        fg
                    };
                    let right = rect.right() - 8.0;
                    let count_text = if cols.compact && (hidden || kind != Kind::Skip) {
                        // (No count: the Threads panel has it, and the
                        // Stitch panel the selected object's. What's hidden
                        // has an eye crossed out over its picture.)
                        String::new()
                    } else if hidden {
                        tr("hidden").to_string()
                    } else if kind == Kind::Skip {
                        tr("off").to_string()
                    } else {
                        fmt_int(count)
                    };
                    let galley =
                        painter.layout_no_wrap(count_text, egui::FontId::proportional(11.0), fg2);
                    let cw = galley.size().x;
                    let more = cols
                        .compact
                        .then(|| {
                            let id = ui.make_persistent_id(("row-menu", self.dock_ui.in_sequence, self.ed.doc.shapes[i].uid, depth));
                            row_menu_button(ui, rect, id, fg)
                        })
                        .flatten();
                    if more.is_none() {
                        painter.galley(
                            Pos2::new(right - cw, rect.center().y - galley.size().y / 2.0),
                            galley,
                            fg2,
                        );
                    }
                    let warn = warned.contains(&i);
                    let mut on_warning = false;
                    // (The commands in one column down the list, whatever
                    // the counts beside them come to.)
                    let mut name_right = right
                        - if cols.compact {
                            compact_end(cw, more.is_some())
                        } else {
                            cw.max(count_w) + 6.0
                        };
                    if cols.compact {
                        paint_flags(painter, picture, hidden, locked, resp.hover_pos());
                    }
                    let mut after_bar: Option<AfterBar> = None;
                    // (Of several selected, any of whose rows this is: what's
                    // chosen here is for them all, as Hide and Lock are.)
                    let several = selected && all_sel.len() > 1;
                    // What the thread does after this object (a cut, a
                    // stop, on to the next), beside its count: what the
                    // person set, always; the rest when the row's pointed
                    // at or selected, or (the panel's menu) always too.
                    // (Its room is the row's always, so a name doesn't
                    // shift as the pointer passes.)
                    let always = if self.dock_ui.in_sequence {
                        self.dock.sequence_commands
                    } else {
                        self.dock.layers_commands
                    };
                    if !hidden && kind != Kind::Skip {
                        let uid = self.ed.doc.shapes[i].uid;
                        let bar = self.after_bar_of(i, &cuts, any_route);
                        let AfterBar { own, next_cut, thread_end, by_agent, .. } = bar;
                        let explicit = own || next_cut.is_some();
                        // Not asked for, and cut all the same: the plan's.
                        let cut = !explicit && cuts.cut.contains(&uid);
                        // Or sewn on to the next all the same.
                        let sewn = !explicit && cuts.sewn.contains(&uid);
                        // Or the last of its block (the thread changes),
                        // or of the design.
                        let change = cuts.change.get(&uid).copied().filter(|_| !explicit);
                        let last = !explicit && cuts.end == Some(uid);
                        // (The canvas's connection, lit: where it begins.)
                        let from_here = lit_from == Some(uid);
                        // (The last of its thread, nothing set: nothing to
                        // choose, so its mark only says so.)
                        let choices = !thread_end || explicit;
                        after_bar = choices.then_some(bar);
                        // (In a compact row there's a place for it only
                        // while something's shown: what's shown at rest, and
                        // the rest under the pointer, beside the ⋮, or while
                        // it's being set. A finger sets it from the row's
                        // menu.)
                        let end_id = ui.scope_id().with(("end command", sequence, uid, row_index));
                        let setting = egui::Popup::is_id_open(ui.ctx(), end_id.with("popup"));
                        let pointed = cols.compact && (more.is_some() || setting);
                        if !cols.compact || pointed || always || from_here || (explicit && !by_agent) {
                            if cols.compact {
                                // (Left of the ⋮ whether or not that's there:
                                // it doesn't move as the pointer comes to it.)
                                name_right = right - compact_end(0.0, true);
                            }
                            // The same actions as the pop-up, in its order. Stop is
                            // independent of how the thread travels. A second mark takes
                            // space from this name only, keeping the count and ⋮ fixed.
                            let actions = explicit.then(|| self.after_choices(&[bar]));
                            let active = || {
                                actions.iter().flatten().filter(|c| c.on).map(|c| (c.mark, c.label))
                            };
                            let first = active().next().map(|(mark, _)| mark);
                            let count = active().count();
                            let step = if cols.compact { 12.0 } else { 14.0 };
                            let extra = count.saturating_sub(1) as f32 * step;
                            let mut end_r = Rect::from_center_size(
                                Pos2::new(name_right - 9.0, rect.center().y),
                                Vec2::new(18.0, ROW - 4.0),
                            );
                            end_r.min.x -= extra;
                            let end = ui.interact(
                                end_r,
                                end_id,
                                if choices { Sense::click() } else { Sense::hover() },
                            );
                            let end = if count > 1 {
                                end.on_hover_text(active().map(|(_, label)| label).collect::<Vec<_>>().join(" · "))
                            } else {
                                end.on_hover_text(match first {
                                    Some(Mark::Stop) => tr("The machine stops after this object"),
                                    Some(Mark::Jump) => tr("The thread jumps to the next object, uncut"),
                                    Some(Mark::Run) => tr("The thread is sewn on to the next object, uncut"),
                                    Some(_) => tr("The thread is cut after this object"),
                                    None if cut => tr("ZigZag cuts the thread after this object"),
                                    None if sewn => tr("ZigZag sews the thread on to the next object"),
                                    None if change.is_some() => tr("The thread changes after this object"),
                                    None if last => tr("The last object sewn"),
                                    None => tr("After this object: left to ZigZag"),
                                })
                            };
                            end.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, choices, tr("After this object"))
                            });
                            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&end));
                            // Pointed at (or being set): where that is, on
                            // the canvas.
                            if end.hovered() || open {
                                // (Of several, while it's set for them
                                // all: each of the places.)
                                self.dock_ui.link_shown = if open && several {
                                    self.links_after(&menu_of(&[i], &all_sel))
                                } else {
                                    self.link_at(i, true).into_iter().collect()
                                };
                            }
                            let offered = resp.hovered() || end.hovered() || open || pointed;
                            let set = if by_agent {
                                fg2
                            } else if selected {
                                fg
                            } else {
                                p.accent
                            };
                            let faint = if selected {
                                fg.gamma_multiply_u8(120)
                            } else {
                                p.tertiary
                            };
                            if from_here {
                                painter.rect_filled(
                                    end_r.shrink2(Vec2::new(0.0, 1.0)),
                                    5.0,
                                    route_green.gamma_multiply(0.28),
                                );
                            }
                            // At rest a row shows only what the person set
                            // (blue). What ZigZag decided, or an agent set, is
                            // there when the row's pointed at or its object is
                            // selected: a row's worth at a time, not a column
                            // of marks down the list.
                            let mine = !by_agent;
                            let shown = offered || selected || always;
                            // Under the pointer: lit, with its mark brighter,
                            // to say it's to be clicked.
                            let hot = choices && end.hovered();
                            if hot {
                                painter.rect_filled(end_r.shrink2(Vec2::new(0.0, 1.0)), 5.0, p.hover);
                            }
                            let quiet = if hot { fg } else { fg2 };
                            match first {
                                Some(_) if mine || shown => {
                                    for (k, (mark, _)) in active().enumerate() {
                                        let x = end_r.left() + 9.0 + k as f32 * step;
                                        let center = Pos2::new(x, end_r.center().y);
                                        let slot = Rect::from_center_size(center, Vec2::splat(step));
                                        paint_mark(painter, slot, mark, set);
                                    }
                                }
                                Some(_) => {}
                                None if from_here => paint_mark(painter, end_r, Mark::Run, route_green),
                                None if cut && shown => paint_mark(painter, end_r, Mark::Trim, quiet),
                                None if sewn && shown => paint_mark(painter, end_r, Mark::Run, quiet),
                                None if cut || sewn => {}
                                // (The next thread, as a dot of its color.)
                                None if change.is_some() && shown => {
                                    let c = change.unwrap_or_default();
                                    painter.circle_filled(end_r.center(), 4.0, crate::canvas::color32(c));
                                    painter.circle_stroke(end_r.center(), 4.0, Stroke::new(1.0, fg2));
                                }
                                None if last && shown => paint_mark(painter, end_r, Mark::End, quiet),
                                None if change.is_some() || last => {}
                                None if offered => {
                                    paint_mark(painter, end_r, Mark::After, if end.hovered() { fg } else { faint })
                                }
                                None => {}
                            }
                            if choices && self.dock_ui.peek_command && std::mem::take(&mut peek) {
                                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&end));
                            }
                            // What can be set, as a small bar under the place.
                            egui::Popup::menu(&end)
                                .align(egui::RectAlign::BOTTOM)
                                .gap(2.0)
                                .frame(
                                    egui::Frame::popup(ui.style())
                                        .corner_radius(9)
                                        .inner_margin(egui::Margin::same(4)),
                                )
                                .show(|ui| {
                                    let bars = if several {
                                        self.after_bars(&menu_of(&[i], &all_sel))
                                    } else {
                                        vec![bar]
                                    };
                                    if let Some(c) = self.after_bar(ui, &bars) {
                                        command = Some(c);
                                    }
                                });
                            name_right -= COMMANDS_W + extra;
                        }
                    }
                    if warn {
                        // (Clear of the mark beside it.)
                        let wr = Rect::from_center_size(
                            Pos2::new(name_right - 10.0, rect.center().y),
                            Vec2::splat(11.0),
                        );
                        icons::paint(
                            painter,
                            wr,
                            Icon::Warning,
                            if selected { fg } else { p.warning },
                        );
                        // Pointed at, it says what's wrong, as Issues does.
                        let id = ui.scope_id().with(("warning of", sequence, self.ed.doc.shapes[i].uid));
                        let mark = ui.interact(wr.expand2(Vec2::new(4.0, (ROW - wr.height()) / 2.0)), id, Sense::hover());
                        on_warning = mark.hovered();
                        if on_warning {
                            // (Each thing once: a text's letters can share
                            // one. And the first few, where there are many.)
                            const MOST: usize = 5;
                            let mut said: Vec<std::borrow::Cow<'_, str>> = Vec::new();
                            for x in self.ed.issues.iter().filter(|x| x.shape == Some(i) && x.level >= Level::Warning) {
                                let m = zigzag::checks::display_message(&x.message);
                                if !said.contains(&m) {
                                    said.push(m);
                                }
                            }
                            if said.len() > MOST {
                                said.truncate(MOST);
                                said.push("…".into());
                            }
                            mark.on_hover_text(said.join("\n\n"));
                        }
                        name_right -= 20.0;
                    }
                    let name_rect = Rect::from_min_max(
                        Pos2::new(rect.left() + indent + cols.name, rect.top()),
                        Pos2::new(name_right, rect.bottom()),
                    );
                    let uid = self.ed.doc.shapes[i].uid;
                    if list.contains(rect.center()) {
                        let on_name = Pos2::new(name_rect.left() + (name_rect.width() * 0.5).clamp(0.0, 36.0), rect.center().y);
                        self.dock_ui.layer_rows.push((uid, sequence, rect, on_name));
                    }
                    let editing = self.renaming.as_ref().is_some_and(|r| r.0 == RenameOf::Object(uid));
                    let mut cut = false;
                    if let Some((_, text, fresh)) = self.renaming.as_mut().filter(|_| editing) {
                        // The name as a field to type in, where it was.
                        let field = Rect::from_min_max(
                            Pos2::new(name_rect.left() - 4.0, rect.top() + 2.0),
                            Pos2::new(name_rect.right(), rect.bottom() - 2.0),
                        );
                        if let Some(keep) = name_field(ui, field, text, fresh) {
                            renamed = Some(keep.then(|| (RenameOf::Object(uid), text.clone())));
                        }
                    } else {
                        cut = row_name(painter, name_rect, shown, name_color) && cols.compact;
                    }
                    // A double-click on the name itself renames it (as in
                    // Illustrator's Layers). One click only selects, however
                    // soon after another; so does a double-click anywhere
                    // else on the row, or one with Shift or ⌘ held.
                    let on_name = resp
                        .interact_pointer_pos()
                        .is_some_and(|q| name_rect.contains(q));
                    if resp.double_clicked() && on_name && !toggle && !editing && gutter.is_none() {
                        let name = label.strip_suffix(" (outline)").unwrap_or(&label);
                        self.renaming = Some((RenameOf::Object(uid), name.to_string(), true));
                    }
                    // What's locked or hidden can't be selected, here
                    // either (as in Illustrator's Layers): its eye and
                    // lock are what a click on its row is for.
                    // Dragged: this layer, or the selected ones when it's
                    // one of several (as VectorCraft's Layers, and
                    // Illustrator's): to another place in the sewing order.
                    if resp.drag_started_by(egui::PointerButton::Primary)
                        && gutter.is_none()
                        && !editing
                    {
                        drag_start = Some(if selected && all_sel.len() > 1 {
                            (
                                all_sel.iter().copied().collect(),
                                trn!("{n} layer", "{n} layers", n = all_sel.len()),
                                None,
                            )
                        } else {
                            (vec![i], label.clone(), None)
                        });
                    }
                    if let Some(flag) = gutter {
                        if resp.clicked() {
                            flag_click = Some((vec![i], flag, others));
                        }
                    } else if let Some(flag) = badge.filter(|_| resp.clicked()) {
                        flag_click = Some((vec![i], flag, false));
                    } else if !hidden && !locked {
                        if resp.clicked() {
                            clicked = Some(i);
                        } else if !selected
                            && (resp.secondary_clicked() || more.as_ref().is_some_and(|m| m.clicked()))
                        {
                            self.set_selection(&[i]);
                            all_sel = std::iter::once(i).collect();
                        }
                    }
                    let mut menu = |ui: &mut egui::Ui, s: &mut Studio| {
                        let rename = Some(RenameOf::Object(uid));
                        if cols.compact {
                            let of = menu_of(&[i], &all_sel);
                            let bars = if several {
                                s.after_bars(&of)
                            } else {
                                after_bar.into_iter().collect()
                            };
                            if let Some(c) = s.row_menu_items(ui, &of, rename, &bars) {
                                command = Some(c);
                            }
                        } else {
                            s.object_menu_items(ui, rename);
                        }
                        if sequence && !cols.compact {
                            ui.separator();
                            s.sequence_menu_items(ui);
                        }
                    };
                    if let Some(more) = &more {
                        egui::Popup::menu(more).show(|ui| scrolled(ui, |ui| menu(ui, self)));
                    }
                    // (A name cut short is said in full.)
                    let resp = if cut && !editing && !on_warning { resp.on_hover_text(&label) } else { resp };
                    resp.context_menu(|ui| {
                        if cols.compact {
                            scrolled(ui, |ui| menu(ui, self));
                        } else {
                            menu(ui, self);
                        }
                    });
                }
                // (A little below the list counts: one as tall as its rows
                // has nowhere under the last of them to drop on.)
                if let Some(q) = over.filter(|q| {
                    list.x_range().contains(q.x) && q.y >= list.top() && q.y <= list.bottom() + 28.0
                }) {
                    // Below the last row: under them all (sewn first, or
                    // in sewing order last).
                    if drop.is_none()
                        && shown_to_the_end
                        && let Some((rect, indent, within)) =
                            last_row.clone().filter(|(r, ..)| q.y >= r.bottom())
                    {
                        let end = if sewn { self.ed.doc.shapes.len() } else { 0 };
                        // Under them all, as the last row is: in its
                        // group, if it's in one. Left of where that row
                        // starts: out of every group, at the top.
                        let out = within.is_some() && q.x < rect.left() + indent;
                        drop = Some(LayerDrop {
                            before: end,
                            y: rect.bottom(),
                            x: rect.left() + if out { cols.gutter } else { indent },
                            group: if out { None } else { within },
                            onto: None,
                        });
                    }
                    match &drop {
                        // Into a group: its row, outlined.
                        Some(LayerDrop { onto: Some(r), .. }) => {
                            ui.painter().rect_stroke(
                                *r,
                                5.0,
                                Stroke::new(2.0, p.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        Some(d) => {
                            ui.painter().line_segment(
                                [Pos2::new(d.x, d.y), Pos2::new(list.right() - 4.0, d.y)],
                                Stroke::new(2.0, p.accent),
                            );
                        }
                        None => {}
                    }
                    // Near the top or bottom of the list, it scrolls.
                    let edge = 22.0;
                    let by = if q.y < list.top() + edge {
                        6.0
                    } else if q.y > list.bottom() - edge {
                        -6.0
                    } else {
                        0.0
                    };
                    if by != 0.0 {
                        ui.scroll_with_delta(Vec2::new(0.0, by));
                        ui.ctx().request_repaint();
                    }
                }
            });
        let list_drawn = ui.cursor().top() - list_top;
        if fixed {
            (drag_start, drop) = (None, None);
        }
        if let Some((members, at)) = swatch_click {
            // The picker edits the selection: everything the block sews.
            (group_click, clicked) = (None, None);
            self.set_selection(&members);
            self.open_picker(at, None);
        }
        self.layer_drag(ui, drag_start, drop);
        if !sequence && let Some(moving) = self.dock_ui.image_drag.clone() {
            let (down, released, escape) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released(), i.key_pressed(egui::Key::Escape)));
            if escape || !down && !released {
                self.dock_ui.image_drag = None;
            } else if released {
                self.dock_ui.image_drag = None;
                if let Some((target, above)) = image_drop {
                    let siblings: Vec<_> = images_rc.iter().rev().filter(|i| images_rc.iter().any(|m| m.id == moving && m.parent_start == i.parent_start)).map(|i| i.id.as_str()).collect();
                    let from = siblings.iter().position(|i| *i == moving);
                    let to = siblings.iter().position(|i| *i == target);
                    if let (Some(a), Some(b)) = (from, to)
                        && !((above && a + 1 == b) || (!above && b + 1 == a))
                    {
                        if let Err(e) = self.structural(|d| { d.reorder_image(&moving, &target, above)?; Ok(()) }) {
                            self.ws.status = tr!("Couldn't change it: {error}", error = e);
                        }
                    }
                }
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                ui.ctx().request_repaint();
            }
        }
        if let Some(i) = clicked {
            if toggle {
                self.toggle_selected(i);
            } else if !(ui.input(|i| i.pointer.secondary_released()) && all_sel.contains(&i)) {
                self.set_selection(&[i]);
            }
        }
        if let Some((of, flag, others)) = flag_click {
            // Option-click: every other object instead (Illustrator's Hide
            // Others and Lock Others), or all of them back when they
            // already are.
            let of: Vec<usize> = if others {
                (0..self.ed.doc.shapes.len())
                    .filter(|i| !of.contains(i))
                    .collect()
            } else {
                of
            };
            let on = !self.flagged(&of, flag);
            self.set_flag(&of, flag, on);
        }
        // A command from a row's bar: set on the object as the Stitch
        // panel sets it, in one undo step. The list stays as it is: an
        // object with a cut, a stop or a join said of it is no longer
        // moved to shorten the thread's way (see `design::shorten_travel`),
        // which would sew its block in another order, and put another
        // object after it than the one the command was meant for. So its
        // block is kept in the order listed (`keep=1`), as when it's put
        // in order by hand.
        if let Some(uid) = open_text
            && !self.dock_ui.open_texts.remove(&uid)
        {
            self.dock_ui.open_texts.insert(uid);
        }
        if let Some((of, k)) = kind_cmd {
            self.set_kind_of(&of, k);
        }
        // What a letter says of the thread after it: kept on its text.
        if let Some((i, glyph, how)) = letter_cmd
            && i < self.ed.doc.shapes.len()
        {
            let _ = self.structural(|d| {
                let mut said = d.shapes[i].params.letters.take().unwrap_or_default();
                said.retain(|l| l.0 != glyph);
                if let Some(how) = how {
                    said.push((glyph, how));
                    said.sort_by_key(|l| l.0);
                }
                d.shapes[i].params.letters = (!said.is_empty()).then_some(said);
                Ok(())
            });
        }
        if let Some(set) = command.filter(|c| c.iter().all(|&(i, _)| i < self.ed.doc.shapes.len())) {
            let of: Vec<usize> = set.iter().map(|&(i, _)| i).collect();
            let pin = self.block_pin(&self.sequence_order(), &of);
            // (Anything but a run there takes the place of the route the
            // thread went on by, and so does nothing set.)
            let routes: Vec<usize> = set
                .iter()
                .filter_map(|&(i, what)| match what {
                    RowCommand::Before(_) => Some(i),
                    RowCommand::Trim(_) | RowCommand::Join(None | Some(Join::Jump)) => self.route_to_take_off(i),
                    RowCommand::Join(Some(Join::Run)) | RowCommand::Stop(_) => None,
                })
                .collect();
            let done = self.structural(|d| {
                for j in routes {
                    d.shapes[j].params.via = None;
                }
                for (i, what) in set {
                    let s = &mut d.shapes[i];
                    match what {
                        // (Off, in a group that asks for it: said, so it's off.)
                        RowCommand::Before(on) => s.params.trim_before = s.trim_before_setting(on),
                        // (A cut, or on to the next uncut: not both.)
                        RowCommand::Trim(on) => {
                            s.params.trim = on.then_some(true);
                            if on {
                                s.params.join = None;
                            }
                        }
                        RowCommand::Join(join) => {
                            s.params.join = join;
                            if join.is_some() {
                                s.params.trim = None;
                            }
                        }
                        RowCommand::Stop(on) => {
                            s.params.stop = on.then_some(true);
                            s.params.piece_stop = false;
                        }
                    }
                    // (Set by hand now, whoever set them before.)
                    s.params.agent_set = None;
                }
                pin.apply(d);
                Ok(())
            });
            if done.is_ok() {
                self.ws.sequence_listed = pin.uids;
            }
        }
        if let Some(done) = renamed {
            self.renaming = None;
            match done {
                Some((RenameOf::Object(uid), name)) => self.rename_object(uid, &name),
                Some((RenameOf::Group(g, _), name)) => self.rename_group(&g, &name),
                None => {}
            }
        }
        if let Some(members) = group_click {
            if toggle {
                let mut cur = self.sel_indices();
                if members.iter().all(|m| cur.contains(m)) {
                    cur.retain(|m| !members.contains(m));
                } else {
                    cur.extend(members.iter().filter(|m| !all_sel.contains(m)));
                }
                self.set_selection(&cur);
            } else {
                self.set_selection(&members);
            }
        }
        // Bottom bar, like a Mac source list.
        theme::hline(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let add = icon_button(ui, Icon::Plus, tr("Add"), false, theme::PANEL_ICON);
            egui::Popup::menu(&add).show(|ui| {
                if ui.button(tr("Add Text…")).clicked() {
                    self.open_text_window();
                }
                if ui.button(tr("Import…")).clicked() {
                    self.run_action(crate::commands::Action::Place);
                }
                if ui.button(tr("Draw with Pen")).clicked() {
                    self.set_tool(Tool::Pen);
                }
            });
            let has_shapes = !self.sel_indices().is_empty();
            ui.add_enabled_ui(has_shapes || (!sequence && self.has_selection()), |ui| {
                if icon_button(ui, Icon::Minus, tr("Delete"), false, theme::PANEL_ICON).clicked() {
                    self.delete_selection();
                }
            });
            ui.add_enabled_ui(has_shapes, |ui| {
                ui.add_space(theme::space::S);
                // Up the list is up the stack, sewn later; in sewing
                // order it's sewn earlier.
                let (up, down) = if self.layers_sewn() {
                    ((tr("Sew earlier"), -1), (tr("Sew later"), 1))
                } else {
                    ((tr("Sew later"), 1), (tr("Sew earlier"), -1))
                };
                let mut step = None;
                if icon_button(ui, Icon::ArrowUp, up.0, false, theme::PANEL_ICON).clicked() {
                    step = Some(up.1);
                }
                if icon_button(ui, Icon::ArrowDown, down.0, false, theme::PANEL_ICON).clicked() {
                    step = Some(down.1);
                }
                match step {
                    Some(d) if sequence && !fixed => self.sequence_step(d),
                    Some(d) if !sequence => self.move_selected(d),
                    _ => {}
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = self.ed.doc.shapes.len() + images_rc.len();
                let layers = trn!("{n} layer", "{n} layers", n = n);
                if fixed {
                    caption(ui, tr("Cap order")).on_hover_text(tr(
                        "Cap order decides the sequence (Document panel): nothing to drag to.",
                    ));
                } else if sequence {
                    // (The Sequence panel counts what it lists: its color
                    // blocks, and the trims (as the Threads panel had them).
                    // (The machine's count, when the plan is of the
                    // document as it is.)
                    let k = if self.ed.sequence_planned() {
                        self.ed.design.blocks.len()
                    } else {
                        self.dock_ui.seq_runs.iter().filter(|r| r.at.is_some()).count()
                    };
                    let blocks = trn!("{n} color block", "{n} color blocks", n = k);
                    let trims = trn!("{n} trim", "{n} trims", n = self.ed.design.trim_count());
                    let changes = trn!(
                        "{n} change",
                        "{n} changes",
                        n = self.ed.design.blocks.len().saturating_sub(1)
                    );
                    // (The trims: a click keeps every row's showing, or
                    // lets them go again. Right to left: last first.)
                    let on = self.dock.sequence_commands;
                    let blocks = format!("{blocks} ·");
                    // (Where there isn't room for both, the blocks are in
                    // the trims' hover text; nor for that, it's cut short.)
                    let font = egui::FontId::proportional(11.0);
                    let long = |s: &str| {
                        ui.painter()
                            .layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
                            .size()
                            .x
                    };
                    let both = long(&trims) + ui.spacing().item_spacing.x + long(&blocks)
                        <= ui.available_width();
                    let text = egui::RichText::new(trims).size(11.0).color(if on {
                        pal_ui(ui).text
                    } else {
                        pal_ui(ui).secondary
                    });
                    let toggle = ui
                        .add(egui::Label::new(text).truncate().sense(Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(if on {
                            tr("Click to show planned actions only on hover or selection.")
                        } else {
                            tr("Click to show planned actions on every row.")
                        });
                    if toggle.clicked() {
                        self.dock.sequence_commands = !on;
                        self.dock.save();
                    }
                    let more = format!("{} · {}", layers, changes);
                    if both {
                        caption(ui, blocks).on_hover_text(more);
                    } else {
                        toggle.on_hover_text([blocks, more].join(" "));
                    }
                } else {
                    let text = egui::RichText::new(layers).size(11.0).color(pal_ui(ui).secondary);
                    ui.add(egui::Label::new(text).truncate());
                }
            });
        });
        // (Less the list as it was drawn, not as it was asked for.)
        self.dock_ui.layers_overhead[usize::from(sequence)] =
            (ui.cursor().top() - body_top - list_drawn + theme::pad().sum().y).max(0.0);
    }

    /// Layers dragged in the Layers list (after VectorCraft's): `start`
    /// begins a drag of those objects, called `label`; while one's under
    /// way a dimmed copy of the row follows the pointer; and when the
    /// button's let go they move to `drop` (before the object numbered so
    /// in the sewing order, which in the list is under its row; the line
    /// there shows where), as one undo step. Escape, or
    /// letting go anywhere else, leaves them where they were.
    fn layer_drag(
        &mut self,
        ui: &egui::Ui,
        start: Option<(Vec<usize>, String, Option<String>)>,
        drop: Option<LayerDrop>,
    ) {
        if let Some((moving, label, group)) = start {
            let uids = moving
                .iter()
                .filter_map(|&i| self.ed.doc.shapes.get(i))
                .map(|s| s.uid)
                .collect();
            self.dock_ui.layer_drag = Some((uids, label, group));
            self.dock_ui.drag_in_sequence = self.dock_ui.in_sequence;
        }
        // (A drag in the other list, when both are showing, is its own.)
        if self.dock_ui.drag_in_sequence != self.dock_ui.in_sequence {
            return;
        }
        let Some((uids, label, dragged_group)) = self.dock_ui.layer_drag.clone() else {
            return;
        };
        let (down, released, escape, at) = ui.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.key_pressed(egui::Key::Escape),
                i.pointer.interact_pos(),
            )
        });
        if escape || (!down && !released) {
            self.dock_ui.layer_drag = None;
            return;
        }
        if released {
            self.dock_ui.layer_drag = None;
            if let Some(d) = drop.as_ref().filter(|_| self.dock_ui.in_sequence) {
                // (The Sequence panel: where they're sewn, and no more.)
                let moving = self.uid_indices(&uids);
                self.sequence_move(&moving, d.before);
            } else if let Some(d) = drop {
                let moving = self.uid_indices(&uids);
                // Into another group than they're in (or out of theirs):
                // that, and where they're sewn; else only where.
                let regroup = match &dragged_group {
                    // A group's row: its layers join another group it's
                    // dropped in or on (the two are merged). Dropped
                    // anywhere else it's moved as it is, still a group.
                    Some(g) => d.group.as_ref().is_some_and(|to| {
                        to != g
                            && !moving
                                .iter()
                                .any(|&i| self.ed.doc.shapes[i].groups.contains(to))
                    }),
                    None => moving.iter().any(|&i| self.shown_group(i) != d.group),
                };
                if regroup {
                    if self.drop_layers(&moving, d.before, d.group.as_deref()) {
                        // (Dropped among a group's layers, they show there.)
                        if let (Some(g), Some(&i), None) = (
                            d.group.as_deref(),
                            self.uid_indices(&uids).first(),
                            d.onto,
                        ) && !self.run_open(g, i)
                        {
                            self.toggle_run(g, i);
                        }
                    }
                } else {
                    self.move_layers(&moving, d.before);
                }
            }
            return;
        }
        // The copy at the pointer.
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(at) = at {
            let p = pal_ui(ui);
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("layer-drag-ghost"),
            ));
            let galley =
                painter.layout_no_wrap(label, egui::FontId::proportional(13.0), p.on_faded_accent(0.75));
            let r = Rect::from_min_size(
                at + Vec2::new(12.0, -11.0),
                galley.size() + Vec2::new(16.0, 8.0),
            );
            painter.rect_filled(r, 5.0, p.accent.gamma_multiply(0.75));
            painter.galley(r.min + Vec2::new(8.0, 4.0), galley, p.on_faded_accent(0.75));
        }
        ui.ctx().request_repaint();
    }

    /// Stitch type and editing commands for the selection (context menus).
    /// Give the object with this uid the name typed for it in the Objects
    /// list (one undo step). Nothing typed, or the name it has: no change.
    pub(crate) fn rename_object(&mut self, uid: usize, name: &str) {
        let Some(i) = self.ed.doc.shapes.iter().position(|s| s.uid == uid) else {
            return;
        };
        let name = name.trim();
        let had = self.ed.names.get(i).cloned().unwrap_or_default();
        if name.is_empty() || name == had.strip_suffix(" (outline)").unwrap_or(&had) {
            return;
        }
        match self.structural(|d| d.rename(i, name)) {
            Ok(()) => {
                // (Writing the name can move objects in the list.)
                if let Some(at) = self.ed.doc.shapes.iter().position(|s| s.uid == uid) {
                    self.set_selection(&[at]);
                }
                self.ed.names = self.ed.doc.object_names();
                self.ws.status = tr!("Renamed to {name}.", name = name);
            }
            Err(e) => self.ws.status = tr!("Couldn't rename it: {error}.", error = e),
        }
    }

    /// What Rename (F2, and the menus') is for: the one object selected (or
    /// it and its own outline), or the group selected whole (as a click on
    /// its row or on the canvas selects it: the run of it that's listed).
    pub(crate) fn rename_target(&self) -> Option<RenameOf> {
        let subjects = self.subjects();
        let shapes = &self.ed.doc.shapes;
        if let [i] = subjects[..] {
            return Some(RenameOf::Object(shapes.get(i)?.uid));
        }
        let mut sel = self.sel_indices();
        sel.sort_unstable();
        let &first = sel.first()?;
        // (The innermost first: a group inside another is renamed when
        // it's what's selected.)
        shapes[first]
            .groups
            .iter()
            .rev()
            .filter(|g| !zigzag::editor::selection::one_thing(shapes, &self.group_members(g)))
            .find(|g| self.group_run(g, first) == sel)
            .map(|g| RenameOf::Group(g.clone(), shapes[first].uid))
    }

    /// Rename (F2, and the menus'): the name of what's selected as a field
    /// in Layers, to type a new one in. (Layers is brought out for it.)
    pub(crate) fn start_rename(&mut self) {
        if let Some(target) = self.rename_target() {
            self.start_rename_of(target);
        }
    }

    fn start_rename_of(&mut self, target: RenameOf) {
        let name = match &target {
            RenameOf::Object(uid) => {
                let Some(i) = self.ed.doc.shapes.iter().position(|s| s.uid == *uid) else {
                    return;
                };
                let label = self.ed.names.get(i).cloned().unwrap_or_default();
                label.strip_suffix(" (outline)").unwrap_or(&label).to_string()
            }
            RenameOf::Group(g, _) => self.group_label(g),
        };
        self.renaming = Some((target, name, true));
        self.dock.reveal(PanelId::Objects);
        let place = self.dock.place_of(self.dock.lead_of(PanelId::Objects));
        if place != Place::Float && self.dock_iconic(place) {
            self.dock_ui.flyout = Some(PanelId::Objects);
        }
    }

    /// Give group `g` the name typed for it in Layers (one undo step).
    /// Nothing typed, or the name it has: no change. Its id changes with
    /// its name, so whether its rows are open goes with it.
    pub(crate) fn rename_group(&mut self, g: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() || name == self.group_label(g) {
            return;
        }
        let uids: Vec<usize> = self.sel_indices().iter().map(|&i| self.ed.doc.shapes[i].uid).collect();
        let mut new = String::new();
        match self.structural(|d| {
            new = d.rename_group(g, name)?;
            Ok(())
        }) {
            Ok(()) => {
                self.follow_group_rename(g, &new);
                self.ed.restore_selection(&uids);
                self.ed.names = self.ed.doc.object_names();
                self.ws.status = tr!("Renamed to {name}.", name = name);
            }
            Err(e) => self.ws.status = tr!("Couldn't rename it: {error}.", error = e),
        }
    }

    /// Keep the Layers rows and the group being edited across a rename
    /// in either direction, including Undo and Redo.
    pub(crate) fn follow_group_rename(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        if self.layout.expanded.remove(old) {
            self.layout.expanded.insert(new.to_owned());
        }
        if let Some(open) = self.layout.open_runs.remove(old) {
            self.layout.open_runs.insert(new.to_owned(), open);
        }
        for id in self.ed.isolated.iter_mut().filter(|id| id.as_str() == old) {
            *id = new.to_owned();
        }
    }
    /// What the thread can be told to do after an object, or after each of
    /// several (`bars`): each lit where all of them have it. Chosen, it's
    /// set on those without it, or taken off them all when it's lit.
    fn after_choices(&self, bars: &[AfterBar]) -> [AfterChoice; 4] {
        // (A cut and a stop each their own, as in the Stitch panel: both
        // can be set. The needle carried to the next, or the thread sewn
        // there: one or neither, and not with a cut.)
        [
            (Mark::Trim, tr("Trim After")),
            (Mark::Jump, tr("Jump to Next")),
            (Mark::Run, tr("Run to Next")),
            (Mark::Stop, tr("Stop")),
        ]
        .map(|(mark, label)| {
            let each: Vec<_> = bars.iter().map(|&bar| (bar, self.has_after(bar, mark))).collect();
            let on = !each.is_empty() && each.iter().all(|e| e.1);
            // (The last of its thread has nothing to set: the thread ends
            // there, so a cut or a stop comes to nothing in any file, and
            // there's nothing to go on to. What's set can still be taken
            // off.)
            let ends = |bar: &AfterBar| match mark {
                Mark::Jump | Mark::Run => bar.block_end,
                _ => bar.thread_end,
            };
            let offered = each.iter().any(|(bar, has)| *has || !ends(bar));
            let set = each
                .iter()
                .filter(|(_, has)| *has == on)
                .map(|&(bar, _)| match mark {
                    // (The next object's Trim Before: taken off there.)
                    Mark::Trim => match bar.next_cut {
                        Some(next) if on => (next, RowCommand::Before(false)),
                        _ => (bar.i, RowCommand::Trim(!on)),
                    },
                    Mark::Jump => (bar.i, RowCommand::Join((!on).then_some(Join::Jump))),
                    Mark::Run => (bar.i, RowCommand::Join((!on).then_some(Join::Run))),
                    _ => (bar.i, RowCommand::Stop(!on)),
                })
                .collect();
            AfterChoice { mark, label, on, set: offered.then_some(set) }
        })
    }

    /// Whether what `mark` stands for is set after `bar`'s object.
    fn has_after(&self, bar: AfterBar, mark: Mark) -> bool {
        let pr = &self.ed.doc.shapes[bar.i].params;
        let join = if bar.routed { Some(Join::Run) } else { pr.join };
        match mark {
            Mark::Trim => pr.trim == Some(true) || bar.next_cut.is_some(),
            Mark::Jump => join == Some(Join::Jump),
            Mark::Run => join == Some(Join::Run),
            _ => pr.stop == Some(true),
        }
    }

    /// What's sewn after object `i`, and what's set there.
    fn after_bar_of(&mut self, i: usize, cuts: &PlannedAfter, any_route: bool) -> AfterBar {
        let routed = any_route && self.routed_next(i).is_some();
        let shapes = &self.ed.doc.shapes;
        let (pr, uid) = (&shapes[i].params, shapes[i].uid);
        let own = pr.trim == Some(true) || pr.stop == Some(true) || routed || pr.join.is_some();
        // A cut that's asked for before the object sewn next (its Trim
        // Before): the same cut, shown here, where the thread is cut.
        // Whose it is, is that object's to say.
        let next_cut = cuts
            .cut_by
            .get(&uid)
            .and_then(|next| shapes.iter().position(|s| s.uid == *next))
            .filter(|&j| shapes[j].params.trim_before == Some(true))
            .filter(|_| !own);
        let block_end = cuts.change.contains_key(&uid) || cuts.end == Some(uid);
        // (Its block ends there for its own stop, with more of the same
        // thread after it: that's not the thread's end.)
        let stopped = pr.stop == Some(true) && cuts.change.get(&uid) == Some(&shapes[i].color);
        AfterBar {
            i,
            next_cut,
            routed,
            own,
            block_end,
            thread_end: block_end && !stopped,
            // Set by the person: blue. An agent's: as ZigZag's own (it's
            // the automatic choice made for them), as quiet as the count
            // beside it.
            by_agent: shapes[next_cut.unwrap_or(i)].params.agent_set == Some(true),
        }
    }

    /// [`Self::after_bar_of`] each of `of` that's stitched, in the order
    /// they're listed.
    fn after_bars(&mut self, of: &[usize]) -> Vec<AfterBar> {
        let cuts = self.planned_after();
        let any_route = self.ed.doc.shapes.iter().any(|s| s.params.via.is_some());
        let mut of = of.to_vec();
        of.sort_unstable();
        of.retain(|&i| self.ed.doc.shapes.get(i).is_some_and(|s| s.params.kind != Some(Kind::Skip) && !s.params.hidden()));
        of.into_iter().map(|i| self.after_bar_of(i, &cuts, any_route)).collect()
    }

    /// [`Self::after_choices`] as a small bar of buttons under a row's mark
    /// (as the canvas's bar under a selection): each named when pointed at,
    /// those set lit. What was clicked.
    fn after_bar(&self, ui: &mut egui::Ui, bars: &[AfterBar]) -> Option<Vec<(usize, RowCommand)>> {
        let p = pal_ui(ui);
        let mut command = None;
        let by_agent = bars.iter().all(|b| b.by_agent);
        // The buttons' size and the room between them, and how far in from a
        // button's edge its mark begins.
        const BUTTON: f32 = 26.0;
        const GAP: f32 = 4.0;
        const INK: f32 = 7.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        // Set for several at once: how many, as a heading over the buttons
        // (as over a menu's rows), in line with the first one's mark.
        if bars.len() > 1 {
            let wide = 4.0 * BUTTON + 3.0 * GAP;
            let (head, _) = ui.allocate_exact_size(Vec2::new(wide, 24.0), Sense::hover());
            let inside = head.shrink2(Vec2::new(INK, 0.0));
            let mut line = ui.new_child(
                egui::UiBuilder::new().max_rect(inside).layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let words = trn!("{n} object", "{n} objects", n = bars.len());
            line.add(egui::Label::new(egui::RichText::new(words).size(11.0).color(p.secondary)).truncate());
            ui.painter().hline(inside.x_range(), head.bottom(), Stroke::new(1.0, p.separator));
            ui.add_space(GAP);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for AfterChoice { mark, label, on, set } in self.after_choices(bars) {
                let Some(choose) = set else {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::hover());
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, false, label)
                    });
                    paint_mark(ui.painter(), r, mark, p.tertiary);
                    resp.on_hover_text(nothing_after());
                    continue;
                };
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, on, label)
                });
                if on {
                    ui.painter().rect_filled(r, 6.0, p.pressed);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 6.0, p.hover);
                }
                let ink = if on && !by_agent {
                    p.accent
                } else if on || resp.hovered() {
                    p.text
                } else {
                    p.secondary
                };
                paint_mark(ui.painter(), r, mark, ink);
                if resp.on_hover_text(label).clicked() {
                    command = Some(choose);
                }
            }
        });
        command
    }

    /// A row's stitch types, as a small bar, for the objects `of`: the
    /// first few that any of them can have, in the order they're kept in
    /// (the one in use always among them), and the rest under "…" (`more`
    /// keeps whether they're showing). The one picked: as in the Stitch
    /// panel, the one in use turns their stitching off.
    fn kind_bar(&self, ui: &mut egui::Ui, of: &[usize], more: egui::Id) -> Option<Kind> {
        const FEW: usize = 4;
        let shapes = || of.iter().filter_map(|&i| self.ed.doc.shapes.get(i));
        let kind = zigzag::editor::objects::shown_kind;
        let first = shapes().next().map(kind)?;
        let current = shapes().all(|s| kind(s) == first).then_some(first);
        let filled = shapes().any(|s| matches!(s.geometry, Geometry::Fill { .. }));
        let can: Vec<Vec<Kind>> = shapes().map(allowed_kinds).collect();
        let kinds: Vec<Kind> = in_order(&ALL_KINDS, &self.dock.stitch_order)
            .into_iter()
            .chain([Kind::Photo])
            .filter(|k| *k != Kind::Skip && can.iter().any(|c| c.contains(k)))
            .collect();
        let all = ui.data(|d| d.get_temp::<bool>(more)).unwrap_or(false);
        // (None put away where that would be only one, in "…"'s place.)
        let folds = kinds.len() > FEW + 1;
        let shown: Vec<Kind> = match kinds.iter().position(|&k| Some(k) == current) {
            _ if all || !folds => kinds.clone(),
            Some(at) if at >= FEW => {
                kinds[..FEW - 1].iter().copied().chain([kinds[at]]).collect()
            }
            _ => kinds[..FEW].to_vec(),
        };
        let mut picked = None;
        let tiles: Vec<Option<Kind>> =
            shown.into_iter().map(Some).chain(folds.then_some(None)).collect();
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for row in tiles.chunks(FEW + 1) {
            ui.horizontal(|ui| {
                for &k in row {
                    let Some(k) = k else {
                        let (icon, label) = if all {
                            (Icon::ChevronLeft, tr("Fewer Stitch Types"))
                        } else {
                            (Icon::More, tr("More Stitch Types"))
                        };
                        if icon_button(ui, icon, label, false, theme::PANEL_ICON).clicked() {
                            ui.data_mut(|d| d.insert_temp(more, !all));
                        }
                        continue;
                    };
                    let on = current == Some(k);
                    let mut r = kind_choice(ui, k, on);
                    if on {
                        r = r.on_hover_ui(|ui| {
                            ui.strong(kind_label(k));
                            ui.label(tr("Click again to turn its stitching off."));
                        });
                    } else {
                        r = r.on_hover_text(kind_help(k, filled));
                    }
                    if r.clicked() {
                        picked = Some(if on { Kind::Skip } else { k });
                    }
                }
            });
        }
        picked
    }

    /// A Compact row's menu (its ⋮, a right-click or a finger held on it):
    /// first what the row itself has no room for, for the layers `of` (its
    /// own, or the selection it's in), then the selection's. `rename`: the
    /// object or group of this row. `bars`: what the thread does after it,
    /// or after each of the selection it's in.
    /// Hidden or locked layers can be shown or unlocked here.
    fn row_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        of: &[usize],
        rename: Option<RenameOf>,
        bars: &[AfterBar],
    ) -> Option<Vec<(usize, RowCommand)>> {
        use crate::flyout::{RowIcon, menu_heading, menu_row, menu_separator};
        ui.spacing_mut().item_spacing.y = 0.0;
        for (flag, set, unset, set_icon, unset_icon) in [
            (Flag::Hide, tr("Hide"), tr("Show"), Icon::EyeOff, Icon::Eye),
            (Flag::Lock, tr("Lock"), tr("Unlock"), Icon::Lock, Icon::Lock),
        ] {
            let on = self.flagged(of, flag);
            let (label, icon) = if on { (unset, unset_icon) } else { (set, set_icon) };
            if menu_row(ui, RowIcon::Icon(icon), label, "", false, true).clicked() {
                self.set_flag(of, flag, !on);
                ui.close();
            }
        }
        let mut command = None;
        let choices = self.after_choices(bars);
        if choices.iter().any(|c| c.set.is_some()) {
            menu_separator(ui);
            menu_heading(ui, if bars.len() > 1 { tr("After each object") } else { tr("After this object") });
            for AfterChoice { mark, label, on, set: choose } in choices {
                let row = menu_row(ui, RowIcon::Mark(mark), label, "", on, choose.is_some());
                match choose {
                    Some(choose) if row.clicked() => {
                        command = Some(choose);
                        ui.close();
                    }
                    Some(_) => {}
                    None => {
                        row.on_hover_text(nothing_after());
                    }
                }
            }
        }
        if of.iter().any(|&i| self.free(i)) {
            menu_separator(ui);
            self.object_menu_items(ui, rename);
        } else if let Some(target) = rename {
            self.rename_row(ui, target);
        }
        command
    }

    fn rename_row(&mut self, ui: &mut egui::Ui, target: RenameOf) {
        use crate::flyout::{RowIcon, menu_row};
        if menu_row(ui, RowIcon::Icon(Icon::Pencil), tr("Rename"), "", false, true).clicked() {
            self.start_rename_of(target);
            ui.close();
        }
    }

    pub(crate) fn object_menu_items(&mut self, ui: &mut egui::Ui, row: Option<RenameOf>) {
        use crate::commands::Action as A;
        use crate::flyout::{RowIcon, menu_heading, menu_row, menu_separator};
        let Some(i) = self.sel_index() else {
            if let Some(target) = row {
                self.rename_row(ui, target);
            } else {
                ui.label(tr("Nothing selected"));
            }
            return;
        };
        ui.set_min_width(240.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        // Stitch types, each with its icon; a square beside the current one.
        menu_heading(ui, tr("Stitch Type"));
        let current = zigzag::editor::objects::shown_kind(&self.ed.doc.shapes[i]);
        for k in allowed_kinds(&self.ed.doc.shapes[i]) {
            if menu_row(ui, RowIcon::Kind(k), kind_label(k), "", current == k, true).clicked() {
                self.set_kind_selected(k);
                ui.close();
            }
        }
        menu_separator(ui);
        self.action_row(
            ui,
            A::Duplicate,
            tr("Duplicate"),
            RowIcon::Icon(Icon::Duplicate),
        );
        self.action_row(ui, A::Copy, tr("Copy"), RowIcon::None);
        self.action_row(ui, A::Paste, tr("Paste"), RowIcon::None);
        menu_separator(ui);
        self.action_row(ui, A::Group, tr("Group"), RowIcon::None);
        self.action_row(ui, A::Ungroup, tr("Ungroup"), RowIcon::None);
        // Show the keyboard shortcut only when it would rename this row.
        if let Some(target) = row.filter(|t| self.rename_target().as_ref() != Some(t)) {
            self.rename_row(ui, target);
        } else {
            self.action_row(ui, A::Rename, tr("Rename"), RowIcon::Icon(Icon::Pencil));
        }
        menu_separator(ui);
        self.action_row(ui, A::FlipH, tr("Flip Horizontal"), RowIcon::Icon(Icon::FlipH));
        self.action_row(ui, A::FlipV, tr("Flip Vertical"), RowIcon::Icon(Icon::FlipV));
        // The arrows point where it goes in the Layers list.
        let (last, first) = if self.layers_sewn() {
            (Icon::ArrowDown, Icon::ArrowUp)
        } else {
            (Icon::ArrowUp, Icon::ArrowDown)
        };
        self.action_row(ui, A::BringToFront, tr("Sew Last"), RowIcon::Icon(last));
        self.action_row(ui, A::SendToBack, tr("Sew First"), RowIcon::Icon(first));
        // Re-read the active selection in case an action above reordered or
        // changed the document.
        let Some(i) = self.sel_index() else {
            return;
        };
        // One path drawing several shapes: offer to split it up.
        let compound = match &self.ed.doc.shapes[i].geometry {
            zigzag::svg::Geometry::Fill { rings, .. } => rings.len() > 1,
            zigzag::svg::Geometry::Stroke { lines, .. } => lines.len() > 1,
        };
        let release = compound && self.ed.doc.lettering(i).is_none();
        let merge = self.action_enabled(A::MergeRuns);
        if release || merge {
            menu_separator(ui);
            if release
                && self.action_row(
                    ui,
                    A::ReleaseCompound,
                    tr("Release Compound Path"),
                    RowIcon::None,
                )
            {
                return;
            }
            if merge
                && self.action_row(ui, A::MergeRuns, tr("Merge Run Segments"), RowIcon::None)
            {
                return;
            }
        }
        // Its stitches, one by one; and, once they've been edited, the way
        // back to the ones its shape and settings give it.
        let edit_stitches = self.can_edit_stitches();
        let discard_stitches = self.has_stitch_edits();
        if edit_stitches || discard_stitches {
            menu_separator(ui);
            if edit_stitches
                && self.action_row(ui, A::EditStitches, tr("Edit Stitches"), RowIcon::None)
            {
                return;
            }
            if discard_stitches
                && self.action_row(
                    ui,
                    A::DiscardStitchEdits,
                    tr("Discard Stitch Edits"),
                    RowIcon::None,
                )
            {
                return;
            }
        }
        if self.ed.doc.shapes[i].outline || self.outline_index(i).is_some() {
            if self.action_row(ui, A::DetachOutline, tr("Detach Outline"), RowIcon::None) {
                return;
            }
        }
        // A filled shape with no outline yet: offer one.
        if self.can_outline(i) {
            menu_separator(ui);
            if self.action_row(
                ui,
                A::AddOutline,
                tr("Add Outline"),
                RowIcon::Icon(Icon::AddOutline),
            ) {
                return;
            }
        } else if self.outline_index(i).is_some() {
            menu_separator(ui);
            if self.action_row(
                ui,
                A::RemoveOutline,
                tr("Remove Outline"),
                RowIcon::Icon(Icon::NoOutline),
            ) {
                return;
            }
        }
        menu_separator(ui);
        if menu_row(ui, RowIcon::Icon(Icon::Close), tr("Delete"), "", false, true).clicked() {
            self.delete_selection();
            ui.close();
        }
    }

    /// The design's issues, a list scrolling within `max_h`: each one's
    /// object (point at it to ring it on the canvas, click it to select it
    /// and bring it into view), what's wrong, and the limit it was
    /// found by, and a link to its page in the guide; dividers between.
    /// (Those hidden with the menu's Hide All aren't listed.)
    pub(crate) fn issues_body(&mut self, ui: &mut egui::Ui, max_h: f32) {
        let p = pal_ui(ui);
        let hidden = if self.dock_ui.show_hidden { self.ed.ignored.clone() } else { Vec::new() };
        if self.ed.issues.is_empty() && hidden.is_empty() {
            let mut show = false;
            egui::Frame::new().inner_margin(ISSUE_PAD).show(ui, |ui| {
                if self.ed.ignored.is_empty() {
                    caption(ui, tr("No problems found."));
                } else {
                    // (Where the ignored ones went, and the way back to them.)
                    ui.horizontal_wrapped(|ui| {
                        caption(ui, trn!("No problems found ({n} ignored).", "No problems found ({n} ignored).", n = self.ed.ignored.len()));
                        show = ui
                            .link(egui::RichText::new(tr("Show")).size(11.5))
                            .on_hover_text(tr("List the issues ignored in this design too, greyed, each with Restore"))
                            .clicked();
                    });
                }
            });
            if show {
                self.dock_ui.show_hidden = true;
            }
            return;
        }
        let mut pick = None;
        let mut to_limits = false;
        let mut guide: Option<&'static str> = None;
        let mut act: Option<(usize, crate::issue_spot::IssueAct)> = None;
        // (Those hidden, when they're shown: after the rest, greyed, each
        // with Restore in place of its fixes.)
        let listed = self.ed.issues.len();
        let mut unhide = None;
        let mut hide = None;
        let mut rows = self.ed.issues.clone();
        rows.extend(hidden);
        let can_ask = self.can_ask_agent(ui.ctx());
        let busy = self.agent.running() || self.dock_ui.auto_fixing.is_some();
        // (What Fix All just did, and that the rest are left to choose for:
        // its button goes once there's nothing more it can fix.)
        if let Some((tab, rev, said)) = &self.dock_ui.fix_said
            && *tab == self.session.rec
            && *rev == self.ed.doc.rev()
            && self.dock_ui.auto_fixing.is_none()
        {
            egui::Frame::new().inner_margin(ISSUE_PAD).show(ui, |ui| {
                ui.set_width(ui.available_width());
                caption(ui, said);
            });
            divider(ui);
        }
        let list = egui::ScrollArea::vertical()
            .id_salt("issues")
            .max_height(max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (k, issue) in rows.iter().enumerate() {
                    if k > 0 {
                        divider(ui);
                    }
                    let (c, icon) = match issue.level {
                        Level::Error => (p.error, Icon::Warning),
                        Level::Warning => (p.warning, Icon::Warning),
                        Level::Info => (p.secondary, Icon::Info),
                    };
                    let is_hidden = k >= listed;
                    let stitches = self.issue_stitches(issue);
                    let (c, name_c, text_c) = if is_hidden { (p.tertiary, p.secondary, p.tertiary) } else { (c, p.text, p.secondary) };
                    use crate::issue_spot::IssueAct;
                    // The whole row shows its issue: a wash under it when
                    // pointed at (painted once its size is known). Its
                    // buttons are drawn on it, and take their own clicks.
                    let wash = ui.painter().add(egui::Shape::Noop);
                    let limit = zigzag::checks::limit_for(issue);
                    let page = zigzag::checks::guide_for(issue);
                    let fixes = if is_hidden { Vec::new() } else { self.issue_fixes(issue) };
                    let name = issue
                        .shape
                        .and_then(|i| self.ed.names.get(i).cloned())
                        .unwrap_or_else(|| tr("Design").to_string());
                    let agent = self.agent.kind.name();
                    let row = ui.scope_builder(
                        egui::UiBuilder::new().id_salt(("issue", k)).sense(Sense::click()),
                        |ui| {
                            egui::Frame::new().inner_margin(ISSUE_PAD).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = theme::space::S;
                                    // (As tall as the name's line, whose
                                    // icons set its height: in line with
                                    // the name.)
                                    const LINE: f32 = 20.0;
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(theme::STATUS_ICON, LINE), Sense::hover());
                                    icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(theme::STATUS_ICON)), icon, c);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = theme::space::XS;
                                        // Whose it is, and at the line's end
                                        // what else there is to do about it,
                                        // as icons: see it, ask the agent,
                                        // read about it, move its limit.
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(egui::RichText::new(&name).size(12.5).color(name_c))
                                                    .selectable(false)
                                                    .truncate(),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                const ICON: f32 = 20.0;
                                                if let Some(f) = limit {
                                                    let v = (f.get)(&self.prefs.limits);
                                                    let said = match f.unit {
                                                        None => format!("{} {}", crate::units::field_text(v), crate::units::current().suffix()),
                                                        Some(unit) => format!("{v:.0} {unit}"),
                                                    };
                                                    let r = crate::theme::icon_control(ui, Icon::ViewOptions, tr("Adjust Limit"), false, ICON).on_hover_text(tr!(
                                                        "{name}: {value}. Change where the checks draw the line, in Settings › Checks",
                                                        name = tr(f.label),
                                                        value = said
                                                    ));
                                                    if r.clicked() {
                                                        to_limits = true;
                                                    }
                                                }
                                                if let Some(page) = page {
                                                    let r = crate::theme::icon_control(ui, Icon::Book, tr("About Issue"), false, ICON)
                                                        .on_hover_text(tr("What this is and how to fix it, on zigzag.diy"));
                                                    if r.clicked() {
                                                        guide = Some(page);
                                                    }
                                                }
                                                if can_ask && !is_hidden {
                                                    let r = ui
                                                        .add_enabled_ui(!busy, |ui| {
                                                            theme::icon_control(ui, Icon::Sparkle, &tr!("Ask {agent}", agent = agent), false, ICON)
                                                        })
                                                        .inner
                                                        .on_hover_text(tr!("Ask {agent} to fix this in the design", agent = agent));
                                                    if r.clicked() {
                                                        act = Some((k, IssueAct::Ask));
                                                    }
                                                }
                                                let r = crate::theme::icon_control(ui, Icon::Eye, tr("View Issue"), false, ICON)
                                                    .on_hover_text(tr("Show it on the canvas: what's wrong lit up, the rest faded back"));
                                                if r.clicked() {
                                                    act = Some((k, IssueAct::View));
                                                }
                                            });
                                        });
                                        if let Some(range) = &stitches {
                                            ui.add(egui::Label::new(egui::RichText::new(range)
                                                .font(theme::semibold(12.0)).color(p.accent)).selectable(false));
                                        }
                                        ui.add(
                                            egui::Label::new(egui::RichText::new(zigzag::checks::display_message(&issue.message)).size(12.0).color(text_c))
                                                .wrap()
                                                .selectable(false),
                                        );
                                        // Each way of fixing it, the usual
                                        // one first, on one line.
                                        if is_hidden {
                                            ui.add_space(6.0);
                                            ui.spacing_mut().button_padding = Vec2::new(9.0, 2.0);
                                            if crate::issue_spot::pill(ui, tr("Restore"), 11.5, p.text, p.hover, !busy).on_hover_text(tr("List this issue again")).clicked() {
                                                unhide = Some(k);
                                            }
                                        }
                                        // Each way of fixing it, then Ignore,
                                        // for one it's fine as it is.
                                        if !is_hidden {
                                            ui.add_space(6.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::new(theme::space::S, theme::space::XS);
                                                ui.spacing_mut().button_padding = Vec2::new(9.0, 2.0);
                                                for (n, (fix, what)) in fixes.iter().enumerate() {
                                                    let main = n == 0 && crate::issue_spot::automatic_fix(issue, &fixes).is_some();
                                                    let (fg, fill) = if main { (p.on_accent(), p.accent) } else { (p.text, p.hover) };
                                                    if crate::issue_spot::pill(ui, &crate::issue_spot::fix_label(*fix), 11.5, fg, fill, !busy).on_hover_text(what).clicked() {
                                                        act = Some((k, IssueAct::Fix(*fix)));
                                                    }
                                                }
                                                if crate::issue_spot::pill(ui, tr("Ignore"), 11.5, p.secondary, p.hover, !busy)
                                                    .on_hover_text(tr("Ignore this issue, in this design: Fix Issues and agents leave it alone"))
                                                    .clicked()
                                                {
                                                    hide = Some(k);
                                                }
                                            });
                                        }
                                    });
                                });
                            });
                        },
                    );
                    let r = row.response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Issue: {name}", name = name)));
                    if r.clicked() {
                        pick = Some(k);
                    }
                    if stitches.is_some() {
                        ui.painter().set(wash, egui::Shape::rect_filled(r.rect, 0.0, p.accent.gamma_multiply(0.09)));
                    }
                    if r.contains_pointer() {
                        ui.painter().set(wash, egui::Shape::rect_filled(r.rect, 0.0, p.hover));
                        self.dock_ui.issue_hovered = Some(issue.clone());
                    }
                }
            });
        // (A list is as tall as its issues were the frame before: when they
        // change, or it's first shown, it's a frame short of them, the last
        // line cut off at the foot. Drawn again at once, at its size.)
        if list.content_size.y.min(max_h) > list.inner_rect.height() + 0.5 {
            ui.ctx().request_repaint();
        }
        if to_limits {
            self.open_settings(crate::settings::Section::Checks);
        }
        if let Some(k) = unhide {
            self.restore_issues(std::slice::from_ref(&rows[k]));
            return;
        }
        if let Some(k) = hide {
            self.ignore_issues(std::slice::from_ref(&rows[k]));
            return;
        }
        if let Some(page) = guide {
            crate::agent::open_web(ui.ctx(), &zigzag::checks::guide_url_in(page, zigzag::i18n::language()));
        } else if let Some((k, a)) = act {
            self.issue_act(ui.ctx(), &rows[k], a);
        } else if let Some(k) = pick {
            self.show_issue(&rows[k]);
        }
    }

    // ------------------------------------------------------------ right dock

    /// What the Stitch panel's header shows: the selection and its stitches.
    /// Whether what's selected has several stitch types (see
    /// `stitch_body`, which has no settings for those).
    fn several_kinds(&self) -> bool {
        if self.sel_indices().len() < 2 {
            return false;
        }
        let kind = |i: usize| self.ed.doc.shapes[i].params.stitch_style();
        let of = self.subjects();
        of.iter().any(|&i| kind(i) != kind(of[0]))
    }

    pub(crate) fn stitch_header(&self) -> Option<(String, String)> {
        let i = self.sel_index()?;
        let mut sel = self.sel_indices();
        let count = sel.len();
        let what = if count > 1 {
            sel.sort_unstable();
            match self.ed.doc.shapes[i]
                .groups
                .iter()
                // (The group, or the run of it that Layers lists as one.)
                .find(|g| self.group_members(g) == sel || self.group_run(g, i) == sel)
            {
                Some(g) => trn!(
                    "{group} · {n} object",
                    "{group} · {n} objects",
                    n = count,
                    group = self.group_label(g)
                ),
                None => trn!("{n} object", "{n} objects", n = count),
            }
        } else {
            self.ed.names.get(i).cloned().unwrap_or_default()
        };
        // (A shape selected with its own outline is the shape.)
        let subjects = self.subjects();
        let what = match self.outline_only(&subjects) {
            Some(o) => {
                sel = vec![o];
                self.ed.names.get(o).cloned().unwrap_or_default()
            }
            None if count > 1 && subjects.len() == 1 => self.ed.names.get(subjects[0]).cloned().unwrap_or_default(),
            _ => what,
        };
        // A single needle is numbered in the whole stitch-out. Otherwise
        // the count belongs to the selected objects, as in Layers.
        let count = match self.ws.picked_stitch(&self.ed) {
            Some(at) => {
                let total = self.ed.design.stitch_count();
                trn!(
                    "{at} of {count} stitch",
                    "{at} of {count} stitches",
                    n = total,
                    at = fmt_int(at),
                    count = fmt_int(total)
                )
            }
            None => {
                let stitches: usize = sel.iter()
                    .map(|&j| self.ed.design.per_shape.get(j).copied().unwrap_or(0))
                    .sum();
                trn!("{count} stitch", "{count} stitches", n = stitches, count = fmt_int(stitches))
            }
        };
        Some((what, count))
    }

    fn stitch_body(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = theme::space::S;
        let p = pal_ui(ui);
        let subjects = self.stitch_subjects();
        let Some(&i) = subjects.first() else {
            let collapse = self.dock.stitch_types_collapse;
            stitch_type_guide(ui, collapse, &mut self.dock.stitch_order);
            return;
        };
        let selected = self.sel_indices();
        if let Some((index, id)) = selected.iter()
            .find_map(|&j| Some((j, self.ed.doc.trace_id(j)?.to_owned())))
        {
            let single = selected.iter().all(|&j| self.ed.doc.trace_id(j) == Some(&id));
            let photo = self.ed.doc.shapes[index].photo.is_some();
            if single {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Edit Trace")).clicked() {
                        self.edit_trace(index);
                    }
                    if ui.button(tr("Convert to Stitches")).clicked() {
                        self.convert_trace(&id);
                    }
                });
                if !photo {
                    theme::caption(ui, crate::app::live_trace_hint());
                }
            } else {
                theme::caption(ui, tr("Convert to Stitches"));
            }
            if !single || !photo || self.ed.doc.trace_id(index).is_none() {
                return;
            }
        }
        // (The step of an appliqué broken apart that every one selected
        // sews, when they all sew the same one; `None` for mixed.)
        let steps_alike = {
            let first = self.ed.doc.shapes[i].params.step;
            subjects.iter().all(|&j| self.ed.doc.shapes[j].params.step == first).then_some(first)
        };
        let count = subjects.len();
        let shown_kind = |j: usize| zigzag::editor::objects::shown_kind(&self.ed.doc.shapes[j]);
        let current = shown_kind(i);
        // (All selected sewn the same way: then clicking it again turns them
        // off. Mixed, none is the one in use, and any of them makes all
        // those that can be sewn so this type.)
        let all_current = subjects
            .iter()
            .all(|&j| shown_kind(j) == current);
        // The stitch type: the main decision for every object. For multi-
        // selection, count how many selected objects can take each kind.
        let n_fills = subjects
            .iter()
            .filter(|&&j| matches!(self.ed.doc.shapes[j].geometry, Geometry::Fill { .. }))
            .count();
        // (Only what was brought in as a photo can be one: it has the picture.)
        let n_photos = subjects.iter().filter(|&&j| self.ed.doc.shapes[j].photo.is_some()).count();
        let photo_sewn = subjects.iter().any(|&j| {
            let s = &self.ed.doc.shapes[j];
            s.photo.is_some() && s.params.kind == Some(Kind::Photo)
        });
        // A pair of open lines can become a ripple. Put it in the
        // otherwise unavailable Contour slot, both before and after joining.
        let rail_ripple = all_current && current == Kind::Ripple;
        let make_ripple = !rail_ripple && self.ed.doc.can_make_ripple(&subjects);
        let takes = |k: Kind| match k {
            Kind::Satin | Kind::Run | Kind::Blanket | Kind::Couching | Kind::Manual | Kind::Skip => count,
            Kind::Photo => n_photos,
            Kind::Ripple if make_ripple || rail_ripple => count,
            _ => n_fills,
        };
        let filled = matches!(self.ed.doc.shapes[i].geometry, Geometry::Fill { .. });
        let on_its_line = crate::app::satin_on_its_line(&self.ed.doc.shapes[i]);
        let mut kind_clicked = None;
        let how = self.advanced_rows("stitch");
        let fewer_kinds = self.prefs.compact && how == (Advanced::Folded { open: false });
        // Tiles in four even columns that fill the width; three in a
        // narrow panel, so each name has room.
        let gap = theme::space::XS;
        let cols = if theme::narrow(ui) { 3 } else { 4 };
        let tile_w = ((ui.available_width() - (cols - 1) as f32 * gap) / cols as f32).floor();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            // (Every type, always in the same place: the ones this object
            // can't take are dimmed, and say why.)
            // (In the order the row has them, as dragged there. No tile for
            // Off: the stitch type in use, clicked again, turns it off.)
            // (And, last, a photo's own: only where there's one selected.)
            let kinds: Vec<Kind> =
                crate::widgets::in_order(&crate::widgets::ALL_KINDS, &self.dock.stitch_order)
                    .into_iter()
                    .filter(|&k| k != Kind::Skip)
                    .map(|k| if k == Kind::Contour && (make_ripple || rail_ripple) { Kind::Ripple } else { k })
                    .chain((n_photos > 0).then_some(Kind::Photo))
                    .collect();
            // (In the Compact layout, the first two rows of them until More's
            // clicked, the one in use in the last place if it's past it.)
            // (Mixed, the last place is for what says so.)
            let few = if fewer_kinds { 2 * cols } else { kinds.len() };
            let mut shown: Vec<Option<Kind>> = match kinds.iter().position(|&k| k == current) {
                _ if !all_current && fewer_kinds => kinds[..few - 1].iter().copied().map(Some).collect(),
                Some(at) if at >= few => {
                    kinds[..few - 1].iter().copied().chain([current]).map(Some).collect()
                }
                _ => kinds[..few.min(kinds.len())].iter().copied().map(Some).collect(),
            };
            if !all_current {
                shown.push(None);
            }
            for row in shown.chunks(cols) {
                ui.horizontal(|ui| {
                    for &k in row {
                        let Some(k) = k else {
                            crate::widgets::several_kinds_tile(ui, tile_w, 52.0).on_hover_text(tr(
                                "The selected objects have different stitch types. Pick one to use it for all of them.",
                            ));
                            continue;
                        };
                        let n = takes(k);
                        if n == 0 {
                            kind_tile(ui, k, false, false, tile_w, 52.0)
                                .on_hover_text(crate::widgets::kind_unavailable(k));
                        } else {
                            let on = all_current && k == current;
                            let r = kind_tile(ui, k, on, true, tile_w, 52.0);
                            let r = if k == Kind::Ripple && make_ripple && count == 2 {
                                r.on_hover_text(tr("Join both lines into one path using the first thread."))
                            } else if on {
                                r.on_hover_text(format!(
                                    "{}\n{}",
                                    kind_help(k, filled),
                                    tr("Click again to turn its stitching off.")
                                ))
                            } else if n < count {
                                r.on_hover_text(format!(
                                    "{}\n{}",
                                    kind_help(k, filled),
                                    tr!(
                                        "{n} of the {count} selected can have this stitch type.",
                                        n = n,
                                        count = count
                                    )
                                ))
                            } else {
                                r.on_hover_text(kind_help(k, filled))
                            };
                            // (What picking it does to a photo, before it's picked.)
                            let r = if k == Kind::Manual && photo_sewn {
                                r.on_hover_text(tr(
                                    "A photo becomes its needle points, to edit one by one: it's no longer sewn again from its picture.",
                                ))
                            } else {
                                r
                            };
                            if r.clicked() {
                                kind_clicked = Some(if on { Kind::Skip } else { k });
                            }
                        }
                    }
                });
            }
        });
        if all_current && current == Kind::Skip {
            caption(ui, tr("Off: not stitched. Pick a stitch type to stitch it."));
        }
        // A satin that's sewn as a fill (too wide, say) says so here, by the
        // type it's set to, not down among the other notes. (Under its Shape
        // and Direction rows, where it has them: a border has none of it,
        // and a row clicked stays where it is.)
        let satin_said = (all_current && current == Kind::Satin).then(|| self.satin_said(i, count));
        let shape_row = filled && {
            let s = &self.ed.doc.shapes[i];
            s.satin_guides.is_none() || !s.params.is_border()
        };
        if let Some(said) = satin_said.as_ref().filter(|_| !shape_row)
            && said.show(ui)
        {
            self.narrow_to_satin_selected();
            return;
        }
        if let Some(k) = kind_clicked {
            if k == Kind::Ripple && make_ripple {
                self.ripple_selected();
            } else {
                self.set_kind_selected(k);
            }
            return;
        }
        // Mixed, they've no settings in common: a fill's spacing is between
        // its rows, a blanket stitch's between its prongs. (There are more
        // types to pick from, in the Compact layout.) What the thread does
        // between them is the same whatever their types.
        // (Not of those that aren't stitched: no thread comes to them.)
        let sewn: Vec<usize> = subjects
            .iter()
            .copied()
            .filter(|&j| self.ed.doc.shapes[j].params.kind != Some(Kind::Skip))
            .collect();
        if !all_current {
            let left_out = if sewn.is_empty() { 0 } else { self.sewing_rows(ui, &sewn, how) };
            let more = self.prefs.compact
                || left_out > 0
                || (how == (Advanced::Folded { open: true }) && !sewn.is_empty());
            self.show_more(ui, "stitch", how, more);
            return;
        }
        // The thread color is picked from the swatch in the tool strip.
        let f = self.ed.doc.settings.fabric();
        // (An appliqué's step before its cover has no settings here: one
        // line under the stitch types, not two with nothing between.)
        let bare = current == Kind::Applique
            && steps_alike.flatten().is_some_and(|s| s != zigzag::params::AppliqueStep::Cover);
        if !bare {
            theme::section_break(ui);
        }

        if current == Kind::Motif && self.pattern_controls(ui, &subjects) {
            return;
        }
        // The remaining controls depend on how the pattern is sewn.
        let current = self.ed.doc.shapes[i].params.kind.unwrap_or(Kind::Fill);
        let default_width = design::default_satin_width(&self.ed.doc.shapes[i]);
        // Only a satin needs its width (worked out once, not every frame;
        // not at all while its text is being typed, when every keystroke
        // would mean finding the rails of every letter again; and not
        // before its stitches are planned: see `satin_info_shown`).
        let satin_width = if current == Kind::Satin
            && !self.typing_into(i)
            && self.ed.doc.shapes[i].stitches.is_none()
        {
            self.satin_info_shown(i)
                .map_or(default_width, |info| info.mean_width)
        } else if current == Kind::Satin {
            default_width
        } else {
            0.0
        };
        // (What the settings are of, for where their rows are.)
        let uids: Vec<usize> = subjects.iter().map(|&j| self.ed.doc.shapes[j].uid).collect();
        let of = (self.active_tab(), uids, current);
        let mut to_satin_direction = false;
        // What was chosen in the Row Shape menu.
        let mut laying: Option<RowsChoice> = None;
        // (Not looked for where it isn't shown.)
        let laid = if zigzag::editor::tools::select::sewn_at_an_angle(&self.ed.doc.shapes[i]) {
            let fills: Vec<usize> = std::iter::once(i)
                .chain(self.sewn_alike(i))
                .filter(|&j| zigzag::editor::tools::select::sewn_at_an_angle(&self.ed.doc.shapes[j]))
                .collect();
            self.laid_rows(ui, &fills)
        } else {
            Some(Laid::Straight)
        };
        // (Their angles as they were, to turn the lines of those whose
        // angle is set.)
        let angles_were: Vec<(usize, f64)> =
            subjects.iter().map(|&j| (j, self.ed.doc.shapes[j].params.fill_angle())).collect();
        let color_now = self.ed.doc.shapes[i].color;
        let mixed_threads = subjects.iter().any(|&j| self.ed.doc.shapes[j].color != color_now);
        let mut pick_thread = None;
        // (As it was, to tell what's changed for the rest of the selection.)
        let was = (count > 1).then(|| self.ed.doc.shapes[i].params.clone());
        // (The cloth each photo is for, as it was: its thread goes with it.)
        // (By uid: what's set of their sewing can put them in another order.)
        let cloths_were: Vec<(usize, bool)> = subjects
            .iter()
            .filter(|&&j| current == Kind::Photo && self.ed.doc.shapes[j].params.kind == Some(Kind::Photo))
            .map(|&j| (self.ed.doc.shapes[j].uid, self.ed.doc.shapes[j].params.dark == Some(true)))
            .collect();
        let mixed = {
            let shapes = &self.ed.doc.shapes;
            let rest: Vec<_> = subjects[1..].iter().map(|&j| &shapes[j]).collect();
            Mixed::of(&shapes[i], &rest, &f)
        };
        let guided_satin = self.ed.doc.shapes[i].satin_guides.is_some();
        // (Its stitch directions: one satin's at a time.)
        let directs = count == 1 && self.ws.selected_satin_guides(&self.ed) == Some(i);
        let suggested = directs.then(|| self.ws.suggested_satin_guides(&self.ed, i)).flatten();
        let stored = self.ed.doc.shapes[i].satin_guides.as_ref();
        let line_count = suggested.as_deref().or(stored).map_or(0, |g| g.angle_lines.len());
        let divided = stored.is_some_and(|g| !g.slice_lines.is_empty());
        let resettable = stored.is_some_and(|g| {
            divided || g.hide_joins || !g.angle_lines.is_empty() || g.unread.is_some() || g.invalid
        });
        let drawing = directs && self.ws.active_satin_guide_tool(&self.ed, i) == Some(false);
        let mut direction = None;
        let mut narrow = false;
        let mut satin = SatinControls {
            on_line: on_its_line && !mixed.has(Setting::Border),
            ..Default::default()
        };
        if current == Kind::Satin && (mixed.has(Setting::EdgeA) || mixed.has(Setting::EdgeB)) {
            let first = self.ed.doc.shapes[i].params.satin_edges() != [0.; 2];
            satin.mixed_edges = subjects[1..].iter().any(|&j| {
                (self.ed.doc.shapes[j].params.satin_edges() != [0.; 2]) != first
            });
        }
        // (A contour's own points: one object's at a time.)
        let placed = count == 1 && self.subjects().len() == 1;
        let middle = design::contour_middle(&self.ed.doc.shapes[i])
            .map(|at| design::contour_middle_from(&self.ed.doc.shapes[i], at));
        let bends = design::contour_bends(&self.ed.doc.shapes[i]);
        let joining = self.ws.view_tools.marker_pick == Some(crate::view_tools::Marker::Join);
        let mut place: Option<(crate::view_tools::Marker, bool)> = None;
        // (How far an appliqué is from the design it was put around.)
        let around = if current == Kind::Applique && steps_alike == Some(None) {
            self.ws.around_distances(&self.ed, &subjects)
        } else {
            Vec::new()
        };
        let mut distance = None;
        let pr = &mut self.ed.doc.shapes[i].params;
        let warnings = if matches!(current, Kind::Fill | Kind::Motif) && !mixed.has(Setting::Motif) {
            design::shape_motif(pr).map(|m| {
                zigzag::stitch::motif::warnings(&m, current == Kind::Fill, pr.fill_angle().to_radians())
            }).unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut preset = None;
        let details_id = ui.make_persistent_id(("fill-style-details", &of));
        let underlay_id = ui.make_persistent_id(("underlay-details", &of));
        let satin_id = ui.make_persistent_id(("satin-details", &of));
        if self.capture.is_some() && let Ok(show) = std::env::var("ZIGZAG_CAPTURE_SHOW")
        {
            satin.show_brushes = show == "satin-brushes";
            if satin.show_brushes {
                ui.data_mut(|d| d.insert_temp(satin_id.with("shape"), true));
            }
            satin.show_styles = show == "stitch-styles";
            satin.show_corners = show == "satin-corners";
            if matches!(show.as_str(), "stitch-details" | "satin-options" | "satin-corners" | "satin-edges" | "satin-edge-a" | "satin-edge-b") {
                ui.data_mut(|d| d.insert_temp(satin_id.with("stitch"), true));
            }
            satin.preview = match show.as_str() {
                "satin-edge-a" => Some(Setting::EdgeA),
                "satin-edge-b" => Some(Setting::EdgeB),
                _ => None,
            };
        }
        let mut rows = |fm: &mut Form| match current {
            Kind::Fill => {
                if fm.basic() {
                    motif_rows(fm, pr, &mixed, &warnings);
                    repeat_spacing(fm, pr, &mixed, &warnings);
                    only_pattern_row(fm, pr, &mixed);
                    // (Above, the pattern's settings; below, the fill's.)
                    if pr.motif.is_some() {
                        fm.divider();
                    }
                    laying = angle_row(fm, pr, &mixed, laid).or(laying.take());
                    motif_warning(fm, &warnings, WarningAt::Angle);
                }
                if fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        f.fill_spacing,
                        0.15..=0.8,
                        " mm",
                        0.01,
                        tr("Row spacing: smaller is denser"),
                    );
                }
                texture_rows(fm, pr, &mixed, &mut preset, details_id);
                if fm.advanced(pr.len.is_some() || pr.pattern_only() || mixed.has(Setting::Len)) {
                    // (A pattern's own needle points break up a row, and
                    // longer stitches between them show it better.)
                    let longest = if pr.motif.is_some() { defaults::PATTERN_LEN } else { 7.0 };
                    let usual = pr.usual_fill_len(&f);
                    set_row(
                        fm,
                        &mixed,
                        Setting::Len,
                        tr("Length"),
                        &mut pr.len,
                        usual,
                        1.5..=longest,
                        " mm",
                        0.1,
                        tr("Longest stitch in a row"),
                    );
                }
                if fm.advanced(pr.pull.is_some() || mixed.has(Setting::Pull)) {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Pull,
                        tr("Pull comp."),
                        &mut pr.pull,
                        f.fill_pull,
                        0.0..=0.6,
                        " mm",
                        0.05,
                        tr("Extends rows at the edges to counter fabric pulling in"),
                    );
                }
                // (A fill that fades sews none: no box to say it does.)
                if !pr.fill_opens() || mixed.has(Setting::Fade) {
                    underlay_rows(fm, &mixed, pr, &f, underlay_id, None);
                }
            }
            // The rows the Trace Image window brings a photo in with.
            Kind::Photo => {
                if fm.basic() {
                    let d = zigzag::photo::FlashOptions::default();
                    set_row(
                        fm,
                        &mixed,
                        Setting::Angle,
                        tr("Angle"),
                        &mut pr.angle,
                        d.angle,
                        -90.0..=90.0,
                        "°",
                        1.0,
                        tr("Which way the rows run across the picture"),
                    );
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        d.spacing_mm,
                        zigzag::photo::SPACING_MM,
                        " mm",
                        0.05,
                        tr("Closer rows show more of the picture, in more stitches"),
                    );
                    set_row(
                        fm,
                        &mixed,
                        Setting::Contrast,
                        tr("Contrast"),
                        &mut pr.contrast,
                        d.contrast,
                        -100.0..=100.0,
                        "",
                        1.0,
                        tr("Flatter or starker than the picture's own light and dark"),
                    );
                    fm.row(tr("Fabric"), |ui, _| {
                        let mut dark = pr.dark.unwrap_or(d.dark_fabric);
                        if mixed_choice(&mixed, Setting::Sews, |many| theme::segmented_of(
                            ui,
                            "photo-fabric",
                            &mut dark,
                            &[(false, tr("Light")), (true, tr("Dark"))], many)) {
                            pr.dark = Some(dark);
                        }
                    });
                    fm.wide(|ui| {
                        let mut gone = pr.no_background.unwrap_or(d.remove_background);
                        let many = mixed.has(Setting::Background);
                        if theme::check_of(ui, &mut gone, tr("Remove background"), many)
                            .on_hover_text(tr(
                                "Leaves the picture's plain surround, or what's see-through in it, bare: only its subject is sewn",
                            ))
                            .changed()
                        {
                            mixed.set(Setting::Background, true);
                            pr.no_background = Some(gone);
                        }
                    });
                    if pr.no_background == Some(true) && !mixed.has(Setting::Background) {
                        set_row(
                            fm,
                            &mixed,
                            Setting::Tolerance,
                            tr("Tolerance"),
                            &mut pr.tolerance,
                            d.background_tolerance,
                            0.0..=1.0,
                            "",
                            0.05,
                            tr("How much of the picture counts as its background: more, when it isn't quite plain"),
                        );
                    }
                }
            }
            Kind::Motif => {
                if fm.basic() {
                    motif_rows(fm, pr, &mixed, &warnings);
                    set_row(
                        fm,
                        &mixed,
                        Setting::Len,
                        tr("Stitch length"),
                        &mut pr.len,
                        f.run_len,
                        1.0..=5.0,
                        " mm",
                        0.1,
                        tr("Longest stitch along the motif"),
                    );
                    repeat_spacing(fm, pr, &mixed, &warnings);
                }
            }
            Kind::Satin => {
                if fm.basic() {
                    // (Column or Border first: what's only a column's is
                    // under it, so choosing one doesn't move it. One with
                    // directions of its own is a column till they're reset:
                    // the row stays, dimmed, so Add Line doesn't move.)
                    if shape_row {
                        satin_shape_rows(
                            fm,
                            pr,
                            &mixed,
                            satin_id.with("shape"),
                            default_width,
                            (satin.show_brushes, guided_satin),
                        );
                    }
                    if directs {
                        fm.row(tr("Direction"), |ui, _| {
                            // Keep Add Line in the same spot on every press. The
                            // adjacent Angle tool places one at the pointer.
                            let add = ui.button(tr("Add Line")).on_hover_text(tr(
                                "Add a direction in the widest gap. Drag an end to tilt the line or its middle to move it.",
                            ));
                            if add.clicked() {
                                direction = Some(true);
                            }
                            let tip = tr("Click the satin to place a line or drag across it to set the angle (G)");
                            if icon_button(ui, Icon::Angle, tip, drawing, 22.0).clicked() {
                                to_satin_direction = true;
                            }
                            if resettable {
                                let (reset, tip) = if divided {
                                    (tr("Clear All"), tr("Remove both directions and virtual divisions from this satin"))
                                } else {
                                    (tr("Reset"), tr("Restore automatic stitch directions"))
                                };
                                if ui.button(reset).on_hover_text(tip).clicked() {
                                    direction = Some(false);
                                }
                            }
                            if !theme::snug(ui) && line_count > 0 {
                                caption(ui, trn!("{n} line", "{n} lines", n = line_count));
                            }
                        });
                    }
                    if let Some(said) = satin_said.as_ref().filter(|said| shape_row && said.any()) {
                        fm.wide(|ui| narrow |= said.show(ui));
                    }
                }
                // (Always there for a line: it's how it gets a calligraphy
                // pen's thick and thin. A filled shape's border has it
                // among its Shape details.)
                if satin.on_line && (!filled || guided_satin) && fm.basic() {
                    satin_brush_rows(fm, pr, &mixed, satin.show_brushes);
                }
                satin_stitch_rows(fm, pr, &mixed, satin_id.with("stitch"), &mut satin);
                if fm.advanced(pr.colors.is_some() || mixed.has(Setting::Colors)) {
                    fm.row(tr("Threads"), |ui, _| {
                    // Multicolor satin: the threads across the column (up
                    // to four, smaller where there's less room).
                    if theme::narrow(ui) {
                        ui.spacing_mut().interact_size.x = 16.0;
                    }
                    // (Different ones: said so, to start them
                    // all again, or take them all off.)
                    let many = mixed.has(Setting::Colors);
                    let mut colors = pr.colors.clone().filter(|_| !many).unwrap_or_default();
                    let mut changed = false;
                    if colors.is_empty() {
                        if many || mixed_threads {
                            caption(ui, theme::MIXED);
                        } else {
                            let r = crate::threads::swatch(ui, color_now, 18., false);
                            let label = tr("Thread color");
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                            let at = r.rect.left_bottom();
                            if r.on_hover_text(label).clicked() {
                                pick_thread = Some(at);
                            }
                        }
                    }
                    for c in colors.iter_mut() {
                        changed |= ui.color_edit_button_srgb(c).changed();
                    }
                    if colors.len() < 4
                        && thread_button(ui, Icon::Plus, "+")
                            .on_hover_text(tr("Add a thread: the column is split across its width, one strip per thread"))
                            .clicked()
                    {
                        let last = colors.last().copied().unwrap_or(color_now);
                        if colors.is_empty() {
                            colors.push(color_now);
                        }
                        colors.push([255 - last[0], 255 - last[1], 255 - last[2]]);
                        changed = true;
                    }
                    if (many || !colors.is_empty())
                        && thread_button(ui, Icon::Minus, "−")
                            .on_hover_text(tr("Remove the last thread"))
                            .clicked()
                    {
                        colors.pop();
                        if colors.len() < 2 {
                            colors.clear();
                        }
                        changed = true;
                    }
                    mixed.set(Setting::Colors, changed);
                    if changed {
                        pr.colors = (colors.len() >= 2).then_some(colors);
                    }
                });
                }
                if fm.basic() {
                    // Strokes have no Shape row to open.
                    if (!filled || (guided_satin && pr.is_border())) && !mixed.has(Setting::Border) {
                        satin_dimensions(fm, pr, &mixed, default_width, on_its_line);
                    }
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Density"),
                        &mut pr.spacing,
                        f.satin_spacing,
                        0.2..=1.0,
                        " mm",
                        0.01,
                        tr("Distance between zigzags (auto-adjusted for width unless set)"),
                    );
                }
                if fm.advanced(pr.pull.is_some() || mixed.has(Setting::Pull)) {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Pull,
                        tr("Pull comp."),
                        &mut pr.pull,
                        f.satin_pull,
                        0.0..=0.6,
                        " mm",
                        0.05,
                        tr("Extra width per side; satins pull in narrower than drawn"),
                    );
                }
                underlay_rows(fm, &mixed, pr, &f, underlay_id, Some(satin_width));
            }
            // (A filled shape's ripple is read as the contour it is.)
            Kind::Contour => {
                use zigzag::stitch::contour::{Follow, RingJoin, Rows};
                use zigzag::stitch::couching::Start;
                if fm.basic() {
                    fm.row(tr("Follow"), |ui, _| {
                        let mut follow = pr.contour_follow();
                        if mixed_choice(&mixed, Setting::Follow, |many| theme::segmented_tips_of(
                            ui,
                            "contour-follow",
                            &mut follow,
                            &[(Follow::Shape, tr("Shape")), (Follow::Circle, tr("Circle"))],
                            &[
                                tr("The rows follow the shape's outline"),
                                tr("The rows go round in circles, cut off at the outline"),
                            ],
                            many)) {
                            pr.follow = Some(follow);
                        }
                    });
                    let mut spiral = pr.spiral == Some(true);
                    fm.row(tr("Style"), |ui, _| {
                        if mixed_choice(&mixed, Setting::Spiral, |many| theme::segmented_of(
                            ui,
                            "contour-style",
                            &mut spiral,
                            &[(false, tr("Rings")), (true, tr("Spiral"))], many)) {
                            pr.set_spiral(spiral);
                        }
                    });
                    if pr.contour_follow() == Follow::Shape {
                        fm.row(tr("Rows"), |ui, _| {
                            let mut rows = if pr.contour_flexible() { Rows::Flexible } else { Rows::Even };
                            if mixed_choice(&mixed, Setting::Rows, |many| theme::segmented_tips_of(
                                ui,
                                "contour-rows",
                                &mut rows,
                                &[(Rows::Even, tr("Even")), (Rows::Flexible, tr("Flexible"))],
                                &[
                                    tr("The rows are the same distance apart everywhere"),
                                    tr("Each row is a smaller copy of the outline, closer together where the shape is narrow. A shape without one clear middle, like an H, gets even rows."),
                                ],
                                many)) {
                                pr.rows = Some(rows);
                            }
                        });
                    }
                    if spiral {
                        fm.row(tr("Start"), |ui, _| {
                            let mut center = pr.contour_from_center();
                            if mixed_choice(&mixed, Setting::From, |many| theme::segmented_tips_of(
                                ui,
                                "contour-from",
                                &mut center,
                                &[(true, tr("Center")), (false, tr("Edge"))],
                                &[
                                    tr("Starts in the middle and winds outward"),
                                    tr("Starts at the outline and winds inward"),
                                ],
                                many)) {
                                pr.from = Some(if center { Start::Center } else { Start::Edge });
                            }
                        });
                    } else {
                        fm.row(trc("rings", "Join"), |ui, _| {
                            let mut join = pr.contour_rings();
                            if mixed_choice(&mixed, Setting::Rings, |many| theme::segmented_tips_of(
                                ui,
                                "contour-join",
                                &mut join,
                                &[(RingJoin::Sewn, trc("rings", "Sewn")), (RingJoin::Cut, trc("rings", "Cut"))],
                                &[
                                    tr("A short stitch leads from each ring to the next"),
                                    tr("Each ring is tied off and cut, so nothing shows between them. Takes longer to sew."),
                                ],
                                many)) {
                                pr.rings = Some(join);
                            }
                        });
                    }
                    let many = mixed.has(Setting::Spacing);
                    let (r, set) = theme::spread_row_of(
                        fm,
                        tr("Spacing"),
                        &mut pr.spacing,
                        defaults::CONTOUR_SPACING,
                        defaults::CONTOUR_SPACING_MM,
                        " mm",
                        0.05,
                        tr("Distance between the rows"),
                        many,
                    );
                    if r.changed() && pr.spacing.is_none() {
                        pr.spacing = mixed.unset(defaults::CONTOUR_SPACING);
                    }
                    mixed.set(Setting::Spacing, set);
                }
                if pr.contour_follow() == Follow::Shape
                    && !pr.contour_flexible()
                    && fm.advanced(pr.bends.is_some() || mixed.has(Setting::Bends))
                {
                    use zigzag::stitch::contour::Bends;
                    fm.row(tr("Corners"), |ui, _| {
                        let mut bends = bends;
                        if mixed_choice(&mixed, Setting::Bends, |many| theme::segmented_tips_of(
                            ui,
                            "contour-bends",
                            &mut bends,
                            &[(Bends::Round, trc("rows", "Round")), (Bends::Sharp, trc("rows", "Sharp"))],
                            &[
                                tr("The rows go round inner corners in a curve, like at the top of a heart"),
                                tr("The rows keep inner corners sharp. A spiral may divide there, a heart into two."),
                            ],
                            many)) {
                            pr.bends = Some(bends);
                        }
                    });
                }
                if placed
                    && pr.spiral != Some(true)
                    && pr.contour_rings() == RingJoin::Sewn
                    && fm.advanced(pr.join_at.is_some() || joining)
                {
                    fm.row(tr("Join at"), |ui, _| {
                        let mut set = pr.join_at.is_some() || joining;
                        if theme::segmented_tips_of(
                            ui,
                            "contour-join-at",
                            &mut set,
                            &[(false, tr("Auto")), (true, tr("Custom"))],
                            &[
                                tr("Each ring is joined to the next where they're close together"),
                                tr("Click on the outline where the rings should be joined (drag the marker to move it)"),
                            ],
                            false,
                        ) {
                            pr.join_at = None;
                            place = Some((crate::view_tools::Marker::Join, set));
                        }
                    });
                }
                if placed && pr.contour_follow() == Follow::Circle && fm.advanced(pr.middle.is_some()) {
                    fm.row(tr("Center"), |ui, _| {
                        let mut set = pr.middle.is_some();
                        if theme::segmented_tips_of(
                            ui,
                            "contour-middle",
                            &mut set,
                            &[(false, tr("Auto")), (true, tr("Custom"))],
                            &[
                                tr("The circles go round the middle of the shape"),
                                tr("Drag the marker in the shape to where the circles should have their center"),
                            ],
                            false,
                        ) {
                            pr.middle = middle.filter(|_| set);
                            place = Some((crate::view_tools::Marker::Middle, set));
                        }
                    });
                }
                if fm.advanced(pr.len.is_some() || mixed.has(Setting::Len)) {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Len,
                        tr("Length"),
                        &mut pr.len,
                        f.run_len,
                        1.0..=5.0,
                        " mm",
                        0.1,
                        "",
                    );
                }
            }
            Kind::Blanket => {
                if fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        defaults::BLANKET_SPACING,
                        1.0..=6.0,
                        " mm",
                        0.1,
                        tr("Distance between prongs"),
                    );
                    set_row(
                        fm,
                        &mixed,
                        Setting::Width,
                        tr("Prong"),
                        &mut pr.width,
                        defaults::BLANKET_WIDTH,
                        0.8..=6.0,
                        " mm",
                        0.1,
                        tr("Prong length"),
                    );
                }
            }
            Kind::Couching => {
                if filled {
                    fm.row(tr("Shape"), |ui, _| {
                        let mut fills = pr.couching_fills();
                        if mixed_choice(&mixed, Setting::Border, |many| theme::segmented_tips_of(
                            ui,
                            "couching-shape",
                            &mut fills,
                            &[(false, tr("Outline")), (true, tr("Fill"))],
                            &[
                                tr("Couches one line of yarn round the shape's outline"),
                                tr("Fills the shape with rows of yarn"),
                            ],
                            many)) {
                            pr.border = Some(!fills);
                        }
                    });
                }
                if filled && pr.couching_fills() {
                    use zigzag::stitch::couching::{Sequence, Start};
                    let o = pr.couching_order();
                    fm.row(tr("Sequence"), |ui, _| {
                        let mut q = o.sequence;
                        if mixed_choice(&mixed, Setting::Sequence, |many| theme::segmented_tips_of(
                            ui,
                            "couching-sequence",
                            &mut q,
                            &[(Sequence::Spiral, tr("Spiral")), (Sequence::Zigzag, tr("Zigzag"))],
                            &[
                                tr("The yarn goes round and round, following the outline"),
                                tr("The yarn goes back and forth in straight rows"),
                            ],
                            many)) {
                            // An absent setting would inherit the group's sequence on reopen.
                            pr.sequence = Some(q);
                        }
                    });
                    fm.row(tr("Start"), |ui, _| match o.sequence {
                        Sequence::Spiral => {
                            let mut center = o.start.spiral_from_center();
                            if mixed_choice(&mixed, Setting::From, |many| theme::segmented_tips_of(
                                ui,
                                "couching-from",
                                &mut center,
                                &[(false, tr("Edge")), (true, tr("Center"))],
                                &[
                                    tr("Starts at the outline and winds inward"),
                                    tr("Starts in the middle and winds outward"),
                                ],
                                many)) {
                                pr.from = Some(if center { Start::Center } else { Start::Edge });
                            }
                        }
                        Sequence::Zigzag => {
                            let mut c = o.start.corner();
                            let tip = tr("The corner the first row starts in, as the rows are turned by the angle");
                            if mixed_choice(&mixed, Setting::From, |many| theme::segmented_tips_of(
                                ui,
                                "couching-corner",
                                &mut c,
                                &[
                                    (Start::Auto, tr("Auto")),
                                    (Start::TopLeft, tr("Top left")),
                                    (Start::TopRight, tr("Top right")),
                                    (Start::BottomLeft, tr("Bottom left")),
                                    (Start::BottomRight, tr("Bottom right")),
                                ],
                                &[
                                    tr("Starts at whichever corner lays the least yarn between the shape's parts"),
                                    tip,
                                    tip,
                                    tip,
                                    tip,
                                ],
                                many)) {
                                pr.from = Some(c);
                            }
                        }
                    });
                    if o.sequence == Sequence::Zigzag {
                        laying = angle_row(fm, pr, &mixed, laid).or(laying.take());
                    }
                    fm.row(tr("End"), |ui, _| {
                        let mut back = o.back;
                        let opposite = match o.sequence {
                            Sequence::Spiral if o.start.spiral_from_center() => tr("Ends on the outline, after winding outward"),
                            Sequence::Spiral => tr("Ends in the middle, after winding inward"),
                            Sequence::Zigzag => tr("Ends at the far side of the shape from the first row"),
                        };
                        if mixed_choice(&mixed, Setting::Back, |many| theme::segmented_tips_of(
                            ui,
                            "couching-end",
                            &mut back,
                            &[(false, tr("Opposite")), (true, tr("At start"))],
                            &[opposite, tr("Ends beside where it began, by sewing some rows on the way in and the rest on the way back")],
                            many)) {
                            pr.back = Some(back);
                        }
                    });
                }
                if fm.basic() {
                    // (What's kept from another stitch type is shown as
                    // it's sewn, and changed only by being set here.)
                    let sewn = (
                        pr.spacing.map(|_| pr.couching_spacing()),
                        pr.width.map(|_| pr.couching_width()),
                    );
                    let (mut spacing, mut width) = sewn;
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut spacing,
                        defaults::COUCHING_SPACING,
                        defaults::COUCHING_SPACING_MM,
                        " mm",
                        0.1,
                        tr("Distance between the triangles that hold the yarn down"),
                    );
                    set_row(
                        fm,
                        &mixed,
                        Setting::Width,
                        tr("Width"),
                        &mut width,
                        defaults::COUCHING_WIDTH,
                        defaults::COUCHING_WIDTH_MM,
                        " mm",
                        0.1,
                        tr("How far the triangles reach across the yarn"),
                    );
                    if spacing != sewn.0 {
                        pr.spacing = spacing;
                    }
                    if width != sewn.1 {
                        pr.width = width;
                    }
                    fm.row("", |ui, _| {
                        let dim = pal_ui(ui).secondary;
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr(
                                    "Sew with the couching foot \"Y\" and the yarn threaded through it, at 350 stitches a minute. The machine stops before each line.",
                                ))
                                .size(11.0)
                                .color(dim),
                            )
                            .wrap(),
                        );
                    });
                }
            }
            Kind::Applique => {
                // How the piece is held down and its edge covered
                // (PE-Design's tack-down and covering stitches): on a whole
                // appliqué, whose steps they are.
                use zigzag::params::{AppliqueCover, AppliqueStep, AppliqueTack};
                let whole = steps_alike == Some(None);
                if let Some(&first) = around.first()
                    && fm.basic()
                {
                    use zigzag::editor::tools::around::{RANGE_MM, USUAL_MM};
                    let mut mm = Some((first * 10.0).round() / 100.0);
                    let many = around.iter().any(|d| (d - first).abs() > 1e-6);
                    let (r, set) = theme::spread_row_of(
                        fm,
                        tr("Distance"),
                        &mut mm,
                        USUAL_MM,
                        RANGE_MM,
                        " mm",
                        0.1,
                        tr("How far the fabric reaches past the design"),
                        many,
                    );
                    distance = (r.changed() || set).then(|| mm.unwrap_or(USUAL_MM));
                }
                // The cover first, with its settings, then what holds the piece
                // down under it.
                if whole && fm.basic() {
                    fm.row(tr("Cover stitch"), |ui, lid| {
                        let many = mixed.has(Setting::AppliqueCover);
                        let now = pr.applique_cover();
                        let name = |c: AppliqueCover| match c {
                            AppliqueCover::Satin => tr("Satin"),
                            AppliqueCover::E => tr("E stitch"),
                            AppliqueCover::V => tr("V stitch"),
                        };
                        let label = if many { theme::MIXED } else { name(now) };
                        egui::ComboBox::from_id_salt("applique-cover")
                            .selected_text(theme::value_text(ui, label))
                            .width(ui.available_width().min(ui.spacing().combo_width))
                            .truncate()
                            .show_ui(ui, |ui| {
                                for c in AppliqueCover::ALL {
                                    if ui.selectable_label(!many && now == c, name(c)).clicked() {
                                        if c != now {
                                            // (A satin's width and density
                                            // aren't a line of prongs'.)
                                            pr.width = None;
                                            pr.spacing = None;
                                        }
                                        pr.applique_cover = (c != AppliqueCover::Satin).then_some(c);
                                        mixed.set(Setting::AppliqueCover, true);
                                        ui.close();
                                    }
                                }
                            })
                            .response
                            .labelled_by(lid)
                            .on_hover_text(tr("The stitch over the fabric's raw edge. Satin: a dense column. E stitch and V stitch: a line along the edge with prongs into the piece, which hold it down themselves, so there is no tack-down."));
                    });
                }
                let cover = steps_alike.is_none_or(|s| s.is_none_or(|s| s == AppliqueStep::Cover));
                let satin = pr.applique_cover() == AppliqueCover::Satin;
                if cover && !satin && fm.basic() {
                    let (w, sp) = match pr.applique_cover() {
                        AppliqueCover::V => {
                            (defaults::APPLIQUE_V_WIDTH, defaults::APPLIQUE_V_SPACING)
                        }
                        _ => (defaults::APPLIQUE_E_WIDTH, defaults::APPLIQUE_E_SPACING),
                    };
                    set_row(
                        fm,
                        &mixed,
                        Setting::Width,
                        tr("Reach"),
                        &mut pr.width,
                        w,
                        defaults::APPLIQUE_PRONG_WIDTH_MM,
                        " mm",
                        0.1,
                        tr("How far the prongs reach into the piece"),
                    );
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        sp,
                        defaults::APPLIQUE_PRONG_SPACING_MM,
                        " mm",
                        0.1,
                        tr("How far apart the prongs are along the edge"),
                    );
                }
                if cover && satin && fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Width,
                        tr("Width"),
                        &mut pr.width,
                        defaults::APPLIQUE_WIDTH,
                        1.5..=6.0,
                        " mm",
                        0.1,
                        tr("Satin cover width"),
                    );
                }
                // (A little off the cut edge, inside or out: never so far
                // that the raw edge or the tack-down shows.)
                if cover
                    && satin
                    && fm.advanced(pr.satin_position.is_some() || mixed.has(Setting::Position))
                {
                    let range = pr.applique_position_range();
                    set_row(
                        fm,
                        &mixed,
                        Setting::Position,
                        tr("Position"),
                        &mut pr.satin_position,
                        zigzag::params::defaults::SATIN_POSITION_PCT,
                        range,
                        " %",
                        1.0,
                        tr("Where the cover sits on the cut edge: under 50 more outside, over 50 more inside. It always covers the raw edge and the tack-down"),
                    );
                }
                if cover
                    && satin
                    && fm.advanced(pr.spacing.is_some() || mixed.has(Setting::Spacing))
                {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Density"),
                        &mut pr.spacing,
                        f.satin_spacing,
                        0.2..=1.0,
                        " mm",
                        0.01,
                        "",
                    );
                }
                if cover && satin && fm.advanced(!pr.underlay_on() || mixed.has(Setting::Underlay))
                {
                    fm.row(tr("Underlay"), |ui, _| {
                        let many = mixed.has(Setting::Underlay);
                        let clicked = underlay_box(ui, pr, tr("Under the cover"), many);
                        mixed.set(Setting::Underlay, clicked);
                    });
                }
                if whole && fm.basic() && pr.applique_cover().tacks() {
                    fm.row(tr("Tack-down"), |ui, lid| {
                        let many = mixed.has(Setting::AppliqueTack);
                        let now = pr.applique_tack.unwrap_or_default();
                        let name = |t: AppliqueTack| match t {
                            AppliqueTack::Off => tr("Off"),
                            AppliqueTack::Zigzag => tr("Zigzag"),
                            AppliqueTack::E => tr("E stitch"),
                            AppliqueTack::V => tr("V stitch"),
                            AppliqueTack::Run => tr("Run"),
                        };
                        let label = if many { theme::MIXED } else { name(now) };
                        egui::ComboBox::from_id_salt("applique-tack")
                            .selected_text(theme::value_text(ui, label))
                            .width(ui.available_width().min(ui.spacing().combo_width))
                            .truncate()
                            .show_ui(ui, |ui| {
                                for t in AppliqueTack::ALL {
                                    if ui.selectable_label(!many && now == t, name(t)).clicked() {
                                        pr.applique_tack = (t != AppliqueTack::Zigzag).then_some(t);
                                        mixed.set(Setting::AppliqueTack, true);
                                        ui.close();
                                    }
                                }
                            })
                            .response
                            .labelled_by(lid)
                            .on_hover_text(tr("What holds the piece down before you trim it, with a stop after it. Run is sewn a little inside the edge so it always catches the piece. Off: cut the piece to shape before you lay it down."));
                    });
                }
                // Two extras, off until they're ticked: a placement line
                // that's easier to see, and PE-Design's Appliqué material
                // step.
                if whole && fm.basic() {
                    fm.row(tr("Placement line"), |ui, _| {
                        let mut on = pr.applique_place_twice == Some(true);
                        let many = mixed.has(Setting::AppliquePlaceTwice);
                        if theme::check_of(ui, &mut on, tr("Sew twice"), many)
                            .on_hover_text(tr("Sews the placement line there and back, so it's easier to see."))
                            .changed()
                        {
                            mixed.set(Setting::AppliquePlaceTwice, true);
                            pr.applique_place_twice = on.then_some(true);
                        }
                    });
                    fm.row(tr("Cutting guide"), |ui, _| {
                        let mut on = pr.applique_material == Some(true);
                        let many = mixed.has(Setting::AppliqueMaterial);
                        if theme::check_of(ui, &mut on, tr("Sew on the appliqué fabric first"), many)
                            .on_hover_text(tr("First sews the outline on the appliqué fabric, then stops: take the fabric out and cut the piece on that line, so it fits the placement line."))
                            .changed()
                        {
                            mixed.set(Setting::AppliqueMaterial, true);
                            pr.applique_material = on.then_some(true);
                        }
                    });
                }
            }
            Kind::Manual => {}
            Kind::Meander => {
                if fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        defaults::MEANDER_SPACING,
                        1.0..=8.0,
                        " mm",
                        0.1,
                        tr("How close the wandering line comes to itself"),
                    );
                }
                if fm.advanced(pr.len.is_some() || mixed.has(Setting::Len)) {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Len,
                        tr("Length"),
                        &mut pr.len,
                        f.run_len,
                        1.0..=5.0,
                        " mm",
                        0.1,
                        "",
                    );
                }
            }
            Kind::Ripple => {
                if fm.basic() {
                    set_row(fm, &mixed, Setting::RippleRows, tr("Rows"), &mut pr.ripple_lines,
                        8., 2.0..=100., "", 1., tr("Includes both edges."));
                    fm.row(tr("Direction"), |ui, _| {
                        let mut reverse = pr.ripple_reverse.unwrap_or(false);
                        if mixed_choice(&mixed, Setting::RippleReverse, |many|
                            ripple_direction(ui, &mut reverse, many)) {
                            pr.ripple_reverse = Some(reverse);
                        }
                    });
                    set_row(fm, &mixed, Setting::Len, tr("Length"), &mut pr.len,
                        f.run_len, 1.0..=5., " mm", 0.1, tr("Running stitch length"));
                }
            }
            Kind::Cross => {
                if fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Cell,
                        tr("Cell"),
                        &mut pr.cell,
                        defaults::CROSS_CELL,
                        1.0..=8.0,
                        " mm",
                        0.1,
                        tr("Size of each X"),
                    );
                }
            }
            Kind::Tartan => {
                let sett_mixed = mixed.has(Setting::Sett);
                if sett_mixed && fm.basic() {
                    fm.row(tr("Stripes"), |ui, _| {
                        caption(ui, theme::MIXED)
                            .on_hover_text(tr("The selected objects have different stripes"));
                    });
                }
                if !sett_mixed && fm.basic() {
                    // The sett: a colour and width per stripe (mirrored into a
                    // symmetric pattern), one row each.
                    let mut sett = pr.tartan_sett(color_now);
                    let mut changed = false;
                    let mut remove = None;
                    let n = sett.len();
                    for (k, (c, w)) in sett.iter_mut().enumerate() {
                        fm.row(if k == 0 { tr("Stripes") } else { "" }, |ui, _| {
                            changed |= ui.color_edit_button_srgb(c).changed();
                            changed |= {
                            let field = crate::units::field_mm(ui, w, 0.5..=30.0, 0.1);
                            theme::number(ui, field)
                        }.changed();
                            if n > 1
                                && ui
                                    .add(egui::Button::new("−").small())
                                    .on_hover_text(tr("Remove this stripe"))
                                    .clicked()
                            {
                                remove = Some(k);
                            }
                        });
                    }
                    fm.row("", |ui, _| {
                        if sett.len() < 8
                            && ui
                                .add(egui::Button::new(tr("+ Stripe")).small())
                                .on_hover_text(tr("The stripes repeat mirrored: a b c b a b c…"))
                                .clicked()
                        {
                            let last = sett.last().map(|s| s.0).unwrap_or(color_now);
                            sett.push(([255 - last[0], 255 - last[1], 255 - last[2]], 2.0));
                            changed = true;
                        }
                    });
                    if let Some(k) = remove {
                        sett.remove(k);
                        changed = true;
                    }
                    if changed {
                        pr.sett = Some(sett);
                    }
                }
                if fm.rare(pr.angle.is_some() || mixed.has(Setting::Angle)) {
                    fm.row(tr("Angle"), |ui, lid| {
                        let mut v = pr.angle.unwrap_or(0.0);
                        let many = mixed.has(Setting::Angle);
                        let (r, typed) =
                            theme::number_of(ui, &mut v, many, "°", |d| d.range(-90.0..=90.0));
                        let r = r.labelled_by(lid);
                        mixed.set(Setting::Angle, typed);
                        if r.changed() || (many && typed) {
                            pr.angle = Some(v);
                        }
                    });
                }
                if fm.advanced(pr.spacing.is_some() || mixed.has(Setting::Spacing)) {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Spacing,
                        tr("Spacing"),
                        &mut pr.spacing,
                        f.fill_spacing,
                        0.2..=0.8,
                        " mm",
                        0.01,
                        tr("Row spacing within each stripe"),
                    );
                }
            }
            Kind::Run => {
                if fm.basic() {
                    set_row(
                        fm,
                        &mixed,
                        Setting::Len,
                        tr("Length"),
                        &mut pr.len,
                        f.run_len,
                        1.0..=5.0,
                        " mm",
                        0.1,
                        "",
                    );
                    fm.row(tr("Passes"), |ui, _| {
                        let mut r = pr.run_repeats();
                        if mixed_choice(&mixed, Setting::Repeats, |many| theme::segmented_of(ui, "passes", &mut r, &[(1, tr("Single")), (2, tr("Double")), (3, tr("Triple"))], many)) {
                            pr.repeats = Some(r);
                        }
                    });
                }
            }
            Kind::Skip => {
                if fm.basic() {
                    fm.wide(|ui| {
                        caption(ui, tr("This object won't be stitched."));
                    });
                }
            }
        };
        let left_out = theme::basic_form(ui, "stitch-form", &of, how, &mut rows);
        if how == (Advanced::Folded { open: true }) && left_out > 0 {
            theme::advanced_form(ui, "stitch-form", &mut rows);
        }
        if count == 1 {
            self.dock_ui.satin_edge = satin.preview;
        }
        if let Some(at) = pick_thread {
            let owner = self.thread_pair().and_then(|(fill, edge)| {
                (edge == Some(i)).then_some(self.ed.doc.shapes[fill].uid)
            });
            self.open_picker(at, owner);
        }
        if let Some(was) = was
            && (self.ed.doc.shapes[i].params != was || mixed.was_set().is_some())
        {
            let now = self.ed.doc.shapes[i].params.clone();
            for j in self.sewn_alike(i) {
                crate::app::share_changes_with(
                    &mut self.ed.doc.shapes[j],
                    &was,
                    &now,
                    mixed.was_set(),
                    mixed.tile_axis(),
                );
            }
        }
        if let Some(random) = satin.chosen_edge {
            // Change the mode as one edit, keeping each object's own amounts.
            for &j in &subjects {
                let shape = &mut self.ed.doc.shapes[j];
                let key = (self.session.rec, shape.uid);
                let p = &mut shape.params;
                if random == (p.satin_edges() != [0.; 2]) {
                    continue;
                }
                if random {
                    [p.edge_a, p.edge_b] = self.dock_ui.satin_amounts.get(&key)
                        .copied().unwrap_or([Some(15.); 2]);
                } else {
                    self.dock_ui.satin_amounts.insert(key, [p.edge_a, p.edge_b]);
                    [p.edge_a, p.edge_b] = [mixed.unset(0.); 2];
                }
            }
        }
        if let Some(texture) = preset {
            // All texture settings, even when the first shape already has
            // the chosen preset and the other shapes differ.
            for &j in &subjects {
                self.ed.doc.shapes[j].params.set_fill_texture(texture);
            }
        }
        if let Some(mm) = distance {
            self.ws.show_around(&mut self.ed, mm * 10.0);
        }
        if let Some((m, set)) = place {
            use crate::view_tools::Marker;
            self.ws.view_tools.marker_pick = (set && m == Marker::Join).then_some(m);
            self.ws.status = match m {
                _ if !set => String::new(),
                Marker::Join => tr("Click on the object's outline where its rings should be joined. Esc cancels.").into(),
                _ => tr("Drag the marker to move the center.").into(),
            };
        }
        if matches!(laying, Some(RowsChoice::Straight)) {
            for j in std::iter::once(i).chain(self.sewn_alike(i)) {
                self.ed.doc.shapes[j].params.straighten_rows();
            }
        }
        // A fill's line goes round with its angle: laid again, or turned.
        for (j, from) in angles_were {
            let p = &self.ed.doc.shapes[j].params;
            if p.guide.is_some() && p.fill_angle() != from {
                self.ed.doc.turn_line(j, from);
            }
        }
        if let Some(add) = direction {
            self.satin_direction_asked(i, add);
        }
        if to_satin_direction {
            self.activate_satin_editor(false);
        }
        match laying {
            Some(RowsChoice::Follow) => self.follow_shape_selected(),
            Some(RowsChoice::Lay(shape)) => self.lay_rows_selected(shape, false),
            Some(RowsChoice::Flip(shape)) => self.lay_rows_selected(shape, true),
            Some(RowsChoice::Straight) | None => {}
        }
        let sewing = current != Kind::Skip;
        let left_out = left_out
            + if sewing {
                self.sewing_rows(ui, &sewn, how)
            } else {
                0
            };
        for issue in self.ed.issues.iter().filter(|x| {
            // (Said already, under the stitch types.)
            x.shape == Some(i)
                && !x.message.starts_with(zigzag::checks::SAID_FILLED)
                && !x.message.starts_with(zigzag::checks::SAID_ROWS)
                && !warnings.iter().any(|(_, message)| *message == x.message)
        }) {
            let (c, icon) = if issue.level >= Level::Warning {
                (p.warning, Icon::Warning)
            } else {
                (p.secondary, Icon::Info)
            };
            // (Open or not by what it's about, whatever its numbers come
            // to as the object's changed.)
            let about: String = zigzag::checks::brief(&issue.message)
                .chars()
                .filter(|c| !c.is_ascii_digit())
                .collect();
            let of = (self.ed.doc.shapes[i].uid, about);
            theme::callout_brief(ui, of, c, icon, &zigzag::checks::display_message(&issue.message));
        }
        // (In the controls' column, under the rows it resets, not out in
        // the labels'. Where all it says doesn't fit there, it's only
        // "Reset".)
        let indent = theme::control_indent(ui);
        let room = ui.available_width() - indent;
        let name = tr("Reset to Defaults");
        let label = if theme::small_button_w(ui, name) <= room { name } else { tr("Reset") };
        let reset = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(indent);
                let r = ui.add(egui::Button::new(label).small().truncate());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                r.on_hover_text(tr("Back to the fabric's defaults for this stitch type"))
                    .clicked()
            })
            .inner;
        // (Off, there's nothing more to set, but for the types themselves
        // in the Compact layout. Any other type has its Sewing, which is
        // open with the rest.)
        let more = self.prefs.compact
            || left_out > 0
            || (how == (Advanced::Folded { open: true }) && sewing);
        self.show_more(ui, "stitch", how, more);
        if reset {
            // What the panel shows goes back: how they're stitched, and
            // their Sewing (its points for one object: they're not shown for
            // several).
            for j in std::iter::once(i).chain(self.sewn_alike(i)) {
                let shape = &mut self.ed.doc.shapes[j];
                crate::app::reset_settings(shape);
                let pr = &mut shape.params;
                if count == 1 {
                    pr.start = None;
                    pr.end = None;
                }
                pr.trim = None;
                pr.trim_before = None;
                pr.stop = None;
                pr.piece_stop = false;
                pr.join = None;
                if pr.letters.is_none() {
                    pr.agent_set = None;
                }
                // (And the route it's gone on from by.)
                if let Some(next) = self.route_to_take_off(j) {
                    self.ed.doc.shapes[next].params.via = None;
                }
            }
        }
        // A photo set for the other cloth (here, or by being reset) takes
        // the thread that shows on it, as the Trace Image window gives it:
        // unless it's been given one of its own.
        for (uid, was) in cloths_were {
            let Some(shape) = self.ed.doc.shapes.iter_mut().find(|s| s.uid == uid) else { continue };
            let now = shape.params.dark == Some(true);
            let thread = |dark: bool| {
                if dark { zigzag::photo::LIGHT_THREAD } else { zigzag::photo::FlashOptions::default().thread }
            };
            if now != was && shape.color == thread(was) {
                shape.color = thread(now);
            }
        }
        if narrow {
            self.narrow_to_satin_selected();
        }
    }

    /// What's said of satin `i` (of `count` selected) that isn't sewn as
    /// one stitch across: once, however many of its parts are (each letter
    /// of a text, say). What's said of each is there when it's opened.
    fn satin_said(&self, i: usize, count: usize) -> SatinSaid {
        use zigzag::checks::{SAID_FILLED, SAID_ROWS, display_message};
        let of = |start: &'static str| {
            self.ed.issues.iter().filter(move |x| x.shape == Some(i) && x.message.starts_with(start))
        };
        let mut said: Vec<&str> = Vec::new();
        for issue in of(SAID_FILLED) {
            if !said.contains(&issue.message.as_str()) {
                said.push(&issue.message);
            }
        }
        SatinSaid {
            uid: self.ed.doc.shapes[i].uid,
            filled: said.into_iter().map(display_message).collect::<Vec<_>>().join("\n"),
            rows: of(SAID_ROWS).next().map(|x| display_message(&x.message).into_owned()),
            // (Not lettering, whose letters are its font's; nor several
            // objects at once.)
            narrows: count == 1 && self.ed.doc.lettering(i).is_none(),
        }
    }

    /// Where an object starts and ends sewing, and what happens before and
    /// after it (Ink/Stitch's start, end, trim and stop commands). Of
    /// several (`of`), what the thread does before and after each, set for
    /// them all at once: where one starts and ends is its own.
    /// An advanced row: returns 1 when it's left out (Basic, nothing set).
    fn sewing_rows(
        &mut self,
        ui: &mut egui::Ui,
        of: &[usize],
        how: Advanced,
    ) -> usize {
        use crate::view_tools::Marker;
        #[derive(Clone, Copy, PartialEq)]
        enum Connection {
            Auto,
            Trim,
            Join(Join),
        }
        let advanced = matches!(how, Advanced::Shown | Advanced::Folded { open: true });
        // The one object, where only one is selected (not one of several,
        // the rest of them not stitched: its points are set on the canvas,
        // for what's selected).
        let one = match of {
            [i] if self.subjects().len() == 1 => Some(*i),
            _ => None,
        };
        let routed = self.routed_after(of);
        let shapes = &self.ed.doc.shapes;
        // Each setting: whether all of them have it, and whether any does.
        let having = |has: &dyn Fn(usize) -> bool| {
            let n = of.iter().filter(|&&j| has(j)).count();
            (n > 0 && n == of.len(), n > 0)
        };
        let connection = |j: usize| {
            let pr = &shapes[j].params;
            if pr.trim == Some(true) {
                Connection::Trim
            } else if routed.contains(&j) {
                Connection::Join(Join::Run)
            } else {
                pr.join.map_or(Connection::Auto, Connection::Join)
            }
        };
        let start = one.is_some_and(|i| shapes[i].params.start.is_some());
        let end = one.is_some_and(|i| shapes[i].params.end.is_some());
        let before = having(&|j| shapes[j].params.trim_before == Some(true));
        let trim = having(&|j| connection(j) == Connection::Trim);
        let jump = having(&|j| connection(j) == Connection::Join(Join::Jump));
        let run = having(&|j| connection(j) == Connection::Join(Join::Run));
        let stop = having(&|j| shapes[j].params.stop == Some(true));
        // (None of them: they differ.)
        let current = of.first().map(|&j| connection(j)).filter(|c| of.iter().all(|&j| connection(j) == *c));
        // (Said at all, if only to be off.)
        let set = start
            || end
            || !routed.is_empty()
            || of.iter().any(|&j| {
                let pr = &shapes[j].params;
                pr.trim.is_some() || pr.join.is_some() || pr.trim_before.is_some() || pr.stop.is_some()
            });
        let by_agent = of.iter().all(|&j| shapes[j].params.agent_set == Some(true));
        if !advanced && !set {
            return 1;
        }
        theme::section_break(ui);
        let p = pal_ui(ui);
        let picking = self.ws.view_tools.marker_pick;
        let mut pick: Option<Option<Marker>> = None;
        let mut clear: Option<Marker> = None;
        // What's chosen, for all of them.
        let (mut set_before, mut set_connection, mut set_stop) = (None, None, None);
        form_for(ui, "sewing-form", advanced, |fm| {
            fm.advanced(set);
            // Where it starts and how the thread comes to it; where it ends
            // and how the thread goes on from it: a menu of each, as a
            // Layers row's menu has them, the marks of what's set beside
            // its name (lit as the Layers bar lights them: an agent's as
            // quiet as ZigZag's own; and dim, what only some of them have).
            fm.row(tr("Sewing"), |ui, lid| {
                use crate::flyout::{RowIcon, menu_row, menu_row_told};
                let lit = if by_agent { p.text } else { p.accent };
                type Has = (bool, bool);
                let shown = |marks: &[(Has, Mark)]| -> Vec<(Mark, Color32)> {
                    marks
                        .iter()
                        .filter(|((_, any), _)| *any)
                        .map(|&((all, _), m)| (m, if all { lit } else { p.tertiary }))
                        .collect()
                };
                let started = shown(&[((start, start), Mark::SewStart), (before, Mark::Trim)]);
                let ended = shown(&[
                    ((end, end), Mark::SewEnd),
                    (trim, Mark::Trim),
                    (jump, Mark::Jump),
                    (run, Mark::Run),
                    (stop, Mark::Stop),
                ]);
                // (Each mark in a slot of its own.)
                const SLOT: f32 = 14.0;
                let marks = |set: Vec<(Mark, Color32)>| {
                    move |pt: &egui::Painter, r: Rect, _: Color32| {
                        for (k, &(m, ink)) in set.iter().enumerate() {
                            let slot = Rect::from_min_size(r.min + Vec2::new(k as f32 * SLOT, 0.0), Vec2::new(SLOT, r.height()));
                            paint_mark(pt, slot, m, ink);
                        }
                    }
                };
                let start_marks = marks(started.clone());
                let end_marks = marks(ended.clone());
                let font = egui::TextStyle::Button.resolve(ui.style());
                let wide = |words: &str, n: usize| {
                    ui.painter().layout_no_wrap(words.to_string(), font.clone(), p.text).size().x
                        + if n > 0 { n as f32 * SLOT + 4.0 } else { 0.0 }
                        + ui.spacing().icon_width
                        + 3.0 * ui.spacing().button_padding.x
                };
                let (start_word, end_word) = (trc("marker", "Start"), tr("End"));
                let (start_w, end_w) = (wide(start_word, started.len()), wide(end_word, ended.len()));
                // (Pointed at, where they differ, it says so.)
                let told = |word: &str, differ: bool| {
                    if differ { format!("{word} · {}", tr("Mixed")) } else { word.to_string() }
                };
                let differs = |(all, any): Has| any && !all;
                let start_told = told(start_word, differs(before));
                let end_told = told(end_word, current.is_none() || differs(stop));
                // Point placement, trimming before and stopping are independent.
                // Only the connection to the next object is a single choice.
                theme::checks_menu(
                    ui,
                    "start-menu",
                    lid,
                    start_word,
                    &start_told,
                    (!started.is_empty()).then_some((started.len() as f32 * SLOT, &start_marks as &dyn Fn(&egui::Painter, Rect, Color32))),
                    start_w,
                    |ui| {
                        if one.is_some() {
                            if menu_row_told(ui, RowIcon::Mark(Mark::SewStart), tr("Set Start Point"), "", start || picking == Some(Marker::Start), true, tr("Click on the outline where this object should start sewing (drag the marker to move it)"))
                                .clicked()
                            {
                                pick = Some(Some(Marker::Start));
                                ui.close();
                            }
                            if start && menu_row(ui, RowIcon::Mark(Mark::Planned), tr("Clear Start Point"), "", false, true).clicked() {
                                clear = Some(Marker::Start);
                                pick = Some(None);
                                ui.close();
                            }
                            ui.separator();
                        }
                        let mut cut = before.0;
                        if theme::check_of(ui, &mut cut, tr("Trim Before"), differs(before))
                            .on_hover_text(tr("Cut before this object if a thread is running; turn off to let the planner decide"))
                            .changed()
                        {
                            set_before = Some(cut);
                            ui.close();
                        }
                    },
                );
                theme::checks_menu(
                    ui,
                    "end-menu",
                    lid,
                    end_word,
                    &end_told,
                    (!ended.is_empty()).then_some((ended.len() as f32 * SLOT, &end_marks as &dyn Fn(&egui::Painter, Rect, Color32))),
                    end_w,
                    |ui| {
                        if one.is_some() {
                            if menu_row_told(ui, RowIcon::Mark(Mark::SewEnd), tr("Set End Point"), "", end || picking == Some(Marker::End), true, tr("Click on the outline where this object should finish (the thread goes on from there)"))
                                .clicked()
                            {
                                pick = Some(Some(Marker::End));
                                ui.close();
                            }
                            if end && menu_row(ui, RowIcon::Mark(Mark::Planned), tr("Clear End Point"), "", false, true).clicked() {
                                clear = Some(Marker::End);
                                pick = Some(None);
                                ui.close();
                            }
                            ui.separator();
                        }
                        ui.strong(tr("Connection"));
                        for (choice, label, tip) in [
                            (Connection::Auto, tr("Automatic"), tr("Let the planner choose the connection to the next object")),
                            (Connection::Trim, tr("Trim After"), tr("Cut the thread after this object, even if the next one is close")),
                            (Connection::Join(Join::Jump), tr("Jump to Next"), tr("Never cut after this object: the needle is carried to the next one, leaving a loose thread (tied at both ends) to snip by hand")),
                            (Connection::Join(Join::Run), tr("Run to Next"), tr("Never cut after this object: the thread is sewn straight to the next one. It shows unless something sewn later covers it")),
                        ] {
                            let on = Some(choice) == current;
                            if ui.radio(on, label).on_hover_text(tip).clicked() {
                                if !on {
                                    set_connection = Some(choice);
                                }
                                ui.close();
                            }
                        }
                        ui.separator();
                        let mut pause = stop.0;
                        if theme::check_of(ui, &mut pause, tr("Stop"), differs(stop))
                            .on_hover_text(tr("Pause the machine after this object (to lay foam, or trim appliqué fabric)"))
                            .changed()
                        {
                            set_stop = Some(pause);
                            ui.close();
                        }
                    },
                );
            });
        });
        if let (Some(m), Some(i)) = (clear, one) {
            let pr = &mut self.ed.doc.shapes[i].params;
            match m {
                Marker::Start => pr.start = None,
                Marker::End => pr.end = None,
                Marker::Join => pr.join_at = None,
                Marker::Middle => pr.middle = None,
            }
            pr.agent_set = None;
        }
        if set_before.is_some() || set_connection.is_some() || set_stop.is_some() {
            // (A route's taken off with what it's changed for.)
            let mut unroute: Vec<usize> = Vec::new();
            if set_before.is_some() {
                unroute.extend(of.iter().filter(|&&j| self.ed.doc.shapes[j].params.via.is_some()));
            }
            if set_connection.is_some_and(|c| c != Connection::Join(Join::Run)) {
                for &j in of {
                    unroute.extend(self.route_to_take_off(j));
                }
            }
            let mut said: Vec<(usize, Params)> = Vec::new();
            for &j in of {
                let shape = &self.ed.doc.shapes[j];
                let mut pr = shape.params.clone();
                if let Some(on) = set_before {
                    // (Off, in a group that asks for it: said, so it's off.)
                    pr.trim_before = shape.trim_before_setting(on);
                }
                if let Some(choice) = set_connection {
                    pr.trim = (choice == Connection::Trim).then_some(true);
                    pr.join = match choice {
                        Connection::Join(j) => Some(j),
                        _ => None,
                    };
                }
                if let Some(on) = set_stop {
                    pr.stop = on.then_some(true);
                    pr.piece_stop = false;
                }
                let thread = |q: &Params| (q.trim, q.trim_before, q.stop, q.join);
                if thread(&pr) != thread(&shape.params) {
                    // (Set by hand now, whoever set them before.)
                    pr.agent_set = None;
                    said.push((j, pr));
                }
            }
            // Made as a row's bar in Layers makes it, their blocks kept in
            // the order listed (see `Self::block_pin`), in one undo step.
            if !said.is_empty() || !unroute.is_empty() {
                let pin = self.block_pin(&self.sequence_order(), of);
                let done = self.structural(|d| {
                    for (j, pr) in said {
                        d.shapes[j].params = pr;
                    }
                    for j in unroute {
                        d.shapes[j].params.via = None;
                    }
                    pin.apply(d);
                    Ok(())
                });
                if done.is_ok() {
                    self.ws.sequence_listed = pin.uids;
                }
            }
        }
        if let Some(m) = pick {
            self.ws.view_tools.marker_pick = m;
            if let Some(m) = m {
                self.ws.status = match m {
                    Marker::Start => {
                        tr("Click on the object's outline where it should start sewing. Esc cancels.")
                    }
                    Marker::End => {
                        tr("Click on the object's outline where it should finish. Esc cancels.")
                    }
                    // (From their own rows.)
                    Marker::Join | Marker::Middle => "",
                }
                .into();
            }
        }
        0
    }

    fn document_body(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = theme::space::S;
        let fabric = self.ed.doc.settings.fabric();
        let how = self.advanced_rows("document");
        let usual = zigzag::document::Settings::default();
        let of = self.active_tab();
        let mut rows = |fm: &mut Form| {
            if fm.basic() {
                self.machine_rows(fm);
                // (`FABRICS`' names and notes are the library's: translated here.)
                fm.row(tr("Fabric"), |ui, lid| {
                    theme::document_menu(ui, "fabric")
                        .selected_text(theme::value_text(ui, if theme::snug(ui) {
                            before_note(tr(fabric.name))
                        } else {
                            tr(fabric.name)
                        }))
                        .show_value(ui, |ui| {
                            for f in FABRICS {
                                ui.selectable_value(
                                    &mut self.ed.doc.settings.fabric,
                                    f.id.to_string(),
                                    tr(f.name),
                                )
                                .on_hover_text(tr(f.about));
                            }
                        })
                        .response
                        .labelled_by(lid)
                        .on_hover_text(tr(fabric.about));
                });
                // The hoops to choose from: the machine's, then the standard
                // ones. Any other size is a custom hoop.
                let here = self.ed.doc.settings.hoop();
                let listed_label = (!self.hoop_custom)
                    .then(|| self.hoop_selected_label())
                    .flatten();
                let custom = self.hoop_custom || listed_label.is_none();
                fm.row(tr("Hoop"), |ui, lid| {
                    theme::document_menu(ui, "hoop")
                        .selected_text(theme::value_text(ui, match listed_label.as_deref() {
                            Some(name) if theme::snug(ui) => before_note(name),
                            Some(name) => name,
                            None => trc("hoop", "Custom"),
                        }))
                        .height(520.0)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show_value(ui, |ui| {
                            let hoops = self.hoop_menu();
                            let preset = self.ed.doc.settings.hoop_preset.clone();
                            let listed = hoops
                                .iter()
                                .position(|x| x.0.shape == here.shape && zigzag::machine::profile::same_hoop(x.0.size(), here.size()));
                            for (k, (hoop, name, rule)) in hoops.iter().enumerate() {
                                if *rule {
                                    ui.separator();
                                }
                                let on = !custom && preset.is_none() && listed == Some(k);
                                if ui.selectable_label(on, name).clicked() {
                                    self.ed.doc.settings.set_hoop(*hoop, None);
                                    self.hoop_custom = false;
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if let Some((id, hoop)) = self.accessory_hoop_menu(ui, custom) {
                                self.ed.doc.settings.set_hoop(hoop, Some(id));
                                self.hoop_custom = false;
                            }
                            ui.separator();
                            if ui
                                .selectable_label(custom, trc("hoop", "Custom"))
                                .on_hover_text(tr(
                                    "Any other frame: type its sewing field's width and height",
                                ))
                                .clicked()
                            {
                                // (A plain rectangle, as its size is all
                                // that's typed.)
                                self.hoop_custom = true;
                                self.ed.doc.settings.set_hoop(zigzag::hoop::Hoop::rect(here.w, here.h), None);
                                ui.close();
                            }
                        })
                        .response
                        .labelled_by(lid);
                });
                if custom {
                    // The sewing field of any other frame, width by height.
                    fm.row(tr("Size"), |ui, lid| {
                        let mut edited = false;
                        let (w, h) = &mut self.ed.doc.settings.hoop;
                        let side = zigzag::document::HOOP_SIDE_MM;
                        edited |= {
                            let field = crate::units::field_mm(ui, w, side.clone(), 1.0);
                            theme::number(ui, field)
                        }
                            .labelled_by(lid)
                            .on_hover_text(tr("Width of the hoop's sewing field"))
                            .changed();
                        ui.label("×");
                        let hr = {
                            let field = crate::units::field_mm(ui, h, side, 1.0);
                            theme::number(ui, field)
                        }
                        .on_hover_text(tr("Height of the hoop's sewing field"));
                        edited |= hr.changed();
                        hr.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Hoop height"))
                        });
                        if edited {
                            let (w, h) = self.ed.doc.settings.hoop;
                            self.ed.doc.settings.set_hoop(zigzag::hoop::Hoop::rect(w, h), None);
                        }
                    });
                }
            }
            fm.group(tr("Sewing"), |fm| {
                if fm.advanced(self.ed.doc.settings.remove_overlaps != usual.remove_overlaps) {
                    fm.item(tr("Layers"), |ui| {
                        ui.checkbox(&mut self.ed.doc.settings.remove_overlaps, tr("Remove overlaps"))
                            .on_hover_text(tr!(
                                "Don't fill areas that objects on top will cover (keeps {overlap} of overlap)",
                                overlap = crate::units::fmt_mm(0.5)
                            ));
                    });
                }
                // (Only when off: on is what nearly everyone wants, and hand
                // moves in the Sequence view stay put either way.)
                if fm.only_changed(self.ed.doc.settings.group_colors != usual.group_colors) {
                    fm.item(tr("Threads"), |ui| {
                        ui.checkbox(&mut self.ed.doc.settings.group_colors, tr("Group threads"))
                            .on_hover_text(tr(
                                "Sew each thread in as few goes as the layering allows, so there are fewer thread changes. Off: sewn exactly in the order listed. Objects moved by hand in the Sequence view stay where they're put either way.",
                            ));
                    });
                }
                if fm.rare(self.ed.doc.settings.hat_order) {
                    fm.item(tr("Order"), |ui| {
                        ui.checkbox(&mut self.ed.doc.settings.hat_order, tr("Cap order"))
                            .on_hover_text(tr("Sew from the center out and the bottom up, grouping colors, so puckering is pushed away"));
                    });
                }
                if fm.advanced(self.ed.doc.settings.over_sewn != usual.over_sewn) {
                    fm.item(tr("Travel"), |ui| {
                        ui.checkbox(&mut self.ed.doc.settings.over_sewn, tr("Sew over fill"))
                            .on_hover_text(tr(
                                "Where the thread can't get from one part of an object to the next out of sight (under stitches still to come, or under what's sewn on top): off, it's cut; on, it's sewn over the fill already there. On saves cuts, and the running stitch shows on top of the fill.",
                            ));
                    });
                }
            });
            if fm.basic() {
                // (Connect and Blend, which trade cuts for thread that shows,
                // are in Stitch › Simplify Design…, with what they save.)
                fm.row(tr("Preview on"), |ui, lid| {
                    ui.color_edit_button_srgb(&mut self.ed.doc.settings.cloth)
                        .labelled_by(lid)
                        .on_hover_text(tr("Your hat's color, for the preview (saved with the design; doesn't change the stitches)"));
                    if crate::cloth_view::picker(ui, &mut self.ed.doc.settings, &mut self.prefs.fabric_list) {
                        self.prefs.save();
                    }
                });
            }
            // (How narrow a satin may be is the person's, for every
            // design: Settings › Checks.)
        };
        let left_out = theme::basic_form(ui, "doc-form", of, how, &mut rows);
        if how == (Advanced::Folded { open: true }) && left_out > 0 {
            theme::advanced_form(ui, "doc-form", &mut rows);
        }
        self.show_more(ui, "document", how, left_out > 0);
    }

    /// What becomes of `panel`'s advanced rows: below the others, where
    /// the panel's More opens them (each panel's as it was left), or
    /// with Settings › General's Show advanced settings, among them. (In
    /// the Compact layout, always the first: it's for less on screen.)
    pub(crate) fn advanced_rows(&self, panel: &str) -> Advanced {
        if self.prefs.advanced && !self.prefs.compact {
            return Advanced::Shown;
        }
        let open = self.prefs.fold_open(&format!("more-{panel}"), false);
        Advanced::Folded { open }
    }

    /// Which of the Stitch panel's heights it has: 0 with its advanced
    /// rows put away, 1 with them showing.
    fn stitch_rows_shown(&self) -> usize {
        usize::from(self.advanced_rows("stitch") != Advanced::Folded { open: false })
    }

    /// At the bottom of `panel`, when it has `more` rows than it shows (or
    /// would, shut): the button that opens them or puts them away. Where
    /// the panel scrolls, it's under that instead (see `panel_with`).
    pub(crate) fn show_more(
        &mut self,
        ui: &mut egui::Ui,
        panel: &'static str,
        how: Advanced,
        more: bool,
    ) {
        let Advanced::Folded { open } = how else { return };
        if !more {
            return;
        }
        if self.dock_ui.body_max.is_some() {
            self.dock_ui.foot_more = Some((panel, open));
            return;
        }
        // (As far under the last row, however close together they are.)
        ui.add_space((theme::space::M - ui.spacing().item_spacing.y).max(0.0));
        let clicked = ui.scope(|ui| theme::more_button(ui, open)).inner;
        if clicked {
            self.prefs.set_fold(&format!("more-{panel}"), !open);
        }
    }

    // ------------------------------------------------------------ transform

    fn transform_body(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = theme::space::S;
        if !self.has_selection() {
            caption(ui, tr("Nothing selected."));
            return;
        }
        let how = self.advanced_rows("transform");
        let more = self.layout_panel(ui, how);
        self.show_more(ui, "transform", how, more);
    }
}

/// Under the Connect bar (Simplify Design's): the cuts there are, and how
/// many it saved.
pub(crate) fn connect_note(connect_mm: f64, cuts: usize, bridged: usize) -> String {
    if bridged > 0 {
        // (In words: the app's font has no arrow.)
        trn!("{n} cut down to {cuts}", "{n} cuts down to {cuts}", n = cuts + bridged, cuts = cuts)
    } else if connect_mm > 0.0 && cuts > 0 {
        trn!("{n} cut: none this short", "{n} cuts: none this short", n = cuts)
    } else if cuts > 0 {
        trn!(
            "{n} cut: drag to sew across the short ones",
            "{n} cuts: drag to sew across the short ones",
            n = cuts
        )
    } else {
        tr("No cuts").to_string()
    }
}

/// Where layers dragged in the Layers list would go.
#[derive(Clone, Debug)]
struct LayerDrop {
    /// Sewn before the object numbered so (past the last: at the end).
    before: usize,
    /// The line that shows it: its height and its left end.
    y: f32,
    x: f32,
    /// The group they'd be in there (none: at the top, in no group).
    group: Option<String>,
    /// Dropped on a group's row, to go into it: the row, lit instead of
    /// a line.
    onto: Option<Rect>,
}

/// A Layers row's picture of its object, square.
const THUMB: f32 = 18.0;
/// How far a group's layers are set in from it: their pictures clear of
/// its own, their arrows under it (as Illustrator lists them).
const NEST: f32 = THUMB + 10.0;
/// What a Sequence row's menus set on its object.
#[derive(Clone, Copy)]
enum RowCommand {
    /// Cut before it (or leave that to the planner).
    Before(bool),
    /// Cut after it (or leave that to the planner).
    Trim(bool),
    /// Not cut after it: on to the next by a jump or a run (or as planned).
    Join(Option<Join>),
    /// The machine stops after it (or not).
    Stop(bool),
}

/// One choice of a letter's bar: its mark, lit while it's the one set,
/// named when pointed at. True when clicked.
fn mark_button(ui: &mut egui::Ui, p: &theme::Pal, mark: Mark, label: &str, on: bool) -> bool {
    mark_toggle(ui, p, mark, label, label, on)
}

/// [`mark_button`], named `label` and explained by `tip` when pointed at
/// (the Text panel's Link row).
pub(crate) fn mark_toggle(ui: &mut egui::Ui, p: &theme::Pal, mark: Mark, label: &str, tip: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    if on {
        ui.painter().rect_filled(r, 6.0, p.pressed);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, p.hover);
    }
    let ink = if on {
        p.accent
    } else if resp.hovered() {
        p.text
    } else {
        p.secondary
    };
    paint_mark(ui.painter(), r, mark, ink);
    resp.on_hover_text(tip).clicked()
}

/// A mark in a Sequence row's two command places.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mark {
    /// A cut: scissors.
    Trim,
    /// The machine stops: a square.
    Stop,
    /// On to the next object uncut, the needle carried: an arc.
    Jump,
    /// On to the next object uncut, sewn there: a line of stitches.
    Run,
    /// The last object sewn: the thread's end.
    End,
    /// Nothing set before it: the object's start.
    Before,
    /// Nothing set after it: the object's end.
    After,
    /// Where its sewing starts, set: an open dot; where it ends, a filled
    /// one (the Stitch panel's Sewing menus). Neither: a dashed ring,
    /// wherever the planner puts it after clearing the point.
    SewStart,
    SewEnd,
    Planned,
}

/// Paint `mark` in the middle of `r`.
pub(crate) fn paint_mark(painter: &egui::Painter, r: Rect, mark: Mark, c: Color32) {
    let b = Rect::from_center_size(r.center(), Vec2::splat(12.0));
    let at = |x: f32, y: f32| Pos2::new(b.left() + x * b.width(), b.top() + y * b.height());
    let s = Stroke::new(1.2, c);
    match mark {
        Mark::Trim => {
            painter.line_segment([at(0.3, 0.62), at(0.82, 0.08)], s);
            painter.line_segment([at(0.7, 0.62), at(0.18, 0.08)], s);
            painter.circle_stroke(at(0.22, 0.8), 2.0, s);
            painter.circle_stroke(at(0.78, 0.8), 2.0, s);
        }
        Mark::Stop => {
            painter.rect_filled(Rect::from_center_size(b.center(), Vec2::splat(7.0)), 1.5, c);
        }
        Mark::Jump => {
            // From one point over to another.
            let arc: Vec<Pos2> = (0..=10)
                .map(|k| {
                    let u = k as f32 / 10.0;
                    at(0.12 + 0.76 * u, 0.72 - 1.9 * u * (1.0 - u))
                })
                .collect();
            painter.add(egui::Shape::line(arc, s));
            painter.circle_filled(at(0.12, 0.72), 1.4, c);
            painter.circle_filled(at(0.88, 0.72), 1.4, c);
        }
        Mark::Run => {
            // Stitches from one point to another.
            for x in [0.1, 0.42, 0.74] {
                painter.line_segment([at(x, 0.5), at(x + 0.18, 0.5)], s);
            }
            painter.circle_filled(at(0.05, 0.5), 1.4, c);
            painter.circle_filled(at(0.95, 0.5), 1.4, c);
        }
        Mark::End => {
            painter.line_segment([at(0.15, 0.5), at(0.7, 0.5)], s);
            painter.line_segment([at(0.82, 0.2), at(0.82, 0.8)], Stroke::new(2.0, c));
        }
        // (Smaller than a stop's square: told apart from it at a glance.)
        Mark::SewStart => {
            painter.circle_stroke(b.center(), 2.4, s);
        }
        Mark::SewEnd => {
            painter.circle_filled(b.center(), 2.6, c);
        }
        Mark::Planned => {
            // A ring of short dashes, as big as a stop's square.
            let (o, r) = (b.center(), 3.6);
            for k in 0..6 {
                let a = k as f32 * std::f32::consts::TAU / 6.0;
                let arc: Vec<Pos2> = (0..=4)
                    .map(|j| {
                        let t = a + j as f32 / 4.0 * std::f32::consts::TAU / 12.0;
                        o + Vec2::new(t.cos(), t.sin()) * r
                    })
                    .collect();
                painter.add(egui::Shape::line(arc, s));
            }
        }
        Mark::Before | Mark::After => {
            // The object's start, or its end (as the keys that go to a
            // line's are marked): a bar at that side and an arrow to it.
            let (bar, from, to, wing) = if mark == Mark::Before {
                (0.1, 0.92, 0.32, 0.22)
            } else {
                (0.9, 0.08, 0.68, -0.22)
            };
            painter.line_segment([at(bar, 0.2), at(bar, 0.8)], s);
            painter.line_segment([at(from, 0.5), at(to, 0.5)], s);
            painter.line_segment([at(to + wing, 0.28), at(to, 0.5)], s);
            painter.line_segment([at(to + wing, 0.72), at(to, 0.5)], s);
        }
    }
}

/// The Layers list's eye and lock columns, at the left of every row (as
/// in Illustrator's Layers, and VectorCraft's): how wide each is, and
/// the two together.
const FLAG_COL: f32 = 18.0;
const GUTTER: f32 = 2.0 * FLAG_COL + 2.0;

/// Where things are along a Layers or Sequence row: the first part's
/// width, and the rest measured from where the row's own start (its
/// indent).
#[derive(Clone, Copy)]
struct RowCols {
    /// In the Compact layout, or a narrow panel in either: no eye and lock
    /// (they're in the row's menu), no stitch type's icon and no stitch
    /// count.
    compact: bool,
    /// The eye's and the lock's columns.
    gutter: f32,
    /// How far what's in a group is set in from it.
    nest: f32,
    /// The middles of the arrow, the picture and the stitch type's icon.
    arrow: f32,
    picture: f32,
    kind: Option<f32>,
    /// Where the name starts: a group's, an object's and a letter's.
    group_name: f32,
    name: f32,
    letter: f32,
}

impl RowCols {
    fn of(compact: bool) -> RowCols {
        if compact {
            RowCols {
                compact,
                gutter: 0.0,
                nest: 12.0,
                arrow: 8.0,
                picture: 25.0,
                kind: None,
                group_name: 39.0,
                name: 39.0,
                letter: 18.0,
            }
        } else {
            RowCols {
                compact,
                gutter: GUTTER,
                nest: NEST,
                arrow: 10.0,
                picture: 29.0,
                kind: Some(50.0),
                group_name: 44.0,
                name: 62.0,
                letter: 30.0,
            }
        }
    }

    /// The part of a row to the right of its eye and lock.
    fn body(&self, row: Rect) -> Rect {
        Rect::from_min_max(Pos2::new(row.left() + self.gutter, row.top()), row.max)
    }

    /// Whether the pointer at `at` is on a row's eye or lock.
    fn flag(&self, row: Rect, at: Option<Pos2>) -> Option<Flag> {
        if self.compact { None } else { gutter_flag(row, at) }
    }

    /// What a click at `at` takes off in a Compact row: the mark over its
    /// `picture` (see [`paint_flags`]), if it's on that.
    fn badge(&self, picture: Rect, at: Option<Pos2>, hidden: bool, locked: bool) -> Option<Flag> {
        if !self.compact || !at.is_some_and(|q| picture.contains(q)) {
            None
        } else if hidden {
            Some(Flag::Hide)
        } else {
            locked.then_some(Flag::Lock)
        }
    }
}

/// The arrow of the group whose row (a top one, not in a narrow panel)
/// is at `row`.
#[cfg(test)]
pub(crate) fn group_arrow(ctx: &egui::Context, row: Rect) -> Pos2 {
    let cols = RowCols::of(theme::compact(ctx));
    Pos2::new(row.left() + cols.gutter + cols.arrow, row.center().y)
}

/// A row at one end of the connection lit on the canvas: a green bar
/// down its left edge.
fn paint_route_end(painter: &egui::Painter, body: Rect, green: Color32) {
    let bar = Rect::from_min_size(body.min, Vec2::new(3.0, body.height()));
    painter.rect_filled(bar.shrink2(Vec2::new(0.0, 3.0)), 1.5, green);
}

/// The room a Compact row's ⋮ takes.
const ROW_MENU_W: f32 = 18.0;

/// A Compact row's ⋮, at its right end while a mouse is over the row (or
/// its menu is open). Not for a finger: holding one on the row opens the
/// same menu, as a right-click does.
fn row_menu_button(ui: &egui::Ui, row: Rect, id: egui::Id, ink: Color32) -> Option<egui::Response> {
    let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
    let over = ui.rect_contains_pointer(row) && !ui.input(|i| i.any_touches() || i.pointer.is_decidedly_dragging());
    if !open && !over {
        return None;
    }
    let r = Rect::from_center_size(
        Pos2::new(row.right() - 4.0 - ROW_MENU_W / 2.0, row.center().y),
        Vec2::new(ROW_MENU_W, 22.0),
    );
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Layer Options")));
    if resp.hovered() || open {
        ui.painter().rect_filled(r, 5.0, ink.gamma_multiply(0.16));
    }
    for k in [-1.0, 0.0, 1.0] {
        ui.painter().circle_filled(r.center() + Vec2::new(0.0, 4.5 * k), 1.4, ink);
    }
    Some(resp)
}

/// The layers a row's menu is for: the row's, or the whole selection when
/// they're in it.
fn menu_of(row: &[usize], selected: &std::collections::HashSet<usize>) -> Vec<usize> {
    if !row.is_empty() && row.iter().all(|i| selected.contains(i)) {
        selected.iter().copied().collect()
    } else {
        row.to_vec()
    }
}

/// A menu that scrolls where it's taller than the window (a tablet's).
fn scrolled(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let most = ui.ctx().content_rect().height() - 4.0 * theme::space::M;
    // (As tall as it needs, up to that: left to itself it opens a few rows
    // high the first time, before it knows what's in it, with a scroll bar.)
    egui::ScrollArea::vertical()
        .max_height(most)
        .min_scrolled_height(most)
        .show(ui, add);
}

/// The room kept clear of the name at a Compact row's right end, with a
/// gap before it: for its word ("off", `text` wide) or its ⋮, whichever's
/// there. Neither: the name has it all.
fn compact_end(text: f32, menu: bool) -> f32 {
    let w = text.max(if menu { ROW_MENU_W - 4.0 } else { 0.0 });
    if w > 0.0 { w + 6.0 } else { 0.0 }
}

/// Over a Compact row's picture (or its thread), dimmed under it to show
/// on any color: a crossed-out eye where it's hidden, or else a padlock
/// where it's locked. (There's room for one: both, it's the eye, which
/// says why it isn't on the canvas. Its menu has both.) A click on it takes it
/// off (see [`RowCols::badge`]), so it's darker under the pointer (at
/// `hover`), and the eye's open, as it would be.
fn paint_flags(
    painter: &egui::Painter,
    picture: Rect,
    hidden: bool,
    locked: bool,
    hover: Option<Pos2>,
) {
    let hot = hover.is_some_and(|q| picture.contains(q));
    let (icon, size) = match (hidden, locked) {
        (true, _) if hot => (Icon::Eye, 14.0),
        (true, _) => (Icon::EyeOff, 14.0),
        (_, true) => (Icon::Lock, 12.0),
        _ => return,
    };
    if hot {
        painter.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.rect_filled(picture, 3.0, Color32::from_black_alpha(if hot { 210 } else { 150 }));
    let at = Rect::from_center_size(picture.center(), Vec2::splat(size));
    icons::paint(painter, at, icon, Color32::WHITE);
}

/// Why an object can't be joined to the next.
fn nothing_after() -> &'static str {
    tr("The last object in this thread: the thread ends here anyway")
}

/// One thing the thread can be told to do after an object, or after each of
/// several (see [`Studio::after_choices`]).
struct AfterChoice {
    mark: Mark,
    label: &'static str,
    /// Set already, for all of them.
    on: bool,
    /// What choosing it sets, and on which. None: nothing to choose.
    set: Option<Vec<(usize, RowCommand)>>,
}

/// What an object's choices of what the thread does after it are made
/// from.
#[derive(Clone, Copy)]
struct AfterBar {
    i: usize,
    /// The object sewn next, when the cut is its Trim Before.
    next_cut: Option<usize>,
    /// The thread goes on by a route that's been drawn for it.
    routed: bool,
    /// It has something set of its own (not the next one's Trim Before).
    own: bool,
    /// It's the last of its thread: nothing to go on to.
    block_end: bool,
    /// It's the last sewn in its thread (not only before its own stop).
    thread_end: bool,
    /// An agent set what's set.
    by_agent: bool,
}

/// Which column of a row the pointer at `at` is in, if either.
fn gutter_flag(row: Rect, at: Option<Pos2>) -> Option<Flag> {
    let x = at?.x - row.left();
    if !(0.0..2.0 * FLAG_COL).contains(&x) {
        None
    } else if x < FLAG_COL {
        Some(Flag::Hide)
    } else {
        Some(Flag::Lock)
    }
}

/// A row's eye (there while it's shown) and lock (there while it's
/// locked; faint under the pointer otherwise, to say it can be).
fn eye_and_lock(
    painter: &egui::Painter,
    row: Rect,
    pointer: Option<Pos2>,
    hidden: bool,
    locked: bool,
    p: &theme::Pal,
) {
    let cell = |k: f32, size: f32| {
        Rect::from_center_size(
            Pos2::new(row.left() + (k + 0.5) * FLAG_COL, row.center().y),
            Vec2::splat(size),
        )
    };
    // (The eye is a wide shape and the padlock a narrow one: drawn in
    // boxes of these sizes they come out about the same height and
    // weight, and neither looks the bigger.)
    const EYE: f32 = 11.0;
    const LOCK: f32 = 13.0;
    let over = gutter_flag(row, pointer);
    if !hidden {
        icons::paint(painter, cell(0.0, EYE), Icon::Eye, p.secondary);
    } else if over == Some(Flag::Hide) {
        icons::paint(painter, cell(0.0, EYE), Icon::Eye, p.tertiary);
    }
    if locked {
        icons::paint(painter, cell(1.0, LOCK), Icon::Lock, p.text);
    } else if over == Some(Flag::Lock) {
        icons::paint(painter, cell(1.0, LOCK), Icon::Lock, p.tertiary);
    }
}

/// In a test: open (or shut) the Stitch panel's Sewing menu `menu`
/// ("Start" or "End").
#[cfg(test)]
fn press_sewing_menu(h: &mut egui_kittest::Harness<'_, Studio>, menu: &str) {
    use egui_kittest::kittest::{NodeT, Queryable};
    let node = h
        .query_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| n.accesskit_node().label().as_deref() == Some("Sewing") && n.accesskit_node().value().as_deref() == Some(menu))
        .unwrap_or_else(|| panic!("no Sewing menu {menu}"));
    node.scroll_to_me();
    h.run_steps(3);
    let at = h
        .query_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| n.accesskit_node().label().as_deref() == Some("Sewing") && n.accesskit_node().value().as_deref() == Some(menu))
        .unwrap()
        .rect()
        .center();
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    h.run_steps(3);
}

/// In a test: whether `row` of the Stitch panel's Sewing menu `menu` is
/// set (checked or selected), the menu opened to see and shut again.
#[cfg(test)]
pub(crate) fn sewing_menu_has(h: &mut egui_kittest::Harness<'_, Studio>, menu: &str, row: &str) -> bool {
    use egui_kittest::kittest::{NodeT, Queryable};
    press_sewing_menu(h, menu);
    let on = h
        .query_all_by_label(row)
        .find(|n| matches!(n.accesskit_node().role(), egui::accesskit::Role::CheckBox | egui::accesskit::Role::RadioButton))
        .unwrap_or_else(|| panic!("no {row} in the {menu} menu"))
        .accesskit_node()
        .toggled()
        == Some(egui::accesskit::Toggled::True);
    press_sewing_menu(h, menu);
    on
}

/// In a test: open the Stitch panel's Sewing menu `menu` ("Start" or
/// "End") and choose `row` in it.
#[cfg(test)]
pub(crate) fn choose_in_sewing_menu(h: &mut egui_kittest::Harness<'_, Studio>, menu: &str, row: &str) {
    use egui_kittest::kittest::{NodeT, Queryable};
    press_sewing_menu(h, menu);
    h.query_all_by_label(row)
        .find(|n| matches!(n.accesskit_node().role(), egui::accesskit::Role::MenuItem
            | egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox | egui::accesskit::Role::RadioButton))
        .unwrap_or_else(|| panic!("no {row} in the {menu} menu"))
        .click();
    h.run_steps(3);
}

impl Studio {
    /// `Editor::block_pin` (in `zigzag::editor::sequence`).
    pub(crate) fn block_pin(&self, listed: &[usize], of: &[usize]) -> BlockPin {
        self.ed.block_pin(listed, of)
    }

    /// `Workspace::sequence_order` (in `zigzag::editor::sequence`).
    pub(crate) fn sequence_order(&self) -> Vec<usize> {
        self.ws.sequence_order(&self.ed)
    }

    /// `Editor::color_runs_hid` (in `zigzag::editor::sequence`).
    #[allow(clippy::type_complexity)]
    #[cfg_attr(not(test), allow(dead_code))]
    fn color_runs_hid(&self, order: &[usize]) -> Vec<(Option<[u8; 3]>, Vec<usize>, Option<[u8; 3]>)> {
        self.ed.color_runs_hid(order)
    }
}

impl Studio {
    /// `Workspace::sequence_runs` (in `zigzag::editor::sequence`), with the window told and answered.
    pub(crate) fn sequence_runs(&self) -> Vec<SeqRun> {
        self.tell_ws();
        self.ws.sequence_runs(&self.ed)
    }

    /// `Workspace::sequence_blocks` (in `zigzag::editor::sequence`), with the window told and answered.
    pub fn sequence_blocks(&self) -> Vec<(Option<[u8; 3]>, Vec<usize>)> {
        self.tell_ws();
        self.ws.sequence_blocks(&self.ed)
    }

    /// `Workspace::sequence_move` (in `zigzag::editor::sequence`), with the window told and answered.
    pub(crate) fn sequence_move(&mut self, moving: &[usize], before: usize) -> bool {
        self.tell_ws();
        let r = self.ws.sequence_move(&mut self.ed, moving, before);
        self.after_ws();
        r
    }

    /// `Workspace::sequence_apply` (in `zigzag::editor::tools::sequence`), with the window told and answered.
    pub fn sequence_apply(
        &mut self,
        blocks: &[(Option<[u8; 3]>, Vec<usize>)],
        now: Vec<usize>,
        moved: &[usize],
    ) -> bool {
        self.tell_ws();
        let r = self.ws.sequence_apply(&mut self.ed, blocks, now, moved);
        self.after_ws();
        r
    }

    /// `Workspace::sequence_step_color` (in `zigzag::editor::tools::sequence`), with the window told and answered.
    pub(crate) fn sequence_step_color(&mut self, delta: isize) {
        self.tell_ws();
        self.ws.sequence_step_color(&mut self.ed, delta);
        self.after_ws();
    }
}

#[cfg(test)]
mod tests {
    /// The panel's tab or icon called `label`: not the menu of that name,
    /// which Windows and Linux have in the window (the Mac's is the
    /// system's), above the panels.
    fn panel_button<'h>(h: &'h Harness<'_, Studio>, label: &'h str) -> egui_kittest::Node<'h> {
        h.get_all_by_label(label)
            .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap_or_else(|| panic!("no {label:?}"))
    }

    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn dirs_with(os: Os, vars: &[(&str, &str)]) -> Option<(PathBuf, Vec<PathBuf>)> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        config_dirs(os, |k| {
            vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.into())
        })
    }

    use std::path::PathBuf;

    #[test]
    fn merging_from_the_object_menu_does_not_keep_a_stale_shape_index() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="left" d="M10 10 L30 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="right" d="M30 10 L50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
        </svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
        s.set_selection(&[0, 1]);
        let mut h = Harness::builder()
            .with_size(Vec2::new(600.0, 600.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.object_menu_items(ui, None),
                s,
            );
        h.run_steps(2);
        h.get_by_label("Merge Run Segments").click();
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().sel_indices(), vec![0]);
    }

    #[test]
    fn the_merge_row_shows_only_for_two_or_more_run_objects() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="fill" x="5" y="5" width="20" height="20" fill="#cc0000"/>
            <path id="a" d="M10 30 L30 30" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 30 L50 30" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <text id="words" x="5" y="25" font-size="5" fill="#000000">Hi</text>
        </svg>"##;
        let shown = |sel: Vec<&str>| -> bool {
            let mut s = Studio::with_file(None, None);
            s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
            let idx: Vec<usize> = sel
                .iter()
                .map(|name| {
                    s.ed
                        .doc
                        .shapes
                        .iter()
                        .position(|sh| sh.id.starts_with(name))
                        .unwrap()
                })
                .collect();
            s.set_selection(&idx);
            let mut h = Harness::builder()
                .with_size(Vec2::new(600.0, 600.0))
                .build_ui_state(|ui, s: &mut Studio| s.object_menu_items(ui, None), s);
            h.run_steps(2);
            h.query_all_by_label("Merge Run Segments").count() > 0
        };
        assert!(!shown(vec!["fill"]));
        assert!(!shown(vec!["words"]));
        assert!(!shown(vec!["a"]));
        assert!(!shown(vec!["fill", "a"]));
        assert!(shown(vec!["a", "b"]));
    }

    /// Started from Explorer, Windows sets no HOME: the settings (and the
    /// open tabs with them) are still kept, in AppData.
    #[test]
    fn windows_keeps_settings_in_appdata_without_home() {
        let appdata = r"C:\Users\ana\AppData\Roaming";
        let (dir, old) = dirs_with(
            Os::Windows,
            &[("APPDATA", appdata), ("USERPROFILE", r"C:\Users\ana")],
        )
        .expect("a folder, HOME or not");
        assert_eq!(dir, PathBuf::from(appdata).join("ZigZag"));
        // Where a launch from Git Bash kept them is moved over.
        assert_eq!(
            old[0],
            PathBuf::from(r"C:\Users\ana")
                .join(".config")
                .join("zigzag")
        );
        // A shell's HOME doesn't move it: the same folder either way.
        let (with_home, _) = dirs_with(
            Os::Windows,
            &[("APPDATA", appdata), ("HOME", r"D:\home\ana")],
        )
        .unwrap();
        assert_eq!(with_home, dir);
        // Without APPDATA, the user's profile says where AppData is.
        let (from_profile, _) =
            dirs_with(Os::Windows, &[("USERPROFILE", r"C:\Users\ana")]).unwrap();
        // (Joined the same way, so the separator is this platform's.)
        assert_eq!(
            from_profile,
            PathBuf::from(r"C:\Users\ana")
                .join("AppData")
                .join("Roaming")
                .join("ZigZag")
        );
        // XDG_CONFIG_HOME, where set, wins (as for a test run's own folder).
        let (xdg, _) = dirs_with(
            Os::Windows,
            &[("APPDATA", appdata), ("XDG_CONFIG_HOME", r"D:\run\config")],
        )
        .unwrap();
        assert_eq!(xdg, PathBuf::from(r"D:\run\config").join("zigzag"));
    }

    #[test]
    fn mac_and_linux_keep_their_folders() {
        let (mac, _) = dirs_with(Os::Mac, &[("HOME", "/Users/ana")]).unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/ana/Library/Application Support/ZigZag")
        );
        let (linux, old) = dirs_with(Os::Other, &[("HOME", "/home/ana")]).unwrap();
        assert_eq!(linux, PathBuf::from("/home/ana/.config/zigzag"));
        assert_eq!(old, [PathBuf::from("/home/ana/.config/threadline")]);
        let (xdg, _) = dirs_with(
            Os::Other,
            &[("HOME", "/home/ana"), ("XDG_CONFIG_HOME", "/tmp/cfg")],
        )
        .unwrap();
        assert_eq!(xdg, PathBuf::from("/tmp/cfg/zigzag"));
        assert!(dirs_with(Os::Other, &[]).is_none());
    }

    #[test]
    fn overlapping_strokes_are_offered_only_to_be_put_back() {
        let svg = |id: &str| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
              <path id="{id}" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
            </svg>"##
            )
        };
        let open = |id: &str| {
            let doc = zigzag::document::Document::from_svg(&svg(id), "t", None).unwrap();
            let mut h = Harness::builder()
                .with_size(Vec2::new(1400.0, 1000.0))
                .build_ui_state(
                    |ui, s: &mut Studio| s.frame(ui),
                    Studio::with_file(None, None),
                );
            h.state_mut().set_document(doc);
            h.run_steps(3);
            h.state_mut().set_selection(&[0]);
            h.run_steps(3);
            h
        };
        let h = open("H_satin");
        assert!(h.query_by_label("Overlapping").is_none(), "not offered");
        // A file's text that has them: Strokes puts it back, and the row
        // goes.
        let mut h = open("H_satin_overlap");
        assert_eq!(h.state().ed.doc.shapes[0].params.overlap, Some(true));
        h.get_by_label("Strokes").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[0].params.overlap, None);
        assert!(h.query_by_label("Overlapping").is_none());
    }

    #[test]
    fn a_small_tile_warns_once_by_size_or_the_explicit_tile() {
        use egui_kittest::kittest::NodeT;
        let mut d = three_squares();
        d.shapes[0].params.motif = Some(vec![vec![(0., 0.), (1., 1.)]]);
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        h.run_steps(12);
        let y = |h: &Harness<'_, Studio>, label: &str| {
            h.query_all_by_role(egui::accesskit::Role::Label)
                .find(|n| n.accesskit_node().value().as_deref() == Some(label))
                .unwrap_or_else(|| panic!("missing {label}")).rect().center().y
        };
        let warning = "Increase Size or Repeat spacing to at least 1.5 mm in both directions.";
        let at = y(&h, warning);
        assert!(y(&h, "Size") < at && at < y(&h, "Layout"));
        assert!(h.query_by_label_contains("The tile is too small").is_none());
        h.state_mut().ed.doc.shapes[0].params.tile = Some((1., 2.));
        h.run_steps(5);
        let at = y(&h, warning);
        assert!(y(&h, "Repeat spacing") < at && at < y(&h, "Angle"));
        h.state_mut().ed.doc.shapes[0].params.tile = Some((1.5, 2.));
        h.run_steps(5);
        assert!(h.query_by_label(warning).is_none());
    }

    #[test]
    fn a_single_satin_thread_opens_the_existing_picker() {
        let mut h = compact_harness(PanelId::Stitch, wide_satin_stroke());
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(10);
        let dock = h.state().ws.canvas_rect.right();
        let swatch = h.query_all_by_label("Thread color")
            .find(|n| n.rect().left() > dock).expect("the satin thread");
        let y = swatch.rect().center().y;
        assert!(h.query_all_by_label("+").any(|n| (n.rect().center().y - y).abs() < 3.));
        swatch.click();
        h.run_steps(4);
        assert!(h.state().picker.is_some());
        assert!(h.state().ed.doc.shapes[0].params.colors.is_none());
    }

    #[test]
    fn satin_thread_buttons_align_and_add_or_remove_a_color() {
        for compact in [false, true] {
            let mut h = compact_harness(PanelId::Stitch, wide_satin_stroke());
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(700.);
            h.state_mut().prefs.compact = compact;
            h.state_mut().prefs.set_fold("more-stitch", true);
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            let button = |h: &Harness<'_, Studio>, mark: &str| {
                let y = h.get_by_role_and_label(egui::accesskit::Role::Label, "Threads").rect().center().y;
                h.query_all_by_label(mark)
                    .find(|n| n.rect().y_range().contains(y))
                    .unwrap_or_else(|| panic!("missing {mark} at {y} in compact={compact}"))
                    .rect()
            };
            let add = button(&h, "+");
            press_at(&mut h, add.center());
            let colors = &h.state().ed.doc.shapes[0].params.colors;
            assert_eq!(colors.as_ref().map(Vec::len), Some(2), "compact={compact} add={add:?}");
            let remove = button(&h, "−");
            assert_eq!(button(&h, "+").y_range(), remove.y_range());
            press_at(&mut h, remove.center());
            assert!(h.state().ed.doc.shapes[0].params.colors.is_none(), "compact={compact} remove={remove:?}");
        }
    }





    #[test]
    fn pattern_fill_starters_are_pickable_and_edit_as_copies() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        h.get_by_label("More").click();
        h.run_steps(5);
        h.get_by_label("Pattern Fill").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params.pattern_id, Some(1));
        use egui_kittest::kittest::NodeT;
        h.query_all_by_role(egui::accesskit::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Waves"))
            .expect("pattern gallery").click();
        h.run_steps(5);
        for p in zigzag::document::patterns::STARTERS.iter().skip(1) {
            assert!(h.query_by_label(&p.name).is_some(), "missing {}", p.name);
        }
        h.get_by_label("Hearts").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params.pattern_id, Some(5));
        h.get_by_label("Texture").click();
        h.run_steps(5);
        let p = &h.state().ed.doc.shapes[0].params;
        assert_eq!(p.kind, Some(Kind::Fill));
        assert_eq!(p.pattern_id, Some(5));
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        assert!(h.state().pattern_editor.is_some());
        h.get_by_label("Save").click();
        h.run_steps(5);
        let d = &h.state().ed.doc;
        assert_eq!(d.settings.patterns.len(), 1);
        assert_eq!(d.shapes[0].params.pattern_id, Some(d.settings.patterns[0].id));
        assert!(d.pattern(5).unwrap().builtin());
        h.state_mut().run_action(crate::commands::Action::Undo);
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params.pattern_id, Some(5));
        assert!(h.state().ed.doc.settings.patterns.is_empty());
    }

    #[test]
    fn stitch_lengths_read_bare_numbers_in_the_selected_unit_and_accept_overrides() {
        use crate::units::{Unit, current, set_current};
        let old = current();
        for unit in Unit::ALL {
            let mut h = Harness::builder()
                .with_size(Vec2::new(300., 90.))
                .build_ui_state(move |ui, v: &mut f64| {
                    set_current(unit);
                    theme::length_of(ui, v, false, 0.01..=100., 0.01);
                }, 2.54);
            h.run_steps(4);
            assert_eq!(*h.state(), 2.54);
            for (text, want) in [("1", unit.mm()), ("1/4 in", 6.35), ("0.35 mm", 0.35)] {
                h.get_by_role(egui::Role::SpinButton).click();
                h.run_steps(3);
                h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
                h.event(egui::Event::Text(text.into()));
                h.run_steps(2);
                h.key_press(egui::Key::Enter);
                h.run_steps(4);
                assert!((*h.state() - want).abs() < 1e-7, "{unit:?} {text} became {}", h.state());
            }
        }
        set_current(old);
    }

    #[test]
    fn pattern_fill_fits_repeat_spacing_without_changing_the_motif() {
        let mut doc = three_squares();
        let p = &mut doc.shapes[0].params;
        zigzag::document::patterns::STARTERS[0].apply(p, false);
        p.kind = Some(Kind::Motif);
        p.tile = Some((10., 7.));
        let mut expected = p.clone();
        expected.tile = None;
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.advanced = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        h.get_by_label("Fit spacing to motif").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params, expected);
        assert!(h.query_by_label("Fit spacing to motif").is_none());
        assert!(h.query_by_label("Repeat spacing").is_some());
    }

    #[test]
    fn pattern_fill_measurements_follow_the_status_bar_without_resizing() {
        use crate::units::{Unit, current, set_current};
        use egui_kittest::kittest::NodeT;
        let old = current();
        let mut doc = three_squares();
        let p = &mut doc.shapes[0].params;
        zigzag::document::patterns::STARTERS[0].apply(p, false);
        p.kind = Some(Kind::Motif);
        p.len = Some(2.5);
        let original = p.clone();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().set_selection(&[0]);
        for unit in Unit::ALL {
            h.state_mut().dock.units = unit;
            set_current(unit);
            h.run_steps(6);
            let values: Vec<_> = h.query_all_by_role(egui::Role::SpinButton)
                .filter_map(|n| n.accesskit_node().numeric_value()).collect();
            for mm in [8., 5.5, 2.5] {
                assert!(values.iter().any(|&x| (x - mm / unit.mm()).abs() < 1e-5), "{unit:?} {values:?}");
            }
            let p = &h.state().ed.doc.shapes[0].params;
            assert_eq!(p.tile, original.tile);
            assert_eq!(p.motif, original.motif);
            assert_eq!(p.len, original.len);
        }
        set_current(old);
    }

    #[test]
    fn pattern_fill_canvas_saves_to_its_owner_even_after_tabs_move() {
        use crate::commands::Action;
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Edit on Canvas").click();
        h.run_steps(6);
        let s = h.state_mut();
        assert_eq!(s.tab_count(), 2);
        assert!(s.is_pattern_tab());
        assert_eq!(s.ed.doc.shapes.len(), 1);
        let flip = |s: &mut Studio| s.structural(|d| d.transform(&[0], [1.,0.,0.,-1.,0.,0.])).unwrap();
        flip(s);
        s.move_tab(1, 0);
        s.run_action(Action::Save);
        assert!(s.file_dialog.is_none() && !s.ed.modified);
        s.switch_tab(1);
        assert!(s.ed.modified);
        let id = s.ed.doc.shapes[0].params.pattern_id.unwrap();
        assert!(id >= 100);
        assert_eq!(s.ed.doc.settings.patterns.len(), 1);
        let first = s.ed.doc.pattern(id).unwrap().clone();
        assert_ne!(first.lines, s.ed.doc.pattern(1).unwrap().lines);
        assert_eq!(s.ed.doc.shapes[0].params.motif.as_ref(), Some(&first.lines));
        first.apply(&mut s.ed.doc.shapes[1].params, false);
        s.ed.doc.shapes[1].params.kind = Some(Kind::Fill);
        s.switch_tab(0);
        flip(s);
        assert!(s.save(None));
        s.switch_tab(1);
        assert_eq!(s.ed.doc.settings.patterns.len(), 1);
        let second = s.ed.doc.pattern(id).unwrap();
        assert_ne!(first.lines, second.lines);
        assert_eq!(s.ed.doc.shapes[1].params.motif.as_ref(), Some(&second.lines));
        assert_eq!(s.ed.doc.shapes[1].params.kind, Some(Kind::Fill));
        assert!(s.apply_history(crate::app::History::Undo));
        assert_eq!(s.ed.doc.pattern(id), Some(&first));
        s.switch_tab(0);
        flip(s);
        assert!(!s.save(None), "a stale tab cannot overwrite an undo");
        assert!(s.ed.modified);
        s.discard_tab(1);
        assert!(!s.is_pattern_tab());
    }

    #[test]
    fn pattern_fill_fit_spacing_on_line() {
        let mut d = three_squares();
        let mut pat = zigzag::document::patterns::STARTERS[0].clone();
        pat.lines = vec![vec![(0., 0.), (6., 0.)]];
        pat.id = d.save_pattern(pat.clone()).unwrap();
        pat.apply(&mut d.shapes[0].params, false);
        d.shapes[0].params.kind = Some(Kind::Motif);
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        let p = &h.state().ed.doc.shapes[0].params;
        assert!(zigzag::design::shape_motif(p).is_some());
        h.get_by_label("Fit spacing to motif").click();
        h.run_steps(6);
        let p = &h.state().ed.doc.shapes[0].params;
        assert!(
            zigzag::design::shape_motif(p).is_some(),
            "pattern silently lost"
        );
    }
    #[test]
    fn pattern_fill_edit_conflicting_pasted_swatch() {
        let mut a = three_squares();
        let mut custom = zigzag::document::patterns::STARTERS[0].clone();
        custom.name = "waves copy".into();
        custom.id = a.save_pattern(custom.clone()).unwrap();
        custom.apply(&mut a.shapes[0].params, false);
        a.shapes[0].params.kind = Some(Kind::Motif);
        let mut b = a.clone();
        let mut changed = custom.clone();
        changed.lines = vec![vec![(0., 0.), (5., 2.), (8., 0.)]];
        b.save_pattern(changed.clone()).unwrap();
        let f = a.copy(&[0]).unwrap();
        let i = b.paste(&f, zigzag::geom::P::new(0., 200.)).unwrap()[0];
        assert_eq!(b.shapes[i].params.pattern_id, None);
        let before = b.shapes[i].params.motif.clone();
        assert_ne!(b.shapes[0].params.motif, before);
        changed.lines[0][1] = (3., 1.);
        b.save_pattern(changed).unwrap();
        assert!(
            b.shapes[i].params.motif == before,
            "editing destination pattern overwrote pasted motif"
        );
    }
    #[test]
    fn pattern_fill_untouched_detailed_pattern() {
        let mut d = three_squares();
        let mut pat = zigzag::document::patterns::STARTERS[0].clone();
        pat.lines = vec![
            (0..201)
                .map(|i| (i as f64 / 20., (i % 2) as f64 * 2.))
                .collect(),
        ];
        pat.id = d.save_pattern(pat.clone()).unwrap();
        pat.apply(&mut d.shapes[0].params, false);
        d.shapes[0].params.kind = Some(Kind::Motif);
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Edit on Canvas").click();
        h.run_steps(6);
        let s = h.state_mut();
        assert!(s.is_pattern_tab());
        assert!(!s.ed.modified);
        assert!(s.save(None));
        s.switch_tab(0);
        assert_eq!(s.ed.doc.pattern(pat.id).unwrap().lines[0].len(), 201);
    }

    #[test]
    fn pattern_fill_recovered_pattern_tab() {
        let mut d = three_squares();
        let mut pat = zigzag::document::patterns::STARTERS[0].clone();
        pat.lines = vec![vec![(0., 0.), (4.345, 2.123), (9., 0.)]];
        pat.id = d.save_pattern(pat.clone()).unwrap();
        pat.apply(&mut d.shapes[0].params, false);
        d.shapes[0].params.kind = Some(Kind::Motif);
        let mut h = compact_harness(PanelId::Stitch, d);
        let dir = std::env::temp_dir().join(format!("zigzag-pattern-recovery-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        h.state_mut().session = crate::session::SessionState::in_dir(Some(dir.clone()));
        h.state_mut().ed.modified = true;
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Edit on Canvas").click();
        h.run_steps(6);
        let s = h.state_mut();
        assert!(s.is_pattern_tab());
        s.structural(|d| d.transform(&[0], [1., 0., 0., -1., 0., 0.]))
            .unwrap();
        s.flush_session();
        drop(h);
        let mut restored = Studio::with_file(None, None);
        restored.session = crate::session::SessionState::in_dir(Some(dir.clone()));
        assert!(restored.restore_session());
        assert_eq!(restored.tab_count(), 2);
        assert_eq!(restored.pattern_tabs.len(), 1);
        assert!(restored.is_pattern_tab());
        assert!(restored.save(None), "{}", restored.ws.status);
        restored.switch_tab(0);
        assert_ne!(restored.ed.doc.pattern(pat.id).unwrap().lines, pat.lines);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pattern_fill_untouched_custom_pattern() {
        let mut d = three_squares();
        let mut pat = zigzag::document::patterns::STARTERS[0].clone();
        pat.lines = vec![vec![(0., 0.), (4.345, 2.123), (9., 0.)]];
        pat.id = d.save_pattern(pat.clone()).unwrap();
        pat.apply(&mut d.shapes[0].params, false);
        d.shapes[0].params.kind = Some(Kind::Motif);
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Edit on Canvas").click();
        h.run_steps(6);
        let s = h.state_mut();
        assert!(s.is_pattern_tab());
        assert!(!s.ed.modified);
        assert!(s.save(None));
        s.switch_tab(0);
        assert_eq!(s.ed.doc.pattern(pat.id).unwrap().lines, pat.lines);
    }

    #[test]
    fn pattern_fill_canvas_cancel_and_invalid_save_leave_the_design_alone() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Edit on Canvas").click();
        h.run_steps(6);
        let s = h.state_mut();
        s.structural(|d| d.delete(0)).unwrap();
        assert!(!s.save(None));
        assert!(s.ed.modified);
        s.discard_tab(1);
        assert_eq!(s.ed.doc.shapes[0].params.pattern_id, Some(1));
        assert!(s.ed.doc.settings.patterns.is_empty());
        assert!(s.pattern_tabs.is_empty());
    }

    #[test]
    fn pattern_fill_gallery_draws_without_changing_mode_and_scrolls_under_its_header() {
        use egui_kittest::kittest::NodeT;
        let mut doc = three_squares();
        let p = &mut doc.shapes[0].params;
        p.kind = Some(Kind::Fill);
        zigzag::document::patterns::STARTERS[0].apply(p, false);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        let open = |h: &mut Harness<'_, Studio>, name: &str| {
            h.query_all_by_role(egui::Role::ComboBox)
                .find(|n| n.accesskit_node().value().as_deref() == Some(name))
                .expect("pattern gallery").click();
            h.run_steps(6);
        };
        open(&mut h, "Waves");
        h.get_by_label("Create Pattern…").click();
        h.run_steps(6);
        assert!(h.query_by_label("Save and Apply").is_none(), "nothing to save yet");
        h.get_by_label("Create on Canvas").click();
        h.run_steps(6);
        draw_pattern(h.state_mut(), "M0 0 L40 30 L80 0");
        h.run_steps(4);
        h.get_by_label("Save Pattern").click();
        h.run_steps(6);
        assert_eq!(h.state().tab_count(), 1);
        let d = &h.state().ed.doc;
        assert_eq!(d.settings.patterns.len(), 1);
        let pattern = &d.settings.patterns[0];
        assert_eq!(pattern.lines[0].len(), 3);
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Fill));
        assert_eq!(d.shapes[0].params.pattern_id, Some(pattern.id));
        assert!(d.shapes[1].params.pattern_id.is_none());

        open(&mut h, "Pattern 1");
        let add = h.get_by_label("Create Pattern…").rect();
        let first = h.get_by_label("Pattern 1").rect();
        let last = h.get_by_label("Ribbons").rect();
        h.hover_at(first.center());
        h.run_steps(2);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0., -600.),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(25);
        assert_eq!(h.get_by_label("Create Pattern…").rect(), add);
        assert!(h.get_by_label("Ribbons").rect().top() < last.top() - 20.);
        h.get_by_label("Ribbons").click();
        h.run_steps(6);
        assert_eq!(h.state().ed.doc.shapes[0].params.pattern_id, Some(48));
    }

    /// Draw a line in the pattern's tab in front: `M`/`L` path data, in
    /// design units.
    fn draw_pattern(s: &mut Studio, path: &str) {
        assert!(s.is_pattern_tab());
        let anchors = path
            .split(['M', 'L'])
            .filter(|p| !p.trim().is_empty())
            .map(|p| {
                let (x, y) = p.trim().split_once(' ').unwrap();
                zigzag::bezier::Anchor::corner(zigzag::geom::P::new(x.parse().unwrap(), y.parse().unwrap()))
            })
            .collect();
        let path = vec![zigzag::bezier::SubPath { anchors, closed: false }];
        s.structural(|d| d.add_drawing_path(&path, [0; 3], Kind::Run).map(|_| ())).unwrap();
    }

    /// Open the menu that says `name` now (the pattern gallery, its folder).
    fn open_gallery(h: &mut Harness<'_, Studio>, name: &str) {
        use egui_kittest::kittest::NodeT;
        h.query_all_by_role(egui::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some(name))
            .expect("the menu").click();
        h.run_steps(6);
    }

    #[test]
    fn the_pattern_gallery_is_as_tall_as_its_folder_needs_there_and_back() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        let mut one = zigzag::document::patterns::STARTERS[0].clone();
        (one.id, one.name, one.folder) = (0, "Only".into(), "One".into());
        h.state_mut().ed.doc.save_pattern(one).unwrap();
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        // (The first swatch is one's own.)
        open_gallery(&mut h, "Only");
        // The menu's own height.
        let tall = |h: &Harness<'_, Studio>| {
            // (The smallest area "+", in its header, is in.)
            let plus = h.get_by_label("Create Pattern…").rect();
            h.ctx.memory(|m| m.areas().visible_layer_ids().iter()
                .filter_map(|l| m.area_rect(l.id)).filter(|r| r.contains_rect(plus))
                .map(|r| r.height()).fold(f32::INFINITY, f32::min))
        };
        let all = tall(&h);
        assert!(all > 120.0, "{all}");
        let pick = |h: &mut Harness<'_, Studio>, now: &str, folder: &str| {
            h.get_by_label(now).click();
            h.run_steps(6);
            h.get_by_label(folder).click();
            h.run_steps(8);
        };
        pick(&mut h, "All", "One");
        assert!(h.query_by_label("Chevrons").is_none());
        let one = tall(&h);
        assert!(one < all - 40.0, "{one} of {all}");
        pick(&mut h, "One", "All");
        assert!((tall(&h) - all).abs() < 1.0, "{} of {all}", tall(&h));
    }

    #[test]
    fn a_pattern_made_on_the_canvas_goes_to_its_shape_and_folder() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        open_gallery(&mut h, "Waves");
        h.get_by_label("Create Pattern…").click();
        h.run_steps(6);
        // A folder of its own, by the menu.
        open_gallery(&mut h, "My patterns");
        assert!(h.query_by_label("Nature").is_some());
        h.get_by_label("New Folder…").click();
        h.run_steps(4);
        h.event(egui::Event::Text("Quilts".into()));
        h.run_steps(3);
        h.get_by_label("Create on Canvas").click();
        h.run_steps(6);
        let s = h.state();
        assert!(s.is_pattern_tab() && s.ed.doc.shapes.is_empty() && !s.ed.modified);
        assert_eq!(s.ws.tool, crate::app::Tool::Pen);
        // The Pen's own options keep clear of the bar.
        let bar = h.get_by_label("Save Pattern").rect();
        let pen = h.ctx.memory(|m| m.areas().visible_layer_ids().iter()
            .filter_map(|l| m.area_rect(l.id)).filter(|r| r.height() < 60.0 && r.intersects(bar)).count());
        assert_eq!(pen, 1, "only its own bar is there");
        // Nothing drawn: said, and it stays.
        h.get_by_label("Save Pattern").click();
        h.run_steps(4);
        assert!(h.state().is_pattern_tab());
        assert_eq!(h.state().ws.status, "Draw the pattern first, then save it.");
        draw_pattern(h.state_mut(), "M0 0 L50 30 L100 0");
        h.run_steps(3);
        // The shape it was for has gone: the pattern's kept all the same.
        let owner = 0;
        h.state_mut().visit(owner, |s| s.structural(|d| d.delete(0))).unwrap();
        h.get_by_label("Save Pattern").click();
        h.run_steps(6);
        let s = h.state();
        assert_eq!((s.tab_count(), s.is_pattern_tab()), (1, false));
        let p = &s.ed.doc.settings.patterns[0];
        assert_eq!((p.folder.as_str(), p.lines[0].len()), ("Quilts", 3));
        assert!(s.ed.doc.shapes.iter().all(|s| s.params.pattern_id != Some(p.id)));
    }

    #[test]
    fn canceling_a_pattern_tab_goes_back_and_asks_only_for_a_drawing() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        for draws in [false, true] {
            h.get_by_label("Edit Pattern").click();
            h.run_steps(5);
            h.get_by_label("Edit on Canvas").click();
            h.run_steps(6);
            if draws {
                draw_pattern(h.state_mut(), "M0 0 L50 30");
                h.run_steps(3);
            }
            h.get_by_label("Cancel").click();
            h.run_steps(6);
            assert_eq!(h.state().is_pattern_tab(), draws);
            assert_eq!(h.state().tabs.asking, draws);
        }
        assert!(h.state().ed.doc.settings.patterns.is_empty());
    }

    #[test]
    fn a_new_pattern_tab_comes_back_after_a_crash() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        let dir = std::env::temp_dir().join(format!("zigzag-new-pattern-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        h.state_mut().session = crate::session::SessionState::in_dir(Some(dir.clone()));
        h.state_mut().ed.modified = true;
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        open_gallery(&mut h, "Waves");
        h.get_by_label("Create Pattern…").click();
        h.run_steps(6);
        h.get_by_label("Create on Canvas").click();
        h.run_steps(6);
        draw_pattern(h.state_mut(), "M0 0 L50 30 L100 0");
        h.state_mut().flush_session();
        drop(h);
        let mut back = Studio::with_file(None, None);
        back.session = crate::session::SessionState::in_dir(Some(dir.clone()));
        assert!(back.restore_session());
        assert!(back.is_pattern_tab());
        assert!(back.save(None), "{}", back.ws.status);
        back.switch_tab(0);
        let d = &back.ed.doc;
        assert_eq!(d.shapes[0].params.pattern_id, Some(d.settings.patterns[0].id));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A Texture's own settings are parted from the fill's under them.
    #[test]
    fn a_divider_parts_a_textures_settings_from_its_fills() {
        let mut d = three_squares();
        zigzag::document::patterns::STARTERS[0].apply(&mut d.shapes[0].params, false);
        d.shapes[0].params.kind = Some(Kind::Fill);
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        let top = |h: &Harness<'_, Studio>, name: &str| h.query_all_by_label(name).next().expect(name).rect().top();
        let row = top(&h, "Spacing") - top(&h, "Angle");
        let parted = top(&h, "Angle") - top(&h, "Pattern only");
        assert!(parted > row + 15.0, "{parted} from Pattern only to Angle, {row} from row to row");
    }

    #[test]
    fn a_texture_can_be_only_its_pattern_with_longer_stitches() {
        let mut doc = three_squares();
        let p = &mut doc.shapes[0].params;
        zigzag::document::patterns::STARTERS[0].apply(p, false);
        p.kind = Some(Kind::Fill);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        assert_eq!(h.query_all_by_label("Length").count(), 0, "an advanced one, unset");
        h.get_by_label("Pattern only").click();
        h.run_steps(6);
        let p = &h.state().ed.doc.shapes[0].params;
        assert!(p.pattern_only() && p.len.is_none(), "{p:?}");
        assert_eq!(p.fill_len(&h.state().ed.doc.settings.fabric()), 12.0);
        assert!(h.query_all_by_label("Length").count() > 0);
        h.get_by_label("Pattern only").click();
        h.run_steps(6);
        assert_eq!(h.state().ed.doc.shapes[0].params.only_pattern, Some(false));
        // A motif fill has no needle points off it to leave out.
        h.get_by_label("Motif").click();
        h.run_steps(6);
        assert!(h.query_by_label("Pattern only").is_none());
    }

    #[test]
    fn pattern_fill_gallery_moves_designs_and_folders_without_applying_them() {
        use egui_kittest::kittest::NodeT;
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        h.query_all_by_role(egui::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Waves"))
            .unwrap().click();
        h.run_steps(6);
        let move_onto = |h: &mut Harness<'_, Studio>, from: &str, to: &str| {
            let a = h.get_by_label(from).rect().center();
            let b = h.get_by_label(to).rect().center();
            drag(h, a, b);
        };
        assert!(h.query_by_label("Floral").is_none());
        h.get_by_label("All").click();
        h.run_steps(6);
        move_onto(&mut h, "Borders", "Floral");
        assert_eq!(h.state().ed.doc.settings.pattern_folders()[0], "Borders");
        h.get_by_label("Floral").click();
        h.run_steps(6);
        assert!(h.query_by_label("Chevrons").is_none());
        h.get_by_label("Floral").click();
        h.run_steps(6);
        h.get_by_label("All").click();
        h.run_steps(6);
        move_onto(&mut h, "Hearts", "Chevrons");
        assert_eq!(h.state().ed.doc.settings.swatches()[1].name, "Hearts");
        let at = h.get_by_label("Hearts").rect().center();
        let menu = h.get_by_label("All").rect().center();
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.hover_at(menu);
        h.run_steps(6);
        let dest = h.get_by_label("Floral").rect().center();
        h.hover_at(dest);
        h.run_steps(2);
        h.drop_at(dest);
        h.run_steps(5);
        let d = &h.state().ed.doc;
        assert_eq!(d.settings.gallery.folder(d.pattern(5).unwrap()), "Floral");
        assert_eq!(d.shapes[0].params.pattern_id, Some(1));
        h.get_by_label("All").click();
        h.run_steps(6);
        h.get_by_label("Floral").click();
        h.run_steps(6);
        h.get_by_label("Hearts");
        assert!(h.query_by_label("Chevrons").is_none());
        h.get_by_label("Daisies").click();
        h.run_steps(6);
        h.query_all_by_role(egui::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Daisies"))
            .unwrap().click();
        h.run_steps(6);
        h.get_by_label("All");
        h.get_by_label("Chevrons");
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        let d = &h.state().ed.doc;
        assert_ne!(d.settings.gallery.folder(d.pattern(5).unwrap()), "Floral");
    }

    #[test]
    fn pattern_fill_browses_folders_and_imports_one_svg_as_one_swatch() {
        use egui_kittest::kittest::NodeT;
        use crate::file_dialog::Then;
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(6);
        h.query_all_by_role(egui::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Waves"))
            .unwrap().click();
        h.run_steps(6);
        h.get_by_label("All").click();
        h.run_steps(6);
        h.get_by_label("Floral").click();
        h.run_steps(6);
        assert!(h.query_by_label("Daisies").is_some());
        assert!(h.query_by_label("Clover").is_some());
        assert!(h.query_by_label("Pebbles").is_none());
        h.get_by_label("Create Pattern…").click();
        h.run_steps(5);
        h.get_by_label("Import SVG…");
        let path = std::env::temp_dir().join(format!("zigzag-tile-{}.svg",std::process::id()));
        std::fs::write(&path, "invalid").unwrap();
        h.state_mut().file_chosen(Then::ImportPattern, Some(path.clone()), None);
        h.run_steps(4);
        h.get_by_label("Choose a simpler SVG with visible lines or shapes.");
        assert!(h.state().ed.doc.settings.patterns.is_empty());
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
            <rect x="1" y="1" width="4" height="4" fill="red" stroke="blue"/>
            <g transform="translate(10,2)"><path stroke="green" fill="none" d="M0 0 L5 3"/></g>
        </svg>"#;
        std::fs::write(&path,svg).unwrap();
        h.state_mut().file_chosen(Then::ImportPattern, Some(path.clone()), None);
        std::fs::remove_file(&path).unwrap();
        h.run_steps(5);
        assert!(h.state().ed.doc.settings.patterns.is_empty());
        h.get_by_label("Save and Apply").click();
        h.run_steps(5);
        let d = &h.state().ed.doc;
        assert_eq!(d.shapes.len(),3);
        let swatch = &d.settings.patterns[0];
        assert_eq!(swatch.folder, "Floral");
        assert_eq!(swatch.lines.len(),2);
        assert_eq!(swatch.lines[1],vec![(9.,1.),(14.,4.)]);
        assert_eq!(d.shapes[0].params.pattern_id,Some(swatch.id));
        assert_eq!(d.shapes[0].params.kind,Some(Kind::Motif));
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        assert!(h.state().ed.doc.settings.patterns.is_empty());
    }

    #[test]
    fn pattern_fill_from_one_line_leaves_the_source_and_can_be_used_later() {
        use crate::commands::Action;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <path stroke="red" fill="none" d="M1 2 L7 2"/>
            <rect x="10" y="10" width="30" height="20"/>
        </svg>"#;
        let d = zigzag::document::Document::from_svg(svg, "line", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, d);
        h.state_mut().set_selection(&[0]);
        assert!(h.state().action_enabled(Action::CreatePattern));
        h.state_mut().run_action(Action::CreatePattern);
        h.run_steps(5);
        h.get_by_label("Save").click();
        h.run_steps(5);
        let d = &h.state().ed.doc;
        assert_eq!(d.shapes.len(), 2);
        assert_eq!(d.settings.patterns.len(), 1);
        let id = d.settings.patterns[0].id;
        h.state_mut().set_selection(&[1]);
        h.state_mut().run_action(Action::Kind(Kind::Motif));
        h.run_steps(5);
        let p = &h.state().ed.doc.shapes[1].params;
        assert_eq!(p.pattern_id, Some(id));
        assert!(zigzag::design::shape_motif(p).is_some());
        h.get_by_label("Edit Pattern").click();
        h.run_steps(5);
        h.get_by_label("Remove from gallery").click();
        h.run_steps(5);
        let d = &h.state().ed.doc;
        assert!(d.settings.patterns.is_empty());
        assert_eq!(d.shapes[1].params.pattern_id, None);
        assert!(zigzag::design::shape_motif(&d.shapes[1].params).is_some());
    }

    #[test]
    fn a_motif_shows_in_the_stitch_panel_and_comes_off_again() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
              <rect id="tile_fill_motif=0:2+2:0+4:2+2:4+0:2" x="10" y="10" width="30" height="30" fill="#2a6ab0"/>
            </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        for row in ["Pattern", "Repeat spacing", "Layout"] {
            assert!(h.query_by_label(row).is_some(), "{row}");
        }
        h.get_by_label("Remove").click();
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[0].params.motif.is_none());
        assert!(h.query_by_label("Layout").is_none());
        // A plain fill has no Pattern row, with every setting shown too:
        // there'd be nothing in it.
        h.state_mut().prefs.advanced = true;
        h.run_steps(3);
        assert!(h.query_by_label("Pattern").is_none());
        assert!(h.query_by_label_contains("Use as Motif.").is_none());
    }

    fn satin_arrow(h: &Harness<'_, Studio>, label: &str) -> Rect {
        use egui_kittest::kittest::NodeT;
        let label = if label == "Stitch" { "Options" } else { label };
        h.query_all_by_role_and_label(egui::accesskit::Role::Button, label)
            .find(|n| n.accesskit_node().supports_expand_collapse())
            .unwrap_or_else(|| panic!("no {label} disclosure"))
            .rect()
    }

    fn toggle_satin_details(h: &mut Harness<'_, Studio>, label: &str) {
        let at = satin_arrow(h, label).center();
        h.hover_at(at);
        h.run_steps(2);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(6);
    }

    #[test]
    fn satin_arrows_align_and_settings_have_room_inside_their_frames() {
        use egui::accesskit::Role;
        for compact in [false, true] {
            let mut doc = three_red_squares();
            let p = &mut doc.shapes[0].params;
            p.kind = Some(Kind::Satin);
            p.lean = Some(9.0);
            p.satin_underlay = Some(underlay::ZIGZAG);
            let mut h = compact_harness(PanelId::Stitch, doc);
            // (Tall enough for each satin setting open below the stitch
            // type tiles, without scrolling.)
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(700.0);
            h.state_mut().prefs.compact = compact;
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);

            let underlay = satin_arrow(&h, "Underlay");
            for (name, last_tab, first, last) in [
                ("Shape", "Border", "Corners", "Corners"),
                ("Stitch", "", "Short stitches", "Edge"),
                ("Underlay", "", "Inset", "Zigzag gap"),
            ] {
                let arrow = satin_arrow(&h, name);
                assert!(!h.output().shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Rect(r) if r.rect == arrow && r.stroke.width > 0.0
                )), "unexpected border on {name} in compact={compact}");
                assert!(arrow.width() > arrow.height(), "room for {name}'s ellipsis and chevron");
                assert_eq!(arrow.x_range(), underlay.x_range(), "{name} compact={compact}");
                if name == "Stitch" {
                    assert!(h.query_by_label("Zig-zag").is_none());
                }
                let control = h.query_by_role_and_label(Role::Tab, last_tab)
                    .or_else(|| h.query_by_role_and_label(Role::ComboBox, name))
                    .unwrap_or_else(|| panic!("no {name} selector in compact={compact}"))
                    .rect();
                assert!(control.right() < arrow.left() && control.y_range().contains(arrow.center().y),
                    "{name} compact={compact}: {control:?} {arrow:?}");
                toggle_satin_details(&mut h, name);
                let row = |label: &str| {
                    h.query_all_by_label(label)
                        .map(|n| n.rect())
                        .reduce(Rect::union)
                        .unwrap_or_else(|| panic!("missing {label}"))
                };
                let rows = row(first).union(row(last));
                let gap = if compact { theme::space::XS } else { theme::space::S };
                assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Rect(r) if r.stroke.width > 0.0
                        && r.fill == Color32::TRANSPARENT
                        && r.rect.top() >= arrow.bottom() + gap - 0.5
                        && r.rect.shrink(7.0).contains_rect(rows)
                )), "{name} compact={compact}: {arrow:?} {rows:?}");
                toggle_satin_details(&mut h, name);
            }
        }
    }

    #[test]
    fn satin_auto_split_keeps_length_and_variation_together() {
        use egui::accesskit::Role;
        for compact in [false, true] {
            let mut doc = three_red_squares();
            for shape in &mut doc.shapes {
                shape.params.kind = Some(Kind::Satin);
                shape.params.split = Some(12.);
            }
            doc.shapes[0].params.split_random = Some(25.);
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(800.);
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(10);
            let undo = h.state().ed.undo.len();
            toggle_satin_details(&mut h, "Stitch");
            let check = |name| h.get_by_role_and_label(Role::CheckBox, name).rect();
            assert!(check("Short stitches").bottom() < check("Even").top());
            assert_eq!(h.state().ed.undo.len(), undo);
            let slider = |h: &Harness<'_, Studio>| {
                h.query_by_role_and_label(Role::Slider, "Vary split").map(|n| n.rect())
            };
            let bar = slider(&h);
            assert_eq!(bar.is_none(), compact);
            if let Some(bar) = bar {
                assert!((32.0..=68.0).contains(&bar.width()), "{bar:?}");
                h.drag_at(bar.center());
                h.run_steps(2);
                h.hover_at(bar.right_center());
                h.run_steps(3);
                h.drop_at(bar.right_center());
                h.run_steps(4);
            } else {
                h.get_by_label("Vary split").click();
                h.run_steps(3);
                h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
                h.event(egui::Event::Text("100".into()));
                h.run_steps(2);
                h.key_press(egui::Key::Enter);
                h.run_steps(4);
            }
            let amounts = |h: &Harness<'_, Studio>| {
                [0, 1].map(|i| h.state().ed.doc.shapes[i].params.satin_split_random_pct())
            };
            assert_eq!(amounts(&h), [100.; 2]);
            assert_eq!(slider(&h), bar);
            let enabled = h.get_by_role_and_label(Role::CheckBox, "Auto split");
            let length = h.get_by_role_and_label(Role::Slider, "Split length").rect();
            let number = h.get_by_label(if compact { "Vary split" } else { "Vary split (%)" }).rect();
            let mut row = vec![enabled.rect(), length];
            row.extend(bar);
            row.push(number);
            for pair in row.windows(2) {
                assert!(pair[0].right() < pair[1].left(), "{row:?}");
                assert!((pair[0].center().y - pair[1].center().y).abs() < 1., "{row:?}");
            }
            assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Rect(r) if r.stroke.width > 0. && r.fill == Color32::TRANSPARENT
                    && r.rect.shrink(5.).contains_rect(enabled.rect().union(number))
            )), "compact={compact}: {row:?}");
            enabled.click();
            h.run_steps(6);
            assert!(h.query_by_label("Vary split").is_none());
            assert!(h.query_by_label("Split length").is_none());
            h.get_by_role_and_label(Role::CheckBox, "Auto split").click();
            h.run_steps(6);
            assert_eq!(amounts(&h), [100.; 2]);
            assert!(h.query_by_label("Vary split").is_some());
            for _ in 0..3 {
                h.state_mut().run_action(crate::commands::Action::Undo);
                h.run_steps(4);
            }
            assert_eq!(amounts(&h), [25., 0.]);
        }
    }

    #[test]
    fn satin_edge_mode_keeps_split_settings_and_recalls_each_side() {
        use egui::accesskit::Role;
        let mut doc = three_red_squares();
        for s in &mut doc.shapes {
            s.params.kind = Some(Kind::Satin);
            s.params.split_random = Some(32.);
        }
        doc.shapes[1].params.edge_b = Some(27.);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(800.);
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(8);
        toggle_satin_details(&mut h, "Stitch");
        let amounts = |h: &Harness<'_, Studio>| {
            [0, 1].map(|j| h.state().ed.doc.shapes[j].params.satin_edges())
        };
        let sliders = |h: &Harness<'_, Studio>, visible| {
            for label in ["Vary edge A", "Vary edge B"] {
                assert_eq!(h.query_by_role_and_label(Role::Slider, label).is_some(), visible);
            }
        };
        let choose = |h: &mut Harness<'_, Studio>, mode: &str| {
            h.get_by_role_and_label(Role::Tab, mode).click();
            h.run_steps(6);
        };
        let original = amounts(&h);
        let undo = h.state().ed.undo.len();
        sliders(&h, false);
        choose(&mut h, "Random");
        sliders(&h, true);
        let varied = [[0.15; 2], [0., 0.27]];
        assert_eq!(amounts(&h), varied);
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        choose(&mut h, "Straight");
        sliders(&h, false);
        assert_eq!(amounts(&h), [[0.; 2]; 2]);
        choose(&mut h, "Random");
        sliders(&h, true);
        assert_eq!(amounts(&h), varied);
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.split_random == Some(32.)));
        for expected in [[[0.; 2]; 2], varied, original] {
            h.state_mut().run_action(crate::commands::Action::Undo);
            h.run_steps(4);
            assert_eq!(amounts(&h), expected);
        }
    }

    #[test]
    fn satin_brush_and_stitch_menus_align_in_both_layouts() {
        use egui::accesskit::Role;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40">
          <path id="ribbon_satin_w=5_lean=5" fill="none" stroke="#008888" stroke-width="5" d="M5 20 Q35 5 65 20"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "ribbon", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.set_fold("more-stitch", true);
        h.state_mut().set_selection(&[0]);
        for compact in [false, true] {
            h.state_mut().prefs.compact = compact;
            h.run_steps(10);
            let menu = |name| h.get_by_role_and_label(Role::ComboBox, name).rect();
            let brush = menu("Brush");
            let stitch = menu("Stitch");
            use egui_kittest::kittest::NodeT;
            let selected = h.get_by_role_and_label(Role::ComboBox, "Brush");
            assert_eq!(selected.accesskit_node().value().as_deref(), Some("Round"));
            assert_eq!(brush.left(), stitch.left(), "compact={compact}");
            if compact {
                assert!(brush.width() <= 41., "{brush:?}");
            } else {
                assert_eq!(brush.right(), stitch.right());
            }
            let density = h.get_by_role_and_label(Role::Slider, "Density").rect();
            assert_eq!(menu("Underlay").x_range(), density.x_range(), "compact={compact}");
            if compact {
                // Both are as wide as their icon needs.
                assert_eq!(stitch.x_range(), brush.x_range());
            } else {
                assert_eq!(stitch.x_range(), density.x_range());
            }
            // Its options are in line with the row below's all the same.
            assert!(density.right() < satin_arrow(&h, "Stitch").left());
            assert_eq!(satin_arrow(&h, "Stitch").x_range(), satin_arrow(&h, "Underlay").x_range());
        }
    }

    #[test]
    fn the_stitch_menu_names_its_choice_beside_the_icon_unless_mixed() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::NodeT;
        use zigzag::stitch::satin::SatinStyle;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40">
          <path id="a_satin_w=5" fill="none" stroke="#008888" stroke-width="5" d="M5 10H65"/>
          <path id="b_satin_w=5" fill="none" stroke="#008888" stroke-width="5" d="M5 30H65"/>
        </svg>"##;
        for compact in [false, true] {
            let doc = zigzag::document::Document::from_svg(svg, "lines", None).unwrap();
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().prefs.set_fold("more-stitch", true);
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(10);
            let now = |h: &Harness<'_, Studio>| {
                h.get_by_role_and_label(Role::ComboBox, "Stitch").accesskit_node().value()
            };
            assert_eq!(now(&h).as_deref(), Some("Satin"), "compact={compact}");
            h.state_mut().ed.doc.shapes[1].params.style = Some(SatinStyle::Zigzag);
            h.run_steps(10);
            assert_eq!(now(&h).as_deref(), Some(theme::MIXED), "compact={compact}");
            // One picked for both.
            h.get_by_role_and_label(Role::ComboBox, "Stitch").click();
            h.run_steps(6);
            h.get_by_label("S-stitch").click();
            h.run_steps(6);
            assert_eq!(now(&h).as_deref(), Some("S-stitch"), "compact={compact}");
            for i in [0, 1] {
                assert_eq!(h.state().ed.doc.shapes[i].params.style, Some(SatinStyle::SStitch));
            }
        }
    }

    #[test]
    fn a_borders_brush_is_in_its_shape_details_and_a_lines_is_always_there() {
        use egui::accesskit::Role;
        use zigzag::stitch::satin::SatinBrush;
        for compact in [false, true] {
            let mut doc = three_red_squares();
            doc.shapes[0].params.kind = Some(Kind::Satin);
            doc.shapes[0].params.border = Some(true);
            doc.shapes[0].params.satin_brush = Some(SatinBrush::Flat);
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(800.);
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            let brush = |h: &Harness<'_, Studio>| h.query_by_role_and_label(Role::ComboBox, "Brush").is_some();
            let angle = |h: &Harness<'_, Studio>| h.query_by_role_and_label(Role::Slider, "Angle").is_some();
            assert!(!brush(&h) && !angle(&h), "compact={compact}");
            toggle_satin_details(&mut h, "Shape");
            assert!(brush(&h) && angle(&h), "compact={compact}");
            // Another brush, picked there.
            h.get_by_role_and_label(Role::ComboBox, "Brush").click();
            h.run_steps(6);
            h.get_by_label("Tapered").click();
            h.run_steps(6);
            assert_eq!(h.state().ed.doc.shapes[0].params.satin_brush, Some(SatinBrush::Tapered));
            assert!(brush(&h) && !angle(&h), "compact={compact}");

            let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40">
              <path id="line_satin_w=5" fill="none" stroke="#008888" stroke-width="5" d="M5 20 Q35 5 65 20"/>
            </svg>"##;
            let doc = zigzag::document::Document::from_svg(svg, "line", None).unwrap();
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            assert!(brush(&h), "compact={compact}");
        }
    }

    #[test]
    fn satin_corner_options_show_the_choice_and_apply_to_mixed_lines() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::NodeT;
        use zigzag::stitch::satin::SatinCorner;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <path id="a_satin_w=4" fill="none" stroke="#198874" stroke-width="4" d="M5 5V30H25"/>
            <path id="b_satin_w=4_corner=mitre" fill="none" stroke="#198874" stroke-width="4" d="M35 5V30H55"/>
        </svg>"##;
        for compact in [false, true] {
            let doc = zigzag::document::Document::from_svg(svg, "corners", None).unwrap();
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().prefs.set_fold("more-stitch", true);
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(800.);
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(10);
            assert!(h.query_by_role_and_label(Role::ComboBox, "Corner").is_none());
            toggle_satin_details(&mut h, "Stitch");
            let menu = h.get_by_role_and_label(Role::ComboBox, "Corner");
            assert_eq!(menu.accesskit_node().value().as_deref(), Some(theme::MIXED));
            // As wide as the sliders (less its section's inset in
            // Compact), not the panel.
            let density = h.get_by_role_and_label(Role::Slider, "Density").rect();
            assert!((menu.rect().width() - density.width()).abs() <= 8., "{:?} {density:?}", menu.rect());
            let edge = if compact {
                h.get_by_role_and_label(Role::ComboBox, "Edge")
            } else {
                h.get_by_role_and_label(Role::Tab, "Straight")
            };
            assert!(menu.rect().bottom() < edge.rect().top());
            let corners = |h: &Harness<'_, Studio>| [0, 1].map(|i| h.state().ed.doc.shapes[i].params.satin_corner);
            let before = corners(&h);
            assert_eq!(before, [None, Some(SatinCorner::Mitered)]);
            for (label, expected) in [
                ("Hand sewn", Some(SatinCorner::HandSewn)),
                ("Mitred", Some(SatinCorner::Mitered)),
                ("Capped", Some(SatinCorner::Capped)),
                ("Auto", None),
            ] {
                h.get_by_role_and_label(Role::ComboBox, "Corner").click();
                h.run_steps(4);
                h.get_by_label(label).click();
                h.run_steps(6);
                assert_eq!(corners(&h), [expected; 2]);
                let menu = h.get_by_role_and_label(Role::ComboBox, "Corner");
                assert_eq!(menu.accesskit_node().value().as_deref(), Some(label));
            }
            for _ in 0..4 {
                h.state_mut().run_action(crate::commands::Action::Undo);
                h.run_steps(4);
            }
            assert_eq!(corners(&h), before);
        }
    }

    #[test]
    fn opening_satin_edges_reveals_the_controls_in_a_short_panel() {
        use egui::accesskit::Role;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40">
          <path id="ribbon_satin_w=5" fill="none" stroke="#008888" stroke-width="5" d="M5 20 Q35 5 65 20"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "ribbon", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(400.);
        h.state_mut().set_selection(&[0]);
        h.run_steps(10);
        let foot = h.get_by_label("Stitch panel height").rect().top();
        let start = satin_arrow(&h, "Stitch").top();
        toggle_satin_details(&mut h, "Stitch");
        h.run_steps(25);
        let random = h.get_by_role_and_label(Role::Tab, "Random");
        assert!(random.rect().bottom() <= foot);
        assert!(satin_arrow(&h, "Stitch").top() < start);
        random.click();
        h.run_steps(30);
        let last = h.get_by_role_and_label(Role::Slider, "Vary edge B").rect();
        assert!(last.bottom() <= foot, "{last:?} below {foot}");
    }

    #[test]
    fn satin_edge_can_be_dragged_through_zero_without_auto_split() {
        use egui::accesskit::Role;
        let mut doc = three_red_squares();
        let p = &mut doc.shapes[0].params;
        p.kind = Some(Kind::Satin);
        p.edge_a = Some(20.);
        p.split = Some(0.);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(800.);
        h.state_mut().set_selection(&[0]);
        h.run_steps(8);
        toggle_satin_details(&mut h, "Stitch");
        assert!(h.query_by_label("Vary split").is_none());
        let bar = h.get_by_role_and_label(Role::Slider, "Vary edge A").rect();
        h.hover_at(bar.center());
        h.run_steps(2);
        h.drag_at(bar.center());
        h.run_steps(1);
        h.hover_at(bar.left_center());
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_edges(), [0.; 2]);
        assert!(h.query_by_label("Vary edge A").is_some());
        h.hover_at(bar.right_center());
        h.run_steps(2);
        h.drop_at(bar.right_center());
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_edges(), [0.4, 0.]);
        h.get_by_role_and_label(Role::Tab, "Straight").click();
        h.run_steps(4);
        assert!(h.query_by_label("Vary edge A").is_none());
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_edges(), [0.; 2]);
        assert_eq!(h.state().ed.doc.shapes[0].params.satin_split(), None);
    }

    #[test]
    fn satin_edge_sliders_show_the_corresponding_rail_without_editing() {
        use egui::accesskit::Role;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="50mm" viewBox="0 0 80 50">
          <path id="band_satin_w=5_edgea=20_edgeb=10" fill="none" stroke="#840053" stroke-width="5" d="M5 12 C30 42 48 10 74 20"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "band", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(760.);
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(8);
        let undo = h.state().ed.undo.len();
        toggle_satin_details(&mut h, "Stitch");
        let info = h.state().ws.satin_info(&h.state().ed, 0);
        let (a, b) = &info.rails[0];
        let shown = |h: &Harness<'_, Studio>, edge: &[zigzag::geom::P]| {
            let ws = &h.state().ws;
            let first = ws.view.to_screen(ws.canvas_rect, edge[0]);
            h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Path(p)
                if p.stroke.width == 4. && p.points.first().is_some_and(|q| q.distance(first) < 0.5)))
        };
        for (name, near, far) in [("Vary edge A", a, b), ("Vary edge B", b, a)] {
            let pos = h.get_by_role_and_label(Role::Slider, name).rect().center();
            h.hover_at(pos);
            h.run_steps(4);
            assert!(shown(&h, near) && !shown(&h, far), "{name}");
        }
        h.hover_at(h.state().ws.canvas_rect.center());
        h.run_steps(4);
        assert!(!shown(&h, a) && !shown(&h, b));
        assert_eq!(h.state().ed.undo.len(), undo);
    }

    #[test]
    fn satin_disclosures_follow_the_shape_and_keep_edits() {
        use egui::accesskit::Role;
        for compact in [false, true] {
            let mut doc = three_red_squares();
            let p = &mut doc.shapes[0].params;
            p.kind = Some(Kind::Satin);
            p.lean = Some(9.0);
            p.satin_underlay = Some(underlay::CONTOUR);
            let mut h = compact_harness(PanelId::Stitch, doc);
            // (Tall enough for each satin setting open below the stitch
            // type tiles, without scrolling.)
            h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(700.0);
            h.state_mut().prefs.compact = compact;
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            let undo = h.state().ed.undo.len();
            for label in ["Corners", "Short stitches", "Even", "Lean", "Auto split", "Vary edge A", "Vary edge B", "Inset"] {
                assert!(h.query_by_label(label).is_none(), "{label} starts folded");
            }
            toggle_satin_details(&mut h, "Stitch");
            for label in ["Short stitches", "Even", "Lean", "Auto split", "Vary split", "Edge"] {
                assert!(h.query_by_label(label).is_some(), "{label} opens with Stitch");
            }
            for label in ["Vary edge A", "Vary edge B"] {
                assert!(h.query_by_label(label).is_none(), "{label} waits for Random");
            }
            if let Some(menu) = h.query_by_role_and_label(Role::ComboBox, "Edge") {
                menu.click();
                h.run_steps(6);
                assert!(h.query_by_label("Random").is_some());
                h.get_by_label("Straight").click();
                h.run_steps(4);
            } else {
                assert!(h.query_by_role_and_label(Role::Tab, "Straight").is_some());
                assert!(h.query_by_role_and_label(Role::Tab, "Random").is_some());
            }
            toggle_satin_details(&mut h, "Shape");
            assert!(h.query_by_label("Corners").is_some());
            assert!(h.query_by_label("Lean").is_some());
            toggle_satin_details(&mut h, "Stitch");
            assert!(h.query_by_label("Lean").is_none());
            assert_eq!(h.state().ed.doc.shapes[0].params.lean, Some(9.0));
            assert_eq!(h.state().ed.undo.len(), undo);
            // When the segments can't fit beside the arrow, use the menu.
            if let Some(menu) = h.query_by_role_and_label(Role::ComboBox, "Shape") {
                menu.click();
                h.run_steps(6);
            }
            h.get_by_label("Border").click();
            h.run_steps(8);
            assert!(h.query_by_label("Corners").is_none());
            let has_slider = |h: &Harness<'_, Studio>, label: &str| {
                h.query_by_role_and_label(Role::Slider, label).is_some()
            };
            assert!(has_slider(&h, "Width") && has_slider(&h, "Position"));
            toggle_satin_details(&mut h, "Shape");
            assert!(!has_slider(&h, "Width") && !has_slider(&h, "Position"));
            assert!(has_slider(&h, "Density"));
            toggle_satin_details(&mut h, "Underlay");
            assert!(has_slider(&h, "Inset") && !has_slider(&h, "Zigzag gap"));
            h.state_mut().ed.doc.shapes[0].params.satin_underlay = Some(underlay::ZIGZAG);
            h.run_steps(6);
            assert!(has_slider(&h, "Zigzag gap"));
            h.state_mut().ed.doc.shapes[0].params.satin_underlay = Some(underlay::CENTER);
            h.run_steps(6);
            assert!(has_slider(&h, "Length"));
            assert!(!has_slider(&h, "Inset") && !has_slider(&h, "Zigzag gap"));
        }
    }

    #[test]
    fn a_filled_satins_corners_are_auto_mitred_or_cut() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
              <path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
            </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().prefs.advanced = true;
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        assert!(h.query_by_label("Corners").is_none());
        toggle_satin_details(&mut h, "Shape");
        // Cut unless it's asked to be mitred where that's clean (Auto) or
        // everywhere; and back.
        let p = |h: &Harness<Studio>| {
            let p = &h.state().ed.doc.shapes[0].params;
            (p.cut, p.mitred)
        };
        assert_eq!(p(&h), (None, None));
        h.get_by_label("Auto").click();
        h.run_steps(3);
        assert_eq!(p(&h), (Some(false), None));
        h.get_by_label("Mitred").click();
        h.run_steps(3);
        assert_eq!(p(&h), (Some(false), Some(true)));
        h.get_by_label("Cut").click();
        h.run_steps(3);
        assert_eq!(p(&h), (None, None));
    }

    #[test]
    fn layers_are_dragged_to_another_place_in_the_sewing_order() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="two" x="25" y="5" width="15" height="15" fill="#00a000"/>
            <rect id="three" x="45" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="four" x="65" y="5" width="15" height="15" fill="#c0a000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let order = |h: &Harness<'_, Studio>| h.state().ed.names.clone();
        let row = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
                .unwrap()
                .rect()
        };
        use egui_kittest::kittest::NodeT;
        let drag = |h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2| {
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
        };
        assert_eq!(order(&h), ["one", "two", "three", "four"]);
        // What's on top is listed first, the background last.
        assert!(row(&h, "four").top() < row(&h, "three").top());
        assert!(row(&h, "two").top() < row(&h, "one").top());

        // "four" onto the top half of "two": it goes just above it, sewn
        // right after it.
        let (from, onto) = (row(&h, "four"), row(&h, "two"));
        h.hover_at(from.center());
        h.run_steps(1);
        h.drag_at(from.center());
        h.run_steps(1);
        h.hover_at(onto.center() - Vec2::new(0.0, 6.0));
        h.run_steps(2);
        // Under way: nothing moved yet, a copy of the row at the pointer.
        assert!(h.state().dock_ui.layer_drag.is_some());
        assert_eq!(order(&h), ["one", "two", "three", "four"]);
        h.drop_at(onto.center() - Vec2::new(0.0, 6.0));
        h.run_steps(3);
        assert!(h.state().dock_ui.layer_drag.is_none());
        assert_eq!(order(&h), ["one", "two", "four", "three"]);
        assert_eq!(h.state().ed.undo.len(), 1, "one undo step");
        // The order is the file's: it comes back from it.
        let saved = h.state().ed.doc.to_svg().unwrap();
        let again = zigzag::document::Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(
            zigzag::svg::display_names(&again.shapes),
            ["one", "two", "four", "three"]
        );

        // Onto the bottom half of a row: under it, sewn before it. Below
        // them all: sewn first.
        let (from, onto) = (row(&h, "three"), row(&h, "two"));
        drag(&mut h, from.center(), onto.center() + Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["one", "three", "two", "four"]);
        let (from, last) = (row(&h, "four"), row(&h, "one"));
        drag(&mut h, from.center(), last.center() + Vec2::new(0.0, 40.0));
        assert_eq!(order(&h), ["four", "one", "three", "two"]);
        assert_eq!(h.state().ed.undo.len(), 3);

        // Dropped where it is already, or outside the list: nothing, and
        // nothing to undo. A click still just selects.
        let at = row(&h, "one");
        drag(&mut h, at.center(), at.center() + Vec2::new(0.0, 6.0));
        drag(&mut h, at.center(), at.center() - Vec2::new(400.0, 0.0));
        assert_eq!(order(&h), ["four", "one", "three", "two"]);
        assert_eq!(h.state().ed.undo.len(), 3);
        h.get_by_label("three").click();
        h.run_steps(2);
        assert_eq!(h.state().sel_index(), Some(2));

        // Several selected, one of them dragged: they all go, in their
        // own order, and stay selected.
        h.state_mut().set_selection(&[0, 2]);
        h.run_steps(2);
        let (from, onto) = (row(&h, "three"), row(&h, "two"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["one", "two", "four", "three"]);
        let mut sel = h.state().sel_indices();
        sel.sort_unstable();
        assert_eq!(sel, [2, 3]);
        // Undo puts them back.
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(3);
        assert_eq!(order(&h), ["four", "one", "three", "two"]);

        // Escape while dragging calls it off.
        let (from, onto) = (row(&h, "four"), row(&h, "two"));
        h.hover_at(from.center());
        h.run_steps(1);
        h.drag_at(from.center());
        h.run_steps(1);
        h.hover_at(onto.center());
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        h.drop_at(onto.center());
        h.run_steps(3);
        assert_eq!(order(&h), ["four", "one", "three", "two"]);
    }

    #[test]
    fn a_group_is_dragged_whole_and_dropped_on_as_one() {
        use egui_kittest::kittest::NodeT;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <g id="pair">
              <rect id="left" x="5" y="5" width="15" height="15" fill="#c00000"/>
              <rect id="right" x="25" y="5" width="15" height="15" fill="#00a000"/>
            </g>
            <rect id="solo" x="45" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="other" x="65" y="5" width="15" height="15" fill="#c0a000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let order = |h: &Harness<'_, Studio>| h.state().ed.names.clone();
        let row = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
                .unwrap()
                .rect()
        };
        let drag = |h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2| {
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
        };
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);
        // (The document's only group starts open; closed, for its row.)
        assert!(h.state().layout.expanded.contains("pair"));
        h.state_mut().layout.expanded.clear();
        h.run_steps(2);
        // The group's row (closed) dragged above "solo": both its layers go.
        let (from, onto) = (row(&h, "pair"), row(&h, "solo"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["solo", "left", "right", "other"]);
        // A layer dropped on the group's top half goes above all of it
        // (sewn after it); on its bottom half, under all of it.
        let (from, onto) = (row(&h, "solo"), row(&h, "pair"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);
        let (from, onto) = (row(&h, "other"), row(&h, "pair"));
        drag(&mut h, from.center(), onto.center() + Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["other", "left", "right", "solo"]);
        assert_eq!(h.state().ed.undo.len(), 3);
    }

    #[test]
    fn the_sequence_view_lists_color_blocks_and_drags_them() {
        use egui_kittest::kittest::NodeT;
        // Two reds one after another (one block), a green and a blue.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="left" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="right" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="solo" x="45" y="5" width="15" height="15" fill="#00a000"/>
            <rect id="other" x="65" y="5" width="15" height="15" fill="#0000c0"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let order = |h: &Harness<'_, Studio>| h.state().ed.names.clone();
        let row = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
                .unwrap()
                .rect()
        };
        // A block's bar: its number, and its thread's name.
        let bar = |h: &Harness<'_, Studio>, k: usize, c: [u8; 3]| {
            let (_, name, number) = crate::threads::nearest(h.state().brand, c);
            format!("{k}  {}", crate::threads::label(name, number))
        };
        let (red, green, blue) = ([0xc0, 0, 0], [0, 0xa0, 0], [0, 0, 0xc0]);
        let drag = |h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2| {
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
        };
        let click_at = |h: &mut Harness<'_, Studio>, at: Pos2| {
            h.hover_at(at);
            h.run_steps(1);
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(2);
        };
        // A tab beside Layers.
        h.get_by_label("Sequence tab").click();
        h.run_steps(3);
        assert_eq!(
            h.state().dock.active[PanelId::Objects.index()],
            Some(PanelId::Sequence)
        );
        // Three blocks in the order sewn, each with what it sews under it.
        let blocks = h.state().sequence_blocks();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].0, Some(red));
        assert_eq!(blocks[0].1.len(), 2);
        let (b1, b2, b3) = (bar(&h, 1, red), bar(&h, 2, green), bar(&h, 3, blue));
        assert!(row(&h, &b1).top() < row(&h, "left").top());
        assert!(row(&h, "left").top() < row(&h, &b2).top());
        assert!(row(&h, "right").top() < row(&h, &b2).top());
        assert!(row(&h, &b2).top() < row(&h, "solo").top());
        assert!(row(&h, "solo").top() < row(&h, &b3).top());
        assert!(row(&h, &b3).top() < row(&h, "other").top());

        // A click on a bar selects what its thread sews there.
        let at = row(&h, &b1).center();
        click_at(&mut h, at);
        assert_eq!(h.state().sel_indices().len(), 2);

        // An object dragged above the first bar is sewn first: a block of
        // its own, and the others are numbered after it.
        let (from, onto) = (row(&h, "other"), row(&h, &b1));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h)[0], "other");
        assert_eq!(h.state().sequence_blocks()[0].0, Some(blue));
        // A bar dragged takes everything it sews: the reds to the end.
        let (from, last) = (row(&h, &bar(&h, 2, red)), row(&h, "solo"));
        drag(&mut h, from.center(), last.center() + Vec2::new(0.0, 6.0));
        assert_eq!(order(&h)[..2], ["other", "solo"]);
        let colors: Vec<_> = h.state().sequence_blocks().iter().map(|b| b.0).collect();
        assert_eq!(colors, [Some(blue), Some(green), Some(red)]);

        // The arrows: up is earlier, and takes the object past its
        // neighbour (here into a block of its own between the others).
        h.state_mut().set_selection(&[1]);
        h.run_steps(2);
        h.get_by_label("Sew earlier").click();
        h.run_steps(3);
        assert_eq!(order(&h)[..2], ["solo", "other"]);

        // A bar closes over its objects.
        let reds = bar(&h, 3, red);
        let at = row(&h, &reds).left_center() + Vec2::new(GUTTER + 10.0, 0.0);
        click_at(&mut h, at);
        assert!(h.query_by_label("left").is_none());
        assert!(h.query_by_label(&reds).is_some());

        // In cap order the plan decides: nothing moves.
        h.state_mut().ed.doc.settings.hat_order = true;
        h.run_steps(3);
        let was = order(&h);
        let (from, onto) = (row(&h, "other"), row(&h, "solo"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), was);

        // Back to the stack: the same objects, the top one first.
        h.state_mut().ed.doc.settings.hat_order = false;
        h.get_by_label("Layers tab").click();
        h.run_steps(3);
        assert!(h.query_by_label(&reds).is_none());
    }

    #[test]
    fn a_sequence_put_in_order_by_hand_stays_so() {
        use egui_kittest::kittest::NodeT;
        // Four of one thread, listed zigzag across the hoop: the plan
        // sews them the shortest way round (a, b, c, d by where they are).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="5" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="c" x="55" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="b" x="30" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="d" x="80" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let sewn = |h: &Harness<'_, Studio>| -> Vec<String> {
            let s = h.state();
            s.ed.design.sew_order.iter().map(|&i| s.ed.names[i].clone()).collect()
        };
        let row = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
                .unwrap()
                .rect()
        };
        let drag = |h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2| {
            h.hover_at(from);
            h.run_steps(1);
            h.drag_at(from);
            h.run_steps(1);
            for k in 1..=4 {
                h.hover_at(from + (to - from) * (k as f32 / 4.0));
                h.run_steps(1);
            }
            h.drop_at(to);
            h.run_steps(4);
        };
        assert_eq!(sewn(&h), ["a", "b", "c", "d"]);
        // (The Threads panel stays as it is: it lists each thread once.)
        h.get_by_label("Sequence tab").click();
        h.run_steps(3);
        assert!(!h.state().dock.collapsed(PanelId::Threads));
        // The list is the order sewn, not the document's.
        assert!(row(&h, "b").top() < row(&h, "c").top());

        // d dragged above b is sewn there, and the block keeps the order
        // listed: the document's now, and every object's to keep.
        let (from, onto) = (row(&h, "d"), row(&h, "b"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(h.state().ed.names, ["a", "d", "b", "c"]);
        assert_eq!(sewn(&h), ["a", "d", "b", "c"]);
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.keep == Some(true)));
        assert!(row(&h, "d").top() < row(&h, "b").top());
        // The arrows too.
        h.state_mut().set_selection(&[3]);
        h.run_steps(2);
        h.get_by_label("Sew earlier").click();
        h.run_steps(4);
        assert_eq!(sewn(&h), ["a", "d", "c", "b"]);
        // It's saved with the design.
        let saved = h.state().ed.doc.to_svg().unwrap();
        let again = zigzag::document::Document::from_svg(&saved, "t", None).unwrap();
        assert!(again.shapes.iter().all(|s| s.params.keep == Some(true)));

        // The panel's menu puts it back: the shortest way round again.
        h.get_by_label("Sequence menu").click();
        h.run_steps(2);
        h.get_by_label("Reset Sequence Order").click();
        h.run_steps(4);
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.keep.is_none()));
        assert_eq!(sewn(&h), ["a", "b", "c", "d"]);

        // An object that stops the machine ends its block: what's sewn
        // after it, in the same thread, is a block of its own, marked.
        assert_eq!(h.state().sequence_blocks().len(), 1);
        assert!(h.query_by_label_contains("stop").is_none());
        h.state_mut().ed.doc.shapes[1].params.stop = Some(true);
        h.state_mut().replan();
        h.run_steps(3);
        assert_eq!(h.state().sequence_blocks().len(), 2);
        assert!(h.query_by_label_contains("· stop").is_some());
        // Under the list: the blocks and the trims.
        assert!(h.query_by_label_contains("2 color blocks ·").is_some());
    }

    #[test]
    fn an_appliques_steps_in_one_thread_are_under_one_bar() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="patch_applique_material=1" x="5" y="5" width="20" height="20" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.state_mut().set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.state_mut().replan();
        h.state_mut().set_selection(&[0]);
        h.state_mut().break_apart_applique_selected(zigzag::document::Sewn::Apart);
        h.state_mut().replan();
        h.run_steps(4);
        // Four blocks at the machine, a stop between them, one bar here.
        let bars = |h: &Harness<'_, Studio>| -> Vec<(Option<(usize, usize)>, usize)> {
            h.state()
                .sequence_rows()
                .iter()
                .filter_map(|r| match r {
                    ObjRow::Group { block: Some(b), part, .. } => Some((b.at, part.len())),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(h.state().sequence_blocks().len(), 4);
        assert_eq!(bars(&h), [(Some((1, 4)), 4)]);
        assert!(h.query_by_label_contains("· stop").is_none());
        assert!(h.query_by_label_contains("4 color blocks ·").is_some());
        // The cover in a thread of its own has a bar of its own.
        h.state_mut().ed.doc.shapes[3].color = [0, 0, 0xc0];
        h.state_mut().replan();
        h.run_steps(4);
        assert_eq!(bars(&h), [(Some((1, 3)), 3), (Some((4, 4)), 1)]);
    }

    #[test]
    fn the_sequence_holds_its_order_while_the_plan_is_behind() {
        // Four of one thread, sewn the shortest way round: a, b, c, d.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="5" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="c" x="55" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="b" x="30" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="d" x="80" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        let listed = |s: &Studio| -> Vec<String> {
            let names = s.ed.doc.object_names();
            s.sequence_blocks()
                .iter()
                .flat_map(|b| b.1.iter().map(|&i| names[i].clone()))
                .collect()
        };
        let at = |s: &Studio, name: &str| {
            s.ed.doc.object_names().iter().position(|n| n == name).unwrap()
        };
        assert_eq!(listed(&s), ["a", "b", "c", "d"]);
        // d is put before b. A big design's plan comes later, off this
        // thread: until it does, the one shown is of the document as it
        // was, and the list is as it was put, not that plan's places read
        // off the objects now there.
        assert!(s.sequence_move(&[at(&s, "d")], at(&s, "b")));
        assert!(!s.plan_is_current());
        assert_eq!(listed(&s), ["a", "d", "b", "c"]);
        // Another move before the plan's here moves what's listed.
        assert!(s.sequence_move(&[at(&s, "c")], at(&s, "d")));
        assert_eq!(s.ed.doc.object_names(), ["a", "c", "d", "b"]);
        assert_eq!(listed(&s), ["a", "c", "d", "b"]);
        assert!(s.ed.doc.shapes.iter().all(|x| x.params.keep == Some(true)));
        s.replan();
        assert_eq!(listed(&s), ["a", "c", "d", "b"]);
    }

    #[test]
    fn layers_rows_have_a_place_for_what_the_thread_does_next() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="16" height="16" fill="#c00000"/>
            <rect id="two" x="30" y="5" width="16" height="16" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Objects);
        h.run_steps(4);
        // Layers rows have the place too, to point at and set (what's
        // shown at rest is the panel menu's to say).
        assert!(!h.state().dock.layers_commands);
        assert_eq!(h.query_all_by_label("After this object").count(), 2);
        assert_eq!(h.query_all_by_label("Before this object").count(), 0, "one place a row");
    }

    #[test]
    fn a_sequence_row_shows_a_command_only_when_ones_set_and_offers_both_when_pointed_at() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="16" height="16" fill="#c00000"/>
            <rect id="two" x="30" y="5" width="16" height="16" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.run_steps(4);
        let one = h.state().ed.doc.object_names().iter().position(|n| n == "one").unwrap();
        // Each row has its two places (for a pointer, or a screen reader),
        // with nothing set in either.
        assert_eq!(h.query_all_by_label("After this object").count(), 2);
        assert_eq!(h.query_all_by_label("Before this object").count(), 0, "one place a row");
        let p = &h.state().ed.doc.shapes[one].params;
        assert_eq!((p.trim_before, p.trim, p.stop), (None, None, None));
        let blocks = h.state().ed.design.blocks.len();
        // After the first: its menu, and Stop from it. A stop in the same
        // thread is a block more at the machine, and a step to undo.
        let after = h.query_all_by_label("After this object").next().unwrap().rect();
        let row_one = h
            .query_all_by_label("one")
            .map(|n| n.rect())
            .find(|r| (r.center().y - after.center().y).abs() < 2.0);
        assert!(row_one.is_some(), "the first row's place is on its row");
        h.hover_at(after.center());
        h.run_steps(2);
        h.query_all_by_label("After this object").next().unwrap().click();
        h.run_steps(4);
        h.get_by_label("Stop").click();
        h.run_steps(4);
        h.state_mut().plan_now();
        h.run_steps(2);
        let p = &h.state().ed.doc.shapes[one].params;
        assert_eq!((p.trim, p.stop), (None, Some(true)));
        assert_eq!(h.state().ed.design.blocks.len(), blocks + 1);
        assert_eq!(h.state().ed.undo.len(), 1);
        // A cut too (each its own); then both off: ZigZag decides.
        h.query_all_by_label("After this object").next().unwrap().click();
        h.run_steps(4);
        // (The bar's marks are named when pointed at.)
        let trim = h.get_by_label("Trim After").rect();
        h.hover_at(trim.center());
        h.run_steps(60);
        assert_eq!(h.query_all_by_label("Trim After").count(), 2, "its name, in a tip");
        h.query_all_by_label("Trim After").next().unwrap().click();
        h.run_steps(4);
        let p = &h.state().ed.doc.shapes[one].params;
        assert_eq!((p.trim, p.stop), (Some(true), Some(true)));
        // The ones set, clicked again: off.
        for set in ["Trim After", "Stop"] {
            h.query_all_by_label("After this object").next().unwrap().click();
            h.run_steps(4);
            h.get_by_label(set).click();
            h.run_steps(4);
        }
        let p = &h.state().ed.doc.shapes[one].params;
        assert_eq!((p.trim, p.stop), (None, None));
        // The trim count also toggles Always Show Sewing Actions in Sequence.
        assert!(!h.state().dock.sequence_commands, "pointed at or selected, to begin with");
        let trims = h.state().ed.design.trim_count();
        let label = if trims == 1 { "1 trim".to_string() } else { format!("{trims} trims") };
        h.get_by_label(&label).click();
        h.run_steps(3);
        assert!(h.state().dock.sequence_commands);
        h.get_by_label(&label).click();
        h.run_steps(3);
        assert!(!h.state().dock.sequence_commands);
    }

    #[test]
    fn each_panel_can_always_show_sewing_actions_independently() {
        for (panel, menu) in [
            (PanelId::Objects, "Layers menu"),
            (PanelId::Sequence, "Sequence menu"),
        ] {
            let mut h = compact_harness(panel, three_red_squares());
            for on in [true, false] {
                h.get_by_label(menu).click();
                h.run_steps(3);
                h.get_by_label("Always Show Sewing Actions").click();
                h.run_steps(3);
                let dock = &h.state().dock;
                assert_eq!(dock.layers_commands, on && panel == PanelId::Objects);
                assert_eq!(dock.sequence_commands, on && panel == PanelId::Sequence);
            }
        }
    }

    #[test]
    fn the_sequence_numbers_its_bars_as_the_machine_numbers_its_blocks() {
        // A red square wholly under a blue one (it sews nothing), a band,
        // and a red square again, over the band's end (so after it).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="under" x="8" y="8" width="10" height="10" fill="#c00000"/>
            <rect id="over" x="5" y="5" width="16" height="16" fill="#0000c0"/>
            <rect id="band" x="30" y="5" width="30" height="4" fill="#00a000"/>
            <rect id="last" x="55" y="5" width="15" height="15" fill="#c00000"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        let names = s.ed.doc.object_names();
        let under = names.iter().position(|n| n == "under").unwrap();
        let band = names.iter().position(|n| n == "band").unwrap();
        assert_eq!(s.ed.design.per_shape[under], 0, "covered: nothing to sew");
        // No bar of its own for what the machine never sews: the bars are
        // the machine's blocks, numbered as it numbers them.
        let runs = s.sequence_runs();
        assert_eq!(s.ed.design.blocks.len(), 3);
        assert_eq!(runs.len(), 3);
        assert!(runs[0].members.contains(&under));
        let at: Vec<_> = runs.iter().map(|r| r.at).collect();
        assert_eq!(at, [Some((1, 1)), Some((2, 2)), Some((3, 3))]);
        // The band as a satin in two threads: two blocks at the machine,
        // one bar here, numbered for both, and what's after it numbered
        // as the machine has it.
        s.ed.doc.shapes[band].params.kind = Some(Kind::Satin);
        s.ed.doc.shapes[band].params.colors = Some(vec![[0, 0xa0, 0], [0xe0, 0xc0, 0]]);
        s.replan();
        let runs = s.sequence_runs();
        let blocks = s.ed.design.blocks.len();
        assert_eq!(blocks, 4, "{:?}", s.ed.design.block_shapes);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].members, [band]);
        assert_eq!(runs[1].at, Some((2, 3)));
        assert_eq!(runs[2].at, Some((4, 4)));
    }

    #[test]
    fn the_rows_show_where_zigzag_cuts_of_its_own_accord() {
        use egui_kittest::kittest::Queryable;
        // Two squares of one thread, far apart: a cut between them that
        // nobody asked for.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="two" x="80" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.state_mut().replan();
        h.run_steps(4);
        let s = h.state();
        assert_eq!(s.ed.design.trim_count(), 1);
        let first = s.ed.design.sew_order[0];
        let cuts = s.planned_cuts();
        assert_eq!(cuts.iter().filter(|&&c| c).count(), 1);
        assert!(cuts[first], "after the one sewn first");
        // Said on its row (the mark is dim; nothing's set on the object).
        let end = h.query_all_by_label("After this object").next().unwrap().rect();
        h.hover_at(end.center());
        h.run_steps(40);
        assert!(h.query_by_label("ZigZag cuts the thread after this object").is_some());
        assert_eq!(h.state().ed.doc.shapes[first].params.trim, None);
        // Set on the object: it's the object's now, not ZigZag's.
        h.state_mut().ed.doc.shapes[first].params.trim = Some(true);
        h.state_mut().replan();
        assert!(h.state().planned_cuts().iter().all(|&c| !c));
    }

    #[test]
    fn a_trim_or_stop_set_on_a_row_is_in_the_plan_and_the_counts_and_undone_in_a_step() {
        use egui_kittest::kittest::Queryable;
        // Two squares of one thread, well apart: a cut of ZigZag's own.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="two" x="70" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.state_mut().replan();
        h.run_steps(4);
        // (What ZigZag cuts by itself here, if anything: the measure.)
        let (own, shown) = (h.state().ed.design.trim_count(), h.state().planned_cuts());
        assert_eq!(shown.iter().filter(|&&c| c).count(), own);
        assert_eq!(h.state().ed.design.blocks.len(), 1);
        let first = h.state().ed.design.sew_order[0];
        let second = h.state().ed.design.sew_order[1];
        // ZigZag's own cut, pointed at on either row: where it is (for
        // the canvas's red point).
        let cut = h.state().link_at(first, true);
        assert!(matches!(cut, Some(Link::Cut(_))), "{cut:?}");
        assert_eq!(h.state().link_at(second, false), cut);
        assert_eq!(h.state().link_at(second, true), None, "the block's end");
        // The Stitch panel is of the object selected: what a row sets
        // shows there (they're the same settings).
        h.state_mut().set_selection(&[first]);
        h.run_steps(3);
        fn pick(h: &mut Harness<'_, Studio>, place: &str, what: &str) {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_label(place).next().unwrap().click();
            h.run_steps(4);
            // (The bar's, not the Stitch panel's box of the same name.)
            h.query_all_by_label(what)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
                .unwrap()
                .click();
            h.run_steps(4);
            h.state_mut().plan_now();
            h.run_steps(3);
        }
        // Trim After, on the first row: a cut in the plan (and so in the
        // count under the list and along the bottom), the object's own
        // (what the Stitch panel's box shows), and none of ZigZag's.
        // (An agent's before, say: set by hand now, and so the person's.)
        h.state_mut().ed.doc.shapes[first].params.agent_set = Some(true);
        pick(&mut h, "After this object", "Trim After");
        assert_eq!(h.state().ed.doc.shapes[first].params.agent_set, None);
        assert!(sewing_menu_has(&mut h, "End", "Trim After"), "in the Stitch panel too");
        assert!(!sewing_menu_has(&mut h, "End", "Stop"));
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[first].params.trim, Some(true));
        assert_eq!(s.ed.design.trim_count(), 1);
        assert!(s.planned_cuts().iter().all(|&c| !c), "the object's now, not ZigZag's");
        assert_eq!(s.ed.undo.len(), 1);
        // A stop as well: each its own (as the Stitch panel has them); a
        // block more at the machine and in the list.
        pick(&mut h, "After this object", "Stop");
        let s = h.state();
        let p = &s.ed.doc.shapes[first].params;
        assert_eq!((p.trim, p.stop), (Some(true), Some(true)));
        assert_eq!(s.ed.design.blocks.len(), 2);
        assert_eq!(s.sequence_runs().len(), 2);
        assert_eq!(s.ed.undo.len(), 2);
        // The stop off again (the lit one clicked): the cut stays.
        pick(&mut h, "After this object", "Stop");
        let s = h.state();
        let p = &s.ed.doc.shapes[first].params;
        assert_eq!((p.trim, p.stop), (Some(true), None));
        assert_eq!((s.ed.design.blocks.len(), s.ed.design.trim_count()), (1, 1));
        // And the cut: nothing set, and sewn through again.
        pick(&mut h, "After this object", "Trim After");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[first].params.trim, None);
        assert_eq!((s.ed.design.trim_count(), s.planned_cuts()), (own, shown.clone()));
        // Not cut after it, far as the next may be: by a jump (a run of
        // its own, uncut), or by a run (sewn there, one piece of thread).
        // One or the other, and not with a cut.
        pick(&mut h, "After this object", "Jump to Next");
        assert!(!sewing_menu_has(&mut h, "End", "Trim After"));
        assert!(sewing_menu_has(&mut h, "End", "Jump to Next"), "the Stitch panel's End menu");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[first].params.join, Some(Join::Jump));
        assert_eq!(s.ed.design.trim_count(), 0);
        // (Nothing lit on the canvas for a jump: there's nothing of it
        // to take in hand.)
        assert_eq!((s.link_at(first, true), s.link_at(second, false)), (None, None));
        assert!(s.planned_cuts().iter().all(|&c| !c));
        pick(&mut h, "After this object", "Run to Next");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[first].params.join, Some(Join::Run));
        assert_eq!((s.ed.design.trim_count(), s.ed.design.blocks[0].runs.len()), (0, 1));
        let way = s.link_at(first, true);
        assert!(matches!(&way, Some(Link::Way(w)) if w.len() >= 2), "{way:?}");
        pick(&mut h, "After this object", "Trim After");
        let p = &h.state().ed.doc.shapes[first].params;
        assert_eq!((p.trim, p.join), (Some(true), None));
        pick(&mut h, "After this object", "Jump to Next");
        let p = &h.state().ed.doc.shapes[first].params;
        assert_eq!((p.trim, p.join), (None, Some(Join::Jump)));
        pick(&mut h, "After this object", "Jump to Next");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[first].params.join, None);
        assert_eq!((s.ed.design.trim_count(), s.planned_cuts()), (own, shown.clone()));
        // A cut asked for before the second object (the Stitch panel's
        // Trim Before) is the same cut: it's on the first's row, where
        // the thread is cut, as set; and taken off from there.
        h.state_mut().set_selection(&[second]);
        h.run_steps(3);
        choose_in_sewing_menu(&mut h, "Start", "Trim Before");
        h.state_mut().plan_now();
        h.run_steps(3);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[second].params.trim_before, Some(true));
        assert_eq!(s.ed.design.trim_count(), 1);
        assert!(s.planned_cuts().iter().all(|&c| !c), "its own, not ZigZag's too");
        let steps = s.ed.undo.len();
        let end = h.query_all_by_label("After this object").next().unwrap().rect();
        h.hover_at(end.center());
        h.run_steps(40);
        assert!(h.query_by_label("The thread is cut after this object").is_some());
        pick(&mut h, "After this object", "Trim After");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[second].params.trim_before, None);
        assert_eq!(s.ed.doc.shapes[first].params.trim, None);
        assert_eq!((s.ed.design.trim_count(), s.planned_cuts()), (own, shown.clone()));
        assert_eq!(s.ed.undo.len(), steps + 1, "one step");
        // Undone: the cut's asked for again.
        h.state_mut().ed.pending_history = Some(crate::app::History::Undo);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[second].params.trim_before, Some(true));
    }

    #[test]
    fn the_rows_show_where_zigzag_sews_on_of_its_own_accord() {
        use egui_kittest::kittest::Queryable;
        // Two squares of one thread near each other, in a document that sews
        // across gaps that short: a connection nobody set (the canvas
        // shows it, to take in hand).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="12" height="12" fill="#c00000"/>
            <rect id="two" x="23" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let mut doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        doc.settings.connect_mm = 40.0;
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.state_mut().replan();
        h.run_steps(4);
        let (first, second) = {
            let o = &h.state().ed.design.sew_order;
            (o[0], o[1])
        };
        let (a, b) = (h.state().ed.doc.shapes[first].uid, h.state().ed.doc.shapes[second].uid);
        assert_eq!(h.state().ed.design.trim_count(), 0);
        let ways = h.state().connections();
        assert_eq!(ways.iter().map(|c| c.uid).collect::<Vec<_>>(), [b], "to the second");
        // On the first's row: sewn on from there (and no cut).
        let made = h.state_mut().planned_after();
        assert!(made.sewn.contains(&a) && !made.sewn.contains(&b));
        assert!(made.cut.is_empty());
        // Every object that sews has something said of its end: the
        // second is the last sewn.
        assert_eq!((made.end, made.change.len()), (Some(b), 0));
        let end = h.query_all_by_label("After this object").next().unwrap().rect();
        h.hover_at(end.center());
        h.run_steps(40);
        assert!(h.query_by_label("ZigZag sews the thread on to the next object").is_some());
        // And the way it goes, for the canvas, from either row.
        let way = h.state().link_at(first, true);
        assert!(matches!(&way, Some(Link::Way(w)) if w.len() >= 2), "{way:?}");
        assert_eq!(h.state().link_at(second, false), way);
        // A cut set there: the object's, and no connection of ZigZag's.
        h.state_mut().ed.doc.shapes[first].params.trim = Some(true);
        h.state_mut().replan();
        h.run_steps(3);
        let made = h.state_mut().planned_after();
        assert!(made.sewn.is_empty() && made.cut.contains(&a), "cut there now (its own: shown as set)");
    }

    #[test]
    fn a_command_set_on_a_row_leaves_the_list_as_it_is() {
        use egui_kittest::kittest::Queryable;
        // Four squares of one thread, drawn in an order that isn't the
        // shortest way round them: ZigZag sews a, c, then the far two.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="2" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="b" x="80" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="c" x="14" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="d" x="66" y="5" width="8" height="8" fill="#c00000"/>
        </svg>"##;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        h.state_mut().set_document(doc);
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.state_mut().replan();
        h.run_steps(4);
        let sewn = |s: &Studio| -> Vec<String> {
            let names = s.ed.doc.object_names();
            s.ed.design.sew_order.iter().map(|&i| names[i].clone()).collect()
        };
        let was = sewn(h.state());
        assert_eq!(was, ["a", "c", "d", "b"], "the shortest way, not as drawn");
        // Run to Next on the second row (c): it's d it runs to, as
        // listed, and the list is as it was. (An object with a command
        // isn't moved about to shorten the way; left to that, its block
        // would be sewn as drawn, and c followed by something else.)
        h.query_all_by_label("After this object").nth(1).unwrap().click();
        h.run_steps(4);
        h.get_by_label("Run to Next").click();
        h.run_steps(4);
        h.state_mut().plan_now();
        h.run_steps(3);
        let s = h.state();
        assert_eq!(sewn(s), was);
        let c = s.ed.doc.object_names().iter().position(|n| n == "c").unwrap();
        assert_eq!(s.ed.doc.shapes[c].params.join, Some(Join::Run));
        assert_eq!(s.ed.undo.len(), 1, "one step");
        // The connection's there, from c to d, for the canvas to show.
        let d = s.ed.doc.object_names().iter().position(|n| n == "d").unwrap();
        let way = s.link_at(c, true);
        assert!(matches!(&way, Some(Link::Way(_))), "{way:?}");
        assert_eq!(s.link_at(d, false), way);
        // The same from the Stitch panel: d cut after, and the list as
        // it was. (An object with a cut isn't moved about either.)
        h.state_mut().set_selection(&[d]);
        h.run_steps(3);
        choose_in_sewing_menu(&mut h, "End", "Trim After");
        h.state_mut().plan_now();
        h.run_steps(3);
        let s = h.state();
        assert_eq!(sewn(s), was);
        let d = s.ed.doc.object_names().iter().position(|n| n == "d").unwrap();
        assert_eq!(s.ed.doc.shapes[d].params.trim, Some(true));
        assert_eq!(s.ed.undo.len(), 2, "one step more");
        h.state_mut().ed.pending_history = Some(crate::app::History::Undo);
        h.run_steps(3);
        // Undone: the order drawn, and sewn the shortest way again.
        h.state_mut().ed.pending_history = Some(crate::app::History::Undo);
        h.run_steps(3);
        h.state_mut().plan_now();
        h.run_steps(3);
        assert_eq!(sewn(h.state()), was);
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.keep.is_none() && s.params.join.is_none()));
    }

    #[test]
    fn a_texts_letters_say_what_the_thread_does_after_them() {
        use zigzag::params::Link;
        let mut s = Studio::with_file(None, None);
        let r = s.run_mcp_call("add_text", &serde_json::json!({ "text": "CAMP", "size_mm": 15.0 }));
        assert!(!r.is_error);
        s.replan();
        let text = 0;
        let cuts = s.ed.design.trim_count();
        assert_eq!(cuts, 3, "a cut between each letter and the next, left to itself");
        assert_eq!(s.ed.doc.glyph_boxes(text).len(), 4);
        let set = |s: &mut Studio, said: Vec<(usize, Link)>| {
            s.ed.doc.shapes[text].params.letters = (!said.is_empty()).then_some(said);
            s.replan();
            (s.ed.design.trim_count(), s.ed.design.blocks[0].runs.len())
        };
        let runs = s.ed.design.blocks[0].runs.len();
        // After the C, run on: one cut the fewer, and a run the fewer.
        assert_eq!(set(&mut s, vec![(0, Link::Run)]), (cuts - 1, runs - 1));
        // Jump: uncut, the pieces as they were.
        assert_eq!(set(&mut s, vec![(0, Link::Jump)]), (cuts - 1, runs));
        // Every letter run on: one piece of thread.
        let all = (0..4).map(|k| (k, Link::Run)).collect();
        assert_eq!(set(&mut s, all).0, 0);
        // None said: as it was.
        assert_eq!(set(&mut s, Vec::new()), (cuts, runs));
        // Kept in the file.
        s.ed.doc.shapes[text].params.letters = Some(vec![(0, Link::Run), (2, Link::Trim)]);
        let again = zigzag::document::Document::from_svg(&s.ed.doc.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[text].params.letters, Some(vec![(0, Link::Run), (2, Link::Trim)]));
    }

    #[test]
    fn text_in_separate_layers_and_sequence_has_no_widget_id_clashes() {
        let mut s = Studio::with_file(None, None);
        assert!(
            !s.run_mcp_call(
                "add_text",
                &serde_json::json!({"text":"CAMP","size_mm":15.0})
            )
            .is_error
        );
        s.replan();
        s.dock.separate(PanelId::Sequence);
        s.dock
            .move_panel(PanelId::Sequence, Place::Right, Some(PanelId::Objects));
        s.dock.reveal(PanelId::Sequence);
        s.dock.reveal(PanelId::Objects);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1800., 1100.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        fn clashes(shape: &egui::Shape) -> Vec<String> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains("use of widget ID") => {
                    vec![t.galley.text().to_owned()]
                }
                egui::Shape::Vec(v) => v.iter().flat_map(clashes).collect(),
                _ => Vec::new(),
            }
        }
        h.ctx
            .set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
        h.ctx.options_mut(|o| o.warn_on_id_clash = true);
        h.run_steps(8);
        assert_eq!(h.query_all_by_label("Letters").count(), 2);
        let assert_no_clashes = |h: &Harness<Studio>| {
            let errors: Vec<_> = h
                .output()
                .shapes
                .iter()
                .flat_map(|s| clashes(&s.shape))
                .collect();
            assert!(errors.is_empty(), "{errors:?}");
        };
        assert_no_clashes(&h);
        // Both lists share the text's expanded state, but not widget IDs.
        h.query_all_by_label("Letters").next().unwrap().click();
        h.run_steps(4);
        assert_eq!(h.query_all_by_label("After this letter").count(), 6);
        assert_no_clashes(&h);
    }

    #[test]
    fn a_texts_row_opens_to_its_letters_each_with_a_place_for_the_thread_after_it() {
        use egui_kittest::kittest::Queryable;
        use zigzag::params::Link;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        let r = h.state_mut().run_mcp_call("add_text", &serde_json::json!({ "text": "CAMP", "size_mm": 15.0 }));
        assert!(!r.is_error);
        h.state_mut().replan();
        h.run_steps(4);
        if let Ok(to) = std::env::var("ZIGZAG_WRITE_TEXT_SVG") {
            std::fs::write(to, h.state().ed.doc.to_svg().unwrap()).unwrap();
        }
        let cuts = h.state().ed.design.trim_count();
        assert_eq!(cuts, 3);
        // Shut: the text's one row, and no letters.
        assert_eq!(h.query_all_by_label("After this letter").count(), 0);
        let rows = h.state().object_rows().len();
        h.get_by_label("Letters").click();
        h.run_steps(4);
        // Open: a row for each letter, in the order sewn, each saying the
        // thread's cut after it; but the last, which the text's own row
        // speaks for.
        let visits = h.state().letter_visits(0);
        let mut names: Vec<String> = visits.iter().map(|v| v.label.clone()).collect();
        assert_eq!(visits.len(), 4, "{visits:?}");
        assert!(visits[..3].iter().all(|v| v.after == LetterAfter::Cut), "{visits:?}");
        assert_eq!(visits[3].after, LetterAfter::End);
        names.sort();
        assert_eq!(names, ["A", "C", "M", "P"]);
        assert_eq!(h.state().object_rows().len(), rows + 4);
        assert_eq!(h.query_all_by_label("After this letter").count(), 3);
        // Run to Next on the first letter sewn: kept on the text, by the
        // letter's place in it; a cut the fewer; one undo step.
        let first = visits[0].glyph;
        h.query_all_by_label("After this letter").next().unwrap().click();
        h.run_steps(4);
        h.get_by_label("Run to Next").click();
        h.run_steps(4);
        h.state_mut().plan_now();
        h.run_steps(3);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[0].params.letters, Some(vec![(first, Link::Run)]));
        assert_eq!(s.ed.design.trim_count(), cuts - 1);
        assert_eq!(s.letter_visits(0)[0].after, LetterAfter::Sewn);
        // The one set, clicked again: off, and cut as before.
        h.query_all_by_label("After this letter").next().unwrap().click();
        h.run_steps(4);
        h.get_by_label("Run to Next").click();
        h.run_steps(4);
        h.state_mut().plan_now();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[0].params.letters, None);
        assert_eq!(h.state().ed.design.trim_count(), cuts);
        // The text is a text still.
        assert!(h.state().ed.doc.lettering(0).is_some_and(|t| t.text == "CAMP"));
    }

    #[test]
    fn a_block_hidden_whole_keeps_its_bar_in_the_sequence() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="5" y="5" width="10" height="10" fill="#c00000"/>
            <rect id="b" x="25" y="5" width="10" height="10" fill="#0000c0"/>
            <rect id="b2" x="25" y="20" width="10" height="10" fill="#0000c0"/>
            <rect id="c" x="45" y="5" width="10" height="10" fill="#00a000"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        let at = |s: &Studio, n: &str| s.ed.doc.object_names().iter().position(|m| m == n).unwrap();
        let (a, b, b2, c) = (at(&s, "a"), at(&s, "b"), at(&s, "b2"), at(&s, "c"));
        let runs = s.sequence_runs();
        assert_eq!(runs.len(), 3);
        // (Each row's end: the last of a block says the thread it changes
        // to; the last of all, that it's the end.)
        let made = s.planned_after();
        let uid = |i: usize| s.ed.doc.shapes[i].uid;
        assert_eq!(made.change.get(&uid(a)), Some(&[0, 0, 0xc0]));
        assert_eq!(made.change.len(), 2);
        assert_eq!(made.end, Some(uid(c)));
        let mut blue = runs[1].members.clone();
        blue.sort();
        assert_eq!(blue, [b.min(b2), b.max(b2)]);
        s.ws.sequence_listed =
            runs.iter().flat_map(|r| &r.members).map(|&i| s.ed.doc.shapes[i].uid).collect();
        // The blue block hidden (its bar's eye): still a bar, where it was,
        // in its thread, with both under it; not sewn, so not numbered.
        // The blocks either side are the machine's first and second.
        for i in [b, b2] {
            s.ed.doc.shapes[i].params.hide = Some(true);
        }
        s.replan();
        let runs = s.sequence_runs();
        assert_eq!(runs.len(), 3, "{:?}", runs.iter().map(|r| &r.members).collect::<Vec<_>>());
        assert_eq!(runs[0].members, [a]);
        assert_eq!(runs[1].members.len(), 2);
        assert_eq!((runs[1].at, runs[1].color), (None, None));
        assert_eq!(runs[1].hid, Some([0, 0, 0xc0]));
        // Not a thread to load, nor a block at the machine (the bar along
        // the bottom is of those).
        assert_eq!(s.design_threads().len(), 2);
        assert_eq!(s.ed.design.blocks.len(), 2);
        // The same list while the plan of it is still on its way.
        let listed: Vec<usize> = runs.iter().flat_map(|r| r.members.clone()).collect();
        let unplanned = s.color_runs_hid(&listed);
        assert_eq!(unplanned.len(), 3);
        assert_eq!(unplanned[1].2, Some([0, 0, 0xc0]));
        assert_eq!((runs[2].members.clone(), runs[2].at), (vec![c], Some((2, 2))));
        // One of a block hidden: listed in its block still, no bar more.
        s.ed.doc.shapes[b].params.hide = None;
        s.replan();
        let runs = s.sequence_runs();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].members.len(), 2);
        assert_eq!(runs[1].at, Some((2, 2)));
    }

    #[test]
    fn the_sequence_menu_moves_by_color_and_by_selection() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="left" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="right" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="solo" x="45" y="5" width="15" height="15" fill="#00a000"/>
            <rect id="other" x="65" y="5" width="15" height="15" fill="#0000c0"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(4);
        h.get_by_label("Sequence tab").click();
        h.run_steps(3);
        let order = |h: &Harness<'_, Studio>| h.state().ed.names.clone();
        let at = |h: &Harness<'_, Studio>, name: &str| {
            h.state().ed.names.iter().position(|n| n == name).unwrap()
        };
        let menu = |h: &mut Harness<'_, Studio>, item: &str| {
            h.get_by_label("Sequence menu").click();
            h.run_steps(2);
            h.get_by_label(item).click();
            h.run_steps(4);
        };
        // Back 1 Color: before the block before it.
        let i = at(&h, "other");
        h.state_mut().set_selection(&[i]);
        h.run_steps(2);
        menu(&mut h, "Back 1 Color");
        assert_eq!(order(&h), ["left", "right", "other", "solo"]);
        // Forward 1 Color: after the block after it.
        let i = at(&h, "left");
        h.state_mut().set_selection(&[i]);
        h.run_steps(2);
        menu(&mut h, "Forward 1 Color");
        assert_eq!(order(&h), ["right", "other", "left", "solo"]);
        // Sequence by Selection: one after another as selected, where the
        // first of them sewn was.
        let (a, b) = (at(&h, "solo"), at(&h, "right"));
        h.state_mut().set_selection(&[a, b]);
        h.run_steps(2);
        menu(&mut h, "Sequence by Selection");
        assert_eq!(order(&h), ["solo", "right", "other", "left"]);

        // Collapse All: the color blocks alone; Expand All: their objects.
        menu(&mut h, "Collapse All");
        assert!(h.query_by_label("solo").is_none());
        menu(&mut h, "Expand All");
        assert!(h.query_by_label("solo").is_some());

        // A bar's swatch: the thread picker, for everything it sews.
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        assert!(h.state().picker.is_none());
        h.get_by_label("Thread of block 2").click();
        h.run_steps(3);
        assert!(h.state().picker.is_some());
        assert_eq!(h.state().sel_indices(), vec![at(&h, "right")]);
    }

    #[test]
    fn layers_in_sewing_order_list_and_drop_the_other_way_up() {
        use egui_kittest::kittest::NodeT;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <g id="pair">
              <rect id="left" x="5" y="5" width="15" height="15" fill="#c00000"/>
              <rect id="right" x="25" y="5" width="15" height="15" fill="#00a000"/>
            </g>
            <rect id="solo" x="45" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="other" x="65" y="5" width="15" height="15" fill="#c0a000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let order = |h: &Harness<'_, Studio>| h.state().ed.names.clone();
        let row = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
                .unwrap()
                .rect()
        };
        let drag = |h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2| {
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
        };
        // What's on top is at the top, until the panel's menu says
        // otherwise: then what's sewn first is.
        assert!(row(&h, "other").top() < row(&h, "solo").top());
        assert!(row(&h, "solo").top() < row(&h, "pair").top());
        h.get_by_label("Layers menu").click();
        h.run_steps(2);
        h.get_by_label("List in Sewing Order").click();
        h.run_steps(3);
        assert!(h.state().dock.layers_sewing_order);
        assert!(row(&h, "pair").top() < row(&h, "left").top());
        assert!(row(&h, "left").top() < row(&h, "right").top());
        assert!(row(&h, "right").top() < row(&h, "solo").top());
        assert!(row(&h, "solo").top() < row(&h, "other").top());
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);

        // The top half of a row is before it now, the bottom half after,
        // and below them all is last.
        let (from, onto) = (row(&h, "other"), row(&h, "solo"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["left", "right", "other", "solo"]);
        let (from, onto) = (row(&h, "other"), row(&h, "solo"));
        drag(&mut h, from.center(), onto.center() + Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);
        let (from, last) = (row(&h, "solo"), row(&h, "other"));
        drag(&mut h, from.center(), last.center() + Vec2::new(0.0, 40.0));
        assert_eq!(order(&h), ["left", "right", "other", "solo"]);
        // A closed group: its top half is before all of it, its bottom
        // half after all of it.
        h.state_mut().layout.expanded.clear();
        h.run_steps(2);
        let (from, onto) = (row(&h, "solo"), row(&h, "pair"));
        drag(&mut h, from.center(), onto.center() - Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["solo", "left", "right", "other"]);
        let (from, onto) = (row(&h, "solo"), row(&h, "pair"));
        drag(&mut h, from.center(), onto.center() + Vec2::new(0.0, 6.0));
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);

        // The arrows under the list move the row the way they point.
        h.state_mut().set_selection(&[2]);
        h.run_steps(2);
        h.get_by_label("Sew earlier").click();
        h.run_steps(3);
        assert_eq!(order(&h), ["left", "solo", "right", "other"]);
        let (up, down) = (
            h.get_by_label("Sew earlier").rect(),
            h.get_by_label("Sew later").rect(),
        );
        assert!(up.left() < down.left(), "up arrow first: earlier");
        h.state_mut().dock.layers_sewing_order = false;
        h.run_steps(2);
        let (up, down) = (
            h.get_by_label("Sew later").rect(),
            h.get_by_label("Sew earlier").rect(),
        );
        assert!(up.left() < down.left(), "up arrow first: later");
        h.get_by_label("Sew later").click();
        h.run_steps(3);
        assert_eq!(order(&h), ["left", "right", "solo", "other"]);
    }

    #[test]
    fn a_group_with_other_layers_between_its_own_is_listed_in_runs_each_its_own_part() {
        let rect = |id: &str, x: u32| {
            format!(r##"<rect id="{id}" x="{x}" y="5" width="10" height="10" fill="#c00000"/>"##)
        };
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40"><g id="set">{}{}{}{}</g>{}</svg>"##,
            rect("a", 5),
            rect("b", 20),
            rect("c", 35),
            rect("d", 50),
            rect("e", 65),
        );
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
        s.layout.expanded.clear();
        let rows = |s: &Studio| -> Vec<(usize, usize)> {
            s.object_rows()
                .iter()
                .map(|r| match r {
                    ObjRow::Group { members, part, .. } => (part.len(), members.len()),
                    ObjRow::Item { .. } | ObjRow::Letter { .. } => (0, 0),
                })
                .collect()
        };
        // Together: one row, all of it. (The layer beside it is on top.)
        assert_eq!(rows(&s), [(0, 0), (4, 4)]);
        // The other layer sewn between its second and third: a row for
        // each run, saying how much of the group it is.
        s.ed.doc.shapes[2..].rotate_right(1);
        assert_eq!(rows(&s), [(2, 4), (0, 0), (2, 4)]);
        let listed: Vec<Vec<usize>> = s
            .object_rows()
            .into_iter()
            .filter_map(|r| match r {
                ObjRow::Group { part, .. } => Some(part),
                ObjRow::Item { .. } | ObjRow::Letter { .. } => None,
            })
            .collect();
        assert_eq!(listed, [vec![4, 3], vec![1, 0]]);
        // A click on the canvas selects the run its object is in, as the
        // list shows it (⌘-click, the one object).
        let mut clicked = |i: usize, direct: bool| {
            s.click_select(i, false, direct);
            let mut sel = s.sel_indices();
            sel.sort();
            sel
        };
        assert_eq!(clicked(0, false), [0, 1]);
        assert_eq!(clicked(4, false), [3, 4]);
        assert_eq!(clicked(4, true), [4]);
        assert_eq!(clicked(2, false), [2], "the layer between, alone");
        s.set_selection(&[]);
        // And the rows say so.
        let mut h = Harness::builder()
            .with_size(Vec2::new(300.0, 400.0))
            .build_ui_state(|ui, s: &mut Studio| s.objects_body(ui, false), s);
        h.run_steps(3);
        assert_eq!(h.state().dock_ui.thumbs.len(), 3, "a picture for each row");
        // A click on a run's row selects that run, not the rest of the
        // group listed elsewhere.
        h.query_all_by_label("set").next().unwrap().click();
        h.run_steps(3);
        let mut picked = h.state().sel_indices();
        picked.sort();
        assert_eq!(picked, [3, 4]);
        // And a run opens and shuts on its own: the other stays as it was.
        let open = |h: &Harness<'_, Studio>| -> Vec<bool> {
            h.state()
                .object_rows()
                .iter()
                .filter_map(|r| match r {
                    ObjRow::Group { open, .. } => Some(*open),
                    ObjRow::Item { .. } | ObjRow::Letter { .. } => None,
                })
                .collect()
        };
        assert_eq!(open(&h), [false, false]);
        h.state_mut().toggle_run("set", 4);
        assert_eq!(open(&h), [true, false]);
        assert_eq!(h.state().object_rows().len(), 5, "two rows more");
        // And stays open as its layers are sewn in another order (it's the
        // run that's open, whichever of them is first).
        h.state_mut().ed.doc.shapes.swap(3, 4);
        assert_eq!(open(&h), [true, false]);
        h.state_mut().ed.doc.shapes.swap(3, 4);
        // (Open as a whole, as an entered group is: shutting one run
        // leaves the other open.)
        h.state_mut().layout.expanded.clear();
        h.state_mut().layout.expanded.insert("set".into());
        assert_eq!(open(&h), [true, true]);
        h.state_mut().toggle_run("set", 0);
        assert_eq!(open(&h), [true, false]);
        // A rename, undone or redone, preserves each run separately.
        h.state_mut().rename_group("set", "Wings");
        assert_eq!(open(&h), [true, false]);
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        assert_eq!(open(&h), [true, false]);
        assert!(h.state_mut().apply_history(crate::app::History::Redo));
        assert_eq!(open(&h), [true, false]);
    }

    #[test]
    fn layers_go_into_groups_and_out_of_them_and_groups_are_made_and_merged() {
        use crate::commands::Action;
        let rect = |id: &str, x: u32| {
            format!(r##"<rect id="{id}" x="{x}" y="5" width="10" height="10" fill="#c00000"/>"##)
        };
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40"><g id="set">{}{}</g><g id="pair" transform="translate(0 12)">{}{}</g>{}</svg>"##,
            rect("a", 5),
            rect("b", 20),
            rect("c", 35),
            rect("d", 50),
            rect("e", 65),
        );
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
        // (By the first word of its id: the rest is its place in the order.)
        let word = |x: &zigzag::svg::Shape| x.id.split('_').next().unwrap_or("").to_string();
        let at = |s: &Studio, id: &str| s.ed.doc.shapes.iter().position(|x| word(x) == id).unwrap();
        let group = |s: &Studio, id: &str| s.shown_group(at(s, id));
        let order = |s: &Studio| -> String { s.ed.doc.shapes.iter().map(word).collect() };
        let place = |s: &Studio, id: &str| {
            let b = crate::app::shape_bounds(&s.ed.doc.shapes[at(s, id)]);
            ((b.min.x * 10.0).round(), (b.min.y * 10.0).round())
        };
        let places = |s: &Studio| ["a", "b", "c", "d", "e"].map(|id| place(s, id));
        let was = places(&s);
        assert_eq!(order(&s), "abcde");
        // A layer dropped among a group's: in the group, sewn there.
        let undo = s.ed.undo.len();
        assert!(s.drop_layers(&[at(&s, "e")], at(&s, "b"), Some("set")));
        assert_eq!(group(&s, "e").as_deref(), Some("set"));
        assert_eq!((order(&s).as_str(), s.ed.undo.len()), ("aebcd", undo + 1));
        assert_eq!(places(&s), was, "where it was on the cloth");
        // And dropped out at the end: in no group.
        assert!(s.drop_layers(&[at(&s, "e")], 5, None));
        assert_eq!((group(&s, "e"), order(&s).as_str()), (None, "abcde"));
        // A group's layers dropped into another: the two are one, and the
        // one they left is gone (they were turned in it: here as before).
        let pair = [at(&s, "c"), at(&s, "d")];
        assert!(s.drop_layers(&pair, at(&s, "b") + 1, Some("set")));
        for id in ["a", "b", "c", "d"] {
            assert_eq!(group(&s, id).as_deref(), Some("set"), "{id}");
        }
        assert!(!s.ed.doc.to_svg().unwrap().contains("id=\"pair\""));
        assert_eq!(places(&s), was);
        // Ungroup: the selected ones, out.
        s.set_selection(&[at(&s, "c"), at(&s, "d")]);
        assert!(s.action_enabled(Action::Ungroup));
        s.run_action(Action::Ungroup);
        assert_eq!((group(&s, "c"), group(&s, "d")), (None, None));
        assert_eq!(group(&s, "a").as_deref(), Some("set"));
        assert!(!s.action_enabled(Action::Ungroup), "they're in none now");
        // Group: a new one of the selection, sewn together where the last is.
        s.set_selection(&[at(&s, "a"), at(&s, "d")]);
        assert!(s.action_enabled(Action::Group));
        s.run_action(Action::Group);
        let made = group(&s, "d").expect("a group");
        // (At the top, as one of them was: the other leaves its group.)
        assert_eq!(s.ed.doc.shapes[at(&s, "a")].groups, [made.clone()]);
        assert_eq!(order(&s), "bcade");
        assert_eq!(places(&s), was);
        let mut picked = s.sel_indices();
        picked.sort();
        assert_eq!(picked, [at(&s, "a"), at(&s, "d")], "the group, selected");
        // Each of those was one step, undone one at a time.
        s.apply_history(crate::app::History::Undo);
        assert_eq!(group(&s, "d"), None);
        s.apply_history(crate::app::History::Undo);
        assert_eq!(group(&s, "d").as_deref(), Some("set"));
        // And it comes back from the file as it is.
        let again =
            zigzag::document::Document::from_svg(&s.ed.doc.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(
            again.shapes.iter().map(|x| x.groups.clone()).collect::<Vec<_>>(),
            s.ed.doc.shapes.iter().map(|x| x.groups.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_layer_dragged_onto_a_groups_row_goes_into_it_and_beside_one_in_no_group_comes_out() {
        let rect = |id: &str, x: u32| {
            format!(r##"<rect id="{id}" x="{x}" y="5" width="10" height="10" fill="#c00000"/>"##)
        };
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40"><g id="set">{}{}</g>{}{}</svg>"##,
            rect("a", 5),
            rect("b", 20),
            rect("e", 65),
            rect("f", 80),
        );
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
        s.layout.expanded.clear();
        // (The rows' names, kept as the frame would keep them.)
        let mut h = Harness::builder()
            .with_size(Vec2::new(300.0, 400.0))
            .build_ui_state(
                |ui, s: &mut Studio| {
                    s.ed.names = s.ed.doc.object_names();
                    s.objects_body(ui, false)
                },
                s,
            );
        h.run_steps(3);
        let at = |h: &Harness<'_, Studio>, id: &str| {
            h.state()
                .ed.doc
                .shapes
                .iter()
                .position(|x| x.id.split('_').next() == Some(id))
                .unwrap()
        };
        // Onto the middle of the shut group's row: into it.
        let (from, onto) = (h.get_by_label("e").rect(), h.get_by_label("set").rect());
        drag(&mut h, from.center(), onto.center());
        assert_eq!(h.state().shown_group(at(&h, "e")).as_deref(), Some("set"));
        assert_eq!(h.state().group_members("set").len(), 3);
        assert!(h.query_by_label("e").is_none(), "in the group, which is shut");
        // Open, and one of its layers dragged up beside the layer above
        // it, which is in no group: out of it.
        h.state_mut().toggle_run("set", 0);
        h.run_steps(3);
        let (from, beside) = (h.get_by_label("b").rect(), h.get_by_label("f").rect());
        drag(&mut h, from.center(), beside.center() - Vec2::new(0.0, 8.0));
        assert_eq!(h.state().shown_group(at(&h, "b")), None);
        assert_eq!(h.state().group_members("set").len(), 2);
    }

    #[test]
    fn a_documents_only_group_starts_open() {
        let open = |body: &str| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">{body}</svg>"##
            );
            let mut s = Studio::with_file(None, None);
            s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
            let mut open: Vec<String> = s.layout.expanded.iter().cloned().collect();
            open.sort();
            open
        };
        let rect = |id: &str, x: u32| {
            format!(r##"<rect id="{id}" x="{x}" y="5" width="10" height="10" fill="#c00000"/>"##)
        };
        let (a, b, c, d) = (rect("a", 5), rect("b", 20), rect("c", 35), rect("d", 50));
        // The whole design in one group, or one group with layers beside it.
        assert_eq!(open(&format!(r#"<g id="all">{a}{b}{c}</g>"#)), ["all"]);
        assert_eq!(open(&format!(r#"<g id="pair">{a}{b}</g>{c}"#)), ["pair"]);
        // Nothing in it but another group: that one too, and no further
        // once there's a choice.
        assert_eq!(
            open(&format!(
                r#"<g id="outer"><g id="inner"><g id="p">{a}{b}</g><g id="q">{c}{d}</g></g></g>"#
            )),
            ["inner", "outer"]
        );
        // Two groups, or none: as they were, closed.
        assert!(open(&format!(r#"<g id="one">{a}{b}</g><g id="two">{c}{d}</g>"#)).is_empty());
        assert!(open(&format!("{a}{b}")).is_empty());
        // The next document doesn't keep the last one's open groups.
        let mut s = Studio::with_file(None, None);
        s.layout.expanded.insert("stale".into());
        s.set_document(zigzag::document::Document::empty());
        assert!(s.layout.expanded.is_empty());
    }

    #[test]
    fn moving_layers_keeps_their_own_order() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="5" y="5" width="10" height="10" fill="#c00000"/>
            <rect id="b" x="20" y="5" width="10" height="10" fill="#00a000"/>
            <rect id="c" x="35" y="5" width="10" height="10" fill="#0000c0"/>
            <rect id="d" x="50" y="5" width="10" height="10" fill="#c0a000"/>
            <rect id="e" x="65" y="5" width="10" height="10" fill="#00a0c0"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        let order = |s: &Studio| {
            s.ed.doc
                .shapes
                .iter()
                .map(|x| x.id.clone())
                .collect::<Vec<_>>()
        };
        assert!(s.move_layers(&[3, 1], 0));
        assert_eq!(order(&s), ["b", "d", "a", "c", "e"]);
        assert!(s.move_layers(&[0, 1], 5));
        assert_eq!(order(&s), ["a", "c", "e", "b", "d"]);
        assert!(s.move_layers(&[0, 4], 2));
        assert_eq!(order(&s), ["c", "a", "d", "e", "b"]);
        // Where they are already (before themselves, or just after).
        assert!(!s.move_layers(&[1, 2], 1));
        assert!(!s.move_layers(&[1, 2], 3));
        assert!(!s.move_layers(&[], 0));
        assert!(!s.move_layers(&[9], 0));
        assert_eq!(s.ed.undo.len(), 3);
    }

    #[test]
    fn a_line_shows_every_stitch_type_with_the_ones_for_areas_dimmed() {
        use crate::widgets::{ALL_KINDS, allowed_kinds, kind_name};
        use egui_kittest::kittest::NodeT;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="edge" d="M5 25 L55 25" fill="none" stroke="#203040" stroke-width="2"/>
            <rect id="patch" x="5" y="5" width="20" height="12" fill="#c00000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(4);
        let line = (0..2)
            .find(|&i| allowed_kinds(&h.state().ed.doc.shapes[i]).len() < ALL_KINDS.len())
            .unwrap();
        let tiles = |h: &Harness<'_, Studio>| -> Vec<(&'static str, bool)> {
            ALL_KINDS
                .iter()
                .map(|&k| {
                    let name = kind_name(k);
                    let on = h
                        .query_all_by_label(name)
                        .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
                        .any(|n| !n.accesskit_node().is_disabled());
                    (name, on)
                })
                .collect()
        };
        // The line: all of them are there, and those that cover an area
        // can't be chosen.
        h.state_mut().select_index(Some(line));
        h.run_steps(4);
        let on: Vec<&str> = tiles(&h).iter().filter(|t| t.1).map(|t| t.0).collect();
        assert_eq!(on, ["Satin", "Run", "Blanket", "Couching", "Manual"]);
        // (Off has no tile: see the next test.)
        for k in ALL_KINDS.into_iter().filter(|&k| k != Kind::Skip) {
            assert!(
                h.query_all_by_label(kind_name(k))
                    .any(|n| n.accesskit_node().role() == egui::accesskit::Role::Button),
                "{} has a tile",
                kind_name(k)
            );
        }
        let was = h.state().ed.doc.shapes[line].params.kind;
        let fill = h
            .query_all_by_label("Fill")
            .find(|n| n.accesskit_node().is_disabled())
            .unwrap()
            .rect()
            .center();
        h.hover_at(fill);
        h.run_steps(1);
        h.drag_at(fill);
        h.run_steps(1);
        h.drop_at(fill);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[line].params.kind, was);
        // The filled shape: every one can be.
        h.state_mut().select_index(Some(1 - line));
        h.run_steps(4);
        assert!(tiles(&h).iter().filter(|t| t.0 != "Off").all(|t| t.1));
    }

    /// The stitch type in use, clicked again, turns its stitching off (there's
    /// no Off tile); another turns it on again.
    #[test]
    fn clicking_the_stitch_type_in_use_turns_it_off() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="patch" x="5" y="5" width="20" height="12" fill="#c00000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.state_mut().set_document(doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(4);
        let kind = |h: &Harness<'_, Studio>| h.state().ed.doc.shapes[0].params.kind.unwrap_or(Kind::Fill);
        assert_eq!(kind(&h), Kind::Fill);
        let click = |h: &Harness<'_, Studio>, l: &str| {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_label(l)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
                .unwrap()
                .click();
        };
        click(&h, "Fill");
        h.run_steps(3);
        assert_eq!(kind(&h), Kind::Skip, "off");
        assert!(h.query_by_label_contains("Off: not stitched").is_some());
        click(&h, "Satin");
        h.run_steps(3);
        assert_eq!(kind(&h), Kind::Satin, "on again");
    }

    #[test]
    fn a_double_click_on_a_layers_name_renames_it_and_nothing_less_does() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="patch" x="5" y="5" width="20" height="20" fill="#203040"/>
            <rect id="stripe_satin" x="30" y="5" width="20" height="3" fill="#c00000"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        // (Frames a sixtieth of a second apart, so two clicks can be a
        // double-click or not by how many frames lie between them.)
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        // Longer than a double-click takes.
        const A_WHILE: usize = 45;
        // Where a row's name is, and where its thread dot is.
        let row = |h: &Harness<'_, Studio>, name: &str| h.get_by_label(name).rect();
        // (Past the eye and lock columns at the row's left.)
        let on_name = |r: Rect| Pos2::new(r.left() + GUTTER + 70.0, r.center().y);
        let on_dot = |r: Rect| Pos2::new(r.left() + GUTTER + 29.0, r.center().y);
        let click = |h: &mut Harness<'_, Studio>, at: Pos2, times: usize| {
            h.hover_at(at);
            h.run_steps(1);
            for _ in 0..times {
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(1);
            }
            h.run_steps(3);
        };
        let patch = on_name(row(&h, "patch"));
        // One click selects. So does another, a while later: clicking a
        // selected layer again is not asking to rename it.
        click(&mut h, patch, 1);
        assert_eq!(h.state().sel_index(), Some(0));
        assert!(h.state().renaming.is_none());
        h.run_steps(A_WHILE);
        click(&mut h, patch, 1);
        assert!(h.state().renaming.is_none(), "a slow second click");
        h.run_steps(A_WHILE);
        // Nor is a double-click off the name (on the thread dot).
        let dot = on_dot(row(&h, "patch"));
        click(&mut h, dot, 2);
        assert!(h.state().renaming.is_none(), "a double-click on the dot");
        h.run_steps(A_WHILE);
        assert!(h.query_by_label("Layer name").is_none());
        // A double-click on the name: a field, with the name in it.
        click(&mut h, patch, 2);
        assert_eq!(
            h.state().renaming.as_ref().map(|r| (r.0.clone(), r.1.as_str())),
            Some((RenameOf::Object(h.state().ed.doc.shapes[0].uid), "patch"))
        );
        assert!(h.query_by_label("Layer name").is_some());
        // Typing replaces it (it was selected); Enter keeps the new name.
        h.get_by_label("Layer name").type_text("Front Patch");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert!(h.state().renaming.is_none());
        assert_eq!(h.state().ed.names[0], "Front Patch");
        assert!(h.state().ed.modified);
        assert!(h.query_by_label("Front Patch").is_some());
        assert!(h.state().ed.doc.to_svg().unwrap().contains("id=\"Front_Patch"));
        // One undo step.
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        h.state_mut().replan();
        h.run_steps(3);
        assert_eq!(h.state().ed.names[0], "patch");
        // Escape leaves the name alone; so does a name that's a stitch
        // setting, with a word about why.
        h.run_steps(A_WHILE);
        let stripe = on_name(row(&h, "stripe"));
        click(&mut h, stripe, 2);
        assert!(h.state().renaming.is_some());
        h.get_by_label("Layer name").type_text("Never Mind");
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(h.state().renaming.is_none());
        assert_eq!(h.state().ed.names[1], "stripe");
        h.run_steps(A_WHILE);
        click(&mut h, stripe, 2);
        h.get_by_label("Layer name").type_text("fill");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert_eq!(h.state().ed.names[1], "stripe");
        assert_eq!(h.state().ed.doc.shapes[1].params.kind, Some(Kind::Satin));
        assert!(
            h.state().ws.status.contains("stitch setting"),
            "{}",
            h.state().ws.status
        );
    }

    fn rename_fixture(extra_rows: usize) -> Harness<'static, Studio> {
        let mut svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <g id="pair">
              <rect id="left" x="5" y="5" width="15" height="15" fill="#c00000"/>
              <rect id="right" x="25" y="5" width="15" height="15" fill="#00a000"/>
            </g>
            <rect id="solo" x="45" y="5" width="15" height="15" fill="#0000c0"/>"##
            .to_string();
        for i in 0..extra_rows {
            svg.push_str(&format!(
                r##"<rect id="extra{i}" x="{i}" y="22" width="2" height="2" fill="#0000c0"/>"##
            ));
        }
        svg.push_str("</svg>");
        let doc = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Objects);
        h.state_mut().set_document(doc);
        h.run_steps(4);
        h
    }

    fn rename_pair_from_menu(h: &mut Harness<'_, Studio>) {
        let at = layer_row(h, "pair").center();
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
        h.get_by_label("Rename").click();
        h.run_steps(4);
    }

    #[test]
    fn group_menu_renames_the_group_even_with_a_locked_child() {
        for compact in [false, true] {
            let mut h = rename_fixture(0);
            h.state_mut().prefs.compact = compact;
            h.state_mut().ed.doc.shapes[0].params.lock = Some(true);
            h.run_steps(4);
            rename_pair_from_menu(&mut h);
            assert!(matches!(&h.state().renaming, Some((RenameOf::Group(g, _), _, _)) if g == "pair"));
            h.get_by_label("Layer name").type_text("Wings");
            h.run_steps(2);
            h.key_press(egui::Key::Enter);
            h.run_steps(4);
            assert_eq!(h.state().ed.doc.shapes[1].groups, ["Wings"]);
            assert_eq!(h.state().ed.names[1], "right");
        }
    }

    #[test]
    fn f2_reveals_an_offscreen_group_and_preserves_its_open_state() {
        for open in [false, true] {
            let mut h = rename_fixture(60);
            if !open {
                h.state_mut().toggle_run("pair", 0);
            }
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(5);
            assert!(h.query_by_label("pair").is_none());
            h.key_press(egui::Key::F2);
            h.run_steps(30);
            h.get_by_label("Layer name").type_text("Wings");
            h.run_steps(2);
            h.key_press(egui::Key::Enter);
            h.run_steps(4);
            assert_eq!(h.state().ed.doc.shapes[0].groups, ["Wings"]);
            assert_eq!(h.state().run_open("Wings", 0), open);
        }
    }

    #[test]
    fn f2_opens_layers_from_icons_and_escape_cancels_rename() {
        let mut h = rename_fixture(0);
        h.state_mut().dock.iconic = [true, true];
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        h.key_press(egui::Key::F2);
        h.run_steps(15);
        h.get_by_label("Layer name").type_text("Wings");
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(h.state().renaming.is_none());
        assert_eq!(h.state().ed.doc.shapes[0].groups, ["pair"]);
    }

    /// A group is renamed as an object is: a double-click on its name in
    /// Layers (on the rest of its row it opens and closes), F2, or Rename
    /// in its row's menu. Its row stays open under its new name.
    #[test]
    fn a_group_is_renamed_by_double_click_f2_and_its_menu() {
        let mut h = rename_fixture(0);
        const A_WHILE: usize = 45;
        let click = |h: &mut Harness<'_, Studio>, at: Pos2, times: usize| {
            h.hover_at(at);
            h.run_steps(1);
            for _ in 0..times {
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(1);
            }
            h.run_steps(3);
        };
        let uid = |h: &Harness<'_, Studio>, i: usize| h.state().ed.doc.shapes[i].uid;
        assert!(h.state().layout.expanded.contains("pair"));
        // A double-click on the group's name: a field with its name in it,
        // and the group stays open.
        let pair = layer_row(&h, "pair");
        let name = Pos2::new(pair.left() + GUTTER + 70.0, pair.center().y);
        click(&mut h, name, 2);
        assert!(
            matches!(&h.state().renaming, Some((RenameOf::Group(g, _), name, _)) if g == "pair" && name == "pair"),
            "{:?}",
            h.state().renaming
        );
        assert!(h.state().layout.expanded.contains("pair"), "not closed");
        h.get_by_label("Layer name").type_text("Wings");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert!(h.state().renaming.is_none());
        assert_eq!(h.state().group_label(&h.state().ed.doc.shapes[0].groups[0]), "Wings");
        assert!(h.state().ed.doc.to_svg().unwrap().contains("id=\"Wings\""));
        // (Still open, under its new id.)
        assert!(h.state().layout.expanded.contains("Wings"));
        assert!(layer_row(&h, "Wings").height() > 0.0);
        // One undo step.
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        h.run_steps(3);
        assert_eq!(h.state().group_label(&h.state().ed.doc.shapes[0].groups[0]), "pair");
        assert!(h.state().run_open("pair", 0));
        assert!(h.state_mut().apply_history(crate::app::History::Redo));
        assert!(h.state().run_open("Wings", 0));
        assert!(h.state_mut().apply_history(crate::app::History::Undo));
        // F2 with one object selected: its name.
        h.run_steps(A_WHILE);
        h.state_mut().set_selection(&[2]);
        h.run_steps(2);
        h.key_press(egui::Key::F2);
        h.run_steps(4);
        assert_eq!(
            h.state().renaming.as_ref().map(|r| r.0.clone()),
            Some(RenameOf::Object(uid(&h, 2)))
        );
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(h.state().renaming.is_none());
        assert_eq!(h.state().ed.names[2], "solo");
        // F2 with the group selected (its row clicked): the group's.
        h.run_steps(A_WHILE);
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(2);
        h.key_press(egui::Key::F2);
        h.run_steps(4);
        assert!(matches!(h.state().renaming, Some((RenameOf::Group(..), _, _))));
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        // Rename in the group row's menu.
        h.run_steps(A_WHILE);
        rename_pair_from_menu(&mut h);
        assert!(matches!(h.state().renaming, Some((RenameOf::Group(..), _, _))));
        h.get_by_label("Layer name").type_text("Left and right");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert_eq!(h.state().group_label(&h.state().ed.doc.shapes[0].groups[0]), "Left and right");
        // Nothing to rename: several objects that aren't a group.
        h.state_mut().set_selection(&[1, 2]);
        assert!(!h.state().action_enabled(crate::commands::Action::Rename));
    }

    /// A fill's Row Shape menu is past its Angle's value, on its line and
    /// in the panel: as narrow as it goes, at its widest value, and with
    /// the panel no wider for it. The bar starts where the others do.
    #[test]
    fn the_row_shape_menu_fits_beside_the_angle() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        for narrower in [0.0, 25.0, 35.0, 60.0, 90.0, 150.0] {
            let mut h = compact_harness(PanelId::Stitch, three_squares());
            h.state_mut().prefs.compact = false;
            h.state_mut().ed.doc.shapes[0].params.angle = Some(-90.0);
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            if narrower > 0.0 {
                let edge = Pos2::new(h.state().ws.canvas_rect.max.x + 1.0, 400.0);
                drag(&mut h, edge, edge + Vec2::new(narrower, 0.0));
                h.run_steps(10);
            }
            let dock = h.state().ws.canvas_rect.max.x;
            let bar = |h: &Harness<'_, Studio>, name: &str| {
                h.query_all_by_label(name)
                    .filter(|n| n.accesskit_node().role() == Role::Slider)
                    .map(|n| n.rect())
                    .find(|r| r.left() > dock)
                    .unwrap_or_else(|| panic!("no {name}"))
            };
            let (angle, spacing) = (bar(&h, "Angle"), bar(&h, "Spacing"));
            // (Shorter where there's no room for the menu.)
            assert!(angle.width() >= 24.0 && angle.width() <= spacing.width() + 1.0, "{angle:?} {spacing:?}");
            assert!((angle.left() - spacing.left()).abs() < 1.0);
            let value = h
                .query_all_by_role(Role::SpinButton)
                .map(|n| n.rect())
                .find(|r| (r.center().y - angle.center().y).abs() < 3.0 && r.left() > angle.right())
                .expect("its value");
            let menu = h.get_by_role_and_label(Role::ComboBox, "Row Shape").rect();
            // (As far from it as it is from the bar, however short the
            // value is; in a narrow panel, where it has no box, at its
            // widest. The menu stays where it is.)
            let gap = value.left() - angle.right();
            assert!((menu.left() - value.right() - gap).abs() < 1.0, "{narrower}: {angle:?} {value:?} {menu:?}");
            let boxed = value.width() > 35.0;
            for now in [0.0, 45.0] {
                h.state_mut().ed.doc.shapes[0].params.angle = Some(now);
                h.run_steps(4);
                assert_eq!(h.get_by_role_and_label(Role::ComboBox, "Row Shape").rect(), menu, "{narrower}: {now}");
                let shorter = h
                    .query_all_by_role(Role::SpinButton)
                    .map(|n| n.rect())
                    .find(|r| (r.center().y - angle.center().y).abs() < 3.0 && r.left() > angle.right())
                    .expect("its value");
                assert!(!boxed || (shorter.width() - value.width()).abs() < 0.5, "{narrower}: {now}: {shorter:?} {value:?}");
            }
            assert!(boxed || narrower >= 60.0, "{narrower}: {value:?}");
            // (No more than a little into the panel's margin, 12 wide.)
            assert!(menu.right() <= 960.0, "{narrower}: {menu:?}");
            assert!((menu.center().y - angle.center().y).abs() < 2.0, "on the same line");
            assert_eq!(h.state().ws.canvas_rect.max.x, dock);
        }
    }

    /// What a check says, where it's long, is what it's about till it's
    /// clicked for the rest; what's short is all there.
    #[test]
    fn a_long_issue_is_brief_till_its_clicked() {
        let long = "Needle holes bunched in 1 spot: 8 or more fall within 0.2 mm of each other (up to 8, at -0.7, -16.3 mm). That many in one place can cut the cloth or break the thread. Short stitches (on a satin's tight curves) and a wider tip spread them.";
        let name = "Needle holes bunched in 1 spot";
        for w in [170.0, 300.0] {
            let mut h = Harness::builder()
                .with_size(Vec2::new(w, 400.0))
                .build_ui_state(
                    |ui, message: &mut String| {
                        let c = pal_ui(ui).secondary;
                        theme::callout_brief(ui, "issue", c, Icon::Info, message);
                    },
                    long.to_string(),
                );
            h.run_steps(3);
            let brief = h.get_by_label(name).rect();
            assert!(brief.height() < 50.0, "{w}: {brief:?}");
            h.get_by_label(name).click();
            h.run_steps(3);
            let all = h.get_by_label(long).rect();
            assert!(all.height() > brief.height() + 30.0, "{w}: {brief:?} {all:?}");
            assert!(all.max.x <= w && all.max.y <= 400.0, "{w}: {all:?}");
            assert!(h.query_by_label(name).is_none());
            h.get_by_label(long).click();
            h.run_steps(3);
            assert_eq!(h.get_by_label(name).rect(), brief);
            // Short: nothing to click.
            *h.state_mut() = "Too small to fill.".into();
            h.run_steps(3);
            assert!(h.query_by_role(egui::accesskit::Role::Button).is_none());
        }
    }

    /// Opening More moves nothing: a changed setting that's above it stays
    /// there, the others are below, and one that's changed there stays
    /// there till it's shut. Another object's are placed afresh.
    #[test]
    fn more_leaves_changed_rows_where_they_are() {
        use egui_kittest::kittest::NodeT;
        struct Form {
            open: bool,
            of: usize,
            early: bool,
            values: [bool; 3],
        }
        let mut h = Harness::builder()
            .with_size(Vec2::new(400.0, 400.0))
            .build_ui_state(
                |ui, s: &mut Form| {
                    let how = Advanced::Folded { open: s.open };
                    let (early, values) = (s.early, s.values);
                    let mut rows = |fm: &mut theme::Form| {
                        if fm.basic() {
                            fm.row("Always", |_, _| {});
                        }
                        // (One that comes and goes before the others.)
                        if early && fm.advanced(false) {
                            fm.row("Early", |_, _| {});
                        }
                        if fm.advanced(values[0]) {
                            fm.row("One", |_, _| {});
                        }
                        if fm.advanced(values[1]) {
                            fm.row("Two", |_, _| {});
                        }
                        if fm.advanced(values[2]) {
                            fm.row("Three", |_, _| {});
                        }
                    };
                    let left_out = theme::basic_form(ui, "t", s.of, how, &mut rows);
                    ui.label("between");
                    if s.open && left_out > 0 {
                        theme::advanced_form(ui, "t", &mut rows);
                    }
                },
                Form { open: false, of: 1, early: false, values: [false, true, false] },
            );
        // Those above the line between them, and those below.
        let placed = |h: &mut Harness<'_, Form>| {
            h.run_steps(3);
            let y = |name: &str| {
                let all: Vec<f32> = h
                    .query_all_by_role(egui::accesskit::Role::Label)
                    .filter(|n| n.accesskit_node().value().as_deref() == Some(name))
                    .map(|n| n.rect().center().y)
                    .collect();
                assert!(all.len() <= 1, "{name} is there twice");
                all.first().copied()
            };
            let line = y("between").unwrap();
            let side = |above: bool| {
                ["One", "Two", "Three"]
                    .into_iter()
                    .filter(|n| y(n).is_some_and(|at| (at < line) == above))
                    .collect::<Vec<_>>()
            };
            (side(true), side(false))
        };
        assert_eq!(placed(&mut h), (vec!["Two"], vec![]));
        h.state_mut().open = true;
        let opened = (vec!["Two"], vec!["One", "Three"]);
        assert_eq!(placed(&mut h), opened, "it stays above");
        // Changed, put back, and with another row come before them all.
        h.state_mut().values = [true, false, false];
        assert_eq!(placed(&mut h), opened);
        h.state_mut().early = true;
        assert_eq!(placed(&mut h), opened);
        h.state_mut().open = false;
        assert_eq!(placed(&mut h), (vec!["One"], vec![]), "shut, what's changed");
        h.state_mut().open = true;
        assert_eq!(placed(&mut h), (vec!["One"], vec!["Two", "Three"]));
        // Another object, with More open still: its own.
        h.state_mut().of = 2;
        h.state_mut().values = [false, true, true];
        assert_eq!(placed(&mut h), (vec!["Two", "Three"], vec!["One"]));
        h.state_mut().values = [true, true, true];
        assert_eq!(placed(&mut h), (vec!["Two", "Three"], vec!["One"]));
    }

    /// As above, in the Lettering panel: the tracking that's been changed
    /// stays where it is as More's clicked.
    #[test]
    fn changed_tracking_stays_put_as_more_opens() {
        use egui_kittest::kittest::NodeT;
        let mut h = compact_harness(PanelId::Lettering, zigzag::document::Document::empty());
        let spec = zigzag::document::TextSpec {
            text: "HI".into(),
            spacing_mm: 0.6,
            ..Default::default()
        };
        let i = h.state_mut().add_lettering(&spec, (0.0, 0.0)).unwrap();
        h.state_mut().set_selection(&[i]);
        h.run_steps(10);
        let y = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_role(egui::accesskit::Role::Label)
                .filter(|n| n.accesskit_node().value().as_deref() == Some(name))
                .map(|n| n.rect().center().y)
                .collect::<Vec<_>>()
        };
        let was = y(&h, "Tracking");
        assert_eq!((was.len(), y(&h, "Kern").len()), (1, 0));
        h.get_by_label("More").click();
        h.run_steps(8);
        assert_eq!(y(&h, "Tracking"), was);
        assert!(y(&h, "Kern")[0] > was[0] && y(&h, "Align")[0] > was[0]);
        let kern = y(&h, "Kern");
        let field = h.query_all_by_role(egui::accesskit::Role::SpinButton)
            .find(|n| (n.rect().center().y - kern[0]).abs() < 3.)
            .expect("Kern field").rect().center();
        h.hover_at(field);
        h.run_steps(60);
        let tips: Vec<_> = h.query_all_by_role(egui::accesskit::Role::Label)
            .filter_map(|n| n.accesskit_node().value()).collect();
        assert!(tips.iter().any(|v| v.contains("click between two letters")), "{field:?} {tips:?}");
        h.hover_at(h.state().ws.canvas_rect.center());
        h.run_steps(2);
        // Kern stays put too, as its pair's there to set and not.
        h.state_mut().edit_text_at(i, zigzag::geom::P::default());
        h.run_steps(6);
        assert_eq!((y(&h, "Tracking"), y(&h, "Kern")), (was.clone(), kern));
        h.state_mut().finish_typing();
        h.run_steps(6);
        h.get_by_label("Less").click();
        h.run_steps(8);
        assert_eq!((y(&h, "Tracking"), y(&h, "Kern").len()), (was, 0));
    }

    #[test]
    fn a_changed_row_stays_while_its_dragged_back_to_what_it_was() {
        // Basic, a setting that's been changed: its row shows. Dragged to
        // the value it had (a lean back to 0), the row stays under the
        // pointer until it's let go, and then goes.
        let mut h = Harness::builder()
            .with_size(Vec2::new(400.0, 200.0))
            .build_ui_state(
                |ui, v: &mut f64| {
                    theme::form_for(ui, "t", false, |fm| {
                        if fm.advanced(*v != 0.0) {
                            fm.row("Lean", |ui, lid| {
                                ui.add(egui::DragValue::new(v)).labelled_by(lid);
                            });
                        }
                    });
                },
                4.0,
            );
        h.run_steps(2);
        assert!(h.query_by_label("Lean").is_some());
        let at = h
            .query_all_by_role(egui::accesskit::Role::SpinButton)
            .next()
            .expect("its value")
            .rect()
            .center();
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(2);
        *h.state_mut() = 0.0;
        h.run_steps(3);
        assert!(h.query_by_label("Lean").is_some(), "still in hand");
        h.drop_at(at);
        h.run_steps(3);
        assert!(h.query_by_label("Lean").is_none(), "let go: back to Basic");
    }

    #[test]
    fn an_appliques_cover_position_is_an_advanced_row() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
              <rect id="patch_applique" x="20" y="30" width="40" height="40" fill="#123456"/>
            </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.state_mut().set_document(doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        // (Other panels have a Position of their own: counted apart.)
        let rows = |h: &Harness<'_, Studio>| h.query_all_by_label("Position").count();
        let every = rows(&h);
        h.state_mut().prefs.advanced = false;
        h.run_steps(3);
        let basic = rows(&h);
        assert_eq!(every, basic + 1, "every setting: the cover's position; basic: not until it's set");
        h.state_mut().ed.doc.shapes[0].params.satin_position = Some(40.0);
        h.run_steps(3);
        assert_eq!(rows(&h), basic + 1, "basic, once set");
    }

    #[test]
    fn basic_shows_what_most_designs_need_and_whatever_was_changed() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
              <path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
            </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        assert!(h.state().prefs.advanced, "every setting to begin with");
        h.state_mut().prefs.advanced = false;
        h.state_mut().set_document(doc);
        h.run_steps(3);
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        let advanced = [
            "Pull comp.",
            "Lean",
            "Corners",
            "Short stitches",
            "Auto split",
            "Remove overlaps",
        ];
        // (The Sewing row's two menus, Start and End, are named by it.)
        let sewing = |h: &Harness<'_, Studio>| h.query_all_by_label("Sewing").count();
        assert!(h.query_by_label("Density").is_some());
        for name in advanced {
            assert!(h.query_by_label(name).is_none(), "{name} is advanced");
        }
        assert_eq!(sewing(&h), 0, "Sewing is advanced");
        // A change marks the group, without forcing its details open.
        h.state_mut().ed.doc.shapes[0].params.lean = Some(4.0);
        h.run_steps(3);
        assert!(h.query_by_label("Lean").is_none());
        toggle_satin_details(&mut h, "Stitch");
        assert!(h.query_by_label("Lean").is_some());
        assert!(h.query_by_label("Pull comp.").is_none());
        // Each panel's More has its own: the Stitch and the Document
        // panels', here.
        assert_eq!(h.query_all_by_label("More").count(), 2);
        h.state_mut().prefs.set_fold("more-stitch", true);
        h.run_steps(3);
        assert!(h.query_by_label("Pull comp.").is_some() && h.query_all_by_label("Sewing").next().is_some());
        assert_eq!(h.query_all_by_label("Lean").count(), 1, "once, with the rest");
        assert!(h.query_by_label("Remove overlaps").is_none(), "the Document panel's own");
        assert!(h.query_by_label("Less").is_some() && h.query_by_label("More").is_some());
        h.state_mut().prefs.set_fold("more-stitch", false);
        // Advanced: everything, with nothing more to show.
        h.state_mut().prefs.advanced = true;
        h.run_steps(3);
        assert!(h.query_by_label("More").is_none());
        toggle_satin_details(&mut h, "Shape");
        for name in advanced {
            assert!(h.query_by_label(name).is_some(), "{name} shows in Advanced");
        }
        assert_eq!(sewing(&h), 2, "Sewing shows in Advanced");
    }

    #[test]
    fn the_unit_is_remembered() {
        let f = std::env::temp_dir().join(format!("tl-units-{}.json", std::process::id()));
        let mut d = DockState::load_from(Some(f.clone()));
        assert_eq!(d.units, crate::units::Unit::Mm, "millimetres to start");
        d.units = crate::units::Unit::In;
        d.save();
        assert_eq!(
            DockState::load_from(Some(f.clone())).units,
            crate::units::Unit::In
        );
        d.reset_layout();
        assert_eq!(d.units, crate::units::Unit::In, "Reset Panels keeps it");
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn stitch_types_show_as_icons() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        let blurb = kind_blurb(Kind::Satin);
        assert!(h.query_by_label(&blurb).is_none(), "icons only");
        h.get_by_label("Satin"); // the icon, named for screen readers
        assert!(h.query_by_label_contains("Tip: name layers").is_none());
        assert!(h.query_by_label_contains("Select an object").is_none());
        // Panel menus no longer offer descriptions.
        h.get_by_label("Transform menu").click();
        h.run_steps(2);
        assert!(h.query_by_label("Show Descriptions").is_none());
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        // The menu also hides the panel.
        h.get_by_label("Threads menu").click();
        h.run_steps(2);
        h.get_by_label("Hide Panel").click();
        h.run_steps(2);
        assert!(!h.state().dock.visible(PanelId::Threads));
    }

    /// A small window in the Compact layout, with only `panel` showing.
    fn compact_harness(panel: PanelId, doc: zigzag::document::Document) -> Harness<'static, Studio> {
        let mut s = Studio::with_file(None, None);
        s.prefs.compact = true;
        s.prefs.advanced = true;
        for p in ALL {
            s.dock.hidden[p.index()] = p != panel;
            s.dock.tab_of[p.index()] = None;
        }
        let mut h = Harness::builder()
            .with_size(Vec2::new(968.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.state_mut().set_document(doc);
        h.run_steps(20);
        h
    }

    /// A filled stroke 14 mm wide along a third of a circle 30 mm in
    /// radius, set to Satin.
    fn wide_satin_stroke() -> zigzag::document::Document {
        let at = |k: usize, r: f64| {
            let a = (200.0 + 140.0 * k as f64 / 60.0).to_radians();
            format!("{:.3},{:.3}", 50.0 + r * a.cos(), 60.0 + r * a.sin())
        };
        let pts: Vec<String> =
            (0..=60).map(|k| at(k, 37.0)).chain((0..=60).rev().map(|k| at(k, 23.0))).collect();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="stroke satin" fill="#c00000" d="M{} Z"/></svg>"##,
            pts.join(" L")
        );
        zigzag::document::Document::from_svg(&svg, "t", None).unwrap()
    }

    /// Column or Border chosen: the row they're in stays under the pointer,
    /// though a border has no directions and isn't too wide to be satin.
    #[test]
    fn choosing_column_or_border_doesnt_move_them() {
        use egui_kittest::kittest::Queryable;
        use zigzag::checks::{SAID_FILLED, SAID_ROWS};
        let mut square = three_red_squares();
        square.shapes[0].params.kind = Some(Kind::Satin);
        for (doc, note) in [(square, SAID_FILLED), (wide_satin_stroke(), SAID_ROWS)] {
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = false;
            h.state_mut().set_selection(&[0]);
            let settle = |h: &mut Harness<'_, Studio>| {
                h.run_steps(5);
                for _ in 0..400 {
                    if !h.state().ed.dirty && !h.state().ed.planner.pending {
                        break;
                    }
                    h.run_steps(1);
                }
                h.run_steps(5);
            };
            settle(&mut h);
            let noted = |h: &Harness<'_, Studio>| h.state().ed.issues.iter().any(|x| x.shape == Some(0) && x.message.starts_with(note));
            let at = |h: &Harness<'_, Studio>| h.get_by_label("Border").rect();
            let was = at(&h);
            assert!(noted(&h), "{note}: {:?}", h.state().ed.issues);
            assert!(h.get_by_label("Add Line").rect().top() > was.bottom(), "{note}");
            h.get_by_label("Border").click();
            settle(&mut h);
            assert!(h.state().ed.doc.shapes[0].params.is_border(), "{note}");
            assert!(!noted(&h) && h.query_by_label("Add Line").is_none(), "{note}");
            assert_eq!(at(&h), was, "{note}: a border");
            h.get_by_label("Column").click();
            settle(&mut h);
            assert!(noted(&h) && h.query_by_label("Add Line").is_some(), "{note}");
            assert_eq!(at(&h), was, "{note}: a column again");
        }
    }

    #[test]
    fn a_satin_sewn_in_rows_says_so_and_can_be_narrowed_from_its_note() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Stitch, wide_satin_stroke());
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        for _ in 0..400 {
            h.run_steps(1);
            if !h.state().ed.issues.is_empty() && !h.state().ed.dirty {
                break;
            }
        }
        h.run_steps(5);
        let said: Vec<String> = h.state().ed.issues.iter().map(|i| i.message.clone()).collect();
        assert!(said.iter().any(|m| m.starts_with(zigzag::checks::SAID_ROWS)), "{said:?}");
        let before = h.state().ed.design.stitch_count();
        // (Under the stitch types, in view: not down among the notes.)
        let (note, types) = (h.get_by_label("Narrow to Satin Width").rect(), h.get_by_label("Density").rect());
        assert!(note.bottom() < types.top(), "{note:?} {types:?}");
        h.get_by_label("Narrow to Satin Width").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.undo.len(), 1, "one step to undo");
        for _ in 0..400 {
            h.run_steps(1);
            if !h.state().ed.dirty && !h.state().ed.planner.pending {
                break;
            }
        }
        h.run_steps(5);
        let said: Vec<String> = h.state().ed.issues.iter().map(|i| i.message.clone()).collect();
        assert!(
            !said.iter().any(|m| {
                m.starts_with(zigzag::checks::SAID_ROWS) || m.starts_with(zigzag::checks::SAID_FILLED)
            }),
            "satin now: {said:?}"
        );
        assert!(h.state().ed.design.stitch_count() < before, "a stitch across, not rows of them");
        assert!(h.query_by_label("Narrow to Satin Width").is_none());
    }

    #[test]
    fn follow_shape_lays_a_fills_line_down_its_middle_and_straight_takes_it_away() {
        use zigzag::geom::P;
        // A bow 14 mm wide, round 140° of a circle 30 mm in radius.
        let mut doc = wide_satin_stroke();
        doc.shapes[0].params.kind = Some(Kind::Fill);
        // (No underlay: its rows run across the top ones.)
        doc.shapes[0].params.underlay = Some(false);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        assert_eq!(rows_now(&mut h), "Straight", "no line yet");
        choose_rows(&mut h, "Follow Shape");
        assert_eq!(rows_now(&mut h), "Follow Shape");
        let s = h.state();
        assert_eq!(s.ed.undo.len(), 1, "one step to undo");
        let line = zigzag::design::fill_line(&s.ed.doc.shapes[0]).expect("a line down its middle");
        // Down the middle: 30 mm from the bow's centre, all the way.
        // (Design units are laid out from the artwork's middle: the bow's
        // centre is under the top of it by its outer radius.)
        let b = crate::app::shape_bounds(&s.ed.doc.shapes[0]);
        let centre = P::new(b.center().x, b.min.y + 370.0);
        for q in &line {
            let r = q.dist(centre);
            assert!((r - 300.0).abs() < 12.0, "{q:?} is {r:.0} out");
        }
        let reach = line[0].dist(line[line.len() - 1]);
        assert!(reach > 450.0, "from one end to the other: {reach:.0}");
        let kept = s.ed.doc.shapes[0].params.guide.as_ref().unwrap().len();
        assert!(kept <= 6, "a path of few points: {kept}");
        assert!(s.ws.status.contains("follow"), "{}", s.ws.status);
        // Its rows go round with it: a stitch in the middle of the bow
        // runs across the way out from the centre.
        for _ in 0..400 {
            h.run_steps(1);
            if !h.state().ed.dirty && !h.state().ed.planner.pending {
                break;
            }
        }
        h.run_steps(5);
        let stitches: Vec<P> =
            h.state().ed.design.blocks.iter().flat_map(|b| b.runs.iter()).flat_map(|r| r.pts.iter().copied()).collect();
        let (mut round, mut all) = (0, 0);
        for w in stitches.windows(2) {
            let (d, mid) = (w[1] - w[0], w[0].lerp(w[1], 0.5) - centre);
            if d.len() > 20.0 && (mid.len() - 300.0).abs() < 40.0 {
                all += 1;
                round += usize::from(d.norm().dot(mid.norm()).abs() < 0.3);
            }
        }
        assert!(all > 200 && round * 10 > all * 9, "{round} of {all} stitches go round");

        choose_rows(&mut h, "Straight");
        assert_eq!(h.state().ed.doc.shapes[0].params.guide, None);
        assert_eq!(rows_now(&mut h), "Straight");
    }

    #[test]
    fn fill_texture_preset_changes_all_selected_shapes_and_keeps_their_angles() {
        use egui_kittest::kittest::Queryable;
        use zigzag::stitch::fill::Texture;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="30mm" viewBox="0 0 70 30">
            <rect id="one" x="5" y="3" width="25" height="22"/>
            <rect id="two" x="40" y="3" width="25" height="22"/></svg>"#;
        let mut doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        doc.shapes[0].params.set_fill_texture(Texture::FUR);
        doc.shapes[1].params.angle = Some(25.0);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        use egui::accesskit::Role;
        assert!(h.query_by_label("Stagger").is_none());
        h.get_by_role_and_label(Role::ComboBox, "Fill Style").click();
        h.run_steps(5);
        for style in ["Tatami", "Natural", "Fur", "Thread Painting"] {
            h.get_by_label(style);
        }
        h.get_by_label("Fur").click();
        h.run_steps(5);
        let shapes = &h.state().ed.doc.shapes;
        assert!(shapes.iter().all(|s| s.params.fill_texture() == Texture::FUR));
        assert_eq!(shapes[1].params.angle, Some(25.0));
        assert!(h.query_by_label("Stagger").is_none());
        h.get_by_label("Show fill settings").click();
        h.run_steps(4);
        h.get_by_role_and_label(Role::Slider, "Stagger");
        h.get_by_role_and_label(Role::ComboBox, "Edges");
        h.get_by_label("Outside").scroll_to_me();
        h.run_steps(5);
        h.get_by_label("Outside").click();
        h.run_steps(4);
        h.get_by_label("Hide fill settings").click();
        h.run_steps(4);
        assert!(h.query_by_label("Edges").is_none());
        let outside = Texture { position: zigzag::stitch::fill::FeatherPosition::Outside, ..Texture::FUR };
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.fill_texture() == outside));
        h.get_by_label("Show fill settings").click();
        h.run_steps(4);
        h.get_by_role_and_label(Role::ComboBox, "Fill Style").click();
        h.run_steps(4);
        h.get_by_label("Tatami").click();
        h.run_steps(4);
        assert!(h.query_by_label("Stagger").is_none());
        h.get_by_label("Show fill settings").click();
        h.run_steps(4);
        h.get_by_role_and_label(Role::Slider, "Stagger");
        assert!(h.query_by_label("Edges").is_none());
        assert!(h.query_by_label("Outside").is_none());
        assert!(h.state().ed.doc.shapes.iter().all(|s| s.params.fill_texture() == Texture::STANDARD));
    }

    #[test]
    fn fill_style_frame_leaves_space_above_and_below_the_settings() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        use zigzag::stitch::fill::Texture;

        for (compact, texture) in [
            (false, Texture::FUR),
            (false, Texture::STANDARD),
            (true, Texture::FUR),
        ] {
            let mut doc = three_squares();
            doc.shapes[0].params.set_fill_texture(texture);
            // (Set, so its row is always there under the style's.)
            doc.shapes[0].params.len = Some(2.5);
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.state_mut().set_selection(&[0]);
            h.run_steps(5);
            h.get_by_label("Show fill settings").click();
            h.run_steps(4);

            let menu = h.get_by_role_and_label(Role::ComboBox, "Fill Style").rect();
            let spacing = h.get_by_role_and_label(Role::Slider, "Spacing").rect();
            assert_eq!(menu.x_range(), spacing.x_range(), "compact={compact}");
            let options = h.get_by_label("Hide fill settings").rect();
            assert!(options.width() > options.height() && options.left() > menu.right());
            let first = h.get_by_role_and_label(Role::Slider, "Stagger").rect();
            let last = if texture == Texture::FUR {
                h.get_by_label("Position").rect()
            } else {
                h.get_by_role_and_label(Role::Slider, "Feather").rect()
            };
            let next = h.get_by_role_and_label(Role::Slider, "Length").rect();
            let gap = if compact { theme::space::XS } else { theme::space::S };
            let is_frame = |s: &egui::Shape| matches!(s, egui::Shape::Rect(r)
                if r.stroke.width > 0.0 && r.fill == Color32::TRANSPARENT
                    && r.rect.top() >= menu.bottom() + gap - 0.5
                    && r.rect.shrink(7.0).contains_rect(first.union(last))
                    && r.rect.bottom() + gap <= next.top() + 0.5);
            assert!(first.left() > menu.left(), "{compact} {texture:?} {first:?} {menu:?}");
            assert!(h.output().shapes.iter().any(|s| is_frame(&s.shape)), "{compact} {texture:?}");
            assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == "Randomness" && !t.galley.elided
            )), "full label in compact={compact}");
            h.get_by_label("Hide fill settings").click();
            h.run_steps(4);
            assert!(!h.output().shapes.iter().any(|s| is_frame(&s.shape)));
        }
    }

    #[test]
    fn compact_has_the_row_shape_menu_among_the_basic_settings() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <rect id="banner" x="20" y="40" width="60" height="20" fill="#c00000"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        assert!(h.query_by_label("More").is_some(), "the advanced ones folded away");
        choose_rows(&mut h, "Arc");
        assert_eq!(h.state().ed.doc.row_shape(0).map(|r| r.0), Some(zigzag::document::RowShape::Arc));
        assert_eq!(rows_now(&mut h), "Arc");
    }

    #[test]
    fn setting_the_angle_in_the_panel_turns_the_line_and_keeps_it() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <rect id="banner" x="20" y="40" width="60" height="20" fill="#c00000"/></svg>"##;
        let mut doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        doc.shapes[0].params.angle = Some(0.0);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        choose_rows(&mut h, "Peak");
        // The angle slider dragged.
        let bar = h.get_by_role_and_label(egui::accesskit::Role::Slider, "Angle").rect();
        let c = bar.center();
        h.hover_at(c);
        h.run_steps(1);
        h.drag_at(c);
        h.run_steps(1);
        for k in 1..=6 {
            h.hover_at(c + Vec2::new(5.0 * k as f32, 0.0));
            h.run_steps(1);
        }
        h.drop_at(c + Vec2::new(30.0, 0.0));
        h.run_steps(5);
        let s = h.state();
        let angle = s.ed.doc.shapes[0].params.angle.unwrap();
        assert!(angle > 10.0, "{angle}");
        assert_eq!(s.ed.doc.row_shape(0), Some((zigzag::document::RowShape::Peak, false)), "laid again at {angle}°");
        assert_eq!(rows_now(&mut h), "Peak");
    }

    /// What the Stitch panel's Row Shape menu says it's set to, once
    /// that's worked out.
    fn rows_now(h: &mut Harness<'_, Studio>) -> String {
        use egui_kittest::kittest::{NodeT, Queryable};
        h.run_steps(1);
        for _ in 0..2000 {
            if h.state().dock_ui.laid_rows.finding.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.run_steps(1);
        }
        h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Row Shape")
            .accesskit_node()
            .value()
            .expect("what it's set to")
    }

    /// Choose `name` in the Stitch panel's Row Shape menu.
    fn choose_rows(h: &mut Harness<'_, Studio>, name: &str) {
        use egui_kittest::kittest::Queryable;
        h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Row Shape").click();
        h.run_steps(4);
        h.get_by_role_and_label(egui::accesskit::Role::MenuItem, name).click();
        h.run_steps(5);
    }

    #[test]
    fn the_row_shape_menu_lays_peaks_and_waves_and_shows_which_is_laid() {
        use egui_kittest::kittest::{NodeT, Queryable};
        use zigzag::document::RowShape;
        // (Yarn couched in zigzag rows has the same menu.)
        for id in ["banner", "banner couching border=0 seq=zigzag"] {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
                <rect id="{id}" x="20" y="40" width="60" height="20" fill="#c00000"/></svg>"##);
            let mut doc = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
            doc.shapes[0].params.angle = Some(0.0);
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = false;
            h.state_mut().set_selection(&[0]);
            h.run_steps(5);
            assert_eq!(rows_now(&mut h), "Straight");
            // Nothing to turn over yet.
            h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Row Shape").click();
            h.run_steps(4);
            let flip = h.get_by_role_and_label(egui::accesskit::Role::MenuItem, "Flip");
            assert!(flip.accesskit_node().is_disabled());
            h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Row Shape").click();
            h.run_steps(4);
            for (label, shape, points) in [
                ("Peak", RowShape::Peak, 3),
                ("Wave", RowShape::Wave, 5),
                ("Arc", RowShape::Arc, 3),
            ] {
                choose_rows(&mut h, label);
                assert_eq!(h.state().ed.doc.shapes[0].params.guide.as_ref().map(|g| g.len()), Some(points));
                assert_eq!(h.state().ed.doc.row_shape(0), Some((shape, false)), "{label}");
                assert_eq!(rows_now(&mut h), label);
                choose_rows(&mut h, "Flip");
                assert_eq!(h.state().ed.doc.row_shape(0), Some((shape, true)), "{label} turned over");
                assert_eq!(rows_now(&mut h), label, "still {label}");
                let undo = h.state().ed.undo.len();
                choose_rows(&mut h, label);
                assert_eq!(h.state().ed.doc.row_shape(0), Some((shape, true)), "what it is already: no change");
                assert_eq!(h.state().ed.undo.len(), undo);
            }
            assert_eq!(h.state().ed.undo.len(), 6, "a step each");
            // A line bent by hand is none of them.
            h.state_mut()
                .structural(|d| {
                    let mut line = zigzag::design::fill_line_path(&d.shapes[0]).unwrap();
                    line.anchors[1].p.y -= 40.0;
                    zigzag::design::set_fill_line(&mut d.shapes[0], Some(&line));
                    Ok(())
                })
                .unwrap();
            h.run_steps(5);
            assert_eq!(rows_now(&mut h), "Custom Line");
        }
    }

    #[test]
    fn the_row_shape_menu_is_for_every_fill_selected() {
        use zigzag::document::RowShape;
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        let rows = |h: &Harness<'_, Studio>| [0, 1, 2].map(|i| h.state().ed.doc.row_shape(i));
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        choose_rows(&mut h, "Peak");
        choose_rows(&mut h, "Flip");
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        assert_eq!(rows_now(&mut h), "Mixed");
        // The one that's a peak already stays as it is.
        choose_rows(&mut h, "Peak");
        assert_eq!(rows(&h), [Some((RowShape::Peak, true)), Some((RowShape::Peak, false)), None]);
        assert_eq!(rows_now(&mut h), "Peak");
        choose_rows(&mut h, "Flip");
        assert_eq!(rows(&h), [Some((RowShape::Peak, false)), Some((RowShape::Peak, true)), None]);
        // With only the second one's line, Straight takes it away too.
        h.state_mut().ed.doc.shapes[0].params.guide = None;
        h.run_steps(5);
        assert_eq!(rows_now(&mut h), "Mixed");
        choose_rows(&mut h, "Straight");
        assert_eq!(rows(&h), [None; 3]);
        assert_eq!(rows_now(&mut h), "Straight");
    }

    #[test]
    fn arc_lays_a_fills_line_as_an_arc_and_flip_bends_it_the_other_way() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <rect id="banner" x="20" y="40" width="60" height="20" fill="#c00000"/></svg>"##;
        let mut doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        doc.shapes[0].params.angle = Some(0.0);
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        // Its middle above its ends, up the canvas; then below them.
        let bulge = |s: &Studio| {
            let p = zigzag::design::fill_line_path(&s.ed.doc.shapes[0]).expect("a line");
            let [a, m, b] = [0, 1, 2].map(|k| p.anchors[k].p);
            zigzag::geom::cross(b - a, m - a).signum()
        };
        choose_rows(&mut h, "Arc");
        let s = h.state();
        assert_eq!(s.ed.undo.len(), 1, "one step to undo");
        assert_eq!(s.ed.doc.shapes[0].params.guide.as_ref().unwrap().len(), 3);
        assert_eq!(s.ed.doc.shapes[0].params.angle, Some(0.0));
        assert_eq!(bulge(s), -1.0);
        assert!(s.ws.status.contains("line"), "{}", s.ws.status);
        choose_rows(&mut h, "Flip");
        assert_eq!(h.state().ed.undo.len(), 2);
        assert_eq!(bulge(h.state()), 1.0);
        // Straight takes it away, as any line.
        choose_rows(&mut h, "Straight");
        assert_eq!(h.state().ed.doc.shapes[0].params.guide, None);
    }

    fn three_squares() -> zigzag::document::Document {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="two" x="25" y="5" width="15" height="15" fill="#00a000"/>
            <rect id="three" x="45" y="5" width="15" height="15" fill="#0000c0"/>
        </svg>"##;
        zigzag::document::Document::from_svg(svg, "t", None).unwrap()
    }

    /// [`three_squares`], all in one thread.
    fn three_red_squares() -> zigzag::document::Document {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="one" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="two" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="three" x="45" y="5" width="15" height="15" fill="#c00000"/>
        </svg>"##;
        zigzag::document::Document::from_svg(svg, "t", None).unwrap()
    }

    /// Where a thread ends, at a change of thread or the design's end, a
    /// cut or a stop comes to nothing, so none is offered; one that's set
    /// can be taken off. An object's own stop doesn't end its thread.
    #[test]
    fn nothing_is_offered_after_the_last_object_in_a_thread() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = compact_harness(PanelId::Objects, three_squares());
        let menu = |h: &mut Harness<'_, Studio>, name: &str| {
            let r = layer_row(h, name);
            h.hover_at(r.center());
            h.run_steps(3);
            h.get_by_label("Layer Options").click();
            h.run_steps(6);
            let on = h.query_by_label("Trim After").map(|n| !n.accesskit_node().is_disabled());
            h.key_press(egui::Key::Escape);
            h.run_steps(4);
            on
        };
        // Its place only says what's there: a click opens nothing.
        let two = layer_row(&h, "two");
        h.hover_at(two.center());
        h.run_steps(3);
        let place = h.get_by_label("After this object").rect().center();
        h.hover_at(place);
        h.run_steps(2);
        h.drag_at(place);
        h.run_steps(1);
        h.drop_at(place);
        h.run_steps(6);
        assert!(h.query_by_label("Stop").is_none(), "no bar");
        for name in ["one", "two", "three"] {
            assert_eq!(menu(&mut h, name), None, "{name}");
        }
        // Set before (or since moved there): it can be taken off.
        h.state_mut().ed.doc.shapes[1].params.trim = Some(true);
        h.state_mut().plan_now();
        h.run_steps(6);
        assert_eq!(menu(&mut h, "two"), Some(true));
        // Stopped partway through a thread, there's still a cut to set.
        let mut h = compact_harness(PanelId::Objects, three_red_squares());
        h.state_mut().plan_now();
        let first = h.state().ed.design.block_shapes[0][0];
        let name = h.state().ed.names[first].clone();
        h.state_mut().ed.doc.shapes[first].params.stop = Some(true);
        h.state_mut().ed.dirty = true;
        h.run_steps(2);
        h.state_mut().plan_now();
        h.run_steps(6);
        assert_eq!(h.state().ed.design.blocks.len(), 2);
        assert_eq!(menu(&mut h, &name), Some(true));
    }

    /// A row's stitch type, clicked, is a bar of a few to pick from, the
    /// one in use among them, and "…" for the rest: for its object, or all
    /// those selected with it.
    #[test]
    fn a_rows_stitch_type_is_picked_from_a_bar() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
            <rect id="one" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="two" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="three" x="45" y="5" width="15" height="15" fill="#c00000"/>
            <path id="line" d="M5 40 L60 40" fill="none" stroke="#c00000" stroke-width="0.5"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = compact_harness(PanelId::Objects, doc);
        h.state_mut().prefs.compact = false;
        h.run_steps(10);
        let at = |h: &Harness<'_, Studio>, name: &str| {
            h.state().ed.names.iter().position(|n| n == name).unwrap()
        };
        let kinds = |h: &Harness<'_, Studio>| {
            ["one", "two", "three", "line"].map(|n| h.state().ed.doc.shapes[at(h, n)].params.kind)
        };
        let press = |h: &mut Harness<'_, Studio>, c: Pos2| {
            h.hover_at(c);
            h.run_steps(2);
            h.drag_at(c);
            h.run_steps(1);
            h.drop_at(c);
            h.run_steps(8);
        };
        let open = |h: &mut Harness<'_, Studio>, name: &str| {
            let row = layer_row(h, name);
            let icon = h
                .query_all_by_label("Stitch Type")
                .map(|n| n.rect())
                .find(|r| (r.center().y - row.center().y).abs() < 2.0)
                .unwrap_or_else(|| panic!("no icon on {name}"));
            press(h, icon.center());
        };
        let has = |h: &Harness<'_, Studio>, k: &str| h.query_by_label(k).is_some();
        let pick = |h: &mut Harness<'_, Studio>, k: &str| {
            let c = h.get_by_label(k).rect().center();
            press(h, c);
        };
        let was = kinds(&h);
        open(&mut h, "one");
        assert_eq!(kinds(&h), was);
        assert!(h.state().sel_indices().is_empty(), "it isn't selected for that");
        for k in ["Fill", "Satin", "Run", "Contour"] {
            assert!(has(&h, k), "{k}");
        }
        assert!(!has(&h, "Blanket") && !has(&h, "Tartan"));
        // The rest, in the same bar; then one of them, in one step.
        pick(&mut h, "More Stitch Types");
        assert!(has(&h, "Tartan") && has(&h, "Fewer Stitch Types"));
        let undo = h.state().ed.undo.len();
        pick(&mut h, "Meander");
        assert_eq!(kinds(&h)[0], Some(Kind::Meander));
        assert_eq!(kinds(&h)[1..], was[1..], "only its own");
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert!(!has(&h, "Tartan"), "and it's closed");
        // Its own is among the few, the next time; not the rest.
        open(&mut h, "one");
        assert!(has(&h, "Meander") && has(&h, "Fill") && !has(&h, "Contour"));
        // Clicked again, it's off.
        pick(&mut h, "Meander");
        assert_eq!(kinds(&h)[0], Some(Kind::Skip));
        // One of those selected: all of them, and no others.
        let sel = [at(&h, "one"), at(&h, "two")];
        h.state_mut().set_selection(&sel);
        h.run_steps(4);
        open(&mut h, "two");
        pick(&mut h, "Contour");
        let now = kinds(&h);
        assert_eq!((now[0], now[1]), (Some(Kind::Contour), Some(Kind::Contour)));
        assert_eq!(now[2..], was[2..]);
        // (A row that isn't selected: just that.)
        open(&mut h, "three");
        pick(&mut h, "Satin");
        assert_eq!(kinds(&h)[2], Some(Kind::Satin));
        assert_eq!(kinds(&h)[0], Some(Kind::Contour));
        // A line's few are all it can have.
        open(&mut h, "line");
        assert!(has(&h, "Manual") && has(&h, "Blanket") && !has(&h, "Fill"));
        assert!(!has(&h, "More Stitch Types"));
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        // What's locked can't be selected, nor this changed.
        let icons = h.query_all_by_label("Stitch Type").count();
        let i = at(&h, "three");
        h.state_mut().ed.doc.shapes[i].params.lock = Some(true);
        h.run_steps(4);
        assert_eq!(h.query_all_by_label("Stitch Type").count(), icons - 1);
    }

    fn layer_row(h: &Harness<'_, Studio>, name: &str) -> Rect {
        use egui_kittest::kittest::{NodeT, Queryable};
        h.query_all_by_label(name)
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
            .unwrap()
            .rect()
    }

    /// A Compact row has no eye or lock to hit by mistake: they're in the
    /// menu its ⋮ opens, which is there under the pointer. What's hidden
    /// or locked can't be selected, and its own menu still brings it back,
    /// leaving what is selected alone.
    #[test]
    fn a_compact_rows_menu_hides_and_locks() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = compact_harness(PanelId::Objects, three_squares());
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        let two = layer_row(&h, "two");
        assert!(h.query_by_label("Layer Options").is_none(), "only when pointed at");
        // Where the eye is in the Standard layout: a click selects.
        let at = two.left_center() + Vec2::new(9.0, 0.0);
        h.hover_at(at);
        h.run_steps(2);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        assert!(!h.state().ed.doc.shapes[1].params.hidden());
        assert_eq!(h.state().sel_indices(), [1]);
        for (set, unset, flag) in [("Hide", "Show", Flag::Hide), ("Lock", "Unlock", Flag::Lock)] {
            for (label, on) in [(set, true), (unset, false)] {
                h.state_mut().set_selection(&[0]);
                h.hover_at(two.center());
                h.run_steps(3);
                let more = h.get_by_label("Layer Options").rect();
                assert!(two.contains_rect(more) && two.right() - more.right() < 6.0, "{more:?}");
                h.get_by_label("Layer Options").click();
                h.run_steps(6);
                // (The row's own, whatever else is selected.)
                assert_eq!(h.state().sel_indices(), if on { [1] } else { [0] }, "{label}");
                let more = h
                    .query_all_by_label("Duplicate")
                    .any(|n| n.accesskit_node().role() == egui::accesskit::Role::MenuItem);
                assert_eq!(more, on, "{label}");
                h.get_by_label(label).click();
                h.run_steps(6);
                assert_eq!(h.state().flagged(&[1], flag), on, "{label}");
                assert!(!h.state().flagged(&[0], flag) && !h.state().flagged(&[2], flag));
                assert!(h.query_by_label(label).is_none(), "the menu's closed");
            }
        }
    }

    /// Press, let go, at `at`.
    fn press_at(h: &mut Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        h.run_steps(2);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        // (Not so soon that the next is a double-click.)
        h.run_steps(40);
    }

    /// A click on the eye or padlock over a Compact row's picture shows or
    /// unlocks what's in the row.
    #[test]
    fn a_compact_rows_marks_come_off_with_a_click() {
        use egui_kittest::kittest::Queryable;
        let cols = RowCols::of(true);
        let picture = |row: Rect| Pos2::new(row.left() + cols.picture, row.center().y);
        let mut h = compact_harness(PanelId::Objects, three_squares());
        let at = picture(layer_row(&h, "two"));
        // With no mark there, it's the row: a click selects.
        press_at(&mut h, at);
        assert_eq!(h.state().sel_indices(), [1]);
        h.state_mut().set_flag(&[1], Flag::Lock, true);
        h.state_mut().set_flag(&[1], Flag::Hide, true);
        h.run_steps(3);
        let flags = |h: &Harness<'_, Studio>| {
            let p = &h.state().ed.doc.shapes[1].params;
            (p.hidden(), p.locked())
        };
        // Beside it, a click does nothing, as before; a right-click on it
        // still opens the menu.
        let row = layer_row(&h, "two");
        press_at(&mut h, Pos2::new(row.left() + cols.name + 60.0, row.center().y));
        assert_eq!(flags(&h), (true, true));
        h.hover_at(at);
        h.run_steps(2);
        h.get_all_by_label("two")
            .find(|n| n.rect() == row)
            .unwrap()
            .click_secondary();
        h.run_steps(6);
        h.get_by_label("Unlock");
        h.key_press(egui::Key::Escape);
        h.run_steps(6);
        // Hidden and locked: the eye's shown first, then the padlock.
        press_at(&mut h, at);
        assert_eq!(flags(&h), (false, true));
        press_at(&mut h, at);
        assert_eq!(flags(&h), (false, false));
        assert!(!h.state().ed.doc.shapes[0].params.locked());

        // A group's, for all of it.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="solo" x="40" y="5" width="10" height="10" fill="#00a000"/>
            <g id="pair"><rect id="a" x="0" y="5" width="10" height="10" fill="#c00000"/>
            <rect id="b" x="15" y="5" width="10" height="10" fill="#c00000"/></g></svg>"##;
        let doc = || zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        for flag in [Flag::Hide, Flag::Lock] {
            let mut h = compact_harness(PanelId::Objects, doc());
            let pair = h.state().group_members("pair");
            assert_eq!(pair.len(), 2);
            h.state_mut().set_flag(&pair, flag, true);
            h.run_steps(3);
            let at = picture(layer_row(&h, "pair"));
            press_at(&mut h, at);
            assert!(pair.iter().all(|&i| !h.state().flagged(&[i], flag)));
        }

        // A color block's is over its thread, which a click otherwise
        // changes.
        let mut h = compact_harness(PanelId::Sequence, doc());
        h.state_mut().set_flag(&[0], Flag::Lock, true);
        h.run_steps(3);
        let locked = |h: &Harness<'_, Studio>| h.state().flagged(&[0], Flag::Lock);
        assert!(locked(&h));
        let solo = layer_row(&h, "solo");
        // (Its bar is the row above it.)
        let bar = picture(solo.translate(Vec2::new(0.0, -solo.height())));
        press_at(&mut h, bar);
        assert!(!locked(&h));
        assert!(h.state().picker.is_none(), "not the thread picker");
        press_at(&mut h, bar);
        assert!(h.state().picker.is_some(), "unmarked, it is");
    }

    /// A design with a reference image, locked as one that's added is.
    fn with_a_reference() -> (zigzag::document::Document, String) {
        let mut doc = three_squares();
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let source = std::sync::Arc::from(format!("data:image/png;base64,{png}"));
        let id = doc.add_reference(source, 400.0, 400.0).unwrap();
        doc.image_flag(&[id.clone()], true, true).unwrap();
        (doc, id)
    }

    /// Drag the opacity slider that's showing to its right end: what the
    /// image is drawn at part way, and the undo steps it took.
    fn drag_opacity(h: &mut Harness<'_, Studio>) -> (u32, usize) {
        use egui_kittest::kittest::Queryable;
        let steps = h.state().ed.undo.len();
        let bar = h
            .get_by_role_and_label(egui::accesskit::Role::Slider, "Opacity")
            .rect();
        let at = |t: f32| Pos2::new(bar.left() + bar.width() * t, bar.center().y);
        h.hover_at(at(0.4));
        h.run_steps(2);
        h.drag_at(at(0.4));
        h.run_steps(2);
        h.hover_at(at(0.7));
        h.run_steps(2);
        let image = h.state().image_placements()[0].clone();
        assert_eq!(image.shown, None, "the document's as it was");
        assert_eq!(h.state().ed.undo.len(), steps);
        let part_way = h.state().image_percent(&image);
        h.hover_at(Pos2::new(bar.right() + 30.0, bar.center().y));
        h.run_steps(2);
        h.drop_at(Pos2::new(bar.right() + 30.0, bar.center().y));
        h.run_steps(10);
        (part_way, h.state().ed.undo.len() - steps)
    }

    /// A reference image's row has a layer's menu in a Compact row, and its
    /// opacity there though it's locked; the marks over it come off too.
    #[test]
    fn a_compact_reference_rows_menu_is_as_a_layers() {
        use egui_kittest::kittest::Queryable;
        let (doc, id) = with_a_reference();
        let mut h = compact_harness(PanelId::Objects, doc);
        let image = |h: &Harness<'_, Studio>| h.state().image_placements()[0].clone();
        let row = layer_row(&h, "Image");
        assert!(h.query_by_label("Layer Options").is_none(), "only when pointed at");
        let open = |h: &mut Harness<'_, Studio>| {
            h.hover_at(row.center());
            h.run_steps(3);
            let more = h.get_by_label("Layer Options").rect();
            assert!(row.contains_rect(more), "{more:?}");
            h.get_by_label("Layer Options").click();
            h.run_steps(6);
        };
        open(&mut h);
        h.get_by_label("Hide");
        assert!(h.query_by_label("Flip Horizontal").is_none(), "locked");
        let (part_way, steps) = drag_opacity(&mut h);
        assert!((50..100).contains(&part_way), "{part_way}");
        assert_eq!(steps, 1);
        assert_eq!(image(&h).strength(), 1.0);
        assert!(image(&h).locked);
        // A click on the slider sets it too, and the menu's still open.
        let bar = h
            .get_by_role_and_label(egui::accesskit::Role::Slider, "Opacity")
            .rect();
        press_at(&mut h, bar.center());
        assert!((0.4..0.6).contains(&image(&h).strength()), "{}", image(&h).strength());
        h.get_by_label("Unlock").click();
        h.run_steps(6);
        assert!(!image(&h).locked);
        assert!(h.query_by_label("Hide").is_none(), "the menu's closed");
        // Unlocked, it's selected with its menu, and can be deleted there.
        open(&mut h);
        assert_eq!(h.state().selected_images(), [id]);
        h.get_by_label("Flip Horizontal");
        h.get_by_label("Hide").click();
        h.run_steps(6);
        assert!(image(&h).hidden);
        assert!(h.state().selected_images().is_empty());
        // Its marks, as a layer's.
        let cols = RowCols::of(true);
        let mark = Pos2::new(row.left() + cols.picture, row.center().y);
        press_at(&mut h, mark);
        assert!(!image(&h).hidden);
        let ids = [image(&h).id];
        h.state_mut().flag_images(&ids, true, true);
        h.run_steps(3);
        press_at(&mut h, mark);
        assert!(!image(&h).locked);
        h.run_steps(3);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        assert!(image(&h).locked, "a step like any other");
    }

    /// Where a layer's stitches are counted, a reference image's row has
    /// its opacity, to click, though the image is locked; a right-click has
    /// its menu.
    #[test]
    fn a_reference_rows_opacity_is_set_from_the_row() {
        use egui_kittest::kittest::Queryable;
        let (doc, _) = with_a_reference();
        let mut h = compact_harness(PanelId::Objects, doc);
        h.state_mut().prefs.compact = false;
        h.run_steps(20);
        let row = layer_row(&h, "Image");
        let chip = h.get_by_label("Image opacity").rect();
        assert!(row.contains_rect(chip) && row.right() - chip.right() < 6.0, "{chip:?}");
        h.get_by_label("Image opacity").click();
        h.run_steps(6);
        let (_, steps) = drag_opacity(&mut h);
        assert_eq!(steps, 1);
        let image = h.state().image_placements()[0].clone();
        assert!(image.strength() == 1.0 && image.locked);
        h.key_press(egui::Key::Escape);
        h.run_steps(6);
        h.state_mut().apply_history(crate::app::History::Undo);
        h.run_steps(3);
        assert_eq!(h.state().image_percent(&h.state().image_placements()[0]), 35);
        h.get_all_by_label("Image")
            .find(|n| n.rect() == row)
            .unwrap()
            .click_secondary();
        h.run_steps(6);
        h.get_by_label("Unlock").click();
        h.run_steps(6);
        assert!(!h.state().image_placements()[0].locked);
        // Hidden: it says so there, as before.
        let ids = [h.state().image_placements()[0].id.clone()];
        h.state_mut().flag_images(&ids, false, true);
        h.run_steps(3);
        assert!(h.query_by_label("Image opacity").is_none());
    }

    /// A row's menu opens as tall as what's in it, the first time too: it
    /// opened three rows high, the rest to be scrolled to.
    #[test]
    fn a_rows_menu_opens_at_its_full_height() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = compact_harness(PanelId::Objects, three_squares());
        let two = layer_row(&h, "two");
        h.hover_at(two.center());
        h.run_steps(3);
        h.get_by_label("Layer Options").click();
        // Each frame from the one it's first there in.
        let mut seen = 0;
        for _ in 0..6 {
            h.run_steps(1);
            let items: Vec<egui::Rect> = h
                .query_all(egui_kittest::kittest::By::new())
                .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::MenuItem)
                .map(|n| n.rect())
                .collect();
            let (Some(first), Some(last)) = (
                items.iter().copied().min_by(|a, b| a.top().total_cmp(&b.top())),
                items.iter().copied().max_by(|a, b| a.top().total_cmp(&b.top())),
            ) else {
                continue;
            };
            assert!(items.len() > 5, "{}", items.len());
            let layer = |at: egui::Pos2| h.ctx.layer_id_at(at);
            assert_eq!(
                layer(last.center()),
                layer(first.center()),
                "the last item is in the menu, on screen: {last:?}"
            );
            seen += 1;
        }
        assert!(seen >= 3, "{seen}");
    }

    /// With several selected, the menu of one of them is for them all.
    #[test]
    fn a_compact_rows_menu_is_for_the_selection_its_in() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Objects, three_squares());
        h.state_mut().set_selection(&[0, 1]);
        let two = layer_row(&h, "two");
        h.hover_at(two.center());
        h.run_steps(3);
        h.get_by_label("Layer Options").click();
        h.run_steps(6);
        h.get_by_label("Hide").click();
        h.run_steps(6);
        let hid: Vec<bool> = h.state().ed.doc.shapes.iter().map(|s| s.params.hidden()).collect();
        assert_eq!(hid, [true, true, false]);
    }

    /// What the thread does after each, set from the mark or the menu of one
    /// of several selected: for them all, in one step, and taken off them
    /// all again. A row that isn't selected is on its own (issue 178).
    #[test]
    fn a_rows_mark_and_menu_set_the_thread_for_the_selection_its_in() {
        use egui_kittest::kittest::Queryable;
        type Said = (Option<bool>, Option<Join>, Option<bool>);
        let said = |h: &Harness<'_, Studio>| -> Vec<Said> {
            h.state().ed.doc.shapes.iter().map(|s| (s.params.trim, s.params.join, s.params.stop)).collect()
        };
        let point_at = |h: &mut Harness<'_, Studio>, row: &str| {
            let at = layer_row(h, row).center();
            h.hover_at(at);
            h.run_steps(3);
        };
        let away = |h: &mut Harness<'_, Studio>| {
            h.hover_at(Pos2::new(300.0, 500.0));
            h.run_steps(5);
        };
        let none: Said = (None, None, None);
        for panel in [PanelId::Objects, PanelId::Sequence] {
            // (A mark that's shown at rest has a row to itself: with nothing
            // set, the only one there is the pointed at row's.)
            let mark = |h: &mut Harness<'_, Studio>, row: &str, choose: &str| {
                point_at(h, row);
                let r = layer_row(h, row);
                h.query_all_by_label("After this object").find(|n| r.contains(n.rect().center())).expect("its mark").click();
                h.run_steps(5);
                let many = h.query_by_label("2 objects").is_some();
                h.get_by_label(choose).click();
                h.run_steps(5);
                many
            };
            let mut h = compact_harness(panel, three_red_squares());
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(3);
            let steps = h.state().ed.undo.len();
            assert!(mark(&mut h, "one", "Trim After"), "it says for how many");
            let cut: Said = (Some(true), None, None);
            assert_eq!(said(&h), [cut, cut, none], "{panel:?}");
            assert_eq!(h.state().ed.undo.len(), steps + 1, "one step");
            assert_eq!(h.state().sel_indices().len(), 2, "still selected");

            // From the other's: a jump in the cut's place, for both.
            assert!(mark(&mut h, "two", "Jump to Next"));
            let jump: Said = (None, Some(Join::Jump), None);
            assert_eq!(said(&h), [jump, jump, none]);

            // One that isn't selected: only its own.
            h.state_mut().set_selection(&[1, 2]);
            h.run_steps(3);
            assert!(!mark(&mut h, "one", "Jump to Next"));
            assert_eq!(said(&h), [none, jump, none]);

            // They differ: chosen, both have it; again, neither.
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(3);
            for want in [jump, none] {
                point_at(&mut h, "two");
                h.get_by_label("Layer Options").click();
                h.run_steps(6);
                assert!(h.query_by_label("After each object").is_some());
                h.get_by_label("Jump to Next").click();
                h.run_steps(6);
                assert_eq!(said(&h), [want, want, none]);
            }
            away(&mut h);

            // With one selected its menu's its own.
            h.state_mut().set_selection(&[1]);
            point_at(&mut h, "two");
            h.get_by_label("Layer Options").click();
            h.run_steps(6);
            assert!(h.query_by_label("After each object").is_none() && h.query_by_label("Trim After").is_some());
        }
    }

    /// While it's set for several, the canvas shows each place it's for:
    /// the same as each on its own.
    #[test]
    fn the_places_after_several_are_those_after_each() {
        let mut doc = three_red_squares();
        doc.shapes[0].params.trim = Some(true);
        doc.shapes[1].params.join = Some(Join::Run);
        let mut h = compact_harness(PanelId::Sequence, doc);
        h.state_mut().plan_now();
        let s = h.state();
        let each: Vec<Link> = (0..3).filter_map(|i| s.link_at(i, true)).collect();
        assert!(each.len() == 2 && matches!(each[..], [Link::Cut(_), Link::Way(_)]), "{each:?}");
        assert_eq!(s.links_after(&[0, 1, 2]), each);
        assert_eq!(s.links_after(&[1]), each[1..]);
    }

    /// A cut that's the next object's Trim Before is lit after this one, and
    /// taken off there: for several selected as for one.
    #[test]
    fn taking_the_cuts_off_several_takes_off_the_nexts_trim_before() {
        use egui_kittest::kittest::Queryable;
        let mut doc = three_red_squares();
        doc.shapes[0].params.trim = Some(true);
        doc.shapes[2].params.trim_before = Some(true);
        let mut h = compact_harness(PanelId::Objects, doc);
        h.state_mut().set_selection(&[0, 1]);
        h.state_mut().plan_now();
        let two = layer_row(&h, "two").center();
        h.hover_at(two);
        h.run_steps(5);
        h.get_by_label("Layer Options").click();
        h.run_steps(6);
        h.get_by_label("Trim After").click();
        h.run_steps(6);
        let set: Vec<_> = h.state().ed.doc.shapes.iter().map(|s| (s.params.trim, s.params.trim_before)).collect();
        assert_eq!(set, [(None, None); 3]);
    }

    /// Four lines apart, the first three running stitch and the last a
    /// satin, with the Stitch panel open on its own.
    fn lines_apart() -> Harness<'static, Studio> {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
            <path id="one_run" d="M10 50 L10 10 L20 30" fill="none" stroke="#202020" stroke-width="0.4"/>
            <path id="two_run" d="M30 50 L30 10 L40 30" fill="none" stroke="#202020" stroke-width="0.4"/>
            <path id="three_run" d="M50 50 L50 10 L60 30" fill="none" stroke="#202020" stroke-width="0.4"/>
            <path id="four_satin" d="M75 50 L75 10" fill="none" stroke="#202020" stroke-width="3"/>
        </svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().prefs.compact = false;
        h.state_mut().plan_now();
        h.run_steps(5);
        h
    }

    /// Several selected: what the thread does before and after each is set
    /// for them all at once, in one undo step, and where each starts and
    /// ends stays its own (issue 178).
    #[test]
    fn several_objects_are_cut_joined_and_stopped_together() {
        use egui_kittest::kittest::Queryable;
        use zigzag::params::Join;
        let mut h = lines_apart();
        for i in 0..2 {
            let pr = &mut h.state_mut().ed.doc.shapes[i].params;
            (pr.start, pr.end) = (Some(0.9999), Some(0.0));
        }
        h.state_mut().set_selection(&[0, 1, 2]);
        h.state_mut().plan_now();
        h.run_steps(5);
        type Said = (Option<bool>, Option<Join>, Option<bool>, Option<bool>);
        let said = |h: &Harness<'_, Studio>| -> Vec<Said> {
            let mut all: Vec<_> = h.state().ed.doc.shapes.iter()
                .map(|s| (s.uid, (s.params.trim, s.params.join, s.params.trim_before, s.params.stop)))
                .collect();
            all.sort_by_key(|s| s.0);
            all.into_iter().map(|s| s.1).collect()
        };
        let none: Said = (None, None, None, None);
        let steps = h.state().ed.undo.len();

        choose_in_sewing_menu(&mut h, "End", "Trim After");
        let cut: Said = (Some(true), None, None, None);
        assert_eq!(said(&h), [cut, cut, cut, none]);
        assert_eq!(h.state().ed.undo.len(), steps + 1, "one step");
        assert_eq!(h.state().sel_indices().len(), 3, "still selected");
        assert!(sewing_menu_has(&mut h, "End", "Trim After"));
        h.state_mut().plan_now();
        assert!(h.state().ed.design.trim_count() >= 3);

        // A jump takes the cut's place, for each of them; a stop is apart.
        choose_in_sewing_menu(&mut h, "End", "Jump to Next");
        choose_in_sewing_menu(&mut h, "End", "Stop");
        choose_in_sewing_menu(&mut h, "Start", "Trim Before");
        let all: Said = (None, Some(Join::Jump), Some(true), Some(true));
        assert_eq!(said(&h), [all, all, all, none]);
        choose_in_sewing_menu(&mut h, "Start", "Trim Before");
        choose_in_sewing_menu(&mut h, "End", "Stop");
        choose_in_sewing_menu(&mut h, "End", "Automatic");
        assert_eq!(said(&h), [none; 4]);
        for s in h.state().ed.doc.shapes.iter().filter(|s| s.id.starts_with("one") || s.id.starts_with("two")) {
            assert!(s.params.start.unwrap() > 0.99 && s.params.end == Some(0.0), "{}: {:?}", s.id, s.params.start);
        }

        // Its points are one object's to set.
        press_sewing_menu(&mut h, "End");
        assert!(h.query_by_label("Trim After").is_some());
        assert!(h.query_by_label("Set End Point").is_none() && h.query_by_label("Clear End Point").is_none());
        press_sewing_menu(&mut h, "End");

        // Undone, a step at a time, for all of them.
        let undo = |h: &mut Harness<'_, Studio>| {
            h.state_mut().run_action(crate::commands::Action::Undo);
            h.run_steps(3);
        };
        undo(&mut h);
        let jump: Said = (None, Some(Join::Jump), None, None);
        assert_eq!(said(&h), [jump, jump, jump, none]);
        for _ in 0..3 {
            undo(&mut h);
        }
        assert_eq!(said(&h)[..2], [(None, Some(Join::Jump), None, Some(true)); 2][..]);
        for _ in 0..3 {
            undo(&mut h);
        }
        assert_eq!(said(&h), [none; 4]);
        assert_eq!(h.state().ed.undo.len(), steps);
    }

    /// Where they differ nothing's checked, and what's chosen is for all.
    #[test]
    fn objects_that_differ_are_set_alike() {
        use zigzag::params::Join;
        let mut h = lines_apart();
        h.state_mut().ed.doc.shapes[0].params.trim = Some(true);
        h.state_mut().ed.doc.shapes[0].params.stop = Some(true);
        h.state_mut().ed.doc.shapes[1].params.join = Some(Join::Run);
        // (With a satin among them: what's after an object is the same
        // whatever its stitch type.)
        h.state_mut().set_selection(&[0, 1, 3]);
        h.state_mut().plan_now();
        h.run_steps(5);
        for row in ["Automatic", "Trim After", "Jump to Next", "Run to Next", "Stop"] {
            assert!(!sewing_menu_has(&mut h, "End", row), "{row}");
        }
        choose_in_sewing_menu(&mut h, "End", "Run to Next");
        assert!(sewing_menu_has(&mut h, "End", "Run to Next"));
        choose_in_sewing_menu(&mut h, "End", "Stop");
        assert!(sewing_menu_has(&mut h, "End", "Stop"));
        for s in &h.state().ed.doc.shapes {
            let of = !s.id.starts_with("three");
            let pr = &s.params;
            assert_eq!((pr.trim, pr.join, pr.stop), (None, of.then_some(Join::Run), of.then_some(true)), "{}", s.id);
        }
    }

    /// One that's stitched, selected with one that isn't: its Sewing is
    /// there, but not its points, which are set with it alone selected.
    #[test]
    fn a_stitched_object_among_unstitched_ones_has_no_points_to_set() {
        use egui_kittest::kittest::Queryable;
        let mut h = lines_apart();
        h.state_mut().ed.doc.shapes[1].params.kind = Some(Kind::Skip);
        for (sel, points) in [(vec![0, 1], false), (vec![0], true)] {
            h.state_mut().set_selection(&sel);
            h.state_mut().plan_now();
            h.run_steps(5);
            press_sewing_menu(&mut h, "Start");
            assert!(h.query_by_label("Trim Before").is_some());
            assert_eq!(h.query_by_label("Set Start Point").is_some(), points, "{sel:?}");
            press_sewing_menu(&mut h, "Start");
        }
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        choose_in_sewing_menu(&mut h, "End", "Trim After");
        let cut: Vec<_> = h.state().ed.doc.shapes.iter().map(|s| s.params.trim).collect();
        assert_eq!(cut, [Some(true), None, None, None]);
    }

    /// Reset to Defaults puts back what the panel shows of several, and
    /// not where each starts and ends, which it doesn't.
    #[test]
    fn resetting_several_puts_back_their_sewing() {
        use egui_kittest::kittest::Queryable;
        let mut h = lines_apart();
        for i in 0..3 {
            let pr = &mut h.state_mut().ed.doc.shapes[i].params;
            (pr.trim, pr.stop, pr.trim_before, pr.start) = (Some(true), Some(true), Some(true), Some(0.25));
        }
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        h.get_by_label("Reset to Defaults").click();
        h.run_steps(5);
        let set: Vec<_> = h.state().ed.doc.shapes.iter()
            .map(|s| (s.params.trim, s.params.stop, s.params.trim_before, s.params.start))
            .collect();
        let back = (None, None, None, Some(0.25));
        assert_eq!(set[..3], [back, back, (Some(true), Some(true), Some(true), Some(0.25))]);
    }

    #[test]
    fn layers_and_sequence_show_the_move_and_stop_as_one_button() {
        use egui_kittest::kittest::Queryable;
        for panel in [PanelId::Objects, PanelId::Sequence] {
            let mut doc = three_red_squares();
            let pr = &mut doc.shapes[1].params;
            pr.start = Some(0.1);
            pr.end = Some(0.6);
            let mut h = compact_harness(panel, doc);
            // Point placement alone adds nothing to a resting row.
            assert!(h.query_by_label("After this object").is_none());
            let row = layer_row(&h, "two");
            h.hover_at(row.center());
            h.run_steps(3);
            let single = h.get_by_label("After this object").rect();
            let more = h.get_by_label("Layer Options").rect();
            for action in ["Trim After", "Stop"] {
                // Closing the bar can leave the pointer on a different row.
                h.hover_at(layer_row(&h, "two").center());
                h.run_steps(3);
                h.get_by_label("After this object").click();
                h.run_steps(4);
                h.get_by_label(action).click();
                h.run_steps(5);
            }
            h.hover_at(Pos2::new(300.0, 500.0));
            h.run_steps(4);
            let both = h.get_by_label("After this object").rect();
            assert!(both.width() > single.width());
            assert_eq!(both.right(), single.right());
            assert!(both.right() <= more.left());
            assert_eq!(layer_row(&h, "two").height(), row.height());
            h.hover_at(both.center());
            h.run_steps(45);
            assert!(h.query_by_label("Trim After · Stop").is_some());
            // Both ends open the same pop-up, with independent toggles.
            for x in [both.left() + 6.0, both.right() - 6.0] {
                let at = Pos2::new(x, both.center().y);
                h.hover_at(at);
                h.run_steps(2);
                h.drag_at(at);
                h.run_steps(1);
                h.drop_at(at);
                h.run_steps(5);
                assert!(h.query_by_label("Trim After").is_some());
                assert!(h.query_by_label("Stop").is_some());
                if x < both.center().x {
                    h.key_press(egui::Key::Escape);
                } else {
                    h.get_by_label("Stop").click();
                }
                h.run_steps(4);
            }
            h.hover_at(Pos2::new(300.0, 500.0));
            h.run_steps(3);
            assert_eq!(h.get_by_label("After this object").rect(), single);
            let pr = &h.state().ed.doc.shapes[1].params;
            assert_eq!((pr.trim, pr.stop), (Some(true), None));
        }
    }

    #[test]
    fn stop_does_not_hide_a_jump_or_run() {
        use egui_kittest::kittest::Queryable;
        for (join, tip) in [(Join::Jump, "Jump to Next · Stop"), (Join::Run, "Run to Next · Stop")] {
            let mut doc = three_red_squares();
            doc.shapes[1].params.join = Some(join);
            doc.shapes[1].params.stop = Some(true);
            let mut h = compact_harness(PanelId::Sequence, doc);
            h.get_by_label("After this object").hover();
            h.run_steps(45);
            assert!(h.query_by_label(tip).is_some(), "{tip}");
        }
    }

    /// Under the pointer a Compact row shows what the thread does after
    /// its object, beside the ⋮, to click and set. Set, it's there at rest
    /// too, in the same place.
    #[test]
    fn a_compact_row_shows_its_trim_under_the_pointer() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Objects, three_red_squares());
        let two = layer_row(&h, "two");
        assert!(h.query_by_label("After this object").is_none());
        h.hover_at(two.center());
        h.run_steps(3);
        let mark = h.get_by_label("After this object").rect();
        let more = h.get_by_label("Layer Options").rect();
        assert!(two.contains_rect(mark) && mark.right() <= more.left() + 1.0, "{mark:?} {more:?}");
        // It's there on the way to it, and while it's being set.
        h.hover_at(mark.center());
        h.run_steps(3);
        assert_eq!(h.get_by_label("After this object").rect(), mark);
        h.get_by_label("After this object").click();
        h.run_steps(5);
        let trim = h.get_by_label("Trim After").rect();
        h.hover_at(trim.center());
        h.run_steps(5);
        assert_eq!(h.get_by_label("After this object").rect(), mark, "off the row");
        h.get_by_label("Trim After").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[1].params.trim, Some(true));
        h.hover_at(Pos2::new(300.0, 500.0));
        h.run_steps(5);
        assert!(h.query_by_label("Layer Options").is_none());
        assert_eq!(h.get_by_label("After this object").rect(), mark, "at rest");
    }

    /// What the thread does after an object is in a Compact row's menu
    /// too, where a finger finds it: there's no place for it at rest until
    /// it's set.
    #[test]
    fn a_compact_rows_menu_sets_the_trim() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Objects, three_red_squares());
        assert!(h.query_by_label("After this object").is_none());
        let two = layer_row(&h, "two");
        h.hover_at(two.center());
        h.run_steps(3);
        h.get_by_label("Layer Options").click();
        h.run_steps(6);
        // Each is a row of the menu, by name.
        use egui_kittest::kittest::NodeT;
        let rows = ["Trim After", "Jump to Next", "Run to Next", "Stop"].map(|name| {
            let n = h
                .query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::MenuItem)
                .unwrap_or_else(|| panic!("no {name}"));
            (n.rect(), n.accesskit_node().is_disabled())
        });
        assert!(rows.windows(2).all(|w| w[0].0.bottom() <= w[1].0.top() + 0.5), "{rows:?}");
        assert_eq!(rows.map(|r| r.1), [false; 4], "there's more of its thread to come");
        h.get_by_label("Trim After").click();
        h.run_steps(6);
        let trims: Vec<_> = h.state().ed.doc.shapes.iter().map(|s| s.params.trim).collect();
        assert_eq!(trims, [None, Some(true), None]);
        // Chosen again, it's taken off.
        h.hover_at(two.center());
        h.run_steps(3);
        h.get_by_label("Layer Options").click();
        h.run_steps(6);
        h.get_by_label("Trim After").click();
        h.run_steps(6);
        assert_eq!(h.state().ed.doc.shapes[1].params.trim, None);
    }

    #[test]
    fn stitch_tools_outline_color_creates_one_edge_and_leaves_the_fill_alone() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40"><rect id="badge_contour" x="5" y="5" width="25" height="25" fill="#00d66c"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "badge", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(4);
        h.get_by_label("Outline thread: None").click();
        h.run_steps(5);
        let (c, name, number) = crate::threads::chart(h.state().brand)[10];
        h.get_by_label(&crate::threads::label(name, number)).click();
        h.run_steps(6);
        assert_eq!(h.state().picker_targets(), [1]);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Contour));
        assert_eq!(h.state().ed.doc.shapes[0].color, [0, 214, 108]);
        assert_eq!(h.state().ed.doc.shapes[1].color, c);
        assert_eq!(h.state().ed.undo.len(), 1);
        h.get_by_label("None").click();
        h.run_steps(5);
        assert!(!h.state().outline_on(0));
        h.get_by_label("Restore").click();
        h.run_steps(5);
        assert!(h.state().outline_on(0));
        assert_eq!(h.state().ed.doc.shapes.len(), 2);
    }

    #[test]
    fn stitch_tools_detach_and_turn_a_fill_back_on_without_losing_its_style() {
        use egui_kittest::kittest::Queryable;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40"><rect id="badge_contour_stroke.satin" x="5" y="5" width="25" height="25" fill="#00d66c" stroke="#008080" stroke-width="2"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "badge", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(4);
        assert!(h.query_by_label("Turn Fill Off").is_none());
        assert!(h.query_by_label("Detach Outline").is_none());
        h.get_by_label("Thread Color").click();
        h.run_steps(6);
        h.get_by_label("None").click();
        h.run_steps(5);
        let saved = h.state().ed.doc.to_svg().unwrap();
        let doc = zigzag::document::Document::from_svg(&saved, "badge", None).unwrap();
        assert_eq!(doc.shapes.len(), 2);
        assert_eq!(doc.shapes[0].params.kind, Some(Kind::Skip));
        assert_eq!(doc.shapes[1].params.kind, Some(Kind::Satin));
        h.state_mut().close_picker();
        h.state_mut().set_document(doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(5);
        h.get_by_label("Thread Color").click();
        h.run_steps(6);
        h.get_by_label("Restore").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Contour));
        let name = h.state().thread_title(h.state().ed.doc.shapes[1].color);
        h.get_by_label(&format!("Outline thread: {name}")).click();
        h.run_steps(5);
        assert_eq!(h.state().picker_targets(), [1]);
        h.get_by_label("None").click();
        h.run_steps(5);
        assert!(!h.state().outline_on(0));
        assert_eq!(h.state().ed.doc.shapes[1].params.kind, Some(Kind::Satin));
        let (c, name, number) = crate::threads::chart(h.state().brand)[10];
        let uid = h.state().ed.doc.shapes[1].uid;
        let old = h.state().ed.doc.shapes[1].color;
        let undo = h.state().ed.undo.len();
        h.get_by_label(&crate::threads::label(name, number)).click();
        h.run_steps(5);
        assert!(h.state().outline_on(0));
        assert_eq!(h.state().ed.doc.shapes[1].uid, uid);
        assert_eq!(h.state().ed.doc.shapes[1].color, c);
        assert_eq!(h.state().ed.doc.shapes[0].color, [0, 214, 108]);
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        h.state_mut().close_picker();
        h.state_mut().run_action(crate::commands::Action::Undo);
        h.run_steps(4);
        assert!(!h.state().outline_on(0));
        assert_eq!(h.state().ed.doc.shapes[1].color, old);
        h.state_mut().run_action(crate::commands::Action::Redo);
        h.run_steps(4);
        assert!(h.state().outline_on(0));
        assert_eq!(h.state().ed.doc.shapes[1].color, c);
        h.state_mut().run_action(crate::commands::Action::DetachOutline);
        h.run_steps(5);
        let i = h.state().sel_index().unwrap();
        assert!(!h.state().ed.doc.shapes[i].outline);
        assert_eq!(h.state().ed.doc.shapes[i].params.kind, Some(Kind::Satin));
    }

    #[test]
    fn stitch_tools_make_a_ripple_from_two_lines_and_reverse_it() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40"><path stroke="#00d66c" d="M5 5 H60" fill="none"/><path stroke="#00d66c" d="M5 27 H60" fill="none"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "rails", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(4);
        assert!(h.query_by_label("Ripple").is_none());
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        assert!(h.query_by_label("Ripple Between Lines").is_none());
        let tile = h.get_by_label("Ripple").rect();
        h.get_by_label("Ripple").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes.len(), 1);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Ripple));
        assert!(h.query_by_label("Ripple Between Lines").is_none());
        assert_eq!(h.get_by_label("Ripple").rect().left(), tile.left());
        assert_eq!(h.get_by_label("Forward").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
        h.get_by_label("Reverse").click();
        h.run_steps(5);
        assert_eq!(h.state().ed.doc.shapes[0].params.ripple_reverse, Some(true));
        h.get_by_label("Ripple").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Skip));
        h.get_by_label("Ripple").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes[0].params.kind, Some(Kind::Ripple));
        assert_eq!(h.state().ed.doc.shapes[0].params.ripple_reverse, Some(true));
        for _ in 0..4 {
            h.state_mut().run_action(crate::commands::Action::Undo);
            h.run_steps(4);
        }
        assert_eq!(h.state().ed.doc.shapes.len(), 2, "both original lines return");
    }

    #[test]
    fn a_contours_rows_are_what_the_panel_says() {
        use crate::commands::Action;
        use egui_kittest::kittest::{NodeT, Queryable};
        use zigzag::stitch::contour::{Follow, RingJoin, Rows};
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="70mm" height="40mm" viewBox="0 0 70 40"><rect id="a_ripple_s=3" x="5" y="5" width="25" height="25" fill="#00d66c"/><rect id="b_contour_spiral" x="35" y="5" width="25" height="25" fill="#00d66c"/><path id="c" d="M5 35H50" stroke="#000" fill="none"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "rows", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.state_mut().set_document(doc);
        h.state_mut().select_index(Some(0));
        h.run_steps(4);
        let of = |h: &Harness<'_, Studio>, i: usize| h.state().ed.doc.shapes[i].params.clone();
        let lit = |h: &Harness<'_, Studio>, l: &str| {
            h.query_all_by_label(l).any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
                || n.accesskit_node().is_selected() == Some(true))
        };
        let pick = |h: &mut Harness<'_, Studio>, l: &str| {
            h.get_by_label(l).click();
            h.run_steps(3);
        };
        // An older design's ripple is a contour, its rows as they were.
        assert!(h.query_by_label("Ripple").is_none() && h.query_by_label("Solid").is_none());
        assert_eq!((of(&h, 0).kind, of(&h, 0).spacing), (Some(Kind::Contour), Some(3.0)));
        assert!(["Contour", "Rings", "Even", "Sewn"].iter().all(|l| lit(&h, l)));
        // The few rows most need are there; the rest are advanced ones: put
        // away, they're there once they're set (an older design's corners
        // are).
        assert!(["Corners", "Join at"].iter().all(|l| h.query_by_label(l).is_some()));
        h.state_mut().prefs.advanced = false;
        h.run_steps(3);
        assert!(["Follow", "Style", "Rows", "Join", "Spacing"].iter().all(|l| h.query_all_by_label(l).next().is_some()));
        assert!(h.query_by_label("Corners").is_some() && h.query_by_label("Join at").is_none());
        h.state_mut().ed.doc.shapes[0].params.bends = None;
        h.run_steps(3);
        assert!(h.query_by_label("Corners").is_none());
        h.state_mut().prefs.advanced = true;
        h.run_steps(3);
        // Contour again from its key changes nothing.
        let undo = h.state().ed.undo.len();
        h.state_mut().run_action(Action::Kind(Kind::Contour));
        assert_eq!(h.state().ed.undo.len(), undo);
        // Rings are joined, spirals begin somewhere, and only what follows
        // the shape has rows of one sort or the other.
        pick(&mut h, "Cut");
        assert_eq!(of(&h, 0).rings, Some(RingJoin::Cut));
        pick(&mut h, "Flexible");
        assert_eq!(of(&h, 0).rows, Some(Rows::Flexible));
        pick(&mut h, "Spiral");
        assert_eq!((of(&h, 0).spiral, of(&h, 0).contour_follow()), (Some(true), Follow::Shape));
        assert!(h.query_by_label("Cut").is_none() && lit(&h, "Flexible"));
        assert!(of(&h, 0).contour_from_center());
        pick(&mut h, "Edge");
        assert!(!of(&h, 0).contour_from_center());
        pick(&mut h, "Circle");
        assert_eq!(of(&h, 0).follow, Some(Follow::Circle));
        assert!(h.query_by_label("Flexible").is_none());
        assert_eq!(of(&h, 0).spacing, Some(3.0));
        // An older design's spiral goes round in circles, and as rings
        // still does.
        h.state_mut().select_index(Some(1));
        h.run_steps(4);
        assert!(["Circle", "Spiral", "Center"].iter().all(|l| lit(&h, l)));
        pick(&mut h, "Rings");
        assert_eq!((of(&h, 1).spiral, of(&h, 1).contour_follow()), (None, Follow::Circle));
        // Several: one is chosen for all, and what each goes round is its own.
        pick(&mut h, "Shape");
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(4);
        assert!(!lit(&h, "Shape") && !lit(&h, "Circle") && !lit(&h, "Rings") && !lit(&h, "Spiral"));
        pick(&mut h, "Rings");
        assert_eq!([0, 1].map(|i| of(&h, i).spiral), [None; 2]);
        assert_eq!([0, 1].map(|i| of(&h, i).contour_follow()), [Follow::Circle, Follow::Shape]);
        // Rows this far apart are no spacing for another stitch.
        h.state_mut().select_index(Some(0));
        h.state_mut().run_action(Action::Kind(Kind::Fill));
        assert_eq!((of(&h, 0).kind, of(&h, 0).spacing), (Some(Kind::Fill), None));
        assert!(!zigzag::editor::objects::takes_kind(&h.state().ed.doc.shapes[2], Kind::Ripple));
        // (Three rows of four, with the Stitch panel wide enough for four.)
        assert_eq!(crate::widgets::ALL_KINDS.iter().filter(|&&k| k != Kind::Skip).count(), 12);
    }

    #[test]
    fn couching_choices_override_the_group_after_saving() {
        use zigzag::{document::Document, stitch::couching::Sequence};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <g id="group_couching_border=0_seq=zigzag_ends=start">
                <rect id="a" width="18" height="40" fill="red"/>
                <rect id="b" x="22" width="18" height="40" fill="blue"/>
            </g></svg>"#;
        let read = |xml: &str| Document::from_svg(xml, "group", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, read(svg));
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        for (row, choice) in [("Sequence", "Spiral"), ("End", "Opposite")] {
            if let Some(menu) = h.query_by_role_and_label(egui::accesskit::Role::ComboBox, row) {
                menu.click();
                h.run_steps(3);
            }
            h.get_by_label(choice).click();
            h.run_steps(6);
        }
        let d = read(&h.state().ed.doc.to_svg().unwrap());
        let first = d.shapes[0].params.couching_order();
        let other = d.shapes[1].params.couching_order();
        assert_eq!((first.sequence, first.back), (Sequence::Spiral, false));
        assert_eq!((other.sequence, other.back), (Sequence::Zigzag, true));
        h.get_by_role_and_label(egui::accesskit::Role::Tab, "Outline").click();
        h.run_steps(6);
        let d = read(&h.state().ed.doc.to_svg().unwrap());
        assert!(!d.shapes[0].params.couching_fills());
        assert!(d.shapes[1].params.couching_fills());
    }

    #[test]
    fn couching_shows_the_spacing_and_width_its_sewn_at() {
        use egui_kittest::kittest::NodeT;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40"><path id="a_couching_s=0.4_w=6" fill="none" stroke="#00d66c" d="M5 5H50"/><path id="b_couching_s=1.5_w=4" fill="none" stroke="#00d66c" d="M5 20H50"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "yarn", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        h.state_mut().set_selection(&[0]);
        h.run_steps(6);
        let values: Vec<f64> = h
            .query_all_by_role(egui::accesskit::Role::SpinButton)
            .filter_map(|n| n.accesskit_node().numeric_value())
            .collect();
        assert!(values.contains(&1.5) && values.contains(&4.0), "{values:?}");
        assert!(!values.contains(&0.4) && !values.contains(&6.0), "{values:?}");
        // Only shown so: what's set isn't changed by being looked at.
        let s = h.state();
        assert_eq!((s.ed.doc.shapes[0].params.spacing, s.ed.doc.shapes[0].params.width), (Some(0.4), Some(6.0)));
        assert!(!s.ed.modified);
        let (a, b) = (&s.ed.doc.shapes[0], &s.ed.doc.shapes[1]);
        let f = s.ed.doc.settings.fabric();
        for k in [crate::app::Setting::Spacing, crate::app::Setting::Width] {
            assert!(!k.differs(a, b, &f), "sewn alike");
        }
    }

    #[test]
    fn reset_ink_stitch_runs_stay_reset_when_reopened() {
        use zigzag::document::Document;
        for fill in ["none", "red"] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:i="http://inkstitch.org/namespace" width="60mm" height="20mm" viewBox="0 0 60 20">
                <path id="line1" fill="{fill}" stroke="#00d66c" i:stroke_method="running_stitch" i:running_stitch_length_mm="4" i:repeats="3" d="M5 5 L13 5 L13 13 L21 13 L21 5 L29 5"/>
                </svg>"##
            );
            let read = |xml: &str| Document::from_svg(xml, "run", None).unwrap();
            let mut d = read(&svg);
            let i = d.shapes.len() - 1;
            assert_eq!(d.shapes[i].params.repeats, Some(3));
            assert!(!d.to_svg().unwrap().contains("data-zigzag-run-defaults"));
            crate::app::reset_settings(&mut d.shapes[i]);
            let points = |d: &Document| {
                d.plan()
                    .blocks
                    .into_iter()
                    .flat_map(|b| b.runs.into_iter().map(|r| r.pts))
                    .collect::<Vec<_>>()
            };
            let expected = points(&d);
            let saved = d.to_svg().unwrap();
            assert!(saved.contains(r#"i:repeats="3""#));
            let d = read(&saved);
            assert_eq!(d.shapes[i].params.len, None);
            assert_eq!(d.shapes[i].params.repeats, None);
            assert_eq!(points(&d), expected);
            assert_eq!(
                d.to_svg()
                    .unwrap()
                    .matches("data-zigzag-run-defaults")
                    .count(),
                1
            );
        }
    }

    /// Reset to Defaults starts where the settings above it do, however
    /// wide the panel is, and all of it's in the panel.
    #[test]
    fn reset_is_in_line_with_the_settings() {
        use egui_kittest::kittest::{NodeT, Queryable};
        for (compact, narrower) in
            [(true, 0.0), (false, 0.0), (false, 35.0), (false, 90.0), (false, 150.0)]
        {
            let mut h = compact_harness(PanelId::Stitch, three_squares());
            h.state_mut().prefs.compact = compact;
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            if narrower > 0.0 {
                let edge = Pos2::new(h.state().ws.canvas_rect.max.x + 1.0, 400.0);
                drag(&mut h, edge, edge + Vec2::new(narrower, 0.0));
                h.run_steps(10);
            }
            let dock = h.state().ws.canvas_rect.max.x;
            let spacing = h
                .query_all_by_label("Spacing")
                .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Slider)
                .map(|n| n.rect())
                .find(|r| r.left() > dock)
                .unwrap();
            let reset = h.get_by_label("Reset to Defaults").rect();
            let what = format!("compact {compact}, {} wide", 968.0 - dock);
            assert!((reset.left() - spacing.left()).abs() < 1.5, "{what}: {reset:?} {spacing:?}");
            assert!(reset.right() <= 956.0 && reset.top() > spacing.bottom(), "{what}: {reset:?}");
            assert!(reset.width() > 35.0, "{what}: {reset:?}");
        }
    }

    /// The dot by a changed setting says what it means when it's pointed
    /// at, as its label does: in a row of a narrow panel or a wide one,
    /// and in a group.
    /// A connection taken off is as it was before it: cut, where ZigZag
    /// cuts. Its way, changed on the canvas, is kept with the object it
    /// goes to, and stayed there, so the thread was still sewn across,
    /// with nothing set to take off.
    #[test]
    fn a_connection_taken_off_takes_its_route_with_it() {
        use crate::app::History;
        use egui_kittest::kittest::{NodeT, Queryable};
        const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="30mm" viewBox="0 0 80 30">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="60" y="0" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        let new = || {
            let mut h = Harness::builder()
                .with_size(Vec2::new(1400.0, 1300.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
            h.state_mut()
                .set_document(zigzag::document::Document::from_svg(SVG, "t", None).unwrap());
            h.state_mut().dock.reveal(PanelId::Sequence);
            h.run_steps(4);
            let order = h.state().sequence_order();
            (h, order[0], order[1])
        };
        let settle = |h: &mut Harness<'static, Studio>| {
            h.run_steps(4);
            h.state_mut().plan_now();
            h.run_steps(3);
        };
        // The route as a drag on the canvas leaves it.
        let route = |h: &mut Harness<'static, Studio>, to: usize| {
            let uid = h.state().ed.doc.shapes[to].uid;
            h.state_mut().set_route(uid, vec![zigzag::params::LinePoint::corner(0.0, 8.0)]);
            settle(h);
            assert_eq!((h.state().ed.design.routes.len(), h.state().ed.design.trim_count()), (1, 0));
        };
        let open = |h: &mut Harness<'static, Studio>| {
            h.query_all_by_label("After this object").next().unwrap().click();
            h.run_steps(4);
        };
        let lit = |h: &Harness<'static, Studio>, what: &str| {
            use egui::accesskit::{Role, Toggled};
            h.query_all_by_label(what)
                .find(|n| n.accesskit_node().role() == Role::Button)
                .map(|n| n.accesskit_node().toggled() == Some(Toggled::True))
                .unwrap()
        };
        let choose = |h: &mut Harness<'static, Studio>, what: &str| {
            h.query_all_by_label(what)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
                .unwrap()
                .click();
            settle(h);
        };
        let said = |h: &Harness<'static, Studio>, i: usize, j: usize| {
            let s = &h.state().ed.doc.shapes;
            (s[i].params.trim, s[i].params.join, s[j].params.via.is_some())
        };
        for joined in [true, false] {
            for what in ["Run to Next", "Trim After", "Jump to Next"] {
                let (mut h, a, b) = new();
                assert_eq!(h.state().ed.design.trim_count(), 1, "ZigZag cuts it");
                if joined {
                    open(&mut h);
                    choose(&mut h, "Run to Next");
                    assert_eq!(h.state().ed.design.trim_count(), 0);
                }
                route(&mut h, b);
                let (before, steps) = (said(&h, a, b), h.state().ed.undo.len());
                // It's set, and says so: Run, and nothing else.
                open(&mut h);
                assert!(lit(&h, "Run to Next") && !lit(&h, "Trim After") && !lit(&h, "Jump to Next"));
                choose(&mut h, what);
                let now = match what {
                    "Run to Next" => (None, None, false),
                    "Trim After" => (Some(true), None, false),
                    _ => (None, Some(Join::Jump), false),
                };
                assert_eq!(said(&h, a, b), now, "{what}, joined {joined}");
                assert!(h.state().ed.design.routes.is_empty(), "{what}");
                let trims = if what == "Jump to Next" { 0 } else { 1 };
                assert_eq!(h.state().ed.design.trim_count(), trims, "{what}, joined {joined}");
                // One step to undo, the route with it.
                assert_eq!(h.state().ed.undo.len(), steps + 1);
                h.state_mut().apply_history(History::Undo);
                settle(&mut h);
                assert_eq!(said(&h, a, b), before, "{what}, undone");
                assert_eq!(h.state().ed.design.routes.len(), 1);
            }
        }
        // A cut taken off again: ZigZag's to decide, with no route.
        let (mut h, a, b) = new();
        route(&mut h, b);
        for _ in 0..2 {
            open(&mut h);
            choose(&mut h, "Trim After");
        }
        assert_eq!((said(&h, a, b), h.state().ed.design.trim_count()), ((None, None, false), 1));
        // The Stitch panel has it as Run too, and Automatic takes it off;
        // so does Reset to Defaults.
        for reset in [false, true] {
            let (mut h, a, b) = new();
            route(&mut h, b);
            h.state_mut().set_selection(&[a]);
            h.run_steps(4);
            let steps = h.state().ed.undo.len();
            assert!(sewing_menu_has(&mut h, "End", "Run to Next"), "the End menu says Run to Next");
            if reset {
                h.get_by_label("Reset to Defaults").scroll_to_me();
                h.run_steps(20);
                h.get_by_label("Reset to Defaults").click();
            } else {
                choose_in_sewing_menu(&mut h, "End", "Automatic");
            }
            settle(&mut h);
            assert_eq!(said(&h, a, b), (None, None, false), "reset {reset}");
            assert_eq!(h.state().ed.design.trim_count(), 1, "reset {reset}");
            assert_eq!(h.state().ed.undo.len(), steps + 1, "reset {reset}");
            h.state_mut().apply_history(History::Undo);
            settle(&mut h);
            assert_eq!(h.state().ed.design.routes.len(), 1, "reset {reset}: undone");
        }
    }

    #[test]
    fn a_changed_settings_dot_says_what_it_is() {
        use egui_kittest::kittest::{NodeT, Queryable};
        const TIP: &str = "An advanced setting, shown because it's been changed. Reset to Defaults puts it back.";
        for (w, group) in [(170.0, false), (170.0, true), (320.0, false), (320.0, true)] {
            let mut h = Harness::builder()
                .with_size(Vec2::new(w, 300.0))
                .build_ui(move |ui| {
                    theme::form_for(ui, "t", false, |fm| {
                        // (With two, a narrow panel's group has its heading.)
                        for label in ["One", "Two"] {
                            fm.advanced(true);
                            if group {
                                fm.group("Both", |fm| {
                                    for _ in 0..2 {
                                        fm.item(label, |ui| ui.label("value"));
                                    }
                                });
                            } else {
                                fm.row(label, |ui, _| ui.label("value"));
                            }
                        }
                    });
                });
            h.run_steps(4);
            // (The dots, as drawn.)
            let dots: Vec<Pos2> = h
                .output()
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Circle(c) if (c.radius - 2.5).abs() < 0.01 => Some(c.center),
                    _ => None,
                })
                .collect();
            assert_eq!(dots.len(), 2, "{w} {group}");
            for dot in dots {
                for at in [dot, dot + Vec2::new(0.0, 8.0)] {
                    h.hover_at(Pos2::new(w - 2.0, 290.0));
                    h.run_steps(4);
                    let tips = |h: &Harness<'_>| {
                        h.query_all_by_role(egui::accesskit::Role::Label)
                            .filter(|n| n.accesskit_node().value().as_deref() == Some(TIP))
                            .count()
                    };
                    assert_eq!(tips(&h), 0);
                    h.hover_at(at);
                    h.run_steps(8);
                    assert_eq!(tips(&h), 1, "{w} {group}: at {at:?}");
                }
            }
        }
    }

    /// Underlay that's Automatic isn't a changed setting, though a file
    /// or an agent says it's on; off, or its parts picked, it is.
    #[test]
    fn automatic_underlay_isnt_a_changed_setting() {
        use egui_kittest::kittest::{NodeT, Queryable};
        for kind in [Kind::Fill, Kind::Satin, Kind::Applique] {
            let mut h = compact_harness(PanelId::Stitch, three_squares());
            h.state_mut().ed.doc.shapes[0].params.kind = Some(kind);
            h.state_mut().set_selection(&[0]);
            for (underlay, changed) in
                [(None, false), (Some(true), false), (Some(false), true)]
            {
                h.state_mut().ed.doc.shapes[0].params.underlay = underlay;
                h.run_steps(8);
                let there = h
                    .query_all_by_role(egui::accesskit::Role::Label)
                    .any(|n| n.accesskit_node().value().as_deref() == Some("Underlay"));
                assert_eq!(there, changed, "{kind:?} {underlay:?}");
            }
            h.state_mut().ed.doc.shapes[0].params.underlay = None;
            h.state_mut().ed.doc.shapes[0].params.fill_underlay = Some(fill_underlay::WALK);
            h.run_steps(8);
            let there = h.query_by_role_and_label(egui::accesskit::Role::Button, "Underlay").is_some();
            assert_eq!(there, kind == Kind::Fill, "{kind:?}");
        }
    }

    /// A compact Sequence row's menu is its object's: putting the colors in
    /// order is in the panel's.
    #[test]
    fn a_compact_sequence_rows_menu_leaves_the_order_to_the_panels() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Sequence, three_red_squares());
        let order = ["Back 1 Color", "Forward 1 Color", "Sequence by Selection"];
        h.hover_at(layer_row(&h, "two").center());
        h.run_steps(3);
        h.get_by_label("Layer Options").click();
        h.run_steps(6);
        assert!(h.query_by_label("Trim After").is_some(), "its menu's open");
        assert!(order.iter().all(|n| h.query_by_label(n).is_none()));
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        h.get_by_label("Sequence menu").click();
        h.run_steps(6);
        assert!(order.iter().all(|n| h.query_by_label(n).is_some()));
    }

    /// On a touch screen there's no ⋮: a finger held on a row opens its menu.
    #[test]
    fn a_finger_held_on_a_compact_row_opens_its_menu() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Objects, three_squares());
        let at = layer_row(&h, "two").center();
        h.event(egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(0),
            phase: egui::TouchPhase::Start,
            pos: at,
            force: None,
        });
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.run_steps(5);
        assert!(h.query_by_label("Layer Options").is_none());
        assert!(h.query_by_label("Hide").is_none(), "not yet");
        h.run_steps(90);
        assert!(h.query_by_label("Hide").is_some(), "held");
        assert_eq!(h.state().sel_indices(), [1]);
        h.event(egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(0),
            phase: egui::TouchPhase::End,
            pos: at,
            force: None,
        });
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.event(egui::Event::PointerGone);
        h.run_steps(10);
        assert!(h.query_by_label("Hide").is_some(), "it stays open when the finger's lifted");
        h.get_by_label("Hide").click();
        h.run_steps(6);
        assert!(h.state().ed.doc.shapes[1].params.hidden());
    }

    #[test]
    fn document_menus_align_in_both_layouts() {
        use egui::accesskit::Role;
        let mut h = compact_harness(PanelId::Document, three_squares());
        for compact in [false, true] {
            h.state_mut().prefs.compact = compact;
            h.run_steps(10);
            let field = |name| h.get_by_role_and_label(Role::ComboBox, name).rect().x_range();
            assert_eq!(field("Machine"), field("Fabric"), "compact={compact}");
            assert_eq!(field("Hoop"), field("Fabric"), "compact={compact}");
        }
    }

    /// In a narrow panel a setting is one line, its name beside it, its
    /// menu's text short; and a number is text until it's clicked.
    #[test]
    fn a_narrow_panels_settings_are_one_line_each() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = compact_harness(PanelId::Document, three_squares());
        h.state_mut().prefs.set_fold("more-document", true);
        h.run_steps(5);
        for (name, value) in [("Fabric", "Standard"), ("Hoop", "100 × 100 mm")] {
            let label = h
                .query_all_by_role(egui::accesskit::Role::Label)
                .find(|n| n.accesskit_node().value().as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no {name}"))
                .rect();
            let menu = h
                .query_all_by_role(egui::accesskit::Role::ComboBox)
                .find(|n| n.accesskit_node().value().as_deref() == Some(value))
                .unwrap_or_else(|| panic!("no {value}"))
                .rect();
            assert!((label.center().y - menu.center().y).abs() < 3.0, "{name}: {label:?} {menu:?}");
            assert!(label.right() <= menu.left(), "{name}: {label:?} {menu:?}");
        }
        // The checkboxes are together under a heading, set in from it.
        let heading = h
            .query_all_by_role(egui::accesskit::Role::Label)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Sewing"))
            .unwrap()
            .rect();
        let boxes = ["Remove overlaps", "Cap order", "Sew over fill"].map(|n| h.get_by_label(n).rect());
        for b in boxes {
            assert!(b.top() >= heading.bottom() - 1.0, "{heading:?} {b:?}");
            assert_eq!(b.left(), boxes[0].left());
            assert!(b.left() > heading.left() + 4.0, "{heading:?} {b:?}");
        }
        // One on its own, there without More for being changed, is a row
        // like the others, by its own name.
        h.state_mut().prefs.set_fold("more-document", false);
        h.state_mut().ed.doc.settings.over_sewn = true;
        h.run_steps(5);
        let said = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_role(egui::accesskit::Role::Label)
                .find(|n| n.accesskit_node().value().as_deref() == Some(name))
                .map(|n| n.rect())
        };
        let b = h.get_by_label("Sew over fill").rect();
        assert!(said(&h, "Sewing").is_none());
        let travel = said(&h, "Travel").unwrap();
        assert!((travel.center().y - b.center().y).abs() < 3.0, "{travel:?} {b:?}");
        assert!(travel.right() <= b.left(), "{travel:?} {b:?}");
        // With another, they're under the heading again.
        h.state_mut().ed.doc.settings.hat_order = true;
        h.run_steps(5);
        assert!(said(&h, "Sewing").is_some() && said(&h, "Travel").is_none());

        assert_eq!(before_note("Standard (twill, denim, patches)"), "Standard");
        assert_eq!(before_note("70 × 70 mm · Skitch small frame"), "70 × 70 mm");
        assert_eq!(before_note("100 × 120 mm"), "100 × 120 mm");

        let mut h = compact_harness(PanelId::Transform, three_squares());
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        let rect = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == egui::accesskit::Role::SpinButton)
                .map(|n| n.rect())
        };
        let (w, high) = (rect(&h, "W").unwrap(), rect(&h, "H").unwrap());
        assert!((w.center().y - high.center().y).abs() < 1.0, "{w:?} {high:?}");
        // Over one another, they start together.
        let (x, y) = (rect(&h, "X").unwrap(), rect(&h, "Y").unwrap());
        assert!((x.left() - w.left()).abs() < 1.0, "{x:?} {w:?}");
        assert!((y.left() - high.left()).abs() < 1.0, "{y:?} {high:?}");
        let at = w.center();
        h.hover_at(at);
        h.run_steps(2);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        // (Clicked, the whole of it's selected: typing replaces it.)
        h.event(egui::Event::Text("20".into()));
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(5);
        let b = crate::app::shape_bounds(&h.state().ed.doc.shapes[0]);
        assert!((b.width() - 200.0).abs() < 1.0, "typed: {}", b.width());
    }

    /// A stitch setting's "mm" is left off in a narrow panel only while
    /// the status bar says mm too: they aren't in its inches.
    #[test]
    fn a_narrow_panel_leaves_off_the_status_bars_unit_and_no_other() {
        use crate::units::{Unit, current, set_current};
        let was = current();
        // (By the panel's width, in either layout.)
        for compact in [false, true] {
            for (w, bar, mm) in [
                (180.0, Unit::Mm, ""),
                (180.0, Unit::In, " mm"),
                (246.0, Unit::Mm, ""),
                (280.0, Unit::Mm, " mm"),
            ] {
                let mut h = Harness::builder().with_size(Vec2::new(400.0, 100.0)).build_ui(move |ui| {
                    set_current(bar);
                    theme::set_compact(ui.ctx(), compact);
                    theme::fitted(ui, w, |ui| {
                        assert_eq!(theme::unit(ui, " mm"), mm, "{compact} {w} {bar:?}");
                        assert_eq!(theme::unit(ui, "°"), "°");
                    });
                    // (Nothing's cut down outside a panel.)
                    assert!(!theme::snug(ui) && !theme::narrow(ui));
                });
                h.run_steps(1);
            }
        }
        set_current(was);
    }

    /// As the Standard layout's dock is made narrower, its settings stay
    /// on their lines, and its rows become the compact ones.
    #[test]
    fn the_standard_layouts_panels_fit_themselves_to_the_dock() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(5);
        let mut widths = Vec::new();
        for narrower in [0.0, 25.0, 35.0, 40.0, 60.0] {
            let edge = Pos2::new(h.state().ws.canvas_rect.max.x + 1.0, 400.0);
            if narrower > 0.0 {
                let to = edge + Vec2::new(narrower, 0.0);
                h.hover_at(edge);
                h.run_steps(1);
                h.drag_at(edge);
                h.run_steps(1);
                h.hover_at(to);
                h.run_steps(1);
                h.drop_at(to);
                h.run_steps(5);
            }
            let w = 968.0 - h.state().ws.canvas_rect.max.x;
            widths.push(w);
            for name in ["Angle", "Spacing", "Length"] {
                let label = h
                    .query_all_by_role(egui::accesskit::Role::Label)
                    .find(|n| n.accesskit_node().value().as_deref() == Some(name))
                    .unwrap_or_else(|| panic!("no {name} at {w}"))
                    .rect();
                let on_line = h
                    .query_all_by_role(egui::accesskit::Role::SpinButton)
                    .filter(|n| (n.rect().center().y - label.center().y).abs() < 4.0)
                    .count();
                assert_eq!(on_line, 1, "{name}'s number beside it at {w}");
            }
        }
        assert!(widths[0] - widths[4] > 100.0, "it was made narrower: {widths:?}");
        for p in ALL {
            h.state_mut().dock.hidden[p.index()] = p != PanelId::Objects;
        }
        h.run_steps(5);
        h.hover_at(layer_row(&h, "two").center());
        h.run_steps(3);
        assert!(h.query_by_label("Layer Options").is_some());
    }

    /// In the Compact layout a panel starts with what most designs need,
    /// whatever Settings says. The rest is under More, but for what's
    /// been changed, and it's kept open or shut. More isn't scrolled
    /// away, and the Stitch panel has room for what it opens.
    #[test]
    fn compact_panels_keep_what_few_designs_need_under_show_more() {
        use egui_kittest::kittest::Queryable;
        // Text: its Lettering panel.
        let mut h = compact_harness(PanelId::Lettering, zigzag::document::Document::empty());
        let r = h
            .state_mut()
            .run_mcp_call("add_text", &serde_json::json!({ "text": "CAMP", "size_mm": 15.0 }));
        assert!(!r.is_error);
        h.state_mut().set_selection(&[0]);
        h.run_steps(10);
        let label = |h: &Harness<'_, Studio>, name: &str| {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_role(egui::accesskit::Role::Label)
                .filter(|n| n.accesskit_node().value().as_deref() == Some(name))
                .count()
        };
        let rare = ["Tracking", "Kern", "Align"];
        for name in ["Font", "Height"] {
            assert_eq!(label(&h, name), 1, "{name}");
        }
        // (Its stitch type is the Stitch panel's, as any object's is.)
        assert_eq!(label(&h, "Stitch") + label(&h, "Baseline") + label(&h, "Scale"), 0);
        assert!(rare.iter().all(|n| label(&h, n) == 0));
        h.get_by_label("More").click();
        h.run_steps(5);
        assert!(h.state().prefs.fold_open("more-lettering", false), "kept");
        for name in rare {
            assert_eq!(label(&h, name), 1, "{name}");
        }
        h.get_by_label("Less").click();
        h.run_steps(5);
        assert!(rare.iter().all(|n| label(&h, n) == 0));
        // One that's been changed shows all the same.
        let mut spec = h.state().ed.doc.lettering(0).expect("text");
        spec.spacing_mm = 1.5;
        h.state_mut().update_lettering(0, &spec).unwrap();
        h.run_steps(5);
        assert_eq!((label(&h, "Tracking"), label(&h, "Kern")), (1, 0));
        spec.arc_mm = 25.0;
        h.state_mut().update_lettering(0, &spec).unwrap();
        h.run_steps(5);
        assert_eq!((label(&h, "Baseline"), label(&h, "Radius")), (1, 1));

        // A satin, with more settings than the panel's height holds.
        let badge = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg");
        let svg = std::fs::read_to_string(badge).unwrap();
        let doc = zigzag::document::Document::from_svg(&svg, "t", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, doc);
        let satin = (0..h.state().ed.doc.shapes.len())
            .find(|&i| h.state().ed.doc.shapes[i].params.kind == Some(Kind::Satin))
            .expect("a satin");
        let fill = (0..h.state().ed.doc.shapes.len())
            .find(|&i| h.state().ed.doc.shapes[i].params.kind.unwrap_or(Kind::Fill) == Kind::Fill)
            .expect("a fill");
        h.state_mut().set_selection(&[fill]);
        h.run_steps(10);
        // Half of its stitch types, the one in use among them.
        let tile = |h: &Harness<'_, Studio>, name: &str| {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_label(name)
                .any(|n| n.accesskit_node().role() == egui::accesskit::Role::Button && n.rect().height() > 50.0)
        };
        assert!(tile(&h, "Fill") && tile(&h, "Appliqué") && !tile(&h, "Tartan"));
        h.state_mut().set_kind_selected(Kind::Tartan);
        h.run_steps(5);
        assert!(tile(&h, "Fill") && tile(&h, "Tartan") && !tile(&h, "Appliqué"));
        h.state_mut().set_kind_selected(Kind::Fill);
        h.run_steps(10);
        let foot = |h: &Harness<'_, Studio>| h.get_by_label("Stitch panel height").rect().bottom();
        let shut = foot(&h);
        h.state_mut().set_selection(&[satin]);
        h.run_steps(10);
        assert!((foot(&h) - shut).abs() < 0.5, "one height: {} was {shut}", foot(&h));
        assert!(h.get_by_label("More").rect().bottom() <= shut);
        h.get_by_label("More").click();
        h.run_steps(10);
        let open = foot(&h);
        assert!(open > shut + 40.0, "room for more: {open}, {shut} before");
        let less = h.get_by_label("Less").rect();
        assert!(less.bottom() <= open && less.top() > open - 45.0, "{less:?} in {open}");
        h.get_by_label("Less").click();
        h.run_steps(10);
        assert!((foot(&h) - shut).abs() < 0.5, "as it was: {} not {shut}", foot(&h));

        // Two objects: what's done to their shapes, and flipping them.
        let mut h = compact_harness(PanelId::Transform, three_squares());
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(5);
        let more = ["Flip Horizontal", "Unite"];
        // (In the panel: the bar on the canvas has some of them too.)
        let there = |h: &Harness<'_, Studio>, name: &str| {
            let dock = h.state().ws.canvas_rect.max.x;
            h.query_all_by_label(name).filter(|n| n.rect().left() > dock).count()
        };
        assert_eq!(there(&h, "Center in Hoop"), 1);
        assert!(more.iter().all(|n| there(&h, n) == 0));
        h.get_by_label("More").click();
        h.run_steps(5);
        assert!(more.iter().all(|n| there(&h, n) == 1));
        assert_eq!(there(&h, "Center in Hoop"), 1);
    }

    /// Any panel's menu has the Compact layout, for them all.
    #[test]
    fn a_panels_menu_turns_the_compact_layout_on_and_off() {
        use egui_kittest::kittest::Queryable;
        let mut h = compact_harness(PanelId::Document, three_squares());
        for on in [false, true] {
            h.get_by_label("Document menu").click();
            h.run_steps(5);
            h.get_by_label("Compact Layout").click();
            h.run_steps(5);
            assert_eq!(h.state().prefs.compact, on);
            assert!(h.query_by_label("Compact Layout").is_none(), "the menu's closed");
        }
    }

    /// In the Compact layout (a small window: an 11-inch iPad at 125%,
    /// 968 × 667) the right dock keeps to its narrowest, two rows of stitch
    /// types wide, whatever is selected: its panels stack and wrap to fit.
    /// One harness throughout, since a dock that's widened stays wide.
    #[test]
    fn in_the_compact_layout_the_right_dock_stays_at_its_narrowest() {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut s = Studio::with_file(Some(path), None);
        s.prefs.compact = true;
        s.set_selection(&[]);
        // Every setting showing: the most there can be to fit.
        s.prefs.advanced = true;
        for panel in ["stitch", "document", "lettering", "transform"] {
            s.prefs.set_fold(&format!("more-{panel}"), true);
        }
        let mut h = Harness::builder()
            .with_size(Vec2::new(968.0, 667.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(4);
        // The dock starts 8 points past where the canvas ends, and nothing
        // in it runs past the window's edge (which would be cut off).
        let width = |h: &Harness<'_, Studio>| {
            use egui_kittest::kittest::{NodeT, Queryable};
            let dock = h.state().ws.canvas_rect.max.x + 8.0;
            for n in h.query_all(egui_kittest::kittest::By::new()) {
                let n = n.accesskit_node();
                let Some(b) = n.bounding_box() else { continue };
                // (What's past the edge makes the dock as wide as it would
                // need to be.)
                if b.x0 as f32 >= dock && b.x1 as f32 > 968.5 {
                    return b.x1 as f32 - dock;
                }
            }
            968.0 - dock
        };
        let most = crate::app::RIGHT_DOCK_NARROWEST + 4.0;
        assert!(width(&h) <= most, "nothing selected: {:.0} wide", width(&h));
        // Lettering too.
        let r = h
            .state_mut()
            .run_mcp_call("add_text", &serde_json::json!({ "text": "CAMP", "size_mm": 15.0 }));
        assert!(!r.is_error);
        for i in 0..h.state().ed.doc.shapes.len() {
            h.state_mut().set_selection(&[i]);
            h.run_steps(3);
            let name = h.state().ed.names[i].clone();
            assert!(width(&h) <= most, "{name} selected: {:.0} wide", width(&h));
            // Each stitch type it can take, with its own settings.
            for k in crate::widgets::allowed_kinds(&h.state().ed.doc.shapes[i]) {
                h.state_mut().set_kind_selected(k);
                h.run_steps(3);
                assert!(width(&h) <= most, "{name} as {k:?}: {:.0} wide", width(&h));
            }
        }
        // Two at once.
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(3);
        assert!(width(&h) <= most, "two selected: {:.0} wide", width(&h));
        // And the bars are the compact ones.
        assert_eq!(crate::chrome::bars(&h.ctx), crate::chrome::Bars::COMPACT);
    }

    fn harness() -> Harness<'static, Studio> {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        // As it starts outside tests: the Agent in the left dock.
        h.state_mut().dock.reveal(PanelId::Agent);
        h.run_steps(3);
        h
    }

    fn drag(h: &mut Harness<'_, Studio>, from: Pos2, to: Pos2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for k in 1..=5 {
            h.hover_at(from + (to - from) * (k as f32 / 5.0));
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
    }

    /// Objects of several stitch types: a tile after the others says so,
    /// in place of settings they don't share. Any type one of them can
    /// take can be picked, for all that can.
    #[test]
    fn several_stitch_types_say_so_until_one_is_picked() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
            <path id="line_run" d="M5 50 L60 50" fill="none" stroke="#00c000" stroke-width="0.5"/>
            <rect id="one_fill" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="two_contour" x="25" y="5" width="15" height="15" fill="#00a000"/>
        </svg>"##;
        for compact in [true, false] {
            let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.run_steps(60);
            let at = |h: &Harness<'_, Studio>, name: &str| {
                h.state().ed.names.iter().position(|n| n.starts_with(name)).unwrap()
            };
            let (line, one, two) = (at(&h, "line"), at(&h, "one"), at(&h, "two"));
            let kind = |h: &Harness<'_, Studio>, i: usize| h.state().ed.doc.shapes[i].params.kind;
            // The panel's tiles: (name, whether it's lit, whether it can be
            // picked).
            let tile = |h: &Harness<'_, Studio>, name: &str| {
                let dock = h.state().ws.canvas_rect.max.x;
                h.query_all_by_label(name)
                    .filter(|n| n.rect().left() > dock && n.rect().height() > 50.0)
                    .map(|n| {
                        let lit = n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
                        (n.rect(), lit)
                    })
                    .next()
            };
            let click = |h: &mut Harness<'_, Studio>, name: &str| {
                let c = tile(h, name).unwrap_or_else(|| panic!("no {name}")).0.center();
                h.hover_at(c);
                h.run_steps(2);
                h.drag_at(c);
                h.run_steps(1);
                h.drop_at(c);
                h.run_steps(8);
            };
            let text = |h: &Harness<'_, Studio>, what: &str| {
                h.query_all_by_role(egui::accesskit::Role::Label)
                    .any(|n| n.accesskit_node().value().is_some_and(|v| v.contains(what)))
            };
            h.state_mut().set_selection(&[one, two]);
            h.run_steps(8);
            let (last, lit) = tile(&h, "Multiple").expect("it says so");
            assert!(lit && !tile(&h, "Fill").unwrap().1 && !tile(&h, "Contour").unwrap().1);
            for k in ["Fill", "Satin", "Run", "Contour", "Blanket"] {
                let r = tile(&h, k).unwrap().0;
                assert!(r.top() < last.top() - 1.0 || r.right() <= last.left(), "{k} is before it");
                assert_eq!(r.size(), last.size());
            }
            assert!(!text(&h, "Spacing") && !text(&h, "Showing"));
            assert!(h.query_by_label("Reset to Defaults").is_none());
            assert_eq!(h.query_by_label("More").is_some(), compact);
            // It isn't a type to pick.
            let undo = h.state().ed.undo.len();
            click(&mut h, "Multiple");
            assert_eq!(h.state().ed.undo.len(), undo);
            // One is, for both, in one step: then their settings show.
            click(&mut h, "Fill");
            assert_eq!((kind(&h, one), kind(&h, two)), (Some(Kind::Fill), Some(Kind::Fill)));
            assert_eq!(h.state().ed.undo.len(), undo + 1);
            assert!(tile(&h, "Multiple").is_none() && tile(&h, "Fill").unwrap().1);
            assert!(text(&h, "Spacing") && !text(&h, "Showing"));
            assert!(h.query_by_label("Reset to Defaults").is_some());
            // With a line, which can't be a fill, first or not: a fill can
            // still be picked, for the shape.
            h.state_mut().ed.doc.shapes[one].params.kind = Some(Kind::Contour);
            for sel in [[line, one], [one, line]] {
                h.state_mut().ed.doc.shapes[one].params.kind = Some(Kind::Contour);
                h.state_mut().set_selection(&sel);
                h.run_steps(8);
                assert!(tile(&h, "Multiple").is_some());
                click(&mut h, "Fill");
                assert_eq!((kind(&h, one), kind(&h, line)), (Some(Kind::Fill), Some(Kind::Run)));
                assert!(tile(&h, "Multiple").is_some(), "they're two types still");
            }
            click(&mut h, "Run");
            assert_eq!((kind(&h, one), kind(&h, line)), (Some(Kind::Run), Some(Kind::Run)));
            assert!(tile(&h, "Multiple").is_none());
        }
    }

    /// Objects of one stitch type: a setting they share shows its value,
    /// and one they don't, a question mark, whatever's under More. Setting
    /// that sets all of them, to what the first one has too. Their Sewing
    /// shows once one of them has any set, or under More.
    #[test]
    fn settings_that_differ_are_question_marks_until_theyre_set() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
            <rect id="a_fill_angle=10" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="b_fill_angle=20_pull=0.5" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="c_contour" x="45" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="d_contour" x="65" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="e_satin" x="5" y="30" width="30" height="3" fill="#00a000"/>
            <rect id="f_satin" x="5" y="40" width="30" height="3" fill="#00a000"/>
        </svg>"##;
        for (compact, narrower) in [(true, false), (false, false), (false, true)] {
            let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
            let mut h = compact_harness(PanelId::Stitch, doc);
            h.state_mut().prefs.compact = compact;
            h.run_steps(60);
            if narrower {
                let edge = Pos2::new(h.state().ws.canvas_rect.max.x, 400.0);
                h.hover_at(edge);
                h.run_steps(2);
                h.drag_at(edge);
                h.run_steps(2);
                h.hover_at(edge + Vec2::new(150.0, 0.0));
                h.run_steps(4);
                h.drop_at(edge + Vec2::new(150.0, 0.0));
                h.run_steps(20);
            }
            let wide = 968.0 - h.state().ws.canvas_rect.max.x;
            let what = format!("compact {compact}, {wide} wide");
            let at = |h: &Harness<'_, Studio>, name: &str| {
                h.state().ed.names.iter().position(|n| n == name).unwrap_or_else(|| {
                    panic!("no {name} in {:?}", h.state().ed.names)
                })
            };
            let param = |h: &Harness<'_, Studio>, i: usize| h.state().ed.doc.shapes[i].params.clone();
            // How many question marks the panel has (as text).
            let marks = |h: &Harness<'_, Studio>| {
                let dock = h.state().ws.canvas_rect.max.x;
                h.query_all(egui_kittest::kittest::By::new())
                    .filter(|n| n.accesskit_node().value().is_some_and(|v| v == theme::MIXED))
                    .filter(|n| n.rect().left() > dock)
                    .count()
            };
            let shown = |h: &Harness<'_, Studio>, label: &str| {
                let dock = h.state().ws.canvas_rect.max.x;
                h.query_all_by_role(Role::Label)
                    .filter(|n| n.rect().left() > dock)
                    .any(|n| n.accesskit_node().value().is_some_and(|v| v == label))
            };
            let press = |h: &mut Harness<'_, Studio>, c: Pos2| {
                h.hover_at(c);
                h.run_steps(2);
                h.drag_at(c);
                h.run_steps(1);
                h.drop_at(c);
                h.run_steps(6);
            };
            let (a, b) = (at(&h, "a"), at(&h, "b"));
            h.state_mut().set_selection(&[a, b]);
            h.run_steps(10);
            let undo = h.state().ed.undo.len();
            // The angle, and the pull that's under More.
            assert!(marks(&h) >= 2, "{what}: {} marks", marks(&h));
            assert!(shown(&h, "Pull comp."), "{what}");
            // (Nothing of their Sewing's set: under More, where there is one.)
            assert_eq!(shown(&h, "Sewing"), !compact, "{what}");
            assert_eq!(h.state().ed.undo.len(), undo, "showing them changes nothing");

            // Contours: the option that's the first one's already.
            let (c, d) = (at(&h, "c"), at(&h, "d"));
            h.state_mut().ed.doc.shapes[d].params.spiral = Some(true);
            let doc = h.state().ed.doc.clone();
            h.state_mut().ed.stable = doc;
            h.state_mut().set_selection(&[c, d]);
            h.run_steps(10);
            let undo = h.state().ed.undo.len();
            let dock = h.state().ws.canvas_rect.max.x;
            let rings = h
                .query_all_by_label("Rings")
                .map(|n| n.rect())
                .find(|r| r.left() > dock)
                .unwrap_or_else(|| panic!("{what}: no Rings"));
            press(&mut h, rings.center());
            assert_eq!(param(&h, d).spiral, None, "{what}: rings, as the first is");
            assert_eq!(h.state().ed.undo.len(), undo + 1, "{what}");

            // Satins: a checkbox, checked for all whichever had it.
            let (e, f) = (at(&h, "e"), at(&h, "f"));
            for first_on in [true, false] {
                h.state_mut().ed.doc.shapes[e].params.short_stitches = Some(first_on);
                h.state_mut().ed.doc.shapes[f].params.short_stitches = Some(!first_on);
                let doc = h.state().ed.doc.clone();
            h.state_mut().ed.stable = doc;
                h.state_mut().set_selection(&[e, f]);
                h.run_steps(10);
                let undo = h.state().ed.undo.len();
                if h.query_by_role_and_label(Role::CheckBox, "Short stitches").is_none() {
                    toggle_satin_details(&mut h, "Stitch");
                }
                let node = h.get_by_role_and_label(Role::CheckBox, "Short stitches");
                node.scroll_to_me();
                h.run_steps(10);
                let r = h.get_by_role_and_label(Role::CheckBox, "Short stitches").rect();
                press(&mut h, r.center());
                for i in [e, f] {
                    assert!(param(&h, i).short_stitches_on(), "{what}: {first_on}");
                }
                assert_eq!(h.state().ed.undo.len(), undo + 1, "{what}");
            }

            // One object: its Sewing rows are there.
            h.state_mut().ed.doc.shapes[a].params.trim = Some(true);
            h.state_mut().set_selection(&[a]);
            h.run_steps(10);
            assert!(shown(&h, "Sewing"), "{what}");
            assert_eq!(marks(&h), 0, "{what}: one is never mixed");
            h.state_mut().set_selection(&[a, b]);
            h.run_steps(10);
            assert!(shown(&h, "Sewing"), "{what}: for several too");
        }
    }

    #[test]
    fn two_underlay_passes_distinguish_an_explicit_three_from_automatic() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(320., 100.))
            .with_step_dt(1. / 60.)
            .build_ui_state(|ui, length: &mut Option<f64>| {
                theme::form(ui, "underlay", |fm| {
                    combined_underlay_length(fm, &Mixed::default(), length);
                });
            }, None);
        h.run_steps(4);
        assert_eq!(*h.state(), None);
        h.get_by_role(egui::Role::SpinButton).click();
        h.run_steps(3);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.event(egui::Event::Text("3 mm".into()));
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(30); // Separate the field click from the slider double-click.
        assert_eq!(*h.state(), Some(3.));
        let at = on_bar(&h, "Length", 0.8);
        h.hover_at(at);
        h.run_steps(1);
        for pressed in [true, false, true, false] {
            h.event(egui::Event::PointerButton {
                pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            });
        }
        h.run_steps(3);
        assert_eq!(*h.state(), None);
    }

    #[test]
    fn underlay_details_fold_without_editing_the_selection() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        for (kind, gap) in [(Kind::Fill, "Row gap"), (Kind::Satin, "Zigzag gap")] {
            let mut h = compact_harness(PanelId::Stitch, three_red_squares());
            let p = &mut h.state_mut().ed.doc.shapes[0].params;
            p.kind = Some(kind);
            if kind == Kind::Satin {
                p.satin_underlay = Some(underlay::ZIGZAG);
            }
            // A custom inset alone should surface even Automatic above More.
            p.underlay_inset = Some(0.65);
            let before = p.clone();
            h.state_mut().ed.stable = h.state().ed.doc.clone();
            h.state_mut().set_selection(&[0]);
            h.run_steps(10);
            let undo = h.state().ed.undo.len();
            for expanded in [false, true, false, true] {
                for label in ["Inset", gap] {
                    let visible = h.query_all_by_role(Role::Label)
                        .any(|n| n.accesskit_node().value().as_deref() == Some(label));
                    assert_eq!(visible, expanded, "{kind:?}: {label}");
                }
                assert_eq!(h.state().ed.doc.shapes[0].params, before);
                assert_eq!(h.state().ed.undo.len(), undo);
                h.get_by_role_and_label(Role::Button, "Underlay").click();
                h.run_steps(6);
            }
        }
    }

    /// A fill's underlay is the fabric's, or the parts picked, in its rows
    /// or (a narrow panel) under one menu; for several, all of theirs.
    #[test]
    fn a_fills_underlay_is_automatic_or_picked() {
        use egui::accesskit::{Role, Toggled};
        use egui_kittest::kittest::{NodeT, Queryable};
        use fill_underlay::{ROWS, WALK};
        for compact in [false, true] {
            let mut h = compact_harness(PanelId::Stitch, three_red_squares());
            h.state_mut().prefs.compact = compact;
            h.state_mut().prefs.set_fold("more-stitch", true);
            h.state_mut().set_selection(&[0]);
            h.run_steps(20);
            let asked = |h: &Harness<'_, Studio>, i: usize| {
                let p = &h.state().ed.doc.shapes[i].params;
                (p.underlay, p.fill_underlay)
            };
            let menu = |h: &mut Harness<'_, Studio>, says: &str| {
                if h.query_by_role_and_label(Role::CheckBox, "Automatic").is_some() {
                    return;
                }
                let find = |h: &Harness<'_, Studio>| {
                    h.query_all_by_role(Role::ComboBox)
                        .find(|n| n.accesskit_node().value().as_deref() == Some(says))
                        .map(|n| n.rect())
                };
                h.query_all_by_role(Role::ComboBox)
                    .find(|n| n.accesskit_node().value().as_deref() == Some(says))
                    .unwrap_or_else(|| panic!("no menu says {says}"))
                    .scroll_to_me();
                h.run_steps(10);
                let c = find(h).unwrap().center();
                h.hover_at(c);
                h.run_steps(2);
                h.drag_at(c);
                h.run_steps(1);
                h.drop_at(c);
                h.run_steps(8);
            };
            let click = |h: &mut Harness<'_, Studio>, name: &str| {
                h.get_by_role_and_label(Role::CheckBox, name).scroll_to_me();
                h.run_steps(10);
                h.get_by_role_and_label(Role::CheckBox, name).click();
                h.run_steps(6);
            };
            let on = |h: &Harness<'_, Studio>, name: &str| {
                let n = h.get_by_role_and_label(Role::CheckBox, name);
                n.accesskit_node().toggled() == Some(Toggled::True)
            };
            let toggle = |h: &mut Harness<'_, Studio>| {
                h.get_by_role_and_label(Role::Button, "Underlay").scroll_to_me();
                h.run_steps(8);
                h.get_by_role_and_label(Role::Button, "Underlay").click();
                h.run_steps(6);
            };
            let undo = h.state().ed.undo.len();
            assert!(h.query_by_label("Row gap").is_none());
            toggle(&mut h);
            assert_eq!(h.state().ed.undo.len(), undo);
            menu(&mut h, "Automatic");
            assert!(on(&h, "Automatic") && on(&h, "Rows") && !on(&h, "Edge walk"));
            let gap = |h: &Harness<'_, Studio>| h.query_all_by_role(Role::Label)
                .any(|n| n.accesskit_node().value().as_deref() == Some("Row gap"));
            assert!(gap(&h));
            let undo = h.state().ed.undo.len();
            click(&mut h, "Edge walk");
            assert_eq!(asked(&h, 0), (None, Some(WALK | ROWS)), "compact {compact}");
            assert_eq!(h.state().ed.undo.len(), undo + 1);
            assert!(!on(&h, "Automatic"));
            click(&mut h, "Rows");
            assert!(!gap(&h), "edge walk alone has no row gap");
            click(&mut h, "Edge walk");
            assert_eq!(asked(&h, 0), (None, Some(0)), "none");
            click(&mut h, "Automatic");
            assert_eq!(asked(&h, 0), (None, None));
            // Off, as a file can say it: no part's on, and one turns it on.
            h.state_mut().ed.doc.shapes[0].params.underlay = Some(false);
            h.run_steps(6);
            assert!(!on(&h, "Automatic") && !on(&h, "Rows"));
            click(&mut h, "Rows");
            assert_eq!(asked(&h, 0), (None, Some(ROWS)));
            h.key_press(egui::Key::Escape);
            h.run_steps(6);
            // Two, with different ones: Automatic is for both.
            h.state_mut().ed.doc.shapes[1].params.fill_underlay = Some(WALK);
            let doc = h.state().ed.doc.clone();
            h.state_mut().ed.stable = doc;
            h.state_mut().set_selection(&[0, 1]);
            h.run_steps(10);
            menu(&mut h, theme::MIXED);
            click(&mut h, "Automatic");
            assert_eq!((asked(&h, 0).1, asked(&h, 1).1), (None, None), "compact {compact}");
        }
    }

    /// A Spacing row (0.1 to 1 mm, 0.4 by default), and where on its bar a
    /// value is.
    fn spacing_row(value: Option<f64>) -> egui_kittest::Harness<'static, Option<f64>> {
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(320.0, 100.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, v: &mut Option<f64>| {
                    theme::form(ui, "default-test", |f| {
                        value_row(f, "Spacing", v, 0.4, 0.1..=1.0, " mm", 0.01, "");
                    });
                },
                value,
            );
        h.run_steps(3);
        h
    }

    fn on_bar<S>(h: &egui_kittest::Harness<'_, S>, name: &str, t: f64) -> Pos2 {
        use egui_kittest::kittest::{NodeT, Queryable};
        let r = h
            .query_all_by_label(name)
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Slider)
            .unwrap_or_else(|| panic!("no {name}"))
            .rect();
        let inset = r.height() / 2.5 * 0.75;
        Pos2::new(egui::lerp(r.left() + inset..=r.right() - inset, t as f32), r.center().y)
    }

    /// A slider dragged to its default is caught there, and unset once it's
    /// let go, not while it's dragged past; a little further off it isn't.
    #[test]
    fn a_slider_is_caught_at_its_default_and_unset() {
        let mut h = spacing_row(Some(0.7));
        let home = on_bar(&h, "Spacing", 1.0 / 3.0);
        let from = on_bar(&h, "Spacing", 2.0 / 3.0);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for off in [2.0, 0.0, -2.0] {
            h.hover_at(home + Vec2::new(off, 0.0));
            h.run_steps(1);
            assert_eq!(*h.state(), Some(0.4), "caught {off} off, and still its own while held");
        }
        h.hover_at(home - Vec2::new(8.0, 0.0));
        h.run_steps(1);
        assert!(h.state().unwrap() < 0.36, "past it: {:?}", h.state());
        h.hover_at(home + Vec2::new(5.0, 0.0));
        h.run_steps(1);
        assert!(h.state().unwrap() > 0.42, "near it isn't on it: {:?}", h.state());
        h.hover_at(home + Vec2::new(1.0, 0.0));
        h.run_steps(1);
        h.drop_at(home + Vec2::new(1.0, 0.0));
        h.run_steps(2);
        assert_eq!(*h.state(), None, "let go there");
    }

    /// Beside the default is still to be had: typed, or with the arrow
    /// keys; and a value there stays when the mouse is down elsewhere.
    #[test]
    fn a_value_beside_the_default_isnt_caught_unless_its_dragged() {
        let mut h = spacing_row(Some(0.41));
        h.hover_at(Pos2::new(300.0, 90.0));
        h.drag_at(Pos2::new(300.0, 90.0));
        h.run_steps(2);
        h.drop_at(Pos2::new(300.0, 90.0));
        h.run_steps(2);
        assert_eq!(*h.state(), Some(0.41));
        use egui_kittest::kittest::Queryable;
        h.get_by_role(egui::accesskit::Role::Slider).focus();
        h.run_steps(2);
        h.key_press(egui::Key::ArrowRight);
        h.run_steps(2);
        assert!((h.state().unwrap() - 0.42).abs() < 1e-9, "{:?}", h.state());
    }

    #[test]
    fn a_default_reads_as_its_field_does() {
        assert_eq!(theme::length_said(0.25, 0.01), "0.25 mm");
        assert_eq!(theme::length_said(0.4, 0.1), "0.4 mm");
    }

    #[test]
    fn a_double_click_puts_a_slider_back_to_its_default() {
        let mut h = spacing_row(Some(0.7));
        let at = on_bar(&h, "Spacing", 0.8);
        h.hover_at(at);
        h.run_steps(1);
        for pressed in [true, false, true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        h.run_steps(3);
        assert_eq!(*h.state(), None);
        // One click only sets it.
        let mut h = spacing_row(Some(0.7));
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        assert!((h.state().unwrap() - 0.82).abs() < 0.02, "{:?}", h.state());
    }

    /// In the panel: all that's selected goes back, a fill's line turns
    /// with its angle, and it's undone.
    #[test]
    fn letting_go_at_the_default_resets_all_thats_selected() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().prefs.compact = false;
        for (i, s) in [0.6, 0.7, 0.7].into_iter().enumerate() {
            h.state_mut().ed.doc.shapes[i].params.spacing = Some(s);
            h.state_mut().ed.doc.shapes[i].params.angle = Some(50.0);
        }
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(10);
        let undo = h.state().ed.undo.len();
        let usual = h.state().ed.doc.settings.fabric().fill_spacing;
        for (name, t) in [("Spacing", (usual - 0.15) / (0.8 - 0.15)), ("Angle", 0.5)] {
            let home = on_bar(&h, name, t);
            drag(&mut h, home + Vec2::new(30.0, 0.0), home);
            h.run_steps(10);
        }
        let s = h.state();
        let is = |i: usize| (s.ed.doc.shapes[i].params.spacing, s.ed.doc.shapes[i].params.angle);
        assert_eq!((is(0), is(1)), ((None, None), (None, None)));
        assert_eq!(is(2), (Some(0.7), Some(50.0)), "not selected");
        assert_eq!(s.ed.undo.len(), undo + 2, "a step each");
    }

    /// A number typed for a mixed setting is for all of them, the first
    /// one's own number too; left as it was, it's for none.
    #[test]
    fn a_mixed_number_is_typed_for_all() {
        for width in [320.0, 200.0] {
            let set = std::rc::Rc::new(std::cell::Cell::new(false));
            let seen = set.clone();
            let mut h = egui_kittest::Harness::builder()
                .with_size(Vec2::new(width, 100.0))
                .build_ui_state(
                    move |ui, v: &mut f64| {
                        let label = ui.label("Number").id;
                        let (r, it) = theme::number_of(ui, v, true, " mm", |d| d.range(0.0..=9.0));
                        r.labelled_by(label);
                        seen.set(seen.get() || it);
                    },
                    4.0,
                );
            use egui_kittest::kittest::Queryable;
            for (typed, want) in [(None, None), (Some("4"), Some(4.0)), (Some("2.5"), Some(2.5))] {
                set.set(false);
                let c = h.get_by_role(egui::accesskit::Role::SpinButton).rect().center();
                h.hover_at(c);
                h.run_steps(2);
                h.drag_at(c);
                h.run_steps(1);
                h.drop_at(c);
                h.run_steps(3);
                if let Some(t) = typed {
                    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
                    h.event(egui::Event::Text(t.into()));
                    h.run_steps(2);
                }
                h.key_press(egui::Key::Enter);
                h.run_steps(4);
                assert_eq!(set.get().then_some(*h.state()), want, "{typed:?}");
            }
        }
    }

    /// Layers and Sequence, tabs of one group, have one icon between them
    /// in a strip: it opens the one that was in front, stays lit for
    /// either, and takes them both when it's dragged. Apart, they've one
    /// each.
    #[test]
    fn layers_and_sequence_have_one_icon_while_theyre_tabs() {
        let mut h = harness();
        h.state_mut().dock.iconic = [false, true];
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.run_steps(4);
        let both = "Layers · Sequence";
        assert_eq!(h.query_all_by_label(both).count(), 1);
        assert!(h.query_by_label("Layers").is_none() && h.query_by_label("Sequence").is_none());
        h.get_by_label(both).click();
        h.run_steps(8);
        assert_eq!(h.state().dock_ui.flyout, Some(PanelId::Sequence), "the one that was in front");
        // Over to the other: it's still the same icon's, which shuts it.
        h.get_by_label("Layers tab").click();
        h.run_steps(8);
        let group = h.state().dock.lead_of(PanelId::Objects);
        assert_eq!(h.state().dock.active[group.index()], Some(PanelId::Objects));
        h.get_by_label(both).click();
        h.run_steps(8);
        assert_eq!(h.state().dock_ui.flyout, None);
        h.get_by_label(both).click();
        h.run_steps(8);
        assert_eq!(h.state().dock_ui.flyout, Some(PanelId::Objects), "and opens it again");
        h.get_by_label(both).click();
        h.run_steps(8);
        // Dragged out over the canvas: both, still together.
        let from = h.get_by_label(both).rect().center();
        drag(&mut h, from, Pos2::new(700.0, 500.0));
        let dock = &h.state().dock;
        assert_eq!(dock.place_of(PanelId::Objects), Place::Float);
        assert_eq!(dock.place_of(PanelId::Sequence), Place::Float);
        assert_eq!(dock.lead_of(PanelId::Objects), dock.lead_of(PanelId::Sequence));
        // Apart in the strip: one each.
        let mut h = harness();
        h.state_mut().dock.iconic = [false, true];
        h.state_mut().dock.separate(PanelId::Sequence);
        h.run_steps(4);
        assert!(h.query_by_label(both).is_none());
        assert!(h.query_by_label("Layers").is_some() && h.query_by_label("Sequence").is_some());
    }

    #[test]
    fn reopening_a_panel_expands_its_group_and_brings_it_forward() {
        use crate::commands::Action;

        let mut h = harness();
        let layers = PanelId::Objects;
        let sequence = PanelId::Sequence;

        for (opened, other) in [(sequence, layers), (layers, sequence)] {
            let studio = h.state_mut();
            studio.dock.active[layers.index()] = Some(other);
            studio.run_action(Action::Panel(opened));
            assert!(!studio.dock.visible(opened));
            studio.dock.collapsed[layers.index()] = true;
            h.run_steps(3);

            h.state_mut().run_action(Action::Panel(opened));
            h.run_steps(3);

            let dock = &h.state().dock;
            assert!(dock.visible(opened) && dock.visible(other));
            assert!(
                !dock.collapsed(layers),
                "reopening {opened:?} left its group collapsed"
            );
            assert_eq!(dock.active[layers.index()], Some(opened));
        }
    }

    #[test]
    fn docks_collapse_to_icons_with_flyouts() {
        let mut h = harness();
        // Collapse to Icons is also available through each panel's menu.
        assert_eq!(h.query_all_by_label("Collapse to Icons").count(), 0);
        h.get_by_label("Stitch menu").click();
        h.run_steps(2);
        h.get_by_label("Collapse to Icons").click();
        h.run_steps(2);
        assert!(h.state().dock.iconic[1] && !h.state().dock.iconic[0]);
        h.state_mut().run_action(crate::commands::Action::IconicPanels);
        h.run_steps(2);
        assert!(!h.state().dock.iconic[1], "the Window menu's, back");
        h.state_mut()
            .run_action(crate::commands::Action::IconicPanels);
        h.run_steps(2);
        assert!(h.state().dock.iconic[1]);
        assert!(h.query_by_label("Stitch panel").is_none(), "only icons now");
        panel_button(&h, "Stitch").click();
        h.run_steps(2);
        assert_eq!(h.state().dock_ui.flyout, Some(PanelId::Stitch));
        h.get_by_label("Stitch panel"); // flown out beside the strip
        // Its menu, flown out: Expand Panels.
        h.get_by_label("Stitch menu").click();
        h.run_steps(2);
        assert!(h.query_by_label("Collapse to Icons").is_none());
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().dock_ui.flyout, None);
        h.get_by_label("Expand Panels").click();
        h.run_steps(2);
        assert!(!h.state().dock.iconic[1]);
    }

    /// The Agent flown out beside its strip stays while a sign-in waits:
    /// coming back from the browser is a click in the window, and the field
    /// for the sign-in page's code is in it.
    #[cfg(unix)]
    #[test]
    fn the_agent_stays_out_while_signing_in() {
        let mut h = harness();
        // (In the right dock, with the others: a dock of its own doesn't
        // collapse to icons.)
        h.state_mut().dock.move_panel(PanelId::Agent, Place::Right, None);
        h.state_mut().dock.iconic = [false, true];
        h.run_steps(4);
        // (Its icon in the strip, not the tool strip's Agent button.)
        h.query_all_by_label("Agent")
            .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .unwrap()
            .click();
        h.run_steps(8);
        assert_eq!(h.state().dock_ui.flyout, Some(PanelId::Agent));
        let ctx = h.ctx.clone();
        h.state_mut()
            .agent
            .setup
            .waiting_stand_in(crate::agent::AgentKind::Antigravity, &ctx);
        let elsewhere = Pos2::new(700.0, 500.0);
        press_at(&mut h, elsewhere);
        assert_eq!(h.state().dock_ui.flyout, Some(PanelId::Agent), "still out");
        // Done waiting, a click elsewhere puts it away as usual.
        h.state_mut().agent.setup.cancel();
        press_at(&mut h, elsewhere);
        assert_eq!(h.state().dock_ui.flyout, None);
    }

    #[test]
    fn the_dock_header_collapses_to_icons_and_the_toolbar_recovers_hidden_panels() {
        let mut h = harness();
        use egui_kittest::kittest::NodeT;
        let left = h.get_by_label("Show or Hide Layers").rect().center();
        assert!(h.get_by_label("Agent panel").rect().contains(left), "{left:?}");
        h.get_by_label("Show or Hide Layers").click();
        h.run_steps(3);
        assert!(!h.state().dock.left, "the Agent alone closes");
        h.get_by_label("Show or Hide Layers").click();
        h.run_steps(3);
        assert!(h.state().dock.left);
        let at = h.get_by_label("Show or Hide Panels").rect().center();
        assert!(at.x > h.state().ws.canvas_rect.right(), "{at:?}");
        h.hover_at(at);
        h.run_steps(8);
        let labels: Vec<_> = h.query_all_by_role(egui::accesskit::Role::Label)
            .filter_map(|n| n.accesskit_node().value()).collect();
        assert!(labels.iter().any(|v| v == "Collapse to icons"));
        assert!(!labels.iter().any(|v| v == "Show or Hide Panels"));
        let right = |h: &Harness<'_, Studio>| (h.state().dock.right, h.state().dock.iconic[1]);
        assert_eq!(right(&h), (true, false));
        h.get_by_label("Show or Hide Panels").click();
        h.run_steps(2);
        assert_eq!(right(&h), (true, true), "the strip of icons, not gone");
        assert!(h.query_by_label("Stitch panel").is_none());
        h.get_by_label("Expand Panels").click();
        h.run_steps(2);
        assert_eq!(right(&h), (true, false), "the panels again");
        // Hidden outright (Window › Panels): the button brings them back.
        h.state_mut().run_action(crate::commands::Action::ToggleRightDock);
        h.run_steps(2);
        assert_eq!(right(&h).0, false);
        h.get_by_label("Show or Hide Panels").click();
        h.run_steps(2);
        assert_eq!(right(&h), (true, false));
        h.get_by_label("Stitch panel");
    }

    #[test]
    fn panels_drag_between_docks_and_out_to_float() {
        let mut h = harness();
        // Threads, dragged by its header onto the canvas, floats.
        let header = h.get_by_label("Threads panel").rect();
        let canvas = h.state().ws.canvas_rect.center();
        drag(&mut h, header.center(), canvas);
        assert_eq!(
            h.state().dock.place_of(PanelId::Threads),
            Place::Float,
            "floated"
        );
        h.get_by_label("Threads panel");
        // Document, dragged into the left dock above the Agent.
        h.state_mut().dock.reveal(PanelId::Agent);
        h.run_steps(3);
        let header = h.get_by_label("Document panel").rect();
        let agent = h.get_by_label("Agent panel").rect();
        // (Its top edge: on the header itself it would join the Agent as a tab.)
        drag(
            &mut h,
            header.center(),
            agent.left_top() + Vec2::new(60.0, 3.0),
        );
        assert_eq!(h.state().dock.place_of(PanelId::Document), Place::Left);
        let left = h.state().panels_in(Place::Left);
        let d = left.iter().position(|&p| p == PanelId::Document).unwrap();
        let i = left.iter().position(|&p| p == PanelId::Agent).unwrap();
        assert!(d < i, "{left:?}");
        // The Agent stays at the bottom, the Document above it.
        h.run_steps(30);
        let doc = h.get_by_label("Document panel").rect();
        let agent = h.get_by_label("Agent panel").rect();
        assert!(doc.top() < agent.top(), "{doc:?} {agent:?}");
        // The floating one docks again from its menu.
        h.get_by_label("Threads menu").click();
        h.run_steps(2);
        h.get_by_label("Dock Right").click();
        h.run_steps(2);
        assert_eq!(h.state().dock.place_of(PanelId::Threads), Place::Right);
        // Reset puts everything back.
        h.state_mut()
            .run_action(crate::commands::Action::ResetPanels);
        h.run_steps(2);
        assert_eq!(h.state().dock.place_of(PanelId::Document), Place::Right);
    }

    /// A floating panel moves anywhere over the canvas, even where its
    /// empty dock would be, without docking; at the window's edge the dock
    /// opens for it to drop into.
    #[test]
    fn a_new_agent_panel_floats_in_the_canvass_lower_left() {
        let mut h = harness();
        let s = h.state_mut();
        s.dock.place[PanelId::Agent.index()] = Place::Float;
        s.dock.float_at[PanelId::Agent.index()] = IN_THE_CORNER;
        s.dock.hidden[PanelId::Agent.index()] = false;
        h.run_steps(3);
        let whole = |h: &Harness<'_, Studio>| {
            let id = egui::Id::unique(("float-panel", PanelId::Agent.index()));
            h.ctx.memory(|m| m.area_rect(id)).unwrap()
        };
        let panel = whole(&h);
        let canvas = h.state().ws.canvas_rect;
        let gap = theme::space::M;
        // (The frame reaches a little past the panel's own rect.)
        assert!((panel.left() - (canvas.left() + gap)).abs() < 4.0, "{panel:?} {canvas:?}");
        assert!((panel.bottom() - (canvas.bottom() - gap)).abs() < 4.0, "{panel:?} {canvas:?}");
        // Moved, it stays where it was put.
        let from = h.get_by_label("Agent panel").rect().left_top() + Vec2::new(120.0, 12.0);
        drag(&mut h, from, from + Vec2::new(200.0, -100.0));
        assert!(h.state().dock.float_at[PanelId::Agent.index()].is_finite());
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float);
        let moved = whole(&h);
        assert!((moved.left() - (panel.left() + 200.0)).abs() < 4.0, "{moved:?}");
        // Collapsed, it shrinks down to its header: its bottom stays put.
        h.state_mut().dock.collapsed[PanelId::Agent.index()] = true;
        h.run_steps(3);
        let collapsed = whole(&h);
        assert!(collapsed.height() < 60.0, "{collapsed:?}");
        assert!((collapsed.bottom() - moved.bottom()).abs() < 4.0, "{collapsed:?} {moved:?}");
        // Its top edge drags it taller; its bottom stays put.
        h.state_mut().dock.collapsed[PanelId::Agent.index()] = false;
        h.run_steps(3);
        let before = whole(&h);
        let edge = Pos2::new(before.center().x, before.top() + 1.0);
        drag(&mut h, edge, edge - Vec2::new(0.0, 100.0));
        let taller = whole(&h);
        assert!((taller.height() - before.height() - 100.0).abs() < 6.0, "{before:?} {taller:?}");
        assert!((taller.bottom() - before.bottom()).abs() < 2.0, "{before:?} {taller:?}");
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float, "not moved");
        // Dragged down low and expanded: it stops at the canvas's bottom,
        // not over the bar under it.
        let from = h.get_by_label("Agent panel").rect().left_top() + Vec2::new(120.0, 12.0);
        drag(&mut h, from, from + Vec2::new(0.0, 600.0));
        h.state_mut().dock.collapsed[PanelId::Agent.index()] = false;
        h.run_steps(3);
        let low = whole(&h);
        assert!(low.bottom() <= h.state().ws.canvas_rect.bottom() + 1.0, "{low:?}");
    }

    #[test]
    fn the_left_dock_button_shows_only_with_something_in_the_dock() {
        let mut h = harness();
        h.state_mut().dock.hidden[PanelId::Agent.index()] = false;
        h.run_steps(2);
        assert!(h.query_by_label("Show or Hide Layers").is_some(), "the Agent's docked");
        h.state_mut().dock.move_panel(PanelId::Agent, Place::Float, None);
        h.run_steps(2);
        assert!(h.query_by_label("Show or Hide Layers").is_none(), "floating: nothing to show");
    }

    #[test]
    fn an_empty_dock_opens_only_at_the_windows_edge() {
        let mut h = harness();
        // The Agent, alone in the left dock, floated: that dock is empty.
        let header = h.get_by_label("Agent panel").rect().left_top() + Vec2::new(120.0, 12.0);
        let canvas = h.state().ws.canvas_rect.center();
        drag(&mut h, header, canvas);
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float);
        assert!(h.state().panels_in(Place::Left).is_empty());
        // Over where the dock was: it stays floating.
        let grab = |h: &Harness<'_, Studio>| {
            h.get_by_label("Agent panel").rect().left_top() + Vec2::new(120.0, 12.0)
        };
        let from = grab(&h);
        let near = Pos2::new(crate::chrome::Bars::STANDARD.tools + 150.0, from.y);
        drag(&mut h, from, near);
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float, "not docked");
        assert!(!h.state().dock_shown(Place::Left));
        // Over the right dock, which has panels: still floating.
        // Over the right dock, its right edge just inside the window.
        let from = grab(&h);
        let w = h.get_by_label("Agent panel").rect().width();
        let window = h.ctx.content_rect().right();
        // (Low down, in a panel's body: on a header it would join as a tab.)
        let header = h.get_by_label("Document panel").rect();
        let to = Pos2::new(window - 10.0 - w + 120.0, header.bottom() + 120.0);
        drag(&mut h, from, to);
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float, "not docked right");
        // Past the window's right side: that dock is offered.
        let from = grab(&h);
        drag(&mut h, from, to + Vec2::new(60.0, 0.0));
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Right, "docked right");
        // Back out to float, for the left side.
        let from = grab(&h);
        let canvas = h.state().ws.canvas_rect.center();
        drag(&mut h, from, canvas);
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Float);
        // Its left edge over the tool strip, the pointer still well inside
        // the canvas: into the dock.
        let from = grab(&h);
        let over = Pos2::new(crate::chrome::Bars::STANDARD.tools + 120.0 - 20.0, 300.0);
        drag(&mut h, from, over);
        assert_eq!(h.state().dock.place_of(PanelId::Agent), Place::Left, "docked");
    }

    #[test]
    fn panels_combine_into_tabs_and_come_apart() {
        let mut h = harness();
        // Threads dropped on the Stitch panel's header joins it as a tab.
        let threads = h.get_by_label("Threads panel").rect();
        let stitch = h.get_by_label("Stitch panel").rect();
        drag(
            &mut h,
            threads.center(),
            stitch.center() + Vec2::new(0.0, 4.0),
        );
        assert_eq!(h.state().dock.lead_of(PanelId::Threads), PanelId::Stitch);
        assert_eq!(
            h.state().dock.active[PanelId::Stitch.index()],
            Some(PanelId::Threads)
        );
        assert!(
            !h.state()
                .panels_in(Place::Right)
                .contains(&PanelId::Threads)
        );
        // Two tabs, Threads in front; click Stitch's tab to switch.
        assert!(h.query_by_label("Threads tab").is_some());
        h.get_by_label("Stitch tab").click();
        h.run_steps(2);
        assert_eq!(
            h.state().dock.active[PanelId::Stitch.index()],
            Some(PanelId::Stitch)
        );
        // Dragging the group's header moves both; to the left dock.
        let header = h.get_by_label("Stitch panel").rect();
        let agent = h.get_by_label("Agent panel").rect();
        drag(
            &mut h,
            header.right_center() - Vec2::new(60.0, 0.0),
            agent.left_top() + Vec2::new(60.0, 3.0),
        );
        assert_eq!(h.state().dock.place_of(PanelId::Stitch), Place::Left);
        assert_eq!(h.state().dock.place_of(PanelId::Threads), Place::Left);
        // Dragging a tab out takes just that panel, here onto the canvas.
        let tab = h.get_by_label("Threads tab").rect();
        let canvas = h.state().ws.canvas_rect.center();
        drag(&mut h, tab.center(), canvas);
        assert_eq!(h.state().dock.lead_of(PanelId::Threads), PanelId::Threads);
        assert_eq!(h.state().dock.place_of(PanelId::Threads), Place::Float);
        assert_eq!(h.state().dock.place_of(PanelId::Stitch), Place::Left);
        assert!(
            h.query_by_label("Stitch tab").is_none(),
            "a group of one is a plain panel"
        );
    }

    #[test]
    fn issues_open_from_the_status_bar() {
        let mut h = harness();
        let id = egui::Id::unique("issues-popover");
        assert!(!egui::Popup::is_id_open(&h.ctx, id));
        h.get_by_label("Issues").click();
        h.run_steps(2);
        assert!(egui::Popup::is_id_open(&h.ctx, id));
        assert!(h.query_by_label("No problems found.").is_some());
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        // A problem shows in the list, and Window > Issues opens it.
        h.state_mut().run_tool(
            "set_object",
            &serde_json::json!({ "object": "sun", "kind": "satin" }),
        );
        h.run_steps(3);
        assert!(!h.state().ed.issues.is_empty());
        egui::Popup::close_id(&h.ctx, id);
        h.state_mut()
            .run_action(crate::commands::Action::ShowIssues);
        h.run_steps(3);
        assert!(egui::Popup::is_id_open(&h.ctx, id));
        assert!(h.query_by_label("No problems found.").is_none());
        // Its whole row selects the object it's about.
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        h.get_by_label("Issue: sun").click();
        h.run_steps(2);
        let sun = h.state().ed.names.iter().position(|n| n == "sun").unwrap();
        assert_eq!(h.state().sel_indices(), vec![sun]);
    }

    #[test]
    fn a_layout_from_before_the_agent_panel_moves_objects_right() {
        let file =
            std::env::temp_dir().join(format!("zigzag-old-panels-{}.json", std::process::id()));
        std::fs::write(
            &file,
            r#"{"left":true,"right":true,"panels":{"Objects":{"place":"left"},"Issues":{"place":"left"},"Stitch":{"place":"right"}},"order":["Objects","Issues","Stitch","Transform"]}"#,
        )
        .unwrap();
        let d = DockState::load_from(Some(file.clone()));
        assert_eq!(d.place_of(PanelId::Objects), Place::Right);
        assert_eq!(d.order[0], PanelId::Objects);
        assert_eq!(d.place_of(PanelId::Agent), Place::Left);
        assert!(d.visible(PanelId::Agent) || cfg!(test));
        // Saved again, it's a layout with the Agent: left as it is.
        let mut d = d;
        d.move_panel(PanelId::Objects, Place::Left, None);
        d.save();
        let e = DockState::load_from(Some(file.clone()));
        assert_eq!(e.place_of(PanelId::Objects), Place::Left);
        // The panel is called Layers now, and layouts still know it by the
        // name they were saved with.
        assert_eq!(PanelId::Objects.title(), "Layers");
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(
            saved.contains("\"Objects\"") && !saved.contains("Layers"),
            "{saved}"
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_docked_panels_bottom_edge_sets_its_height_and_a_double_click_fits_it_again() {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1040.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().select_index(Some(0));
        h.run_steps(8);
        // (Each panel's edge is at its foot: where one is says how tall
        // the panels above it are.)
        let edge = |h: &Harness<'_, Studio>, panel: &str| {
            let r = h.get_by_label(&format!("{panel} panel height")).rect();
            Pos2::new(r.center().x, r.bottom() - 2.0)
        };
        let (layers, stitch) = (edge(&h, "Layers"), edge(&h, "Stitch"));
        assert_eq!(h.state().dock.heights, [None; N], "as tall as what's in them");
        // The Layers list, dragged taller: the panels below move down.
        drag(&mut h, layers, layers + Vec2::new(0.0, 80.0));
        assert!((edge(&h, "Layers").y - layers.y - 80.0).abs() < 1.5);
        assert!((edge(&h, "Stitch").y - stitch.y - 80.0).abs() < 1.5);
        assert!(h.state().dock.heights[PanelId::Objects.index()].is_some());
        // And shorter than its rows: it scrolls, down to a least height.
        let at = edge(&h, "Layers");
        drag(&mut h, at, at - Vec2::new(0.0, 2000.0));
        assert_eq!(
            h.state().dock.heights[PanelId::Objects.index()],
            Some(PANEL_MIN_H)
        );
        // A panel of settings, dragged shorter, scrolls in what it's given…
        let (top, at) = (edge(&h, "Stitch").y, edge(&h, "Transform"));
        let whole = at.y - top;
        drag(&mut h, at, at - Vec2::new(0.0, 60.0));
        assert!((edge(&h, "Transform").y - top - (whole - 60.0)).abs() < 1.5);
        // …and dragged longer, is no taller than what's in it.
        let at = edge(&h, "Transform");
        drag(&mut h, at, at + Vec2::new(0.0, 600.0));
        assert!((edge(&h, "Transform").y - top - whole).abs() < 1.5);
        // The Stitch panel is held at one height, and takes any: shorter,
        // and taller than what's in it.
        let (top, at) = (edge(&h, "Layers").y, edge(&h, "Stitch"));
        let whole = at.y - top;
        drag(&mut h, at, at - Vec2::new(0.0, 120.0));
        assert!((edge(&h, "Stitch").y - top - (whole - 120.0)).abs() < 1.5);
        let at = edge(&h, "Stitch");
        drag(&mut h, at, at + Vec2::new(0.0, 300.0));
        assert!((edge(&h, "Stitch").y - top - (whole + 180.0)).abs() < 1.5);
        // A double click on an edge: as tall as what's in it again.
        let at = edge(&h, "Layers");
        h.hover_at(at);
        h.run_steps(1);
        for _ in 0..2 {
            for pressed in [true, false] {
                h.event(egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
                h.run_steps(1);
            }
        }
        h.run_steps(3);
        assert_eq!(h.state().dock.heights[PanelId::Objects.index()], None);
        assert!((edge(&h, "Layers").y - layers.y).abs() < 1.5);
    }

    #[test]
    fn a_layout_from_before_the_sequence_panel_has_it_where_layers_is() {
        let file = std::env::temp_dir()
            .join(format!("zigzag-no-sequence-{}.json", std::process::id()));
        std::fs::write(
            &file,
            r#"{"left":true,"right":true,"panels":{"Objects":{"place":"left"},"Agent":{"place":"left"},"Stitch":{"place":"right"}},"order":["Agent","Objects","Stitch","Transform"]}"#,
        )
        .unwrap();
        let d = DockState::load_from(Some(file.clone()));
        let _ = std::fs::remove_file(&file);
        assert_eq!(d.place_of(PanelId::Objects), Place::Left);
        // A tab of Layers, in the dock Layers is in (not the one it would
        // start in): shown, and parted from it, it's there.
        assert_eq!(d.lead_of(PanelId::Sequence), PanelId::Objects);
        assert_eq!(d.place_of(PanelId::Sequence), Place::Left);
    }

    #[test]
    fn the_sequence_tab_is_as_tall_as_the_layers_list_was_made() {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut s = Studio::with_file(Some(path), Some(0));
        s.dock.move_panel(PanelId::Objects, Place::Right, None);
        s.dock.heights[PanelId::Objects.index()] = Some(243.0);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.run_steps(8);
        let edge = |h: &Harness<'_, Studio>, panel: &str| {
            h.get_by_label(&format!("{panel} panel height")).rect()
        };
        let layers = edge(&h, "Layers");
        // The Sequence tab is the same list as it's sewn: the panel stays
        // the height its edge was dragged to (the panels under it don't
        // move), though the list has a bar more for each color block.
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.run_steps(8);
        let sequence = edge(&h, "Sequence");
        assert!(
            (sequence.bottom() - layers.bottom()).abs() < 1.5,
            "{} then {}",
            layers.bottom(),
            sequence.bottom()
        );
    }

    #[test]
    fn a_set_height_holds_low_in_a_dock_and_near_all_of_a_panel_takes_all_of_it() {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut s = Studio::with_file(Some(path), Some(0));
        // The Layers list under the other panels, past the foot of the
        // window (the dock scrolls to it), and set taller than its rows.
        s.dock.move_panel(PanelId::Objects, Place::Right, None);
        s.dock.heights[PanelId::Objects.index()] = Some(243.0);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 940.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.run_steps(8);
        let foot = |h: &Harness<'_, Studio>, panel: &str| {
            h.get_by_label(&format!("{panel} panel height"))
                .rect()
                .bottom()
        };
        let above = *h
            .state()
            .panels_in(Place::Right)
            .iter()
            .rev()
            .nth(1)
            .unwrap();
        let top = foot(&h, above.title());
        assert!(top > 500.0, "low in the dock: {top}");
        assert!(
            (foot(&h, "Layers") - top - HEADER_H - 243.0).abs() < 1.5,
            "{} under {top}",
            foot(&h, "Layers")
        );
        // A panel of settings dragged a little short of all of it: all of
        // it, fitted to what's in it (it doesn't scroll for a few points).
        let panel = h.get_by_label("Transform panel height").rect();
        let at = Pos2::new(panel.center().x, panel.bottom() - 2.0);
        drag(&mut h, at, at - Vec2::new(0.0, 8.0));
        assert_eq!(h.state().dock.heights[PanelId::Transform.index()], None);
        assert!((foot(&h, "Transform") - panel.bottom()).abs() < 1.5);
        // And well short of it: that height, scrolling.
        drag(&mut h, at, at - Vec2::new(0.0, 60.0));
        assert!(h.state().dock.heights[PanelId::Transform.index()].is_some());
        assert!((foot(&h, "Transform") - (panel.bottom() - 60.0)).abs() < 1.5);
        // A height from when there was more in the panel (another
        // selection, another design): no taller than what's in it now.
        h.state_mut().dock.heights[PanelId::Transform.index()] = Some(2000.0);
        h.run_steps(4);
        assert!((foot(&h, "Transform") - panel.bottom()).abs() < 1.5);
    }

    #[test]
    fn the_stitch_panel_is_one_height_whichever_layer_is_selected() {
        use egui_kittest::kittest::NodeT;
        // The badge: a run, a satin and two fills, each with its own
        // settings (a satin's twice as many as a fill's).
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1200.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), Some(0)),
            );
        h.run_steps(6);
        let foot = |h: &Harness<'_, Studio>, panel: &str| {
            h.get_by_label(&format!("{panel} panel height"))
                .rect()
                .bottom()
        };
        let kinds: std::collections::HashSet<Kind> = h
            .state()
            .ed.doc
            .shapes
            .iter()
            .filter_map(|s| s.params.kind)
            .collect();
        assert!(kinds.len() >= 2, "{kinds:?}");
        // (A fill first: the panel is as tall as a fill's settings, once
        // it has laid one's out.)
        let fill = (0..h.state().ed.doc.shapes.len())
            .find(|&i| h.state().ed.doc.shapes[i].params.kind.unwrap_or(Kind::Fill) == Kind::Fill)
            .expect("a fill");
        h.state_mut().select_index(Some(fill));
        h.run_steps(6);
        // All of a fill's settings are in it: nothing to scroll.
        let k = PanelId::Stitch.index();
        let all = h.state().dock_ui.natural[k];
        let held = h.state().dock_ui.stitch_fill_h[h.state().stitch_rows_shown()].expect("measured");
        assert!(all + PANEL_EDGE <= held && held < all + PANEL_EDGE + 2.5, "{all} in {held}");
        let (stitch, under) = (foot(&h, "Stitch"), foot(&h, "Transform"));
        for i in 0..h.state().ed.doc.shapes.len() {
            h.state_mut().select_index(Some(i));
            h.run_steps(4);
            assert!((foot(&h, "Stitch") - stitch).abs() < 0.5, "layer {i}: {} was {stitch}", foot(&h, "Stitch"));
            assert!((foot(&h, "Transform") - under).abs() < 0.5, "layer {i}: {} was {under}", foot(&h, "Transform"));
        }
        // The height it's given is the one it keeps, for every layer.
        // (Given here, not dragged: a drag near all of what's in it for
        // the layer selected takes that, which is another test's.)
        h.state_mut().dock.heights[PanelId::Stitch.index()] = Some(held - 100.0);
        for i in 0..h.state().ed.doc.shapes.len() {
            h.state_mut().select_index(Some(i));
            h.run_steps(4);
            assert!((foot(&h, "Stitch") - (stitch - 100.0)).abs() < 0.5, "layer {i}");
        }
        // A double click on its edge: the height it began with.
        h.state_mut().dock.heights[PanelId::Stitch.index()] = None;
        h.run_steps(4);
        assert!((foot(&h, "Stitch") - stitch).abs() < 0.5);
        // Several stitch types: only as tall as the types and the Sewing
        // under them, nothing cut off or left empty, and back to its height
        // for one of them. (And
        // whatever height it's been given, unless that's shorter.)
        let other = (0..h.state().ed.doc.shapes.len())
            .find(|&i| h.state().ed.doc.shapes[i].params.kind.unwrap_or(Kind::Fill) != Kind::Fill)
            .expect("another type");
        let edge = |h: &Harness<'_, Studio>| {
            let r = h.get_by_label("Stitch panel height").rect();
            Pos2::new(r.center().x, r.bottom() - 2.0)
        };
        let mut fitted = None;
        for given in [None, Some(held + 150.0), Some(held), Some(150.0)] {
            h.state_mut().dock.heights[k] = given;
            h.state_mut().set_selection(&[fill, other]);
            h.run_steps(8);
            let now = foot(&h, "Stitch");
            let want = *fitted.get_or_insert(now);
            if given == Some(150.0) {
                assert!(now < want - 50.0, "as short as it was made: {now}, {want}");
                continue;
            }
            assert!((now - want).abs() < 1.5, "{given:?}: {now}, {want}");
            assert!(now < stitch - 80.0, "{given:?}: {now}, {stitch}");
            let types = h
                .query_all_by_label("Multiple")
                .map(|n| n.rect())
                .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                .expect("what says so");
            let last = h
                .query_all_by_role(egui::accesskit::Role::ComboBox)
                .filter(|n| n.accesskit_node().label().as_deref() == Some("Sewing"))
                .map(|n| n.rect())
                .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                .expect("their Sewing");
            assert!(last.top() > types.bottom(), "{types:?}, {last:?}");
            assert!(now > last.bottom() && now < last.bottom() + 30.0, "{now}: {last:?}");
            // Its edge dragged longer keeps what it's been given.
            let at = edge(&h);
            drag(&mut h, at, at + Vec2::new(0.0, 60.0));
            assert_eq!(h.state().dock.heights[k], given);
            h.state_mut().set_selection(&[fill]);
            h.run_steps(8);
            let want = stitch + given.map_or(0.0, |g| g - held);
            assert!((foot(&h, "Stitch") - want).abs() < 1.5, "{given:?}: {}", foot(&h, "Stitch"));
            let now = h.state().dock_ui.stitch_fill_h[h.state().stitch_rows_shown()];
            assert_eq!(now, Some(held), "a fill's is still a fill's");
        }
        // Made too short for them, and dragged long again: fitted.
        let at = edge(&h);
        drag(&mut h, at, at + Vec2::new(0.0, 400.0));
        assert_eq!(h.state().dock.heights[k], None);
        // The same type, it's the one height again. (Any can be a run.)
        h.state_mut().set_kind_selected(Kind::Run);
        h.run_steps(8);
        assert!((foot(&h, "Stitch") - stitch).abs() < 1.5, "{}", foot(&h, "Stitch"));
        // With nothing selected it's only as tall as its one line.
        h.state_mut().set_selection(&[]);
        h.run_steps(6);
        assert!(foot(&h, "Stitch") < stitch - 200.0);
    }

    #[test]
    fn panel_layout_is_remembered() {
        let file = std::env::temp_dir().join(format!("zigzag-panels-{}.json", std::process::id()));
        let mut d = DockState::load_from(Some(file.clone()));
        assert!(d.visible(PanelId::Lettering) && d.left);
        d.toggle(PanelId::Lettering);
        d.collapsed[PanelId::Document.index()] = true;
        d.left = false;
        d.move_panel(PanelId::Threads, Place::Float, None);
        d.float_at[PanelId::Threads.index()] = Pos2::new(500.0, 200.0);
        d.move_panel(PanelId::Document, Place::Left, Some(PanelId::Objects));
        d.iconic = [false, true];
        d.left = false;
        d.join_tab(PanelId::Transform, PanelId::Stitch);
        assert!(!d.layers_sewing_order);
        d.layers_sewing_order = true;
        assert!((d.sequence_commands, d.layers_commands) == (false, false));
        (d.sequence_commands, d.layers_commands) = (true, false);
        d.heights[PanelId::Objects.index()] = Some(240.0);
        d.save();
        let e = DockState::load_from(Some(file.clone()));
        assert!(e.layers_sewing_order);
        assert!((e.sequence_commands, e.layers_commands) == (true, false));
        assert_eq!(e.heights[PanelId::Objects.index()], Some(240.0));
        assert_eq!(e.heights[PanelId::Stitch.index()], None, "and the rest fit");
        assert_eq!(e.place_of(PanelId::Threads), Place::Float);
        assert_eq!(
            e.float_at[PanelId::Threads.index()],
            Pos2::new(500.0, 200.0)
        );
        assert_eq!(e.place_of(PanelId::Document), Place::Left);
        let at = |p: PanelId| e.order.iter().position(|&q| q == p).unwrap();
        assert!(
            at(PanelId::Document) < at(PanelId::Objects),
            "{:?}",
            e.order
        );
        assert_eq!(e.iconic, [false, true]);
        assert!(!e.visible(PanelId::Lettering));
        assert!(e.collapsed(PanelId::Document));
        assert!(!e.left && e.right);
        assert_eq!(
            e.lead_of(PanelId::Transform),
            PanelId::Stitch,
            "tab groups too"
        );
        assert_eq!(e.active[PanelId::Stitch.index()], Some(PanelId::Transform));
        let _ = std::fs::remove_file(file);
    }

    /// A finger on a touch screen: the touch, and the pointer it stands for.
    fn finger(h: &mut Harness<'_, Studio>, phase: egui::TouchPhase, pos: Pos2) {
        use egui::{Event, TouchDeviceId, TouchId, TouchPhase};
        h.event(Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId(0),
            phase,
            pos,
            force: None,
        });
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        match phase {
            TouchPhase::Start => {
                h.event(Event::PointerMoved(pos));
                h.event(button(true));
            }
            TouchPhase::Move => h.event(Event::PointerMoved(pos)),
            TouchPhase::End | TouchPhase::Cancel => {
                h.event(button(false));
                h.event(Event::PointerGone);
            }
        }
        h.run_steps(1);
    }

    /// A finger drags `by` from `from`, in steps.
    fn finger_drag(h: &mut Harness<'_, Studio>, from: Pos2, by: Vec2) {
        use egui::TouchPhase;
        finger(h, TouchPhase::Start, from);
        for k in 1..=6 {
            finger(h, TouchPhase::Move, from + by * (k as f32 / 6.0));
        }
        finger(h, TouchPhase::End, from + by);
        h.run_steps(2);
    }

    #[test]
    fn a_finger_takes_hold_of_a_docks_edge_a_little_off_it() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 820.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().dock.toggle(PanelId::Agent);
        h.state_mut().ws.view_tools.rulers = true;
        h.run_steps(2);
        let mid = h.state().ws.canvas_rect.center().y;
        // A touch anywhere: from then on it's a touch screen.
        let c = h.state().ws.canvas_rect.center();
        finger_drag(&mut h, c, Vec2::ZERO);
        assert!(touch_screen(&h.ctx));
        // 9 points in from each dock's edge: past egui's 3 for a mouse,
        // inside a finger's 12. (Not out over the canvas, which takes the
        // touches there: it's on top.)
        let canvas = h.state().ws.canvas_rect;
        finger_drag(
            &mut h,
            Pos2::new(canvas.right() + 9.0, mid),
            Vec2::new(-60.0, 0.0),
        );
        // (As with a mouse, the edge goes to where the finger is.)
        let wider = h.state().ws.canvas_rect;
        assert_eq!(
            wider.right(),
            canvas.right() + 9.0 - 60.0,
            "the right dock is wider: {canvas:?} → {wider:?}"
        );
        finger_drag(
            &mut h,
            // The dock now ends at the outside of the left ruler.
            Pos2::new(wider.left() - crate::rulers::STRIP - 9.0, mid),
            Vec2::new(60.0, 0.0),
        );
        let both = h.state().ws.canvas_rect;
        assert_eq!(
            both.left(),
            wider.left() - 9.0 + 60.0,
            "the left dock is wider: {wider:?} → {both:?}"
        );
        assert_eq!(h.state().ed.doc.shapes.len(), 0, "nothing drawn");
    }

    #[test]
    fn a_mouse_keeps_egui_s_narrow_edge() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 820.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        assert!(!touch_screen(&h.ctx), "no grabbers with a mouse");
        let canvas = h.state().ws.canvas_rect;
        let from = Pos2::new(canvas.right() + 9.0, canvas.center().y);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from - Vec2::new(60.0, 0.0));
        h.run_steps(1);
        h.drop_at(from - Vec2::new(60.0, 0.0));
        h.run_steps(2);
        assert_eq!(h.state().ws.canvas_rect, canvas, "9 points off isn't the edge");
    }

    #[test]
    fn every_panel_fits_the_right_dock_at_its_narrowest() {
        use egui_kittest::kittest::NodeT;
        // Each panel alone, with nothing selected and with a fill and a
        // satin selected: nothing in it reaches past the dock's margin.
        // (A dock doesn't widen for what's in it: what didn't fit would be
        // cut off at its edge.)
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let size = Vec2::new(1180.0, 820.0);
        // (And text, whose settings are the Lettering panel's.)
        let mut texts = Studio::with_file(None, None);
        let r = texts.run_mcp_call("add_text", &serde_json::json!({ "text": "CAMP", "size_mm": 15.0 }));
        assert!(!r.is_error);
        let texts = texts.ed.doc.clone();
        for (text, sel) in [(false, None), (false, Some(0)), (false, Some(2)), (false, Some(3)), (true, Some(0))] {
            for only in ALL {
                let mut s = Studio::with_file((!text).then(|| badge.clone()), sel);
                s.prefs.advanced = true;
                if text {
                    s.set_document(texts.clone());
                    s.set_selection(&[0]);
                }
                for p in ALL {
                    s.dock.hidden[p.index()] = p != only;
                }
                let mut h = Harness::builder()
                    .with_size(size)
                    .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
                h.run_steps(3);
                // The dock's edge, dragged as far right as it goes.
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
                let dock = h.state().ws.canvas_rect.max.x;
                // (Nothing to show: no dock.)
                if size.x - dock < 100.0 {
                    continue;
                }
                let most = crate::app::RIGHT_DOCK_NARROWEST + 20.0;
                assert!(size.x - dock < most, "at its narrowest: {}", size.x - dock);
                for n in h.root().query_all(egui_kittest::kittest::by()) {
                    let node = n.accesskit_node();
                    let Some(b) = node.bounding_box() else {
                        continue;
                    };
                    // (A panel's scroll bar is in the margin, where it's meant
                    // to be.)
                    if (b.x0 as f32) < dock
                        || b.y0 < 60.0
                        || b.y0 > 780.0
                        || node.role() == egui::accesskit::Role::ScrollBar
                    {
                        continue;
                    }
                    assert!(
                        b.x1 as f32 <= size.x - 12.0,
                        "{only:?} (selected {sel:?}): {:?} {:?} reaches {:.0}, past the dock's margin",
                        node.role(),
                        node.label(),
                        b.x1
                    );
                }
            }
        }
    }

    #[test]
    fn a_panel_opened_in_a_flyout_shows_all_of_itself() {
        use egui_kittest::kittest::NodeT;
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let flyout = |h: &Harness<'_, Studio>| {
            h.ctx
                .memory(|m| m.area_rect(egui::Id::unique("panel-flyout")))
                .expect("the flyout is open")
        };
        let open = |collapsed: bool| {
            // The right dock as icons, a fill selected (the Stitch panel's
            // settings are long).
            let mut s = Studio::with_file(Some(badge.clone()), Some(3));
            s.dock.iconic = [false, true];
            s.dock.collapsed[PanelId::Stitch.index()] = collapsed;
            let mut h = Harness::builder()
                .with_size(Vec2::new(1180.0, 820.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
            h.run_steps(3);
            panel_button(&h, "Stitch").click();
            h.run_steps(30);
            h
        };
        let full = flyout(&open(false));
        let mut h = open(true);
        let shut = flyout(&h);
        assert!(shut.height() < 40.0, "just its header: {shut:?}");
        // Opened in the flyout: as tall as it is opened in the first place.
        h.get_by_label("Stitch panel").click();
        h.run_steps(30);
        let opened = flyout(&h);
        assert!(full.height() > 200.0, "{full:?}");
        assert_eq!(opened, full, "all of the panel, not a scroll of it");
        let header = h
            .get_by_label("Stitch panel")
            .accesskit_node()
            .bounding_box()
            .unwrap();
        assert!(
            (header.x1 - header.x0) as f32 >= opened.width() - 2.0,
            "the header as wide as the flyout: {header:?} in {opened:?}"
        );
        // And back.
        h.get_by_label("Stitch panel").click();
        h.run_steps(30);
        assert_eq!(flyout(&h), shut);
    }

    #[test]
    fn the_stitch_types_fit_in_one_row_at_the_default_width() {
        use egui_kittest::kittest::NodeT;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 820.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(3);
        let top = |h: &Harness<'_, Studio>, label: &str| {
            h.get_by_label(label)
                .accesskit_node()
                .bounding_box()
                .unwrap()
                .y0
        };
        // (The last ones under "…", which is in the row too.)
        assert_eq!(top(&h, "Fill"), top(&h, "More Stitch Types"), "one row");
        assert!(h.query_by_label("Pattern Fill").is_none());
    }

    #[test]
    fn reset_panels_puts_the_docks_back_to_the_widths_they_start_at() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(3);
        // (The dock starts 8 points past where the canvas ends.)
        let width = |h: &Harness<'_, Studio>| 1400.0 - (h.state().ws.canvas_rect.max.x + 8.0);
        assert!((width(&h) - crate::app::RIGHT_DOCK_START).abs() < 1.5, "{}", width(&h));
        // Its edge dragged: wider, and it stays so.
        // (Beside the Layers list, clear of the foot of any panel: there
        // the few points of a panel's own edge, for its height, are on top.)
        let edge = Pos2::new(h.state().ws.canvas_rect.max.x + 8.0, 150.0);
        drag(&mut h, edge, edge - Vec2::new(60.0, 0.0));
        assert!(width(&h) > crate::app::RIGHT_DOCK_START + 40.0, "{}", width(&h));
        h.state_mut().run_action(crate::commands::Action::ResetPanels);
        h.run_steps(3);
        assert!((width(&h) - crate::app::RIGHT_DOCK_START).abs() < 1.5, "{}", width(&h));
    }

    #[test]
    fn stitch_types_that_dont_fit_are_behind_more() {
        use egui_kittest::kittest::NodeT;
        let mut h = Harness::builder()
            .with_size(Vec2::new(240.0, 200.0))
            .build_ui(|ui| { crate::widgets::stitch_type_guide(ui, true, &mut Vec::new()); });
        h.run_steps(2);
        // One row: the first ones, then "…"; the last ones behind it.
        assert!(h.query_by_label("Pattern Fill").is_none());
        let row = |h: &Harness<'_>, l: &str| h.get_by_label(l).accesskit_node().bounding_box().unwrap().y0;
        assert_eq!(row(&h, "Fill"), row(&h, "More Stitch Types"));
        h.get_by_label("More Stitch Types").click();
        h.run_steps(2);
        assert!(h.query_by_label("Pattern Fill").is_some(), "all of them");
        h.get_by_label("Fewer Stitch Types").click();
        h.run_steps(2);
        assert!(h.query_by_label("Pattern Fill").is_none());
    }

    /// With them all showing, a stitch type dragged along the row moves
    /// there (and the order is every stitch type, kept for the whole app).
    #[test]
    fn a_stitch_type_dragged_along_the_row_moves() {
        let mut order: Vec<Kind> = Vec::new();
        let mut h = Harness::builder()
            .with_size(Vec2::new(600.0, 200.0))
            .build_ui_state(
                |ui, order: &mut Vec<Kind>| {
                    crate::widgets::stitch_type_guide(ui, true, order);
                },
                std::mem::take(&mut order),
            );
        h.run_steps(2);
        let at = |h: &Harness<'_, Vec<Kind>>, l: &str| h.get_by_label(l).rect().center();
        let (from, to) = (at(&h, "Pattern Fill"), at(&h, "Fill") - Vec2::new(10.0, 0.0));
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        for k in 1..=8 {
            h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 8.0)));
            h.run_steps(1);
        }
        h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.run_steps(2);
        let order = h.state();
        assert_eq!(order.first(), Some(&Kind::Motif), "{order:?}");
        assert_eq!(order.len(), crate::widgets::ALL_KINDS.len(), "every stitch type");
        assert!(at(&h, "Pattern Fill").x < at(&h, "Fill").x);
    }

    #[test]
    fn with_auto_adjust_off_every_stitch_type_shows() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(240.0, 200.0))
            .build_ui(|ui| { crate::widgets::stitch_type_guide(ui, false, &mut Vec::new()); });
        h.run_steps(2);
        assert!(h.query_by_label("Pattern Fill").is_some(), "on another row");
        assert!(h.query_by_label("More Stitch Types").is_none());
    }

    #[test]
    fn a_forms_rows_are_one_line_each_in_a_flyout() {
        use egui_kittest::kittest::NodeT;
        // The Stitch panel in a flyout (narrower than the dock), a satin
        // selected: Underlay's checkboxes, too many for a line, are a menu.
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(badge), Some(2));
        s.prefs.advanced = true;
        s.dock.iconic = [false, true];
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(3);
        panel_button(&h, "Stitch").click();
        h.run_steps(3);
        let menu = |value: &str| {
            h.query_all_by_role(egui::accesskit::Role::ComboBox)
                .find(|n| n.accesskit_node().value().as_deref() == Some(value))
                .map(|n| n.rect())
        };
        assert!(h.query_by_label("Center").is_none(), "in the menu");
        let underlay = menu("Automatic").expect("Underlay's menu");
        let pull = h.get_by_role_and_label(egui::accesskit::Role::Slider, "Pull comp.").rect();
        let gap = underlay.top() - pull.bottom();
        assert!((0.0..16.0).contains(&gap), "Underlay just under Pull: {pull:?} {underlay:?}");
        // The Sewing row's Start and End menus, side by side on its line.
        let sewing = |value: &str| {
            h.query_all_by_role(egui::accesskit::Role::ComboBox)
                .find(|n| n.accesskit_node().value().as_deref() == Some(value))
                .and_then(|n| n.accesskit_node().bounding_box())
                .unwrap_or_else(|| panic!("{value}"))
        };
        let (start, end) = (sewing("Start"), sewing("End"));
        let mid = |r: egui::accesskit::Rect| (r.y0 + r.y1) / 2.0;
        assert!(
            (mid(start) - mid(end)).abs() < 1.0 && end.x0 > start.x1,
            "Start, then End beside it: {start:?} {end:?}"
        );
    }

    #[test]
    fn a_window_s_panel_scrolls_under_its_header() {
        use egui_kittest::kittest::NodeT;
        // A short window: the Stitch panel's settings, in a flyout, are
        // taller than the room for them.
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(badge), Some(2));
        s.prefs.advanced = true;
        s.dock.iconic = [false, true];
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 600.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(3);
        panel_button(&h, "Stitch").click();
        h.run_steps(4);
        let at = |h: &Harness<'_, Studio>, label: &str| {
            h.get_by_label(label)
                .accesskit_node()
                .bounding_box()
                .unwrap()
        };
        let flyout = h
            .ctx
            .memory(|m| m.area_rect(egui::Id::unique("panel-flyout")))
            .unwrap();
        let header = at(&h, "Stitch panel");
        let last = at(&h, "Reset to Defaults");
        assert!(
            last.y0 as f32 > flyout.bottom(),
            "the settings run on past the flyout: {last:?} {flyout:?}"
        );
        // Scrolled to the end: the header is where it was, the end in sight.
        h.get_by_label("Reset to Defaults").scroll_to_me();
        h.run_steps(4);
        assert_eq!(at(&h, "Stitch panel"), header, "the header stays put");
        let last = at(&h, "Reset to Defaults");
        assert!(
            (last.y1 as f32) <= flyout.bottom() && last.y0 > header.y1,
            "the end shows under the header: {last:?} {flyout:?}"
        );
    }

    /// Text selected, Lettering's above the other panels but for Layers at
    /// the top, which doesn't move: as panels, and as icons.
    #[test]
    fn lettering_opens_under_layers() {
        use PanelId::{Lettering, Objects, Sequence, Stitch};
        let mut h = harness();
        let spec = zigzag::document::TextSpec { text: "HI".into(), ..Default::default() };
        let text = h.state_mut().add_lettering(&spec, (0.0, 0.0)).unwrap();
        h.state_mut().set_selection(&[]);
        h.run_steps(4);
        let top = |h: &Harness<'_, Studio>, n: usize| -> Vec<PanelId> {
            h.state().panels_in(Place::Right).into_iter().take(n).collect()
        };
        assert_eq!(top(&h, 2), [Objects, Stitch]);
        // (By the group's height handle: Layers and its tab have one.)
        let foot = |h: &Harness<'_, Studio>, title: &str| {
            h.get_by_label(&format!("{title} panel height")).rect().bottom()
        };
        // (Sequence is the tab in front, at first.)
        let tab = |h: &Harness<'_, Studio>| h.get_by_label("Sequence panel").rect().top();
        let layers = tab(&h);
        h.state_mut().set_selection(&[text]);
        h.run_steps(8);
        assert_eq!(top(&h, 3), [Objects, Lettering, Stitch]);
        assert_eq!(tab(&h), layers, "it didn't move");
        let feet = ["Sequence", "Lettering", "Stitch"].map(|p| foot(&h, p));
        assert!(feet[0] < feet[1] && feet[1] < feet[2], "{feet:?}");
        assert_eq!(
            h.state().panels_flat_in(Place::Right)[..3],
            [Objects, Sequence, Lettering],
            "the icons too"
        );
        // Layers as Sequence's tab is there as well.
        let dock = &mut h.state_mut().dock;
        dock.tab_of[Sequence.index()] = None;
        dock.tab_of[Objects.index()] = Some(Sequence);
        dock.order = vec![Sequence];
        dock.order.extend(ALL.into_iter().filter(|&p| p != Sequence));
        assert_eq!(top(&h, 3), [Sequence, Lettering, Stitch]);
        // With Layers not at the top, or not there, Lettering's first.
        let dock = &mut h.state_mut().dock;
        dock.tab_of = [None; N];
        dock.tab_of[Sequence.index()] = Some(Objects);
        dock.order = vec![Stitch];
        dock.order.extend(ALL.into_iter().filter(|&p| p != Stitch));
        assert_eq!(top(&h, 3), [Lettering, Stitch, Objects]);
        let dock = &mut h.state_mut().dock;
        dock.order = ALL.to_vec();
        dock.hidden[Objects.index()] = true;
        dock.hidden[Sequence.index()] = true;
        assert_eq!(top(&h, 2), [Lettering, Stitch]);
        // Put above Layers, it stays there.
        let dock = &mut h.state_mut().dock;
        dock.hidden[Objects.index()] = false;
        dock.order = vec![Lettering];
        dock.order.extend(ALL.into_iter().filter(|&p| p != Lettering));
        assert_eq!(top(&h, 2), [Lettering, Objects]);
    }

    /// Reset Panels brings the others back, and leaves the Agent panel
    /// open or closed, as it was.
    #[test]
    fn reset_panels_leaves_the_agent_open_or_closed() {
        for hidden in [true, false] {
            let mut d = DockState::default();
            d.hidden[PanelId::Agent.index()] = hidden;
            d.hidden[PanelId::Stitch.index()] = true;
            d.place[PanelId::Agent.index()] = Place::Right;
            d.reset_layout();
            assert_eq!(d.hidden[PanelId::Agent.index()], hidden);
            assert_eq!(d.place_of(PanelId::Agent), default_place(PanelId::Agent));
            assert!(!d.hidden[PanelId::Stitch.index()]);
        }
    }

    /// In the Compact layout, a panel floating or opened from its icon is
    /// as narrow as the dock's, its settings one line each and fitted.
    #[test]
    fn a_panel_out_of_the_docks_is_compact_too() {
        use egui_kittest::kittest::NodeT;
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        for (id, title) in [
            (PanelId::Stitch, "Stitch"),
            (PanelId::Objects, "Layers"),
            (PanelId::Transform, "Transform"),
            (PanelId::Document, "Document"),
            (PanelId::Threads, "Threads"),
        ] {
            for flyout in [false, true] {
                let mut widths = Vec::new();
                for compact in [false, true] {
                    let mut s = Studio::with_file(Some(badge.clone()), Some(1));
                    s.prefs.compact = compact;
                    s.dock.tab_of = [None; N];
                    if flyout {
                        s.dock.iconic = [false, true];
                        s.dock.place[id.index()] = Place::Right;
                    } else {
                        s.dock.place[id.index()] = Place::Float;
                    }
                    let mut h = Harness::builder()
                        .with_size(Vec2::new(1180.0, 900.0))
                        .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
                    h.run_steps(3);
                    if flyout {
                        h.state_mut().dock_ui.flyout = Some(id);
                    }
                    h.run_steps(6);
                    let b = h
                        .query_all_by_label(&format!("{title} panel"))
                        .next()
                        .unwrap_or_else(|| panic!("no {title}"))
                        .accesskit_node()
                        .bounding_box()
                        .unwrap();
                    widths.push((b.x1 - b.x0) as f32);
                }
                let most = crate::app::RIGHT_DOCK_NARROWEST + 2.0;
                assert!(widths[0] > 250.0 && widths[1] <= most, "{title}, {flyout}: {widths:?}");
            }
        }
        // A float's settings are the narrow dock's: numbers as text, no mm.
        let mut s = Studio::with_file(Some(badge), Some(1));
        s.prefs.compact = true;
        s.dock.place[PanelId::Stitch.index()] = Place::Float;
        assert_eq!(s.window_w(PanelId::Agent), float_w(PanelId::Agent));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1180.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(8);
        let with_unit = h
            .query_all_by_role(egui::accesskit::Role::SpinButton)
            .filter(|n| n.rect().left() < h.state().ws.canvas_rect.max.x)
            .filter_map(|n| n.accesskit_node().value())
            .filter(|v| v.ends_with(" mm"))
            .count();
        assert_eq!(with_unit, 0);
    }

    /// Transform's reference point is always on X and Y's line, and the
    /// lock on W and H's, whatever the dock's width, the unit and the
    /// numbers: none over another or past the panel's edge, and lined up
    /// above each other. As one's typed in, too.
    #[test]
    fn the_hoop_and_flip_actions_have_distinct_rows() {
        let mut h = compact_harness(PanelId::Transform, three_squares());
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(8);
        let dock = h.state().ws.canvas_rect.right();
        let row = |label: &str| h.query_all_by_label(label)
            .find(|n| n.rect().left() > dock).map(|n| n.rect().center().y);
        assert_eq!(row("Duplicate"), None);
        assert_eq!(row("Flip Horizontal"), row("Flip Vertical"));
        assert_eq!(row("Center in Hoop"), row("Fit to Hoop"));
        assert!((row("Flip Horizontal").unwrap() - row("Fit to Hoop").unwrap()).abs() > 10.);
    }

    #[test]
    fn transform_s_icons_are_never_on_a_line_of_their_own() {
        use crate::units::Unit;
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let doc = |x: i32, y: i32, w: i32, h: i32| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
                <rect id="one" x="{x}" y="{y}" width="{w}" height="{h}" fill="#c00000"/></svg>"##
            );
            zigzag::document::Document::from_svg(&svg, "t", None).unwrap()
        };
        // (The first as reported; the others as long as they come.)
        let was = crate::units::current();
        for (unit, at) in [
            (Unit::Mm, (8, 8, 84, 84)),
            (Unit::Mm, (-425, -425, 123, 234)),
            (Unit::In, (-425, -425, 123, 234)),
        ] {
            for compact in [false, true] {
                let mut h = compact_harness(PanelId::Transform, doc(at.0, at.1, at.2, at.3));
                h.state_mut().prefs.compact = compact;
                h.state_mut().dock.units = unit;
                crate::units::set_current(unit);
                h.state_mut().set_selection(&[0]);
                h.run_steps(10);
                let check = |h: &Harness<'_, Studio>, typing: bool| {
                    let dock = h.state().ws.canvas_rect.max.x;
                    let what = format!("{unit:?} {at:?}, {} wide, typing {typing}", 968.0 - dock);
                    let place = |name: &str, role: Option<Role>| {
                        h.query_all_by_label(name)
                            .filter(|n| role.is_none_or(|r| n.accesskit_node().role() == r))
                            .map(|n| n.rect())
                            .find(|r| r.left() > dock)
                            .unwrap_or_else(|| panic!("{what}: no {name}"))
                    };
                    let spin = Some(Role::SpinButton);
                    let lines =
                        [("X", "Y", "Reference point"), ("W", "H", "Keep proportions")];
                    let mut columns = Vec::new();
                    for (first, second, icon) in lines {
                        let (b, icon) = (place(second, spin), place(icon, None));
                        assert!((b.center().y - icon.center().y).abs() < 2.5, "{what}: {b:?} {icon:?}");
                        assert!(b.right() <= icon.left() + 0.5, "{what}: {b:?} {icon:?}");
                        assert!(icon.right() <= 956.5, "{what}: {icon:?}");
                        let a = place(first, spin);
                        assert!((a.center().y - b.center().y).abs() < 2.5, "{what}");
                        assert!(a.right() <= b.left() + 0.5, "{what}: {a:?} {b:?}");
                        columns.push((b.left(), icon.left()));
                        // (The row's label, where it has one.)
                        let label = if first == "X" { "Position" } else { "Size" };
                        let label = h
                            .query_all_by_role(Role::Label)
                            .filter(|n| n.accesskit_node().value().as_deref() == Some(label))
                            .map(|n| n.rect())
                            .find(|r| r.left() > dock);
                        if let Some(l) = label {
                            assert!((l.center().y - b.center().y).abs() < 1.5, "{what}: {l:?} {b:?}");
                        }
                    }
                    // (Rotate's angle is level with its arrows as well.)
                    let angle = place("Rotation angle", spin).center().y;
                    let arrow = place("Rotate Left 90°", None).center().y;
                    assert!((angle - arrow).abs() < 1.5, "{what}: {angle} {arrow}");
                    assert!((columns[0].0 - columns[1].0).abs() < 1.0, "{what}: {columns:?}");
                    assert!((columns[0].1 - columns[1].1).abs() < 1.0, "{what}: {columns:?}");
                };
                // (As the dock starts, there's room for the unit.)
                if !compact && unit == Unit::Mm && at.0 == 8 {
                    let w = h
                        .query_all_by_label("W")
                        .filter_map(|n| n.accesskit_node().value())
                        .next()
                        .unwrap();
                    assert_eq!(w, "W 84.0 mm");
                }
                // From as wide as the dock goes to as narrow.
                let edge = |h: &Harness<'_, Studio>| Pos2::new(h.state().ws.canvas_rect.max.x + 1.0, 400.0);
                let at_edge = edge(&h);
                drag(&mut h, at_edge, at_edge - Vec2::new(400.0, 0.0));
                h.run_steps(4);
                let widest = 968.0 - h.state().ws.canvas_rect.max.x;
                assert!(widest > 400.0, "{widest}");
                // (One drag, 3 points at a time, each as it's drawn.)
                let mut widths = std::collections::BTreeSet::new();
                let mut to = edge(&h);
                h.hover_at(to);
                h.run_steps(2);
                h.drag_at(to);
                h.run_steps(2);
                for _ in 0..110 {
                    to.x += 3.0;
                    h.hover_at(to);
                    h.run_steps(3);
                    check(&h, false);
                    widths.insert((968.0 - h.state().ws.canvas_rect.max.x) as i32);
                }
                h.drop_at(to);
                h.run_steps(4);
                check(&h, false);
                let narrowest = *widths.first().unwrap();
                assert!(narrowest < 205 && widths.len() > 60, "{widths:?}");
                // X being typed in, with more than fits, at a few widths.
                for out in [0.0, 60.0, 50.0, 60.0] {
                    if out > 0.0 {
                        let at_edge = edge(&h);
                        drag(&mut h, at_edge, at_edge - Vec2::new(out, 0.0));
                    }
                    h.run_steps(3);
                    let dock = h.state().ws.canvas_rect.max.x;
                    let x = h
                        .query_all_by_label("X")
                        .filter(|n| n.accesskit_node().role() == Role::SpinButton)
                        .map(|n| n.rect().center())
                        .find(|c| c.x > dock)
                        .unwrap();
                    drag(&mut h, x, x);
                    h.event(egui::Event::Text("-123.456789".into()));
                    h.run_steps(3);
                    check(&h, true);
                    // (Which lets go of the object too.)
                    h.key_press(egui::Key::Escape);
                    h.run_steps(4);
                    h.state_mut().set_selection(&[0]);
                    h.run_steps(6);
                    check(&h, false);
                }
            }
        }
        crate::units::set_current(was);
    }

    #[test]
    fn transform_s_rows_stay_on_one_line_in_a_window() {
        use egui_kittest::kittest::NodeT;
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        for flyout in [false, true] {
            let mut s = Studio::with_file(Some(badge.clone()), Some(0));
            if flyout {
                s.dock.iconic = [false, true];
            } else {
                s.dock.place[PanelId::Transform.index()] = Place::Float;
            }
            let mut h = Harness::builder()
                .with_size(Vec2::new(1180.0, 900.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
            h.run_steps(3);
            if flyout {
                h.get_by_label("Transform").click();
            }
            h.run_steps(4);
            let mid = |label: &str| {
                let b = h
                    .get_by_label(label)
                    .accesskit_node()
                    .bounding_box()
                    .unwrap();
                (b.y0 + b.y1) / 2.0
            };
            for (field, beside) in [("Y", "Reference point"), ("H", "Keep proportions")] {
                assert!(
                    (mid(field) - mid(beside)).abs() < 4.0,
                    "{beside} beside {field} (flyout {flyout})"
                );
            }
        }
    }

    // (The agent's stand-in is a shell script.)
    #[cfg(unix)]
    #[test]
    fn issues_go_to_the_agent_to_fix_when_there_is_one() {
        use crate::agent::{AgentKind, Entry};
        let _env = crate::agent::AGENT_ENV
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut h = harness();
        // A problem: the sun as satin, too wide for it.
        h.state_mut().run_tool(
            "set_object",
            &serde_json::json!({ "object": "sun", "kind": "satin" }),
        );
        h.run_steps(3);
        assert!(!h.state().ed.issues.is_empty());
        h.state_mut()
            .run_action(crate::commands::Action::ShowIssues);
        h.run_steps(3);
        // No MCP server for an agent to work through: no Ask. (Nor Fix:
        // a satin too wide is split already, nothing with a sure fix.)
        assert!(h.state().mcp.is_none());
        assert!(h.query_by_label("Fix All").is_none(), "nothing ZigZag fixes by itself");
        assert!(
            h.query_by_label(&format!("Ask {}", AgentKind::Claude.name())).is_none(),
            "no agent to fix them"
        );
        // An agent (a stand-in that answers and stops) and the server.
        let dir = std::env::temp_dir().join(format!("tl-fix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("claude");
        std::fs::write(
            &fake,
            "#!/bin/sh\ncat >/dev/null\necho '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"duration_ms\":1}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        unsafe { std::env::set_var("ZIGZAG_CLAUDE", &fake) };
        {
            let s = h.state_mut();
            s.mcp = Some(
                crate::mcp::start(0, crate::tools::tool_specs(), String::new(), || {}).unwrap(),
            );
            s.agent.kind = AgentKind::Claude;
            s.agent.found = [Some(Some(fake.clone())), Some(Some(fake.clone())), Some(Some(fake.clone()))];
            s.agent.prompt = "half a thought".into();
            s.set_selection(&[]);
            // A note pinned on the canvas, not yet sent.
            s.add_note(zigzag::geom::P::new(0.0, 0.0), None);
            s.review.notes[0].text = "longer rays".into();
        }
        h.run_steps(2);
        // (Fix is ZigZag's own; Ask, beside it, the agent's.)
        h.get_all_by_label(&format!("Ask {}", AgentKind::Claude.name())).next().unwrap().click();
        h.run_steps(2);
        let sent = h
            .state()
            .agent
            .log
            .iter()
            .find_map(|e| match e {
                Entry::You(t) => Some(t.clone()),
                _ => None,
            })
            .expect("a message to the agent");
        assert!(sent.starts_with("Fix these problems"), "{sent}");
        assert!(sent.contains("1. sun: "), "{sent}");
        let sun = h.state().ed.names.iter().position(|n| n == "sun").unwrap();
        assert_eq!(h.state().sel_indices(), vec![sun], "what it starts on");
        assert_eq!(h.state().agent.prompt, "half a thought", "the draft kept");
        let tab = h.state().session.rec;
        assert_eq!(h.state().review.pending(tab), 1, "the note isn't sent");
        assert!(!sent.contains("longer rays"), "{sent}");
        unsafe { std::env::remove_var("ZIGZAG_CLAUDE") };
        assert!(h.state().agent_showing(), "the conversation in view");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A slider let go at its default unsets the value. In a group that
    /// has settings the default is said outright instead: unset, the
    /// object would take the group's value when the file is opened again.
    #[test]
    fn a_slider_reset_in_a_group_stays_reset_on_reopening() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <g id="L01-ground_fill_a=-45_s=0.6">
                <rect id="one_fill_a=-45_s=0.6" x="5" y="5" width="15" height="15" fill="#c00000"/>
            </g>
            <rect id="two" x="25" y="5" width="15" height="15" fill="#00a000"/>
        </svg>"##;
        let read = |xml: &str| zigzag::document::Document::from_svg(xml, "t", None).unwrap();
        let mut h = compact_harness(PanelId::Stitch, read(svg));
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.run_steps(10);
        let f = h.state().ed.doc.settings.fabric();
        let usual = f.fill_spacing;
        for (name, t) in [("Spacing", (usual - 0.15) / (0.8 - 0.15)), ("Angle", 0.5)] {
            let home = on_bar(&h, name, t);
            drag(&mut h, home + Vec2::new(30.0, 0.0), home);
            h.run_steps(10);
        }
        let p = h.state().ed.doc.shapes[0].params.clone();
        let shown = (p.fill_angle(), p.fill_spacing(&f));
        assert_eq!(shown, (0.0, usual), "both back at their defaults");
        let xml = h.state().ed.doc.to_svg().unwrap();
        let again = read(&xml);
        let q = &again.shapes[0].params;
        assert_eq!((q.fill_angle(), q.fill_spacing(&f)), shown, "reopened as it was saved");
    }

    /// A double-click on a slider is one change to undo, back to what it was.
    #[test]
    fn a_double_click_reset_is_one_undo_step() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().prefs.compact = false;
        h.state_mut().ed.doc.shapes[0].params.angle = Some(50.0);
        // (As the design was opened: not an edit to undo.)
        h.state_mut().ed.stable.shapes[0].params.angle = Some(50.0);
        h.state_mut().set_selection(&[0]);
        h.run_steps(10);
        let undo = h.state().ed.undo.len();
        // (Away from the handle, as a person aiming at the bar would.)
        let at = on_bar(&h, "Angle", 0.2);
        h.hover_at(at);
        h.run_steps(2);
        for pressed in [true, false, true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
            h.run_steps(1);
        }
        h.run_steps(10);
        assert_eq!(h.state().ed.doc.shapes[0].params.angle, None);
        let steps = h.state().ed.undo.len() - undo;
        h.state_mut().run_action(crate::commands::Action::Undo);
        h.run_steps(5);
        let back = h.state().ed.doc.shapes[0].params.angle;
        assert_eq!((steps, back), (1, Some(50.0)));
    }

    /// A slider that can't be set isn't reset by a double-click either.
    #[test]
    fn a_disabled_slider_isnt_reset_by_a_double_click() {
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(320.0, 100.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, v: &mut Option<f64>| {
                    ui.add_enabled_ui(false, |ui| {
                        theme::form(ui, "default-test", |f| {
                            value_row(f, "Spacing", v, 0.4, 0.1..=1.0, " mm", 0.01, "");
                        });
                    });
                },
                Some(0.7),
            );
        h.run_steps(3);
        let at = on_bar(&h, "Spacing", 0.8);
        h.hover_at(at);
        h.run_steps(1);
        for pressed in [true, false, true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        h.run_steps(3);
        assert_eq!(*h.state(), Some(0.7));
    }



    /// A Pattern Fill's Size bar dragged slowly follows the pointer: it has
    /// no default to catch at (the size it has would be one that follows
    /// the handle).
    #[test]
    fn a_motifs_size_bar_follows_a_slow_drag() {
        let mut h = compact_harness(PanelId::Stitch, three_squares());
        h.state_mut().prefs.compact = false;
        h.state_mut().set_selection(&[0]);
        h.state_mut().set_kind_selected(Kind::Motif);
        h.run_steps(10);
        let size = |h: &Harness<'_, Studio>| {
            let lines = h.state().ed.doc.shapes[0].params.motif.clone().unwrap_or_default();
            let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
            for &(x, y) in lines.iter().flatten() {
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
            (hi.0 - lo.0).max(hi.1 - lo.1)
        };
        let start = size(&h);
        let from = on_bar(&h, "Size", (start - 1.0) / 29.0);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        let mut seen = vec![start];
        for px in 1..=16 {
            h.hover_at(from + Vec2::new(px as f32, 0.0));
            h.run_steps(1);
            seen.push(size(&h));
        }
        h.drop_at(from + Vec2::new(16.0, 0.0));
        h.run_steps(3);
        let moves = seen.windows(2).filter(|w| (w[1] - w[0]).abs() > 1e-6).count();
        let biggest = seen.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
        eprintln!("sizes a point at a time: {seen:.2?}; {moves} moves in 16 points, biggest {biggest:.2} mm; ends {:.2}", size(&h));
        assert!(moves >= 10 && biggest < 0.6, "{moves} moves, biggest jump {biggest:.2} mm");
    }
}

/// What a menu of checkboxes says is on: their names, or none.
fn listed<'a>(on: impl Iterator<Item = &'a str>) -> String {
    let on: Vec<&str> = on.collect();
    if on.is_empty() { tr("None").to_string() } else { on.join(", ") }
}

/// A name without what's said after it: "Standard" of "Standard (twill,
/// denim, patches)", "100 × 100 mm" of "100 × 100 mm · Skitch / PE".
fn before_note(name: &str) -> &str {
    name.split(['(', '（', '·']).next().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(name)
}

/// Center both marks in the button, independent of the font's baseline.
fn thread_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let mark = egui::Atom::paint([8., 15.], move |ui, args| {
        icons::paint(ui.painter(), args.rect, icon, args.fallback_text_color);
    });
    let r = ui.add(egui::Button::new(mark).small());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    r
}

/// See [`Studio::satin_said`].
struct SatinSaid {
    uid: usize,
    /// It's sewn as a fill, and why. Empty when it isn't.
    filled: String,
    /// It's sewn in rows that turn with it: wider than a satin stitch goes.
    rows: Option<String>,
    /// Whether it can be drawn in to a satin stitch's width.
    narrows: bool,
}

impl SatinSaid {
    fn any(&self) -> bool {
        !self.filled.is_empty() || self.rows.is_some()
    }

    /// Say it. Whether Narrow to Satin Width was clicked, the way to a
    /// stitch right across it.
    fn show(&self, ui: &mut egui::Ui) -> bool {
        use zigzag::checks::{SAID_FILLED, SAID_ROWS};
        let p = pal_ui(ui);
        if !self.filled.is_empty() {
            theme::callout_brief(ui, (self.uid, SAID_FILLED), p.warning, Icon::Warning, &self.filled);
        }
        let Some(rows) = &self.rows else { return false };
        theme::callout_brief(ui, (self.uid, SAID_ROWS), p.secondary, Icon::Info, rows);
        self.narrows
            && ui
                .add(egui::Button::new(tr("Narrow to Satin Width")).small())
                .on_hover_text(tr!(
                    "Draw it in to {width} where it's wider, so one stitch goes right across it",
                    width = crate::units::fmt_mm(zigzag::stitch::satin::AUTO_MAX_WIDTH / 10.0)
                ))
                .clicked()
    }
}

/// Only filled satins that can switch between a column and a border
/// have a Shape selector. Its details follow the selected shape. `fixed`:
/// it's a column, by its own stitch directions, and the rows are dimmed.
fn satin_shape_rows(
    fm: &mut Form,
    pr: &mut Params,
    mixed: &Mixed,
    id: egui::Id,
    default_width: f64,
    (show_brushes, fixed): (bool, bool),
) {
    let overlap = !pr.is_border()
        && !mixed.has(Setting::Border)
        && (pr.satin_overlap() || mixed.has(Setting::Overlap));
    let details = if mixed.has(Setting::Border) || overlap {
        None
    } else if pr.is_border() {
        Some(
            pr.width.is_some()
                || pr.satin_position.is_some()
                || pr.satin_brush.unwrap_or_default() != Default::default()
                || mixed.has(Setting::Brush)
                || mixed.has(Setting::BrushAngle)
                || mixed.has(Setting::Width)
                || mixed.has(Setting::Position),
        )
    } else {
        Some(!pr.satin_cut() || mixed.has(Setting::Corners))
    };
    let (_, open) = fm.disclosure_row(tr("Shape"), id, details, None, |ui, _| {
        let width = theme::length_slider_width(ui);
        ui.scope(|ui| {
            ui.set_width(width);
            if fixed {
                ui.disable();
            }
            let mut border = pr.is_border();
            if mixed_choice(mixed, Setting::Border, |many| {
                theme::segmented_of(
                    ui,
                    "satin-shape",
                    &mut border,
                    &[(false, tr("Column")), (true, tr("Border"))],
                    many,
                )
            }) {
                pr.border = border.then_some(true);
            }
        });
    });
    // (Overlapping strokes aren't offered: they leave more letters
    // with seams and satin piled three deep than columns do. An
    // object that has them can be put back.)
    if overlap {
        fm.row(trc("satin", "Columns"), |ui, _| {
            let mut overlap = pr.satin_overlap();
            let r = ui.scope(|ui| {
                mixed_choice(mixed, Setting::Overlap, |many| {
                    theme::segmented_of(
                        ui,
                        "satin-columns",
                        &mut overlap,
                        &[(false, tr("Strokes")), (true, tr("Overlapping"))],
                        many,
                    )
                })
            });
            r.response.on_hover_text(tr("This text is set to overlapping strokes, which are no longer offered: they leave more seams and piled satin than columns. Strokes puts it back."));
            if r.inner {
                pr.overlap = overlap.then_some(true);
            }
        });
    }
    if open {
        fm.details(id, |fm| satin_shape_controls(fm, pr, mixed, default_width, (show_brushes, fixed)));
    }
}

/// A satin line's brush, and the angle a flat or an oval one is held at.
fn satin_brush_rows(fm: &mut Form, pr: &mut Params, mixed: &Mixed, show_menu: bool) {
    fm.row(trc("tool", "Brush"), |ui, lid| {
        use zigzag::editor::tools::brush::brush_name;
        use zigzag::stitch::satin::SatinBrush;
        let many = mixed.has(Setting::Brush);
        let nib = pr.satin_brush.unwrap_or_default();
        let label = if many { theme::MIXED } else { brush_name(nib) };
        let menu = egui::ComboBox::from_id_salt("satin-brush");
        let compact = theme::length_slider_width(ui) < 100.;
        let icon = egui::Atom::paint([16., 16.], move |ui, args| {
            crate::flyout::RowIcon::Brush(nib).paint(ui.painter(), args.rect, args.fallback_text_color);
        });
        let items = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for brush in SatinBrush::ALL {
                let icon = crate::flyout::RowIcon::Brush(brush);
                if crate::flyout::menu_row(
                    ui,
                    icon,
                    brush_name(brush),
                    "",
                    !many && nib == brush,
                    true,
                )
                .clicked()
                {
                    // (Another brush is held its own
                    // way to begin with.)
                    if many || nib != brush {
                        pr.satin_brush_turn = None;
                    }
                    pr.satin_brush = Some(brush);
                    mixed.set(Setting::Brush, true);
                    ui.close();
                }
            }
        };
        let shown = if compact {
            // Fit the nib and arrow. Keep the name for hover and assistive tools.
            ui.spacing_mut().button_padding.x = 5.;
            ui.spacing_mut().icon_width = 10.;
            let menu = if many { menu.selected_text(label) } else { menu.selected_text(icon) };
            let shown = menu.width(40.).show_ui(ui, items);
            theme::name_menu(shown.response.clone(), trc("tool", "Brush"), label);
            shown
        } else {
            ui.spacing_mut().button_padding.x = 6.;
            let menu = if many { menu.selected_text(label) } else { menu.selected_text((icon, label)) };
            stitch_menu(ui, lid, menu, label, items)
        };
        if show_menu {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&shown.response));
        }
    });
    // A flat or an oval brush has an edge to hold: a
    // calligraphy pen's angle.
    let edged = pr.satin_brush.filter(|b| b.axis().is_some() && !mixed.has(Setting::Brush));
    if let Some(brush) = edged {
        let own = brush.angle(0.0).unwrap_or(0.0);
        let was = pr.satin_brush_turn.and_then(|t| brush.angle(t));
        let mut angle = was;
        set_row(
            fm,
            mixed,
            Setting::BrushAngle,
            tr("Angle"),
            &mut angle,
            own,
            0.0..=179.0,
            "°",
            1.0,
            zigzag::editor::tools::brush::angle_tip(),
        );
        if angle != was {
            pr.set_satin_brush_angle(angle);
        }
    }
}

fn satin_shape_controls(
    fm: &mut Form,
    pr: &mut Params,
    mixed: &Mixed,
    default_width: f64,
    (show_brushes, fixed): (bool, bool),
) {
    if pr.is_border() {
        satin_brush_rows(fm, pr, mixed, show_brushes);
        satin_dimensions(fm, pr, mixed, default_width, true);
        return;
    }
    // How a filled satin's strokes meet: cut, corners squared, one
    // stroke run on and the other ended against it (the default);
    // or mitred, each stroke a column (its chordal axis), where
    // that sews cleanly (Auto) or everywhere.
    fm.row(tr("Corners"), |ui, _| {
        // (0 Auto, 1 Mitred, 2 Cut.)
        let mut how: u8 = if pr.satin_cut() {
            2
        } else if pr.satin_mitred() {
            1
        } else {
            0
        };
        let r = ui.scope(|ui| {
            if fixed {
                ui.disable();
            }
            mixed_choice(mixed, Setting::Corners, |many| {
                theme::segmented_of(
                    ui,
                    "satin-corners",
                    &mut how,
                    &[
                        (0, tr("Auto")),
                        (1, trc("corners", "Mitred")),
                        (2, trc("corners", "Cut")),
                    ],
                    many,
                )
            })
        });
        r.response.on_hover_text(tr("Mitred: each stroke of a letter is its own column, and where two meet at a corner both end on the line between them. Cut: the shape is cut into columns where its strokes part, corners squared, one stroke running on and the other ending against it. Auto: mitred, unless a corner is too sharp for a mitre to sew cleanly (the point of a V) or a join can't be read clearly, when it's cut. Cut is the default."));
        if r.inner {
            // (Cut, the default, is nothing set.)
            pr.cut = (how != 2).then_some(false);
            pr.mitred = (how == 1).then_some(true);
        }
    });
}

fn satin_dimensions(
    fm: &mut Form,
    pr: &mut Params,
    mixed: &Mixed,
    default_width: f64,
    on_its_line: bool,
) {
    set_row(
        fm,
        mixed,
        Setting::Width,
        tr("Width"),
        &mut pr.width,
        default_width,
        0.6..=10.0,
        " mm",
        0.1,
        "",
    );
    if on_its_line {
        set_row(
            fm,
            mixed,
            Setting::Position,
            tr("Position"),
            &mut pr.satin_position,
            zigzag::params::defaults::SATIN_POSITION_PCT,
            0.0..=100.0,
            " %",
            1.0,
            tr("Where the satin sits on the edge: 0 all outside, 50 centered, 100 all inside. On an open line, 100 is left of the way it was drawn"),
        );
    }
}

/// Mirror the arrow and the starting point together. The accessible
/// labels stay the same in a compact dock and a full-width one.
fn ripple_direction(ui: &mut egui::Ui, reverse: &mut bool, mixed: bool) -> bool {
    let p = theme::pal_ui(ui);
    let size = Vec2::new(76.0_f32.min(ui.available_width()), 24.);
    let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(bar, 6., p.control);
    for (back, label) in [(false, tr("Forward")), (true, tr("Reverse"))] {
        let sign = if back { -1. } else { 1. };
        let center = bar.center() - Vec2::new(sign * bar.width() * 0.25, 0.);
        let rect = Rect::from_center_size(center, Vec2::new(bar.width() * 0.5, bar.height()));
        let response = ui.interact(rect, ui.scope_id().with(("ripple-direction", back)), Sense::click())
            .on_hover_text(label);
        let active = !mixed && *reverse == back;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), active, label));
        if active || response.hovered() {
            let fill = if !active { p.hover } else if p.dark { Color32::from_gray(99) } else { Color32::WHITE };
            ui.painter().rect_filled(rect.shrink(2.), 4., fill);
        }
        let ink = if active { p.text } else { p.secondary };
        let dx = Vec2::new(7. * sign, 0.);
        ui.painter().circle_filled(center - dx, 1.9, ink);
        ui.painter().line_segment([center - dx, center + dx], Stroke::new(1.45, ink));
        for dy in [-4., 4.] {
            ui.painter().line_segment([center + dx, center + Vec2::new(3. * sign, dy)], Stroke::new(1.45, ink));
        }
        if response.clicked() && !active {
            *reverse = back;
            return true;
        }
    }
    false
}

/// Bound the closed selector to the slider track. ComboBox::width alone
/// sets a minimum, so long names could push the details button out of line.
fn stitch_menu<R>(
    ui: &mut egui::Ui,
    lid: egui::Id,
    menu: egui::ComboBox<'_>,
    tip: &str,
    items: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let width = theme::length_slider_width(ui);
    ui.scope(|ui| {
        ui.set_width(width);
        if theme::narrow(ui) {
            ui.spacing_mut().button_padding.x = 3.;
            ui.spacing_mut().icon_width = 10.;
        }
        let mut shown = menu.width(width).truncate().show_ui(ui, items);
        shown.response = shown.response.labelled_by(lid).on_hover_text(tip);
        shown
    }).inner
}

#[derive(Default)]
struct SatinControls {
    on_line: bool,
    // Different nonzero amounts still share the Random mode.
    mixed_edges: bool,
    chosen_edge: Option<bool>,
    preview: Option<Setting>,
    show_brushes: bool,
    show_styles: bool,
    show_corners: bool,
}

fn satin_stitch_rows(fm: &mut Form, pr: &mut Params, mixed: &Mixed, id: egui::Id, satin: &mut SatinControls) {
    let changed = pr.short_stitches_on() != defaults::SHORT_STITCHES
        || pr.satin_even() != defaults::SATIN_EVEN
        || pr.satin_lean() != 0.0
        || pr.satin_split() != Some(defaults::SATIN_SPLIT)
        || pr.satin_split_random() != 0.0
        || pr.satin_edges() != [0.; 2]
        || (satin.on_line
            && (pr.satin_corner.is_some_and(|c| c != zigzag::stitch::satin::SatinCorner::Auto)
                || mixed.has(Setting::CornerStyle)))
        || [
            Setting::ShortStitches,
            Setting::Even,
            Setting::Lean,
            Setting::Split,
            Setting::SplitRandom,
            Setting::EdgeA,
            Setting::EdgeB,
        ]
        .into_iter()
        .any(|s| mixed.has(s));
    if !fm.rare(changed || pr.style.is_some() || mixed.has(Setting::Style)) {
        return;
    }
    let (_, open) = fm.disclosure_row(tr("Stitch"), id, Some(changed), Some(tr("Options")), |ui, lid| {
        use zigzag::stitch::satin::SatinStyle;
        let choices = [
            (SatinStyle::Plain, tr("Satin")),
            (SatinStyle::SStitch, tr("S-stitch")),
            (SatinStyle::Zigzag, tr("Zig-zag")),
        ];
        let many = mixed.has(Setting::Style);
        let current = pr.satin_style();
        let label = choices.iter().find(|(v, _)| !many && *v == current)
            .map_or(theme::MIXED, |(_, name)| *name);
        // Keep the menu arrow visible even in Compact. The ellipsis
        // opens the settings shared by all three styles.
        let menu = egui::ComboBox::from_id_salt("satin-stitch");
        let width = theme::length_slider_width(ui);
        let icon = satin_style_icon(current);
        let items = |ui: &mut egui::Ui| {
            ui.spacing_mut().icon_spacing = 8.;
            ui.spacing_mut().interact_size.y = 26.;
            for (style, name) in choices {
                let selected = !many && current == style;
                if ui.selectable_label(selected, (satin_style_icon(style), name)).clicked() && !selected {
                    mixed.set(Setting::Style, true);
                    pr.style = (style != SatinStyle::Plain).then_some(style);
                }
            }
        };
        let shown = if width < 100. {
            // Fit the icon and arrow, as the Brush menu above does.
            // Hovering names it.
            let left = ui.cursor().left();
            let mut shown = ui.scope(|ui| {
                ui.spacing_mut().button_padding.x = 5.;
                ui.spacing_mut().icon_width = 10.;
                let menu = if many { menu.selected_text(label) } else { menu.selected_text(icon) };
                menu.width(40.).show_ui(ui, items)
            }).inner;
            shown.response = shown.response.labelled_by(lid).on_hover_text(label);
            // The options button stays in line with the other rows'.
            ui.add_space((left + width - shown.response.rect.right()).max(0.));
            shown
        } else {
            ui.spacing_mut().button_padding.x = 6.;
            ui.spacing_mut().icon_spacing = 6.;
            let font = egui::TextStyle::Button.resolve(ui.style());
            let name = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER).size().x;
            // (A long name, as some translations are, takes the icon's
            // place rather than being cut short.)
            let fits = name <= width - 2. * 6. - 16. - 2. * 6. - ui.spacing().icon_width;
            let menu = if fits && !many { menu.selected_text((icon, label)) } else { menu.selected_text(label) };
            stitch_menu(ui, lid, menu, label, items)
        };
        shown.response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr("Stitch"));
            info.current_text_value = Some(label.to_owned());
            info
        });
        if satin.show_styles {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&shown.response));
        }
    });
    // In a short dock the Edge selector can land just below the fold.
    // Reveal newly opened rows once, leaving subsequent scrolling alone.
    let amounts = open && !satin.mixed_edges && pr.satin_edges() != [0.; 2];
    let depth = u8::from(open) + u8::from(amounts);
    let previous = fm.ui.data_mut(|d| {
        std::mem::replace(d.get_temp_mut_or_default(id.with("depth")), depth)
    });
    if open {
        fm.details(id, |fm| satin_stitch_controls(fm, pr, mixed, satin));
        if depth > previous && fm.ui.cursor().top() > fm.ui.clip_rect().bottom() {
            fm.ui.scroll_to_cursor(None);
        }
    }
}

fn satin_corner_row(fm: &mut Form, pr: &mut Params, mixed: &Mixed, show_menu: bool) {
    use zigzag::stitch::satin::SatinCorner;
    fm.row(tr("Corner"), |ui, lid| {
        let many = mixed.has(Setting::CornerStyle);
        let now = pr.satin_corner.unwrap_or_default();
        let choice = |c, side| {
            let name = match c {
                SatinCorner::Auto => tr("Auto"),
                SatinCorner::HandSewn => tr("Hand sewn"),
                SatinCorner::Mitered => trc("corners", "Mitred"),
                SatinCorner::Capped => tr("Capped"),
            };
            (satin_corner_icon(c, side), name)
        };
        let narrow = theme::narrow(ui);
        ui.spacing_mut().icon_spacing = if narrow { 6. } else { 8. };
        let menu = egui::ComboBox::from_id_salt("satin-corner");
        let menu = if many {
            menu.selected_text(theme::MIXED)
        } else {
            let (icon, name) = choice(now, 14.);
            let text = egui::RichText::new(name);
            menu.selected_text((icon, if narrow { text.size(11.) } else { text }))
        };
        // (As wide as the Stitch menu and the sliders, not the panel.)
        let tip = tr("How the satin turns a sharp corner. Auto: the stitches fan round it. Hand sewn: one column runs on past it and the next starts against it. Mitred: the columns meet on a diagonal. Capped: a cap covers the corner.");
        let shown = stitch_menu(ui, lid, menu, tip, |ui| {
            ui.spacing_mut().icon_spacing = 8.;
            ui.spacing_mut().interact_size.y = 26.;
            for c in SatinCorner::ALL {
                if ui.selectable_label(!many && c == now, choice(c, 16.)).clicked() {
                    pr.satin_corner = (c != SatinCorner::Auto).then_some(c);
                    mixed.set(Setting::CornerStyle, true);
                    ui.close();
                }
            }
        });
        if show_menu {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&shown.response));
        }
    });
}

fn satin_stitch_controls(fm: &mut Form, pr: &mut Params, mixed: &Mixed, satin: &mut SatinControls) {
    fm.row(tr("Curves"), |ui, _| {
        let mut short = pr.short_stitches_on();
        let many = mixed.has(Setting::ShortStitches);
        if theme::check_of(ui, &mut short, tr("Short stitches"), many)
            .on_hover_text(tr(
                "Shortens every other stitch on the inside of tight curves",
            ))
            .changed()
        {
            mixed.set(Setting::ShortStitches, true);
            pr.short_stitches = Some(short);
        }
    });

    // (Not "Zigzag", as it's of the stitches on top, and
    // that's an underlay.)
    fm.row(tr("Stitches"), |ui, _| {
        let mut even = pr.satin_even();
        if theme::check_of(ui, &mut even, tr("Even"), mixed.has(Setting::Even))
            .on_hover_text(tr("Each step along the column is shared between the stitch over and the stitch back, so both slant the same. Off: one stitch goes straight across and the next takes the whole step."))
            .changed()
        {
            mixed.set(Setting::Even, true);
            pr.even = (even != defaults::SATIN_EVEN).then_some(even);
        }
    });

    fm.row(tr("Lean"), |ui, lid| {
        let mut v = pr.satin_lean();
        let many = mixed.has(Setting::Lean);
        let (r, typed) = theme::number_of(ui, &mut v, many, "°", |d| {
            d.range(-zigzag::params::MAX_LEAN..=zigzag::params::MAX_LEAN)
                .speed(0.5)
                .fixed_decimals(0)
        });
        mixed.set(Setting::Lean, typed);
        let r = r.labelled_by(lid).on_hover_text(tr("How far the stitches lean from square across the column. A few degrees stops them sinking between a knit's rows; more shows a slant, like a leaf's veins."));
        if r.changed() || (many && typed) {
            pr.lean = (v != 0.0).then_some(v);
        }
    });

    fm.row(tr("Auto split"), |ui, lid| {
        // Align the unlabeled checkbox with Short stitches and Even.
        ui.spacing_mut().icon_spacing = ui.spacing().interact_size.y - ui.spacing().icon_width;
        if !theme::narrow(ui) {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.spacing_mut().button_padding.x = 6.;
        }
        let mut on = pr.satin_split().is_some();
        let many = mixed.has(Setting::Split);
        if theme::check_of(ui, &mut on, "", many)
            .labelled_by(lid)
            .on_hover_text(tr(
                "Split stitches longer than this so wide columns don't snag",
            ))
            .changed()
        {
            mixed.set(Setting::Split, true);
            pr.split = Some(if on { defaults::SATIN_SPLIT } else { 0.0 });
        }
        // (Mixed, there's a length to set for them all,
        // whichever of them split.)
        let split = pr.satin_split().or(many.then_some(defaults::SATIN_SPLIT));
        if let Some(mut v) = split {
            let (r, typed) = theme::length_of(ui, &mut v, many, 3.0..=12.0, 0.1);
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Split length"))
            });
            mixed.set(Setting::Split, typed);
            if r.changed() || (many && typed) {
                pr.split = Some(v);
            }
        }
        if pr.satin_split().is_some() || mixed.has(Setting::Split) || mixed.has(Setting::SplitRandom) {
            let label = tr("Vary split");
            let tip = tr("Vary where long stitches are split");
            let many = mixed.has(Setting::SplitRandom);
            let shown = pr.satin_split_random_pct();
            let mut v = shown;
            // Reserve the width of 100% so dragging never moves the track.
            let narrow = theme::narrow(ui);
            let font = ui.style().drag_value_text_style.resolve(ui.style());
            let digits = ui.painter().layout_no_wrap("100%".into(), font, Color32::WHITE);
            let room = ui.available_width() - digits.size().x.ceil();
            let track_w = room - 2. * ui.spacing().button_padding.x - ui.spacing().item_spacing.x;
            let track = !theme::compact(ui.ctx()) && !narrow && track_w >= 32.;
            let (slid, back) = if track {
                ui.spacing_mut().slider_width = track_w.min(68.);
                let (r, reset) = theme::slider_home(ui, &mut v, many, 0.0..=100.0, 1., 0.);
                let moved = theme::slid(&r);
                r.accessible_name(label).on_hover_text(tip);
                (moved, reset)
            } else {
                // Leave a clear gap between the two underlined values.
                if narrow {
                    ui.add_space(room.clamp(0., 6.));
                }
                (false, false)
            };
            if !slid {
                v = shown;
            }
            let (field, typed) = theme::number_of(ui, &mut v, many, "%", |d| {
                d.range(0.0..=100.0).speed(1.).fixed_decimals(0)
            });
            let changed = field.changed() || typed || slid;
            let name = if track { format!("{label} (%)") } else { label.to_owned() };
            field.accessible_name(name).on_hover_text(tip);
            mixed.set(Setting::SplitRandom, changed || back);
            if back {
                pr.split_random = mixed.unset(0.);
            } else if changed && (many || v != shown) {
                pr.split_random = Some(v);
            }
        }
    });
    if satin.on_line {
        satin_corner_row(fm, pr, mixed, satin.show_corners);
    }
    // Edge texture applies even when no stitches are split.
    // Keep the last slider under the pointer when it reaches zero.
    let held = fm.ui.make_persistent_id("satin-edge-held");
    let editing = fm.ui.data_mut(|d| d.remove_temp::<bool>(held)).unwrap_or(false);
    let mut random = editing || pr.satin_edges() != [0.; 2];
    fm.row(tr("Edge"), |ui, _| {
        if theme::segmented_of(ui, "satin-edge", &mut random,
            &[(false, tr("Straight")), (true, tr("Random"))], satin.mixed_edges)
        {
            satin.chosen_edge = Some(random);
        }
    });
    if !random || satin.mixed_edges || satin.chosen_edge.is_some() {
        return;
    }
    let tip = tr("Random variation as a percentage of satin width, up to 2 mm.");
    for (setting, label, value) in [
        (Setting::EdgeA, tr("Vary edge A"), &mut pr.edge_a),
        (Setting::EdgeB, tr("Vary edge B"), &mut pr.edge_b),
    ] {
        fm.fit_narrow_label(label);
        if set_row(fm, mixed, setting, label, value, 0., 0.0..=40., "%", 1., tip) {
            satin.preview = Some(setting);
        }
    }
    if pr.satin_edges() == [0.; 2] && fm.ui.ctx().egui_is_using_pointer() {
        fm.ui.data_mut(|d| d.insert_temp(held, true));
    }
}

/// Keep the selector and its details together, including when a custom
/// inset or gap brings the whole group above More in a compact panel.
fn underlay_rows(
    fm: &mut Form,
    mixed: &Mixed,
    pr: &mut Params,
    f: &zigzag::params::Fabric,
    details_id: egui::Id,
    satin_width: Option<f64>,
) {
    use zigzag::params::{
        MAX_UNDERLAY_ANGLE_DEG, MAX_UNDERLAY_INSET_MM, MAX_UNDERLAY_LEN_MM,
        MAX_UNDERLAY_SPACING_MM, MIN_UNDERLAY_ANGLE_DEG, MIN_UNDERLAY_LEN_MM,
        MIN_UNDERLAY_SPACING_MM,
    };
    let many = mixed.has(Setting::Underlay);
    let (now, auto, inset, gap, len, angle, len_default) = if let Some(width) = satin_width {
        let now = pr.satin_underlay_for(f, width);
        (
            now,
            pr.satin_underlay.is_none() && pr.underlay_on(),
            now & (underlay::CONTOUR | underlay::ZIGZAG) != 0,
            now & underlay::ZIGZAG != 0,
            now & (underlay::CENTER | underlay::CONTOUR) != 0,
            false,
            defaults::SATIN_UNDERLAY_LEN_MM,
        )
    } else {
        let now = pr.fill_underlay_asked(f);
        let sewn = pr.fill_underlay_for(f);
        let has_rows = sewn & fill_underlay::ROWS != 0;
        (
            now,
            pr.fill_underlay.is_none() && pr.underlay_on(),
            sewn != 0,
            has_rows,
            sewn != 0,
            has_rows,
            if has_rows { defaults::FILL_UNDERLAY_LEN_MM } else { defaults::FILL_WALK_LEN_MM },
        )
    };
    let inset = inset || mixed.has(Setting::UnderlayInset);
    let len = len || mixed.has(Setting::UnderlayLen);
    let angle = angle || (satin_width.is_none() && mixed.has(Setting::UnderlayAngle));
    let changed = (inset && (pr.underlay_inset.is_some() || mixed.has(Setting::UnderlayInset)))
        || (gap && (pr.underlay_spacing.is_some() || mixed.has(Setting::UnderlaySpacing)))
        || (len && (pr.underlay_len.is_some() || mixed.has(Setting::UnderlayLen)))
        || (angle && (pr.underlay_angle.is_some() || mixed.has(Setting::UnderlayAngle)));
    if !fm.advanced(!auto || many || changed) {
        return;
    }
    let details = (inset || gap || len || angle).then_some(changed);
    let (picked, open) = fm.disclosure_row(tr("Underlay"), details_id, details, None, |ui, lid| {
        if satin_width.is_some() {
            let parts = &[
                (
                    underlay::CENTER,
                    trc("underlay", "Center"),
                    tr("A run down the middle: anchors narrow columns"),
                ),
                (
                    underlay::CONTOUR,
                    tr("Contour"),
                    tr("Runs just inside both edges: crisp edges on wide columns"),
                ),
                (
                    underlay::ZIGZAG,
                    tr("Zigzag"),
                    tr("Sparse zigzag: lifts and supports wide columns"),
                ),
            ];
            let tip = tr!(
                "None under {width} on this fabric, center walk to {limit}, contour + zigzag above",
                width = crate::units::fmt_mm(f.satin_underlay_from),
                limit = crate::units::fmt_mm(4.0)
            );
            underlay_menu(ui, lid, "satin-underlay", parts, now, auto, &tip, many)
        } else {
            let parts = &[
                (
                    fill_underlay::WALK,
                    tr("Edge walk"),
                    tr("A run just inside the edge: keeps the edges from curling"),
                ),
                (
                    fill_underlay::ROWS,
                    trc("underlay", "Rows"),
                    tr("Sparse rows across the fill's: hold the cloth flat under it"),
                ),
            ];
            let tip = if f.fill_edge_walk {
                tr("What this fabric needs: an edge walk and rows")
            } else {
                tr("What this fabric needs: rows")
            };
            underlay_menu(ui, lid, "fill-underlay", parts, now, auto, tip, many)
        }
    });
    if let Some(set) = picked {
        if satin_width.is_some() {
            pr.satin_underlay = set;
        } else {
            pr.fill_underlay = set;
        }
        pr.underlay = None;
        mixed.set(Setting::Underlay, true);
    }
    if open {
        fm.details(details_id, |fm| {
            if inset {
                set_row(
                    fm, mixed, Setting::UnderlayInset, tr("Inset"), &mut pr.underlay_inset,
                    defaults::UNDERLAY_INSET_MM, 0.0..=MAX_UNDERLAY_INSET_MM, " mm", 0.05,
                    tr("How far inside the edge the underlay runs; 0 puts it on the edge"),
                );
            }
            if gap {
                let (label, default) = if satin_width.is_some() {
                    (tr("Zigzag gap"), defaults::ZIGZAG_SPACING_MM)
                } else {
                    (tr("Row gap"), f.fill_underlay_spacing)
                };
                set_row(
                    fm, mixed, Setting::UnderlaySpacing, label, &mut pr.underlay_spacing, default,
                    MIN_UNDERLAY_SPACING_MM..=MAX_UNDERLAY_SPACING_MM, " mm", 0.1,
                    tr("Smaller gaps make the underlay denser without changing the top stitches"),
                );
            }
            if len && satin_width.is_none() && now == (fill_underlay::WALK | fill_underlay::ROWS) {
                combined_underlay_length(fm, mixed, &mut pr.underlay_len);
            } else if len {
                set_row(
                    fm, mixed, Setting::UnderlayLen, tr("Length"), &mut pr.underlay_len, len_default,
                    MIN_UNDERLAY_LEN_MM..=MAX_UNDERLAY_LEN_MM, " mm", 0.1,
                    tr("Stitch length of the underlay passes"),
                );
            }
            if angle {
                set_row(
                    fm, mixed, Setting::UnderlayAngle, tr("Angle"), &mut pr.underlay_angle,
                    defaults::UNDERLAY_ANGLE_DEG,
                    MIN_UNDERLAY_ANGLE_DEG..=MAX_UNDERLAY_ANGLE_DEG, "°", 1.0,
                    tr("Angle of the underlay rows relative to the top fill; 90° runs across it"),
                );
            }
        });
    }
}

/// The walk and rows have different defaults. Show Auto until one
/// length is set for both, including an explicit 2 or 3 mm.
fn combined_underlay_length(fm: &mut Form, mixed: &Mixed, length: &mut Option<f64>) {
    use zigzag::params::{MAX_UNDERLAY_LEN_MM, MIN_UNDERLAY_LEN_MM};
    fm.row(tr("Length"), |ui, lid| {
        let many = mixed.has(Setting::UnderlayLen);
        let placeholder = if many { Some(theme::MIXED) } else { length.is_none().then(|| tr("Auto")) };
        let range = MIN_UNDERLAY_LEN_MM..=MAX_UNDERLAY_LEN_MM;
        let shown = length.unwrap_or(defaults::FILL_UNDERLAY_LEN_MM);
        let mut v = shown;
        ui.spacing_mut().slider_width = theme::length_slider_width(ui);
        // An off-track home allows double-click to reset without catching
        // the handle at either pass's usual length.
        let (r, reset) = theme::slider_home(ui, &mut v, placeholder.is_some(), range.clone(), 0.1, 0.);
        let slid = theme::slid(&r);
        r.labelled_by(lid).on_hover_text(format!(
            "{}\n{} · {}  {} · {}  {}",
            tr("Stitch length of the underlay passes"), tr("Auto"),
            tr("Edge walk"), theme::length_said(defaults::FILL_WALK_LEN_MM, 0.1),
            trc("underlay", "Rows"), theme::length_said(defaults::FILL_UNDERLAY_LEN_MM, 0.1),
        ));
        if !slid || reset {
            v = shown;
        }
        let (_, typed) = theme::length_field(ui, &mut v, placeholder, range, 0.1);
        if reset || slid || typed {
            *length = (!reset).then_some(v);
            mixed.set(Setting::UnderlayLen, true);
        }
    });
}

/// The parts picked, or Automatic. No outer value means no edit.
#[allow(clippy::too_many_arguments)]
fn underlay_menu(
    ui: &mut egui::Ui,
    lid: egui::Id,
    id: &str,
    parts: &[(u8, &str, &str)],
    now: u8,
    auto: bool,
    tip: &str,
    many: bool,
) -> Option<Option<u8>> {
    let automatic = |ui: &mut egui::Ui| {
        let mut on = auto;
        theme::check_of(ui, &mut on, tr("Automatic"), many)
            .on_hover_text(tip)
            .changed()
            .then(|| (!on).then_some(now))
    };
    let each = |ui: &mut egui::Ui| {
        let mut picked = None;
        for &(bit, name, tip) in parts {
            let mut on = now & bit != 0;
            if theme::check_of(ui, &mut on, name, many).on_hover_text(tip).changed() {
                // (Mixed, it's the one part that's clicked: the first
                // object's others aren't shown.)
                let others = if many { 0 } else { now };
                picked = Some(Some(if on { others | bit } else { others & !bit }));
            }
        }
        picked
    };
    let said = if many {
        theme::MIXED.to_string()
    } else if auto {
        tr("Automatic").to_string()
    } else {
        listed(parts.iter().filter(|x| now & x.0 != 0).map(|x| x.1))
    };
    let menu = egui::ComboBox::from_id_salt(id)
        .selected_text(&said)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    stitch_menu(ui, lid, menu, &said, |ui| automatic(ui).or(each(ui))).inner.flatten()
}

/// A [`value_row`] for setting `s` of everything selected (see [`Mixed`]).
/// Returns whether its slider is hovered or being dragged.
#[allow(clippy::too_many_arguments)]
fn set_row(
    fm: &mut Form,
    mixed: &Mixed,
    s: Setting,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    step: f64,
    tip: &str,
) -> bool {
    let many = mixed.has(s);
    let (r, set) =
        theme::value_row_of(fm, label, value, default, range, suffix, step, tip, many);
    // (Let go at its default, the row unsets it: see `Mixed::unset`.)
    if r.changed() && value.is_none() {
        *value = mixed.unset((default / step).round() * step);
    }
    mixed.set(s, set);
    r.hovered() || r.dragged()
}


/// The Angle row Fill has (and couching in zigzag rows): a slider, the
/// value, and the Row Shape menu, how the rows are laid now (`laid`).
/// Returns what was chosen in the menu.
fn angle_row(fm: &mut Form, pr: &mut Params, mixed: &Mixed, laid: Option<Laid>) -> Option<RowsChoice> {
    let mut chosen = None;
    fm.row(tr("Angle"), |ui, lid| {
        let shown = pr.angle.unwrap_or(defaults::FILL_ANGLE);
        let mut v = shown;
        // (Shorter than the others' where there isn't room: past the
        // value is the Row Shape menu. It keeps its place, whatever the
        // value, whose box is always as wide as its widest takes.)
        let value_w = {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text = ui.painter().layout_no_wrap("-90°".to_string(), font, Color32::WHITE);
            if theme::narrow(ui) {
                text.size().x
            } else {
                (text.size().x + 2.0 * ui.spacing().button_padding.x).max(ui.spacing().interact_size.x)
            }
        };
        let menu_w = theme::icon_menu_w(ui);
        let gap = ui.spacing().item_spacing.x;
        let past = gap + value_w + gap + menu_w;
        ui.spacing_mut().slider_width = (ui.available_width() - past).clamp(24.0, 100.0);
        let many = mixed.has(Setting::Angle);
        let usual = defaults::FILL_ANGLE;
        let (r, back) =
            theme::slider_home(ui, &mut v, many, -90.0..=90.0, 1.0, usual);
        let r = r
            .labelled_by(lid)
            .on_hover_text(tr("Or drag across the shape with the Fill Angle tool (G)"));
        let least = std::mem::replace(&mut ui.spacing_mut().interact_size.x, value_w);
        let (d, typed) = theme::number_of(ui, &mut v, many, "°", |d| d.range(-90.0..=90.0));
        ui.spacing_mut().interact_size.x = least;
        // Only a user's change counts: the slider snaps to whole
        // degrees, and a non-uniform scale leaves fractions.
        let touched = r.dragged()
            || r.clicked()
            || r.has_focus()
            || d.dragged()
            || d.has_focus()
            || d.lost_focus();
        let set = many && (theme::slid(&r) || typed);
        mixed.set(Setting::Angle, set);
        if set || ((r.changed() || d.changed()) && touched && v != shown) {
            // (A line laid across it goes round with it: see `turn_line`.)
            pr.angle = Some(v);
        }
        if back {
            pr.angle = mixed.unset(usual);
            mixed.set(Setting::Angle, many);
        }
        let menu = Rect::from_min_size(
            Pos2::new(r.rect.right() + gap + value_w + gap, d.rect.top()),
            Vec2::new(menu_w, d.rect.height()),
        );
        chosen = row_shape_menu(ui, menu, laid);
        ui.advance_cursor_after_rect(menu);
    });
    chosen
}

/// Whether one was chosen for setting `s` of everything selected, by
/// `choose`, given whether they've different ones (see [`Mixed`]).
fn mixed_choice(mixed: &Mixed, s: Setting, choose: impl FnOnce(bool) -> bool) -> bool {
    let chosen = choose(mixed.has(s));
    mixed.set(s, chosen);
    chosen
}

/// Miniature stitch rows, drawn in the menu's own foreground color.
fn fill_style_icon(t: zigzag::stitch::fill::Texture) -> egui::Atom<'static> {
    egui::Atom::paint([22.0, 14.0], move |ui, args| {
        paint_fill_style(ui.painter(), args.rect, t, args.fallback_text_color);
    })
}

/// A fill style's picture, 22 by 14 points, in the middle of `at`.
pub(crate) fn paint_fill_style(
    painter: &egui::Painter,
    at: Rect,
    t: zigzag::stitch::fill::Texture,
    color: Color32,
) {
    use zigzag::stitch::fill::Texture;
    let rect = Rect::from_center_size(at.center(), Vec2::new(22.0, 14.0));
    let line = |x: f32, y: f32, end: f32, rise: f32| {
        let start = rect.min + egui::vec2(x, y);
        painter.line_segment([start, start + egui::vec2(end - x, -rise)], Stroke::new(1.4, color));
    };
    if t == Texture::STANDARD || t == Texture::NATURAL {
        let splits = if t == Texture::STANDARD { [5., 9., 13., 17.] } else { [14., 6., 17., 9.] };
        for (i, split) in splits.into_iter().enumerate() {
            let y = 2.5 + 3.0 * i as f32;
            line(1., y, split - 1.5, 0.);
            line(split + 1.5, y, 21., 0.);
        }
    } else if t == Texture::FUR {
        for (i, (a, b)) in [(5., 17.), (1., 21.), (4., 15.), (2., 19.)].into_iter().enumerate() {
            line(a, 4.0 + 3.0 * i as f32, b, 3.);
        }
    } else if t == Texture::THREAD_PAINTING {
        for (i, end) in [12., 19., 15., 21., 10.].into_iter().enumerate() {
            line(1., 1.5 + 2.75 * i as f32, end, 0.);
        }
    } else {
        icons::paint(painter, Rect::from_center_size(rect.center(), Vec2::splat(14.0)), Icon::ViewOptions, color);
    }
}

/// How a fill's rows are laid: what the Row Shape menu shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Laid {
    /// At its angle, with no line.
    Straight,
    /// Along the line [`zigzag::document::Document::follow_shape`] lays.
    Follow,
    /// Along one of the shapes' lines, turned over or not.
    Shape(zigzag::document::RowShape, bool),
    /// Along a line of its own, bent by hand.
    Custom,
    /// Along one of those two, which being worked out.
    Line,
}

/// Which fills the Row Shape menu is for and how they were (their lines,
/// the outlines), in hashes.
type LaidKey = (u64, u64, u64);

/// How the rows of the fills the Row Shape menu is for are laid, kept
/// between frames: see [`Studio::laid_rows`].
#[derive(Default)]
pub struct LaidRows {
    known: Option<(LaidKey, Option<Laid>)>,
    /// Whether their lines go down the middles of their shapes, being
    /// worked out on a thread of its own, and for which fills.
    finding: Option<(LaidKey, std::sync::mpsc::Receiver<Option<Laid>>)>,
}

impl Laid {
    fn icon(self) -> Icon {
        use crate::icons::Rows;
        match self {
            Laid::Straight => Icon::Rows(Rows::Straight, false),
            Laid::Follow | Laid::Custom | Laid::Line => Icon::Rows(Rows::Follow, false),
            Laid::Shape(shape, over) => Icon::Rows(row_shape_icon(shape), over),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Laid::Straight => trc("row shape", "Straight"),
            Laid::Follow => tr("Follow Shape"),
            Laid::Shape(shape, _) => row_shape_name(shape),
            Laid::Custom | Laid::Line => tr("Custom Line"),
        }
    }
}

fn row_shape_icon(shape: zigzag::document::RowShape) -> crate::icons::Rows {
    use crate::icons::Rows;
    use zigzag::document::RowShape;
    match shape {
        RowShape::Arc => Rows::Arc,
        RowShape::Peak => Rows::Peak,
        RowShape::Wave => Rows::Wave,
    }
}

fn row_shape_name(shape: zigzag::document::RowShape) -> &'static str {
    use zigzag::document::RowShape;
    match shape {
        RowShape::Arc => tr("Arc"),
        RowShape::Peak => tr("Peak"),
        RowShape::Wave => tr("Wave"),
    }
}

/// What was chosen in the Row Shape menu.
enum RowsChoice {
    Straight,
    Follow,
    Lay(zigzag::document::RowShape),
    Flip(zigzag::document::RowShape),
}

/// The menu at the end of a fill's Angle row, in `rect`: how its rows are
/// laid (`laid`; none where the selected fills' differ), and Flip, to turn
/// an arc, a peak or a wave over. Choosing what it is already does nothing.
fn row_shape_menu(ui: &mut egui::Ui, rect: Rect, laid: Option<Laid>) -> Option<RowsChoice> {
    use crate::flyout::{RowIcon, menu_row_told};
    use zigzag::document::RowShape;
    let now = laid.map_or(tr("Mixed"), Laid::name);
    theme::icon_menu(ui, rect, "row-shape", laid.map(Laid::icon), tr("Row Shape"), now, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut chosen = None;
        let mut row = |ui: &mut egui::Ui, of: Laid, on: bool, tip: &str, choice: Option<RowsChoice>| {
            if menu_row_told(ui, RowIcon::Icon(of.icon()), of.name(), "", on, true, tip).clicked() {
                if !on {
                    chosen = choice;
                }
                ui.close();
            }
        };
        row(
            ui,
            Laid::Straight,
            laid == Some(Laid::Straight),
            tr("Rows straight across at the fill angle, with no line"),
            Some(RowsChoice::Straight),
        );
        row(
            ui,
            Laid::Follow,
            laid == Some(Laid::Follow),
            tr("Lay the line down the middle of the shape: its rows run the way the shape does, round its bends"),
            Some(RowsChoice::Follow),
        );
        let is = |shape: RowShape| matches!(laid, Some(Laid::Shape(s, _)) if s == shape);
        for (shape, tip) in [
            (RowShape::Arc, tr("Rows in arcs: the line laid as an arc of a circle from side to side")),
            (RowShape::Peak, tr("Rows in chevrons: the line laid as two halves meeting in a point")),
            (RowShape::Wave, tr("Rows in an S: the line laid as a wave from side to side")),
        ] {
            row(ui, Laid::Shape(shape, false), is(shape), tip, Some(RowsChoice::Lay(shape)));
        }
        // (Only while it has one: what it is, not something to choose.)
        if laid == Some(Laid::Custom) {
            row(ui, Laid::Custom, true, tr("A line laid or bent by hand, with the Fill Angle tool (G) or the path tools"), None);
        }
        ui.separator();
        let flips = match laid {
            Some(Laid::Shape(shape, _)) => Some(shape),
            _ => None,
        };
        if menu_row_told(ui, RowIcon::None, tr("Flip"), "", false, flips.is_some(), tr("Turn an arc, a peak or a wave over"))
            .clicked()
        {
            chosen = flips.map(RowsChoice::Flip);
            ui.close();
        }
        chosen
    })
    .flatten()
}

impl Studio {
    /// How the rows of `fills` are laid, if all the same way (turned over
    /// only if all of them are). Worked out again only when a line, its
    /// angle or an outline has changed, and not before the pointer's let
    /// go: an arc is searched for. Whether a line is Follow Shape's takes
    /// finding the middle of the shape, off this thread: till then it's
    /// [`Laid::Line`], whose icon is the same.
    fn laid_rows(&mut self, ui: &egui::Ui, fills: &[usize]) -> Option<Laid> {
        let shapes = &self.ed.doc.shapes;
        let (mut which, mut made) = (0xcbf29ce484222325_u64, 0xcbf29ce484222325_u64);
        let mix = |h: &mut u64, v: u64| *h = (*h ^ v).wrapping_mul(0x100000001b3);
        for &j in fills {
            let s = &shapes[j];
            mix(&mut which, s.uid as u64);
            mix(&mut made, s.params.guide.is_some().into());
            if let Some(line) = &s.params.guide {
                mix(&mut made, s.params.fill_angle().to_bits());
                for q in line {
                    for v in [q.x, q.y, q.h_in.0, q.h_in.1, q.h_out.0, q.h_out.1] {
                        mix(&mut made, v.to_bits());
                    }
                }
            }
        }
        let key = (which, self.ed.doc.plan_rev(), made);
        let cache = &mut self.dock_ui.laid_rows;
        if let Some((of, found)) = &cache.finding {
            use std::sync::mpsc::TryRecvError;
            let laid = match found.try_recv() {
                Ok(laid) => Some(laid),
                // (It failed: not to be tried again every frame.)
                Err(TryRecvError::Disconnected) => Some(Some(Laid::Custom)),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(laid) = laid {
                if cache.known.is_some_and(|k| k.0 == *of) {
                    cache.known = Some((*of, laid));
                }
                cache.finding = None;
            }
        }
        let held = ui.input(|i| i.pointer.any_down());
        let known = match cache.known {
            Some((k, laid)) if k == key || (k.0 == which && held) => laid,
            _ => {
                let doc = &self.ed.doc;
                let mut each = fills.iter().map(|&j| {
                    if shapes[j].params.guide.is_none() {
                        Laid::Straight
                    } else {
                        doc.row_shape(j).map_or(Laid::Line, |(shape, over)| Laid::Shape(shape, over))
                    }
                });
                let first = each.next()?;
                let laid = each.try_fold(first, |all, one| match (all, one) {
                    (Laid::Shape(a, x), Laid::Shape(b, y)) if a == b => Some(Laid::Shape(a, x && y)),
                    _ => (all == one).then_some(all),
                });
                cache.known = Some((key, laid));
                laid
            }
        };
        // (One at a time: an outline that's since changed is looked at
        // when the one before is done.)
        if known == Some(Laid::Line) && !held && cache.finding.is_none() {
            let looks: Vec<_> = fills.iter().map(|&j| self.ed.doc.follows_shape(j)).collect();
            let (tell, found) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let mut each = looks.into_iter().map(|follows| follows());
                let first = each.next();
                let alike = first.filter(|&f| each.all(|one| one == f));
                let _ = tell.send(alike.map(|f| if f { Laid::Follow } else { Laid::Custom }));
                ctx.request_repaint();
            });
            cache.finding = Some((key, found));
        }
        known
    }
}

/// Presets are combinations of the editable values. They never
/// change row direction, spacing, thread color, fade or a drawn pattern.
fn texture_rows(
    fm: &mut Form,
    pr: &mut Params,
    mixed: &Mixed,
    preset: &mut Option<zigzag::stitch::fill::Texture>,
    details_id: egui::Id,
) {
    use zigzag::stitch::fill::Texture;
    let t = pr.fill_texture();
    let many = [Setting::Stagger, Setting::Randomness, Setting::Feather,
        Setting::FeatherSide, Setting::FeatherPosition]
        .into_iter().any(|s| mixed.has(s));
    if !fm.rare(many || t != Texture::STANDARD) {
        return;
    }
    let expanded = fm.row(tr("Fill Style"), |ui, lid| {
        let choices = [
            (Texture::STANDARD, tr("Tatami")),
            (Texture::NATURAL, tr("Natural")),
            (Texture::FUR, tr("Fur")),
            (Texture::THREAD_PAINTING, tr("Thread Painting")),
        ];
        let label = if many {
            theme::MIXED
        } else {
            choices.iter().find(|(v, _)| *v == t).map_or(tr("Custom"), |x| x.1)
        };
        // Keep the disclosure independent of the values. Tuning a slider
        // can change the preset name without closing the controls.
        let mut open = ui.data(|d| d.get_temp::<bool>(details_id).unwrap_or(false));
        let menu = egui::ComboBox::from_id_salt("fill-style");
        let menu = if many || theme::length_slider_width(ui) < 100.0 {
            menu.selected_text(label)
        } else {
            menu.selected_text((fill_style_icon(t), label))
        };
        stitch_menu(ui, lid, menu, label, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (v, name) in choices {
                let icon = crate::flyout::RowIcon::FillStyle(v);
                if crate::flyout::menu_row(ui, icon, name, "", !many && t == v, true).clicked() {
                    if many || t != v {
                        *preset = Some(v);
                        open = false;
                    }
                    ui.close();
                }
            }
        });
        let tip = if open { tr("Hide fill settings") } else { tr("Show fill settings") };
        theme::disclosure_button(ui, tip, tip, &mut open, false);
        ui.data_mut(|d| d.insert_temp(details_id, open));
        open
    });
    if expanded {
        fm.details(details_id, |fm| fill_style_controls(fm, pr, mixed));
    }
}

fn fill_style_controls(fm: &mut Form, pr: &mut Params, mixed: &Mixed) {
    use zigzag::stitch::fill::{FeatherPosition, FeatherSide, Texture};
    let t = pr.fill_texture();
    let stagger = tr("Stagger");
    let repeat_tip = tr("Rows before the needle positions repeat");
    let randomness = tr("Randomness");
    fm.fit_narrow_label(randomness);
    let mut value = pr.stagger.map(f64::from);
    set_row(fm, mixed, Setting::Stagger, stagger, &mut value, 4.0,
        1.0..=Texture::MAX_STAGGER as f64, "", 1.0, repeat_tip);
    pr.stagger = value.map(|v| v.round() as u32);
    set_row(fm, mixed, Setting::Randomness, randomness, &mut pr.randomness, 0.0,
        0.0..=100.0, "%", 1.0, tr("Vary stitch lengths within each row"));
    set_row(fm, mixed, Setting::Feather, tr("Feather"), &mut pr.feather, 0.0,
        0.0..=Texture::MAX_DEPTH, " mm", 0.1,
        tr("Vary how far the row ends reach inside or outside the shape"));
    if t.feather_mm > 0.0 || mixed.has(Setting::Feather) || mixed.has(Setting::FeatherSide)
        || mixed.has(Setting::FeatherPosition)
    {
        fm.row(tr("Edges"), |ui, lid| {
            let many = mixed.has(Setting::FeatherSide);
            let choices = [
                (FeatherSide::Start, trc("marker", "Start")),
                (FeatherSide::End, tr("End")),
                (FeatherSide::Both, tr("Both")),
            ];
            let label = if many { theme::MIXED } else { choices.iter().find(|x| x.0 == t.side).unwrap().1 };
            let menu = egui::ComboBox::from_id_salt("feather-side").selected_text(label);
            let tip = tr("Start and end follow the fill direction");
            stitch_menu(ui, lid, menu, tip, |ui| {
                for (side, name) in choices {
                    if ui.selectable_label(!many && side == t.side, name).clicked() {
                        pr.feather_side = Some(side);
                        mixed.set(Setting::FeatherSide, true);
                    }
                }
            });
        });
        fm.row(tr("Position"), |ui, _| {
            let mut position = t.position;
            if mixed_choice(mixed, Setting::FeatherPosition, |many| {
                theme::segmented_of(
                    ui,
                    "feather-position",
                    &mut position,
                    &[(FeatherPosition::Inside, tr("Inside")), (FeatherPosition::Outside, tr("Outside"))],
                    many,
                )
            }) {
                pr.feather_position = Some(position);
            }
        });
    }
}

fn motif_warning(fm: &mut Form, warnings: &[(WarningAt, String)], at: WarningAt) {
    for (where_, message) in warnings {
        if *where_ == at {
            fm.wide(|ui| {
                let warn = pal_ui(ui).warning;
                if at == WarningAt::Size {
                    theme::callout(ui, warn, Icon::Warning, &tr!("Increase Size or Repeat spacing to at least {size} in both directions.", size = crate::units::fmt_mm(1.5)));
                } else {
                    theme::callout_brief(ui, at, warn, Icon::Warning, &zigzag::checks::display_message(message));
                }
            });
        }
    }
}

/// Size, spacing and layout are shared by both Pattern Fill modes.
fn motif_rows(fm: &mut Form, pr: &mut Params, mixed: &Mixed, warnings: &[(WarningAt, String)]) {
    if mixed.has(Setting::Motif) || design::shape_motif(pr).is_none() {
        return;
    }
    // Size: the motif's longer side, scaled with its tile.
    let lines = pr.motif.clone().unwrap_or_default();
    let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for &(x, y) in lines.iter().flatten() {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    let width = (hi.0 - lo.0).max(hi.1 - lo.1);
    let mut size = Some(width);
    // (No default to mark or catch at: it's whatever size it is.)
    let r = value_row(
        fm,
        tr("Size"),
        &mut size,
        f64::NAN,
        1.0..=30.0,
        " mm",
        0.1,
        tr("How big the motif is (its longer side)"),
    );
    if r.changed()
        && let Some(v) = size
        && width > 1e-6
        && (v - width).abs() > 1e-6
    {
        let k = v.max(0.5) / width;
        let round = |v: f64| (v * 100.0).round() / 100.0;
        pr.motif = Some(
            lines
                .iter()
                .map(|l| {
                    l.iter()
                        .map(|&(x, y)| (round((x - lo.0) * k), round((y - lo.1) * k)))
                        .collect()
                })
                .collect(),
        );
        pr.tile = pr.tile.map(|(w, h)| (round(w * k), round(h * k)));
    }
    if pr.tile.is_none() {
        motif_warning(fm, warnings, WarningAt::Size);
    }
    // (`Layout::label` is the library's: translated here.)
    fm.row(tr("Layout"), |ui, lid| {
        let now = pr.layout.unwrap_or_default();
        let many = mixed.has(Setting::Layout);
        let shown = if many { theme::MIXED } else { tr(now.label()) };
        let menu = egui::ComboBox::from_id_salt("motif-layout").selected_text(shown);
        stitch_menu(ui, lid, menu, shown, |ui| {
            for l in zigzag::stitch::motif::Layout::ALL {
                if ui.selectable_label(!many && l == now, tr(l.label())).clicked() {
                    mixed.set(Setting::Layout, true);
                    pr.layout = (l != Default::default()).then_some(l);
                }
            }
        });
    });
}

/// Whether a Texture has needle points off its pattern.
fn only_pattern_row(fm: &mut Form, pr: &mut Params, mixed: &Mixed) {
    // (One that fades has no pattern to keep to.)
    if mixed.has(Setting::Motif) || pr.motif.is_none() || pr.fill_fade() != 0.0 {
        return;
    }
    fm.row(tr("Pattern only"), |ui, lid| {
        let mut on = pr.only_pattern == Some(true);
        if theme::check_of(ui, &mut on, "", mixed.has(Setting::OnlyPattern))
            .labelled_by(lid)
            .on_hover_text(tr(
                "Needle points only on the pattern, and where a stitch would be longer than Length",
            ))
            .changed()
        {
            mixed.set(Setting::OnlyPattern, true);
            pr.only_pattern = Some(on);
        }
    });
}

fn repeat_spacing(fm: &mut Form, pr: &mut Params, mixed: &Mixed, warnings: &[(WarningAt, String)]) {
    if mixed.has(Setting::Motif) {
        return;
    }
    let Some(m) = design::shape_motif(pr) else { return };
    fm.row(tr("Repeat spacing"), |ui, lid| {
        let (mut w, mut h) = pr.tile.unwrap_or((m.w / 10.0, m.h / 10.0));
        let many_w = mixed.tile_w_mixed();
        let many_h = mixed.tile_h_mixed();
        let many = mixed.has(Setting::Tile);
        let side = |ui: &mut egui::Ui, v: &mut f64, is_mixed: bool| {
            theme::length_of(ui, v, is_mixed, 1.0..=50.0, 0.1)
        };
        let (a, a_set) = side(ui, &mut w, many_w);
        a.labelled_by(lid)
            .on_hover_text(tr("How far apart the copies are, across"));
        ui.label("×");
        let (b, b_set) = side(ui, &mut h, many_h);
        b.on_hover_text(tr("How far apart the rows of copies are"));
        if a_set {
            mixed.set_tile_axis(0);
            pr.tile = Some((w, h));
        }
        if b_set {
            mixed.set_tile_axis(1);
            pr.tile = Some((w, h));
        }
        if (many || pr.tile.is_some())
            && theme::icon_button(ui, Icon::FitRepeat, tr("Fit spacing to motif"), false, 22.).clicked()
        {
            mixed.set(Setting::Tile, true);
            // A flat line has no natural repeat on one axis. Keep the
            // previous distance on that axis so the tile stays usable.
            let (_, (x, y)) = zigzag::document::patterns::bounds(pr.motif.as_ref().unwrap());
            pr.tile = if x > 0.1 && y > 0.1 {
                None
            } else {
                Some((if x > 0.1 { x } else { w }, if y > 0.1 { y } else { h }))
            };
        }
    });
    if pr.tile.is_some() {
        motif_warning(fm, warnings, WarningAt::Size);
    }
    motif_warning(fm, warnings, WarningAt::Tile);
}

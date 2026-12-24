//! Object layout in the studio: multi-select, drag to move, scale/rotate
//! handles, numeric position and size, mirror, duplicate, copy/paste, nudge.
//! Every finished gesture is one undo step written into the SVG.
//!
//! The Selection tool's dragging, scaling, turning and copying are the
//! editor's (`zigzag::editor::tools::layout`); what's here is the rest,
//! and the studio's calls into those.
//!
//! The gestures follow Illustrator: corner handles scale freely and Shift
//! keeps proportions, Option scales from the center, Shift constrains moves
//! to 45°, Option-drag moves a copy, just outside a corner rotates, smart
//! guides snap to other objects and the hoop, and ⌘D repeats the last
//! transform (Transform Again).

use crate::app::Studio;
use eframe::egui::{self, Color32, Key, Pos2, Rect, Stroke, Vec2};
use zigzag::document::{Document, Fragment};
use zigzag::geom::{
    Affine, Bounds, P, affine_mul, rotate_about, scale_about, translation,
};
use zigzag::i18n::tr;
use zigzag::{tr, trn};

pub use zigzag::editor::selection::SelectionId;

/// Paste offset so a duplicate doesn't land exactly on its original (units).

pub use zigzag::editor::tools::layout::{DUPLICATE_OFFSET, PasteAt};

/// Prefer vector data when a drawing app offers a bitmap too.
/// Called only for a user paste in a window.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn native_svg() -> Option<String> {
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    for mime in ["public.svg-image", "image/svg+xml", "org.inkscape.svg"] {
        let kind = objc2_foundation::NSString::from_str(mime);
        if let Some(data) = pb.dataForType(&kind)
            && data.len() <= 64 << 20
            && let Ok(svg) = String::from_utf8(data.to_vec())
        {
            return Some(svg);
        }
    }
    None
}

/// Room left on each side when fitting artwork to the hoop (mm).
pub const HOOP_MARGIN_MM: f64 = zigzag::document::sizes::MARGIN_MM;

#[derive(Clone, PartialEq)]
struct Nudge {
    tab: u32,
    revision: u64,
    edit: u64,
    selection: Vec<zigzag::editor::selection::SelectionId>,
}

#[derive(Default, Clone)]
pub struct LayoutState {
    /// The Pathfinder operation applied last, for Repeat Pathfinder.
    pub last_pathfinder: Option<zigzag::document::Pathfinder>,
    /// The task bar's outline row is tucked away (the outline itself is
    /// as it was: the bar's outline button shows its thread).
    pub outline_row_closed: bool,
    /// Where the task bar's grip moved it.
    pub task_bar_place: crate::taskbar::TaskBarPlace,
    // Only reuse the editable fragments if the clipboard still has our copy.
    copied_svg: Option<std::sync::Arc<str>>,
    last_nudge: Option<Nudge>,
    pub clipboard: Vec<Fragment>,
    /// A copy's SVG, waiting to go on the system clipboard (it needs the
    /// egui context, so it's written at the next frame).
    pub system_clipboard: Option<String>,
    /// Numeric fields being edited: x, y, w, h (mm).
    pub fields: Option<[f64; 4]>,
    pub lock_aspect: bool,
    pub rotate_by: f64,
    /// Pastes since the last copy, to cascade them.
    pub pastes: usize,
    /// Groups shown open in the Layers panel.
    pub expanded: std::collections::HashSet<String>,
    /// Runs of a group shown open on their own (a group with other layers
    /// sewn between its own is listed as a row for each run): by group,
    /// the uids of the layers in its open runs. A run is open while any of
    /// its layers is here, so it stays open as they're reordered, and a
    /// layer that joins it is in an open run.
    pub open_runs: std::collections::HashMap<String, std::collections::HashSet<usize>>,
    /// The status line saying which group is entered, as it was set (so
    /// leaving clears it, and not a newer one, in any language).
    pub group_status: Option<String>,
    /// The Offset Path window, when open: the distance (mm).
    pub offset_dialog: Option<f64>,
    /// The Round Corners window, when open.
    pub corner_dialog: Option<CornerDialog>,
    /// The Convert Threads window, when open.
    pub convert_dialog: Option<crate::thread_match::ConvertDialog>,
    /// The Recolor Artwork window, when open.
    pub recolor_dialog: Option<crate::recolor_artwork::RecolorDialog>,
    /// The Simplify window, when open.
    pub simplify_dialog: Option<crate::path_tools::SimplifyDialog>,
    /// A Distort & Transform window, when open.
    pub distort_dialog: Option<crate::distort::DistortDialog>,
    /// The Simplify Design window, when open.
    pub design_dialog: Option<crate::simplify::DesignDialog>,
    /// The Clean Up window, when open.
    pub cleanup_dialog: Option<crate::path_tools::CleanUpDialog>,
    /// The Merge Run Segments error window, when open: why it couldn't
    /// merge and what to do about it.
    pub merge_error: Option<MergeErrorDialog>,
    /// The Test Swatches window, when open.
    pub swatch_dialog: Option<crate::swatches::SwatchDialog>,
    /// Edit › Copy Stitch Settings.
    pub settings_clip: Option<zigzag::params::Params>,
    /// The spacing each object last had couched and not (by its design's
    /// [`rec`](crate::session::Session::rec), as uids start over in each, uid, and
    /// whether couched), to have again when it's switched back: one is
    /// a triangle's width, the other a fill's rows.
    pub kind_spacing: std::collections::HashMap<(u32, usize, bool), Option<f64>>,
    /// The Transform panel's reference point: (-1, 0, 1) per axis, as in
    /// Illustrator's 9-square locator. X/Y show this point; W/H scale about it.
    pub reference: (i8, i8),
}

/// The Merge Run Segments error window: why it failed and how to fix it.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeErrorDialog {
    pub message: String,
}

impl MergeErrorDialog {
    /// The message for why the selected segments can't be merged.
    fn from_problem(problem: zigzag::document::MergeProblem) -> Self {
        use zigzag::document::MergeProblem as P;
        let message: &str = match problem {
            P::InvalidSelection => tr!(
                "The selection doesn't have two editable Run segments. Select two or more Run segments in the same thread; unlock or show them, avoid outlines or text, and discard hand stitch edits."
            ),
            P::Mismatch => tr!(
                "The selected Run segments don't share the same thread and drawing kind. Select segments in the same thread, all lines or all filled shapes."
            ),
            P::NotTouching => tr!(
                "The selected Run segments aren't touching within 0.1 mm. Move or extend them until their edges touch, then try again."
            ),
            P::Stop => tr!(
                "A Stop is set between the selected Run segments, so the machine pauses there. Turn off that Stop, then try again."
            ),
            P::SewnBetween => tr!(
                "Merging would put one of the selected Run segments under an object sewn between them. Place the segments next to each other in the sewing order, then try again."
            ),
            P::Inside => tr!(
                "One of the selected shapes lies inside another, and merging would remove its stitches. Leave it out of the selection, then try again."
            ),
        };
        MergeErrorDialog {
            message: message.into(),
        }
    }

    /// The message for a merge that failed for another reason.
    fn from_error(error: &anyhow::Error) -> Self {
        MergeErrorDialog {
            message: tr!(
                "The segments couldn't be merged: {error}. Check that they are editable Run segments in the same thread, drawn alike and touching.",
                error = format!("{error:#}")
            ),
        }
    }
}

/// The Round Corners window: radius (mm), kind, and the document before
/// the preview (Cancel puts it back; OK makes the change one undo step).
#[derive(Clone)]
pub struct CornerDialog {
    pub radius: f64,
    pub kind: zigzag::bezier::CornerKind,
    pub base: Document,
    pub indices: Vec<usize>,
    pub only: Vec<zigzag::bezier::AnchorRef>,
    pub shown: Option<(f64, zigzag::bezier::CornerKind)>,
    pub cut: usize,
}

/// The Transform panel's reference point of `b`.
pub fn reference_point(b: &Bounds, r: (i8, i8)) -> P {
    let pick = |lo: f64, hi: f64, k: i8| match k {
        -1 => lo,
        1 => hi,
        _ => (lo + hi) / 2.0,
    };
    P::new(pick(b.min.x, b.max.x, r.0), pick(b.min.y, b.max.y, r.1))
}

/// The width of the Transform panel's X, Y, W and H fields.
const FIELD_W: f32 = 88.0;

/// How the Transform panel's X, Y, W and H go two to a line with an icon
/// after them.
#[derive(Clone, Copy, Debug)]
struct FieldFit {
    /// How wide each of them is, whatever it says.
    w: f32,
    /// The space between them, and before the icon.
    gap: f32,
    /// With their units.
    unit: bool,
    /// What's between the letter and the number.
    before: &'static str,
    /// The room at each side of what a field says, and how big that is
    /// beside a field's usual.
    pad: f32,
    scale: f32,
}

impl FieldFit {
    /// For `values` (mm), in the rest of the line. The icon's room comes
    /// first, and the fields share what's left, so it's never put on a
    /// line of its own. Where the longest of what they say doesn't fit
    /// its field, they have less room round it, then go without their
    /// units, then have hardly any room round it, and then are smaller.
    fn of(ui: &egui::Ui, values: [f64; 4], units: bool) -> FieldFit {
        use crate::theme::{PANEL_ICON, space};
        let style = ui.style();
        let font = style.drag_value_text_style.resolve(style);
        let longest = |before: &str, after: &str| {
            ["X", "Y", tr("W"), tr("H")]
                .into_iter()
                .zip(values)
                .map(|(name, v)| {
                    let text = format!("{name}{before}{}{after}", crate::units::field_text(v));
                    let galley = ui.painter().layout_no_wrap(text, font.clone(), Color32::WHITE);
                    galley.size().x.ceil()
                })
                .fold(0.0, f32::max)
        };
        let share = |gap: f32| {
            ((ui.available_width() - PANEL_ICON - 2.0 * gap) / 2.0).floor().max(20.0)
        };
        let usual = ui.spacing().item_spacing.x;
        let pad = ui.spacing().button_padding.x;
        if units {
            let unit = format!(" {}", crate::units::current().suffix());
            for (before, gap, pad) in [("  ", usual, pad), (" ", space::XS, 5.0)] {
                let needs = longest(before, &unit) + 2.0 * pad + 1.0;
                let room = share(gap);
                if needs <= room {
                    let w = needs.max(FIELD_W).min(room);
                    return FieldFit { w, gap, unit: true, before, pad, scale: 1.0 };
                }
            }
        }
        let gap = space::XS;
        let room = share(gap);
        let text = longest(" ", "");
        let pad = [5.0, 2.0].into_iter().find(|p| text + 2.0 * p + 1.0 <= room).unwrap_or(2.0);
        let scale = ((room - 2.0 * pad - 1.0) / text.max(1.0)).min(1.0);
        let w = (text + 2.0 * pad + 1.0).max(FIELD_W).min(room);
        FieldFit { w, gap, unit: false, before: " ", pad, scale }
    }
}

/// Illustrator's reference point locator: nine squares, the chosen one
/// filled. Returns a newly clicked point.
pub(crate) fn reference_locator(ui: &mut egui::Ui, current: (i8, i8)) -> Option<(i8, i8)> {
    let p = crate::theme::pal_ui(ui);
    // (In a slot as wide as the proportions lock under it.)
    let (slot, resp) =
        ui.allocate_exact_size(Vec2::splat(crate::theme::PANEL_ICON), egui::Sense::click());
    let r = Rect::from_center_size(slot.center(), Vec2::splat(22.0));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Reference point")));
    let resp =
        resp.on_hover_text(tr("Reference point: X and Y show this point; resizing keeps it in place"));
    let painter = ui.painter();
    let cell = |k: i8| (k + 1) as f32 * 8.0 + 3.0;
    let mut picked = None;
    painter.rect_stroke(
        r.shrink(3.0),
        1.0,
        Stroke::new(1.0, p.tertiary),
        egui::StrokeKind::Inside,
    );
    for x in [-1i8, 0, 1] {
        for y in [-1i8, 0, 1] {
            let c = r.min + Vec2::new(cell(x), cell(y));
            let on = (x, y) == current;
            let sq = Rect::from_center_size(c, Vec2::splat(if on { 5.0 } else { 4.0 }));
            if on {
                painter.rect_filled(sq, 0.5, p.accent);
            } else {
                painter.rect_filled(sq, 0.5, p.control);
                painter.rect_stroke(
                    sq,
                    0.5,
                    Stroke::new(1.0, p.secondary),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let k = |v: f32| ((v - 11.0) / 8.0).round().clamp(-1.0, 1.0) as i8;
        picked = Some((k(pos.x - r.min.x), k(pos.y - r.min.y)));
    }
    picked.filter(|&v| v != current)
}

/// The transform the panel applies: scale about the reference point to
/// `w`×`h`, then move the reference point to `at` (all design units).
pub fn panel_transform(b: &Bounds, r: (i8, i8), at: P, w: f64, h: f64) -> Affine {
    let rp = reference_point(b, r);
    let sx = if b.width() > 0.0 { w / b.width() } else { 1.0 };
    let sy = if b.height() > 0.0 {
        h / b.height()
    } else {
        1.0
    };
    affine_mul(translation(at - rp), scale_about(rp, sx, sy))
}

pub use zigzag::editor::selection::one_thing;
#[allow(unused_imports)]
pub use zigzag::editor::tools::layout::*;

impl Studio {
    /// Open the groups that a document just opened would show in Layers as
    /// one closed row: a level's only group starts open, and so on down
    /// while a group holds nothing but another. (A design that is one group
    /// is otherwise a list of one row, with every layer a click away.)
    pub fn open_lone_groups(&mut self) {
        let shapes = &self.ed.doc.shapes;
        let mut members: std::collections::HashMap<&str, Vec<usize>> =
            std::collections::HashMap::new();
        for (i, s) in shapes.iter().enumerate() {
            for g in &s.groups {
                members.entry(g.as_str()).or_default().push(i);
            }
        }
        // The groups each object is listed under, outermost first (a group
        // of one isn't listed: see `object_rows`).
        let listed: Vec<Vec<&String>> = shapes
            .iter()
            .map(|s| {
                s.groups
                    .iter()
                    .filter(|g| !one_thing(shapes, &members[g.as_str()]))
                    .collect()
            })
            .collect();
        let mut open = Vec::new();
        'levels: for depth in 0.. {
            let mut only: Option<&String> = None;
            let mut loose = false;
            for gs in &listed {
                match (gs.get(depth), only) {
                    (None, _) => loose = true,
                    (Some(g), None) => only = Some(g),
                    (Some(g), Some(o)) if *g == o => {}
                    _ => break 'levels,
                }
            }
            let Some(g) = only else { break };
            open.push(g.clone());
            // Something beside it: what's in it isn't the only thing here.
            if loose {
                break;
            }
        }
        self.layout.expanded.extend(open);
    }

    /// Objects in group `g`, in sewing order.
    pub fn group_members(&self, g: &str) -> Vec<usize> {
        self.ed.group_members(g)
    }

    /// The run of group `g` that object `i` is sewn in (see `Editor::group_run`).
    pub fn group_run(&self, g: &str, i: usize) -> Vec<usize> {
        self.ed.group_run(g, i)
    }

    /// The group object `i` shows in, in Layers (see `Editor::shown_group`).
    pub fn shown_group(&self, i: usize) -> Option<String> {
        self.ed.shown_group(i)
    }

    /// Whether the Layers row of group `g` over object `i` is open: the
    /// whole group is (`layout.expanded`: an entered group, a document's
    /// only one), or that run of it (`layout.open_runs`).
    pub fn run_open(&self, g: &str, i: usize) -> bool {
        if self.layout.expanded.contains(g) {
            return true;
        }
        let Some(open) = self.layout.open_runs.get(g).filter(|o| !o.is_empty()) else {
            return false;
        };
        self.group_run(g, i)
            .iter()
            .any(|&m| open.contains(&self.ed.doc.shapes[m].uid))
    }

    /// Open or close the Layers row of group `g` over object `i`: that
    /// row, not the group's other runs (each stays as it was).
    pub fn toggle_run(&mut self, g: &str, i: usize) {
        let was = self.run_open(g, i);
        let uids = |s: &Studio, of: Vec<usize>| -> Vec<usize> {
            of.into_iter().map(|m| s.ed.doc.shapes[m].uid).collect()
        };
        // Open as a whole till now: each run on its own from here.
        if self.layout.expanded.remove(g) {
            let all = uids(self, self.group_members(g));
            self.layout.open_runs.entry(g.to_string()).or_default().extend(all);
        }
        let run = uids(self, self.group_run(g, i));
        let open = self.layout.open_runs.entry(g.to_string()).or_default();
        if was {
            open.retain(|u| !run.contains(u));
        } else {
            open.extend(run);
        }
    }

    /// Whether any of the objects at `of` is in a group that shows as one
    /// (in one pass over the design, however many are asked about).
    pub fn any_grouped(&self, of: &[usize]) -> bool {
        // Each group's first element, and whether it has another.
        let mut seen: std::collections::HashMap<&str, (&str, bool)> =
            std::collections::HashMap::new();
        for s in &self.ed.doc.shapes {
            for g in &s.groups {
                let e = seen.entry(g.as_str()).or_insert((s.id.as_str(), false));
                e.1 |= e.0 != s.id || s.id.is_empty();
            }
        }
        of.iter().filter_map(|&i| self.ed.doc.shapes.get(i)).any(|s| {
            s.groups
                .iter()
                .any(|g| seen.get(g.as_str()).is_some_and(|e| e.1))
        })
    }

    /// The entered group, if any.
    pub fn scope(&self) -> Option<&str> {
        self.ed.scope()
    }

    /// Whether object `i` is inside the entered group (always, if none).
    pub fn in_scope(&self, i: usize) -> bool {
        self.ed.in_scope(i)
    }

    /// The group a click on object `i` selects (see `Editor::click_group`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn click_group(&self, i: usize) -> Option<String> {
        self.ed.click_group(i)
    }

    /// [`Studio::click_group`] for each of `idx` (see `Editor::click_groups`).
    pub fn click_groups(&self, idx: &[usize]) -> Vec<Option<String>> {
        self.ed.click_groups(idx)
    }

    /// The selection as what its settings are for (see `Editor::subjects`).
    pub fn subjects(&self) -> Vec<usize> {
        self.ed.subjects()
    }

    /// Select object `i` the way a click does (see `Editor::click_select`).
    /// Clicking outside the entered group leaves it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn click_select(&mut self, i: usize, add: bool, direct: bool) {
        if self.ed.click_select(i, add, direct) {
            self.clear_group_status();
        }
    }

    /// Leave the innermost entered group, selecting it. False if none.
    pub fn exit_group(&mut self) -> bool {
        if self.ed.exit_group().is_none() {
            return false;
        }
        match self.scope() {
            Some(outer) => {
                self.ws.status = tr!("Editing group \"{group}\".", group = self.group_label(outer));
                self.layout.group_status = Some(self.ws.status.clone());
            }
            None => self.clear_group_status(),
        }
        true
    }

    pub(crate) fn clear_group_status(&mut self) {
        if self.layout.group_status.take().as_ref() == Some(&self.ws.status) {
            self.ws.status.clear();
        }
    }

    /// Drop entered groups that no longer exist (deleted, undone) and leave
    /// isolation when the selection moved outside it (e.g. from the Objects
    /// panel).
    pub fn tidy_isolation(&mut self) {
        if self.ed.tidy_isolation() {
            self.clear_group_status();
        }
    }

    /// Readable name for a group id (see `Editor::group_label`).
    pub fn group_label(&self, g: &str) -> String {
        self.ed.group_label(g)
    }

    /// Whether at least one object or image is selected.
    pub fn has_selection(&self) -> bool {
        !self.selected_images().is_empty() || self.ed.has_selected_objects()
    }

    /// Every selected object (primary first, then the rest), as indices.
    pub fn sel_indices(&self) -> Vec<usize> {
        self.ed.sel_indices()
    }

    pub fn set_selection(&mut self, indices: &[usize]) {
        self.ed.set_selection(indices);
    }

    /// Shift-click: add or remove an object from the selection.
    pub fn toggle_selected(&mut self, i: usize) {
        self.ed.toggle_selected(i);
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn selection_ids(&self) -> Vec<SelectionId> {
        self.ed.selection_ids()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_selection_ids(&mut self, ids: &[SelectionId]) {
        self.ed.set_selection_ids(ids)
    }

    pub fn selected_images(&self) -> Vec<String> {
        self.ed.selected_images()
    }

    /// Scale the selection (everything, if nothing is selected) to fill the
    /// hoop, less a small margin, and center it. With `only_shrink`, artwork
    /// that already fits is left alone. Returns the scale applied.
    pub fn fit_to_hoop(&mut self, only_shrink: bool) -> Option<f64> {
        let had_sel = self.has_selection();
        if !had_sel {
            let all: Vec<usize> = (0..self.ed.doc.shapes.len()).collect();
            self.set_selection(&all);
        }
        let idx = self.sel_indices();
        let mut b = self.art_bounds(&idx);
        if had_sel {
            let selected = self.selected_images();
            for image in self
                .image_placements()
                .iter()
                .filter(|i| selected.contains(&i.id))
            {
                let bounds = image.bounds();
                if !bounds.is_empty() {
                    b.add(bounds.min);
                    b.add(bounds.max);
                }
            }
        }
        let (hw, hh) = self.hoop_dims();
        let hoop = self.ed.doc.settings.hoop();
        // (In a rectangle, the box; in another shape, what's really drawn,
        // which can go where its box's corners can't.)
        let mm = |p: P| (p.x / 10.0, p.y / 10.0);
        let mut reach = zigzag::hoop::corners(mm(b.min), mm(b.max)).to_vec();
        if hoop.shape != zigzag::hoop::HoopShape::Rect && !b.is_empty() {
            let shapes: Vec<_> = idx.iter().map(|&i| self.ed.doc.shapes[i].clone()).collect();
            let art = self.art_bounds(&idx);
            // (Pictures reach to their corners.)
            if art.min == b.min && art.max == b.max {
                reach = zigzag::editor::tools::layout::reach(&shapes);
            }
        }
        let s = hoop.fit_scale(&reach, HOOP_MARGIN_MM).unwrap_or(f64::NAN);
        let done = |me: &mut Studio| {
            if !had_sel {
                me.set_selection(&[]);
            }
        };
        if b.is_empty() || !s.is_finite() || (only_shrink && s >= 1.0) {
            done(self);
            return None;
        }
        let c = b.center();
        let m = affine_mul(translation(P::default() - c), scale_about(c, s, s));
        // Opening an oversized SVG resizes its artwork. Keep any backdrop
        // aligned with that artwork in the same undo step, including a locked
        // backdrop: this is a whole-document import adjustment, not a drag.
        let refs = if only_shrink && !had_sel && !idx.is_empty() {
            self.image_placements()
                .iter()
                .map(|i| i.id.clone())
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let ok = if refs.is_empty() {
            self.transform_selected(m, "Fitted")
        } else {
            match self.structural(|d| {
                d.transform(&idx, m)?;
                d.transform_images(&refs, m)
            }) {
                Ok(()) => true,
                Err(e) => {
                    self.ws.status = tr!("Couldn't change it: {error}", error = format!("{e:#}"));
                    false
                }
            }
        };
        done(self);
        if !ok {
            return None;
        }
        let (percent, size, hoop) = (
            format!("{:.0}", s * 100.0),
            crate::units::fmt_size(b.width() * s, b.height() * s),
            crate::units::fmt_size(hw * 10.0, hh * 10.0),
        );
        self.ws.status = if had_sel {
            tr!(
                "Scaled the selection to {percent}% ({size}) to fit the {hoop} hoop.",
                percent = percent,
                size = size,
                hoop = hoop
            )
        } else {
            tr!(
                "Scaled the design to {percent}% ({size}) to fit the {hoop} hoop.",
                percent = percent,
                size = size,
                hoop = hoop
            )
        };
        Some(s)
    }

    pub(crate) fn restore_selection(&mut self, uids: &[usize]) {
        self.ed.restore_selection(uids);
    }

    pub fn duplicate_selected(&mut self) {
        self.copy_selection_by(P::new(DUPLICATE_OFFSET, DUPLICATE_OFFSET), "Duplicated");
    }

    /// What a Pathfinder operation takes from the selection: each object,
    /// or for a Shape Mode, each group selected among other objects as one
    /// shape (a group selected alone is its members, as in Illustrator).
    pub fn pathfinder_operands(&self, op: zigzag::document::Pathfinder) -> Vec<Vec<usize>> {
        // (The shapes: an outline selected along with its shape isn't one
        // of the things combined, and goes with the shape.)
        let idx = self.subjects();
        if op.shape_op().is_none() {
            return idx.into_iter().map(|i| vec![i]).collect();
        }
        let groups = self.click_groups(&idx);
        if groups.iter().all(|g| g.is_some() && *g == groups[0]) {
            return idx.into_iter().map(|i| vec![i]).collect();
        }
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut at: std::collections::HashMap<String, usize> = Default::default();
        for (i, g) in idx.into_iter().zip(groups) {
            match g {
                Some(g) => match at.get(&g) {
                    Some(&k) => out[k].push(i),
                    None => {
                        at.insert(g, out.len());
                        out.push(vec![i]);
                    }
                },
                None => out.push(vec![i]),
            }
        }
        out
    }

    /// Whether the selection is enough for Pathfinder operation `op`.
    pub fn pathfinder_ready(&self, op: zigzag::document::Pathfinder) -> bool {
        // (Two objects or more are always two operands or more for a Shape
        // Mode: of one group they're its members, each one; otherwise two
        // groups, or a group and an object, or two objects. So the count
        // answers it, without working the operands out for every menu item.)
        self.subjects().len() >= op.min_objects()
    }

    /// Apply a Pathfinder operation to the selection.
    pub fn pathfinder_selected(&mut self, op: zigzag::document::Pathfinder) {
        let operands = self.pathfinder_operands(op);
        let n: usize = operands.iter().map(Vec::len).sum();
        let mut made = Vec::new();
        match self.structural(|d| {
            made = d.run_pathfinder(&operands, op)?;
            Ok(())
        }) {
            Ok(()) => {
                self.layout.last_pathfinder = Some(op);
                self.set_selection(&made);
                let objects = |k: usize| trn!("{n} object", "{n} objects", n = k);
                // (`Pathfinder::label` is a key too: translated here.)
                let name = tr(op.label());
                self.ws.status = match op.shape_op() {
                    Some(_) => tr!(
                        "{operation}: {objects} into one shape.",
                        operation = name,
                        objects = objects(n)
                    ),
                    None => tr!(
                        "{operation}: {made} from {objects}.",
                        operation = name,
                        made = objects(made.len()),
                        objects = objects(n)
                    ),
                };
            }
            Err(e) => {
                // ("Couldn't unite": the name as a verb, in English.)
                let name = tr(op.label());
                let name = if zigzag::i18n::language() == "en" {
                    name.to_lowercase()
                } else {
                    name.to_string()
                };
                self.ws.status =
                    tr!("Couldn't {operation}: {error}", operation = name, error = format!("{e:#}"))
            }
        }
    }

    pub fn offset_selected(&mut self, mm: f64) {
        // (Each shape once: not its outline as well, selected with it.)
        let idx = self.subjects();
        let mut new = Vec::new();
        match self.structural(|d| {
            new = d.offset_path(&idx, mm * 10.0)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&new);
                self.ws.status = tr!(
                    "Offset by {distance} (the new shape is behind).",
                    distance = crate::units::fmt_mm(mm)
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't offset: {error}", error = format!("{e:#}")),
        }
    }

    /// Object › Path › Release Compound Path: the new group opens in the
    /// Layers list so its pieces show.
    pub fn release_compound_selected(&mut self) {
        let idx = self.sel_indices();
        let mut new = Vec::new();
        let mut groups = Vec::new();
        match self.structural(|d| {
            (new, groups) = d.release_compound(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                for g in groups {
                    self.layout.expanded.insert(g);
                }
                self.set_selection(&new);
                self.ws.status = trn!(
                    "Released into {n} object, grouped. Each one has its own stitch settings now.",
                    "Released into {n} objects, grouped. Each one has its own stitch settings now.",
                    n = new.len()
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't release: {error}", error = format!("{e:#}")),
        }
    }

    /// Object › Path › Merge Run Segments: touching running-stitch pieces in
    /// one thread become one object, keeping the smallest custom settings.
    pub fn merge_runs_selected(&mut self) {
        let idx = self.subjects();
        let before = self.ed.doc.shapes.len();
        let mut made = Vec::new();
        match self.structural(|d| {
            made = d.merge_runs(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                let merged = before.saturating_sub(self.ed.doc.shapes.len()) + made.len();
                self.set_selection(&made);
                self.ws.status = tr!(
                    "Merged {n} running-stitch segments into {m}.",
                    n = merged,
                    m = made.len()
                );
            }
            Err(e) => {
                let dialog = match self.ed.doc.merge_problem(&idx) {
                    Some(problem) => MergeErrorDialog::from_problem(problem),
                    None => MergeErrorDialog::from_error(&e),
                };
                self.layout.merge_error = Some(dialog);
                self.ws.status = tr!("Couldn't merge the run segments").into();
            }
        }
    }

    /// The Merge Run Segments error window, with only OK / Enter / Escape
    /// to close it.
    pub fn merge_error_window(&mut self, ctx: &egui::Context) {
        let Some(err) = self.layout.merge_error.take() else {
            return;
        };
        let mut close = false;
        use crate::dialog;
        dialog::show(
            ctx,
            egui::Id::unique("merge-run-error"),
            dialog::Place::Center,
            |ui| {
                dialog::heading(ui, tr("Couldn't merge the run segments"));
                dialog::body(ui, &err.message);
                dialog::buttons(ui, |ui| {
                    close = dialog::primary(ui, tr("OK"), true).clicked()
                        || dialog::enter(ui)
                        || ui.input(|i| i.key_pressed(Key::Escape));
                });
            },
        );
        if !close {
            self.layout.merge_error = Some(err);
        }
    }

    /// Object › Path › Narrow to Satin Width, on the selection.
    pub fn narrow_to_satin_selected(&mut self) {
        let idx = self.sel_indices();
        let mut n = 0;
        match self.structural(|d| {
            n = d.narrow_to_satin(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                self.ws.status = trn!(
                    "Narrowed {n} stroke to what satin sews: a stitch right across it now.",
                    "Narrowed {n} strokes to what satin sews: a stitch right across them now.",
                    n = n
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't narrow: {error}", error = format!("{e:#}")),
        }
    }

    /// The Stitch panel's Follow Shape: each selected fill's rows the way
    /// its shape goes (see `Document::follow_shape`).
    pub fn follow_shape_selected(&mut self) {
        let idx: Vec<usize> = self.subjects().into_iter().filter(|&i| self.is_fill(i)).collect();
        let mut n = 0;
        match self.structural(|d| {
            n = d.follow_shape(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                self.ws.status = trn!(
                    "{n} fill's rows follow its shape now. Its line is a path: the Fill Angle tool (G) and the path tools edit it.",
                    "{n} fills' rows follow their shapes now. Each line is a path: the Fill Angle tool (G) and the path tools edit it.",
                    n = n
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't follow the shape: {error}", error = format!("{e:#}")),
        }
    }

    /// The Stitch panel's Arc, Peak and Wave: each selected fill's rows
    /// in arcs, chevrons or waves, along a line of that shape laid across
    /// it (those that have one keep it). `flip`, its Flip: each that has
    /// one has it laid the other way (see `Document::lay_rows`).
    pub fn lay_rows_selected(&mut self, shape: zigzag::document::RowShape, flip: bool) {
        let idx: Vec<usize> = self
            .subjects()
            .into_iter()
            .filter(|&i| self.is_fill(i))
            .filter(|&i| self.ed.doc.row_shape(i).is_some_and(|r| r.0 == shape) == flip)
            .collect();
        let mut n = 0;
        match self.structural(|d| {
            n = d.lay_rows(&idx, shape)?;
            Ok(())
        }) {
            Ok(()) => {
                self.ws.status = trn!(
                    "{n} fill's rows follow its new line. Flip, in the same menu, turns it over; the Fill Angle tool (G) bends it.",
                    "{n} fills' rows follow their new lines. Flip, in the same menu, turns them over; the Fill Angle tool (G) bends them.",
                    n = n
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't lay the line: {error}", error = format!("{e:#}")),
        }
    }

    pub fn detach_outline_selected(&mut self) {
        let indices = self.sel_indices();
        let mut made = Vec::new();
        match self.structural(|d| {
            made = d.detach_outlines(&indices)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&made);
                self.ws.status = tr("Outline detached. Use Scissors to cut it.").into();
            }
            Err(e) => self.ws.status = e.to_string(),
        }
    }

    pub fn ripple_selected(&mut self) {
        let indices = self.subjects();
        let mut made = 0;
        match self.structural(|d| {
            made = d.make_ripple(&indices)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&[made]);
                self.dock.reveal(crate::dock::PanelId::Stitch);
                self.ws.status = tr("Adjust the rows in Stitch.").into();
            }
            Err(e) => self.ws.status = e.to_string(),
        }
    }

    pub fn outline_stroke_selected(&mut self) {
        let idx = self.sel_indices();
        let mut new = Vec::new();
        match self.structural(|d| {
            new = d.outline_stroke(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&new);
                self.ws.status = trn!(
                    "Outlined {n} line into shapes.",
                    "Outlined {n} lines into shapes.",
                    n = new.len()
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't outline: {error}", error = format!("{e:#}")),
        }
    }

    /// Stitch › Break into Columns, on the selection.
    pub fn break_into_columns_selected(&mut self) {
        let idx = self.sel_indices();
        let mut new = Vec::new();
        match self.structural(|d| {
            new = d.break_into_columns(&idx)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&new);
                self.ws.status = trn!(
                    "Broke it into {n} satin column, sewn as before. Reorder them in Layers or reshape their rails; they stay one piece of thread while they're in one group with the same settings.",
                    "Broke it into {n} satin columns, sewn as before. Reorder them in Layers or reshape their rails; they stay one piece of thread while they're in one group with the same settings.",
                    n = new.len()
                );
            }
            Err(e) => {
                self.ws.status =
                    tr!("Couldn't break into columns: {error}", error = format!("{e:#}"))
            }
        }
    }

    /// Whether object `i` is a shape that can have an outline.
    pub fn takes_outline(&self, i: usize) -> bool {
        self.ed.takes_outline(i)
    }

    /// Shape `i`'s outline (its index among the objects), if it has one.
    pub fn outline_index(&self, i: usize) -> Option<usize> {
        self.ed.outline_index(i)
    }

    /// Whether shape `i` has an outline that's sewn.
    pub fn outline_on(&self, i: usize) -> bool {
        self.outline_index(i)
            .is_some_and(|o| !self.ed.doc.shapes[o].params.hidden())
    }

    /// Of the objects at `indices`, whether any is a shape that can have an
    /// outline, and whether all of those have one that's sewn (in one pass
    /// over the design, for the task bar's button on a big selection).
    pub fn outline_state(&self, indices: &[usize]) -> (bool, bool) {
        let shapes: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| self.takes_outline(i))
            .collect();
        if shapes.is_empty() {
            return (false, false);
        }
        let sewn: std::collections::HashSet<&str> = self
            .ed.doc
            .shapes
            .iter()
            .filter(|o| {
                o.part == zigzag::svg::Part::Stroke
                    && o.params.kind != Some(zigzag::params::Kind::Skip)
                    && !o.params.hidden()
            })
            .map(|o| o.id.as_str())
            .collect();
        let all = shapes
            .iter()
            .all(|&i| sewn.contains(self.ed.doc.shapes[i].id.as_str()));
        (true, all)
    }

    /// Whether Add Outline has something to add to object `i`: a shape
    /// that can have an outline and isn't sewn with one.
    pub fn can_outline(&self, i: usize) -> bool {
        self.takes_outline(i) && !self.outline_on(i)
    }

    /// Give the shapes among `indices` an outline (`on`), or take theirs
    /// away, as one undo step. On: a running stitch round the edge, or the
    /// outline a shape has that's hidden, shown again as it was. Off: the
    /// outline is removed (undo brings it back). The selection stays on
    /// the shapes: an outline is set up in their task bar's second row.
    /// Returns how many changed.
    pub fn set_outline(&mut self, indices: &[usize], on: bool) -> anyhow::Result<usize> {
        let selected: Vec<usize> = self
            .sel_indices()
            .iter()
            .filter_map(|&i| self.ed.doc.shapes.get(i).map(|s| s.uid))
            .collect();
        let (mut show, mut gone, mut add) = (Vec::new(), Vec::new(), Vec::new());
        for &i in indices.iter().filter(|&&i| self.takes_outline(i)) {
            match (on, self.outline_index(i)) {
                (true, None) => add.push(i),
                (true, Some(o)) if self.ed.doc.shapes[o].params.hidden() => show.push(o),
                (false, Some(o)) => gone.push(o),
                _ => {}
            }
        }
        let changed = show.len() + gone.len() + add.len();
        if changed == 0 && !on {
            return Ok(0);
        }
        // (Nothing to add: the document says why, for the status bar.)
        let add = if changed == 0 { indices.to_vec() } else { add };
        let width = zigzag::params::defaults::OUTLINE_SATIN_WIDTH;
        self.structural(|d| {
            for &o in &show {
                d.shapes[o].params.hide = None;
            }
            if !gone.is_empty() {
                d.delete_many(&gone)?;
            }
            if !add.is_empty() {
                d.add_outline(&add, zigzag::params::Kind::Run, width, None)?;
            }
            Ok(())
        })?;
        let back: Vec<usize> = self
            .ed.doc
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| selected.contains(&s.uid))
            .map(|(i, _)| i)
            .collect();
        self.set_selection(&back);
        if on {
            // (Its row is there to set it up in.)
            self.layout.outline_row_closed = false;
        }
        Ok(changed)
    }

    /// Object › Path › Remove Outline (and the struck-through outline in
    /// the outline's row of the task bar).
    pub fn remove_outline_selected(&mut self) {
        let idx = self.subjects();
        match self.set_outline(&idx, false) {
            Ok(0) => self.ws.status = tr("No outline to remove.").into(),
            Ok(1) => self.ws.status = tr("Removed the outline.").into(),
            Ok(n) => self.ws.status = trn!("Removed {n} outline.", "Removed {n} outlines.", n = n),
            Err(e) => {
                self.ws.status =
                    tr!("Couldn't remove the outline: {error}", error = format!("{e:#}"))
            }
        }
    }

    /// Object › Path › Add Outline.
    pub fn add_outline_selected(&mut self) {
        let idx = self.sel_indices();
        match self.set_outline(&idx, true) {
            Ok(1) => {
                self.ws.status = tr("Added an outline: a running stitch round the edge. Its stitch, thread and width are in the task bar's second row.").into();
            }
            Ok(n) => {
                self.ws.status = trn!(
                    "Added {n} outline: a running stitch round the edge. Its stitch, thread and width are in the task bar's second row.",
                    "Added {n} outlines: a running stitch round the edge. Its stitch, thread and width are in the task bar's second row.",
                    n = n
                );
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't add an outline: {error}", error = format!("{e:#}"))
            }
        }
    }

    /// Open Round Corners for the selection (or, in Direct Selection, the
    /// selected points of the object).
    pub fn open_corner_dialog(&mut self) {
        let indices = self.sel_indices();
        if indices.is_empty() {
            return;
        }
        let only = if self.ws.tool == crate::app::Tool::Direct && indices.len() == 1 {
            self.ws.path_edit.selected.clone()
        } else {
            Vec::new()
        };
        // The radius the corners have (from their handles, or from here
        // last time), to a tenth of a millimetre; 2 mm for sharp ones.
        let has = self.ed.doc.corner_radius(&indices);
        let radius = has.map_or(2.0, |r| (r / 10.0 * 100.0).round() / 100.0);
        // Corners rounded already are shown as they are until the radius
        // (or the kind) is changed: opening the window and OK is no edit.
        // (How many there are, from a trial on a copy.)
        let (shown, cut) = match has {
            Some(_) => {
                let kind = zigzag::bezier::CornerKind::default();
                let n = self
                    .ed.doc
                    .clone()
                    .round_corners(&indices, radius * 10.0, kind, &only)
                    .unwrap_or(0);
                (Some((radius, kind)), n)
            }
            None => (None, 0),
        };
        self.layout.corner_dialog = Some(CornerDialog {
            radius,
            kind: Default::default(),
            base: self.ed.doc.clone(),
            indices,
            only,
            shown,
            cut,
        });
    }

    /// The Round Corners window, previewing on the canvas as you go.
    pub fn corner_window(&mut self, ctx: &egui::Context) {
        use zigzag::bezier::CornerKind;
        let Some(mut d) = self.layout.corner_dialog.take() else {
            return;
        };
        let (mut ok, mut cancel) = (false, false);
        // Modal: the preview lives in the document, so nothing else may edit
        // it until OK or Cancel (the canvas, shortcuts, menus and agent calls
        // wait). No dimming: the preview is the point.
        use crate::dialog;
        let id = egui::Id::unique("round-corners");
        dialog::show(ctx, id, dialog::Place::Top, |ui| {
            dialog::heading(ui, tr("Round Corners"));
            crate::theme::form(ui, "corner-form", |f| {
                f.row(tr("Radius"), |ui, l| {
                    ui.add(crate::units::drag_mm(&mut d.radius, 0.0..=50.0, 0.05))
                        .labelled_by(l);
                });
                f.row(tr("Corners"), |ui, _| {
                    crate::theme::segmented(
                        ui,
                        "corner-kind",
                        &mut d.kind,
                        &[
                            (CornerKind::Round, tr("Round")),
                            (CornerKind::Inverted, tr("Inverted")),
                            (CornerKind::Chamfer, tr("Chamfer")),
                        ],
                    );
                });
            });
            crate::theme::caption(
                ui,
                match (d.cut, d.only.is_empty()) {
                    (0, _) => tr("No corners to round here.").to_string(),
                    (n, true) => trn!(
                        "{n} corner. Each rounds as far as its sides allow.",
                        "{n} corners. Each rounds as far as its sides allow.",
                        n = n
                    ),
                    (n, false) => trn!(
                        "{n} selected corner. Each rounds as far as its sides allow.",
                        "{n} selected corners. Each rounds as far as its sides allow.",
                        n = n
                    ),
                },
            );
            dialog::buttons(ui, |ui| {
                ok = dialog::primary(ui, tr("OK"), true).clicked() || dialog::enter(ui);
                cancel = dialog::secondary(ui, tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        // Preview: the corners cut from the document as it was.
        if d.shown != Some((d.radius, d.kind)) {
            let mut doc = d.base.clone();
            d.cut = doc
                .round_corners(&d.indices, d.radius * 10.0, d.kind, &d.only)
                .unwrap_or(0);
            self.ed.doc = doc;
            self.ed.dirty = true;
            d.shown = Some((d.radius, d.kind));
        }
        let uids: Vec<usize> = d
            .indices
            .iter()
            .filter_map(|&i| d.base.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        if ok {
            let after = std::mem::replace(&mut self.ed.doc, d.base.clone());
            // (Nothing changed, the radius the corners had: no undo step.)
            let changed = d.cut > 0 && after.to_svg_without_references().ok() != d.base.to_svg_without_references().ok();
            if changed {
                let _ = self.structural(|doc| {
                    *doc = after;
                    Ok(())
                });
                self.ws.status = if d.radius > 0.0 {
                    trn!("Rounded {n} corner.", "Rounded {n} corners.", n = d.cut)
                } else {
                    trn!("Made {n} corner sharp.", "Made {n} corners sharp.", n = d.cut)
                };
            }
            self.ws.path_edit.selected.clear();
            self.restore_selection(&uids);
            self.ed.dirty = true;
        } else if cancel {
            self.ed.doc = d.base;
            self.restore_selection(&uids);
            self.ed.dirty = true;
        } else {
            self.layout.corner_dialog = Some(d);
        }
    }

    /// The Offset Path window.
    pub fn offset_window(&mut self, ctx: &egui::Context) {
        let Some(mut mm) = self.layout.offset_dialog else {
            return;
        };
        let (mut ok, mut cancel) = (false, false);
        use crate::dialog;
        let id = egui::Id::unique("offset-path");
        dialog::show(ctx, id, dialog::Place::Top, |ui| {
            dialog::heading(ui, tr("Offset Path"));
            crate::theme::form(ui, "offset-form", |f| {
                f.row(tr("Offset"), |ui, _| {
                    let r = ui.add(crate::units::drag_mm(&mut mm, -20.0..=20.0, 0.1));
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Offset distance"))
                    });
                });
            });
            crate::theme::caption(
                ui,
                tr("A new shape around each selected object (inside, if negative), sewn just before it."),
            );
            dialog::buttons(ui, |ui| {
                ok = dialog::primary(ui, tr("OK"), true).clicked() || dialog::enter(ui);
                cancel = dialog::secondary(ui, tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        self.layout.offset_dialog = Some(mm);
        if ok {
            self.layout.offset_dialog = None;
            if mm.abs() >= 0.05 {
                self.offset_selected(mm);
            }
        } else if cancel {
            self.layout.offset_dialog = None;
        }
    }

    /// Stitch › Appliqué › Add Appliqué Around: one undo step; the new
    /// piece is selected, its distance the first thing in the Stitch panel.
    pub fn add_applique_around_selected(&mut self) {
        let idx = self.subjects();
        let mut new = 0;
        match self.structural(|d| {
            new = d.add_applique_around(&idx, zigzag::editor::tools::around::USUAL_MM * 10.0)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&[new]);
                self.ws.status = tr("Appliqué added.").to_string();
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't add the appliqué: {error}", error = format!("{e:#}"))
            }
        }
    }

    /// The distance of an appliqué from its design, let go in the Stitch
    /// panel: written, as one undo step.
    pub(crate) fn keep_around(&mut self) {
        let Some((uids, by)) = self.ws.take_around(&mut self.ed) else {
            return;
        };
        let indices: Vec<usize> = (0..self.ed.doc.shapes.len())
            .filter(|&i| uids.contains(&self.ed.doc.shapes[i].uid))
            .collect();
        let selected: Vec<usize> =
            self.sel_indices().iter().map(|&i| self.ed.doc.shapes[i].uid).collect();
        // (Double-clicked back to its default: one step with the click that
        // moved it.)
        let joins = self.ed.join_burst && self.ed.last_burst == Some(self.ed.undo.len());
        let first = joins.then(|| self.ed.undo.pop()).flatten();
        let done = self.structural(|d| d.set_around(&indices, by).map(|_| ()));
        match (first, &done) {
            (Some(first), Ok(())) => {
                if let Some(step) = self.ed.undo.last_mut() {
                    *step = first;
                }
            }
            (Some(first), Err(_)) => self.ed.undo.push(first),
            (None, _) => {}
        }
        match done {
            Ok(()) => self.ed.last_burst = Some(self.ed.undo.len()),
            Err(e) => self.ws.status = tr!("Couldn't change the distance: {error}", error = format!("{e:#}")),
        }
        self.restore_selection(&selected);
    }

    /// Repeat the last transform on the selection (Illustrator's Transform
    /// Again, ⌘D): after Option-dragging a copy, each ⌘D makes another one
    /// the same distance on. With nothing to repeat it duplicates.
    pub fn transform_again(&mut self) {
        if !self.has_selection() {
            return;
        }
        let Some(last) = self.ws.last_transform.clone() else {
            self.duplicate_selected();
            return;
        };
        // Follow the selection: the same transform, relative to where it is
        // now. (Not a turn about the Rotate tool's point: that goes round
        // the same point again, each copy a step further on.)
        let m = if last.fixed {
            last.m
        } else {
            let d = self.selection_bounds().center() - last.from.center();
            affine_mul(
                translation(d),
                affine_mul(last.m, translation(P::default() - d)),
            )
        };
        let moves_only = (m[0] - 1.0).abs() < 1e-9
            && (m[3] - 1.0).abs() < 1e-9
            && m[1].abs() < 1e-9
            && m[2].abs() < 1e-9;
        let done = match (last.copy, moves_only) {
            (true, true) => self.copy_selection_by(P::new(m[4], m[5]), "Copied"),
            (true, false) => self.copy_selection_with(m, "Copied"),
            (false, _) => self.transform_selected(m, "Transformed again:"),
        };
        if done && last.fixed {
            self.keep_last_fixed();
        }
    }

    pub fn copy_selected(&mut self) {
        if let Some((frags, svg)) = self.ws.copy_selection(&mut self.ed) {
            self.layout.copied_svg = Some(svg.as_str().into());
            self.layout.system_clipboard = Some(svg);
            self.layout.clipboard = frags;
            self.layout.pastes = 0;
        }
    }

    /// Put a pending copy on the system clipboard.
    pub fn flush_system_clipboard(&mut self, ctx: &egui::Context) {
        if let Some(svg) = self.layout.system_clipboard.take() {
            ctx.copy_text(svg);
        }
    }

    pub(crate) fn paste_text(&mut self, text: &str) {
        let svg = text.trim_start_matches('\u{feff}').trim_end_matches('\0').trim();
        if self.layout.copied_svg.as_deref().is_some_and(|s| {
            s.trim() == svg || (svg.contains("\r\n") && svg.replace("\r\n", "\n") == s.trim())
        }) {
            self.paste();
            return;
        }
        // Text for the canvas must be a drawing. Unrelated text must
        // never paste an old selection, even when a copy still exists.
        if !svg.starts_with('<') || svg.len() > 64 << 20 {
            return;
        }
        let mut added = Vec::new();
        let result = self.structural(|doc| {
            anyhow::ensure!(zigzag::svg::parse_xml(svg)?.root_element().tag_name().name() == "svg", "Expected SVG");
            added = doc.add_svg(svg, Default::default())?;
            anyhow::ensure!(!added.is_empty(), "Empty SVG");
            Ok(())
        });
        match result {
            Ok(()) => {
                self.set_selection(&added);
                self.ws.status = zigzag::trn!("Pasted {n} object.", "Pasted {n} objects.", n = added.len());
            }
            Err(e) => self.ws.status = tr!("Couldn't paste: {error}", error = format!("{e:#}")),
        }
    }

    fn nudge_state(&self) -> Nudge {
        Nudge {
            tab: self.session.rec,
            revision: self.ed.doc.rev(),
            edit: self.ed.redo_cleared,
            selection: self.ed.selection_ids(),
        }
    }

    fn nudge_selection(&mut self, delta: P, repeat: bool) {
        let join = repeat && !self.ed.undo.is_empty()
            && self.layout.last_nudge.as_ref() == Some(&self.nudge_state());
        // Defer history trimming so that a repeat at the history limit
        // doesn't push an unrelated old undo step out of the list.
        let batching = self.ed.batching;
        self.ed.batching |= join;
        let before = self.ed.undo.len();
        let changed = self.transform_selected(translation(delta), "Nudged");
        self.ed.batching = batching;
        if changed && join && self.ed.undo.len() == before + 1 {
            self.ed.undo.pop();
        }
        self.ed.trim_history();
        self.layout.last_nudge = changed.then(|| self.nudge_state());
    }

    pub fn paste(&mut self) {
        self.paste_at(PasteAt::Offset);
    }

    /// Paste what was copied: a step down and right of the last paste, or
    /// (Paste in Place, in Front, in Back) where it was copied from.
    ///
    /// After VectorCraft's (Illustrator's): Paste in Place sews last, as a
    /// paste does. Paste in Front sews just after the last of the selection
    /// and Paste in Back just before the first of it, in the group that
    /// object is in; with nothing selected they sew last and first.
    pub fn paste_at(&mut self, at: PasteAt) {
        if self.layout.clipboard.is_empty() {
            return;
        }
        if at == PasteAt::Offset {
            self.layout.pastes += 1;
        }
        let frags = self.layout.clipboard.clone();
        self.ws.paste_fragments(&mut self.ed, &frags, at, self.layout.pastes);
    }

    /// Keyboard layout shortcuts. Call before panels draw.
    pub fn layout_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| !i.focused || i.events.iter().any(|e| matches!(e,
            egui::Event::WindowFocused(false)
                | egui::Event::Key {
                    key: Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown,
                    pressed: false, ..
                }
        ))) {
            self.layout.last_nudge = None;
        }
        // (Before the keys are left to a widget: the bar, focused, is one.)
        self.step_key = self.step_keys(ctx);
        if crate::stitch_bar::typing(ctx) {
            self.layout.last_nudge = None;
            return;
        }
        // (The stitch-out bar with the keyboard: the arrows are its. With
        // nothing selected they're the stitch-out's on the canvas too.)
        let bar = crate::stitch_bar::has_keys(ctx);
        // A picture from another app's clipboard: traced, or sewn as a
        // photo, in the Trace Image window, as a placed file is. (Not
        // what was last copied here: that's text on the clipboard.)
        let picture = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PasteImage(img) => Some(img.clone()),
                _ => None,
            })
        });
        let (copy, paste, nudge, repeat) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let step = if i.modifiers.shift { 50.0 } else { 5.0 };
            let mut d = P::default();
            let mut held = true;
            let mut text = None;
            for event in &i.events {
                match event {
                    egui::Event::Paste(s) => text = Some(s.clone()),
                    egui::Event::Key { key, pressed: true, repeat, .. } if !cmd && !bar => {
                        match key {
                            Key::ArrowLeft => d.x -= step,
                            Key::ArrowRight => d.x += step,
                            Key::ArrowUp => d.y -= step,
                            Key::ArrowDown => d.y += step,
                            _ => continue,
                        }
                        held &= *repeat;
                    }
                    _ => {}
                }
            }
            (cmd && i.key_pressed(Key::C) || i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
             text, d, held)
        });
        if copy {
            self.copy_selected();
        }
        if picture.is_some() || paste.is_some() {
            if let Some(svg) = paste.as_deref().filter(|s| s.trim_start().starts_with('<')) {
                self.paste_text(svg);
            } else if let Some(img) = picture {
                self.open_pasted_image(&img);
            } else if let Some(text) = paste {
                self.paste_text(&text);
            }
        }
        if nudge.len() > 0.0 {
            self.nudge_selection(nudge, repeat);
        }
    }

    // ------------------------------------------------------------ canvas

    pub fn handle_cursor(h: Handle) -> egui::CursorIcon {
        match h {
            Handle::Rotate => egui::CursorIcon::Alias,
            Handle::Scale(0, _) => egui::CursorIcon::ResizeVertical,
            Handle::Scale(_, 0) => egui::CursorIcon::ResizeHorizontal,
            Handle::Scale(x, y) if x == y => egui::CursorIcon::ResizeNwSe,
            Handle::Scale(..) => egui::CursorIcon::ResizeNeSw,
        }
    }

    // ------------------------------------------------------------ panel

    /// Position, size, rotation and mirror for the selection (Transform
    /// panel), `how` saying what becomes of what few designs need. Whether
    /// any of it folds away.
    pub fn layout_panel(&mut self, ui: &mut egui::Ui, how: crate::theme::Advanced) -> bool {
        use crate::icons::Icon;
        use crate::theme::{Advanced, PANEL_ICON, advanced_form, basic_form, icon_button};
        let b = self.selection_bounds();
        if b.is_empty() {
            return false;
        }
        let uids: Vec<usize> =
            self.sel_indices().into_iter().map(|i| self.ed.doc.shapes[i].uid).collect();
        let of = (self.active_tab(), uids);
        let refp = self.layout.reference;
        let rp = reference_point(&b, refp);
        let now = [
            rp.x / 10.0,
            rp.y / 10.0,
            b.width() / 10.0,
            b.height() / 10.0,
        ];
        let mut f = self.layout.fields.unwrap_or(now);
        let mut commit: Option<[f64; 4]> = None;
        let mut interacting = false;
        let lock = self.layout.lock_aspect;
        let mut toggle_lock = false;
        // In a narrow panel: X and W in the labels' column, Y and H in the
        // values', and the button after them at the panel's edge.
        let narrow = crate::theme::narrow(ui);
        // Otherwise, see `FieldFit`. (Without their units wherever rows
        // keep to one line, though other lengths still have theirs there:
        // these are two to a line.)
        let snug = crate::theme::snug(ui);
        let shown = f;
        let fit_fields = |ui: &mut egui::Ui| {
            let fit = (!narrow).then(|| FieldFit::of(ui, shown, !snug));
            if let Some(fit) = fit {
                ui.spacing_mut().item_spacing.x = fit.gap;
            }
            fit
        };
        let first_w = crate::theme::narrow_label_w(ui);
        let second_w =
            ui.available_width() - first_w - PANEL_ICON - 2.0 * crate::theme::space::XS;
        let field = |ui: &mut egui::Ui, label: &str, v: &mut f64, min: f64, w: f32, fit: Option<FieldFit>| {
            // (In a place that's as wide as it's to be, whatever it says,
            // and as tall as the icon after them, so they're level. What's
            // typed in it scrolls in it.)
            let w = fit.map_or(w, |fit| fit.w);
            let line = ui.spacing().interact_size.y;
            let (place, _) = ui.allocate_exact_size(Vec2::new(w, PANEL_ICON), egui::Sense::hover());
            let mut ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(label)
                    .max_rect(place)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let range = min..=500.0;
            let r = if let Some(fit) = fit {
                ui.spacing_mut().button_padding.x = fit.pad;
                if fit.scale < 1.0 {
                    let style = ui.style();
                    let mut font = style.drag_value_text_style.resolve(style);
                    font.size *= fit.scale;
                    ui.style_mut().override_font_id = Some(font);
                }
                // (The range is for what's typed or dragged to. What the
                // selection already is stays as it is: a line thinner than
                // the least, or artwork wider than the most, isn't resized
                // by being selected.)
                let amount = if fit.unit {
                    crate::units::drag_mm(v, range, 0.1)
                } else {
                    crate::units::drag_mm_bare(v, range, 0.1)
                }
                .clamp_existing_to_range(false);
                let before = format!("{label}{}", fit.before);
                let size = Vec2::new(w, line);
                ui.add(amount.prefix(before).min_size(size).clip_text(true))
            } else {
                let amount = crate::units::drag_mm_bare(v, range, 0.1)
                    .clamp_existing_to_range(false)
                    .clip_text(true);
                crate::theme::named_number(&mut ui, w, label, amount)
            };
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, label));
            let escaped = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
            (
                r.changed() && !escaped,
                r.dragged() || r.has_focus(),
                !escaped && (r.drag_stopped() || r.lost_focus()),
            )
        };
        let c = b.center();
        let mut new_ref: Option<(i8, i8)> = None;
        let mut path_op: Option<zigzag::document::Pathfinder> = None;
        let mut rotate: Option<f64> = None;
        let mut flip: Option<(f64, f64)> = None;
        let mut center = false;
        let mut fit = false;
        let hoop = |ui: &mut egui::Ui, center: &mut bool, fit: &mut bool| {
            *center |=
                icon_button(ui, Icon::Target, tr("Center in Hoop"), false, PANEL_ICON).clicked();
            *fit |= icon_button(ui, Icon::ZoomFit, tr("Fit to Hoop"), false, PANEL_ICON).clicked();
        };
        let has_images = !self.selected_images().is_empty();
        let several = !has_images && self.subjects().len() >= 2;
        let mut rows = |fm: &mut crate::theme::Form| {
            if fm.basic() {
                // The fields first, in line with the labels; after them the
                // reference point, over the proportions lock.
                let (x, y) = fm.columns(tr("Position"), |ui| {
                    let fit = fit_fields(ui);
                    let xy = (
                        field(ui, "X", &mut f[0], -500.0, first_w, fit),
                        field(ui, "Y", &mut f[1], -500.0, second_w, fit),
                    );
                    if let Some(r) = reference_locator(ui, refp) {
                        new_ref = Some(r);
                    }
                    xy
                });
                let (old_w, old_h) = (f[2], f[3]);
                let (w, h) = fm.columns(tr("Size"), |ui| {
                    // (Width and height, by their first letters.)
                    let fit = fit_fields(ui);
                    let w = field(ui, tr("W"), &mut f[2], 0.5, first_w, fit);
                    let h = field(ui, tr("H"), &mut f[3], 0.5, second_w, fit);
                    if icon_button(
                        ui,
                        Icon::Link,
                        if lock {
                            tr("Proportions locked")
                        } else {
                            tr("Keep proportions")
                        },
                        lock,
                        PANEL_ICON,
                    )
                    .clicked()
                    {
                        toggle_lock = true;
                    }
                    (w, h)
                });
                if lock {
                    if w.0 && old_w > 0.0 {
                        f[3] = old_h * f[2] / old_w;
                    } else if h.0 && old_h > 0.0 {
                        f[2] = old_w * f[3] / old_h;
                    }
                }
                for (changed, active, done) in [x, y, w, h] {
                    interacting |= active;
                    if done || (changed && !active) {
                        commit = Some(f);
                    }
                }
                // (Where it is and its size, then what's done to it.)
                fm.narrow_break();
                fm.row(tr("Rotate"), |ui, _| {
                    // (Apply's a tick where there's less room. In a narrow panel,
                    // smaller buttons, and
                    // the angle always as wide: they stay put as it changes.)
                    let size = if narrow { 22.0 } else { PANEL_ICON };
                    if narrow {
                        ui.spacing_mut().item_spacing.x = 0.0;
                    }
                    let angle = crate::units::drag(&mut self.layout.rotate_by)
                        .speed(1.0)
                        .range(-180.0..=180.0)
                        .suffix("°");
                    let r = if narrow {
                        crate::theme::named_number(ui, 36.0, "", angle)
                    } else {
                        ui.add(angle)
                    };
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Rotation angle"))
                    });
                    let apply = if snug {
                        icon_button(ui, Icon::Check, tr("Apply"), false, size)
                    } else {
                        ui.add(egui::Button::new(tr("Apply")).small())
                    };
                    // (On Enter or Apply, once: leaving the field another way
                    // (Tab, a click elsewhere, Escape) turns nothing, and a
                    // click on Apply from the field isn't both.)
                    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (entered || apply.clicked()) && self.layout.rotate_by != 0.0 {
                        rotate = Some(self.layout.rotate_by);
                    }
                    if icon_button(ui, Icon::RotateLeft, tr("Rotate Left 90°"), false, size).clicked() {
                        rotate = Some(-90.0);
                    }
                    if icon_button(ui, Icon::RotateRight, tr("Rotate Right 90°"), false, size).clicked() {
                        rotate = Some(90.0);
                    }
                });
            }
            if fm.basic() {
                fm.row(tr("Hoop"), |ui, _| {
                    if narrow {
                        crate::theme::icons_flush(ui);
                    }
                    hoop(ui, &mut center, &mut fit);
                });
            }
            if fm.rare(false) {
                fm.row(tr("Flip"), |ui, _| {
                    if narrow {
                        crate::theme::icons_flush(ui);
                    }
                    if icon_button(ui, Icon::FlipH, tr("Flip Horizontal"), false, PANEL_ICON).clicked() {
                        flip = Some((-1.0, 1.0));
                    }
                    if icon_button(ui, Icon::FlipV, tr("Flip Vertical"), false, PANEL_ICON).clicked() {
                        flip = Some((1.0, -1.0));
                    }
                });
            }
            if several && fm.rare(false) {
                use zigzag::document::Pathfinder;
                for (row, ops) in [
                    (tr("Shape Modes"), &Pathfinder::SHAPE_MODES[..]),
                    (tr("Pathfinders"), &Pathfinder::PATHFINDERS[..]),
                ] {
                    fm.group(row, |fm| fm.item(row, |ui| {
                        if narrow {
                            crate::theme::icons_flush(ui);
                        }
                        // (All six of them on a line.)
                        let mut size = PANEL_ICON;
                        if snug {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            size = size.min(ui.available_width() / 6.0);
                        }
                        for &op in ops {
                            // (Their names and help are translated here:
                            // `label` is a key, and both are the library's.)
                            if crate::theme::icon_control(ui, pathfinder_icon(op), tr(op.label()), false, size)
                                .on_hover_text(tr(op.help()))
                                .clicked()
                            {
                                path_op = Some(op);
                            }
                        }
                    }));
                }
            }
        };
        let left_out = basic_form(ui, "transform-form", of, how, &mut rows);
        if how == (Advanced::Folded { open: true }) && left_out > 0 {
            advanced_form(ui, "transform-form", &mut rows);
        }
        let more = left_out > 0;
        if fit {
            self.fit_to_hoop(false);
        }
        if let Some(op) = path_op {
            self.pathfinder_selected(op);
            return more;
        }
        if toggle_lock {
            self.layout.lock_aspect = !self.layout.lock_aspect;
        }
        if let Some(r) = new_ref {
            self.layout.reference = r;
            self.layout.fields = None;
            return more;
        }
        self.layout.fields = if interacting { Some(f) } else { None };
        if let Some(t) = commit {
            let m = panel_transform(
                &b,
                refp,
                P::new(t[0] * 10.0, t[1] * 10.0),
                t[2] * 10.0,
                t[3] * 10.0,
            );
            let resized = (m[0] - 1.0).abs() > 1e-4 || (m[3] - 1.0).abs() > 1e-4;
            if resized || (t[0] - now[0]).abs() > 1e-3 || (t[1] - now[1]).abs() > 1e-3 {
                self.transform_selected(m, if resized { "Resized" } else { "Moved" });
            }
            self.layout.fields = None;
        }
        if let Some(deg) = rotate {
            self.transform_selected(rotate_about(c, deg), "Rotated");
        }
        if let Some((sx, sy)) = flip {
            self.transform_selected(scale_about(c, sx, sy), "Flipped");
        }
        if center {
            self.transform_selected(translation(P::default() - c), "Centered");
        }
        more
    }
}

impl Studio {
    /// `Workspace::selection_bounds` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn selection_bounds(&self) -> Bounds {
        self.tell_ws();
        let r = self.ws.selection_bounds(&self.ed);
        r
    }

    /// `Workspace::art_bounds` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn art_bounds(&self, idx: &[usize]) -> Bounds {
        self.tell_ws();
        let r = self.ws.art_bounds(&self.ed, idx);
        r
    }

    /// `Workspace::transform_selected` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn transform_selected(&mut self, m: Affine, what: &str) -> bool {
        self.tell_ws();
        let r = self.ws.transform_selected(&mut self.ed, m, what);
        self.after_ws();
        r
    }

    /// `Workspace::copy_selection_by` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn copy_selection_by(&mut self, d: P, what: &str) -> bool {
        self.tell_ws();
        let r = self.ws.copy_selection_by(&mut self.ed, d, what);
        self.after_ws();
        r
    }

    /// `Workspace::copy_selection_with` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn copy_selection_with(&mut self, m: Affine, what: &str) -> bool {
        self.tell_ws();
        let r = self.ws.copy_selection_with(&mut self.ed, m, what);
        self.after_ws();
        r
    }

    /// `Workspace::keep_last_fixed` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub(crate) fn keep_last_fixed(&mut self) {
        self.tell_ws();
        self.ws.keep_last_fixed();
        self.after_ws();
    }

    /// `Workspace::delete_selection` (in `zigzag::editor::tools::layout`), with the window told and answered.
    pub fn delete_selection(&mut self) {
        self.tell_ws();
        self.ws.delete_selection(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::begin_drag` (in `zigzag::editor::tools::layout`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn begin_drag(&mut self, handle: Option<Handle>, p: P) {
        self.tell_ws();
        self.ws.begin_drag(&mut self.ed, handle, p);
        self.after_ws();
    }

    /// `Workspace::update_drag` (in `zigzag::editor::tools::layout`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn update_drag(&mut self, p: P, mods: DragMods) {
        self.tell_ws();
        self.ws.update_drag(&mut self.ed, p, mods);
        self.after_ws();
    }

    /// `Workspace::end_drag` (in `zigzag::editor::tools::layout`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn end_drag(&mut self) {
        self.tell_ws();
        self.ws.end_drag(&mut self.ed);
        self.after_ws();
    }
}

impl Studio {
    /// `Workspace::selection_screen_rect` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub fn selection_screen_rect(&self, rect: Rect) -> Option<Rect> {
        self.tell_ws();
        self.ws.selection_screen_rect(&self.ed, rect)
    }

    /// `Workspace::handle_at` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub fn handle_at(&self, rect: Rect, pos: Pos2) -> Option<Handle> {
        self.tell_ws();
        self.ws.handle_at(&self.ed, rect, pos)
    }
}

impl Studio {
    /// `Workspace::moving_blocks` (in `zigzag::editor::tools::select`).
    pub(crate) fn moving_blocks(&self) -> Option<(Vec<bool>, Affine)> {
        self.ws.moving_blocks_for(self.canvas_plan().0)
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use eframe::egui::{self, Color32, Key, Pos2, Rect, Stroke, Vec2};
    #[allow(unused_imports)]
    use zigzag::document::{Document, Fragment};
    #[allow(unused_imports)]
    use zigzag::i18n::tr;
    #[allow(unused_imports)]
    use zigzag::{tr, trn};
    #[allow(unused_imports)]
    use crate::app::{Studio, shape_bounds};
    #[allow(unused_imports)]
    use zigzag::geom::{
    Affine, Bounds, IDENTITY, P, affine_mul, rotate_about, scale_about, translation,
};
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;

    fn studio() -> Harness<'static, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        h.run_steps(4);
        h
    }

    fn index_of(h: &Harness<'_, Studio>, name: &str) -> usize {
        h.state().ed.names.iter().position(|n| n == name).unwrap()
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

    /// The stitches of a dropped object, while a big design's new plan is
    /// still being made on the worker: where the object is, not where it was.
    #[test]
    fn dropped_stitches_follow_the_object_while_the_worker_plans() {
        let mut h = studio();
        // (A startup plan slow enough for the worker, on a busy machine,
        // would answer in the middle of this and reset `slow`: let it.)
        for _ in 0..400 {
            if !h.state().ed.planner.pending {
                break;
            }
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let sun = index_of(&h, "sun");
        let c = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        let rect = h.state().ws.canvas_rect;
        let at = h.state().ws.view.to_screen(rect, c);
        let scale = h.state().ws.view.scale;
        // The sun's stitches before.
        let block_of = |h: &Harness<'_, Studio>, i: usize| {
            h.state()
                .ed.design
                .block_shapes
                .iter()
                .position(|v| v == &[i])
                .expect("the sun has a block of its own")
        };
        // (Its center: a fresh plan may well start at another stitch.)
        let first_pt = |h: &Harness<'_, Studio>, i: usize| {
            let mut b = Bounds::empty();
            for r in &h.state().ed.design.blocks[block_of(h, i)].runs {
                r.pts.iter().for_each(|&p| b.add(p));
            }
            b.center()
        };
        let p0 = first_pt(&h, sun);
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.hover_at(at + Vec2::new(10.0 * scale, 0.0));
        h.run_steps(1);
        // A big design: the drop's plan goes to the worker.
        h.state_mut().ed.planner.slow = true;
        let planned = h.state().ed.replans;
        h.drop_at(at + Vec2::new(10.0 * scale, 0.0));
        // From the drop on, frame after frame, the stitches are where
        // the object is: the old plan's, moved along, while the worker
        // plans; the new plan's once it answers.
        let mut answered = false;
        for _ in 0..400 {
            h.run_steps(1);
            let sun = index_of(&h, "sun");
            let p1 = first_pt(&h, sun);
            assert!(
                (p1.x - p0.x - 100.0).abs() < 2.0 && (p1.y - p0.y).abs() < 2.0,
                "stitches 10 mm right with the object (worker pending: {}): {p0:?} → {p1:?}",
                h.state().ed.planner.pending
            );
            // Planned again (on the worker, or here if it turned out quick).
            let st = h.state();
            if st.ed.replans > planned && !st.ed.dirty && !st.ed.planner.pending {
                answered = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(answered, "the worker answered");
    }

    #[test]
    fn dragging_an_object_moves_it_as_one_undo_step() {
        let mut h = studio();
        let sun = index_of(&h, "sun");
        let c = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        let rect = h.state().ws.canvas_rect;
        let at = h.state().ws.view.to_screen(rect, c);
        let scale = h.state().ws.view.scale;
        drag(&mut h, at, at + Vec2::new(10.0 * scale, 0.0));
        let sun = index_of(&h, "sun");
        let c2 = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        assert!(
            (c2.x - c.x - 100.0).abs() < 2.0,
            "moved 10 mm right: {} → {}",
            c.x,
            c2.x
        );
        assert!((c2.y - c.y).abs() < 2.0);
        assert_eq!(h.state().ed.undo.len(), 1);
        assert!(
            h.state()
                .ed.doc
                .to_svg()
                .unwrap()
                .contains("transform=\"matrix(")
        );
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        let c3 = shape_bounds(&h.state().ed.doc.shapes[index_of(&h, "sun")]).center();
        assert!((c3.x - c.x).abs() < 0.5);
    }

    use super::{DragMods, panel_transform, reference_point};

    fn mods(shift: bool, alt: bool, snap: bool) -> DragMods {
        DragMods {
            shift,
            alt,
            snap,
            tol: 10.0,
        }
    }

    /// A whole gesture through the same calls the canvas makes.
    fn gesture(h: &mut Harness<'_, Studio>, handle: Option<Handle>, from: P, to: P, m: DragMods) {
        h.state_mut().begin_drag(handle, from);
        h.state_mut().update_drag(to, m);
        h.state_mut().end_drag();
        h.run_steps(2);
    }

    fn select(h: &mut Harness<'_, Studio>, name: &str) -> Bounds {
        let i = index_of(h, name);
        h.state_mut().set_selection(&[i]);
        h.run_steps(1);
        h.state().selection_bounds()
    }

    /// Where the planned stitches are: their bounds.
    fn stitched(h: &Harness<'_, Studio>) -> Bounds {
        let mut b = Bounds::empty();
        for blk in &h.state().ed.design.blocks {
            for r in &blk.runs {
                r.pts.iter().for_each(|&p| b.add(p));
            }
        }
        b
    }

    #[test]
    fn the_stitches_are_where_the_object_is_the_moment_its_let_go() {
        // The frame a drag ends in is drawn straight after `end_drag`,
        // with no gesture left to draw the stitches through: the plan
        // must already be the moved object's, not the one from before
        // (which showed for a frame, back where the object started).
        for alt in [false, true] {
            let mut h = studio();
            let all: Vec<usize> = (0..h.state().ed.doc.shapes.len()).collect();
            h.state_mut().set_selection(&all);
            h.run_steps(2);
            let was = stitched(&h);
            let from = h.state().selection_bounds().center();
            h.state_mut().begin_drag(None, from);
            h.state_mut()
                .update_drag(from + P::new(150.0, 0.0), mods(false, alt, false));
            h.state_mut().end_drag();
            // (No frame has run since.)
            assert!(!h.state().ed.dirty, "planned already (alt: {alt})");
            let now = stitched(&h);
            assert!(
                (now.max.x - was.max.x - 150.0).abs() < 1.0,
                "the stitches moved 15 mm with it: {} → {} (alt: {alt})",
                was.max.x,
                now.max.x
            );
            if alt {
                // (A copy: the original's are still where they were.)
                assert!((now.min.x - was.min.x).abs() < 1.0);
            } else {
                assert!((now.min.x - was.min.x - 150.0).abs() < 1.0);
            }
            assert_eq!(h.state().ed.design.per_shape.len(), h.state().ed.doc.shapes.len());
        }
    }

    #[test]
    fn corner_handle_scales_freely_and_shift_keeps_proportions() {
        let mut h = studio();
        let b = select(&mut h, "sun");
        let grab = b.max;
        gesture(
            &mut h,
            Some(Handle::Scale(1, 1)),
            grab,
            grab + P::new(b.width() * 0.5, 0.0),
            mods(false, false, false),
        );
        let b2 = h.state().selection_bounds();
        assert_eq!(
            h.state().ed.undo.len(),
            1,
            "one step, even though the fill angle shears"
        );
        assert!((b2.width() / b.width() - 1.5).abs() < 0.02, "wider");
        assert!((b2.height() / b.height() - 1.0).abs() < 0.02, "same height");
        assert!(
            (b2.min.x - b.min.x).abs() < 0.5,
            "opposite corner stays put"
        );

        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        gesture(
            &mut h,
            Some(Handle::Scale(1, 1)),
            grab,
            grab + P::new(b.width() * 0.5, 0.0),
            mods(true, false, false),
        );
        let b3 = h.state().selection_bounds();
        let (kx, ky) = (b3.width() / b.width(), b3.height() / b.height());
        assert!(
            kx > 1.1 && (kx - ky).abs() < 0.02,
            "Shift: proportional {kx} {ky}"
        );
    }

    #[test]
    fn option_scales_from_the_center() {
        let mut h = studio();
        let b = select(&mut h, "sun");
        gesture(
            &mut h,
            Some(Handle::Scale(1, 0)),
            P::new(b.max.x, b.center().y),
            P::new(b.max.x + b.width() * 0.5, b.center().y),
            mods(false, true, false),
        );
        let b2 = h.state().selection_bounds();
        assert!(
            (b2.center().x - b.center().x).abs() < 0.5,
            "center stays put"
        );
        assert!(
            (b2.width() / b.width() - 2.0).abs() < 0.02,
            "both sides moved"
        );
    }

    /// Escape in a Transform field calls off what's typed. In a group,
    /// Escape also goes out of it, selecting all of it: with the field
    /// still there, what was typed was done to the whole group.
    #[test]
    fn escape_in_a_position_or_size_field_leaves_the_group_alone() {
        const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <g id="pair"><rect id="a" x="5" y="5" width="10" height="10"/><rect id="b" x="25" y="8" width="10" height="10"/></g>
        </svg>"##;
        for (label, enter) in [("X", false), ("Y", false), ("W", false), ("H", false), ("W", true)] {
            let mut s = Studio::with_file(None, None);
            s.set_document(zigzag::document::Document::from_svg(SVG, "t", None).unwrap());
            let mut h = Harness::builder()
                .with_size(egui::Vec2::new(1400.0, 1000.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
            h.run_steps(3);
            let g = h.state().ed.doc.shapes[0].groups[0].clone();
            h.state_mut().ed.isolated = vec![g];
            h.state_mut().set_selection(&[0]);
            h.run_steps(4);
            let boxes = |h: &Harness<'_, Studio>| -> Vec<_> {
                h.state()
                    .ed.doc
                    .shapes
                    .iter()
                    .map(|s| crate::app::shape_bounds(s))
                    .map(|b| [b.min.x, b.min.y, b.max.x, b.max.y].map(f64::round))
                    .collect()
            };
            let (was, steps) = (boxes(&h), h.state().ed.undo.len());
            // (It may be under the fold: in view first.)
            h.get_by_label(label).scroll_to_me();
            h.run_steps(20);
            h.get_by_label(label).click();
            h.run_steps(3);
            assert!(h.ctx.egui_wants_keyboard_input(), "{label}: it's being typed in");
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            h.event(egui::Event::Text("17".into()));
            h.run_steps(2);
            assert_eq!(h.state().sel_indices(), [0], "{label}: the keys are the field's");
            h.key_press(if enter { egui::Key::Enter } else { egui::Key::Escape });
            h.run_steps(4);
            assert_eq!(h.state().ed.undo.len(), steps + usize::from(enter), "{label}");
            assert_eq!(boxes(&h) != was, enter, "{label}");
            if !enter {
                assert!(h.state().ed.isolated.is_empty(), "out of the group");
                assert_eq!(h.state().sel_indices().len(), 2, "with all of it selected");
            }
        }
    }

    #[test]
    fn option_drag_leaves_a_copy_and_transform_again_repeats_it() {
        let mut h = studio();
        let n = h.state().ed.doc.shapes.len();
        let b = select(&mut h, "sun");
        let c = b.center();
        gesture(
            &mut h,
            None,
            c,
            c + P::new(120.0, 0.0),
            mods(false, true, false),
        );
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1, "a copy");
        let orig = index_of(&h, "sun");
        let ob = shape_bounds(&h.state().ed.doc.shapes[orig]);
        assert!(
            (ob.center().x - c.x).abs() < 0.5,
            "the original didn't move"
        );
        let copy = h.state().sel_index().unwrap();
        assert_ne!(copy, orig);
        let cb = shape_bounds(&h.state().ed.doc.shapes[copy]);
        assert!((cb.center().x - c.x - 120.0).abs() < 0.5);
        assert_eq!(h.state().ed.undo.len(), 1);

        // ⌘D: another copy, the same distance on.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::D);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 2);
        let third = shape_bounds(&h.state().ed.doc.shapes[h.state().sel_index().unwrap()]);
        assert!(
            (third.center().x - c.x - 240.0).abs() < 0.5,
            "{}",
            third.center().x - c.x
        );

        // After a plain transform, ⌘D repeats it.
        h.state_mut()
            .transform_selected(zigzag::geom::rotate_about(third.center(), 30.0), "Rotated");
        h.run_steps(1);
        let before = h.state().selection_bounds();
        let steps = h.state().ed.undo.len();
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::D);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 2, "no new copy");
        assert_eq!(h.state().ed.undo.len(), steps + 1, "{}", h.state().ws.status);
        assert!(h.state().ws.status.starts_with("Transformed again"));
        let after = h.state().selection_bounds();
        assert!(
            (after.center() - before.center()).len() < 0.5,
            "rotated in place again"
        );
    }

    #[test]
    fn shift_constrains_moves_to_45_degrees() {
        let mut h = studio();
        let b = select(&mut h, "sun");
        let c = b.center();
        gesture(
            &mut h,
            None,
            c,
            c + P::new(100.0, 12.0),
            mods(true, false, false),
        );
        let b2 = h.state().selection_bounds();
        assert!((b2.center().y - c.y).abs() < 0.01, "level");
        gesture(
            &mut h,
            None,
            b2.center(),
            b2.center() + P::new(50.0, 46.0),
            mods(true, false, false),
        );
        let b3 = h.state().selection_bounds();
        let d = b3.center() - b2.center();
        assert!((d.x - d.y).abs() < 0.01 && d.x > 40.0, "diagonal {d:?}");
    }

    #[test]
    fn moving_a_shape_snaps_its_center_to_a_guide_intersection() {
        use zigzag::document::Guide;
        let mut h = studio();
        let center = select(&mut h, "sun").center();
        let target = P::new(783., 623.);
        h.state_mut().ed.doc.settings.guides = vec![
            Guide { origin: target, angle: 45. }, Guide { origin: target, angle: 0. },
        ];
        gesture(&mut h, None, center, target + P::new(3., 5.), mods(false, false, true));
        assert!(h.state().selection_bounds().center().dist(target) < 0.001);
    }

    #[test]
    fn smart_guides_snap_to_the_hoop_and_other_objects() {
        let mut h = studio();
        let b = select(&mut h, "sun");
        let c = b.center();
        // Drop the center 0.7 mm right of the hoop's center line: it snaps.
        let target = P::new(7.0, c.y);
        h.state_mut().begin_drag(None, c);
        h.state_mut().update_drag(target, mods(false, false, true));
        assert!(
            !h.state().ws.drag.as_ref().unwrap().guides.is_empty(),
            "a guide shows"
        );
        h.state_mut().end_drag();
        h.run_steps(2);
        let snapped = h.state().selection_bounds().center().x;
        assert!(
            snapped.abs() < 1e-3,
            "snapped to the hoop center: {snapped}"
        );

        // With smart guides off, it lands where you let go.
        let b = h.state().selection_bounds();
        gesture(
            &mut h,
            None,
            b.center(),
            b.center() + P::new(7.0, 0.0),
            mods(false, false, false),
        );
        assert!((h.state().selection_bounds().center().x - 7.0).abs() < 1e-3);
    }

    #[test]
    fn rotate_zone_sits_just_outside_the_corners() {
        let mut h = studio();
        select(&mut h, "sun");
        let rect = h.state().ws.canvas_rect;
        let r = h.state().selection_screen_rect(rect).unwrap();
        assert_eq!(
            h.state()
                .handle_at(rect, r.right_top() + Vec2::new(12.0, -10.0)),
            Some(Handle::Rotate)
        );
        assert_eq!(
            h.state().handle_at(rect, r.right_top()),
            Some(Handle::Scale(1, -1))
        );
        assert_eq!(h.state().handle_at(rect, r.center()), None);
        // Shift snaps rotation to 45°.
        let b = h.state().selection_bounds();
        let c = b.center();
        let from = c + P::new(100.0, 0.0);
        let to = c + P::new(100.0, 80.0); // ~38.7°
        h.state_mut().begin_drag(Some(Handle::Rotate), from);
        h.state_mut().update_drag(to, mods(true, false, false));
        let m = h.state().ws.drag.as_ref().unwrap().m;
        assert!((m[1].atan2(m[0]).to_degrees() - 45.0).abs() < 1e-6);
        h.state_mut().end_drag();
    }

    #[test]
    fn pathfinder_buttons_and_offset_path() {
        let mut h = studio();
        let n = h.state().ed.doc.shapes.len();
        let sun = index_of(&h, "sun");
        let disc = index_of(&h, "disc");
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_selection(&[sun, disc]);
        h.run_steps(2);
        h.get_by_label("Minus Front").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1, "{}", h.state().ws.status);
        assert_eq!(h.state().sel_indices().len(), 1);
        assert_eq!(h.state().ed.undo.len(), 1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n);

        // Offset Path: a window for the distance, then a new shape.
        let sun = index_of(&h, "sun");
        h.state_mut().set_selection(&[sun]);
        h.state_mut()
            .run_action(crate::commands::Action::OffsetPath);
        h.run_steps(2);
        // (It opens over the design it changes, and is dragged off it by
        // its title.)
        let ok = h.get_by_label("OK").rect();
        let title = h.get_by_label("Offset Path").rect().center_top() + Vec2::new(0.0, 12.0);
        drag(&mut h, title, title + Vec2::new(240.0, 150.0));
        let moved = h.get_by_label("OK").rect();
        assert!((moved.min - ok.min - Vec2::new(240.0, 150.0)).length() < 4.0, "{ok:?} -> {moved:?}");
        assert!(h.state().layout.offset_dialog.is_some());
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1, "{}", h.state().ws.status);
        assert!(h.state().layout.offset_dialog.is_none());
    }

    #[test]
    fn reference_point_sets_what_x_y_mean_and_what_stays_put() {
        let b = Bounds {
            min: P::new(-100.0, -50.0),
            max: P::new(100.0, 50.0),
        };
        assert_eq!(reference_point(&b, (-1, -1)), P::new(-100.0, -50.0));
        assert_eq!(reference_point(&b, (0, 0)), P::new(0.0, 0.0));
        // Twice as wide about the top-left: the top-left stays.
        let m = panel_transform(&b, (-1, -1), P::new(-100.0, -50.0), 400.0, 100.0);
        let tl = zigzag::geom::affine_apply(m, b.min);
        let br = zigzag::geom::affine_apply(m, b.max);
        assert!((tl - b.min).len() < 1e-9);
        assert!((br - P::new(300.0, 50.0)).len() < 1e-9);
        // Moving the reference point moves the box.
        let m = panel_transform(&b, (1, 1), P::new(0.0, 0.0), 200.0, 100.0);
        assert!((zigzag::geom::affine_apply(m, b.max)).len() < 1e-9);
    }

    #[test]
    fn space_drag_pans_and_a_tap_plays() {
        let mut h = studio();
        let c0 = h.state().ws.view.center;
        let mid = h.state().ws.canvas_rect.center();
        h.key_down(Key::Space);
        h.run_steps(1);
        drag(&mut h, mid, mid + Vec2::new(80.0, 0.0));
        h.key_up(Key::Space);
        h.run_steps(2);
        assert!((h.state().ws.view.center - c0).len() > 1.0, "panned");
        assert!(!h.state().playing, "a pan doesn't play");
        assert_eq!(h.state().ed.undo.len(), 0, "nothing moved");
        h.key_down(Key::Space);
        h.run_steps(1);
        h.key_up(Key::Space);
        h.run_steps(2);
        assert!(h.state().playing, "a tap plays");
    }

    #[test]
    fn corner_handle_drag_on_canvas() {
        let mut h = studio();
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.run_steps(2);
        let b = shape_bounds(&h.state().ed.doc.shapes[sun]);
        let r = h
            .state()
            .selection_screen_rect(h.state().ws.canvas_rect)
            .unwrap();
        drag(
            &mut h,
            r.right_bottom(),
            r.right_bottom() + (r.right_bottom() - r.left_top()) * 0.5,
        );
        let sun = index_of(&h, "sun");
        let b2 = shape_bounds(&h.state().ed.doc.shapes[sun]);
        let (kx, ky) = (b2.width() / b.width(), b2.height() / b.height());
        assert!(kx > 1.3 && ky > 1.3, "{kx} {ky}");
        assert!(
            (b2.min.x - b.min.x).abs() < 1.0,
            "top-left corner stays put"
        );
    }

    #[test]
    fn a_drag_hides_the_cross_object_route_until_replanning() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="30mm" viewBox="0 0 100 30">
            <rect id="a_fill" x="0" y="10" width="10" height="10" fill="#aa0000"/>
            <rect id="b_fill_via=direct" x="40" y="10" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        let mut h = studio();
        let doc = Document::from_svg(svg, "drag connection", None).unwrap();
        h.state_mut().set_document(doc);
        h.run_steps(5);
        let s = h.state_mut();
        assert_eq!(s.ed.design.routes.len(), 1);
        let before = s.ed.design.stitch_count();
        let route = s.ed.design.travels.iter().find(|t| t.how == zigzag::design::TravelHow::Routed).unwrap();
        let travel_points = route.to - route.from - 1;
        assert!(travel_points > 0);
        s.set_selection(&[1]);
        let at = shape_bounds(&s.ed.doc.shapes[1]).center();
        s.begin_drag(None, at);
        s.update_drag(at + P::new(0.0, 50.0), DragMods::default());
        assert!(s.ed.plan_cut);
        assert_eq!(s.ed.design.stitch_count(), before - travel_points);
        s.end_drag();
        assert!(!s.ed.plan_cut);
        assert_eq!(s.ed.design.routes.len(), 1);
        assert_eq!(s.ed.design.trim_count(), 0);
        assert_eq!(s.ed.undo.len(), 1);
    }

    #[test]
    fn pathfinder_takes_a_group_among_others_as_one_shape_and_repeats() {
        use crate::commands::Action;
        use zigzag::document::Pathfinder;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <g id="pair"><rect id="a" x="10" y="10" width="10" height="10" fill="#c00"/>
          <rect id="b" x="20" y="10" width="10" height="10" fill="#c00"/></g>
          <rect id="c" x="15" y="10" width="10" height="10" fill="#080"/>
          <rect id="d" x="50" y="50" width="20" height="20" fill="#c00"/>
          <rect id="e" x="60" y="60" width="20" height="20" fill="#080"/>
        </svg>"##;
        let mut h = studio();
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        let at = |h: &Harness<'_, Studio>, id: &str| {
            h.state()
                .ed.doc
                .shapes
                .iter()
                .position(|s| s.id == id || s.id.starts_with(&format!("{id}_")))
                .unwrap_or_else(|| {
                    panic!(
                        "{id}: {:?}",
                        h.state()
                            .ed.doc
                            .shapes
                            .iter()
                            .map(|s| &s.id)
                            .collect::<Vec<_>>()
                    )
                })
        };
        let (a, b, c) = (at(&h, "a"), at(&h, "b"), at(&h, "c"));
        h.state_mut().set_selection(&[a, b, c]);
        assert_eq!(
            h.state().pathfinder_operands(Pathfinder::MinusFront),
            vec![vec![a, b], vec![c]],
            "the group is one shape"
        );
        assert_eq!(
            h.state().pathfinder_operands(Pathfinder::Trim).len(),
            3,
            "the Pathfinders take each object"
        );
        // The group alone: its members.
        h.state_mut().set_selection(&[a, b]);
        assert_eq!(h.state().pathfinder_operands(Pathfinder::Unite).len(), 2);
        assert!(
            !h.state().action_enabled(Action::RepeatPathfinder),
            "nothing to repeat yet"
        );

        h.state_mut().set_selection(&[a, b, c]);
        h.state_mut()
            .run_action(Action::Pathfinder(Pathfinder::MinusFront));
        h.run_steps(3);
        let made = h.state().sel_index().expect("the result is selected");
        let area: f64 = match &h.state().ed.doc.shapes[made].geometry {
            zigzag::svg::Geometry::Fill { rings, .. } => {
                rings.iter().map(|r| zigzag::boolean::ring_area(r)).sum()
            }
            _ => 0.0,
        };
        // 20 × 10 less the 10 × 10 in front: two 5 × 10 ends.
        assert!(
            (area - 10_000.0).abs() < 50.0,
            "{area} ({})",
            h.state().ws.status
        );
        assert_eq!(h.state().ed.doc.shapes[made].color, [0xcc, 0, 0]);

        // Repeat Pathfinder (⌘4) does it again, to what's selected now.
        let (d, e) = (at(&h, "d"), at(&h, "e"));
        h.state_mut().set_selection(&[d, e]);
        assert!(h.state().action_enabled(Action::RepeatPathfinder));
        let n = h.state().ed.doc.shapes.len();
        h.state_mut().run_action(Action::RepeatPathfinder);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1, "{}", h.state().ws.status);

        h.state_mut().set_selection(&[]);
        assert!(
            !h.state()
                .action_enabled(Action::Pathfinder(Pathfinder::Divide))
        );
    }

    #[test]
    fn drag_guides_ignore_hidden_objects_and_the_moving_outline() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <rect id="a" x="10" y="10" width="20" height="20" fill="#c00" stroke="#024" stroke-width="2"/>
          <rect id="b" x="40" y="40" width="20" height="20" fill="#080"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        let a =
            s.ed.doc
                .shapes
                .iter()
                .position(|x| x.id == "a" && !x.outline)
                .unwrap();
        let b = s.ed.doc.shapes.iter().position(|x| x.id == "b").unwrap();
        s.ed.doc.shapes[b].params.hide = Some(true);
        s.set_selection(&[a]);
        let at = shape_bounds(&s.ed.doc.shapes[a]).center();
        s.begin_drag(None, at);
        let drag = s.ws.drag.as_ref().unwrap();
        assert_eq!(drag.carried.len(), 2);
        assert_eq!(drag.targets.len(), 1, "only the hoop");
        let mods = DragMods {
            snap: true,
            tol: 5.0,
            ..Default::default()
        };
        s.update_drag(at + P::new(2.0, 3.0), mods);
        let m = s.ws.drag.as_ref().unwrap().m;
        assert_eq!((m[4], m[5]), (2.0, 3.0));
        // The next preview is relative to the press, including the outline.
        let delta = P::new(21.0, 32.0);
        s.update_drag(at + delta, DragMods::default());
        let drag = s.ws.drag.as_ref().unwrap();
        for (now, base) in s.ed.doc.shapes.iter().zip(&drag.base.shapes) {
            let start = shape_bounds(base).center();
            let want = if base.id == "a" { start + delta } else { start };
            assert!(shape_bounds(now).center().dist(want) < 1e-6);
        }
    }

    #[test]
    fn a_drag_carries_the_outline_and_stitches_that_share_a_thread() {
        // A shape with an outline in another thread, and two more shapes
        // in one thread, sewn one after the other: one block for the two.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <rect id="a" x="10" y="10" width="20" height="20" fill="#c00" stroke="#024" stroke-width="2"/>
          <rect id="b" x="40" y="10" width="20" height="20" fill="#080"/>
          <rect id="c" x="70" y="10" width="20" height="20" fill="#080"/>
        </svg>"##;
        let mut h = studio();
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        let s = h.state_mut();
        let find = |s: &Studio, id: &str, outline: bool| {
            s.ed.doc
                .shapes
                .iter()
                .position(|x| x.id == id && x.outline == outline)
                .unwrap()
        };
        let (a, edge, b, c) = (
            find(s, "a", false),
            find(s, "a", true),
            find(s, "b", false),
            find(s, "c", false),
        );
        assert!(
            s.ed.design
                .block_shapes
                .iter()
                .any(|v| v.contains(&b) && v.contains(&c)),
            "{:?}",
            s.ed.design.block_shapes
        );
        let (blocks, stitches) = (s.ed.design.blocks.len(), s.ed.design.stitch_count());

        // The shape alone is selected (a click on it selects just that):
        // its outline's stitches are drawn moving with its own.
        s.set_selection(&[a]);
        let at = shape_bounds(&s.ed.doc.shapes[a]).center();
        s.begin_drag(None, at);
        s.update_drag(at + P::new(40.0, 25.0), DragMods::default());
        let (on, m) = s.moving_blocks().unwrap();
        assert_eq!((m[4], m[5]), (40.0, 25.0));
        for (k, shapes) in s.ed.design.block_shapes.iter().enumerate() {
            let carried = shapes.contains(&a) || shapes.contains(&edge);
            assert_eq!(on[k], carried, "block {k}: {shapes:?}");
        }
        assert_eq!(
            on.iter().filter(|x| **x).count(),
            2,
            "the shape, its outline"
        );
        s.end_drag();
        assert!(!s.ed.dirty && !s.ed.plan_cut);
        assert_eq!(s.ed.undo.len(), 1);

        // One of the two that share a block: its stitches are apart from
        // the other's while it's dragged, and the only ones moving.
        s.set_selection(&[b]);
        let at = shape_bounds(&s.ed.doc.shapes[b]).center();
        s.begin_drag(None, at);
        assert_eq!(s.ed.design.blocks.len(), blocks, "a press changes nothing");
        s.update_drag(at + P::new(0.0, 60.0), DragMods::default());
        assert_eq!(s.ed.design.blocks.len(), blocks + 1);
        assert_eq!(s.ed.design.stitch_count(), stitches);
        let (on, _) = s.moving_blocks().unwrap();
        for (k, shapes) in s.ed.design.block_shapes.iter().enumerate() {
            assert_eq!(on[k], shapes.as_slice() == [b], "block {k}: {shapes:?}");
        }
        assert_eq!(on.iter().filter(|x| **x).count(), 1);
        assert!(s.ed.plan_cut, "a plan for show");
        // Dropped: planned afresh.
        s.end_drag();
        assert!(!s.ed.dirty && !s.ed.plan_cut);
        assert_eq!(s.ed.undo.len(), 2);
        // A press and release without a move leaves the plan as it is.
        let plans = s.ed.replans;
        s.begin_drag(None, at);
        s.end_drag();
        assert_eq!(s.ed.replans, plans);
        let _ = c;
    }

    #[test]
    fn a_dragged_satin_shows_the_columns_it_had_moved_with_it() {
        // An L: two columns to find, which is the slow part (a line of
        // text took a third of a second at every frame of a drag).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="satin" d="M10 10 H16 V44 H40 V50 H10 Z" fill="#024"/>
        </svg>"##;
        let mut h = studio();
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        let s = h.state_mut();
        s.set_selection(&[0]);
        let was = s.satin_info_shown(0).expect("planned");
        assert_eq!(was.rails.len(), 2);
        let at = shape_bounds(&s.ed.doc.shapes[0]).center();
        s.begin_drag(None, at);
        for k in 1..=3 {
            let by = P::new(40.0 * k as f64, 25.0);
            s.update_drag(at + by, DragMods::default());
            let now = s.satin_info_shown(0).expect("shown while it moves");
            // Where the shape is now, and not found again to be there.
            for (a, b) in was.rails.iter().zip(&now.rails) {
                assert!(a.0.iter().zip(&b.0).all(|(p, q)| (*p + by).dist(*q) < 1e-9));
                assert!(a.1.iter().zip(&b.1).all(|(p, q)| (*p + by).dist(*q) < 1e-9));
            }
            assert_eq!(was.rungs.len(), now.rungs.len());
            let kept = s.ed.satin_memo.borrow();
            assert!(std::sync::Arc::ptr_eq(&kept.as_ref().unwrap().1, &was));
        }
        // Twice the size: columns twice as wide.
        s.end_drag();
        h.run_steps(3);
        let s = h.state_mut();
        let b = shape_bounds(&s.ed.doc.shapes[0]);
        let was = s.satin_info_shown(0).expect("planned where it landed");
        s.begin_drag(Some(Handle::Scale(1, 1)), b.max);
        s.update_drag(
            b.max + P::new(b.width(), b.height()),
            DragMods {
                shift: true,
                ..DragMods::default()
            },
        );
        let now = s.satin_info_shown(0).unwrap();
        assert!((now.mean_width - was.mean_width * 2.0).abs() < 1e-6);
        s.end_drag();
    }

    #[test]
    fn duplicate_copy_paste_and_nudge() {
        let mut h = studio();
        let n = h.state().ed.doc.shapes.len();
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::D);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        let copy = h.state().sel_index().unwrap();
        assert_eq!(h.state().ed.names[copy], "sun (2)");
        let before = shape_bounds(&h.state().ed.doc.shapes[copy]).center();
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        let copy = h.state().sel_index().unwrap();
        let after = shape_bounds(&h.state().ed.doc.shapes[copy]).center();
        assert!((after.x - before.x - 5.0).abs() < 0.2, "nudged 0.5 mm");

        h.state_mut().copy_selected();
        h.state_mut().paste();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 2);
    }

    #[test]
    fn paste_a_machine_design_in_a_new_tab_and_group_its_threads() {
        use crate::commands::Action;
        use zigzag::formats::read::{StitchBlock, StitchFile, to_svg};
        // A DST has no thread chart. ZigZag shows a different color
        // for each of the three blocks.
        let blocks = [[30, 30, 30], [200, 40, 40], [30, 90, 170]]
            .into_iter()
            .enumerate()
            .map(|(i, color)| {
                let x = i as f64 * 100.0;
                StitchBlock {
                    color,
                    runs: vec![vec![P::new(x, 0.), P::new(x + 10., 20.), P::new(x + 20., 0.)]],
                    ..Default::default()
                }
            })
            .collect();
        let svg = to_svg(&StitchFile { blocks, opened: true, ..Default::default() });
        let mut h = studio();
        h.state_mut().set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
        h.run_steps(3);
        for action in [Action::SelectAll, Action::Copy, Action::New, Action::Paste] {
            h.state_mut().run_action(action);
            h.run_steps(3);
        }
        let s = h.state_mut();
        assert_eq!(s.sel_indices().len(), 3);
        assert_eq!(s.ed.design.blocks.len(), 3);
        s.run_action(Action::GroupColors);
        assert_eq!(
            s.ws.status,
            tr("This file had no thread colors. Assign matching colors in Threads to group them.")
        );
        s.structural(|d| {
            d.shapes[2].color = d.shapes[0].color;
            Ok(())
        }).unwrap();
        s.run_action(Action::GroupColors);
        assert_eq!(s.ed.design.blocks.len(), 2);
        assert_eq!(s.ed.doc.shapes[0].color, s.ed.doc.shapes[1].color);
    }

    #[test]
    fn paste_in_place_in_front_and_in_back() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <rect id="a" x="10" y="10" width="20" height="20" fill="#a00"/>
          <g id="set">
            <rect id="b" x="40" y="10" width="20" height="20" fill="#0a0"/>
            <rect id="c" x="40" y="40" width="20" height="20" fill="#00a"/>
          </g>
          <rect id="d" x="70" y="70" width="20" height="20" fill="#aa0"/>
        </svg>"##;
        let mut h = studio();
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(3);
        // (Ids without the stitch type the document writes into them.)
        let bare = |id: &str| id.replace("_fill", "");
        let ids = |s: &Studio| -> Vec<String> { s.ed.doc.shapes.iter().map(|x| bare(&x.id)).collect() };
        let at = |s: &Studio, id: &str| s.ed.doc.shapes.iter().position(|x| bare(&x.id) == id).unwrap();
        let centre = |s: &Studio, id: &str| shape_bounds(&s.ed.doc.shapes[at(s, id)]).center();
        let s = h.state_mut();
        assert_eq!(ids(s), ["a", "b", "c", "d"]);

        // In place: where it was, sewn last, selected. Twice lands twice
        // in the same place (no step, as Paste takes).
        s.set_selection(&[at(s, "a")]);
        s.copy_selected();
        s.paste_at(PasteAt::InPlace);
        s.paste_at(PasteAt::InPlace);
        assert_eq!(ids(s), ["a", "b", "c", "d", "a_#2", "a_#3"]);
        assert_eq!(s.sel_indices(), [5]);
        for copy in ["a_#2", "a_#3"] {
            assert!(centre(s, copy).dist(centre(s, "a")) < 1e-6, "{copy}");
        }
        assert!(s.ed.doc.shapes[5].groups.is_empty());
        s.apply_history(crate::app::History::Undo);
        s.apply_history(crate::app::History::Undo);
        assert_eq!(ids(s), ["a", "b", "c", "d"]);

        // In front of one of a group: sewn right after it, in its group.
        s.set_selection(&[at(s, "b")]);
        s.paste_at(PasteAt::Front);
        assert_eq!(ids(s), ["a", "b", "a_#2", "c", "d"]);
        assert_eq!(s.ed.doc.shapes[2].groups, ["set"]);
        assert!(centre(s, "a_#2").dist(centre(s, "a")) < 1e-6, "into the group, and not moved");
        assert_eq!(s.sel_indices(), [2]);
        s.apply_history(crate::app::History::Undo);

        // In back of a whole group: before it, and not in it.
        let set = [at(s, "b"), at(s, "c")];
        s.set_selection(&set);
        s.paste_at(PasteAt::Back);
        assert_eq!(ids(s), ["a", "a_#2", "b", "c", "d"]);
        assert!(s.ed.doc.shapes[1].groups.is_empty());
        s.apply_history(crate::app::History::Undo);

        // With nothing selected: last, and first.
        s.set_selection(&[]);
        s.paste_at(PasteAt::Front);
        assert_eq!(ids(s).last().unwrap(), "a_#2");
        s.apply_history(crate::app::History::Undo);
        s.set_selection(&[]);
        s.paste_at(PasteAt::Back);
        assert_eq!(ids(s)[0], "a_#2");
        assert!(centre(s, "a_#2").dist(centre(s, "a")) < 1e-6);
        s.apply_history(crate::app::History::Undo);

        // A copied group stays a group: beside the group the selection is
        // in, not in the middle of it.
        s.set_selection(&set);
        s.copy_selected();
        s.set_selection(&[at(s, "b")]);
        s.paste_at(PasteAt::Front);
        assert_eq!(ids(s), ["a", "b", "c", "b_#2", "c_#2", "d"]);
        let copied = s.ed.doc.shapes[3].groups.clone();
        assert_eq!(copied.len(), 1);
        assert_ne!(copied, ["set"]);
        assert_eq!(s.ed.doc.shapes[4].groups, copied);
        assert!(centre(s, "b_#2").dist(centre(s, "b")) < 1e-6);
        s.apply_history(crate::app::History::Undo);
        s.set_selection(&[at(s, "c")]);
        s.paste_at(PasteAt::Back);
        assert_eq!(ids(s), ["a", "b_#2", "c_#2", "b", "c", "d"]);
        s.apply_history(crate::app::History::Undo);

        // The order holds through a save and reopen.
        s.set_selection(&[at(s, "a")]);
        s.copy_selected();
        s.set_selection(&[at(s, "c")]);
        s.paste_at(PasteAt::Back);
        assert_eq!(ids(s), ["a", "b", "a_#2", "c", "d"]);
        let saved = s.ed.doc.to_svg().unwrap();
        let again = zigzag::document::Document::from_svg(&saved, "t", None).unwrap();
        // (Its ids say the order then: the copy is the third of five, where
        // the first is.)
        let mid = |k: usize| shape_bounds(&again.shapes[k]).center();
        assert_eq!(again.shapes.len(), 5);
        assert!(mid(2).dist(mid(0)) < 1e-6 && mid(1).dist(mid(0)) > 1.0);

        // ⌘⇧V is Paste in Place, once, and not a Paste as well.
        let n = h.state().ed.doc.shapes.len();
        let was = centre(h.state(), "a");
        h.state_mut().set_selection(&[]);
        h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::V);
        h.run_steps(3);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), n + 1);
        assert_eq!(s.sel_index(), Some(n), "sewn last");
        assert!(shape_bounds(&s.ed.doc.shapes[n]).center().dist(was) < 1e-6);
    }

    #[test]
    fn stitches_added_after_a_stitch_out_show() {
        let mut h = studio();
        let planned = |h: &mut Harness<'_, Studio>| {
            for _ in 0..400 {
                h.run_steps(1);
                if !h.state().ed.dirty && !h.state().ed.planner.pending {
                    return;
                }
            }
            panic!("the plan never came in");
        };
        // Played through to the end: the whole design, not a stitch count.
        h.state_mut().speed = 1e7;
        h.state_mut().toggle_play();
        h.run_steps(3);
        assert!(!h.state().playing);
        assert_eq!(h.state().player, None);
        let before = h.state().ed.design.stitch_count();
        // A duplicate's stitches are past the old end, and show.
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.state_mut().duplicate_selected();
        planned(&mut h);
        let after = h.state().ed.design.stitch_count();
        assert!(after > before);
        assert_eq!(h.state().player, None);
        // Left at the end of the old plan (as playing to the end used to):
        // still the end once a paste adds more.
        h.state_mut().player = Some(after);
        h.state_mut().copy_selected();
        h.state_mut().paste();
        planned(&mut h);
        assert!(h.state().ed.design.stitch_count() > after);
        assert_eq!(h.state().player, None);
        // Scrubbed part way: it stays there.
        h.state_mut().player = Some(100);
        h.state_mut().duplicate_selected();
        planned(&mut h);
        assert_eq!(h.state().player, Some(100));
    }

    #[test]
    fn expanded_brush_art_keeps_editable_contours_and_thread_colors() {
        let mut h = studio();
        let n = h.state().ed.doc.shapes.len();
        let art = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80">
            <g transform="translate(3 7)" id="wave">
                <path fill="#205060" d="M0 5 Q45 0 100 22 Q45 11 0 5Z"/>
                <path fill="#009966" d="M2 10 Q34 15 99 56 Q34 22 2 10Z"/>
            </g></svg>"##;
        h.event(egui::Event::Paste(art.into()));
        h.run_steps(3);
        let d = &h.state().ed.doc;
        assert_eq!(d.shapes.len(), n + 2);
        assert_eq!(d.shapes[n].color, [32, 80, 96]);
        assert_eq!(d.shapes[n + 1].color, [0, 153, 102]);
        assert!(d.edit_path(n).unwrap()[0].closed);
        assert!(d.edit_path(n + 1).unwrap()[0].closed);
    }

    #[test]
    fn fresh_svg_replaces_clipboard_data_and_plain_text_is_ignored() {
        let mut h = studio();
        let sun = index_of(&h, "sun");
        let n = h.state().ed.doc.shapes.len();
        h.state_mut().select_index(Some(sun));
        h.state_mut().copy_selected();
        h.run_steps(2);
        for text in ["ordinary text", "<svg malformed", "<html/>"] {
            h.event(egui::Event::Paste(text.to_string()));
            h.run_steps(3);
            assert_eq!(h.state().ed.doc.shapes.len(), n);
        }
        let drawing = r##"<?xml version="1.0"?><!-- vector -->
            <svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10">
            <rect width="4" height="4" fill="#ff00ff"/><circle cx="7" cy="7" r="1" fill="#008888"/></svg>"##;
        h.event(egui::Event::Paste(drawing.into()));
        h.run_steps(3);
        assert_eq!(h.state().sel_indices().len(), 2);
        assert_eq!(h.state().ed.doc.shapes[n].color, [255, 0, 255]);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n);
    }

    #[test]
    fn a_held_arrow_is_one_edit_and_a_new_tap_is_another() {
        let mut h = studio();
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        let x = h.state().selection_bounds().center().x;
        for _ in 0..5 {
            h.key_down(Key::ArrowRight);
            h.run_steps(2);
        }
        h.key_up(Key::ArrowRight);
        h.run_steps(1);
        assert_eq!(h.state().ed.undo.len(), 1);
        assert!((h.state().selection_bounds().center().x - x - 25.).abs() < 0.01);
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().ed.undo.len(), 2);
        for _ in 0..2 {
            h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
            h.run_steps(2);
        }
        assert!((h.state().selection_bounds().center().x - x).abs() < 0.01);
    }

    #[test]
    fn a_copy_goes_on_the_system_clipboard_so_the_os_sends_a_paste() {
        let mut h = studio();
        let n = h.state().ed.doc.shapes.len();
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.run_steps(1);
        h.state_mut().copy_selected();
        let svg = h.state().layout.system_clipboard.clone().expect("waiting");
        let copied = zigzag::document::Document::from_svg(&svg, "clip", None).unwrap();
        assert_eq!(copied.shapes.len(), 1, "the clipboard SVG holds the copy");
        h.run_steps(1);
        assert!(
            h.state().layout.system_clipboard.is_none(),
            "handed to egui"
        );
        // Cmd+V then arrives as that text pasted: the copy.
        h.event(egui::Event::Paste(svg));
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        // With a picture on the OS clipboard (copied in another app), it
        // arrives as an image paste: the Trace Image window, to place it,
        // and not the copy again.
        let image = egui::ColorImage::new([40, 30], vec![egui::Color32::from_gray(60); 40 * 30]);
        h.event(egui::Event::PasteImage(std::sync::Arc::new(image)));
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        let t = h.state().trace.as_ref().expect("the Trace Image window");
        assert!(matches!(t.target, crate::trace_ui::Target::Place));
        assert_eq!(t.name, "Pasted image");
    }

    #[test]
    fn shift_click_multi_select_and_mirror_buttons() {
        let mut h = studio();
        let sun = index_of(&h, "sun");
        let swoosh = index_of(&h, "swoosh");
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.state_mut().set_selection(&[sun, swoosh]);
        h.run_steps(2);
        assert_eq!(h.state().sel_indices().len(), 2);
        let b = h.state().selection_bounds();
        h.get_by_label("Flip Horizontal").click();
        h.run_steps(3);
        let b2 = h.state().selection_bounds();
        assert!((b2.center().x - b.center().x).abs() < 1.0 && (b2.width() - b.width()).abs() < 1.0);
        assert_eq!(
            h.state().sel_indices().len(),
            2,
            "selection survives the edit"
        );
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    #[test]
    fn merge_error_dialog_shows_the_cause_the_solution_and_closes_on_ok() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1200.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(2);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="a" d="M10 10 L20 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 10 L40 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
        </svg>"##;
        h.state_mut()
            .set_document(Document::from_svg(svg, "runs", None).unwrap());
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(1);
        h.state_mut().run_action(crate::commands::Action::MergeRuns);
        h.run_steps(3);
        assert!(
            h.query_all_by_label("Couldn't merge the run segments")
                .count()
                >= 2
        );
        assert!(
            h.query_by_label_contains("aren't touching within 0.1 mm")
                .is_some()
        );
        assert!(h.query_by_label_contains("Move or extend").is_some());
        h.get_by_label("OK").click();
        h.run_steps(2);
        assert!(h.state().layout.merge_error.is_none());
        assert_eq!(h.state().ed.doc.shapes.len(), 2);
    }
}

/// The icon of a Pathfinder operation's button.
pub fn pathfinder_icon(op: zigzag::document::Pathfinder) -> crate::icons::Icon {
    use crate::icons::Icon;
    use zigzag::document::Pathfinder as P;
    match op {
        P::Unite => Icon::PathUnite,
        P::MinusFront => Icon::PathMinusFront,
        P::Intersect => Icon::PathIntersect,
        P::Exclude => Icon::PathExclude,
        P::Divide => Icon::PathDivide,
        P::Trim => Icon::PathTrim,
        P::Merge => Icon::PathMerge,
        P::Crop => Icon::PathCrop,
        P::Outline => Icon::PathOutline,
        P::MinusBack => Icon::PathMinusBack,
    }
}

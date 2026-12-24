//! Document tabs: several files open at once, one strip of tabs over the
//! canvas, as in VectorCraft and Illustrator.
//!
//! The document in front lives in `Studio`'s own fields (`doc`, `design`,
//! `undo`, `view`…), so everything else in the studio works on it unchanged.
//! The others are parked in [`Tab`]s. Switching swaps the two: the one in
//! front goes into its slot and the chosen one comes out of its own, leaving
//! a small husk in the slot of whichever is in front.
//!
//! Closing a tab with unsaved changes asks first. So does quitting (as
//! VectorCraft does), though nothing is lost by not saving then: every tab
//! comes back next time, unsaved changes and all (see `session.rs`). The
//! question is whether the files should have them.

use crate::app::{Snap, Studio};
use crate::canvas::View;
use crate::icons::{self, Icon};
use crate::theme::pal_ui;
use eframe::egui::{self, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use zigzag::checks::Issue;
use zigzag::design::{Design, PlanCache};
use zigzag::document::Document;
use zigzag::i18n::tr;
use zigzag::{tr, trn};

/// The height of the tab strip: a panel header's, so the strip and the
/// docks' first headers line up.
pub const STRIP_H: f32 = crate::dock::HEADER_H;
/// A tab's width bounds.
const TAB_MIN: f32 = 96.0;
const TAB_MAX: f32 = 220.0;
/// The » and + buttons.
const BUTTON_W: f32 = 30.0;

/// Whether a tab's × comes before its title (macOS) or after it.
const CLOSE_BEFORE_TITLE: bool = cfg!(target_os = "macos");

/// A document that isn't in front: everything that belongs to it.
pub struct Tab {
    pub(crate) doc: Document,
    stable: Document,
    design: Design,
    issues: Vec<Issue>,
    ignored: Vec<Issue>,
    pub(crate) names: Vec<String>,
    pub(crate) dirty: bool,
    plan_failed: bool,
    plan_ms: f64,
    plan_generation: u64,
    pub(crate) modified: bool,
    pub(crate) selected: Option<usize>,
    pub(crate) multi: Vec<usize>,
    images: Vec<String>,
    isolated: Vec<String>,
    expanded: HashSet<String>,
    open_runs: std::collections::HashMap<String, HashSet<usize>>,
    pub(crate) view: View,
    fit_pending: bool,
    hoop_custom: bool,
    undo: Vec<Document>,
    redo: Vec<Document>,
    player: Option<usize>,
    plan_cache: PlanCache,
    /// The document as last written to its recovery file.
    pub(crate) saved: Option<(u64, Snap)>,
    /// Which recovery file is its (see `session::recovery_file`).
    pub(crate) rec: u32,
    /// Its plan as kept beside its recovery file.
    pub(crate) plan: crate::session::KeptPlan,
    /// Its conversation with the agent (each document has its own).
    pub(crate) chat: crate::agent::Chat,
    /// Its conversion to artwork, if it's a stitch file.
    convert: crate::convert_review::ConvertReview,
    /// What the agent deleted from it (see `Editor::deleted_names`).
    deleted_names: Vec<String>,
}

impl Tab {
    fn blank(rec: u32) -> Tab {
        let doc = Document::empty();
        Tab {
            stable: doc.clone(),
            doc,
            design: Design::default(),
            issues: Vec::new(),
            ignored: Vec::new(),
            names: Vec::new(),
            dirty: true,
            plan_failed: false,
            plan_ms: 0.0,
            plan_generation: 0,
            modified: false,
            selected: None,
            multi: Vec::new(),
            images: Vec::new(),
            isolated: Vec::new(),
            expanded: HashSet::new(),
            open_runs: Default::default(),
            view: View::default(),
            fit_pending: true,
            hoop_custom: false,
            undo: Vec::new(),
            redo: Vec::new(),
            player: None,
            plan_cache: PlanCache::default(),
            saved: None,
            rec,
            plan: Default::default(),
            chat: Default::default(),
            convert: Default::default(),
            deleted_names: Vec::new(),
        }
    }

    /// What's left in a tab's place while it's swapped with the document
    /// in front: nothing of its own.
    fn husk() -> Tab {
        Tab::blank(0)
    }

    pub(crate) fn design(&self) -> &Design {
        &self.design
    }

    /// The view it's drawn through while it isn't in front: its own, once
    /// it has been fitted to the canvas; until then `live`'s.
    pub(crate) fn view_or(&self, live: View) -> View {
        if self.fit_pending { live } else { self.view }
    }

    /// The view it's drawn through from now on, set while it isn't in
    /// front (and kept when it comes to the front: it isn't fitted over).
    pub(crate) fn view_set(&mut self, view: View) {
        self.view = view;
        self.fit_pending = false;
    }

    /// Its plan is of the document as it is (it was planned when it was
    /// last in front, and hasn't changed since).
    pub(crate) fn plan_is_current(&self) -> bool {
        !self.dirty && !self.plan_failed
    }

    /// The plan it shows, and what the checks found in it.
    pub(crate) fn plan_shown(&self) -> (&Design, &[Issue]) {
        (&self.design, &self.issues)
    }

    /// The selected object's index.
    pub(crate) fn sel_index(&self) -> Option<usize> {
        self.selected
            .and_then(|uid| self.doc.shapes.iter().position(|s| s.uid == uid))
    }
}

/// Something done to the tabs from the strip, applied at the start of the
/// next frame (not halfway through one, where the frame's edit tracking
/// would take the switch for an edit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabOp {
    Switch(usize),
    Close(usize),
    CloseOthers(usize),
    New,
    Move { from: usize, to: usize },
}

pub struct Tabs {
    /// One per open document, in order. The one at `active` is a husk:
    /// that document is in `Studio`'s own fields.
    pub(crate) list: Vec<Tab>,
    pub(crate) active: usize,
    /// The next recovery file number.
    pub(crate) next_rec: u32,
    pub(crate) pending: Option<TabOp>,
    /// Asking whether to save the tab in front before closing it.
    pub(crate) asking: bool,
    /// Quitting: asking about unsaved changes first, or going.
    pub(crate) quit: Quit,
    /// The unsaved changes couldn't be kept for next time, so not saving
    /// them now loses them.
    pub(crate) unkept: bool,
    /// The file of the document in front was changed outside ZigZag:
    /// asking before saving over it, and what follows the save.
    pub(crate) outside: Option<AfterSave>,
    /// The document those two ask about (its recovery number).
    pub(crate) about: u32,
    /// A tab being dragged to another place: (its index, the pointer's x
    /// offset from the tab's left edge).
    drag: Option<(usize, f32)>,
    /// The tab opened last and the one that was in front when it was
    /// (their recovery numbers), until another tab is brought forward:
    /// closed before then, it gives way to the one it was opened from.
    opened_from: Option<(u32, u32)>,
    /// How far along the strip is scrolled, when the tabs don't all fit.
    scroll: f32,
    /// The tab last brought into view: which one (its recovery number), how
    /// wide, and in how much room.
    brought: Option<(u32, f32, f32)>,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs {
            list: vec![Tab::blank(0)],
            active: 0,
            next_rec: 1,
            pending: None,
            asking: false,
            quit: Quit::No,
            unkept: false,
            outside: None,
            about: 0,
            drag: None,
            opened_from: None,
            scroll: 0.0,
            brought: None,
        }
    }
}

/// What the strip shows for one tab.
#[derive(Clone, Debug)]
pub struct TabInfo {
    pub name: String,
    pub modified: bool,
    pub path: Option<std::path::PathBuf>,
}

/// A document with no name: what agents see it called.
const UNTITLED: &str = "Untitled";

pub(crate) fn display_name(doc: &Document) -> String {
    if doc.name.is_empty() {
        UNTITLED.into()
    } else {
        doc.name.clone()
    }
}

/// A tab's name as it's shown: "Untitled" in the language in use.
pub(crate) fn shown_name(name: String) -> String {
    if name == UNTITLED {
        tr("Untitled").into()
    } else {
        name
    }
}

impl Studio {
    pub fn tab_count(&self) -> usize {
        self.tabs.list.len()
    }

    pub fn active_tab(&self) -> usize {
        self.tabs.active
    }

    /// Every tab's name, unsaved state and file, in order.
    pub fn tab_infos(&self) -> Vec<TabInfo> {
        (0..self.tab_count())
            .map(|i| {
                if i == self.tabs.active {
                    TabInfo {
                        name: display_name(&self.ed.doc),
                        modified: self.ed.modified,
                        path: self.ed.doc.path.clone(),
                    }
                } else {
                    let t = &self.tabs.list[i];
                    TabInfo {
                        name: display_name(&t.doc),
                        modified: t.modified,
                        path: t.doc.path.clone(),
                    }
                }
            })
            .collect()
    }

    /// The tab with `path` open, if one has it.
    pub fn tab_with_path(&self, path: &Path) -> Option<usize> {
        self.lookup_tab(path, &mut Default::default())
    }

    // Reuse filesystem lookups within a Browse selection. Inspect the
    // current tabs every time since they may be closed or reordered.
    pub(crate) fn lookup_tab(
        &self,
        path: &Path,
        paths: &mut std::collections::HashMap<PathBuf, PathBuf>,
    ) -> Option<usize> {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = canon(path);
        (0..self.tab_count()).find(|&i| {
            let doc = if i == self.tabs.active { &self.ed.doc } else { &self.tabs.list[i].doc };
            let Some(p) = doc.path.as_deref() else { return false };
            if p == path || p == want {
                return true;
            }
            if let Some(here) = paths.get(p) {
                return *here == want;
            }
            let here = canon(p);
            let same = here == want;
            paths.insert(p.to_owned(), here);
            same
        })
    }

    fn has_pending_drawing(&self) -> bool {
        self.ws.can_finish_pen(false)
            || self.ws.view_tools.curve.pts.len() >= 2
            || self.ws.column.pts.len() >= 4
    }

    /// The tools keep their points outside the document until the path
    /// ends. Finish them before saving or deciding whether to discard it.
    pub(crate) fn finish_document_input(&mut self) {
        self.finish_typing();
        if self.ws.can_finish_pen(false) {
            self.finish_pen(false);
        }
        if self.ws.view_tools.curve.pts.len() >= 2 {
            self.finish_curvature(false);
        }
        if self.ws.column.pts.len() >= 4 {
            self.finish_column();
        }
    }

    /// The tab in front has nothing in it worth keeping: no file, no
    /// objects, no history.
    pub fn tab_is_blank(&self) -> bool {
        self.ed.doc.path.is_none()
            && !self.is_pattern_tab()
            && !self.ed.modified
            && self.ed.doc.shapes.is_empty()
            && self.ed.doc.references.is_empty()
            && !self.images.import_busy()
            && !self.has_pending_drawing()
            && self.ed.undo.is_empty()
    }

    /// Propagate an edited machine profile to any non-active open tabs set up
    /// for that machine.
    pub(crate) fn update_inactive_tabs_machine(&mut self, p: &zigzag::machine::profile::Profile) {
        for (i, t) in self.tabs.list.iter_mut().enumerate() {
            if i == self.tabs.active || t.doc.settings.machine.as_deref() != Some(p.id.as_str()) {
                continue;
            }
            let blank = t.doc.path.is_none()
                && !t.modified
                && t.doc.shapes.is_empty()
                && t.doc.references.is_empty()
                && t.undo.is_empty();
            let old_hoop = t.doc.settings.hoop;
            p.apply(&mut t.doc.settings, !blank);
            t.hoop_custom = false;
            if blank {
                p.apply(&mut t.stable.settings, false);
                if t.doc.settings.hoop != old_hoop {
                    t.fit_pending = true;
                }
            }
        }
    }

    /// Swap the document in front with tab `i`'s.
    fn swap_live(&mut self, i: usize) {
        let mut t = std::mem::replace(&mut self.tabs.list[i], Tab::husk());
        self.swap_doc(&mut t);
        self.session.swap_doc(&mut t.saved, &mut t.rec, &mut t.plan);
        self.agent.swap_chat(&mut t.chat);
        std::mem::swap(&mut self.convert, &mut t.convert);
        self.tabs.list[i] = t;
    }

    /// Swap the document in front with `t`'s: the document and what's
    /// shown of it, not its recovery file or its chat.
    fn swap_doc(&mut self, t: &mut Tab) {
        use std::mem::swap;
        swap(&mut self.ed.doc, &mut t.doc);
        swap(&mut self.ed.stable, &mut t.stable);
        swap(&mut self.ed.design, &mut t.design);
        swap(&mut self.ed.issues, &mut t.issues);
        swap(&mut self.ed.ignored, &mut t.ignored);
        swap(&mut self.ed.names, &mut t.names);
        swap(&mut self.ed.dirty, &mut t.dirty);
        swap(&mut self.ed.planner.failed, &mut t.plan_failed);
        swap(&mut self.ed.plan_ms, &mut t.plan_ms);
        swap(&mut self.ed.plan_generation, &mut t.plan_generation);
        swap(&mut self.ed.modified, &mut t.modified);
        swap(&mut self.ed.selected, &mut t.selected);
        swap(&mut self.ed.multi, &mut t.multi);
        swap(&mut self.ed.images, &mut t.images);
        swap(&mut self.ed.isolated, &mut t.isolated);
        swap(&mut self.layout.expanded, &mut t.expanded);
        swap(&mut self.layout.open_runs, &mut t.open_runs);
        swap(&mut self.ws.view, &mut t.view);
        swap(&mut self.fit_pending, &mut t.fit_pending);
        swap(&mut self.hoop_custom, &mut t.hoop_custom);
        swap(&mut self.ed.undo, &mut t.undo);
        swap(&mut self.ed.redo, &mut t.redo);
        self.find_stitch = Default::default();
        swap(&mut self.player, &mut t.player);
        swap(&mut self.ed.plan_cache, &mut t.plan_cache);
        swap(&mut self.ed.deleted_names, &mut t.deleted_names);
    }

    /// A copy of the document in front, to keep aside: a lesson's, which
    /// the teacher works on beside the person's own (see `teach`). It has
    /// no recovery file and no chat, and is in no tab.
    pub(crate) fn copy_aside(&self, fit: bool) -> Tab {
        Tab {
            fit_pending: fit,
            modified: self.ed.modified,
            doc: self.ed.doc.clone(),
            stable: self.ed.doc.clone(),
            design: self.ed.design.clone(),
            issues: self.ed.issues.clone(),
            ignored: self.ed.ignored.clone(),
            names: self.ed.names.clone(),
            dirty: !self.plan_is_current(),
            plan_ms: self.ed.plan_ms,
            plan_generation: self.ed.plan_generation,
            selected: self.ed.selected,
            multi: self.ed.multi.clone(),
            view: self.ws.view,
            hoop_custom: self.hoop_custom,
            ..Tab::blank(u32::MAX)
        }
    }

    /// Put `t`'s document in front and the one in front in `t`, as a
    /// change of tab does, the recovery file and the chat staying as they
    /// are: while a copy kept aside is in front, nothing is written for
    /// recovery (see `keep_session_at`).
    pub(crate) fn swap_aside(&mut self, t: &mut Tab) {
        self.leave_tab();
        self.swap_doc(t);
        self.enter_tab();
    }

    /// The tab holding the document with recovery number `rec`.
    pub(crate) fn tab_of(&self, rec: u32) -> Option<usize> {
        if self.session.rec == rec {
            return Some(self.tabs.active);
        }
        (0..self.tab_count()).find(|&i| i != self.tabs.active && self.tabs.list[i].rec == rec)
    }

    /// The tab whose agent is working, if one is (only one works at a time).
    pub fn agent_tab(&self) -> Option<usize> {
        if self.agent.running() {
            return Some(self.tabs.active);
        }
        (0..self.tab_count()).find(|&i| i != self.tabs.active && self.tabs.list[i].chat.running())
    }

    /// Do `f` with tab `i`'s document in front, without showing it: the
    /// agent working on a document that isn't in front still edits that
    /// one. Nothing under way in the one in front is let go (calls wait
    /// while it is, see `handle_mcp`); a plan out on the worker for either
    /// is made again when it's back in front.
    pub(crate) fn visit<R>(&mut self, i: usize, f: impl FnOnce(&mut Studio) -> R) -> R {
        let a = self.tabs.active;
        if i == a || i >= self.tab_count() {
            return f(self);
        }
        let park = |s: &mut Studio| {
            if s.ed.planner.pending {
                s.ed.dirty = true;
            }
            s.ed.planner.superseded();
        };
        park(self);
        // (What's being watched while comments are pinned is the document
        // in front, which this doesn't change.)
        let watch = self.review.watch_kept();
        let plan_cut_a = std::mem::replace(&mut self.ed.plan_cut, false);
        self.swap_live(a);
        self.swap_live(i);
        self.tabs.active = i;
        // (What's kept by plan number or memo was the other document's.)
        self.ed.replans += 1;
        self.ed.clear_memos();
        let r = f(self);
        self.review.watch_put(watch);
        // (Its changes are kept for recovery like any other's.)
        self.session.behind = true;
        park(self);
        self.swap_live(i);
        self.swap_live(a);
        self.tabs.active = a;
        self.ed.plan_cut = plan_cut_a;
        // (What's kept by plan number or memo was the other document's a moment ago.)
        self.ed.replans += 1;
        self.ed.clear_memos();
        r
    }

    /// Before the document in front goes away: finish what's under way on
    /// it (typing, a preview, a drag) so nothing carries over to the next.
    fn leave_tab(&mut self) {
        self.rulers = Default::default();
        self.pattern_editor = None;
        // (Its chat written down while its document is still in front.)
        self.keep_chat();
        self.finish_document_input();
        self.ws.close_rotate_dialog(&mut self.ed);
        self.ws.cancel_drag(&mut self.ed);
        self.after_ws();
        self.cancel_previews();
        // (The share panel is this document's.)
        self.share.open = None;
        self.forget_zoom_back();
        self.layout.offset_dialog = None;
        self.layout.cleanup_dialog = None;
        self.layout.swatch_dialog = None;
        self.layout.recolor_dialog = None;
        self.layout.convert_dialog = None;
        self.layout.merge_error = None;
        self.call_off_bracket();
        self.lettering.edit = None;
        self.close_picker();
        self.let_go_of_route();
        self.forget_planned_after();
        self.dock_ui.image_drag = None;
        self.dock_ui.layer_drag = None;
        self.ed.drag_preview = None;
        // (A corner being rounded shows in the shapes: put them back.)
        self.cancel_point_drag();
        self.ws.reset_for_document();
        self.playing = false;
        self.ed.pending_history = None;
        if self.ed.editing {
            // A slider drag in progress: what it did so far is the edit.
            self.ed.stable = self.ed.doc.clone();
            self.ed.editing = false;
        }
        // A plan still out on the worker is for this document: plan again
        // when it's back in front.
        if self.ed.planner.pending || self.ed.plan_cut {
            self.ed.dirty = true;
        }
        self.ed.planner.superseded();
    }

    /// After a document comes to the front.
    fn enter_tab(&mut self) {
        self.ws.hovered = None;
        // A different plan on screen: what's kept by plan number or memo
        // (bounds, density, satin rails, connections, stops, stitch meshes)
        // is out of date.
        self.ed.replans += 1;
        self.ed.clear_memos();
        self.leave_review();
        // Planned here or on the worker as this document's own plans go,
        // not the last one's. One with stitches to show while it's planned
        // again (kept from last time, or from before an edit an agent made
        // at the back) shows them, rather than holding the window up.
        // And one never planned, with a lot in it, isn't planned here first.
        let slow = self.ed.plan_ms > crate::planner::SLOW_MS
            || (self.ed.dirty && (self.ed.design.stitch_count() > 0 || self.heavy_to_plan()));
        self.ed.planner.entered(slow);
        // (Stitches taken out for show were the last document's: this
        // one's plan is whole, or `dirty` says it's to be made again.)
        self.ed.plan_cut = false;
        // (Fonts that came while it was at the back, or that it lacks.)
        self.check_document_fonts();
    }

    /// Bring tab `j` to the front.
    pub fn switch_tab(&mut self, j: usize) {
        if j == self.tabs.active || j >= self.tab_count() {
            return;
        }
        // (Tabs are the person's documents: never a lesson's copy of one.
        // A lesson stays with the tab it was given in.)
        self.teach_leave_tab();
        self.forget_zoom_back();
        // (Another tab looked at: the one opened last is a tab like any
        // other from here on.)
        self.tabs.opened_from = None;
        self.leave_tab();
        let a = self.tabs.active;
        self.swap_live(a);
        self.swap_live(j);
        self.tabs.active = j;
        self.enter_tab();
    }

    /// Open a new, empty tab after the one in front and bring it forward.
    pub fn new_tab(&mut self) {
        self.teach_leave_tab();
        let from = self.session.rec;
        self.leave_tab();
        let a = self.tabs.active;
        self.swap_live(a);
        // What came out of the slot is the husk: replace it with the new,
        // empty document, and give the new slot a husk of its own.
        let rec = self.tabs.next_rec;
        self.tabs.next_rec += 1;
        let mut fresh = Tab::blank(rec);
        let at = a + 1;
        self.tabs.list.insert(at, Tab::blank(0));
        self.tabs.active = at;
        // (Swapping with `fresh` puts the empty document in front.)
        std::mem::swap(&mut self.tabs.list[at], &mut fresh);
        self.swap_live(at);
        self.tabs.opened_from = Some((rec, from));
        self.enter_tab();
        self.start_on_machine();
    }

    /// Before opening a document: use the tab in front if it's blank, else
    /// open a new one.
    pub fn make_room_for_document(&mut self) {
        if !self.tab_is_blank() {
            self.new_tab();
        }
    }

    /// Open `doc`: in a new tab (or the blank one in front). A file that's
    /// already open comes to the front instead, keeping its changes; the
    /// one in front is read again from disk only if it has none. False if
    /// `doc` wasn't used.
    pub fn open_document(&mut self, doc: Document) -> bool {
        let existing = doc.path.as_deref().and_then(|p| self.tab_with_path(p));
        self.open_document_at(doc, existing)
    }

    pub(crate) fn open_document_at(&mut self, doc: Document, existing: Option<usize>) -> bool {
        if let Some(i) = existing {
            if i != self.tabs.active {
                self.switch_tab(i);
                return false;
            }
            self.finish_document_input();
            if self.ed.modified {
                return false;
            }
        } else {
            self.make_room_for_document();
        }
        self.set_document(doc);
        true
    }

    /// Close tab `i`, asking first if it has unsaved changes.
    pub fn close_tab(&mut self, i: usize) {
        self.teach_own_design();
        if i >= self.tab_count() {
            return;
        }
        let modified = if i == self.tabs.active {
            self.finish_document_input();
            self.ed.modified
        } else {
            self.tabs.list[i].modified
        };
        if modified {
            // Ask with it in front, so it's clear what's being closed.
            self.switch_tab(i);
            self.tabs.asking = true;
            self.tabs.about = self.session.rec;
        } else {
            self.discard_tab(i);
        }
    }

    /// Close tab `i` without asking. The last tab closed leaves an empty
    /// document.
    pub fn discard_tab(&mut self, i: usize) {
        self.teach_own_design();
        if i >= self.tab_count() {
            return;
        }
        let rec = if i == self.tabs.active {
            self.session.rec
        } else {
            self.tabs.list[i].rec
        };
        // (A lesson given in it goes with it.)
        self.teach_closing(rec);
        self.dock_ui.satin_amounts.retain(|&(tab, _), _| tab != rec);
        self.detach_pattern_tabs(rec);
        self.images.cancel_import_for(rec);
        if self.tab_count() == 1 {
            self.leave_tab();
            // (Its chat goes with it.)
            self.agent.new_chat();
            self.set_document(self.blank_document());
            self.forget_review(rec);
            self.agent.forget_document();
            self.session.forget_recovery(rec);
            self.ws.status = tr("Closed.").into();
            return;
        }
        let name = shown_name(self.tab_infos()[i].name.clone());
        if i == self.tabs.active {
            // The tab it was opened from comes back, if no other has
            // been looked at since (a new tab opened and closed again
            // would otherwise leave the design to its right in front, a
            // different one each time). Else the next tab to the right
            // comes forward (the left one at the end).
            let back = self
                .tabs
                .opened_from
                .filter(|&(opened, _)| opened == rec)
                .and_then(|(_, from)| self.tab_of(from))
                .filter(|&k| k != i);
            let next = back.unwrap_or(if i + 1 < self.tab_count() { i + 1 } else { i - 1 });
            self.switch_tab(next);
        }
        // Its chat goes with it, and an agent working on it stops.
        // (And its notes and versions: nothing is left to pin them to.)
        self.review.notes.retain(|n| n.tab != rec);
        self.review.turns.retain(|t| t.tab != rec);
        let mut gone = self.tabs.list.remove(i);
        if gone.chat.running() {
            self.agent.stop_parked(&mut gone.chat);
        }
        if self.tabs.active > i {
            self.tabs.active -= 1;
        }
        self.session.forget_recovery(rec);
        self.ws.status = tr!("Closed {name}.", name = name);
    }

    /// Move tab `from` to `to` (both in the order as it is now).
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let n = self.tab_count();
        if from >= n || to >= n || from == to {
            return;
        }
        let t = self.tabs.list.remove(from);
        self.tabs.list.insert(to, t);
        let a = self.tabs.active;
        self.tabs.active = if a == from {
            to
        } else if from < a && to >= a {
            a - 1
        } else if from > a && to <= a {
            a + 1
        } else {
            a
        };
    }

    /// Apply what the strip asked for last frame. Called at the start of a
    /// frame, with the keyboard's tab shortcuts.
    pub fn apply_tab_op(&mut self, ctx: &egui::Context) {
        // ⌃Tab / ⌃⇧Tab: the next and previous tab (as in Illustrator). (Not
        // behind a dialog: a question is about the tab in front.)
        let (next, prev) = if self.keys_dialog.is_some() || self.keys_held(ctx) {
            (false, false)
        } else {
            ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::CTRL, Key::Tab),
                    i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab),
                )
            })
        };
        let n = self.tab_count();
        if self.pending_tab_op_none() && n > 1 {
            if next {
                self.tabs.pending = Some(TabOp::Switch((self.tabs.active + 1) % n));
            } else if prev {
                self.tabs.pending = Some(TabOp::Switch((self.tabs.active + n - 1) % n));
            }
        }
        let Some(op) = self.tabs.pending.take() else {
            return;
        };
        match op {
            TabOp::Switch(i) => self.switch_tab(i),
            TabOp::Close(i) => self.close_tab(i),
            TabOp::CloseOthers(i) => {
                // Unsaved ones stay (their changes are worth a question each).
                self.switch_tab(i);
                let mut k = self.tab_count();
                while k > 0 {
                    k -= 1;
                    if k != self.tabs.active && !self.tabs.list[k].modified {
                        self.discard_tab(k);
                    }
                }
                let left = self.tab_count() - 1;
                if left > 0 {
                    self.ws.status = trn!(
                        "Kept {n} tab with unsaved changes open.",
                        "Kept {n} tabs with unsaved changes open.",
                        n = left
                    );
                }
            }
            TabOp::New => {
                self.new_tab();
                self.ws.status = tr("New document.").into();
            }
            TabOp::Move { from, to } => self.move_tab(from, to),
        }
        ctx.request_repaint();
    }

    /// A question about the document in front, or about them all, waits for
    /// its answer: whether to save before closing or quitting, or over a
    /// file changed meanwhile, or to export a design that's too big.
    pub(crate) fn asking(&self) -> bool {
        self.tabs.asking
            || self.tabs.outside.is_some()
            || self.tabs.quit == Quit::Asking
            || self.export_held.is_some()
    }

    /// Whether files wait to be opened: they would come in front of the
    /// document a question is about. (They're looked for again shortly.)
    pub(crate) fn opens_later(&self, ctx: &egui::Context) -> bool {
        if self.asking() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.asking()
    }

    /// The document that whether to save is asked about, back in front if
    /// anything else has come there since: the answer is about that one,
    /// and what's in front is what's saved and closed. False if it's gone,
    /// and the question with it.
    fn asked_about_in_front(&mut self) -> bool {
        let Some(i) = self.tab_of(self.tabs.about) else {
            self.tabs.asking = false;
            self.tabs.outside = None;
            return false;
        };
        self.switch_tab(i);
        true
    }

    fn pending_tab_op_none(&self) -> bool {
        self.tabs.pending.is_none()
    }

    /// The tab strip over the canvas.
    pub fn doc_tabs(&mut self, ui: &mut egui::Ui) {
        let p = pal_ui(ui);
        let strip = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(strip, 0.0, p.dock);
        let infos: Vec<TabInfo> = self
            .tab_infos()
            .into_iter()
            .map(|t| TabInfo {
                name: shown_name(t.name),
                ..t
            })
            .collect();
        let active = self.tabs.active;
        // The tab whose agent is working shows it (wherever it is).
        let working = self.agent_tab();
        let time = ui.input(|i| i.time);
        let font = egui::FontId::proportional(12.0);
        // Each tab sized to its name, within bounds.
        let galleys: Vec<_> = infos
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let color = if i == active { p.text } else { p.secondary };
                painter.layout_no_wrap(t.name.clone(), font.clone(), color)
            })
            .collect();
        let widths: Vec<f32> = galleys
            .iter()
            .map(|g| (g.size().x + 46.0).clamp(TAB_MIN, TAB_MAX))
            .collect();
        let room = strip.width() - BUTTON_W;
        let overflow = widths.iter().sum::<f32>() > room;
        let room = room - if overflow { BUTTON_W } else { 0.0 };
        // Two fingers along the strip, or a wheel over it, move the tabs.
        if overflow && ui.rect_contains_pointer(strip) {
            let by = ui.input(|i| i.smooth_scroll_delta);
            self.tabs.scroll -= if by.x.abs() >= by.y.abs() { by.x } else { by.y };
        }
        // The tab in front comes into view when it's another one, or the
        // room changes; otherwise they stay where they were scrolled to
        // (as when one of the others is closed).
        let front = widths.get(active).map(|w| (self.session.rec, *w, room));
        let bring = front != self.tabs.brought;
        self.tabs.brought = front;
        self.tabs.scroll = strip_scroll(&widths, room, self.tabs.scroll, bring.then_some(active));
        let view = Rect::from_min_size(strip.min, Vec2::new(room, strip.height()));
        // The strip's bottom edge, broken under the tab in front.
        let base = strip.bottom() - 0.5;
        let mut x = strip.left() - (self.tabs.scroll * ui.pixels_per_point()).round() / ui.pixels_per_point();
        let mut shown: Vec<(usize, Rect)> = Vec::new();
        let mut op = None;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let dragging = self.tabs.drag;
        for (i, w) in widths.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(x, strip.top()), Vec2::new(*w, STRIP_H));
            x += w;
            // (One being dragged is under the pointer, wherever its place is.)
            if (r.right() > view.left() + 0.5 && r.left() < view.right() - 0.5)
                || dragging.is_some_and(|(d, _)| d == i)
            {
                shown.push((i, r));
            }
        }
        // (Those at the ends may be cut off by the edge.)
        let whole = ui.clip_rect();
        ui.set_clip_rect(whole.intersect(view));
        let painter = ui.painter().clone();
        for &(i, r) in &shown {
            let is_active = i == active;
            let id = ui.scope_id().with(("doc-tab", i));
            let resp = ui.interact(r, id, Sense::click_and_drag());
            let name = &infos[i].name;
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Tab,
                    true,
                    is_active,
                    tr!("{name} tab", name = name),
                )
            });
            // The tab being dragged is drawn under the pointer.
            let draw = match (dragging, pointer) {
                (Some((d, grab)), Some(pt)) if d == i => r.translate(Vec2::new(
                    (pt.x - grab - r.left())
                        .clamp(strip.left() - r.left(), strip.left() + room - r.right()),
                    0.0,
                )),
                _ => r,
            };
            if is_active {
                painter.rect_filled(draw, 0.0, p.desk);
            } else if resp.hovered() {
                painter.rect_filled(draw, 0.0, p.hover);
            }
            painter.line_segment(
                [draw.right_top(), draw.right_bottom()],
                Stroke::new(1.0, p.separator),
            );
            if !is_active {
                painter.line_segment(
                    [Pos2::new(draw.left(), base), Pos2::new(draw.right(), base)],
                    Stroke::new(1.0, p.separator),
                );
            }
            let (x_center, title_left) = if CLOSE_BEFORE_TITLE {
                (draw.left() + 15.0, draw.left() + 28.0)
            } else {
                (draw.right() - 15.0, draw.left() + 12.0)
            };
            let xr =
                Rect::from_center_size(Pos2::new(x_center, draw.center().y), Vec2::splat(16.0));
            let xresp = ui.interact(xr, ui.scope_id().with(("doc-tab-x", i)), Sense::click());
            let xresp = xresp.on_hover_text(tr("Close Tab"));
            xresp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    tr!("Close {name}", name = name),
                )
            });
            // The × shows on the tab in front and under the pointer; an
            // unsaved tab shows a dot there otherwise (as macOS does).
            let hot = resp.hovered() || xresp.hovered() || is_active;
            if xresp.hovered() {
                painter.rect_filled(xr, 4.0, p.pressed);
            }
            if working == Some(i) && !(resp.hovered() || xresp.hovered()) {
                crate::agent::spinner(&painter, xr.center(), 4.0, p.accent, time);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(33));
            } else if infos[i].modified && !(resp.hovered() || xresp.hovered()) {
                painter.circle_filled(
                    xr.center(),
                    3.5,
                    if is_active { p.text } else { p.secondary },
                );
            } else if hot {
                icons::paint(
                    &painter,
                    xr.shrink(3.0),
                    Icon::Close,
                    if xresp.hovered() { p.text } else { p.secondary },
                );
            }
            // The name, cut short with an ellipsis if the tab is too narrow.
            let title_w = if CLOSE_BEFORE_TITLE {
                draw.right() - 10.0 - title_left
            } else {
                xr.left() - 4.0 - title_left
            };
            let g = if galleys[i].size().x > title_w {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    name.clone(),
                    font.clone(),
                    if is_active { p.text } else { p.secondary },
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(title_w);
                painter.layout_job(job)
            } else {
                galleys[i].clone()
            };
            painter.galley(
                Pos2::new(title_left, draw.center().y - g.size().y / 2.0),
                g,
                p.text,
            );
            let resp = match &infos[i].path {
                Some(path) => resp.on_hover_text(path.display().to_string()),
                None => resp,
            };
            if xresp.clicked() || resp.middle_clicked() {
                op = Some(TabOp::Close(i));
            } else if (resp.clicked() || resp.drag_started()) && !is_active {
                op = Some(TabOp::Switch(i));
            }
            if resp.drag_started()
                && let Some(pt) = pointer
            {
                self.tabs.drag = Some((i, pt.x - r.left()));
            }
            resp.context_menu(|ui| {
                if ui.button(tr("Close Tab")).clicked() {
                    op = Some(TabOp::Close(i));
                    ui.close();
                }
                if ui
                    .add_enabled(infos.len() > 1, egui::Button::new(tr("Close Other Tabs")))
                    .clicked()
                {
                    op = Some(TabOp::CloseOthers(i));
                    ui.close();
                }
                if let Some(path) = &infos[i].path {
                    ui.separator();
                    if ui.button(tr("Copy Path")).clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                }
            });
        }
        // Dragging a tab: dropped where the pointer is.
        if let Some((d, _)) = self.tabs.drag {
            let released = ui.input(|i| !i.pointer.primary_down());
            if released {
                self.tabs.drag = None;
                if let Some(pt) = pointer {
                    let to = shown
                        .iter()
                        .rev()
                        .find(|(_, r)| pt.x >= r.left())
                        .map(|(i, _)| *i)
                        .or(shown.first().map(|(i, _)| *i))
                        .unwrap_or(d);
                    if to != d {
                        op = Some(TabOp::Move { from: d, to });
                    }
                }
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        ui.set_clip_rect(whole);
        let painter = ui.painter().clone();
        // The rest of the strip's bottom edge, after the tabs.
        let end = x.min(view.right());
        painter.line_segment(
            [Pos2::new(end, base), Pos2::new(strip.right(), base)],
            Stroke::new(1.0, p.separator),
        );
        // + : a new document.
        let plus = Rect::from_min_size(Pos2::new(end, strip.top()), Vec2::new(BUTTON_W, STRIP_H))
            .shrink2(Vec2::new(3.0, 4.0));
        let presp = ui
            .interact(plus, ui.scope_id().with("doc-tab-new"), Sense::click())
            .on_hover_text(tr("New Document (⌘N)"));
        presp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("New Tab")));
        if presp.hovered() {
            painter.rect_filled(plus, 5.0, p.hover);
        }
        icons::paint(
            &painter,
            Rect::from_center_size(plus.center(), Vec2::splat(15.0)),
            Icon::Plus,
            p.secondary,
        );
        if presp.clicked() {
            op = Some(TabOp::New);
        }
        // » : every open document, when they don't all fit.
        if overflow {
            let more = Rect::from_min_max(
                Pos2::new(strip.right() - BUTTON_W, strip.top()),
                Pos2::new(strip.right(), strip.bottom()),
            )
            .shrink2(Vec2::new(3.0, 4.0));
            let mresp = ui
                .interact(more, ui.scope_id().with("doc-tabs-more"), Sense::click())
                .on_hover_text(tr("Show All Open Documents"));
            mresp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("All open documents"))
            });
            if mresp.hovered() {
                painter.rect_filled(more, 5.0, p.hover);
            }
            icons::paint(
                &painter,
                Rect::from_center_size(more.center(), Vec2::splat(15.0)),
                Icon::ChevronsRight,
                p.secondary,
            );
            egui::Popup::menu(&mresp).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for (i, t) in infos.iter().enumerate() {
                            let label = format!("{}{}", if t.modified { "• " } else { "" }, t.name);
                            if ui.selectable_label(i == active, label).clicked() {
                                op = Some(TabOp::Switch(i));
                                ui.close();
                            }
                        }
                    });
            });
        }
        // (The one already in front, picked from the list: into view.)
        if matches!(op, Some(TabOp::Switch(i)) if i == active) {
            self.tabs.brought = None;
        }
        if op.is_some() {
            self.tabs.pending = op;
            ui.ctx().request_repaint();
        }
    }

    /// The open documents with unsaved changes, by tab.
    pub(crate) fn unsaved_tabs(&self) -> Vec<usize> {
        (0..self.tab_count())
            .filter(|&i| {
                if i == self.tabs.active {
                    self.ed.modified
                } else {
                    self.tabs.list[i].modified
                }
            })
            .collect()
    }

    /// Quit ZigZag (⌘Q, the menu): at once when every document is saved;
    /// otherwise the question comes first (see [`Studio::quit_prompt`]).
    pub fn request_quit(&mut self) {
        self.finish_document_input();
        if self.unsaved_tabs().is_empty() {
            self.quit_now();
        } else {
            self.tabs.asking = false;
            self.tabs.outside = None;
            self.tabs.unkept = false;
            self.tabs.quit = Quit::Asking;
        }
    }

    /// Close the window, no more questions.
    fn quit_now(&mut self) {
        self.tabs.quit = Quit::Go;
        if let Some(ctx) = &self.egui_ctx {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The window was asked to close (its close button, or a quit that
    /// came some other way): true when it may, false when the question
    /// about unsaved changes is asked first.
    pub(crate) fn may_close(&mut self) -> bool {
        // (A script taking pictures quits by itself; an update restarts.)
        if self.tabs.quit == Quit::Go || self.capture.is_some() {
            return true;
        }
        self.finish_document_input();
        if self.unsaved_tabs().is_empty() {
            return true;
        }
        self.tabs.asking = false;
        self.tabs.outside = None;
        self.tabs.unkept = false;
        self.tabs.quit = Quit::Asking;
        false
    }

    /// A Save As panel can answer on a later frame. Only resume the
    /// requested action after its file has actually been written.
    pub(crate) fn after_save(&mut self, after: AfterSave) {
        match after {
            AfterSave::Stay => {}
            AfterSave::Close => self.discard_tab(self.tabs.active),
            AfterSave::Quit => self.save_all_and_quit(),
        }
    }

    /// Save the document in front, on the way to `after`: gone on with once
    /// it's saved, if its file turns out to need asking about first.
    fn save_then(&mut self, after: AfterSave) -> bool {
        let saved = self.save(None);
        if let Some(then) = &mut self.tabs.outside {
            *then = after;
        }
        saved
    }

    fn save_all_and_quit(&mut self) {
        self.tabs.quit = Quit::No;
        self.cancel_previews();
        // Saving a pattern can dirty its owner, even if the design was
        // clean when Quit was requested. Save those canvases first.
        let mut links: Vec<_> = self.pattern_tabs.keys().copied().collect();
        links.sort_unstable();
        for rec in links.into_iter().rev() {
            if let Some(i) = self.tab_of(rec) && self.unsaved_tabs().contains(&i) {
                self.switch_tab(i);
                if !self.save_then(AfterSave::Quit) {
                    return;
                }
            }
        }
        for i in self.unsaved_tabs() {
            self.switch_tab(i);
            if self.ed.doc.path.is_none() {
                self.save_as_then(AfterSave::Quit);
                return;
            }
            if !self.save_then(AfterSave::Quit) {
                return;
            }
        }
        self.quit_now();
    }

    /// Quitting with unsaved changes asks first, as VectorCraft does:
    /// save them (all of them), don't, or don't quit after all. Not saving
    /// loses nothing: the documents come back next time as they are, and
    /// their files stay as they were.
    pub fn quit_prompt(&mut self, ctx: &egui::Context) {
        // (A lesson ends with the window: asked of the person's documents,
        // not of a lesson's copy of one.)
        if ctx.input(|i| i.viewport().close_requested()) {
            self.teach_end();
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.tabs.quit != Quit::Asking {
            return;
        }
        let unsaved = self.unsaved_tabs();
        if unsaved.is_empty() {
            // (Saved meanwhile.)
            self.quit_now();
            return;
        }
        let heading = match unsaved.as_slice() {
            [i] => {
                let name = shown_name(if *i == self.tabs.active {
                    display_name(&self.ed.doc)
                } else {
                    display_name(&self.tabs.list[*i].doc)
                });
                tr!("Do you want to save the changes you made to “{name}”?", name = name)
            }
            many => trn!(
                "{n} document has changes that aren't saved. Save it before quitting?",
                "{n} documents have changes that aren't saved. Save them before quitting?",
                n = many.len()
            ),
        };
        let save = if unsaved.len() == 1 {
            tr("Save")
        } else {
            tr("Save All")
        };
        let mut choice = None;
        // (Nothing is kept for next time with nowhere to write it, either.)
        let unkept = self.tabs.unkept || self.session.file("session.json").is_none();
        use crate::dialog;
        let modal = dialog::show(
            ctx,
            egui::Id::unique("quit-prompt"),
            dialog::Place::Center,
            |ui| {
                dialog::heading(ui, &heading);
                dialog::body(
                    ui,
                    if unkept {
                        tr("Your changes will be lost if you don't save them.")
                    } else {
                        tr("If you don't, nothing is lost: they come back as they are the next time you open ZigZag. Their files stay as they were until you save.")
                    },
                );
                dialog::buttons(ui, |ui| {
                    if dialog::primary(ui, save, true).clicked() || dialog::enter(ui) {
                        choice = Some(Close::Save);
                    }
                    if dialog::secondary(ui, tr("Cancel")).clicked() {
                        choice = Some(Close::Cancel);
                    }
                    dialog::apart(ui, |ui| {
                        if dialog::secondary(ui, tr("Don't Save")).clicked() {
                            choice = Some(Close::Discard);
                        }
                    });
                });
            },
        );
        if modal.should_close() {
            choice = choice.or(Some(Close::Cancel));
        }
        match choice {
            Some(Close::Cancel) => self.tabs.quit = Quit::No,
            // (Only once they're written down for next time, as it says. If
            // they can't be, it says that, and asks again.)
            Some(Close::Discard) if unkept || self.keep_unsaved() => self.quit_now(),
            Some(Close::Discard) => self.tabs.unkept = true,
            Some(Close::Save) => self.save_all_and_quit(),
            None => {}
        }
    }

    /// The file of the document being saved was changed outside ZigZag since
    /// it was opened: save over that, or beside it?
    pub fn outside_prompt(&mut self, ctx: &egui::Context) {
        let Some(after) = self.tabs.outside else {
            return;
        };
        if !self.asked_about_in_front() {
            return;
        }
        let name = shown_name(display_name(&self.ed.doc));
        let mut choice = None;
        use crate::dialog;
        let modal = dialog::show(
            ctx,
            egui::Id::unique("changed-outside-prompt"),
            dialog::Place::Center,
            |ui| {
                dialog::heading(
                    ui,
                    &tr!("“{name}” has been changed since you opened it.", name = name),
                );
                dialog::body(ui, tr("Replacing it loses those changes. Save As keeps both."));
                dialog::buttons(ui, |ui| {
                    if dialog::primary(ui, tr("Save As…"), true).clicked() || dialog::enter(ui) {
                        choice = Some(Close::Save);
                    }
                    if dialog::secondary(ui, tr("Cancel")).clicked() {
                        choice = Some(Close::Cancel);
                    }
                    dialog::apart(ui, |ui| {
                        if dialog::secondary(ui, tr("Replace")).clicked() {
                            choice = Some(Close::Discard);
                        }
                    });
                });
            },
        );
        if modal.should_close() {
            choice = choice.or(Some(Close::Cancel));
        }
        match choice {
            Some(Close::Cancel) => self.tabs.outside = None,
            Some(Close::Save) => {
                self.tabs.outside = None;
                self.save_as_then(after);
            }
            // (What's in the file is let go.)
            Some(Close::Discard) => self.replace_outside(after),
            None => {}
        }
    }

    /// Save over the file that was changed outside ZigZag.
    pub(crate) fn replace_outside(&mut self, after: AfterSave) {
        if !self.asked_about_in_front() {
            return;
        }
        self.tabs.outside = None;
        if let Some(p) = self.ed.doc.path.clone() {
            self.on_disk.note(self.session.rec, &p);
        }
        if self.save(None) {
            self.after_save(after);
        }
    }

    /// "Save changes to … before closing?" for the tab in front.
    pub fn close_prompt(&mut self, ctx: &egui::Context) {
        if !self.tabs.asking || !self.asked_about_in_front() {
            return;
        }
        let name = shown_name(display_name(&self.ed.doc));
        let mut choice = None;
        use crate::dialog;
        let modal = dialog::show(
            ctx,
            egui::Id::unique("close-tab-prompt"),
            dialog::Place::Center,
            |ui| {
                dialog::heading(
                    ui,
                    &tr!("Do you want to save the changes you made to “{name}”?", name = name),
                );
                dialog::body(ui, tr("Your changes will be lost if you don't save them."));
                dialog::buttons(ui, |ui| {
                    if dialog::primary(ui, tr("Save"), true).clicked() || dialog::enter(ui) {
                        choice = Some(Close::Save);
                    }
                    if dialog::secondary(ui, tr("Cancel")).clicked() {
                        choice = Some(Close::Cancel);
                    }
                    dialog::apart(ui, |ui| {
                        if dialog::secondary(ui, tr("Don't Save")).clicked() {
                            choice = Some(Close::Discard);
                        }
                    });
                });
            },
        );
        if modal.should_close() {
            choice = choice.or(Some(Close::Cancel));
        }
        match choice {
            Some(Close::Cancel) => self.tabs.asking = false,
            Some(Close::Discard) => {
                self.tabs.asking = false;
                self.discard_tab(self.tabs.active);
            }
            Some(Close::Save) => {
                self.tabs.asking = false;
                if self.ed.doc.path.is_none() && !self.is_pattern_tab() {
                    self.save_as_then(AfterSave::Close);
                } else if self.save_then(AfterSave::Close) {
                    self.discard_tab(self.tabs.active);
                }
            }
            None => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterSave {
    Stay,
    Close,
    Quit,
}

enum Close {
    Save,
    Discard,
    Cancel,
}

/// Where quitting has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Quit {
    #[default]
    No,
    /// Asking whether to save the documents with unsaved changes first.
    Asking,
    /// Answered (or nothing to ask): the window closes.
    Go,
}

/// How far along the strip is scrolled, over tabs `widths` wide in `room`,
/// having been scrolled to `was`: as far as that, or by as little as brings
/// tab `bring` into view. (Not worked out afresh from the tab in front each
/// time: a click on a tab in view would then slide the whole strip along
/// under the pointer, and a tab dragged from there be dropped among tabs
/// that had moved.) And no further than leaves the strip full, after tabs
/// to the right are closed.
fn strip_scroll(widths: &[f32], room: f32, was: f32, bring: Option<usize>) -> f32 {
    let mut at = was;
    if let Some((i, w)) = bring.and_then(|i| Some((i, widths.get(i)?))) {
        let left: f32 = widths[..i].iter().sum();
        at = at.max(left + w - room).min(left);
    }
    at.clamp(0.0, (widths.iter().sum::<f32>() - room).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;

    fn example(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/")).join(name)
    }

    fn svg_file(dir: &str, name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tl-tabs-{dir}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let f = d.join(name);
        std::fs::write(
            &f,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect id="a" x="2" y="2" width="20" height="20" fill="#c0392b"/><circle id="b" cx="30" cy="30" r="6" fill="#2c3e50"/></svg>"##,
        )
        .unwrap();
        f
    }

    #[test]
    fn quitting_asks_about_unsaved_changes_first() {
        let a = svg_file("quit", "a.svg");
        let b = svg_file("quit", "b.svg");
        let c = svg_file("quit", "c.svg");
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(a.clone()), None),
            );
        h.state_mut().load(&b);
        h.state_mut().load(&c);
        h.run_steps(3);
        assert_eq!(h.state().tab_count(), 3);
        // Nothing unsaved: it just quits.
        h.state_mut().request_quit();
        assert_eq!(h.state().tabs.quit, Quit::Go);
        assert!(h.state_mut().may_close());
        h.state_mut().tabs.quit = Quit::No;

        // One document changed (the one at the back): asked about, by name.
        h.state_mut().switch_tab(0);
        h.state_mut().structural(|d| d.delete(0)).unwrap();
        h.state_mut().switch_tab(2);
        assert_eq!(h.state().unsaved_tabs(), [0]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::Asking);
        h.get_by_label("Do you want to save the changes you made to “a”?");
        // Cancel: still here, nothing saved.
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::No);
        assert_eq!(h.state().unsaved_tabs(), [0]);
        let on_disk = std::fs::read_to_string(&a).unwrap();

        // The window's close button asks the same.
        assert!(!h.state_mut().may_close());
        assert_eq!(h.state().tabs.quit, Quit::Asking);
        h.run_steps(2);
        // Don't Save: it quits; the file is as it was, and the changes
        // are the session's to bring back.
        h.get_by_label("Don't Save").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::Go);
        assert!(h.state_mut().may_close(), "no second question");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), on_disk);
        assert_eq!(h.state().unsaved_tabs(), [0]);
        h.state_mut().tabs.quit = Quit::No;

        // Two changed: Save All writes both files, then it quits.
        h.state_mut().structural(|d| d.delete(0)).unwrap();
        assert_eq!(h.state().unsaved_tabs(), [0, 2]);
        h.state_mut().request_quit();
        h.run_steps(3);
        h.get_by_label("2 documents have changes that aren't saved. Save them before quitting?");
        let c_before = std::fs::read_to_string(&c).unwrap();
        h.get_by_label("Save All").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::Go);
        assert!(h.state().unsaved_tabs().is_empty());
        assert_ne!(std::fs::read_to_string(&a).unwrap(), on_disk);
        assert_ne!(std::fs::read_to_string(&c).unwrap(), c_before);
        // Each saved as itself (one object gone from each, b untouched).
        for (file, objects) in [(&a, 1), (&b, 2), (&c, 1)] {
            let doc = zigzag::document::Document::open(file).unwrap();
            assert_eq!(doc.shapes.len(), objects, "{}", file.display());
        }
    }

    #[test]
    fn the_agent_goes_on_in_a_document_it_opens_and_outside_agents_work_in_front() {
        use serde_json::json;
        let a = svg_file("follow", "a.svg");
        let b = svg_file("follow", "b.svg");
        let mut s = Studio::with_file(Some(a.clone()), None);
        s.agent.config = None;
        s.load(&b);
        s.switch_tab(0);
        s.agent.start_fake_run();
        // An agent connected from outside works on the one in front,
        // whatever the panel's is doing behind.
        s.switch_tab(1);
        let front = s.ed.doc.name.clone();
        let r = s.answer_call("get_design", &json!({}), false);
        let v: serde_json::Value = serde_json::from_str(match &r.content[0] {
            crate::mcp::Content::Text(t) => t,
            _ => "",
        })
        .unwrap();
        assert_eq!(v["document"]["name"], front);
        // The panel's agent makes a document of its own: what it does
        // next is done there, and the one it was asked in is left alone.
        s.switch_tab(0);
        let a_shapes = s.ed.doc.shapes.len();
        assert!(!s.answer_mcp_call("new_document", &json!({})).is_error);
        assert_eq!(s.tab_count(), 3);
        assert_eq!(s.agent_tab(), Some(0), "its chat stays where it was asked");
        let new = s.active_tab();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect id="fox" width="10" height="10" fill="#c60"/></svg>"##;
        assert!(
            !s.answer_mcp_call("add_svg", &json!({ "svg": svg }))
                .is_error
        );
        assert_eq!(s.active_tab(), new);
        assert_eq!(s.ed.doc.shapes.len(), 1, "drawn in the new document");
        assert_eq!(
            s.tabs.list[0].doc.shapes.len(),
            a_shapes,
            "the first untouched"
        );
        // And still there with another brought forward by the person.
        let other = s.tab_with_path(&b).unwrap();
        assert_ne!(other, new);
        s.switch_tab(other);
        let b_before = s.ed.doc.to_svg().unwrap();
        assert!(
            !s.answer_mcp_call("set_object", &json!({ "object": "fox", "kind": "satin" }))
                .is_error
        );
        assert_eq!(s.ed.doc.to_svg().unwrap(), b_before);
        s.agent
            .stop_parked(&mut std::mem::take(&mut s.tabs.list[0].chat));
    }

    #[test]
    fn each_document_has_its_own_agent_chat_and_a_working_agent_keeps_to_its_own() {
        use crate::agent::Entry;
        use serde_json::json;
        let a = svg_file("chat", "a.svg");
        let b = svg_file("chat", "b.svg");
        let mut s = Studio::with_file(Some(a.clone()), None);
        s.agent.config = None;
        s.agent.log.push(Entry::You("make A green".into()));
        s.agent.session = Some("session-a".into());
        s.agent.prompt = "half-written for A".into();

        // B has a chat of its own; A's comes back with A.
        s.load(&b);
        assert!(s.agent.log.is_empty(), "B starts its own chat");
        assert!(s.agent.session.is_none());
        assert!(s.agent.prompt.is_empty());
        s.agent.log.push(Entry::You("make B blue".into()));
        s.switch_tab(0);
        assert_eq!(s.agent.log, [Entry::You("make A green".into())]);
        assert_eq!(s.agent.session.as_deref(), Some("session-a"));
        assert_eq!(s.agent.prompt, "half-written for A");
        s.switch_tab(1);
        assert_eq!(s.agent.log, [Entry::You("make B blue".into())]);

        // A's agent at work while B is in front: its calls change A.
        s.switch_tab(0);
        s.agent.start_fake_run();
        s.switch_tab(1);
        assert!(!s.agent.running(), "B's chat isn't the one working");
        assert_eq!(s.agent_tab(), Some(0));
        let b_before = s.ed.doc.to_svg().unwrap();
        let a_count = s.tabs.list[0].doc.shapes.len();
        let r = s.answer_mcp_call("delete_object", &json!({ "object": "a" }));
        assert!(!r.is_error);
        assert_eq!(s.active_tab(), 1, "B stays in front");
        assert_eq!(s.ed.doc.to_svg().unwrap(), b_before, "B untouched");
        assert_eq!(s.tabs.list[0].doc.shapes.len(), a_count - 1, "A changed");
        // It can't open or bring forward documents from behind.
        assert!(
            s.answer_mcp_call("switch_document", &json!({ "index": 1 }))
                .is_error
        );
        assert!(
            s.answer_mcp_call(
                "batch",
                &json!({ "atomic": false, "steps": [{ "tool": "new_document" }] })
            )
            .is_error
        );
        assert_eq!(s.tab_count(), 2);
        // A prompt in B waits: one document at a time.
        s.agent.prompt = "make B blue".into();
        s.agent_send(&egui::Context::default());
        assert!(
            matches!(s.agent.log.last(), Some(Entry::Info(t)) if t.contains("working on a")),
            "{:?}",
            s.agent.log.last()
        );
        assert!(!s.agent.running());
        // Closing A stops its agent.
        s.discard_tab(0);
        assert_eq!(s.agent_tab(), None);
        assert_eq!(s.agent.log.first(), Some(&Entry::You("make B blue".into())));
    }

    #[test]
    fn opening_files_opens_tabs_and_each_keeps_its_own_state() {
        let a = svg_file("own", "a.svg");
        let b = svg_file("own", "b.svg");
        let mut s = Studio::with_file(Some(a.clone()), None);
        assert_eq!(s.tab_count(), 1);
        // Edit A: delete an object, zoom in.
        s.structural(|d| d.delete(0)).unwrap();
        s.ws.view.scale = 4.5;
        s.select_index(Some(0));
        let a_shapes = s.ed.doc.shapes.len();

        s.load(&b);
        assert_eq!(s.tab_count(), 2, "B in a new tab");
        assert_eq!(s.active_tab(), 1);
        assert_eq!(s.ed.doc.name, "b");
        assert!(!s.ed.modified);
        assert!(s.ed.undo.is_empty(), "B's own history");
        assert_eq!(s.sel_index(), None);

        s.switch_tab(0);
        assert_eq!(s.ed.doc.name, "a");
        assert_eq!(s.ed.doc.shapes.len(), a_shapes);
        assert!(s.ed.modified, "A's changes are still there");
        assert_eq!(s.ws.view.scale, 4.5);
        assert_eq!(s.sel_index(), Some(0));
        assert!(s.apply_history(crate::app::History::Undo), "and its undo");
        assert_eq!(s.ed.doc.shapes.len(), a_shapes + 1);

        // Opening A again brings its tab forward; nothing new opens.
        s.switch_tab(1);
        s.load(&a);
        assert_eq!(s.tab_count(), 2);
        assert_eq!(s.active_tab(), 0);
        assert!(s.ed.modified, "kept, not read again from disk");
    }

    #[test]
    fn save_as_keeps_undo_and_redo_on_the_new_file() {
        use zigzag::editor::History;
        let original = svg_file("undo-copy", "original.svg");
        let copy = original.with_file_name("copy.svg");
        let before = std::fs::read(&original).unwrap();
        let mut s = Studio::with_file(Some(original.clone()), None);
        s.structural(|d| d.delete(0)).unwrap();
        assert!(s.save(Some(&copy)));
        assert!(s.apply_history(History::Undo));
        assert_eq!(s.ed.doc.path.as_ref(), Some(&copy));
        assert_eq!(s.ed.doc.name, "copy");
        assert!(s.save(None));
        assert_eq!(Document::open(&copy).unwrap().shapes.len(), 2);
        assert!(s.apply_history(History::Redo));
        assert!(s.save(None));
        assert_eq!(Document::open(&copy).unwrap().shapes.len(), 1);
        assert_eq!(std::fs::read(&original).unwrap(), before);
    }

    #[test]
    fn save_as_resumes_close_or_quit_only_on_success() {
        use crate::file_dialog::Then;
        let mut s = drawing_a_line();
        s.finish_document_input();
        let path = svg_file("resume-close", "copy.svg");
        let tab = s.session.rec;
        let close = Then::SaveAs {
            tab,
            after: AfterSave::Close,
        };
        s.file_chosen(close, None, None);
        assert!(s.ed.modified, "cancelled");
        s.file_chosen(close, Some(path.join("invalid.svg")), None);
        assert!(s.ed.modified, "write failed");
        s.new_tab();
        s.file_chosen(close, Some(path.clone()), None);
        assert_eq!(s.tab_count(), 2, "a different tab is in front");
        assert_eq!(Document::open(&path).unwrap().shapes.len(), 2);
        s.switch_tab(0);
        s.file_chosen(close, Some(path.clone()), None);
        assert_eq!(s.tab_count(), 1);
        assert_eq!(Document::open(&path).unwrap().shapes.len(), 1);

        let other = svg_file("resume-quit", "other.svg");
        let mut s = drawing_a_line();
        s.new_tab();
        s.load(&other);
        s.structural(|d| d.delete(0)).unwrap();
        s.switch_tab(0);
        let quit = Then::SaveAs {
            tab: s.session.rec,
            after: AfterSave::Quit,
        };
        s.file_chosen(quit, None, None);
        assert_eq!(s.tabs.quit, Quit::No);
        assert_eq!(s.unsaved_tabs(), [0, 1]);
        s.file_chosen(quit, Some(path), None);
        assert_eq!(s.tabs.quit, Quit::Go);
        assert!(s.unsaved_tabs().is_empty());
        assert_eq!(Document::open(&other).unwrap().shapes.len(), 1);
    }

    fn drawing_a_line() -> Studio {
        use zigzag::{bezier::Anchor, geom::P};
        let mut s = Studio::with_file(None, None);
        s.set_tool(crate::app::Tool::Pen);
        s.ws.view_tools.pen = vec![
            Anchor::corner(P::new(0.0, 0.0)),
            Anchor::corner(P::new(50.0, 0.0)),
        ];
        s
    }

    #[test]
    fn a_file_changed_outside_is_asked_about_before_its_saved_over() {
        use serde_json::json;
        let path = svg_file("outside", "a.svg");
        let mut s = Studio::with_file(Some(path.clone()), None);
        // Saving, and saving again, is nobody else's change.
        for _ in 0..2 {
            s.structural(|d| d.duplicate(&[0], zigzag::geom::P::new(50.0, 0.0)).map(|_| ())).unwrap();
            assert!(s.save(None), "{}", s.ws.status);
        }
        let count = s.ed.doc.shapes.len();
        let theirs = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9mm" height="9mm"><rect width="9" height="9"/></svg>"#;
        std::fs::write(&path, theirs).unwrap();
        s.structural(|d| d.delete(0)).unwrap();
        assert!(!s.save(None));
        assert_eq!(s.tabs.outside, Some(AfterSave::Stay));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs, "still theirs");
        assert!(s.ed.modified);
        // An agent is told, and nothing is asked in its place.
        s.tabs.outside = None;
        assert!(s.answer_mcp_call("save", &json!({})).is_error);
        assert!(s.answer_mcp_call("save", &json!({ "path": path.to_string_lossy() })).is_error);
        assert_eq!(s.tabs.outside, None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        // On the way out, the answer goes on with quitting.
        s.save_all_and_quit();
        assert_eq!((s.tabs.outside, s.tabs.quit), (Some(AfterSave::Quit), Quit::No));
        s.replace_outside(AfterSave::Quit);
        assert_eq!((s.tabs.outside, s.tabs.quit), (None, Quit::Go));
        assert_eq!(Document::open(&path).unwrap().shapes.len(), count - 1);
    }

    #[test]
    fn a_file_changed_while_it_was_being_opened_is_asked_about() {
        let path = svg_file("while-opening", "a.svg");
        let read = Document::open(&path);
        let theirs = std::fs::read_to_string(&path).unwrap().replace("c0392b", "ffeedd");
        std::fs::write(&path, &theirs).unwrap();
        let mut s = Studio::with_file(None, None);
        s.finish_open(&path, read, None);
        s.structural(|d| d.delete(0)).unwrap();
        assert!(!s.save(None));
        assert_eq!(s.tabs.outside, Some(AfterSave::Stay));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
    }

    #[test]
    fn opening_another_file_keeps_the_path_in_progress() {
        let mut s = drawing_a_line();
        s.load(&svg_file("drawing", "other.svg"));
        assert_eq!(s.tab_count(), 2);
        assert!(s.ws.view_tools.pen.is_empty());
        s.switch_tab(0);
        assert_eq!(s.ed.doc.shapes.len(), 1);
        assert_eq!(s.ed.undo.len(), 1);
        assert!(s.ed.modified);
    }

    #[test]
    fn closing_and_quitting_ask_about_a_path_in_progress() {
        let mut s = drawing_a_line();
        s.close_tab(0);
        assert!(s.tabs.asking);
        assert_eq!(s.ed.doc.shapes.len(), 1);
        let mut s = drawing_a_line();
        assert!(!s.may_close());
        assert_eq!(s.tabs.quit, Quit::Asking);
        let mut s = drawing_a_line();
        s.request_quit();
        assert_eq!(s.tabs.quit, Quit::Asking);
    }

    #[test]
    fn unfinished_curvature_and_column_drawings_get_the_same_close_prompt() {
        use crate::app::Tool;
        use zigzag::geom::P;
        let mut s = Studio::with_file(None, None);
        s.set_tool(Tool::Curvature);
        s.ws.view_tools.curve.pts = vec![(P::new(0., 0.), true), (P::new(60., 0.), true)];
        s.close_tab(0);
        assert!(s.tabs.asking);
        assert_eq!(s.ed.doc.shapes.len(), 1);

        let mut s = Studio::with_file(None, None);
        s.set_tool(Tool::Column);
        s.ws.column.pts = vec![
            (P::new(0., 0.), true),
            (P::new(20., 0.), true),
            (P::new(0., 60.), true),
            (P::new(20., 60.), true),
        ];
        s.close_tab(0);
        assert!(s.tabs.asking);
        assert_eq!(s.ed.doc.shapes.len(), 1);
    }

    #[test]
    fn saving_includes_the_path_in_progress_once() {
        let mut s = drawing_a_line();
        let path = svg_file("drawing-save", "line.svg");
        assert!(s.save(Some(&path)));
        assert_eq!(Document::open(&path).unwrap().shapes.len(), 1);
        s.load(&path);
        assert_eq!(s.ed.doc.shapes.len(), 1);
        assert!(!s.ed.modified);
    }

    #[test]
    fn a_blank_tab_is_used_for_the_next_file() {
        let a = svg_file("blank", "a.svg");
        let mut s = Studio::with_file(None, None);
        assert!(s.tab_is_blank());
        s.load(&a);
        assert_eq!(s.tab_count(), 1, "the empty document makes way");
        s.new_tab();
        assert_eq!(s.tab_count(), 2);
        assert!(s.tab_is_blank());
        assert_eq!(s.ed.doc.shapes.len(), 0);
    }

    #[test]
    fn closing_asks_only_about_unsaved_changes() {
        let a = svg_file("close", "a.svg");
        let b = svg_file("close", "b.svg");
        let mut s = Studio::with_file(Some(a), None);
        s.load(&b);
        s.load(&example("badge.svg"));
        assert_eq!(s.tab_count(), 3);
        // Unchanged: closes at once; the tab to its right comes forward
        // (or the left one, at the end).
        s.close_tab(2);
        assert_eq!(s.tab_count(), 2);
        assert_eq!(s.ed.doc.name, "b");
        // Unsaved: brought forward and asked about.
        s.switch_tab(0);
        s.structural(|d| d.delete(0)).unwrap();
        s.switch_tab(1);
        s.close_tab(0);
        assert_eq!(s.tab_count(), 2, "not closed yet");
        assert!(s.tabs.asking);
        assert_eq!(s.ed.doc.name, "a", "the one asked about is in front");
        s.tabs.asking = false;
        s.discard_tab(0);
        assert_eq!(s.tab_count(), 1);
        assert_eq!(s.ed.doc.name, "b");
        // The last tab closed leaves an empty document.
        s.close_tab(0);
        assert_eq!(s.tab_count(), 1);
        assert!(s.tab_is_blank());
    }

    /// A tab opened and closed again is back where it was opened from:
    /// not on at the design to its right, a different one each time.
    #[test]
    fn a_tab_closed_goes_back_to_the_one_it_was_opened_from() {
        let mut s = Studio::with_file(Some(example("badge.svg")), None);
        for n in ["a.svg", "b.svg", "c.svg"] {
            s.load(&svg_file("back", n));
        }
        // badge, a, b, c. From a: a new tab beside it, closed again.
        s.switch_tab(1);
        for _ in 0..3 {
            s.new_tab();
            assert_eq!((s.tab_count(), s.active_tab()), (5, 2));
            s.close_tab(2);
            assert_eq!(s.tab_count(), 4);
            assert_eq!(s.ed.doc.name, "a", "back on the design it was opened from");
        }
        // The same for a file opened and closed.
        s.load(&svg_file("back", "d.svg"));
        assert_eq!(s.ed.doc.name, "d");
        s.close_tab(s.active_tab());
        assert_eq!(s.ed.doc.name, "a");
        // Once another tab has been looked at, closing is as ever: the
        // tab to the right comes forward (the left one at the end).
        s.new_tab();
        s.switch_tab(0);
        s.switch_tab(2);
        s.close_tab(2);
        assert_eq!(s.ed.doc.name, "b");
        // The one it was opened from closed first: the same.
        s.switch_tab(0);
        s.new_tab();
        s.close_tab(0);
        assert_eq!(s.active_tab(), 0);
        s.close_tab(0);
        assert_eq!(s.ed.doc.name, "a");
        let names: Vec<String> = s.tab_infos().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn the_strip_moves_only_as_far_as_shows_the_tab_in_front() {
        let w = [100.0; 10];
        // Everything from the first that fits; the tab in front brought
        // into view from either side, by as little as does it.
        assert_eq!(strip_scroll(&w, 480.0, 0.0, Some(2)), 0.0);
        assert_eq!(strip_scroll(&w, 480.0, 0.0, Some(7)), 320.0);
        assert_eq!(strip_scroll(&w, 480.0, 310.0, Some(4)), 310.0, "one in view: the strip stays put");
        assert_eq!(strip_scroll(&w, 480.0, 310.0, Some(3)), 300.0, "one cut off at the edge: all of it");
        assert_eq!(strip_scroll(&w, 480.0, 310.0, Some(9)), 520.0);
        // Scrolled by hand, the one in front may go out of view: as far as
        // the ends, and no further.
        assert_eq!(strip_scroll(&w, 480.0, 450.0, None), 450.0);
        assert_eq!(strip_scroll(&w, 480.0, 900.0, None), 520.0);
        assert_eq!(strip_scroll(&w, 480.0, -30.0, None), 0.0);
        // Tabs closed at the right: the strip is kept full.
        assert_eq!(strip_scroll(&w[..7], 480.0, 500.0, Some(6)), 220.0);
        assert_eq!(strip_scroll(&w[..4], 480.0, 500.0, Some(3)), 0.0);
        assert_eq!(strip_scroll(&[], 480.0, 500.0, Some(0)), 0.0);
        // A tab wider than the strip shows its beginning.
        assert_eq!(strip_scroll(&[100.0, 600.0], 480.0, 0.0, Some(1)), 100.0);
    }

    /// The tabs in view, left to right: (name, left edge).
    fn in_view(h: &Harness<'_, Studio>) -> Vec<(String, i32)> {
        use egui_kittest::kittest::NodeT;
        let mut v: Vec<(String, i32)> = h
            .query_all(egui_kittest::kittest::By::new().role(egui::accesskit::Role::Tab))
            .filter_map(|n| {
                let name = n.accesskit_node().label()?.strip_suffix(" tab")?.to_string();
                let r = n.accesskit_node().bounding_box()?;
                name.starts_with("design ").then_some((name, r.x0 as i32))
            })
            .collect();
        v.sort_by_key(|t| t.1);
        v
    }

    /// More tabs than fit, the last in front.
    fn crowded() -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        for k in 0..14 {
            let s = h.state_mut();
            if k > 0 {
                s.new_tab();
            }
            s.ed.doc.name = format!("design {k:02}");
            s.ed.modified = true;
        }
        h.run_steps(3);
        h
    }

    #[test]
    fn a_click_on_a_tab_in_view_leaves_the_strip_where_it_is() {
        let mut h = crowded();
        let shown = in_view(&h);
        assert!(shown.len() >= 4 && shown.len() < 14, "{shown:?}");
        assert_eq!(shown.last().unwrap().0, "design 13");
        // The second one in view, clicked: in front, and still there.
        let name = shown[1].0.clone();
        h.get_by_label(&format!("{name} tab")).click();
        h.run_steps(3);
        assert_eq!(display_name(&h.state().ed.doc), name);
        assert_eq!(in_view(&h), shown, "no tab has moved");
        // One out of view brought forward: the strip moves that far, no further.
        let first = h.state().tab_infos().iter().position(|t| t.name == shown[0].0).unwrap();
        h.state_mut().switch_tab(first - 1);
        h.run_steps(3);
        let now = in_view(&h);
        assert_eq!(now[0].0, format!("design {:02}", first - 1));
        assert_eq!(now[1].0, shown[0].0);
    }

    #[test]
    fn two_fingers_or_a_wheel_over_the_strip_move_the_tabs() {
        let mut h = crowded();
        let front = display_name(&h.state().ed.doc);
        let end = in_view(&h);
        let over = h.get_by_label(&format!("{} tab", end[1].0)).rect().center();
        let turn = |h: &mut Harness<'_, Studio>, at: Pos2, unit, delta| {
            h.hover_at(at);
            h.run_steps(1);
            let (phase, modifiers) = (egui::TouchPhase::Move, egui::Modifiers::NONE);
            let source = egui::MouseWheelSource::Unknown;
            h.event(egui::Event::MouseWheel { source, unit, delta, phase, modifiers });
            h.run_steps(40);
        };
        // Along the strip with two fingers: by just that much, the one in
        // front out of view and still in front.
        let points = egui::MouseWheelUnit::Point;
        turn(&mut h, over, points, Vec2::new(300.0, 4.0));
        let back = in_view(&h);
        let x = |v: &[(String, i32)], name: &str| v.iter().find(|t| t.0 == name).map(|t| t.1);
        assert_eq!(x(&back, &end[1].0).unwrap() - end[1].1, 300);
        assert_eq!(x(&back, "design 13"), None, "{back:?}");
        assert_eq!(display_name(&h.state().ed.doc), front);
        h.run_steps(5);
        assert_eq!(in_view(&h), back, "and there they stay");
        // As far as the first, and no further.
        turn(&mut h, over, points, Vec2::new(9000.0, 0.0));
        let start = in_view(&h);
        assert_eq!(start[0].0, "design 00");
        turn(&mut h, over, points, Vec2::new(200.0, 0.0));
        assert_eq!(in_view(&h), start);
        // A mouse's wheel, turned down: on along the strip, to its end.
        turn(&mut h, over, egui::MouseWheelUnit::Line, Vec2::new(0.0, -2.0));
        assert!(x(&in_view(&h), "design 02").unwrap() < x(&start, "design 02").unwrap());
        turn(&mut h, over, egui::MouseWheelUnit::Line, Vec2::new(0.0, -200.0));
        assert_eq!(in_view(&h), end);
        // One closed that isn't in front: the rest close up, and no more.
        turn(&mut h, over, points, Vec2::new(9000.0, 0.0));
        h.state_mut().discard_tab(1);
        h.run_steps(3);
        let closed = in_view(&h);
        assert_eq!((closed[0].clone(), &closed[1].0[..]), (start[0].clone(), "design 02"));
        assert_eq!(closed[1].1, start[1].1);
        turn(&mut h, over, points, Vec2::new(-9000.0, 0.0));
        // (To within how a place is rounded, with fewer tabs before it.)
        let now = in_view(&h);
        assert!(now.iter().zip(&end).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() <= 1), "{now:?}");
        let end = now;
        // Over the canvas it isn't the tabs that move.
        turn(&mut h, over + Vec2::new(0.0, 300.0), points, Vec2::new(300.0, 0.0));
        assert_eq!(in_view(&h), end);
        // And another tab brought forward comes into view, from wherever
        // they were scrolled to.
        h.state_mut().switch_tab(2);
        h.run_steps(3);
        assert_eq!(in_view(&h)[0].0, "design 03");
    }

    #[test]
    fn a_tab_dragged_one_place_along_a_crowded_strip_lands_there() {
        use egui_kittest::kittest::NodeT;
        let mut h = crowded();
        let shown = in_view(&h);
        let order = |h: &Harness<'_, Studio>| -> Vec<String> {
            h.state().tab_infos().into_iter().map(|t| t.name).collect()
        };
        let before = order(&h);
        // The second in view (not the one in front), onto the third.
        let (name, x) = shown[1].clone();
        let y = h
            .get_by_label(&format!("{name} tab"))
            .accesskit_node()
            .bounding_box()
            .unwrap()
            .y0 as f32
            + 10.0;
        let from = Pos2::new(x as f32 + 40.0, y);
        let to = Pos2::new(shown[2].1 as f32 + 60.0, y);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for t in [0.3, 0.6, 1.0] {
            h.hover_at(from + (to - from) * t);
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
        let at = before.iter().position(|n| *n == name).unwrap();
        let mut want = before.clone();
        want.swap(at, at + 1);
        assert_eq!(order(&h), want, "it changed places with the tab it was dropped on");
        assert_eq!(display_name(&h.state().ed.doc), name, "and is in front");
    }

    #[test]
    fn tabs_move_and_the_one_in_front_follows() {
        let mut s = Studio::with_file(Some(example("badge.svg")), None);
        for n in ["a.svg", "b.svg", "c.svg"] {
            s.load(&svg_file("move", n));
        }
        // badge, a, b, c — c in front.
        s.switch_tab(1);
        s.move_tab(1, 3);
        let names: Vec<String> = s.tab_infos().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["badge", "b", "c", "a"]);
        assert_eq!(s.active_tab(), 3);
        assert_eq!(s.ed.doc.name, "a");
        s.move_tab(0, 2);
        let names: Vec<String> = s.tab_infos().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["b", "c", "badge", "a"]);
        assert_eq!(s.ed.doc.name, "a");
        s.switch_tab(2);
        assert_eq!(s.ed.doc.name, "badge");
    }

    #[test]
    fn switching_shows_the_other_design_without_counting_as_an_edit() {
        let a = svg_file("edit", "a.svg");
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(example("badge.svg")), None),
            );
        h.run_steps(3);
        let badge = h.state().ed.design.stitch_count();
        h.state_mut().load(&a);
        h.run_steps(3);
        assert_ne!(h.state().ed.design.stitch_count(), badge);
        // Click the badge's tab.
        h.get_by_label("badge tab").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.name, "badge");
        assert_eq!(h.state().ed.design.stitch_count(), badge, "its own stitches");
        assert!(!h.state().ed.modified, "a switch isn't an edit");
        assert!(h.state().ed.undo.is_empty());
        // ⌃Tab: the next one.
        h.key_press_modifiers(Modifiers::CTRL, Key::Tab);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.name, "a");
        // Its ×.
        h.get_by_label("Close a").click();
        h.run_steps(3);
        assert_eq!(h.state().tab_count(), 1);
        assert_eq!(h.state().ed.doc.name, "badge");
        // + opens an empty one.
        h.get_by_label("New Tab").click();
        h.run_steps(3);
        assert_eq!(h.state().tab_count(), 2);
        assert!(h.state().tab_is_blank());
    }
}

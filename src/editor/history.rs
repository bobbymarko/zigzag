//! Edits, undo and redo, and making the plan: the editor's part of each.
//!
//! What the window does around them (ending a drag the edit cuts short,
//! saying what happened, the stitch-out player keeping up) is the
//! window's: these say what they did, and leave that to it.

use super::{Editor, History};

/// Times a plan. In the browser (wasm32-unknown-unknown) std has no clock
/// to read, so it reads 0 there: plans are never judged slow, which is
/// right, as the web's engine plans on a worker of its own.
struct Stopwatch(#[cfg(not(target_arch = "wasm32"))] std::time::Instant);

impl Stopwatch {
    fn start() -> Self {
        Stopwatch(
            #[cfg(not(target_arch = "wasm32"))]
            std::time::Instant::now(),
        )
    }

    fn ms(&self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.elapsed().as_secs_f64() * 1000.0;
        #[cfg(target_arch = "wasm32")]
        return 0.0;
    }
}
use crate::checks;
use crate::document::Document;

/// How many edits the history keeps (each is a whole document: half a
/// megabyte for a traced logo).
pub const UNDO_STEPS: usize = 200;

/// Whether `a` and `b` would be planned differently. (Native image
/// edits change the SVG revision, but leave the stitch inputs alone.)
pub fn plan_changed(a: &Document, b: &Document) -> bool {
    a.plan_rev() != b.plan_rev()
        || a.offset != b.offset
        || a.name != b.name
        || !docs_snap_eq_for_plan(a, b)
        || (a.shapes.iter().zip(&b.shapes).any(|(x, y)| x.label != y.label)
            && a.object_names() != b.object_names())
}

/// [`docs_snap_eq`], but for the plan: which issues are ignored is left out.
fn docs_snap_eq_for_plan(a: &Document, b: &Document) -> bool {
    a.settings.same_for_plan(&b.settings)
        && a.shapes.len() == b.shapes.len()
        && a.shapes
            .iter()
            .zip(&b.shapes)
            .all(|(x, y)| x.uid == y.uid && x.color == y.color && x.params == y.params)
}

/// Zero-allocation snapshot-level equality between two `Document`s.
pub fn docs_snap_eq(a: &Document, b: &Document) -> bool {
    a.settings == b.settings
        && a.shapes.len() == b.shapes.len()
        && a.shapes
            .iter()
            .zip(&b.shapes)
            .all(|(x, y)| x.uid == y.uid && x.color == y.color && x.params == y.params)
}

/// Snapshot of the document's in-place editable fields (shape params, color,
/// and document settings), for coalescing direct edits (slider drags, start/end
/// markers, fill angle drag) into one undo step per burst.
pub type DocSnap = (
    Vec<(usize, crate::params::Params, [u8; 3])>,
    crate::document::Settings,
);

pub fn snapshot_of(d: &Document) -> DocSnap {
    (
        d.shapes
            .iter()
            .map(|s| (s.uid, s.params.clone(), s.color))
            .collect(),
        d.settings.clone(),
    )
}

/// Zero-allocation comparison between a live `Document` and a previously captured [`DocSnap`].
pub fn snap_matches(d: &Document, snap: &DocSnap) -> bool {
    d.settings == snap.1
        && d.shapes.len() == snap.0.len()
        && d.shapes
            .iter()
            .zip(&snap.0)
            .all(|(s, (uid, params, color))| {
                s.uid == *uid && s.color == *color && s.params == *params
            })
}

/// A plan made here: the stitches there were before it (for what follows
/// them, a player's place say), or what went wrong (the last plan stays).
pub type Planned = Result<usize, String>;

/// What asking for a plan came to.
pub enum Asked {
    /// Made here and now.
    Here(Planned),
    /// With the worker: it wakes the window when it's done.
    Sent,
}

impl Editor {
    /// Keep `doc` (the document before an edit) as an undo step. The
    /// history keeps the last [`UNDO_STEPS`]. An object whose outline or
    /// stitch settings the edit touched has its stitches made again: how
    /// many lost the stitches edited into them by hand.
    pub fn push_undo(&mut self, doc: Document) -> usize {
        let lost = self.doc.drop_stale_stitches(&doc).len();
        self.undo.push(doc);
        self.trim_history();
        lost
    }

    /// Batches and an agent's calls need stable indices until they have
    /// combined their steps.
    pub fn trim_history(&mut self) {
        if !self.batching && !self.hold_history && self.undo.len() > UNDO_STEPS {
            let extra = self.undo.len() - UNDO_STEPS;
            self.undo.drain(..extra);
        }
    }

    pub fn clear_redo(&mut self) {
        self.redo.clear();
        self.redo_cleared = self.redo_cleared.wrapping_add(1);
    }

    /// Apply a structural change (add, delete, replace…) as one undo step:
    /// how many objects lost their stitch edits (see [`Editor::push_undo`]).
    /// A change that fails leaves the document as it was.
    pub fn edit(&mut self, f: impl FnOnce(&mut Document) -> anyhow::Result<()>) -> anyhow::Result<usize> {
        let before = self.doc.clone();
        match f(&mut self.doc) {
            Ok(()) => {
                let stitches_changed = plan_changed(&self.doc, &before);
                if stitches_changed {
                    self.drop_planned_gone(&before);
                }
                let lost = self.push_undo(before);
                self.clear_redo();
                self.stable = self.doc.clone();
                self.dirty |= stitches_changed;
                self.modified = true;
                self.refilter_issues();
                Ok(lost)
            }
            Err(e) => {
                self.doc = before;
                Err(e)
            }
        }
    }

    /// Undo or redo one step: false if there's none to take.
    pub fn step(&mut self, h: History) -> bool {
        let from = match h {
            History::Undo => &mut self.undo,
            History::Redo => &mut self.redo,
        };
        let Some(doc) = from.pop() else { return false };
        let before = std::mem::replace(&mut self.doc, doc);
        self.doc.reserve_uids_from(&before);
        // Save As changes which file the tab owns, across its whole history.
        if self.doc.path != before.path {
            self.doc.path.clone_from(&before.path);
            self.doc.name.clone_from(&before.name);
        }
        let stitches_changed = plan_changed(&self.doc, &before);
        // (What the step takes away is off the canvas at once.)
        if stitches_changed {
            self.drop_planned_gone(&before);
        }
        match h {
            History::Undo => self.redo.push(before),
            History::Redo => self.undo.push(before),
        }
        self.stable = self.doc.clone();
        self.prune_selected_shapes();
        if !self.images.is_empty() {
            let live = self.image_placements();
            self.images.retain(|id| live.iter().any(|p| p.id == *id));
        }
        self.dirty |= stitches_changed;
        self.modified = true;
        self.refilter_issues();
        true
    }

    /// Take the stitches of objects `indices` out of the plan on show (it
    /// stays good to look at until the next plan, not to sew).
    pub fn drop_planned(&mut self, indices: &[usize]) {
        if self.design.drop_shapes(indices) {
            self.drag_preview = None;
            self.replans += 1;
            self.plan_cut = true;
        }
    }

    /// [`Editor::drop_planned`] for the objects of `before` (the document
    /// the plan on show was made of) that the document no longer has.
    pub fn drop_planned_gone(&mut self, before: &Document) {
        if before.shapes.len() != self.design.per_shape.len() {
            return;
        }
        let still: std::collections::HashSet<usize> = self.doc.shapes.iter().map(|s| s.uid).collect();
        let gone: Vec<usize> = (0..before.shapes.len())
            .filter(|&i| !still.contains(&before.shapes[i].uid))
            .collect();
        self.drop_planned(&gone);
    }

    /// Clear every memo derived from the document or its plan (when switching
    /// tabs or replacing the document).
    pub fn clear_memos(&mut self) {
        self.bounds_memo.set(None);
        *self.satin_memo.borrow_mut() = None;
        *self.connections_memo.borrow_mut() = None;
        *self.stops_memo.borrow_mut() = None;
        *self.sel_memo.borrow_mut() = None;
        *self.placements.borrow_mut() = None;
        *self.what_ifs.borrow_mut() = None;
    }

    /// Refresh `snap` before a frame's tools and controls run so
    /// [`finish_in_place`](Self::finish_in_place) can tell whether this frame
    /// edited the document in place.
    pub fn note_in_place_snap(&self, snap: &mut Option<DocSnap>) {
        if !snap.as_ref().is_some_and(|m| snap_matches(&self.doc, m)) {
            *snap = Some(snapshot_of(&self.doc));
        }
    }

    /// Coalesce direct in-place edits (`doc.shapes[i].params` / `color` /
    /// `doc.settings`) into one undo step per burst (a slider, marker, or
    /// fill-angle drag). Returns `(edited_this_frame, differs_stable, lost_stitch_edits)`.
    pub fn finish_in_place(
        &mut self,
        snap: &mut Option<DocSnap>,
        pointer_down: bool,
        allow_commit: bool,
        check_stable: bool,
    ) -> (bool, bool, usize) {
        // Reuse the existing snapshot check. Idle frames never walk the
        // shapes a second time to enforce live-trace restrictions.
        let mut changed_this_frame = !snap.as_ref().is_some_and(|m| snap_matches(&self.doc, m));
        if changed_this_frame && self.doc.has_traces() && self.doc.rev() == self.stable.rev() {
            for (i, old) in self.stable.shapes.iter().enumerate() {
                if old.photo.is_none()
                    && self.stable.trace_id(i).is_some()
                    && let Some(s) = self.doc.shapes.get_mut(i)
                    && s.uid == old.uid
                {
                    // Layer visibility and locking apply to the whole frame.
                    if s.params != old.params {
                        let (lock, hide) = (s.params.lock, s.params.hide);
                        s.params.clone_from(&old.params);
                        s.params.lock = lock;
                        s.params.hide = hide;
                    }
                    // (Its thread may change: a retrace keeps it.)
                }
            }
            changed_this_frame = !snap.as_ref().is_some_and(|m| snap_matches(&self.doc, m));
        }
        if changed_this_frame {
            *snap = Some(snapshot_of(&self.doc));
        }
        let differs_stable =
            (changed_this_frame || check_stable) && !docs_snap_eq(&self.doc, &self.stable);
        let edited = changed_this_frame && differs_stable && allow_commit;
        let returned_to_stable = changed_this_frame && !differs_stable && self.editing && allow_commit;
        let mut lost = 0;
        if edited {
            if !self.editing {
                if self.join_burst && self.last_burst == Some(self.undo.len()) {
                    // (What the burst before it started from is still the
                    // step to go back to.)
                    lost = self.doc.drop_stale_stitches(&self.stable).len();
                } else {
                    lost = self.push_undo(self.stable.clone());
                }
                self.last_burst = Some(self.undo.len());
                self.clear_redo();
                self.editing = true;
            } else {
                // (A later frame of the same burst may be the one that
                // changes a stitch setting.)
                lost = self.doc.drop_stale_stitches(&self.stable).len();
            }
            self.dirty = true;
            self.modified = true;
        } else if returned_to_stable {
            // Dragged back to the pre-burst value while still holding: replan
            // so rendered stitches return to match `self.doc`.
            self.dirty = true;
        }
        if !edited && self.editing && !pointer_down {
            self.editing = false;
            self.stable = self.doc.clone();
        }
        (edited || returned_to_stable, differs_stable, lost)
    }

    /// Back to how the document was before the in-place edits being made (a
    /// drag called off), with no undo step for them.
    pub fn call_off_in_place(&mut self) {
        if !self.editing {
            return;
        }
        self.doc = self.stable.clone();
        self.editing = false;
        if self.undo.last().is_some_and(|u| docs_snap_eq(u, &self.doc)) {
            self.undo.pop();
        }
        self.dirty = true;
    }

    /// Put `doc` in the place of the document (open, new): its history
    /// starts afresh, nothing is selected, and nothing's planned of it
    /// yet. A design with a lot to plan is planned on the worker from the
    /// start.
    pub fn replace(&mut self, doc: Document) {
        self.doc = doc;
        self.stable = self.doc.clone();
        self.selected = None;
        self.multi.clear();
        self.images.clear();
        self.isolated.clear();
        self.deleted_names.clear();
        self.undo.clear();
        self.clear_redo();
        self.editing = false;
        self.pending_history = None;
        self.dirty = true;
        self.modified = false;
        self.plan_cut = false;
        self.plan_cache = Default::default();
        self.names = self.doc.object_names();
        // (What's on show till its first plan mustn't be the last
        // document's stitches.)
        self.planner.superseded();
        self.planner.failed = false;
        self.drag_preview = None;
        self.design = crate::design::Design::default();
        self.issues.clear();
        self.ignored.clear();
        self.replans += 1;
        self.clear_memos();
        if self.heavy_to_plan() {
            self.planner.expect_slow();
        } else {
            self.planner.entered(false);
        }
    }

    /// Whether the document is one whose plan may well take longer than a
    /// frame, going by what's in it (it hasn't been planned yet to know):
    /// any lettering (its letters are split the first time, which can
    /// take seconds), a photo, or more artwork than a few plain shapes.
    pub fn heavy_to_plan(&self) -> bool {
        const SHAPES: usize = 20;
        const POINTS: usize = 400;
        let shapes = &self.doc.shapes;
        if shapes.len() >= SHAPES
            || self.has_photo()
            || self.has_couching_fill()
            || (0..shapes.len()).any(|i| self.doc.is_lettering(i))
        {
            return true;
        }
        let mut points = 0;
        for s in shapes {
            points += match &s.geometry {
                crate::svg::Geometry::Fill { rings, .. } => rings.iter().map(Vec::len).sum::<usize>(),
                crate::svg::Geometry::Stroke { lines, .. } => lines.iter().map(|(l, _)| l.len()).sum::<usize>(),
            };
            if points >= POINTS {
                return true;
            }
        }
        false
    }

    /// Routing yarn between rows in a couched fill can take longer than a
    /// frame even when its outlines have very few points: a disc with one
    /// hole in it is enough, so there's no telling by counting.
    pub fn has_couching_fill(&self) -> bool {
        self.doc.shapes.iter().any(|s| {
            s.params.kind == Some(crate::params::Kind::Couching)
                && s.params.couching_fills()
                && matches!(&s.geometry, crate::svg::Geometry::Fill { .. })
        })
    }

    /// The plan shown is of the document as it is now.
    pub fn plan_is_current(&self) -> bool {
        !self.dirty && !self.planner.pending && !self.plan_cut && !self.planner.failed
    }

    /// Whether a photo's rows are in the document (sewn anew on the worker,
    /// whatever the last plan took).
    pub fn has_photo(&self) -> bool {
        self.doc
            .shapes
            .iter()
            .any(|s| s.photo.is_some() && s.params.kind == Some(crate::params::Kind::Photo))
    }

    /// Plan the stitches here and now. An internal error planning (a panic
    /// on some odd geometry) keeps the last plan and says what it was,
    /// rather than ending the app.
    pub fn plan(&mut self) -> Planned {
        let t = Stopwatch::start();
        let planned = crate::design::caught(|| {
            let design = self.doc.plan_cached(&mut self.plan_cache);
            let issues = checks::check(
                &self.doc.shapes,
                &design,
                &self.plan_options(),
                Some(self.doc.settings.hoop()),
                self.doc.settings.cloth,
            );
            (design, issues)
        });
        self.drag_preview = None;
        let was = self.design.stitch_count();
        match planned {
            Ok((design, issues)) => {
                self.design = design;
                self.set_issues(issues);
                // (Whatever the worker's last one came to.)
                self.planner.failed = false;
            }
            Err(e) => {
                self.planner.failed = true;
                self.names = self.doc.object_names();
                self.dirty = false;
                self.planner.superseded();
                return Err(super::planner::panic_text(&e));
            }
        }
        self.plan_ms = t.ms();
        self.replans += 1;
        self.plan_generation = self.replans;
        self.plan_cut = false;
        // A slow plan sends the next ones to the worker; one made here
        // supersedes any still out.
        self.planner.took(self.plan_ms);
        if self.has_photo() {
            self.planner.expect_slow();
        }
        self.planner.superseded();
        self.names = self.doc.object_names();
        self.dirty = false;
        Ok(was)
    }

    /// Ask the worker (woken by `wake`) for the plan. A quick one is waited
    /// for and taken in here; past that the current plan stays until it's
    /// back.
    pub fn ask_for_plan(&mut self, wake: impl FnOnce() -> super::planner::Wake) -> Asked {
        self.planner.unhold();
        // (In a test that reads the plan straight away: see `timed`.)
        if !self.planner.slow && !self.planner.timed {
            return Asked::Here(self.plan());
        }
        let job = super::planner::Job {
            name: self.doc.name.clone(),
            shapes: self.doc.shapes.clone(),
            opt: self.plan_options(),
            hoop: self.doc.settings.hoop(),
            cloth: self.doc.settings.cloth,
        };
        if !self.planner.send(job, wake) {
            // No worker after all: plan here.
            return Asked::Here(self.plan());
        }
        // Names are cheap, and the lists show them straight away.
        self.names = self.doc.object_names();
        self.dirty = false;
        if !self.planner.slow {
            if self.planner.wait(super::planner::SLOW_MS)
                && let Some(planned) = self.take_plan()
            {
                return Asked::Here(planned);
            }
            self.planner.expect_slow();
        }
        Asked::Sent
    }

    /// [`Editor::ask_for_plan`] in the middle of a frame, of the worker
    /// that's there: the plan if it was quick, none if it's still to come.
    pub fn plan_if_quick(&mut self) -> Option<Planned> {
        if !self.planner.timed || !self.planner.started() {
            return Some(self.plan());
        }
        match self.ask_for_plan(|| std::sync::Arc::new(|| {})) {
            Asked::Here(planned) => Some(planned),
            Asked::Sent => None,
        }
    }

    /// Take in a plan the worker finished, if it's still the newest and
    /// the document hasn't changed since it was asked for: None if there's
    /// none to take.
    pub fn take_plan(&mut self) -> Option<Planned> {
        let d = match self.planner.take() {
            super::planner::Taken::Nothing => return None,
            super::planner::Taken::Plan(d) => d,
            // The worker ended (it can't have, short of running out of
            // memory): what it was asked for is planned again, by a new
            // one or here, rather than waited for for good.
            super::planner::Taken::WorkerGone { was_pending } => {
                if was_pending {
                    self.dirty = true;
                }
                return None;
            }
        };
        // Edited since it was asked for: it's the plan of a document that's
        // gone, its objects numbered as that one's were. The plan asked for
        // next takes its place.
        if self.dirty {
            return None;
        }
        self.planner.failed = d.result.is_err();
        let (design, issues) = match d.result {
            Ok(x) => x,
            Err(e) => return Some(Err(e)),
        };
        let was = self.design.stitch_count();
        self.drag_preview = None;
        self.design = design;
        self.set_issues(issues);
        self.plan_ms = d.ms;
        self.planner.took(d.ms);
        if self.has_photo() {
            self.planner.expect_slow();
        }
        self.replans += 1;
        self.plan_generation = self.replans;
        self.plan_cut = false;
        Some(Ok(was))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c03030"/></svg>"##;
        let mut e = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        e.planner.timed = false;
        e
    }

    #[test]
    fn undoing_a_preset_of_the_same_size_updates_the_sewing_field() {
        use crate::hoop::{Hoop, HoopShape};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect x="10" y="10" width="80" height="80"/></svg>"#;
        let mut ed = Editor::new(Document::from_svg(svg, "square", None).unwrap());
        ed.doc.settings.set_hoop(Hoop::rect(91., 91.), None);
        ed.plan().unwrap();
        let outside = |ed: &Editor| ed.issues.iter().any(|i| i.shape.is_none() && i.level == checks::Level::Error);
        assert!(!outside(&ed));
        ed.edit(|d| {
            d.settings.set_hoop(Hoop::new(91., 91., HoopShape::Round), Some("mighty-91x91"));
            Ok(())
        }).unwrap();
        assert!(ed.dirty);
        ed.plan().unwrap();
        assert!(outside(&ed));
        for (action, expected) in [(History::Undo, false), (History::Redo, true)] {
            assert!(ed.step(action) && ed.dirty);
            ed.plan().unwrap();
            assert_eq!(outside(&ed), expected);
        }
    }

    /// However quick the last plan was, a slow one is never waited for here.
    #[test]
    fn a_plan_that_turns_out_slow_is_left_to_the_worker() {
        let mut e = editor();
        e.planner.timed = true;
        let wake = || -> crate::editor::planner::Wake { std::sync::Arc::new(|| {}) };
        // Rows of rings, each worked out alone: far over a frame's time.
        let rings: String = (0..900)
            .map(|k| {
                let (x, y) = (k % 30 * 4, k / 30 * 4);
                format!("M{x} {y}h3v3h-3z M{} {}h1v1h-1z ", x + 1, y + 1)
            })
            .collect();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="130mm" height="130mm" viewBox="0 0 130 130"><path id="rings" fill-rule="evenodd" d="{rings}" fill="#c03030"/></svg>"##
        );
        e.doc = Document::from_svg(&svg, "t", None).unwrap();
        let t = std::time::Instant::now();
        assert!(matches!(e.ask_for_plan(wake), Asked::Sent));
        let waited = t.elapsed().as_secs_f64() * 1000.0;
        assert!(e.planner.pending && e.planner.slow);
        let t = std::time::Instant::now();
        let planned = loop {
            if let Some(p) = e.take_plan() {
                break p;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        planned.unwrap();
        let took = t.elapsed().as_secs_f64() * 1000.0;
        assert!(waited < 12.0 + took, "waited {waited:.0} ms of {took:.0}");
        assert!(e.design.stitch_count() > 0 && e.plan_is_current());
    }

    #[test]
    fn an_edit_is_one_step_back_and_forward() {
        let mut e = editor();
        e.plan().unwrap();
        let stitches = e.design.stitch_count();
        assert!(stitches > 0);
        let was = e.doc.shapes[0].color;
        e.edit(|d| {
            d.shapes[0].color = [0, 0, 0];
            Ok(())
        })
        .unwrap();
        assert!(e.dirty && e.modified && !e.plan_is_current());
        assert_eq!(e.undo.len(), 1);
        assert!(e.step(History::Undo));
        assert_eq!(e.doc.shapes[0].color, was);
        assert!(e.step(History::Redo));
        assert_eq!(e.doc.shapes[0].color, [0, 0, 0]);
        assert!(!e.step(History::Redo));
        assert_eq!(e.plan(), Ok(stitches));
        assert!(e.plan_is_current());
    }

    #[test]
    fn a_failed_edit_leaves_the_document_as_it_was() {
        let mut e = editor();
        let before = e.doc.shapes.len();
        assert!(e.edit(|d| {
            d.shapes.clear();
            anyhow::bail!("no")
        })
        .is_err());
        assert_eq!(e.doc.shapes.len(), before);
        assert!(e.undo.is_empty() && !e.modified);
    }

    #[test]
    fn a_deleted_objects_stitches_go_from_the_plan_at_once() {
        let mut e = editor();
        e.plan().unwrap();
        e.edit(|d| {
            d.shapes.clear();
            Ok(())
        })
        .unwrap();
        assert_eq!(e.design.stitch_count(), 0);
        assert!(e.plan_cut);
    }

    #[test]
    fn replace_clears_isolation_deleted_names_and_memos() {
        let mut e = editor();
        e.plan().unwrap();
        e.bounds_memo.set(Some((e.replans, e.design.bounds())));
        e.isolated.push("g".into());
        e.deleted_names.push("old".into());
        e.plan_cut = true;
        e.editing = true;
        e.pending_history = Some(History::Undo);
        let fresh = Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><circle id="dot" cx="20" cy="20" r="8" fill="#102030"/></svg>"##,
            "fresh",
            None,
        )
        .unwrap();
        e.replace(fresh);
        assert!(e.isolated.is_empty());
        assert!(e.deleted_names.is_empty());
        assert!(!e.plan_cut);
        assert!(!e.editing);
        assert!(e.pending_history.is_none());
        assert!(e.bounds_memo.get().is_none());
        assert_eq!(e.names.len(), 1);
    }

    #[test]
    fn finish_in_place_coalesces_burst_and_clears_redo() {
        let mut e = editor();
        e.plan().unwrap();
        e.edit(|d| {
            d.shapes[0].color = [10, 20, 30];
            Ok(())
        })
        .unwrap();
        assert!(e.step(History::Undo));
        assert_eq!(e.redo.len(), 1);
        let cleared0 = e.redo_cleared;
        let mut snap = None;
        e.note_in_place_snap(&mut snap);
        // Two frames of dragging a fill angle in place coalesce into one undo step.
        e.doc.shapes[0].params.angle = Some(30.0);
        let (edited1, _, _) = e.finish_in_place(&mut snap, true, true, false);
        assert!(edited1 && e.editing && e.redo.is_empty() && e.redo_cleared != cleared0);
        e.doc.shapes[0].params.angle = Some(45.0);
        let (edited2, _, _) = e.finish_in_place(&mut snap, true, true, false);
        assert!(edited2 && e.undo.len() == 1);
        // Releasing the pointer ends the burst and updates `stable`.
        let (edited3, _, _) = e.finish_in_place(&mut snap, false, true, false);
        assert!(!edited3 && !e.editing);
        assert_eq!(e.stable.shapes[0].params.angle, Some(45.0));
    }

    #[test]
    fn finish_in_place_returning_to_initial_repaints() {
        let mut e = editor();
        e.plan().unwrap();
        let mut snap = None;
        e.note_in_place_snap(&mut snap);
        e.dirty = false;
        e.doc.shapes[0].params.angle = Some(35.0);
        let (edited1, _, _) = e.finish_in_place(&mut snap, true, true, false);
        assert!(edited1 && e.editing && e.undo.len() == 1);
        // Drag slider back to initial value and release.
        e.note_in_place_snap(&mut snap);
        e.dirty = false;
        e.doc.shapes[0].params.angle = None;
        let (edited2, _, _) = e.finish_in_place(&mut snap, false, true, false);
        assert!(edited2, "returning to initial value must trigger replan");
        assert!(!e.editing);
        assert!(e.dirty);
        // (The burst's undo step stays: it may hold hand-edited stitches the
        // first frame of the burst took away.)
        assert_eq!(e.undo.len(), 1);
    }

    #[test]
    fn undo_prunes_multi_selection_and_promotes_survivor() {
        let mut e = editor();
        let first_uid = e.doc.shapes[0].uid;
        e.edit(|d| {
            d.add_svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm"><rect id="b" x="25" y="5" width="10" height="10" fill="#3030c0"/></svg>"##,
                crate::document::Placement::default(),
            )?;
            Ok(())
        })
        .unwrap();
        let added_uid = e.doc.shapes[1].uid;
        // Primary selection is the added shape; `multi` holds both.
        e.selected = Some(added_uid);
        e.multi = vec![first_uid, added_uid];
        assert!(e.step(History::Undo));
        assert_eq!(e.selected, Some(first_uid), "surviving multi UID promoted to primary");
        assert!(e.multi.is_empty(), "single survivor collapses multi");
    }
}

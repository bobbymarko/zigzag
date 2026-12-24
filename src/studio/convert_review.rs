//! Make Editable: a stitch file (PES, DST…) read back as artwork.
//!
//! A machine file opens as the stitches it holds, and a strip over the
//! canvas offers to make it editable. The reading ([`Document::trace_stitches`])
//! is worked out behind it, off this thread. Once made, the design is under
//! review: only the parts that didn't come back as they were sewn are
//! marked, each with the other ways to read it. The Review bar sets the
//! original beside the design, or shows where the stitches differ from the
//! original's, and Done ends the review.
//!
//! Each tab has its own ([`crate::tabs::Tab`]).

use crate::app::{Studio, shape_bounds};
use crate::dialog;
use crate::icons::{self, Icon};
use crate::theme::{pal, pal_ui, space};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::{Arc, mpsc};
use zigzag::design::Design;
use zigzag::document::{
    self, Document, Doubt, Needle, Picture, Reading, SeenText, SewnText, StitchTrace, TRACE_CELL as CELL, TextReaders,
    TracedText,
};
use zigzag::geom::{Bounds, P};
use zigzag::i18n::tr;
use zigzag::params::Kind;
use zigzag::{tr, trn};

/// The view slot the original's stitches are kept on the GPU in, and what
/// its generations count from (see `Studio::paint_stitches_in`): the review
/// panes' first, which are never on show at the same time.
const SLOT: usize = 4;
const GENERATIONS: u64 = 1 << 51;

/// How tall what's in the Review bar is.
const BAR_H: f32 = 28.0;
const UNSURE: Color32 = Color32::from_rgb(255, 149, 0);
const SETTLED: Color32 = Color32::from_rgb(52, 168, 83);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    /// The strip is up; the reading is worked out behind it.
    Offer,
    /// Made editable, and being looked over.
    Review,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compare {
    #[default]
    Editable,
    Side,
    Diff,
    /// The agent at work on it, where it differs still showing: only while
    /// its turn goes on.
    Agent,
}

/// Where the stitches differ from the original's.
struct Differs {
    /// For this plan's number.
    plan: u64,
    cells: Arc<Vec<(i32, i32)>>,
    /// How much of the two is alike, 0 to 100 (that only when all of it is).
    alike: u32,
}

/// A stitch file read as artwork, with what it was read from.
struct Read {
    raw: Document,
    /// The file's stitches.
    original: Arc<Design>,
    trace: StitchTrace,
    /// The lines of text among its parts.
    text: Vec<TracedText>,
}

/// What reads the words in a stitch file: in a picture of the stitches, and
/// in the needle points themselves.
#[derive(Clone, Copy, Default)]
struct Readers {
    picture: Option<fn(&Picture) -> Vec<SeenText>>,
    stitches: Option<fn(&[Needle]) -> Vec<SewnText>>,
}

/// How a part is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// The way ZigZag read it.
    Guess,
    As(Reading),
    /// Letters, as text to type in.
    Text,
    /// And each as a shape of its own.
    Shapes,
}

/// What there is to look over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    /// One of the reading's runs.
    Run(usize, Doubt),
    /// A line of its text, all the runs its letters are.
    Text(usize),
}

/// A part to look over.
#[derive(Clone)]
struct Flag {
    of: Of,
    /// Its readings, with the objects each made, last made last: undone,
    /// it's the one before's objects that are there. (Of a line of text,
    /// as text: the shapes are in [`ConvertReview::made`].)
    made: Vec<(How, Vec<usize>)>,
    /// Looks Right was pressed.
    ok: bool,
}

#[derive(Default)]
pub struct ConvertReview {
    pub stage: Stage,
    job: Option<mpsc::Receiver<Result<Box<Read>, String>>>,
    read: Option<Box<Read>>,
    /// Why this file can't be made editable.
    failed: Option<String>,
    /// Make Editable was pressed before the reading was ready.
    want: bool,
    /// The pointer is on Make Editable: what it will make is outlined.
    peek: bool,
    /// The strip was put away (Not Now).
    dismissed: bool,
    /// Revision to resume reviewing if the conversion itself is redone.
    undone: Option<u64>,
    flags: Vec<Flag>,
    /// The objects each of the reading's runs became, by uid.
    made: Vec<Vec<usize>>,
    pub compare: Compare,
    /// The view from before the original was set beside the design, to go
    /// back to.
    view: Option<crate::canvas::View>,
    /// The part whose choices are open.
    open: Option<usize>,
    diff: Option<Differs>,
    /// The turn the agent's on is for this (its button in the Review bar).
    asked: bool,
    #[cfg(test)]
    readers: Readers,
}

impl ConvertReview {
    /// What there is here to read words with.
    #[cfg(not(test))]
    fn readers(&self) -> Readers {
        reader::here()
    }

    /// (A test says what's read: not every computer can.)
    #[cfg(test)]
    fn readers(&self) -> Readers {
        self.readers
    }
}

/// What a click in the floating parts asks for.
enum Do {
    Make,
    NotNow,
    Reoffer,
    Pick(usize, How),
    LooksRight(usize),
    Close,
    Compare(Compare),
    /// The agent goes over it.
    Ask,
    /// And stops.
    Stop,
    Done,
}

/// `now` is still the document `was` was read from, as far as the reading
/// goes: its stitches, threads and settings.
fn unchanged(was: &Document, now: &Document) -> bool {
    was.rev() == now.rev()
        && was.shapes.len() == now.shapes.len()
        && was
            .shapes
            .iter()
            .zip(&now.shapes)
            .all(|(a, b)| a.uid == b.uid && a.color == b.color && a.params == b.params)
}

/// The stitch file `raw` read as artwork, its words by `readers`.
fn read_file(raw: Document, readers: Readers) -> Result<Box<Read>, String> {
    let read = zigzag::design::caught(|| -> anyhow::Result<Box<Read>> {
        let trace = raw.trace_stitches()?;
        let original = Arc::new(raw.plan());
        // (Without its words it's as good as it was: letters are shapes.)
        let (picture, stitches) = (readers.picture, readers.stitches);
        let readers = TextReaders {
            picture: picture.as_ref().map(|r| r as _),
            stitches: stitches.as_ref().map(|r| r as _),
        };
        let text = zigzag::design::caught(|| raw.trace_text(&trace, readers)).unwrap_or_default();
        Ok(Box::new(Read { raw, original, trace, text }))
    });
    match read {
        Ok(r) => r.map_err(|e| format!("{e:#}")),
        Err(_) => Err("internal error".into()),
    }
}

impl Studio {
    /// The document in front is a machine file as it opened.
    fn stitches_only(&self) -> bool {
        self.ed.doc.path.is_none() && self.ed.doc.can_trace_stitches()
    }

    /// The reading that's ready, if it's of the document as it is now.
    fn convert_ready(&self) -> Option<&Read> {
        self.convert.read.as_deref().filter(|r| unchanged(&r.raw, &self.ed.doc))
    }

    /// The document in front, all stitches, is the file's again: not a
    /// design whose every part was read as its original stitches.
    fn convert_undone(&self) -> bool {
        self.convert_ready().is_some()
            || !self
                .convert
                .flags
                .iter()
                .any(|f| f.made.last().is_some_and(|m| m.0 == How::As(Reading::Original)))
    }

    /// History is also driven by tools between frames, or without a window.
    pub(crate) fn convert_history(&mut self) {
        if self.convert.stage == Stage::Review && self.stitches_only() && self.convert_undone() {
            self.convert.undone = self.ed.redo.last().map(Document::plan_rev);
            self.convert.stage = Stage::Idle;
            self.convert.dismissed = true;
            self.convert.open = None;
            self.convert_compare(Compare::Editable);
        } else if self.convert.stage == Stage::Idle && self.convert.undone == Some(self.ed.doc.plan_rev()) {
            self.convert.stage = Stage::Review;
            self.convert.undone = None;
        }
    }

    /// The editor rolls its own state back on error. Keep the tab's
    /// part assignments and check marks in the same transaction.
    pub(crate) fn with_review_rollback(
        &mut self,
        name: &str,
        args: &serde_json::Value,
        run: impl FnOnce(&mut Self) -> crate::mcp::ToolResult,
    ) -> crate::mcp::ToolResult {
        let atomic = name == "batch" && args["atomic"].as_bool() != Some(false);
        let saved = (self.convert.stage == Stage::Review && (atomic || name == "set_part"))
            .then(|| (self.convert.flags.clone(), self.convert.made.clone()));
        let result = run(self);
        if result.is_error && let Some((flags, made)) = saved {
            self.convert.flags = flags;
            self.convert.made = made;
        }
        if matches!(name, "undo" | "redo" | "batch") {
            self.convert_history();
        }
        result
    }

    /// Read the file in front as artwork, off this thread.
    fn convert_start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let raw = self.ed.doc.clone();
        let readers = self.convert.readers();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("zigzag-trace".into()).spawn(move || {
            let _ = tx.send(read_file(raw, readers));
            ctx.request_repaint();
        });
        self.convert.read = None;
        self.convert.failed = started.as_ref().err().map(|e| e.to_string());
        self.convert.job = started.is_ok().then_some(rx);
    }

    fn take_reading(&mut self) {
        let done = match &self.convert.job {
            Some(rx) => match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("internal error".into())),
                Err(mpsc::TryRecvError::Empty) => None,
            },
            None => None,
        };
        if let Some(r) = done {
            self.convert.job = None;
            match r {
                Ok(r) => self.convert.read = Some(r),
                Err(e) => self.convert.failed = Some(e),
            }
        }
    }

    /// A queued Make Editable can wait across frames for the same worker
    /// as the button. The window might be hidden, so poll here too.
    pub(crate) fn reading_for_tool(&mut self, ctx: &egui::Context) -> Result<bool, String> {
        if self.convert.stage == Stage::Review || !self.stitches_only() {
            return Ok(false);
        }
        self.take_reading();
        if self.convert_ready().is_some() {
            return Ok(false);
        }
        if self.convert.job.is_none() && self.convert.failed.is_none() {
            self.convert_start(ctx);
        }
        match self.convert.failed.take() {
            Some(why) => Err(why),
            None => Ok(true),
        }
    }

    /// Each frame: offer a stitch file the strip, and take in its reading.
    pub(crate) fn convert_tick(&mut self, ctx: &egui::Context) {
        self.take_reading();
        if self.convert.asked && !self.agent.running() && self.agent.held.is_none() {
            self.convert_answered(false);
        }
        let raw = self.stitches_only();
        match self.convert.stage {
            Stage::Idle if raw && !self.convert.dismissed => {
                self.convert.stage = Stage::Offer;
                self.convert.want = false;
                if self.convert.job.is_none() && self.convert_ready().is_none() {
                    self.convert_start(ctx);
                }
            }
            Stage::Offer if !raw => self.convert.stage = Stage::Idle,
            Stage::Offer if self.convert.want && self.convert.job.is_none() => {
                if self.convert_ready().is_some() {
                    self.convert_now();
                } else if self.convert.failed.is_none() {
                    // (Edited since it was read: read again.)
                    self.convert_start(ctx);
                }
            }
            Stage::Review if raw => self.convert_history(),
            Stage::Idle if self.convert.undone.is_some() => self.convert_history(),
            _ => {}
        }
    }

    /// Put the artwork in the stitches' place, as one step to undo.
    fn convert_now(&mut self) {
        self.convert.want = false;
        self.convert.peek = false;
        let Some(mut read) = self.convert.read.take() else {
            return;
        };
        // (What's under review mustn't change under it.)
        self.convert.job = None;
        let all: Vec<usize> = (0..read.trace.doc.shapes.len()).collect();
        let mut added = Vec::new();
        // The text that's as good as the shapes of its letters takes their
        // place.
        let mut texts: Vec<Vec<usize>> = vec![Vec::new(); read.text.len()];
        let mut lines = Vec::new();
        for (t, text) in read.text.iter_mut().enumerate().filter(|(_, t)| t.sure) {
            let objects = 0..text.doc.shapes.len();
            if let Ok(copied) = text.doc.copy(&objects.collect::<Vec<_>>()) {
                let of: Vec<usize> = text.parts.iter().flat_map(|&k| read.trace.runs[k].objects.clone()).collect();
                lines.push((t, of, copied));
            }
        }
        let mut uids = Vec::new();
        let finest = read.trace.doc.settings.min_stitch_mm;
        let made = read.trace.doc.copy(&all).and_then(|copied| {
            self.structural(|d| {
                let name = d.name.clone();
                zigzag::editor::tools::agent::empty_for_the_same_job(d);
                d.name = name;
                added = d.paste(&copied, P::default())?;
                // (What's under another object was sewn there: the file says
                // so.)
                d.settings.remove_overlaps = false;
                // (Stitches ZigZag makes now, not the file's, which sew as
                // they came.)
                if d.shapes.iter().all(|s| s.params.kind != Some(Kind::Manual)) {
                    d.settings.min_stitch_mm = finest;
                }
                anyhow::ensure!(added.len() == all.len(), "an object was lost");
                uids = added.iter().map(|&i| d.shapes[i].uid).collect();
                for (t, of, copied) in &lines {
                    let old: Vec<usize> =
                        (0..d.shapes.len()).filter(|&i| of.iter().any(|&o| uids[o] == d.shapes[i].uid)).collect();
                    let at = d.replace_objects(&old, copied)?;
                    texts[*t] = d.shapes[at].iter().map(|s| s.uid).collect();
                }
                Ok(())
            })
        });
        if let Err(e) = made {
            self.convert.failed = Some(format!("{e:#}"));
            self.convert.read = Some(read);
            return;
        }
        self.convert.made = read.trace.runs.iter().map(|r| uids[r.objects.clone()].to_vec()).collect();
        // Text always has a look: what it says is a guess, however well its
        // letters fit. (The doubts about its letters' shapes go with them.)
        let lettered = |k: usize| read.text.iter().position(|t| t.parts.contains(&k));
        self.convert.flags = read
            .trace
            .runs
            .iter()
            .enumerate()
            .filter_map(|(run, r)| match lettered(run) {
                Some(t) if read.text[t].parts[0] == run => {
                    let text = std::mem::take(&mut texts[t]);
                    let made = if text.is_empty() { Vec::new() } else { vec![(How::Guess, text)] };
                    Some(Flag { of: Of::Text(t), made, ok: false })
                }
                Some(_) => None,
                None => {
                    let made = vec![(How::Guess, uids[r.objects.clone()].to_vec())];
                    Some(Flag { of: Of::Run(run, r.doubt?), made, ok: false })
                }
            })
            .collect();
        self.convert.read = Some(read);
        self.convert.stage = Stage::Review;
        self.convert.undone = None;
        self.convert.compare = Compare::Editable;
        self.convert.open = None;
        self.convert.diff = None;
        self.ed.selected = None;
        self.ed.multi.clear();
    }

    /// The objects among `uids` that are there, by index.
    fn indices_of(&self, uids: &[usize]) -> Vec<usize> {
        let shapes = &self.ed.doc.shapes;
        (0..shapes.len()).filter(|&i| uids.contains(&shapes[i].uid)).collect()
    }

    /// How part `i` is read now, and its objects (none: they were deleted).
    fn flag_now(&self, i: usize) -> Option<(How, Vec<usize>)> {
        self.flag_now_by(i, |uids| self.indices_of(uids))
    }

    fn flag_now_by(&self, i: usize, indices: impl Fn(&[usize]) -> Vec<usize>) -> Option<(How, Vec<usize>)> {
        let flag = &self.convert.flags[i];
        let made = flag.made.iter().rev().find_map(|(how, uids)| {
            let at = indices(uids);
            (!at.is_empty()).then_some((*how, at))
        });
        let Of::Text(t) = flag.of else {
            return made;
        };
        made.or_else(|| {
            let text = self.convert.read.as_ref()?.text.get(t)?;
            let uids: Vec<usize> = text.parts.iter().flat_map(|&k| self.convert.made[k].iter().copied()).collect();
            let at = indices(&uids);
            (!at.is_empty()).then_some((if text.sure { How::Shapes } else { How::Guess }, at))
        })
    }

    /// The line of text part `i` is, and whether it's text now, not shapes.
    fn flag_text(&self, i: usize) -> Option<(&TracedText, bool)> {
        let Of::Text(t) = self.convert.flags[i].of else {
            return None;
        };
        let text = self.convert.read.as_ref()?.text.get(t)?;
        let how = self.flag_now(i)?.0;
        Some((text, how == How::Text || (how == How::Guess && text.sure)))
    }

    fn flag_unsure(&self, i: usize) -> bool {
        !self.convert.flags[i].ok && self.flag_now(i).is_some_and(|(how, _)| how == How::Guess)
    }

    fn flags_unsure(&self) -> usize {
        (0..self.convert.flags.len()).filter(|&i| self.flag_unsure(i)).count()
    }

    fn bounds_of(&self, objects: &[usize]) -> Option<Bounds> {
        let mut all = Bounds::empty();
        for &i in objects {
            let b = shape_bounds(&self.ed.doc.shapes[i]);
            if !b.is_empty() {
                all.add(b.min);
                all.add(b.max);
            }
        }
        (!all.is_empty()).then_some(all)
    }

    /// The kind of stitching ZigZag read part `i` as.
    fn guess_kind(&self, i: usize) -> Option<Kind> {
        let read = self.convert.read.as_ref()?;
        let Of::Run(run, _) = self.convert.flags[i].of else {
            return None;
        };
        let first = read.trace.runs[run].objects.start;
        read.trace.doc.shapes.get(first)?.params.kind
    }

    /// Part `i`'s readings, ZigZag's own among them.
    fn readings_of(&self, i: usize) -> Vec<(How, &'static str, String)> {
        let Some(read) = &self.convert.read else {
            return Vec::new();
        };
        let run = match self.convert.flags[i].of {
            Of::Run(run, _) => run,
            Of::Text(t) => {
                let t = &read.text[t];
                let (text, shapes) = if t.sure { (How::Guess, How::Shapes) } else { (How::Text, How::Guess) };
                let says = tr!("“{text}” in {font}", text = t.spec.text, font = t.spec.font);
                return vec![
                    (text, tr("Text"), says),
                    (shapes, tr("Shapes"), tr("Each letter a shape of its own").to_string()),
                ];
            }
        };
        let guess = self.guess_kind(i);
        let mut out: Vec<_> = read.trace.runs[run]
            .readings
            .iter()
            .map(|(r, _)| {
                let (kind, label, detail) = match r {
                    Reading::Fill => (Kind::Fill, tr("Fill"), tr("Rows of stitches")),
                    Reading::Satin => (Kind::Satin, tr("Satin"), tr("Stitches swing from side to side")),
                    Reading::Original => (Kind::Manual, tr("Original Stitches"), tr("Kept exactly as sewn")),
                };
                (if guess == Some(kind) { How::Guess } else { How::As(*r) }, label, detail.to_string())
            })
            .collect();
        if !out.iter().any(|(how, ..)| *how == How::Guess) {
            out.insert(0, (How::Guess, tr("Run"), tr("A single line of stitches").to_string()));
        }
        out
    }

    /// Read part `i` another way: what stands for it now gives way, at the
    /// same place in the sewing order.
    fn convert_pick(&mut self, i: usize, how: How) {
        let Some((now, old)) = self.flag_now(i) else {
            return;
        };
        if now == how {
            return;
        }
        let Some(read) = self.convert.read.as_mut() else {
            return;
        };
        let whole = |d: &mut Document| d.copy(&(0..d.shapes.len()).collect::<Vec<_>>());
        // (Letters as shapes: whose each is.)
        let mut letters = Vec::new();
        let copied = match self.convert.flags[i].of {
            Of::Text(t) => {
                let text = &mut read.text[t];
                if how == How::Text || (how == How::Guess && text.sure) {
                    whole(&mut text.doc)
                } else {
                    letters = text
                        .parts
                        .iter()
                        .flat_map(|&k| read.trace.runs[k].objects.clone().map(move |o| (k, o)))
                        .collect();
                    letters.sort_by_key(|l| l.1);
                    read.trace.doc.copy(&letters.iter().map(|l| l.1).collect::<Vec<_>>())
                }
            }
            Of::Run(run, _) => {
                let run = &mut read.trace.runs[run];
                match how {
                    How::As(r) => match run.readings.iter_mut().find(|(k, _)| *k == r) {
                        Some((_, d)) => whole(d),
                        None => return,
                    },
                    _ => read.trace.doc.copy(&run.objects.clone().collect::<Vec<_>>()),
                }
            }
        };
        let mut at = 0..0;
        let done = copied.and_then(|c| {
            self.structural(|d| {
                at = d.replace_objects(&old, &c)?;
                anyhow::ensure!(letters.is_empty() || at.len() == letters.len(), "a letter was lost");
                Ok(())
            })
        });
        match done {
            Ok(()) => {
                let uids: Vec<usize> = self.ed.doc.shapes[at].iter().map(|s| s.uid).collect();
                let flag = &mut self.convert.flags[i];
                if letters.is_empty() {
                    flag.made.push((how, uids));
                } else {
                    for ((k, _), uid) in letters.into_iter().zip(uids) {
                        self.convert.made[k].push(uid);
                    }
                }
                flag.ok = false;
                self.ed.selected = None;
                self.ed.multi.clear();
            }
            Err(e) => self.ws.status = tr!("Couldn't change that part: {error}", error = format!("{e:#}")),
        }
    }

    /// Look at the design another way. Side by side, each half has all of
    /// it to start with.
    fn convert_compare(&mut self, to: Compare) {
        let from = std::mem::replace(&mut self.convert.compare, to);
        if to == Compare::Side && from != Compare::Side {
            self.convert.view = Some(self.ws.view);
            self.fit_pending = true;
        } else if from == Compare::Side
            && to != Compare::Side
            && let Some(view) = self.convert.view.take()
        {
            self.ws.view = view;
            self.fit_pending = false;
        }
    }

    /// Where the stitches differ from the original's (worked out once a
    /// plan).
    fn convert_diff(&mut self) -> Option<&Differs> {
        let plan = self.ed.replans;
        if self.convert.diff.as_ref().is_none_or(|d| d.plan != plan) {
            let read = self.convert.read.as_ref()?;
            let (cells, covered) = document::differing_cells(&read.original, &self.ed.design);
            let alike = 100 - (cells.len() * 100).div_ceil(covered.max(1)).min(100) as u32;
            self.convert.diff = Some(Differs { plan, cells: Arc::new(cells), alike });
        }
        self.convert.diff.as_ref()
    }

    /// Side by side is on show.
    pub(crate) fn convert_side(&self) -> bool {
        self.convert.stage == Stage::Review
            && self.convert.compare == Compare::Side
            && self.convert.read.is_some()
    }

    /// Over the canvas, after it's drawn: the parts to look over, where the
    /// stitches differ, and what Make Editable will make.
    pub(crate) fn convert_canvas_marks(&mut self, ui: &mut egui::Ui) {
        let (rect, view) = (self.ws.canvas_rect, self.ws.view);
        let p = pal(ui.ctx());
        let painter = ui.painter_at(rect);
        let screen =
            |b: Bounds| Rect::from_two_pos(view.to_screen(rect, b.min), view.to_screen(rect, b.max));
        match self.convert.stage {
            Stage::Offer if self.convert.peek => {
                let Some(read) = self.convert_ready() else {
                    return;
                };
                let text = || read.text.iter().filter(|t| t.sure);
                let of_text = |i: usize| {
                    text().any(|t| t.parts.iter().any(|&k| read.trace.runs[k].objects.contains(&i)))
                };
                let shapes = read.trace.doc.shapes.iter().enumerate().filter(|(i, _)| !of_text(*i)).map(|(_, s)| s);
                for s in shapes.chain(text().flat_map(|t| &t.doc.shapes)) {
                    let r = screen(shape_bounds(s)).expand(3.0);
                    if r.intersects(rect) {
                        dashed(&painter, r, Stroke::new(1.5, p.accent));
                    }
                }
            }
            Stage::Review => {
                if matches!(self.convert.compare, Compare::Diff | Compare::Agent) {
                    let red = Color32::from_rgba_unmultiplied(255, 59, 48, 120);
                    let cells = self.convert_diff().map(|d| d.cells.clone()).unwrap_or_default();
                    for &(x, y) in cells.iter() {
                        let min = P::new(x as f64 * CELL, y as f64 * CELL);
                        let r = screen(Bounds { min, max: min + P::new(CELL, CELL) });
                        if r.intersects(rect) {
                            painter.rect_filled(r, 0.0, red);
                        }
                    }
                }
                let mut clicked = None;
                for i in 0..self.convert.flags.len() {
                    let Some(b) = self.flag_now(i).and_then(|(_, at)| self.bounds_of(&at)) else {
                        continue;
                    };
                    let r = screen(b).expand(5.0);
                    if !r.expand(16.0).intersects(rect) {
                        continue;
                    }
                    let unsure = self.flag_unsure(i);
                    if self.convert.open == Some(i) {
                        painter.rect_stroke(r, 3.0, Stroke::new(2.0, p.accent), egui::StrokeKind::Outside);
                    } else if unsure && self.convert.compare != Compare::Agent {
                        // (The one box there is round what the agent's on.)
                        dashed(&painter, r, Stroke::new(1.5, UNSURE));
                    }
                    let c = r.right_top();
                    let label = self.flag_name(i);
                    let resp = ui
                        .interact(
                            Rect::from_center_size(c, Vec2::splat(26.0)),
                            ui.scope_id().with(("convert-marker", i)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                    let rad = if resp.hovered() { 12.0 } else { 11.0 };
                    let fill = if unsure { UNSURE } else { SETTLED };
                    painter.circle(c, rad, fill, Stroke::new(2.0, Color32::WHITE));
                    let line = |a: (f32, f32), b: (f32, f32)| {
                        let at = |q: (f32, f32)| c + Vec2::new(q.0, q.1);
                        painter.line_segment([at(a), at(b)], Stroke::new(2.0, Color32::WHITE));
                    };
                    if unsure {
                        line((0.0, -5.0), (0.0, 1.5));
                        painter.circle_filled(c + Vec2::new(0.0, 5.0), 1.4, Color32::WHITE);
                    } else {
                        line((-4.5, 0.0), (-1.2, 3.5));
                        line((-1.2, 3.5), (4.5, -3.5));
                    }
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
                if let Some(i) = clicked {
                    self.convert.open = (self.convert.open != Some(i)).then_some(i);
                }
            }
            _ => {}
        }
    }

    /// The canvas while the original is beside the design: the original on
    /// the left, seen as the design to work on is, on the right.
    pub(crate) fn convert_side_canvas(&mut self, ui: &mut egui::Ui) {
        let all = ui.available_rect_before_wrap();
        let p = pal(ui.ctx());
        let mid = all.center().x.round();
        let left = Rect::from_min_max(all.min, Pos2::new(mid, all.bottom()));
        let right = Rect::from_min_max(Pos2::new(mid + 1.0, all.top()), all.max);
        ui.painter_at(all).rect_filled(left, 0.0, p.desk);
        let mut pane = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(*ui.layout()));
        pane.set_clip_rect(right);
        self.canvas(&mut pane);
        self.convert_canvas_marks(&mut pane);
        ui.advance_cursor_after_rect(all);
        let painter = ui.painter_at(all);
        let Some(read) = &self.convert.read else {
            return;
        };
        let generation = GENERATIONS + read.raw.rev();
        self.draw_pane(&painter, left, &self.ws.view, &read.original, SLOT, generation);
        painter.vline(mid + 0.5, all.y_range(), Stroke::new(1.0, p.separator));
        for (pane, name, n) in [
            (left, tr("Original"), read.original.stitch_count()),
            (right, tr("Editable"), self.ed.design.stitch_count()),
        ] {
            let count = trn!("{n} stitch", "{n} stitches", n = n)
                .replacen(&n.to_string(), &crate::widgets::fmt_int(n), 1);
            let text = painter.layout_no_wrap(
                format!("{name} · {count}"),
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
            let r = Rect::from_min_size(
                pane.left_top() + Vec2::new(12.0, 12.0),
                text.size() + Vec2::new(20.0, 10.0),
            );
            painter.rect_filled(r, 11.0, p.hud);
            painter.galley(r.min + Vec2::new(10.0, 5.0), text, Color32::WHITE);
        }
    }

    /// What floats over the canvas: the strip, the Review bar and a part's
    /// choices.
    pub(crate) fn convert_overlays(&mut self, ctx: &egui::Context) {
        // (An agent's versions or a lesson have the canvas.)
        if self.review.showing.is_some() || self.teach.beside() {
            return;
        }
        let area = self.convert_area.filter(|r| r.is_positive()).unwrap_or(self.ws.canvas_rect);
        let mut act = None;
        match self.convert.stage {
            Stage::Idle => {
                if self.convert.dismissed && self.convert.failed.is_none() && self.stitches_only() {
                    egui::Area::new(egui::Id::unique("convert-pill"))
                        .order(egui::Order::Middle)
                        .fixed_pos(area.left_top() + Vec2::new(12.0, 12.0))
                        .show(ctx, |ui| {
                            let text = egui::RichText::new(tr("Make Editable")).size(12.0);
                            if ui.add(egui::Button::new(text).corner_radius(12)).clicked() {
                                act = Some(Do::Reoffer);
                            }
                        });
                }
            }
            Stage::Offer => act = self.convert_strip(ctx, area),
            Stage::Review => {
                act = self.convert_bar(ctx, area);
                act = self.convert_popover(ctx, area).or(act);
                if self.convert.open.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    act = Some(Do::Close);
                }
            }
        }
        match act {
            None => {}
            Some(Do::Make) => {
                self.convert.want = true;
                ctx.request_repaint();
            }
            Some(Do::NotNow) => {
                self.convert.stage = Stage::Idle;
                self.convert.dismissed = true;
                self.convert.want = false;
                self.convert.peek = false;
            }
            Some(Do::Reoffer) => {
                self.convert.dismissed = false;
                ctx.request_repaint();
            }
            Some(Do::Pick(i, how)) => self.convert_pick(i, how),
            Some(Do::LooksRight(i)) => {
                self.convert.flags[i].ok = true;
                self.convert.open = None;
            }
            Some(Do::Close) => self.convert.open = None,
            Some(Do::Compare(c)) => self.convert_compare(c),
            Some(Do::Ask) => self.convert_ask(ctx),
            Some(Do::Stop) => {
                self.agent.stop();
                self.convert_answered(true);
            }
            Some(Do::Done) => {
                self.convert_compare(Compare::Editable);
                self.convert = ConvertReview::default();
                let n = self.ed.doc.shapes.len();
                self.ws.status = trn!(
                    "Your design is editable: {n} object. Save it to keep it that way.",
                    "Your design is editable: {n} objects. Save it to keep it that way.",
                    n = n
                );
            }
        }
    }

    fn convert_strip(&mut self, ctx: &egui::Context, area: Rect) -> Option<Do> {
        let failed = self.convert.failed.is_some();
        let working = self.convert.job.is_some();
        let waiting = self.convert.want && !failed;
        let width = (area.width() - 32.0).clamp(280.0, 640.0);
        let mut act = None;
        let mut peek = false;
        egui::Area::new(egui::Id::unique("convert-strip"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(Pos2::new(area.center().x, area.top() + 12.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(width - 28.0);
                        let p = pal_ui(ui);
                        let (title, body) = if failed {
                            (
                                tr("No clear shapes in this file"),
                                tr("Its stitches are as they were, and still sew."),
                            )
                        } else {
                            (
                                tr("This file has stitches only"),
                                tr("Make it editable to change its shapes, sizes and stitch types."),
                            )
                        };
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = space::S;
                            if failed {
                                if dialog::secondary(ui, tr("OK")).clicked() {
                                    act = Some(Do::NotNow);
                                }
                            } else {
                                let make = dialog::primary(ui, tr("Make Editable"), !waiting);
                                if make.clicked() {
                                    act = Some(Do::Make);
                                }
                                peek = make.hovered();
                                if dialog::secondary(ui, tr("Not Now")).clicked() {
                                    act = Some(Do::NotNow);
                                }
                                if waiting && working {
                                    ui.spinner();
                                }
                            }
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let title = egui::RichText::new(title).font(crate::theme::semibold(13.0));
                                ui.add(egui::Label::new(title.color(p.text)).wrap());
                                let body = egui::RichText::new(body).size(12.0).color(p.secondary);
                                ui.add(egui::Label::new(body).wrap());
                            });
                        });
                    });
            });
        self.convert.peek = peek;
        act
    }

    fn convert_bar(&mut self, ctx: &egui::Context, area: Rect) -> Option<Do> {
        let unsure = self.flags_unsure();
        let compare = self.convert.compare;
        let ask = self.can_ask_agent(ctx).then(|| {
            let agent = self.agent.kind.name();
            (tr!("Ask {agent}", agent = agent), tr!("Ask {agent} to fix these in the design", agent = agent))
        });
        let working = self.convert.asked;
        // (Busy with something else, it can't be asked.)
        let free = working || !self.agent.running();
        let alike = if working { self.convert_diff().map(|d| d.alike) } else { None };
        let mut act = None;
        egui::Area::new(egui::Id::unique("convert-bar"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(Pos2::new(area.center().x, area.bottom() - 16.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        let p = pal_ui(ui);
                        ui.horizontal(|ui| {
                            // (As tall as its buttons from the start, so the
                            // text before them is centered on them.)
                            ui.set_min_height(BAR_H);
                            ui.spacing_mut().item_spacing.x = space::M;
                            if working {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                crate::agent::spinner(ui.painter(), r.center(), 6.0, p.accent, ui.input(|i| i.time));
                            }
                            let head = if let Some(n) = alike {
                                tr!("{n}% match", n = n)
                            } else if unsure > 0 {
                                trn!("{n} part to check", "{n} parts to check", n = unsure)
                            } else {
                                tr("Nothing left to check").to_string()
                            };
                            ui.label(egui::RichText::new(head).font(crate::theme::semibold(13.0)).color(p.text));
                            egui::Frame::new()
                                .fill(p.control)
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(2))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (c, icon, label) in [
                                        (Compare::Editable, Icon::Editable, tr("Editable")),
                                        (Compare::Side, Icon::Compare, tr("Side by Side")),
                                        (Compare::Diff, Icon::Differences, tr("Differences")),
                                    ] {
                                        if segment(ui, icon, label, label, compare == c).clicked() {
                                            act = Some(Do::Compare(c));
                                        }
                                    }
                                    if let Some((ask, tip)) = &ask {
                                        let on = compare == Compare::Agent;
                                        let agent = ui.add_enabled_ui(free, |ui| segment(ui, Icon::Sparkle, ask, tip, on));
                                        if agent.inner.clicked() {
                                            act = Some(if working { Do::Compare(Compare::Agent) } else { Do::Ask });
                                        }
                                    }
                                });
                            // (Its parts are let go of with Done: not under
                            // the agent.)
                            if working {
                                if dialog::secondary(ui, tr("Stop")).clicked() {
                                    act = Some(Do::Stop);
                                }
                            } else if dialog::primary(ui, tr("Done"), true).clicked() {
                                act = Some(Do::Done);
                            }
                        });
                    });
            });
        act
    }

    /// What part `i` is called: what it says, or its object, as Layers has
    /// it.
    fn flag_name(&self, i: usize) -> String {
        if let Some((text, _)) = self.flag_text(i) {
            return text.spec.text.clone();
        }
        self.flag_now(i)
            .and_then(|(_, at)| self.ed.names.get(*at.first()?).cloned())
            .unwrap_or_default()
    }

    fn convert_popover(&mut self, ctx: &egui::Context, area: Rect) -> Option<Do> {
        let i = self.convert.open?;
        let (now, at) = self.flag_now(i)?;
        let b = self.bounds_of(&at)?;
        let (rect, view) = (self.ws.canvas_rect, self.ws.view);
        let r = Rect::from_two_pos(view.to_screen(rect, b.min), view.to_screen(rect, b.max)).expand(5.0);
        let name = self.flag_name(i);
        let why = match self.convert.flags[i].of {
            Of::Run(_, Doubt::Kept) => tr("No clear shape here, so its stitches are as they were sewn."),
            Of::Run(_, Doubt::Satin) => tr("Too wide or too winding to be all satin."),
            Of::Run(_, Doubt::Differs) => tr("This sews differently from the original."),
            Of::Text(t) if self.convert.read.as_ref()?.text[t].sure => {
                tr("Letters, read as text. Check the words and the font.")
            }
            Of::Text(_) => tr("These look like letters, but no font here matches them exactly."),
        };
        let readings = self.readings_of(i);
        // (Clear of the Review bar along the foot.)
        let mut room = area.intersect(ctx.content_rect());
        room.max.y -= 76.0;
        let mut act = None;
        egui::Area::new(egui::Id::unique("convert-popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(r.right_top() + Vec2::new(18.0, -12.0))
            .constrain_to(room)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(280.0);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let p = pal_ui(ui);
                        let name = egui::RichText::new(name).font(crate::theme::semibold(14.0));
                        ui.add(egui::Label::new(name.color(p.text)).truncate());
                        ui.add(egui::Label::new(egui::RichText::new(why).size(12.0).color(p.secondary)).wrap());
                        for (how, label, detail) in readings {
                            if reading_row(ui, label, &detail, how == now, how == How::Guess).clicked() {
                                act = Some(Do::Pick(i, how));
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if dialog::secondary(ui, tr("Looks Right")).clicked() {
                                act = Some(Do::LooksRight(i));
                            }
                        });
                    });
            });
        act
    }
}

fn dashed(painter: &egui::Painter, r: Rect, stroke: Stroke) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 6.0, 4.0));
}

/// One of the Review bar's views: its icon, with `tip` on hover.
fn segment(ui: &mut egui::Ui, icon: Icon, label: &str, tip: &str, on: bool) -> egui::Response {
    let p = pal_ui(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(34.0, 26.0), Sense::click());
    if on {
        ui.painter().rect_filled(r, 5.0, p.toolbar);
        ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0, p.separator), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 5.0, p.hover);
    }
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(16.0)), icon, p.text);
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label));
    resp.on_hover_text(tip)
}

/// One reading of a part: a radio dot, what it is, a line on what that
/// means, and whether it's how ZigZag read it.
fn reading_row(ui: &mut egui::Ui, label: &str, detail: &str, on: bool, guess: bool) -> egui::Response {
    let p = pal_ui(ui);
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::click());
    let painter = ui.painter();
    let (fill, edge) = if on {
        (p.accent.gamma_multiply(0.12), p.accent)
    } else if resp.hovered() {
        (p.hover, p.control_border)
    } else {
        (Color32::TRANSPARENT, p.control_border)
    };
    painter.rect_filled(r, 7.0, fill);
    painter.rect_stroke(r, 7.0, Stroke::new(if on { 1.5 } else { 1.0 }, edge), egui::StrokeKind::Inside);
    let dot = Pos2::new(r.left() + 16.0, r.center().y);
    if on {
        painter.circle(dot, 6.0, p.accent, Stroke::NONE);
        painter.circle_filled(dot, 2.5, Color32::WHITE);
    } else {
        painter.circle_stroke(dot, 6.0, Stroke::new(1.3, p.tertiary));
    }
    let x = r.left() + 32.0;
    let g = painter.layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), p.text);
    painter.galley(Pos2::new(x, r.top() + 6.0), g, p.text);
    let mut line = egui::text::LayoutJob::single_section(
        detail.to_string(),
        egui::TextFormat::simple(egui::FontId::proportional(11.5), p.secondary),
    );
    line.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - 10.0 - x);
    painter.galley(Pos2::new(x, r.top() + 23.0), painter.layout_job(line), p.secondary);
    if guess {
        let g = painter.layout_no_wrap(tr("ZigZag’s guess").to_string(), egui::FontId::proportional(11.0), p.secondary);
        painter.galley(Pos2::new(r.right() - 10.0 - g.size().x, r.top() + 7.0), g, p.secondary);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

mod agent;
#[cfg_attr(test, allow(dead_code))]
mod reader;
#[cfg(test)]
mod tests;

//! Fix Issues: the issues that have a fix with no judgement in it, fixed
//! as their own messages say ([`crate::checks::fix_for`]), with no agent.
//! What the Issues list's Fix button and Stitch › Fix Issues do, and an
//! agent's `fix_issues`, its first pass before it looks at the rest.
//!
//! Each fix is one of the agents' own tool calls (`set_object`,
//! `set_document`, `transform_objects`), all of a round in one atomic
//! batch: lettering, outlines and undo behave as they do for an agent. A
//! round that leaves more errors, or as many and more warnings, is taken
//! back. Up to three rounds (a turned design is centered in the next), and
//! the whole is one undo step.

use super::agent::{Core, tool_batch};
use crate::checks::{Fix, Issue, Level, fix_for};
use crate::editor::Editor;
use crate::editor::workspace::Workspace;
use crate::geom::P;
use crate::params::Kind;
use serde_json::{Value, json};
use std::collections::HashSet;

/// What Fix Issues did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixReport {
    /// Each fix made, in a sentence.
    pub made: Vec<String>,
    /// Errors and warnings left, and notes.
    pub left: (usize, usize),
}

/// The gap Connect is set to sew across, as a fix for pieces too short to
/// trim, mm: short hops only (longer ones show).
const CONNECT_MM: f64 = 2.0;

/// A step `fix_with` makes into stitch edits: the object's pieces too
/// short to trim, taken out.
const PIECES: &str = "remove short pieces";

/// A step that isn't a tool call: the object's outline grown (see
/// `Document::grow`), which `fix_with` makes itself.
const GROW: &str = "grow outline";

/// A step that isn't a tool call: a fill's holes too narrow to stay open,
/// filled in (see `Document::fill_small_holes`), which `fix_with` makes.
const FILL_HOLES: &str = "fill small holes";

/// How bad the issues are: errors, then warnings.
fn score(ed: &Editor) -> (usize, usize) {
    let n = |l: Level| ed.issues.iter().filter(|i| i.level == l).count();
    (n(Level::Error), n(Level::Warning))
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Run => "Run",
        Kind::Satin => "Satin",
        Kind::Fill => "Fill",
        _ => k.name(),
    }
}

impl Workspace {
    /// Whether any issue now has a fix Fix Issues would make.
    pub fn has_fixes(&self, ed: &Editor) -> bool {
        !self.fix_steps(ed, &HashSet::new(), None, None).0.is_empty()
    }

    /// The fixes `issue` can be given now, each with what it would do in a
    /// sentence: the one Fix Issues would make first, then the choices
    /// ([`crate::checks::fixes_for`]). Those that would do nothing here
    /// (made already, a locked object, no bigger hoop) are left out.
    pub fn fix_options(&self, ed: &Editor, issue: &Issue) -> Vec<(Fix, String)> {
        crate::checks::fixes_for(issue, &ed.doc.shapes, &ed.limits)
            .into_iter()
            .filter_map(|f| {
                let step = self.fix_steps(ed, &HashSet::new(), Some(issue), Some(f)).0.into_iter().next()?;
                Some((f, step.0))
            })
            .collect()
    }

    /// Fix `issue` this way (one of its [`Workspace::fix_options`]): one
    /// undo step, taken back if it leaves things worse.
    pub fn fix_issue_with(&mut self, ed: &mut Editor, issue: &Issue, fix: Fix) -> FixReport {
        self.fix_with(ed, Some(issue), Some(fix), false)
    }

    /// As [`Self::fix_issue_with`], triggered directly by the user in the UI
    /// so settings aren't attributed to an agent.
    pub fn fix_issue_by_person(&mut self, ed: &mut Editor, issue: &Issue, fix: Fix) -> FixReport {
        self.fix_with(ed, Some(issue), Some(fix), true)
    }

    /// What fixing `issue` alone would do, in a sentence; `None` when it
    /// has no fix that needs no judgement (or it's made already).
    pub fn fix_of(&self, ed: &Editor, issue: &Issue) -> Option<String> {
        self.fix_steps(ed, &HashSet::new(), Some(issue), None).0.into_iter().next().map(|s| s.0)
    }

    /// The steps that fix what can be fixed now (not those in `tried`),
    /// each with what it does, and the fixes they are.
    fn fix_steps(
        &self,
        ed: &Editor,
        tried: &HashSet<(Option<usize>, Fix)>,
        only: Option<&Issue>,
        choice: Option<Fix>,
    ) -> (Vec<(String, Value)>, Vec<(Option<usize>, Fix)>) {
        let mut steps = Vec::new();
        let mut keys: Vec<(Option<usize>, Fix)> = Vec::new();
        let name = |i: usize| ed.names.get(i).cloned().unwrap_or_else(|| format!("object {i}"));
        let doc = &ed.doc;
        let all: Vec<usize> = (0..doc.shapes.len()).collect();
        let wanted = |i: &&Issue| only.is_none_or(|o| o.shape == i.shape && o.message == i.message);
        for issue in ed.issues.iter().filter(wanted) {
            // (The fix chosen for it, or else the one that needs no choosing.)
            let Some(fix) = choice.or_else(|| fix_for(issue)) else {
                continue;
            };
            let shape = issue.shape.and_then(|i| doc.shapes.get(i).map(|s| (i, s)));
            if issue.shape.is_some() && shape.is_none() {
                continue;
            }
            // (The document's settings and the design's place are fixed
            // once, however many objects said so.)
            let whole = matches!(
                fix,
                Fix::MinStitch
                    | Fix::RemoveOverlaps
                    | Fix::Center
                    | Fix::Turn
                    | Fix::BiggerHoop
                    | Fix::Connect
                    | Fix::ShrinkToFit
            );
            let key = (if whole { None } else { shape.map(|(_, s)| s.uid) }, fix);
            if tried.contains(&key) || keys.contains(&key) {
                continue;
            }
            let step = match (fix, shape) {
                // Its pieces too short to trim, out of its stitches (found
                // and taken out by `fix_with`: an edit of the stitches, so
                // an object edited by hand already can have it too).
                (Fix::RemovePieces, Some((i, s))) => (!s.params.locked() && doc.stitches_editable(i).is_ok()).then(|| {
                    (
                        format!("{}: its pieces too short to trim taken out of its stitches", name(i)),
                        json!({ "tool": PIECES, "arguments": { "object": i } }),
                    )
                }),
                // (An object whose needle points were moved by hand would
                // lose them: those are the person's to change.)
                (_, Some((_, s))) if s.stitches.is_some() || s.params.locked() => None,
                // (A live trace's paths are its trace's: they change when
                // it's traced again, or once it's converted.)
                (_, Some((i, s))) if !whole && s.photo.is_none() && doc.trace_id(i).is_some() => None,
                (Fix::Kind(k), Some((i, s))) => {
                    let lettering = doc.lettering(i).is_some()
                        || crate::document::has_type_tokens(&s.id);
                    // Lettering is set in Satin when it's too small for a
                    // fill; never turned into Run, letters' outlines. A
                    // satin only made a line (a stroke) by its width: a
                    // filled shape's would be sewn round as Run.
                    // (Any other shape only where satin would sew well: a
                    // traced highlight's thin specks, told they look like
                    // small lettering, would be ragged satin.)
                    let ok = match k {
                        Kind::Satin => lettering || crate::checks::sews_as_satin(s, &ed.plan_options()),
                        Kind::Run => {
                            !lettering
                                && (matches!(s.geometry, crate::svg::Geometry::Stroke { .. })
                                    || s.params.kind.unwrap_or(Kind::Fill) == Kind::Fill)
                        }
                        // (Asked for: a satin too wide, filled instead.)
                        Kind::Fill => matches!(s.geometry, crate::svg::Geometry::Fill { .. }),
                        _ => false,
                    };
                    let was = kind_word(s.params.kind.unwrap_or(Kind::Fill));
                    ok.then(|| {
                        (
                            format!("{}: {} instead of {was}", name(i), kind_word(k)),
                            json!({ "tool": "set_object", "arguments": { "object": i, "kind": k.name() } }),
                        )
                    })
                }
                (Fix::Scale(pct), Some((i, _))) => Some((
                    format!("{}: made {}% bigger", name(i), pct.saturating_sub(100)),
                    json!({ "tool": "transform_objects", "arguments": { "objects": [i], "scale": pct as f64 / 100.0 } }),
                )),
                // Wider: a line by its width; a shape by its outline, grown
                // (not a tool of the agents': made by `fix_with` itself).
                // Text is made bolder with its font.
                (Fix::Widen(by), Some((i, s)))
                    if doc.lettering(i).is_none() && !crate::document::has_type_tokens(&s.id) =>
                {
                    let add = by as f64 / 100.0;
                    let said = format!("{}: its satin made {add:.2} mm wider", name(i));
                    match &s.geometry {
                        crate::svg::Geometry::Stroke { width, .. } => {
                            let now = s.params.width.unwrap_or(*width / 10.0);
                            Some((
                                said,
                                json!({ "tool": "set_object", "arguments": { "object": i, "width_mm": ((now + add) * 100.0).round() / 100.0 } }),
                            ))
                        }
                        crate::svg::Geometry::Fill { .. } => Some((
                            said,
                            json!({ "tool": GROW, "arguments": { "object": i, "by_mm": add / 2.0 } }),
                        )),
                    }
                }
                (Fix::FillHoles, Some((i, s)))
                    if matches!(s.geometry, crate::svg::Geometry::Fill { .. }) && doc.lettering(i).is_none() =>
                {
                    let mm = ed.limits.narrowest_gap;
                    Some((
                        format!("{}: its holes under {} mm filled in, which thread would close up", name(i), crate::params::fmt_num(mm)),
                        json!({ "tool": FILL_HOLES, "arguments": { "object": i, "across_mm": mm } }),
                    ))
                }
                (Fix::Remove, Some((i, _))) => Some((
                    format!("{}: removed from the design", name(i)),
                    json!({ "tool": "delete_object", "arguments": { "object": i } }),
                )),
                (Fix::Connect, _) if doc.settings.connect_mm < CONNECT_MM => Some((
                    format!("Gaps under {CONNECT_MM} mm sewn across instead of cut, which joins short pieces to their neighbors"),
                    json!({ "tool": "set_document", "arguments": { "connect_mm": CONNECT_MM } }),
                )),
                (Fix::ShrinkToFit, None) if !all.is_empty() => {
                    let b = ed.design.bounds();
                    let hoop = doc.settings.hoop();
                    let k = hoop.fit_scale(b.width() / 10.0, b.height() / 10.0, ed.limits.hoop_room) * 0.99;
                    (!b.is_empty() && k.is_finite() && k > 0.05 && k < 1.0).then(|| {
                        (
                            format!("The design made {:.0}% smaller, to fit the hoop with room at its edge", (1.0 - k) * 100.0),
                            json!({ "tool": "transform_objects", "arguments": { "objects": all, "scale": k } }),
                        )
                    })
                }
                // (At the usual 7 mm, or the person's own widest satin
                // where that's less: split any longer, its stitches would
                // still be over it.)
                (Fix::AutoSplit, Some((i, _))) => {
                    let at = ed.limits.widest_satin.clamp(3.0, 7.0);
                    Some((
                        format!("{}: long satin stitches split at {} mm", name(i), crate::params::fmt_num(at)),
                        json!({ "tool": "set_object", "arguments": { "object": i, "split_mm": at } }),
                    ))
                }
                (Fix::ShortStitches, Some((i, s)))
                    if s.params.kind == Some(Kind::Satin) && !s.params.short_stitches_on() =>
                {
                    Some((
                        format!("{}: short stitches on its tight curves, to spread the needle holes", name(i)),
                        json!({ "tool": "set_object", "arguments": { "object": i, "short_stitches": true } }),
                    ))
                }
                (Fix::TrimBefore, Some((i, _))) => Some((
                    format!("{}: the thread cut before it instead of carried there", name(i)),
                    json!({ "tool": "set_object", "arguments": { "object": i, "trim_before": true } }),
                )),
                (Fix::MinStitch, _)
                    if doc.settings.min_stitch_mm < crate::document::DEFAULT_MIN_STITCH_MM =>
                {
                    Some((
                        format!(
                            "Shortest stitch back to {} mm, which joins tiny stitches into longer ones",
                            crate::document::DEFAULT_MIN_STITCH_MM
                        ),
                        json!({ "tool": "set_document", "arguments": { "min_stitch_mm": crate::document::DEFAULT_MIN_STITCH_MM } }),
                    ))
                }
                (Fix::RemoveOverlaps, _) if !doc.settings.remove_overlaps => Some((
                    "What later objects cover left out, so it isn't sewn twice".to_string(),
                    json!({ "tool": "set_document", "arguments": { "remove_overlaps": true } }),
                )),
                (Fix::Center, None) if !all.is_empty() => {
                    let b = ed.design.bounds();
                    (!b.is_empty()).then(|| {
                        let c = P::new((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0);
                        (
                            "The design centered in the hoop".to_string(),
                            json!({ "tool": "transform_objects", "arguments": { "objects": all, "move_by_mm": [-c.x / 10.0, -c.y / 10.0] } }),
                        )
                    })
                }
                (Fix::Turn, None) if !all.is_empty() => Some((
                    "The design turned a quarter turn to fit the hoop".to_string(),
                    json!({ "tool": "transform_objects", "arguments": { "objects": all, "rotate_deg": 90.0 } }),
                )),
                (Fix::BiggerHoop, None) => self.bigger_hoop(ed).map(|(w, h)| {
                    (
                        format!("The hoop changed to the machine's {w:.0} × {h:.0} mm, which the design fits"),
                        json!({ "tool": "set_document", "arguments": { "hoop": crate::document::format_hoop((w, h)) } }),
                    )
                }),
                _ => None,
            };
            if let Some(step) = step {
                steps.push(step);
                keys.push(key);
            }
        }
        (steps, keys)
    }

    /// The smallest hoop of the document's machine bigger than the one it's
    /// in that the design fits, with room to spare at the edge as Issues
    /// asks: as it is, or turned (turned in the next round).
    fn bigger_hoop(&self, ed: &Editor) -> Option<(f64, f64)> {
        let id = ed.doc.settings.machine.as_deref()?;
        let p = self.machines.find(id)?;
        let b = ed.design.bounds();
        if b.is_empty() {
            return None;
        }
        let room = ed.limits.hoop_room;
        let (bw, bh) = (b.width() / 10.0, b.height() / 10.0);
        let (cw, ch) = ed.doc.settings.hoop;
        let mut hoops: Vec<(f64, f64)> = p
            .hoops
            .iter()
            .copied()
            .filter(|&(w, h)| {
                w * h > cw * ch
                    && crate::hoop::Hoop::new(w, h, p.hoop_shape((w, h)))
                        .fits_size(bw + 2.0 * room, bh + 2.0 * room, true)
            })
            .collect();
        hoops.sort_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
        hoops.first().copied()
    }

    /// Fix what can be fixed with no judgement, as one undo step: see the
    /// module's note. Nothing to fix: nothing changes, and no undo step.
    pub fn fix_issues(&mut self, ed: &mut Editor) -> FixReport {
        self.fix_with(ed, None, None, false)
    }

    /// Fix `issue` alone, as Fix Issues would: one undo step, taken back if
    /// it leaves things worse.
    pub fn fix_issue(&mut self, ed: &mut Editor, issue: &Issue) -> FixReport {
        self.fix_with(ed, Some(issue), None, false)
    }

    fn fix_with(&mut self, ed: &mut Editor, only: Option<&Issue>, choice: Option<Fix>, by_person: bool) -> FixReport {
        self.plan_now(ed);
        if !ed.plan_is_current() {
            return FixReport { made: Vec::new(), left: score(ed) };
        }
        // (Which issue this is, to see afterwards whether it's gone.)
        // (By its object and what it says, less the numbers: an edit can
        // rename the element.)
        let said = |i: &Issue, ed: &Editor| {
            let key = crate::checks::issue_key(i, &ed.doc.shapes);
            let what = key.split_once(':').map_or(String::new(), |k| k.1.to_string());
            (i.shape.and_then(|n| ed.doc.shapes.get(n)).map(|s| s.uid), what)
        };
        let which = only.map(|i| said(i, ed));
        let was_batching = ed.batching;
        let was_person = ed.person_choosing;
        ed.batching = true;
        if by_person {
            ed.person_choosing = true;
        }
        let undo0 = ed.undo.len();
        let mut tried: HashSet<(Option<usize>, Fix)> = HashSet::new();
        let mut made = Vec::new();
        let mut worse = false;
        let mut no_help = false;
        for _ in 0..3 {
            let (steps, keys) = self.fix_steps(ed, &tried, only, choice);
            tried.extend(keys);
            if steps.is_empty() {
                break;
            }
            let before = score(ed);
            let doc0 = ed.doc.clone();
            let undo_len = ed.undo.len();
            let sel0 = ed.selected;
            let multi0 = ed.multi.clone();
            let modified0 = ed.modified;
            let redo0 = ed.redo.clone();
            let redo_cleared0 = ed.redo_cleared;
            let images0 = ed.images.clone();
            let deleted_names0 = ed.deleted_names.clone();
            let agent_set0 = ed.agent_set.clone();
            let (mut said, steps): (Vec<String>, Vec<Value>) = steps.into_iter().unzip();
            // (A shape's outline grown: by the document itself, as one
            // undo step, in place of a batch of tool calls.)
            let grown = match steps.as_slice() {
                [one] if one["tool"] == GROW => {
                    let a = &one["arguments"];
                    let (i, d) = (a["object"].as_u64().unwrap_or(0) as usize, a["by_mm"].as_f64().unwrap_or(0.0) * 10.0);
                    Some(self.structural(ed, |doc| doc.grow(i, d)).is_err())
                }
                [one] if one["tool"] == FILL_HOLES => {
                    let a = &one["arguments"];
                    let i = a["object"].as_u64().unwrap_or(0) as usize;
                    let across = a["across_mm"].as_f64().unwrap_or(0.0) * 10.0;
                    Some(self.structural(ed, |doc| doc.fill_small_holes(i, across).map(drop)).is_err())
                }
                _ => None,
            };
            // (Pieces too short: their needle points found in this plan,
            // and deleted as stitch edits.)
            let steps = match (steps.as_slice(), only) {
                ([one], Some(issue)) if one["tool"] == PIECES => {
                    let i = one["arguments"]["object"].as_u64().unwrap_or(0) as usize;
                    let opt = ed.plan_options();
                    let places = crate::checks::places(&ed.doc.shapes, &ed.design, &opt, ed.doc.settings.cloth, issue);
                    // (Numbered as `edit_stitches` numbers them: an
                    // object edited by hand by the stitches it keeps,
                    // which the plan may have merged or left some of.)
                    let runs: Vec<Vec<crate::geom::P>> = match ed.doc.shapes.get(i).and_then(|s| s.stitches.as_ref().map(|e| e.placed(s.origin))) {
                        Some(kept) => kept,
                        None => ed.design.shape_stitches_marked(i).into_iter().map(|r| r.0).collect(),
                    };
                    let mut at: Vec<(usize, usize)> = Vec::new();
                    for q in places.iter().flat_map(|p| &p.points) {
                        let near = runs
                            .iter()
                            .enumerate()
                            .flat_map(|(r, run)| run.iter().enumerate().map(move |(k, w)| (w.dist(*q), r, k)))
                            .min_by(|a, b| a.0.total_cmp(&b.0));
                        if let Some((d, r, k)) = near
                            && d < 0.5
                        {
                            at.push((r, k));
                        }
                    }
                    // (From the last back, so the numbers hold.)
                    at.sort();
                    at.dedup();
                    at.reverse();
                    // (Nothing but such pieces: there'd be no stitches left
                    // to keep, so it isn't sewn. Its shape stays.)
                    let all: usize = runs.iter().map(Vec::len).sum();
                    if !at.is_empty() && all < at.len() + 2 {
                        let name = ed.names.get(i).cloned().unwrap_or_else(|| format!("object {i}"));
                        said = vec![format!("{name}: not sewn, as all its pieces are too short to trim")];
                        vec![json!({ "tool": "set_object", "arguments": { "object": i, "kind": Kind::Skip.name() } })]
                    } else {
                    let edits: Vec<Value> = at.iter().map(|(r, k)| json!({ "op": "delete", "run": r + 1, "point": k + 1 })).collect();
                    // (No more in a call than `edit_stitches` takes; still
                    // from the last back, call after call.)
                    edits
                        .chunks(2_000)
                        .map(|e| json!({ "tool": "edit_stitches", "arguments": { "object": i, "edits": e } }))
                        .collect()
                    }
                }
                _ => steps,
            };
            let failed = match grown {
                Some(failed) => failed,
                None => tool_batch(&mut Core { ws: self, ed }, &json!({ "steps": steps })).is_error,
            };
            self.plan_now(ed);
            let after = score(ed);
            // (One issue's fix that leaves it just as it was said: no help.)
            let same = only.is_some_and(|o| {
                let uid = o.shape.and_then(|n| doc0.shapes.get(n)).map(|s| s.uid);
                ed.issues.iter().any(|i| i.message == o.message && i.shape.and_then(|n| ed.doc.shapes.get(n)).map(|s| s.uid) == uid)
            });
            no_help = same;
            if failed || !ed.plan_is_current() || same || after.0 > before.0 || (after.0 == before.0 && after.1 > before.1) {
                // Worse, or it didn't go through: as it was.
                ed.doc = doc0;
                ed.undo.truncate(undo_len);
                ed.stable = ed.doc.clone();
                ed.selected = sel0;
                ed.multi = multi0;
                ed.modified = modified0;
                ed.redo = redo0;
                ed.redo_cleared = redo_cleared0;
                ed.images = images0;
                ed.deleted_names = deleted_names0;
                ed.agent_set = agent_set0;
                ed.clear_memos();
                ed.dirty = true;
                self.replan(ed);
                worse = true;
                break;
            }
            made.extend(said);
            // (One issue: its fix, once.)
            if only.is_some() {
                break;
            }
        }
        // One undo step for the lot.
        if ed.undo.len() > undo0 + 1 {
            ed.undo.truncate(undo0 + 1);
        }
        ed.batching = was_batching;
        ed.person_choosing = was_person;
        ed.trim_history();
        let left = score(ed);
        self.status = if only.is_some() {
            let still = which.as_ref().is_some_and(|k| ed.issues.iter().any(|i| &said(i, ed) == k));
            match made.first() {
                Some(m) if still => crate::tr!("{what}. It's still an issue: try another fix.", what = m),
                Some(m) => crate::tr!("Fixed: {what}.", what = m),
                None if no_help => crate::i18n::tr("That changes nothing here, so it was taken back. Try another fix.").into(),
                None if worse => crate::i18n::tr("That fix made the design worse, so it was taken back.").into(),
                None => crate::i18n::tr("Nothing to fix there by itself.").into(),
            }
        } else if made.is_empty() {
            crate::i18n::tr("Nothing Fix Issues can fix by itself.").into()
        } else if left == (0, 0) {
            crate::trn!("Fixed {n} issue.", "Fixed {n} issues.", n = made.len())
        } else {
            crate::trn!(
                "Fixed {n} issue; {left} left that need a closer look.",
                "Fixed {n} issues; {left} left that need a closer look.",
                n = made.len(),
                left = left.0 + left.1
            )
        };
        FixReport { made, left }
    }

    /// The agents' `fix_issues`: [`Workspace::fix_issues`], and what's left.
    pub fn tool_fix_issues(&mut self, ed: &mut Editor) -> Result<super::agent::ToolResult, String> {
        let r = self.fix_issues(ed);
        let left: Vec<Value> = ed
            .issues
            .iter()
            .map(|x| super::agent::issue_json(x, &ed.names))
            .collect();
        Ok(super::agent::ToolResult::json(&json!({
            "fixed": r.made,
            "left": left,
            "note": if r.made.is_empty() {
                "Nothing here has a fix that needs no judgement: what's left is yours to look at."
            } else {
                "One undo step takes all of these back. What's left needs judgement: look at each."
            },
        })))
    }
}

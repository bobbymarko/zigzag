//! A connected agent's pass over a stitch file made editable: it sees how
//! each part sews beside the file's own stitches, and reads one another way.
//! The rest of what it changes, it changes as in any design.

use super::*;
use crate::mcp::{Content, ToolResult};
use serde_json::{Value, json};
use zigzag::document::SewnAs;
use zigzag::editor::objects::kind_name;
use zigzag::editor::tools::agent::mm;
use zigzag::formats::preview::{PreviewOptions, render_png};

const NOT_ONE: &str = "the design in front isn't a stitch file being made editable: open one (.pes, .dst, …) and call make_editable. (Once the person presses Done, its original stitches are let go of.)";

fn line(l: &[P; 2]) -> Value {
    json!(l.map(|p| [mm(p.x / 10.0), mm(p.y / 10.0)]))
}

fn percent(x: f64) -> f64 {
    (x * 1000.0).round() / 10.0
}

/// How something is sewn; `lines`, with each satin column's stitches to lay
/// a satin along.
fn sewn_json(s: &SewnAs, lines: bool) -> Value {
    let mut out = json!({
        "sewn_as": kind_name(s.kind).to_lowercase(),
        "stitches": s.stitches,
        "stitch_length_mm": mm(s.length),
        "angle": s.angle.map(|a| (a.rem_euclid(180.0) * 10.0).round() / 10.0),
    });
    if s.kind == Kind::Satin {
        out["columns"] = if lines {
            s.columns
                .iter()
                .map(|c| {
                    json!({
                        "spacing_mm": mm(c.spacing),
                        "directions_mm": c.directions.iter().map(line).collect::<Vec<_>>(),
                        "starts_mm": line(&c.ends[0]),
                        "ends_mm": line(&c.ends[1]),
                    })
                })
                .collect()
        } else {
            json!(s.columns.len())
        };
    }
    out
}

impl Studio {
    /// `make_editable`: what the button on the strip does.
    pub(crate) fn tool_make_editable(&mut self) -> Result<ToolResult, String> {
        if self.convert.stage == Stage::Review && self.convert.read.is_some() {
            return Err("this design has been made editable already: compare_original says how it came out".into());
        }
        if !self.stitches_only() {
            return Err("the design in front isn't a stitch file as it opened (.pes, .dst, …), all stitches and no shapes".into());
        }
        if self.convert_ready().is_none() {
            // (Being read already, it's waited for.)
            let read = match self.convert.job.take() {
                Some(job) => job.recv().unwrap_or_else(|_| Err("internal error".into())),
                None => read_file(self.ed.doc.clone(), self.convert.readers()),
            }
            .and_then(|r| {
                if unchanged(&r.raw, &self.ed.doc) {
                    Ok(r)
                } else {
                    read_file(self.ed.doc.clone(), self.convert.readers())
                }
            });
            match read {
                Ok(r) => self.convert.read = Some(r),
                Err(why) => {
                    self.convert.failed = Some(why.clone());
                    return Err(why);
                }
            }
        }
        self.convert.failed = None;
        self.convert_now();
        if let Some(why) = self.convert.failed.clone() {
            return Err(why);
        }
        self.replan_soon();
        self.tool_compare_original(&json!({}))
    }

    /// What there is to look over that part `k` is, or is a letter of.
    fn part_flag(&self, k: usize) -> Option<usize> {
        self.convert.flags.iter().position(|f| match f.of {
            Of::Run(run, _) => run == k,
            Of::Text(t) => self.convert.read.as_ref().is_some_and(|r| r.text[t].parts.contains(&k)),
        })
    }

    /// The line of text part `k` is a letter of, if it's text now: its
    /// parts, the first standing for them all.
    fn part_text(&self, k: usize) -> Option<&[usize]> {
        let (text, now) = self.flag_text(self.part_flag(k)?)?;
        now.then_some(&text.parts[..])
    }

    /// Part `k`'s objects now, if they're the ones it was read as.
    fn part_objects(&self, k: usize) -> Vec<usize> {
        match self.part_flag(k) {
            Some(i) if self.part_text(k).is_some() || matches!(self.convert.flags[i].of, Of::Run(..)) => {
                self.flag_now(i).map(|(_, at)| at).unwrap_or_default()
            }
            _ => self.convert.made.get(k).map(|uids| self.indices_of(uids)).unwrap_or_default(),
        }
    }

    /// The part `args` names, by its number or one of its objects.
    fn part_named(&mut self, args: &Value) -> Result<Option<usize>, String> {
        let parts = self.convert.made.len();
        match (args.get("part").filter(|v| !v.is_null()), args.get("object").filter(|v| !v.is_null())) {
            (Some(_), Some(_)) => Err("give `part` or `object`, not both".into()),
            (None, None) => Ok(None),
            (Some(n), None) => n
                .as_u64()
                .and_then(|n| (n as usize).checked_sub(1))
                .filter(|&k| k < parts && !self.convert.made[k].is_empty())
                .map(Some)
                .ok_or(format!("no such `part`: compare_original with no arguments lists them, from 1 to {parts}")),
            (None, some) => {
                let i = self.resolve(some)?;
                (0..parts)
                    .find(|&k| self.part_objects(k).contains(&i))
                    .map(Some)
                    .ok_or(format!("`object` {} isn't one the stitch file's parts were read as: give `part`, the number it's a part of", self.ed.names[i]))
            }
        }
    }

    /// Part `k` beside what the file sews there.
    fn part_json(&self, k: usize, lines: bool) -> Option<Value> {
        Comparison::new(self)?.part(k, lines)
    }
}

/// One index and one set of planning options for the whole comparison.
/// Only the shapes belonging to a part are planned. The window and the
/// rest of the document are never cloned by a comparison worker.
struct Comparison<'a> {
    read: &'a Read,
    doc: &'a Document,
    names: &'a [String],
    opt: zigzag::design::PlanOptions,
    letters: std::collections::HashMap<usize, Vec<zigzag::design::LetterMark>>,
    objects: Vec<Vec<usize>>,
    flags: Vec<Option<(&'a Flag, Option<How>)>>,
    unsure: usize,
}

impl<'a> Comparison<'a> {
    fn new(s: &'a Studio) -> Option<Self> {
        let read = s.convert.read.as_deref()?;
        let doc = &s.ed.doc;
        let positions: std::collections::HashMap<_, _> =
            doc.shapes.iter().enumerate().map(|(i, sh)| (sh.uid, i)).collect();
        let indices = |uids: &[usize]| {
            let mut at: Vec<_> = uids.iter().filter_map(|u| positions.get(u).copied()).collect();
            at.sort_unstable();
            at.dedup();
            at
        };
        let mut objects: Vec<_> = s.convert.made.iter().map(|uids| indices(uids)).collect();
        let mut flags = vec![None; objects.len()];
        let mut unsure = 0;
        for (i, f) in s.convert.flags.iter().enumerate() {
            let current = s.flag_now_by(i, indices);
            let how = current.as_ref().map(|(h, _)| *h);
            unsure += usize::from(!f.ok && how == Some(How::Guess));
            let at = current.map(|(_, at)| at).unwrap_or_default();
            match f.of {
                Of::Run(k, _) => {
                    flags[k] = Some((f, how));
                    objects[k] = at;
                }
                Of::Text(t) => {
                    let line = &read.text[t];
                    for &k in &line.parts {
                        flags[k] = Some((f, how));
                        if how == Some(How::Text) || (line.sure && how == Some(How::Guess)) {
                            objects[k] = at.clone();
                        }
                    }
                }
            }
        }
        let mut opt = doc.plan_options();
        let letters = std::mem::take(&mut opt.letters).into_iter().collect();
        Some(Self { read, doc, names: &s.ed.names, opt, letters, objects, flags, unsure })
    }

    fn text(&self, k: usize) -> Option<(&TracedText, bool)> {
        let (flag, how) = self.flags[k]?;
        let Of::Text(t) = flag.of else { return None };
        let line = &self.read.text[t];
        let how = how?;
        Some((line, how == How::Text || (line.sure && how == How::Guess)))
    }

    fn part(&self, k: usize, lines: bool) -> Option<Value> {
        let read = self.read;
        let at = &self.objects[k];
        let text = self.text(k).and_then(|(l, now)| now.then_some(l.parts.as_slice()));
        let own = [k];
        let runs = text.unwrap_or(&own).iter().flat_map(|&k| read.trace.runs_in(k));
        let mut out = json!({
            "part": k + 1,
            "objects": at.iter().filter_map(|&i| self.names.get(i)).collect::<Vec<_>>(),
        });
        if at.is_empty() {
            out["note"] = "its objects were deleted or replaced".into();
            return Some(out);
        }
        if let Some((line, now)) = self.text(k) {
            out["text"] = json!({
                "says": line.spec.text,
                "font": line.spec.font,
                "bold": line.spec.bold,
                "italic": line.spec.italic,
                "alike_pct": percent(line.alike),
                "parts": line.parts.iter().map(|k| k + 1).collect::<Vec<_>>(),
                "is_text_now": now,
            });
        }
        // (On their own: what's around them in the design doesn't count.)
        let now = zigzag::design::caught(|| {
            let own;
            let shapes = if at.len() == 1 {
                std::slice::from_ref(&self.doc.shapes[at[0]])
            } else {
                own = at.iter().map(|&i| self.doc.shapes[i].clone()).collect::<Vec<_>>();
                &own[..]
            };
            // Letter marks are indexed by position in the slice being planned.
            let mut local;
            let opt = if !at.iter().any(|i| self.letters.contains_key(i)) {
                &self.opt
            } else {
                local = self.opt.clone();
                local.letters = at.iter().enumerate()
                    .filter_map(|(k, i)| Some((k, self.letters.get(i)?.clone())))
                    .collect();
                &local
            };
            zigzag::design::plan(&self.doc.name, shapes, opt)
        }).ok()?;
        // Count the planned needle points on both sides, including each
        // run's first point. The raw paths may also contain duplicate moves.
        let before_count = runs.clone().filter_map(|i| read.original.per_shape.get(i)).sum();
        let after_count = now.stitch_count();
        let (apart, mut was, mut now) = read.raw.compare_runs(runs, &now);
        was.stitches = before_count;
        now.stitches = after_count;
        out["original"] = sewn_json(&was, lines);
        out["now"] = sewn_json(&now, lines);
        out["different_pct"] = percent(apart.difference).into();
        out["left_out_pct"] = percent(apart.bare).into();
        out["turned_pct"] = percent(apart.turned).into();
        if was.kind == Kind::Satin || now.kind == Kind::Satin {
            out["breaks_apart"] = apart.breaks.into();
        }
        if apart.cuts > 0 {
            out["added_cuts"] = apart.cuts.into();
        }
        if apart.strips > 0.0 {
            out["bare_strips_mm"] = apart.strips.round().into();
        }
        if let Some((flag, how)) = self.flags[k] {
            out["to_check"] = (!flag.ok && how == Some(How::Guess)).into();
            out["why"] = match flag.of {
                Of::Run(_, Doubt::Kept) => "no clear shape was found, so its stitches are kept as sewn",
                Of::Run(_, Doubt::Satin) => "read as satin, but it can't all be sewn as satin",
                Of::Run(_, Doubt::Differs) => "it sews differently from the file",
                Of::Text(_) if text.is_some() => "letters read as text: the words and the font are a guess",
                Of::Text(_) => "a letter of what looks like text, but no font here matches it exactly",
            }
            .into();
        }
        Some(out)
    }
}

impl Studio {
    /// `compare_original`: the parts, how each is sewn beside how the file
    /// has it; one of them in full, with a picture of both.
    pub(crate) fn tool_compare_original(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.convert.stage != Stage::Review || self.convert.read.is_none() {
            return Err(NOT_ONE.into());
        }
        let picture = match args.get("picture") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_bool().ok_or("`picture` must be true or false")?),
        };
        let part = self.part_named(args)?;
        self.plan_now();
        let shown = match part {
            Some(k) => {
                let mut out = self.part_json(k, true).ok_or("that part couldn't be compared")?;
                if let Some(read) = &self.convert.read {
                    let text = self.part_text(k);
                    out["reads_as"] = match (text, self.part_flag(k).and_then(|i| self.flag_text(i))) {
                        (Some(_), _) => json!(["text", "shapes"]),
                        (None, Some(_)) => json!(["text", "zigzag", "satin", "columns", "fill", "original"]),
                        _ => json!(["zigzag", "satin", "columns", "fill", "original"]),
                    };
                    let mut b = Bounds::empty();
                    let own = [k];
                    for run in text.unwrap_or(&own).iter().flat_map(|&k| read.trace.runs_in(k)) {
                        let r = shape_bounds(&read.raw.shapes[run]);
                        b.add(r.min);
                        b.add(r.max);
                    }
                    let room = (b.width().max(b.height()) * 0.1).max(20.0);
                    b = Bounds { min: b.min - P::new(room, room), max: b.max + P::new(room, room) };
                    (out, Some(b))
                } else {
                    (out, None)
                }
            }
            None => {
                let comparison = Comparison::new(self).ok_or(NOT_ONE)?;
                let which = (0..self.convert.made.len())
                    .filter(|&k| !self.convert.made[k].is_empty())
                    // (A line of text once, by its first letter.)
                    .filter(|&k| comparison.text(k).is_none_or(|(line, now)| !now || line.parts[0] == k))
                    .collect();
                let parts = zigzag::design::in_parallel(which, |k| comparison.part(k, false))
                    .into_iter().collect::<Option<Vec<_>>>().ok_or("a part couldn't be compared")?;
                let out = json!({
                    "parts": parts,
                    "to_check": comparison.unsure,
                    "stitches": {
                        "original": self.convert.read.as_ref().map(|r| r.original.stitch_count()),
                        "now": self.ed.design.stitch_count(),
                    },
                });
                (out, None)
            }
        };
        let (out, region) = shown;
        let mut content = vec![Content::Text(out.to_string())];
        if picture.unwrap_or(part.is_some())
            && let Some(read) = &self.convert.read
        {
            let opt = PreviewOptions {
                hoop_mm: None,
                hoop_shape: zigzag::hoop::HoopShape::Rect,
                background: self.ed.doc.settings.cloth,
                show_jumps: false,
                // (Thin enough to see which way each stitch lies.)
                thread_mm: if region.is_some() { 0.2 } else { 0.4 },
                marks: Vec::new(),
                region,
                art: None,
            };
            for (what, design) in [("The original:", &*read.original), ("Now:", &self.ed.design)] {
                let png = render_png(design, &opt, 700).map_err(|e| format!("{e:#}"))?;
                content.push(Content::Text(what.into()));
                content.push(Content::Image(png));
            }
        }
        Ok(ToolResult { content, is_error: false })
    }

    /// `set_part`: a part read another way, or marked as looked over.
    pub(crate) fn tool_set_part(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.convert.stage != Stage::Review || self.convert.read.is_none() {
            return Err(NOT_ONE.into());
        }
        let checked = match args.get("checked") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_bool().ok_or("`checked` must be true or false")?),
        };
        // Letters as text, or as shapes again.
        if let Some(as_text) = match args.get("read_as").and_then(Value::as_str) {
            Some("text") => Some(true),
            Some("shapes") => Some(false),
            _ => None,
        } {
            let k = self.part_named(args)?.ok_or("give `part` (its number, as compare_original lists it) or `object`")?;
            let i = self.part_flag(k).filter(|&i| matches!(self.convert.flags[i].of, Of::Text(_)));
            let i = i.ok_or(format!("part {} isn't a letter of any text found: compare_original gives `text` with those that are", k + 1))?;
            let (text, now) = self
                .flag_text(i)
                .ok_or(format!("part {}'s objects were deleted or replaced: undo to get them back", k + 1))?;
            if now != as_text {
                let how = match (as_text, text.sure) {
                    (true, true) | (false, false) => How::Guess,
                    (true, false) => How::Text,
                    (false, true) => How::Shapes,
                };
                self.convert_pick(i, how);
                if self.flag_text(i).is_none_or(|(_, now)| now != as_text) {
                    return Err(self.ws.status.clone());
                }
                self.ed.names = self.ed.doc.object_names();
                self.replan_soon();
            }
            if let Some(ok) = checked {
                self.convert.flags[i].ok = ok;
            }
            self.plan_now();
            return self.part_json(k, false).map(|v| ToolResult::json(&v)).ok_or("that part couldn't be compared".into());
        }
        let how = match args.get("read_as") {
            None | Some(Value::Null) => None,
            Some(v) => Some(match v.as_str() {
                Some("zigzag") => None,
                Some("satin") => Some((Reading::Satin, false)),
                Some("columns") => Some((Reading::Satin, true)),
                Some("fill") => Some((Reading::Fill, false)),
                Some("original") => Some((Reading::Original, false)),
                _ => return Err("`read_as` must be zigzag, satin, columns, fill, original, text or shapes".into()),
            }),
        };
        let k = self.part_named(args)?.ok_or("give `part` (its number, as compare_original lists it) or `object`")?;
        if checked.is_none() && how.is_none() {
            return Err("give `read_as`, `checked` or both".into());
        }
        if let (Some(_), Some(parts)) = (how, self.part_text(k)) {
            return Err(format!(
                "part {} is a letter of a line of text (parts {}): set_part read_as \"shapes\" first, or edit_text and set_object to change the text",
                k + 1,
                parts.iter().map(|k| (k + 1).to_string()).collect::<Vec<_>>().join(", ")
            ));
        }
        if let Some(how) = how {
            let old = self.part_objects(k);
            if old.is_empty() {
                return Err(format!("part {}'s objects were deleted or replaced: undo to get them back", k + 1));
            }
            let read = self.convert.read.as_ref().ok_or(NOT_ONE)?;
            let copied = match how {
                None => read.trace.doc.clone().copy(&read.trace.runs[k].objects.clone().collect::<Vec<_>>()),
                Some((reading, columns)) => {
                    let mut d = read
                        .raw
                        .read_runs_as(read.trace.runs_in(k), reading, columns)
                        .ok_or("its stitches can't be read that way")?;
                    let all: Vec<usize> = (0..d.shapes.len()).collect();
                    d.copy(&all)
                }
            }
            .map_err(|e| format!("{e:#}"))?;
            let mut at = 0..0;
            self.structural(|d| {
                at = d.replace_objects(&old, &copied)?;
                Ok(())
            })
            .map_err(|e| format!("{e:#}"))?;
            let uids: Vec<usize> = self.ed.doc.shapes[at].iter().map(|s| s.uid).collect();
            match self.part_flag(k).map(|i| &mut self.convert.flags[i]).filter(|f| matches!(f.of, Of::Run(..))) {
                Some(f) => {
                    f.made.push((how.map_or(How::Guess, |(r, _)| How::As(r)), uids));
                    f.ok = false;
                }
                None => self.convert.made[k].extend(uids),
            }
            self.ed.names = self.ed.doc.object_names();
            self.replan_soon();
        }
        if let (Some(i), Some(ok)) = (self.part_flag(k), checked) {
            self.convert.flags[i].ok = ok;
        }
        self.plan_now();
        self.part_json(k, false).map(|v| ToolResult::json(&v)).ok_or("that part couldn't be compared".into())
    }

    /// The objects of the part a call names, by uid: what it's working on.
    pub(crate) fn convert_named(&mut self, args: &Value) -> Vec<usize> {
        if self.convert.stage != Stage::Review || self.convert.read.is_none() {
            return Vec::new();
        }
        let Ok(Some(k)) = self.part_named(args) else {
            return Vec::new();
        };
        self.part_objects(k).into_iter().map(|i| self.ed.doc.shapes[i].uid).collect()
    }

    /// The agent's turn on it is over (`stopped`: from the bar). What it did
    /// is there to see; what it couldn't do, or asks, is in its panel.
    pub(super) fn convert_answered(&mut self, stopped: bool) {
        use crate::agent::{Asked, Entry};
        self.convert.asked = false;
        if self.convert.compare == Compare::Agent {
            self.convert_compare(Compare::Diff);
        }
        // (Not for a note that there's something new in the Issues list,
        // which comes after how it ended.)
        let log = &self.agent.log;
        let turn = &log[log.iter().rposition(|e| matches!(e, Entry::You(_))).unwrap_or(0)..];
        let ended = turn.iter().any(|e| matches!(e, Entry::Done(_)));
        let failed = !ended && turn.iter().any(|e| matches!(e, Entry::Error(_)));
        let asks = turn.iter().any(|e| match e {
            Entry::Choices { applied, .. } => applied.is_none(),
            Entry::TeachOrDo { asked, .. } => *asked == Asked::Open,
            _ => false,
        });
        let waits = asks || (failed && !stopped);
        if waits {
            self.ask_agent();
        }
    }

    /// The Review bar's agent: the parts to it, to make sew like the file
    /// does. It works on the canvas, where each part it's on and what still
    /// differs show; its panel stays as it was.
    pub(super) fn convert_ask(&mut self, ctx: &egui::Context) {
        if !self.ai() || self.agent.running() {
            return;
        }
        let names: Vec<String> = (0..self.convert.flags.len())
            .filter(|&i| self.flag_unsure(i))
            .map(|i| {
                let name = self.flag_name(i);
                match (self.convert.flags[i].of, self.flag_text(i)) {
                    (Of::Run(run, _), _) => format!("part {} ({name})", run + 1),
                    (Of::Text(_), Some((t, true))) => format!("part {} (text, “{name}”)", t.parts[0] + 1),
                    (Of::Text(_), Some((t, false))) => {
                        let parts: Vec<String> = t.parts.iter().map(|k| (k + 1).to_string()).collect();
                        format!("parts {} (shapes that look like the text “{name}”)", parts.join(", "))
                    }
                    (Of::Text(_), None) => name,
                }
            })
            .collect();
        let marked = if names.is_empty() {
            "ZigZag marked none of them to check.".to_string()
        } else {
            format!("ZigZag marked these to check: {}.", names.join(", "))
        };
        let prompt = format!(
            "This design was just made editable from a stitch file. Bring it to parity with that file: every part should sew as the original does, with the same stitch type, edges, stitch direction, spacing and length, and each satin breaking into columns where the original's does. You have every editing tool: use whichever gets there.\n\n{marked}\n\n\
             1. compare_original lists every part and how far it is from the file. Go through them all, marked or not, the ones that add most difference first (a big part a little off can matter more than a small one that's far off).\n\
             2. Look at a part closely (compare_original with `part`) before changing it. Try set_part first where it's read wrong; then set_object (angle, spacing_mm, stitch length, pull compensation, underlay, satin_directions_mm, satin_breaks_mm and the rest); then its shape (edit_path, break_into_columns, combine_shapes). Where letters were read as text, check that the words and the font are the original's: edit_text puts them right, and set_part (read_as shapes or text) goes between text and shapes.\n\
             3. Compare the part again after each change. Keep what brings it closer and undo what doesn't. Parts alike can take the same change at once.\n\
             4. Go on until each part is under about 5% different, or a few different tries no longer bring it closer.\n\n\
             It must stay easy to edit: read a part as original stitches only when nothing else comes near, and don't pile up small objects to cover a difference. Mark a part checked (set_part) once it's as close as it gets. The file says how it should all be, so there's nothing to ask or offer choices about. End with what you changed and what still differs."
        );
        let draft = std::mem::replace(&mut self.agent.prompt, prompt);
        self.agent_send_with(ctx, false);
        if self.agent.held.is_some() {
            // (It goes once the stitches are in.)
            self.agent.set_aside = Some(draft);
        } else {
            self.agent.prompt = draft;
        }
        if self.agent.running() || self.agent.held.is_some() {
            self.convert_asked();
        } else {
            // (Why not is in its panel.)
            self.ask_agent();
        }
    }

    /// It's at work: show it.
    pub(super) fn convert_asked(&mut self) {
        self.convert.asked = true;
        self.convert.open = None;
        self.convert_compare(Compare::Agent);
    }
}

//! Object › Path › Merge Run Segments: pieces of running stitch in one
//! thread that touch become one object, so the machine sews them as one
//! piece without cutting the thread between them.
//!
//! The settings of the pieces are kept where any of them has one; where
//! numbers disagree, the smaller is kept (a shorter stitch, tighter
//! spacing). Filled shapes whose stitch type is Run are united into one
//! outline; stroke lines keep their curves and touching ends become one
//! path.

use super::Document;
use super::build::{fit, off_segment};
use super::pathfinder::boxes_meet;
use crate::bezier::{Anchor, BezPath, SubPath};
use crate::boolean::{self, PathOp};
use crate::geom::{Bounds, P, Polyline};
use crate::params::{Kind, Params};
use crate::svg::{self, Geometry, Part};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};

/// Pieces this close (units: 0.1 mm) count as touching, as in Pathfinder
/// Merge and Simplify Design.
const TOUCHING: f64 = 1.0;

/// How a run segment is drawn: a stroked line or a filled outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Form {
    Stroke,
    Fill,
}

/// Why selected objects can't be merged as run segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeProblem {
    /// Fewer than two usable Run segments are selected (missing, locked,
    /// hidden, outlines, lettering, traces or edited by hand).
    InvalidSelection,
    /// The segments don't share the same thread and drawing kind.
    Mismatch,
    /// The segments could merge, but they don't touch within 0.1 mm.
    NotTouching,
    /// They touch, but the machine stops between them.
    Stop,
    /// They touch, but the later one lies on something sewn between them,
    /// and would be under it.
    SewnBetween,
    /// They touch, but one filled shape lies inside the other, and nothing
    /// of it would be left.
    Inside,
}

impl std::fmt::Display for MergeProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeProblem::InvalidSelection => {
                write!(f, "select two or more editable running-stitch segments")
            }
            MergeProblem::Mismatch => write!(
                f,
                "the running-stitch segments must share the same thread and drawing kind"
            ),
            MergeProblem::NotTouching => write!(
                f,
                "the running-stitch segments aren't touching within 0.1 mm"
            ),
            MergeProblem::Stop => {
                write!(f, "the machine stops between the running-stitch segments")
            }
            MergeProblem::SewnBetween => write!(
                f,
                "merging would put a running-stitch segment under what's sewn between them"
            ),
            MergeProblem::Inside => write!(
                f,
                "one shape lies inside another, and merging would remove it"
            ),
        }
    }
}

impl std::error::Error for MergeProblem {}

impl Document {
    /// Whether object `i` can be merged as a running-stitch segment.
    fn merge_form(&self, i: usize) -> Option<Form> {
        let s = self.shapes.get(i)?;
        if s.params.kind != Some(Kind::Run)
            || s.outline
            || s.params.hidden()
            || s.params.locked()
            || s.stitches.is_some()
            || self.lettering(i).is_some()
            || self.trace_id(i).is_some()
            || self.has_sewn_outline(i)
        {
            return None;
        }
        match (&s.part, &s.geometry) {
            (Part::Stroke, Geometry::Stroke { .. }) => Some(Form::Stroke),
            (Part::Fill, Geometry::Fill { .. }) => Some(Form::Fill),
            _ => None,
        }
    }

    /// Whether filled shape `i` has an outline that is sewn: changing its
    /// path would stretch that outline too, and deleting it would delete
    /// the outline along with it.
    fn has_sewn_outline(&self, i: usize) -> bool {
        let s = &self.shapes[i];
        if s.part != Part::Fill || s.id.is_empty() {
            return false;
        }
        self.shapes.iter().any(|o| {
            o.id == s.id
                && o.part == Part::Stroke
                && o.outline
                && o.params.kind != Some(Kind::Skip)
                && !o.params.hidden()
        })
    }

    /// Ids that an element in the SVG references by `href` (including
    /// `<use>` copies and `<textPath>` baselines).
    fn href_referenced_ids(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        let Ok(doc) = crate::svg::parse_xml(&self.xml) else {
            return out;
        };
        for n in doc.descendants().filter(|n| n.is_element()) {
            let own = n.attribute("id");
            for a in n.attributes().filter(|a| a.name() == "href") {
                if let Some(id) = a.value().trim().strip_prefix('#')
                    && own != Some(id)
                {
                    out.insert(id.to_string());
                }
            }
        }
        out
    }

    /// The selected objects, in order, that can take part in a merge.
    fn merge_candidates(&self, indices: &[usize]) -> Vec<usize> {
        let mut candidates: Vec<usize> = indices.to_vec();
        candidates.sort_unstable();
        candidates.dedup();
        let referenced = self.href_referenced_ids();
        candidates.retain(|&i| {
            self.merge_form(i).is_some() && !referenced.contains(self.shapes[i].id.as_str())
        });
        candidates
    }

    /// Work out which groups of selected segments can merge, or why none
    /// can. Groups are connected, touching runs in the same thread and
    /// drawn the same way (open lines or filled shapes).
    fn merge_plan(&self, indices: &[usize]) -> std::result::Result<Vec<Vec<usize>>, MergeProblem> {
        let candidates = self.merge_candidates(indices);
        if candidates.len() < 2 {
            return Err(MergeProblem::InvalidSelection);
        }
        let mut groups: HashMap<([u8; 3], Form), Vec<usize>> = HashMap::new();
        for &i in &candidates {
            let form = self.merge_form(i).expect("candidate is mergeable");
            groups
                .entry((self.shapes[i].color, form))
                .or_default()
                .push(i);
        }
        if !groups.values().any(|members| members.len() >= 2) {
            return Err(MergeProblem::Mismatch);
        }
        let mut groups: Vec<(Form, Vec<usize>)> = groups
            .into_iter()
            .filter(|(_, members)| members.len() >= 2)
            .map(|((_, form), members)| (form, members))
            .collect();
        groups.sort_by_key(|(_, members)| members[0]);
        let mut components: Vec<Vec<usize>> = groups
            .iter()
            .flat_map(|(form, members)| mergeable_groups(self, members, *form))
            .collect();
        if components.is_empty() {
            return Err(groups
                .iter()
                .map(|(form, members)| why_apart(self, members, *form))
                .find(|why| *why != MergeProblem::NotTouching)
                .unwrap_or(MergeProblem::NotTouching));
        }
        components.sort_by_key(|c| c[0]);
        Ok(components)
    }

    /// Why `indices` can't be merged into at least one object, if they
    /// can't. None when at least one pair of touching segments will merge.
    pub fn merge_problem(&self, indices: &[usize]) -> Option<MergeProblem> {
        self.merge_plan(indices).err()
    }

    /// Merge touching running-stitch segments among `indices` in the same
    /// thread: each connected group of them becomes one object, keeping the
    /// smallest of their custom settings. Returns the merged objects'
    /// indices.
    pub fn merge_runs(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        let components = self.merge_plan(indices)?;
        let paths = self.all_edit_paths();
        struct Job {
            keeper: usize,
            path: BezPath,
            params: Params,
        }
        let mut jobs: Vec<Job> = Vec::new();
        for comp in &components {
            let keeper = comp[0];
            let form = self.merge_form(keeper).expect("component is mergeable");
            let path = match form {
                Form::Stroke => {
                    let mut own = Vec::with_capacity(comp.len());
                    for &i in comp {
                        let path = paths
                            .get(i)
                            .and_then(|p| p.clone())
                            .ok_or_else(|| anyhow!("couldn't read the segment's path"))?;
                        own.push(path);
                    }
                    merge_stroke_paths(&own, TOUCHING)
                }
                Form::Fill => {
                    let areas: Vec<Vec<Polyline>> =
                        comp.iter().map(|&i| self.clean_area(i)).collect();
                    let merged = super::pathfinder::close_gaps(boolean::union_normalized(&areas));
                    let corners: Vec<P> = comp.iter().flat_map(|&i| self.corners_of(i)).collect();
                    fit(&merged, &corners)
                }
            };
            if path.is_empty() {
                bail!("the result has no area or length");
            }
            let first = &self.shapes[keeper].params;
            let last = &self.shapes[*comp.last().unwrap()].params;
            let mut params = merged_run_params(self, comp, first, last);
            if form == Form::Stroke {
                merge_stroke_width(self, comp, &mut params);
            }
            jobs.push(Job {
                keeper,
                path,
                params,
            });
        }
        let keeper_uids: Vec<usize> = jobs.iter().map(|job| self.shapes[job.keeper].uid).collect();
        let mut doomed_uids: Vec<usize> = Vec::new();
        for comp in &components {
            doomed_uids.extend(comp[1..].iter().map(|&i| self.shapes[i].uid));
        }
        // The merged settings go in before the paths are written: writing
        // them syncs the document, which writes the settings into the SVG.
        for (job, &uid) in jobs.iter().zip(&keeper_uids) {
            if let Some(i) = self.shapes.iter().position(|s| s.uid == uid) {
                self.shapes[i].params = job.params.clone();
            }
        }
        let edits: Vec<(usize, BezPath)> = jobs
            .iter()
            .zip(&keeper_uids)
            .filter_map(|(job, &uid)| {
                let i = self.shapes.iter().position(|s| s.uid == uid)?;
                Some((i, job.path.clone()))
            })
            .collect();
        // (A line that doesn't say it isn't filled is, black, once there's
        // an area to it: a straight one had none.)
        let plain: HashSet<String> = edits
            .iter()
            .map(|&(i, _)| &self.shapes[i])
            .filter(|s| s.part == Part::Stroke && !s.id.is_empty())
            .filter(|s| !self.shapes.iter().any(|o| o.part == Part::Fill && o.id == s.id))
            .map(|s| s.id.clone())
            .collect();
        self.set_paths(&edits)?;
        self.leave_unfilled(&plain)?;
        if !doomed_uids.is_empty() {
            let doomed = self.uid_indices(&doomed_uids);
            let with_outlines = self.with_outlines(&doomed);
            self.delete_many(&with_outlines)?;
        }
        self.sync()?;
        let mut made = self.uid_indices(&keeper_uids);
        made.sort_unstable();
        Ok(made)
    }
}

impl Document {
    /// Say of each of the elements `ids` that has come to be filled that it
    /// isn't.
    fn leave_unfilled(&mut self, ids: &HashSet<String>) -> Result<()> {
        let filled: HashSet<&str> = self
            .shapes
            .iter()
            .filter(|s| s.part == Part::Fill && ids.contains(&s.id))
            .map(|s| s.id.as_str())
            .collect();
        if filled.is_empty() {
            return Ok(());
        }
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let writes: Vec<_> = filled
            .iter()
            .filter_map(|id| super::own_style_write(*by_id.get(id)?, "fill", "fill:none"))
            .collect();
        drop(by_id);
        drop(doc);
        let uids: HashMap<_, _> = self
            .shapes
            .iter()
            .filter(|s| !(s.part == Part::Fill && ids.contains(&s.id)))
            .map(|s| ((s.id.clone(), s.part), s.uid))
            .collect();
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&uids)
    }
}

/// The settings of a merged run: the merged values, without the pieces'
/// sewing positions or transitions, keeping the way the thread came to the
/// first and what happens after the last.
fn merged_run_params(doc: &Document, members: &[usize], first: &Params, last: &Params) -> Params {
    let refs: Vec<&Params> = members.iter().map(|&i| &doc.shapes[i].params).collect();
    let mut p = Params::merged_smallest(&refs);
    p.kind = Some(Kind::Run);
    p.start = None;
    p.end = None;
    p.keep = first.keep;
    p.order = None;
    p.letters = None;
    p.hide = None;
    p.lock = None;
    p.via = first.via.clone();
    p.trim_before = first.trim_before;
    p.trim = last.trim;
    p.stop = last.stop;
    p.join = last.join;
    p.agent_set = last.agent_set.or(first.agent_set);
    let fabric = doc.settings.fabric();
    if refs.iter().any(|p| p.len.is_some()) {
        let len = refs
            .iter()
            .map(|p| p.run_len(&fabric))
            .reduce(f64::min)
            .unwrap_or(fabric.run_len);
        p.len = Some(len.max(crate::params::MIN_LEN));
    }
    if refs.iter().any(|p| p.repeats.is_some()) {
        let repeats = refs
            .iter()
            .filter_map(|p| p.repeats)
            .min()
            .unwrap_or(1)
            .max(1);
        p.repeats = Some(repeats);
    }
    p
}

/// Keep the smallest width the merged strokes are drawn at: their own
/// `width` settings or their stroke widths, whichever is set.
fn merge_stroke_width(doc: &Document, members: &[usize], merged: &mut Params) {
    let widths: Vec<f64> = members
        .iter()
        .filter_map(|&i| {
            let s = &doc.shapes[i];
            let Geometry::Stroke { width, .. } = &s.geometry else {
                return None;
            };
            Some(s.params.width.unwrap_or(width / 10.0))
        })
        .collect();
    let Some(smallest) = widths.iter().copied().reduce(f64::min) else {
        return;
    };
    let explicit = members
        .iter()
        .any(|&i| doc.shapes[i].params.width.is_some());
    let differs = widths.iter().any(|w| (w - smallest).abs() > 1e-9);
    if explicit || differs {
        merged.width = Some(smallest);
    }
}

/// Which of `members` (alike in thread and form, in sewing order) become
/// one object together: touching, with nothing in the way of the later ones
/// being sewn where the first is. (Which of the members themselves is on
/// top doesn't show: they're lines in one thread.) Groups of two or more;
/// the rest stay as they are.
fn mergeable_groups(doc: &Document, members: &[usize], form: Form) -> Vec<Vec<usize>> {
    let mut pairs = Pairs::new(doc, members, form);
    let mut left: Vec<usize> = (0..members.len()).collect();
    let mut groups = Vec::new();
    while let Some(&first) = left.first() {
        let mut may: Vec<usize> = left
            .iter()
            .copied()
            .filter(|&m| pairs.in_the_way(first, m).is_none())
            .collect();
        let group = loop {
            let group = pairs.reached(first, &may);
            let out = pairs.left_out(&group);
            if out.is_empty() {
                break group;
            }
            may.retain(|m| !out.contains(m));
        };
        let taken: HashSet<usize> = group.iter().copied().collect();
        left.retain(|m| !taken.contains(m));
        if group.len() >= 2 {
            groups.push(group.into_iter().map(|m| members[m]).collect());
        }
    }
    groups
}

/// Why none of `members` merge: what keeps the first two that touch apart.
fn why_apart(doc: &Document, members: &[usize], form: Form) -> MergeProblem {
    let mut pairs = Pairs::new(doc, members, form);
    for a in 0..members.len() {
        for b in a + 1..members.len() {
            if pairs.touch(a, b) {
                // (Nothing in the way: one is inside the other, or they'd
                // have merged.)
                return pairs.in_the_way(a, b).unwrap_or(MergeProblem::Inside);
            }
        }
    }
    MergeProblem::NotTouching
}

/// What's asked of each two of the segments a merge looks at, worked out
/// when it's first asked. (Segments go by their place in `members`.)
struct Pairs<'a> {
    doc: &'a Document,
    members: &'a [usize],
    form: Form,
    boxes: Vec<Bounds>,
    /// The edges of each: a line's own segments, a filled shape's outlines.
    edges: Vec<Vec<(P, P)>>,
    /// How many stops there are before each is sewn.
    stops: Vec<usize>,
    /// The last thing sewn before each, not one of `members`, that it lies on.
    on_top_of: Vec<Option<usize>>,
    areas: HashMap<usize, Vec<Polyline>>,
    touching: HashMap<(usize, usize), bool>,
    within: HashMap<(usize, usize), bool>,
}

impl<'a> Pairs<'a> {
    fn new(doc: &'a Document, members: &'a [usize], form: Form) -> Self {
        let sewn = |s: &svg::Shape| !s.params.hidden() && s.params.kind != Some(Kind::Skip);
        let all: Vec<Bounds> = doc
            .shapes
            .iter()
            .map(|s| svg::shapes_bounds(std::slice::from_ref(s)))
            .collect();
        let mut stops = vec![0usize; doc.shapes.len() + 1];
        for (i, s) in doc.shapes.iter().enumerate() {
            // A stop inside a shape is just as much a barrier as an
            // explicit stop after it. Only runs can be merge candidates.
            let p = &s.params;
            let paused = p.stop == Some(true)
                || p.stops_before()
                || s.stitches.as_ref().map_or_else(
                    || p.kind == Some(Kind::Couching) || (p.kind == Some(Kind::Applique) && p.step.is_none()),
                    |edited| edited.stops().contains(&true),
                );
            stops[i + 1] = stops[i] + usize::from(paused && sewn(s));
        }
        let mut pairs = Pairs {
            doc,
            members,
            form,
            boxes: members.iter().map(|&i| all[i]).collect(),
            edges: Vec::new(),
            stops: members.iter().map(|&i| stops[i]).collect(),
            on_top_of: Vec::new(),
            areas: HashMap::new(),
            touching: HashMap::new(),
            within: HashMap::new(),
        };
        pairs.edges = members
            .iter()
            .map(|&i| match form {
                Form::Stroke => stroke_segments(&doc.shapes[i]),
                Form::Fill => pairs
                    .area(i)
                    .iter()
                    .flat_map(|r| (0..r.len()).map(|k| (r[k], r[(k + 1) % r.len()])))
                    .collect(),
            })
            .collect();
        let own: HashSet<usize> = members.iter().copied().collect();
        let first = members.first().copied().unwrap_or(0);
        for &m in members {
            let under = (first + 1..m).rev().find(|&j| {
                !own.contains(&j)
                    && sewn(&doc.shapes[j])
                    && boxes_meet(&all[m], &all[j], 1e-6)
                    && pairs.overlap(m, j)
            });
            pairs.on_top_of.push(under);
        }
        pairs
    }

    /// The area object `i` of the document covers.
    fn area(&mut self, i: usize) -> Vec<Polyline> {
        self.areas
            .entry(i)
            .or_insert_with(|| self.doc.clean_area(i))
            .clone()
    }

    /// Whether what's sewn for objects `i` and `j` of the document overlaps.
    fn overlap(&mut self, i: usize, j: usize) -> bool {
        let (a, b) = (self.area(i), self.area(j));
        !a.is_empty() && !b.is_empty() && !super::build::op(&a, &b, PathOp::Intersect).is_empty()
    }

    /// Whether two touch, along their edges: a shape well inside another
    /// doesn't.
    fn touch(&mut self, a: usize, b: usize) -> bool {
        let key = (a.min(b), a.max(b));
        if !boxes_meet(&self.boxes[a], &self.boxes[b], TOUCHING) {
            return false;
        }
        *self
            .touching
            .entry(key)
            .or_insert_with(|| segments_touch(&self.edges[a], &self.edges[b], TOUCHING))
    }

    /// What's between `first` and a later one that it can't be sewn
    /// before: a stop, or something it lies on top of.
    fn in_the_way(&self, first: usize, later: usize) -> Option<MergeProblem> {
        if self.stops[later] > self.stops[first] {
            Some(MergeProblem::Stop)
        } else if self.on_top_of[later].is_some_and(|j| j > self.members[first]) {
            Some(MergeProblem::SewnBetween)
        } else {
            None
        }
    }

    /// Whether filled shape `a` lies in `b`, edges touching or not: united,
    /// nothing of it would be left.
    fn inside(&mut self, a: usize, b: usize) -> bool {
        let (inner, outer) = (self.boxes[a], self.boxes[b]);
        if inner.min.x < outer.min.x - TOUCHING
            || inner.min.y < outer.min.y - TOUCHING
            || inner.max.x > outer.max.x + TOUCHING
            || inner.max.y > outer.max.y + TOUCHING
        {
            return false;
        }
        if let Some(&known) = self.within.get(&(a, b)) {
            return known;
        }
        let (inner, outer) = (self.area(self.members[a]), self.area(self.members[b]));
        let size = |rings: &[Polyline]| {
            rings
                .iter()
                .map(|r| boolean::ring_area(r))
                .sum::<f64>()
                .abs()
        };
        let round: f64 = inner
            .iter()
            .flat_map(|r| (0..r.len()).map(|k| r[k].dist(r[(k + 1) % r.len()])))
            .sum();
        // (An edge a hair outside is still the one the two share.)
        let hair = (round * TOUCHING / 2.0).min(size(&inner) / 10.0);
        let outside = size(&super::build::op(&inner, &outer, PathOp::MinusFront));
        let known = outside <= hair;
        self.within.insert((a, b), known);
        known
    }

    /// Those of `may` that touch `first`, or touch one that does, and so
    /// on, with `first`: in sewing order.
    fn reached(&mut self, first: usize, may: &[usize]) -> Vec<usize> {
        let mut rest: Vec<usize> = may.iter().copied().filter(|&m| m != first).collect();
        let mut group = vec![first];
        let mut next = 0;
        while next < group.len() {
            let at = group[next];
            next += 1;
            let found: HashSet<usize> = rest
                .iter()
                .copied()
                .filter(|&m| self.touch(at, m))
                .collect();
            rest.retain(|m| !found.contains(m));
            let mut found: Vec<usize> = found.into_iter().collect();
            found.sort_unstable();
            group.extend(found);
        }
        group.sort_unstable();
        group
    }

    /// Of each two of `group` of which one lies inside the other, the one
    /// that's left out: the inner, but for the group's first.
    fn left_out(&mut self, group: &[usize]) -> HashSet<usize> {
        let mut out = HashSet::new();
        if self.form != Form::Fill {
            return out;
        }
        for (k, &a) in group.iter().enumerate() {
            for &b in &group[k + 1..] {
                if self.inside(b, a) {
                    out.insert(b);
                } else if self.inside(a, b) {
                    out.insert(if a == group[0] { b } else { a });
                }
            }
        }
        out
    }
}

fn stroke_segments(shape: &crate::svg::Shape) -> Vec<(P, P)> {
    let Geometry::Stroke { lines, .. } = &shape.geometry else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (line, closed) in lines {
        if line.len() < 2 {
            continue;
        }
        out.extend(line.windows(2).map(|w| (w[0], w[1])));
        if *closed {
            out.push((line[line.len() - 1], line[0]));
        }
    }
    out
}

fn segments_touch(a: &[(P, P)], b: &[(P, P)], tol: f64) -> bool {
    a.iter().any(|&s| {
        let lo = P::new(s.0.x.min(s.1.x) - tol, s.0.y.min(s.1.y) - tol);
        let hi = P::new(s.0.x.max(s.1.x) + tol, s.0.y.max(s.1.y) + tol);
        b.iter().any(|&t| {
            t.0.x.max(t.1.x) >= lo.x
                && t.0.x.min(t.1.x) <= hi.x
                && t.0.y.max(t.1.y) >= lo.y
                && t.0.y.min(t.1.y) <= hi.y
                && segment_gap(s, t) <= tol
        })
    })
}

fn segment_gap((a, b): (P, P), (c, d): (P, P)) -> f64 {
    let (d1, d2) = (
        crate::geom::cross(b - a, c - a),
        crate::geom::cross(b - a, d - a),
    );
    let (d3, d4) = (
        crate::geom::cross(d - c, a - c),
        crate::geom::cross(d - c, b - c),
    );
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    off_segment(a, c, d)
        .min(off_segment(b, c, d))
        .min(off_segment(c, a, b))
        .min(off_segment(d, a, b))
}

/// The outlines of `paths` as one: strokes touching within `tol` are
/// joined into continuous paths, keeping curves and handles. Where a
/// stroke branches the resulting path goes out along a branch and back
/// along it, as running-stitch lettering is sewn. Parts that don't touch
/// another stroke stay subpaths of their own, unchanged.
///
/// The strokes are cut only where they meet, so each keeps its own points
/// between, however close together they are.
fn merge_stroke_paths(paths: &[BezPath], tol: f64) -> BezPath {
    let parts: Vec<SubPath> = paths
        .iter()
        .flatten()
        .filter(|sp| {
            sp.anchors.len() >= 2 || (sp.closed && sp.anchors.iter().any(Anchor::has_handles))
        })
        .cloned()
        .collect();
    if parts.len() <= 1 {
        return parts;
    }
    let curves: Vec<Vec<[P; 4]>> = parts.iter().map(cubics).collect();
    let mut meetings = meetings(&parts, &curves, tol);
    meetings.sort_by(|a, b| a.gap.total_cmp(&b.gap));

    // The places each part is cut: where it meets others, and its ends.
    let mut cuts: Vec<Vec<Spot>> = vec![Vec::new(); parts.len()];
    for m in &meetings {
        cuts[m.a.part].push(m.a);
        cuts[m.b.part].push(m.b);
    }
    for (part, cuts) in cuts.iter_mut().enumerate() {
        if cuts.is_empty() {
            continue;
        }
        if !parts[part].closed {
            let c = &curves[part];
            cuts.push(Spot {
                part,
                seg: 0,
                t: 0.0,
                p: c[0][0],
            });
            cuts.push(Spot {
                part,
                seg: c.len(),
                t: 0.0,
                p: c[c.len() - 1][3],
            });
        }
        cuts.sort_by(|a, b| a.along().total_cmp(&b.along()));
        cuts.dedup_by(|b, a| a.p.dist(b.p) <= SAME_POINT && b.along() - a.along() < 1.0);
    }
    let nodes = Nodes::new(&cuts, &meetings, tol);

    // The strokes between the places they're cut.
    let mut edges: Vec<Edge> = Vec::new();
    for (part, cuts) in cuts.iter().enumerate() {
        let n = cuts.len();
        let pairs = if parts[part].closed {
            n
        } else {
            n.saturating_sub(1)
        };
        for k in 0..pairs {
            let (from, to) = (cuts[k], cuts[(k + 1) % n]);
            let pieces = pieces(&curves[part], from, to);
            let len = pieces
                .iter()
                .map(|c| c[0].dist(c[1]) + c[1].dist(c[2]) + c[2].dist(c[3]))
                .sum();
            if len > 1e-9 {
                let (a, b) = (nodes.of(part, k), nodes.of(part, (k + 1) % n));
                edges.push(Edge {
                    part,
                    a,
                    b,
                    pieces,
                    len,
                });
            }
        }
    }
    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); nodes.count];
    for (k, e) in edges.iter().enumerate() {
        at_node[e.a].push(k);
        if e.b != e.a {
            at_node[e.b].push(k);
        }
    }

    // Each group of strokes that meet, as one path; the parts that meet
    // none, as they were.
    let mut made: Vec<(usize, SubPath)> = (0..parts.len())
        .filter(|&part| cuts[part].is_empty())
        .map(|part| (part, parts[part].clone()))
        .collect();
    let mut seen = vec![false; edges.len()];
    for k in 0..edges.len() {
        if seen[k] {
            continue;
        }
        seen[k] = true;
        let mut group = vec![k];
        let mut next = 0;
        while next < group.len() {
            let e = &edges[group[next]];
            next += 1;
            for &j in at_node[e.a].iter().chain(&at_node[e.b]) {
                if !std::mem::replace(&mut seen[j], true) {
                    group.push(j);
                }
            }
        }
        group.sort_unstable();
        if let Some(path) = trail(&edges, &at_node, &nodes, &group, tol) {
            made.push((edges[k].part, path));
        }
    }
    made.sort_by_key(|(part, _)| *part);
    made.into_iter().map(|(_, sp)| sp).collect()
}

/// Points this close (units, 2 µm) are the same place on a stroke.
const SAME_POINT: f64 = 0.02;

/// A part's segments, the last back to the first when it's closed.
fn cubics(sp: &SubPath) -> Vec<[P; 4]> {
    let n = sp.anchors.len();
    let segs = if sp.closed { n } else { n - 1 };
    (0..segs).map(|k| sp.cubic(k, (k + 1) % n)).collect()
}

/// A place on a part: `t` along segment `seg`. An anchor is the start of
/// the segment after it.
#[derive(Clone, Copy, Debug)]
struct Spot {
    part: usize,
    seg: usize,
    t: f64,
    p: P,
}

impl Spot {
    fn new(parts: &[SubPath], curves: &[Vec<[P; 4]>], part: usize, seg: usize, t: f64) -> Spot {
        let c = &curves[part];
        let p = crate::bezier::cubic_at(&c[seg], t);
        if t <= 1e-5 || p.dist(c[seg][0]) <= SAME_POINT {
            Spot {
                part,
                seg,
                t: 0.0,
                p: c[seg][0],
            }
        } else if t >= 1.0 - 1e-5 || p.dist(c[seg][3]) <= SAME_POINT {
            let seg_after = if parts[part].closed {
                (seg + 1) % c.len()
            } else {
                seg + 1
            };
            Spot {
                part,
                seg: seg_after,
                t: 0.0,
                p: c[seg][3],
            }
        } else {
            Spot { part, seg, t, p }
        }
    }

    fn along(&self) -> f64 {
        self.seg as f64 + self.t
    }
}

/// Where two parts meet: a place on each, `gap` apart.
#[derive(Clone, Copy, Debug)]
struct Meeting {
    a: Spot,
    b: Spot,
    gap: f64,
}

/// A part's segments from one place on it to another, on round a closed one.
fn pieces(c: &[[P; 4]], from: Spot, to: Spot) -> Vec<[P; 4]> {
    let n = c.len();
    let last = if to.along() > from.along() {
        to.seg
    } else {
        to.seg + n
    };
    let mut out = Vec::new();
    for s in from.seg..=last {
        let t0 = if s == from.seg { from.t } else { 0.0 };
        let t1 = if s == last { to.t } else { 1.0 };
        if t1 <= t0 {
            continue;
        }
        let c = &c[s % n];
        if t0 == 0.0 && t1 == 1.0 {
            out.push(*c);
        } else if straight_cubic(c) {
            let (p, q) = (
                crate::bezier::cubic_at(c, t0),
                crate::bezier::cubic_at(c, t1),
            );
            out.push([p, p, q, q]);
        } else {
            out.push(crate::bezier::subsegment(c, t0, t1));
        }
    }
    out
}

/// The strokes between two places they're cut.
struct Edge {
    part: usize,
    a: usize,
    b: usize,
    pieces: Vec<[P; 4]>,
    len: f64,
}

/// The places strokes meet at, each with every cut that is there.
struct Nodes {
    /// By part, then by cut.
    of: Vec<Vec<usize>>,
    at: Vec<P>,
    count: usize,
}

impl Nodes {
    fn of(&self, part: usize, cut: usize) -> usize {
        self.of[part][cut]
    }

    /// Cuts within `tol` are one place, and so are the two sides of a
    /// meeting. Strokes that run close beside each other meet all along:
    /// a place grows no wider than 3 `tol` for those, but for the one
    /// meeting that two parts have to have to be joined at all.
    fn new(cuts: &[Vec<Spot>], meetings: &[Meeting], tol: f64) -> Nodes {
        fn root(of: &mut [usize], mut x: usize) -> usize {
            while of[x] != x {
                of[x] = of[of[x]];
                x = of[x];
            }
            x
        }
        let mut grid = NodeGrid::new(tol);
        let of: Vec<Vec<usize>> = cuts
            .iter()
            .map(|cuts| cuts.iter().map(|s| grid.node_of(s.p)).collect())
            .collect();
        let n = grid.pts.len();
        let mut same: Vec<usize> = (0..n).collect();
        let mut boxes = vec![Bounds::empty(); n];
        let mut parts: Vec<usize> = (0..cuts.len()).collect();
        let mut first_at: Vec<Option<usize>> = vec![None; n];
        for (part, spots) in cuts.iter().enumerate() {
            for (k, s) in spots.iter().enumerate() {
                let node = of[part][k];
                boxes[node].add(s.p);
                let other = *first_at[node].get_or_insert(part);
                let (a, b) = (root(&mut parts, other), root(&mut parts, part));
                parts[b] = a;
            }
        }
        let node_at = |s: &Spot| -> usize {
            let cuts = &cuts[s.part];
            let k = cuts.partition_point(|c| c.along() < s.along());
            let near = (k.saturating_sub(1)..(k + 2).min(cuts.len()))
                .min_by(|&a, &b| cuts[a].p.dist(s.p).total_cmp(&cuts[b].p.dist(s.p)));
            of[s.part][near.expect("a part that meets another is cut")]
        };
        let mut wide = Vec::new();
        for m in meetings {
            let (a, b) = (
                root(&mut same, node_at(&m.a)),
                root(&mut same, node_at(&m.b)),
            );
            if a == b {
                continue;
            }
            let mut both = boxes[a];
            both.add(boxes[b].min);
            both.add(boxes[b].max);
            if both.width().max(both.height()) <= 3.0 * tol {
                same[b] = a;
                boxes[a] = both;
                let (pa, pb) = (root(&mut parts, m.a.part), root(&mut parts, m.b.part));
                parts[pb] = pa;
            } else {
                wide.push(m);
            }
        }
        for m in wide {
            let (pa, pb) = (root(&mut parts, m.a.part), root(&mut parts, m.b.part));
            if pa != pb {
                parts[pb] = pa;
                let (a, b) = (
                    root(&mut same, node_at(&m.a)),
                    root(&mut same, node_at(&m.b)),
                );
                same[b] = a;
            }
        }
        let of = of
            .into_iter()
            .map(|cuts| cuts.into_iter().map(|k| root(&mut same, k)).collect())
            .collect();
        Nodes {
            of,
            at: grid.pts,
            count: n,
        }
    }
}

/// One path along every one of `group`'s edges (they're connected), going
/// back over few of them: the way a postman walks. An even number of lines has
/// to come together everywhere but at the path's two ends, so the odd
/// places are paired up, nearest first, and the way between each two is
/// sewn twice. Then it's one trail along all of it (Hierholzer's).
fn trail(
    edges: &[Edge],
    at_node: &[Vec<usize>],
    nodes: &Nodes,
    group: &[usize],
    tol: f64,
) -> Option<SubPath> {
    let is_loop = |k: usize| edges[k].a == edges[k].b;
    let other = |k: usize, from: usize| {
        if edges[k].a == from {
            edges[k].b
        } else {
            edges[k].a
        }
    };
    let mut places: Vec<usize> = group
        .iter()
        .flat_map(|&k| [edges[k].a, edges[k].b])
        .collect();
    places.sort_unstable();
    places.dedup();
    let mut odd: Vec<usize> = places
        .into_iter()
        .filter(|&v| at_node[v].iter().filter(|&&k| !is_loop(k)).count() % 2 == 1)
        .collect();
    let mut twice: HashSet<usize> = HashSet::new();
    while odd.len() > 2 {
        // From every odd place at once: whose each place is, and how far.
        let mut near: HashMap<usize, (f64, usize, Option<usize>)> = HashMap::new();
        let mut heap: std::collections::BinaryHeap<_> = odd
            .iter()
            .map(|&v| std::cmp::Reverse((0u64, v, v, None)))
            .collect();
        while let Some(std::cmp::Reverse((far, v, whose, by))) = heap.pop() {
            if near.contains_key(&v) {
                continue;
            }
            let far = f64::from_bits(far);
            near.insert(v, (far, whose, by));
            for &k in &at_node[v] {
                let u = other(k, v);
                if !near.contains_key(&u) {
                    heap.push(std::cmp::Reverse((
                        (far + edges[k].len).to_bits(),
                        u,
                        whose,
                        Some(k),
                    )));
                }
            }
        }
        let mut links: Vec<(f64, usize)> = group
            .iter()
            .filter(|&&k| near[&edges[k].a].1 != near[&edges[k].b].1)
            .map(|&k| (near[&edges[k].a].0 + edges[k].len + near[&edges[k].b].0, k))
            .collect();
        links.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut left: HashSet<usize> = odd.iter().copied().collect();
        // (Twice over is as good as not at all.)
        let mut toggle = |k: usize| {
            if !twice.insert(k) {
                twice.remove(&k);
            }
        };
        for (_, k) in links {
            let (a, b) = (near[&edges[k].a].1, near[&edges[k].b].1);
            if left.len() <= 2 || !left.contains(&a) || !left.contains(&b) {
                continue;
            }
            left.remove(&a);
            left.remove(&b);
            toggle(k);
            for mut v in [edges[k].a, edges[k].b] {
                while let Some(by) = near[&v].2 {
                    toggle(by);
                    v = other(by, v);
                }
            }
        }
        odd.retain(|v| left.contains(v));
    }

    let end = |k: usize, forward: bool| {
        let p = &edges[k].pieces;
        if forward { p[p.len() - 1][3] } else { p[0][0] }
    };
    let start = odd
        .into_iter()
        .min_by(|&a, &b| nodes.at[a].x.total_cmp(&nodes.at[b].x))
        .unwrap_or(edges[group[0]].a);
    let mut times: HashMap<usize, u8> = group
        .iter()
        .map(|&k| (k, 1 + u8::from(twice.contains(&k))))
        .collect();
    let mut walk: Vec<(usize, Option<(usize, bool)>)> = vec![(start, None)];
    let mut steps: Vec<(usize, bool)> = Vec::new();
    while let Some(&(v, came)) = walk.last() {
        let pen = came.map(|(k, forward)| end(k, forward));
        // On along the line it's on where it can, and back the way it
        // came only when there's nothing else.
        let next = at_node[v]
            .iter()
            .filter(|k| times[k] > 0)
            .map(|&k| {
                let forward = if is_loop(k) {
                    pen.is_none_or(|p| p.dist(end(k, false)) <= p.dist(end(k, true)))
                } else {
                    edges[k].a == v
                };
                let back = came.is_some_and(|(j, _)| j == k);
                let off = pen.is_some_and(|p| p.dist(end(k, !forward)) > SAME_POINT);
                ((back, off, k), forward)
            })
            .min_by_key(|(key, _)| *key);
        if let Some(((_, _, k), forward)) = next {
            *times.get_mut(&k).expect("one of the group's") -= 1;
            walk.push((if is_loop(k) { v } else { other(k, v) }, Some((k, forward))));
        } else {
            walk.pop();
            steps.extend(came);
        }
    }

    let mut path: Vec<Anchor> = Vec::new();
    for (k, forward) in steps.into_iter().rev() {
        // A hair of a line that starts and ends where others meet, and that
        // the thread isn't on: it's beside it already.
        if is_loop(k)
            && edges[k].len <= tol
            && path
                .last()
                .is_some_and(|last| last.p.dist(end(k, !forward)) > SAME_POINT)
        {
            continue;
        }
        sew(&mut path, &edges[k], forward, tol);
    }
    let mut closed = false;
    if path.len() >= 3
        && let (Some(first), Some(last)) = (path.first().copied(), path.last().copied())
        && first.p.dist(last.p) <= tol
    {
        path[0].h_in = moved(last.h_in, last.p, first.p);
        path.pop();
        closed = true;
    }
    (path.len() >= 2).then_some(SubPath {
        anchors: path,
        closed,
    })
}

/// A handle of the point at `from`, for the point at `to` instead. (None,
/// on the point itself, stays none.)
fn moved(handle: P, from: P, to: P) -> P {
    if handle == from {
        to
    } else {
        handle + (to - from)
    }
}

/// Add an edge to the end of a path, one way along it or the other.
fn sew(path: &mut Vec<Anchor>, edge: &Edge, forward: bool, tol: f64) {
    let mut add = |c: [P; 4]| {
        match path.last_mut() {
            Some(last) if last.p.dist(c[0]) <= tol => last.h_out = moved(c[1], c[0], last.p),
            _ => path.push(Anchor {
                p: c[0],
                h_in: c[0],
                h_out: c[1],
            }),
        }
        path.push(Anchor {
            p: c[3],
            h_in: c[2],
            h_out: c[3],
        });
    };
    if forward {
        edge.pieces.iter().for_each(|&c| add(c));
    } else {
        edge.pieces
            .iter()
            .rev()
            .for_each(|&[a, b, c, d]| add([d, c, b, a]));
    }
}

/// A spatial hash grid for merging points within `tol`, like
/// `stroke::joined`'s.
struct NodeGrid {
    cell: f64,
    tol: f64,
    buckets: HashMap<(i64, i64), Vec<usize>>,
    pts: Vec<P>,
}

impl NodeGrid {
    fn new(tol: f64) -> Self {
        Self {
            cell: tol.max(1e-6),
            tol,
            buckets: HashMap::new(),
            pts: Vec::new(),
        }
    }

    fn node_of(&mut self, q: P) -> usize {
        let cx = (q.x / self.cell).floor() as i64;
        let cy = (q.y / self.cell).floor() as i64;
        let mut best: Option<usize> = None;
        for dy in -1..=1i64 {
            for dx in -1..=1i64 {
                if let Some(bucket) = self.buckets.get(&(cx + dx, cy + dy)) {
                    for &i in bucket {
                        if best.is_none_or(|b| i < b) && self.pts[i].dist(q) <= self.tol {
                            best = Some(i);
                        }
                    }
                }
            }
        }
        match best {
            Some(i) => i,
            None => {
                let i = self.pts.len();
                self.pts.push(q);
                self.buckets.entry((cx, cy)).or_default().push(i);
                i
            }
        }
    }
}

/// Every place two parts meet within `tol`: a point of one on the other,
/// crossings, and for two that meet nowhere like that, where they pass
/// closest (two curves side by side that only graze).
fn meetings(parts: &[SubPath], curves: &[Vec<[P; 4]>], tol: f64) -> Vec<Meeting> {
    struct Seg {
        part: usize,
        seg: usize,
        lo: P,
        hi: P,
    }
    let spot = |part: usize, seg: usize, t: f64| Spot::new(parts, curves, part, seg, t);
    let curve = |s: &Seg| &curves[s.part][s.seg];
    let mut segs: Vec<Seg> = Vec::new();
    let mut anchors: Vec<Spot> = Vec::new();
    for (part, sp) in parts.iter().enumerate() {
        for (seg, a) in sp.anchors.iter().enumerate() {
            anchors.push(Spot {
                part,
                seg,
                t: 0.0,
                p: a.p,
            });
        }
        for (seg, c) in curves[part].iter().enumerate() {
            let mut b = Bounds::empty();
            c.iter().for_each(|&p| b.add(p));
            segs.push(Seg {
                part,
                seg,
                lo: b.min,
                hi: b.max,
            });
        }
    }
    segs.sort_by(|a, b| a.lo.x.total_cmp(&b.lo.x));
    anchors.sort_by(|a, b| a.p.x.total_cmp(&b.p.x));
    let mut found: Vec<Meeting> = Vec::new();

    // A point of one on another: the nearest place on each part it's by.
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    for a in anchors {
        while next < segs.len() && segs[next].lo.x - tol <= a.p.x {
            active.push(next);
            next += 1;
        }
        active.retain(|&k| segs[k].hi.x + tol >= a.p.x);
        let mut near: Vec<Meeting> = Vec::new();
        for s in active.iter().map(|&k| &segs[k]) {
            if s.part == a.part || a.p.y < s.lo.y - tol || a.p.y > s.hi.y + tol {
                continue;
            }
            let (t, gap, _) = nearest_on_cubic(curve(s), a.p);
            if gap > tol {
                continue;
            }
            match near.iter_mut().find(|m| m.b.part == s.part) {
                Some(m) if m.gap <= gap => {}
                Some(m) => {
                    *m = Meeting {
                        a,
                        b: spot(s.part, s.seg, t),
                        gap,
                    }
                }
                None => near.push(Meeting {
                    a,
                    b: spot(s.part, s.seg, t),
                    gap,
                }),
            }
        }
        found.extend(near);
    }

    // Two parts' segments whose boxes meet, each pair once.
    let each_pair = |visit: &mut dyn FnMut(&Seg, &Seg)| {
        let mut active: Vec<usize> = Vec::new();
        for (k, s) in segs.iter().enumerate() {
            active.retain(|&h| segs[h].hi.x + tol >= s.lo.x);
            for o in active.iter().map(|&h| &segs[h]) {
                if o.part != s.part && s.lo.y <= o.hi.y + tol && o.lo.y <= s.hi.y + tol {
                    visit(s, o);
                }
            }
            active.push(k);
        }
    };
    each_pair(&mut |s, o| {
        for (ta, tb) in curve_crossings(curve(s), curve(o), tol) {
            let (a, b) = (spot(s.part, s.seg, ta), spot(o.part, o.seg, tb));
            found.push(Meeting {
                a,
                b,
                gap: a.p.dist(b.p),
            });
        }
    });

    fn root(of: &mut [usize], mut x: usize) -> usize {
        while of[x] != x {
            of[x] = of[of[x]];
            x = of[x];
        }
        x
    }
    let mut joined: Vec<usize> = (0..parts.len()).collect();
    for m in &found {
        let (a, b) = (root(&mut joined, m.a.part), root(&mut joined, m.b.part));
        joined[b] = a;
    }
    // (Whether they touch was measured on the lines curves are drawn with,
    // a little off the curves themselves.)
    let close = tol * 1.25;
    each_pair(&mut |s, o| {
        let (a, b) = (root(&mut joined, s.part), root(&mut joined, o.part));
        if a == b {
            return;
        }
        let (ta, tb, gap) = closest_approach(curve(s), curve(o));
        if gap <= close {
            found.push(Meeting {
                a: spot(s.part, s.seg, ta),
                b: spot(o.part, o.seg, tb),
                gap,
            });
            joined[b] = a;
        }
    });
    found
}

/// Where two segments pass closest: how far along each, and the distance.
fn closest_approach(a: &[P; 4], b: &[P; 4]) -> (f64, f64, f64) {
    let (la, lb) = (crate::bezier::sample(a, 24), crate::bezier::sample(b, 24));
    let onto = |q: P, u: P, v: P| {
        let d = v - u;
        let l2 = d.dot(d);
        u + d * if l2 > 1e-18 {
            ((q - u).dot(d) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let mut best = (f64::INFINITY, a[0]);
    for u in la.windows(2) {
        for v in lb.windows(2) {
            for (q, on_a) in [(v[0], true), (v[1], true), (u[0], false), (u[1], false)] {
                let p = if on_a {
                    onto(q, u[0], u[1])
                } else {
                    onto(q, v[0], v[1])
                };
                let gap = p.dist(q);
                if gap < best.0 {
                    best = (gap, if on_a { p } else { q });
                }
            }
        }
    }
    let (mut ta, _, mut p) = nearest_on_cubic(a, best.1);
    let (mut tb, mut gap, _) = nearest_on_cubic(b, p);
    for _ in 0..24 {
        let (u, _, q) = nearest_on_cubic(a, crate::bezier::cubic_at(b, tb));
        let (v, closer, _) = nearest_on_cubic(b, q);
        if closer >= gap - 1e-6 {
            break;
        }
        (ta, tb, gap, p) = (u, v, closer, q);
    }
    debug_assert!(p.dist(crate::bezier::cubic_at(a, ta)) < 1e-6);
    (ta, tb, gap)
}

fn straight_cubic(c: &[P; 4]) -> bool {
    c[1] == c[0] && c[2] == c[3]
}

fn curve_crossings(a: &[P; 4], b: &[P; 4], tol: f64) -> Vec<(f64, f64)> {
    if straight_cubic(a) && straight_cubic(b) {
        let r = a[3] - a[0];
        let s = b[3] - b[0];
        let den = crate::geom::cross(r, s);
        if den.abs() < 1e-12 {
            return Vec::new();
        }
        let ca = b[0] - a[0];
        let ta = crate::geom::cross(ca, s) / den;
        let tb = crate::geom::cross(ca, r) / den;
        if ta > 1e-5 && ta < 1.0 - 1e-5 && tb > 1e-5 && tb < 1.0 - 1e-5 {
            let q = a[0] + r * ta;
            let (ta, _, _) = nearest_on_cubic(a, q);
            let (tb, _, _) = nearest_on_cubic(b, q);
            return vec![(ta, tb)];
        }
        return Vec::new();
    }
    const N: usize = 24;
    let mut out = Vec::new();
    for i in 0..N {
        let a0 = crate::bezier::cubic_at(a, i as f64 / N as f64);
        let a1 = crate::bezier::cubic_at(a, (i + 1) as f64 / N as f64);
        for j in 0..N {
            let b0 = crate::bezier::cubic_at(b, j as f64 / N as f64);
            let b1 = crate::bezier::cubic_at(b, (j + 1) as f64 / N as f64);
            let r = a1 - a0;
            let s = b1 - b0;
            let den = crate::geom::cross(r, s);
            if den.abs() < 1e-12 {
                continue;
            }
            let ca = b0 - a0;
            let ta = crate::geom::cross(ca, s) / den;
            let tb = crate::geom::cross(ca, r) / den;
            if !(0.0..=1.0).contains(&ta) || !(0.0..=1.0).contains(&tb) {
                continue;
            }
            // Refine the common point on both curves: project the midpoint
            // alternately onto each curve.
            let mut q = a0 + r * ta;
            let mut t1 = 0.0;
            let mut t2 = 0.0;
            for _ in 0..12 {
                let (u, _, p1) = nearest_on_cubic(a, q);
                let (v, _, p2) = nearest_on_cubic(b, q);
                t1 = u;
                t2 = v;
                if p1.dist(p2) < 1e-4 {
                    break;
                }
                q = (p1 + p2) * 0.5;
            }
            let p1 = crate::bezier::cubic_at(a, t1);
            let p2 = crate::bezier::cubic_at(b, t2);
            if p1.dist(p2) <= tol * 0.5
                && t1 > 1e-5
                && t1 < 1.0 - 1e-5
                && t2 > 1e-5
                && t2 < 1.0 - 1e-5
            {
                out.push((t1, t2));
            }
        }
    }
    out
}

fn nearest_on_cubic(c: &[P; 4], q: P) -> (f64, f64, P) {
    if straight_cubic(c) {
        let d = c[3] - c[0];
        let l2 = d.dot(d);
        let u = if l2 > 1e-18 {
            ((q - c[0]).dot(d) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = if u <= 0.0 {
            0.0
        } else if u >= 1.0 {
            1.0
        } else {
            (0.5 - ((1.0 - 2.0 * u).asin() / 3.0).sin()).clamp(0.0, 1.0)
        };
        let p = c[0] + d * u;
        return (t, p.dist(q), p);
    }
    const N: usize = 32;
    let mut best = (f64::INFINITY, 0.0, c[0]);
    for i in 0..N {
        let t0 = i as f64 / N as f64;
        let t1 = (i + 1) as f64 / N as f64;
        let p0 = crate::bezier::cubic_at(c, t0);
        let p1 = crate::bezier::cubic_at(c, t1);
        let seg = p1 - p0;
        let l2 = seg.dot(seg);
        let u = if l2 > 1e-18 {
            ((q - p0).dot(seg) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p = p0 + seg * u;
        let dist = p.dist(q);
        if dist < best.0 {
            best = (dist, t0 + (t1 - t0) * u, p);
        }
    }
    let mut t = best.1;
    for _ in 0..6 {
        let s = 1.0 - t;
        let d1 = [
            (c[1] - c[0]) * 3.0,
            (c[2] - c[1]) * 3.0,
            (c[3] - c[2]) * 3.0,
        ];
        let d2 = [(d1[1] - d1[0]) * 2.0, (d1[2] - d1[1]) * 2.0];
        let q1 = d1[0] * (s * s) + d1[1] * (2.0 * s * t) + d1[2] * (t * t);
        let q2 = d2[0] * s + d2[1] * t;
        let p = crate::bezier::cubic_at(c, t);
        let diff = p - q;
        let den = q1.dot(q1) + diff.dot(q2);
        if den.abs() < 1e-14 {
            break;
        }
        let nt = (t - diff.dot(q1) / den).clamp(0.0, 1.0);
        if (nt - t).abs() < 1e-10 {
            t = nt;
            break;
        }
        t = nt;
    }
    let p = crate::bezier::cubic_at(c, t);
    (t, p.dist(q), p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> Document {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">{body}</svg>"#
        );
        Document::from_svg(&svg, "t", None).unwrap()
    }

    fn line(id: &str, d: &str, color: &str) -> String {
        format!(r##"<path id="{id}" d="{d}" fill="none" stroke="{color}" stroke-width="0.3"/>"##)
    }

    fn line_length(d: &Document, i: usize) -> f64 {
        let Geometry::Stroke { lines, .. } = &d.shapes[i].geometry else {
            return 0.0;
        };
        lines
            .iter()
            .map(|(l, closed)| {
                l.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>()
                    + if *closed {
                        l[l.len() - 1].dist(l[0])
                    } else {
                        0.0
                    }
            })
            .sum::<f64>()
            / 10.0
    }

    #[test]
    fn touching_runs_in_one_thread_become_one_path() {
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        assert_eq!(d.shapes.len(), 2);
        let made = d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(made, vec![0]);
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Run));
        assert_eq!(d.shapes[0].color, [0xcc, 0, 0]);
        assert!(
            (line_length(&d, 0) - 40.0).abs() < 0.1,
            "{}",
            line_length(&d, 0)
        );
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1, "one continuous line");
        assert_eq!(d.plan().trim_count(), 0);
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 1);
        assert_eq!(again.shapes[0].params.kind, Some(Kind::Run));
    }

    /// SVG fills a path black unless it says otherwise. Two straight lines
    /// that don't say have no area to fill; the bent one they make has.
    #[test]
    fn merged_lines_are_not_filled() {
        for paint in [
            r##"stroke="#cc0000" stroke-width="0.3""##,
            r##"style="fill:#00cc00;stroke:#cc0000;stroke-width:0.3""##,
            r##"class="drawn""##,
        ] {
            let at = |id: &str, d: &str| format!(r#"<path id="{id}" d="{d}" {paint}/>"#);
            let mut d = doc(&format!(
                "<style>.drawn{{fill:blue;stroke:#cc0000;stroke-width:0.3}}</style>{}{}{}",
                at("a_run", "M5 5 L25 5"),
                at("b_run", "M25 5 L25 25"),
                at("c_run", "M25 25 L5 25"),
            ));
            assert_eq!(d.shapes.len(), 3, "{paint}");
            let made = d.merge_runs(&[0, 1, 2]).unwrap();
            assert_eq!((made.len(), d.shapes.len()), (1, 1), "{paint}: {}", d.xml);
            assert!(matches!(d.shapes[0].geometry, Geometry::Stroke { .. }));
            assert!((line_length(&d, 0) - 60.0).abs() < 0.1, "{paint}");
            assert_eq!(d.shapes[0].params.kind, Some(Kind::Run));
            // The same once it's saved and opened.
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(again.shapes.len(), 1, "{paint}");
        }
    }

    #[test]
    fn only_touching_runs_of_one_thread_and_form_merge() {
        // Apart: nothing to merge.
        let mut d =
            doc(&(line("a", "M10 10 L20 10", "#cc0000") + &line("b", "M30 10 L40 10", "#cc0000")));
        assert!(d.merge_runs(&[0, 1]).is_err());
        // Different threads: nothing to merge.
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#0000cc")));
        assert!(d.merge_runs(&[0, 1]).is_err());
        // Different stitch types: nothing to merge.
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[1].params.kind = Some(Kind::Satin);
        assert!(d.merge_runs(&[0, 1]).is_err());
        // A hair apart counts as touching, as for Pathfinder Merge.
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000")
                + &line("b", "M30.05 10 L50 10", "#cc0000")));
        let made = d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(d.shapes.len(), 1);
    }

    #[test]
    fn merging_keeps_the_smallest_custom_settings() {
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[0].params.len = Some(3.0);
        d.shapes[0].params.repeats = Some(3);
        d.shapes[1].params.len = Some(2.0);
        d.shapes[1].params.repeats = Some(1);
        d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(d.shapes[0].params.len, Some(2.0));
        assert_eq!(d.shapes[0].params.repeats, Some(1));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[0].params.len, Some(2.0));
        assert_eq!(again.shapes[0].params.repeats, Some(1));
        // A default against a custom one keeps the shorter actual stitch.
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[1].params.len = Some(4.0);
        d.merge_runs(&[0, 1]).unwrap();
        let usual = d.settings.fabric().run_len;
        assert_eq!(d.shapes[0].params.len, Some(usual));
    }

    #[test]
    fn merged_groups_are_separate_objects_and_branches_join() {
        // Two pairs, each in its own thread: two merged objects.
        let mut d = doc(&(line("a", "M10 10 L20 10", "#cc0000")
            + &line("b", "M20 10 L30 10", "#cc0000")
            + &line("c", "M10 30 L20 30", "#0000cc")
            + &line("d", "M20 30 L30 30", "#0000cc")));
        let made = d.merge_runs(&[0, 1, 2, 3]).unwrap();
        assert_eq!(made.len(), 2);
        assert_eq!(d.shapes.len(), 2);
        // A branch (a T) is one continuous line too.
        let mut d =
            doc(&(line("a", "M10 10 L40 10", "#cc0000") + &line("b", "M25 10 L25 35", "#cc0000")));
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1);
        assert!(line_length(&d, 0) > 25.0);
    }

    #[test]
    fn filled_runs_unite_into_one_shape() {
        let mut d = doc(
            r##"<rect id="a" x="10" y="10" width="20" height="20" fill="#cc0000"/>
            <rect id="b" x="30" y="10" width="20" height="20" fill="#cc0000"/>"##,
        );
        d.shapes[0].params.kind = Some(Kind::Run);
        d.shapes[1].params.kind = Some(Kind::Run);
        let made = d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(made, vec![0]);
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Run));
        let Geometry::Fill { rings, .. } = &d.shapes[0].geometry else {
            panic!("still a fill");
        };
        assert_eq!(rings.len(), 1);
        let b = svg::shapes_bounds(std::slice::from_ref(&d.shapes[0]));
        assert!((b.width() - 400.0).abs() < 1.0, "{}", b.width());
        assert!((b.height() - 200.0).abs() < 1.0, "{}", b.height());
    }

    #[test]
    fn merge_problem_names_the_three_categories() {
        // Selection/state invalid: too few, wrong type or locked.
        let d = doc(&line("a", "M10 10 L30 10", "#cc0000"));
        assert_eq!(d.merge_problem(&[0]), Some(MergeProblem::InvalidSelection));
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[0].params.kind = Some(Kind::Fill);
        d.shapes[1].params.kind = Some(Kind::Fill);
        assert_eq!(
            d.merge_problem(&[0, 1]),
            Some(MergeProblem::InvalidSelection)
        );
        d.shapes[0].params.kind = Some(Kind::Run);
        d.shapes[1].params.kind = Some(Kind::Run);
        d.shapes[1].params.lock = Some(true);
        assert_eq!(
            d.merge_problem(&[0, 1]),
            Some(MergeProblem::InvalidSelection)
        );
        // Incompatible thread or drawing kind.
        let d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#0000cc")));
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::Mismatch));
        let mut d = doc(&(line("a", "M10 10 L30 10", "#cc0000")
            + r##"<rect id="b" x="30" y="10" width="20" height="20" fill="#cc0000"/>"##));
        d.shapes[1].params.kind = Some(Kind::Run);
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::Mismatch));
        // Apart: outside the touching tolerance.
        let d =
            doc(&(line("a", "M10 10 L20 10", "#cc0000") + &line("b", "M30 10 L40 10", "#cc0000")));
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::NotTouching));
        // Touching: fine.
        let d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        assert_eq!(d.merge_problem(&[0, 1]), None);
    }

    #[test]
    fn a_line_referenced_by_xlink_href_is_left_out() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="60mm" height="60mm" viewBox="0 0 60 60">
            <path id="a" d="M10 10 L30 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 10 L50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <text id="words" font-size="8" fill="#123456"><textPath xlink:href="#b">HI</textPath></text>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let ia = d.shapes.iter().position(|s| s.id == "a").unwrap();
        let ib = d.shapes.iter().position(|s| s.id == "b").unwrap();
        assert!(d.merge_runs(&[ia, ib]).is_err());
        let saved = d.to_svg().unwrap();
        let again = Document::from_svg(&saved, "t", None).unwrap();
        assert!(again.shapes.iter().any(|s| s.id.starts_with("b")));
        assert!(again.to_svg().unwrap().contains("<textPath"));
    }

    #[test]
    fn a_line_referenced_by_href_is_left_out() {
        let a = line("a", "M10 10 L30 10", "#cc0000");
        let b = line("b", "M30 10 L50 10", "#cc0000");
        let font = crate::document::TextSpec::default().font;
        let body = format!(
            r##"{a}{b}<text id="words" font-family="{font}" font-size="8" fill="#123456"><textPath href="#b">HI</textPath></text>"##
        );
        let mut d = doc(&body);
        let ia = d.shapes.iter().position(|s| s.id == "a").unwrap();
        let ib = d.shapes.iter().position(|s| s.id == "b").unwrap();
        assert!(d.merge_runs(&[ia, ib]).is_err());
        assert_eq!(
            d.merge_problem(&[ia, ib]),
            Some(MergeProblem::InvalidSelection)
        );
        assert_eq!(
            d.shapes
                .iter()
                .filter(|s| s.id == "a" || s.id == "b")
                .count(),
            2
        );
        let saved = d.to_svg().unwrap();
        assert!(
            saved.contains("href=\"#b_run\"") || saved.contains("href=\"#b\""),
            "{saved}"
        );
        let again = Document::from_svg(&saved, "t", None).unwrap();
        assert!(again.shapes.iter().any(|s| s.id.starts_with("b")));
        assert!(again.shapes.iter().any(|s| s.id.starts_with("words")));
        assert!(again.to_svg().unwrap().contains("<textPath"));
    }

    #[test]
    fn nested_fills_do_not_touch_by_covering() {
        let mut d = doc(
            r##"<rect id="square" x="5" y="5" width="40" height="40" fill="#cc0000"/>
            <circle id="dot" cx="25" cy="25" r="5" fill="#cc0000"/>"##,
        );
        for s in &mut d.shapes {
            s.params.kind = Some(Kind::Run);
        }
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::NotTouching));
        assert!(d.merge_runs(&[0, 1]).is_err());
        assert_eq!(d.shapes.len(), 2);
        // A fill whose edge does come within 0.1 mm still joins.
        let mut d = doc(
            r##"<rect id="square" x="5" y="5" width="40" height="40" fill="#cc0000"/>
            <rect id="beside" x="45" y="5" width="10" height="40" fill="#cc0000"/>"##,
        );
        for s in &mut d.shapes {
            s.params.kind = Some(Kind::Run);
        }
        d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(d.shapes.len(), 1);
    }

    #[test]
    fn filled_shapes_with_sewn_outlines_are_refused() {
        for (first, second) in [
            (
                r##"<rect id="a" x="5" y="5" width="20" height="20" fill="#cc0000" stroke="#cc0000" stroke-width="0.3"/>"##,
                r##"<rect id="b" x="25" y="5" width="20" height="20" fill="#cc0000"/>"##,
            ),
            (
                r##"<rect id="a" x="5" y="5" width="20" height="20" fill="#cc0000"/>"##,
                r##"<rect id="b" x="25" y="5" width="20" height="20" fill="#cc0000" stroke="#cc0000" stroke-width="0.3"/>"##,
            ),
            (
                r##"<rect id="a" x="5" y="5" width="20" height="20" fill="#cc0000" stroke="#cc0000" stroke-width="1"/>"##,
                r##"<rect id="b" x="25" y="5" width="20" height="20" fill="#cc0000" stroke="#cc0000" stroke-width="1"/>"##,
            ),
        ] {
            let mut d = doc(&format!("{first}{second}"));
            for s in &mut d.shapes {
                s.params.kind = Some(Kind::Run);
            }
            let before = d.shapes.len();
            let idx: Vec<usize> = (0..before).collect();
            assert!(d.merge_runs(&idx).is_err());
            assert_eq!(d.shapes.len(), before);
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(again.shapes.len(), before);
            assert!(again.shapes.iter().any(|s| s.outline));
        }
    }

    #[test]
    fn a_stop_is_not_merged_across_and_the_last_stop_is_kept() {
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[0].params.stop = Some(true);
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::Stop));
        assert!(d.merge_runs(&[0, 1]).is_err());
        assert_eq!(d.shapes.len(), 2);
        assert_eq!(d.shapes[0].params.stop, Some(true));
        // A stop after the last one stays after the merged piece.
        d.shapes[0].params.stop = None;
        d.shapes[1].params.stop = Some(true);
        d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.shapes[0].params.stop, Some(true));
        // A stop in the middle of a chain ends the piece before it.
        let mut d = doc(&(line("a", "M10 10 L20 10", "#cc0000")
            + &line("b", "M20 10 L30 10", "#cc0000")
            + &line("c", "M30 10 L40 10", "#cc0000")));
        d.shapes[1].params.stop = Some(true);
        d.merge_runs(&[0, 1, 2]).unwrap();
        assert_eq!(d.shapes.len(), 2);
        assert_eq!(d.shapes[0].params.stop, Some(true));
        assert!(d.shapes[1].id.starts_with("c"), "{}", d.shapes[1].id);
        // A stop on an object between two selected lines blocks crossing it.
        let mut d = doc(&(line("a", "M10 10 L40 10", "#cc0000")
            + &line("b", "M10 30 L40 30", "#0000cc")
            + &line("c", "M40 10 L70 10", "#cc0000")));
        d.shapes[1].params.stop = Some(true);
        assert!(d.merge_runs(&[0, 2]).is_err());
        assert_eq!(d.shapes.len(), 3);
    }

    #[test]
    fn a_merge_cannot_cross_a_fabric_change() {
        for kind in ["applique", "applique_material=1", "applique_step=material", "couching"] {
            let mut d = doc(&(line("a", "M10 10 L40 10", "#cc0000")
                + &format!(r##"<rect id="piece_{kind}" x="10" y="30" width="20" height="20" fill="#cc0000"/>"##)
                + &line("b", "M40 10 L70 10", "#cc0000")));
            assert_eq!(d.merge_problem(&[0, 2]), Some(MergeProblem::Stop), "{kind}");
            assert!(d.merge_runs(&[0, 2]).is_err());
        }
    }

    #[test]
    fn moving_a_segment_before_an_overlapping_object_is_refused() {
        let mut d = doc(&(line("stem", "M10 10 L10 50", "#cc0000")
            + r##"<rect id="leaf" x="0" y="20" width="30" height="20" fill="#00aa00"/>"##
            + &line("vein", "M10 30 L30 30", "#cc0000")));
        assert!(d.merge_runs(&[0, 2]).is_err());
        assert_eq!(d.shapes.len(), 3);
        assert_eq!(d.shapes[1].id, "leaf");
        assert_eq!(d.shapes[2].id, "vein");
        // With no overlapping object between them, they merge.
        let mut d = doc(&(line("stem", "M10 10 L10 50", "#cc0000")
            + r##"<rect id="leaf" x="0" y="50" width="30" height="10" fill="#00aa00"/>"##
            + &line("vein", "M10 30 L30 30", "#cc0000")));
        d.merge_runs(&[0, 2]).unwrap();
        assert_eq!(d.shapes.len(), 2);
    }

    #[test]
    fn merging_keeps_the_first_segments_keep() {
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[0].params.keep = Some(true);
        d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(d.shapes[0].params.keep, Some(true));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[0].params.keep, Some(true));
    }

    #[test]
    fn contacts_at_middle_points_and_corners_leave_no_trim() {
        // An X whose point is at the crossing in both paths.
        let mut d = doc(&(line("a", "M10 10 L30 30 L50 50", "#cc0000")
            + &line("b", "M10 50 L30 30 L50 10", "#cc0000")));
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1, "one continuous line");
        assert_eq!(d.plan().trim_count(), 0);
        // A corner of one touching the middle of the other.
        let mut d =
            doc(&(line("a", "M10 10 L50 10", "#cc0000") + &line("b", "M30 10 L30 40", "#cc0000")));
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1);
        assert_eq!(d.plan().trim_count(), 0);
        // Two straight lines crossing with no point at the crossing.
        let mut d =
            doc(&(line("a", "M10 10 L50 50", "#cc0000") + &line("b", "M10 50 L50 10", "#cc0000")));
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1);
        assert_eq!(d.plan().trim_count(), 0);
    }

    #[test]
    fn branching_and_extra_parts_keep_their_curves() {
        // A branch curve meeting the middle of another curve.
        let mut d = doc(
            r##"<path id="arc" d="M10 10 C10 30 50 30 50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="branch" d="M30 25 C40 30 40 40 30 50" fill="none" stroke="#cc0000" stroke-width="0.3"/>"##,
        );
        d.merge_runs(&[0, 1]).unwrap();
        let path = d.all_edit_paths()[0].clone().unwrap();
        assert!(path.len() >= 1);
        let anchors: usize = path.iter().map(|sp| sp.anchors.len()).sum();
        assert!(anchors < 15, "{anchors} anchors: {path:?}");
        assert!(
            path.iter()
                .flat_map(|sp| &sp.anchors)
                .any(|a| a.has_handles()),
            "curves and handles kept: {path:?}"
        );
        assert!(d.to_svg().unwrap().contains('C'));
        // Two curved lines crossing in the middle of both curves keep their
        // curves and form one path.
        let mut d = doc(
            r##"<path id="a" d="M10 10 C10 50 50 50 50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M10 40 C10 0 50 0 50 40" fill="none" stroke="#cc0000" stroke-width="0.3"/>"##,
        );
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(d.plan().trim_count(), 0);
        let path = d.all_edit_paths()[0].clone().unwrap();
        let anchors: usize = path.iter().map(|sp| sp.anchors.len()).sum();
        assert!(anchors < 30, "{anchors} anchors: {path:?}");
        assert!(
            path.iter()
                .flat_map(|sp| &sp.anchors)
                .any(|a| a.has_handles())
        );
        // One object with a second part elsewhere: only its touching part
        // joins, and the extra part is not flattened.
        let mut d = doc(
            r##"<path id="a" d="M10 10 C20 0 30 0 40 10 M10 40 L40 40" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M40 10 L60 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>"##,
        );
        d.merge_runs(&[0, 1]).unwrap();
        let path = d.all_edit_paths()[0].clone().unwrap();
        assert_eq!(path.len(), 2, "two separate parts stay two subpaths");
        let anchors: usize = path.iter().map(|sp| sp.anchors.len()).sum();
        assert!(anchors < 15, "{anchors} anchors: {path:?}");
        assert!(
            path.iter()
                .flat_map(|sp| &sp.anchors)
                .any(|a| a.has_handles()),
            "curves and handles kept: {path:?}"
        );
    }

    #[test]
    fn merging_a_three_pass_line_with_a_default_keeps_three_passes() {
        let mut d =
            doc(&(line("a", "M10 10 L30 10", "#cc0000") + &line("b", "M30 10 L50 10", "#cc0000")));
        d.shapes[0].params.repeats = Some(3);
        d.merge_runs(&[0, 1]).unwrap();
        assert_eq!(d.shapes[0].params.repeats, Some(3));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[0].params.repeats, Some(3));
    }

    #[test]
    fn long_chains_merge_into_one_line() {
        let n = 2000;
        let mut body = String::new();
        for k in 0..n {
            let x = k as f64 * 0.3;
            let x2 = (k + 1) as f64 * 0.3;
            body.push_str(&line(
                &format!("l{k}"),
                &format!("M{x:.1} 10 L{x2:.1} 10"),
                "#cc0000",
            ));
        }
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="30mm" viewBox="0 0 200 30">{body}</svg>"#
        );
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        let idx: Vec<usize> = (0..d.shapes.len()).collect();
        d.merge_runs(&idx).unwrap();
        assert_eq!(d.shapes.len(), 1);
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1);
        assert!((line_length(&d, 0) - n as f64 * 0.3).abs() < 0.1);
    }

    fn lines(d: &Document, i: usize) -> Vec<Polyline> {
        let Geometry::Stroke { lines, .. } = &d.shapes[i].geometry else {
            panic!("still a stroke");
        };
        lines
            .iter()
            .map(|(l, closed)| {
                let mut l = l.clone();
                if *closed {
                    l.push(l[0]);
                }
                l
            })
            .collect()
    }

    /// How far, at most, the lines of `a` are from those of `b`.
    fn furthest(a: &[Polyline], b: &[Polyline]) -> f64 {
        let mut worst = 0.0f64;
        for w in a.iter().flat_map(|l| l.windows(2)) {
            let n = (w[0].dist(w[1]) / 5.0).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = w[0] + (w[1] - w[0]) * (k as f64 / n as f64);
                let near = b
                    .iter()
                    .flat_map(|l| l.windows(2))
                    .map(|s| off_segment(p, s[0], s[1]))
                    .fold(f64::MAX, f64::min);
                worst = worst.max(near);
            }
        }
        worst
    }

    #[test]
    fn a_tiny_piece_at_a_join_does_not_sew_a_line_twice() {
        // 70 mm in two lines, the second listed ending with a piece shorter
        // than counts as touching.
        for tiny in [0.02, 0.05, 0.09] {
            let b = format!("M10 30 L{} 30 L35 30", 35.0 - tiny);
            for (first, second) in [("M35 30 L55 30", b.as_str()), (b.as_str(), "M35 30 L55 30")] {
                let mut d = doc(&(line("a", first, "#cc0000") + &line("b", second, "#cc0000")));
                d.merge_runs(&[0, 1]).unwrap();
                assert_eq!(lines(&d, 0).len(), 1);
                assert!(
                    (line_length(&d, 0) - 45.0).abs() < 0.2,
                    "{tiny}: {}",
                    line_length(&d, 0)
                );
            }
        }
        // Drawn by hand, with a point every 0.05 mm: every point is kept.
        let wave = |from: usize, to: usize| {
            let at = |k: usize| {
                let x = 5.0 + k as f64 * 0.05;
                format!("{x:.4} {:.4}", 30.0 + 6.0 * (x * 0.4).sin())
            };
            format!("M{}", (from..=to).map(at).collect::<Vec<_>>().join(" L"))
        };
        let mut d =
            doc(&(line("a", &wave(400, 800), "#cc0000") + &line("b", &wave(0, 400), "#cc0000")));
        let before: f64 = line_length(&d, 0) + line_length(&d, 1);
        d.merge_runs(&[0, 1]).unwrap();
        assert!(
            (line_length(&d, 0) - before).abs() < 0.2,
            "{before} -> {}",
            line_length(&d, 0)
        );
        assert_eq!(d.edit_path(0).unwrap()[0].anchors.len(), 801);
    }

    #[test]
    fn whatever_counts_as_touching_becomes_one_line() {
        let ring = |id: &str, x: f64, y: f64| {
            format!(
                r##"<circle id="{id}" cx="{x:.4}" cy="{y:.4}" r="10" fill="none" stroke="#cc0000" stroke-width="0.3"/>"##
            )
        };
        // Two rings side by side, touching away from any point of either,
        // or a hair apart.
        for degrees in [0.0f64, 20.0, 45.0, 70.0] {
            for apart in [0.0, 0.05, -0.05] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let far = 20.0 + apart;
                let mut d =
                    doc(&(ring("a", 15.0, 15.0) + &ring("b", 15.0 + far * cos, 15.0 + far * sin)));
                d.merge_runs(&[0, 1]).unwrap();
                assert_eq!(lines(&d, 0).len(), 1, "{degrees} degrees, {apart} mm");
                assert_eq!(d.plan().trim_count(), 0, "{degrees} degrees, {apart} mm");
                assert!(
                    d.edit_path(0).unwrap()[0].anchors.len() <= 14,
                    "curves kept"
                );
            }
        }
        // An end just short of a line, near one of its points but not on it.
        for (short, along) in [(0.08, 0.08), (0.09, 0.095), (0.05, 0.095), (0.08, 0.05)] {
            let branch = format!("M{0} 10 L{0} {1}", 30.0 + along, 30.0 - short);
            for flip in [false, true] {
                let (a, b) = ("M10 30 L30 30 L50 30", branch.as_str());
                let (a, b) = if flip { (b, a) } else { (a, b) };
                let mut d = doc(&(line("a", a, "#cc0000") + &line("b", b, "#cc0000")));
                d.merge_runs(&[0, 1]).unwrap();
                assert_eq!(
                    lines(&d, 0).len(),
                    1,
                    "{short} short, {along} along, {flip}"
                );
                assert_eq!(d.plan().trim_count(), 0);
                assert!(line_length(&d, 0) < 81.0, "{}", line_length(&d, 0));
            }
        }
    }

    #[test]
    fn lines_drawn_side_by_side_are_all_kept() {
        // 0.05 mm apart, a point every 0.05 mm: touching all along.
        let row = |y: f64| {
            let at = |k: usize| format!("{:.3} {y}", 10.0 + k as f64 * 0.05);
            format!("M{}", (0..=600).map(at).collect::<Vec<_>>().join(" L"))
        };
        let mut d = doc(&(line("a", &row(20.0), "#cc0000") + &line("b", &row(20.05), "#cc0000")));
        let before: Vec<Polyline> = [lines(&d, 0), lines(&d, 1)].concat();
        d.merge_runs(&[0, 1]).unwrap();
        let after = lines(&d, 0);
        assert_eq!(after.len(), 1);
        assert!(
            furthest(&before, &after) <= 1.5,
            "{}",
            furthest(&before, &after)
        );
        assert!(
            line_length(&d, 0) > 50.0 && line_length(&d, 0) < 75.0,
            "{}",
            line_length(&d, 0)
        );
    }

    #[test]
    fn a_shape_inside_another_is_not_merged_away() {
        let run = |body: &str| {
            let mut d = doc(body);
            for s in &mut d.shapes {
                s.params.kind = Some(Kind::Run);
            }
            d
        };
        // A house, and a door on its bottom edge.
        let house = r##"<rect id="house" x="10" y="10" width="40" height="40" fill="#cc0000"/>"##;
        let door = r##"<rect id="door" x="25" y="35" width="10" height="15" fill="#cc0000"/>"##;
        let step = r##"<rect id="step" x="20" y="50" width="20" height="5" fill="#cc0000"/>"##;
        for body in [format!("{house}{door}"), format!("{door}{house}")] {
            let mut d = run(&body);
            assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::Inside));
            assert!(d.merge_runs(&[0, 1]).is_err());
            assert_eq!(d.shapes.len(), 2);
        }
        // With a step touching both, the house and the step merge.
        for body in [
            format!("{house}{door}{step}"),
            format!("{house}{step}{door}"),
        ] {
            let mut d = run(&body);
            d.merge_runs(&[0, 1, 2]).unwrap();
            let ids: Vec<&str> = d.shapes.iter().map(|s| s.id.as_str()).collect();
            assert_eq!(ids.len(), 2, "{ids:?}");
            assert!(
                ids[0].starts_with("house") && ids[1].starts_with("door"),
                "{ids:?}"
            );
        }
        // Side by side, or only partly over one another, they do merge.
        for x in [40, 50] {
            let wing = format!(
                r##"<rect id="wing" x="{x}" y="30" width="15" height="20" fill="#cc0000"/>"##
            );
            let mut d = run(&format!("{house}{wing}"));
            d.merge_runs(&[0, 1]).unwrap();
            assert_eq!(d.shapes.len(), 1);
        }
    }

    #[test]
    fn what_keeps_touching_segments_apart_is_named() {
        let leaf = r##"<rect id="leaf" x="20" y="10" width="20" height="30" fill="#00aa00"/>"##;
        let stem = line("stem", "M5 25 L20 25", "#cc0000");
        let vein = line("vein", "M20 25 L41 25", "#cc0000");
        let tip = line("tip", "M41 25 L50 25", "#cc0000");
        let mut d = doc(&format!("{stem}{leaf}{vein}"));
        assert_eq!(d.merge_problem(&[0, 2]), Some(MergeProblem::SewnBetween));
        d.shapes[0].params.stop = Some(true);
        assert_eq!(d.merge_problem(&[0, 2]), Some(MergeProblem::Stop));
        // The leaf keeps the vein from the stem, not from the tip after it.
        let mut d = doc(&format!("{stem}{leaf}{vein}{tip}"));
        d.merge_runs(&[0, 2, 3]).unwrap();
        let ids: Vec<&str> = d.shapes.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), 3, "{ids:?}");
        assert!(
            ids[0].starts_with("stem") && ids[2].starts_with("vein"),
            "{ids:?}"
        );
        // Another line in the same thread, near but not touching, isn't in
        // the way.
        let near = line("near", "M22 25.2 L50 25.2", "#cc0000");
        let mut d = doc(&format!("{stem}{near}{vein}"));
        d.merge_runs(&[0, 1, 2]).unwrap();
        assert_eq!(d.shapes.len(), 2);
        // Far apart is still that, whatever is between.
        let far = line("far", "M50 50 L55 55", "#cc0000");
        let d = doc(&format!("{stem}{leaf}{far}"));
        assert_eq!(d.merge_problem(&[0, 2]), Some(MergeProblem::NotTouching));
    }

    /// Lines and curves put down at random: nothing drawn is lost, nothing
    /// is added, and what touches comes out as one line.
    #[test]
    fn random_drawings_keep_every_stroke() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % n
        };
        for round in 0..60 {
            let nudged = round % 2 == 1;
            let mut body = String::new();
            for k in 0..2 + rnd(5) {
                let mut at = || {
                    let mut v = |_| {
                        let hair = if nudged {
                            (rnd(7) as f64 - 3.0) * 0.01
                        } else {
                            0.0
                        };
                        5.0 + 10.0 * rnd(6) as f64 + hair
                    };
                    format!("{:.3} {:.3}", v(0), v(1))
                };
                let d = match round % 3 {
                    0 => format!("M{} L{}", at(), at()),
                    1 => format!("M{} L{} L{}", at(), at(), at()),
                    _ => format!("M{} C{} {} {}", at(), at(), at(), at()),
                };
                body += &line(&format!("l{k}"), &d, "#cc0000");
            }
            let mut d = doc(&body);
            let all: Vec<usize> = (0..d.shapes.len()).collect();
            let drawn = |d: &Document| -> Vec<Polyline> {
                (0..d.shapes.len())
                    .flat_map(|i| lines(d, i))
                    .filter(|l| l.len() >= 2)
                    .collect()
            };
            let before = drawn(&d);
            let Ok(made) = d.merge_runs(&all) else {
                continue;
            };
            for i in made {
                assert_eq!(lines(&d, i).len(), 1, "{round}: {body}");
            }
            let after = drawn(&d);
            assert!(furthest(&before, &after) <= 1.5, "{round} lost: {body}");
            assert!(furthest(&after, &before) <= 1.5, "{round} added: {body}");
        }
    }
}

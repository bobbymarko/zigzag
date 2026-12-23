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
use crate::geom::{Bounds, FillRule, P, Polyline};
use crate::params::{Kind, Params};
use crate::pathtools;
use crate::stitch::stroke;
use crate::svg::{self, Geometry, Part};
use anyhow::{Result, anyhow, bail};
use std::collections::HashMap;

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
        {
            return None;
        }
        match (&s.part, &s.geometry) {
            (Part::Stroke, Geometry::Stroke { .. }) => Some(Form::Stroke),
            (Part::Fill, Geometry::Fill { .. }) => Some(Form::Fill),
            _ => None,
        }
    }

    /// The selected objects, in order, that can take part in a merge.
    fn merge_candidates(&self, indices: &[usize]) -> Vec<usize> {
        let mut candidates: Vec<usize> = indices.to_vec();
        candidates.sort_unstable();
        candidates.dedup();
        candidates.retain(|&i| self.merge_form(i).is_some());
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
        let mut components: Vec<Vec<usize>> = Vec::new();
        for ((_, form), members) in groups {
            if members.len() < 2 {
                continue;
            }
            for mut group in connected_components(self, &members, form) {
                if group.len() >= 2 {
                    group.sort_unstable();
                    components.push(group);
                }
            }
        }
        if components.is_empty() {
            return Err(MergeProblem::NotTouching);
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
        self.set_paths(&edits)?;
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

/// The settings of a merged run: the merged values, without the pieces'
/// sewing positions or transitions, keeping the way the thread came to the
/// first and what happens after the last.
fn merged_run_params(doc: &Document, members: &[usize], first: &Params, last: &Params) -> Params {
    let refs: Vec<&Params> = members.iter().map(|&i| &doc.shapes[i].params).collect();
    let mut p = Params::merged_smallest(&refs);
    p.kind = Some(Kind::Run);
    p.start = None;
    p.end = None;
    p.keep = None;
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
            .map(|p| p.run_repeats())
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

/// Connected groups of `members` (alike in thread and form) whose geometry
/// touches within [`TOUCHING`].
fn connected_components(doc: &Document, members: &[usize], form: Form) -> Vec<Vec<usize>> {
    let n = members.len();
    let boxes: Vec<Bounds> = members
        .iter()
        .map(|&i| svg::shapes_bounds(std::slice::from_ref(&doc.shapes[i])))
        .collect();
    let fill_areas: Vec<Vec<Polyline>> = if form == Form::Fill {
        members.iter().map(|&i| doc.clean_area(i)).collect()
    } else {
        Vec::new()
    };
    let stroke_lines: Vec<Vec<(P, P)>> = if form == Form::Stroke {
        members
            .iter()
            .map(|&i| stroke_segments(&doc.shapes[i]))
            .collect()
    } else {
        Vec::new()
    };
    let touch = |a: usize, b: usize| -> bool {
        if !boxes_meet(&boxes[a], &boxes[b], TOUCHING) {
            return false;
        }
        match form {
            Form::Stroke => segments_touch(&stroke_lines[a], &stroke_lines[b], TOUCHING),
            Form::Fill => {
                let grown = boolean::offset(&fill_areas[a], FillRule::EvenOdd, TOUCHING);
                !boolean::pathfinder(
                    &[
                        (grown, FillRule::EvenOdd),
                        (fill_areas[b].clone(), FillRule::EvenOdd),
                    ],
                    PathOp::Intersect,
                )
                .is_empty()
            }
        }
    };
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for a in 0..n {
        for b in a + 1..n {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            if ra != rb && touch(a, b) {
                parent[rb] = ra;
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, &member) in members.iter().enumerate() {
        let r = root(&mut parent, k);
        groups.entry(r).or_default().push(member);
    }
    groups.into_values().collect()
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
    a.iter()
        .any(|&s| b.iter().any(|&t| segment_gap(s, t) <= tol))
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

/// The outlines of `paths` as one: open ends within `tol` are joined end
/// to end, keeping curves; where lines meet along another's middle or
/// cross (a branch), they are joined into one line going back over the
/// stroke, as running-stitch lettering is.
fn merge_stroke_paths(paths: &[BezPath], tol: f64) -> BezPath {
    let original: BezPath = paths
        .iter()
        .flat_map(|p| p.iter())
        .filter(|sp| sp.anchors.len() >= 2)
        .cloned()
        .collect();
    let mut all = original.clone();
    if all.len() <= 1 {
        return all;
    }
    loop {
        let ends = pathtools::open_ends(&all);
        if ends.len() < 2 {
            break;
        }
        let mut best: Option<(usize, usize, f64)> = None;
        for a in 0..ends.len() {
            for b in a + 1..ends.len() {
                let ((sa, sa_start), pa) = ends[a];
                let ((sb, sb_start), pb) = ends[b];
                if sa == sb && sa_start == sb_start {
                    continue;
                }
                let d = pa.dist(pb);
                if d <= tol && best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((a, b, d));
                }
            }
        }
        let Some((a, b, _)) = best else {
            break;
        };
        let ((sa, sa_start), _) = ends[a];
        let ((sb, sb_start), _) = ends[b];
        let Some(next) = pathtools::join_ends(&all, (sa, sa_start), (sb, sb_start), tol) else {
            break;
        };
        if next == all {
            break;
        }
        all = next;
        if all.len() == 1 && all[0].closed {
            break;
        }
    }
    if all.len() == 1 {
        return all;
    }
    let flat: Vec<Polyline> = svg::flatten_bez(&original)
        .into_iter()
        .filter_map(|(mut line, closed)| {
            if line.len() < 2 {
                return None;
            }
            if closed && line.first().unwrap().dist(*line.last().unwrap()) > 1e-6 {
                line.push(line[0]);
            }
            Some(line)
        })
        .collect();
    let joined = stroke::joined(&flat, tol);
    let out: BezPath = joined.into_iter().filter_map(polyline_subpath).collect();
    if out.is_empty() { all } else { out }
}

fn polyline_subpath(mut pts: Polyline) -> Option<SubPath> {
    pts.dedup_by(|a, b| a.dist(*b) <= 1e-6);
    if pts.len() < 2 {
        return None;
    }
    let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) <= 1e-6;
    if closed {
        pts.pop();
    }
    if pts.len() < if closed { 3 } else { 2 } {
        return None;
    }
    Some(SubPath {
        anchors: pts.into_iter().map(Anchor::corner).collect(),
        closed,
    })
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
}

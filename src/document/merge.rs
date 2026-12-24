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
    fn href_referenced_ids(&self) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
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
            self.merge_form(i).is_some()
                && !referenced.contains(self.shapes[i].id.as_str())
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
        let mut components: Vec<Vec<usize>> = Vec::new();
        for ((_, form), members) in groups {
            if members.len() < 2 {
                continue;
            }
            for group in connected_components(self, &members, form) {
                if group.len() < 2 {
                    continue;
                }
                let mut group = group;
                group.sort_unstable();
                for mut ready in partition_order(self, &group, form) {
                    if ready.len() >= 2 {
                        ready.sort_unstable();
                        components.push(ready);
                    }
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
            Form::Fill => rings_touch(&fill_areas[a], &fill_areas[b], TOUCHING),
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
    let mut stops = vec![0usize; n + 1];
    for (k, &i) in members.iter().enumerate() {
        stops[k + 1] = stops[k] + usize::from(doc.shapes[i].params.stop == Some(true));
    }
    for a in 0..n {
        for b in a + 1..n {
            // Don't merge across a machine stop: a stop after an earlier
            // member of the group would be dropped.
            if stops[b] > stops[a] {
                continue;
            }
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

/// Whether two filled outlines come within `tol` of each other along
/// their edges. (One wholly inside the other does not touch it.)
fn rings_touch(a: &[Polyline], b: &[Polyline], tol: f64) -> bool {
    a.iter().any(|ra| {
        let na = ra.len();
        if na < 2 {
            return false;
        }
        (0..na).any(|i| {
            let s = (ra[i], ra[(i + 1) % na]);
            b.iter().any(|rb| {
                let nb = rb.len();
                nb >= 2
                    && (0..nb)
                        .any(|k| segment_gap(s, (rb[k], rb[(k + 1) % nb])) <= tol)
            })
        })
    })
}

/// Split a connected group when moving a later member to the keeper would
/// cross an object sewn in between that overlaps that member (or stops the
/// machine there).
fn partition_order(doc: &Document, members: &[usize], form: Form) -> Vec<Vec<usize>> {
    let mut members = members.to_vec();
    members.sort_unstable();
    members.dedup();
    if members.len() < 2 {
        return Vec::new();
    }
    let mut kept = members.clone();
    let mut removed: Vec<usize> = Vec::new();
    loop {
        if kept.len() < 2 {
            break;
        }
        let group: std::collections::HashSet<usize> = kept.iter().copied().collect();
        let keeper = kept[0];
        let mut conflict = None;
        for (pos, &m) in kept.iter().enumerate().skip(1) {
            // Every index between the keeper and `m` is in the group when
            // the group is contiguous (the usual long chain): no object is
            // being crossed.
            let between = m.saturating_sub(keeper + 1);
            if between <= pos - 1 {
                continue;
            }
            let blocked = ((keeper + 1)..m).any(|j| {
                if group.contains(&j) {
                    return false;
                }
                let Some(s) = doc.shapes.get(j) else {
                    return false;
                };
                if s.params.hidden() || s.params.kind == Some(Kind::Skip) {
                    return false;
                }
                s.params.stop == Some(true) || shapes_overlap(doc, m, j)
            });
            if blocked {
                conflict = Some(m);
                break;
            }
        }
        let Some(m) = conflict else {
            break;
        };
        kept.retain(|&i| i != m);
        removed.push(m);
    }
    let mut out = Vec::new();
    if removed.is_empty() {
        if kept.len() >= 2 {
            out.push(kept);
        }
        return out;
    }
    if kept.len() >= 2 {
        for group in connected_components(doc, &kept, form) {
            let mut group = group;
            group.sort_unstable();
            out.extend(partition_order(doc, &group, form));
        }
    }
    if removed.len() >= 2 {
        removed.sort_unstable();
        for group in connected_components(doc, &removed, form) {
            let mut group = group;
            group.sort_unstable();
            out.extend(partition_order(doc, &group, form));
        }
    }
    out
}

/// Whether the areas sewn by objects `a` and `b` overlap.
fn shapes_overlap(doc: &Document, a: usize, b: usize) -> bool {
    let ba = svg::shapes_bounds(std::slice::from_ref(&doc.shapes[a]));
    let bb = svg::shapes_bounds(std::slice::from_ref(&doc.shapes[b]));
    if !boxes_meet(&ba, &bb, 1e-6) {
        return false;
    }
    let rings = |i: usize| {
        let (rings, rule) = doc.area(i);
        boolean::normalize(&rings, rule)
    };
    let (ra, rb) = (rings(a), rings(b));
    !ra.is_empty()
        && !rb.is_empty()
        && !super::build::op(&ra, &rb, PathOp::Intersect).is_empty()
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

/// The outlines of `paths` as one: strokes touching within `tol` are
/// joined into continuous paths, keeping curves and handles. Where a
/// stroke branches the resulting path goes out along a branch and back
/// along it, as running-stitch lettering is sewn. Parts that don't touch
/// another stroke stay subpaths of their own, unchanged.
fn merge_stroke_paths(paths: &[BezPath], tol: f64) -> BezPath {
    let mut original: Vec<SubPath> = Vec::new();
    for p in paths {
        original.extend(p.iter().filter(|sp| sp.anchors.len() >= 2).cloned());
    }
    if original.len() <= 1 {
        return original;
    }

    let cuts = contact_cuts(&original, tol);
    let split: Vec<SubPath> = original
        .iter()
        .zip(&cuts)
        .map(|(sp, cuts)| {
            if cuts.iter().all(Vec::is_empty) {
                sp.clone()
            } else {
                split_subpath(sp, cuts)
            }
        })
        .collect();

    let mut nodes = NodeGrid::new(tol);
    struct Edge {
        a: usize,
        b: usize,
        c: [P; 4],
        start_h_in: P,
        end_h_out: P,
        origin: usize,
        len: f64,
    }
    let mut edges: Vec<Edge> = Vec::new();
    for (origin, sp) in split.iter().enumerate() {
        let n = sp.anchors.len();
        if n < 2 {
            continue;
        }
        let segs = if sp.closed { n } else { n - 1 };
        for a in 0..segs {
            let b = (a + 1) % n;
            let c = sp.cubic(a, b);
            let len = c[0].dist(c[1]) + c[1].dist(c[2]) + c[2].dist(c[3]);
            if len <= 1e-9 {
                continue;
            }
            let na = nodes.node_of(c[0]);
            let nb = nodes.node_of(c[3]);
            edges.push(Edge {
                a: na,
                b: nb,
                c,
                start_h_in: sp.anchors[a].h_in,
                end_h_out: sp.anchors[b].h_out,
                origin,
                len,
            });
        }
    }
    if edges.is_empty() {
        return BezPath::new();
    }
    let n_nodes = nodes.pts.len();
    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); n_nodes];
    for (k, e) in edges.iter().enumerate() {
        at_node[e.a].push(k);
        if e.b != e.a {
            at_node[e.b].push(k);
        }
    }
    let other = |k: usize, from: usize| -> usize {
        if edges[k].a == from { edges[k].b } else { edges[k].a }
    };
    // Connected components, computed once up front.
    let mut comp_id = vec![usize::MAX; n_nodes];
    let mut comp_edges: Vec<Vec<usize>> = Vec::new();
    for v0 in 0..n_nodes {
        if comp_id[v0] != usize::MAX {
            continue;
        }
        let cid = comp_edges.len();
        let mut stack = vec![v0];
        comp_id[v0] = cid;
        let mut list = Vec::new();
        while let Some(v) = stack.pop() {
            for &k in &at_node[v] {
                let u = other(k, v);
                if comp_id[u] == usize::MAX {
                    comp_id[u] = cid;
                    stack.push(u);
                }
            }
        }
        for (k, e) in edges.iter().enumerate() {
            if comp_id[e.a] == cid {
                list.push(k);
            }
        }
        comp_edges.push(list);
    }

    let mut sewn = vec![false; edges.len()];
    let mut made: Vec<(usize, SubPath)> = Vec::new();
    let append_edge = |out: &mut Vec<Anchor>, k: usize, forward: bool, tol: f64| {
        let e = &edges[k];
        let (start, end) = if forward {
            (
                Anchor { p: e.c[0], h_in: e.start_h_in, h_out: e.c[1] },
                Anchor { p: e.c[3], h_in: e.c[2], h_out: e.end_h_out },
            )
        } else {
            (
                Anchor { p: e.c[3], h_in: e.end_h_out, h_out: e.c[2] },
                Anchor { p: e.c[0], h_in: e.c[1], h_out: e.start_h_in },
            )
        };
        if let Some(last) = out.last_mut()
            && last.p.dist(start.p) <= tol
        {
            last.h_out = start.h_out + (last.p - start.p);
        } else {
            out.push(start);
        }
        out.push(end);
    };

    for (cid, comp) in comp_edges.iter().enumerate() {
        if comp.is_empty() {
            continue;
        }
        let key = *comp.iter().min().unwrap();
        let origin = edges[comp[0]].origin;
        if comp.iter().all(|&k| edges[k].origin == origin) {
            // An untouched part (or one with no contact with another part):
            // keep it exactly as it was, in its own direction.
            made.push((key, split[origin].clone()));
            continue;
        }
        let max_x = |v: usize| nodes.pts[v].x;
        let start = comp
            .iter()
            .flat_map(|&k| [edges[k].a, edges[k].b])
            .filter(|&v| at_node[v].iter().filter(|&&j| !sewn[j]).count() % 2 == 1)
            .min_by(|&a, &b| max_x(a).total_cmp(&max_x(b)))
            .unwrap_or(edges[comp[0]].a);
        let mut cur = start;
        let mut path: Vec<Anchor> = Vec::new();
        loop {
            let free: Vec<usize> = at_node[cur]
                .iter()
                .copied()
                .filter(|&k| !sewn[k] && comp_id[edges[k].a] == cid)
                .collect();
            if !free.is_empty() {
                let dead = |k: usize| {
                    let v = other(k, cur);
                    v != cur && at_node[v].iter().all(|&j| j == k || sewn[j])
                };
                let k = free
                    .iter()
                    .copied()
                    .filter(|&k| dead(k))
                    .min_by(|&a, &b| edges[a].len.total_cmp(&edges[b].len))
                    .unwrap_or(free[0]);
                let forward = edges[k].a == cur;
                append_edge(&mut path, k, forward, tol);
                sewn[k] = true;
                cur = other(k, cur);
                continue;
            }
            if comp.iter().all(|&k| sewn[k]) {
                break;
            }
            // Stuck at a branch end: sew back along used pieces to the
            // nearest node that still has an unsewn piece.
            let mut dist: HashMap<usize, f64> = HashMap::new();
            let mut came: HashMap<usize, (usize, usize)> = HashMap::new();
            let mut done: std::collections::HashSet<usize> = std::collections::HashSet::new();
            let mut heap = std::collections::BinaryHeap::new();
            dist.insert(cur, 0.0);
            heap.push(std::cmp::Reverse((0.0f64.to_bits(), cur)));
            let mut target = None;
            while let Some(std::cmp::Reverse((_, v))) = heap.pop() {
                if !done.insert(v) {
                    continue;
                }
                if at_node[v].iter().any(|&k| !sewn[k] && comp_id[edges[k].a] == cid) {
                    target = Some(v);
                    break;
                }
                let dv = dist[&v];
                for &k in &at_node[v] {
                    if comp_id[edges[k].a] != cid {
                        continue;
                    }
                    let u = other(k, v);
                    let nd = dv + edges[k].len;
                    if nd < *dist.get(&u).unwrap_or(&f64::INFINITY) {
                        dist.insert(u, nd);
                        came.insert(u, (k, v));
                        heap.push(std::cmp::Reverse((nd.to_bits(), u)));
                    }
                }
            }
            let Some(t) = target else { break };
            let mut back = Vec::new();
            let mut v = t;
            while let Some(&(k, from)) = came.get(&v) {
                back.push((k, from));
                v = from;
            }
            for (k, from) in back.into_iter().rev() {
                let forward = edges[k].a == from;
                append_edge(&mut path, k, forward, tol);
            }
            cur = t;
        }
        let mut closed = false;
        if path.len() >= 3
            && let (Some(first), Some(last)) = (path.first().copied(), path.last().copied())
            && first.p.dist(last.p) <= tol
        {
            path[0].h_in = last.h_in + (path[0].p - last.p);
            path.pop();
            closed = true;
        }
        if path.len() < 2 {
            continue;
        }
        made.push((key, SubPath { anchors: path, closed }));
    }
    made.sort_by_key(|(k, _)| *k);
    made.into_iter().map(|(_, sp)| sp).collect()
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

struct SegInfo {
    sp: usize,
    seg: usize,
    c: [P; 4],
    lo: P,
    hi: P,
}

fn cubic_bounds(c: &[P; 4]) -> Bounds {
    let mut b = Bounds::empty();
    for &p in c {
        b.add(p);
    }
    b
}

fn contact_cuts(orig: &[SubPath], tol: f64) -> Vec<Vec<Vec<f64>>> {
    let mut cuts: Vec<Vec<Vec<f64>>> = orig
        .iter()
        .map(|sp| {
            let n = sp.anchors.len();
            let segs = if sp.closed { n } else { n.saturating_sub(1) };
            vec![Vec::new(); segs]
        })
        .collect();
    let mut segs: Vec<SegInfo> = Vec::new();
    let mut anchors: Vec<P> = Vec::new();
    for (si, sp) in orig.iter().enumerate() {
        let n = sp.anchors.len();
        if n < 2 {
            continue;
        }
        anchors.extend(sp.anchors.iter().map(|a| a.p));
        let count = if sp.closed { n } else { n - 1 };
        for seg in 0..count {
            let b = (seg + 1) % n;
            let c = sp.cubic(seg, b);
            let bounds = cubic_bounds(&c);
            segs.push(SegInfo {
                sp: si,
                seg,
                c,
                lo: bounds.min,
                hi: bounds.max,
            });
        }
    }
    // Anchors lying on the interior of a segment (a corner touching a line,
    // or the end of a branch curve touching another curve).
    let mut seg_order: Vec<usize> = (0..segs.len()).collect();
    seg_order.sort_by(|&a, &b| segs[a].lo.x.total_cmp(&segs[b].lo.x));
    anchors.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    for q in anchors {
        while next < seg_order.len() && segs[seg_order[next]].lo.x - tol <= q.x {
            active.push(seg_order[next]);
            next += 1;
        }
        active.retain(|&k| segs[k].hi.x + tol >= q.x);
        for &k in &active {
            let s = &segs[k];
            if q.y < s.lo.y - tol || q.y > s.hi.y + tol {
                continue;
            }
            let (t, dist, _) = nearest_on_cubic(&s.c, q);
            if dist <= tol && t > 1e-5 && t < 1.0 - 1e-5 {
                cuts[s.sp][s.seg].push(t);
            }
        }
    }
    // Interior crossings between two segments (straight lines exactly;
    // curves by a sampled chord pass refined on each cubic).
    let mut active: Vec<usize> = Vec::new();
    for &k in &seg_order {
        let s = &segs[k];
        active.retain(|&h| segs[h].hi.x + tol >= s.lo.x);
        for &h in &active {
            if h == k || (segs[h].sp == s.sp && segs[h].seg == s.seg) {
                continue;
            }
            let o = &segs[h];
            if s.lo.y > o.hi.y + tol || o.lo.y > s.hi.y + tol {
                continue;
            }
            for (ta, tb) in curve_crossings(&s.c, &o.c, tol) {
                if ta > 1e-5 && ta < 1.0 - 1e-5 {
                    cuts[s.sp][s.seg].push(ta);
                }
                if tb > 1e-5 && tb < 1.0 - 1e-5 {
                    cuts[o.sp][o.seg].push(tb);
                }
            }
        }
        active.push(k);
    }
    cuts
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
            if p1.dist(p2) <= tol * 0.5 && t1 > 1e-5 && t1 < 1.0 - 1e-5 && t2 > 1e-5 && t2 < 1.0 - 1e-5 {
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

fn split_subpath(sp: &SubPath, cuts: &[Vec<f64>]) -> SubPath {
    let n = sp.anchors.len();
    let closed = sp.closed;
    let segs = if closed { n } else { n - 1 };
    let mut pieces: Vec<Vec<[P; 4]>> = Vec::with_capacity(segs);
    for s in 0..segs {
        let b = (s + 1) % n;
        let c = sp.cubic(s, b);
        let mut ts: Vec<f64> = cuts
            .get(s)
            .into_iter()
            .flatten()
            .copied()
            .filter(|t| *t > 1e-5 && *t < 1.0 - 1e-5)
            .collect();
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        let mut seg_pieces: Vec<[P; 4]> = Vec::new();
        if straight_cubic(&c) {
            let mut prev = c[0];
            for t in ts {
                let p = crate::bezier::cubic_at(&c, t);
                seg_pieces.push([prev, prev, p, p]);
                prev = p;
            }
            seg_pieces.push([prev, prev, c[3], c[3]]);
        } else {
            let mut rem = c;
            let mut done = 0.0;
            for t in ts {
                if t <= done + 1e-6 || done >= 1.0 {
                    continue;
                }
                let local = ((t - done) / (1.0 - done)).clamp(0.0, 1.0);
                if local <= 1e-5 || local >= 1.0 - 1e-5 {
                    continue;
                }
                let (left, right) = crate::bezier::split_cubic(&rem, local);
                seg_pieces.push(left);
                rem = right;
                done = t;
            }
            seg_pieces.push(rem);
        }
        pieces.push(seg_pieces);
    }
    let mut out: Vec<Anchor> = Vec::new();
    let last_idx = if closed { 0 } else { n - 1 };
    for (s, seg_pieces) in pieces.iter().enumerate() {
        for (k, piece) in seg_pieces.iter().enumerate() {
            if out.is_empty() {
                out.push(Anchor {
                    p: piece[0],
                    h_in: sp.anchors[0].h_in,
                    h_out: piece[1],
                });
            } else if let Some(last) = out.last_mut()
                && last.p.dist(piece[0]) <= 1e-6
            {
                last.h_out = piece[1] + (last.p - piece[0]);
            } else {
                out.push(Anchor {
                    p: piece[0],
                    h_in: piece[0],
                    h_out: piece[1],
                });
            }
            let last_piece = s + 1 == segs && k + 1 == seg_pieces.len();
            if last_piece {
                if closed && out[0].p.dist(piece[3]) <= 1e-6 {
                    out[0].h_in = piece[2] + (out[0].p - piece[3]);
                } else {
                    out.push(Anchor {
                        p: piece[3],
                        h_in: piece[2],
                        h_out: sp.anchors[last_idx].h_out,
                    });
                }
            } else {
                out.push(Anchor {
                    p: piece[3],
                    h_in: piece[2],
                    h_out: piece[3],
                });
            }
        }
    }
    SubPath { anchors: out, closed }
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
        assert_eq!(d.merge_problem(&[ia, ib]), Some(MergeProblem::InvalidSelection));
        assert_eq!(d.shapes.iter().filter(|s| s.id == "a" || s.id == "b").count(), 2);
        let saved = d.to_svg().unwrap();
        assert!(saved.contains("href=\"#b_run\"") || saved.contains("href=\"#b\""), "{saved}");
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
        assert_eq!(d.merge_problem(&[0, 1]), Some(MergeProblem::NotTouching));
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
    fn moving_a_segment_before_an_overlapping_object_is_refused() {
        let mut d = doc(
            &(line("stem", "M10 10 L10 50", "#cc0000")
                + r##"<rect id="leaf" x="0" y="20" width="30" height="20" fill="#00aa00"/>"##
                + &line("vein", "M10 30 L30 30", "#cc0000")),
        );
        assert!(d.merge_runs(&[0, 2]).is_err());
        assert_eq!(d.shapes.len(), 3);
        assert_eq!(d.shapes[1].id, "leaf");
        assert_eq!(d.shapes[2].id, "vein");
        // With no overlapping object between them, they merge.
        let mut d = doc(
            &(line("stem", "M10 10 L10 50", "#cc0000")
                + r##"<rect id="leaf" x="0" y="50" width="30" height="10" fill="#00aa00"/>"##
                + &line("vein", "M10 30 L30 30", "#cc0000")),
        );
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
        let mut d = doc(&(line("a", "M10 10 L50 10", "#cc0000")
            + &line("b", "M30 10 L30 40", "#cc0000")));
        d.merge_runs(&[0, 1]).unwrap();
        let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
            panic!("still a stroke");
        };
        assert_eq!(lines.len(), 1);
        assert_eq!(d.plan().trim_count(), 0);
        // Two straight lines crossing with no point at the crossing.
        let mut d = doc(&(line("a", "M10 10 L50 50", "#cc0000")
            + &line("b", "M10 50 L50 10", "#cc0000")));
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
        assert!(path.iter().flat_map(|sp| &sp.anchors).any(|a| a.has_handles()));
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
            body.push_str(&line(&format!("l{k}"), &format!("M{x:.1} 10 L{x2:.1} 10"), "#cc0000"));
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
}

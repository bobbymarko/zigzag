//! Layout edits: move, scale, rotate, mirror, duplicate and copy/paste.
//!
//! Every edit is written into the SVG as a `transform` on the element itself,
//! so the file stays clean artwork that Illustrator opens as you'd expect.

use super::{Document, xml_escape};
use crate::geom::{Affine, IDENTITY, P, affine_apply, affine_inv, affine_mul, translation};
use crate::params::Kind;
use crate::svg::{self, Geometry, PX_TO_UNITS, Part};
use anyhow::{Context, Result, anyhow};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Copied groups, rebuilt on paste: each node holds fragments and subgroups
/// in first-seen order.
#[derive(Default)]
struct GroupTree {
    id: String,
    items: Vec<TreeItem>,
    group_positions: HashMap<String, usize>,
}

enum TreeItem {
    Fragment(usize),
    Group(GroupTree),
}

impl GroupTree {
    fn insert(&mut self, chain: &[String], k: usize) {
        let Some((first, rest)) = chain.split_first() else {
            self.items.push(TreeItem::Fragment(k));
            return;
        };
        let pos = self.group_positions.get(first).copied().unwrap_or_else(|| {
            let pos = self.items.len();
            self.group_positions.insert(first.clone(), pos);
            self.items.push(TreeItem::Group(GroupTree {
                id: first.clone(),
                ..Default::default()
            }));
            pos
        });
        if let TreeItem::Group(g) = &mut self.items[pos] {
            g.insert(rest, k);
        }
    }

    /// Write the groups and what's in them; `names` are the copied groups'
    /// names, which the new groups keep.
    fn emit(
        &self,
        pieces: &[String],
        ids: &mut super::CopyIds,
        names: &HashMap<String, String>,
        out: &mut String,
    ) {
        for it in &self.items {
            match it {
                TreeItem::Fragment(k) => out.push_str(&pieces[*k]),
                TreeItem::Group(g) => {
                    // Same name, no settings (the objects carry their own).
                    let words = svg::name_words(&g.id);
                    let base = if words.is_empty() {
                        "group".to_string()
                    } else {
                        words.join("_")
                    };
                    let id = ids.fresh(&base);
                    match names.get(&g.id) {
                        Some(name) => out.push_str(&format!(
                            "<g id=\"{}\" {}=\"{}\">\n",
                            xml_escape(&id),
                            super::GROUP_NAME_ATTR,
                            xml_escape(name)
                        )),
                        None => out.push_str(&format!("<g id=\"{}\">\n", xml_escape(&id))),
                    }
                    g.emit(pieces, ids, names, out);
                    out.push_str("</g>\n");
                }
            }
        }
    }
}

/// A copied element, ready to paste into this or another document.
#[derive(Clone, Debug)]
pub struct Fragment {
    pub id: String,
    xml: String,
    /// Where the id's value sits in `xml`.
    id_range: Range<usize>,
    /// The element's parent coordinate system → px.
    parent_px: Affine,
    /// The source document's hoop offset (px are relative to it).
    offset: P,
    /// A complete imported stitch file needs the same shortest stitch in
    /// a new document as when opened, or short needle movements disappear.
    machine_min_stitch_mm: Option<f64>,
    // Inline stitches travel in the XML. Only retain their live swatch
    // link when the destination actually has the same definition.
    pattern: Option<std::sync::Arc<super::patterns::Pattern>>,
    /// The object's name (it may come from a parent group that isn't copied).
    label: String,
    /// Groups it sits in that were copied whole, outermost first; pasting
    /// rebuilds them so a copied group stays a group.
    groups: Vec<String>,
    /// Those groups' names (see `Document::group_name`), so they go with
    /// them into whichever document they're pasted in.
    group_names: HashMap<String, String>,
    /// For text on a path or an arc: the id of its baseline, the path
    /// that `xml` then begins with. Pasted, it's given one of its own.
    arc: Option<String>,
    /// The pictures its photos are of, by the ids they have in the
    /// document it was copied from: pasted into another, they go with it
    /// (or are the same pictures, if that one has them already).
    pictures: Vec<(String, super::references::ReferenceSource)>,
    /// What it took from the groups it was in (a fill, a font).
    inherits: std::sync::Arc<std::collections::BTreeMap<&'static str, String>>,
    /// The namespaces its attributes are in (Inkscape's, say), by prefix.
    namespaces: Vec<(String, String)>,
    /// The gradients and such it refers to.
    defs: Vec<std::sync::Arc<super::carry::Def>>,
}

/// ` xmlns:prefix="uri"` for each of `names`.
pub(super) fn xmlns<'a>(names: impl IntoIterator<Item = &'a (String, String)>) -> String {
    names
        .into_iter()
        .map(|(p, u)| format!(" xmlns:{p}=\"{}\"", xml_escape(u)))
        .collect()
}

impl Fragment {
    /// Whether it's one element of its own: not in a group that was copied
    /// whole, and not text with its baseline. (Such a one can be put into a
    /// group as it is, see `Document::regroup`.)
    pub fn alone(&self) -> bool {
        self.groups.is_empty() && self.arc.is_none()
    }
}

pub(super) fn fmt_matrix(m: Affine) -> String {
    let f = |v: f64| {
        let s = format!("{:.6}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".to_string()
        } else {
            s.to_string()
        }
    };
    format!(
        "matrix({} {} {} {} {} {})",
        f(m[0]),
        f(m[1]),
        f(m[2]),
        f(m[3]),
        f(m[4]),
        f(m[5])
    )
}

pub(super) fn parse_transform(v: &str) -> Affine {
    match v.parse::<svgtypes::Transform>() {
        Ok(t) => [t.a, t.b, t.c, t.d, t.e, t.f],
        Err(_) => IDENTITY,
    }
}

/// Fill angle after the linear part of `m`, normalized to (-90, 90].
/// Move a shape's points by `m`; a stroke's width scales with it.
fn transform_geometry(g: &mut Geometry, m: Affine) {
    let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
    match g {
        Geometry::Fill { rings, .. } => rings
            .iter_mut()
            .flatten()
            .for_each(|p| *p = affine_apply(m, *p)),
        Geometry::Stroke { lines, width } => {
            lines
                .iter_mut()
                .flat_map(|(l, _)| l)
                .for_each(|p| *p = affine_apply(m, *p));
            *width *= scale;
        }
    }
}

pub(super) fn turned_angle(deg: f64, m: Affine) -> f64 {
    let (s, c) = deg.to_radians().sin_cos();
    let d = affine_apply([m[0], m[1], m[2], m[3], 0.0, 0.0], P::new(c, s));
    let mut a = d.y.atan2(d.x).to_degrees();
    while a > 90.0 {
        a -= 180.0;
    }
    while a <= -90.0 {
        a += 180.0;
    }
    (a * 10.0).round() / 10.0
}

impl Document {
    /// px → design units (0.1 mm, hoop-centered).
    fn px_to_units(&self) -> Affine {
        [
            PX_TO_UNITS,
            0.0,
            0.0,
            PX_TO_UNITS,
            -self.offset.x,
            -self.offset.y,
        ]
    }

    /// Absolute px transform of each element's parent, measured with probe
    /// paths inserted next to the elements (so usvg resolves everything).
    /// `by_id`: the elements of `self.xml`, parsed ([`super::elements_by_id`]).
    pub(super) fn parent_transforms(
        &self,
        by_id: &HashMap<&str, roxmltree::Node>,
        ids: &[String],
    ) -> Result<HashMap<String, Affine>> {
        let mut inserts = Vec::with_capacity(ids.len());
        for (k, id) in ids.iter().enumerate() {
            let n = by_id
                .get(id.as_str())
                .ok_or_else(|| anyhow!("element {id} not found"))?;
            let at = n.range().start;
            inserts.push((
                at..at,
                super::transform_probe(&format!("tl-probe-{k}")),
            ));
        }
        let probe = super::apply_edits(&self.xml, inserts);
        let tree = svg::parse_tree(probe.as_bytes())?;
        // node_by_id walks the whole tree per lookup. A machine file
        // can have thousands of runs, each with its own probe.
        fn collect(group: &usvg::Group, probes: &mut [Option<usvg::Transform>]) {
            for node in group.children() {
                if let Some(slot) = node.id().strip_prefix("tl-probe-")
                    .and_then(|k| k.parse::<usize>().ok())
                    .and_then(|k| probes.get_mut(k))
                {
                    *slot = Some(node.abs_transform());
                }
                if let usvg::Node::Group(g) = node {
                    collect(g, probes);
                }
            }
        }
        let mut probes = vec![None; ids.len()];
        collect(tree.root(), &mut probes);
        let mut out = HashMap::with_capacity(ids.len());
        for (id, probe) in ids.iter().zip(probes) {
            let t = probe.ok_or_else(|| anyhow!("{id} isn't drawn (hidden?)"))?;
            out.insert(
                id.clone(),
                [
                    t.sx as f64,
                    t.ky as f64,
                    t.kx as f64,
                    t.sy as f64,
                    t.tx as f64,
                    t.ty as f64,
                ],
            );
        }
        Ok(out)
    }

    /// The elements the shapes at `indices` are drawn by. (An arrowhead,
    /// an SVG marker, has none: it goes where its line goes.)
    pub(super) fn element_ids(&self, indices: &[usize]) -> Vec<String> {
        let mut seen = HashSet::new();
        indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.id.clone())
            .filter(|id| !id.is_empty() && seen.insert(id.clone()))
            .collect()
    }

    /// Transform shapes by `m` (in design units). Fill angles turn with them.
    /// Both parts of an element (fill and outline) move together.
    pub fn transform(&mut self, indices: &[usize], m: Affine) -> Result<()> {
        if m == IDENTITY || indices.is_empty() {
            return Ok(());
        }
        let mut expanded = indices.to_vec();
        self.expand_traces(&mut expanded);
        let indices = &expanded;
        affine_inv(m).ok_or_else(|| anyhow!("that would flatten the object to nothing"))?;
        let uids: HashSet<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let idx: Vec<usize> = self
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| uids.contains(&s.uid))
            .map(|(i, _)| i)
            .collect();
        let ids = self.element_ids(&idx);
        let affected: HashSet<&str> = ids.iter().map(String::as_str).collect();
        // The whole design moved: hand-drawn thread routes go with it. (One
        // object moved alone keeps its route where it is, its ends following.)
        let whole = self.shapes.iter().all(|s| affected.contains(s.id.as_str()));
        // Every part of a moved element turns its fill angle.
        let angles: Vec<(usize, f64)> = self
            .shapes
            .iter()
            .filter(|s| affected.contains(s.id.as_str()))
            .filter(|s| {
                matches!(s.geometry, Geometry::Fill { .. })
                    && s.params.kind.unwrap_or(Kind::Fill) == Kind::Fill
            })
            .map(|s| (s.uid, s.params.fill_angle()))
            .collect();
        // And its gradient, which goes across the rows: an angle is the
        // same half a turn on, but the gradient would be from the other side.
        let gradients: Vec<(usize, P)> = self
            .shapes
            .iter()
            .filter(|s| affected.contains(s.id.as_str()) && s.params.gradient().is_some())
            .map(|s| (s.uid, s.params.rows_way().perp()))
            .collect();
        // A flat or an oval brush turns with its line, which keeps its widths.
        let nibs: HashMap<usize, (f64, f64)> = self
            .shapes
            .iter()
            .filter(|s| affected.contains(s.id.as_str()))
            .filter_map(|s| {
                let held = s.params.satin_brush?.axis()?;
                Some((s.uid, (held, held + s.params.satin_brush_turn.unwrap_or(0.0))))
            })
            .collect();
        // A satin moved off an open line is on its left or right (see
        // `Params::satin_position`): mirrored, the line runs the other way,
        // so the side it keeps is the other number. (A closed line's is
        // inside or out, which a mirror doesn't change.)
        let mirrored = m[0] * m[3] - m[1] * m[2] < 0.0;
        let flipped: HashSet<usize> = if mirrored {
            self.shapes
                .iter()
                .filter(|s| affected.contains(s.id.as_str()) && s.params.satin_position.is_some())
                .filter(|s| matches!(&s.geometry, Geometry::Stroke { lines, .. } if lines.iter().any(|(_, c)| !c)))
                .map(|s| s.uid)
                .collect()
        } else {
            HashSet::new()
        };
        // A direction line drawn across a fill turns and stretches with it.
        // (It's kept from the element's own origin, which moves with it:
        // only the turn and the stretch are the line's to follow.)
        let lines: Vec<(usize, Vec<crate::params::LinePoint>)> = self
            .shapes
            .iter()
            .filter(|s| affected.contains(s.id.as_str()))
            .filter_map(|s| Some((s.uid, s.params.guide.clone()?)))
            .collect();
        // (And what a contour's circles go round.)
        let middles: Vec<(usize, (f64, f64))> = self
            .shapes
            .iter()
            .filter(|s| affected.contains(s.id.as_str()))
            .filter_map(|s| Some((s.uid, s.params.middle?)))
            .collect();
        // A path with live corners that's stretched (scaled unevenly) keeps
        // its corners round, as a rounded rectangle does in Illustrator and
        // VectorCraft: once its element is stretched like any other, its
        // outline's corners are cut again (below), rather than left as the
        // squashed rounds the stretch made of them.
        let stretched = self.stretched_corners(&idx, m);
        let u = self.px_to_units();
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let ids = self.layout_ids(&idx);
        let parents = self.parent_transforms(&by_id, &ids)?;
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for id in &ids {
            let n = by_id[id.as_str()];
            let up = affine_mul(u, parents[id]);
            let w = affine_mul(
                affine_inv(up).ok_or_else(|| anyhow!("{id} has a degenerate transform"))?,
                affine_mul(m, up),
            );
            match n.attributes().find(|a| a.name() == "transform") {
                Some(a) => edits.push((
                    a.range_value(),
                    fmt_matrix(affine_mul(w, parse_transform(a.value()))),
                )),
                None => {
                    let at = n.range().start
                        + 1
                        + n.tag_name().name().len()
                        + super::root_prefix_len(&self.xml, n.range().start);
                    edits.push((at..at, format!(" transform=\"{}\"", fmt_matrix(w))));
                }
            }
        }
        drop(by_id);
        drop(doc);
        self.xml = super::apply_edits(&self.xml, edits);
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        let angles: HashMap<usize, f64> = angles.into_iter().collect();
        for s in &mut self.shapes {
            // A hand-drawn thread route is in mm from the hoop centre: it
            // follows the design, rounded to 0.1 mm as `set_object` writes it.
            // (A point's handles are reaches from it: turned and scaled, not moved.)
            if let (true, Some(via)) = (whole, s.params.via.as_mut()) {
                let mm = |m: [f64; 6], (x, y): (f64, f64)| {
                    let q = affine_apply(m, P::new(x * 10.0, y * 10.0));
                    (q.x.round() / 10.0, q.y.round() / 10.0)
                };
                let turn = [m[0], m[1], m[2], m[3], 0.0, 0.0];
                for p in via.iter_mut() {
                    (p.x, p.y) = mm(m, (p.x, p.y));
                    p.h_in = mm(turn, p.h_in);
                    p.h_out = mm(turn, p.h_out);
                }
            }
            if flipped.contains(&s.uid) {
                s.params.satin_position = s.params.satin_position.map(|v| 100.0 - v);
            }
            if let Some(&(held, at)) = nibs.get(&s.uid) {
                let turn = (turned_angle(at, m) - held).rem_euclid(180.0);
                let turn = if turn > 90.0 { turn - 180.0 } else { turn };
                let was = s.params.satin_brush_turn.unwrap_or(0.0);
                // (0 is kept where there was one: a group's may differ.)
                if (turn - was).abs() > 0.05 {
                    s.params.satin_brush_turn = Some(turn);
                }
            }
            if let Some(&a) = angles.get(&s.uid) {
                // The underlay's angle is relative to the top rows (or guide).
                // A reflection reverses that turn, even if the top holds still.
                if mirrored {
                    s.params.underlay_angle = s.params.underlay_angle.map(|v| -v);
                }
                let b = turned_angle(a, m);
                // Angles wrap at a half turn. Keep a one-sided feather
                // on the same physical end when that reverses the axis.
                // A drawn guide already carries its own direction.
                if s.params.guide.is_none() && s.params.feather_side.is_some() {
                    use crate::stitch::fill::FeatherSide;
                    let (y, x) = a.to_radians().sin_cos();
                    let axis = P::new(m[0] * x + m[2] * y, m[1] * x + m[3] * y);
                    if axis.dot(P::new(b.to_radians().cos(), b.to_radians().sin())) < 0.0 {
                        s.params.feather_side = s.params.feather_side.map(|side| match side {
                            FeatherSide::Start => FeatherSide::End,
                            FeatherSide::End => FeatherSide::Start,
                            FeatherSide::Both => FeatherSide::Both,
                        });
                    }
                }
                if (b - a).abs() > 0.05 {
                    s.params.angle = Some(b);
                }
            }
        }
        for (uid, (x, y)) in middles {
            if let Some(s) = self.shapes.iter_mut().find(|s| s.uid == uid) {
                let q = affine_apply([m[0], m[1], m[2], m[3], 0.0, 0.0], P::new(x, y));
                s.params.middle = Some(((q.x * 100.0).round() / 100.0, (q.y * 100.0).round() / 100.0));
            }
        }
        for (uid, line) in lines {
            if let Some(s) = self.shapes.iter_mut().find(|s| s.uid == uid) {
                let turn = [m[0], m[1], m[2], m[3], 0.0, 0.0];
                let round = |v: f64| (v * 100.0).round() / 100.0;
                let turned = |(x, y): (f64, f64)| {
                    let q = affine_apply(turn, P::new(x, y));
                    (round(q.x), round(q.y))
                };
                s.params.guide = Some(
                    line.iter()
                        .map(|q| {
                            let (x, y) = turned((q.x, q.y));
                            crate::params::LinePoint {
                                x,
                                y,
                                h_in: turned(q.h_in),
                                h_out: turned(q.h_out),
                            }
                        })
                        .collect(),
                );
            }
        }
        for (uid, across) in gradients {
            if let Some(s) = self.shapes.iter_mut().find(|s| s.uid == uid) {
                let now = affine_apply([m[0], m[1], m[2], m[3], 0.0, 0.0], across);
                if now.dot(s.params.rows_way().perp()) < 0.0 {
                    s.params.reverse_gradient();
                }
            }
        }
        // Stitches edited by hand turn and stretch with their object (they're
        // kept from its origin, as a direction line is). Live BX lettering is
        // already laid out with the text element's new `abs_transform()` by
        // `import()` above, so only transform stored stitches when the shape is
        // not live BX lettering (hand-edited shapes, or BX text whose font is
        // not installed locally).
        if (m[0], m[1], m[2], m[3]) != (1.0, 0.0, 0.0, 1.0) {
            let live_bx: Vec<bool> = (0..self.shapes.len())
                .map(|i| {
                    affected.contains(self.shapes[i].id.as_str())
                        && self.shapes[i].stitches.is_some()
                        && self.is_lettering(i)
                        && self
                            .lettering(i)
                            .is_some_and(|t| crate::formats::bx::is_stitch_font(&t.font))
                })
                .collect();
            for (i, s) in self.shapes.iter_mut().enumerate() {
                if affected.contains(s.id.as_str())
                    && !live_bx[i]
                    && let Some(edited) = &s.stitches
                {
                    s.stitches = edited.turned([m[0], m[1], m[2], m[3]]);
                }
            }
        }
        for (uid, live) in stretched {
            if let Some(i) = self.shapes.iter().position(|s| s.uid == uid) {
                self.set_live_corners(i, &live)?;
            }
        }
        // Lettering scaled: its new size in its settings (its letter height
        // what it's drawn at), not its transform.
        for uid in uids {
            if let Some(i) = self.shapes.iter().position(|s| s.uid == uid) {
                self.fold_lettering_scale(i)?;
            }
        }
        Ok(())
    }

    /// Move geometry only (no SVG edit): a cheap live preview while dragging.
    pub fn preview_transform(&mut self, indices: &[usize], m: Affine) {
        let ids: HashSet<String> = self.element_ids(indices).into_iter().collect();
        for s in self.shapes.iter_mut().filter(|s| ids.contains(&s.id)) {
            transform_geometry(&mut s.geometry, m);
            if let Some(g) = &mut s.satin_guides {
                g.transform(m);
            }
        }
    }

    /// [`Self::preview_transform`] for a gesture in progress, frame after
    /// frame: the moved shapes' geometry is taken from `base` (the document
    /// as it was when the gesture began) and transformed by `m`; nothing
    /// else is touched or cloned. `self` must be `base` as left by an
    /// earlier call (or `base` itself); otherwise it becomes one.
    pub fn preview_transform_from(&mut self, base: &Document, indices: &[usize], m: Affine) {
        let same = self.shapes.len() == base.shapes.len()
            && self
                .shapes
                .iter()
                .zip(&base.shapes)
                .all(|(a, b)| a.uid == b.uid && a.id == b.id);
        if !same {
            *self = base.clone();
            self.preview_transform(indices, m);
            return;
        }
        let ids: HashSet<String> = base.element_ids(indices).into_iter().collect();
        let parts = base
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| ids.contains(&s.id).then_some(i));
        self.preview_parts_from(base, parts, m);
    }

    /// Like preview_transform_from, with the complete list of moving
    /// parts (including outlines) already resolved when the drag began.
    pub fn preview_parts_from(
        &mut self,
        base: &Document,
        parts: impl IntoIterator<Item = usize>,
        m: Affine,
    ) {
        for i in parts {
            let s = &mut self.shapes[i];
            let b = &base.shapes[i];
            s.geometry.clone_from(&b.geometry);
            s.satin_guides.clone_from(&b.satin_guides);
            transform_geometry(&mut s.geometry, m);
            if let Some(g) = &mut s.satin_guides {
                g.transform(m);
            }
        }
    }

    /// Copy elements (with everything needed to paste them elsewhere).
    pub fn copy(&mut self, indices: &[usize]) -> Result<Vec<Fragment>> {
        let mut expanded = indices.to_vec();
        self.expand_traces(&mut expanded);
        let indices = &expanded;
        let uids: HashSet<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let idx: Vec<usize> = self
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| uids.contains(&s.uid))
            .map(|(i, _)| i)
            .collect();
        let ids = self.layout_ids(&idx);
        if ids.is_empty() && !idx.is_empty() {
            return Err(anyhow!("an arrowhead is part of its line: copy the line"));
        }
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let parents = self.parent_transforms(&by_id, &ids)?;
        let css = super::carry::css_of(&doc);
        let mut source = super::carry::Source::new(&self.xml, &doc, &css);
        // A group is copied whole unless one of its members stays behind.
        // Look up labels and groups once, even when every run is selected.
        let mut by_shape = HashMap::new();
        let mut partial = HashSet::new();
        for (i, s) in self.shapes.iter().enumerate() {
            if let Some(id) = self.trace_id(i) {
                by_shape.entry(id).or_insert(s);
            }
            by_shape.entry(s.id.as_str()).or_insert(s);
            if !uids.contains(&s.uid) {
                partial.extend(s.groups.iter());
            }
        }
        let machine_min_stitch_mm = (idx.len() == self.shapes.len()
            && self.settings.min_stitch_mm < super::DEFAULT_MIN_STITCH_MM
            && self.shapes.iter().all(|s| {
                s.params.kind == Some(Kind::Manual) && self.originals.contains_key(&s.id)
            }))
            .then_some(self.settings.min_stitch_mm);
        let mut patterns = HashMap::new();
        let pictures = super::references::photo_pictures(&doc, &self.references);
        let mut out = Vec::new();
        for id in ids {
            let n = by_id[id.as_str()];
            let r = n.range();
            // Text on a path or an arc: its baseline, the path just before
            // it, goes with it. (Left behind, the copy would be on the
            // original's: not text on a path to edit, and moved with it.)
            let arc = (n.tag_name().name() == "text")
                .then(|| n.prev_sibling_element())
                .flatten()
                .filter(|p| p.tag_name().name() == "path")
                .and_then(|p| {
                    let id = p.attribute("id").filter(|i| i.starts_with("tl-arc-"))?;
                    Some((id.to_string(), p.range().start))
                });
            let start = arc.as_ref().map_or(r.start, |a| a.1);
            let own = source.carry(start, n).expect("has id");
            let shape = by_shape[id.as_str()];
            let groups: Vec<_> = shape.groups.iter()
                .take_while(|g| **g != id)
                .filter(|g| !partial.contains(*g))
                .cloned()
                .collect();
            let pattern = shape.params.pattern_id.and_then(|id| {
                if id < 100 { return None; }
                let entry = patterns.entry(id).or_insert_with(|| {
                    self.pattern(id).cloned().map(std::sync::Arc::new)
                });
                entry.clone()
            });
            out.push(Fragment {
                pattern,
                pictures: super::references::pictures_in(&own.xml)
                    .into_iter()
                    .filter_map(|p| Some((p.clone(), pictures.get(&p)?.clone())))
                    .collect(),
                xml: own.xml,
                id_range: own.id_range,
                inherits: own.inherits,
                namespaces: own.namespaces,
                defs: own.defs,
                arc: arc.map(|a| a.0),
                parent_px: parents[&id],
                offset: self.offset,
                machine_min_stitch_mm,
                label: shape.label.clone(),
                group_names: groups
                    .iter()
                    .filter_map(|g| Some((g.clone(), self.group_names.get(g)?.clone())))
                    .collect(),
                groups,
                id,
            });
        }
        Ok(out)
    }

    /// Copied elements as a standalone SVG for the system clipboard. Other
    /// apps can paste it, and without text there the OS sends no paste.
    pub fn fragments_svg(&self, fragments: &[Fragment]) -> String {
        use std::fmt::Write;
        let mut ns = String::new();
        if let Ok(doc) = crate::svg::parse_xml(&self.xml) {
            for n in doc.root_element().namespaces() {
                match n.name() {
                    Some("xml") => {}
                    Some(p) => _ = write!(ns, " xmlns:{p}=\"{}\"", n.uri()),
                    None => _ = write!(ns, " xmlns=\"{}\"", n.uri()),
                }
            }
        }
        if !ns.contains(" xmlns=") {
            ns.insert_str(0, " xmlns=\"http://www.w3.org/2000/svg\"");
        }
        let mut out = format!("<svg{ns}>\n");
        let more = |names: &[(String, String)]| {
            xmlns(names.iter().filter(|(p, _)| !ns.contains(&format!(" xmlns:{p}="))))
        };
        let mut had = HashSet::new();
        for d in fragments.iter().flat_map(|f| &f.defs).filter(|d| had.insert(&d.id)) {
            let _ = writeln!(out, "<defs{}>{}</defs>", more(&d.namespaces), d.xml);
        }
        for f in fragments {
            let _ = writeln!(
                out,
                "<g transform=\"{}\"{}{}>{}</g>",
                fmt_matrix(f.parent_px),
                more(&f.namespaces),
                super::carry::inherited_attributes(&f.inherits, &Default::default(), &HashMap::new()),
                f.xml
            );
        }
        out.push_str("</svg>\n");
        out
    }

    /// Paste copied elements, shifted by `offset` (design units). They sew
    /// last. Returns the new shapes' indices.
    pub fn paste(&mut self, fragments: &[Fragment], offset: P) -> Result<Vec<usize>> {
        if fragments.is_empty() {
            return Ok(Vec::new());
        }
        self.sync()?;
        let r_inv = affine_inv(self.root_transform()?)
            .ok_or_else(|| anyhow!("document root transform isn't invertible"))?;
        // What they refer to, under the names it has here: what's here
        // already, or brought in with them.
        let mut names: HashMap<String, String> = HashMap::new();
        let mut defs: Vec<(String, std::sync::Arc<super::carry::Def>)> = Vec::new();
        // The namespaces this file has no word for; and what's at the top
        // of it takes from the file itself.
        let mut declared: Vec<(String, String)> = Vec::new();
        let (mut ids, here, known) = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let mut used: HashSet<String> = doc
                .descendants()
                .filter_map(|n| n.attribute("id").map(str::to_string))
                .collect();
            let css = super::carry::css_of(&doc);
            let mut source = super::carry::Source::new(&self.xml, &doc, &css);
            let needed = source.defs_to_copy(fragments.iter().flat_map(|f| &f.defs));
            // Reserve new IDs before allocating suffixes for collisions.
            used.extend(needed.iter().map(|d| d.id.clone()));
            for d in needed {
                let mut id = d.id.clone();
                if source.by_id(&d.id).is_some() {
                    let mut k = 2;
                    loop {
                        id = format!("{}-{k}", d.id);
                        if used.insert(id.clone()) {
                            break;
                        }
                        k += 1;
                    }
                    names.insert(d.id.clone(), id.clone());
                }
                defs.push((id, d.clone()));
            }
            let root = doc.root_element();
            let mut known: HashMap<String, String> = root
                .namespaces()
                .filter_map(|n| Some((n.name()?.to_string(), n.uri().to_string())))
                .collect();
            for (p, u) in fragments
                .iter()
                .flat_map(|f| f.namespaces.iter().chain(f.defs.iter().flat_map(|d| &d.namespaces)))
            {
                if !known.contains_key(p) {
                    known.insert(p.clone(), u.clone());
                    declared.push((p.clone(), u.clone()));
                }
            }
            let ids = super::CopyIds { used, ..Default::default() };
            (ids, source.inherited(Some(root)), known)
        };
        // (A prefix that stands for something else here is said again on
        // what uses it.)
        let said_again = |names: &[(String, String)]| {
            xmlns(names.iter().filter(|(p, u)| known.get(p) != Some(u)))
        };
        // Rebuild copied groups: fragments nest under fresh group ids, in
        // the order their groups first appear.
        let mut tree = GroupTree::default();
        for (k, f) in fragments.iter().enumerate() {
            tree.insert(&f.groups, k);
        }
        // Their photos' pictures: the ones this document has already, or
        // brought in with them, each by the id it has here.
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut brought: Vec<(String, super::references::ReferenceSource)> = Vec::new();
        let mut pictures = String::new();
        for f in fragments {
            for (was, source) in &f.pictures {
                if renamed.contains_key(was) {
                    continue;
                }
                if let Some((id, _)) = brought.iter().find(|(_, s)| {
                    std::sync::Arc::ptr_eq(&s.source, &source.source) || *s.source == *source.source
                }) {
                    renamed.insert(was.clone(), id.clone());
                    continue;
                }
                let (id, tag) = self.photo_picture_for(source.clone())?;
                pictures.push_str(&tag.unwrap_or_default());
                brought.push((id.clone(), source.clone()));
                ids.used.insert(id.clone());
                renamed.insert(was.clone(), id);
            }
        }
        let mut pieces: Vec<String> = Vec::with_capacity(fragments.len());
        for f in fragments {
            let mut base =
                f.id.rsplit_once("_#")
                    .map(|(b, _)| b)
                    .unwrap_or(&f.id)
                    .to_string();
            if svg::name_words(&base).is_empty() {
                // Named by a parent group: carry the name over with the settings.
                let decoded = crate::params::decode_illustrator_id(&base);
                let mut parts = svg::name_words(&f.label);
                parts.extend(
                    decoded
                        .split('_')
                        .filter(|t| crate::params::is_param_token(t))
                        .map(str::to_string),
                );
                if !parts.is_empty() {
                    base = parts.join("_");
                }
            }
            let new_id = ids.fresh(&base);
            let mut x = f.xml.clone();
            x.replace_range(f.id_range.clone(), &xml_escape(&new_id));
            if !renamed.is_empty() {
                x = super::references::rename_pictures(&x, &renamed);
            }
            if !names.is_empty() {
                x = super::carry::rename_refs(&x, &names);
            }
            if let Some(arc) = &f.arc {
                // (Its own baseline, by a name nothing here has.)
                let fresh = loop {
                    self.next_group += 1;
                    let id = format!("tl-arc-{}", self.next_group);
                    if ids.used.insert(id.clone()) {
                        break id;
                    }
                };
                x = x
                    .replace(&format!("\"{arc}\""), &format!("\"{fresh}\""))
                    .replace(&format!("\"#{arc}\""), &format!("\"#{fresh}\""));
            }
            self.next_group += 1;
            // Same place on the hoop as the original, plus `offset`.
            let d = offset + self.offset - f.offset;
            let shift = translation(P::new(d.x / PX_TO_UNITS, d.y / PX_TO_UNITS));
            let g = affine_mul(r_inv, affine_mul(shift, f.parent_px));
            pieces.push(format!(
                "<g id=\"tl-paste-{}\" transform=\"{}\"{}{}>{x}</g>\n",
                self.next_group,
                fmt_matrix(g),
                said_again(&f.namespaces),
                super::carry::inherited_attributes(&f.inherits, &here, &names),
            ));
        }
        let mut body = String::new();
        // (The names came with the copies: from this document or another.)
        let group_names: HashMap<String, String> = fragments
            .iter()
            .flat_map(|f| f.group_names.iter().map(|(g, n)| (g.clone(), n.clone())))
            .collect();
        for (id, d) in defs.iter().rev() {
            let x = super::carry::rename_refs(&d.named(id), &names);
            body.push_str(&format!("<defs{}>{x}</defs>\n", said_again(&d.namespaces)));
        }
        body.push_str(&pictures);
        tree.emit(&pieces, &mut ids, &group_names, &mut body);
        let mut xml = self.xml.clone();
        super::insert_before_root_close(&mut xml, &body)?;
        if !declared.is_empty() {
            let tag = super::root_tag(&xml).ok_or_else(|| anyhow!("document has no <svg>"))?;
            let at = tag.as_ptr() as usize - xml.as_ptr() as usize
                + tag.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(1);
            xml.insert_str(at, &xmlns(&declared));
        }
        let before: HashSet<(String, Part)> =
            self.shapes.iter().map(|s| (s.id.clone(), s.part)).collect();
        let (xml, _) = super::prepare_ids(&xml, &mut self.next_group)?;
        self.xml = xml;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        // Only adopt a machine file's minimum in a blank document with
        // the default minimum. An existing design keeps its own settings.
        if before.is_empty()
            && self.references.is_empty()
            && !self.shapes.is_empty()
            && self.settings.min_stitch_mm == super::DEFAULT_MIN_STITCH_MM
            && let Some(mm) = fragments[0].machine_min_stitch_mm
            && fragments.iter().all(|f| f.machine_min_stitch_mm == Some(mm))
        {
            self.settings.min_stitch_mm = mm;
        }
        let pasted: Vec<_> = self.shapes.iter().enumerate()
            .filter(|(_, s)| !before.contains(&(s.id.clone(), s.part)))
            .map(|(i, _)| i)
            .collect();
        let linked: HashSet<_> = fragments.iter().filter_map(|f| f.pattern.as_deref())
            .filter(|p| self.pattern(p.id).is_some_and(|here| here.lines == p.lines))
            .map(|p| p.id).collect();
        for &i in &pasted {
            let params = &mut self.shapes[i].params;
            if params.pattern_id.is_some_and(|id| id >= 100 && !linked.contains(&id)) {
                params.pattern_id = None;
            }
        }
        Ok(pasted)
    }

    /// Duplicate shapes, offset by `offset`. Returns the copies' indices.
    pub fn duplicate(&mut self, indices: &[usize], offset: P) -> Result<Vec<usize>> {
        let frags = self.copy(indices)?;
        self.paste(&frags, offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{rotate_about, scale_about};

    const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
      <g transform="translate(5 5)">
        <rect id="box_fill_a=30" x="0" y="0" width="20" height="10" fill="#123456"/>
      </g>
      <circle id="dot" cx="45" cy="25" r="5" fill="#ff0000" stroke="#000" stroke-width="1"/>
    </svg>"##;

    fn bounds(d: &Document, i: usize) -> crate::geom::Bounds {
        svg::shapes_bounds(&d.shapes[i..=i])
    }

    fn reopen(d: &Document) -> Document {
        let mut e = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        e.offset = d.offset;
        let m = HashMap::new();
        e.import(&m).unwrap();
        e
    }

    /// Everything in `svg` copied into a new document: as `(color, box)`
    /// in both, and the new document, saved and opened again.
    fn all_into_a_new_document(svg: &str) -> (Vec<([u8; 3], [i64; 4])>, Vec<([u8; 3], [i64; 4])>, Document) {
        let look = |d: &Document| {
            (0..d.shapes.len())
                .map(|i| {
                    let b = bounds(d, i);
                    let r = |v: f64| v.round() as i64;
                    (d.shapes[i].color, [r(b.min.x), r(b.min.y), r(b.max.x), r(b.max.y)])
                })
                .collect::<Vec<_>>()
        };
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let all: Vec<usize> = (0..d.shapes.len()).collect();
        let frags = d.copy(&all).unwrap();
        let mut to = Document::empty();
        assert_eq!(to.paste(&frags, P::default()).unwrap().len(), all.len());
        // (What goes on the system clipboard is whole as well.)
        let clip = Document::from_svg(&d.fragments_svg(&frags), "t", None).unwrap();
        let colors = |d: &Document| d.shapes.iter().map(|s| s.color).collect::<Vec<_>>();
        assert_eq!(colors(&clip), colors(&d));
        let saved = reopen(&to);
        assert_eq!(look(&saved), look(&to));
        (look(&d), look(&to), to)
    }

    const PAGE: &str = r#"xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100mm" height="100mm" viewBox="0 0 100 100""#;

    #[test]
    fn a_whole_design_goes_into_a_new_document_as_it_looks() {
        for (what, body) in [
            ("clones", r##"<defs><path id="s" d="M0 0H20V20H0Z"/></defs><use id="u" xlink:href="#s" fill="#f00"/><use href="#s" x="40" y="10" fill="#00f" transform="scale(2)"/>"##),
            ("a clone of a clone", r##"<g id="a"><rect id="r" width="5" height="5" fill="#f00"/></g><use id="b" href="#a" x="10"/><use href="#b" y="10"/>"##),
            ("a symbol", r##"<symbol id="s" viewBox="0 0 10 10"><rect width="10" height="5" fill="#0a0"/><circle cx="5" cy="8" r="2"/></symbol><use href="#s" x="10" y="20" width="30" height="40" fill="#00f"/>"##),
            ("a stylesheet", r##"<style>.a{fill:#f00}.b{fill:none;stroke:#00f;stroke-width:2} g rect{fill:#0a0}</style><path class="a" d="M0 0H20V20H0Z"/><path class="b" style="stroke-width:3" d="M40 0H60V20"/><g><rect y="50" width="9" height="9"/></g>"##),
            ("clones with a stylesheet", r##"<style>.a{fill:#f00} defs .in{fill:#00f}</style><defs><g id="s"><rect class="in" width="5" height="5"/><rect x="9" width="5" height="5"/></g></defs><use class="a" href="#s"/><use href="#s" y="20"/>"##),
            ("colors on groups", r##"<g fill="#f00"><path id="a" d="M0 0H20V20H0Z"/></g><g style="fill:none;stroke:#00f;stroke-width:2"><path id="b" d="M40 0H60V20"/></g>"##),
            ("a gradient", r##"<defs><linearGradient id="c"><stop stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient><linearGradient id="g" xlink:href="#c"/></defs><path fill="url(#g)" d="M0 0H20V20H0Z"/>"##),
            ("an arrowhead", r##"<defs><marker id="m" markerWidth="4" markerHeight="4"><path d="M0 0L4 2L0 4Z" fill="#f00"/></marker></defs><path id="l" d="M0 0H50" fill="none" stroke="#00f" marker-end="url(#m)"/>"##),
        ] {
            let (was, now, _) = all_into_a_new_document(&format!("<svg {PAGE}>{body}</svg>"));
            assert!(!was.is_empty(), "{what}");
            assert_eq!(now, was, "{what}");
        }
    }

    #[test]
    fn copy_keeps_percentage_clones_and_their_local_namespaces() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
            <defs xmlns:art="urn:art">
                <rect id="leaf" art:label="Leaf" width="5" height="5"/>
                <symbol id="bud" viewBox="0 0 5 5"><rect art:label="Bud" width="5" height="5"/></symbol>
            </defs>
            <use href="#leaf" x="25%" y="50%" fill="blue"/>
            <use href="#bud" x="50%" width="25%" height="50%" fill="red"/>
            <rect width="5" height="5"/>
        </svg>"##;
        let (was, now, _) = all_into_a_new_document(svg);
        assert_eq!(now, was);
        assert_eq!(now.len(), 3);
        assert_eq!(now[0].1[0] - now[2].1[0], 200);
        assert_eq!(now[0].1[1] - now[2].1[1], 200);
        assert_eq!(now[1].1[2] - now[1].1[0], 200);
    }

    #[test]
    fn copy_keeps_id_rules_even_when_the_stylesheet_hides_probe_paths() {
        let svg = format!(r##"<svg {PAGE}>
            <style>path {{display:none}} #a {{fill:red}} #b {{fill:blue}}</style>
            <rect id="a" width="4" height="4"/>
            <rect id="b" x="15" width="4" height="4"/>
            <defs>
                <linearGradient id="stops"><stop stop-color="red"/></linearGradient>
                <linearGradient id="paint" xlink:href = "#stops"/>
            </defs>
            <rect x="30" width="4" height="4" fill="url(#paint)"/>
        </svg>"##);
        let (was, now, _) = all_into_a_new_document(&svg);
        assert_eq!(now, was);
        let colors: Vec<_> = now.iter().map(|(c, _)| *c).collect();
        assert_eq!(colors, [[255, 0, 0], [0, 0, 255], [255, 0, 0]]);
    }

    #[test]
    fn inkscape_attributes_and_illustrator_entities_paste() {
        let (was, now, to) = all_into_a_new_document(&format!(
            r##"<svg {PAGE} xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"><path id="a" inkscape:label="Leaf" fill="#f00" d="M0 0H20V20H0Z"/></svg>"##
        ));
        assert_eq!(now, was);
        assert!(to.to_svg().unwrap().contains(r#"inkscape:label="Leaf""#));
        let (was, now, _) = all_into_a_new_document(&format!(
            r##"<!DOCTYPE svg [<!ENTITY st0 "fill:#00FF00;">]><svg {PAGE}><path style="&st0;" d="M0 0H20V20H0Z"/><!-- &st0; --></svg>"##
        ));
        assert_eq!(now, was);
        assert_eq!(now[0].0, [0, 255, 0]);
    }

    #[test]
    fn group_colors_has_the_same_colors_to_group_after_a_paste() {
        let squares: String = (0..6)
            .map(|k| format!(r#"<rect class="c{}" x="{}" width="9" height="9"/>"#, k % 2, k * 15))
            .collect();
        let (_, _, to) = all_into_a_new_document(&format!(
            "<svg {PAGE}><style>.c0{{fill:#f00}}.c1{{fill:#00f}}</style>{squares}</svg>"
        ));
        let colors: Vec<_> = crate::design::grouped_by_color(&to.shapes)
            .into_iter()
            .map(|i| to.shapes[i].color)
            .collect();
        assert_eq!(colors, [[[255, 0, 0]; 3], [[0, 0, 255]; 3]].concat());
    }

    #[test]
    fn a_paste_keeps_its_look_where_the_same_names_mean_something_else() {
        let art = |c: &str| {
            format!(
                r##"<svg {PAGE} xmlns:x="urn:{n}" fill="{c}"><style>.st0{{fill:{c}}}</style><defs><linearGradient id="g"><stop stop-color="{c}"/></linearGradient></defs><path id="a" x:y="1" class="st0" d="M0 0H9V9H0Z"/><path id="b" fill="url(#g)" d="M20 0H29V9H20Z"/><path id="c" d="M40 0H49V9H40Z"/></svg>"##,
                n = &c[1..]
            )
        };
        let mut from = Document::from_svg(&art("#ff0000"), "t", None).unwrap();
        let mut to = Document::from_svg(&art("#0000ff"), "t", None).unwrap();
        let frags = from.copy(&[0, 1, 2]).unwrap();
        // (Twice: the second finds the first's there.)
        to.paste(&frags, P::default()).unwrap();
        to.paste(&frags, P::default()).unwrap();
        let colors: Vec<_> = reopen(&to).shapes.iter().map(|s| s.color).collect();
        assert_eq!(colors, [[[0, 0, 255]; 3], [[255, 0, 0]; 3], [[255, 0, 0]; 3]].concat());
        // Beside itself, nothing it refers to is brought in again.
        from.paste(&frags, P::new(50.0, 50.0)).unwrap();
        assert_eq!(from.to_svg().unwrap().matches("<linearGradient").count(), 1);
    }

    #[test]
    fn a_duplicate_out_of_a_colored_group_keeps_its_color() {
        let mut d = Document::from_svg(
            &format!(r##"<svg {PAGE}><g id="set" fill="#c00000"><rect id="a" width="9" height="9"/><rect id="b" x="20" width="9" height="9"/></g></svg>"##),
            "t",
            None,
        )
        .unwrap();
        let new = d.duplicate(&[0], P::new(0.0, 100.0)).unwrap();
        assert_eq!(d.shapes[new[0]].color, [0xc0, 0, 0]);
    }

    #[test]
    fn clones_open_as_objects_to_edit_and_ones_without_end_are_left() {
        let mut d = Document::from_svg(
            &format!(r##"<svg {PAGE}><path id="s" fill="#f00" d="M0 0H20V20H0Z"/><use href="#s" x="40"/></svg>"##),
            "t",
            None,
        )
        .unwrap();
        assert!(d.shapes.iter().all(|s| !s.id.is_empty() && s.groups.is_empty()));
        let was = bounds(&d, 0);
        d.transform(&[1], translation(P::new(100.0, 0.0))).unwrap();
        assert_eq!(bounds(&d, 0).min.x, was.min.x);
        // Each ten of the one before: more than anyone drew.
        let mut body = String::from(r#"<g id="g0"><rect width="1" height="1"/></g>"#);
        for k in 1..9 {
            let uses = format!(r##"<use href="#g{}"/>"##, k - 1).repeat(10);
            body.push_str(&format!(r#"<g id="g{k}">{uses}</g>"#));
        }
        assert!(super::super::uses::written_out(&format!("<svg {PAGE}>{body}</svg>")).is_none());
        let round = format!(r##"<svg {PAGE}><g id="a"><use href="#a"/></g></svg>"##);
        assert!(super::super::uses::written_out(&round).is_none());
    }

    /// Turned or flipped, a fill's gradient goes with it: each color is on the
    /// part of the shape it was on, by angle and by a direction line.
    #[test]
    fn a_fills_gradient_turns_and_flips_with_it() {
        use crate::params::{FadeStop, LinePoint};
        let line = |a: (f64, f64), b: (f64, f64)| Some(vec![LinePoint::corner(a.0, a.1), LinePoint::corner(b.0, b.1)]);
        let flip = |c: P, x: f64, y: f64| scale_about(c, x, y);
        for (angle, guide) in [(30.0, None), (0.0, None), (90.0, None), (-80.0, None),
            (0.0, line((0.0, 0.0), (10.0, 2.0))), (0.0, line((10.0, 2.0), (0.0, 0.0)))]
        {
            for (fade, stops) in [(Some(60.0), None), (None, Some(vec![
                FadeStop { color: None, at: 0.0, opacity: 100.0 },
                FadeStop { color: Some([200, 0, 0]), at: 100.0, opacity: 100.0 },
            ]))] {
                let mut d = Document::from_svg(ART, "t", None).unwrap();
                let p = &mut d.shapes[0].params;
                (p.angle, p.guide, p.fade, p.stops) = (Some(angle), guide.clone(), fade, stops);
                // (Where it begins: its own thread, or where it's whole.)
                let start = |d: &Document| {
                    let (a, b) = crate::design::gradient_line(&d.shapes[0]).unwrap();
                    let p = &d.shapes[0].params;
                    let first = p.stops.as_ref().map_or_else(|| p.fade.unwrap() > 0.0, |s| s[0].color.is_none());
                    if first { (a, b) } else { (b, a) }
                };
                let c = bounds(&d, 0).center();
                let (was, end) = start(&d);
                for m in [rotate_about(c, 180.0), rotate_about(c, 90.0), rotate_about(c, -100.0), rotate_about(c, 20.0),
                    flip(c, -1.0, 1.0), flip(c, 1.0, -1.0), affine_mul(rotate_about(c, 50.0), flip(c, -1.0, 1.0))]
                {
                    let mut e = d.clone();
                    e.transform(&[0], m).unwrap();
                    let (now, then) = start(&e);
                    let want = (affine_apply(m, end) - affine_apply(m, was)).norm();
                    assert!((then - now).norm().dot(want) > 0.99, "{angle} {:?} {m:?}: {now:?} to {then:?}", guide.is_some());
                }
            }
        }
    }

    #[test]
    fn a_fills_direction_line_moves_scales_and_turns_with_it() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        use crate::params::LinePoint;
        d.shapes[0].params.guide = Some(vec![
            LinePoint::corner(0.0, 0.0),
            LinePoint { x: 5.0, y: 2.0, h_in: (-2.0, 0.0), h_out: (2.0, 0.0) },
            LinePoint::corner(10.0, 0.0),
        ]);
        // (Its points and their handles, each as a place on the canvas.)
        let at = |d: &Document| -> Vec<P> {
            crate::design::fill_line_path(&d.shapes[0])
                .unwrap()
                .anchors
                .iter()
                .flat_map(|a| [a.p, a.h_in, a.h_out])
                .collect()
        };
        let before = at(&d);
        assert_eq!(before.len(), 9);

        d.transform(&[0], translation(P::new(30.0, -20.0))).unwrap();
        for (a, b) in before.iter().zip(at(&d)) {
            assert!((b - (*a + P::new(30.0, -20.0))).len() < 0.01, "moved with it");
        }

        let c = bounds(&d, 0).center();
        let m = affine_mul(rotate_about(c, 90.0), scale_about(c, 2.0, 2.0));
        let was = at(&d);
        d.transform(&[0], m).unwrap();
        for (a, b) in was.iter().zip(at(&d)) {
            assert!((b - affine_apply(m, *a)).len() < 0.2, "{b:?} vs {a:?}");
        }

        let e = reopen(&d);
        for (a, b) in at(&d).iter().zip(at(&e)) {
            assert!((b - *a).len() < 0.2, "saved with the fill: {b:?} vs {a:?}");
        }
        // The rows follow the curve between its points, not their chords.
        let line = crate::design::fill_line(&e.shapes[0]).unwrap();
        assert!(line.len() > 3, "{}", line.len());
    }

    #[test]
    fn move_scale_rotate_persist_in_svg() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let b0 = bounds(&d, 0);
        d.transform(&[0], translation(P::new(30.0, -20.0))).unwrap();
        let b1 = bounds(&d, 0);
        assert!(
            (b1.min.x - b0.min.x - 30.0).abs() < 0.01 && (b1.min.y - b0.min.y + 20.0).abs() < 0.01
        );
        assert_eq!(
            d.shapes[0].params.angle,
            Some(30.0),
            "moving keeps the angle"
        );

        d.transform(&[0], scale_about(b1.center(), 2.0, 2.0))
            .unwrap();
        let b2 = bounds(&d, 0);
        assert!(
            (b2.width() - 2.0 * b1.width()).abs() < 0.05,
            "{} vs {}",
            b2.width(),
            b1.width()
        );

        d.transform(&[0], rotate_about(b2.center(), 90.0)).unwrap();
        let b3 = bounds(&d, 0);
        assert!((b3.width() - b2.height()).abs() < 0.05 && (b3.height() - b2.width()).abs() < 0.05);
        assert_eq!(
            d.shapes[0].params.angle,
            Some(-60.0),
            "fill angle turns with the object (30° + 90°)"
        );

        let e = reopen(&d);
        let be = bounds(&e, 0);
        assert!(
            (be.center().x - b3.center().x).abs() < 0.05 && (be.width() - b3.width()).abs() < 0.05,
            "saved in the SVG"
        );
        assert_eq!(e.shapes[0].params.angle, Some(-60.0));
        assert!(
            d.to_svg().unwrap().contains("transform=\"translate(5 5)\""),
            "parent group untouched"
        );
    }

    #[test]
    fn drawn_paths_become_objects() {
        let mut d = Document::empty();
        let tri = [P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(50.0, 80.0)];
        let i = d.add_drawing(&tri, true, [9, 9, 9], Kind::Fill).unwrap();
        let b = bounds(&d, i);
        assert!((b.width() - 100.0).abs() < 0.5 && (b.height() - 80.0).abs() < 0.5);
        assert_eq!(d.shapes[i].params.kind, Some(Kind::Fill));
        let j = d
            .add_drawing(&tri[..2], false, [9, 9, 9], Kind::Manual)
            .unwrap();
        assert_eq!(d.shapes[j].params.kind, Some(Kind::Manual));
        assert!(matches!(d.shapes[j].geometry, Geometry::Stroke { .. }));
        assert_eq!(
            svg::display_names(&d.shapes),
            vec!["drawing 1", "drawing 2"]
        );
    }

    #[test]
    fn mirror_and_parts_move_together() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let dot: Vec<usize> = (0..d.shapes.len())
            .filter(|&i| d.shapes[i].id == "dot")
            .collect();
        assert_eq!(dot.len(), 2, "fill + stroke");
        let c = bounds(&d, dot[0]).center();
        d.transform(&dot[..1], translation(P::new(-50.0, 0.0)))
            .unwrap();
        assert!(
            (bounds(&d, dot[1]).center().x - (c.x - 50.0)).abs() < 0.05,
            "outline follows its fill"
        );
        let w0 = match d.shapes[dot[1]].geometry {
            Geometry::Stroke { width, .. } => width,
            _ => 0.0,
        };
        d.transform(&dot[..1], scale_about(P::new(0.0, 0.0), -1.0, 1.0))
            .unwrap();
        assert!(
            (bounds(&d, dot[0]).center().x - (50.0 - c.x)).abs() < 0.05,
            "mirrored across the hoop center"
        );
        let w1 = match d.shapes[dot[1]].geometry {
            Geometry::Stroke { width, .. } => width,
            _ => 0.0,
        };
        assert!((w0 - w1).abs() < 1e-6);
    }

    #[test]
    fn a_brushed_line_keeps_its_widths_as_it_turns_or_flips() {
        for nib in ["flat", "oval", "tapered"] {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">
                <path id="a_satin_w=4_nib={nib}" d="M10 10L30 22L50 12" fill="none" stroke="#000" stroke-width="4"/></svg>"##);
            let widths = |d: &Document| {
                let rails = crate::design::satin_rails(&d.shapes[0]);
                let r = rails.iter().find_map(|r| r.as_ref().ok()).unwrap();
                r.a.iter().zip(&r.b).map(|(a, b)| a.dist(*b)).collect::<Vec<_>>()
            };
            let mut doc = Document::from_svg(&svg, "t", None).unwrap();
            let before = widths(&doc);
            let (s, c) = 30f64.to_radians().sin_cos();
            for m in [[0., 1., -1., 0., 0., 0.], [c, s, -s, c, 0., 0.], [-1., 0., 0., 1., 0., 0.]] {
                doc.transform(&[0], m).unwrap();
                let after = widths(&reopen(&doc));
                assert_eq!(before.len(), after.len(), "{nib}");
                for (a, b) in before.iter().zip(&after) {
                    assert!((a - b).abs() < 0.1, "{nib} {m:?} {a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_mirror_reverses_only_the_selected_fills_relative_underlay_angle() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="20mm" viewBox="0 0 60 20">
            <rect id="plain_fill_a=0_ua=30" x="1" y="1" width="12" height="12"/>
            <rect id="bent_fill_ua=-15_guide=16:5+22:9+28:5" x="16" y="1" width="12" height="12"/>
            <rect id="auto_fill" x="31" y="1" width="12" height="12"/>
            <rect id="other_fill_ua=45" x="46" y="1" width="12" height="12"/>
        </svg>"#;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let angles = |d: &Document| reopen(d).shapes.iter().map(|s| s.params.underlay_angle).collect::<Vec<_>>();
        let original = angles(&d);
        d.transform(&[0, 1, 2], [-1., 0., 0., 1., 0., 0.]).unwrap();
        let reflected = [Some(-30.), Some(15.), None, Some(45.)];
        assert_eq!(angles(&d), reflected);
        d.transform(&[0, 1, 2], [0., 1., -1., 0., 0., 0.]).unwrap();
        assert_eq!(angles(&d), reflected);
        d.transform(&[0, 1, 2], [1., 0., 0., -1., 0., 0.]).unwrap();
        assert_eq!(angles(&d), original);
    }

    #[test]
    fn a_mirrored_fill_keeps_its_feather_on_the_mirrored_side() {
        use crate::stitch::fill::FeatherSide;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="30mm" viewBox="0 0 30 30">
            <rect id="patch_fill_a=0_feather=2_featherside=end" x="4" y="7" width="22" height="16"/></svg>"#;
        let mut doc = Document::from_svg(svg, "t", None).unwrap();
        doc.transform(&[0], [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]).unwrap();
        assert_eq!(reopen(&doc).shapes[0].params.feather_side, Some(FeatherSide::Start));
    }

    #[test]
    fn a_mirrored_line_keeps_its_satin_on_the_mirrored_side() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <path id="top_satin_pos=80" d="M5 10 L55 10" fill="none" stroke="#000" stroke-width="2"/>
            <circle id="ring_satin_pos=80" cx="30" cy="28" r="8" fill="none" stroke="#000" stroke-width="2"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.transform(&[0, 1], scale_about(P::new(0.0, 0.0), -1.0, 1.0)).unwrap();
        assert_eq!(d.shapes[0].params.satin_position, Some(20.0));
        assert_eq!(d.shapes[1].params.satin_position, Some(80.0));
        d.sync().unwrap();
        let again = Document::from_svg(&d.xml, "t", None).unwrap();
        assert_eq!(again.shapes[0].params.satin_position, Some(20.0));
        d.transform(&[0], scale_about(P::new(0.0, 0.0), 2.0, 2.0)).unwrap();
        assert_eq!(d.shapes[0].params.satin_position, Some(20.0));
    }

    #[test]
    fn duplicate_and_paste_keep_settings_and_place_copies() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        d.shapes[0].params.spacing = Some(0.3);
        d.shapes[0].color = [1, 2, 3];
        let b = bounds(&d, 0);
        let new = d.duplicate(&[0], P::new(50.0, 50.0)).unwrap();
        assert_eq!(new.len(), 1);
        let c = &d.shapes[new[0]];
        assert_eq!(svg::name_words(&c.id), vec!["box"]);
        assert_eq!(c.params.spacing, Some(0.3));
        assert_eq!(c.params.angle, Some(30.0));
        assert_eq!(c.color, [1, 2, 3]);
        let bc = bounds(&d, new[0]);
        assert!(
            (bc.min.x - b.min.x - 50.0).abs() < 0.05 && (bc.min.y - b.min.y - 50.0).abs() < 0.05
        );
        assert_eq!(svg::display_names(&d.shapes)[new[0]], "box (2)");

        // Paste into another document at the same place on the hoop.
        let frags = d.copy(&[0]).unwrap();
        let mut other = Document::empty();
        let got = other.paste(&frags, P::default()).unwrap();
        assert_eq!(got.len(), 1);
        let bo = svg::shapes_bounds(&other.shapes[got[0]..=got[0]]);
        assert!(
            (bo.center().x - b.center().x).abs() < 0.1 && (bo.width() - b.width()).abs() < 0.1,
            "{bo:?} vs {b:?}"
        );
    }

    #[test]
    fn transform_also_transforms_sibling_outline_edited_stitches() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let dot: Vec<usize> = (0..d.shapes.len())
            .filter(|&i| d.shapes[i].id == "dot")
            .collect();
        assert_eq!(dot.len(), 2, "fill + stroke");
        let run = vec![P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(20.0, 5.0)];
        d.set_stitches(dot[1], crate::edited::Stitches::new(std::slice::from_ref(&run)));
        // Mirror only the fill index; the stroke shares the element and its edited stitches must follow.
        d.transform(&dot[..1], scale_about(P::new(0.0, 0.0), -1.0, 1.0))
            .unwrap();
        let st = d.shapes[dot[1]].stitches.as_ref().unwrap();
        let pts = st.placed(d.shapes[dot[1]].origin);
        assert!(pts[0][1].x < pts[0][0].x, "mirrored x order: {:?}", pts[0]);
    }
}

#[cfg(test)]
mod review_0123 {
    use super::*;
    use std::fmt::Write as _;

    fn doc(body: &str) -> Document {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
                 width="100mm" height="100mm" viewBox="0 0 100 100">{body}</svg>"#
        );
        Document::from_svg(&svg, "test", None).unwrap()
    }

    #[test]
    fn symbol_percentages_use_the_symbol_viewport() {
        let mut d = doc(r##"<defs><symbol id="s" viewBox="0 0 20 20">
            <rect width="100%" height="100%"/>
        </symbol></defs><use href="#s" width="20" height="20"/>"##);
        let mut pasted = Document::empty();
        pasted.paste(&d.copy(&[0]).unwrap(), P::default()).unwrap();
        let reopened = Document::from_svg(&d.to_svg().unwrap(), "saved", None).unwrap();
        for doc in [&d, &pasted, &reopened] {
            let b = svg::shapes_bounds(&doc.shapes);
            assert!((b.width() - 200.).abs() < 0.01 && (b.height() - 200.).abs() < 0.01);
        }
    }

    /// An icon drawn in 24 units and placed at 48: 100% is all 24 of its
    /// own units, so the square is 48 mm across, not 96.
    #[test]
    fn symbol_percentages_are_of_its_view_box() {
        let d = doc(r##"<defs><symbol id="s" viewBox="0 0 24 24">
            <rect width="100%" height="50%"/>
        </symbol></defs><use href="#s" width="48" height="48"/>"##);
        let b = svg::shapes_bounds(&d.shapes);
        assert!((b.width() - 480.).abs() < 0.01 && (b.height() - 240.).abs() < 0.01, "{b:?}");
    }

    #[test]
    fn nested_uses_resolve_percentages_inside_the_symbol() {
        let d = doc(r##"<defs>
            <rect id="tile" width="50%" height="25%"/>
            <symbol id="s"><use href="#tile" x="25%"/></symbol>
        </defs><use href="#s" width="20" height="40"/>"##);
        let b = svg::shapes_bounds(&d.shapes);
        assert!((b.width() - 100.).abs() < 0.01 && (b.height() - 100.).abs() < 0.01);
    }

    #[test]
    fn a_rule_for_groups_does_not_recolor_a_use() {
        for rule in ["g", "g rect"] {
            let mut d = doc(&format!(r##"<style>{rule} {{fill:blue}}</style>
                <defs><rect id="r" width="10" height="10"/></defs>
                <use href="#r" fill="red"/><g><rect width="5" height="5"/></g>"##));
            let mut pasted = Document::empty();
            pasted.paste(&d.copy(&[0, 1]).unwrap(), P::default()).unwrap();
            let reopened = Document::from_svg(&d.to_svg().unwrap(), "saved", None).unwrap();
            for doc in [&d, &pasted, &reopened] {
                assert_eq!(doc.shapes[0].color, [255, 0, 0]);
                assert_eq!(doc.shapes[1].color, [0, 0, 255]);
            }
        }
    }

    #[test]
    fn matching_gradient_aliases_can_reference_different_stops() {
        let art = |c: &str| {
            doc(&format!(
                r##"<defs>
            <linearGradient id="base"><stop stop-color="{c}"/><stop offset="1" stop-color="{c}"/></linearGradient>
            <linearGradient id="middle" xlink:href="#base"/>
            <linearGradient id="paint" xlink:href="#middle"/>
        </defs><rect width="10" height="10" fill="url(#paint)"/>"##
            ))
        };
        let mut from = art("red");
        let mut to = art("blue");
        let copied = from.copy(&[0]).unwrap();
        let added = to.paste(&copied, P::default()).unwrap();
        assert_eq!(to.shapes[0].color, [0, 0, 255]);
        assert_eq!(to.shapes[added[0]].color, [255, 0, 0]);
        let reopened = Document::from_svg(&to.to_svg().unwrap(), "saved", None).unwrap();
        assert_eq!(reopened.shapes[added[0]].color, [255, 0, 0]);
        from.paste(&copied, P::default()).unwrap();
        assert_eq!(from.to_svg().unwrap().matches("<linearGradient").count(), 3);
    }

    #[test]
    fn copy_ids_skip_existing_suffixes_and_keep_gaps_available() {
        let mut ids = super::super::CopyIds::default();
        ids.used.extend(["tile_#2".to_string(), "tile_#4".to_string()]);
        assert_eq!(ids.fresh("tile"), "tile_#3");
        assert_eq!(ids.fresh("other"), "other_#2");
        assert_eq!(ids.fresh("tile"), "tile_#5");
    }

    #[test]
    #[ignore = "manual scaling measurement, run with --ignored --nocapture"]
    fn clone_copy_paste_scaling() {
        for count in [1000, 2000, 4000, 8000] {
            for clones in [false, true] {
                let mut body =
                    String::from(r#"<defs><rect id="tile" width="0.8" height="0.8"/></defs>"#);
                for i in 0..count {
                    let (x, y) = (i % 100, i / 100);
                    if clones {
                        write!(body, r##"<use href="#tile" x="{x}" y="{y}"/>"##).unwrap();
                    } else {
                        write!(
                            body,
                            r#"<rect id="tile{i}" width="0.8" height="0.8" x="{x}" y="{y}"/>"#
                        )
                        .unwrap();
                    }
                }
                let mut from = doc(&body);
                let mut to = Document::empty();
                let indices = (0..count).collect::<Vec<usize>>();
                let start = std::time::Instant::now();
                let copied = from.copy(&indices).unwrap();
                let mid = std::time::Instant::now();
                let added = to.paste(&copied, P::default()).unwrap();
                let end = std::time::Instant::now();
                assert_eq!(added.len(), count);
                println!(
                    "{count} clones={clones} copy={:?} paste={:?}",
                    mid - start,
                    end - mid
                );
            }
        }
    }
}

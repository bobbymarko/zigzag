//! Point-by-point path editing: read an object's outline as Bézier anchors
//! (design units) and write edited anchors back into its SVG element, keeping
//! its id, paint and transform. Circles, rects and other basic shapes become
//! `<path>` elements the first time they're edited, as in Illustrator.

use super::around::AROUND;
use super::effects::EFFECT;
use super::{Document, xml_escape};
use crate::bezier::{self, Anchor, BezPath, LiveCorners, SubPath};
use crate::boolean::{self, PathOp};
use crate::geom::{Affine, FillRule, IDENTITY, P, Polyline, affine_inv, affine_mul};
use crate::params::Kind;
use crate::svg::{self, PX_TO_UNITS};
use crate::svg::{Geometry, Part};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;

/// Geometry attributes of basic shapes, dropped when they become paths.
const SHAPE_GEOMETRY: [&str; 11] = [
    "x", "y", "width", "height", "rx", "ry", "cx", "cy", "r", "points", "d",
];
const LINE_GEOMETRY: [&str; 4] = ["x1", "y1", "x2", "y2"];
/// Where a path with rounded corners keeps them live (see
/// [`Document::live_corners`]): `radii;frame;outline`. The outline is the
/// path as it was before any corner was cut, as path data in the element's
/// own coordinates, and there's a radius for each of its anchors. The frame
/// is empty for an element drawn as it is, moved, turned or scaled evenly.
/// One that's stretched (its transform scales unevenly) has four numbers
/// there, `a b c d`: the matrix that takes its coordinates to a frame where
/// what's drawn round is round, in which its corners are cut and the radii
/// measured.
const CORNERS: &str = "data-tl-corners";
const RADIAL: &str = "data-tl-radial";

/// A polygon or star in its SVG element's own coordinates. The element
/// transform carries the shape through moves, rotations and stretching.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialShape {
    pub count: usize,
    pub inner: Option<f64>,
    center: P,
    radius: f64,
    angle: f64,
}

impl RadialShape {
    fn path(self) -> BezPath {
        match self.inner {
            Some(k) => bezier::star(self.center, self.radius, self.radius * k, self.count, self.angle),
            None => bezier::polygon(self.center, self.radius, self.count, self.angle),
        }
    }

    fn encode(self) -> String {
        format!("{} {} {} {} {} {}", self.center.x, self.center.y, self.radius,
            self.angle, self.count, self.inner.unwrap_or(0.0))
    }

    pub(super) fn read(n: roxmltree::Node<'_, '_>) -> Option<Self> {
        let mut fields = n.attribute(RADIAL)?.split_whitespace();
        let mut number = || fields.next()?.parse::<f64>().ok().filter(|x| x.is_finite());
        let center = P::new(number()?, number()?);
        let radius = number()?;
        let angle = number()?;
        let count = number()?;
        let inner = number()?;
        if radius <= 0.0 || count.fract() != 0.0 || !(3.0..=24.0).contains(&count)
            || (inner != 0.0 && !(0.1..=0.95).contains(&inner)) {
            return None;
        }
        let shape = Self { center, radius, angle, count: count as usize, inner: (inner != 0.0).then_some(inner) };
        // A path changed outside the editor must never be overwritten.
        (n.attribute("d")? == bezier::to_svg_d(&shape.path())).then_some(shape)
    }
}


/// Whether `m` keeps circles round (moves, turns, flips and scales evenly):
/// only then is a corner cut round on one side of it round on the other.
/// With its scale.
fn even_scale(m: Affine) -> Option<f64> {
    let (x, y) = (m[0] * m[0] + m[1] * m[1], m[2] * m[2] + m[3] * m[3]);
    let dot = m[0] * m[2] + m[1] * m[3];
    let size = x.max(y);
    (size > 0.0 && (x - y).abs() <= 1e-5 * size && dot.abs() <= 1e-5 * size).then(|| x.sqrt())
}

/// Live corners as an element keeps them: the uncut outline in its own
/// coordinates, the radii, and the frame they're cut in.
struct Kept {
    live: LiveCorners,
    frame: Affine,
}

impl Kept {
    /// The path they draw, in the element's coordinates.
    fn path(&self) -> Option<BezPath> {
        let back = affine_inv(self.frame)?;
        let framed = LiveCorners {
            base: bezier::transform(&self.live.base, self.frame),
            radii: self.live.radii.clone(),
        };
        Some(bezier::transform(&framed.path(), back))
    }

    /// The attribute's text.
    fn text(&self) -> String {
        let mut text = String::new();
        for r in self.live.radii.iter().flatten() {
            if !text.is_empty() {
                text.push(' ');
            }
            bezier::write_num(&mut text, *r);
        }
        text.push(';');
        if self.frame != IDENTITY {
            let f = self.frame;
            text.push_str(&format!("{:.9} {:.9} {:.9} {:.9}", f[0], f[1], f[2], f[3]));
        }
        text.push(';');
        text.push_str(&bezier::to_svg_d(&self.live.base));
        text
    }

    /// What an attribute's text says.
    fn read(text: &str) -> Option<Kept> {
        let mut parts = text.splitn(3, ';');
        let (radii, frame, outline) = (parts.next()?, parts.next()?, parts.next()?);
        let base = bezier::from_svg_d(outline);
        let mut flat = radii
            .split_ascii_whitespace()
            .map(|r| r.parse::<f64>().ok());
        let mut radii = Vec::with_capacity(base.len());
        for sp in &base {
            let mut of = Vec::with_capacity(sp.anchors.len());
            for _ in &sp.anchors {
                of.push(flat.next()??.max(0.0));
            }
            radii.push(of);
        }
        if flat.next().is_some() || base.is_empty() {
            return None;
        }
        let f: Vec<f64> = frame
            .split_ascii_whitespace()
            .map(|v| v.parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        let frame = match f[..] {
            [] => IDENTITY,
            [a, b, c, d] if f.iter().all(|v| v.is_finite()) => [a, b, c, d, 0.0, 0.0],
            _ => return None,
        };
        affine_inv(frame)?;
        Some(Kept {
            live: LiveCorners { base, radii },
            frame,
        })
    }

    /// Live corners `live` (design units) as the element whose coordinates
    /// `m` takes to the design keeps them: the attribute's text and the
    /// path data they draw. Both come from the text as it will be read
    /// back, to its last decimal, so that reading it gives exactly this
    /// path again: that's how a path edited behind its corners' back is
    /// told from one that still is what they say.
    fn write(live: &LiveCorners, m: Affine) -> Option<(String, String)> {
        let inv = affine_inv(m)?;
        // Round is round in the element's own coordinates, or in those
        // turned to the design's (as big, by area).
        let frame = if even_scale(m).is_some() {
            IDENTITY
        } else {
            let by = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
            [m[0] / by, m[1] / by, m[2] / by, m[3] / by, 0.0, 0.0]
        };
        let rough = Kept {
            live: LiveCorners {
                base: bezier::transform(&live.base, inv),
                radii: live.radii.clone(),
            },
            frame,
        };
        let mut kept = Kept::read(&rough.text())?;
        // (Written to three decimals, a point may land on its neighbour.)
        let same = kept.live.base.len() == live.base.len()
            && kept
                .live
                .base
                .iter()
                .zip(&live.base)
                .all(|(a, b)| a.anchors.len() == b.anchors.len() && a.closed == b.closed);
        if !same {
            return None;
        }
        let scale = even_scale(affine_mul(m, affine_inv(kept.frame)?))?;
        for r in kept.live.radii.iter_mut().flatten() {
            *r /= scale;
        }
        // (The radii as they'll be read.)
        let kept = Kept::read(&kept.text())?;
        Some((bezier::to_svg_d(&kept.path()?), kept.text()))
    }
}

impl Document {
    /// usvg's absolute transform (element px → canvas px), then to design units.
    fn to_design(&self, t: usvg::Transform) -> Affine {
        let k = PX_TO_UNITS;
        affine_mul(
            [k, 0.0, 0.0, k, -self.offset.x, -self.offset.y],
            [
                t.sx as f64,
                t.ky as f64,
                t.kx as f64,
                t.sy as f64,
                t.tx as f64,
                t.ty as f64,
            ],
        )
    }

    /// The element behind shape `index`, as usvg sees it.
    pub(super) fn usvg_path(&self, tree: &usvg::Tree, index: usize) -> Result<(BezPath, Affine)> {
        let s = self
            .shapes
            .get(index)
            .ok_or_else(|| anyhow!("no object {index}"))?;
        let node = tree
            .node_by_id(&s.id)
            .ok_or_else(|| anyhow!("{} isn't drawn", s.id))?;
        let usvg::Node::Path(p) = node else {
            bail!("lettering is edited as text, not point by point");
        };
        let m = self.to_design(p.abs_transform());
        Ok((bezier::from_usvg(p.data(), m), m))
    }

    /// Shape `index`'s outline as editable anchors (design units). Text's
    /// is its glyph outlines; editing those (`set_paths`) turns the text
    /// into plain paths first, so text is a shape like any other.
    pub fn edit_path(&self, index: usize) -> Result<BezPath> {
        self.require_editable_paths([index])?;
        if self.lettering(index).is_some() {
            return Ok(self.glyph_path(index));
        }
        let tree = self.parsed()?;
        Ok(self.usvg_path(&tree, index)?.0)
    }

    /// Text's glyph outlines as a path (as drawn, corners kept).
    fn glyph_path(&self, index: usize) -> BezPath {
        match &self.shapes[index].geometry {
            Geometry::Fill { rings, .. } => bezier::from_rings(rings, 0.0),
            Geometry::Stroke { .. } => Vec::new(),
        }
    }

    /// Any text among `indices` becomes plain paths (so a point-level edit
    /// can go ahead). Returns the indices to use afterwards (text's index
    /// may change), in the same order.
    pub fn outlines_first(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        if !indices.iter().any(|&i| self.lettering(i).is_some()) {
            return Ok(indices.to_vec());
        }
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i).map(|s| s.uid))
            .collect();
        let mut out = Vec::with_capacity(uids.len());
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            if self.lettering(i).is_some() {
                let j = self.expand_lettering(i)?;
                out.push(self.shapes[j].uid);
            } else {
                out.push(uid);
            }
        }
        Ok(out
            .into_iter()
            .filter_map(|uid| self.shapes.iter().position(|s| s.uid == uid))
            .collect())
    }

    /// The SVG as usvg reads it: kept from the last import when it's current.
    pub(crate) fn parsed(&self) -> Result<std::sync::Arc<usvg::Tree>> {
        match &self.tree {
            Some(t) => Ok(t.clone()),
            None => Ok(std::sync::Arc::new(svg::parse_tree(self.xml.as_bytes())?)),
        }
    }

    /// Every object's outline as editable anchors (design units), reading the
    /// SVG once: `None` for lettering and anything not drawn as a path.
    pub fn all_edit_paths(&self) -> Vec<Option<BezPath>> {
        let Ok(tree) = self.parsed() else {
            return vec![None; self.shapes.len()];
        };
        // Every element by its id, from one walk of the tree: looked up
        // one by one (`usvg_path`), each object searches the tree from the
        // top, and a design of a thousand objects reads a million nodes.
        // The first of an id is the one, as `node_by_id` has it; what
        // isn't a path has no outline to edit.
        fn walk<'a>(group: &'a usvg::Group, found: &mut HashMap<&'a str, Option<&'a usvg::Path>>) {
            for node in group.children() {
                if !node.id().is_empty() {
                    let path = match node {
                        usvg::Node::Path(p) => Some(&**p),
                        _ => None,
                    };
                    found.entry(node.id()).or_insert(path);
                }
                if let usvg::Node::Group(g) = node {
                    walk(g, found);
                }
            }
        }
        let mut found = HashMap::with_capacity(self.shapes.len());
        walk(tree.root(), &mut found);
        (0..self.shapes.len())
            .map(|i| {
                if self.trace_id(i).is_some() {
                    return None;
                }
                if self.lettering(i).is_some() {
                    return Some(self.glyph_path(i));
                }
                let p = (*found.get(self.shapes[i].id.as_str())?)?;
                Some(bezier::from_usvg(p.data(), self.to_design(p.abs_transform())))
            })
            .collect()
    }

    /// Replace shape `index`'s outline with `path` (design units). An empty
    /// path is refused; delete the object instead.
    pub fn set_path(&mut self, index: usize, path: &BezPath) -> Result<()> {
        self.set_paths(&[(index, path.clone())])
    }

    /// [`Document::set_path`] for several objects at once: the SVG is read
    /// once, every outline written, and the result read back in once.
    pub fn set_paths(&mut self, edits: &[(usize, BezPath)]) -> Result<()> {
        self.require_editable_paths(edits.iter().map(|e| e.0))?;
        for (index, path) in edits {
            if let Some(g) = self
                .shapes
                .get_mut(*index)
                .and_then(|s| s.satin_guides.as_mut())
            {
                let old = &g.outline;
                let reversed: BezPath = old.iter().map(bezier::reversed).collect();
                let is_reversed = path.len() == reversed.len()
                    && path.iter().zip(&reversed).all(|(a, b)| {
                        a.closed == b.closed
                            && a.anchors.len() == b.anchors.len()
                            && a.anchors.iter().zip(&b.anchors).all(|(a, b)| {
                                a.p.dist(b.p) < 1e-4
                                    && a.h_in.dist(b.h_in) < 1e-4
                                    && a.h_out.dist(b.h_out) < 1e-4
                            })
                    });
                if is_reversed && !old.is_empty() {
                    g.reverse_outline();
                }
            }
        }
        let batch: Vec<(usize, BezPath, Option<&LiveCorners>)> = edits
            .iter()
            .map(|(i, p)| (*i, p.clone(), None))
            .collect();
        self.write_paths(&batch)
    }

    /// Shape `index`'s corners as they can be rounded (design units): the
    /// outline with no corner cut, and each corner's radius. A path whose
    /// corners were rounded by their handles keeps both with its element,
    /// and gives them back for as long as its outline is still what they
    /// draw; any other path is its own outline, no corner rounded. Not for
    /// text.
    pub fn live_corners(&self, index: usize) -> Result<LiveCorners> {
        if self.lettering(index).is_some() {
            bail!("lettering is edited as text, not point by point");
        }
        let tree = self.parsed()?;
        let (path, m) = self.usvg_path(&tree, index)?;
        Ok(self
            .kept_corners(index, m)
            .unwrap_or_else(|| LiveCorners::plain(path)))
    }

    /// The live corners kept with shape `index`'s element, if it has any
    /// and they still draw its path.
    fn kept_corners(&self, index: usize, m: Affine) -> Option<LiveCorners> {
        // (Most documents have none: no need to read the XML to find out.)
        if !self.xml.contains(CORNERS) {
            return None;
        }
        let doc = crate::svg::parse_xml(&self.xml).ok()?;
        let by_id = super::elements_by_id(&doc);
        self.kept_corners_in(&by_id, index, m)
    }

    fn kept_corners_in(
        &self,
        by_id: &HashMap<&str, roxmltree::Node>,
        index: usize,
        m: Affine,
    ) -> Option<LiveCorners> {
        let id = &self.shapes.get(index)?.id;
        let n = *by_id.get(id.as_str())?;
        let kept = Kept::read(n.attribute(CORNERS)?)?;
        if n.tag_name().name() != "path" || n.attribute("d")? != bezier::to_svg_d(&kept.path()?) {
            return None;
        }
        // Still round as drawn (the element hasn't been stretched since)?
        let scale = even_scale(affine_mul(m, affine_inv(kept.frame)?))?;
        Some(LiveCorners {
            base: bezier::transform(&kept.live.base, m),
            radii: kept
                .live
                .radii
                .iter()
                .map(|of| of.iter().map(|r| r * scale).collect())
                .collect(),
        })
    }

    /// The paths among `indices` with live corners, as an uneven scale
    /// `m` (design units) leaves them: (a shape's uid, the outline
    /// stretched by `m` with its corners' radii scaled by as much as `m`
    /// scales areas, to cut again). Empty when `m` scales evenly: then the
    /// corners go with the element's transform as they are.
    pub(super) fn stretched_corners(
        &self,
        indices: &[usize],
        m: Affine,
    ) -> Vec<(usize, LiveCorners)> {
        if even_scale(m).is_some() || !self.xml.contains(CORNERS) {
            return Vec::new();
        }
        let Ok(tree) = self.parsed() else {
            return Vec::new();
        };
        let Ok(doc) = crate::svg::parse_xml(&self.xml) else {
            return Vec::new();
        };
        let by_id = super::elements_by_id(&doc);
        let by = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let mut out: Vec<(usize, LiveCorners)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for &i in indices {
            let Some(s) = self.shapes.get(i) else {
                continue;
            };
            if s.id.is_empty() || !seen.insert(&s.id) {
                continue;
            }
            let Ok((_, own)) = self.usvg_path(&tree, i) else {
                continue;
            };
            if let Some(live) = self.kept_corners_in(&by_id, i, own) {
                let moved = LiveCorners {
                    base: bezier::transform(&live.base, m),
                    radii: live
                        .radii
                        .iter()
                        .map(|of| of.iter().map(|r| r * by).collect())
                        .collect(),
                };
                out.push((s.uid, moved));
            }
        }
        out
    }

    /// Round shape `index`'s corners as `live` says (design units), keeping
    /// them live: the element keeps the uncut outline and the radii beside
    /// the path they draw. With no corner rounded it's a plain path again.
    pub fn set_live_corners(&mut self, index: usize, live: &LiveCorners) -> Result<()> {
        let path = live.path();
        if let Some(g) = self.shapes.get_mut(index).and_then(|s| s.satin_guides.as_mut()) {
            g.reproject(path.clone());
        }
        self.write_paths(&[(index, path, (!live.is_plain()).then_some(live))])
    }

    /// Write outlines into their elements, each optionally keeping live corners.
    fn write_paths(&mut self, edits: &[(usize, BezPath, Option<&LiveCorners>)]) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        self.require_editable_paths(edits.iter().map(|e| e.0))?;
        // Text edited point by point becomes plain paths first.
        let idx: Vec<usize> = edits.iter().map(|(i, ..)| *i).collect();
        let idx = self.outlines_first(&idx)?;
        let mut wanted: Vec<(usize, &BezPath, Option<&LiveCorners>)> =
            Vec::with_capacity(edits.len());
        for (index, (_, path, live)) in idx.into_iter().zip(edits) {
            if path.is_empty() {
                bail!("a path needs at least two points");
            }
            let uid = self
                .shapes
                .get(index)
                .ok_or_else(|| anyhow!("no object {index}"))?
                .uid;
            // Live-corner edits also reach this writer directly, without set_paths.
            if let Some(g) = self.shapes[index].satin_guides.as_mut() {
                // (The path written is no longer an effect's.)
                g.before_effect = None;
                if live.is_some() && path.len() == 1 && path[0].closed {
                    g.reproject(path.clone());
                } else if g.outline.len() != path.len()
                    || g.outline
                        .iter()
                        .zip(path)
                        .any(|(a, b)| a.closed != b.closed || a.anchors.len() != b.anchors.len())
                {
                    g.reproject(path.clone());
                }
            }
            wanted.push((uid, path, *live));
        }
        self.sync()?;
        let tree = self.parsed()?;
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let uid_to_idx: HashMap<usize, usize> = self
            .shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.uid, i))
            .collect();
        let mut writes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut done = std::collections::HashSet::new();
        for (uid, path, live) in wanted {
            let index = *uid_to_idx
                .get(&uid)
                .ok_or_else(|| anyhow!("the object went away"))?;
            let id = self.shapes[index].id.clone();
            // An element's fill and outline are one path: written once.
            if !done.insert(id.clone()) {
                continue;
            }
            let (_, m) = self.usvg_path(&tree, index)?;
            let inv = affine_inv(m).ok_or_else(|| anyhow!("the object is squashed flat"))?;
            // Live corners: the outline and the radii in the element's own
            // coordinates, and the path they draw there.
            let kept = live.and_then(|l| Kept::write(l, m));
            let (d, kept) = match kept {
                Some((d, text)) => (d, Some(text)),
                None => (bezier::to_svg_d(&bezier::transform(path, inv)), None),
            };
            let n = *by_id
                .get(id.as_str())
                .ok_or_else(|| anyhow!("element {id} not found"))?;
            let keep = |quote: char| match &kept {
                Some(text) => format!("{quote} {CORNERS}={quote}{}", xml_escape(text)),
                None => String::new(),
            };
            if n.tag_name().name() == "path" {
                // Corners kept from before are for the path as it was, and
                // so are an effect (`effects.rs`) and the distance from a
                // design (`around.rs`).
                for a in n.attributes().filter(|a| [CORNERS, RADIAL, EFFECT, AROUND].contains(&a.name())) {
                    let r = a.range();
                    let space = self.xml[..r.start].ends_with(|c: char| c.is_ascii_whitespace());
                    writes.push((r.start - usize::from(space)..r.end, String::new()));
                }
            }
            writes.push(if n.tag_name().name() == "path" {
                match n.attributes().find(|a| a.name() == "d") {
                    Some(a) => {
                        // (The new attribute goes in after the path data,
                        // which keeps its closing quote.)
                        let r = a.range_value();
                        let quote = self.xml[r.end..].chars().next().unwrap_or('"');
                        (r, format!("{}{}", xml_escape(&d), keep(quote)))
                    }
                    None => bail!("{id} has no path data"),
                }
            } else {
                // A basic shape: the same element as a path.
                let drop: &[&str] = if n.tag_name().name() == "line" {
                    &LINE_GEOMETRY
                } else {
                    &SHAPE_GEOMETRY
                };
                let mut el = String::from("<path");
                for a in n.attributes() {
                    if a.namespace().is_none()
                        && (drop.contains(&a.name()) || a.name() == CORNERS || a.name() == RADIAL || a.name() == EFFECT)
                    {
                        continue;
                    }
                    el.push(' ');
                    el.push_str(&self.xml[a.range()]);
                }
                el.push_str(&format!(" d=\"{}{}\"/>", xml_escape(&d), keep('"')));
                (n.range(), el)
            });
        }
        drop(by_id);
        drop(doc);
        let uids: HashMap<_, _> = self
            .shapes
            .iter()
            .map(|s| ((s.id.clone(), s.part), s.uid))
            .collect();
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&uids)
    }

    /// Show shape `index`'s outline as `path` (design units) without
    /// writing it: a cheap live preview while a corner is dragged. The
    /// element's shapes (a fill and its outline are one path) take the
    /// geometry [`Document::set_path`] would give them; the SVG is left
    /// alone, so whoever previews puts the geometry back, or sets the path,
    /// when the gesture ends. Not for text (its outline is its letters').
    pub fn preview_path(&mut self, index: usize, path: &BezPath) {
        let Some(id) = self.shapes.get(index).map(|s| s.id.clone()) else {
            return;
        };
        if self.lettering(index).is_some() {
            return;
        }
        let subpaths = svg::flatten_bez(path);
        for (i, s) in self.shapes.iter_mut().enumerate() {
            if i != index && (id.is_empty() || s.id != id) {
                continue;
            }
            if let Some(g) = &mut s.satin_guides {
                g.reproject(path.clone());
            }
            match &mut s.geometry {
                Geometry::Fill { rings, .. } => {
                    *rings = subpaths
                        .iter()
                        .map(|(pts, _)| pts.clone())
                        .filter(|r| r.len() >= 3)
                        .collect();
                }
                Geometry::Stroke { lines, .. } => *lines = subpaths.clone(),
            }
        }
    }

    /// Add a drawn path (design units): closed paths become filled shapes,
    /// open ones strokes. Returns the new shape's index.
    pub fn add_drawing_path(
        &mut self,
        path: &BezPath,
        color: [u8; 3],
        kind: Kind,
    ) -> Result<usize> {
        self.add_drawing_stroke(path, color, kind, 0.5)
    }

    /// As [`Document::add_drawing_path`], an open path stroked `width_mm`
    /// wide (a satin column's width, say).
    pub fn add_drawing_stroke(
        &mut self,
        path: &BezPath,
        color: [u8; 3],
        kind: Kind,
        width_mm: f64,
    ) -> Result<usize> {
        self.insert_drawing(path, color, kind, width_mm, None)
    }

    pub fn add_radial_shape(&mut self, path: &BezPath, color: [u8; 3], inner: Option<f64>) -> Result<usize> {
        let anchors = &path.first().ok_or_else(|| anyhow!("empty polygon"))?.anchors;
        let count = anchors.len() / if inner.is_some() { 2 } else { 1 };
        if !(3..=24).contains(&count) {
            bail!("invalid point count");
        }
        let center = anchors.iter().fold(P::default(), |p, a| p + a.p) * (1.0 / anchors.len() as f64);
        let ray = anchors[0].p - center;
        let shape = RadialShape { count, inner, center: center * 0.1, radius: ray.len() * 0.1,
            angle: ray.y.atan2(ray.x) };
        self.insert_drawing(path, color, Kind::Fill, 0.5, Some(shape))
    }

    pub fn radial_shape(&self, index: usize) -> Option<RadialShape> {
        let shape = self.shapes.get(index)?;
        if shape.params.locked() || shape.stitches.is_some() {
            return None;
        }
        self.radial_shapes.get(&shape.id).copied()
    }

    pub fn set_radial_shape(&mut self, index: usize, shape: RadialShape) -> Result<()> {
        let mut old = self.radial_shape(index).ok_or_else(|| anyhow!("no editable polygon or star"))?;
        old.count = shape.count;
        if !(3..=24).contains(&shape.count) || old.inner.is_some() != shape.inner.is_some()
            || shape.inner.is_some_and(|k| !(0.1..=0.95).contains(&k)) {
            bail!("invalid shape settings");
        }
        old.inner = shape.inner;
        let uid = self.shapes[index].uid;
        self.sync()?;
        let i = self.shapes.iter().position(|s| s.uid == uid).ok_or_else(|| anyhow!("shape disappeared"))?;
        let doc = svg::parse_xml(&self.xml)?;
        let node = doc.descendants().find(|n| n.attribute("id") == Some(&self.shapes[i].id))
            .ok_or_else(|| anyhow!("shape disappeared"))?;
        let range = |name: &str| node.attributes().find(|a| a.name() == name)
            .map(|a| a.range_value()).ok_or_else(|| anyhow!("missing {name}"));
        let path = old.path();
        let writes = vec![(range(RADIAL)?, old.encode()), (range("d")?, bezier::to_svg_d(&path))];
        self.xml = super::apply_edits(&self.xml, writes);
        self.read_again()
    }

    fn insert_drawing(&mut self, path: &BezPath, color: [u8; 3], kind: Kind, width_mm: f64, radial: Option<RadialShape>) -> Result<usize> {
        let width_mm = if width_mm.is_finite() {
            width_mm.clamp(0.1, 20.0)
        } else {
            0.5
        };
        let closed = path.first().is_some_and(|sp| sp.closed);
        if path.is_empty() || path.iter().all(|sp| sp.anchors.len() < 2) {
            bail!("draw at least {} points", if closed { 3 } else { 2 });
        }
        self.sync()?;
        let m = self.mm_to_user()?;
        // Design units → mm, inside a group that maps mm to the document.
        let (d, extra) = match radial {
            Some(r) => (bezier::to_svg_d(&r.path()), format!(" {RADIAL}=\"{}\"", r.encode())),
            None => (bezier::to_svg_d(&bezier::transform(path, [0.1, 0.0, 0.0, 0.1, 0.0, 0.0])), String::new()),
        };
        let hex = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
        let paint = if closed {
            format!("fill=\"{hex}\"")
        } else {
            format!(
                "fill=\"none\" stroke=\"{hex}\" stroke-width=\"{width_mm:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\""
            )
        };
        self.next_group += 1;
        let n = self.next_group;
        let id = format!("drawing_{n}_{}", kind.name());
        let group = format!(
            "<g id=\"tl-drawing-{n}\" transform=\"{}\"><path id=\"{id}\" d=\"{d}\" {paint}{extra}/></g>\n",
            super::edit::fmt_matrix(m),
        );
        super::insert_before_root_close(&mut self.xml, &group)?;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        self.shapes
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow!("the drawing has no area or length"))
    }

    /// Add a drawing through points (design units), joined by straight lines.
    pub fn add_drawing(
        &mut self,
        pts: &[P],
        closed: bool,
        color: [u8; 3],
        kind: Kind,
    ) -> Result<usize> {
        if pts.len() < if closed { 3 } else { 2 } {
            bail!("draw at least {} points", if closed { 3 } else { 2 });
        }
        let path = vec![SubPath {
            anchors: pts.iter().map(|&p| Anchor::corner(p)).collect(),
            closed,
        }];
        self.add_drawing_path(&path, color, kind)
    }
}

/// A color for an outline that shows against a shape sewn in `c`: a darker
/// shade of it, or for a shape that's nearly black already, a lighter one.
fn outline_shade(c: [u8; 3]) -> [u8; 3] {
    if c.iter().all(|&v| v < 64) {
        c.map(|v| v + (255 - v) / 2)
    } else {
        c.map(|v| (v as f64 * 0.6).round() as u8)
    }
}

/// A length for an SVG attribute: up to four decimals, no trailing zeros.
fn fmt_len(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

/// How closely the curves fitted to path operations' results follow them
/// (design units: 0.06 mm, twice the 0.03 mm curves are flattened to).
pub(super) const RESULT_TOL: f64 = 0.6;
/// How wide a stroke narrowed to a satin's width is left, units: under the
/// widest a satin's stitches go, by what fitting its new outline with
/// curves can add back.
const NARROWED: f64 = crate::stitch::satin::AUTO_MAX_WIDTH - 2.0;

/// A shape a fill's direction line can be laid in from the Stitch panel's
/// Row Shape menu, so that its rows run that way (see [`Document::lay_rows`]).
/// Each is laid across the fill the way its rows run, from one side to
/// the other through its middle, bulging up the canvas; laid again on a
/// fill that has it, the other way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowShape {
    /// An arc of a circle: rows in arcs.
    Arc,
    /// Two straight halves that meet in a point: rows in chevrons.
    Peak,
    /// Up once and down once: rows in an S.
    Wave,
}

impl RowShape {
    pub const ALL: [RowShape; 3] = [RowShape::Arc, RowShape::Peak, RowShape::Wave];

    /// Its name for agents (`direction_mm`).
    pub fn name(self) -> &'static str {
        match self {
            RowShape::Arc => "arc",
            RowShape::Peak => "peak",
            RowShape::Wave => "wave",
        }
    }

    pub fn from_name(name: &str) -> Option<RowShape> {
        RowShape::ALL.into_iter().find(|r| r.name() == name)
    }
}

/// How far a Peak's halves lean from the way across (rise over run:
/// about 27°): chevrons that read as such, well inside what a fill's
/// rows follow (`stitch::fill::BEND_STEEPEST`).
const PEAK_LEAN: f64 = 0.5;
/// How high a Wave rises and falls, of half the way across: at its
/// steepest, in the middle, it leans about 38°.
const WAVE_RISE: f64 = 0.25;

/// The way across `rings` at `angle` (radians), the way rows at that
/// angle run (`u`), and square to it up the canvas (`up`; `flip`: down;
/// for upright rows, right and left); half the way across (`w`), and the
/// middle. None for a shape too small across to lay a line on.
struct Across {
    u: P,
    up: P,
    w: f64,
    mid: P,
}

fn across(rings: &[Polyline], angle: f64, flip: bool) -> Option<Across> {
    let u = P::new(angle.cos(), angle.sin());
    let up = if flip { u.perp() } else { -u.perp() };
    let span = |d: P| {
        rings
            .iter()
            .flatten()
            .map(|q| q.dot(d))
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (span(u), span(up));
    let w = (x1 - x0) / 2.0;
    if !(w.is_finite() && w >= 1.0) {
        return None;
    }
    let mid = u * ((x0 + x1) / 2.0) + up * ((y0 + y1) / 2.0);
    Some(Across { u, up, w, mid })
}

/// The line of `shape` across `rings` (see [`RowShape`] and [`across`]):
/// its middle point in the middle of them.
fn row_line(rings: &[Polyline], angle: f64, shape: RowShape, flip: bool) -> Option<SubPath> {
    let a = across(rings, angle, flip)?;
    match shape {
        RowShape::Arc => arc_line(rings, &a),
        RowShape::Peak => Some(peak_line(&a)),
        RowShape::Wave => Some(wave_line(&a)),
    }
}

/// A point `x` along the way across and `y` up from the middle.
fn at(a: &Across, x: f64, y: f64) -> P {
    a.mid + a.u * x + a.up * y
}

/// Two straight halves, the middle point a corner at the top: dragged
/// with the Fill Angle tool it stays one (see `curvature_move`).
fn peak_line(a: &Across) -> SubPath {
    let fall = PEAK_LEAN * a.w;
    SubPath {
        anchors: vec![
            Anchor::corner(at(a, -a.w, -fall)),
            Anchor::corner(a.mid),
            Anchor::corner(at(a, a.w, -fall)),
        ],
        closed: false,
    }
}

/// One whole sine wave, up first: its ends, crest, middle and trough,
/// each quarter one curve (the usual cubic for a quarter of a sine).
/// Its crest and trough are smooth points, as the Fill Angle tool bends
/// them.
fn wave_line(a: &Across) -> SubPath {
    // (A quarter of a sine from 0 to its top: the first handle 0.5112 of
    // the way in each direction, scaled; the second level with the top,
    // 1.0581 of π/2 along.)
    let (w, h) = (a.w, WAVE_RISE * a.w);
    let lead = (0.5112 / std::f64::consts::PI * w, 0.5112 * h);
    let level = (0.5 - 1.0581 / std::f64::consts::PI) * w;
    let pt = |x: f64, y: f64| at(a, x, y);
    let anchor = |x: f64, y: f64, h_in: (f64, f64), h_out: (f64, f64)| Anchor {
        p: pt(x, y),
        h_in: pt(x + h_in.0, y + h_in.1),
        h_out: pt(x + h_out.0, y + h_out.1),
    };
    SubPath {
        anchors: vec![
            anchor(-w, 0.0, (0.0, 0.0), lead),
            anchor(-w / 2.0, h, (-level, 0.0), (level, 0.0)),
            anchor(0.0, 0.0, (-lead.0, lead.1), (lead.0, -lead.1)),
            anchor(w / 2.0, -h, (-level, 0.0), (level, 0.0)),
            anchor(w, 0.0, (-lead.0, -lead.1), (0.0, 0.0)),
        ],
        closed: false,
    }
}

/// An arc of a circle, its middle point in the middle and its ends down
/// from there. It bends as far as a fill's rows follow it as it's laid
/// (see `stitch::fill::guided`), up to half a circle, in whole degrees.
/// Three points: its ends and its middle, as a line laid with the Fill
/// Angle tool has.
fn arc_line(rings: &[Polyline], a: &Across) -> Option<SubPath> {
    let Across { u, up, w, mid } = *a;
    // The arc that goes so far round (degrees).
    let arc = |sweep: f64| -> SubPath {
        let half = sweep.to_radians() / 2.0;
        let r = w / half.sin();
        let c = mid - up * r;
        let at = |t: f64| c + (u * t.sin() + up * t.cos()) * r;
        let way = |t: f64| u * t.cos() - up * t.sin();
        // (Each half of it one curve: 4/3 tan(a quarter of its angle)
        // of the radius.)
        let k = r * 4.0 / 3.0 * (half / 4.0).tan();
        let (a, b) = (at(-half), at(half));
        SubPath {
            anchors: vec![
                Anchor {
                    p: a,
                    h_in: a,
                    h_out: a + way(-half) * k,
                },
                Anchor {
                    p: mid,
                    h_in: mid - u * k,
                    h_out: mid + u * k,
                },
                Anchor {
                    p: b,
                    h_in: b - way(half) * k,
                    h_out: b,
                },
            ],
            closed: false,
        }
    };
    // Rows each a circle about its centre; or each the arc moved across
    // the shape, leaning at its ends no more than such rows may.
    let fits = |sweep: f64| {
        (sweep / 2.0).to_radians().tan() <= crate::stitch::fill::BEND_STEEPEST
            || svg::flatten_bez(&vec![arc(sweep)])
                .pop()
                .is_some_and(|(line, _)| crate::stitch::fill::parallel_rows(rings, &line))
    };
    let mut sweep = 180.0;
    if !fits(sweep) {
        let (mut lo, mut hi) = (0.0, 180.0);
        for _ in 0..12 {
            let at = (lo + hi) / 2.0;
            if fits(at) {
                lo = at;
            } else {
                hi = at;
            }
        }
        sweep = lo.floor();
        while sweep >= 1.0 && !fits(sweep) {
            sweep -= 1.0;
        }
    }
    (sweep >= 1.0).then(|| arc(sweep))
}

/// The line down the middle of an outline's biggest part, end to end (see
/// [`Document::follow_shape`]).
fn middle_line(rings: &[Polyline], rule: FillRule) -> Option<SubPath> {
    /// The line keeps this close to the middle found, units: within
    /// what its fill takes for a side its rows run along (see
    /// `fill::Level`).
    const KEEPS: f64 = 1.0;
    let area = |part: &Vec<Polyline>| -> f64 {
        part.first().map_or(0.0, |r| {
            let n = r.len();
            (0..n).map(|k| crate::geom::cross(r[k], r[(k + 1) % n])).sum::<f64>().abs()
        })
    };
    let part = boolean::parts(rings, rule)
        .into_iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)))?;
    bezier::fit_stroke(&crate::stitch::turning::way_through(&part)?, KEEPS, 0, false)
}

/// Whether two lines are the same, point for point and handle for handle,
/// to within what a fill keeps of one (a hundredth of a millimetre) and
/// a little.
fn same_line(a: &SubPath, b: &SubPath) -> bool {
    const NEAR: f64 = 1.0;
    a.anchors.len() == b.anchors.len()
        && a.anchors.iter().zip(&b.anchors).all(|(x, y)| {
            x.p.dist(y.p) <= NEAR && x.h_in.dist(y.h_in) <= NEAR && x.h_out.dist(y.h_out) <= NEAR
        })
}

impl Document {
    /// The area an object covers: its fill, or its stroked line.
    pub(super) fn area(&self, i: usize) -> (Vec<Polyline>, FillRule) {
        match &self.shapes[i].geometry {
            Geometry::Fill { rings, rule } => (rings.clone(), *rule),
            Geometry::Stroke { lines, width } => (
                boolean::stroke_area(lines, (*width).max(1.0)),
                FillRule::NonZero,
            ),
        }
    }

    /// `indices`, and with each filled shape among them its outline (the
    /// stroke of the same element, sewn or not): what goes when the shape
    /// goes. An outline on its own stays one object.
    pub fn with_outlines(&self, indices: &[usize]) -> Vec<usize> {
        let mut out: Vec<usize> = indices.to_vec();
        if indices.len() <= 4 {
            for &i in indices {
                let Some(s) = self.shapes.get(i) else {
                    continue;
                };
                if s.part != Part::Fill || s.id.is_empty() {
                    continue;
                }
                if let Some(o) = self
                    .shapes
                    .iter()
                    .position(|o| o.id == s.id && o.part == Part::Stroke)
                    && !out.contains(&o)
                {
                    out.push(o);
                }
            }
            return out;
        }
        let mut strokes: HashMap<&str, usize> = HashMap::new();
        for (idx, s) in self.shapes.iter().enumerate() {
            if s.part == Part::Stroke && !s.id.is_empty() {
                strokes.entry(s.id.as_str()).or_insert(idx);
            }
        }
        if strokes.is_empty() {
            return out;
        }
        let mut present: std::collections::HashSet<usize> = indices.iter().copied().collect();
        for &i in indices {
            let Some(s) = self.shapes.get(i) else {
                continue;
            };
            if s.part != Part::Fill || s.id.is_empty() {
                continue;
            }
            if let Some(&o) = strokes.get(s.id.as_str())
                && present.insert(o)
            {
                out.push(o);
            }
        }
        out
    }

    pub(super) fn uid_indices(&self, uids: &[usize]) -> Vec<usize> {
        if uids.len() <= 8 {
            self.shapes
                .iter()
                .enumerate()
                .filter(|(_, s)| uids.contains(&s.uid))
                .map(|(i, _)| i)
                .collect()
        } else {
            let set: std::collections::HashSet<usize> = uids.iter().copied().collect();
            self.shapes
                .iter()
                .enumerate()
                .filter(|(_, s)| set.contains(&s.uid))
                .map(|(i, _)| i)
                .collect()
        }
    }

    /// Add a filled shape (design units) just behind object `behind`, in
    /// the group it's part of (or at the end), with the given look. Returns
    /// its id; call `import` and [`Document::sew_before`] (or a caller that
    /// does) afterwards.
    pub(super) fn insert_shape(
        &mut self,
        path: &BezPath,
        behind: Option<usize>,
        name: &str,
    ) -> Result<String> {
        let paint = "fill=\"#000\" fill-rule=\"evenodd\" stroke=\"none\"";
        self.insert_shape_painted(path, behind, name, paint, 3)
    }

    /// [`Document::insert_shape`] with `paint` (the element's paint
    /// attributes: all of them, or it has its group's) in place of a fill,
    /// its path written with up to `places` decimals (of a millimeter).
    pub(super) fn insert_shape_painted(
        &mut self,
        path: &BezPath,
        behind: Option<usize>,
        name: &str,
        paint: &str,
        places: usize,
    ) -> Result<String> {
        let within = match behind {
            Some(i) => self.group_around(&[i])?,
            None => None,
        };
        self.insert_shape_in(path, behind, within.as_deref(), name, paint, places)
    }

    /// [`Document::insert_shape_painted`], just behind what holds object
    /// `behind` in the group `within` (an element's id), or with `None` at
    /// the top of the file.
    pub(super) fn insert_shape_in(
        &mut self,
        path: &BezPath,
        behind: Option<usize>,
        within: Option<&str>,
        name: &str,
        paint: &str,
        places: usize,
    ) -> Result<String> {
        let mut m = self.mm_to_user()?;
        let d = bezier::to_svg_d_to(&bezier::transform(path, [0.1, 0.0, 0.0, 0.1, 0.0, 0.0]), places);
        let (id, at) = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let behind_id = behind.and_then(|i| self.shapes.get(i)).map(|s| s.id.as_str());
            let mut used: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut behind_node = None;
            for n in doc.descendants().filter(|n| n.is_element()) {
                if let Some(nid) = n.attribute("id") {
                    used.insert(nid);
                    if behind_node.is_none() && behind_id == Some(nid) {
                        behind_node = Some(n);
                    }
                }
            }
            let mut k = 2;
            let mut id = format!("{name}_#{k}");
            while used.contains(id.as_str()) {
                k += 1;
                id = format!("{name}_#{k}");
            }
            let at = match behind_id {
                Some(sid) => {
                    let n = behind_node.ok_or_else(|| anyhow!("element {sid} not found"))?;
                    let group = n
                        .ancestors()
                        .skip(1)
                        .find(|a| within.is_some() && a.attribute("id") == within);
                    let holds = group.unwrap_or(doc.root_element());
                    if let Some(g) = group {
                        let back = affine_inv(Self::within_transform(g))
                            .ok_or_else(|| anyhow!("that group has a degenerate transform"))?;
                        m = affine_mul(back, m);
                    }
                    let top = n
                        .ancestors()
                        .filter(|a| a.is_element())
                        .find(|a| a.parent_element().is_some_and(|p| p == holds))
                        .unwrap_or(n);
                    Some(top.range().start)
                }
                None => None,
            };
            (id, at)
        };
        self.next_group += 1;
        let el = format!(
            "<g id=\"tl-drawing-{}\" transform=\"{}\"><path id=\"{}\" d=\"{d}\" {paint}/></g>\n",
            self.next_group,
            super::edit::fmt_matrix(m),
            xml_escape(&id)
        );
        match at {
            Some(at) => {
                let el = {
                    let doc = crate::svg::parse_xml(&self.xml)?;
                    super::among_children(doc.root_element(), &el).into_owned()
                };
                self.xml.insert_str(at, &el);
            }
            None => super::insert_before_root_close(&mut self.xml, &el)?,
        }
        Ok(id)
    }

    /// After `insert_shape` and `import`: have the new shape sewn just
    /// before object `before` (a uid). In a design put in another order
    /// than its file's, a new element is sewn last, over everything, until
    /// it's given a place. Returns the new shape's index; `sync` writes it.
    pub(super) fn sew_before(&mut self, id: &str, before: usize) -> Result<usize> {
        let made = self
            .shapes
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow!("the result has no area"))?;
        let s = self.shapes.remove(made);
        let at = self.shapes.iter().position(|s| s.uid == before).unwrap_or(made);
        self.shapes.insert(at, s);
        Ok(at)
    }

    /// After `insert_shape`: re-read, then give the new shape its look and
    /// its place in the sewing order, just before object `before` (a uid).
    fn finish_new(
        &mut self,
        id: &str,
        before: usize,
        color: [u8; 3],
        params: crate::params::Params,
    ) -> Result<usize> {
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        let i = self.sew_before(id, before)?;
        Self::give_look(&mut self.shapes[i], color, params);
        // Into the SVG at once: the next shape made reads every shape back
        // from it, and this one would come back black with no settings.
        let uid = self.shapes[i].uid;
        self.sync()?;
        self.shapes
            .iter()
            .position(|s| s.uid == uid)
            .ok_or_else(|| anyhow!("the result has no area"))
    }

    /// After `insert_shape`: the new shape takes the place of object `old`
    /// (a uid), which goes. Returns the new shape's uid.
    fn stand_in(
        &mut self,
        id: &str,
        old: usize,
        color: [u8; 3],
        params: crate::params::Params,
    ) -> Result<usize> {
        let n = self.finish_new(id, old, color, params)?;
        let uid = self.shapes[n].uid;
        if let Some(i) = self.shapes.iter().position(|s| s.uid == old) {
            self.delete(i)?;
        }
        Ok(uid)
    }

    pub(super) fn name_of(&self, i: usize) -> String {
        let w = svg::name_words(&self.shapes[i].label);
        if w.is_empty() {
            "shape".into()
        } else {
            w.join("_")
        }
    }

    /// Fill settings for a shape made from object `i`.
    pub(super) fn fill_params(&self, i: usize) -> crate::params::Params {
        let mut p = self.shapes[i].params.clone();
        if !matches!(
            p.kind,
            Some(Kind::Fill | Kind::Contour | Kind::Applique | Kind::Satin)
        ) {
            p.kind = Some(Kind::Fill);
        }
        if self.shapes[i].part == Part::Stroke && p.kind == Some(Kind::Satin) {
            // A satin line outlined is a narrow shape: satin across it.
            p.width = None;
        }
        // (Its direction line is kept from its own origin, and what's made
        // has another: here from the design's, for `give_look` to keep
        // from the new shape's, where it lies.)
        if let Some(line) = crate::design::fill_line_path(&self.shapes[i]) {
            p.guide = crate::design::fill_line_from(&line, P::default());
        }
        if let Some((x, y)) = p.middle {
            let o = self.shapes[i].origin * 0.1;
            p.middle = Some((x + o.x, y + o.y));
        }
        p
    }

    /// Give a shape just made the thread and the settings copied for it
    /// (`fill_params`, `made_params`), its direction line where it was.
    pub(super) fn give_look(s: &mut crate::svg::Shape, color: [u8; 3], mut params: crate::params::Params) {
        if let Some(line) = &mut params.guide {
            let r = |v: f64| (v * 100.0).round() / 100.0;
            for q in line {
                q.x = r(q.x - s.origin.x / 10.0);
                q.y = r(q.y - s.origin.y / 10.0);
            }
        }
        if let Some((x, y)) = &mut params.middle {
            *x = ((*x - s.origin.x / 10.0) * 100.0).round() / 100.0;
            *y = ((*y - s.origin.y / 10.0) * 100.0).round() / 100.0;
        }
        s.color = color;
        s.params = params;
    }

    /// Grow shape `index`'s own outline outward by `d` units all round
    /// (inward, negative): the shape itself, where [`Document::offset_path`]
    /// makes a new one. A satin too thin is widened this way. Not text,
    /// whose outline is its letters'.
    pub fn grow(&mut self, index: usize, d: f64) -> Result<()> {
        let Some(uid) = self.shapes.get(index).map(|s| s.uid) else {
            bail!("no such object");
        };
        if self.lettering(index).is_some() {
            bail!("text is made bolder with its font, not its outline");
        }
        self.sync()?;
        let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
            bail!("no such object");
        };
        let (rings, rule) = self.area(i);
        let path = bezier::from_rings(&boolean::offset(&rings, rule, d), RESULT_TOL);
        if path.is_empty() {
            bail!("nothing left after offsetting");
        }
        self.set_path(i, &path)
    }

    /// Fill in shape `index`'s holes narrower than `across` units (see
    /// [`crate::checks::narrow_holes`]: what the Issues "Gap under"
    /// warning finds), which thread closes up when sewn anyway: a hole cut
    /// in it, or a sliver where two of its outlines overlap. Its outline
    /// is otherwise kept as it is. How many were filled; an error when
    /// there were none.
    pub fn fill_small_holes(&mut self, index: usize, across: f64) -> Result<usize> {
        let Some(uid) = self.shapes.get(index).map(|s| s.uid) else {
            bail!("no such object");
        };
        if self.lettering(index).is_some() {
            bail!("text's letters are its font's");
        }
        self.sync()?;
        let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
            bail!("no such object");
        };
        let Geometry::Fill { rings, rule } = &self.shapes[i].geometry else {
            bail!("only a filled shape has holes");
        };
        let holes = crate::checks::narrow_holes(rings, *rule, across);
        if holes.is_empty() {
            bail!("no holes that small");
        }
        // (The shape, and each hole as a solid over it.)
        let mut parts: Vec<(Vec<Polyline>, FillRule)> = vec![(rings.clone(), *rule)];
        parts.extend(holes.iter().map(|h| (vec![h.clone()], FillRule::NonZero)));
        let rings = boolean::normalize(&boolean::union(&parts), FillRule::EvenOdd);
        let path = bezier::from_rings(&rings, RESULT_TOL);
        if path.is_empty() {
            bail!("nothing left after filling holes");
        }
        self.set_path(i, &path)?;
        Ok(holes.len())
    }

    /// Illustrator's Offset Path: a new filled shape `d` units outside each
    /// object (inside, if negative), behind it. Returns the new indices.
    pub fn offset_path(&mut self, indices: &[usize], d: f64) -> Result<Vec<usize>> {
        self.require_unguided_outlines(indices)?;
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let mut made = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            let (rings, rule) = self.area(i);
            let path = bezier::from_rings(&boolean::offset(&rings, rule, d), RESULT_TOL);
            if path.is_empty() {
                continue;
            }
            let (color, params, name) =
                (self.shapes[i].color, self.fill_params(i), self.name_of(i));
            // (Behind all of it: an outline's own shape too.)
            let of = &self.shapes[i].id;
            let before = self.shapes.iter().find(|s| s.id == *of).map_or(uid, |s| s.uid);
            let id = self.insert_shape(&path, Some(i), &format!("{name}_offset"))?;
            let n = self.finish_new(&id, before, color, params)?;
            made.push(self.shapes[n].uid);
        }
        if made.is_empty() {
            bail!("nothing left after offsetting");
        }
        Ok(self.uid_indices(&made))
    }

    /// Follow Shape: each fill among `indices` is given a direction line
    /// down its own middle, end to end (its biggest part's), so its rows
    /// run the way the shape does, round its bends. The line is a path
    /// like one laid across it by hand, of as few points as keep to the
    /// middle. A shape with no bends to follow (a square, a disc, an
    /// oval, a blot) is sewn straight, the long way across it: an angle,
    /// and no line (see `turning::way_through`). How many were given
    /// one. (Not lettering, whose letters are its font's; nor a shape
    /// with no ends for a line to run between: a ring.)
    pub fn follow_shape(&mut self, indices: &[usize]) -> Result<usize> {
        self.require_editable_paths(indices.iter().copied())?;
        let mut n = 0;
        for &i in indices {
            let Some(path) = self.follow_line(i) else { continue };
            // (A straight middle is an angle: it follows its shape too.)
            crate::design::set_fill_line(&mut self.shapes[i], Some(&path));
            n += 1;
        }
        if n == 0 {
            bail!("nothing selected has a way through it for its rows to follow");
        }
        Ok(n)
    }

    /// The line down the middle of fill `i`, for [`Document::follow_shape`].
    fn follow_line(&self, i: usize) -> Option<SubPath> {
        let Geometry::Fill { rings, rule } = &self.shapes.get(i)?.geometry else {
            return None;
        };
        if self.lettering(i).is_some() {
            return None;
        }
        middle_line(rings, *rule)
    }

    /// Whether fill `i`'s direction line is the one
    /// [`Document::follow_shape`] lays: to be worked out, anywhere (the
    /// middle of a big outline takes a while to find).
    pub fn follows_shape(&self, i: usize) -> impl FnOnce() -> bool + Send + 'static {
        let of = match self.shapes.get(i).map(|s| (&s.geometry, crate::design::fill_line_path(s))) {
            Some((Geometry::Fill { rings, rule }, Some(has))) if self.lettering(i).is_none() => {
                Some((rings.clone(), *rule, has))
            }
            _ => None,
        };
        move || {
            of.is_some_and(|(rings, rule, has)| middle_line(&rings, rule).is_some_and(|l| same_line(&has, &l)))
        }
    }

    /// The Stitch panel's Arc, Peak and Wave: each fill among `indices` is
    /// given a direction line in `shape` (see [`RowShape`]), laid the way
    /// its rows run, through its middle and across all of it, so its rows
    /// run in arcs, chevrons or waves. A fill that has that line already
    /// has it laid the other way. The line is a path like one laid by
    /// hand. How many were given one. (Not lettering, whose letters are
    /// its font's.)
    pub fn lay_rows(&mut self, indices: &[usize], shape: RowShape) -> Result<usize> {
        self.require_editable_paths(indices.iter().copied())?;
        let mut n = 0;
        for &i in indices {
            let Some((rings, angle)) = self.row_frame(i) else {
                continue;
            };
            let Some(over) = row_line(rings, angle, shape, false) else {
                continue;
            };
            let has = crate::design::fill_line_path(&self.shapes[i]);
            let line = if has.is_some_and(|h| same_line(&h, &over)) {
                row_line(rings, angle, shape, true).unwrap_or(over)
            } else {
                over
            };
            crate::design::set_fill_line(&mut self.shapes[i], Some(&line));
            n += 1;
        }
        if n == 0 {
            bail!("nothing selected is a fill to lay a {} across", shape.name());
        }
        Ok(n)
    }

    /// Which of [`RowShape`]'s lines fill `i`'s direction line is, as
    /// [`Document::lay_rows`] laid it, if any; and whether it's the other
    /// way (as laid again).
    pub fn row_shape(&self, i: usize) -> Option<(RowShape, bool)> {
        let (_, angle) = self.row_frame(i)?;
        self.row_shape_at(i, angle)
    }

    /// [`Document::row_shape`], had fill `i`'s rows run at `angle`
    /// (radians).
    fn row_shape_at(&self, i: usize, angle: f64) -> Option<(RowShape, bool)> {
        let (rings, _) = self.row_frame(i)?;
        let has = crate::design::fill_line_path(&self.shapes[i])?;
        RowShape::ALL.into_iter().find_map(|shape| {
            // (Only a line with as many points can be it.)
            let points = match shape {
                RowShape::Wave => 5,
                _ => 3,
            };
            if has.anchors.len() != points {
                return None;
            }
            [false, true].into_iter().find_map(|flip| {
                row_line(rings, angle, shape, flip)
                    .filter(|l| same_line(&has, l))
                    .map(|_| (shape, flip))
            })
        })
    }

    /// Fill `i`'s angle has been set from `from` (degrees) to what it is
    /// now: its direction line goes round with it. An Arc, Peak or Wave
    /// (see [`Document::lay_rows`]) is laid again across the fill at the
    /// new angle, the same way up, so it still reaches from side to side
    /// (and an arc goes as far round as the rows follow it that way); any
    /// other line is turned about the middle of its ends. The angle stays
    /// as it was set. Whether it had a line to turn.
    pub fn turn_line(&mut self, i: usize, from: f64) -> bool {
        let Some(s) = self.shapes.get(i) else {
            return false;
        };
        let to = s.params.fill_angle();
        let Some(line) = crate::design::fill_line_path(s) else {
            return false;
        };
        // (Rows have no way along them: a turn past upright is the
        // shorter one the other way, the line turned over.)
        let raw = to - from;
        let by = if raw.abs() <= 90.0 {
            raw
        } else {
            let by = raw.rem_euclid(180.0);
            if by > 90.0 { by - 180.0 } else { by }
        };
        let over = (raw - by).abs() > 1e-6;
        let laid = match (self.row_frame(i), self.row_shape_at(i, from.to_radians())) {
            (Some((rings, angle)), Some((shape, flip))) => row_line(rings, angle, shape, flip != over),
            _ => {
                let (Some(a), Some(b)) = (line.anchors.first(), line.anchors.last()) else {
                    return false;
                };
                let c = (a.p + b.p) * 0.5;
                let (sin, cos) = by.to_radians().sin_cos();
                let turn = |q: P| {
                    let d = q - c;
                    c + P::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
                };
                Some(SubPath {
                    anchors: line
                        .anchors
                        .iter()
                        .map(|a| Anchor {
                            p: turn(a.p),
                            h_in: turn(a.h_in),
                            h_out: turn(a.h_out),
                        })
                        .collect(),
                    closed: false,
                })
            }
        };
        let Some(laid) = laid else {
            return false;
        };
        let angle = self.shapes[i].params.angle;
        crate::design::set_fill_line(&mut self.shapes[i], Some(&laid));
        self.shapes[i].params.angle = angle;
        true
    }

    /// Fill `i`'s outline and the angle of its rows (radians), for a line
    /// of [`RowShape`]: none for anything but a fill, or lettering.
    fn row_frame(&self, i: usize) -> Option<(&[Polyline], f64)> {
        let s = self.shapes.get(i)?;
        let Geometry::Fill { rings, .. } = &s.geometry else {
            return None;
        };
        if self.lettering(i).is_some() {
            return None;
        }
        Some((rings, s.params.fill_angle().to_radians()))
    }

    /// Object › Path › Narrow to Satin Width: each filled stroke among
    /// `indices` that's wider in places than a satin's stitches go is
    /// drawn in to that width there, both edges toward its middle, and
    /// left as it is everywhere else: sewn as satin, a stitch right
    /// across it, not in rows of shorter ones. How many were narrowed.
    /// (Not lettering, whose letters are its font's; nor a shape that
    /// isn't one stroke, which has no middle to draw in to.)
    pub fn narrow_to_satin(&mut self, indices: &[usize]) -> Result<usize> {
        self.require_editable_paths(indices.iter().copied())?;
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let mut edits: Vec<(usize, BezPath)> = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            let Geometry::Fill { rings, rule } = &self.shapes[i].geometry else {
                continue;
            };
            if self.lettering(i).is_some() {
                continue;
            }
            let mut narrowed = false;
            let mut out: Vec<Polyline> = Vec::new();
            for part in boolean::parts(rings, *rule) {
                let over = crate::stitch::satin::AUTO_MAX_WIDTH;
                match crate::stitch::turning::limit(&part, over, NARROWED) {
                    Some(within) => {
                        narrowed = true;
                        out.extend(boolean::pathfinder(
                            &[(part, FillRule::EvenOdd), (within, FillRule::EvenOdd)],
                            PathOp::Intersect,
                        ));
                    }
                    None => out.extend(part),
                }
            }
            let path = bezier::from_flowing_rings(&out, RESULT_TOL);
            if narrowed && !path.is_empty() {
                edits.push((i, path));
            }
        }
        if edits.is_empty() {
            bail!(
                "nothing selected is a stroke wider than satin stitches go ({:.0} mm)",
                crate::stitch::satin::AUTO_MAX_WIDTH / 10.0
            );
        }
        self.set_paths(&edits)?;
        Ok(edits.len())
    }

    /// Illustrator's Outline Stroke: each stroked line becomes the filled
    /// shape it covers. Returns the new indices.
    pub fn outline_stroke(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        self.require_editable_paths(indices.iter().copied())?;
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .filter(|s| matches!(s.geometry, Geometry::Stroke { .. }))
            .map(|s| s.uid)
            .collect();
        if uids.is_empty() {
            bail!("select a line (a stroke) to outline");
        }
        self.sync()?;
        let mut made = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            let (rings, _) = self.area(i);
            let path = bezier::from_rings(
                &boolean::pathfinder(&[(rings, FillRule::NonZero)], PathOp::Unite),
                RESULT_TOL,
            );
            if path.is_empty() {
                continue;
            }
            let (color, params, name) =
                (self.shapes[i].color, self.fill_params(i), self.name_of(i));
            let id = self.insert_shape(&path, Some(i), &name)?;
            made.push(self.stand_in(&id, uid, color, params)?);
        }
        Ok(self.uid_indices(&made))
    }

    /// Fill lines (strokes) to sew them as `kind`, a fill-type stitch: each
    /// line's path closed (its end joined back to its start, as an open path
    /// is filled) and made a filled shape, keeping its thread, settings,
    /// name and place in the sewing order. However the line was drawn,
    /// even far from closed, it's filled (non-zero: a line that crosses
    /// itself is filled through, not left with holes). Text isn't a line.
    /// Returns the filled shapes' indices.
    pub fn fill_lines(&mut self, indices: &[usize], kind: Kind) -> Result<Vec<usize>> {
        self.require_editable_paths(indices.iter().copied())?;
        let uids: Vec<usize> = indices
            .iter()
            .filter(|&&i| self.lettering(i).is_none())
            .filter_map(|&i| self.shapes.get(i))
            .filter(|s| matches!(s.geometry, Geometry::Stroke { .. }))
            .map(|s| s.uid)
            .collect();
        if uids.is_empty() {
            bail!("select a line (a stroke) to fill");
        }
        self.sync()?;
        let mut made = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            let mut path = self.edit_path(i)?;
            // (Two points with a curve between them still close round an
            // area; two joined straight don't.)
            path.retain(|sp| sp.anchors.len() >= 3 || (sp.anchors.len() == 2 && sp.anchors.iter().any(|a| a.has_handles())));
            if path.is_empty() {
                bail!("a straight line has nothing to fill");
            }
            for sp in &mut path {
                sp.closed = true;
            }
            let mut params = self.shapes[i].params.clone();
            params.kind = Some(kind);
            let (color, name) = (self.shapes[i].color, self.name_of(i));
            let paint = "fill=\"#000\" fill-rule=\"nonzero\" stroke=\"none\"";
            let id = self.insert_shape_painted(&path, Some(i), &name, paint, 3)?;
            made.push(self.stand_in(&id, uid, color, params)?);
        }
        Ok(self.uid_indices(&made))
    }

    /// Move the stroke onto a separate element without flattening its curves.
    /// Leave the fill and its settings, and the outline's sewing order, intact.
    pub fn detach_outlines(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        let mut strokes = self.with_outlines(indices);
        strokes.sort_unstable();
        strokes.dedup();
        strokes.retain(|&i| self.shapes.get(i).is_some_and(|s| s.outline && s.part == Part::Stroke));
        if strokes.is_empty() { bail!("select a shape with an outline"); }
        self.sync()?;
        let tree = self.parsed()?;
        let mut made = Vec::with_capacity(strokes.len());
        let mut edits = Vec::new();
        for &i in &strokes {
            let s = &self.shapes[i];
            if s.params.locked() { bail!("unlock the outline before detaching it"); }
            let Geometry::Stroke { width, lines } = &s.geometry else { bail!("expected a stroke") };
            let mut params = s.params.clone();
            if lines.len() > 1 {
                params.rails = None;
                params.centerlines = Some(true);
            }
            made.push(super::build::Made {
                beside: i, name: format!("{}_outline", self.name_of(i)),
                path: self.usvg_path(&tree, i)?.0, color: s.color,
                params, keep: None, line: Some(*width / 10.),
            });
            edits.push((s.stitches.clone(), s.origin));
        }
        let detached = self.insert_made(made, &strokes)?;
        // (An edited one's needle points stay where they are: its element
        // is a new one, with an origin of its own.)
        for (&i, (stitches, origin)) in detached.iter().zip(edits) {
            let to = self.shapes[i].origin;
            self.set_stitches(i, stitches.and_then(|s| s.rebased(origin, to)));
        }
        Ok(detached)
    }

    /// Two independent lines become a single editable pair of rails.
    pub fn make_ripple(&mut self, indices: &[usize]) -> Result<usize> {
        if !self.can_make_ripple(indices) {
            bail!("select two open lines or one path containing a pair of rails");
        }
        let i = indices[0];
        if indices.len() == 1 {
            self.shapes[i].params.kind = Some(Kind::Ripple);
            return Ok(i);
        }
        self.sync()?;
        let mut path = self.edit_path(i)?;
        path.extend(self.edit_path(indices[1])?);
        let s = &self.shapes[i];
        let made = super::build::Made {
            path, beside: i, name: "Ripples".to_string(), color: s.color,
            params: crate::params::Params {
                kind: Some(Kind::Ripple), len: s.params.len, trim: self.shapes[indices[1]].params.trim,
                stop: self.shapes[indices[1]].params.stop, ..Default::default()
            },
            keep: None, line: Some(0.3),
        };
        Ok(self.insert_made(vec![made], indices)?[0])
    }

    pub fn can_make_ripple(&self, indices: &[usize]) -> bool {
        if !matches!(indices.len(), 1 | 2) || (indices.len() == 2 && indices[0] == indices[1]) {
            return false;
        }
        indices.iter().all(|&i| self.shapes.get(i).is_some_and(|s| {
            s.part == Part::Stroke && !s.outline && !s.params.locked() && self.trace_id(i).is_none()
                && matches!(&s.geometry, Geometry::Stroke { lines, .. }
                    if ((indices.len() == 1 && lines.len() >= 2)
                        || (indices.len() == 2 && lines.len() == 1))
                        && lines.iter().take(2).all(|(l, c)| !c && l.len() >= 2))
        }))
    }

    /// Object › Path › Add Outline: give each filled shape a stroke along
    /// its edge, sewn as `kind` (a running stitch or satin), `width_mm`
    /// wide (as wide as the satin is; a running stitch is a line, and
    /// keeps the width for when it's made satin), in `color` (or a shade
    /// of the shape's own thread that shows against it). The stroke goes on the shape's own
    /// element, so the outline follows the shape when it's moved or
    /// reshaped, and is an object of its own to sew: its own thread, stitch
    /// type and place in the order (it starts right after its shape). Lines,
    /// text and shapes that have an outline already are left alone. Returns
    /// the outlines' indices.
    pub fn add_outline(
        &mut self,
        indices: &[usize],
        kind: Kind,
        width_mm: f64,
        color: Option<[u8; 3]>,
    ) -> Result<Vec<usize>> {
        self.require_editable_paths(indices.iter().copied())?;
        if !matches!(kind, Kind::Run | Kind::Satin) {
            bail!("an outline is a running stitch or satin");
        }
        if !(width_mm.is_finite() && width_mm > 0.0) {
            bail!("an outline needs a width");
        }
        // All or nothing: a refusal part-way leaves the document as it was.
        let mut next = self.clone();
        let made = next.outline_shapes(indices, kind, width_mm.clamp(0.1, 20.0), color)?;
        *self = next;
        Ok(made)
    }

    /// [`Document::add_outline`], on a copy of the document to keep or drop.
    fn outline_shapes(
        &mut self,
        indices: &[usize],
        kind: Kind,
        width_mm: f64,
        color: Option<[u8; 3]>,
    ) -> Result<Vec<usize>> {
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let tree = self.parsed()?;
        // Why nothing was outlined, if nothing is.
        let mut why = "select a filled shape to outline";
        // (element id, the fill's uid, the outline's color)
        let mut wanted: Vec<(String, usize, [u8; 3])> = Vec::new();
        let mut writes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let by_id = super::elements_by_id(&doc);
            // What `<use>` copies are drawn from: a stroke on one of those
            // would be on every copy, which have no settings of their own.
            let copied: std::collections::HashSet<&str> = doc
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "use")
                .flat_map(|n| n.attributes())
                .filter(|a| a.name() == "href")
                .filter_map(|a| a.value().strip_prefix('#'))
                .collect();
            for i in self.uid_indices(&uids) {
                let s = &self.shapes[i];
                if s.id.is_empty() || wanted.iter().any(|(id, ..)| *id == s.id) {
                    continue;
                }
                if !matches!(s.geometry, Geometry::Fill { .. }) || s.part != Part::Fill {
                    why = "a line is a stroke already; select a filled shape";
                    continue;
                }
                if self.lettering(i).is_some() {
                    why = "turn the text into shapes first (Type › Create Outlines)";
                    continue;
                }
                // (One that's hidden or switched off is made anew.)
                let outlined = self.shapes.iter().any(|o| {
                    o.id == s.id
                        && o.part == Part::Stroke
                        && o.params.kind != Some(Kind::Skip)
                        && !o.params.hidden()
                });
                if outlined {
                    why = "that shape has an outline already";
                    continue;
                }
                let Some(&n) = by_id.get(s.id.as_str()) else {
                    continue;
                };
                if n.ancestors().any(|a| {
                    a.is_element()
                        && (a.attribute("id").is_some_and(|id| copied.contains(id))
                            || super::NON_RENDERED.contains(&a.tag_name().name()))
                }) {
                    why = "that shape has copies drawn from it elsewhere in the artwork, which an outline would be on too";
                    continue;
                }
                // (Its own element, of a kind that can be stroked: not a
                // copy drawn by a `<use>`, whose look is the original's.)
                let Ok((_, m)) = self.usvg_path(&tree, i) else {
                    why = "that object can't take an outline of its own";
                    continue;
                };
                // The element's own units to design units (0.1 mm).
                let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
                if !(scale.is_finite() && scale > 1e-9) || width_mm * 10.0 / scale < 1e-4 {
                    why = "that shape is squashed flat";
                    continue;
                }
                let color = color.unwrap_or_else(|| outline_shade(s.color));
                // (Opaque and unbroken, whatever the artwork said of a
                // stroke it didn't show.)
                let stroke = format!(
                    "stroke:#{:02x}{:02x}{:02x};stroke-width:{};stroke-linejoin:round;stroke-opacity:1;stroke-dasharray:none",
                    color[0],
                    color[1],
                    color[2],
                    fmt_len(width_mm * 10.0 / scale)
                );
                let Some(write) = super::stroke_style_write(n, &stroke) else {
                    why = "that object can't take an outline of its own";
                    continue;
                };
                writes.push(write);
                wanted.push((s.id.clone(), s.uid, color));
            }
        }
        if wanted.is_empty() {
            bail!(why);
        }
        // An outline deleted earlier comes back.
        self.removed_parts
            .retain(|(id, part)| !(*part == Part::Stroke && wanted.iter().any(|w| w.0 == *id)));
        let old = self.uid_map(&HashMap::new());
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&old)?;
        let mut made = Vec::new();
        for (id, fill_uid, color) in wanted {
            let Some(at) = self
                .shapes
                .iter()
                .position(|s| s.id == id && s.part == Part::Stroke)
            else {
                bail!("{id} can't take an outline");
            };
            // Its own settings, whatever the shape's are.
            let mut outline = self.shapes.remove(at);
            outline.params = crate::params::Params {
                kind: Some(kind),
                ..Default::default()
            };
            outline.color = color;
            if let Geometry::Stroke { width, .. } = &mut outline.geometry {
                *width = width_mm * 10.0;
            }
            // Sewn right after its shape (which may not be where the
            // document has it, if the order was changed).
            let after = self
                .shapes
                .iter()
                .position(|s| s.uid == fill_uid)
                .map_or(self.shapes.len(), |f| f + 1);
            made.push(outline.uid);
            self.shapes.insert(after, outline);
        }
        self.rev = super::next_rev();
        self.plan_rev = self.rev;
        Ok(self.uid_indices(&made))
    }

    /// Illustrator's Release Compound Path: a `<path>` made of several
    /// separate shapes becomes a group of one `<path>` per shape, each with
    /// the original's paint, transform and stitch settings, so each can be
    /// set up on its own. Holes stay with the shape they cut into (a ring
    /// stays a ring). Returns the new objects' indices and the new groups'
    /// ids.
    pub fn release_compound(&mut self, indices: &[usize]) -> Result<(Vec<usize>, Vec<String>)> {
        self.release_as(indices, &|_| None)
    }

    /// [`Document::release_compound`], into the pieces `apart` makes of a
    /// path where it says.
    pub(super) fn release_as(
        &mut self,
        indices: &[usize],
        apart: &dyn Fn(&BezPath) -> Option<Vec<BezPath>>,
    ) -> Result<(Vec<usize>, Vec<String>)> {
        self.require_unguided_outlines(indices)?;
        self.sync()?;
        let mut ids: Vec<String> = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        for &i in indices {
            let Some(s) = self.shapes.get(i) else {
                continue;
            };
            if self.lettering(i).is_some() || !seen_ids.insert(s.id.as_str()) {
                continue;
            }
            ids.push(s.id.clone());
        }
        let mut shapes_by_id: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, s) in self.shapes.iter().enumerate() {
            shapes_by_id.entry(s.id.as_str()).or_default().push(i);
        }
        let tree = self.parsed()?;
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let mut used: std::collections::HashSet<String> =
            by_id.keys().map(|s| (*s).to_string()).collect();
        let mut next_suffix: HashMap<String, usize> = HashMap::new();
        let mut unique = |base: &str| {
            let k = next_suffix.entry(base.to_string()).or_insert(1);
            let mut id = format!("{base}_#{}", *k);
            while used.contains(&id) {
                *k += 1;
                id = format!("{base}_#{}", *k);
            }
            *k += 1;
            used.insert(id.clone());
            id
        };
        let mut writes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        // New (element id, part) -> the look it inherits.
        let mut looks: HashMap<(String, Part), ([u8; 3], crate::params::Params)> = HashMap::new();
        let mut groups = Vec::new();
        for id in &ids {
            let Some(id_shapes) = shapes_by_id.get(id.as_str()) else {
                continue;
            };
            let i = id_shapes[0];
            let Ok((path, m)) = self.usvg_path(&tree, i) else {
                continue;
            };
            let pieces = apart(&path).unwrap_or_else(|| split_pieces(&path));
            if pieces.len() < 2 {
                continue;
            }
            let Some(inv) = affine_inv(m) else { continue };
            let Some(&n) = by_id.get(id.as_str()) else {
                continue;
            };
            if n.tag_name().name() != "path" {
                continue;
            }
            // Everything but the id and the path data goes onto each piece.
            let mut attrs = String::new();
            for a in n.attributes() {
                if a.namespace().is_none() && (a.name() == "id" || a.name() == "d") {
                    continue;
                }
                attrs.push(' ');
                attrs.push_str(&self.xml[a.range()]);
            }
            let name = self.name_of(i);
            let gid = unique(&name);
            let mut el = format!("<g id=\"{}\">", xml_escape(&gid));
            // Numbered, so the pieces read apart in the Objects list.
            for (k, piece) in pieces.iter().enumerate() {
                let pid = unique(&format!("{name}_{}", k + 1));
                let d = bezier::to_svg_d(&bezier::transform(piece, inv));
                el.push_str(&format!(
                    "<path id=\"{}\"{attrs} d=\"{}\"/>",
                    xml_escape(&pid),
                    xml_escape(&d)
                ));
                for &si in id_shapes {
                    let s = &self.shapes[si];
                    looks
                        .entry((pid.clone(), s.part))
                        .or_insert_with(|| (s.color, s.params.clone()));
                }
            }
            el.push_str("</g>");
            writes.push((n.range(), el));
            groups.push(gid);
        }
        drop(by_id);
        drop(doc);
        if writes.is_empty() {
            bail!("select a path made of separate shapes (a compound path)");
        }
        let map = self.uid_map(&HashMap::new());
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&map)?;
        let mut made = Vec::with_capacity(looks.len());
        for s in &mut self.shapes {
            if let Some((color, params)) = looks.remove(&(s.id.clone(), s.part)) {
                s.color = color;
                s.params = params;
                made.push(s.uid);
            }
        }
        // (Sewn where what they're made of was: in a design put in another
        // order than its file's, new elements are read in last.)
        if self.shapes.iter().any(|s| s.params.order.is_some()) {
            self.shapes.sort_by_key(|s| s.params.order.unwrap_or(u32::MAX));
        }
        Ok((self.uid_indices(&made), groups))
    }

    /// Illustrator's Simplify: fewer points, smooth curves, within `tol`
    /// units of the original outline.
    pub fn simplify_paths(&mut self, indices: &[usize], tol: f64) -> Result<usize> {
        self.require_editable_paths(indices.iter().copied())?;
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        let mut removed = 0;
        let mut seen = std::collections::HashSet::new();
        let mut edits = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            if !seen.insert(self.shapes[i].id.clone()) {
                continue;
            }
            let path = self.edit_path(i)?;
            let before: usize = path.iter().map(|sp| sp.anchors.len()).sum();
            let simple = bezier::simplify(&path, tol);
            let after: usize = simple.iter().map(|sp| sp.anchors.len()).sum();
            if after < before && !simple.is_empty() {
                edits.push((i, simple));
                removed += before - after;
            }
        }
        self.set_paths(&edits)?;
        Ok(removed)
    }

    /// Round the corners of the objects at `indices` (Illustrator's Round
    /// Corners): `radius` in design units, each fitted so the rounds never
    /// pass each other. `only`, when not empty, limits it to the corners
    /// those points (of a single object, as its path is drawn) belong to.
    /// Returns how many corners it's for.
    ///
    /// The corners are the object's live ones ([`Document::live_corners`]):
    /// the ones still sharp and the ones rounded already, by their handles
    /// or by this, which all take `radius` (0 makes them sharp again) and
    /// stay live. An inverted round or a chamfer is cut into the path
    /// instead, in place of any round the corner had, and its points are
    /// ordinary points from then on.
    pub fn round_corners(
        &mut self,
        indices: &[usize],
        radius: f64,
        kind: bezier::CornerKind,
        only: &[bezier::AnchorRef],
    ) -> Result<usize> {
        self.require_editable_paths(indices.iter().copied())?;
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        let radius = radius.max(0.0);
        let mut count = 0;
        let mut seen = std::collections::HashSet::new();
        let mut cut: Vec<(usize, BezPath)> = Vec::new();
        let mut live_ones: Vec<(usize, LiveCorners)> = Vec::new();
        for uid in uids {
            let Some(i) = self.shapes.iter().position(|s| s.uid == uid) else {
                continue;
            };
            if !seen.insert(self.shapes[i].id.clone()) {
                continue;
            }
            let drawn = self.edit_path(i)?;
            // (Text has no live corners until it's rounded: its outline.)
            let live = self
                .live_corners(i)
                .unwrap_or_else(|_| LiveCorners::plain(drawn.clone()));
            // The corners asked for: all of them, or those the points in
            // `only` are of (found by where they are: a path read back
            // from the file may have dropped a doubled point).
            let (as_drawn, from) = live.path_from();
            let asked: Option<Vec<bezier::AnchorRef>> = (!only.is_empty()).then(|| {
                only.iter()
                    .filter_map(|&(s, a)| {
                        let p = drawn.get(s)?.anchors.get(a)?.p;
                        let sp = as_drawn.get(s)?;
                        (0..sp.anchors.len())
                            .map(|k| (k, sp.anchors[k].p.dist(p)))
                            .min_by(|x, y| x.1.total_cmp(&y.1))
                            .filter(|(_, d)| *d < 0.05)
                            .map(|(k, _)| (s, from[s][k]))
                    })
                    .collect()
            });
            let corners: Vec<bezier::AnchorRef> = bezier::path_corners(&live.base)
                .iter()
                .map(|c| c.at_ref)
                .filter(|r| asked.as_ref().is_none_or(|a| a.contains(r)))
                .collect();
            if corners.is_empty() {
                continue;
            }
            count += corners.len();
            let round = kind == bezier::CornerKind::Round;
            let mut next = live.clone();
            for &c in &corners {
                next.set_radius(c, if round { radius } else { 0.0 });
            }
            if round || radius <= 0.0 {
                if next != live {
                    live_ones.push((uid, next));
                }
                continue;
            }
            // Cut another way: into the path as it is with those corners
            // sharp (the others keeping their rounds, as ordinary points).
            let (sharp, from) = next.path_from();
            let mut at: Vec<bezier::AnchorRef> = Vec::new();
            for (s, of) in from.iter().enumerate() {
                for (k, b) in of.iter().enumerate() {
                    if corners.contains(&(s, *b)) {
                        at.push((s, k));
                    }
                }
            }
            let out =
                bezier::cut_corners(&sharp, |r| if at.contains(&r) { radius } else { 0.0 }, kind);
            cut.push((uid, out));
        }
        let uid_at: HashMap<usize, usize> = self
            .shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.uid, i))
            .collect();
        let mut batch: Vec<(usize, BezPath, Option<&LiveCorners>)> =
            Vec::with_capacity(cut.len() + live_ones.len());
        for (uid, p) in cut {
            if let Some(&i) = uid_at.get(&uid) {
                batch.push((i, p, None));
            }
        }
        for (uid, live) in &live_ones {
            if let Some(&i) = uid_at.get(uid) {
                if live.is_plain() {
                    batch.push((i, live.base.clone(), None));
                } else {
                    batch.push((i, live.path(), Some(live)));
                }
            }
        }
        for (i, path, _) in &batch {
            if let Some(g) = self.shapes[*i].satin_guides.as_mut() {
                g.reproject(path.clone());
            }
        }
        self.write_paths(&batch)?;
        Ok(count)
    }

    /// The radius the corners of the objects at `indices` are rounded with
    /// (design units): the largest any is drawn at, or `None` when they're
    /// all sharp. What Round Corners… starts from, so that it says what
    /// the corners' handles have set.
    pub fn corner_radius(&self, indices: &[usize]) -> Option<f64> {
        indices
            .iter()
            .filter_map(|&i| self.live_corners(i).ok())
            .flat_map(|live| {
                bezier::fitted_radii(&live.base, |r| live.radius(r))
                    .into_iter()
                    .map(|(_, r)| r)
            })
            .filter(|r| *r > 1e-6)
            .max_by(f64::total_cmp)
    }
}

impl Document {
    /// Whether Simplify Design may unite object `i` with its neighbors: a
    /// filled shape of its own (not lettering, not half of an element with
    /// an outline too), sewn, not locked, and sewn as stitches that one
    /// bigger shape could be (not an appliqué or a pattern of threads).
    fn unitable(&self, i: usize, id_counts: &HashMap<&str, usize>) -> bool {
        let s = &self.shapes[i];
        matches!(s.geometry, Geometry::Fill { .. })
            && !matches!(
                s.params.kind,
                Some(
                    Kind::Skip
                        | Kind::Applique
                        | Kind::Cross
                        | Kind::Tartan
                        | Kind::Manual
                        | Kind::Photo
                )
            )
            && !s.params.hidden()
            && !s.params.locked()
            && self.lettering(i).is_none()
            && id_counts.get(s.id.as_str()).copied() == Some(1)
    }

    /// The next layers to unite: filled shapes in one thread that sew one
    /// after another (nothing in another thread between them) and touch,
    /// as indices in sewing order; with `alike`, only ones sewn as the
    /// same stitch type. `None` when there are none left.
    fn touching_run(&self, alike: bool, from: usize) -> Option<(usize, Vec<usize>)> {
        let sewn = |s: &svg::Shape| s.params.kind != Some(Kind::Skip) && !s.params.hidden();
        let n = self.shapes.len();
        let mut id_counts: HashMap<&str, usize> = HashMap::with_capacity(n);
        for s in &self.shapes {
            *id_counts.entry(s.id.as_str()).or_insert(0) += 1;
        }
        let mut start = from;
        while start < n {
            if !sewn(&self.shapes[start]) || !self.unitable(start, &id_counts) {
                start += 1;
                continue;
            }
            // A run: contiguous unitable sewn shapes of one thread (stopped by
            // another color, a machine stop, or any non-unitable sewn layer
            // such as an outline, lettering, appliqué or photo so uniting
            // never moves an upper fill underneath an intervening layer).
            let color = self.shapes[start].color;
            let mut end = start;
            while end < n {
                let s = &self.shapes[end];
                if sewn(s) {
                    if s.color != color || !self.unitable(end, &id_counts) {
                        break;
                    }
                    end += 1;
                    if s.params.stop == Some(true) {
                        break;
                    }
                } else {
                    end += 1;
                }
            }
            let run: Vec<usize> = (start..end)
                .filter(|&i| sewn(&self.shapes[i]) && self.unitable(i, &id_counts))
                .collect();
            if run.len() >= 2 {
                let areas: Vec<(Vec<Polyline>, FillRule)> =
                    run.iter().map(|&i| self.area(i)).collect();
                let boxes: Vec<crate::geom::Bounds> = areas
                    .iter()
                    .map(|(rings, _)| {
                        let mut b = crate::geom::Bounds::empty();
                        rings.iter().flatten().for_each(|&p| b.add(p));
                        b
                    })
                    .collect();
                // Touching: within a tenth of a millimetre of overlapping.
                let kind = |k: usize| self.shapes[run[k]].params.kind.unwrap_or(Kind::Fill);
                let mut grown: Vec<Option<Vec<Polyline>>> = vec![None; run.len()];
                let mut near = |a: usize, b: usize| {
                    let (x, y) = (&boxes[a], &boxes[b]);
                    if (alike && kind(a) != kind(b))
                        || x.is_empty()
                        || y.is_empty()
                        || x.min.x > y.max.x + 1.0
                        || y.min.x > x.max.x + 1.0
                        || x.min.y > y.max.y + 1.0
                        || y.min.y > x.max.y + 1.0
                    {
                        return false;
                    }
                    let g = grown[a]
                        .get_or_insert_with(|| boolean::offset(&areas[a].0, areas[a].1, 1.0));
                    !boolean::pathfinder(
                        &[(g.clone(), FillRule::NonZero), areas[b].clone()],
                        PathOp::Intersect,
                    )
                    .is_empty()
                };
                // Connected components of touching shapes, each visited once.
                let mut visited = vec![false; run.len()];
                for first in 0..run.len() {
                    if visited[first] {
                        continue;
                    }
                    let mut group = vec![first];
                    visited[first] = true;
                    let mut k = 0;
                    while k < group.len() {
                        for other in 0..run.len() {
                            if !visited[other] && near(group[k], other) {
                                visited[other] = true;
                                group.push(other);
                            }
                        }
                        k += 1;
                    }
                    if group.len() >= 2 {
                        group.sort_unstable();
                        return Some((start, group.into_iter().map(|k| run[k]).collect()));
                    }
                }
            }
            start = end.max(start + 1);
        }
        None
    }

    /// Simplify Design's unite: layers that touch, sew one after another
    /// and share a thread become one shape. It's the biggest of them, grown
    /// to cover the rest (so it keeps its name, its group and its stitch
    /// settings), where the first of them was in the sewing order. They're
    /// one color already, so nothing looks different from a distance; what
    /// goes is the stitching under and between them. Returns how many
    /// layers went. With `alike`, only layers sewn as the same stitch type
    /// unite (a satin on a fill stays a satin on a fill).
    pub(super) fn unite_touching(&mut self, alike: bool) -> Result<usize> {
        self.sync()?;
        let mut gone = 0;
        let mut resume = 0;
        // (Each pass unites one group, so this ends: layers only go.)
        while let Some((run_start, idx)) = self.touching_run(alike, resume) {
            resume = run_start;
            let parts: Vec<(Vec<Polyline>, FillRule)> = idx.iter().map(|&i| self.area(i)).collect();
            let size = |(rings, _): &(Vec<Polyline>, FillRule)| {
                let mut b = crate::geom::Bounds::empty();
                rings.iter().flatten().for_each(|&p| b.add(p));
                if b.is_empty() {
                    0.0
                } else {
                    b.width() * b.height()
                }
            };
            let biggest = (0..idx.len())
                .max_by(|&a, &b| size(&parts[a]).total_cmp(&size(&parts[b])))
                .map_or(idx[0], |k| idx[k]);
            let path = bezier::from_rings(&boolean::pathfinder(&parts, PathOp::Unite), RESULT_TOL);
            if path.is_empty() {
                break;
            }
            let keep = self.shapes[biggest].uid;
            let rest: Vec<usize> = idx
                .iter()
                .filter(|&&i| i != biggest)
                .map(|&i| self.shapes[i].uid)
                .collect();
            let slot = idx[0];
            self.set_paths(&[(biggest, path)])?;
            let doomed = self.uid_indices(&rest);
            self.delete_many(&doomed)?;
            // Where the first of them was.
            if let Some(at) = self.shapes.iter().position(|s| s.uid == keep)
                && at != slot.min(self.shapes.len() - 1)
            {
                let made = self.shapes.remove(at);
                self.shapes.insert(slot.min(self.shapes.len()), made);
            }
            self.sync()?;
            gone += rest.len();
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::svg::Geometry;

    #[test]
    fn detached_outline_survives_reopening_and_can_be_cut_independently() {
        let mut doc = Document::from_svg(ART, "flower", None).unwrap();
        let before = bounds(&doc, 0);
        doc.shapes[1].params.kind = Some(Kind::Satin);
        doc.shapes[1].params.edge_a = Some(21.);
        let strokes = doc.detach_outlines(&[0, 1]).unwrap();
        assert_eq!(strokes.len(), 1);
        let i = strokes[0];
        assert!(!doc.shapes[i].outline);
        assert_eq!(doc.shapes[i].params.edge_a, Some(21.));
        let mut doc = Document::from_svg(&doc.to_svg().unwrap(), "flower", None).unwrap();
        assert_eq!(doc.shapes.len(), 3);
        let i = doc.shapes.iter().position(|s| s.params.kind == Some(Kind::Satin)).unwrap();
        assert_eq!(doc.shapes[i].color, [0; 3]);
        assert_eq!(doc.shapes[i].params.edge_a, Some(21.));
        let after = bounds(&doc, i);
        assert!(after.min.dist(before.min) < 0.1 && after.max.dist(before.max) < 0.1);
        let open = doc.scissors(i, 0, 0, 0.5).unwrap();
        assert_eq!(open.len(), 1);
        let pieces = doc.scissors(open[0], 0, 1, 0.5).unwrap();
        assert_eq!(pieces.len(), 2);
        doc.delete(pieces[0]).unwrap();
        assert_eq!(doc.shapes.len(), 3);
        let fill = doc.shapes.iter().position(|s| s.part == Part::Fill).unwrap();
        assert_eq!(bounds(&doc, fill).min, before.min);
        assert_eq!(bounds(&doc, fill).max, before.max);
        assert!(doc.shapes.iter().all(|s| !s.outline));
    }

    #[test]
    fn a_detached_outlines_edited_stitches_stay_where_they_were() {
        use crate::edited::{Layer, Stitches};
        for tr in ["", "translate(25,10)", "rotate(35 25 25)", "translate(20,20) scale(1.2)"] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80"><g transform="{tr}"><rect id="flower" x="4" y="2" width="20" height="15" fill="#0000c8" stroke="#000000" stroke-width="0.3"/></g></svg>"##
            );
            let mut doc = Document::from_svg(&svg, "t", None).unwrap();
            let mut runs = doc.plan().shape_stitches(1);
            runs[0][2].x += 1.0;
            let second = runs[0].split_off(4);
            runs.push(second);
            let layers = [vec![Layer::Underlay; runs[0].len()]];
            let origin = doc.shapes[1].origin;
            doc.set_stitches(1, Stitches::stepped_at_origin(&runs, &layers, &[false, true], origin));
            let check = |doc: &Document, i: usize| {
                let s = doc.shapes[i].stitches.as_ref().expect("still edited");
                assert_eq!(s.stops(), [false, true]);
                assert!(s.layers()[0].iter().all(|l| *l == Layer::Underlay));
                let now = s.placed(doc.shapes[i].origin);
                assert_eq!(now.iter().map(Vec::len).collect::<Vec<_>>(), runs.iter().map(Vec::len).collect::<Vec<_>>());
                for (a, b) in now.iter().flatten().zip(runs.iter().flatten()) {
                    assert!(a.dist(*b) < 0.15, "{tr:?}: {b:?} went to {a:?}");
                }
            };
            let before = doc.clone();
            let i = doc.detach_outlines(&[0]).unwrap()[0];
            assert!(doc.drop_stale_stitches(&before).is_empty());
            check(&doc, i);
            check(&Document::from_svg(&doc.to_svg().unwrap(), "t", None).unwrap(), i);
        }
    }

    #[test]
    fn two_lines_make_one_editable_ripple_and_keep_their_rows() {
        let xml = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
          <path d="M2 10 H50" fill="none" stroke="#0099aa"/>
          <path d="M50 24 H2" fill="none" stroke="#aa0099"/>
        </svg>"##;
        let mut d = Document::from_svg(xml, "lines", None).unwrap();
        let i = d.make_ripple(&[0,1]).unwrap();
        assert_eq!(d.shapes.len(), 1);
        d.shapes[i].params.ripple_lines = Some(13.);
        d.shapes[i].params.ripple_reverse = Some(true);
        let d = Document::from_svg(&d.to_svg().unwrap(), "saved", None).unwrap();
        assert_eq!(d.shapes[0].color, [0,153,170]);
        let p = &d.shapes[0].params;
        assert_eq!(p.kind, Some(Kind::Ripple));
        assert_eq!(p.ripple_count(), 13);
        assert_eq!(p.ripple_reverse, Some(true));
        assert_eq!(d.edit_path(0).unwrap().len(), 2);
        assert!(d.plan().stitch_count() > 150);
    }

    #[test]
    fn inkstitch_ripple_import_requires_a_pair_of_open_rails() {
        let xml = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkstitch="http://inkstitch.org/namespace" width="60mm" height="40mm" viewBox="0 0 60 40">
          <path id="pair" d="M2 10 H50 M50 24 H2" fill="none" stroke="#0099aa" inkstitch:stroke_method="ripple_stitch" inkstitch:line_count="11" inkstitch:reverse="true"/>
          <path id="one" d="M2 30 H50" fill="none" stroke="#aa0099" inkstitch:stroke_method="ripple_stitch"/>
        </svg>"##;
        let d = Document::from_svg(xml, "lines", None).unwrap();
        let p = &d.shapes[0].params;
        assert_eq!(p.kind, Some(Kind::Ripple));
        assert_eq!(p.ripple_count(), 11);
        assert_eq!(p.ripple_reverse, Some(true));
        assert_eq!(d.shapes[1].params.kind, Some(Kind::Run));
    }

    const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
      <g transform="translate(5 5)">
        <circle id="dot" cx="10" cy="10" r="6" fill="#c00" stroke="#000" stroke-width="0.5" transform="rotate(10 10 10)"/>
        <path id="wave" d="M20 20 L40 20" stroke="#00c" fill="none" stroke-width="0.4"/>
      </g>
    </svg>"##;

    fn bounds(d: &Document, i: usize) -> crate::geom::Bounds {
        let mut b = crate::geom::Bounds::empty();
        match &d.shapes[i].geometry {
            Geometry::Fill { rings, .. } => rings.iter().flatten().for_each(|&p| b.add(p)),
            Geometry::Stroke { lines, .. } => {
                lines.iter().flat_map(|(l, _)| l).for_each(|&p| b.add(p))
            }
        }
        b
    }

    /// A hole too narrow to stay open is filled in; a wider one stays, and
    /// so does the outline round them. Nothing that small: nothing done.
    #[test]
    fn small_holes_are_filled_and_wide_ones_kept() {
        // (A 20 mm square, a 0.5 mm hole and a 4 mm one, both cut out by
        // even-odd; and a speck inside the narrow hole.)
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
          <path id="card" fill="#c00" fill-rule="evenodd"
            d="M0 0H20V20H0Z M3 3H3.5V3.5H3Z M10 10H14V14H10Z M3.2 3.2H3.3V3.3H3.2Z"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let holes = |d: &Document| match &d.shapes[0].geometry {
            Geometry::Fill { rings, rule } => boolean::parts(rings, *rule).iter().map(|p| p.len() - 1).sum::<usize>(),
            _ => unreachable!(),
        };
        assert_eq!(holes(&d), 2);
        let before = bounds(&d, 0);
        assert!(d.fill_small_holes(0, 10.0).unwrap() >= 1);
        assert_eq!(holes(&d), 1, "the 4 mm hole stays");
        let after = bounds(&d, 0);
        assert!((before.width() - after.width()).abs() < 0.5 && (before.height() - after.height()).abs() < 0.5);
        assert!(d.fill_small_holes(0, 10.0).is_err(), "none left that small");
        // (Kept on saving and reopening.)
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(holes(&again), 1);
    }

    #[test]
    fn a_drawing_added_to_a_reopened_file_is_its_own() {
        // What ZigZag adds is numbered, and the numbers start with each
        // session: after the ones in the file, not over them.
        let square = |x: f64| {
            [
                P::new(x, 0.0),
                P::new(x + 100.0, 0.0),
                P::new(x + 100.0, 100.0),
                P::new(x, 100.0),
            ]
        };
        let mut d = Document::empty();
        d.add_drawing(&square(0.0), true, [0, 0, 0], Kind::Fill)
            .unwrap();
        d.add_drawing(&square(200.0), true, [0, 0, 0], Kind::Fill)
            .unwrap();
        let mut again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let i = again
            .add_drawing(&square(400.0), true, [0, 0, 0], Kind::Fill)
            .unwrap();
        // The shape answered for is the new one, furthest along.
        assert_eq!(again.shapes.len(), 3);
        let furthest = (0..3)
            .max_by(|&a, &b| {
                let x = |k| bounds(&again, k).center().x;
                x(a).total_cmp(&x(b))
            })
            .unwrap();
        assert_eq!(i, furthest);
        // And no id, a shape's or a group's, is in the file twice.
        let ids = |d: &Document| -> Vec<String> {
            let doc = crate::svg::parse_xml(&d.xml).unwrap();
            doc.descendants()
                .filter_map(|n| n.attribute("id").map(str::to_string))
                .collect()
        };
        let all = ids(&again);
        let once: std::collections::HashSet<&String> = all.iter().collect();
        assert_eq!(once.len(), all.len(), "{all:?}");
        // So it opens again as it was saved, nothing renamed to tell two apart.
        let third = Document::from_svg(&again.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(ids(&third), all);
    }

    #[test]
    fn a_previewed_path_is_the_geometry_setting_it_gives() {
        // A fill with an outline, moved and turned: one path, two shapes.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
          <rect id="box" x="10" y="8" width="30" height="20" fill="#c00" stroke="#000" stroke-width="1" transform="rotate(8 20 20)"/>
        </svg>"##;
        let mut shown = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(shown.shapes.len(), 2);
        let xml = shown.xml.clone();
        let round = bezier::cut_corners(
            &shown.edit_path(0).unwrap(),
            |_| 30.0,
            bezier::CornerKind::Round,
        );
        let mut set = shown.clone();
        shown.preview_path(0, &round);
        assert_eq!(shown.xml, xml, "the SVG isn't touched");
        set.set_path(0, &round).unwrap();
        let pts = |d: &Document, i: usize| -> Vec<P> {
            match &d.shapes[i].geometry {
                Geometry::Fill { rings, .. } => rings.concat(),
                Geometry::Stroke { lines, .. } => {
                    assert!(lines.iter().all(|(_, closed)| *closed));
                    lines.iter().flat_map(|(l, _)| l.clone()).collect()
                }
            }
        };
        for i in 0..2 {
            let (a, b) = (pts(&shown, i), pts(&set, i));
            assert!(a.len() > 8, "curves, flattened");
            assert_eq!(a.len(), b.len(), "shape {i}");
            for (p, q) in a.iter().zip(&b) {
                assert!(p.dist(*q) < 0.05, "{p:?} vs {q:?}");
            }
        }
    }

    #[test]
    fn release_compound_path_splits_shapes_and_keeps_holes() {
        // Three separate squares in one path; the first has a square hole.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="20mm" viewBox="0 0 60 20">
          <path id="pills" fill="#420" fill-rule="evenodd" transform="translate(1 1)"
            d="M0 0H16V16H0Z M4 4H12V12H4Z M20 0H36V16H20Z M40 0H56V16H40Z"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 1);
        d.shapes[0].params.angle = Some(45.0);
        let before = bounds(&d, 0);
        let (made, groups) = d.release_compound(&[0]).unwrap();
        assert_eq!(made.len(), 3, "one object per separate shape");
        assert_eq!(groups.len(), 1);
        let mut rings: Vec<usize> = made
            .iter()
            .map(|&i| match &d.shapes[i].geometry {
                Geometry::Fill { rings, .. } => rings.len(),
                _ => 0,
            })
            .collect();
        rings.sort();
        assert_eq!(rings, vec![1, 1, 2], "the hole stays with its square");
        let mut after = crate::geom::Bounds::empty();
        for &i in &made {
            assert_eq!(
                d.shapes[i].params.angle,
                Some(45.0),
                "settings carried over"
            );
            assert_eq!(d.shapes[i].color, [0x44, 0x22, 0x00]);
            assert_eq!(d.shapes[i].groups.last(), Some(&groups[0]));
            let b = bounds(&d, i);
            after.add(b.min);
            after.add(b.max);
        }
        assert!((after.min - before.min).len() < 0.5 && (after.max - before.max).len() < 0.5);
        let out = d.to_svg().unwrap();
        assert!(out.contains(&format!("<g id=\"{}\"", groups[0])), "{out}");
        assert!(
            d.release_compound(&made[..1]).is_err(),
            "a single shape has nothing to release"
        );
    }

    #[test]
    fn editing_points_round_trips_through_the_svg() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let i = d.shapes.iter().position(|s| s.id == "wave").unwrap();
        let uid = d.shapes[i].uid;
        let mut p = d.edit_path(i).unwrap();
        assert_eq!(p[0].anchors.len(), 2);
        let b0 = bounds(&d, i);
        // Bend it: pull the first point's handle down 50 units (5 mm).
        let a = p[0].anchors[0].p;
        p[0].anchors[0].h_out = a + P::new(30.0, 50.0);
        d.set_path(i, &p).unwrap();
        let i = d.shapes.iter().position(|s| s.uid == uid).unwrap();
        let b1 = bounds(&d, i);
        assert!(b1.max.y > b0.max.y + 10.0, "it curves down now");
        let again = d.edit_path(i).unwrap();
        assert!((again[0].anchors[0].h_out - p[0].anchors[0].h_out).len() < 0.05);
        assert!(d.to_svg().unwrap().contains(" C"));
    }

    #[test]
    fn a_circle_becomes_a_path_keeping_paint_and_transform() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let n = d.shapes.len();
        let i = d.shapes.iter().position(|s| s.id == "dot").unwrap();
        let uid = d.shapes[i].uid;
        let b0 = bounds(&d, i);
        let mut p = d.edit_path(i).unwrap();
        assert_eq!(p[0].anchors.len(), 4);
        // Unchanged: the same shape, now as a path.
        d.set_path(i, &p).unwrap();
        let i = d.shapes.iter().position(|s| s.uid == uid).unwrap();
        let b1 = bounds(&d, i);
        assert!((b1.min - b0.min).len() < 0.5 && (b1.max - b0.max).len() < 0.5);
        let xml = d.to_svg().unwrap();
        assert!(!xml.contains("<circle"), "{xml}");
        assert!(xml.contains("rotate(10 10 10)") && xml.contains("fill=\"#c00\""));
        assert_eq!(d.shapes.len(), n, "fill and outline both still there");
        // Drag a point out.
        p[0].anchors[0].p = p[0].anchors[0].p + P::new(40.0, 0.0);
        d.set_path(i, &p).unwrap();
        let i = d.shapes.iter().position(|s| s.uid == uid).unwrap();
        assert!(bounds(&d, i).width() > b0.width() + 20.0);
    }

    #[test]
    fn lettering_reads_as_its_glyph_outlines() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let spec = super::super::TextSpec {
            text: "A".into(),
            ..Default::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let p = d.edit_path(i).unwrap();
        assert_eq!(p.len(), 2, "an A: outer ring and its hole");
        assert!(d.lettering(i).is_some(), "reading doesn't change it");
    }

    const SQUARES: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
      <rect id="back" x="0" y="0" width="20" height="20" fill="#c00"/>
      <rect id="front" x="10" y="10" width="20" height="20" fill="#00c"/>
      <path id="line" d="M0 35 L30 35" stroke="#0a0" stroke-width="3" fill="none"/>
    </svg>"##;

    fn area_mm2(d: &Document, i: usize) -> f64 {
        match &d.shapes[i].geometry {
            Geometry::Fill { rings, .. } => {
                let mut v: Vec<f64> = rings.iter().map(|r| boolean::ring_area(r)).collect();
                v.sort_by(|a, b| b.total_cmp(a));
                let (outer, holes) = v.split_first().unwrap();
                (outer - holes.iter().sum::<f64>()) / 100.0
            }
            _ => 0.0,
        }
    }

    #[test]
    fn pathfinder_replaces_the_objects_with_one_shape() {
        for (op, mm2, color) in [
            (PathOp::Unite, 700.0, [0, 0, 0xcc]),
            (PathOp::MinusFront, 300.0, [0xcc, 0, 0]),
            (PathOp::Intersect, 100.0, [0, 0, 0xcc]),
            (PathOp::Exclude, 600.0, [0, 0, 0xcc]),
        ] {
            let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
            let i = d.pathfinder(&[0, 1], op).unwrap();
            assert_eq!(d.shapes.len(), 2, "{op:?}: two squares became one");
            // Exclude leaves two L shapes (no holes): add them up.
            let a = if op == PathOp::Exclude {
                match &d.shapes[i].geometry {
                    Geometry::Fill { rings, .. } => {
                        rings.iter().map(|r| boolean::ring_area(r)).sum::<f64>() / 100.0
                    }
                    _ => 0.0,
                }
            } else {
                area_mm2(&d, i)
            };
            assert!((a - mm2).abs() < 1.0, "{op:?}: {a}");
            assert_eq!(d.shapes[i].color, color, "{op:?}");
            assert_eq!(i, 0, "{op:?}: sews where the back object did");
            // It survives a save and reload.
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(again.shapes.len(), 2);
        }
    }

    #[test]
    fn offsetting_several_shapes_keeps_each_ones_thread() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let fills: Vec<usize> = (0..d.shapes.len())
            .filter(|&i| matches!(d.shapes[i].geometry, Geometry::Fill { .. }))
            .collect();
        assert!(fills.len() >= 2);
        let colors: Vec<[u8; 3]> = fills.iter().map(|&i| d.shapes[i].color).collect();
        assert_ne!(colors[0], colors[1]);
        let new = d.offset_path(&fills, 10.0).unwrap();
        assert_eq!(new.len(), fills.len());
        for (n, c) in new.iter().zip(&colors) {
            assert_eq!(d.shapes[*n].color, *c);
        }
        // And in the file, not only here.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        for c in &colors {
            assert_eq!(again.shapes.iter().filter(|s| s.color == *c).count(), 2);
        }
    }

    /// A shape made from another is sewn where that one is (Offset Path's
    /// just before it), and is in its group: in the file's own order, in
    /// an order put in by hand, and in a group with a background of its
    /// own, whose stroke isn't the new shape's.
    #[test]
    fn a_shape_made_from_another_keeps_its_place() {
        const ART: &str = r##"<rect id="back_fill" x="5" y="5" width="70" height="70" fill="#eee" stroke="none"/><rect id="leaf_fill" x="20" y="20" width="20" height="16" fill="#336699" stroke="none"/><path id="vein_run" d="M20 50C30 40 40 60 50 50" fill="none" stroke="#aa0000" stroke-width="2"/><rect id="dot_fill" x="50" y="25" width="8" height="8" fill="#00aa00" stroke="none"/>"##;
        let doc = |art: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80">{art}</svg>"#);
            Document::from_svg(&svg, "t", None).unwrap()
        };
        let names = |d: &Document| -> Vec<String> {
            d.shapes.iter().map(|s| svg::name_words(&s.label).join("_")).collect()
        };
        let mut by_hand = doc(ART);
        by_hand.shapes.swap(1, 3);
        by_hand.sync().unwrap();
        let group = |attrs: &str| doc(&format!("<g {attrs}>{ART}</g>"));
        let mut grouped_by_hand = group("id=\"layer1\"");
        grouped_by_hand.shapes.swap(1, 3);
        grouped_by_hand.sync().unwrap();
        for d in [
            doc(ART),
            by_hand,
            group("id=\"layer1\" transform=\"translate(5 3) scale(0.8)\""),
            group("stroke=\"#ff0000\" stroke-width=\"3\" fill-rule=\"evenodd\""),
            grouped_by_hand,
        ] {
            let was = names(&d);
            let at = |n: &str| was.iter().position(|w| w == n).unwrap();
            let check = |did: &str, d: &Document, made: &[usize], want: &[String]| {
                assert_eq!(names(d), want, "{did}");
                let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
                assert_eq!(names(&again), want, "{did}, saved");
                for &i in made {
                    assert_eq!(d.shapes[i].groups, d.shapes[0].groups, "{did}");
                    assert!(matches!(d.shapes[i].geometry, Geometry::Fill { .. }), "{did}");
                }
            };
            let mut to = d.clone();
            let made = to.offset_path(&[at("leaf"), at("dot")], 20.0).unwrap();
            let want: Vec<String> = was
                .iter()
                .flat_map(|n| {
                    let new = ["leaf", "dot"].contains(&n.as_str()).then(|| format!("{n}_offset"));
                    new.into_iter().chain([n.clone()])
                })
                .collect();
            check("Offset Path", &to, &made, &want);
            let grown = |n: &str| {
                let of = |n: &str| {
                    let i = names(&to).iter().position(|w| w == n).unwrap();
                    svg::shapes_bounds(&to.shapes[i..=i])
                };
                of(n).min.x - of(&format!("{n}_offset")).min.x
            };
            assert!((grown("leaf") - 20.0).abs() < 0.2, "{}", grown("leaf"));
            let mut to = d.clone();
            let made = to.outline_stroke(&[at("vein")]).unwrap();
            check("Outline Stroke", &to, &made, &was);
            let mut to = d.clone();
            let made = to.fill_lines(&[at("vein")], Kind::Fill).unwrap();
            check("a line filled", &to, &made, &was);
        }
    }

    /// The outline of a filled shape, made a shape, is over the fill as it
    /// was; Offset Path of either goes behind them both.
    #[test]
    fn a_shape_made_from_an_outline_is_over_its_fill() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="50mm" viewBox="0 0 50 50"><rect id="leaf" x="10" y="10" width="20" height="16" fill="#336699" stroke="#aa0000" stroke-width="2"/></svg>"##;
        let d = Document::from_svg(svg, "t", None).unwrap();
        let line = d.shapes.iter().position(|s| s.part == Part::Stroke).unwrap();
        assert_eq!((d.shapes.len(), line), (2, 1));
        let mut to = d.clone();
        let made = to.outline_stroke(&[line]).unwrap();
        assert_eq!((made, to.shapes.len()), (vec![1], 2));
        let again = Document::from_svg(&to.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.iter().map(|s| s.color).collect::<Vec<_>>(), [[0x33, 0x66, 0x99], [0xaa, 0, 0]]);
        for i in [0, line] {
            assert_eq!(d.clone().offset_path(&[i], 20.0).unwrap(), [0]);
        }
    }

    /// A stroke along an arc 30 mm in radius, 4 mm wide at its ends and
    /// `wide` mm in its middle, as an SVG.
    fn swelling_stroke(wide: f64) -> String {
        let n = 80;
        let at = |k: usize, side: f64| {
            let t = k as f64 / n as f64;
            let a = (200.0 + 140.0 * t).to_radians();
            let w = 4.0 + (wide - 4.0) * (t * std::f64::consts::PI).sin().powi(2);
            let r = 30.0 + side * w / 2.0;
            format!("{:.3},{:.3}", 50.0 + r * a.cos(), 50.0 + r * a.sin())
        };
        let pts: Vec<String> = (0..=n)
            .map(|k| at(k, 1.0))
            .chain((0..=n).rev().map(|k| at(k, -1.0)))
            .collect();
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="stroke satin" fill="#c00" d="M{} Z"/><circle id="disc satin" cx="50" cy="70" r="12" fill="#00c"/></svg>"##,
            pts.join(" L")
        )
    }

    /// A stroke `wide` mm across with flat ends, along the line `at`
    /// gives for 0 to 1, as an SVG.
    fn bent_stroke(wide: f64, at: impl Fn(f64) -> (f64, f64)) -> String {
        let n = 160;
        let side = |k: usize, s: f64| {
            let t = k as f64 / n as f64;
            let ((x, y), (x0, y0), (x1, y1)) = (at(t), at(t - 1e-4), at(t + 1e-4));
            let (dx, dy) = (x1 - x0, y1 - y0);
            let l = dx.hypot(dy);
            format!("{:.3},{:.3}", x - dy / l * s * wide / 2.0, y + dx / l * s * wide / 2.0)
        };
        let pts: Vec<String> = (0..=n).map(|k| side(k, 1.0)).chain((0..=n).rev().map(|k| side(k, -1.0))).collect();
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="stroke fill" fill="#c00" d="M{} Z"/></svg>"##,
            pts.join(" L")
        )
    }

    #[test]
    fn a_fill_that_follows_its_shape_is_sewn_in_one_piece() {
        // A horseshoe, and a stroke that waves: each as wide all the way
        // along. Their rows run beside their sides from end to end, so
        // none is cut short by a side into a piece of its own, to be
        // trimmed to and from.
        let shoe = bent_stroke(11.0, |t| {
            let a = (100.0 + 280.0 * t).to_radians();
            (50.0 + 16.0 * a.cos(), 50.0 + 16.0 * a.sin())
        });
        let wave = bent_stroke(10.0, |t| (15.0 + 70.0 * t, 50.0 + 9.0 * (std::f64::consts::TAU * t).sin()));
        for (name, svg) in [("horseshoe", shoe), ("wave", wave)] {
            let mut d = Document::from_svg(&svg, "t", None).unwrap();
            assert_eq!(d.follow_shape(&[0]).unwrap(), 1, "{name}");
            let line = crate::design::fill_line(&d.shapes[0]).expect("a line to follow");
            assert!(line.len() > 2, "{name}: a bent one");
            let opt = crate::design::PlanOptions::default();
            let design = crate::design::plan("t", &d.shapes, &opt);
            assert_eq!(design.trim_count(), 0, "{name}");
            assert!(design.stitch_count() > 500, "{name}");
        }
    }

    #[test]
    fn a_square_told_to_follow_its_shape_is_sewn_straight() {
        // (It was given a line of ten points from corner to corner, by
        // way of its middle.) An angle along its long side, and no line.
        for (w, h, turn, angle) in [(52, 47, 0, 0.0), (50, 50, 0, 0.0), (47, 52, 0, 90.0), (60, 40, 25, 25.0)] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="box" x="20" y="20" width="{w}" height="{h}" transform="rotate({turn} 50 50)" fill="#222"/></svg>"##
            );
            let mut d = Document::from_svg(&svg, "t", None).unwrap();
            d.shapes[0].params.angle = Some(45.0);
            assert_eq!(d.follow_shape(&[0]).unwrap(), 1, "{w} x {h}");
            assert!(crate::design::fill_line(&d.shapes[0]).is_none(), "{w} x {h}: a line");
            let got = d.shapes[0].params.angle.unwrap();
            let off = (got - angle).abs().min(180.0 - (got - angle).abs());
            assert!(off < 0.5, "{w} x {h} turned {turn}: sewn at {got}");
        }
    }

    /// The centre of the circle through three points.
    fn centre(a: P, b: P, c: P) -> P {
        let d = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
        let (a2, b2, c2) = (a.dot(a), b.dot(b), c.dot(c));
        P::new(
            (a2 * (b.y - c.y) + b2 * (c.y - a.y) + c2 * (a.y - b.y)) / d,
            (a2 * (c.x - b.x) + b2 * (a.x - c.x) + c2 * (b.x - a.x)) / d,
        )
    }

    #[test]
    fn an_arc_is_laid_across_a_fill_from_side_to_side_and_its_rows_go_round_it() {
        // (The rows' angle; how far round the arc goes, degrees, at
        // least and at most.)
        let disc = r##"<circle id="box" cx="50" cy="50" r="25" fill="#222"/>"##.to_string();
        let rect = |w: f64, h: f64, turn: f64| {
            format!(
                r##"<rect id="box" x="{}" y="{}" width="{w}" height="{h}" transform="rotate({turn} 50 50)" fill="#222"/>"##,
                50.0 - w / 2.0,
                50.0 - h / 2.0
            )
        };
        for (name, shape, angle, (least, most)) in [
            ("banner", rect(60.0, 20.0, 0.0), 0.0, (180.0, 180.0)),
            (
                "banner turned",
                rect(60.0, 20.0, 30.0),
                30.0,
                (180.0, 180.0),
            ),
            ("square", rect(50.0, 50.0, 0.0), 0.0, (115.0, 120.0)),
            ("tall", rect(20.0, 60.0, 0.0), 0.0, (115.0, 120.0)),
            ("disc", disc, 0.0, (115.0, 120.0)),
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">{shape}</svg>"##
            );
            let mut d = Document::from_svg(&svg, "t", None).unwrap();
            d.shapes[0].params.angle = Some(angle);
            assert_eq!(d.lay_rows(&[0], RowShape::Arc).unwrap(), 1, "{name}");
            let path = crate::design::fill_line_path(&d.shapes[0]).expect("a line");
            let [a, m, b] = [0, 1, 2].map(|k| path.anchors[k].p);
            // The rows' angle is kept, and the line goes from one side of
            // the shape to the other, its middle in the middle of it.
            let got = d.shapes[0].params.angle.unwrap();
            assert!((got - angle).abs() < 0.1, "{name}: sewn at {got}");
            let Geometry::Fill { rings, .. } = &d.shapes[0].geometry else {
                unreachable!()
            };
            let pts: Vec<P> = rings.iter().flatten().copied().collect();
            let span = |d: P| {
                pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| {
                    (lo.min(q.dot(d)), hi.max(q.dot(d)))
                })
            };
            let u = P::new(angle.to_radians().cos(), angle.to_radians().sin());
            let (lo, hi) = span(u);
            assert!(
                (a.dot(u) - lo).abs() < 1.0 && (b.dot(u) - hi).abs() < 1.0,
                "{name}: side to side"
            );
            let ((x0, x1), (y0, y1)) = (span(P::new(1.0, 0.0)), span(P::new(0.0, 1.0)));
            let middle = P::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            assert!(m.dist(middle) < 1.0, "{name}: through its middle");
            // A circle's, all the way along, as far round as a fill's
            // rows follow it.
            let c = centre(a, m, b);
            let r = c.dist(m);
            let line = crate::design::fill_line(&d.shapes[0]).unwrap();
            let off = line
                .iter()
                .map(|q| (q.dist(c) - r).abs())
                .fold(0.0, f64::max);
            assert!(off < 0.5, "{name}: {off} units off the circle");
            let sweep = 2.0 * (a.dist(b) / 2.0 / r).clamp(-1.0, 1.0).asin().to_degrees();
            let sweep = if (m - c).dot((a + b) * 0.5 - c) < 0.0 {
                360.0 - sweep
            } else {
                sweep
            };
            assert!(
                sweep >= least - 0.5 && sweep <= most + 0.5,
                "{name}: {sweep}° round"
            );
            // Its rows follow it as it's laid: each a circle about its
            // centre (each stitch along a row beginning and ending as far
            // from it), or each the arc moved across the shape (each
            // stitch as steep as the arc is there).
            let opt = crate::design::PlanOptions::default();
            let design = crate::design::plan("t", &d.shapes, &opt);
            let top: Vec<P> = design
                .shape_stitches_marked(0)
                .into_iter()
                .flat_map(|(run, of)| run.into_iter().zip(of))
                .filter(|(_, l)| *l == crate::edited::Layer::Top)
                .map(|(q, _)| q)
                .collect();
            let n = (m - c).norm();
            let along: Vec<(P, P)> = top
                .windows(2)
                .filter(|w| w[0].dist(w[1]) > 15.0)
                .map(|w| (w[0], w[1]))
                .collect();
            let round = along
                .iter()
                .filter(|(p, q)| (p.dist(c) - q.dist(c)).abs() < 1.0)
                .count();
            let copied = along
                .iter()
                .filter(|(p, q)| {
                    let x = ((*p + *q) * 0.5 - m).dot(u);
                    let arc_slope = -x / (r * r - x * x).max(1e-9).sqrt();
                    let v = *q - *p;
                    (v.dot(n) / v.dot(u) - arc_slope).abs() < 0.15
                })
                .count();
            let best = round.max(copied) as f64 / along.len() as f64;
            assert!(
                along.len() > 100 && best > 0.9,
                "{name}: {round} round, {copied} as the arc, of {}",
                along.len()
            );
        }
    }

    #[test]
    fn an_arc_laid_again_bends_the_other_way() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="box" x="20" y="40" width="60" height="20" fill="#222"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.shapes[0].params.angle = Some(0.0);
        let bulge = |d: &Document| {
            let p = crate::design::fill_line_path(&d.shapes[0]).unwrap();
            let [a, m, b] = [0, 1, 2].map(|k| p.anchors[k].p);
            crate::geom::cross(b - a, m - a).signum()
        };
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        // Up the canvas first (its middle above its ends: y is down).
        assert_eq!(bulge(&d), -1.0);
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        assert_eq!(bulge(&d), 1.0);
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        assert_eq!(bulge(&d), -1.0);
        // A line laid any other way is put back to the arc up the canvas.
        let straight = SubPath {
            anchors: vec![
                Anchor::corner(P::new(-100.0, 0.0)),
                Anchor::corner(P::new(0.0, 50.0)),
                Anchor::corner(P::new(100.0, 0.0)),
            ],
            closed: false,
        };
        crate::design::set_fill_line(&mut d.shapes[0], Some(&straight));
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        assert_eq!(bulge(&d), -1.0);
    }

    #[test]
    fn only_a_fill_is_given_an_arc() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="line" d="M10 10 L90 10" stroke="#222" stroke-width="0.5" fill="none"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert!(d.lay_rows(&[0], RowShape::Arc).is_err());
        assert!(crate::design::fill_line(&d.shapes[0]).is_none());
    }

    #[test]
    fn a_peak_or_a_wave_is_laid_across_a_fill_and_its_rows_go_its_way() {
        let rect = |w: f64, h: f64, turn: f64| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="box" x="{}" y="{}" width="{w}" height="{h}" transform="rotate({turn} 50 50)" fill="#222"/></svg>"##,
                50.0 - w / 2.0,
                50.0 - h / 2.0
            )
        };
        for shape in [RowShape::Peak, RowShape::Wave] {
            for (name, svg, angle) in [
                ("banner", rect(60.0, 20.0, 0.0), 0.0),
                ("banner turned", rect(60.0, 20.0, 30.0), 30.0),
                ("square", rect(50.0, 50.0, 0.0), 0.0),
            ] {
                let name = format!("{shape:?} on a {name}");
                let mut d = Document::from_svg(&svg, "t", None).unwrap();
                d.shapes[0].params.angle = Some(angle);
                assert_eq!(d.lay_rows(&[0], shape).unwrap(), 1, "{name}");
                let path = crate::design::fill_line_path(&d.shapes[0]).expect("a line");
                let points = if shape == RowShape::Wave { 5 } else { 3 };
                assert_eq!(path.anchors.len(), points, "{name}");
                let got = d.shapes[0].params.angle.unwrap();
                assert!((got - angle).abs() < 0.1, "{name}: sewn at {got}");
                // Its middle point in the middle of the shape; a Peak's a
                // corner, a Wave's smooth.
                let Geometry::Fill { rings, .. } = &d.shapes[0].geometry else {
                    unreachable!()
                };
                let pts: Vec<P> = rings.iter().flatten().copied().collect();
                let (lo, hi) = pts.iter().fold((P::new(f64::MAX, f64::MAX), P::new(f64::MIN, f64::MIN)), |(lo, hi), q| {
                    (P::new(lo.x.min(q.x), lo.y.min(q.y)), P::new(hi.x.max(q.x), hi.y.max(q.y)))
                });
                let m = &path.anchors[points / 2];
                assert!(m.p.dist(lo.lerp(hi, 0.5)) < 1.0, "{name}: through its middle");
                assert_eq!(m.has_handles(), shape == RowShape::Wave, "{name}");
                assert_eq!(d.row_shape(0), Some((shape, false)), "{name}");
                // Its rows go the line's way: each stitch along a row as
                // steep as the line is there (copies of it moved across
                // the shape, or its parallels).
                let u = P::new(angle.to_radians().cos(), angle.to_radians().sin());
                let n = u.perp();
                let line = crate::design::fill_line(&d.shapes[0]).unwrap();
                let slope_at = |x: f64| {
                    line.windows(2)
                        .find(|w| (w[0].dot(u) - x) * (w[1].dot(u) - x) <= 0.0)
                        .map(|w| {
                            let v = w[1] - w[0];
                            v.dot(n) / v.dot(u)
                        })
                };
                let opt = crate::design::PlanOptions::default();
                let design = crate::design::plan("t", &d.shapes, &opt);
                let top: Vec<P> = design
                    .shape_stitches_marked(0)
                    .into_iter()
                    .flat_map(|(run, of)| run.into_iter().zip(of))
                    .filter(|(_, l)| *l == crate::edited::Layer::Top)
                    .map(|(q, _)| q)
                    .collect();
                let along: Vec<(P, P)> = top
                    .windows(2)
                    .filter(|w| w[0].dist(w[1]) > 15.0)
                    .map(|w| (w[0], w[1]))
                    .collect();
                let follow = along
                    .iter()
                    .filter(|(p, q)| {
                        let v = *q - *p;
                        slope_at(((*p + *q) * 0.5).dot(u)).is_some_and(|s| (v.dot(n) / v.dot(u) - s).abs() < 0.2)
                    })
                    .count();
                assert!(
                    along.len() > 100 && follow as f64 > 0.8 * along.len() as f64,
                    "{name}: {follow} of {} go its way",
                    along.len()
                );
                // Again: turned over, and known as that.
                d.lay_rows(&[0], shape).unwrap();
                assert_eq!(d.row_shape(0), Some((shape, true)), "{name}");
                let over = crate::design::fill_line_path(&d.shapes[0]).unwrap();
                let side = |p: &SubPath| {
                    let k = if shape == RowShape::Wave { 1 } else { points / 2 };
                    crate::geom::cross(p.anchors[points - 1].p - p.anchors[0].p, p.anchors[k].p - p.anchors[0].p).signum()
                };
                assert_eq!(side(&over), -side(&path), "{name}: the other way");
            }
        }
    }

    #[test]
    fn a_fills_line_goes_round_with_its_angle() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="box" x="20" y="40" width="60" height="20" fill="#222"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.shapes[0].params.angle = Some(0.0);
        // An arc, turned upright: laid again across the banner that way,
        // the same way up (bulging right, as the canvas's up turned), and
        // only as far round as rows go that way.
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        let wide = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        d.shapes[0].params.angle = Some(90.0);
        assert!(d.turn_line(0, 0.0));
        assert_eq!(d.shapes[0].params.angle, Some(90.0));
        assert_eq!(d.row_shape(0), Some((RowShape::Arc, false)));
        let tall = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        let [a, m, b] = [0, 1, 2].map(|k| tall.anchors[k].p);
        assert!((b.x - a.x).abs() < 1.0 && (b.y - a.y).abs() > 150.0, "upright: {tall:?}");
        let rise = |p: &SubPath| (p.anchors[1].p - (p.anchors[0].p + p.anchors[2].p) * 0.5).len();
        assert!(rise(&tall) < rise(&wide), "{} then {}", rise(&wide), rise(&tall));
        let _ = m;
        // Turned over, it stays turned over.
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        assert_eq!(d.row_shape(0), Some((RowShape::Arc, true)));
        d.shapes[0].params.angle = Some(60.0);
        d.turn_line(0, 90.0);
        assert_eq!(d.row_shape(0), Some((RowShape::Arc, true)));

        // A line drawn by hand turns about the middle of its ends, by as
        // much as the angle.
        d.shapes[0].params.angle = Some(0.0);
        let hand = SubPath {
            anchors: vec![
                Anchor::corner(P::new(-200.0, 10.0)),
                Anchor::corner(P::new(-20.0, -40.0)),
                Anchor::corner(P::new(200.0, 10.0)),
            ],
            closed: false,
        };
        crate::design::set_fill_line(&mut d.shapes[0], Some(&hand));
        let before = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        assert_eq!(d.row_shape(0), None);
        d.shapes[0].params.angle = Some(30.0);
        assert!(d.turn_line(0, 0.0));
        let after = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        let c = (before.anchors[0].p + before.anchors[2].p) * 0.5;
        for (x, y) in before.anchors.iter().zip(&after.anchors) {
            assert!((x.p.dist(c) - y.p.dist(c)).abs() < 0.5, "{x:?} {y:?}");
            let turned = ((y.p - c).y.atan2((y.p - c).x) - (x.p - c).y.atan2((x.p - c).x)).to_degrees();
            assert!((turned.rem_euclid(360.0) - 30.0).abs() < 0.5, "{turned}");
        }
        assert_eq!(d.shapes[0].params.angle, Some(30.0));
        // Past upright: the shorter way round. From 80° to -80° is a turn
        // of 20°, not 160° back.
        d.shapes[0].params.angle = Some(80.0);
        d.turn_line(0, 30.0);
        let was = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        d.shapes[0].params.angle = Some(-80.0);
        d.turn_line(0, 80.0);
        let now = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        let way = |p: &SubPath| p.anchors[2].p - p.anchors[0].p;
        let turned = (crate::geom::cross(way(&was), way(&now))).atan2(way(&was).dot(way(&now))).to_degrees();
        assert!((turned - 20.0).abs() < 0.5, "{turned}");

        // No line: nothing to turn.
        crate::design::set_fill_line(&mut d.shapes[0], None);
        assert!(!d.turn_line(0, 0.0));
    }

    #[test]
    fn a_fill_knows_which_row_shape_its_line_is() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="box" x="20" y="40" width="60" height="20" fill="#222"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.shapes[0].params.angle = Some(0.0);
        assert_eq!(d.row_shape(0), None, "no line");
        d.lay_rows(&[0], RowShape::Arc).unwrap();
        assert_eq!(d.row_shape(0), Some((RowShape::Arc, false)));
        // Another shape laid over it is that shape, up the canvas.
        d.lay_rows(&[0], RowShape::Peak).unwrap();
        assert_eq!(d.row_shape(0), Some((RowShape::Peak, false)));
        // A line moved by hand is none of them, and the shape laid again
        // is laid up the canvas.
        let mut moved = crate::design::fill_line_path(&d.shapes[0]).unwrap();
        moved.anchors[1].p = moved.anchors[1].p + P::new(0.0, -30.0);
        crate::design::set_fill_line(&mut d.shapes[0], Some(&moved));
        assert_eq!(d.row_shape(0), None);
        d.lay_rows(&[0], RowShape::Peak).unwrap();
        assert_eq!(d.row_shape(0), Some((RowShape::Peak, false)));
        // Names for agents.
        for shape in RowShape::ALL {
            assert_eq!(RowShape::from_name(shape.name()), Some(shape));
        }
        assert_eq!(RowShape::from_name("follow"), None);
    }

    #[test]
    fn a_stroke_too_wide_for_satin_is_narrowed_to_what_satin_sews() {
        use crate::checks::{SAID_FILLED, SAID_ROWS};
        let said = |d: &Document, what: &str| {
            let opt = crate::design::PlanOptions::default();
            let design = crate::design::plan("t", &d.shapes, &opt);
            crate::checks::check(&d.shapes, &design, &opt, None, d.settings.cloth)
                .iter()
                .any(|i| i.shape == Some(0) && i.message.starts_with(what))
        };
        let mut d = Document::from_svg(&swelling_stroke(16.0), "t", None).unwrap();
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Satin));
        assert!(said(&d, SAID_ROWS), "16 mm wide: sewn in rows");
        let (before, was) = (area_mm2(&d, 0), bounds(&d, 0));

        assert_eq!(d.narrow_to_satin(&[0, 1]).unwrap(), 1, "the stroke, not the disc");
        assert!(!said(&d, SAID_ROWS) && !said(&d, SAID_FILLED), "satin now");
        let (after, now) = (area_mm2(&d, 0), bounds(&d, 0));
        assert!(after < 0.8 * before && after > 0.4 * before, "{after} of {before}");
        // As long as it was, its narrow ends where they were.
        assert!((now.width() - was.width()).abs() < 5.0, "{now:?} was {was:?}");
        // And in the file.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert!((area_mm2(&again, 0) - after).abs() < 0.5);

        // Narrow enough already, or no stroke at all: nothing to do, said.
        assert!(d.narrow_to_satin(&[0]).is_err());
        assert!(d.narrow_to_satin(&[1]).is_err());
    }

    #[test]
    fn offset_outline_and_simplify() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let new = d.offset_path(&[0], 20.0).unwrap();
        assert_eq!(d.shapes.len(), 4);
        let a = area_mm2(&d, new[0]);
        assert!(
            a > 20.0 * 20.0 + 4.0 * 20.0 * 2.0 - 1.0,
            "grew by 2 mm: {a}"
        );
        assert!(
            new[0]
                < d.shapes
                    .iter()
                    .position(|s| s.label.contains("back"))
                    .unwrap()
                    + 1
        );

        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let line = d.shapes.iter().position(|s| s.id == "line").unwrap();
        let new = d.outline_stroke(&[line]).unwrap();
        assert_eq!(d.shapes.len(), 3);
        assert!(matches!(d.shapes[new[0]].geometry, Geometry::Fill { .. }));
        assert!(
            (area_mm2(&d, new[0]) - 30.0 * 3.0).abs() < 2.0,
            "{}",
            area_mm2(&d, new[0])
        );

        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let dot = d.shapes.iter().position(|s| s.id == "dot").unwrap();
        // Make it a 40-point polygon first, then simplify it back down.
        let p = d.edit_path(dot).unwrap();
        let ring: Vec<P> = (0..40)
            .map(|k| {
                crate::bezier::cubic_at(
                    &p[0].cubic(k / 10, (k / 10 + 1) % 4),
                    (k % 10) as f64 / 10.0,
                )
            })
            .collect();
        d.set_path(dot, &crate::bezier::from_rings(&[ring], 0.0))
            .unwrap();
        let dot = d
            .shapes
            .iter()
            .position(|s| s.label.contains("dot"))
            .unwrap();
        let removed = d.simplify_paths(&[dot], 1.5).unwrap();
        assert!(removed > 20, "{removed}");
    }

    /// Shape `id`'s part, wherever it is in the list.
    fn part_of(d: &Document, id: &str, part: Part) -> Option<usize> {
        d.shapes
            .iter()
            .position(|s| svg::name_words(&s.id) == [id] && s.part == part)
    }

    fn stroke_width(d: &Document, i: usize) -> f64 {
        match &d.shapes[i].geometry {
            Geometry::Stroke { width, .. } => *width,
            g => panic!("a stroke: {g:?}"),
        }
    }

    #[test]
    fn a_shape_is_given_an_outline_of_its_own() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let back = part_of(&d, "back", Part::Fill).unwrap();
        let new = d.add_outline(&[back], Kind::Satin, 2.0, None).unwrap();
        assert_eq!(new, [back + 1], "sewn right after its shape");
        assert_eq!(d.shapes.len(), 4);
        let o = &d.shapes[new[0]];
        assert_eq!(
            (o.id.as_str(), o.part),
            (d.shapes[back].id.as_str(), Part::Stroke)
        );
        assert_eq!(o.params.kind, Some(Kind::Satin));
        assert!((stroke_width(&d, new[0]) - 20.0).abs() < 1e-6);
        // A darker shade of the shape's red.
        assert_eq!(o.color, [0x7a, 0, 0]);
        assert_eq!(d.shapes[back].color, [0xcc, 0, 0]);
        assert_eq!(svg::display_names(&d.shapes)[new[0]], "back (outline)");

        // The shape and its outline are colored and set up apart, and stay
        // that way through a save.
        d.shapes[back].color = [0, 0, 0xff];
        d.shapes[back].params.spacing = Some(0.9);
        d.shapes[new[0]].color = [0xff, 0xff, 0];
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let (f, o) = (
            part_of(&again, "back", Part::Fill).unwrap(),
            part_of(&again, "back", Part::Stroke).unwrap(),
        );
        assert_eq!(again.shapes[f].color, [0, 0, 0xff]);
        assert_eq!(again.shapes[f].params.spacing, Some(0.9));
        assert_eq!(again.shapes[o].color, [0xff, 0xff, 0]);
        assert_eq!(again.shapes[o].params.spacing, None);
        assert_eq!(again.shapes[o].params.kind, Some(Kind::Satin));
        assert!((stroke_width(&again, o) - 20.0).abs() < 0.01);

        // Switched off (hidden), an outline stays off through a save, and
        // its shape stays on.
        let mut hidden = again.clone();
        hidden.shapes[o].params.hide = Some(true);
        let hidden = Document::from_svg(&hidden.to_svg().unwrap(), "t", None).unwrap();
        assert!(hidden.shapes[o].params.hidden());
        assert!(!hidden.shapes[f].params.hidden());
        assert_eq!(hidden.shapes[o].params.kind, Some(Kind::Satin));
        assert_eq!(hidden.shapes[o].color, [0xff, 0xff, 0]);

        // Left as it was: the shape's own color under a new thread, and an
        // outline nobody recolored keeps the shade it was given.
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let new = d.add_outline(&[0], Kind::Run, 2.0, None).unwrap();
        d.shapes[0].color = [0, 0xff, 0];
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[new[0]].color, [0x7a, 0, 0]);
    }

    #[test]
    fn an_outline_is_as_wide_as_asked_whatever_the_shapes_scale_and_style() {
        // Scaled 3× by its group, with a stylesheet and a `style` that both
        // say there's no stroke.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">
          <style>.st0{fill:#E8A33C;stroke:none;}</style>
          <g transform="scale(3)">
            <circle id="sun" class="st0" cx="10" cy="10" r="5"/>
            <rect id="box" x="1" y="1" width="4" height="4" style="fill:#2F4858; stroke:none; stroke-width:9" stroke="none"/>
          </g>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 2);
        let new = d
            .add_outline(&[0, 1], Kind::Satin, 1.5, Some([1, 2, 3]))
            .unwrap();
        assert_eq!(new, [1, 3]);
        for &i in &new {
            assert!((stroke_width(&d, i) - 15.0).abs() < 1e-6);
            assert_eq!(d.shapes[i].color, [1, 2, 3]);
        }
        let saved = d.to_svg().unwrap();
        assert!(
            saved.contains("style=\"fill:#2F4858;stroke:#010203;"),
            "{saved}"
        );
        let again = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(again.shapes.len(), 4);
        for &i in &new {
            assert!(
                (stroke_width(&again, i) - 15.0).abs() < 0.01,
                "{}",
                stroke_width(&again, i)
            );
            assert_eq!(again.shapes[i].color, [1, 2, 3]);
        }
        // The outline is the shape's own edge: reshape one, both follow.
        let wide = bounds(&d, 1).max.x;
        let mut p = d.edit_path(0).unwrap();
        for a in &mut p[0].anchors {
            a.p.x += 50.0;
            a.h_in.x += 50.0;
            a.h_out.x += 50.0;
        }
        d.set_path(0, &p).unwrap();
        assert!((bounds(&d, 1).max.x - wide - 50.0).abs() < 0.5);

        // A running stitch keeps its width, for when it's made satin, and
        // stays a running stitch through a save.
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let new = d.add_outline(&[0], Kind::Run, 2.0, None).unwrap();
        assert_eq!(d.shapes[new[0]].params.kind, Some(Kind::Run));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[new[0]].params.kind, Some(Kind::Run));
        assert!((stroke_width(&again, new[0]) - 20.0).abs() < 0.01);
        assert!(d.add_outline(&[2], Kind::Fill, 2.0, None).is_err());
    }

    #[test]
    fn a_satin_outline_follows_each_edge_of_a_shape_in_parts() {
        // Two squares side by side and a ring, each one path: read as a
        // stroked path's subpaths, each pair would be the two rails of one
        // column, sewn across the whole shape.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
          <path id="pair" d="M2 2h10v10h-10z M14 2h10v10h-10z" fill="#c00"/>
          <path id="ring" d="M30 2h20v20h-20z M35 7h10v10h-10z" fill="#00c" fill-rule="evenodd"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let new = d.add_outline(&[0, 1], Kind::Satin, 2.0, None).unwrap();
        for &i in &new {
            assert!(d.shapes[i].outline);
            let rails = crate::design::satin_rails(&d.shapes[i]);
            assert_eq!(rails.len(), 2, "a column along each edge");
            for r in rails {
                let r = r.ok().expect("a column");
                let widest = crate::stitch::satin::pairs(&r, 10.0)
                    .into_iter()
                    .map(|(a, b)| a.dist(b))
                    .fold(0.0, f64::max);
                assert!(widest < 30.0, "2 mm wide, not across the shape: {widest}");
            }
        }
        assert!(!d.shapes[0].outline);
        // The same of a saved file's outline.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(crate::design::satin_rails(&again.shapes[new[0]]).len(), 2);
    }

    #[test]
    fn outlines_of_every_style_and_width_are_sewn_on_the_edge() {
        let star: String = (0..10)
            .map(|k| {
                let a = std::f64::consts::PI * (k as f64 / 5.0 - 0.5);
                let r = if k % 2 == 0 { 12.0 } else { 5.0 };
                let (x, y) = (20.0 + r * a.cos(), 20.0 + r * a.sin());
                format!("{}{x:.3} {y:.3}", if k == 0 { "M" } else { "L" })
            })
            .collect::<String>()
            + "Z";
        let shapes = [
            ("square", "M5 5h20v20h-20z"),
            ("circle", "M10 20a10 10 0 1 0 20 0a10 10 0 1 0 -20 0z"),
            ("star", star.as_str()),
            ("ell", "M5 5h8v14h12v8h-20z"),
            ("bar", "M5 5h30v3h-30z"),
            ("dot", "M18 20a2 2 0 1 0 4 0a2 2 0 1 0 -4 0z"),
            ("ring", "M5 5h24v24h-24z M12 12h10v10h-10z"),
            ("pair", "M2 2h10v10h-10z M14 2h10v10h-10z"),
        ];
        // (how it's sewn, width mm, running passes)
        let styles = [
            (Kind::Run, 2.0, None),
            (Kind::Run, 2.0, Some(3)),
            (Kind::Manual, 2.0, None),
            (Kind::Satin, 1.0, None),
            (Kind::Satin, 1.5, None),
            (Kind::Satin, 2.0, None),
            (Kind::Satin, 3.0, None),
            (Kind::Satin, 4.0, None),
            (Kind::Satin, 6.0, None),
            (Kind::Blanket, 2.0, None),
        ];
        let off = |l: &[P], p: P| {
            (0..l.len())
                .map(|i| {
                    let (a, b) = (l[i], l[(i + 1) % l.len()]);
                    let ab = b - a;
                    let t = ((p - a).dot(ab) / ab.dot(ab).max(1e-12)).clamp(0.0, 1.0);
                    p.dist(a + ab * t)
                })
                .fold(f64::INFINITY, f64::min)
        };
        for (name, path) in shapes {
            for (kind, w, repeats) in styles {
                let what = format!("{name}, {kind:?} {w} mm");
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><path id="s" d="{path}" fill="#c00" fill-rule="evenodd"/></svg>"##
                );
                let mut d = Document::from_svg(&svg, "t", None).unwrap();
                let made = if kind == Kind::Satin { kind } else { Kind::Run };
                let o = d.add_outline(&[0], made, w, None).unwrap()[0];
                d.shapes[o].params.kind = Some(kind);
                d.shapes[o].params.repeats = repeats;
                // As it is in a saved file.
                let d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
                let s = d.shapes[o].clone();
                assert_eq!(s.params.kind, Some(kind), "{what}");
                let Geometry::Stroke { lines, width } = &s.geometry else {
                    panic!("{what}: a stroke");
                };
                assert!((width - w * 10.0).abs() < 0.01, "{what}: {width}");
                let plan = crate::design::plan("t", std::slice::from_ref(&s), &d.plan_options());
                assert!(plan.notes.is_empty(), "{what}: {:?}", plan.notes);
                let pts: Vec<P> = plan
                    .blocks
                    .iter()
                    .flat_map(|b| &b.runs)
                    .flat_map(|r| r.pts.iter().copied())
                    .collect();
                // Every edge is sewn: each of the path's points has a
                // stitch near it.
                let reach = match kind {
                    Kind::Satin => w * 10.0 + 3.0,
                    _ => 0.5,
                };
                for (l, _) in lines {
                    for &c in l {
                        assert!(
                            pts.iter().any(|p| p.dist(c) <= reach.max(15.0)),
                            "{what}: nothing sewn at {c:?}"
                        );
                    }
                }
                // And nothing is sewn away from the edge: a running stitch
                // on it, a blanket's prongs 2.5 mm in, satin half its
                // width either side (its whole width at a sharp point).
                let far = pts
                    .iter()
                    .map(|&p| {
                        lines
                            .iter()
                            .map(|(l, _)| off(l, p))
                            .fold(f64::INFINITY, f64::min)
                    })
                    .fold(0.0, f64::max);
                let most = match kind {
                    Kind::Satin => w * 10.0 + 3.0,
                    Kind::Blanket => 25.5,
                    _ => 0.5,
                };
                assert!(far <= most, "{what}: {far} units from the edge");
                if kind == Kind::Satin {
                    assert!(far >= w * 5.0, "{what}: as wide as asked, {far}");
                }
            }
        }
    }

    #[test]
    fn a_shapes_outline_goes_where_the_shape_goes() {
        let outlined = || {
            let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
            d.add_outline(&[0, 1], Kind::Satin, 2.0, Some([9, 9, 9]))
                .unwrap();
            assert_eq!(d.shapes.len(), 5);
            d
        };
        // Deleted with its shape (and not left behind in the file); an
        // outline deleted on its own leaves the shape.
        let mut d = outlined();
        assert_eq!(d.with_outlines(&[0]), [0, 1]);
        assert_eq!(d.with_outlines(&[1]), [1]);
        assert_eq!(d.with_outlines(&[0, 1, 4]), [0, 1, 4]);
        let gone = d.with_outlines(&[0]);
        d.delete_many(&gone).unwrap();
        d.sync().unwrap();
        assert_eq!(d.shapes.len(), 3);
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 3);
        assert!(again.shapes.iter().all(|s| !s.label.contains("back")));
        // An outline deleted on its own is gone for good: not back,
        // switched off, the next time the file is opened. The shape stays,
        // and takes a new one when asked.
        let mut d = outlined();
        d.delete(1).unwrap();
        d.sync().unwrap();
        assert_eq!(d.shapes.len(), 4);
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Fill));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 4, "{}", again.xml);
        assert!(part_of(&again, "back", Part::Stroke).is_none());
        assert!(!again.xml.contains("stroke.skip"), "{}", again.xml);
        let mut again = again;
        let o = again.add_outline(&[0], Kind::Run, 2.0, None).unwrap();
        assert_eq!(o, [1]);
        // United into another shape, the old shapes' outlines go too: they
        // were those shapes' edges, not the new one's.
        let mut d = outlined();
        d.pathfinder(&[0, 2], PathOp::Unite).unwrap();
        assert_eq!(d.shapes.len(), 2, "the new shape and the line");
        assert!(d.shapes.iter().all(|s| !s.outline));
        // Copied with it, thread and all; moved with it; and each piece of
        // a shape released into pieces keeps one.
        let mut d = outlined();
        let copy = d.duplicate(&[0], P::new(300.0, 0.0)).unwrap();
        assert_eq!(copy.len(), 2);
        let c = &d.shapes[copy[1]];
        assert!(c.outline && c.color == [9, 9, 9] && c.params.kind == Some(Kind::Satin));
        let before = bounds(&d, 1).min.x;
        d.transform(&[0], [1.0, 0.0, 0.0, 1.0, 70.0, 0.0]).unwrap();
        assert!((bounds(&d, 1).min.x - before - 70.0).abs() < 0.01);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
          <path id="c" d="M30 2h8v8h-8z M40 2h8v8h-8z" fill="#0a0"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.add_outline(&[0], Kind::Run, 2.0, Some([9, 9, 9]))
            .unwrap();
        let (pieces, _) = d.release_compound(&[0]).unwrap();
        assert_eq!(pieces.len(), 4);
        assert_eq!(d.shapes.iter().filter(|s| s.outline).count(), 2);
        assert!(
            d.shapes
                .iter()
                .filter(|s| s.outline)
                .all(|s| s.color == [9, 9, 9] && s.params.kind == Some(Kind::Run))
        );
    }

    #[test]
    fn outlines_on_awkward_artwork_are_added_or_refused_cleanly() {
        // Switched off (hidden), it's made anew when asked for again.
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let o = d.add_outline(&[0], Kind::Satin, 2.0, None).unwrap()[0];
        d.shapes[o].params.hide = Some(true);
        let o = d
            .add_outline(&[0], Kind::Run, 2.0, Some([5, 5, 5]))
            .unwrap()[0];
        assert!(!d.shapes[o].params.hidden());
        assert_eq!(d.shapes[o].params.kind, Some(Kind::Run));
        assert_eq!(d.shapes[o].color, [5, 5, 5]);
        assert_eq!(d.shapes.len(), 4);

        // A shape that `<use>` copies are drawn from is refused, and so are
        // the copies (which have no look of their own): an outline on the
        // original would be on every copy, with no settings to call its
        // own. Refused, the document is exactly as it was. (Only the ones
        // left as they are when the file's opened: see `uses`.)
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 40">
          <path id="leaf" d="M0 0h20v20h-20z" fill="#0a0"/>
          <use id="twin" href="#leaf" x="4em"/>
          <defs><rect id="stamp" width="5" height="5" fill="#00a"/></defs>
          <use href="#stamp" x="7em"/>
          <rect id="plain" x="80" y="20" width="10" height="10" fill="#a00"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        d.sync().unwrap();
        let before = (d.to_svg().unwrap(), d.shapes.len());
        let plain = part_of(&d, "plain", Part::Fill).unwrap();
        for i in (0..d.shapes.len()).filter(|&i| i != plain) {
            let err = d.add_outline(&[i], Kind::Run, 2.0, None).unwrap_err();
            assert!(
                err.to_string().contains("copies")
                    || err.to_string().contains("select a filled shape"),
                "{}: {err}",
                d.shapes[i].id
            );
            assert_eq!(
                (d.to_svg().unwrap(), d.shapes.len()),
                before,
                "refused, nothing changed"
            );
        }
        // (One that isn't copied, in the same selection, still takes one.)
        let all: Vec<usize> = (0..d.shapes.len()).collect();
        let new = d.add_outline(&all, Kind::Run, 2.0, None).unwrap();
        assert_eq!(new.len(), 1);
        assert_eq!(d.shapes.len(), before.1 + 1);
        assert!(
            d.shapes
                .iter()
                .filter(|s| s.outline)
                .all(|s| !s.id.is_empty())
        );

        // A `style` in single quotes, with quoted words in it, is still
        // XML afterwards; and a shape with nothing to its name but a
        // stylesheet's class, hidden by `display`, or inside a transformed,
        // nested group, takes one too.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 40">
          <style>.k{fill:#123456;stroke:none;stroke-width:0}</style>
          <rect id="a" x="2" y="2" width="10" height="10" style='fill:#c00;font-family:&apos;A B&apos;, "C"'/>
          <g transform="translate(30 0) rotate(20) scale(2 2)"><g transform="skewX(10)">
            <circle id="b" class="k" cx="10" cy="10" r="4"/>
          </g></g>
          <polygon id="c" points="60,2 70,2 65,12" fill="#00c" stroke="#fff" stroke-opacity="0" stroke-dasharray="1 2"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let fills: Vec<usize> = (0..d.shapes.len())
            .filter(|&i| d.shapes[i].part == Part::Fill)
            .collect();
        assert_eq!(fills.len(), 3);
        let new = d.add_outline(&fills, Kind::Satin, 1.5, None).unwrap();
        assert_eq!(new.len(), 3, "{}", d.xml);
        for &i in &new {
            assert!(
                (stroke_width(&d, i) - 15.0).abs() < 1e-6,
                "{}: {}",
                d.shapes[i].id,
                stroke_width(&d, i)
            );
        }
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 6);
        for &i in &new {
            assert!(again.shapes[i].outline);
            assert!(
                (stroke_width(&again, i) - 15.0).abs() < 0.05,
                "{}: {}",
                again.shapes[i].id,
                stroke_width(&again, i)
            );
        }
    }

    /// A design with an outline put on every shape that takes one (in
    /// every style, some recolored, some switched off) sews, and reads
    /// back from a save exactly as it was, twice over; with the outlines
    /// taken off again its shapes are as they started.
    fn outlines_hold_on(name: &str, xml: &str) {
        // What matters of each object, for telling two readings apart.
        fn look(d: &Document) -> Vec<String> {
            d.shapes
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let b = bounds(d, i);
                    let w = match &s.geometry {
                        Geometry::Stroke { width, .. } => *width,
                        Geometry::Fill { .. } => 0.0,
                    };
                    format!(
                        "{:?} {:?} {:?} {:?} hidden={} outline={} w={:.1} [{:.0} {:.0} {:.0} {:.0}] {}",
                        svg::name_words(&s.id),
                        s.part,
                        s.params.kind,
                        s.color,
                        s.params.hidden(),
                        s.outline,
                        w,
                        b.min.x,
                        b.min.y,
                        b.max.x,
                        b.max.y,
                        s.params.tokens().join(" "),
                    )
                })
                .collect()
        }
        let reopened = |d: &Document| Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        {
            let mut d = Document::from_svg(xml, name, None).unwrap();
            // As it is: saved and read again, nothing changes (and again).
            d.sync().unwrap();
            let once = reopened(&d);
            assert_eq!(look(&once), look(&d), "{name}, reopened");
            assert_eq!(
                look(&reopened(&once)),
                look(&once),
                "{name}, reopened twice"
            );
            let objects = d.shapes.len();
            // An outline on every shape that takes one, in turn a running
            // stitch, satin and blanket, some recolored, some switched off.
            let fills: Vec<usize> = (0..objects)
                .filter(|&i| {
                    d.shapes[i].part == Part::Fill
                        && matches!(d.shapes[i].geometry, Geometry::Fill { .. })
                        && d.lettering(i).is_none()
                        && !d
                            .shapes
                            .iter()
                            .any(|o| o.id == d.shapes[i].id && o.part == Part::Stroke)
                })
                .collect();
            let uids: Vec<usize> = fills.iter().map(|&i| d.shapes[i].uid).collect();
            let mut made = 0;
            for (k, uid) in uids.iter().enumerate() {
                let i = d.shapes.iter().position(|s| s.uid == *uid).unwrap();
                let kind = if k % 3 == 1 { Kind::Satin } else { Kind::Run };
                let was = d.clone();
                match d.add_outline(&[i], kind, 1.0 + (k % 4) as f64, None) {
                    Ok(new) => {
                        made += 1;
                        let o = new[0];
                        assert_eq!(o, d.shapes.iter().position(|s| s.uid == *uid).unwrap() + 1);
                        if k % 3 == 2 {
                            d.shapes[o].params.kind = Some(Kind::Blanket);
                        }
                        if k % 2 == 0 {
                            d.shapes[o].color = [7, (k % 250) as u8, 200];
                        }
                        if k % 5 == 4 {
                            d.shapes[o].params.hide = Some(true);
                        }
                    }
                    // (Refused: nothing may have changed.)
                    Err(_) => d = was,
                }
            }
            assert!(
                made > 0 || fills.is_empty(),
                "{name}: no shape took an outline"
            );
            assert_eq!(d.shapes.len(), objects + made, "{name}");
            // It all sews…
            let plan = d.plan();
            assert_eq!(plan.per_shape.len(), d.shapes.len());
            for (i, s) in d.shapes.iter().enumerate() {
                if s.outline && s.params.hidden() {
                    assert_eq!(plan.per_shape[i], 0, "{name}: a hidden outline is sewn");
                } else if s.outline {
                    assert!(plan.per_shape[i] > 0, "{name}: {} isn't sewn", s.id);
                }
            }
            // …and it comes back the same from a save, twice over.
            d.sync().unwrap();
            let once = reopened(&d);
            assert_eq!(look(&once), look(&d), "{name}, outlined and reopened");
            let twice = reopened(&once);
            assert_eq!(
                look(&twice),
                look(&once),
                "{name}, outlined and reopened twice"
            );
            assert_eq!(
                twice.to_svg().unwrap(),
                once.to_svg().unwrap(),
                "{name}: the file settles"
            );
            // Every one taken off again leaves the design it started as.
            let outlines: Vec<usize> = (0..twice.shapes.len())
                .filter(|&i| twice.shapes[i].outline && uids.len() > 0)
                .filter(|&i| {
                    // (Only the ones made here: artwork's own stay.)
                    !look(&Document::from_svg(xml, name, None).unwrap())
                        .iter()
                        .any(|l| {
                            l.contains("outline=true")
                                && l.starts_with(&format!(
                                    "{:?}",
                                    svg::name_words(&twice.shapes[i].id)
                                ))
                        })
                })
                .collect();
            let mut bare = twice.clone();
            bare.delete_many(&outlines).unwrap();
            bare.sync().unwrap();
            let bare = reopened(&bare);
            let start = Document::from_svg(xml, name, None).unwrap();
            let fills_now: Vec<&crate::svg::Shape> = bare
                .shapes
                .iter()
                .filter(|s| s.part == Part::Fill)
                .collect();
            let fills_then: Vec<&crate::svg::Shape> = start
                .shapes
                .iter()
                .filter(|s| s.part == Part::Fill)
                .collect();
            assert_eq!(
                fills_now.len(),
                fills_then.len(),
                "{name}: every shape is still there"
            );
            for (a, b) in fills_now.iter().zip(&fills_then) {
                assert_eq!(a.params.kind, b.params.kind, "{name}: {}", a.id);
                assert_eq!(a.color, b.color, "{name}: {}", a.id);
            }
        }
    }

    #[test]
    fn the_example_designs_come_back_the_same_with_outlines_on_everything() {
        for name in ["badge", "groups", "lettering", "bench-grid"] {
            let path = format!("{}/../../examples/{name}.svg", env!("CARGO_MANIFEST_DIR"));
            outlines_hold_on(name, &std::fs::read_to_string(&path).unwrap());
        }
    }

    /// The same of your own designs: every `.svg` in the folder
    /// `ZIGZAG_DESIGNS` names (`cargo test -- --ignored designs_of_your_own`).
    #[test]
    #[ignore]
    fn designs_of_your_own_come_back_the_same_with_outlines_on_everything() {
        let dir = std::env::var("ZIGZAG_DESIGNS").expect("ZIGZAG_DESIGNS: a folder of .svg files");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "svg") {
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                outlines_hold_on(&name, &std::fs::read_to_string(&path).unwrap());
                seen += 1;
            }
        }
        assert!(seen > 0, "no .svg files in {dir}");
        eprintln!("{seen} designs checked");
    }

    #[test]
    fn a_lines_settings_are_its_own_whatever_svg_says_of_its_fill() {
        // No `fill="none"` on any of these: SVG's default fill is black,
        // and a line has nothing to fill. They're lines, not shapes with
        // outlines, and what they're set to holds through a save.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="100mm" viewBox="0 0 80 100">
          <line id="rule" x1="10" y1="5" x2="60" y2="5" stroke="#000" stroke-width="1"/>
          <path id="diag" d="M10 10 L60 60" stroke="#000" stroke-width="0.5"/>
          <polyline id="bend" points="10,70 40,70" stroke="#000" stroke-width="2"/>
          <path id="rails_satin" d="M10 90 L60 90 M10 94 L60 94" stroke="#000" stroke-width="1"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 4);
        assert!(
            d.shapes
                .iter()
                .all(|s| s.part == Part::Stroke && !s.outline)
        );
        // (A name's stitch type is the line's.)
        let rails = d
            .shapes
            .iter()
            .position(|s| s.label.contains("rails"))
            .unwrap();
        assert_eq!(d.shapes[rails].params.kind, Some(Kind::Satin));
        // Two lines side by side in one path are still the two edges of
        // one satin column.
        assert_eq!(crate::design::satin_rails(&d.shapes[rails]).len(), 1);
        for (k, s) in d.shapes.iter_mut().enumerate() {
            s.params.kind = Some(if k % 2 == 0 { Kind::Satin } else { Kind::Run });
            s.params.width = Some(3.0);
            s.params.repeats = Some(3);
            s.color = [1, 2, 3 + k as u8];
            s.params.hide = (k == 1).then_some(true);
        }
        let look = |d: &Document| -> Vec<String> {
            d.shapes
                .iter()
                .map(|s| {
                    format!(
                        "{:?} {:?} {:?} {:?} {:?} {} {}",
                        svg::name_words(&s.id),
                        s.params.kind,
                        s.params.width,
                        s.params.repeats,
                        s.color,
                        s.params.hidden(),
                        s.outline
                    )
                })
                .collect()
        };
        let set = look(&d);
        d.sync().unwrap();
        assert_eq!(look(&d), set, "after a sync");
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(look(&again), set, "reopened");
        let twice = Document::from_svg(&again.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(look(&twice), set, "reopened twice");
    }

    #[test]
    fn only_shapes_without_an_outline_get_one() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let line = part_of(&d, "line", Part::Stroke).unwrap();
        let err = d.add_outline(&[line], Kind::Run, 2.0, None).unwrap_err();
        assert!(err.to_string().contains("stroke already"), "{err}");
        assert_eq!(d.shapes.len(), 3);

        // With a line in the selection, the shapes are outlined all the same.
        let new = d.add_outline(&[0, 1, line], Kind::Run, 2.0, None).unwrap();
        assert_eq!(new, [1, 3]);
        let err = d.add_outline(&[0], Kind::Run, 2.0, None).unwrap_err();
        assert!(err.to_string().contains("outline already"), "{err}");
        assert_eq!(d.shapes.len(), 5);

        // A deleted outline comes back, as asked for this time.
        d.delete(1).unwrap();
        d.sync().unwrap();
        assert_eq!(d.shapes.len(), 4);
        let new = d
            .add_outline(&[0], Kind::Satin, 3.0, Some([9, 9, 9]))
            .unwrap();
        assert_eq!(new, [1]);
        assert_eq!(d.shapes[1].params.kind, Some(Kind::Satin));
        assert_eq!(d.shapes[1].color, [9, 9, 9]);
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 5);
        assert!((stroke_width(&again, 1) - 30.0).abs() < 0.01);
        assert_eq!(again.shapes[1].color, [9, 9, 9]);

        // Text is outlined as shapes, not as text.
        let mut d = Document::empty();
        let spec = crate::document::TextSpec {
            text: "Hi".into(),
            ..Default::default()
        };
        let t = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let err = d.add_outline(&[t], Kind::Run, 2.0, None).unwrap_err();
        assert!(err.to_string().contains("Create Outlines"), "{err}");
    }

    #[test]
    fn an_outline_is_sewn_after_its_shape_when_the_order_was_changed() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        // The line first, then front, then back.
        d.shapes.reverse();
        d.sync().unwrap();
        let front = part_of(&d, "front", Part::Fill).unwrap();
        assert_eq!(front, 1);
        let new = d.add_outline(&[front], Kind::Run, 2.0, None).unwrap();
        assert_eq!(new, [2]);
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let order: Vec<(Vec<String>, Part)> = again
            .shapes
            .iter()
            .map(|s| (svg::name_words(&s.id), s.part))
            .collect();
        assert_eq!(
            order,
            [
                (vec!["line".to_string()], Part::Stroke),
                (vec!["front".to_string()], Part::Fill),
                (vec!["front".to_string()], Part::Stroke),
                (vec!["back".to_string()], Part::Fill),
            ]
        );
    }

    #[test]
    fn drawn_curves_are_written_as_curves() {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        let path = vec![SubPath {
            anchors: vec![
                Anchor {
                    p: P::new(0.0, 0.0),
                    h_in: P::new(0.0, 0.0),
                    h_out: P::new(0.0, 80.0),
                },
                Anchor {
                    p: P::new(100.0, 0.0),
                    h_in: P::new(100.0, 80.0),
                    h_out: P::new(100.0, 0.0),
                },
            ],
            closed: false,
        }];
        let i = d.add_drawing_path(&path, [0, 0, 0], Kind::Run).unwrap();
        let b = bounds(&d, i);
        assert!(b.max.y > 50.0, "bulges down: {:?}", b.max);
        let back = d.edit_path(i).unwrap();
        assert!((back[0].anchors[0].h_out - P::new(0.0, 80.0)).len() < 0.05);
    }

    #[test]
    fn batched_round_corners_on_multiple_shapes() {
        let mut d = Document::from_svg(SQUARES, "t", None).unwrap();
        let rounded = d
            .round_corners(&[0, 1], 20.0, bezier::CornerKind::Round, &[])
            .unwrap();
        assert_eq!(rounded, 8);
        assert!(d.corner_radius(&[0, 1]).unwrap() > 15.0);
    }

    #[test]
    fn every_outline_read_at_once_is_the_one_read_alone() {
        // In groups that move them (groups with ids of their own, and no
        // outline), and with an id used twice: the first of it is the one.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="60mm" viewBox="0 0 160 120">
          <g id="layer" transform="translate(5 5) scale(1.5)">
            <circle id="dot" cx="10" cy="10" r="6" fill="#c00" transform="rotate(10 10 10)"/>
            <g id="inner" transform="rotate(20)">
              <path id="wave" d="M20 20 C30 10 40 30 50 20" stroke="#00c" fill="none" stroke-width="0.8"/>
              <rect id="box" x="30" y="30" width="20" height="10" fill="#0a0"/>
            </g>
          </g>
          <path id="wave" d="M90 90 L120 90 L120 110 Z" fill="#a0a"/>
          <ellipse id="egg" cx="120" cy="30" rx="20" ry="10" fill="#333"/>
        </svg>"##;
        for svg in [svg, ART] {
            let d = Document::from_svg(svg, "t", None).unwrap();
            let all = d.all_edit_paths();
            assert_eq!(all.len(), d.shapes.len());
            assert!(all.len() >= 2 && all.iter().all(|p| p.as_ref().is_some_and(|p| !p.is_empty())));
            for (i, path) in all.iter().enumerate() {
                assert_eq!(*path, d.edit_path(i).ok(), "{}", d.shapes[i].id);
            }
        }
        // An object that isn't drawn has none.
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        d.shapes[1].id = "gone".into();
        let all = d.all_edit_paths();
        assert!(all[0].is_some() && all[1].is_none());
        assert!(d.edit_path(1).is_err());
    }
}

/// A compound path's separate shapes: each outer subpath with the holes
/// directly inside it (a subpath inside an odd number of others is a hole).
/// Open subpaths are each their own piece.
fn split_pieces(path: &BezPath) -> Vec<BezPath> {
    let rings: Vec<Polyline> = path.iter().map(flatten_subpath).collect();
    let inside = |j: usize, k: usize| {
        path[k].closed
            && rings[j]
                .first()
                .is_some_and(|&q| crate::geom::point_inside(&rings[k..=k], FillRule::NonZero, q))
    };
    let n = path.len();
    let depth: Vec<usize> = (0..n)
        .map(|j| (0..n).filter(|&k| k != j && inside(j, k)).count())
        .collect();
    let mut pieces: Vec<(usize, BezPath)> = Vec::new();
    for j in 0..n {
        if !path[j].closed || depth[j].is_multiple_of(2) {
            pieces.push((j, vec![path[j].clone()]));
        }
    }
    for j in 0..n {
        if path[j].closed && depth[j] % 2 == 1 {
            // The hole goes with the outer shape one level up that holds it.
            let owner = pieces
                .iter_mut()
                .find(|(o, _)| path[*o].closed && depth[*o] + 1 == depth[j] && inside(j, *o));
            match owner {
                Some((_, piece)) => piece.push(path[j].clone()),
                None => pieces.push((j, vec![path[j].clone()])),
            }
        }
    }
    pieces.into_iter().map(|(_, p)| p).collect()
}

fn flatten_subpath(sp: &SubPath) -> Polyline {
    let mut out: Polyline = Vec::new();
    if let Some(a) = sp.anchors.first() {
        out.push(a.p);
    }
    for (a, b) in sp.segments() {
        let c = sp.cubic(a, b);
        for k in 1..=16 {
            out.push(bezier::cubic_at(&c, k as f64 / 16.0));
        }
    }
    out
}

//! Cutting by hand on the canvas, the tools of Illustrator's Eraser group
//! that ZigZag didn't have: the Scissors (split a path where it's clicked)
//! and the Eraser (rub out what's under a brush, or inside a box). After
//! VectorCraft's `path.split` and `path.eraseRegion`
//! (`crates/engine/src/cmd/draw2/cut.rs`), on this document's terms: an
//! object is an element of the SVG, its look is its thread and stitch
//! settings, and what's sewn later is in front.
//!
//! - The Scissors open a closed path at the point clicked (the same
//!   object, now starting and ending there), and split an open one in two:
//!   a path of one line becomes two objects, the second sewn straight after
//!   the first; a line among others in one path becomes two of its lines.
//! - The Eraser takes its area out of filled shapes (as the Knife's
//!   geometry, `build.rs`), and cuts lines where it passes over them (as
//!   the Path Eraser, `pathtools::erase_near`). A shape the rubbing parts
//!   becomes one object for each piece, as the Knife leaves it; one it only
//!   nibbles stays the object it was.
//! - A cut through an open satin column parts both rails together. Each
//!   piece keeps the rungs crossing it and can be edited on its own.

use super::Document;
use super::build::{Made, SAME, SLIVER, area_of, extent, fit, meet, off_segment, op, parts_kept, slight, touches};
use crate::bezier::{self, BezPath, Measured, SubPath};
use crate::boolean::{self, PathOp};
use crate::geom::{FillRule, P, Polyline, affine_inv, polyline_length};
use crate::params::{Kind, Params};
use crate::pathtools;
use crate::stitch::satin;
use crate::svg::{Geometry, Part, Shape};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};

/// What an Eraser stroke did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Erased {
    /// Objects that lost part of themselves (one parted into pieces
    /// counts once).
    pub changed: usize,
    /// Objects rubbed out entirely.
    pub gone: usize,
    /// The objects left of those it touched, and the pieces made.
    pub objects: Vec<usize>,
}

/// Attributes of an element that say where its outline is (and its id):
/// not copied onto the piece the Scissors cut off, which gets a path of
/// its own. Live corners and effects belong to the outline they were set
/// on, so they stay with the first piece.
const OUTLINE_ATTRS: &[&str] = &[
    "id", "d", "x", "y", "width", "height", "rx", "ry", "cx", "cy", "r", "x1", "y1", "x2", "y2",
    "points", "pathLength", "data-tl-corners", "data-tl-effect", "data-tl-around",
    "data-tl-path",
];

/// The settings of the first piece of something cut in two: where along
/// the outline sewing ends, and what follows it (a trim, a stop, how it
/// joins the next), go to the second; and where along the outline it
/// starts means nothing on an outline that changed.
fn first_piece(p: &Params) -> Params {
    Params {
        start: None,
        end: None,
        trim: None,
        stop: None,
        join: None,
        ..p.clone()
    }
}

/// The settings of the second piece.
fn second_piece(p: &Params) -> Params {
    Params {
        start: None,
        end: None,
        trim_before: None,
        keep: None,
        // (A way drawn to the object is the way to its first piece: this
        // one is come to from the cut.)
        via: None,
        ..p.clone()
    }
}

/// The two sides of a drawn column are one object. A broken rail in a
/// single path would make its two halves the new pair of rails.
/// A satin whose edges were set by hand but can't be read as a column
/// here: left alone rather than cut as plain lines. Rails stay in the
/// params after the stitch type changes, and then mean nothing.
fn sewn_as_set_column(s: &Shape) -> bool {
    s.params.rails.is_some() && s.params.kind == Some(Kind::Satin)
}

fn column_indices(s: &Shape) -> Option<(usize, usize)> {
    let Geometry::Stroke { lines, .. } = &s.geometry else {
        return None;
    };
    if s.part != Part::Stroke || !s.can_pair_rails() || s.params.kind != Some(Kind::Satin) {
        return None;
    }
    s.params
        .satin_rails()
        .or_else(|| satin::rails_of_subpaths(lines, None))
}

struct Column<'a> {
    a: &'a SubPath,
    b: SubPath,
    indices: (usize, usize),
    rails: satin::Rails,
    rungs: Vec<(usize, &'a SubPath, &'a [P])>,
}

impl<'a> Column<'a> {
    fn new(shape: &'a Shape, path: &'a BezPath) -> Option<Self> {
        let Geometry::Stroke { lines, .. } = &shape.geometry else {
            return None;
        };
        let (i, j) = column_indices(shape)?;
        if path.len() != lines.len() || path.get(i)?.closed || path.get(j)?.closed {
            return None;
        }
        let rails = satin::rails_from_subpaths(lines, Some((i, j)))?;
        if rails.closed {
            return None;
        }
        // Follow both rails in sewing order, even for an imported path
        // whose second edge was drawn going back the other way.
        let b = if rails.b[0] == lines[j].0[0] {
            path[j].clone()
        } else {
            bezier::reversed(&path[j])
        };
        let rungs: Vec<_> = path
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i && *k != j)
            .map(|(k, sp)| (k, sp, lines[k].0.as_slice()))
            .collect();
        // An imported path can contain unrelated lines as well. Don't
        // silently drop them by treating every non-rail as a rung.
        if rungs
            .iter()
            .any(|r| satin::rung_marks(&rails.a, &rails.b, r.2).is_empty())
        {
            return None;
        }
        Some(Self {
            a: &path[i],
            b,
            indices: (i, j),
            rails,
            rungs,
        })
    }

    /// Count only brush components connected *inside* the column. A drag
    /// can leave the column, go around an end and nick the other edge.
    fn cut_through(&self, a: &BezPath, b: &BezPath, band: &[Polyline], under: &dyn Fn(P) -> bool) -> bool {
        if a.len() != b.len() || a.is_empty() {
            return false;
        }
        let gaps = |rail: &SubPath, kept: &BezPath| {
            let mut from = rail.anchors.first().unwrap().p;
            let mut gaps = Vec::new();
            for sp in kept {
                let to = sp.anchors.first().unwrap().p;
                if from.dist(to) >= SAME {
                    gaps.push((from + to) * 0.5);
                }
                from = sp.anchors.last().unwrap().p;
            }
            let to = rail.anchors.last().unwrap().p;
            if from.dist(to) >= SAME {
                gaps.push((from + to) * 0.5);
            }
            gaps
        };
        let left = gaps(self.a, a);
        let right = gaps(&self.b, b);
        if left.is_empty() || left.len() != right.len() {
            return false;
        }
        if band.is_empty() {
            // Predicate-only callers cannot supply a connected region.
            // Require the crossing itself to be covered in that case.
            return left.iter().zip(right).all(|(&x, y)| {
                let n = (x.dist(y) / SAME).ceil().clamp(8., 1024.) as usize;
                (1..n).all(|k| under(x + (y - x) * (k as f64 / n as f64)))
            });
        }
        let inside = op(&self.rails.outline(), band, PathOp::Intersect);
        let spans = boolean::parts(&inside, FillRule::EvenOdd).into_iter().filter(|part| {
            let contacts = |rail: &[P]| part.iter().flatten().any(|&p| {
                rail.windows(2).any(|w| off_segment(p, w[0], w[1]) <= SAME)
            });
            contacts(&self.rails.a) && contacts(&self.rails.b)
        }).count();
        spans == left.len()
    }

    /// Pair the surviving sections in order. A stroke that only hits
    /// one side, or erases opposite ends, isn't a cut across the column.
    fn pieces(&self, a: BezPath, b: BezPath) -> Option<Vec<BezPath>> {
        if a.len() != b.len() || a.is_empty() {
            return None;
        }
        let ends = |original: &SubPath, parts: &BezPath| {
            Some((
                parts
                    .first()?
                    .anchors
                    .first()?
                    .p
                    .dist(original.anchors.first()?.p)
                    < SAME,
                parts.last()?.anchors.last()?.p.dist(original.anchors.last()?.p) < SAME,
            ))
        };
        if ends(self.a, &a)? != ends(&self.b, &b)? {
            return None;
        }
        let mut pieces = Vec::new();
        for (left, right) in a.into_iter().zip(b) {
            let mut piece = vec![left, right];
            let sides = crate::svg::flatten_bez(&piece);
            let [(la, _), (lb, _)] = sides.as_slice() else {
                return None;
            };
            let (na, nb) = (polyline_length(la), polyline_length(lb));
            if na <= SAME || nb <= SAME {
                return None;
            }
            // Keep each original rung that still crosses both sides.
            // A rung on the new end is already represented by the tips.
            for &(_, rung, line) in &self.rungs {
                if satin::rung_marks(la, lb, line)
                    .iter()
                    .any(|&(x, y, _)| x > SAME && y > SAME && x < na - SAME && y < nb - SAME)
                {
                    piece.push(rung.clone());
                }
            }
            pieces.push(piece);
        }
        Some(pieces)
    }

    /// The other end of a Scissors cut follows the same correspondence
    /// as a stitch between the two neighbouring rungs.
    fn scissors(&self, s: usize, at: P) -> Option<Vec<BezPath>> {
        let (a, b) = (Measured::new(self.a)?, Measured::new(&self.b)?);
        let (i, j) = self.indices;
        let (x, y) = if s == i || s == j {
            let f = if s == i { a.nearest(at) } else { b.nearest(at) };
            self.rails.row_fractions(f, s == j)?
        } else {
            let &(_, _, rung) = self.rungs.iter().find(|r| r.0 == s)?;
            // (Where the column has a stitch along it, for a rung that
            // could mark more than one.)
            let unsewn = |m: &(f64, f64, f64)| !self.rails.sync.contains(&(m.0, m.1));
            let (sa, sb, _) = satin::rung_marks(&self.rails.a, &self.rails.b, rung)
                .into_iter()
                .min_by(|x, y| unsewn(x).cmp(&unsewn(y)).then(x.2.total_cmp(&y.2)))?;
            (
                sa / polyline_length(&self.rails.a),
                sb / polyline_length(&self.rails.b),
            )
        };
        self.pieces(
            vec![a.part(0., x)?, a.part(x, 1.)?],
            vec![b.part(0., y)?, b.part(y, 1.)?],
        )
    }
}

impl Document {
    /// Separate pieces of a stroke, in sewing order. A satin column's
    /// two rails are always first in each new path, followed by its rungs.
    fn line_pieces(&self, i: usize, pieces: Vec<BezPath>) -> Vec<Made> {
        let shape = &self.shapes[i];
        let Geometry::Stroke { width, .. } = shape.geometry else {
            return Vec::new();
        };
        let column = column_indices(shape).is_some();
        let n = pieces.len();
        pieces
            .into_iter()
            .enumerate()
            .map(|(k, path)| {
                let mut params = if k == 0 {
                    first_piece_open(&shape.params)
                } else {
                    second_piece(&shape.params)
                };
                if k + 1 < n {
                    params = first_piece(&params);
                }
                // (A column's that became a run mean nothing on its pieces.)
                params.rails = column.then_some((1, 2));
                Made {
                    path,
                    beside: i,
                    color: shape.color,
                    params,
                    name: self.name_of(i),
                    keep: None,
                    line: Some(width / 10.),
                }
            })
            .collect()
    }

    /// Divide a line left as several subpaths by either eraser. When
    /// fills are selected too, lines retain their role as cutting paths.
    pub(super) fn divide_lines(&mut self, lines: &[usize]) -> Result<Vec<usize>> {
        let mut made = Vec::new();
        let mut gone = Vec::new();
        let mut paths = self.all_edit_paths();
        for i in self.uid_indices(lines) {
            let shape = &self.shapes[i];
            if sewn_as_set_column(shape) || column_indices(shape).is_some() {
                continue;
            }
            self.require_editable_paths([i])?;
            let path = paths[i].take().context("couldn't read the selected path")?;
            if path.len() > 1 {
                gone.push(i);
                made.extend(self.line_pieces(i, path.into_iter().map(|sp| vec![sp]).collect()));
            }
        }
        if made.is_empty() {
            bail!("select a filled shape or a path with separate sections");
        }
        self.insert_made(made, &gone)
    }

    pub(super) fn knife_stroke(&self, i: usize, path: &BezPath, cut: &[P]) -> Vec<Made> {
        let shape = &self.shapes[i];
        if let Some(col) = Column::new(shape, path) {
            if let (Some(a), Some(b)) = (
                pathtools::knife_line(col.a, cut),
                pathtools::knife_line(&col.b, cut),
            ) && boolean::slice(&col.rails.outline(), FillRule::EvenOdd, &[cut.to_vec()]).len() == a.len()
                && let Some(parts) = col.pieces(a, b)
            {
                return self.line_pieces(i, parts);
            }
            return Vec::new();
        }
        if sewn_as_set_column(shape) || column_indices(shape).is_some() {
            return Vec::new();
        }
        let mut pieces = Vec::new();
        for sp in path {
            if let Some(parts) = pathtools::knife_line(sp, cut) {
                pieces.extend(parts);
            } else {
                pieces.push(sp.clone());
            }
        }
        if pieces.len() <= path.len() {
            return Vec::new();
        }
        self.line_pieces(i, pieces.into_iter().map(|sp| vec![sp]).collect())
    }

    /// The Scissors: cut object `i`'s outline at `t` along its segment
    /// from anchor `a` of subpath `s` (a point of it when `t` is 0 or 1).
    /// A closed subpath opens there; an open one is split in two, as two
    /// objects when it's all the path there is. Returns the objects the
    /// outline is now in.
    pub fn scissors(&mut self, i: usize, s: usize, a: usize, t: f64) -> Result<Vec<usize>> {
        let shape = self.shapes.get(i).ok_or_else(|| anyhow!("no object {i}"))?;
        if self.lettering(i).is_some() {
            bail!("text is cut once it's outlined (Type › Create Outlines)");
        }
        let uid = shape.uid;
        let mut path = self.edit_path(i)?;
        let sp = path.get(s).ok_or_else(|| anyhow!("no such line in the path"))?;
        let n = sp.anchors.len();
        let segments = if sp.closed { n } else { n.saturating_sub(1) };
        if n < 2 || a >= n || !t.is_finite() || (a >= segments && t > 1e-6) {
            bail!("no such point on the path");
        }
        if let Some(col) = Column::new(shape, &path) {
            let at = bezier::cubic_at(&sp.cubic(a, (a + 1) % n), t.clamp(0., 1.));
            let pieces = col
                .scissors(s, at)
                .context("click along a satin rail or rung, away from the ends")?;
            self.sync()?;
            return self.insert_made(self.line_pieces(i, pieces), &[i]);
        }
        if column_indices(shape).is_some_and(|(i, j)| s == i || s == j) {
            bail!("cut an open satin column with two rails and crossing rungs");
        }
        // (Near enough to a point is that point: no sliver of a curve.)
        let k = if t <= 1e-6 {
            a
        } else if t >= 1.0 - 1e-6 {
            (a + 1) % n
        } else if a < segments {
            bezier::split(&mut path, s, a, t).1
        } else {
            bail!("no such point on the path");
        };
        let sp = path[s].clone();
        let len = sp.anchors.len();
        if sp.closed {
            // From the cut round to the cut again.
            let mut anchors: Vec<_> = (0..len).map(|j| sp.anchors[(k + j) % len]).collect();
            let mut last = anchors[0];
            last.h_out = last.p;
            anchors[0].h_in = anchors[0].p;
            anchors.push(last);
            path[s] = SubPath {
                anchors,
                closed: false,
            };
            self.set_path(i, &path)?;
            self.restyle(uid, first_piece_open);
            return Ok(self.uid_indices(&[uid]));
        }
        if k == 0 || k + 1 >= len {
            bail!("that's an end of the line already: cut it somewhere along it");
        }
        let mut left = sp.anchors[..=k].to_vec();
        left[k].h_out = left[k].p;
        let mut right = sp.anchors[k..].to_vec();
        right[0].h_in = right[0].p;
        let (left, right) = (
            SubPath {
                anchors: left,
                closed: false,
            },
            SubPath {
                anchors: right,
                closed: false,
            },
        );
        if path.len() > 1 {
            // A compound path can include unrelated lines before a
            // marked pair of rails. Splitting one shifts both indices.
            let cut = s as u32 + 1;
            let rails = self.shapes[i].params.rails;
            if rails.is_some_and(|(a, b)| a == cut || b == cut) {
                bail!("that's a rail of a satin column, which is sewn between its two whole rails");
            }
            path[s] = left;
            path.insert(s + 1, right);
            self.set_path(i, &path)?;
            let past = |r: u32| if r > cut { r + 1 } else { r };
            let rails = rails.map(|(a, b)| (past(a), past(b)));
            let id = self.shapes.iter().find(|s| s.uid == uid).map(|s| s.id.clone());
            for s in self.shapes.iter_mut().filter(|s| Some(&s.id) == id.as_ref()) {
                s.params = first_piece_open(&s.params);
                s.params.rails = rails;
            }
            return Ok(self.uid_indices(&[uid]));
        }
        path[0] = left;
        self.set_path(i, &path)?;
        // (Stitches edited by hand were the whole line's: each piece is
        // sewn from its own outline.)
        let id = self.shapes[i].id.clone();
        for k in 0..self.shapes.len() {
            if self.shapes[k].id == id {
                self.set_stitches(k, None);
            }
        }
        self.add_after(uid, vec![right])
    }

    /// Change the settings of every part of the element object `uid` is.
    fn restyle(&mut self, uid: usize, f: fn(&Params) -> Params) {
        let Some(id) = self.shapes.iter().find(|s| s.uid == uid).map(|s| s.id.clone()) else {
            return;
        };
        for s in self.shapes.iter_mut().filter(|s| s.id == id) {
            s.params = f(&s.params);
        }
    }

    /// A copy of the element object `uid` is, with outline `piece`
    /// (design units) instead of its own, placed and sewn straight after
    /// it, with its look; the settings of each are a first and a second
    /// piece's. Returns the indices of the two.
    fn add_after(&mut self, uid: usize, piece: BezPath) -> Result<Vec<usize>> {
        self.sync()?;
        let i = self
            .shapes
            .iter()
            .position(|s| s.uid == uid)
            .ok_or_else(|| anyhow!("the object went away"))?;
        let id = self.shapes[i].id.clone();
        let tree = self.parsed()?;
        let (_, m) = self.usvg_path(&tree, i)?;
        let inv = affine_inv(m).ok_or_else(|| anyhow!("the object is squashed flat"))?;
        let name = self.name_of(i);
        let (at, el, new_id) = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let by_id = super::elements_by_id(&doc);
            let n = *by_id
                .get(id.as_str())
                .ok_or_else(|| anyhow!("element {id} not found"))?;
            let mut k = 2;
            let mut new_id = format!("{name}_#{k}");
            while by_id.contains_key(new_id.as_str()) {
                k += 1;
                new_id = format!("{name}_#{k}");
            }
            let mut attrs = String::new();
            for a in n.attributes() {
                if a.namespace().is_none()
                    && (OUTLINE_ATTRS.contains(&a.name())
                        || [crate::edited::ATTR, crate::edited::STROKE_ATTR].contains(&a.name()))
                {
                    continue;
                }
                attrs.push(' ');
                attrs.push_str(&self.xml[a.range()]);
            }
            let d = bezier::to_svg_d(&bezier::transform(&piece, inv));
            let el = format!(
                "<path id=\"{}\"{attrs} d=\"{}\"/>",
                super::xml_escape(&new_id),
                super::xml_escape(&d)
            );
            (n.range().end, el, new_id)
        };
        let looks: Vec<(Part, [u8; 3], Params)> = self
            .shapes
            .iter()
            .filter(|s| s.id == id)
            .map(|s| (s.part, s.color, s.params.clone()))
            .collect();
        let map = self.uid_map(&HashMap::new());
        self.xml = super::apply_edits(&self.xml, vec![(at..at, el)]);
        self.import(&map)?;
        let mut made = Vec::new();
        for s in &mut self.shapes {
            if s.id == new_id {
                if let Some((_, color, params)) = looks.iter().find(|l| l.0 == s.part) {
                    s.color = *color;
                    s.params = second_piece(params);
                }
                made.push(s.uid);
            } else if s.id == id {
                s.params = first_piece(&s.params);
            }
        }
        // Sewn straight after the first piece, whatever the design's order.
        let mut after = self
            .shapes
            .iter()
            .rposition(|s| s.id == id)
            .ok_or_else(|| anyhow!("the object went away"))?;
        for &m in &made {
            let Some(at) = self.shapes.iter().position(|s| s.uid == m) else {
                continue;
            };
            let s = self.shapes.remove(at);
            if at < after {
                after -= 1;
            }
            after += 1;
            self.shapes.insert(after, s);
        }
        self.sync()?;
        let mut out = self.uid_indices(&[uid]);
        out.extend(self.uid_indices(&made));
        Ok(out)
    }

    /// Path Eraser, also used for strokes under the area Eraser. Keep the
    /// sections of a run in one path for Divide. Separate satin pieces
    /// immediately, or their edges could be read as one column.
    pub fn erase_paths(
        &mut self,
        indices: &[usize],
        under: &dyn Fn(P) -> bool,
        min_len: f64,
    ) -> Result<Erased> {
        self.erase_paths_in(indices, &[], under, min_len)
    }

    /// Path Eraser with a brush footprint for pairing satin rail cuts.
    pub fn erase_paths_in(
        &mut self,
        indices: &[usize],
        band: &[Polyline],
        under: &dyn Fn(P) -> bool,
        min_len: f64,
    ) -> Result<Erased> {
        let mut kept: Vec<_> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i).map(|s| s.uid))
            .collect();
        let mut split = HashMap::new();
        let erase = |path: &[SubPath]| pathtools::erase_near(path, under, min_len);
        let (changed, gone) = self.edit_shape_paths(indices, |shape, path| {
            let pieces = if column_indices(shape).is_some() {
                let col = Column::new(shape, path)?;
                let a = erase(std::slice::from_ref(col.a))?;
                let b = erase(std::slice::from_ref(&col.b))?;
                if a.is_empty() && b.is_empty() {
                    return Some(Vec::new());
                }
                if !col.cut_through(&a, &b, band, under) {
                    return None;
                }
                col.pieces(a, b)?
            } else {
                if sewn_as_set_column(shape) {
                    return None;
                }
                let left = erase(path)?;
                if shape.part != Part::Stroke
                    || shape.outline
                    || shape.params.kind != Some(Kind::Satin)
                    || left.len() < 2
                {
                    return Some(left);
                }
                left.into_iter().map(|sp| vec![sp]).collect()
            };
            split.insert(shape.uid, pieces);
            None
        })?;
        let changed = changed + split.len();
        if !split.is_empty() {
            self.sync()?;
            let mut made = Vec::new();
            let mut replace = Vec::new();
            for (i, shape) in self.shapes.iter().enumerate() {
                if let Some(pieces) = split.remove(&shape.uid) {
                    made.extend(self.line_pieces(i, pieces));
                    replace.push(i);
                }
            }
            let new = self.insert_made(made, &replace)?;
            kept.extend(new.iter().map(|&i| self.shapes[i].uid));
        }
        Ok(Erased {
            changed,
            gone,
            objects: self.uid_indices(&kept),
        })
    }

    /// The Eraser: rub out `region` (rings, even-odd, design units) from
    /// the objects among `indices`. Filled shapes lose that area; lines
    /// lose the stretches where `under` holds (pieces shorter than
    /// `min_len` go too). Text is left alone, and so is a live trace: with
    /// nothing else under the rubbing, it says to convert it first.
    pub fn erase(
        &mut self,
        indices: &[usize],
        region: &[Polyline],
        under: &dyn Fn(P) -> bool,
        min_len: f64,
    ) -> Result<Erased> {
        let region = boolean::normalize(region, FillRule::EvenOdd);
        if parts_kept(&region).is_empty() {
            return Ok(Erased::default());
        }
        let reach = extent(&region);
        self.sync()?;
        // Each element once: as an area if it's a filled shape, else as
        // lines.
        let mut seen = HashSet::new();
        let (mut areas, mut lines) = (Vec::new(), Vec::new());
        for &i in indices {
            let Some(s) = self.shapes.get(i) else { continue };
            if self.lettering(i).is_some() || self.trace_id(i).is_some() || !seen.insert(s.id.clone()) {
                continue;
            }
            let filled = self
                .shapes
                .iter()
                .enumerate()
                .find(|(j, f)| f.id == s.id && self.builds(*j))
                .map(|(j, _)| j);
            match filled {
                Some(f) => areas.push(self.shapes[f].uid),
                None if s.part == Part::Stroke && !s.outline => lines.push(s.uid),
                None => {}
            }
        }
        let mut out = Erased::default();
        let mut kept: Vec<usize> = Vec::new();
        // Lines first: what that takes away renumbers nothing it doesn't
        // name by uid below.
        if !lines.is_empty() {
            let idx = self.uid_indices(&lines);
            let erased = self.erase_paths_in(&idx, &region, under, min_len)?;
            out.changed += erased.changed;
            out.gone += erased.gone;
            kept.extend(erased.objects.iter().map(|&i| self.shapes[i].uid));
        }
        // The rubbing's edge, to tell the corners it makes in what's left.
        let edges: Vec<(P, P)> = region
            .iter()
            .flat_map(|r| (0..r.len()).map(move |k| (r[k], r[(k + 1) % r.len()])))
            .collect();
        let on_edge = |p: P| {
            p.x >= reach.0.x - SAME
                && p.x <= reach.1.x + SAME
                && p.y >= reach.0.y - SAME
                && p.y <= reach.1.y + SAME
                && edges.iter().any(|&(a, b)| off_segment(p, a, b) <= SAME)
        };
        let total = |rings: &[Polyline]| -> f64 {
            boolean::parts(rings, FillRule::EvenOdd)
                .iter()
                .map(|p| area_of(p))
                .sum()
        };
        let mut edits: Vec<(usize, BezPath)> = Vec::new();
        let mut made: Vec<(BezPath, usize, [u8; 3], Params, String)> = Vec::new();
        let mut parted: Vec<usize> = Vec::new();
        let mut gone: Vec<usize> = Vec::new();
        for i in self.uid_indices(&areas) {
            // (Its box first: tidying an outline is the costly part,
            // and most of a design is nowhere near the rubbing.)
            let near = match &self.shapes[i].geometry {
                crate::svg::Geometry::Fill { rings, .. } => meet(extent(rings), reach),
                crate::svg::Geometry::Stroke { lines, width } => {
                    let (lo, hi) = lines.iter().flat_map(|(l, _)| l).fold(
                        (P::new(f64::MAX, f64::MAX), P::new(f64::MIN, f64::MIN)),
                        |(lo, hi), p| (P::new(lo.x.min(p.x), lo.y.min(p.y)), P::new(hi.x.max(p.x), hi.y.max(p.y))),
                    );
                    let w = width.max(1.0);
                    meet((P::new(lo.x - w, lo.y - w), P::new(hi.x + w, hi.y + w)), reach)
                }
            };
            if !near {
                continue;
            }
            let area = self.clean_area(i);
            if area.is_empty() || !meet(extent(&area), reach) {
                continue;
            }
            let left = op(&area, &region, PathOp::MinusFront);
            if total(&area) - total(&left) <= SLIVER {
                kept.push(self.shapes[i].uid);
                continue;
            }
            // (Less the slight bits left against the rubbing's edge: a
            // shape of specks would be sewn as specks.)
            let pieces: Vec<Vec<Polyline>> = parts_kept(&left)
                .into_iter()
                .filter(|p| !(slight(p) && touches(p, &region)))
                .collect();
            if pieces.is_empty() {
                gone.push(self.shapes[i].uid);
                continue;
            }
            let mut corners = self.corners_of(i);
            for r in pieces.iter().flatten() {
                let n = r.len();
                corners.extend((0..n).filter_map(|k| {
                    let beside = [r[(k + n - 1) % n], r[(k + 1) % n]];
                    (on_edge(r[k]) && beside.iter().any(|&q| !on_edge(q))).then_some(r[k])
                }));
            }
            let whole = parts_kept(&area);
            if pieces.len() <= whole.len() {
                // Nibbled, not parted: the same object.
                let path = fit(&pieces.concat(), &corners);
                if path.is_empty() {
                    gone.push(self.shapes[i].uid);
                } else {
                    edits.push((i, path));
                    kept.push(self.shapes[i].uid);
                }
                continue;
            }
            // Parted: a piece each, as the Knife leaves them. The parts it
            // didn't touch stay one piece together.
            let size = |p: &[Polyline]| (area_of(p), p.len());
            let mut uncut: Vec<(f64, usize)> = whole.iter().map(|p| size(p)).collect();
            let (mut together, mut apart): (Vec<Polyline>, Vec<Vec<Polyline>>) =
                (Vec::new(), Vec::new());
            for piece in pieces {
                let (a, n) = size(&piece);
                match uncut
                    .iter()
                    .position(|&(b, m)| m == n && (a - b).abs() <= 1e-6 * b.max(1.0))
                {
                    Some(k) => {
                        uncut.swap_remove(k);
                        together.extend(piece);
                    }
                    None => apart.push(piece),
                }
            }
            if !together.is_empty() {
                apart.push(together);
            }
            let (color, params, name) =
                (self.shapes[i].color, self.made_params(i), self.name_of(i));
            let before = made.len();
            for piece in apart {
                let path = fit(&piece, &corners);
                if !path.is_empty() {
                    made.push((path, self.shapes[i].uid, color, params.clone(), name.clone()));
                }
            }
            // (A trim or a stop after the shape comes after the last of
            // its pieces.)
            let own = &self.shapes[i].params;
            if let Some(first) = made.get_mut(before) {
                first.3.trim_before = own.trim_before;
            }
            // (And a way drawn to the shape is the way to the first.)
            for m in made.iter_mut().skip(before + 1) {
                m.3.via = None;
            }
            if let Some(last) = made.last_mut() {
                (last.3.trim, last.3.stop, last.3.join) = (own.trim, own.stop, own.join);
            }
            parted.push(self.shapes[i].uid);
        }
        out.changed += edits.len();
        out.gone += gone.len();
        if !edits.is_empty() {
            self.set_paths(&edits)?;
        }
        if !made.is_empty() || !gone.is_empty() {
            out.changed += parted.len();
            // Each piece beside the shape it was cut from (an element until
            // it goes).
            let made: Vec<Made> = made
                .into_iter()
                .filter_map(|(path, of, color, params, name)| {
                    let beside = self.shapes.iter().position(|s| s.uid == of)?;
                    Some(Made {
                        path,
                        beside,
                        color,
                        params,
                        name,
                        keep: None,
                        line: None,
                    })
                })
                .collect();
            let mut going = gone.clone();
            going.extend(&parted);
            // (With their outlines: those ran round the shapes as they were.)
            let going = self.with_outlines(&self.uid_indices(&going));
            let new = self.insert_made(made, &going)?;
            kept.extend(new.iter().map(|&i| self.shapes[i].uid));
        }
        if out.changed == 0 && out.gone == 0 {
            self.require_editable_paths(self.traces_in(indices, reach))?;
        }
        out.objects = self.uid_indices(&kept);
        Ok(out)
    }
}

/// [`first_piece`] for a closed outline opened: nothing follows it but
/// what followed it before, so only where sewing starts and ends goes
/// (the cut is where it starts now).
fn first_piece_open(p: &Params) -> Params {
    Params {
        start: None,
        end: None,
        ..p.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Pathfinder;
    use crate::params::Kind;

    const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
      <rect id="box" x="10" y="10" width="40" height="20" fill="#2050c0"/>
      <path id="run" d="M 10 45 L 90 45" fill="none" stroke="#c02020" stroke-width="0.5"/>
      <circle id="ring" cx="75" cy="20" r="10" fill="none" stroke="#20a040" stroke-width="0.5"/>
      <rect id="last" x="60" y="50" width="5" height="5" fill="#000"/>
    </svg>"##;

    fn doc() -> Document {
        let mut d = Document::from_svg(ART, "t", None).unwrap();
        d.import(&HashMap::new()).unwrap();
        d
    }

    fn at(d: &Document, name: &str) -> usize {
        d.shapes
            .iter()
            .position(|s| s.id.starts_with(name))
            .unwrap_or_else(|| panic!("no {name}"))
    }

    fn reopen(d: &Document) -> Document {
        let mut e = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        e.offset = d.offset;
        e.import(&HashMap::new()).unwrap();
        e
    }

    /// A point of the document's, in design units, from one in the SVG
    /// (whose units are millimetres).
    fn pt(d: &Document, x: f64, y: f64) -> P {
        P::new(x * 10.0, y * 10.0) - d.offset
    }

    fn mm2(d: &Document, i: usize) -> f64 {
        total_area(&d.clean_area(i)) / 100.0
    }

    fn total_area(rings: &[Polyline]) -> f64 {
        boolean::parts(rings, FillRule::EvenOdd)
            .iter()
            .map(|p| area_of(p))
            .sum()
    }

    #[test]
    fn divide_separates_erased_lines_and_arcs() {
        for path in [
            bezier::line(P::new(-200., 0.), P::new(200., 0.)),
            vec![bezier::curvature_spline(
                &[
                    (P::new(-200., 0.), false),
                    (P::new(0., -100.), false),
                    (P::new(200., 0.), false),
                ],
                false,
            )],
        ] {
            let mut d = doc();
            let i = d.add_drawing_path(&path, [100, 20, 30], Kind::Run).unwrap();
            let band = boolean::brush_area(&[P::new(0., -200.), P::new(0., 100.)], 20.);
            let r = d.erase(&[i], &band, &|p| p.x.abs() < 10., 1.).unwrap();
            let pieces = d.edit_path(r.objects[0]).unwrap();
            assert_eq!(pieces.len(), 2);
            let out = d.run_pathfinder(&[r.objects], Pathfinder::Divide).unwrap();
            assert_eq!(out.len(), 2);
            for (j, piece) in out.into_iter().zip(pieces) {
                assert_eq!(d.shapes[j].params.kind, Some(Kind::Run));
                assert_eq!(d.shapes[j].color, [100, 20, 30]);
                assert_eq!(d.edit_path(j).unwrap(), vec![piece]);
            }
        }
    }

    #[test]
    fn cutting_filled_shapes_keeps_their_fill_and_thread() {
        let (a, b) = (P::new(-180., -120.), P::new(180., 120.));
        let cut = [P::new(-250., 0.), P::new(250., 0.)];
        let band = boolean::brush_area(&cut, 20.);
        let under = |p: P| p.y.abs() < 10.;
        for shape in [
            bezier::rect(a, b, 0.),
            bezier::ellipse(a, b),
            bezier::polygon(P::default(), 160., 6, 0.2),
            bezier::star(P::default(), 170., 90., 5, -std::f64::consts::FRAC_PI_2),
        ] {
            let mut source = Document::empty();
            source
                .add_drawing_path(&shape, [35, 80, 160], Kind::Fill)
                .unwrap();
            source.shapes[0].params.angle = Some(37.);
            for tool in ["Knife", "Eraser", "Path Eraser", "Scissors"] {
                let mut d = source.clone();
                let pieces = match tool {
                    "Knife" => d.knife(&[0], &cut).unwrap(),
                    "Eraser" => d.erase(&[0], &band, &under, 1.).unwrap().objects,
                    "Path Eraser" => {
                        let left = d.erase_paths(&[0], &under, 1.).unwrap();
                        d.run_pathfinder(&[left.objects], Pathfinder::Divide).unwrap()
                    }
                    _ => d.scissors(0, 0, 0, 0.5).unwrap(),
                };
                let opens = tool == "Scissors";
                assert_eq!(pieces.len(), if opens { 1 } else { 2 }, "{tool} {shape:?}");
                for i in pieces {
                    let s = &d.shapes[i];
                    assert_eq!(s.color, [35, 80, 160]);
                    assert_eq!(s.params.kind, Some(Kind::Fill));
                    assert_eq!(s.params.angle, Some(37.));
                    assert_eq!(d.edit_path(i).unwrap()[0].closed, !opens);
                }
            }
        }
    }

    #[test]
    fn a_failed_piece_import_leaves_the_entire_cut_untouched() {
        let mut d = doc();
        let i = at(&d, "run");
        let before = d.to_svg().unwrap();
        let path = d.edit_path(i).unwrap();
        let mut made = d.line_pieces(i, vec![path.clone(), path]);
        made[1].line = Some(0.);
        assert!(d.insert_made(made, &[i]).is_err());
        assert_eq!(d.to_svg().unwrap(), before);
    }

    #[test]
    fn hairline_cut_preserves_both_runs_and_sewing_order() {
        let mut d = Document::from_svg(&ART.replace("0.5", "0.004"), "t", None).unwrap();
        let i = at(&d, "run");
        let pieces = d.knife(&[i], &[pt(&d, 50., 40.), pt(&d, 50., 50.)]).unwrap();
        assert_eq!(pieces, [i, i + 1]);
        for doc in [&d, &reopen(&d)] {
            assert_eq!(doc.shapes.len(), 5);
            for &j in &pieces {
                let Geometry::Stroke { width, .. } = doc.shapes[j].geometry else { panic!() };
                assert!((width - 0.04).abs() < 1e-5);
                assert!(doc.plan().per_shape[j] > 0);
            }
        }
    }

    #[test]
    fn erasing_around_an_end_does_not_cut_between_unrelated_contacts() {
        let mut source = Document::empty();
        let pair = |x| [(P::new(x, 0.), true), (P::new(x, 50.), true)];
        source.add_column(&[pair(-200.), pair(0.), pair(200.)], [42, 43, 44]).unwrap();
        let detour = [
            P::new(-140., 5.), P::new(-140., -40.), P::new(-260., -40.),
            P::new(-260., 90.), P::new(140., 90.), P::new(140., 45.),
        ];
        let slant = [P::new(-120., -20.), P::new(-60., 70.)];
        let twice = [P::new(-100., -20.), P::new(-100., 70.), P::new(100., 70.), P::new(100., -20.)];
        for (drag, n) in [(&detour[..], 1), (&slant[..], 2), (&twice[..], 3)] {
            let band = boolean::brush_area(drag, 20.);
            let under = |p| drag.windows(2).any(|w| off_segment(p, w[0], w[1]) <= 10.);
            for path_only in [true, false] {
                let mut d = source.clone();
                let result = if path_only {
                    d.erase_paths(&[0], &under, 1.)
                } else {
                    d.erase(&[0], &band, &under, 1.)
                }.unwrap();
                assert_eq!(d.shapes.len(), n);
                if n == 1 {
                    assert_eq!(result.changed, 0);
                    assert_eq!(d.to_svg().unwrap(), source.to_svg().unwrap());
                }
            }
        }
    }

    #[test]
    fn one_sided_cuts_and_divide_leave_a_whole_column_alone() {
        let mut d = Document::empty();
        let pair = |x| [(P::new(x, 0.), false), (P::new(x, 40.), false)];
        d.add_column(&[pair(-200.), pair(0.), pair(200.)], [100, 0, 0])
            .unwrap();
        let before = d.to_svg().unwrap();
        let half = [P::new(70., -20.), P::new(70., 20.)];
        let under = |p: P| (p.x - 70.).abs() < 10. && p.y < 30.;
        assert!(d.knife(&[0], &half).is_err());
        assert_eq!(d.erase_paths(&[0], &under, 1.).unwrap().changed, 0);
        let band = boolean::brush_area(&half, 20.);
        assert_eq!(d.erase(&[0], &band, &under, 1.).unwrap().changed, 0);
        assert!(d.run_pathfinder(&[vec![0]], Pathfinder::Divide).is_err());
        assert_eq!(d.to_svg().unwrap(), before);
    }

    #[test]
    fn scissors_follow_a_slanted_rung_even_with_a_reversed_rail() {
        let mut source = Document::empty();
        let pair = |a, b| [(P::new(a, 0.), true), (P::new(b, 50.), true)];
        let pairs = [pair(-200., -200.), pair(-30., 40.), pair(200., 200.)];
        source.add_column(&pairs, [20, 80, 30]).unwrap();
        let mut path = source.edit_path(0).unwrap();
        path[1] = bezier::reversed(&path[1]);
        source.set_path(0, &path).unwrap();
        for (side, segment, t) in [(0, 1, 0.), (1, 1, 0.), (2, 0, 0.5)] {
            let mut d = source.clone();
            let parts = d.scissors(0, side, segment, t).unwrap();
            assert_eq!(parts.len(), 2);
            let (left, right) = (d.edit_path(parts[0]).unwrap(), d.edit_path(parts[1]).unwrap());
            assert_eq!((left.len(), right.len()), (2, 2), "no redundant rung at the cut");
            for k in 0..2 {
                let end = left[k].anchors.last().unwrap().p;
                assert!(end.dist(pairs[1][k].0) < 0.1, "side {side}, rail {k}, {end:?}");
                assert!(right[k].anchors[0].p.dist(end) < 0.01);
            }
        }
    }

    #[test]
    fn scissors_on_a_rung_cut_where_its_stitch_is() {
        // A 6 as a drawn column: its last rung reaches past the inner rail
        // to where the column begins, which is nearer than the outer rail.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="six_satin_rails=1+2" fill="none" stroke="#123456" stroke-width="0.2" transform="translate(50 50)"
            d="M0 -5 H40 V40 H-10 V-40 M0 5 H30 V30 H0 V-40 M20 -6.5 V6.5 M28.5 17 H41.5 M15 28.5 V41.5 M1.5 -4.9 L-11.5 -6.2"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let end = |sp: &SubPath| sp.anchors.last().unwrap().p;
        let was = d.edit_path(0).unwrap();
        let parts = d.scissors(0, 5, 0, 0.5).unwrap();
        assert_eq!(parts.len(), 2);
        let first = d.edit_path(parts[0]).unwrap();
        // Across the last stretch, down from the corner at its top.
        for (rail, corner) in [(0, 3), (1, 3)] {
            let (at, from) = (end(&first[rail]), was[rail].anchors[corner].p);
            assert!((at.x - from.x).abs() < 0.5 && at.y < from.y - 300.0, "rail {rail}: {at:?}");
        }
    }

    #[test]
    fn repeated_cuts_keep_a_satin_stroke_as_separate_centerlines() {
        let mut d = Document::empty();
        let line = bezier::line(P::new(-500., 0.), P::new(500., 0.));
        d.add_drawing_stroke(&line, [0, 0, 150], Kind::Satin, 3.).unwrap();
        let mut knife = d.clone();
        let cut = [
            P::new(-100., -30.),
            P::new(-100., 30.),
            P::new(100., 30.),
            P::new(100., -30.),
        ];
        assert_eq!(knife.knife(&[0], &cut).unwrap(), vec![0, 1, 2]);
        // Both gaps fall between the original 48 evenly spaced probes.
        let erased = d
            .erase_paths(&[0], &|p| (p.x.abs() - 100.).abs() < 1., 0.5)
            .unwrap();
        assert_eq!(erased.objects, vec![0, 1, 2]);
        for doc in [reopen(&knife), reopen(&d)] {
            for shape in &doc.shapes {
                assert_eq!(shape.params.kind, Some(Kind::Satin));
                assert_eq!(shape.params.rails, None);
                let Geometry::Stroke { width, lines } = &shape.geometry else {
                    panic!()
                };
                assert_eq!(lines.len(), 1);
                assert!((width - 30.).abs() < 0.1);
            }
        }
    }

    #[test]
    fn knife_splits_a_drawn_satin_column() {
        let mut d = doc();
        let pair = |x| [(P::new(x, 0.), false), (P::new(x, 40.), false)];
        let i = d
            .add_column(&[pair(-200.), pair(-80.), pair(80.), pair(200.)], [180, 0, 0])
            .unwrap();
        d.shapes[i].params.spacing = Some(0.45);
        d.shapes[i].params.trim_before = Some(true);
        d.shapes[i].params.stop = Some(true);
        let out = d.knife(&[i], &[P::new(0., -20.), P::new(0., 60.)]).unwrap();
        assert_eq!(out.len(), 2);
        let mut d = reopen(&d);
        assert_eq!(d.shapes[out[0]].params.trim_before, Some(true));
        assert_eq!(d.shapes[out[1]].params.trim_before, None);
        assert_eq!(d.shapes[out[0]].params.stop, None);
        assert_eq!(d.shapes[out[1]].params.stop, Some(true));
        for &j in &out {
            assert_eq!(d.shapes[j].params.spacing, Some(0.45));
            assert_eq!(d.shapes[j].params.rails, Some((1, 2)));
            assert_eq!(d.shapes[j].params.kind, Some(Kind::Satin));
            let r = crate::design::satin_rails(&d.shapes[j]).remove(0).unwrap();
            assert_eq!(r.sync.len(), 1);
        }
        let left = d.edit_path(out[0]).unwrap();
        let right = d.edit_path(out[1]).unwrap();
        d.transform(&out[1..], crate::geom::translation(P::new(100., 20.)))
            .unwrap();
        assert_eq!(d.edit_path(out[0]).unwrap(), left);
        assert_ne!(d.edit_path(out[1]).unwrap(), right);
    }

    #[test]
    fn the_scissors_split_a_line_in_two_sewn_one_after_the_other() {
        let mut d = doc();
        let run = at(&d, "run");
        d.shapes[run].params.trim = Some(true);
        let n = d.shapes.len();
        let out = d.scissors(run, 0, 0, 0.25).unwrap();
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(d.shapes.len(), n + 1);
        let (a, b) = (out[0], out[1]);
        assert_eq!(b, a + 1, "the second piece is sewn straight after the first");
        assert_eq!(d.shapes[a].color, d.shapes[b].color);
        assert_eq!(d.shapes[a].params.kind, d.shapes[b].params.kind);
        assert_eq!(d.shapes[a].params.trim, None, "the trim follows the second piece");
        assert_eq!(d.shapes[b].params.trim, Some(true));
        let len = |d: &Document, i: usize| -> f64 {
            d.edit_path(i)
                .unwrap()
                .iter()
                .flat_map(|sp| sp.segments().into_iter().map(|(x, y)| sp.cubic(x, y)))
                .map(|c| c[0].dist(c[3]))
                .sum()
        };
        let (la, lb) = (len(&d, a), len(&d, b));
        assert!((la / (la + lb) - 0.5).abs() > 0.05, "cut where asked, not halfway");
        // (Straight: t = 0.25 is 3t² − 2t³ = 0.156 of the way.)
        assert!((la / (la + lb) - 0.15625).abs() < 0.01, "{la} {lb}");
        let e = reopen(&d);
        assert_eq!(e.shapes.len(), n + 1, "saved and read back");
        assert_eq!(e.shapes[b].params.trim, Some(true));
    }

    #[test]
    fn a_cut_lines_second_piece_takes_neither_its_drawn_way_nor_its_edited_stitches() {
        let mut d = doc();
        let run = at(&d, "run");
        d.shapes[run].params.via = Some(vec![
            crate::params::LinePoint::corner(20.0, 40.0),
            crate::params::LinePoint::corner(30.0, 40.0),
        ]);
        let mut own = d.plan().shape_stitches(run);
        own[0][1] = own[0][1] + P::new(10.0, 0.0);
        let s = crate::edited::Stitches::at_origin(&own, d.shapes[run].origin);
        d.set_stitches(run, s);
        assert!(d.shapes[run].stitches.is_some());
        let out = d.scissors(run, 0, 0, 0.5).unwrap();
        let (a, b) = (out[0], out[1]);
        assert!(d.shapes[a].params.via.is_some(), "the way drawn to it is the way to its first piece");
        assert_eq!(d.shapes[b].params.via, None, "the second is come to from the cut");
        assert!(d.shapes[a].stitches.is_none() && d.shapes[b].stitches.is_none(), "each sewn from its own outline");
        let svg = d.to_svg().unwrap();
        assert_eq!(svg.matches(crate::edited::STROKE_ATTR).count() + svg.matches(crate::edited::ATTR).count(), 0, "{svg}");
        // (Each piece's stitches keep to its own half.)
        let reach = |i: usize| d.plan().shape_stitches(i).iter().flatten().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
        let (ra, rb) = (reach(a), reach(b));
        assert!(ra.1 <= rb.0 + 1.0, "{ra:?} {rb:?}");
    }

    #[test]
    fn a_column_changed_to_another_stitch_is_cut_as_lines() {
        let pair = |x| [(P::new(x, 0.), false), (P::new(x, 40.), false)];
        let column = || {
            let mut d = doc();
            let i = d.add_column(&[pair(-200.), pair(200.)], [180, 0, 0]).unwrap();
            // Changing the stitch type keeps the rails in the params.
            d.shapes[i].params.kind = Some(Kind::Run);
            assert!(d.shapes[i].params.rails.is_some());
            (d, i)
        };
        let (mut d, i) = column();
        let out = d.knife(&[i], &[P::new(0., -20.), P::new(0., 60.)]).unwrap();
        assert!(out.len() >= 2, "{out:?}");
        assert!(out.iter().all(|&j| d.shapes[j].params.rails.is_none()));
        let (mut d, i) = column();
        let r = d.erase_paths(&[i], &|p| p.x.abs() < 10., 1.).unwrap();
        assert!(!r.objects.is_empty());
    }

    #[test]
    fn a_column_with_an_unrelated_line_is_protected_and_its_rails_renumbered() {
        const RAILS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <path id="col" d="M10 80 L60 80 M10 90 L60 90 M10 94 L60 94" fill="none" stroke="#000" stroke-width="1"/>
        </svg>"##;
        let mut d = Document::from_svg(RAILS, "t", None).unwrap();
        d.import(&HashMap::new()).unwrap();
        let col = at(&d, "col");
        d.shapes[col].params.rails = Some((2, 3));
        let before = d.edit_path(col).unwrap().len();
        assert!(d.scissors(col, 1, 0, 0.5).is_err(), "a rail is left whole");
        assert_eq!(d.edit_path(col).unwrap().len(), before);
        let out = d.scissors(col, 0, 0, 0.5).unwrap();
        assert_eq!(d.edit_path(out[0]).unwrap().len(), before + 1);
        assert_eq!(d.shapes[out[0]].params.rails, Some((3, 4)), "the same two lines, one further on");
    }

    #[test]
    fn one_knife_stroke_can_cut_a_fill_a_run_and_a_column_in_order() {
        let mut d = Document::empty();
        let area = bezier::rect(P::new(-150., -160.), P::new(150., -80.), 0.);
        let line = bezier::line(P::new(-150., 0.), P::new(150., 0.));
        let pair = |x| [(P::new(x, 80.), false), (P::new(x, 120.), false)];
        d.add_drawing_path(&area, [200, 0, 0], Kind::Fill).unwrap();
        d.add_drawing_path(&line, [0, 100, 0], Kind::Run).unwrap();
        d.add_column(&[pair(-150.), pair(150.)], [0, 0, 200]).unwrap();
        let cut = [P::new(0., -200.), P::new(0., 200.)];
        let made = d.knife(&[2, 0, 1], &cut).unwrap();
        assert_eq!(made, vec![0, 1, 2, 3, 4, 5]);
        let d = reopen(&d);
        for (pair, kind) in d.shapes.chunks_exact(2).zip([Kind::Fill, Kind::Run, Kind::Satin]) {
            assert_eq!(pair[0].color, pair[1].color);
            assert!(pair.iter().all(|piece| piece.params.kind == Some(kind)));
        }
    }

    #[test]
    fn the_scissors_open_a_closed_path_where_clicked() {
        let mut d = doc();
        let ring = at(&d, "ring");
        let n = d.shapes.len();
        let p = d.edit_path(ring).unwrap();
        assert!(p[0].closed);
        let out = d.scissors(ring, 0, 1, 0.5).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(d.shapes.len(), n, "the same object");
        let q = d.edit_path(out[0]).unwrap();
        assert!(!q[0].closed, "opened");
        let ends = (q[0].anchors[0].p, q[0].anchors.last().unwrap().p);
        assert!(ends.0.dist(ends.1) < 0.01, "both ends at the cut");
        assert_eq!(q[0].anchors.len(), p[0].anchors.len() + 2);
    }

    #[test]
    fn the_scissors_wont_cut_at_an_end() {
        let mut d = doc();
        let run = at(&d, "run");
        assert!(d.scissors(run, 0, 0, 0.0).is_err());
        assert!(d.scissors(run, 0, 0, 1.0).is_err());
    }

    #[test]
    fn the_eraser_nibbles_a_fill_and_parts_one_it_crosses() {
        let mut d = doc();
        let box_ = at(&d, "box");
        let was = mm2(&d, box_);
        assert!((was - 800.0).abs() < 1.0, "{was}");
        // A dab on the top edge: the same object, less a bite.
        let dab = boolean::brush_area(&[pt(&d, 30.0, 10.0)], 40.0);
        let r = d.erase(&[box_], &dab, &|_| false, 1.0).unwrap();
        assert_eq!((r.changed, r.gone), (1, 0));
        assert_eq!(r.objects, vec![box_]);
        let bitten = mm2(&d, box_);
        assert!(bitten < was - 3.0 && bitten > was - 10.0, "{bitten}");
        // Right across it: two objects, each sewn as it was.
        let n = d.shapes.len();
        let line = [pt(&d, 30.0, 0.0), pt(&d, 30.0, 40.0)];
        let band = boolean::brush_area(&line, 20.0);
        let r = d.erase(&[at(&d, "box")], &band, &|_| false, 1.0).unwrap();
        assert_eq!(r.objects.len(), 2, "{r:?}");
        assert_eq!((r.changed, r.gone), (1, 0), "one object, parted");
        assert_eq!(d.shapes.len(), n + 1);
        let left: f64 = r.objects.iter().map(|&i| mm2(&d, i)).sum();
        // (A 2 mm band down 20 mm, less where it crosses the bite.)
        assert!(left > bitten - 41.0 && left < bitten - 33.0, "{left} vs {bitten}");
        for &i in &r.objects {
            assert_eq!(d.shapes[i].color, [0x20, 0x50, 0xc0]);
        }
        let e = reopen(&d);
        assert_eq!(e.shapes.len(), d.shapes.len());
    }

    #[test]
    fn the_eraser_cuts_lines_and_rubs_out_whats_wholly_under_it() {
        let mut d = doc();
        let (run, last) = (at(&d, "run"), at(&d, "last"));
        let line = [pt(&d, 50.0, 40.0), pt(&d, 50.0, 50.0)];
        let band = boolean::brush_area(&line, 20.0);
        let near = |q: P| (q.x - line[0].x).abs() <= 10.0;
        let r = d.erase(&[run, last], &band, &near, 1.0).unwrap();
        assert_eq!((r.changed, r.gone), (1, 0), "{r:?}");
        let path = d.edit_path(at(&d, "run")).unwrap();
        assert_eq!(path.len(), 2, "a gap in the line");
        // A box round the last shape: it's gone.
        let (a, b) = (pt(&d, 58.0, 48.0), pt(&d, 67.0, 57.0));
        let rect = vec![vec![a, P::new(b.x, a.y), b, P::new(a.x, b.y)]];
        let inside = |q: P| q.x >= a.x && q.x <= b.x && q.y >= a.y && q.y <= b.y;
        let last = at(&d, "last");
        let r = d.erase(&[last], &rect, &inside, 1.0).unwrap();
        assert_eq!(r.gone, 1);
        assert!(d.shapes.iter().all(|s| !s.id.starts_with("last")));
    }

    #[test]
    fn the_eraser_leaves_what_it_misses_alone() {
        let mut d = doc();
        let box_ = at(&d, "box");
        let svg = d.to_svg().unwrap();
        let dab = boolean::brush_area(&[pt(&d, 90.0, 5.0)], 20.0);
        let r = d.erase(&[box_], &dab, &|_| false, 1.0).unwrap();
        assert_eq!((r.changed, r.gone), (0, 0));
        assert_eq!(d.to_svg().unwrap(), svg);
    }
}

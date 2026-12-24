//! Stitch › Break into Columns: a satin worked out from a shape's outline,
//! made the objects it's sewn as, to see and change: each column a
//! two-rail satin of its own (its rails and rungs), in the order and the
//! way round the planner sews them, so that what's sewn is as it was. As
//! Ink/Stitch leaves the result of its Auto-Route Satin Columns: ordinary
//! objects, which the sewing order, start and end points, trims and the
//! path tools all work on as on any other.

use super::{Document, xml_escape};
use crate::bezier::{self, Anchor, BezPath, SubPath};
use crate::geom::{IDENTITY, P, affine_inv, affine_mul};
use crate::params::{Kind, Params};
use crate::stitch::satin::{self, Rails};
use crate::svg::{Geometry, Part};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;

/// Rungs on a piece of satin no further apart than this (units): enough to
/// hold its stitches square to it, as the column it came from had them.
const RUNG_EVERY: f64 = 15.0;

/// How far past each rail a rung reaches (of the column's width there), so
/// that it's seen to cross both.
const RUNG_OVER: f64 = 0.15;

/// What one object comes to, broken into columns: its pieces as paths (in
/// design units) with their settings, in sewing order.
struct Pieces {
    paths: Vec<(BezPath, Params, &'static str)>,
}

impl Document {
    /// Break each of `indices` (a filled shape sewn in satin) into the
    /// columns it's sewn as, routed: see the module. Returns the new
    /// objects' indices.
    pub fn break_into_columns(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        // All or nothing: a refusal part-way leaves the document as it was.
        let mut next = self.clone();
        let made = next.columns_of(indices)?;
        *self = next;
        Ok(made)
    }

    fn columns_of(&mut self, indices: &[usize]) -> Result<Vec<usize>> {
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        // (The order each satin's columns are sewn in, as planned now.)
        let planned = self.plan();
        let uid_to_idx: HashMap<usize, usize> = self
            .shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.uid, i))
            .collect();
        let order_of = |i: usize| -> Vec<(usize, bool)> {
            planned
                .satin_columns
                .iter()
                .filter(|(s, ..)| *s == i)
                .map(|&(_, c, turned)| (c, turned))
                .collect()
        };
        let orders: HashMap<usize, Vec<(usize, bool)>> = uids
            .iter()
            .filter_map(|uid| uid_to_idx.get(uid).copied())
            .map(|i| (self.shapes[i].uid, order_of(i)))
            .collect();
        let mut why = "select a filled shape sewn in satin";
        let mut seen = std::collections::HashSet::new();
        // (By uid: making an outline its own object moves the rest along.)
        let mut items: Vec<(usize, Pieces, [u8; 3], String)> = Vec::new();
        for uid in uids {
            if !seen.insert(uid) {
                continue;
            }
            let Some(&i) = uid_to_idx.get(&uid) else {
                continue;
            };
            let s = &self.shapes[i];
            if !matches!(s.geometry, Geometry::Fill { .. })
                || s.part != Part::Fill
                || s.params.kind != Some(Kind::Satin)
                || s.params.is_border()
            {
                continue;
            }
            if s.guides().is_some() {
                why = "guided satin keeps its outline; edit its virtual divisions instead";
                continue;
            }
            if self.lettering(i).is_some() {
                why = "turn the text into shapes first (Type › Create Outlines)";
                continue;
            }
            let pieces = pieces_of(
                &self.shapes[i],
                orders.get(&uid).map_or(&[][..], |o| o.as_slice()),
            );
            if pieces.paths.is_empty() {
                why = "that shape has no columns to break into";
                continue;
            }
            items.push((uid, pieces, self.shapes[i].color, self.name_of(i)));
        }
        if items.is_empty() {
            bail!("{why}");
        }
        // An outline outlives the shape it's on, so it's made an element of
        // its own first. (Left on the shape's, the element would stay for
        // it, and the shape with it: there and not sewn, the next time the
        // file is opened.)
        let broken: Vec<usize> = items.iter().map(|x| uid_to_idx[&x.0]).collect();
        let mut outlines = self.with_outlines(&broken);
        outlines.retain(|&i| self.shapes[i].outline);
        outlines.sort_unstable();
        // (Each shape's outline, by their uids: the columns go in the file
        // before it, so it's drawn over them as it was over the shape.)
        let mut under: HashMap<usize, usize> = HashMap::new();
        // (What the file, read again below, doesn't say of them yet: their
        // locks, and their stitches as edited by hand, from where.)
        type Kept = (usize, Option<bool>, Option<std::sync::Arc<crate::edited::Stitches>>, crate::geom::P);
        let mut kept: Vec<Kept> = Vec::new();
        if !outlines.is_empty() {
            let of: HashMap<String, usize> =
                broken.iter().map(|&i| (self.shapes[i].id.clone(), self.shapes[i].uid)).collect();
            // (A locked one too: nothing about it changes, and it's locked
            // again after.)
            let was: Vec<(usize, Option<bool>)> = outlines
                .iter()
                .map(|&o| {
                    let s = &mut self.shapes[o];
                    (of[&s.id], s.params.lock.take())
                })
                .collect();
            for (i, (shape, lock)) in self.detach_outlines(&outlines)?.into_iter().zip(was) {
                under.insert(shape, self.shapes[i].uid);
                let s = &self.shapes[i];
                kept.push((s.uid, lock, s.stitches.clone(), s.origin));
            }
        }
        let place: HashMap<usize, usize> =
            self.shapes.iter().enumerate().map(|(i, s)| (s.uid, i)).collect();
        let m = self.mm_to_user()?;
        let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::with_capacity(items.len());
        let mut to_delete: Vec<usize> = Vec::with_capacity(items.len());
        // (Each column's id and thread, and where its shape was sewn.)
        let mut made_ids: Vec<(String, [u8; 3], usize)> = Vec::new();
        {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let by_id = super::elements_by_id(&doc);
            let mut taken: std::collections::HashSet<String> =
                by_id.keys().map(|s| (*s).to_string()).collect();
            let mut next_suffix: HashMap<String, usize> = HashMap::new();
            let mut fresh = |base: &str| -> String {
                let k = next_suffix.entry(base.to_string()).or_insert(1);
                let mut id = if *k == 1 {
                    base.to_string()
                } else {
                    format!("{base}_#{}", *k)
                };
                while taken.contains(&id) {
                    *k += 1;
                    id = format!("{base}_#{}", *k);
                }
                *k += 1;
                taken.insert(id.clone());
                id
            };
            for (uid, pieces, color, name) in items {
                let i = *place.get(&uid).ok_or_else(|| anyhow!("{name} not found"))?;
                let hex = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
                let group = fresh(&format!("{name}_columns"));
                let mut body = String::new();
                for (k, (path, params, what)) in pieces.paths.iter().enumerate() {
                    // (All of theirs, what the shape's groups give it too.)
                    let mut tokens = params.tokens();
                    tokens.push(crate::svg::OWN_ONLY.into());
                    let tokens = tokens.join("_");
                    let id = fresh(&format!("{name}_{what}{}_{tokens}", k + 1));
                    let d = bezier::to_svg_d(&bezier::transform(
                        path,
                        [0.1, 0.0, 0.0, 0.1, 0.0, 0.0],
                    ));
                    let paint = if params.kind == Some(Kind::Fill) {
                        format!("fill=\"{hex}\" fill-rule=\"evenodd\"")
                    } else {
                        format!(
                            "fill=\"none\" stroke=\"{hex}\" stroke-width=\"0.2\" stroke-linejoin=\"round\""
                        )
                    };
                    body.push_str(&format!(
                        "<path id=\"{}\" d=\"{d}\" {paint}/>",
                        xml_escape(&id)
                    ));
                    made_ids.push((id, color, i));
                }
                let s = &self.shapes[under.get(&uid).map_or(i, |o| place[o])];
                let n = *by_id
                    .get(s.id.as_str())
                    .ok_or_else(|| anyhow!("element {} not found", s.id))?;
                let groups: Vec<_> = n
                    .ancestors()
                    .skip(1)
                    .filter(|a| a.is_element() && *a != doc.root_element())
                    .collect();
                let inside = groups
                    .iter()
                    .rev()
                    .filter_map(|g| g.attribute("transform"))
                    .fold(IDENTITY, |all, t| {
                        affine_mul(all, super::edit::parse_transform(t))
                    });
                let (at, undo) = match affine_inv(inside) {
                    Some(out) if groups.iter().all(|g| g.tag_name().name() == "g") => {
                        (n.range().start, out)
                    }
                    // (Inside something that isn't a plain group, or one
                    // that can't be undone: before the whole of that.)
                    _ => {
                        let top = groups.last().copied().unwrap_or(n);
                        (top.range().start, IDENTITY)
                    }
                };
                self.next_group += 1;
                let el = format!(
                    "<g id=\"tl-drawing-{}\" transform=\"{}\"><g id=\"{}\">{body}</g></g>\n",
                    self.next_group,
                    super::edit::fmt_matrix(affine_mul(undo, m)),
                    xml_escape(&group)
                );
                edits.push((at..at, el));
                to_delete.push(i);
            }
        }
        self.xml = super::apply_edits(&self.xml, edits);
        self.delete_many(&to_delete)?;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        // Sewn where their shapes were, in a design that has an order of
        // its own (they're read as coming after everything that's in it).
        let from: HashMap<&str, usize> = made_ids.iter().map(|(id, _, i)| (id.as_str(), *i)).collect();
        self.shapes.sort_by_key(|s| from.get(s.id.as_str()).or(place.get(&s.uid)).copied().unwrap_or(usize::MAX));
        for (uid, lock, stitches, origin) in kept {
            if let Some(i) = self.shapes.iter().position(|s| s.uid == uid) {
                self.shapes[i].params.lock = lock;
                let to = self.shapes[i].origin;
                self.set_stitches(i, stitches.and_then(|s| s.rebased(origin, to)));
            }
        }
        let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(self.shapes.len());
        for (i, s) in self.shapes.iter().enumerate() {
            id_to_idx.entry(s.id.as_str()).or_insert(i);
        }
        let mut assigns = Vec::with_capacity(made_ids.len());
        for (id, color, _) in &made_ids {
            if let Some(&n) = id_to_idx.get(id.as_str()) {
                assigns.push((n, *color));
            }
        }
        let mut made = Vec::with_capacity(assigns.len());
        for (n, color) in assigns {
            self.shapes[n].color = color;
            made.push(n);
        }
        Ok(made)
    }
}

/// The shape's columns as paths, in `order` (each column, by its place
/// among the shape's, and whether it's sewn from its end: as the planner
/// sewed them, [`crate::design::Design::satin_columns`]), any it left out
/// after: each as its two rails and its rungs (sewn together, as one
/// satin's columns, they're lapped where they meet as the shape's were:
/// see `design::joined_satin`); then the parts that couldn't be columns,
/// filled as they were.
fn pieces_of(shape: &crate::svg::Shape, order: &[(usize, bool)]) -> Pieces {
    let parts = crate::design::satin_rails(shape);
    let columns: Vec<Rails> = parts
        .iter()
        .filter_map(|p| p.as_ref().ok())
        .cloned()
        .collect();
    let mut satin_params = shape.params.clone();
    satin_params.kind = Some(Kind::Satin);
    satin_params.rails = Some((1, 2));
    satin_params.border = None;
    satin_params.overlap = None;
    satin_params.cut = None;
    satin_params.mitred = None;
    satin_params.width = None;
    satin_params.start = None;
    satin_params.end = None;
    satin_params.trim = None;
    satin_params.join = None;
    satin_params.trim_before = None;
    satin_params.stop = None;
    satin_params.order = None;
    let mut paths: Vec<(BezPath, Params, &'static str)> = Vec::new();
    let mut order = order.to_vec();
    order.extend(
        (0..columns.len())
            .filter(|c| !order.iter().any(|(o, _)| o == c))
            .map(|c| (c, false))
            .collect::<Vec<_>>(),
    );
    for (c, turned) in order {
        let Some(r) = columns.get(c) else {
            continue;
        };
        let r = if turned {
            satin::reversed(r)
        } else {
            r.clone()
        };
        paths.push((rails_path(&r), satin_params.clone(), "satin"));
    }
    let fill_params = Params {
        kind: Some(Kind::Fill),
        start: None,
        end: None,
        trim: None,
        join: None,
        trim_before: None,
        stop: None,
        keep: None,
        order: None,
        ..shape.params.clone()
    };
    for (rings, _) in parts.iter().filter_map(|p| p.as_ref().err()) {
        let path: BezPath = rings
            .iter()
            .filter(|r| r.len() >= 3)
            .map(|r| SubPath {
                anchors: r.iter().map(|&p| Anchor::corner(p)).collect(),
                closed: true,
            })
            .collect();
        if !path.is_empty() {
            paths.push((path, fill_params.clone(), "fill"));
        }
    }
    if let Some(first) = paths.first_mut() {
        first.1.trim_before = shape.params.trim_before;
    }
    // What the shape said happens after it (a cut, a stop) is after the
    // last of its pieces.
    if let Some(last) = paths.last_mut() {
        (last.1.trim, last.1.stop, last.1.join) =
            (shape.params.trim, shape.params.stop, shape.params.join);
    }
    Pieces { paths }
}

/// A satin column drawn as pairs of points, one on each edge of it (the
/// Satin Column tool's, each point with whether it's a corner): rail a
/// through the first of every pair and rail b through the second, curved
/// as the Curvature tool curves through points, then a rung across at each
/// pair between the first and the last, which are the column's ends. A
/// stitch lies along each rung, and the ones between turn from one to the
/// next. None with fewer than two pairs, or when the column has no width
/// or no length.
pub fn column_from_pairs(pairs: &[[(P, bool); 2]]) -> Option<BezPath> {
    if pairs.len() < 2 {
        return None;
    }
    let side = |k: usize| -> Vec<(P, bool)> { pairs.iter().map(|p| p[k]).collect() };
    let (a, b) = (side(0), side(1));
    let length = |pts: &[(P, bool)]| -> f64 { pts.windows(2).map(|w| w[0].0.dist(w[1].0)).sum() };
    let wide = pairs.iter().any(|p| p[0].0.dist(p[1].0) > 1.0);
    if !wide || length(&a) < 1.0 || length(&b) < 1.0 {
        return None;
    }
    let mut path = vec![
        bezier::curvature_spline(&a, false),
        bezier::curvature_spline(&b, false),
    ];
    for p in &pairs[1..pairs.len() - 1] {
        let (a, b) = (p[0].0, p[1].0);
        if a.dist(b) < 1e-6 {
            continue;
        }
        let over = (b - a) * RUNG_OVER;
        path.push(open(&[a - over, b + over]));
    }
    Some(path)
}

impl Document {
    /// Add a satin column drawn as pairs of points (design units; see
    /// [`column_from_pairs`]): one two-rail satin object, as Break into
    /// Columns makes them, which says which of its subpaths are its rails.
    /// Returns its index.
    pub fn add_column(&mut self, pairs: &[[(P, bool); 2]], color: [u8; 3]) -> Result<usize> {
        let path = column_from_pairs(pairs)
            .ok_or_else(|| anyhow!("a column needs two pairs of points, some way apart"))?;
        self.sync()?;
        let m = self.mm_to_user()?;
        // Design units → mm, inside a group that maps mm to the document.
        let d = bezier::to_svg_d(&bezier::transform(&path, [0.1, 0.0, 0.0, 0.1, 0.0, 0.0]));
        let hex = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
        self.next_group += 1;
        let n = self.next_group;
        let id = format!("column_{n}_satin_rails=1+2");
        let group = format!(
            "<g id=\"tl-drawing-{n}\" transform=\"{}\"><path id=\"{id}\" d=\"{d}\" fill=\"none\" stroke=\"{hex}\" stroke-width=\"0.2\" stroke-linejoin=\"round\"/></g>\n",
            super::edit::fmt_matrix(m),
        );
        super::insert_before_root_close(&mut self.xml, &group)?;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        self.shapes
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow!("the column has no area"))
    }
}

/// A piece of satin as a path: rail a, rail b, then its rungs, each a
/// little longer than the column is wide there.
fn rails_path(r: &Rails) -> BezPath {
    let mut path = vec![rail(&r.a), rail(&r.b)];
    let pairs = satin::pairs(r, RUNG_EVERY);
    let inner = pairs.iter().skip(1).take(pairs.len().saturating_sub(2));
    path.extend(inner.map(|&(a, b)| rung(a, b)));
    path
}

/// A rung from `a` on one rail to `b` on the other.
pub(super) fn rung(a: P, b: P) -> SubPath {
    let over = (b - a) * RUNG_OVER;
    open(&[a - over, b + over])
}

/// A rail as few points as follow it (curves fitted as path operations'
/// results are, corners kept), so it can be reshaped by hand.
fn rail(pts: &[P]) -> SubPath {
    crate::bezier::fit_outline(pts, false, super::paths::RESULT_TOL, 40.0)
        .filter(|sp| sp.anchors.len() >= 2)
        .unwrap_or_else(|| open(pts))
}

pub(super) fn open(pts: &[P]) -> SubPath {
    SubPath {
        anchors: pts.iter().map(|&p| Anchor::corner(p)).collect(),
        closed: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An H, 20 mm tall, its stems 3 mm wide and its bar 2 mm, as one
    /// filled shape sewn in satin.
    const H: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
      <path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
    </svg>"##;

    #[test]
    fn a_column_drawn_as_pairs_is_a_two_rail_satin_that_sews_along_its_rungs() {
        let mut d = Document::from_svg(H, "t", None).unwrap();
        let n = d.shapes.len();
        // A bend, 4 mm wide: three pairs, the middle one leaning.
        let pt = |x: f64, y: f64| (P::new(x, y), false);
        let pairs = [
            [pt(-300.0, 200.0), pt(-300.0, 240.0)],
            [pt(-150.0, 120.0), pt(-120.0, 150.0)],
            [pt(0.0, 200.0), pt(0.0, 240.0)],
        ];
        let i = d.add_column(&pairs, [200, 0, 0]).unwrap();
        assert_eq!(d.shapes.len(), n + 1);
        let s = &d.shapes[i];
        assert_eq!(s.params.kind, Some(Kind::Satin));
        assert_eq!(s.params.rails, Some((1, 2)));
        assert_eq!(s.color, [200, 0, 0]);
        // Its path: the two rails through the points, and one rung (the
        // ends need none), a little longer than the column is wide.
        let path = d.edit_path(i).unwrap();
        assert_eq!(path.len(), 3);
        for (k, rail) in path[..2].iter().enumerate() {
            assert_eq!(rail.anchors.len(), 3);
            for (a, p) in rail.anchors.iter().zip(&pairs) {
                assert!(a.p.dist(p[k].0) < 0.1, "rail {k}: {:?} vs {:?}", a.p, p[k].0);
            }
            assert!(rail.anchors[1].is_smooth(), "curved through the middle point");
        }
        let rung = &path[2].anchors;
        let across = pairs[1][0].0.dist(pairs[1][1].0);
        assert!((rung[0].p.dist(rung[1].p) - across * (1.0 + 2.0 * RUNG_OVER)).abs() < 0.1);
        // Read as a column: the stitch at the rung lies along it.
        let mut read = crate::design::satin_rails(&d.shapes[i]);
        assert_eq!(read.len(), 1, "one column");
        let r = read.remove(0).expect("read as a column");
        assert_eq!(r.sync.len(), 1, "the rung holds a stitch");
        let lean = (pairs[1][1].0 - pairs[1][0].0) * (1.0 / across);
        let near = satin::pairs(&r, 2.0)
            .into_iter()
            .min_by(|x, y| x.0.dist(pairs[1][0].0).total_cmp(&y.0.dist(pairs[1][0].0)))
            .unwrap();
        let dir = (near.1 - near.0) * (1.0 / near.0.dist(near.1));
        assert!(dir.dot(lean).abs() > 0.99, "{dir:?} along {lean:?}");
        // It holds through a save and reopen.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[i].params.rails, Some((1, 2)));
        assert_eq!(again.edit_path(i).unwrap().len(), 3);
        // Too little to be a column.
        assert!(d.add_column(&pairs[..1], [0; 3]).is_err());
        assert!(column_from_pairs(&[[pt(0.0, 0.0), pt(0.0, 0.0)], [pt(50.0, 0.0), pt(50.0, 0.0)]]).is_none());
    }

    #[test]
    fn a_satin_breaks_into_its_columns_and_sews_as_it_did() {
        let mut d = Document::from_svg(H, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 1);
        let made = d.break_into_columns(&[0]).unwrap();
        assert!(made.len() >= 3, "{} objects", made.len());
        assert!(
            d.shapes.iter().all(|s| s.id != "H_satin"),
            "the shape it came from is gone"
        );
        let kinds: Vec<Option<Kind>> = d.shapes.iter().map(|s| s.params.kind).collect();
        assert!(kinds.iter().all(|k| *k == Some(Kind::Satin)), "{kinds:?}");
        assert!(
            d.shapes
                .iter()
                .filter(|s| s.params.kind == Some(Kind::Satin))
                .all(|s| s.params.rails == Some((1, 2))),
            "each piece of satin says which subpaths are its rails"
        );
        assert!(
            d.shapes.iter().all(|s| s.color == [0x12, 0x34, 0x56]),
            "in the shape's thread"
        );
        // The columns are sewn as the shape's were: the letter in one
        // piece of thread.
        let was = Document::from_svg(H, "t", None).unwrap().plan();
        let design = d.plan();
        assert_eq!(
            design.trim_count(),
            was.trim_count(),
            "cut between the columns"
        );
        assert_eq!(design.trim_count(), 0);
        // Saved and opened again, it's the same objects.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), d.shapes.len());
        assert_eq!(
            again
                .shapes
                .iter()
                .map(|s| (s.params.kind, s.params.rails))
                .collect::<Vec<_>>(),
            d.shapes
                .iter()
                .map(|s| (s.params.kind, s.params.rails))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_column_that_closes_on_its_own_side_sews_as_it_did() {
        // A 6, 28 mm tall, and the same turned over: where the bowl comes
        // back to the stem, the rungs written across it reach the column's
        // own beginning. (Read as going there, they filled in the bowl.)
        for turn in ["", " transform=\"rotate(180 22 18)\""] {
            let six = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
                  <path id="six_satin" fill="#123456" fill-rule="evenodd"{turn} d="M22 4 L25 7 C19 10 16 13 15 17 C17 15 19 14 22 14 C27 14 31 18 31 23 C31 28 27 32 22 32 C15 32 11 27 11 20 C11 13 15 7 22 4 Z M21.5 18 C18 18 15.5 20 15.5 23 C15.5 26 18 28 21.5 28 C25 28 27 26 27 23 C27 20 25 18 21.5 18 Z"/>
                </svg>"##
            );
            let mut d = Document::from_svg(&six, "t", None).unwrap();
            let before = d.plan().stitch_count() as f64;
            d.break_into_columns(&[0]).unwrap();
            let after = d.plan().stitch_count() as f64;
            assert!((after / before - 1.0).abs() < 0.05, "{before} stitches, then {after}");
        }
    }

    #[test]
    fn the_outline_left_keeps_its_edited_stitches() {
        for lock in [None, Some(true)] {
            let mut d = Document::from_svg(H, "t", None).unwrap();
            d.add_outline(&[0], Kind::Run, 0.4, Some([1, 2, 3])).unwrap();
            let mut runs = d.plan().shape_stitches(1);
            runs[0][2].x += 1.0;
            let origin = d.shapes[1].origin;
            d.set_stitches(1, crate::edited::Stitches::at_origin(&runs, origin));
            d.shapes[1].params.lock = lock;
            let before = d.clone();
            d.break_into_columns(&[0]).unwrap();
            assert!(d.drop_stale_stitches(&before).is_empty());
            for d in [&d, &Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap()] {
                let s = d.shapes.iter().find(|s| s.color == [1, 2, 3]).unwrap();
                assert_eq!(s.params.lock, lock);
                let now = s.stitches.as_ref().expect("still edited").placed(s.origin);
                assert_eq!(now[0].len(), runs[0].len());
                for (a, b) in now[0].iter().zip(&runs[0]) {
                    assert!(a.dist(*b) < 0.15, "{b:?} went to {a:?}");
                }
            }
        }
    }

    #[test]
    fn a_shape_with_an_outline_leaves_the_outline_and_nothing_else() {
        let svg = H.replace("</svg>", r##"<path id="bar" fill="#a23456" d="M40 10 H63 V30 H40 Z"/></svg>"##);
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        d.add_outline(&[0, 1], Kind::Run, 0.4, Some([1, 2, 3])).unwrap();
        // (A locked outline is only in the way of changes to itself.)
        d.shapes[1].params.lock = Some(true);
        let line = d.shapes[1].geometry.clone();
        let made = d.break_into_columns(&[0]).unwrap();
        assert_eq!(d.shapes.len(), made.len() + 3, "the columns, the outline, the bar and its outline");
        let outline = &d.shapes[made.len()];
        assert_eq!((outline.color, outline.params.kind), ([1, 2, 3], Some(Kind::Run)));
        assert_eq!(outline.params.lock, Some(true));
        let (Geometry::Stroke { lines: was, .. }, Geometry::Stroke { lines: is, .. }) = (&line, &outline.geometry) else {
            panic!("an outline is a line");
        };
        for (a, b) in was[0].0.iter().zip(&is[0].0) {
            assert!(a.dist(*b) < 0.1, "{a:?} {b:?}");
        }
        // (In the file it's over the columns, as it was over the shape, so
        // it needs no order written to be sewn after them.)
        let saved = d.to_svg().unwrap();
        assert!(!saved.contains("_o="), "{saved}");
        // Opened again it's the same objects, by the same names.
        let look = |d: &Document| -> Vec<(String, Option<Kind>)> {
            let names = crate::svg::display_names(&d.shapes);
            names.into_iter().zip(d.shapes.iter().map(|s| s.params.kind)).collect()
        };
        let again = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(look(&again), look(&d));
    }

    #[test]
    fn columns_are_sewn_where_their_shape_was_in_a_design_with_an_order_of_its_own() {
        let bar = |id: &str, x: usize| format!(r##"<path id="{id}" fill="#a23456" d="M{x} 40 h9 v9 h-9 Z"/>"##);
        let svg = H.replace("<path", &format!("{}<path", bar("a", 0)));
        let svg = svg.replace("</svg>", &format!("{}{}</svg>", bar("b", 20), bar("c", 40)));
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        // The last of them sewn first.
        let c = d.shapes.remove(3);
        d.shapes.insert(0, c);
        let made = d.break_into_columns(&[2]).unwrap();
        assert_eq!(made, (2..2 + made.len()).collect::<Vec<_>>());
        for d in [&d, &Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap()] {
            let names = crate::svg::display_names(&d.shapes);
            assert_eq!((names[0].as_str(), names[1].as_str()), ("c", "a"));
            assert_eq!(names.last().unwrap(), "b");
        }
    }

    #[test]
    fn overlapping_columns_break_out_and_sew_as_they_did() {
        let svg = H.replace("H_satin", "H_satin_overlap");
        let was = Document::from_svg(&svg, "t", None).unwrap();
        assert_eq!(was.shapes[0].params.overlap, Some(true));
        let before = was.plan();
        let mut d = was.clone();
        d.break_into_columns(&[0]).unwrap();
        assert!(
            d.shapes.iter().all(|s| s.params.overlap.is_none()),
            "a column has no letter to lay over"
        );
        let after = d.plan();
        assert_eq!(after.trim_count(), before.trim_count());
        let stitches = |x: &crate::design::Design| x.stitch_count() as f64;
        assert!(
            (stitches(&after) - stitches(&before)).abs() <= 0.1 * stitches(&before),
            "{} vs {}",
            stitches(&after),
            stitches(&before)
        );
    }

    #[test]
    fn broken_out_columns_are_sewn_in_the_order_theyre_in() {
        let mut d = Document::from_svg(H, "t", None).unwrap();
        d.break_into_columns(&[0]).unwrap();
        let n = d.shapes.len();
        let first_sewn = |d: &Document| {
            let design = d.plan();
            design.stitch_shapes[0][0][0].1
        };
        assert_eq!(first_sewn(&d), 0);
        // Moved to the front, the last column is sewn first; the thread
        // still travels on under the rest.
        let last = d.shapes.remove(n - 1);
        d.shapes.insert(0, last);
        assert_eq!(first_sewn(&d), 0);
        let design = d.plan();
        let order: Vec<usize> = design.stitch_shapes[0]
            .iter()
            .flatten()
            .map(|&(_, si)| si)
            .fold(Vec::new(), |mut v, si| {
                if v.last() != Some(&si) {
                    v.push(si);
                }
                v
            });
        assert_eq!(order, (0..n).collect::<Vec<_>>(), "in the order they're in");
    }

    #[test]
    fn a_shape_in_a_group_breaks_where_it_is_and_cuts_where_it_did() {
        // An H between two bars in a group that's moved and scaled, the H
        // to be cut after: its columns are sewn between the bars, where
        // the H was, at the size it was, and the cut is after the last.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <g id="set" transform="translate(5 5) scale(1.5)">
            <path id="before_fill" fill="#aa0000" d="M0 0 H6 V6 H0 Z"/>
            <path id="H_satin_trim_trimbefore=1" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/>
            <path id="after_fill" fill="#00aa00" d="M40 0 H46 V6 H40 Z"/>
          </g>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let was = crate::svg::shapes_bounds(&d.shapes[1..=1]);
        let cuts = d.plan().trim_count();
        let made = d.break_into_columns(&[1]).unwrap();
        let n = d.shapes.len();
        assert_eq!(made, (1..n - 1).collect::<Vec<_>>(), "between the bars");
        assert!(d.shapes[0].id.starts_with("before") && d.shapes[n - 1].id.starts_with("after"));
        // (Its rungs reach a little past its rails.)
        let now = crate::svg::shapes_bounds(&d.shapes[1..n - 1]);
        assert!(
            now.min.dist(was.min) < 8.0 && now.max.dist(was.max) < 8.0,
            "{was:?} {now:?}"
        );
        let trims: Vec<Option<bool>> = made.iter().map(|&i| d.shapes[i].params.trim).collect();
        assert_eq!(trims.last(), Some(&Some(true)), "{trims:?}");
        assert!(
            trims[..trims.len() - 1].iter().all(|t| t.is_none()),
            "{trims:?}"
        );
        assert_eq!(d.shapes[made[0]].params.trim_before, Some(true));
        assert!(
            made.iter()
                .skip(1)
                .all(|&i| d.shapes[i].params.trim_before.is_none())
        );
        // Still one satin up to the cut: as many cuts as before.
        assert_eq!(d.plan().trim_count(), cuts);
    }

    #[test]
    fn a_satin_of_two_threads_breaks_into_each_column_once() {
        let plain = Document::from_svg(H, "t", None)
            .unwrap()
            .clone()
            .break_into_columns(&[0])
            .unwrap()
            .len();
        let svg = H.replace("H_satin", "H_satin_colors=aa0000+0000aa");
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        assert!(d.shapes[0].params.colors.is_some());
        assert_eq!(d.break_into_columns(&[0]).unwrap().len(), plain);
    }

    #[test]
    fn a_shape_that_isnt_satin_is_left_alone() {
        let svg = H.replace("H_satin", "H_fill");
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        assert!(d.break_into_columns(&[0]).is_err());
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.shapes[0].id, "H_fill");
    }
}

#[cfg(test)]
mod corpus {
    use super::*;

    /// Every `.svg` in the folder `ZIGZAG_BREAK` names, its satin shapes
    /// broken into columns: the trims before and after, and the result
    /// written beside it as `<name>-columns.svg`.
    #[test]
    #[ignore]
    fn designs_broken_into_columns() {
        let Ok(dir) = std::env::var("ZIGZAG_BREAK") else {
            return;
        };
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "svg")
                    && !p.to_string_lossy().ends_with("-columns.svg")
            })
            .collect();
        paths.sort();
        let (mut before, mut after, mut whole) = (0, 0, 0);
        for p in paths {
            let svg = std::fs::read_to_string(&p).unwrap();
            let Ok(mut d) = Document::from_svg(&svg, "t", None) else {
                continue;
            };
            let was = d.plan().trim_count();
            let satins: Vec<usize> = (0..d.shapes.len())
                .filter(|&i| {
                    d.shapes[i].params.kind == Some(Kind::Satin)
                        && matches!(d.shapes[i].geometry, Geometry::Fill { .. })
                })
                .collect();
            if satins.is_empty() || d.break_into_columns(&satins).is_err() {
                println!("{}: not broken", p.display());
                continue;
            }
            let now = d.plan().trim_count();
            before += was;
            after += now;
            whole += 1;
            println!(
                "{}: trims {was} -> {now}",
                p.file_name().unwrap().to_string_lossy()
            );
            let out = p.with_file_name(format!(
                "{}-columns.svg",
                p.file_stem().unwrap().to_string_lossy()
            ));
            std::fs::write(out, d.to_svg().unwrap()).unwrap();
        }
        println!("{whole} designs: trims {before} -> {after}");
    }
}

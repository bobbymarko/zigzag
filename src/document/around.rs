//! Stitch › Appliqué › Add Appliqué Around: a piece of fabric under a
//! design, so far out from its edge all round (PE-Design's Applique
//! Wizard, output Add).
//!
//! The distance is kept live with the piece, as rounded corners are
//! (`paths.rs`) and Distort & Transform's effects (`effects.rs`): beside
//! its path data the element keeps the distance and the design's own
//! outline. For as long as the path data is still what those two draw, the
//! distance can be changed, out or in, and comes out as if it had been
//! that from the start; a piece edited any other way is simply the path it
//! now is.

use super::effects::{frame_scale, frame_text, nums, same_path};
use super::paths::RESULT_TOL;
use super::{Document, xml_escape};
use crate::bezier::{self, BezPath};
use crate::boolean;
use crate::geom::{Affine, FillRule, IDENTITY, Polyline, affine_inv, affine_mul};
use crate::params::{Kind, Params};
use crate::svg;
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};

/// Where a piece put around a design keeps its distance:
/// `distance;frame;outline`.
///
/// - The distance, in the frame's units.
/// - The frame, as an effect's (see `effects::EFFECT`): the matrix from
///   the element's coordinates to the design's as it was when the distance
///   was set, so that it's as far on every side, whatever transforms the
///   element is under.
/// - The outline: the design's, as path data in the element's own
///   coordinates.
pub(super) const AROUND: &str = "data-tl-around";

struct Kept {
    by: f64,
    frame: Affine,
    outline: String,
}

impl Kept {
    fn text(&self) -> String {
        format!("{};{};{}", self.by, frame_text(self.frame), self.outline)
    }

    fn read(text: &str) -> Option<Kept> {
        let mut parts = text.splitn(3, ';');
        let (by, frame, outline) = (parts.next()?, parts.next()?, parts.next()?);
        let by = by.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)?;
        let frame = match nums(frame)?[..] {
            [] => IDENTITY,
            [a, b, c, d] => [a, b, c, d, 0.0, 0.0],
            _ => return None,
        };
        affine_inv(frame)?;
        (!outline.trim().is_empty()).then(|| Kept { by, frame, outline: outline.to_string() })
    }

    /// The piece, in the element's coordinates.
    fn path(&self) -> Option<BezPath> {
        let back = affine_inv(self.frame)?;
        let framed = bezier::transform(&bezier::from_svg_d(&self.outline), self.frame);
        let path = bezier::transform(&grown(&framed, self.by), back);
        (!path.is_empty()).then_some(path)
    }
}

/// The distance kept with element `id`, if it has one that still draws its
/// path.
fn kept_in(by_id: &HashMap<&str, roxmltree::Node>, id: &str) -> Option<Kept> {
    let n = *by_id.get(id)?;
    if n.tag_name().name() != "path" {
        return None;
    }
    let kept = Kept::read(n.attribute(AROUND)?)?;
    same_path(n.attribute("d")?, &kept.path()?).then_some(kept)
}

/// Each of `rings` filled, in one: no holes in a piece of fabric.
fn solid(rings: Vec<Polyline>) -> Vec<Polyline> {
    let each: Vec<(Vec<Polyline>, FillRule)> = rings
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|r| (vec![r], FillRule::NonZero))
        .collect();
    boolean::union(&each)
}

/// The outline of a piece reaching `by` units past `outline` all round, its
/// corners rounded and its holes filled.
pub fn grown(outline: &BezPath, by: f64) -> BezPath {
    let rings: Vec<Polyline> = svg::flatten_bez(outline)
        .into_iter()
        .map(|(ring, _)| ring)
        .filter(|r| r.len() >= 3)
        .collect();
    bezier::from_rings(&solid(boolean::offset_round(&rings, FillRule::NonZero, by)), RESULT_TOL)
}

/// A piece put around a design, whose distance can be changed.
#[derive(Clone, Debug)]
pub struct Around {
    pub index: usize,
    /// How far past the design it reaches (design units).
    pub by: f64,
    /// The design's outline (design units), for [`grown`].
    pub outline: BezPath,
}

impl Document {
    /// Stitch › Appliqué › Add Appliqué Around: one appliqué piece under
    /// all of `indices`, reaching `d` units past them, sewn just before the
    /// first of them, whatever order they're sewn in, and in the group
    /// they're part of. The objects stay as they are. Returns the new
    /// appliqué's index.
    pub fn add_applique_around(&mut self, indices: &[usize], d: f64) -> Result<usize> {
        if d.is_nan() || d <= 0.0 {
            bail!("the distance must be more than 0");
        }
        // (And their own outlines, which reach past them, where they're sewn.)
        let sewn = |s: &svg::Shape| s.params.kind != Some(Kind::Skip) && !s.params.hidden();
        let uids: HashSet<usize> = self
            .with_outlines(indices)
            .into_iter()
            .filter_map(|i| self.shapes.get(i).filter(|&s| indices.contains(&i) || sewn(s)))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let idx: Vec<usize> =
            (0..self.shapes.len()).filter(|&i| uids.contains(&self.shapes[i].uid)).collect();
        let Some(&first) = idx.first() else {
            bail!("select the design to put an appliqué around");
        };
        let parts: Vec<(Vec<Polyline>, FillRule)> = idx.iter().map(|&i| self.area(i)).collect();
        let outline = bezier::from_rings(&solid(boolean::union(&parts)), RESULT_TOL);
        // (Its element is drawn in millimetres: see `insert_shape_in`.)
        let mm = [0.1, 0.0, 0.0, 0.1, 0.0, 0.0];
        let kept = Kept {
            by: d,
            frame: [10.0, 0.0, 0.0, 10.0, 0.0, 0.0],
            outline: bezier::to_svg_d(&bezier::transform(&outline, mm)),
        };
        // (From the outline as it's kept, to its last decimal.)
        let path = kept.path().ok_or_else(|| anyhow!("nothing to put an appliqué around"))?;
        let path = bezier::transform(&path, [10.0, 0.0, 0.0, 10.0, 0.0, 0.0]);
        let color = self.shapes[first].color;
        let name = format!("{}_patch", self.name_of(first));
        let before = self.shapes[first].uid;
        let within = self.group_around(&idx)?;
        let paint = format!(
            "fill=\"#000\" fill-rule=\"evenodd\" stroke=\"none\" {AROUND}=\"{}\"",
            xml_escape(&kept.text())
        );
        let id = self.insert_shape_in(&path, Some(first), within.as_deref(), &name, &paint, 3)?;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        let at = self.sew_before(&id, before)?;
        let params = Params { kind: Some(Kind::Applique), ..Default::default() };
        Self::give_look(&mut self.shapes[at], color, params);
        let uid = self.shapes[at].uid;
        self.sync()?;
        self.shapes
            .iter()
            .position(|s| s.uid == uid)
            .ok_or_else(|| anyhow!("the result has no area"))
    }

    /// The innermost group with all of `idx` in it and something else
    /// besides: where what goes with them belongs, among the others there.
    /// None: the top of the file. (Not a live trace nor the letters of a
    /// text, whose objects are their own.)
    pub(super) fn group_around(&self, idx: &[usize]) -> Result<Option<String>> {
        let doc = svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let node = |i: &usize| by_id.get(self.shapes[*i].id.as_str()).copied();
        let picked: HashSet<_> = idx.iter().filter_map(node).collect();
        let Some(first) = idx.first().and_then(node) else {
            return Ok(None);
        };
        let up: Vec<roxmltree::Node> = first
            .ancestors()
            .skip(1)
            .take_while(|a| a.is_element() && *a != doc.root_element())
            .collect();
        // (In a <symbol>, say: not a place to draw in.)
        if up.iter().any(|a| a.tag_name().name() != "g") {
            return Ok(None);
        }
        let inside = |a: roxmltree::Node, g: roxmltree::Node| {
            a.range().start >= g.range().start && a.range().end <= g.range().end
        };
        let others: Vec<roxmltree::Node> = (0..self.shapes.len())
            .filter_map(|i| node(&i))
            .filter(|n| !picked.contains(n))
            .collect();
        let traced = |g: &roxmltree::Node| {
            g.ancestors().any(|a| a.attribute("id").is_some_and(|id| self.traces.contains(id)))
        };
        Ok(up
            .into_iter()
            .find(|g| {
                picked.iter().all(|n| inside(*n, *g))
                    && others.iter().any(|n| inside(*n, *g))
                    && !traced(g)
                    && g.attribute("id").is_some_and(|id| !super::lettering::has_type_tokens(id))
            })
            .and_then(|g| g.attribute("id"))
            .map(str::to_string))
    }

    /// The pieces among `indices` that still know the design they were put
    /// around, one for each element.
    pub fn arounds(&self, indices: &[usize]) -> Vec<Around> {
        // (Most documents have none: no need to read the XML to find out.)
        if indices.is_empty() || !self.xml.contains(AROUND) {
            return Vec::new();
        }
        let (Ok(tree), Ok(doc)) = (self.parsed(), svg::parse_xml(&self.xml)) else {
            return Vec::new();
        };
        let by_id = super::elements_by_id(&doc);
        let mut seen = HashSet::new();
        indices
            .iter()
            .filter_map(|&index| {
                let id = self.shapes.get(index)?.id.as_str();
                let kept = seen.insert(id).then(|| kept_in(&by_id, id)).flatten()?;
                let (_, m) = self.usvg_path(&tree, index).ok()?;
                Some(Around {
                    index,
                    by: kept.by * frame_scale(kept.frame, m),
                    outline: bezier::transform(&bezier::from_svg_d(&kept.outline), m),
                })
            })
            .collect()
    }

    /// Have the pieces among `indices` that were put around a design reach
    /// `d` units past it. Returns how many there were.
    pub fn set_around(&mut self, indices: &[usize], d: f64) -> Result<usize> {
        if d.is_nan() || d <= 0.0 {
            bail!("the distance must be more than 0");
        }
        let uids: Vec<usize> =
            indices.iter().filter_map(|&i| self.shapes.get(i)).map(|s| s.uid).collect();
        self.sync()?;
        let mut writes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut done = HashSet::new();
        {
            let tree = self.parsed()?;
            let doc = svg::parse_xml(&self.xml).context("parsing document")?;
            let by_id = super::elements_by_id(&doc);
            for i in self.uid_indices(&uids) {
                let id = self.shapes[i].id.as_str();
                if done.contains(id) {
                    continue;
                }
                let Some(kept) = kept_in(&by_id, id) else {
                    continue;
                };
                let (_, m) = self.usvg_path(&tree, i)?;
                affine_inv(m).ok_or_else(|| anyhow!("the object is squashed flat"))?;
                let now = Kept { by: d, frame: [m[0], m[1], m[2], m[3], 0.0, 0.0], ..kept };
                let path = now.path().ok_or_else(|| anyhow!("nothing left of {id}"))?;
                for (name, value) in [("d", bezier::to_svg_d(&path)), (AROUND, now.text())] {
                    if let Some(a) = by_id[id].attributes().find(|a| a.name() == name) {
                        writes.push((a.range_value(), xml_escape(&value)));
                    }
                }
                done.insert(id.to_string());
            }
        }
        if writes.is_empty() {
            return Ok(0);
        }
        let map = self.uid_map(&HashMap::new());
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&map)?;
        Ok(done.len())
    }

    /// The matrix from `group`'s children's coordinates to the root
    /// element's (an identity, for the root's own).
    pub(super) fn within_transform(group: roxmltree::Node) -> Affine {
        let root = group.document().root_element();
        group
            .ancestors()
            .take_while(|a| a.is_element() && *a != root)
            .filter_map(|a| a.attribute("transform").map(super::edit::parse_transform))
            .fold(IDENTITY, |m, t| affine_mul(t, m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Bounds;
    use crate::svg::Geometry;

    const ART: &str = r##"<rect id="leaf_fill" x="22" y="22" width="20" height="16" fill="#336699"/>
      <rect id="dot_fill" x="30" y="25" width="5" height="5" fill="#aa0000"/>"##;

    fn doc(body: &str) -> Document {
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"80mm\" height=\"80mm\" viewBox=\"0 0 80 80\">{body}</svg>"
        );
        Document::from_svg(&svg, "t", None).unwrap()
    }

    fn named(d: &Document, name: &str) -> usize {
        (0..d.shapes.len()).find(|&i| d.name_of(i) == name).unwrap_or_else(|| {
            panic!("no {name} among {:?}", names(d))
        })
    }

    /// In the order they're sewn.
    fn names(d: &Document) -> Vec<String> {
        (0..d.shapes.len()).map(|i| d.name_of(i)).collect()
    }

    fn rings(d: &Document, name: &str) -> Vec<Polyline> {
        match &d.shapes[named(d, name)].geometry {
            Geometry::Fill { rings, .. } => rings.clone(),
            _ => panic!("{name} is a filled shape"),
        }
    }

    fn bounds(d: &Document, name: &str) -> Bounds {
        let mut b = Bounds::empty();
        rings(d, name).iter().flatten().for_each(|&p| b.add(p));
        b
    }

    /// How far `piece` reaches past `name` on each side, mm.
    fn past(d: &Document, piece: &str, name: &str) -> [f64; 4] {
        let (p, n) = (bounds(d, piece), bounds(d, name));
        [n.min.x - p.min.x, n.min.y - p.min.y, p.max.x - n.max.x, p.max.y - n.max.y].map(|v| v / 10.0)
    }

    fn all_near(v: [f64; 4], mm: f64) -> bool {
        v.iter().all(|x| (x - mm).abs() < 0.08)
    }

    fn path_data(d: &Document, name: &str) -> String {
        let id = d.shapes[named(d, name)].id.clone();
        let doc = svg::parse_xml(&d.xml).unwrap();
        let n = doc.descendants().find(|n| n.attribute("id") == Some(id.as_str())).unwrap();
        n.attribute("d").unwrap().to_string()
    }

    fn distance(d: &Document, name: &str) -> Option<f64> {
        d.arounds(&[named(d, name)]).first().map(|a| a.by / 10.0)
    }

    #[test]
    fn an_applique_added_around_a_design_is_one_solid_piece_sewn_before_it() {
        let mut d = doc(ART);
        let leaf = named(&d, "leaf");
        let was = d.shapes[leaf].params.clone();
        let made = d.add_applique_around(&[leaf], 30.0).unwrap();
        assert_eq!(names(&d), ["leaf_patch", "leaf", "dot"]);
        assert_eq!(d.shapes[named(&d, "leaf")].params, was, "the design stays as it was");
        let s = &d.shapes[made];
        assert_eq!((s.params.kind, s.params.step), (Some(Kind::Applique), None));
        assert_eq!(rings(&d, "leaf_patch").len(), 1, "one outline, no holes");
        assert!(all_near(past(&d, "leaf_patch", "leaf"), 3.0), "{:?}", past(&d, "leaf_patch", "leaf"));
        assert!(!d.xml.contains(" o="), "already in the file's order: nothing said of it");
        let plan = d.plan();
        assert!(plan.per_shape[made] > 0);
        let at = |name: &str| plan.sew_order.iter().position(|&k| k == named(&d, name)).unwrap();
        assert!(at("leaf_patch") < at("leaf"));
        // Nothing selected, or no distance: nothing made.
        assert!(d.add_applique_around(&[], 30.0).is_err());
        assert!(d.add_applique_around(&[1], 0.0).is_err());
        assert!(d.add_applique_around(&[1], f64::NAN).is_err());
        assert_eq!(d.shapes.len(), 3);
    }

    #[test]
    fn its_distance_goes_out_and_in_and_comes_back_as_it_was() {
        let mut d = doc(ART);
        d.add_applique_around(&[0, 1], 30.0).unwrap();
        let three = path_data(&d, "leaf_patch");
        assert_eq!(distance(&d, "leaf_patch"), Some(3.0));
        for mm in [12.0, 0.5, 7.3, 3.0] {
            let i = named(&d, "leaf_patch");
            assert_eq!(d.set_around(&[i, i + 1], mm * 10.0).unwrap(), 1, "the piece alone");
            assert_eq!(distance(&d, "leaf_patch"), Some(mm));
            assert!(all_near(past(&d, "leaf_patch", "leaf"), mm), "{mm}: {:?}", past(&d, "leaf_patch", "leaf"));
        }
        assert_eq!(path_data(&d, "leaf_patch"), three, "as if it had been 3 mm all along");
        // Through a save.
        let mut d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), Some(3.0));
        assert_eq!(distance(&d, "leaf"), None);
        let i = named(&d, "leaf_patch");
        d.set_around(&[i], 50.0).unwrap();
        assert!(all_near(past(&d, "leaf_patch", "leaf"), 5.0));
    }

    /// The distance is from the edge of all of the design: every side of a
    /// shape whose corners turn evenly, and the outline it has of its own.
    #[test]
    fn its_as_far_from_even_corners_and_from_the_designs_own_outline() {
        for n in 5..=12 {
            let points: String = (0..n)
                .map(|k| std::f64::consts::TAU * k as f64 / n as f64)
                .map(|a| format!("{:.3},{:.3} ", 25.0 + 12.0 * a.cos(), 25.0 + 12.0 * a.sin()))
                .collect();
            let mut d = doc(&format!(r##"<polygon id="many_fill" points="{points}" fill="#c00"/>"##));
            d.add_applique_around(&[0], 30.0).unwrap();
            assert!(all_near(past(&d, "many_patch", "many"), 3.0), "{n}: {:?}", past(&d, "many_patch", "many"));
        }
        // An outline 4 mm wide, half of it past the shape.
        let art = |more: &str| format!(r##"<rect id="tile_fill" x="15" y="15" width="20" height="20" fill="#c00" stroke="#00c" stroke-width="4" {more}/>"##);
        for (more, reach) in [("", 5.0), (r#"display="inline""#, 5.0)] {
            let mut d = doc(&art(more));
            assert_eq!(d.shapes.len(), 2);
            d.add_applique_around(&[0], 30.0).unwrap();
            assert!(all_near(past(&d, "tile_patch", "tile"), reach), "{:?}", past(&d, "tile_patch", "tile"));
            assert_eq!(names(&d)[0], "tile_patch", "under both");
        }
        // One that isn't sewn doesn't count.
        let mut d = doc(&art(""));
        d.shapes[1].params.kind = Some(Kind::Skip);
        d.add_applique_around(&[0], 30.0).unwrap();
        assert!(all_near(past(&d, "tile_patch", "tile"), 3.0), "{:?}", past(&d, "tile_patch", "tile"));
    }

    /// A hole the design leaves is filled at any distance.
    #[test]
    fn a_ring_and_two_apart_are_solid_pieces_at_any_distance() {
        let mut d = doc(
            r##"<path id="ring_fill" d="M10 10H40V40H10ZM20 20V30H30V20Z" fill-rule="evenodd" fill="#c00"/>
            <rect id="far_fill" x="50" y="10" width="10" height="10" fill="#06c"/>"##,
        );
        d.add_applique_around(&[0, 1], 10.0).unwrap();
        for (mm, pieces) in [(1.0, 2), (4.0, 2), (6.0, 1), (2.0, 2)] {
            d.set_around(&[named(&d, "ring_patch")], mm * 10.0).unwrap();
            assert_eq!(rings(&d, "ring_patch").len(), pieces, "{mm} mm");
        }
    }

    #[test]
    fn moved_turned_and_sized_it_keeps_its_distance() {
        let mut d = doc(ART);
        d.add_applique_around(&[0], 30.0).unwrap();
        let both = [named(&d, "leaf_patch"), named(&d, "leaf")];
        d.transform(&both, [1.0, 0.0, 0.0, 1.0, 55.0, -20.0]).unwrap();
        d.transform(&both, [0.0, 1.0, -1.0, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), Some(3.0));
        // Twice the size is twice as far, and 3 mm is 3 mm again.
        d.transform(&both, [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]).unwrap();
        assert!((distance(&d, "leaf_patch").unwrap() - 6.0).abs() < 1e-3);
        d.set_around(&both, 30.0).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), Some(3.0));
        assert!(all_near(past(&d, "leaf_patch", "leaf"), 3.0), "{:?}", past(&d, "leaf_patch", "leaf"));
        // Pulled wide, it's as far on every side once it's set.
        d.transform(&both, [1.5, 0.0, 0.0, 1.0, 0.0, 0.0]).unwrap();
        d.set_around(&both, 40.0).unwrap();
        assert!(all_near(past(&d, "leaf_patch", "leaf"), 4.0), "{:?}", past(&d, "leaf_patch", "leaf"));
    }

    #[test]
    fn a_piece_shaped_by_hand_is_the_path_it_is() {
        let mut d = doc(ART);
        let i = d.add_applique_around(&[0], 30.0).unwrap();
        // An effect on it: no distance while it has one.
        let e = crate::distort::Kind::Roughen.default_effect();
        d.set_effect(&[i], &e, crate::document::Across::Each).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), None);
        assert_eq!(d.set_around(&[i], 50.0).unwrap(), 0);
        d.remove_effect(&[i]).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), Some(3.0), "its own outline again");
        // A point moved: it's not the design's any more.
        let mut path = d.edit_path(i).unwrap();
        path[0].anchors[0].p.x += 20.0;
        d.set_path(i, &path).unwrap();
        assert_eq!(distance(&d, "leaf_patch"), None);
        assert!(!d.xml.contains(AROUND));
        assert_eq!(d.set_around(&[i], 50.0).unwrap(), 0);
    }

    /// Put in another order than its file's, a design has its piece just
    /// before it all the same, not last, over it.
    #[test]
    fn in_a_design_put_in_order_by_hand_the_piece_goes_under_it() {
        let mut d = doc(&format!("{ART}<rect id=\"back_fill\" x=\"5\" y=\"5\" width=\"70\" height=\"70\" fill=\"#eee\"/>"));
        let last = d.shapes.pop().unwrap();
        d.shapes.insert(0, last);
        d.sync().unwrap();
        assert_eq!(names(&d), ["back", "leaf", "dot"]);
        d.add_applique_around(&[1, 2], 30.0).unwrap();
        let order = ["back", "leaf_patch", "leaf", "dot"];
        assert_eq!(names(&d), order);
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(names(&again), order);
        let plan = again.plan();
        let at = |i: usize| plan.sew_order.iter().position(|&k| k == i).unwrap();
        assert!(at(0) < at(1) && at(1) < at(2) && at(1) < at(3), "{:?}", plan.sew_order);
    }

    /// A design in one layer with its background: the piece goes between
    /// them, not under both.
    #[test]
    fn in_a_layer_the_piece_goes_between_its_background_and_the_design() {
        let art = r##"<g id="layer1" transform="translate(5 3) rotate(90 20 20) scale(0.5)" stroke="none">
            <rect id="back_fill" x="0" y="0" width="60" height="60" fill="#eee"/>
            <g id="flower"><rect id="leaf_fill" x="20" y="20" width="20" height="16" fill="#336699"/>
              <rect id="dot_fill" x="26" y="25" width="5" height="5" fill="#aa0000"/></g></g>"##;
        let mut d = doc(art);
        let groups = |d: &Document, name: &str| d.shapes[named(d, name)].groups.clone();
        // (The element it's in, layers too: those aren't an object's groups.)
        let parent = |d: &Document, name: &str| {
            let doc = svg::parse_xml(&d.xml).unwrap();
            let id = d.shapes[named(d, name)].id.as_str();
            let n = doc.descendants().find(|n| n.attribute("id") == Some(id)).unwrap();
            let up = n.ancestors().skip(1).filter_map(|a| a.attribute("id"));
            up.map(str::to_string).find(|g| !g.starts_with("tl-drawing"))
        };
        // The whole flower: beside its group. Part of it: in it.
        for (picked, within, beside) in [(vec![1, 2], "layer1", "back"), (vec![1], "flower", "leaf")] {
            let mut d2 = d.clone();
            d2.add_applique_around(&picked, 30.0).unwrap();
            let want = ["back", "leaf_patch", "leaf", "dot"];
            assert_eq!(names(&d2), want);
            assert_eq!(parent(&d2, "leaf_patch").as_deref(), Some(within));
            assert_eq!(groups(&d2, "leaf_patch"), groups(&d2, beside));
            assert!(all_near(past(&d2, "leaf_patch", "leaf"), 3.0), "{:?}", past(&d2, "leaf_patch", "leaf"));
            assert_eq!(distance(&d2, "leaf_patch"), Some(3.0));
            let again = Document::from_svg(&d2.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(names(&again), want, "in the file's own order too");
        }
        // Everything there is: outside the layer.
        d.add_applique_around(&[0, 1, 2], 30.0).unwrap();
        assert_eq!(names(&d), ["back_patch", "back", "leaf", "dot"]);
        assert_eq!(parent(&d, "back_patch"), None);
    }
}

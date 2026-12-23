//! Stitch › Appliqué › Break Apart Appliqué: an appliqué's three steps (placement
//! line, tack-down, satin cover) made three objects of their own, each
//! with its own thread, settings and place in the sewing order, the
//! machine stopping after the first two as before. As Hatch's Break Apart
//! does for an appliqué.
//!
//! Stitch › Appliqué › Sew Appliqué Steps Together goes on from there for several
//! appliqués at once, as Wilcom's Combine Appliqué Components does: every
//! placement line, one stop, every tack-down, one stop, every cover. The
//! hoop comes off twice, not twice for each piece. Or, with the fabric
//! placed one piece at a time ([`Sewn::EachPiece`]), a stop after each
//! tack-down instead, so each piece is laid down and tacked before the
//! next (pieces that would shift, or overlap the next one's line).
//!
//! Each step is the appliqué it came from, copied, sewing that step alone
//! (`step=` in its id: see [`AppliqueStep`]), so what's sewn is what was
//! sewn before, stitch for stitch.
//!
//! Lettering becomes outlines as it's broken apart (three texts would be
//! three to edit): the whole text to break it apart, a shape for each
//! letter to sew steps together, a letter being a piece of fabric like
//! any other. What it said is recorded with the steps, and Type › Convert
//! to Text makes them one text again, a whole appliqué.

use super::Document;
use crate::params::{AppliqueStep, Kind};
use crate::svg::{Geometry, Part};
use anyhow::{Result, bail};
use std::collections::HashMap;

/// How [`Document::break_apart_applique`] sews the steps it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sewn {
    /// Each appliqué's steps where it was, a stop after its placement line
    /// and its tack-down (Stitch › Appliqué › Break Apart Appliqué).
    Apart,
    /// Every placement line, a stop, every tack-down, a stop, every cover:
    /// all the fabric laid down at once (Stitch › Appliqué › Sew Appliqué Steps
    /// Together › All Fabric at Once).
    Together,
    /// Every placement line, a stop, then each tack-down followed by a
    /// stop, every cover: the fabric laid down a piece at a time (Stitch › Appliqué ›
    /// Sew Appliqué Steps Together › One Piece at a Time). A piece with no
    /// tack-down is held down by its cover, so the stop is after that, for
    /// the next such piece.
    EachPiece,
}

impl Document {
    /// Break each appliqué of `indices` into its three steps (see the
    /// module and [`Sewn`]). Together, like steps of all of them (steps
    /// broken apart before included) are sewn one after another, so sewing
    /// them together again changes only where the machine stops. Returns
    /// the steps' indices, in sewing order.
    pub fn break_apart_applique(&mut self, indices: &[usize], sewn: Sewn) -> Result<Vec<usize>> {
        // All or nothing: a refusal part-way leaves the document as it was.
        let mut next = self.clone();
        let made = next.applique_steps(indices, sewn)?;
        *self = next;
        Ok(made)
    }

    fn applique_steps(&mut self, indices: &[usize], sewn: Sewn) -> Result<Vec<usize>> {
        let together = sewn != Sewn::Apart;
        let mut uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        // (In the order they're sewn.)
        uids.sort_by_key(|u| self.index_of_uid(*u));
        uids.dedup();
        let uids = self.outline_applique_text(uids, sewn)?;
        let mut why = "select an appliqué";
        // Whole appliqués to break, and steps broken apart before.
        let mut whole: Vec<usize> = Vec::new();
        let mut steps: Vec<(usize, AppliqueStep)> = Vec::new();
        for &uid in &uids {
            let Some(i) = self.index_of_uid(uid) else { continue };
            let s = &self.shapes[i];
            if s.params.kind != Some(Kind::Applique) || s.part != Part::Fill || !matches!(s.geometry, Geometry::Fill { .. })
            {
                continue;
            }
            if s.stitches.is_some() {
                why = "its stitches were edited by hand: discard the edits first (Stitch › Discard Stitch Edits)";
                continue;
            }
            match s.params.step {
                None => whole.push(uid),
                Some(st) => steps.push((uid, st)),
            }
        }
        if whole.is_empty() && !(together && steps.len() > 1) {
            if !steps.is_empty() {
                why = "that appliqué is broken apart already";
            }
            bail!("{why}");
        }
        // Each whole one: itself its first step (the placement line), and
        // a copy of it for each step after (the tack-down, if one is sewn,
        // and the cover), just after it in the sewing order.
        let mut broken: Vec<Vec<usize>> = Vec::new();
        for uid in whole {
            let Some(i) = self.index_of_uid(uid) else { continue };
            let name = self.name_of(i);
            let wanted = self.shapes[i].params.applique_steps();
            let mut copies = Vec::new();
            for _ in 1..wanted.len() {
                let i = self.index_of_uid(uid).expect("still there");
                let made = self.copy_beside(i)?;
                // (An outline the element has stays with the original only.)
                let strokes: Vec<usize> =
                    made.iter().copied().filter(|&k| self.shapes[k].part == Part::Stroke).collect();
                let fill = made
                    .iter()
                    .copied()
                    .find(|&k| self.shapes[k].part == Part::Fill)
                    .map(|k| self.shapes[k].uid);
                if !strokes.is_empty() {
                    self.delete_many(&strokes)?;
                }
                copies.push(fill.ok_or_else(|| anyhow::anyhow!("couldn't copy {name}"))?);
            }
            let i = self.index_of_uid(uid).expect("still there");
            // What's said of the appliqué as a whole goes with its last step.
            let (trim, stop, join) = {
                let p = &self.shapes[i].params;
                (p.trim, p.stop, p.join)
            };
            let made: Vec<(usize, AppliqueStep)> = std::iter::once(uid)
                .chain(copies.iter().copied())
                .zip(wanted.iter().copied())
                .collect();
            let last = made.len() - 1;
            for (n, &(u, st)) in made.iter().enumerate() {
                let k = self.index_of_uid(u).expect("made");
                let p = &mut self.shapes[k].params;
                p.step = Some(st);
                if n == last {
                    (p.trim, p.stop, p.join) = (trim, stop, join);
                } else {
                    (p.trim, p.stop, p.join) = (None, Some(true), None);
                }
                // (How the thread comes to the appliqué is its first step's.)
                if n > 0 {
                    p.trim_before = None;
                    p.via = None;
                }
            }
            self.move_after(&copies, uid);
            // Filter out words that `Document::rename` refuses (e.g. `tl-*` or
            // stitch-setting tokens inside an imported SVG id).
            let safe_words: Vec<&str> = name
                .split(|c: char| c.is_whitespace() || matches!(c, '_' | ',' | ';' | '=' | '#' | '"'))
                .filter(|w| !w.is_empty() && Document::name_words_typed(w).is_ok())
                .collect();
            let safe_name = if safe_words.is_empty() {
                "shape".to_string()
            } else {
                safe_words.join(" ")
            };
            for &(u, st) in &made {
                let k = self.index_of_uid(u).expect("made");
                self.rename(k, &format!("{safe_name} {}", st.word()))?;
            }
            broken.push(made.iter().map(|&(u, _)| u).collect());
            steps.extend(made);
        }
        if !together {
            for b in &broken {
                let idx: Vec<usize> = b.iter().filter_map(|&u| self.index_of_uid(u)).collect();
                let name = self.name_of(idx[0]);
                let first = self.shapes[idx[0]]
                    .params
                    .step
                    .map_or("placement", |st| st.word());
                let name = name
                    .strip_suffix(&format!("_{first}"))
                    .unwrap_or(&name)
                    .to_string();
                let g = self.group_in_place(&idx)?;
                self.rename_group(&g, &format!("{name} appliqué"))?;
            }
            self.sync()?;
            return Ok(broken.iter().flatten().filter_map(|&u| self.index_of_uid(u)).collect());
        }
        // Together: every placement line, then every tack-down, then every
        // cover, where the first of them was sewn; a stop after the last
        // placement line, and after the last tack-down or each of them.
        // Each is kept where it's put (the planner's shorter ways round
        // would mix them up again).
        let mut of: HashMap<AppliqueStep, Vec<usize>> = HashMap::new();
        let mut in_order: Vec<(usize, AppliqueStep)> = steps;
        in_order.sort_by_key(|(u, _)| self.index_of_uid(*u));
        for (u, st) in &in_order {
            of.entry(*st).or_default().push(*u);
        }
        let order: Vec<usize> = AppliqueStep::ALL
            .iter()
            .flat_map(|st| of.get(st).cloned().unwrap_or_default())
            .collect();
        // Sewn together before: only the stops change, and any cut or join
        // given to a step since stays. Put in a new order, a step has
        // another after it: a join that a stop had kept from showing would
        // be sewn from one piece to the next.
        let reordered = !in_order.iter().map(|(u, _)| u).eq(&order);
        for st in AppliqueStep::ALL
            .into_iter()
            .filter(|&st| st != AppliqueStep::Cover)
        {
            let list = of.get(&st).cloned().unwrap_or_default();
            for (n, u) in list.iter().enumerate() {
                let k = self.index_of_uid(*u).expect("there");
                let p = &mut self.shapes[k].params;
                // (Each piece's outline on its own fabric, cut out before
                // the next is sewn: pieces of other fabrics, or that
                // overlap, can't share one.)
                let each = st == AppliqueStep::Material
                    || (sewn == Sewn::EachPiece && st == AppliqueStep::TackDown);
                p.stop = (each || n + 1 == list.len()).then_some(true);
                if reordered {
                    (p.trim, p.join) = (None, None);
                }
            }
        }
        // Pieces with no tack-down are laid down for their covers: a stop
        // after each but the last, a piece at a time. (Any the last has is
        // its own. All at once again, the stops put there go.)
        let held_by_cover: Vec<usize> = of
            .get(&AppliqueStep::Cover)
            .into_iter()
            .flatten()
            .filter_map(|&u| self.index_of_uid(u))
            .filter(|&k| self.shapes[k].params.applique_tack().is_none())
            .collect();
        if let Some((_, before)) = held_by_cover.split_last() {
            for &k in before {
                let p = &mut self.shapes[k].params;
                if sewn == Sewn::EachPiece {
                    p.stop = Some(true);
                } else if !reordered {
                    p.stop = None;
                }
            }
        }
        for u in &order {
            let k = self.index_of_uid(*u).expect("there");
            self.shapes[k].params.keep = Some(true);
        }
        // (Not moved into one group: moving an object between groups
        // works its place out again, which can move it by a rounding error
        // and change a stitch count. Each is sewn where the first of them
        // originally sat.)
        self.move_to(&order, in_order[0].0);
        self.sync()?;
        Ok(order.iter().filter_map(|&u| self.index_of_uid(u)).collect())
    }

    /// `uids` with the appliqué texts among them made outlines: each whole
    /// where its steps stay where it was, else a shape for each letter, in
    /// its place.
    fn outline_applique_text(&mut self, uids: Vec<usize>, sewn: Sewn) -> Result<Vec<usize>> {
        let mut out = Vec::with_capacity(uids.len());
        for uid in uids {
            let Some(i) = self.index_of_uid(uid) else { continue };
            let s = &self.shapes[i];
            if !self.is_lettering(i)
                || s.params.kind != Some(Kind::Applique)
                || s.params.step.is_some()
                || s.stitches.is_some()
                || !matches!(s.geometry, Geometry::Fill { .. })
            {
                out.push(uid);
                continue;
            }
            if sewn == Sewn::Apart {
                let k = self.expand_lettering(i)?;
                out.push(self.shapes[k].uid);
                continue;
            }
            let Some(spec) = self.lettering(i) else {
                out.push(uid);
                continue;
            };
            let (letters, groups) = self.expand_by_letter(i)?;
            let made: Vec<usize> = letters.iter().map(|&k| self.shapes[k].uid).collect();
            // What's said of the text as a whole is said of its first
            // letter or its last, not of each.
            for (n, &k) in letters.iter().enumerate() {
                let p = &mut self.shapes[k].params;
                p.letters = None;
                if n > 0 {
                    (p.trim_before, p.via, p.start) = (None, None, None);
                }
                if n + 1 < letters.len() {
                    (p.trim, p.stop, p.join, p.end) = (None, None, None, None);
                }
            }
            if let Some(g) = groups.first() {
                self.record_text(g, &spec)?;
            }
            out.extend(made);
        }
        Ok(out)
    }

    /// A copy of object `i`'s element just after it, in the same group,
    /// exactly where it is (not through the clipboard's coordinates, which
    /// could move it by a rounding error and change a stitch count).
    /// Returns the copy's objects' indices.
    fn copy_beside(&mut self, i: usize) -> Result<Vec<usize>> {
        self.sync()?;
        let id = self.shapes[i].id.clone();
        let (range, id_range) = {
            let doc = crate::svg::parse_xml(&self.xml)?;
            let by_id = super::elements_by_id(&doc);
            let Some(n) = by_id.get(id.as_str()) else { bail!("there's no element {id}") };
            let a = n.attributes().find(|a| a.name() == "id").expect("has id").range_value();
            (n.range(), a)
        };
        let mut used: std::collections::HashSet<String> = {
            let doc = crate::svg::parse_xml(&self.xml)?;
            doc.descendants().filter_map(|n| n.attribute("id").map(str::to_string)).collect()
        };
        let base = id.rsplit_once("_#").map_or(id.as_str(), |(b, _)| b).to_string();
        let mut k = 2;
        let mut new_id = format!("{base}_#{k}");
        while used.contains(&new_id) {
            k += 1;
            new_id = format!("{base}_#{k}");
        }
        used.insert(new_id.clone());
        let mut copy = self.xml[range.clone()].to_string();
        copy.replace_range(id_range.start - range.start..id_range.end - range.start, &super::xml_escape(&new_id));
        self.xml.insert_str(range.end, &format!("\n{copy}"));
        let before: std::collections::HashSet<(String, Part)> =
            self.shapes.iter().map(|s| (s.id.clone(), s.part)).collect();
        let (xml, _) = super::prepare_ids(&self.xml, &mut self.next_group)?;
        self.xml = xml;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        Ok((0..self.shapes.len())
            .filter(|&k| !before.contains(&(self.shapes[k].id.clone(), self.shapes[k].part)))
            .collect())
    }

    /// A group round the objects at `indices`, whose elements are next to
    /// each other in one group: made where they are, so none of them moves
    /// (as `group` would move them, working out where each is again).
    /// Returns its id.
    fn group_in_place(&mut self, indices: &[usize]) -> Result<String> {
        self.sync()?;
        let ids: std::collections::HashSet<String> = indices.iter().map(|&i| self.shapes[i].id.clone()).collect();
        let (start, end) = {
            let doc = crate::svg::parse_xml(&self.xml)?;
            let by_id = super::elements_by_id(&doc);
            let nodes: Vec<roxmltree::Node> = ids.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect();
            if nodes.len() != ids.len() {
                bail!("couldn't find the steps to group");
            }
            let parent = nodes[0].parent();
            if nodes.iter().any(|n| n.parent() != parent) {
                bail!("the steps aren't in one group");
            }
            let start = nodes.iter().map(|n| n.range().start).min().expect("some");
            let end = nodes.iter().map(|n| n.range().end).max().expect("some");
            // (Nothing else between them.)
            let between = parent
                .into_iter()
                .flat_map(|p| p.children())
                .filter(|c| c.is_element() && c.range().start >= start && c.range().end <= end)
                .count();
            if between != nodes.len() {
                bail!("the steps aren't next to each other");
            }
            (start, end)
        };
        let id = loop {
            self.next_group += 1;
            let id = format!("tl-{}", self.next_group);
            if !self.xml.contains(&format!("id=\"{id}\"")) {
                break id;
            }
        };
        self.xml.insert_str(end, "</g>");
        self.xml.insert_str(start, &format!("<g id=\"{id}\">"));
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        Ok(id)
    }

    /// Where the object with `uid` is among the objects now.
    fn index_of_uid(&self, uid: usize) -> Option<usize> {
        self.shapes.iter().position(|s| s.uid == uid)
    }

    /// The objects with `uids` moved to just after the one with uid
    /// `after` in the sewing order, in the order given.
    fn move_after(&mut self, uids: &[usize], after: usize) {
        let mut moving: Vec<crate::svg::Shape> = Vec::with_capacity(uids.len());
        for &u in uids {
            if let Some(k) = self.index_of_uid(u) {
                moving.push(self.shapes.remove(k));
            }
        }
        let at = self.index_of_uid(after).map_or(self.shapes.len(), |k| k + 1);
        let rest = self.shapes.split_off(at);
        self.shapes.extend(moving);
        self.shapes.extend(rest);
    }

    /// The objects with `uids` moved to the position currently occupied by
    /// `earliest` (which must be the first among `uids` in `self.shapes`),
    /// in the order given.
    fn move_to(&mut self, uids: &[usize], earliest: usize) {
        let at = self.index_of_uid(earliest).unwrap_or(self.shapes.len());
        let mut moving: Vec<crate::svg::Shape> = Vec::with_capacity(uids.len());
        for &u in uids {
            if let Some(k) = self.index_of_uid(u) {
                moving.push(self.shapes.remove(k));
            }
        }
        let at = at.min(self.shapes.len());
        let rest = self.shapes.split_off(at);
        self.shapes.extend(moving);
        self.shapes.extend(rest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::Design;

    const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
      <rect id="leaf_applique" x="2" y="2" width="20" height="20" fill="#336699"/>
      <rect id="dot_fill" x="30" y="25" width="5" height="5" fill="#aa0000"/>
      <rect id="moon_applique" x="50" y="2" width="20" height="20" fill="#336699"/>
    </svg>"##;

    fn doc() -> Document {
        Document::from_svg(ART, "t", None).unwrap()
    }

    fn named(d: &Document, name: &str) -> usize {
        (0..d.shapes.len()).find(|&i| d.name_of(i) == name).unwrap_or_else(|| {
            panic!("no {name} among {:?}", (0..d.shapes.len()).map(|i| d.name_of(i)).collect::<Vec<_>>())
        })
    }

    /// Every needle point, block by block.
    fn sewn(d: &Design) -> Vec<Vec<crate::geom::P>> {
        d.blocks.iter().map(|b| b.runs.iter().flat_map(|r| r.pts.clone()).collect()).collect()
    }

    #[test]
    fn an_applique_broken_apart_sews_as_it_did_in_three_objects() {
        let mut d = doc();
        let before = d.plan();
        let leaf = named(&d, "leaf");
        let made = d.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
        assert_eq!(made.len(), 3);
        let steps: Vec<_> = made.iter().map(|&i| d.shapes[i].params.step).collect();
        assert_eq!(steps, [Some(AppliqueStep::Placement), Some(AppliqueStep::TackDown), Some(AppliqueStep::Cover)]);
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(names, ["leaf_placement", "leaf_tack-down", "leaf_cover"]);
        assert!(made.windows(2).all(|w| w[1] == w[0] + 1), "one after another: {made:?}");
        assert_eq!(
            made.iter().map(|&i| d.shapes[i].params.stop).collect::<Vec<_>>(),
            [Some(true), Some(true), None],
            "a stop after the placement line and the tack-down"
        );
        assert!(d.shapes[made[0]].groups == d.shapes[made[2]].groups && !d.shapes[made[0]].groups.is_empty(), "in a group of their own");
        // Stitch for stitch, stop for stop, as before.
        let after = d.plan();
        assert_eq!(sewn(&after), sewn(&before));
        // And so once saved and read back.
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(sewn(&back.plan()), sewn(&before));
        // A step's thread is its own.
        let mut d2 = back;
        let tack = named(&d2, "leaf_tack-down");
        d2.shapes[tack].color = [200, 10, 10];
        d2.sync().unwrap();
        let p = d2.plan();
        assert!(p.blocks.iter().any(|b| b.color == [200, 10, 10]));
        assert!(p.blocks.iter().any(|b| b.color == [0x33, 0x66, 0x99]));
    }

    #[test]
    fn appliques_sewn_together_stop_twice_for_all_of_them() {
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        let made = d.break_apart_applique(&[leaf, moon], Sewn::Together).unwrap();
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(
            names,
            ["leaf_placement", "moon_placement", "leaf_tack-down", "moon_tack-down", "leaf_cover", "moon_cover"]
        );
        assert_eq!(
            made.iter().map(|&i| d.shapes[i].params.stop).collect::<Vec<_>>(),
            [None, Some(true), None, Some(true), None, None]
        );
        let plan = d.plan();
        // Placements | tack-downs | covers (and the dot, in its own thread).
        let blue: Vec<usize> = plan
            .blocks
            .iter()
            .filter(|b| b.color == [0x33, 0x66, 0x99])
            .map(|b| b.runs.iter().map(|r| r.pts.len()).sum())
            .collect();
        assert_eq!(blue.len(), 3, "two stops in all: {blue:?}");
        // And so in a machine file: the stops are there for the machine.
        for (bytes, ext) in [(crate::formats::pes::write_pes(&plan).unwrap(), "pes"), (crate::formats::dst::write_dst(&plan), "dst")] {
            let back = crate::formats::read::read_stitch_file(&bytes, ext).unwrap();
            assert_eq!(back.blocks.len(), plan.blocks.len(), "{ext}: every stop and thread change");
        }
        // Read back, the order holds.
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let again: Vec<String> = (0..back.shapes.len()).map(|i| back.name_of(i)).filter(|n| n != "dot").collect();
        assert_eq!(again, names);
        // Steps broken apart before go in with the rest.
        let mut e = doc();
        let leaf = named(&e, "leaf");
        e.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
        let all: Vec<usize> = (0..e.shapes.len()).filter(|&i| e.name_of(i) != "dot").collect();
        let made = e.break_apart_applique(&all, Sewn::Together).unwrap();
        assert_eq!(made.len(), 6);
        assert_eq!(e.name_of(made[1]), "moon_placement");
    }

    #[test]
    fn placed_one_piece_at_a_time_each_tack_down_stops() {
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        let made = d.break_apart_applique(&[leaf, moon], Sewn::EachPiece).unwrap();
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(
            names,
            ["leaf_placement", "moon_placement", "leaf_tack-down", "moon_tack-down", "leaf_cover", "moon_cover"]
        );
        assert_eq!(
            made.iter().map(|&i| d.shapes[i].params.stop).collect::<Vec<_>>(),
            [None, Some(true), Some(true), Some(true), None, None]
        );
        // Placements | leaf's tack-down | moon's | covers: three stops.
        let plan = d.plan();
        let blue = plan.blocks.iter().filter(|b| b.color == [0x33, 0x66, 0x99]).count();
        assert_eq!(blue, 4, "three stops in all");
        for (bytes, ext) in [(crate::formats::pes::write_pes(&plan).unwrap(), "pes"), (crate::formats::dst::write_dst(&plan), "dst")] {
            let back = crate::formats::read::read_stitch_file(&bytes, ext).unwrap();
            assert_eq!(back.blocks.len(), plan.blocks.len(), "{ext}: every stop and thread change");
        }
        // Sewn together again, all at once: back to one stop after the
        // tack-downs, the order and stitches unchanged.
        let again = d.break_apart_applique(&made, Sewn::Together).unwrap();
        assert_eq!(again.iter().map(|&i| d.name_of(i)).collect::<Vec<_>>(), names);
        assert_eq!(
            again.iter().map(|&i| d.shapes[i].params.stop).collect::<Vec<_>>(),
            [None, Some(true), None, Some(true), None, None]
        );
        let all_at_once = d.plan();
        let points: usize = all_at_once.blocks.iter().map(|b| b.runs.iter().map(|r| r.pts.len()).sum::<usize>()).sum();
        let before: usize = plan.blocks.iter().map(|b| b.runs.iter().map(|r| r.pts.len()).sum::<usize>()).sum();
        assert_eq!(points, before, "only the stops changed");
    }

    /// Three appliqués side by side, each with its own words in its id.
    fn three(said: [&str; 3]) -> Document {
        let each: String = ["a", "b", "c"]
            .iter()
            .zip(said)
            .enumerate()
            .map(|(n, (name, said))| {
                let x = 2 + 25 * n;
                format!(r##"<rect id="{name}_applique{said}" x="{x}" y="2" width="20" height="20" fill="#336699"/>"##)
            })
            .collect();
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">{each}</svg>"##);
        Document::from_svg(&svg, "t", None).unwrap()
    }

    /// The names of the steps the machine stops after.
    fn stops(d: &Document) -> Vec<String> {
        (0..d.shapes.len()).filter(|&i| d.shapes[i].params.stop == Some(true)).map(|i| d.name_of(i)).collect()
    }

    #[test]
    fn a_piece_with_no_tack_down_is_laid_down_for_its_cover() {
        for said in ["_cover=e", "_cover=v", "_tack=off"] {
            let mut d = three([said; 3]);
            let made = d.break_apart_applique(&[0, 1, 2], Sewn::EachPiece).unwrap();
            // Placements | a's cover | b's | c's: a stop for each piece.
            assert_eq!(stops(&d), ["c_placement", "a_cover", "b_cover"], "{said}");
            assert_eq!(d.plan().blocks.len(), 4, "{said}");
            // All at once: only the one for all the fabric.
            let made = d.break_apart_applique(&made, Sewn::Together).unwrap();
            assert_eq!(stops(&d), ["c_placement"], "{said}");
            assert_eq!(d.plan().blocks.len(), 2, "{said}");
            // And a piece at a time again.
            d.break_apart_applique(&made, Sewn::EachPiece).unwrap();
            assert_eq!(stops(&d), ["c_placement", "a_cover", "b_cover"], "{said}");
        }
        // With one that's tacked down: a's fabric at the first stop, b's
        // once a is tacked, c's once b is covered.
        let mut d = three(["", "_cover=e", "_cover=v"]);
        d.break_apart_applique(&[0, 1, 2], Sewn::EachPiece).unwrap();
        assert_eq!(stops(&d), ["c_placement", "a_tack-down", "b_cover"]);
        let mut d = three(["", "_cover=e", "_cover=v"]);
        d.break_apart_applique(&[0, 1, 2], Sewn::Together).unwrap();
        assert_eq!(stops(&d), ["c_placement", "a_tack-down"]);
    }

    #[test]
    fn a_stop_asked_for_after_an_applique_stays_when_its_sewn_with_others() {
        let mut d = three(["_cover=e_stop=1", "_cover=e", "_cover=e_stop=1"]);
        d.break_apart_applique(&[0, 1, 2], Sewn::Together).unwrap();
        assert_eq!(stops(&d), ["c_placement", "a_cover", "c_cover"]);
    }

    #[test]
    fn changing_the_stop_pattern_keeps_edited_step_connections() {
        use crate::params::Join;
        let mut d = doc();
        let both = [named(&d, "leaf"), named(&d, "moon")];
        let steps = d.break_apart_applique(&both, Sewn::Together).unwrap();
        d.shapes[steps[0]].params.trim = Some(true);
        d.shapes[steps[2]].params.join = Some(Join::Jump);
        for mode in [Sewn::EachPiece, Sewn::Together] {
            let made = d.break_apart_applique(&steps, mode).unwrap();
            assert_eq!(d.shapes[made[0]].params.trim, Some(true));
            assert_eq!(d.shapes[made[2]].params.join, Some(Join::Jump));
            assert_eq!(d.shapes[made[2]].params.stop, (mode == Sewn::EachPiece).then_some(true));
        }
    }

    #[test]
    fn a_join_a_stop_kept_hidden_isnt_sewn_once_steps_are_together() {
        use crate::params::Join;
        let mut d = doc();
        let both = [named(&d, "leaf"), named(&d, "moon")];
        let mut e = d.clone();
        let steps = d.break_apart_applique(&both, Sewn::Apart).unwrap();
        let plain = e.break_apart_applique(&both, Sewn::Together).unwrap();
        for name in ["leaf_placement", "moon_tack-down"] {
            let k = named(&d, name);
            d.shapes[k].params.join = Some(Join::Run);
        }
        let made = d.break_apart_applique(&steps, Sewn::Together).unwrap();
        assert!(made.iter().all(|&i| d.shapes[i].params.join.is_none()));
        assert_eq!(made.len(), plain.len());
        assert_eq!(d.plan().stitch_count(), e.plan().stitch_count(), "no run between the pieces");
    }

    #[test]
    fn only_an_applique_is_broken_apart() {
        let mut d = doc();
        let dot = named(&d, "dot");
        assert!(d.break_apart_applique(&[dot], Sewn::Apart).is_err());
        let leaf = named(&d, "leaf");
        let made = d.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
        let err = d.break_apart_applique(&made, Sewn::Apart).unwrap_err();
        assert!(format!("{err}").contains("already"), "{err}");
    }

    #[test]
    fn appliques_sewn_together_hold_order_under_hat_order_and_sanitize_names() {
        // Two appliqués separated horizontally; Cap order must still sew all
        // placements before tack-downs before covers.
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        d.break_apart_applique(&[leaf, moon], Sewn::Together).unwrap();
        let opt = crate::design::PlanOptions { hat_order: true, ..Default::default() };
        let order = crate::design::plan("t", &d.shapes, &opt);
        let step_blocks: Vec<_> = order
            .block_shapes
            .iter()
            .filter_map(|bs| {
                let first = *bs.first()?;
                d.shapes[first].params.step
            })
            .collect();
        assert_eq!(
            step_blocks,
            vec![AppliqueStep::Placement, AppliqueStep::TackDown, AppliqueStep::Cover],
            "hat_order must not reorder across appliqué stops/keep barriers"
        );

        // An appliqué whose label contains a parameter keyword (`satin`) stays appliqué when broken apart.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">
            <rect id="satin_applique" x="10" y="10" width="40" height="40" fill="#336699"/>
        </svg>"##;
        let mut named_doc = Document::from_svg(svg, "t", None).unwrap();
        named_doc.shapes[0].params.kind = Some(Kind::Applique);
        named_doc.sync().unwrap();
        let made = named_doc.break_apart_applique(&[0], Sewn::Apart).unwrap();
        assert_eq!(made.len(), 3);
        for i in made {
            assert_eq!(named_doc.shapes[i].params.kind, Some(Kind::Applique));
        }
    }

    #[test]
    fn an_applique_without_a_tack_down_breaks_into_two_steps() {
        use crate::params::{AppliqueCover, AppliqueTack};
        for (tack, cover) in [
            (None, Some(AppliqueCover::E)),
            (Some(AppliqueTack::Off), None),
        ] {
            let mut d = doc();
            let leaf = named(&d, "leaf");
            (
                d.shapes[leaf].params.applique_tack,
                d.shapes[leaf].params.applique_cover,
            ) = (tack, cover);
            d.sync().unwrap();
            let before = d.plan();
            let made = d.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
            assert_eq!(
                steps_of(&d, &made),
                [AppliqueStep::Placement, AppliqueStep::Cover]
            );
            let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
            assert_eq!(names, ["leaf_placement", "leaf_cover"]);
            assert_eq!(
                made.iter()
                    .map(|&i| d.shapes[i].params.stop)
                    .collect::<Vec<_>>(),
                [Some(true), None]
            );
            // Stitch for stitch, stop for stop, as before, and once read back.
            assert_eq!(sewn(&d.plan()), sewn(&before));
            let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(sewn(&back.plan()), sewn(&before));
        }
    }

    #[test]
    fn appliques_with_and_without_tack_downs_are_sewn_together() {
        use crate::params::AppliqueCover;
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        d.shapes[moon].params.applique_cover = Some(AppliqueCover::V);
        d.sync().unwrap();
        let made = d
            .break_apart_applique(&[leaf, moon], Sewn::Together)
            .unwrap();
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(
            names,
            [
                "leaf_placement",
                "moon_placement",
                "leaf_tack-down",
                "leaf_cover",
                "moon_cover"
            ]
        );
        assert_eq!(
            made.iter()
                .map(|&i| d.shapes[i].params.stop)
                .collect::<Vec<_>>(),
            [None, Some(true), Some(true), None, None],
            "a stop to lay both pieces, and one to trim the one tacked down"
        );
        let blue = d
            .plan()
            .blocks
            .iter()
            .filter(|b| b.color == [0x33, 0x66, 0x99])
            .count();
        assert_eq!(blue, 3);
        // Only V stitch pieces, one at a time: a stop to lay each of them.
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        for i in [leaf, moon] {
            d.shapes[i].params.applique_cover = Some(AppliqueCover::V);
        }
        d.sync().unwrap();
        let made = d
            .break_apart_applique(&[leaf, moon], Sewn::EachPiece)
            .unwrap();
        assert_eq!(
            steps_of(&d, &made),
            [
                AppliqueStep::Placement,
                AppliqueStep::Placement,
                AppliqueStep::Cover,
                AppliqueStep::Cover
            ]
        );
        assert_eq!(
            made.iter()
                .map(|&i| d.shapes[i].params.stop)
                .collect::<Vec<_>>(),
            [None, Some(true), Some(true), None]
        );
        assert_eq!(
            d.plan()
                .blocks
                .iter()
                .filter(|b| b.color == [0x33, 0x66, 0x99])
                .count(),
            3
        );
    }

    #[test]
    fn the_machine_stops_before_an_outline_sewn_on_the_applique_fabric() {
        use AppliqueStep::*;
        // After a fill in the same thread that asks to be sewn on to what's
        // next, whole and broken apart; and first of all (nothing to stop).
        let page = |before: &str| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
                {before}<rect id="leaf_applique_material=1" x="5" y="5" width="20" height="20" fill="#336699"/></svg>"##
            );
            Document::from_svg(&svg, "t", None).unwrap()
        };
        let steps = |d: &Document| -> Vec<Option<AppliqueStep>> {
            let plan = d.plan();
            assert!(plan.blocks.iter().all(|b| !b.runs.is_empty()));
            (0..plan.blocks.len()).map(|k| plan.applique_steps.get(&k).copied()).collect()
        };
        let whole = [Some(Material), Some(Placement), Some(TackDown), Some(Cover)];
        let after = [&[None], &whole[..]].concat();
        assert_eq!(steps(&page("")), whole);
        for join in ["", "_join=run", "_stop=1"] {
            let mut d = page(&format!(r##"<rect id="patch_fill{join}" x="40" y="5" width="20" height="20" fill="#336699"/>"##));
            assert_eq!(steps(&d), after, "after a fill{join}");
            let leaf = named(&d, "leaf");
            d.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
            assert_eq!(steps(&d), after, "broken apart, after a fill{join}");
        }
    }

    #[test]
    fn an_outline_on_the_applique_fabric_adds_nothing_to_the_thread_on_the_design() {
        use crate::checks::ThreadDensity;
        let plan = |said: &str| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
                <rect id="leaf_applique{said}" x="5" y="5" width="20" height="20" fill="#336699"/></svg>"##
            );
            Document::from_svg(&svg, "t", None).unwrap().plan()
        };
        for cover in ["", "_cover=e", "_tack=off"] {
            let (without, with) = (plan(cover), plan(&format!("_material=1{cover}")));
            assert_eq!(with.blocks.len(), without.blocks.len() + 1);
            assert!(with.sewn_apart(0) && !with.sewn_apart(1) && !without.sewn_apart(0));
            let peak = |d: &crate::design::Design| ThreadDensity::of(d).peak();
            assert_eq!(peak(&with), peak(&without), "{cover}");
        }
    }

    #[test]
    fn an_applique_material_step_is_broken_apart_and_sewn_together_with_a_stop_each() {
        // Apart: four steps, a stop after each but the cover, sewn as before.
        let mut d = doc();
        let leaf = named(&d, "leaf");
        d.shapes[leaf].params.applique_material = Some(true);
        d.sync().unwrap();
        let before = d.plan();
        let made = d.break_apart_applique(&[leaf], Sewn::Apart).unwrap();
        assert_eq!(
            steps_of(&d, &made),
            [
                AppliqueStep::Material,
                AppliqueStep::Placement,
                AppliqueStep::TackDown,
                AppliqueStep::Cover
            ]
        );
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(
            names,
            ["leaf_material", "leaf_placement", "leaf_tack-down", "leaf_cover"]
        );
        assert_eq!(
            made.iter()
                .map(|&i| d.shapes[i].params.stop)
                .collect::<Vec<_>>(),
            [Some(true), Some(true), Some(true), None]
        );
        assert_eq!(sewn(&d.plan()), sewn(&before));
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(sewn(&back.plan()), sewn(&before));
        // Together: each piece's outline with a stop of its own (each is
        // cut from its own fabric), then as without it.
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        d.shapes[leaf].params.applique_material = Some(true);
        d.shapes[moon].params.applique_material = Some(true);
        d.sync().unwrap();
        let made = d
            .break_apart_applique(&[leaf, moon], Sewn::Together)
            .unwrap();
        let names: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        assert_eq!(
            names,
            [
                "leaf_material",
                "moon_material",
                "leaf_placement",
                "moon_placement",
                "leaf_tack-down",
                "moon_tack-down",
                "leaf_cover",
                "moon_cover"
            ]
        );
        assert_eq!(
            made.iter()
                .map(|&i| d.shapes[i].params.stop)
                .collect::<Vec<_>>(),
            [
                Some(true),
                Some(true),
                None,
                Some(true),
                None,
                Some(true),
                None,
                None
            ]
        );
        // Only one of them with an outline: it alone is sewn first.
        let mut d = doc();
        let (leaf, moon) = (named(&d, "leaf"), named(&d, "moon"));
        d.shapes[moon].params.applique_material = Some(true);
        d.sync().unwrap();
        let made = d
            .break_apart_applique(&[leaf, moon], Sewn::Together)
            .unwrap();
        assert_eq!(d.name_of(made[0]), "moon_material");
        assert_eq!(d.shapes[made[0]].params.stop, Some(true));
        assert_eq!(made.len(), 7);
    }

    #[test]
    fn an_applique_added_around_a_design_is_one_solid_piece_sewn_before_it() {
        let mut d = doc();
        let leaf = named(&d, "leaf");
        let (n, was) = (d.shapes.len(), d.shapes[leaf].params.clone());
        let Geometry::Fill { rings, .. } = d.shapes[leaf].geometry.clone() else {
            unreachable!()
        };
        let made = d.add_applique_around(&[leaf], 30.0).unwrap();
        assert_eq!(d.shapes.len(), n + 1);
        let leaf = named(&d, "leaf");
        assert!(made < leaf, "sewn before the design");
        assert_eq!(d.shapes[leaf].params, was, "the design stays as it was");
        let s = &d.shapes[made];
        assert_eq!(s.params.kind, Some(Kind::Applique));
        assert_eq!(s.params.step, None);
        assert_eq!(d.name_of(made), "leaf_patch");
        let Geometry::Fill { rings: piece, .. } = &s.geometry else {
            panic!("a filled shape")
        };
        assert_eq!(piece.len(), 1, "one outline, no holes");
        // 3 mm out all round.
        let b = |rs: &[crate::geom::Polyline]| {
            let pts = rs.iter().flatten();
            let xs: Vec<f64> = pts.clone().map(|p| p.x).collect();
            let ys: Vec<f64> = pts.map(|p| p.y).collect();
            (
                xs.iter().copied().fold(f64::INFINITY, f64::min),
                xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ys.iter().copied().fold(f64::INFINITY, f64::min),
                ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let (a, g) = (b(&rings), b(piece));
        for (was, now) in [(a.0, g.0 + 30.0), (a.2, g.2 + 30.0), (a.1 + 30.0, g.1), (a.3 + 30.0, g.3)] {
            assert!((was - now).abs() < 1.0, "{a:?} -> {g:?}");
        }
        // Sewn, before the design.
        let plan = d.plan();
        assert!(plan.per_shape[made] > 0);
        let at = |i: usize| plan.sew_order.iter().position(|&k| k == i).unwrap();
        assert!(at(made) < at(leaf));
        // Nothing selected, or no distance: nothing made.
        assert!(d.add_applique_around(&[], 30.0).is_err());
        assert!(d.add_applique_around(&[leaf], 0.0).is_err());
        assert_eq!(d.shapes.len(), n + 1);
    }

    fn text(d: &mut Document, text: &str, at: (f64, f64)) -> usize {
        text_in(d, &crate::document::default_font(), text, at)
    }

    fn text_in(d: &mut Document, font: &str, text: &str, at: (f64, f64)) -> usize {
        let spec = crate::document::TextSpec {
            text: text.into(),
            font: font.into(),
            size_mm: 12.0,
            kind: Kind::Applique,
            color: [0x33, 0x66, 0x99],
            ..Default::default()
        };
        d.add_lettering(&spec, at).unwrap()
    }

    fn steps_of(d: &Document, made: &[usize]) -> Vec<AppliqueStep> {
        made.iter().map(|&i| d.shapes[i].params.step.unwrap()).collect()
    }

    /// Issue 97: a word set a letter to a text object, with a patch.
    #[test]
    fn letters_in_texts_of_their_own_are_sewn_together_like_any_patch() {
        use AppliqueStep::*;
        let mut d = doc();
        text(&mut d, "A", (10.0, 32.0));
        text(&mut d, "B", (25.0, 32.0));
        // (The same letter twice: two pieces.)
        text(&mut d, "A", (45.0, 32.0));
        let all: Vec<usize> = (0..d.shapes.len()).filter(|&i| d.name_of(i) != "dot").collect();
        let made = d.break_apart_applique(&all, Sewn::Together).unwrap();
        assert_eq!(steps_of(&d, &made), [[Placement; 5], [TackDown; 5], [Cover; 5]].concat());
        let blue = d.plan().blocks.iter().filter(|b| b.color == [0x33, 0x66, 0x99]).count();
        assert_eq!(blue, 3, "two stops in all");
        let order: Vec<String> = made.iter().map(|&i| d.name_of(i)).collect();
        // A piece at a time, and back, only moves the stops.
        let each = d.break_apart_applique(&made, Sewn::EachPiece).unwrap();
        assert_eq!(each.iter().map(|&i| d.name_of(i)).collect::<Vec<_>>(), order);
        assert_eq!(d.shapes.iter().filter(|s| s.params.stop == Some(true)).count(), 6);
        // Saved and read back, the order holds.
        let mut d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let again: Vec<String> = (0..d.shapes.len()).map(|i| d.name_of(i)).filter(|n| n != "dot").collect();
        assert_eq!(again, order);
        // One of the two As is text again: its own three steps go, no others.
        let n = d.shapes.len();
        let k = (0..n).rev().find(|&i| d.records_text(i)).unwrap();
        let x = |d: &Document, k: usize| crate::svg::shapes_bounds(&d.shapes[k..=k]).center().x;
        let was = x(&d, k);
        let k = d.restore_lettering(k).unwrap();
        assert!((x(&d, k) - was).abs() < 1.0, "the one asked for, not the other A");
        assert_eq!(d.shapes.len(), n - 2);
        assert_eq!(d.lettering(k).unwrap().text, "A");
        assert_eq!((d.shapes[k].params.kind, d.shapes[k].params.step), (Some(Kind::Applique), None));
    }

    #[test]
    fn a_words_letters_are_laid_down_a_piece_at_a_time() {
        use AppliqueStep::*;
        let mut d = doc();
        let i = text(&mut d, "HIO", (40.0, 32.0));
        d.shapes[i].params.trim = Some(true);
        d.sync().unwrap();
        let before = d.plan();
        let made = d.break_apart_applique(&[i], Sewn::EachPiece).unwrap();
        assert_eq!(steps_of(&d, &made), [[Placement; 3], [TackDown; 3], [Cover; 3]].concat());
        assert_eq!(
            made.iter().map(|&i| d.shapes[i].params.stop).collect::<Vec<_>>(),
            [None, None, Some(true), Some(true), Some(true), Some(true), None, None, None]
        );
        assert_eq!(
            made.iter().map(|&i| d.shapes[i].params.trim).collect::<Vec<_>>(),
            [None, None, None, None, None, None, None, None, Some(true)],
            "what's said of the text is said once"
        );
        assert!(made.windows(2).all(|w| w[1] == w[0] + 1), "where the text was: {made:?}");
        assert!(made.iter().all(|&i| d.shapes[i].color == [0x33, 0x66, 0x99]));
        // (A few more where the thread is tied off at the extra stops.)
        let more = d.plan().stitch_count().abs_diff(before.stitch_count());
        assert!(more < 20, "{more}");
        // Text again, from any of its letters' steps, saved in between.
        let mut d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let k = (0..d.shapes.len()).rev().find(|&k| d.records_text(k)).unwrap();
        let k = d.restore_lettering(k).unwrap();
        assert_eq!(d.lettering(k).unwrap().text, "HIO");
        let p = &d.shapes[k].params;
        assert_eq!((p.step, p.stop, p.keep, p.trim), (None, None, None, Some(true)));
        assert_eq!(d.shapes.len(), 4);
        assert_eq!(d.plan().stitch_count(), before.stitch_count());
    }

    /// (In fonts that come with ZigZag, so the letters are the same on every
    /// computer: Righteous's outlines moved half a thousandth of a
    /// millimeter are sewn in three stitches fewer.)
    #[test]
    fn text_broken_apart_sews_as_it_did_and_goes_back_to_text() {
        for font in ["Righteous", "Oswald", "Graduate"] {
            let mut d = Document::empty();
            let i = text_in(&mut d, font, "HI", (40.0, 32.0));
            assert_eq!(d.lettering(i).unwrap().font, font);
            let before = d.plan();
            let made = d.break_apart_applique(&[i], Sewn::Apart).unwrap();
            assert_eq!(made.len(), 3);
            assert_eq!(d.plan().stitch_count(), before.stitch_count(), "{font}");
            assert_eq!(d.plan().blocks.len(), before.blocks.len(), "the same stops");
            let cover = made[2];
            d.shapes[cover].color = [200, 10, 10];
            d.sync().unwrap();
            // (And from its file, opened again.)
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(again.plan().stitch_count(), before.stitch_count(), "{font}");
            let k = d.restore_lettering(made[0]).unwrap();
            assert_eq!(d.shapes.len(), 1, "all three steps went");
            assert_eq!(d.lettering(k).unwrap().text, "HI");
            assert_eq!((d.shapes[k].params.step, d.shapes[k].params.stop), (None, None));
            assert_eq!(d.shapes[k].color, [200, 10, 10], "in its cover's thread");
        }
    }
}

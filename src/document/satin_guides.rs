//! Edits of an outline-based satin stay in the SVG and normal undo history.
use super::Document;
use crate::params::Kind;
use crate::stitch::satin_guides::SatinGuides;
use crate::svg::{Geometry, Part};
use anyhow::{Result, anyhow, bail};

impl Document {
    pub(super) fn require_unguided_outlines(&self, indices: &[usize]) -> Result<()> {
        self.require_editable_paths(indices.iter().copied())?;
        if indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .any(|s| s.guides().is_some())
        {
            bail!(
                "this operation replaces outline topology; use Direct Selection and virtual divisions for guided satin"
            );
        }
        Ok(())
    }

    /// Prepare a closed outline, without automatically inventing stitch angles.
    pub fn prepare_satin_path(&mut self, index: usize) -> Result<()> {
        let s = self
            .shapes
            .get(index)
            .ok_or_else(|| anyhow!("no object {index}"))?;
        if s.part != Part::Fill || !matches!(s.geometry, Geometry::Fill { .. }) {
            bail!("select a filled outline to prepare guided satin");
        }
        let guides = self.satin_guide_outline(index)?;
        let s = &mut self.shapes[index];
        s.params.kind = Some(Kind::Satin);
        s.params.border = None;
        s.stitches = None;
        s.satin_guides.get_or_insert(guides);
        self.sync()?;
        self.plan_rev = super::next_rev();
        Ok(())
    }

    pub fn satin_guide_outline(&self, index: usize) -> Result<SatinGuides> {
        self.require_editable_paths([index])?;
        let (outline, frame) = self.usvg_path(self.parsed()?.as_ref(), index)?;
        if outline.is_empty() || outline.iter().any(|sub| !sub.closed) {
            bail!("guided satin needs closed outlines");
        }
        Ok(SatinGuides::new(outline).with_frame(frame))
    }

    /// The directions to start from on satin `index`, which has none of its
    /// own: where its stitches lie as it's sewn now, every so often along
    /// it (see [`SatinGuides::suggested`]). Quick once it's been planned,
    /// which finds its columns.
    pub fn suggested_satin_guides(&self, index: usize) -> Option<SatinGuides> {
        let mut outline = self.satin_guide_outline(index).ok()?;
        let shape = self.shapes.get(index)?;
        outline.hide_joins = shape.satin_guides.as_ref().is_some_and(|g| g.hide_joins);
        let (columns, filled) = crate::design::satin_columns_found(shape);
        let a = shape.params.fill_angle().to_radians();
        // (Too wide for satin, it's filled: along the fill's rows, as a
        // column of them if it can be.)
        if columns.is_empty() && outline.outline.len() == 1 && outline.outline[0].anchors.len() <= 500 {
            let b = crate::svg::shapes_bounds(std::slice::from_ref(shape));
            let reach = crate::geom::P::new(a.cos(), a.sin()) * (b.width() + b.height());
            if let Some(g) = outline.suggested(&[[b.center() - reach, b.center() + reach]]) {
                return Some(g);
            }
        }
        let filled: Vec<&[crate::geom::Polyline]> = filled.iter().map(Vec::as_slice).collect();
        outline.suggested_along(&columns.iter().collect::<Vec<_>>(), &filled, a)
    }

    /// `guides`, satin `index`'s or the ones shown on it, with one more
    /// direction where there's most room, and its id.
    pub fn another_satin_direction(&self, index: usize, guides: &SatinGuides) -> Option<(SatinGuides, u64)> {
        self.insert_satin_direction(index, guides, None)
    }

    /// A click follows the stitches under the pointer. The panel's plus
    /// uses the longest stretch without a line.
    pub fn insert_satin_direction(
        &self,
        index: usize,
        guides: &SatinGuides,
        at: Option<crate::geom::P>,
    ) -> Option<(SatinGuides, u64)> {
        if guides.invalid || guides.unread.is_some() {
            return None;
        }
        let mut shape = self.shapes.get(index)?.clone();
        shape.satin_guides = Some(guides.clone());
        // (Sewn as a column of each region, it has to stay one; turned
        // where it's found to be one, it's sewn whatever they are.)
        let strict = guides.divided() || crate::design::satin_columns_found(&shape).0.is_empty();
        let rails: Vec<_> = crate::design::satin_rails(&shape).into_iter().flatten().collect();
        let sews = |g: &SatinGuides| !strict || g.follows();
        match at {
            Some(p) => guides.with_direction_at(&rails, p, &sews),
            None => guides.with_another(&rails, &sews),
        }
    }

    /// Lay satin `index`'s stitches along `directions`, and break it into
    /// columns at `breaks` (each a line over the shape, in design units), in
    /// place of the ones it has. None: those are kept. A part between breaks
    /// with no direction of its own is given one, along the stitches there.
    pub fn lay_satin(
        &mut self,
        index: usize,
        directions: Option<&[[crate::geom::P; 2]]>,
        breaks: Option<&[[crate::geom::P; 2]]>,
    ) -> Result<()> {
        use crate::stitch::satin_guides::Bead;
        let mut g = self.satin_guide_outline(index)?;
        if let Some(own) = self.shapes[index].guides() {
            g.angle_lines.clone_from(&own.angle_lines);
            g.slice_lines.clone_from(&own.slice_lines);
        }
        if let Some(lines) = directions {
            g.angle_lines.clear();
            for (k, &l) in lines.iter().enumerate() {
                if !g.over_shape(l) {
                    bail!("direction {} isn't over the shape", k + 1);
                }
                g.add(false, l.map(Bead::free));
            }
        }
        if let Some(lines) = breaks {
            g.slice_lines.clear();
            for (k, &l) in lines.iter().enumerate() {
                let Some(beads) = g.break_along(l) else {
                    bail!("break {} doesn't cross the shape from edge to edge", k + 1);
                };
                g.add(true, beads);
            }
            if !g.slice_lines.is_empty() {
                let rails: Vec<_> = crate::design::satin_rails(&self.shapes[index]).into_iter().flatten().collect();
                g.complete_divisions(&rails).map_err(|why| anyhow!(why.message))?;
            }
        }
        self.set_satin_guides(index, g)
    }

    pub fn set_satin_guides(&mut self, index: usize, mut guides: SatinGuides) -> Result<()> {
        self.require_editable_paths([index])?;
        let outline = self.edit_path(index)?;
        let s = self
            .shapes
            .get_mut(index)
            .ok_or_else(|| anyhow!("no object {index}"))?;
        if s.params.kind != Some(Kind::Satin) || s.part != Part::Fill {
            bail!("select a filled satin outline to edit directions");
        }
        guides.outline = outline;
        guides.before_effect = None;
        s.stitches = None;
        s.satin_guides =
            (guides.hide_joins || guides.unread.is_some() || !guides.angle_lines.is_empty() || !guides.slice_lines.is_empty())
                .then_some(guides);
        self.sync()?;
        self.plan_rev = super::next_rev();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{self, PlanCache};
    use crate::geom::{P, affine_apply, rotate_about, scale_about, translation};
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4mm" height="10mm" viewBox="0 0 40 100"><path id="band" fill="#123456" d="M0 0H40V100H0Z"/></svg>"##;
    fn prepared() -> Document {
        let mut d = Document::from_svg(SVG, "satin", None).unwrap();
        d.prepare_satin_path(0).unwrap();
        d
    }
    fn direction(d: &mut Document, y: f64) {
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        g.add(
            false,
            [P::new(-26.0, y), P::new(28.0, y)].map(crate::stitch::satin_guides::Bead::free),
        );
        d.set_satin_guides(0, g).unwrap();
    }
    fn point(d: &Document) -> P {
        let g = d.shapes[0].satin_guides.as_ref().unwrap();
        g.line(&g.angle_lines[0]).unwrap()[0]
    }
    fn assert_satin_fallback(d: &Document) {
        let plan = d.plan();
        assert!(plan.per_shape[0] > 0);
        let opt = d.plan_options();
        let issues = crate::checks::check(&d.shapes, &plan, &opt, None, opt.cloth);
        assert!(
            issues.iter().any(|issue| issue.shape == Some(0)
                && issue.level == crate::checks::Level::Warning
                && issue.message.starts_with(crate::checks::SAID_SATIN_GUIDES)),
            "{issues:?}"
        );
        let mut automatic = d.clone();
        automatic.shapes[0].satin_guides = None;
        let expected = automatic.plan();
        assert_eq!(plan.stitch_count(), expected.stitch_count());
        assert_eq!(plan.trim_count(), expected.trim_count());
    }

    #[test]
    fn satin_guides_document_roundtrip_and_fallback() {
        let mut d = prepared();
        // (No directions yet: the satin it would be, and nothing wrong.)
        assert!(d.plan().per_shape[0] > 0 && d.plan().notes.is_empty());
        assert!(design::coverage(&d.shapes[0]).is_some());
        let mut reopened = Document::from_svg(&d.to_svg().unwrap(), "saved", None).unwrap();
        assert!(reopened.shapes[0].satin_guides.is_some());
        assert!(reopened.plan().notes.is_empty());
        direction(&mut reopened, 0.0);
        let guided_plan = reopened.plan();
        assert!(guided_plan.stitch_count() > 0);
        assert!(guided_plan.notes.is_empty(), "{:?}", guided_plan.notes);
        let xml = reopened.to_svg().unwrap();
        let r = Document::from_svg(&xml, "saved", None).unwrap();
        assert_eq!(r.plan().stitch_count(), reopened.plan().stitch_count());
        assert!(point(&r).dist(point(&reopened)) < 0.001);
        // Repeated sync must not gradually change the payload or name.
        for _ in 0..4 {
            reopened.sync().unwrap();
        }
        assert_eq!(xml, reopened.to_svg().unwrap());
        let mut g = reopened.shapes[0].satin_guides.clone().unwrap();
        g.angle_lines[0].beads = [P::new(-26.0, 150.0), P::new(28.0, 150.0)]
            .map(crate::stitch::satin_guides::Bead::free);
        assert!(g.rails().is_err());
        reopened.set_satin_guides(0, g.clone()).unwrap();
        assert_satin_fallback(&reopened);
        g.invalid = true;
        reopened.set_satin_guides(0, g).unwrap();
        assert_satin_fallback(&reopened);
        assert!(reopened.break_into_columns(&[0]).is_err());
        // Ordinary satin is still automatic.
        d.shapes[0].satin_guides = None;
        d.sync().unwrap();
        assert!(d.plan().stitch_count() > 0);
    }
    /// A band 4 × 20 mm with a small notch in its right side, parted in
    /// three by the divisions `ys` and `more`, each part with a direction.
    fn parted(ys: [f64; 2], more: Option<[P; 2]>) -> Document {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4mm" height="20mm" viewBox="0 0 40 200"><path id="band" fill="#123456" d="M0 0H40V100H37V102.9H40V200H0Z"/></svg>"##;
        let mut d = Document::from_svg(svg, "band", None).unwrap();
        d.prepare_satin_path(0).unwrap();
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        let at = |x: f64, y: f64| P::new(x - 20.0, y - 100.0);
        let on = |g: &SatinGuides, p: P| g.nearest(p).unwrap().0;
        for p in ys.map(|y| [at(0.0, y), at(40.0, y)]).into_iter().chain(more.map(|l| l.map(|p| at(p.x, p.y)))) {
            let beads = [on(&g, p[0]), on(&g, p[1])];
            assert!(g.divides(beads));
            g.add(true, beads);
        }
        for (y, tilt) in [(20.0, 8.0), (90.0, -8.0), (180.0, 8.0)] {
            g.add(false, [at(-5.0, y - tilt), at(45.0, y + tilt)].map(crate::stitch::satin_guides::Bead::free));
        }
        d.set_satin_guides(0, g).unwrap();
        d
    }

    #[test]
    fn conflicting_divisions_keep_the_first_warning_and_all_valid_stitches() {
        let mut d = parted([60., 140.], None);
        let sewn = |d: &Document| {
            d.plan()
                .blocks
                .into_iter()
                .flat_map(|b| b.runs.into_iter().map(|r| r.pts))
                .collect::<Vec<_>>()
        };
        let before = sewn(&d);
        let mut g = d.shapes[0].guides().unwrap().clone();
        let mut first = None;
        for x in -16..=16 {
            let beads = [-100., 100.].map(|y| g.nearest(P::new(x as f64, y)).unwrap().0);
            first.get_or_insert(g.add(true, beads));
        }
        // A direction attached to an ignored division goes with it.
        use crate::stitch::satin_guides::Bead;
        let id = first.unwrap();
        // Both ends must be anchored for the document to save the link.
        let edge = g.nearest(P::new(20., 10.)).unwrap().0;
        g.add(false, [Bead::on_slice(id, 0.5), edge]);
        d.set_satin_guides(0, g).unwrap();
        let saved = d.shapes[0].guides().unwrap();
        assert_eq!(saved.angle_lines.last().unwrap().beads[0].slice, Some(id));
        assert_eq!(design::satin_guide_unused(&d.shapes[0]), Some((true, id)));
        assert_eq!(sewn(&d), before);
        assert_eq!(saved.slice_lines.len(), 35);
    }

    #[test]
    fn a_division_that_cuts_off_a_sliver_leaves_the_others_in_use() {
        let sewn = |d: &Document| -> Vec<P> {
            d.plan().blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect()
        };
        // (Both its ends by one corner.)
        let sliver = Some([P::new(36.0, 0.0), P::new(40.0, 4.0)]);
        let d = parted([60.0, 140.0], sliver);
        let id = d.shapes[0].satin_guides.as_ref().unwrap().slice_lines[2].id;
        assert_eq!(design::satin_guide_unused(&d.shapes[0]), Some((true, id)), "it's the one shown as the trouble");
        let plan = d.plan();
        assert!(plan.notes.iter().any(|(_, n)| n.contains("only cuts off a sliver")), "{:?}", plan.notes);
        assert_eq!(sewn(&d), sewn(&parted([60.0, 140.0], None)), "sewn as it would be without it");
        // Moving another one changes the stitches.
        assert_ne!(sewn(&d), sewn(&parted([70.0, 140.0], sliver)));
        assert!(parted([60.0, 140.0], None).plan().notes.is_empty());
    }

    #[test]
    fn a_division_over_a_notch_parts_the_shape_inside_it() {
        // From the left side to just past the notch, over a corner of it.
        let d = parted([60.0, 140.0], Some([P::new(0.0, 112.0), P::new(40.0, 102.95)]));
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        let at = |x: f64, y: f64| P::new(x - 20.0, y - 100.0);
        g.add(false, [at(-5.0, 125.0), at(45.0, 125.0)].map(crate::stitch::satin_guides::Bead::free));
        assert_eq!(g.rails().map(|r| r.len()), Ok(4));
        g.slice_lines[2].beads = [at(0.0, 90.0), at(40.0, 103.0)].map(|p| g.nearest(p).unwrap().0);
        g.angle_lines[1].beads = [at(-5.0, 75.0), at(45.0, 75.0)].map(crate::stitch::satin_guides::Bead::free);
        assert_eq!(g.rails().map(|r| r.len()), Ok(4));
    }

    #[test]
    fn satin_guides_loaded_inside_transformed_group() {
        let mut base = prepared();
        direction(&mut base, 0.0);
        let base_svg = base.to_svg().unwrap();
        let attr = base_svg
            .split("data-zigzag-satin=\"")
            .nth(1)
            .and_then(|s| s.split('\"').next())
            .unwrap();
        let grouped_svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4mm" height="10mm" viewBox="0 0 40 100"><g transform="translate(15, 25) rotate(12)"><path id="band_satin" fill="#123456" d="M0 0H40V100H0Z" data-zigzag-satin="{attr}"/></g></svg>"##
        );
        let d = Document::from_svg(&grouped_svg, "grouped", None).unwrap();
        let g = d.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.rails().is_ok());
        assert!(d.plan().stitch_count() > 0);
        let before = g.line(&g.angle_lines[0]).unwrap();
        let saved = d.to_svg().unwrap();
        let reopened = Document::from_svg(&saved, "reopened", None).unwrap();
        let again = reopened.shapes[0].satin_guides.as_ref().unwrap();
        let after = again.line(&again.angle_lines[0]).unwrap();
        assert!(before[0].dist(after[0]) < 0.001);
        assert!(before[1].dist(after[1]) < 0.001);
        assert_eq!(reopened.plan().stitch_count(), d.plan().stitch_count());
    }
    #[test]
    fn large_irregular_satin_path_uses_short_turning_rows() {
        let mut d = Document::from_svg(
            include_str!("../../examples/satin-path-wide.svg"),
            "wide",
            None,
        )
        .unwrap();
        d.shapes[0].params.underlay = Some(false);
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        assert_eq!(g.angle_lines.len(), 1);
        let points = g.line(&g.angle_lines[0]).unwrap();
        g.angle_lines[0].beads = points.map(crate::stitch::satin_guides::Bead::free);
        assert!(g.rails().is_ok(), "{:?}", g.rails());
        d.set_satin_guides(0, g).unwrap();
        let plan = d.plan();
        assert!(plan.stitch_count() > 0);
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
        let longest = plan
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
            .fold(0.0, f64::max);
        assert!(
            longest < 100.0,
            "wide guided region has a {longest} unit stitch"
        );
        let options = design::PlanOptions::default();
        let checks = crate::checks::check(&d.shapes, &plan, &options, None, options.cloth);
        assert!(
            checks
                .iter()
                .any(|item| item.message.starts_with(crate::checks::SAID_ROWS))
        );
    }
    #[test]
    fn guided_r_stays_in_one_thread_without_exposed_travel() {
        let mut d = Document::from_svg(
            include_str!("../../examples/satin-path-letters.svg"),
            "letters",
            None,
        )
        .unwrap();
        for shape in &mut d.shapes[..4] {
            shape.params.kind = Some(Kind::Skip);
        }
        let plan = d.plan();
        assert!(plan.per_shape[4] > 0);
        assert_eq!(plan.trim_count(), 0);
        assert!(crate::checks::exposed_travel(&plan).is_empty());
    }
    #[test]
    fn satin_guides_transforms_copy_and_reverse() {
        let mut d = prepared();
        direction(&mut d, 0.0);
        for m in [
            translation(P::new(12.0, 7.0)),
            rotate_about(P::new(0.0, 0.0), 0.3),
            scale_about(P::new(0.0, 0.0), -1.2, 0.8),
        ] {
            let before = point(&d);
            d.transform(&[0], m).unwrap();
            assert!(point(&d).dist(affine_apply(m, before)) < 0.01);
            assert!(d.shapes[0].satin_guides.as_ref().unwrap().rails().is_ok());
        }
        let p = point(&d);
        let copied = d.duplicate(&[0], P::new(80.0, 0.0)).unwrap()[0];
        let g = d.shapes[copied].satin_guides.as_ref().unwrap();
        assert!(g.line(&g.angle_lines[0]).unwrap()[0].dist(p + P::new(80.0, 0.0)) < 0.01);
        let old = d.shapes[0].satin_guides.as_ref().unwrap().rails().unwrap();
        let path = d
            .edit_path(0)
            .unwrap()
            .iter()
            .map(crate::bezier::reversed)
            .collect();
        d.set_path(0, &path).unwrap();
        assert!(point(&d).dist(p) < 0.01);
        let g = d.shapes[0].satin_guides.as_ref().unwrap();
        assert!(g.reverse);
        let new = g.rails().unwrap();
        assert!(new[0].a[0].dist(*old[0].a.last().unwrap()) < 0.01);
    }

    #[test]
    fn satin_guides_reverse_all_regions_and_preserve_the_hole_after_reopen() {
        let mut d = Document::from_svg(
            include_str!("../../examples/satin-path-letters.svg"), "letters", None,
        ).unwrap();
        let before = d.shapes[4].guides().unwrap().clone();
        let original = before.rails().unwrap();
        d.reverse_paths(&[4]).unwrap();
        let mut saved = Document::from_svg(&d.to_svg().unwrap(), "reversed", None).unwrap();
        let g = saved.shapes[4].guides().unwrap();
        assert_ne!(g.reverse, before.reverse);
        for (old, new) in before.slice_lines.iter().chain(&before.angle_lines)
            .zip(g.slice_lines.iter().chain(&g.angle_lines))
        {
            for (a, b) in before.line(old).unwrap().into_iter().zip(g.line(new).unwrap()) {
                assert!(a.dist(b) < 0.001);
            }
        }
        let reversed = g.rails().unwrap();
        assert_eq!(reversed.len(), 3);
        for (a, b) in original.iter().rev().zip(&reversed) {
            assert!(a.a.last().unwrap().dist(b.a[0]) < 0.001);
            assert!(a.b.last().unwrap().dist(b.b[0]) < 0.001);
        }
        saved.reverse_paths(&[4]).unwrap();
        assert_eq!(saved.shapes[4].guides().unwrap().text(), before.text());
    }

    /// Every letter of `text` in `font`, each a satin of its own.
    fn letters(font: &str, text: &str) -> Document {
        let mut d = Document::from_svg(r##"<svg xmlns="http://www.w3.org/2000/svg" width="900mm" height="60mm" viewBox="0 0 900 60"></svg>"##, "t", None).unwrap();
        let spec = crate::document::TextSpec { text: text.into(), font: font.into(), kind: Kind::Satin, size_mm: 25.0, ..Default::default() };
        let i = d.add_lettering(&spec, (450.0, 30.0)).unwrap();
        let made = d.expand_by_letter(i).unwrap().0;
        for s in &mut d.shapes {
            s.params.kind = Some(Kind::Satin);
        }
        assert!(made.len() > 1 && d.shapes.len() >= made.len());
        d
    }

    /// The shape alone, so its plan is nothing but its own.
    fn alone(d: &Document, i: usize) -> Document {
        let mut one = d.clone();
        let all: Vec<usize> = (0..d.shapes.len()).filter(|&j| j != i).collect();
        one.delete_many(&all).unwrap();
        one
    }

    fn needle(d: &Document) -> Vec<P> {
        d.plan().blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect()
    }

    /// Letters with arms, bars and holes show directions as a plain column
    /// does. Keeping them as they are changes no stitch, and turning any
    /// one of them turns the stitches there.
    #[test]
    fn a_letters_directions_turn_the_stitches_they_cross_whatever_its_shape() {
        let sweep = std::env::var("ZIGZAG_LETTERS").is_ok();
        let (fonts, text): (&[&str], &str) = if sweep {
            (&["Fredoka", "Oswald", "Graduate", "Righteous", "Bebas Neue", "Dancing Script", "Satisfy", "Staatliches", "Georgia", "Helvetica"],
             "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789&?")
        } else {
            (&["Fredoka", "Graduate"], "eABHOR8kt")
        };
        let (mut seen, mut filled, mut without, mut moved, mut tried, mut off) = (0, 0, Vec::new(), Vec::new(), 0, Vec::new());
        for font in fonts {
            let d = letters(font, text);
            for i in 0..d.shapes.len() {
                let mut d = alone(&d, i);
                let what = format!("{font} {i} {}", d.shapes[0].id);
                seen += 1;
                let before = needle(&d);
                let Some(g) = d.suggested_satin_guides(0) else {
                    without.push(what);
                    continue;
                };
                // (One too wide for satin is rows, which turn as a fill's.)
                if design::satin_columns_found(&d.shapes[0]).0.is_empty() {
                    filled += 1;
                    continue;
                }
                d.set_satin_guides(0, g.clone()).unwrap();
                let kept = needle(&d);
                if kept.len() != before.len() || kept.iter().zip(&before).any(|(a, b)| a.dist(*b) > 0.01) {
                    let far = kept.iter().zip(&before).map(|(a, b)| a.dist(*b)).fold(0.0, f64::max);
                    moved.push(format!("{what}: {} then {}, {far:.2} off, gap {}, {:?}", before.len(), kept.len(),
                        d.shapes[0].guides().unwrap().rails().is_err_and(|e| e.contains("rows cross a gap")), d.plan().notes));
                }
                let (columns, _) = design::satin_columns_found(&d.shapes[0]);
                let columns: Vec<_> = columns.iter().collect();
                for l in &g.angle_lines {
                    let [a, b] = g.line(l).unwrap();
                    let (m, v) = (a.lerp(b, 0.5), b - a);
                    let (s, c) = 25f64.to_radians().sin_cos();
                    let v = P::new(v.x * c - v.y * s, v.x * s + v.y * c) * 0.5;
                    let mut h = g.clone();
                    let k = h.angle_lines.iter().position(|x| x.id == l.id).unwrap();
                    h.angle_lines[k].beads = [m - v, m + v].map(crate::stitch::satin_guides::Bead::free);
                    let over = h.crossed_by(&columns, l.id);
                    h.angle_lines.retain(|x| !over.contains(&x.id));
                    d.set_satin_guides(0, h).unwrap();
                    tried += 1;
                    let turned = |r: &crate::stitch::satin::Rails| {
                        crate::stitch::satin::pairs(r, 0.5).into_iter()
                            .map(|(p, q)| (p.lerp(q, 0.5).dist(m), (q - p).norm().dot(v.norm()).abs().min(1.0).acos().to_degrees()))
                            .min_by(|x, y| x.0.total_cmp(&y.0)).unwrap()
                    };
                    let (_, by) = design::satin_rails(&d.shapes[0]).iter().flatten().map(turned)
                        .min_by(|x, y| x.0.total_cmp(&y.0)).unwrap_or((0.0, 90.0));
                    if by > 8.0 {
                        off.push(format!("{what} line {} off {by:.0}, width {:.0}", l.id, a.dist(b)));
                    }
                }
            }
        }
        println!("LETTERS {seen}, {filled} filled: {} without, {} moved; {} of {tried} lines not followed", without.len(), moved.len(), off.len());
        for x in without.iter().chain(&moved).chain(&off) {
            println!("LETTERS   {x}");
        }
        assert!(without.is_empty() && moved.is_empty(), "{without:?} {moved:?}");
        assert!(off.len() * 20 <= tried, "{off:?}");
    }

    #[test]
    fn satin_guides_show_where_rows_cross_a_slot() {
        use crate::stitch::satin_guides::Bead;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="30mm" viewBox="0 0 100 300"><path id="slot_satin" d="M0 0H60V130H72V0H100V300H0Z"/></svg>"#;
        let mut d = Document::from_svg(svg, "slot", None).unwrap();
        let mut g = d.satin_guide_outline(0).unwrap();
        g.add(false, [P::new(-60., 0.), P::new(60., 0.)].map(Bead::free));
        d.set_satin_guides(0, g).unwrap();
        let mut saved = Document::from_svg(&d.to_svg().unwrap(), "saved", None).unwrap();
        assert_satin_fallback(&saved);
        let plan = saved.plan();
        let opt = saved.plan_options();
        let issues = crate::checks::check(&saved.shapes, &plan, &opt, None, opt.cloth);
        let issue = issues.iter().find(|i| i.message.contains("rows cross a gap")).unwrap();
        let places = crate::checks::places(&saved.shapes, &plan, &opt, opt.cloth, issue);
        let p = places[0].points[0];
        assert!((10.0..22.0).contains(&p.x) && (-150.0..-20.0).contains(&p.y), "{p:?}");
        let mut g = saved.shapes[0].guides().unwrap().clone();
        // Split off the two arms and direct them separately. Keep the
        // original direction in the stem.
        for xs in [[-50., 10.], [22., 50.]] {
            let ends = xs.map(|x| g.nearest(P::new(x, -20.)).unwrap().0);
            g.add(true, ends);
            g.add(false, xs.map(|x| Bead::free(P::new(x, -80.))));
        }
        saved.set_satin_guides(0, g).unwrap();
        let repaired = Document::from_svg(&saved.to_svg().unwrap(), "repaired", None).unwrap();
        assert_eq!(repaired.shapes[0].guides().unwrap().rails().unwrap().len(), 3);
        assert!(repaired.plan().notes.is_empty());
    }

    #[test]
    fn satin_guides_fallback_keeps_short_hops_and_turning_rows_out_of_slits() {
        use crate::stitch::satin_guides::Bead;
        for (width, left, gap, depth) in [(70, 40, 10, 130), (70, 40, 6, 130), (150, 120, 6, 40)] {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 400 400"><path id="slit_satin_pc=0_u=0" d="M0 0H{left}V{depth}h{gap}V0H{width}V300H0Z"/></svg>"#);
            let mut d = Document::from_svg(&svg, "slit", None).unwrap();
            let mut g = d.satin_guide_outline(0).unwrap();
            g.add(false, [-120., 120.].map(|x| Bead::free(P::new(x, 0.))));
            assert!(g.rails().unwrap_err().contains("rows cross a gap"));
            d.set_satin_guides(0, g).unwrap();
            let plan = d.plan();
            assert!(plan.stitch_count() > 0);
            let x = left as f64 + (gap - width) as f64 * 0.5;
            let bottom = depth as f64 - 150.;
            for run in plan.blocks.iter().flat_map(|b| &b.runs) {
                for w in run.pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if (a.x - x) * (b.x - x) < 0. {
                        let p = a.lerp(b, (x - a.x) / (b.x - a.x));
                        assert!(p.y >= bottom - 1., "stitch across slit at {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn satin_guides_survive_point_insertion_and_invalidate_the_plan_cache() {
        let mut d = prepared();
        direction(&mut d, -10.0);
        direction(&mut d, 10.0);
        let mut cache = PlanCache::default();
        let first = d.plan_cached(&mut cache);
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        g.angle_lines[1].beads[1] = crate::stitch::satin_guides::Bead::free(P::new(26.0, 30.0));
        d.set_satin_guides(0, g).unwrap();
        let second = d.plan_cached(&mut cache);
        assert_ne!(
            format!("{:?}", first.blocks),
            format!("{:?}", second.blocks)
        );
        assert_eq!(
            format!("{:?}", second.blocks),
            format!("{:?}", d.plan().blocks)
        );
        let mut path = d.edit_path(0).unwrap();
        let before = d.shapes[0]
            .satin_guides
            .as_ref()
            .unwrap()
            .angle_lines
            .clone();
        let midpoint = path[0].anchors[0].p.lerp(path[0].anchors[1].p, 0.5);
        path[0]
            .anchors
            .insert(1, crate::bezier::Anchor::corner(midpoint));
        d.set_path(0, &path).unwrap();
        let guides = d.shapes[0].satin_guides.as_ref().unwrap();
        assert_eq!(guides.angle_lines, before);
        assert!(guides.rails().is_ok(), "{:?}", guides.rails());
        assert!(d.plan().stitch_count() > 0);
    }
    #[test]
    fn satin_guides_bad_metadata_falls_back_and_reports_an_issue_after_reopen() {
        let svg = SVG.replace("id=\"band\"", "id=\"band_satin\" data-zigzag-satin=\"bad\"");
        let d = Document::from_svg(&svg, "bad", None).unwrap();
        assert_satin_fallback(&d);
        let r = Document::from_svg(&d.to_svg().unwrap(), "bad", None).unwrap();
        assert_satin_fallback(&r);
    }
    #[test]
    fn satin_guides_authored_example_generates_two_regions() {
        let d = Document::from_svg(include_str!("../../examples/satin-path.svg"), "elbow", None)
            .unwrap();
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(
            d.shapes[0]
                .satin_guides
                .as_ref()
                .unwrap()
                .rails()
                .unwrap()
                .len(),
            2
        );
        assert!(d.plan().stitch_count() > 0);
    }
    #[test]
    fn satin_guides_letters_round_save_and_reopen() {
        let mut d = Document::from_svg(
            include_str!("../../examples/satin-path-letters.svg"),
            "letters",
            None,
        )
        .unwrap();
        assert_eq!(d.shapes.len(), 5);
        for i in 0..4 {
            let original = d.shapes[i].satin_guides.clone().unwrap();
            assert!(
                original.rails().is_ok(),
                "{}: {:?}",
                d.shapes[i].id,
                original.rails()
            );
            assert!(d.plan().per_shape[i] > 0);
            for radius in [3.0, 7.0, 0.0] {
                d.round_corners(&[i], radius, crate::bezier::CornerKind::Round, &[])
                    .unwrap();
                let g = d.shapes[i].satin_guides.as_ref().unwrap();
                assert!(!g.invalid);
                assert_eq!(g.angle_lines.len(), original.angle_lines.len());
                assert_eq!(g.slice_lines.len(), original.slice_lines.len());
                assert!(
                    g.rails().is_ok(),
                    "{} radius {radius}: {:?}",
                    d.shapes[i].id,
                    g.rails()
                );
                assert!(d.plan().per_shape[i] > 0);
            }
        }
        let saved = d.to_svg().unwrap();
        let reopened = Document::from_svg(&saved, "letters", None).unwrap();
        assert_eq!(reopened.plan().stitch_count(), d.plan().stitch_count());
    }

    #[test]
    fn satin_guides_round_corners_preserves_directions_and_generation() {
        let mut d = prepared();
        let mut guides = d.shapes[0].satin_guides.clone().unwrap();
        guides.add(
            false,
            [
                guides.nearest(P::new(-20.0, 0.0)).unwrap().0,
                guides.nearest(P::new(20.0, 0.0)).unwrap().0,
            ],
        );
        d.set_satin_guides(0, guides).unwrap();
        d.round_corners(&[0], 5.0, crate::bezier::CornerKind::Round, &[])
            .unwrap();
        let g = d.shapes[0].satin_guides.as_ref().unwrap();
        assert!(!g.invalid);
        assert_eq!(g.angle_lines.len(), 1);
        assert!(g.rails().is_ok(), "{:?}", g.rails());
        assert!(d.plan().stitch_count() > 0);
        d.round_corners(&[0], 0.0, crate::bezier::CornerKind::Round, &[])
            .unwrap();
        assert!(!d.shapes[0].satin_guides.as_ref().unwrap().invalid);
        assert!(d.plan().stitch_count() > 0);
    }

    fn divided() -> Document {
        let mut d = prepared();
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        let ends = [P::new(-20.0, 10.0), P::new(20.0, 10.0)].map(|p| g.nearest(p).unwrap().0);
        g.add(true, ends);
        d.set_satin_guides(0, g).unwrap();
        direction(&mut d, -25.0);
        direction(&mut d, 30.0);
        assert!(d.shapes[0].guides().unwrap().rails().is_ok());
        d
    }
    fn division(d: &Document) -> [P; 2] {
        let g = d.shapes[0].satin_guides.as_ref().unwrap();
        g.line(&g.slice_lines[0]).unwrap()
    }

    #[test]
    fn guided_satin_begins_and_ends_at_its_points() {
        for mut d in [{ let mut d = prepared(); direction(&mut d, 0.0); d }, divided()] {
            // (Shares of the way round: the middle of the top, and of the bottom.)
            let (top, bottom) = (20.0 / 280.0, 160.0 / 280.0);
            for (start, end) in [(Some(top), Some(bottom)), (Some(bottom), Some(top)), (None, Some(bottom)), (None, Some(top))] {
                d.shapes[0].params.start = start;
                d.shapes[0].params.end = end;
                let plan = d.plan();
                assert!(plan.notes.is_empty(), "{:?}", plan.notes);
                assert_eq!(plan.trim_count(), 0, "{start:?} {end:?}: {:?}", plan.satin_columns);
                let pts: Vec<P> = plan.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.iter().copied()).collect();
                let at = |t: f64| P::new(0.0, if t == top { -50.0 } else { 50.0 });
                if let Some(t) = start {
                    assert!(pts[0].dist(at(t)) < 4.0, "{start:?} {end:?}: begins {:?}", pts[0]);
                }
                let last = *pts.last().unwrap();
                assert!(last.dist(at(end.unwrap())) < 4.0, "{start:?} {end:?}: ends {last:?}");
            }
        }
    }

    #[test]
    fn guides_go_with_the_satin_however_its_stitch_type_is_changed() {
        let mut d = divided();
        // Switched off, it keeps them.
        d.shapes[0].params.kind = Some(Kind::Skip);
        d.sync().unwrap();
        assert!(d.shapes[0].satin_guides.is_some());
        // (As the agent and Paste Stitch Settings do: the setting alone.)
        d.shapes[0].params.kind = Some(Kind::Fill);
        assert!(d.builds(0), "a fill is one at once");
        assert!(d.require_unguided_outlines(&[0]).is_ok());
        assert!(!d.to_svg().unwrap().contains(crate::stitch::satin_guides::ATTR));
        d.sync().unwrap();
        assert!(d.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn guides_of_a_newer_zigzag_are_kept_by_a_save() {
        let theirs = r#"{"version":9,"angles":[{"curve":[1,2,3]}]}"#;
        let svg = SVG.replace("id=\"band\"", &format!("id=\"band_satin\" data-zigzag-satin='{theirs}'"));
        let mut d = Document::from_svg(&svg, "newer", None).unwrap();
        assert_satin_fallback(&d);
        d.transform(&[0], translation(P::new(5.0, 0.0))).unwrap();
        let r = Document::from_svg(&d.to_svg().unwrap(), "newer", None).unwrap();
        assert_eq!(r.shapes[0].satin_guides.as_ref().unwrap().text(), theirs);
        // Drawing new ones replaces them.
        let mut d = r;
        let g = d.satin_guide_outline(0).unwrap();
        d.set_satin_guides(0, g).unwrap();
        assert!(d.shapes[0].satin_guides.is_none());
    }

    #[test]
    fn a_live_effect_keeps_divisions_where_they_are() {
        use crate::distort::Effect;
        use crate::document::Across;
        let ridges = |n| Effect::ZigZag { size: 0.3, relative: false, ridges: n, smooth: true };
        let mut d = divided();
        let was = division(&d);
        let text = d.shapes[0].satin_guides.as_ref().unwrap().text();
        for n in [3, 8, 5] {
            d.set_effect(&[0], &ridges(n), Across::Each).unwrap();
            let now = division(&d);
            assert!((0..2).all(|k| now[k].dist(was[k]) < 2.5), "{n} ridges: {now:?}");
            let rails = d.shapes[0].guides().unwrap().rails();
            assert!(rails.is_ok(), "{n} ridges: {rails:?}");
            d = Document::from_svg(&d.to_svg().unwrap(), "effect", None).unwrap();
        }
        // Off again, they're just as they were, however often it changed.
        d.remove_effect(&[0]).unwrap();
        assert_eq!(d.shapes[0].satin_guides.as_ref().unwrap().text(), text);
        // Edited under the effect, they stay as edited once it's off.
        d.set_effect(&[0], &ridges(5), Across::Each).unwrap();
        let mut g = d.shapes[0].satin_guides.clone().unwrap();
        g.slice_lines[0].beads = [P::new(-20.0, 0.0), P::new(20.0, 0.0)].map(|p| g.nearest(p).unwrap().0);
        d.set_satin_guides(0, g).unwrap();
        d.remove_effect(&[0]).unwrap();
        assert!(division(&d).iter().all(|p| p.y.abs() < 2.5), "{:?}", division(&d));
    }
}
